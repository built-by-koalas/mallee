//! Authenticated, end-to-end encrypted post envelopes and signed thread checkpoints.
//! Plaintext never leaves the client or touches SQLite/WAL/wire.
use super::{auth, client, device, keys, membership, roster, valid};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use chacha20poly1305::{
    ChaCha20Poly1305, KeyInit,
    aead::{Aead, Payload},
};
use ed25519_dalek::SigningKey;
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

/// Maximum plaintext bytes per post. Sealed JSON envelope + base64url + 16-byte AEAD tag fits within 64 KiB `MAX_BODY`.
pub(super) const MAX_PLAINTEXT: usize = 44 * 1024;
const ENVELOPE_VERSION: u8 = 1;
const POST_AEAD: &str = "mallee-post-aead-v1";
const POST_AAD: &str = "mallee-post-aad-v1";
const POST_SIG: &str = "mallee-post-sig-v1";
const CHECKPOINT_SIG: &str = "mallee-thread-checkpoint-v1";
const INVALID: &str = "invalid or tampered relay post envelope";

/// Generate a fresh 128-bit random lowercase hex event ID.
pub(super) fn new_id() -> Result<String, String> {
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).map_err(|_| "cannot generate random event ID".to_owned())?;
    Ok(crate::hex(&raw))
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PostHeader {
    pub v: u8,
    pub origin: String,
    pub org: String,
    pub thread: String,
    pub epoch: u32,
    pub id: String,
    pub author: String,
    pub device: String,
    pub salt: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PostEnvelope {
    pub header: PostHeader,
    pub ciphertext: String,
    pub signature: String,
}

pub(super) struct OpenedPost {
    pub header: PostHeader,
    /// `Some` when this device belonged to `header.epoch`; `None` for a verified pre-join post.
    pub plaintext: Option<Zeroizing<Vec<u8>>>,
}

fn derive_key_nonce(epoch_key: &keys::Secret, salt: &[u8; 32], h: &PostHeader) -> Option<(Zeroizing<[u8; 32]>, [u8; 12])> {
    let info = keys::bytes(POST_AEAD, &(&h.origin, &h.org, &h.thread, h.epoch, &h.id, &h.author, &h.device));
    let mut okm = Zeroizing::new([0u8; 44]);
    Hkdf::<Sha256>::new(Some(salt), epoch_key.as_slice()).expand(&info, &mut *okm).ok()?;
    let mut key = Zeroizing::new([0u8; 32]);
    let mut nonce = [0u8; 12];
    key.copy_from_slice(&okm[..32]);
    nonce.copy_from_slice(&okm[32..44]);
    Some((key, nonce))
}

fn aad(header: &PostHeader) -> Vec<u8> {
    keys::bytes(POST_AAD, header)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn seal(
    origin: &str,
    org: &str,
    thread: &str,
    epoch: u32,
    id: &str,
    me: &roster::Device,
    epoch_key: &keys::Secret,
    signing_key: &SigningKey,
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    if plaintext.len() > MAX_PLAINTEXT {
        return Err(format!("relay post exceeds {MAX_PLAINTEXT} bytes"));
    }
    if epoch == 0 || !valid(id) || me.origin != origin {
        return Err(INVALID.into());
    }
    let salt_bytes = Zeroizing::new(auth::random()?);
    let header = PostHeader {
        v: ENVELOPE_VERSION,
        origin: origin.to_owned(),
        org: org.to_owned(),
        thread: thread.to_owned(),
        epoch,
        id: id.to_owned(),
        author: me.account.clone(),
        device: me.signing.clone(),
        salt: B64.encode(&salt_bytes[..]),
    };
    let (key, nonce) = derive_key_nonce(epoch_key, &salt_bytes, &header).ok_or("cannot derive post key")?;
    let cipher = ChaCha20Poly1305::new((&*key).into());
    let ad = aad(&header);
    let ct = cipher
        .encrypt((&nonce).into(), Payload { msg: plaintext, aad: &ad })
        .map_err(|_| "cannot encrypt relay post".to_owned())?;
    let ciphertext = B64.encode(ct);
    let signature = keys::sign(signing_key, POST_SIG, &(&header, &ciphertext));
    let envelope = PostEnvelope { header, ciphertext, signature };
    let raw = serde_json::to_vec(&envelope).map_err(|_| "cannot encode relay post".to_owned())?;
    if raw.len() > super::MAX_BODY {
        return Err("sealed relay post exceeds 64 KiB".into());
    }
    Ok(raw)
}

/// Verify public envelope framing, routing context, and author Ed25519 signature without needing the epoch key.
pub(super) fn verify_outer(
    raw: &[u8],
    origin: &str,
    org: &str,
    thread: &str,
    id: &str,
    expected_epoch: Option<u32>,
    expected_author: Option<(&str, &str)>,
) -> Result<PostEnvelope, &'static str> {
    if raw.len() > super::MAX_BODY {
        return Err(INVALID);
    }
    let env: PostEnvelope = serde_json::from_slice(raw).map_err(|_| INVALID)?;
    let h = &env.header;
    if h.v != ENVELOPE_VERSION
        || h.origin != origin
        || h.org != org
        || h.thread != thread
        || h.id != id
        || h.epoch == 0
        || !client::hex(&h.author, 32)
        || device::public_key(&h.device).is_none()
    {
        return Err(INVALID);
    }
    if let Some(ep) = expected_epoch
        && h.epoch != ep
    {
        return Err(INVALID);
    }
    if let Some((account, dev)) = expected_author
        && (h.author != account || h.device != dev)
    {
        return Err(INVALID);
    }
    let salt = B64.decode(&h.salt).map_err(|_| INVALID)?;
    if salt.len() != 32 {
        return Err(INVALID);
    }
    let ct = B64.decode(&env.ciphertext).map_err(|_| INVALID)?;
    if ct.len() < 16 || ct.len() > MAX_PLAINTEXT + 16 {
        return Err(INVALID);
    }
    if !keys::verify(&h.device, POST_SIG, &(h, &env.ciphertext), &env.signature) {
        return Err(INVALID);
    }
    Ok(env)
}

/// Verify author membership and Ed25519 signature for `raw`, then AEAD-decrypt if `me` belonged to that epoch.
#[allow(clippy::too_many_arguments)]
pub(super) fn open(
    raw: &[u8],
    origin: &str,
    org: &str,
    thread: &str,
    id: &str,
    history: &membership::ThreadHistory,
    me: &roster::Device,
    wrap: &keys::Secret,
) -> Result<OpenedPost, &'static str> {
    let env = verify_outer(raw, origin, org, thread, id, None, None)?;
    let h = &env.header;
    let Some(entry) = history.entries.get(h.epoch.checked_sub(1).ok_or(INVALID)? as usize) else {
        return Err("post references unknown membership epoch");
    };
    if entry.change.epoch != h.epoch {
        return Err(INVALID);
    }
    // Author device must have been an authorized member in that signed epoch.
    if !entry.change.members.iter().any(|m| m.account == h.author && m.signing == h.device) {
        return Err("post signer was not a signed member of that epoch");
    }
    // If this device was not a member of that epoch (late join), return verified locked metadata only.
    if !entry.change.members.iter().any(|m| m == me) {
        return Ok(OpenedPost { header: env.header, plaintext: None });
    }
    let epoch_key = membership::unwrap_epoch_key(entry, me, wrap)?;
    let salt_vec = B64.decode(&h.salt).map_err(|_| INVALID)?;
    let salt: [u8; 32] = salt_vec.try_into().map_err(|_| INVALID)?;
    let (key, nonce) = derive_key_nonce(&epoch_key, &salt, h).ok_or(INVALID)?;
    let ct = B64.decode(&env.ciphertext).map_err(|_| INVALID)?;
    let ad = aad(h);
    let cipher = ChaCha20Poly1305::new((&*key).into());
    let pt = cipher
        .decrypt((&nonce).into(), Payload { msg: ct.as_slice(), aad: &ad })
        .map_err(|_| "post decryption failed or ciphertext tampered")?;
    if pt.len() > MAX_PLAINTEXT {
        return Err(INVALID);
    }
    Ok(OpenedPost { header: env.header, plaintext: Some(Zeroizing::new(pt)) })
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedCheckpoint {
    pub origin: String,
    pub org: String,
    pub thread: String,
    pub seq: i64,
    pub log_checkpoint: String,
    pub epoch: u32,
    pub membership_head: String,
    pub signer: String,
    pub signature: String,
}

impl SignedCheckpoint {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sign(
        origin: &str,
        org: &str,
        thread: &str,
        seq: i64,
        log_checkpoint: String,
        epoch: u32,
        membership_head: String,
        key: &SigningKey,
    ) -> Self {
        let signer = device::public(key);
        let signature = keys::sign(
            key,
            CHECKPOINT_SIG,
            &(origin, org, thread, seq, &log_checkpoint, epoch, &membership_head, &signer),
        );
        Self {
            origin: origin.to_owned(),
            org: org.to_owned(),
            thread: thread.to_owned(),
            seq,
            log_checkpoint,
            epoch,
            membership_head,
            signer,
            signature,
        }
    }

    pub(super) fn valid(&self, origin: &str, org: &str, thread: &str) -> bool {
        self.origin == origin
            && self.org == org
            && self.thread == thread
            && self.seq >= 0
            && (self.seq == 0 && self.log_checkpoint.is_empty() || self.seq > 0 && client::hex(&self.log_checkpoint, 64))
            && self.epoch > 0
            && client::hex(&self.membership_head, 64)
            && keys::verify(
                &self.signer,
                CHECKPOINT_SIG,
                &(
                    &self.origin,
                    &self.org,
                    &self.thread,
                    self.seq,
                    &self.log_checkpoint,
                    self.epoch,
                    &self.membership_head,
                    &self.signer,
                ),
                &self.signature,
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::membership::{Action, Change, Entry, ThreadHistory, seal_for};

    fn mk(origin: &str, account: &str, seed: u8) -> (roster::Device, SigningKey, keys::Secret) {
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
    fn envelope_authenticates_author_and_routing_and_blocks_tampering_and_late_join_decryption() {
        let origin = "a".repeat(32);
        let (ada, ada_sk, ada_wrap) = mk(&origin, &"1".repeat(32), 1);
        let (bo, bo_sk, bo_wrap) = mk(&origin, &"2".repeat(32), 2);
        let k1 = Zeroizing::new([41; 32]);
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

        let id = new_id().unwrap();
        assert!(client::hex(&id, 32));
        let secret_msg = b"TOP-SECRET-SEEDED-PLAINTEXT-9991";
        let raw = seal(&origin, "lab", "w", 1, &id, &ada, &k1, &ada_sk, secret_msg).unwrap();
        assert!(!raw.windows(secret_msg.len()).any(|w| w == secret_msg));

        // Ada opens cleanly.
        let opened = open(&raw, &origin, "lab", "w", &id, &h, &ada, &ada_wrap).unwrap();
        assert_eq!(opened.plaintext.as_deref().map(Vec::as_slice), Some(&secret_msg[..]));

        // Bo (not in epoch 1) verifies signature but gets locked=None (no decryption).
        let locked = open(&raw, &origin, "lab", "w", &id, &h, &bo, &bo_wrap).unwrap();
        assert!(locked.plaintext.is_none());

        // Cross-thread / cross-id / cross-origin replay fails.
        assert!(open(&raw, &origin, "lab", "other", &id, &h, &ada, &ada_wrap).is_err());
        assert!(open(&raw, &origin, "lab", "w", "other-id", &h, &ada, &ada_wrap).is_err());
        assert!(open(&raw, &"b".repeat(32), "lab", "w", &id, &h, &ada, &ada_wrap).is_err());

        // Tampering ciphertext fails even for late joiner Bo (signature breaks) and Ada.
        let mut env: PostEnvelope = serde_json::from_slice(&raw).unwrap();
        let mut ct = B64.decode(&env.ciphertext).unwrap();
        ct[0] ^= 0xff;
        env.ciphertext = B64.encode(ct);
        let tampered = serde_json::to_vec(&env).unwrap();
        assert!(open(&tampered, &origin, "lab", "w", &id, &h, &ada, &ada_wrap).is_err());
        assert!(open(&tampered, &origin, "lab", "w", &id, &h, &bo, &bo_wrap).is_err());

        // Non-member Bo signing with epoch 1 key is rejected because Bo is not in epoch 1 roster.
        let forged_by_bo = seal(&origin, "lab", "w", 1, &id, &bo, &k1, &bo_sk, b"forged").unwrap();
        assert!(open(&forged_by_bo, &origin, "lab", "w", &id, &h, &ada, &ada_wrap).is_err());

        // Worst-case MAX_PLAINTEXT + 128-char escaped ID fits inside MAX_BODY (64 KiB).
        let big = vec![0xab; MAX_PLAINTEXT];
        let worst_id = "\\".repeat(128);
        let big_raw = seal(&origin, &"o".repeat(32), &"t".repeat(32), 1, &worst_id, &ada, &k1, &ada_sk, &big).unwrap();
        assert!(big_raw.len() <= super::super::MAX_BODY);
    }
}
