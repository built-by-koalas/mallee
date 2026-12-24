use super::*;
use crate::relay::{Reply, auth, org};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::relay) enum Command {
    Read { org: String, thread: String, after: u32 },
    LookupDevice { org: String, thread: String, account: String, fingerprint: String },
    Invite { org: String, thread: String, invite: Box<SignedInvite> },
    LookupInvite { org: String, thread: String },
    AcceptChallenge { org: String, thread: String, invite_digest: String },
    Accept { org: String, thread: String, acceptance: Box<Acceptance>, signature: String, answer: String },
    State { org: String, thread: String },
    Commit { org: String, thread: String, entry: Box<Entry> },
}

pub(in crate::relay) enum Pending {
    Accept {
        org: String,
        thread: String,
        invite_digest: String,
        target: roster::Device,
        secret: keys::Secret,
        until: i64,
        binding: auth::Binding,
    },
}

fn sql(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Immediately freeze affected threads and sever any device that lost eligibility or its last route.
pub(in crate::relay) fn prune(
    db: &Connection,
    trigger_org: Option<&str>,
    actor: &str,
    actor_device: &str,
) -> rusqlite::Result<()> {
    let severed: Vec<(String, String, String, String, String)> = {
        let mut stmt = db.prepare(
            "SELECT tm.org, tm.thread, tm.account, a.name, tm.device
             FROM thread_members tm
             JOIN accounts a ON a.id=tm.account
             WHERE NOT EXISTS(
                 SELECT 1 FROM eligible_thread_devices e
                 WHERE e.org=tm.org AND e.thread=tm.thread AND e.account=tm.account AND e.device=tm.device
             )
             ORDER BY tm.org, tm.thread, a.name, tm.device",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    db.execute(
        "UPDATE threads SET frozen=1 WHERE EXISTS(
             SELECT 1 FROM thread_members tm
             WHERE tm.org=threads.org AND tm.thread=threads.name
             AND NOT EXISTS(
                 SELECT 1 FROM eligible_thread_devices e
                 WHERE e.org=tm.org AND e.thread=tm.thread AND e.account=tm.account AND e.device=tm.device
             )
         )",
        [],
    )?;
    db.execute(
        "DELETE FROM thread_members WHERE NOT EXISTS(
             SELECT 1 FROM eligible_thread_devices e
             WHERE e.org=thread_members.org AND e.thread=thread_members.thread
             AND e.account=thread_members.account AND e.device=thread_members.device
         )",
        [],
    )?;
    db.execute(
        "DELETE FROM thread_invites WHERE until<=unixepoch()
         OR NOT EXISTS(
             SELECT 1 FROM eligible_thread_devices e
             WHERE e.org=thread_invites.org AND e.thread=thread_invites.thread
             AND e.account=thread_invites.target_account AND e.device=thread_invites.target_device
         )
         OR NOT EXISTS(
             SELECT 1 FROM thread_members im
             WHERE im.org=thread_invites.org AND im.thread=thread_invites.thread
             AND im.account=thread_invites.issuer_account AND im.device=thread_invites.issuer_device
         )",
        [],
    )?;
    for (org, thread, account_id, account_name, device) in severed {
        let same_context = match trigger_org {
            Some(t) => t == org,
            None => account_id == actor,
        };
        let (audit_actor, audit_device) =
            if same_context { (actor, actor_device) } else { (account_id.as_str(), device.as_str()) };
        org::audit(
            db,
            &org,
            audit_actor,
            audit_device,
            &org::Action::MembershipSevered { thread, account: account_name, device: device.clone() },
        )?;
    }
    Ok(())
}

