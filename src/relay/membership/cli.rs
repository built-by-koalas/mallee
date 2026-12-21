use super::*;
use crate::relay::{
    Reply, Request, auth,
    client::{Session, SyncError, receive},
    open, send,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use std::{
    io::{BufRead, Write},
    path::Path,
};
use zeroize::Zeroizing;

const NO_KEY: &str = "missing relay wrapping key. Enroll this device before using thread membership";
const DENIED: &str = "thread membership change refused. Check grants, device approval and current epoch";
const MISMATCH: &str = "fingerprint mismatch. Compare the full fingerprints independently";

pub enum Membership<'a> {
    Init { org: &'a str, thread: &'a str },
    List { org: &'a str, thread: &'a str },
    Invite { org: &'a str, thread: &'a str, account: &'a str, fingerprint: &'a str },
    Accept { org: &'a str, thread: &'a str, issuer_fingerprint: &'a str },
    Rotate { org: &'a str, thread: &'a str },
    Confirm { org: &'a str, thread: &'a str },
}

impl<'a> Membership<'a> {
    pub(in crate::relay) fn parse(args: &[&'a str]) -> Option<Self> {
        match args {
            ["init", org, thread] if auth::name_ok(org) && auth::name_ok(thread) => Some(Self::Init { org, thread }),
            ["list", org, thread] if auth::name_ok(org) && auth::name_ok(thread) => Some(Self::List { org, thread }),
            ["rotate", org, thread] if auth::name_ok(org) && auth::name_ok(thread) => {
                Some(Self::Rotate { org, thread })
            }
            ["confirm", org, thread] if auth::name_ok(org) && auth::name_ok(thread) => {
                Some(Self::Confirm { org, thread })
            }
            ["invite", org, thread, account, fp]
                if auth::name_ok(org) && auth::name_ok(thread) && auth::name_ok(account) && client::hex(fp, 64) =>
            {
                Some(Self::Invite { org, thread, account, fingerprint: fp })
            }
            ["accept", org, thread, fp] if auth::name_ok(org) && auth::name_ok(thread) && client::hex(fp, 64) => {
                Some(Self::Accept { org, thread, issuer_fingerprint: fp })
            }
            _ => None,
        }
    }
}

fn ask(command: Command, input: &mut impl BufRead, out: &mut impl Write) -> Result<Reply, SyncError> {
    send(out, &Request::Membership(command))?;
    match receive(input)? {
        Reply::Unauthorized => Err(SyncError::Refused),
        Reply::Forbidden => Err(DENIED.into()),
        Reply::Invalid => Err("invalid thread membership request".into()),
        reply => Ok(reply),
    }
}

fn fetch(
    origin: &str,
    org: &str,
    thread: &str,
    me: &roster::Device,
    wrap: &keys::Secret,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<ThreadHistory, SyncError> {
    let mut history = ThreadHistory::default();
    loop {
        let after = history.epoch();
        let Reply::Membership { entry } =
            ask(Command::Read { org: org.into(), thread: thread.into(), after }, input, out)?
        else {
            return Err(INVALID.into());
        };
        let Some(entry) = entry else { return Ok(history) };
        history.apply(origin, org, thread, &entry, crate::notes::now())?;
        verify_my_envelope(&entry, me, wrap)?;
    }
}

fn pin(root: &Path, session: &Session, log: &str, history: &ThreadHistory) -> Result<(), String> {
    let name = session.copy_name(log)?;
    let mut db = open(root, &name, client::OUTBOX)?;
    let sql = |e: rusqlite::Error| e.to_string();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let last: Option<(u32, String)> = tx
        .query_row("SELECT epoch,digest FROM thread_pin WHERE log=?1", [log], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(sql)?;
    if let Some((epoch, digest)) = last
        && (epoch == 0 || history.heads.get(epoch as usize - 1) != Some(&digest))
    {
        return Err("thread membership rolled back or diverged. Preserve the database and verify the relay".into());
    }
    if !history.heads.is_empty() {
        tx.execute("INSERT OR REPLACE INTO thread_pin VALUES(?1,?2,?3)", params![log, history.epoch(), history.head()])
            .map_err(sql)?;
    }
    tx.commit().map_err(sql)
}

pub(in crate::relay) fn pin_epoch(db: &rusqlite::Connection, log: &str) -> Result<u32, String> {
    db.query_row("SELECT epoch FROM thread_pin WHERE log=?1", [log], |r| r.get::<_, u32>(0))
        .optional()
        .map_err(|e| e.to_string())?
        .filter(|e| *e > 0)
        .ok_or_else(|| {
            format!(
                "thread {log} has no verified signed membership locally; run mallee relay membership init or sync first"
            )
        })
}

pub(in crate::relay) fn sync_pin(
    session: &Session,
    root: &Path,
    log: &str,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<u32, SyncError> {
    let Some((org, thread)) = log.split_once('/') else { return Err("invalid relay log ID".into()) };
    let me = session.device_record()?;
    let wrap = session.wrap.as_ref().ok_or(NO_KEY)?;
    let history = fetch(&session.origin, org, thread, &me, wrap, input, out)?;
    if history.epoch() == 0 {
        return Err(format!(
            "thread {log} has no signed membership yet; creator must run mallee relay membership init {org} {thread}"
        )
        .into());
    }
    if !history.members.contains_key(&(me.account.clone(), me.signing.clone())) {
        return Err(DENIED.into());
    }
    pin(root, session, log, &history)?;
    Ok(history.epoch())
}

impl Session {
    pub fn membership(
        &self,
        root: &Path,
        command: Membership<'_>,
        input: &mut impl BufRead,
        out: &mut impl Write,
        display: &mut impl Write,
    ) -> Result<String, SyncError> {
        let key = self.key.as_ref().ok_or(NO_KEY)?;
        let wrap = self.wrap.as_ref().ok_or(NO_KEY)?;
        let me = self.device_record()?;
        let now = crate::notes::now();
        match command {
            Membership::Init { org, thread } => {
                let log = format!("{org}/{thread}");
                let mut history = fetch(&self.origin, org, thread, &me, wrap, input, out)?;
                pin(root, self, &log, &history)?;
                if !history.heads.is_empty() {
                    return Err("thread membership already initialized".into());
                }
                let thread_key = Zeroizing::new(auth::random()?);
                let members = vec![me.clone()];
                let (key_commit, envelopes) = seal_for(&self.origin, org, thread, "", 1, &members, &thread_key)
                    .ok_or("cannot seal thread key")?;
                let change = Change {
                    origin: self.origin.clone(),
                    org: org.into(),
                    thread: thread.into(),
                    previous: String::new(),
                    epoch: 1,
                    signer: me.signing.clone(),
                    at: now,
                    action: Action::Init { creator: me.clone() },
                    members,
                    key_commit,
                    envelopes,
                };
                let entry = Box::new(Entry::signed(change, key));
                history.apply(&self.origin, org, thread, &entry, now)?;
                verify_my_envelope(&entry, &me, wrap)?;
                if !matches!(
                    ask(Command::Commit { org: org.into(), thread: thread.into(), entry }, input, out)?,
                    Reply::Changed
                ) {
                    return Err(DENIED.into());
                }
                pin(root, self, &log, &history)?;
                Ok(format!("thread membership epoch {}  {}", history.epoch(), history.head()))
            }
            Membership::List { org, thread } => {
                let log = format!("{org}/{thread}");
                let history = fetch(&self.origin, org, thread, &me, wrap, input, out)?;
                pin(root, self, &log, &history)?;
                let Reply::ThreadState { frozen, pending, .. } =
                    ask(Command::State { org: org.into(), thread: thread.into() }, input, out)?
                else {
                    return Err(INVALID.into());
                };
                for m in history.members.values() {
                    send(
                        display,
                        &serde_json::json!({
                            "kind": "member",
                            "account": m.account,
                            "signing": m.signing,
                            "fingerprint": m.fingerprint(),
                            "current": *m == me,
                        }),
                    )?;
                }
                for p in pending {
                    send(
                        display,
                        &serde_json::json!({
                            "kind": "invite",
                            "account": p.account,
                            "signing": p.signing,
                            "fingerprint": p.fingerprint,
                            "accepted": p.accepted,
                            "expires": p.expires,
                        }),
                    )?;
                }
                send(
                    display,
                    &serde_json::json!({
                        "kind": "summary",
                        "epoch": history.epoch(),
                        "head": history.head(),
                        "frozen": frozen,
                        "creator": history.creator.as_ref().map(|c| c.fingerprint()),
                    }),
                )?;
                Ok(String::new())
            }
            Membership::Invite { org, thread, account, fingerprint } => {
                let log = format!("{org}/{thread}");
                let history = fetch(&self.origin, org, thread, &me, wrap, input, out)?;
                if history.heads.is_empty() {
                    return Err("thread membership not initialized".into());
                }
                pin(root, self, &log, &history)?;
                let Reply::MemberDevice { device: target } = ask(
                    Command::LookupDevice {
                        org: org.into(),
                        thread: thread.into(),
                        account: account.into(),
                        fingerprint: fingerprint.into(),
                    },
                    input,
                    out,
                )?
                else {
                    return Err(DENIED.into());
                };
                if target.origin != self.origin || target.fingerprint() != fingerprint {
                    return Err(MISMATCH.into());
                }
                let invite = SignedInvite::sign(
                    Invite {
                        origin: self.origin.clone(),
                        org: org.into(),
                        thread: thread.into(),
                        previous: history.head().to_owned(),
                        epoch: history.epoch(),
                        issuer: me.clone(),
                        target,
                        expires: now + INVITE_TTL,
                    },
                    key,
                );
                if !matches!(
                    ask(
                        Command::Invite { org: org.into(), thread: thread.into(), invite: Box::new(invite) },
                        input,
                        out,
                    )?,
                    Reply::Changed
                ) {
                    return Err(DENIED.into());
                }
                Ok(format!("compare issuer fingerprint on the invited device: {}", me.fingerprint()))
            }
            Membership::Accept { org, thread, issuer_fingerprint } => {
                let Reply::Invite { invite } =
                    ask(Command::LookupInvite { org: org.into(), thread: thread.into() }, input, out)?
                else {
                    return Err(DENIED.into());
                };
                if !invite.valid(&self.origin, org, thread)
                    || invite.invite.target != me
                    || invite.invite.issuer.fingerprint() != issuer_fingerprint
                {
                    return Err(MISMATCH.into());
                }
                if invite.invite.expires <= now {
                    return Err("thread invitation has expired".into());
                }
                let digest = invite.digest();
                let Reply::Challenge { sealed } = ask(
                    Command::AcceptChallenge { org: org.into(), thread: thread.into(), invite_digest: digest.clone() },
                    input,
                    out,
                )?
                else {
                    return Err(DENIED.into());
                };
                let ctx = accept_context(&self.origin, org, thread, &digest, &me);
                let secret = sealed.open(wrap, &ctx).ok_or(DENIED)?;
                let answer = B64.encode(&secret[..]);
                let signed = SignedAcceptance::sign(*invite, now, key);
                if !matches!(
                    ask(
                        Command::Accept {
                            org: org.into(),
                            thread: thread.into(),
                            acceptance: Box::new(signed.acceptance),
                            signature: signed.signature,
                            answer,
                        },
                        input,
                        out,
                    )?,
                    Reply::Changed
                ) {
                    return Err(DENIED.into());
                }
                Ok("invitation accepted; ask a current participant to run mallee relay membership rotate".into())
            }
            Membership::Rotate { org, thread } => {
                let log = format!("{org}/{thread}");
                let mut history = fetch(&self.origin, org, thread, &me, wrap, input, out)?;
                if history.heads.is_empty() {
                    return Err("thread membership not initialized".into());
                }
                pin(root, self, &log, &history)?;
                let Reply::ThreadState { surviving, accepted, .. } =
                    ask(Command::State { org: org.into(), thread: thread.into() }, input, out)?
                else {
                    return Err(INVALID.into());
                };
                let surviving_set: BTreeSet<(String, String)> = surviving.into_iter().collect();
                // Take surviving devices strictly from the previously signed epoch, never mutable server keys.
                let removed: Vec<String> = history
                    .members
                    .iter()
                    .filter(|(k, _)| !surviving_set.contains(*k))
                    .map(|(_, v)| v.fingerprint())
                    .collect();
                let mut next_members: BTreeMap<(String, String), roster::Device> = history
                    .members
                    .iter()
                    .filter(|(k, _)| surviving_set.contains(*k))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if !next_members.contains_key(&(me.account.clone(), me.signing.clone())) {
                    return Err(DENIED.into());
                }
                let mut joins = Vec::new();
                for acc in accepted {
                    if !acc.valid(&self.origin, org, thread)
                        || acc.invite.invite.previous != history.head()
                        || acc.invite.invite.epoch != history.epoch()
                    {
                        return Err(INVALID.into());
                    }
                    let issuer = &acc.invite.invite.issuer;
                    let ikey = (issuer.account.clone(), issuer.signing.clone());
                    if !surviving_set.contains(&ikey) || history.members.get(&ikey) != Some(issuer) {
                        return Err(INVALID.into());
                    }
                    let target = acc.acceptance.target.clone();
                    let tkey = (target.account.clone(), target.signing.clone());
                    if next_members.contains_key(&tkey) {
                        continue;
                    }
                    next_members.insert(tkey, target);
                    joins.push(acc);
                }
                let members: Vec<roster::Device> = next_members.into_values().collect();
                if members.len() > MAX_MEMBERS {
                    return Err(format!("thread membership exceeds maximum of {MAX_MEMBERS} devices").into());
                }
                let next_epoch = history.epoch().checked_add(1).ok_or(INVALID)?;
                let thread_key = Zeroizing::new(auth::random()?);
                let (key_commit, envelopes) =
                    seal_for(&self.origin, org, thread, history.head(), next_epoch, &members, &thread_key)
                        .ok_or("cannot seal thread key")?;
                let change = Change {
                    origin: self.origin.clone(),
                    org: org.into(),
                    thread: thread.into(),
                    previous: history.head().to_owned(),
                    epoch: next_epoch,
                    signer: me.signing.clone(),
                    at: now.max(history.latest),
                    action: Action::Rotate { joins },
                    members,
                    key_commit,
                    envelopes,
                };
                let entry = Box::new(Entry::signed(change, key));
                history.apply(&self.origin, org, thread, &entry, now)?;
                verify_my_envelope(&entry, &me, wrap)?;
                if !matches!(
                    ask(Command::Commit { org: org.into(), thread: thread.into(), entry }, input, out)?,
                    Reply::Changed
                ) {
                    return Err(DENIED.into());
                }
                pin(root, self, &log, &history)?;
                let suffix = if removed.is_empty() {
                    String::new()
                } else {
                    format!("  removed={}", removed.join(","))
                };
                Ok(format!("thread membership epoch {}  {}{suffix}", history.epoch(), history.head()))
            }
            Membership::Confirm { org, thread } => {
                let log = format!("{org}/{thread}");
                let name = self.copy_name(&log)?;
                let prior = {
                    let db = open(root, &name, client::OUTBOX)?;
                    db.query_row("SELECT epoch FROM thread_pin WHERE log=?1", [&log], |r| r.get::<_, u32>(0))
                        .optional()
                        .map_err(|e| e.to_string())?
                };
                let epoch = sync_pin(self, root, &log, input, out)?;
                if prior != Some(epoch) {
                    return Err(format!(
                        "thread audience changed (epoch {} -> {epoch}); inspect with mallee relay membership list {org} {thread} before confirming",
                        prior.unwrap_or(0)
                    )
                    .into());
                }
                let mut db = open(root, &name, client::OUTBOX)?;
                let sql = |e: rusqlite::Error| e.to_string();
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
                let updated = tx
                    .execute("UPDATE thread_outbox SET epoch=?2 WHERE log=?1 AND epoch<>?2", params![log, epoch])
                    .map_err(sql)?;
                tx.commit().map_err(sql)?;
                Ok(format!("confirmed {updated} held draft(s) for {log} at epoch {epoch}"))
            }
        }
    }
}
