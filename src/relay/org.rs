//! Organization roles manage access. Only thread grants authorize the bytes themselves.
use super::{Reply, auth};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params, types};
use serde::{Deserialize, Serialize};

pub(super) const SCHEMA: &str = include_str!("org.sql");
const OWNER_RECOVERY_SECONDS: i64 = 15 * 60;

pub(super) fn valid_log(log: &str) -> bool {
    log.split_once('/').is_some_and(|(org, thread)| auth::name_ok(org) && auth::name_ok(thread))
}

pub(super) fn denied(db: &Connection, binding: &auth::Binding, log: &str) -> rusqlite::Result<Option<Reply>> {
    let Some(digest) = binding else { return Ok(Some(Reply::Unauthorized)) };
    let Some((org, thread)) = log.split_once('/') else { return Ok(Some(Reply::Invalid)) };
    let allowed: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM full_eligible e JOIN audience a ON a.org=e.org AND a.account=e.account
         WHERE e.digest=?1 AND e.org=?2 AND a.thread=?3)",
        params![digest.as_slice(), org, thread],
        |r| r.get(0),
    )?;
    Ok(if allowed {
        None
    } else if auth::current(db, binding)?.is_some() {
        Some(Reply::Forbidden)
    } else {
        Some(Reply::Unauthorized)
    })
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Admin,
    Member,
}

impl Role {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "owner" => Some(Self::Owner),
            "admin" => Some(Self::Admin),
            "member" => Some(Self::Member),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Member => "member",
        }
    }
}

impl types::FromSql for Role {
    fn column_result(value: types::ValueRef<'_>) -> types::FromSqlResult<Self> {
        Self::parse(value.as_str()?).ok_or(types::FromSqlError::InvalidType)
    }
}

/// Whom a thread is shared with.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Account,
    Group,
}

/// What a management request asks, and what the audit log records. The `Membership*` entries and `Retired` are only
/// ever written by the relay.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    List {},
    Create {},
    Invite { account: String },
    Accept {},
    Remove { account: String },
    Role { account: String, role: Role },
    Members {},
    Devices {},
    RequestDevice {},
    Approve { account: String, device: String },
    Unapprove { account: String, device: String },
    Revoke { account: String },
    Retired { account: String, device: String, replacement: Option<String> },
    Audit {},
    GroupCreate { group: String },
    GroupAdd { group: String, account: String },
    GroupRemove { group: String, account: String },
    GroupList {},
    ThreadCreate { thread: String },
    ThreadShare { thread: String, kind: Target, target: String },
    ThreadUnshare { thread: String, kind: Target, target: String },
    ThreadList {},
    ThreadNames { thread: String },
    MembershipInit { thread: String, epoch: u32 },
    MembershipInvite { thread: String, account: String, device: String },
    MembershipAccept { thread: String, account: String, device: String },
    MembershipRotate { thread: String, epoch: u32, members: usize, joins: usize },
    MembershipSevered { thread: String, account: String, device: String },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Command {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
    pub command: Action,
    #[serde(default)]
    pub offset: u32,
}

