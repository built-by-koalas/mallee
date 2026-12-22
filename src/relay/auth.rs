//! Credentials are scoped to one relay. The pipe retains only a lookup digest.
use super::{Reply, Request};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

pub(super) const LIFETIME: i64 = 24 * 60 * 60;

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Identity {
    pub account: String,
    pub name: String,
    pub expires: i64,
}

pub(super) type Binding = Option<[u8; 32]>;

// A password issues a candidate token. Only a proof on this pipe can commit it.
pub(super) struct Pending {
    pub digest: [u8; 32],
    pub account: String,
    pub login: Option<Login>,
}

pub(super) struct Login {
    pub expires: i64,
    pub generation: i64,
    pub reset: i64,
}

pub(super) const SCHEMA: &str = "CREATE TABLE relay(id INTEGER PRIMARY KEY CHECK(id=1), origin TEXT NOT NULL);
         INSERT INTO relay VALUES (1, lower(hex(randomblob(16))));
         CREATE TABLE accounts(
            id TEXT PRIMARY KEY NOT NULL, name TEXT UNIQUE NOT NULL, password_hash TEXT NOT NULL
         );
         CREATE TABLE sessions(
            digest BLOB PRIMARY KEY NOT NULL, account TEXT NOT NULL REFERENCES accounts(id), expires INTEGER NOT NULL,
            device TEXT NOT NULL
         );
         CREATE TABLE attempts(bucket TEXT PRIMARY KEY NOT NULL, until INTEGER NOT NULL, count INTEGER NOT NULL);";

/// "you" is what the apps call the person at the screen, so nobody and nothing else goes by it.
pub(super) fn name_ok(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name != "you"
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

pub(super) const MAX_PASSWORD_INPUT: usize = 2048; // UTF-8 before NFC normalization

pub(super) fn normalized_password(password: &str) -> Option<zeroize::Zeroizing<String>> {
    if password.len() > MAX_PASSWORD_INPUT || password.contains(['\n', '\r', '\0']) {
        return None;
    }
    // Room for the most it can grow, so no piece of it is left behind in freed memory.
    let mut normalized = zeroize::Zeroizing::new(String::with_capacity(password.len() * 3));
    normalized.extend(password.nfc());
    (15..=128).contains(&normalized.chars().count()).then_some(normalized)
}

pub(super) fn current(db: &Connection, binding: &Binding) -> rusqlite::Result<Option<Identity>> {
    let Some(digest) = binding else { return Ok(None) };
    db.query_row(
        "SELECT a.id, a.name, s.expires FROM sessions s JOIN accounts a ON s.account=a.id
         WHERE s.digest=?1 AND s.device IS NOT NULL AND s.expires > unixepoch()
         AND NOT EXISTS(SELECT 1 FROM disabled k WHERE k.account=s.account AND k.signing=s.device)",
        [digest.as_slice()],
        |row| Ok(Identity { account: row.get(0)?, name: row.get(1)?, expires: row.get(2)? }),
    )
    .optional()
}

// Reserve before hashing, even for unknown names. Another stdio worker cannot race the limit.
pub(super) fn admit(db: &mut Connection, bucket: &str) -> rusqlite::Result<bool> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM attempts WHERE until<=unixepoch()", [])?;
    let global = if bucket.starts_with('!') { "!*" } else { "*" };
    for (key, limit) in [(global, 60), (bucket, 5)] {
        if tx.execute(
            "INSERT INTO attempts VALUES (?1,unixepoch()+60,1)
             ON CONFLICT(bucket) DO UPDATE SET count=count+1,
               until=CASE WHEN count+1=?2 AND bucket!='*' THEN unixepoch()+60 ELSE until END
             WHERE count < ?2",
            params![key, limit],
        )? == 0
        {
            return Ok(false);
        }
    }
    tx.commit()?;
    Ok(true)
}

pub(super) fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| "OS randomness unavailable")?;
    Ok(bytes)
}

pub(super) fn hash(password: &str) -> Result<String, String> {
    let salt = SaltString::encode_b64(&random::<16>()?).map_err(|_| "salt generation failed")?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| "password hashing failed".into())
}

pub(super) fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

pub(super) fn handle(db: &mut Connection, pending: &mut Option<Pending>, request: Request) -> Result<Reply, String> {
    *pending = None;
    let sql = |e: rusqlite::Error| e.to_string();
    match request {
        Request::Signup { name, password: input } if name_ok(&name) => {
            let Some(password) = normalized_password(&input) else { return Ok(Reply::Invalid) };
            if !admit(db, &format!("+{name}")).map_err(sql)? {
                return Ok(Reply::Limited);
            }
            let verifier = hash(&password)?;
            let tomb = super::ops::tombstone_digest("account", "", &name);
            let added = db
                .execute(
                    "INSERT INTO accounts(id,name,password_hash)
                     SELECT ?1,?2,?3 WHERE NOT EXISTS(SELECT 1 FROM tombstones WHERE digest=?4)
                     ON CONFLICT(name) DO NOTHING",
                    params![crate::hex(&random::<16>()?), name, verifier, tomb],
                )
                .map_err(sql)?;
            Ok(if added == 1 { Reply::Registered } else { Reply::Unauthorized })
        }
        Request::Login { name, password: input } if name_ok(&name) => {
            let Some(password) = normalized_password(&input) else { return Ok(Reply::Invalid) };
            if !admit(db, &name).map_err(sql)? {
                return Ok(Reply::Limited);
            }
            let row: Option<(String, String, i64, i64)> = db
                .query_row(
                    "SELECT id,password_hash,(SELECT coalesce(max(generation),0) FROM revocations),
                     (SELECT coalesce(max(seq),0) FROM roster_events WHERE account=accounts.id AND reset)
                     FROM accounts WHERE name=?1",
                    [&name],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
                .map_err(sql)?;
            let Some((account, verifier, generation, reset)) = row else {
                hash(&password)?;
                return Ok(Reply::Unauthorized);
            };
            if verifier.starts_with('!') {
                hash(&password)?;
                return Ok(Reply::Unauthorized);
            }
            let phc = PasswordHash::new(&verifier).map_err(|_| "invalid stored password hash")?;
            if Argon2::default().verify_password(password.as_bytes(), &phc).is_err() {
                return Ok(Reply::Unauthorized);
            }
            let token = crate::hex(&random::<32>()?);
            let key = digest(&token);
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
            tx.execute("DELETE FROM sessions WHERE expires<=unixepoch()", []).map_err(sql)?;
            tx.execute("DELETE FROM attempts WHERE bucket=?1", [&name]).map_err(sql)?;
            let expires = tx.query_row("SELECT unixepoch()+?1", [LIFETIME], |row| row.get(0)).map_err(sql)?;
            tx.commit().map_err(sql)?;
            *pending = Some(Pending {
                digest: key,
                account: account.clone(),
                login: Some(Login { expires, generation, reset }),
            });
            Ok(Reply::Session { token, user: Identity { account, name, expires } })
        }
        Request::Whoami { token } => {
            let digest = digest(&token);
            match current(db, &Some(digest)).map_err(sql)? {
                Some(user) => {
                    *pending = Some(Pending { digest, account: user.account.clone(), login: None });
                    Ok(Reply::Identity { user })
                }
                None => Ok(Reply::Unauthorized),
            }
        }
        Request::Logout { token } => {
            db.execute("DELETE FROM sessions WHERE digest=?1", [digest(&token).as_slice()]).map_err(sql)?;
            Ok(Reply::LoggedOut)
        }
        _ => Ok(Reply::Invalid),
    }
}
