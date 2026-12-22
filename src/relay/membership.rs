//! Signed per-thread membership and HPKE key-wrapping validator shared by the relay and clients.
use super::{client, device, keys, roster};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod cli;
mod store;
pub use cli::Membership;
#[doc(hidden)]
pub use cli::ConfirmRotate;
pub(super) use cli::{load_local_history, parse_rotate, quarantine, sync_history};
pub(super) use store::{Command, denied, handle, prune};

const SKEW: i64 = 300;
const INVITE_TTL: i64 = 15 * 60;
pub(super) const MAX_MEMBERS: usize = 64;
pub(super) const MAX_JOINS: usize = 16;
const THREAD_CHANGE: &str = "mallee-thread-membership-v1";
const THREAD_ENTRY: &str = "mallee-thread-entry-v1";
const THREAD_INVITE: &str = "mallee-thread-invite-v1";
const THREAD_INVITE_ID: &str = "mallee-thread-invite-id-v1";
const THREAD_ACCEPT: &str = "mallee-thread-accept-v1";
const THREAD_KEY_WRAP: &str = "mallee-thread-key-v1";
const THREAD_KEY_COMMIT: &str = "mallee-thread-key-commit-v1";
const THREAD_ACCEPT_CHALLENGE: &str = "mallee-thread-accept-possession-v1";
const INVALID: &str = "invalid or stale signed thread membership";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Invite {
    pub origin: String,
    pub org: String,
    pub thread: String,
    pub previous: String,
    pub epoch: u32,
    pub issuer: roster::Device,
    pub target: roster::Device,
    pub expires: i64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SignedInvite {
    pub invite: Invite,
    pub signature: String,
}

impl SignedInvite {
    pub fn sign(invite: Invite, key: &SigningKey) -> Self {
        let signature = keys::sign(key, THREAD_INVITE, &invite);
        Self { invite, signature }
    }

    pub fn digest(&self) -> String {
        keys::digest(THREAD_INVITE_ID, self)
    }

    pub fn valid(&self, origin: &str, org: &str, thread: &str) -> bool {
        let i = &self.invite;
        i.origin == origin
            && i.org == org
            && i.thread == thread
            && i.epoch > 0
            && client::hex(&i.previous, 64)
            && valid_device(&i.issuer, origin)
            && valid_device(&i.target, origin)
            && i.issuer.signing != i.target.signing
            && i.issuer.wrapping != i.target.wrapping
            && i.expires > 0
            && keys::verify(&i.issuer.signing, THREAD_INVITE, i, &self.signature)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Acceptance {
    pub origin: String,
    pub org: String,
    pub thread: String,
    pub invite_digest: String,
    pub target: roster::Device,
    pub at: i64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SignedAcceptance {
    pub invite: SignedInvite,
    pub acceptance: Acceptance,
    pub signature: String,
}

impl SignedAcceptance {
    pub fn sign(invite: SignedInvite, at: i64, key: &SigningKey) -> Self {
        let acceptance = Acceptance {
            origin: invite.invite.origin.clone(),
            org: invite.invite.org.clone(),
            thread: invite.invite.thread.clone(),
            invite_digest: invite.digest(),
            target: invite.invite.target.clone(),
            at,
        };
        let signature = keys::sign(key, THREAD_ACCEPT, &acceptance);
        Self { invite, acceptance, signature }
    }

    pub fn valid(&self, origin: &str, org: &str, thread: &str) -> bool {
        let a = &self.acceptance;
        self.invite.valid(origin, org, thread)
            && a.origin == origin
            && a.org == org
            && a.thread == thread
            && a.invite_digest == self.invite.digest()
            && a.target == self.invite.invite.target
            && a.at > 0
            && a.at <= self.invite.invite.expires
            && keys::verify(&a.target.signing, THREAD_ACCEPT, a, &self.signature)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WrappedKey {
    pub account: String,
    pub signing: String,
    pub envelope: keys::Envelope,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Action {
    Init { creator: roster::Device },
    Rotate { joins: Vec<SignedAcceptance> },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Change {
    pub origin: String,
    pub org: String,
    pub thread: String,
    pub previous: String,
    pub epoch: u32,
    pub signer: String,
    pub at: i64,
    pub action: Action,
    pub members: Vec<roster::Device>,
    pub key_commit: String,
    pub envelopes: Vec<WrappedKey>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub change: Change,
    pub signature: String,
}

impl Entry {
    pub fn signed(change: Change, key: &SigningKey) -> Self {
        let signature = keys::sign(key, THREAD_CHANGE, &change);
        Self { change, signature }
    }

    pub fn digest(&self) -> String {
        keys::digest(THREAD_ENTRY, self)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PendingSummary {
    pub account: String,
    pub signing: String,
    pub fingerprint: String,
    pub accepted: bool,
    pub expires: i64,
}

pub(super) fn valid_device(d: &roster::Device, origin: &str) -> bool {
    d.origin == origin
        && client::hex(&d.account, 32)
        && device::public_key(&d.signing).is_some()
        && keys::valid_wrapping(&d.wrapping)
}

pub(super) fn accept_context(
    origin: &str,
    org: &str,
    thread: &str,
    invite_digest: &str,
    target: &roster::Device,
) -> Vec<u8> {
    keys::bytes(THREAD_ACCEPT_CHALLENGE, &(origin, org, thread, invite_digest, target))
}

pub(super) fn wrap_context(
    origin: &str,
    org: &str,
    thread: &str,
    previous: &str,
    epoch: u32,
    recipient: &roster::Device,
) -> Vec<u8> {
    keys::bytes(
        THREAD_KEY_WRAP,
        &(origin, org, thread, previous, epoch, &recipient.account, &recipient.signing, &recipient.wrapping),
    )
}

pub(super) fn key_commit(origin: &str, org: &str, thread: &str, epoch: u32, key: &keys::Secret) -> String {
    keys::digest(THREAD_KEY_COMMIT, &(origin, org, thread, epoch, key.as_slice()))
}

pub(super) fn seal_for(
    origin: &str,
    org: &str,
    thread: &str,
    previous: &str,
    epoch: u32,
    members: &[roster::Device],
    key: &keys::Secret,
) -> Option<(String, Vec<WrappedKey>)> {
    let commit = key_commit(origin, org, thread, epoch, key);
    let mut envelopes = Vec::with_capacity(members.len());
    for m in members {
        let context = wrap_context(origin, org, thread, previous, epoch, m);
        let envelope = keys::Envelope::seal(&m.wrapping, &context, key)?;
        envelopes.push(WrappedKey { account: m.account.clone(), signing: m.signing.clone(), envelope });
    }
    Some((commit, envelopes))
}

pub(super) fn unwrap_epoch_key(
    entry: &Entry,
    me: &roster::Device,
    wrap_seed: &keys::Secret,
) -> Result<keys::Secret, &'static str> {
    let c = &entry.change;
    let mine = c.envelopes.iter().find(|w| w.account == me.account && w.signing == me.signing);
    if !c.members.iter().any(|m| m == me) {
        return Err(INVALID);
    }
    let Some(w) = mine else { return Err(INVALID) };
    let context = wrap_context(&c.origin, &c.org, &c.thread, &c.previous, c.epoch, me);
    let key = w.envelope.open(wrap_seed, &context).ok_or("cannot unwrap thread key envelope")?;
    if key_commit(&c.origin, &c.org, &c.thread, c.epoch, &key) != c.key_commit {
        return Err("thread key commitment mismatch");
    }
    Ok(key)
}

pub(super) fn verify_my_envelope(
    entry: &Entry,
    me: &roster::Device,
    wrap_seed: &keys::Secret,
) -> Result<bool, &'static str> {
    let c = &entry.change;
    let mine = c.envelopes.iter().find(|w| w.account == me.account && w.signing == me.signing);
    let in_members = c.members.iter().any(|m| m == me);
    match (in_members, mine) {
        (false, None) => Ok(false),
        (true, Some(_)) => {
            let _ = unwrap_epoch_key(entry, me, wrap_seed)?;
            Ok(true)
        }
        _ => Err(INVALID),
    }
}

#[derive(Default)]
pub(super) struct ThreadHistory {
    pub heads: Vec<String>,
    pub latest: i64,
    pub creator: Option<roster::Device>,
    pub members: BTreeMap<(String, String), roster::Device>,
    pub entries: Vec<Entry>,
}

impl ThreadHistory {
    pub fn epoch(&self) -> u32 {
        self.heads.len() as u32
    }

    pub fn head(&self) -> &str {
        self.heads.last().map(String::as_str).unwrap_or("")
    }

    pub fn apply(
        &mut self,
        origin: &str,
        org: &str,
        thread: &str,
        entry: &Entry,
        now: i64,
    ) -> Result<(), &'static str> {
        let c = &entry.change;
        let next_epoch = self.epoch().checked_add(1).ok_or(INVALID)?;
        if c.origin != origin
            || c.org != org
            || c.thread != thread
            || c.previous != self.head()
            || c.epoch != next_epoch
            || c.at <= 0
            || c.at < self.latest
            || c.at > now + SKEW
            || !client::hex(&c.key_commit, 64)
            || !keys::verify(&c.signer, THREAD_CHANGE, c, &entry.signature)
            || c.members.is_empty()
            || c.members.len() > MAX_MEMBERS
            || c.members.len() != c.envelopes.len()
        {
            return Err(INVALID);
        }
        // Members must be valid, strictly ordered by (account, signing), with unique signing & wrapping keys.
        let mut signings = BTreeSet::new();
        let mut wrappings = BTreeSet::new();
        let mut prev_key: Option<(&str, &str)> = None;
        for (m, w) in c.members.iter().zip(c.envelopes.iter()) {
            if !valid_device(m, origin)
                || w.account != m.account
                || w.signing != m.signing
                || !signings.insert(m.signing.as_str())
                || !wrappings.insert(m.wrapping.as_str())
            {
                return Err(INVALID);
            }
            let key = (m.account.as_str(), m.signing.as_str());
            if let Some(prev) = prev_key
                && key <= prev
            {
                return Err(INVALID);
            }
            prev_key = Some(key);
        }
        match &c.action {
            Action::Init { creator } => {
                if !self.heads.is_empty() || c.signer != creator.signing || c.members != [creator.clone()] {
                    return Err(INVALID);
                }
                self.creator = Some(creator.clone());
            }
            Action::Rotate { joins } => {
                if self.heads.is_empty()
                    || joins.len() > MAX_JOINS
                    || !self.members.values().any(|m| m.signing == c.signer)
                {
                    return Err(INVALID);
                }
                // Signer must remain in the rotated roster.
                if !c.members.iter().any(|m| m.signing == c.signer) {
                    return Err(INVALID);
                }
                let mut joined = BTreeMap::new();
                for join in joins {
                    if !join.valid(origin, org, thread)
                        || join.invite.invite.previous != self.head()
                        || join.invite.invite.epoch != self.epoch()
                        || join.acceptance.at > c.at + SKEW
                        || c.at > join.invite.invite.expires
                    {
                        return Err(INVALID);
                    }
                    let issuer = &join.invite.invite.issuer;
                    if self.members.get(&(issuer.account.clone(), issuer.signing.clone())) != Some(issuer)
                        || !c.members.iter().any(|m| m == issuer)
                    {
                        return Err(INVALID);
                    }
                    let target = &join.acceptance.target;
                    let key = (target.account.clone(), target.signing.clone());
                    if self.members.contains_key(&key) || joined.insert(key, target.clone()).is_some() {
                        return Err(INVALID);
                    }
                }
                // Every joined target must appear in the new member set.
                for (key, target) in &joined {
                    if !c.members.iter().any(|m| (&m.account, &m.signing) == (&key.0, &key.1) && m == target) {
                        return Err(INVALID);
                    }
                }
                // Every member in the new epoch must be either byte-identical to an existing member or a verified join.
                for m in &c.members {
                    let key = (m.account.clone(), m.signing.clone());
                    let existing = self.members.get(&key) == Some(m);
                    let added = joined.get(&key) == Some(m);
                    if !existing && !added {
                        return Err(INVALID);
                    }
                }
            }
        }
        self.members = c.members.iter().map(|m| ((m.account.clone(), m.signing.clone()), m.clone())).collect();
        self.latest = c.at;
        self.heads.push(entry.digest());
        self.entries.push(entry.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeroize::Zeroizing;

    fn mk_device(origin: &str, account: &str, seed: u8) -> (roster::Device, SigningKey, keys::Secret) {
        let sk = SigningKey::from_bytes(&[seed; 32]);
        let wrap = Zeroizing::new([seed + 100; 32]);
        let dev = roster::Device {
            origin: origin.into(),
            account: account.into(),
            signing: device::public(&sk),
            wrapping: keys::public(&wrap),
        };
        (dev, sk, wrap)
    }

    #[test]
    fn signed_membership_rejects_key_substitution_commitment_mismatch_and_prior_key_access() {
        let origin = "a".repeat(32);
        let (ada, ada_sk, ada_wrap) = mk_device(&origin, &"1".repeat(32), 1);
        let (bo, bo_sk, bo_wrap) = mk_device(&origin, &"2".repeat(32), 2);
        let (eve, _eve_sk, eve_wrap) = mk_device(&origin, &"2".repeat(32), 3);

        // Epoch 1: Init by Ada
        let k1 = Zeroizing::new([11; 32]);
        let (commit1, env1) = seal_for(&origin, "lab", "w", "", 1, std::slice::from_ref(&ada), &k1).unwrap();
        let e1 = Entry::signed(
            Change {
                origin: origin.clone(),
                org: "lab".into(),
                thread: "w".into(),
                previous: String::new(),
                epoch: 1,
                signer: ada.signing.clone(),
                at: 1000,
                action: Action::Init { creator: ada.clone() },
                members: vec![ada.clone()],
                key_commit: commit1,
                envelopes: env1,
            },
            &ada_sk,
        );
        let mut h = ThreadHistory::default();
        h.apply(&origin, "lab", "w", &e1, 1000).unwrap();
        assert!(verify_my_envelope(&e1, &ada, &ada_wrap).unwrap());
        assert!(!verify_my_envelope(&e1, &bo, &bo_wrap).unwrap());

        // Attempt wrapping-key substitution for Ada on Rotate without changing signing key.
        let mut bad_ada = ada.clone();
        bad_ada.wrapping = eve.wrapping.clone();
        let k2 = Zeroizing::new([22; 32]);
        let (c_bad, env_bad) = seal_for(&origin, "lab", "w", h.head(), 2, &[bad_ada.clone()], &k2).unwrap();
        let sub = Entry::signed(
            Change {
                origin: origin.clone(),
                org: "lab".into(),
                thread: "w".into(),
                previous: h.head().into(),
                epoch: 2,
                signer: ada.signing.clone(),
                at: 1001,
                action: Action::Rotate { joins: vec![] },
                members: vec![bad_ada],
                key_commit: c_bad,
                envelopes: env_bad,
            },
            &ada_sk,
        );
        assert!(h.apply(&origin, "lab", "w", &sub, 1001).is_err());

        // Valid Invite + Accept + Rotate adding Bo at Epoch 2.
        let inv = SignedInvite::sign(
            Invite {
                origin: origin.clone(),
                org: "lab".into(),
                thread: "w".into(),
                previous: h.head().into(),
                epoch: 1,
                issuer: ada.clone(),
                target: bo.clone(),
                expires: 1900,
            },
            &ada_sk,
        );
        let acc = SignedAcceptance::sign(inv, 1001, &bo_sk);
        let mut m2 = vec![ada.clone(), bo.clone()];
        m2.sort_by(|a, b| (&a.account, &a.signing).cmp(&(&b.account, &b.signing)));
        let (commit2, env2) = seal_for(&origin, "lab", "w", h.head(), 2, &m2, &k2).unwrap();
        let e2 = Entry::signed(
            Change {
                origin: origin.clone(),
                org: "lab".into(),
                thread: "w".into(),
                previous: h.head().into(),
                epoch: 2,
                signer: ada.signing.clone(),
                at: 1002,
                action: Action::Rotate { joins: vec![acc] },
                members: m2.clone(),
                key_commit: commit2,
                envelopes: env2,
            },
            &ada_sk,
        );
        h.apply(&origin, "lab", "w", &e2, 1002).unwrap();
        assert!(verify_my_envelope(&e2, &ada, &ada_wrap).unwrap());
        assert!(verify_my_envelope(&e2, &bo, &bo_wrap).unwrap());
        assert!(!verify_my_envelope(&e2, &eve, &eve_wrap).unwrap());
        // Bo has no envelope for Epoch 1 (prior key unavailable).
        assert!(!verify_my_envelope(&e1, &bo, &bo_wrap).unwrap());

        // Commitment tampering is caught on receipt.
        let mut bad_commit = e2.clone();
        bad_commit.change.key_commit = "0".repeat(64);
        assert!(verify_my_envelope(&bad_commit, &bo, &bo_wrap).is_err());

        // Backdated Epoch 3 is rejected.
        let k3 = Zeroizing::new([33; 32]);
        let (commit3, env3) = seal_for(&origin, "lab", "w", h.head(), 3, std::slice::from_ref(&ada), &k3).unwrap();
        let backdated = Entry::signed(
            Change {
                origin: origin.clone(),
                org: "lab".into(),
                thread: "w".into(),
                previous: h.head().into(),
                epoch: 3,
                signer: ada.signing.clone(),
                at: 1001,
                action: Action::Rotate { joins: vec![] },
                members: vec![ada.clone()],
                key_commit: commit3,
                envelopes: env3,
            },
            &ada_sk,
        );
        assert!(h.apply(&origin, "lab", "w", &backdated, 1005).is_err());

        // Expired invite cannot be committed in a later Rotate.
        let (cam, cam_sk, _cam_wrap) = mk_device(&origin, &"3".repeat(32), 4);
        let exp_inv = SignedInvite::sign(
            Invite {
                origin: origin.clone(),
                org: "lab".into(),
                thread: "w".into(),
                previous: h.head().into(),
                epoch: 2,
                issuer: ada.clone(),
                target: cam.clone(),
                expires: 1010,
            },
            &ada_sk,
        );
        let exp_acc = SignedAcceptance::sign(exp_inv, 1005, &cam_sk);
        let mut m3 = vec![ada.clone(), bo.clone(), cam.clone()];
        m3.sort_by(|a, b| (&a.account, &a.signing).cmp(&(&b.account, &b.signing)));
        let (c_exp, env_exp) = seal_for(&origin, "lab", "w", h.head(), 3, &m3, &k3).unwrap();
        let late_rot = Entry::signed(
            Change {
                origin: origin.clone(),
                org: "lab".into(),
                thread: "w".into(),
                previous: h.head().into(),
                epoch: 3,
                signer: ada.signing.clone(),
                at: 1011,
                action: Action::Rotate { joins: vec![exp_acc.clone()] },
                members: m3.clone(),
                key_commit: c_exp,
                envelopes: env_exp,
            },
            &ada_sk,
        );
        assert!(h.apply(&origin, "lab", "w", &late_rot, 1011).is_err());

        // Join whose issuer is not in the rotated member set is rejected.
        let mut m_no_issuer = vec![bo.clone(), cam.clone()];
        m_no_issuer.sort_by(|a, b| (&a.account, &a.signing).cmp(&(&b.account, &b.signing)));
        let (c_ni, env_ni) = seal_for(&origin, "lab", "w", h.head(), 3, &m_no_issuer, &k3).unwrap();
        let no_issuer_rot = Entry::signed(
            Change {
                origin: origin.clone(),
                org: "lab".into(),
                thread: "w".into(),
                previous: h.head().into(),
                epoch: 3,
                signer: bo.signing.clone(),
                at: 1006,
                action: Action::Rotate { joins: vec![exp_acc] },
                members: m_no_issuer,
                key_commit: c_ni,
                envelopes: env_ni,
            },
            &bo_sk,
        );
        assert!(h.apply(&origin, "lab", "w", &no_issuer_rot, 1006).is_err());

        // Member + join caps: MAX_MEMBERS (64) with MAX_JOINS (16) serialized fits well within MAX_FRAME (96 KiB),
        // while > MAX_MEMBERS or > MAX_JOINS is rejected.
        let mut all_devs = Vec::with_capacity(MAX_MEMBERS + 1);
        all_devs.push((ada.clone(), ada_sk.clone()));
        for i in 1..=MAX_MEMBERS {
            let (d, sk, _) = mk_device(&origin, &format!("{:032x}", i + 10), (i as u8) + 20);
            all_devs.push((d, sk));
        }
        let mut max_joins = Vec::with_capacity(MAX_JOINS + 1);
        for (d, sk) in &all_devs[1..=MAX_JOINS + 1] {
            let inv = SignedInvite::sign(
                Invite {
                    origin: origin.clone(),
                    org: "lab".into(),
                    thread: "w".into(),
                    previous: h.head().into(),
                    epoch: 2,
                    issuer: ada.clone(),
                    target: d.clone(),
                    expires: 1900,
                },
                &ada_sk,
            );
            max_joins.push(SignedAcceptance::sign(inv, 1006, sk));
        }
        let mut at_cap_members: Vec<_> = all_devs[..MAX_MEMBERS].iter().map(|(d, _)| d.clone()).collect();
        at_cap_members.sort_by(|a, b| (&a.account, &a.signing).cmp(&(&b.account, &b.signing)));
        let (c_cap, env_cap) = seal_for(&origin, "lab", "w", h.head(), 3, &at_cap_members, &k3).unwrap();
        let at_cap = Entry::signed(
            Change {
                origin: origin.clone(),
                org: "lab".into(),
                thread: "w".into(),
                previous: h.head().into(),
                epoch: 3,
                signer: ada.signing.clone(),
                at: 1006,
                action: Action::Rotate { joins: max_joins[..MAX_JOINS].to_vec() },
                members: at_cap_members.clone(),
                key_commit: c_cap.clone(),
                envelopes: env_cap.clone(),
            },
            &ada_sk,
        );
        assert!(serde_json::to_vec(&at_cap).unwrap().len() < 72 * 1024);
        let over_joins = Entry::signed(
            Change {
                origin: origin.clone(),
                org: "lab".into(),
                thread: "w".into(),
                previous: h.head().into(),
                epoch: 3,
                signer: ada.signing.clone(),
                at: 1006,
                action: Action::Rotate { joins: max_joins },
                members: at_cap_members,
                key_commit: c_cap,
                envelopes: env_cap,
            },
            &ada_sk,
        );
        assert!(h.apply(&origin, "lab", "w", &over_joins, 1006).is_err());
        let mut too_many: Vec<_> = all_devs.iter().map(|(d, _)| d.clone()).collect();
        too_many.sort_by(|a, b| (&a.account, &a.signing).cmp(&(&b.account, &b.signing)));
        let (c_over, env_over) = seal_for(&origin, "lab", "w", h.head(), 3, &too_many, &k3).unwrap();
        let over_cap = Entry::signed(
            Change {
                origin: origin.clone(),
                org: "lab".into(),
                thread: "w".into(),
                previous: h.head().into(),
                epoch: 3,
                signer: ada.signing.clone(),
                at: 1006,
                action: Action::Rotate { joins: vec![] },
                members: too_many,
                key_commit: c_over,
                envelopes: env_over,
            },
            &ada_sk,
        );
        assert!(h.apply(&origin, "lab", "w", &over_cap, 1006).is_err());
    }
}
