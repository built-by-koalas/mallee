use super::*;
use crate::relay::{Reply, auth, org};
use argon2::{Argon2, PasswordHash, PasswordVerifier};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::relay) enum Command {
    Read { after: u32 },
    Lookup { fingerprint: String },
    Challenge { device: Device },
    Request { claim: Claim, answer: String },
    Commit { entry: Box<Entry>, answer: String, password: Option<Zeroizing<String>> },
    Recover { account: String, device: String, proof: String, device_proof: String },
    Reset { entry: Box<Entry>, password: Zeroizing<String> },
}

pub(in crate::relay) enum Pending {
    Challenge { device: Device, secret: keys::Secret, until: i64, binding: auth::Binding },
    Recovery { account: String, device: String, head: String, until: i64 },
}

fn sql(e: rusqlite::Error) -> String {
    e.to_string()
}

fn history(db: &Connection, origin: &str, account: &str) -> Result<History, String> {
    let mut result = History::default();
    let mut stmt = db.prepare("SELECT entry,digest FROM roster_events WHERE account=?1 ORDER BY seq").map_err(sql)?;
    let rows = stmt.query_map([account], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(sql)?;
    for row in rows {
        let (data, digest) = row.map_err(sql)?;
        let entry = serde_json::from_str(&data).map_err(|_| INVALID)?;
        result.apply(origin, account, &entry, crate::notes::now())?;
        if result.head() != digest {
            return Err(INVALID.into());
        }
    }
    Ok(result)
}

// Invalid public requests must not spend the account's Argon2 budget. The signed
// history and the exact predecessor are checked again in the write transaction.
fn verifier(db: &Connection, account: &str) -> Result<String, String> {
    db.query_row(
        "SELECT json_extract(entry,'$.change.action.backup') FROM roster_events
         WHERE account=?1 AND json_extract(entry,'$.change.action.backup') IS NOT NULL ORDER BY seq DESC LIMIT 1",
        [account],
        |r| r.get(0),
    )
    .optional()
    .map(|v| v.unwrap_or_default())
    .map_err(sql)
}

fn password_ok(db: &mut Connection, account: &str, password: &str) -> Result<bool, String> {
    let Some(password) = auth::normalized_password(password) else { return Ok(false) };
    let verifier: String =
        db.query_row("SELECT password_hash FROM accounts WHERE id=?1", [account], |r| r.get(0)).map_err(sql)?;
    if verifier.starts_with('!') {
        return Ok(false);
    }
    let hash = PasswordHash::new(&verifier).map_err(|_| "invalid stored verifier")?;
    Ok(Argon2::default().verify_password(password.as_bytes(), &hash).is_ok())
}

pub(in crate::relay) fn handle(
    db: &mut Connection,
    origin: &str,
    nonce: &str,
    binding: &auth::Binding,
    pending: &mut Option<Pending>,
    command: Command,
) -> Result<Reply, String> {
    let prior = pending.take();
    let now = crate::notes::now();
    match command {
        Command::Recover { account, device, proof, device_proof } => {
            if !client::hex(&account, 32) {
                return Ok(Reply::Invalid);
            }
            if !keys::verify(&device, "mallee-recovery-device-v1", &(origin, &account, &device, nonce), &device_proof)
                || !keys::verify(
                    &verifier(db, &account)?,
                    "mallee-recovery-start-v1",
                    &(origin, &account, &device, nonce),
                    &proof,
                )
            {
                return Ok(Reply::Unauthorized);
            }
            let chain = history(db, origin, &account)?;
            if !chain.active.get(&device).is_some_and(|c| c.expires > now) {
                return Ok(Reply::Unauthorized);
            }
            let previous = chain.head().to_owned();
            *pending = Some(Pending::Recovery { account, device, head: previous.clone(), until: now + 900 });
            return Ok(Reply::Recovery { previous });
        }
        Command::Reset { entry, password } => {
            let Some(Pending::Recovery { account, device, head, until }) = prior else {
                return Ok(Reply::Unauthorized);
            };
            let Some(password) = auth::normalized_password(&password) else { return Ok(Reply::Invalid) };
            if until <= now
                || account != entry.change.account
                || device != entry.change.signer
                || head != entry.change.previous
                || !matches!(&entry.change.action, Action::Reset { challenge,.. } if challenge==nonce)
            {
                return Ok(Reply::Unauthorized);
            }
            if !auth::admit(db, &format!("!{account}")).map_err(sql)? {
                return Ok(Reply::Limited);
            }
            let hash = auth::hash(&password)?;
            return commit(db, origin, None, &entry, Some(&hash));
        }
        _ => {}
    }
    let id = if let (Command::Read { .. }, Some(Pending::Recovery { account, until, .. })) = (&command, &prior) {
        if *until <= now {
            return Ok(Reply::Unauthorized);
        }
        account.clone()
    } else {
        let Some(user) = auth::current(db, binding).map_err(sql)? else { return Ok(Reply::Unauthorized) };
        user.account
    };
    if let Command::Read { after } = command {
        if matches!(prior, Some(Pending::Recovery { .. })) {
            *pending = prior;
        }
        let row: Option<String> = db
            .query_row("SELECT entry FROM roster_events WHERE account=?1 AND seq=?2+1", params![id, after], |r| {
                r.get(0)
            })
            .optional()
            .map_err(sql)?;
        return Ok(Reply::Roster { entry: row.map(|s| serde_json::from_str(&s)).transpose().map_err(|_| INVALID)? });
    }
    let Some(digest) = binding else { return Ok(Reply::Unauthorized) };
    let Some(signer) = db
        .query_row("SELECT device FROM sessions WHERE digest=?1", [digest.as_slice()], |r| r.get::<_, String>(0))
        .optional()
        .map_err(sql)?
    else {
        return Ok(Reply::Unauthorized);
    };
    match command {
        Command::Lookup { fingerprint } => {
            let record: Option<String> = db
                .query_row(
                    "SELECT claim FROM device_requests WHERE account=?1 AND fingerprint=?2 AND until>unixepoch()",
                    params![id, fingerprint],
                    |r| r.get(0),
                )
                .optional()
                .map_err(sql)?;
            let Some(record) = record else { return Ok(Reply::Forbidden) };
            Ok(Reply::Candidate { claim: serde_json::from_str(&record).map_err(|_| INVALID)? })
        }
        Command::Challenge { device }
            if device.origin == origin && device.account == id && device.signing == signer =>
        {
            let secret = Zeroizing::new(auth::random()?);
            let Some(sealed) = keys::Envelope::seal(&device.wrapping, &device.context(), &secret) else {
                return Ok(Reply::Invalid);
            };
            *pending = Some(Pending::Challenge { device, secret, until: now + SKEW, binding: *binding });
            Ok(Reply::Challenge { sealed })
        }
        Command::Request { .. } | Command::Commit { .. } => {
            let Some(Pending::Challenge { device, secret, until, binding: issued }) = prior else {
                return Ok(Reply::Forbidden);
            };
            let answer = match &command {
                Command::Request { answer, .. } | Command::Commit { answer, .. } => answer,
                _ => unreachable!(),
            };
            if issued != *binding || until <= now || B64.encode(&secret[..]) != *answer {
                return Ok(Reply::Forbidden);
            }
            if let Command::Request { claim, .. } = command {
                if claim.device != device || !claim.valid(origin, &id, now) {
                    return Ok(Reply::Forbidden);
                }
                let body = serde_json::to_string(&claim).map_err(|_| INVALID)?;
                let changed = db
                    .execute(
                        "INSERT INTO device_requests SELECT ?1,?2,?3,unixepoch()+900
                     WHERE EXISTS(SELECT 1 FROM roster_events WHERE account=?1)
                     AND EXISTS(SELECT 1 FROM sessions WHERE digest=?6 AND account=?1 AND device=?4 AND expires>unixepoch())
                     AND NOT EXISTS(SELECT 1 FROM device_keys WHERE signing=?4 OR wrapping=?5)
                     ON CONFLICT(account,fingerprint) DO UPDATE SET claim=excluded.claim,until=excluded.until",
                        params![id, device.fingerprint(), body, signer, device.wrapping,digest.as_slice()],
                    )
                    .map_err(sql)?;
                return Ok(if changed == 1 { Reply::Changed { still: Vec::new() } } else { Reply::Forbidden });
            }
            let Command::Commit { entry, password, .. } = command else { unreachable!() };
            let change = &entry.change;
            if change.signer != signer || change.account != id || matches!(change.action, Action::Reset { .. }) {
                return Ok(Reply::Forbidden);
            }
            let proved = match &change.action {
                Action::Init { claim, .. } | Action::Replace { claim, .. } | Action::Renew { claim } => {
                    claim.device == device
                }
                _ => db
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM trusted WHERE account=?1 AND signing=?2 AND wrapping=?3)",
                        params![id, signer, device.wrapping],
                        |r| r.get::<_, bool>(0),
                    )
                    .map_err(sql)?,
            };
            if !proved {
                return Ok(Reply::Forbidden);
            }
            if matches!(change.action, Action::Replace { .. } | Action::Backup { .. }) {
                let Some(password) = password else { return Ok(Reply::Forbidden) };
                let Some(proof) = &entry.recovery else { return Ok(Reply::Forbidden) };
                if !keys::verify(&verifier(db, &id)?, RECOVERY, change, proof) {
                    return Ok(Reply::Forbidden);
                }
                if !auth::admit(db, &format!("!p{id}")).map_err(sql)? {
                    return Ok(Reply::Limited);
                }
                if !password_ok(db, &id, &password)? {
                    return Ok(Reply::Forbidden);
                }
            }
            commit(db, origin, *binding, &entry, None)
        }
        _ => Ok(Reply::Invalid),
    }
}