impl Command {
    pub fn parse(args: &[&str]) -> Option<Self> {
        use Action::*;
        if args == ["org", "list"] {
            return Some(Self { org: None, command: List {}, offset: 0 });
        }
        let &[area, verb, org, ref rest @ ..] = args else { return None };
        let names = match (area, verb, rest) {
            ("org", "approve" | "unapprove", [_, key]) => {
                super::device::public_key(key)?;
                &rest[..1]
            }
            _ => rest,
        };
        if !auth::name_ok(org) || !names.iter().all(|name| auth::name_ok(name)) {
            return None;
        }
        let command = match (area, verb, rest) {
            ("org", "create", []) => Create {},
            ("org", "invite", [a]) => Invite { account: a.to_string() },
            ("org", "accept", []) => Accept {},
            ("org", "remove", [a]) => Remove { account: a.to_string() },
            ("org", "role", [a, role]) => Role { account: a.to_string(), role: self::Role::parse(role)? },
            ("org", "members", []) => Members {},
            ("org", "devices", []) => Devices {},
            ("org", "request-device", []) => RequestDevice {},
            ("org", "approve", [a, d]) => Approve { account: a.to_string(), device: d.to_string() },
            ("org", "unapprove", [a, d]) => Unapprove { account: a.to_string(), device: d.to_string() },
            ("org", "revoke", [a]) => Revoke { account: a.to_string() },
            ("org", "audit", []) => Audit {},
            ("group", "create", [g]) => GroupCreate { group: g.to_string() },
            ("group", "add", [g, a]) => GroupAdd { group: g.to_string(), account: a.to_string() },
            ("group", "remove", [g, a]) => GroupRemove { group: g.to_string(), account: a.to_string() },
            ("group", "list", []) => GroupList {},
            ("thread", "create", [t]) => ThreadCreate { thread: t.to_string() },
            ("thread", "list", []) => ThreadList {},
            ("thread", "share" | "unshare", [t, k, target]) => {
                let thread = t.to_string();
                let target = target.to_string();
                let kind = match *k {
                    "account" => Target::Account,
                    "group" => Target::Group,
                    _ => return None,
                };
                if verb == "share" {
                    ThreadShare { thread, kind, target }
                } else {
                    ThreadUnshare { thread, kind, target }
                }
            }
            _ => return None,
        };
        Some(Self { org: Some(org.into()), command, offset: 0 })
    }