/// Check both org eligibility (`org::denied`) and signed thread membership.
/// For appends (`epoch: Some(e)`), require an unfrozen thread at exact epoch `e` with no expired/ineligible member.
pub(in crate::relay) fn denied(
    db: &Connection,
    binding: &auth::Binding,
    log: &str,
    append_epoch: Option<u32>,
) -> rusqlite::Result<Option<Reply>> {
    if let Some(reply) = org::denied(db, binding, log)? {
        return Ok(Some(reply));
    }
    let Some(digest) = binding else { return Ok(Some(Reply::Unauthorized)) };
    let Some((org, thread)) = log.split_once('/') else { return Ok(Some(Reply::Invalid)) };
    let row: Option<(bool, i64, bool, bool)> = db
        .query_row(
            "SELECT t.frozen,
                    coalesce((SELECT max(epoch) FROM thread_membership_events WHERE org=t.org AND thread=t.name), 0),
                    EXISTS(SELECT 1 FROM sessions s JOIN thread_members tm
                           ON tm.org=t.org AND tm.thread=t.name AND tm.account=s.account AND tm.device=s.device
                           WHERE s.digest=?3),
                    EXISTS(SELECT 1 FROM thread_members tm
                           WHERE tm.org=t.org AND tm.thread=t.name
                           AND NOT EXISTS(SELECT 1 FROM eligible_thread_devices e
                                          WHERE e.org=tm.org AND e.thread=tm.thread
                                          AND e.account=tm.account AND e.device=tm.device))
             FROM threads t WHERE t.org=?1 AND t.name=?2",
            params![org, thread, digest.as_slice()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let member = row.filter(|&(_, epoch, is_member, _)| epoch > 0 && is_member);
    let Some((frozen, current_epoch, _, has_ineligible)) = member else {
        // Signed out since the first check: that is why, not a removal from the thread.
        return Ok(org::denied(db, binding, log)?.or(Some(Reply::Forbidden)));
    };
    if let Some(epoch) = append_epoch
        && (frozen || has_ineligible || i64::from(epoch) != current_epoch)
    {
        return Ok(Some(Reply::Forbidden));
    }
    Ok(None)
}

fn history(db: &Connection, origin: &str, org: &str, thread: &str) -> Result<ThreadHistory, String> {
    let mut h = ThreadHistory::default();
    let mut stmt = db
        .prepare("SELECT entry,digest FROM thread_membership_events WHERE org=?1 AND thread=?2 ORDER BY epoch")
        .map_err(sql)?;
    let rows = stmt.query_map([org, thread], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(sql)?;
    let now = crate::notes::now();
    for row in rows {
        let (data, digest) = row.map_err(sql)?;
        let entry: Entry = serde_json::from_str(&data).map_err(|_| INVALID)?;
        h.apply(origin, org, thread, &entry, now)?;
        if h.head() != digest {
            return Err(INVALID.into());
        }
    }
    Ok(h)
}

fn caller_device(
    db: &Connection,
    origin: &str,
    org: &str,
    thread: &str,
    binding: &auth::Binding,
) -> Result<Option<roster::Device>, String> {
    let Some(digest) = binding else { return Ok(None) };
    db.query_row(
        "SELECT s.account, s.device, k.wrapping
         FROM full_eligible e
         JOIN sessions s ON s.digest=e.digest
         JOIN audience a ON a.org=e.org AND a.account=e.account
         JOIN trusted k ON k.account=s.account AND k.signing=s.device
         WHERE e.digest=?1 AND e.org=?2 AND a.thread=?3",
        params![digest.as_slice(), org, thread],
        |r| {
            Ok(roster::Device {
                origin: origin.to_owned(),
                account: r.get(0)?,
                signing: r.get(1)?,
                wrapping: r.get(2)?,
            })
        },
    )
    .optional()
    .map_err(sql)
}

fn is_thread_member(db: &Connection, org: &str, thread: &str, dev: &roster::Device) -> Result<bool, String> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM thread_members WHERE org=?1 AND thread=?2 AND account=?3 AND device=?4)",
        params![org, thread, dev.account, dev.signing],
        |r| r.get(0),
    )
    .map_err(sql)
}

fn session_actor(db: &Connection, binding: &auth::Binding) -> Result<Option<(String, String)>, String> {
    let Some(digest) = binding else { return Ok(None) };
    db.query_row("SELECT account, device FROM sessions WHERE digest=?1", [digest.as_slice()], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })
    .optional()
    .map_err(sql)
}

fn account_name(db: &Connection, id: &str) -> Result<String, String> {
    db.query_row("SELECT name FROM accounts WHERE id=?1", [id], |r| r.get(0)).map_err(sql)
}