fn commit(
    db: &mut Connection,
    origin: &str,
    binding: auth::Binding,
    entry: &Entry,
    password_hash: Option<&str>,
) -> Result<Reply, String> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let Change { account, signer, action, at, .. } = &entry.change;
    if password_hash.is_none() && !auth::current(&tx, &binding).map_err(sql)?.is_some_and(|s| s.account == *account) {
        return Ok(Reply::Unauthorized);
    }
    let now = crate::notes::now();
    let mut chain = history(&tx, origin, account)?;
    if at.abs_diff(now) > SKEW as u64 || chain.apply(origin, account, entry, now).is_err() {
        return Ok(Reply::Forbidden);
    }
    if !matches!(action, Action::Init { .. } | Action::Replace { .. })
        && !tx
            .query_row("SELECT EXISTS(SELECT 1 FROM trusted WHERE account=?1 AND signing=?2)", [account, signer], |r| {
                r.get::<_, bool>(0)
            })
            .map_err(sql)?
    {
        return Ok(Reply::Forbidden);
    }
    if matches!(action, Action::Init { .. }) {
        // A password-only login cannot claim an existing privileged account on upgrade.
        let blocked: bool = tx
            .query_row(
                "WITH approved AS (SELECT d.device, m.role FROM devices d JOIN members m USING(org,account)
                                   WHERE d.account=?1 AND d.approved=1)
             SELECT CASE
                 WHEN EXISTS(SELECT 1 FROM members WHERE account=?1 AND role='owner') THEN
                     NOT EXISTS(SELECT 1 FROM approved WHERE device=?2 AND role='owner')
                 WHEN EXISTS(SELECT 1 FROM approved WHERE role='admin') THEN
                     NOT EXISTS(SELECT 1 FROM approved WHERE device=?2 AND role='admin')
                 ELSE EXISTS(SELECT 1 FROM approved) AND NOT EXISTS(SELECT 1 FROM approved WHERE device=?2)
             END",
                [account, signer],
                |r| r.get(0),
            )
            .map_err(sql)?;
        if blocked {
            return Ok(Reply::Forbidden);
        }
    }
    if let Action::Add { claim } = action {
        let body = serde_json::to_string(claim).map_err(|_| INVALID)?;
        if tx
            .execute(
                "DELETE FROM device_requests WHERE account=?1 AND fingerprint=?2 AND claim=?3 AND until>unixepoch()",
                params![account, claim.device.fingerprint(), body],
            )
            .map_err(sql)?
            != 1
        {
            return Ok(Reply::Forbidden);
        }
        // Newly cross-signed devices must obtain fresh org approval rather than inheriting pre-upgrade rows.
        tx.execute("DELETE FROM devices WHERE account=?1 AND device=?2", [account, &claim.device.signing])
            .map_err(sql)?;
    }
    if let Action::Add { claim }
    | Action::Init { claim, .. }
    | Action::Replace { claim, .. }
    | Action::Renew { claim } = action
    {
        if !claim.valid(origin, account, now) {
            return Ok(Reply::Forbidden);
        }
        let d = &claim.device;
        let sql_text = if matches!(action, Action::Renew { .. }) {
            "UPDATE device_keys SET expires=?4 WHERE account=?1 AND signing=?2 AND wrapping=?3 AND NOT retired AND expires>unixepoch()"
        } else {
            "INSERT INTO device_keys(account,signing,wrapping,expires) VALUES(?1,?2,?3,?4) ON CONFLICT DO NOTHING"
        };
        if tx.execute(sql_text, params![account, d.signing, d.wrapping, claim.expires]).map_err(sql)? != 1 {
            return Ok(Reply::Forbidden);
        }
    }
    if let Action::Retire { lost } | Action::Replace { lost, .. } = action
        && !retire(&tx, account, signer, lost, &binding, action.recovery()).map_err(sql)?
    {
        return Ok(Reply::Forbidden);
    }
    if let Some(verifier) = password_hash {
        tx.execute("UPDATE accounts SET password_hash=?2 WHERE id=?1", [account, verifier]).map_err(sql)?;
    }
    if action.recovery() {
        tx.execute("DELETE FROM sessions WHERE account=?1", [account]).map_err(sql)?;
        tx.execute("DELETE FROM device_requests WHERE account=?1", [account]).map_err(sql)?;
    }
    let body = serde_json::to_string(entry).map_err(|_| INVALID)?;
    tx.execute(
        "INSERT INTO roster_events VALUES(?1,?2,?3,?4,?5)",
        params![account, chain.heads.len() as i64, chain.head(), body, action.recovery()],
    )
    .map_err(sql)?;
    tx.commit().map_err(sql)?;
    Ok(Reply::Changed { still: Vec::new() })
}

