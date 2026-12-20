//! One fresh challenge per pipe. A resumed session cannot change the key chosen at password login.
use super::{Hello, Request, auth};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as BASE64};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rusqlite::{Connection, params};

pub(super) fn public(key: &SigningKey) -> String {
    BASE64.encode(key.verifying_key().as_bytes())
}

fn message(hello: &Hello, digest: &[u8; 32], account: &str, device: &str) -> String {
    let Hello { origin, challenge, .. } = hello;
    let session = crate::hex(digest);
    format!("mallee-device-v1\0{origin}\0{challenge}\0{account}\0{session}\0{device}")
}

pub(super) fn proof(hello: &Hello, account: &str, token: &str, key: &SigningKey) -> Request {
    let device = public(key);
    let text = message(hello, &auth::digest(token), account, &device);
    let signature = BASE64.encode(key.sign(text.as_bytes()).to_bytes());
    Request::Prove { device, signature }
}

pub(super) fn verify(
    db: &Connection,
    hello: &Hello,
    pending: &auth::Pending,
    device: &str,
    signature: &str,
) -> rusqlite::Result<bool> {
    let auth::Pending { digest, account, new_session_expires } = pending;
    let Some(key) = BASE64
        .decode(device)
        .ok()
        .and_then(|v| <[u8; 32]>::try_from(v).ok())
        .and_then(|v| VerifyingKey::from_bytes(&v).ok())
    else {
        return Ok(false);
    };
    let Some(sig) = BASE64.decode(signature).ok().and_then(|v| Signature::from_slice(&v).ok()) else {
        return Ok(false);
    };
    let text = message(hello, digest, account, device);
    if key.verify_strict(text.as_bytes(), &sig).is_err() {
        return Ok(false);
    }
    if let Some(expires) = new_session_expires {
        return db
            .execute(
                "INSERT INTO sessions(digest,account,expires,device) SELECT ?1,?2,?3,?4 WHERE ?3>unixepoch()",
                params![digest.as_slice(), account, expires, device],
            )
            .map(|n| n == 1);
    }
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE device=?1 AND digest=?2 AND expires>unixepoch())",
        params![device, digest.as_slice()],
        |r| r.get(0),
    )
}