pub(in crate::relay) fn handle(
    db: &mut Connection,
    origin: &str,
    binding: &auth::Binding,
    pending: &mut Option<Pending>,
    command: Command,
) -> Result<Reply, String> {
    let prior = pending.take();
    let Some(_) = auth::current(db, binding).map_err(sql)? else { return Ok(Reply::Unauthorized) };
    let Some((actor_account, actor_device)) = session_actor(db, binding)? else { return Ok(Reply::Unauthorized) };
    let now = crate::notes::now();
    match command {
        Command::Read { org, thread, after } => {
            if !auth::name_ok(&org) || !auth::name_ok(&thread) {
                return Ok(Reply::Invalid);
            }
            let Some(me) = caller_device(db, origin, &org, &thread, binding)? else {
                return Ok(Reply::Forbidden);
            };
            let current_epoch: i64 = db
                .query_row(
                    "SELECT coalesce(max(epoch),0) FROM thread_membership_events WHERE org=?1 AND thread=?2",
                    [&org, &thread],
                    |r| r.get(0),
                )
                .map_err(sql)?;
            // Only current signed members (or an eligible creator before epoch 1) can read the thread roster.
            if current_epoch > 0 && !is_thread_member(db, &org, &thread, &me)? {
                return Ok(Reply::Forbidden);
            }
            let row: Option<String> = db
                .query_row(
                    "SELECT entry FROM thread_membership_events WHERE org=?1 AND thread=?2 AND epoch=?3+1",
                    params![org, thread, after],
                    |r| r.get(0),
                )
                .optional()
                .map_err(sql)?;
            Ok(Reply::Membership { entry: row.map(|s| serde_json::from_str(&s)).transpose().map_err(|_| INVALID)? })
        }
        Command::LookupDevice { org, thread, account, fingerprint } => {
            if !auth::name_ok(&org)
                || !auth::name_ok(&thread)
                || !auth::name_ok(&account)
                || !client::hex(&fingerprint, 64)
            {
                return Ok(Reply::Invalid);
            }
            let Some(me) = caller_device(db, origin, &org, &thread, binding)? else {
                return Ok(Reply::Forbidden);
            };
            if !is_thread_member(db, &org, &thread, &me)? {
                return Ok(Reply::Forbidden);
            }
            let mut stmt = db
                .prepare(
                    "SELECT e.account, e.device, e.wrapping
                     FROM eligible_thread_devices e JOIN accounts a ON a.id=e.account
                     WHERE e.org=?1 AND e.thread=?2 AND a.name=?3",
                )
                .map_err(sql)?;
            let rows = stmt
                .query_map(params![org, thread, account], |r| {
                    Ok(roster::Device {
                        origin: origin.to_owned(),
                        account: r.get(0)?,
                        signing: r.get(1)?,
                        wrapping: r.get(2)?,
                    })
                })
                .map_err(sql)?;
            for row in rows {
                let dev = row.map_err(sql)?;
                if dev.fingerprint() == fingerprint {
                    return Ok(Reply::MemberDevice { device: dev });
                }
            }
            Ok(Reply::Forbidden)
        }
        Command::Invite { org, thread, invite } => {
            if !auth::name_ok(&org) || !auth::name_ok(&thread) {
                return Ok(Reply::Invalid);
            }
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
            if tx
                .query_row("SELECT EXISTS(SELECT 1 FROM archived_orgs WHERE org=?1)", [&org], |r| r.get::<_, bool>(0))
                .map_err(sql)?
            {
                return Ok(Reply::Forbidden);
            }
            prune(&tx, Some(&org), &actor_account, &actor_device).map_err(sql)?;
            let Some(me) = caller_device(&tx, origin, &org, &thread, binding)? else {
                return Ok(Reply::Forbidden);
            };
            if !is_thread_member(&tx, &org, &thread, &me)? {
                return Ok(Reply::Forbidden);
            }
            let chain = history(&tx, origin, &org, &thread)?;
            let i = &invite.invite;
            let pending_other = tx
                .query_row(
                    "SELECT count(*) FROM thread_invites
                     WHERE org=?1 AND thread=?2 AND until>unixepoch()
                       AND NOT (target_account=?3 AND target_device=?4)",
                    params![org, thread, i.target.account, i.target.signing],
                    |r| r.get::<_, u32>(0),
                )
                .map_err(sql)? as usize;
            if !invite.valid(origin, &org, &thread)
                || i.issuer != me
                || i.previous != chain.head()
                || i.epoch != chain.epoch()
                || i.expires <= now
                || i.expires > now + INVITE_TTL + SKEW
                || chain.members.len() + pending_other >= MAX_MEMBERS
                || pending_other >= MAX_JOINS
                || chain.members.contains_key(&(i.target.account.clone(), i.target.signing.clone()))
            {
                return Ok(Reply::Forbidden);
            }
            let target_ok: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM eligible_thread_devices
                                   WHERE org=?1 AND thread=?2 AND account=?3 AND device=?4 AND wrapping=?5)",
                    params![org, thread, i.target.account, i.target.signing, i.target.wrapping],
                    |r| r.get(0),
                )
                .map_err(sql)?;
            if !target_ok {
                return Ok(Reply::Forbidden);
            }
            let body = serde_json::to_string(&invite).map_err(|_| INVALID)?;
            let changed = tx
                .execute(
                    "INSERT INTO thread_invites(
                         org,thread,target_account,target_device,issuer_account,issuer_device,digest,invite,acceptance,until
                     ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,NULL,?9)
                     ON CONFLICT(org,thread,target_account,target_device)
                     DO UPDATE SET issuer_account=excluded.issuer_account,issuer_device=excluded.issuer_device,
                                   digest=excluded.digest,invite=excluded.invite,acceptance=NULL,until=excluded.until
                     WHERE thread_invites.acceptance IS NULL OR thread_invites.until<=unixepoch()",
                    params![
                        org,
                        thread,
                        i.target.account,
                        i.target.signing,
                        me.account,
                        me.signing,
                        invite.digest(),
                        body,
                        i.expires
                    ],
                )
                .map_err(sql)?;
            if changed != 1 {
                return Ok(Reply::Forbidden);
            }
            let target_name = account_name(&tx, &i.target.account)?;
            org::audit(
                &tx,
                &org,
                &me.account,
                &me.signing,
                &org::Action::MembershipInvite {
                    thread: thread.clone(),
                    account: target_name,
                    device: i.target.signing.clone(),
                },
            )
            .map_err(sql)?;
            tx.commit().map_err(sql)?;
            Ok(Reply::Changed { still: Vec::new() })
        }
        Command::LookupInvite { org, thread } => {
            if !auth::name_ok(&org) || !auth::name_ok(&thread) {
                return Ok(Reply::Invalid);
            }
            let Some(me) = caller_device(db, origin, &org, &thread, binding)? else {
                return Ok(Reply::Forbidden);
            };
            let row: Option<String> = db
                .query_row(
                    "SELECT ti.invite FROM thread_invites ti
                     JOIN thread_members im
                       ON im.org=ti.org AND im.thread=ti.thread
                       AND im.account=ti.issuer_account AND im.device=ti.issuer_device
                     WHERE ti.org=?1 AND ti.thread=?2 AND ti.target_account=?3 AND ti.target_device=?4
                       AND ti.until>unixepoch()",
                    params![org, thread, me.account, me.signing],
                    |r| r.get(0),
                )
                .optional()
                .map_err(sql)?;
            let Some(raw) = row else { return Ok(Reply::Forbidden) };
            let invite: SignedInvite = serde_json::from_str(&raw).map_err(|_| INVALID)?;
            Ok(Reply::Invite { invite: Box::new(invite) })
        }
        Command::AcceptChallenge { org, thread, invite_digest } => {
            if !auth::name_ok(&org) || !auth::name_ok(&thread) || !client::hex(&invite_digest, 64) {
                return Ok(Reply::Invalid);
            }
            let Some(me) = caller_device(db, origin, &org, &thread, binding)? else {
                return Ok(Reply::Forbidden);
            };
            let exists: bool = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM thread_invites ti
                                   JOIN thread_members im
                                     ON im.org=ti.org AND im.thread=ti.thread
                                     AND im.account=ti.issuer_account AND im.device=ti.issuer_device
                                   WHERE ti.org=?1 AND ti.thread=?2 AND ti.target_account=?3 AND ti.target_device=?4
                                   AND ti.digest=?5 AND ti.acceptance IS NULL AND ti.until>unixepoch())",
                    params![org, thread, me.account, me.signing, invite_digest],
                    |r| r.get(0),
                )
                .map_err(sql)?;
            if !exists {
                return Ok(Reply::Forbidden);
            }
            let secret = Zeroizing::new(auth::random()?);
            let ctx = accept_context(origin, &org, &thread, &invite_digest, &me);
            let Some(sealed) = keys::Envelope::seal(&me.wrapping, &ctx, &secret) else {
                return Ok(Reply::Invalid);
            };
            *pending = Some(Pending::Accept {
                org,
                thread,
                invite_digest,
                target: me,
                secret,
                until: now + SKEW,
                binding: *binding,
            });
            Ok(Reply::Challenge { sealed })
        }
        Command::Accept { org, thread, acceptance, signature, answer } => {
            let Some(Pending::Accept {
                org: p_org,
                thread: p_thread,
                invite_digest,
                target,
                secret,
                until,
                binding: issued,
            }) = prior
            else {
                return Ok(Reply::Forbidden);
            };
            if issued != *binding
                || until <= now
                || p_org != org
                || p_thread != thread
                || B64.encode(&secret[..]) != answer
                || acceptance.target != target
                || acceptance.invite_digest != invite_digest
            {
                return Ok(Reply::Forbidden);
            }
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
            if tx
                .query_row("SELECT EXISTS(SELECT 1 FROM archived_orgs WHERE org=?1)", [&org], |r| r.get::<_, bool>(0))
                .map_err(sql)?
            {
                return Ok(Reply::Forbidden);
            }
            prune(&tx, Some(&org), &actor_account, &actor_device).map_err(sql)?;
            let Some(me) = caller_device(&tx, origin, &org, &thread, binding)? else {
                return Ok(Reply::Forbidden);
            };
            if me != target {
                return Ok(Reply::Forbidden);
            }
            let row: Option<String> = tx
                .query_row(
                    "SELECT ti.invite FROM thread_invites ti
                     JOIN thread_members im
                       ON im.org=ti.org AND im.thread=ti.thread
                       AND im.account=ti.issuer_account AND im.device=ti.issuer_device
                     WHERE ti.org=?1 AND ti.thread=?2 AND ti.target_account=?3 AND ti.target_device=?4
                     AND ti.digest=?5 AND ti.acceptance IS NULL AND ti.until>unixepoch()",
                    params![org, thread, me.account, me.signing, invite_digest],
                    |r| r.get(0),
                )
                .optional()
                .map_err(sql)?;
            let Some(raw) = row else { return Ok(Reply::Forbidden) };
            let invite: SignedInvite = serde_json::from_str(&raw).map_err(|_| INVALID)?;
            let signed = SignedAcceptance { invite, acceptance: *acceptance, signature };
            if !signed.valid(origin, &org, &thread) || signed.acceptance.at.abs_diff(now) > SKEW as u64 {
                return Ok(Reply::Forbidden);
            }
            let body = serde_json::to_string(&signed).map_err(|_| INVALID)?;
            let changed = tx
                .execute(
                    "UPDATE thread_invites SET acceptance=?6
                     WHERE org=?1 AND thread=?2 AND target_account=?3 AND target_device=?4
                     AND digest=?5 AND acceptance IS NULL AND until>unixepoch()",
                    params![org, thread, me.account, me.signing, invite_digest, body],
                )
                .map_err(sql)?;
            if changed != 1 {
                return Ok(Reply::Forbidden);
            }
            let my_name = account_name(&tx, &me.account)?;
            org::audit(
                &tx,
                &org,
                &me.account,
                &me.signing,
                &org::Action::MembershipAccept {
                    thread: thread.clone(),
                    account: my_name,
                    device: me.signing.clone(),
                },
            )
            .map_err(sql)?;
            tx.commit().map_err(sql)?;
            Ok(Reply::Changed { still: Vec::new() })
        }
        Command::State { org, thread } => {
            if !auth::name_ok(&org) || !auth::name_ok(&thread) {
                return Ok(Reply::Invalid);
            }
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
            if tx
                .query_row("SELECT EXISTS(SELECT 1 FROM archived_orgs WHERE org=?1)", [&org], |r| r.get::<_, bool>(0))
                .map_err(sql)?
            {
                return Ok(Reply::Forbidden);
            }
            prune(&tx, Some(&org), &actor_account, &actor_device).map_err(sql)?;
            let Some(me) = caller_device(&tx, origin, &org, &thread, binding)? else {
                return Ok(Reply::Forbidden);
            };
            let frozen: bool = tx
                .query_row("SELECT frozen FROM threads WHERE org=?1 AND name=?2", [&org, &thread], |r| r.get(0))
                .optional()
                .map_err(sql)?
                .unwrap_or(false);
            let current_epoch: i64 = tx
                .query_row(
                    "SELECT coalesce(max(epoch),0) FROM thread_membership_events WHERE org=?1 AND thread=?2",
                    [&org, &thread],
                    |r| r.get(0),
                )
                .map_err(sql)?;
            if current_epoch > 0 && !is_thread_member(&tx, &org, &thread, &me)? {
                return Ok(Reply::Forbidden);
            }
            let mut stmt = tx
                .prepare(
                    "SELECT tm.account, tm.device FROM thread_members tm
                     JOIN eligible_thread_devices e
                       ON e.org=tm.org AND e.thread=tm.thread AND e.account=tm.account AND e.device=tm.device
                     WHERE tm.org=?1 AND tm.thread=?2 ORDER BY tm.account, tm.device",
                )
                .map_err(sql)?;
            let surviving = stmt
                .query_map([&org, &thread], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(sql)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(sql)?;
            drop(stmt);
            let mut stmt = tx
                .prepare(
                    "SELECT a.name, ti.target_device, ti.invite, ti.acceptance, ti.until
                     FROM thread_invites ti
                     JOIN accounts a ON a.id=ti.target_account
                     JOIN eligible_thread_devices e
                       ON e.org=ti.org AND e.thread=ti.thread
                       AND e.account=ti.target_account AND e.device=ti.target_device
                     JOIN thread_members im
                       ON im.org=ti.org AND im.thread=ti.thread
                       AND im.account=ti.issuer_account AND im.device=ti.issuer_device
                     WHERE ti.org=?1 AND ti.thread=?2 AND ti.until>unixepoch()
                     ORDER BY a.name, ti.target_device",
                )
                .map_err(sql)?;
            let mut accepted = Vec::new();
            let mut pending_invites = Vec::new();
            let rows = stmt
                .query_map([&org, &thread], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                })
                .map_err(sql)?;
            for row in rows {
                let (name, signing, inv_raw, acc_raw, until) = row.map_err(sql)?;
                let inv: SignedInvite = serde_json::from_str(&inv_raw).map_err(|_| INVALID)?;
                pending_invites.push(PendingSummary {
                    account: name,
                    signing,
                    fingerprint: inv.invite.target.fingerprint(),
                    accepted: acc_raw.is_some(),
                    expires: until,
                });
                if let Some(acc) = acc_raw {
                    accepted.push(serde_json::from_str::<SignedAcceptance>(&acc).map_err(|_| INVALID)?);
                }
            }
            drop(stmt);
            tx.commit().map_err(sql)?;
            Ok(Reply::ThreadState { frozen, surviving, accepted, pending: pending_invites })
        }
        Command::Commit { org, thread, entry } => {
            if !auth::name_ok(&org) || !auth::name_ok(&thread) {
                return Ok(Reply::Invalid);
            }
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
            if tx
                .query_row("SELECT EXISTS(SELECT 1 FROM archived_orgs WHERE org=?1)", [&org], |r| r.get::<_, bool>(0))
                .map_err(sql)?
            {
                return Ok(Reply::Forbidden);
            }
            prune(&tx, Some(&org), &actor_account, &actor_device).map_err(sql)?;
            let Some(me) = caller_device(&tx, origin, &org, &thread, binding)? else {
                return Ok(Reply::Forbidden);
            };
            let mut chain = history(&tx, origin, &org, &thread)?;
            let c = &entry.change;
            if c.signer != me.signing
                || c.at.abs_diff(now) > SKEW as u64
                || chain.apply(origin, &org, &thread, &entry, now).is_err()
            {
                return Ok(Reply::Forbidden);
            }
            let audit_action = match &c.action {
                Action::Init { creator } => {
                    if *creator != me {
                        return Ok(Reply::Forbidden);
                    }
                    // Verify caller is the thread creator (or an org owner if an upgraded thread had no audit row).
                    let allowed: bool = tx
                        .query_row(
                            "SELECT (t.creator=?3 OR (t.creator IS NULL AND EXISTS(
                                 SELECT 1 FROM members WHERE org=?1 AND account=?3 AND role='owner'
                             )))
                             AND NOT EXISTS(SELECT 1 FROM thread_membership_events WHERE org=?1 AND thread=?2)
                             FROM threads t WHERE t.org=?1 AND t.name=?2",
                            params![org, thread, me.account],
                            |r| r.get(0),
                        )
                        .optional()
                        .map_err(sql)?
                        .unwrap_or(false);
                    if !allowed {
                        return Ok(Reply::Forbidden);
                    }
                    org::Action::MembershipInit { thread: thread.clone(), epoch: chain.epoch() }
                }
                Action::Rotate { joins } => {
                    if !is_thread_member(&tx, &org, &thread, &me)? {
                        return Ok(Reply::Forbidden);
                    }
                    let surviving: BTreeSet<(String, String)> = {
                        let mut stmt = tx
                            .prepare("SELECT account, device FROM thread_members WHERE org=?1 AND thread=?2")
                            .map_err(sql)?;
                        stmt.query_map([&org, &thread], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                            .map_err(sql)?
                            .collect::<rusqlite::Result<BTreeSet<_>>>()
                            .map_err(sql)?
                    };
                    let next_keys: BTreeSet<(&str, &str)> =
                        c.members.iter().map(|m| (m.account.as_str(), m.signing.as_str())).collect();
                    // Rotate may only drop devices already severed from thread_members, never evict a surviving member.
                    for (acc, dev) in &surviving {
                        if !next_keys.contains(&(acc.as_str(), dev.as_str())) {
                            return Ok(Reply::Forbidden);
                        }
                    }
                    // Every surviving member in the new epoch must still be in thread_members (not previously severed).
                    let joined_keys: BTreeSet<(&str, &str)> = joins
                        .iter()
                        .map(|j| (j.acceptance.target.account.as_str(), j.acceptance.target.signing.as_str()))
                        .collect();
                    for join in joins {
                        let t = &join.acceptance.target;
                        let iss = &join.invite.invite.issuer;
                        if !surviving.contains(&(iss.account.clone(), iss.signing.clone())) {
                            return Ok(Reply::Forbidden);
                        }
                        let stored: Option<String> = tx
                            .query_row(
                                "SELECT acceptance FROM thread_invites
                                 WHERE org=?1 AND thread=?2 AND target_account=?3 AND target_device=?4
                                 AND issuer_account=?5 AND issuer_device=?6
                                 AND digest=?7 AND acceptance IS NOT NULL AND until>unixepoch()",
                                params![
                                    org,
                                    thread,
                                    t.account,
                                    t.signing,
                                    iss.account,
                                    iss.signing,
                                    join.acceptance.invite_digest
                                ],
                                |r| r.get(0),
                            )
                            .optional()
                            .map_err(sql)?;
                        let Some(stored) = stored else { return Ok(Reply::Forbidden) };
                        let expected: SignedAcceptance = serde_json::from_str(&stored).map_err(|_| INVALID)?;
                        if expected != *join {
                            return Ok(Reply::Forbidden);
                        }
                    }
                    for m in &c.members {
                        if !joined_keys.contains(&(m.account.as_str(), m.signing.as_str()))
                            && !surviving.contains(&(m.account.clone(), m.signing.clone()))
                        {
                            return Ok(Reply::Forbidden);
                        }
                    }
                    org::Action::MembershipRotate {
                        thread: thread.clone(),
                        epoch: chain.epoch(),
                        members: c.members.len(),
                        joins: joins.len(),
                    }
                }
            };
            // Every device in the new epoch must currently satisfy the org + device upper bound.
            for m in &c.members {
                let eligible: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM eligible_thread_devices
                                       WHERE org=?1 AND thread=?2 AND account=?3 AND device=?4 AND wrapping=?5)",
                        params![org, thread, m.account, m.signing, m.wrapping],
                        |r| r.get(0),
                    )
                    .map_err(sql)?;
                if !eligible {
                    return Ok(Reply::Forbidden);
                }
            }
            // Persist the new epoch, replace thread_members, clear consumed/stale invites, unfreeze and audit.
            let body = serde_json::to_string(&entry).map_err(|_| INVALID)?;
            tx.execute(
                "INSERT INTO thread_membership_events VALUES(?1,?2,?3,?4,?5)",
                params![org, thread, chain.epoch(), chain.head(), body],
            )
            .map_err(sql)?;
            tx.execute("DELETE FROM thread_members WHERE org=?1 AND thread=?2", [&org, &thread]).map_err(sql)?;
            for m in &c.members {
                tx.execute(
                    "INSERT INTO thread_members VALUES(?1,?2,?3,?4)",
                    params![org, thread, m.account, m.signing],
                )
                .map_err(sql)?;
            }
            tx.execute("DELETE FROM thread_invites WHERE org=?1 AND thread=?2", [&org, &thread]).map_err(sql)?;
            tx.execute("UPDATE threads SET frozen=0 WHERE org=?1 AND name=?2", [&org, &thread]).map_err(sql)?;
            org::audit(&tx, &org, &me.account, &me.signing, &audit_action).map_err(sql)?;
            tx.commit().map_err(sql)?;
            Ok(Reply::Changed { still: Vec::new() })
        }
    }
}