    pub fn query(&self) -> bool {
        use Action::*;
        matches!(self.command, List {} | Members {} | Devices {} | Audit {} | GroupList {} | ThreadList {} | ThreadNames { .. })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Item {
    Organization { org: String, role: Option<Role>, approved: bool },
    Member { account: String, role: Role },
    Device { account: String, device: String, approved: bool, fingerprint: Option<String>, requires_owner: bool },
    Group { group: String, account: Option<String> },
    Thread { thread: String, access: bool },
    Name { account: String, name: String },
    Audit { seq: i64, at: i64, actor: String, device: String, change: Action },
}

fn page(
    db: &Connection,
    sql: &str,
    args: impl rusqlite::Params,
    row: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<Item>,
) -> rusqlite::Result<Reply> {
    let mut items = db.prepare(sql)?.query_map(args, row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    let more = items.len() > 64;
    items.truncate(64);
    Ok(Reply::Page { items, more })
}

pub(super) fn handle(db: &mut Connection, binding: &auth::Binding, request: Command) -> rusqlite::Result<Reply> {
    let Some(digest) = binding else { return Ok(Reply::Unauthorized) };
    let query = request.query();
    let Command { org, command, offset } = request;
    let tx = db.transaction_with_behavior(if query {
        TransactionBehavior::Deferred
    } else {
        TransactionBehavior::Immediate
    })?;
    let Some(user) = auth::current(&tx, binding)? else { return Ok(Reply::Unauthorized) };
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions s JOIN trusted k ON k.account=s.account AND k.signing=s.device WHERE s.digest=?1)",
        [digest.as_slice()],
        |r| r.get::<_,bool>(0),
    )? {
        return Ok(Reply::Forbidden);
    }
    let account = &user.account;
    let digest = digest.as_slice();
    if matches!(command, Action::List {}) && org.is_none() {
        return page(
            &tx,
            "SELECT m.org,m.role,e.digest IS NOT NULL FROM members m
             LEFT JOIN eligible e ON e.org=m.org AND e.digest=?2
             WHERE m.account=?1 AND NOT EXISTS(SELECT 1 FROM revoked WHERE org=m.org AND digest=?2)
             UNION ALL SELECT i.org,NULL,0 FROM invitations i
             WHERE i.account=?1 AND NOT EXISTS(SELECT 1 FROM revoked WHERE org=i.org AND digest=?2)
             ORDER BY 1 LIMIT 65 OFFSET ?3",
            params![account, digest, offset],
            |r| Ok(Item::Organization { org: r.get(0)?, role: r.get(1)?, approved: r.get(2)? }),
        );
    }
    let Some(org) = org.filter(|s| auth::name_ok(s)) else { return Ok(Reply::Invalid) };
    if !query && offset != 0 {
        return Ok(Reply::Invalid);
    }
    let actor = tx
        .query_row(
            "SELECT s.device,e.role FROM sessions s LEFT JOIN eligible e ON e.digest=s.digest AND e.org=?1
             WHERE s.digest=?2 AND NOT EXISTS(SELECT 1 FROM revoked WHERE org=?1 AND digest=?2)",
            params![org, digest],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<Role>>(1)?)),
        )
        .optional()?;
    let Some((device, role)) = actor else { return Ok(Reply::Forbidden) };
    let restricted: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM recovery_owners WHERE org=?1 AND account=?2 AND device=?3)",
        params![org, account, device],
        |r| r.get(0),
    )?;
    // An emergency owner cannot manufacture a second approver or expand a thread's audience.
    if restricted
        && matches!(
            command,
            Action::ThreadCreate { .. }
                | Action::ThreadShare { .. }
                | Action::GroupAdd { .. }
                | Action::Approve { .. }
                | Action::Role { .. }
        )
    {
        return Ok(Reply::Forbidden);
    }
    if let Action::ThreadNames { thread } = &command {
        // As narrow as reading the thread, whatever the role. An administrator without access gets nothing here.
        if let Some(reply) = denied(&tx, binding, &format!("{org}/{thread}"))? {
            return Ok(reply);
        }
        return names(&tx, &org, thread, offset);
    }
    if query {
        let Some(role) = role else { return Ok(Reply::Forbidden) };
        return list(&tx, &org, account, role, command, offset, restricted);
    }
    if !matches!(command, Action::Create {})
        && tx.query_row("SELECT EXISTS(SELECT 1 FROM archived_orgs WHERE org=?1)", [&org], |r| r.get::<_, bool>(0))?
    {
        return Ok(Reply::Forbidden);
    }
    let changed = match command {
        Action::Create {} => {
            let tomb = super::ops::tombstone_digest("org", "", &org);
            if tx.execute(
                "INSERT INTO organizations(name) SELECT ?1 WHERE NOT EXISTS(SELECT 1 FROM tombstones WHERE digest=?2) ON CONFLICT DO NOTHING",
                params![org, tomb],
            )? == 0
            {
                return Ok(Reply::Conflict);
            }
            tx.execute("INSERT INTO members VALUES (?1,?2,'owner')", params![org, account])?;
            tx.execute("INSERT INTO devices VALUES (?1,?2,?3,1)", params![org, account, device])?
        }
        Action::Accept {} => {
            if tx.execute("DELETE FROM invitations WHERE org=?1 AND account=?2", params![org, account])? == 0 {
                return Ok(Reply::Forbidden);
            }
            tx.execute("INSERT INTO members VALUES (?1,?2,'member')", params![org, account])?;
            tx.execute("INSERT INTO devices VALUES (?1,?2,?3,0)", params![org, account, device])?
        }
        Action::RequestDevice {} => tx.execute(
            "INSERT INTO devices SELECT org,account,?3,0 FROM members WHERE org=?1 AND account=?2 ON CONFLICT DO NOTHING",
            params![org, account, device],
        )?,
        _ => {
            let Some(role) = role else { return Ok(Reply::Forbidden) };
            change(&tx, &org, account, &device, role, restricted, &command)?
        }
    };
    if changed == 0 {
        return Ok(Reply::Forbidden);
    }
    if let Action::Approve { account: target, device: key } = &command
        && target != &user.name
    {
        tx.execute(
            "DELETE FROM recovery_owners WHERE org=?1 AND account=(SELECT id FROM accounts WHERE name=?2) AND device=?3",
            params![org, target, key],
        )?;
    }
    audit(&tx, &org, account, &device, &command)?;
    let still = still_reading(&tx, &org, &command)?;
    tx.commit()?;
    Ok(Reply::Changed { still })
}

