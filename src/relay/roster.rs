//! The same transition validator runs on the relay and on clients replaying the signed device history.
use super::{client, device, keys};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod cli;
mod store;
pub(super) use cli::{piped_prompt, prompt};
pub use cli::{Prompt, Roster, recover};
pub(super) use store::{Command, handle};

const YEAR: i64 = 365 * 24 * 60 * 60;
const SKEW: i64 = 300;
const CHANGE: &str = "mallee-roster-change-v1";
const RECOVERY: &str = "mallee-roster-recovery-v1";
const CARD: &str = "mallee-device-credential-v1";
const INVALID: &str = "invalid or stale signed device history";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Device {
    pub origin: String,
    pub account: String,
    pub signing: String,
    pub wrapping: String,
}

impl Device {
    pub fn fingerprint(&self) -> String {
        keys::digest("mallee-device-fingerprint-v1", self)
    }

    fn context(&self) -> Vec<u8> {
        keys::bytes("mallee-roster-possession-v1", self)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Claim {
    pub device: Device,
    pub expires: i64,
    signature: String,
}

impl Claim {
    pub fn valid(&self, origin: &str, account: &str, at: i64) -> bool {
        let d = &self.device;
        d.origin == origin
            && d.account == account
            && client::hex(&d.account, 32)
            && keys::valid_wrapping(&d.wrapping)
            && self.expires > at
            && self.expires <= at.saturating_add(YEAR + SKEW)
            && keys::verify(&d.signing, CARD, &(d, self.expires), &self.signature)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Init { claim: Claim, backup: String },
    Add { claim: Claim },
    Renew { claim: Claim },
    Retire { lost: String },
    Replace { lost: String, claim: Claim, backup: String },
    Reset { backup: String, challenge: String },
    Backup { backup: String },
}

impl Action {
    fn backup(&self) -> Option<&str> {
        match self {
            Self::Init { backup, .. }
            | Self::Replace { backup, .. }
            | Self::Reset { backup, .. }
            | Self::Backup { backup } => Some(backup),
            _ => None,
        }
    }

    fn needs_kit(&self) -> bool {
        self.recovery() || matches!(self, Self::Backup { .. })
    }

    fn recovery(&self) -> bool {
        matches!(self, Self::Replace { .. } | Self::Reset { .. })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    origin: String,
    account: String,
    previous: String,
    signer: String,
    at: i64,
    action: Action,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    change: Change,
    signature: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery: Option<String>,
}

impl Entry {
    fn signed(change: Change, key: &SigningKey, recovery: Option<&SigningKey>) -> Self {
        let signature = keys::sign(key, CHANGE, &change);
        let recovery = recovery.map(|code| keys::sign(code, RECOVERY, &change));
        Self { change, signature, recovery }
    }

    fn digest(&self) -> String {
        keys::digest("mallee-roster-entry-v1", self)
    }
}

#[derive(Default)]
struct History {
    heads: Vec<String>,
    last_recovery: Option<i64>,
    latest: i64,
    active: BTreeMap<String, Claim>,
    used: BTreeSet<String>,
    backup: String,
}

impl History {
    fn head(&self) -> &str {
        self.heads.last().map(String::as_str).unwrap_or("")
    }

    fn apply(&mut self, origin: &str, account: &str, entry: &Entry, now: i64) -> Result<(), &'static str> {
        let Change { origin: server, account: id, signer, previous, at, action } = &entry.change;
        if server != origin
            || id != account
            || previous != self.head()
            || *at <= 0
            || *at < self.latest
            || *at > now + SKEW
            || !keys::verify(signer, CHANGE, &entry.change, &entry.signature)
            || matches!(action, Action::Init { .. }) != self.heads.is_empty()
            || action.needs_kit() != entry.recovery.is_some()
        {
            return Err(INVALID);
        }
        if let Some(sig) = &entry.recovery
            && !keys::verify(&self.backup, RECOVERY, &entry.change, sig)
        {
            return Err(INVALID);
        }
        if !matches!(action, Action::Init { .. } | Action::Replace { .. })
            && !self.active.get(signer).is_some_and(|c| c.expires > *at)
        {
            return Err(INVALID);
        }
        if let Some(backup) = action.backup() {
            if device::public_key(backup).is_none_or(|k| k.is_weak()) || !self.used.insert(backup.to_owned()) {
                return Err(INVALID);
            }
            self.backup = backup.to_owned();
        }
        if let Action::Retire { lost } | Action::Replace { lost, .. } = action
            && (lost == signer || self.active.remove(lost).is_none())
        {
            return Err(INVALID);
        }
        match action {
            Action::Add { claim }
            | Action::Init { claim, .. }
            | Action::Replace { claim, .. }
            | Action::Renew { claim } => {
                let d = &claim.device;
                if !claim.valid(origin, account, *at) || !matches!(action, Action::Add { .. }) && signer != &d.signing {
                    return Err(INVALID);
                }
                if matches!(action, Action::Renew { .. }) {
                    if !self.active.get(signer).is_some_and(|old| old.device == *d && old.expires < claim.expires) {
                        return Err(INVALID);
                    }
                } else if !self.used.insert(d.signing.clone()) || !self.used.insert(d.wrapping.clone()) {
                    return Err(INVALID);
                }
                self.active.insert(d.signing.clone(), claim.clone());
            }
            _ => {}
        }
        if action.needs_kit() {
            self.last_recovery = Some(*at);
        }
        self.latest = *at;
        self.heads.push(entry.digest());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clients_reject_malformed_wrapping_keys_and_backdated_changes_even_when_signed() {
        let key = SigningKey::from_bytes(&[1; 32]);
        let origin = &"1".repeat(32);
        let account = &"2".repeat(32);
        let device = Device {
            origin: origin.clone(),
            account: account.clone(),
            signing: device::public(&key),
            wrapping: "wrong".into(),
        };
        let invalid =
            Claim { signature: keys::sign(&key, CARD, &(&device, 100)), device: device.clone(), expires: 100 };
        assert!(!invalid.valid(origin, account, 1));
        let device = Device { wrapping: keys::public(&zeroize::Zeroizing::new([3; 32])), ..device };
        let claim = |expires: i64| Claim {
            signature: keys::sign(&key, CARD, &(&device, expires)),
            device: device.clone(),
            expires,
        };
        let signed = |at, previous: String, action| {
            Entry::signed(
                Change {
                    origin: origin.clone(),
                    account: account.clone(),
                    at,
                    previous,
                    signer: device.signing.clone(),
                    action,
                },
                &key,
                None,
            )
        };
        let mut h = History::default();
        let init = signed(
            1000,
            String::new(),
            Action::Init { claim: claim(2000), backup: device::public(&SigningKey::from_bytes(&[4; 32])) },
        );
        h.apply(origin, account, &init, 1000).unwrap();
        let renew = |at| signed(at, init.digest(), Action::Renew { claim: claim(3000) });
        assert!(h.apply(origin, account, &renew(900), 1000).is_err());
        h.apply(origin, account, &renew(1001), 1001).unwrap();
        let bypass =
            signed(1002, h.head().into(), Action::Backup { backup: device::public(&SigningKey::from_bytes(&[5; 32])) });
        assert!(h.apply(origin, account, &bypass, 1002).is_err());
    }
}