fn retire(
    db: &Connection,
    account: &str,
    signer: &str,
    lost: &str,
    binding: &auth::Binding,
    recovery: bool,
) -> rusqlite::Result<bool> {
    let Some(digest) = binding else { return Ok(false) };
    if recovery {
        // A recovered device must never inherit pre-upgrade org approvals or bypass recovery restrictions.
        db.execute("DELETE FROM devices WHERE account=?1 AND device=?2", [account, signer])?;
    }
    let query = "SELECT d.org,m.role,a.name FROM devices d JOIN members m USING(org,account)
                 JOIN accounts a ON a.id=d.account WHERE d.account=?1 AND d.device=?2 AND d.approved=1";
    let affected = db
        .prepare(query)?
        .query_map([account, lost], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, org::Role>(1)?, r.get::<_, String>(2)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (org, role, name) in affected {
        let mut restored = None;
        if role == org::Role::Owner
            && !db.query_row(
                "SELECT EXISTS(SELECT 1 FROM full_eligible WHERE org=?1 AND digest=?2)",
                params![org, digest.as_slice()],
                |r| r.get::<_, bool>(0),
            )?
        {
            if !recovery
                || db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM revoked WHERE org=?1 AND digest=?2)",
                    params![org, digest.as_slice()],
                    |r| r.get::<_, bool>(0),
                )?
            {
                return Ok(false);
            }
            // When a different owner is present they can verify the new key normally.
            let coowner: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM full_eligible WHERE org=?1 AND role='owner' AND account<>?2)",
                [&org, account],
                |r| r.get(0),
            )?;
            // Request independent approval even with a co-owner present. A third
            // device of this account must not be able to approve its own recovery.
            db.execute("INSERT INTO devices VALUES(?1,?2,?3,?4)", params![org, account, signer, !coowner])?;
            db.execute("INSERT INTO recovery_owners VALUES(?1,?2,?3)", [&org, account, signer])?;
            restored = Some(signer.to_owned());
        }
        org::audit(
            db,
            &org,
            account,
            signer,
            &org::Action::Retired { account: name, device: lost.to_owned(), replacement: restored },
        )?;
    }
    db.execute("DELETE FROM devices WHERE account=?1 AND device=?2", [account, lost])?;
    db.execute("DELETE FROM sessions WHERE account=?1 AND device=?2", [account, lost])?;
    let retired = db
        .execute("UPDATE device_keys SET retired=1 WHERE account=?1 AND signing=?2 AND retired=0", [account, lost])?
        == 1;
    if retired {
        crate::relay::membership::prune(db, None, account, signer)?;
    }
    Ok(retired)
}