/// Taking one grant away leaves the others. Say who reads all the same, so nobody believes they were cut off.
// ponytail: the first 64; a team larger than that needs the page treatment.
fn still_reading(db: &Connection, org: &str, command: &Action) -> rusqlite::Result<Vec<String>> {
    let (sql, first, second) = match command {
        Action::ThreadUnshare { thread, kind: Target::Account, target } => (
            "SELECT DISTINCT a.name,u.thread FROM audience u JOIN accounts a ON a.id=u.account
             WHERE u.org=?1 AND u.thread=?2 AND a.name=?3 LIMIT 64",
            thread,
            target,
        ),
        Action::ThreadUnshare { thread, kind: Target::Group, target } => (
            "SELECT DISTINCT a.name,u.thread FROM audience u JOIN accounts a ON a.id=u.account
             JOIN group_members m ON m.org=u.org AND m.account=u.account
             WHERE u.org=?1 AND u.thread=?2 AND m.team=?3 ORDER BY a.name LIMIT 64",
            thread,
            target,
        ),
        Action::GroupRemove { group, account } => (
            "SELECT DISTINCT a.name,u.thread FROM group_grants g
             JOIN audience u ON u.org=g.org AND u.thread=g.thread JOIN accounts a ON a.id=u.account
             WHERE g.org=?1 AND g.team=?2 AND a.name=?3 ORDER BY u.thread LIMIT 64",
            group,
            account,
        ),
        _ => return Ok(Vec::new()),
    };
    let mut stmt = db.prepare(sql)?;
    let rows = stmt.query_map([org, first, second], |r| {
        Ok(format!("{} can still read {org}/{}", r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    rows.collect()
}

pub(super) fn audit(db: &Connection, org: &str, account: &str, device: &str, command: &Action) -> rusqlite::Result<()> {
    let entry = serde_json::to_string(command).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
    db.execute(
        "INSERT INTO audit SELECT ?1,coalesce(max(seq),0)+1,?2,?3,unixepoch(),?4 FROM audit WHERE org=?1",
        params![org, account, device, entry],
    )?;
    Ok(())
}

/// Names for the accounts in the thread's signed membership, past members included. Whoever may read the thread already
/// holds their account IDs. Someone with access who never joined is left out.
fn names(db: &Connection, org: &str, thread: &str, offset: u32) -> rusqlite::Result<Reply> {
    page(
        db,
        "SELECT id,name FROM accounts WHERE id IN (
            SELECT json_extract(m.value,'$.account') FROM thread_membership_events e, json_each(e.entry,'$.change.members') m
            WHERE e.org=?1 AND e.thread=?2
         ) ORDER BY name LIMIT 65 OFFSET ?3",
        params![org, thread, offset],
        |r| Ok(Item::Name { account: r.get(0)?, name: r.get(1)? }),
    )
}

fn list(
    db: &Connection,
    org: &str,
    account: &str,
    role: Role,
    command: Action,
    offset: u32,
    restricted: bool,
) -> rusqlite::Result<Reply> {
    let admin = role != Role::Member;
    match command {
        Action::Members {} if admin => page(
            db,
            "SELECT a.name,m.role FROM members m JOIN accounts a ON a.id=m.account
             WHERE m.org=?1 ORDER BY a.name LIMIT 65 OFFSET ?2",
            params![org, offset],
            |r| Ok(Item::Member { account: r.get(0)?, role: r.get(1)? }),
        ),
        Action::Devices {} => page(
            db,
            "SELECT a.name,d.device,d.approved AND k.signing IS NOT NULL,r.origin,d.account,k.wrapping,
             EXISTS(SELECT 1 FROM recovery_owners o WHERE o.org=d.org AND o.account=d.account AND o.device=d.device)
             FROM devices d JOIN accounts a ON a.id=d.account CROSS JOIN relay r
             LEFT JOIN trusted k ON k.account=d.account AND k.signing=d.device
             WHERE d.org=?1 AND (?2 OR d.account=?3) ORDER BY a.name,d.device LIMIT 65 OFFSET ?4",
            params![org, admin, account, offset],
            |r| {
                let device: String = r.get(1)?;
                let fingerprint = match r.get::<_, Option<String>>(5)? {
                    Some(wrapping) => {
                        let d = super::roster::Device {
                            origin: r.get(3)?, account: r.get(4)?, signing: device.clone(), wrapping,
                        };
                        Some(d.fingerprint())
                    }
                    None => None,
                };
                Ok(Item::Device { account: r.get(0)?, device, approved: r.get(2)?, fingerprint, requires_owner:r.get(6)? })
            },
        ),
        Action::GroupList {} => page(
            db,
            "SELECT g.name,a.name FROM groups g LEFT JOIN group_members m ON m.org=g.org AND m.team=g.name
             LEFT JOIN accounts a ON a.id=m.account WHERE g.org=?1 AND (?2 OR m.account=?3)
             ORDER BY g.name,a.name LIMIT 65 OFFSET ?4",
            params![org, admin, account, offset],
            |r| Ok(Item::Group { group: r.get(0)?, account: r.get(1)? }),
        ),
        Action::ThreadList {} => page(
            db,
            "SELECT t.name,NOT ?5 AND EXISTS(SELECT 1 FROM audience WHERE org=t.org AND thread=t.name AND account=?3) AS access
             FROM threads t WHERE t.org=?1 AND (?2 OR access) ORDER BY t.name LIMIT 65 OFFSET ?4",
            params![org, admin, account, offset, restricted],
            |r| Ok(Item::Thread { thread: r.get(0)?, access: r.get(1)? }),
        ),
        Action::Audit {} if admin => page(
            db,
            "SELECT j.seq,j.at,a.name,j.device,j.entry FROM audit j JOIN accounts a ON a.id=j.actor
             WHERE j.org=?1 ORDER BY j.seq LIMIT 65 OFFSET ?2",
            params![org, offset],
            |r| {
                let change = serde_json::from_str(&r.get::<_, String>(4)?)
                    .map_err(|e| rusqlite::Error::FromSqlConversionFailure(4, types::Type::Text, e.into()))?;
                Ok(Item::Audit { seq: r.get(0)?, at: r.get(1)?, actor: r.get(2)?, device: r.get(3)?, change })
            },
        ),
        _ => Ok(Reply::Forbidden),
    }
}

fn change(
    db: &Connection,
    org: &str,
    actor: &str,
    actor_device: &str,
    role: Role,
    restricted: bool,
    command: &Action,
) -> rusqlite::Result<usize> {
    if let Action::ThreadCreate { thread } = command {
        let tomb = super::ops::tombstone_digest("thread", org, thread);
        if !auth::name_ok(thread)
            || db.execute(
                "INSERT INTO threads(org,name,creator)
                 SELECT ?1,?2,?3 WHERE NOT EXISTS(SELECT 1 FROM tombstones WHERE digest=?4)
                 ON CONFLICT DO NOTHING",
                params![org, thread, actor, tomb],
            )? == 0
        {
            return Ok(0);
        }
        return db.execute("INSERT INTO account_grants VALUES (?1,?2,?3)", [org, thread, actor]);
    }
    // Anyone may give up their own grant. Everything else here is an administrator's.
    let leaving = match command {
        Action::ThreadUnshare { kind: Target::Account, target, .. } => {
            db.query_row("SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 AND name=?2)", [actor, target], |r| r.get(0))?
        }
        _ => false,
    };
    if role == Role::Member && !leaving {
        return Ok(0);
    }
    match command {
        Action::Invite { account } => db.execute(
            "INSERT INTO invitations SELECT ?1,a.id FROM accounts a WHERE a.name=?2
             AND NOT EXISTS(SELECT 1 FROM members WHERE org=?1 AND account=a.id) ON CONFLICT DO NOTHING",
            [org, account],
        ),
        Action::GroupCreate { group } if auth::name_ok(group) => {
            db.execute("INSERT INTO groups VALUES (?1,?2) ON CONFLICT DO NOTHING", [org, group])
        }
        Action::GroupAdd { group, account } => db.execute(
            "INSERT INTO group_members SELECT m.org,g.name,m.account FROM members m
             JOIN accounts a ON a.id=m.account JOIN groups g ON g.org=m.org
             WHERE m.org=?1 AND g.name=?2 AND a.name=?3
             AND (a.id <> ?4 OR NOT EXISTS(SELECT 1 FROM group_grants gg WHERE gg.org=?1 AND gg.team=?2))
             ON CONFLICT DO NOTHING",
            [org, group, account, actor],
        ),
        Action::GroupRemove { group, account } => {
            let n = db.execute(
                "DELETE FROM group_members WHERE org=?1 AND team=?2 AND account=(SELECT id FROM accounts WHERE name=?3)",
                [org, group, account],
            )?;
            if n > 0 {
                super::membership::prune(db, Some(org), actor, actor_device)?;
            }
            Ok(n)
        }
        Action::ThreadShare { thread, kind: Target::Account, target } => db.execute(
            "INSERT INTO account_grants SELECT m.org,t.name,m.account FROM members m
             JOIN accounts a ON a.id=m.account JOIN threads t ON t.org=m.org
             WHERE m.org=?1 AND t.name=?2 AND a.name=?3 AND a.id <> ?4 ON CONFLICT DO NOTHING",
            [org, thread, target, actor],
        ),
        Action::ThreadShare { thread, kind: Target::Group, target } => db.execute(
            "INSERT INTO group_grants SELECT t.org,t.name,g.name FROM threads t JOIN groups g ON g.org=t.org
             WHERE t.org=?1 AND t.name=?2 AND g.name=?3
             AND NOT EXISTS(SELECT 1 FROM group_members WHERE org=?1 AND team=?3 AND account=?4)
             ON CONFLICT DO NOTHING",
            [org, thread, target, actor],
        ),
        Action::ThreadUnshare { thread, kind: Target::Account, target } => {
            let n = db.execute(
                "DELETE FROM account_grants WHERE org=?1 AND thread=?2 AND account=(SELECT id FROM accounts WHERE name=?3)",
                [org, thread, target],
            )?;
            if n > 0 {
                super::membership::prune(db, Some(org), actor, actor_device)?;
            }
            Ok(n)
        }
        Action::ThreadUnshare { thread, kind: Target::Group, target } => {
            let n =
                db.execute("DELETE FROM group_grants WHERE org=?1 AND thread=?2 AND team=?3", [org, thread, target])?;
            if n > 0 {
                super::membership::prune(db, Some(org), actor, actor_device)?;
            }
            Ok(n)
        }
        Action::Remove { account }
        | Action::Role { account, .. }
        | Action::Approve { account, .. }
        | Action::Unapprove { account, .. }
        | Action::Revoke { account } => {
            let target = db.query_row(
                "SELECT a.id,m.role FROM accounts a LEFT JOIN members m ON a.id=m.account AND m.org=?1 WHERE a.name=?2",
                [org, account],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<Role>>(1)?)),
            ).optional()?;
            let Some((id, current)) = target else { return Ok(0) };
            let Some(current) = current else {
                return if matches!(command, Action::Remove { .. }) {
                    db.execute("DELETE FROM invitations WHERE org=?1 AND account=?2", [org, &id])
                } else {
                    Ok(0)
                };
            };
            if role != Role::Owner && current != Role::Member {
                return Ok(0);
            }
            if restricted && current == Role::Owner {
                return Ok(0);
            }
            // A co-owner may contain a stolen device, never remove or demote its owner.
            if current == Role::Owner
                && matches!(command, Action::Remove { .. } | Action::Role { .. })
                && (id != actor
                    || !db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM full_eligible WHERE org=?1 AND role='owner' AND account<>?2)",
                        [org, actor],
                        |r| r.get::<_, bool>(0),
                    )?)
            {
                return Ok(0);
            }
            match command {
                Action::Remove { .. } => {
                    let n = db.execute("DELETE FROM members WHERE org=?1 AND account=?2", [org, &id])?;
                    if n > 0 {
                        super::membership::prune(db, Some(org), actor, actor_device)?;
                    }
                    Ok(n)
                }
                Action::Role { role: new_role, .. } if role == Role::Owner => db.execute(
                    "UPDATE members SET role=?3 WHERE org=?1 AND account=?2 AND role<>?3 AND
                     (?3='member' OR EXISTS(SELECT 1 FROM devices d JOIN trusted k ON k.account=d.account AND k.signing=d.device WHERE org=?1 AND d.account=?2 AND approved=1))",
                    [org, &id, new_role.name()],
                ),
                Action::Approve { device, .. } => db.execute(
                    "UPDATE devices SET approved=1 WHERE org=?1 AND account=?2 AND device=?3
                     AND CASE WHEN EXISTS(SELECT 1 FROM recovery_owners WHERE org=?1 AND account=?2 AND device=?3)
                         THEN ?4 ELSE approved=0 END
                     AND EXISTS(SELECT 1 FROM trusted WHERE account=?2 AND signing=?3)",
                    params![org, id, device, id != actor && role == Role::Owner],
                ),
                // A stale approval is not proof that the owner still holds a second key.
                // For a co-owner require a fresh login after revocation, within the recovery window.
                Action::Unapprove { device, .. } => {
                    let n = db.execute(
                        "UPDATE devices SET approved=0 WHERE org=?1 AND account=?2 AND device=?3 AND approved=1 AND
                         (?4 OR EXISTS(SELECT 1 FROM full_eligible e
                          LEFT JOIN revocations r ON r.org=e.org AND r.account=e.account
                          WHERE e.org=?1 AND e.account=?2 AND e.device<>?3 AND (?5 OR r.at>unixepoch()-?6)))",
                        params![org, id, device, current != Role::Owner, id == actor, OWNER_RECOVERY_SECONDS],
                    )?;
                    if n > 0 {
                        super::membership::prune(db, Some(org), actor, actor_device)?;
                    }
                    Ok(n)
                }
                Action::Revoke { .. } => db.execute(
                    "INSERT OR REPLACE INTO revocations(org,account,at) SELECT ?1,?2,unixepoch()
                     WHERE ?3 OR NOT EXISTS(SELECT 1 FROM revocations
                       WHERE org=?1 AND account=?2 AND at>unixepoch()-?4)",
                    params![org, id, current != Role::Owner || id == actor, OWNER_RECOVERY_SECONDS],
                ),
                _ => Ok(0),
            }
        }
        _ => Ok(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn management_cli_keeps_the_scope_and_target_on_the_wire() {
        for (args, expected) in [
            ("org create lab", json!({"action":"create"})),
            ("org invite lab bo", json!({"action":"invite","account":"bo"})),
            ("org role lab bo admin", json!({"action":"role","account":"bo","role":"admin"})),
            ("org remove lab bo", json!({"action":"remove","account":"bo"})),
            ("group create lab dev", json!({"action":"group_create","group":"dev"})),
            ("group add lab dev bo", json!({"action":"group_add","group":"dev","account":"bo"})),
            ("group remove lab dev bo", json!({"action":"group_remove","group":"dev","account":"bo"})),
            ("group list lab", json!({"action":"group_list"})),
            (
                "thread share lab demo group dev",
                json!({"action":"thread_share","thread":"demo","kind":"group","target":"dev"}),
            ),
            (
                "thread unshare lab demo account bo",
                json!({"action":"thread_unshare","thread":"demo","kind":"account","target":"bo"}),
            ),
            ("org audit lab", json!({"action":"audit"})),
        ] {
            let command = Command::parse(&args.split_whitespace().collect::<Vec<_>>()).unwrap();
            assert_eq!(serde_json::to_value(command).unwrap(), json!({"org":"lab","command":expected,"offset":0}));
        }
        assert!(Command::parse(&["org", "list"]).unwrap().org.is_none());
    }
}
