//! Signing in, organizations, devices and thread membership for the screens of both apps. Every call here blocks
//! on the network or the OS keychain, so make it off the UI thread. Passwords and recovery kits are arguments and
//! answers in memory: none reaches a command line, the environment, a file or an error message.
use super::live::{Relay, RemoteInfo, Route};
use super::{Index, one_line, parts};
use crate::relay::client::{self, DeviceSource, FORBIDDEN, Session, SyncError};
use crate::relay::keychain::{self, Forget};
use crate::relay::org::{self, Action, Role, Target};
use crate::relay::remote::{self, Input, Output};
use crate::relay::{Membership, Prompt, Reply, Request, Roster, auth, membership, roster, send};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
pub use zeroize::Zeroizing;

const STORE: &str = "relay.db";
/// What a password must be, for a form to say before anything is sent.
pub const PASSWORD_RULE: &str = "Use 15–128 characters, without line breaks.";

/// Whether this machine has used a relay. Reads one directory, never the keychain, so a person without a relay is
/// never asked to unlock it.
pub fn has_local_relay(root: &Path) -> bool {
    std::fs::read_dir(root.join("relay")).is_ok_and(|dir| {
        dir.flatten().any(|e| {
            let name = e.file_name();
            name == "remotes.json" || Path::new(&name).extension().is_some_and(|x| x == "db")
        })
    })
}

/// Whether this machine keeps a relay of its own, which signing in without a remote uses.
pub fn hosts_relay(root: &Path) -> bool {
    root.join("relay").join(STORE).is_file()
}

/// Who the relay this machine keeps is.
fn own_origin(root: &Path) -> Result<String, String> {
    use rusqlite::{Connection, OpenFlags};
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    Connection::open_with_flags(root.join("relay").join(STORE), flags)
        .and_then(|db| {
            db.busy_timeout(std::time::Duration::from_secs(5))?;
            db.query_row("SELECT origin FROM relay WHERE id=1", [], |r| r.get(0))
        })
        .map_err(|_| "This machine's own relay cannot be read".into())
}

/// A name from a relay that is safe beside the app's own words. [`Name::new`] is the only way to one, so a screen
/// that is given names of this type cannot show one nobody checked.
#[derive(Serialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name(String);

impl Name {
    /// None if it breaks the rule of [`valid_name`].
    pub fn new(name: &str) -> Option<Self> {
        auth::name_ok(name).then(|| Self(name.into()))
    }
}

impl std::ops::Deref for Name {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Account, organization, group, thread and remote names: a lowercase letter, then letters, digits, `-` or `_`. Not "you".
pub fn valid_name(name: &str) -> bool {
    auth::name_ok(name)
}

pub fn valid_password(password: &str) -> bool {
    auth::normalized_password(password).map(Zeroizing::new).is_some()
}

/// Ask the relay at `target` for its origin, to compare before pinning it. SSH has already checked the host key.
/// Nothing is written and no credential is sent.
pub fn probe_remote(name: &str, target: &str) -> Result<RemoteInfo, String> {
    probe_remote_over(name, target, &Route::unpinned(target.into())).map_err(|e| {
        if client::disconnected(&e) {
            format!("No relay answered at {target}. Check that ssh {target} works without a password and that mallee is installed there")
        } else {
            e
        }
    })
}

#[doc(hidden)]
pub fn probe_remote_over(name: &str, target: &str, route: &Route) -> Result<RemoteInfo, String> {
    if !valid_name(name) {
        return Err("a relay's name starts with a lowercase letter, then letters, digits, - or _".into());
    }
    let origin = plain(Relay::default().exchange(route, |input, _| Ok(client::hello(input)?.origin)))?;
    Ok(RemoteInfo { name: name.into(), target: target.into(), origin })
}

/// Pin a relay whose origin the person has compared. Every later connection must greet with that origin.
pub fn pin_remote(root: &Path, remote: &RemoteInfo) -> Result<(), String> {
    remote::pin_as(root, &remote.name, &remote.target, &remote.origin)
}

pub fn unpin_remote(root: &Path, name: &str) -> Result<(), String> {
    remote::remove(root, name)
}

fn plain<T>(result: Result<T, SyncError>) -> Result<T, String> {
    result.map_err(|e| match e {
        SyncError::Other(e) => one_line(&e),
        SyncError::Refused => client::DENIED.into(),
    })
}

fn credentials(name: &str, password: &str) -> Result<Zeroizing<String>, String> {
    if !valid_name(name) {
        return Err("account names start with a lowercase letter, then letters, digits, - or _ (32 maximum). \"you\" is taken".into());
    }
    auth::normalized_password(password).ok_or_else(|| PASSWORD_RULE.into())
}

/// Create an account. It does not sign in.
pub fn sign_up(root: &Path, name: &str, password: &Zeroizing<String>, remote: Option<&str>) -> Result<(), String> {
    sign_up_over(name, password, &Route::find(root, remote)?)
}

#[doc(hidden)]
pub fn sign_up_over(name: &str, password: &Zeroizing<String>, route: &Route) -> Result<(), String> {
    let password = credentials(name, password)?;
    plain(Relay::default().exchange(route, |input, out| Ok(client::register(name, || Ok(password), input, out)?)))
}

/// Sign in and keep the session in the OS keychain. The device's keys are made here if it has none.
pub fn sign_in(root: &Path, name: &str, password: &Zeroizing<String>, remote: Option<&str>) -> Result<Session, String> {
    sign_in_over(root, name, password, &Route::find(root, remote)?)
}

#[doc(hidden)]
pub fn sign_in_over(root: &Path, name: &str, password: &Zeroizing<String>, route: &Route) -> Result<Session, String> {
    keychain::available(root)?;
    let password = credentials(name, password)?;
    let mut session =
        plain(Relay::default().exchange(route, |i, o| Ok(client::log_in(root, name, || Ok(password), i, o)?)))?;
    session.wrap = keychain::wrapping(root, &session, true)?;
    Ok(session)
}

/// Who is signed in on this machine: None when nobody is, or when it never used a relay, which is checked first and
/// without the keychain. The keychain may prompt.
pub fn signed_in(root: &Path) -> Result<Option<Session>, String> {
    if !has_local_relay(root) {
        return Ok(None);
    }
    let mut session = match keychain::load_with_device(root) {
        Err(e) if e == keychain::MISSING => return Ok(None),
        loaded => loaded?,
    };
    if session.wrap.is_none() && session.active() {
        session.wrap = keychain::wrapping(root, &session, true)?;
    }
    Ok(Some(session))
}

/// Set a new password with the recovery kit, on a device this account already verified. `prompt` is asked for the
/// kit and the new password, and is shown the new kit once.
pub fn recover_account(
    root: &Path,
    name: &str,
    remote: Option<&str>,
    prompt: impl FnMut(Prompt<'_>) -> Result<Zeroizing<String>, String>,
) -> Result<(), String> {
    let route = Route::find(root, remote)?;
    let done = Relay::default()
        .exchange(&route, |input, out| roster::recover(DeviceSource::Keychain(root), name, input, out, prompt));
    done.map(drop).map_err(|e| match e {
        SyncError::Refused => "The relay refused this kit.".into(),
        SyncError::Other(e) => one_line(&e),
    })
}

/// `error` means the relay no longer accepts this session: it is over here too.
pub fn session_over(error: &str) -> bool {
    error == client::DENIED
}

/// The signed-in account and this device.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct AccountInfo {
    pub name: Name,
    /// Account ID, as in [`super::Post::author`].
    pub account: String,
    pub origin: String,
    /// The pinned relay it is on. None for this machine's own.
    pub remote: Option<String>,
    /// Why its relay cannot be told, such as its pin having been removed.
    pub unpinned: Option<String>,
    /// Unix time at which the session ends.
    pub expires: i64,
    /// This device's full fingerprint. None while its wrapping key is locked.
    pub fingerprint: Option<String>,
}

/// One of the account's own devices, from its signed roster.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct OwnDevice {
    pub fingerprint: String,
    /// Its public signing key.
    pub signing: String,
    pub current: bool,
    pub expired: bool,
    pub expires: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct OrgRow {
    pub org: Name,
    /// None for an invitation not accepted yet.
    pub role: Option<Role>,
    /// This device may act in the organization.
    pub approved: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Member {
    pub name: Name,
    pub role: Role,
}

/// A device in an organization. The name and approval are the relay's word. The fingerprint is what to compare.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct OrgDevice {
    pub name: Name,
    pub signing: String,
    /// None until the device is in its account's signed roster.
    pub fingerprint: Option<String>,
    pub approved: bool,
    /// Another owner has to approve it.
    pub requires_owner: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Group {
    pub name: Name,
    pub members: Vec<Name>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct OrgThread {
    pub name: Name,
    /// This account may read it once its device is let in.
    pub access: bool,
}

/// One organization as this account may see it: a member sees their own devices, groups and threads only.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Org {
    pub org: Name,
    pub role: Role,
    /// Empty for a member, who may not list them.
    pub members: Vec<Member>,
    pub devices: Vec<OrgDevice>,
    pub groups: Vec<Group>,
    pub threads: Vec<OrgThread>,
}

/// One entry of an organization's audit log: who changed what, never what a thread says.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct AuditRow {
    pub seq: i64,
    /// Unix time by the relay's clock.
    pub at: i64,
    /// None if what the relay calls them is no name.
    pub actor: Option<Name>,
    /// The public signing key it was done with.
    pub device: String,
    pub what: String,
}

fn told(change: &Action) -> String {
    let said = serde_json::to_value(change).unwrap_or_default();
    let named = |key| said.get(key).and_then(|v| v.as_str()).is_none_or(auth::name_ok);
    if !["account", "group", "thread"].into_iter().all(named)
        || matches!(change, Action::ThreadShare { target, .. } | Action::ThreadUnshare { target, .. } if !auth::name_ok(target))
    {
        return "made a change to something without a proper name".into();
    }
    let kind = |k: &Target| if *k == Target::Group { "#" } else { "" };
    let said = match change {
        Action::Create {} => "created the organization".into(),
        Action::Invite { account } => format!("invited {account}"),
        Action::Accept {} => "joined".into(),
        Action::Remove { account } => format!("removed {account}"),
        Action::Role { account, role } => format!("changed {account}'s role to {}", role.name()),
        Action::RequestDevice {} => "asked to approve a device".into(),
        Action::Approve { account, .. } => format!("approved a device of {account}"),
        Action::Unapprove { account, .. } => format!("withdrew a device of {account}"),
        Action::Revoke { account } => format!("ended {account}'s sessions"),
        Action::Retired { account, .. } => format!("retired a device of {account}"),
        Action::GroupCreate { group } => format!("created #{group}"),
        Action::GroupAdd { group, account } => format!("added {account} to #{group}"),
        Action::GroupRemove { group, account } => format!("took {account} out of #{group}"),
        Action::ThreadCreate { thread } => format!("started {thread}"),
        Action::ThreadShare { thread, kind: k, target } => format!("shared {thread} with {}{target}", kind(k)),
        Action::ThreadUnshare { thread, kind: k, target } => format!("stopped sharing {thread} with {}{target}", kind(k)),
        Action::MembershipInit { thread, .. } => format!("set up the keys of {thread}"),
        Action::MembershipInvite { thread, account, .. } => format!("invited a device of {account} into {thread}"),
        Action::MembershipAccept { thread, .. } => format!("accepted an invitation into {thread}"),
        Action::MembershipRotate { thread, members, .. } => format!("changed the key of {thread}, {members} devices"),
        Action::MembershipSevered { thread, account, .. } => format!("lost a device of {account} from {thread}"),
        // Reads, which are never logged.
        Action::List {} | Action::Members {} | Action::Devices {} | Action::Audit {} | Action::GroupList {} | Action::ThreadList {}
        | Action::ThreadNames { .. } => {
            "read a list".into()
        }
    };
    one_line(&said)
}

/// A device in a thread's signed membership, or one invited to it.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ThreadDevice {
    pub account: String,
    pub signing: String,
    pub fingerprint: String,
    pub you: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ThreadInvited {
    /// Its account is known, and compared with the fingerprint, once it accepted. Empty before.
    pub device: ThreadDevice,
    /// What the relay calls that account. None if that is no name.
    pub name: Option<Name>,
    /// It took the invitation and waits for [`Membership::Rotate`].
    pub accepted: bool,
    pub expires: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ThreadPeople {
    pub log: String,
    pub epoch: u32,
    /// Someone left: nobody can post until a participant rotates the key.
    pub frozen: bool,
    pub members: Vec<ThreadDevice>,
    /// Fingerprints of the members that the relay says are out. The next key leaves them out.
    pub leaving: Vec<String>,
    pub invited: Vec<ThreadInvited>,
}

/// An invitation for this device. Compare the issuer's fingerprint with them before accepting.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ThreadInvite {
    pub issuer: ThreadDevice,
    pub expires: i64,
}

/// The account's organizations and threads after one round with the relay.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Refreshed {
    pub orgs: Vec<OrgRow>,
    pub index: Index,
    /// Threads shared with this account whose signed membership does not hold this device yet, as `org/thread`.
    pub waiting: Vec<String>,
    /// Every thread the relay lets this account read. One left behind is in `index` and not here.
    pub readable: Vec<String>,
}

/// Names for account IDs. A name is the relay's word and is not signed, so show the fingerprint beside it wherever
/// the person decides something. Accounts that share a name, or have none, are told apart by their IDs.
#[derive(Debug, Clone, PartialEq)]
pub struct Names {
    me: String,
    /// None for an account met without a name.
    known: BTreeMap<String, Option<Name>>,
}

impl Names {
    pub fn new(me: &AccountInfo) -> Self {
        Self { me: me.account.clone(), known: [(me.account.clone(), Some(me.name.clone()))].into() }
    }

    /// Add what the relay calls some accounts, None for one only met. It has no say in the person's own name.
    pub fn learn(&mut self, names: impl IntoIterator<Item = (String, Option<Name>)>) {
        for (id, name) in names {
            if id != self.me && (name.is_some() || !self.known.contains_key(&id)) {
                self.known.insert(id, name);
            }
        }
    }

    /// Someone here goes by `name` already.
    pub fn taken(&self, name: &str) -> bool {
        self.known.values().flatten().any(|n| **n == *name)
    }

    /// The name for `account`, with as much of its ID as tells it from others of that name, or that alone.
    pub fn who(&self, account: &str) -> String {
        if !plain_id(account) {
            return "an unknown account".into();
        }
        let name = self.known.get(account).and_then(Option::as_ref);
        let alike = self.known.iter().filter(|(id, n)| n.as_ref() == name && *id != account);
        // The relay picks the IDs too, so a fixed part of them could be the same.
        let shared = alike.map(|(id, _)| id.chars().zip(account.chars()).take_while(|(a, b)| a == b).count()).max();
        let short: String = account.chars().take(shared.map_or(4, |n| (n + 1).max(4))).collect();
        match (name, shared) {
            (None, _) => format!("account {short}…"),
            (Some(name), Some(_)) => format!("{name} ({short}…)"),
            (Some(name), None) => name.to_string(),
        }
    }
}

/// Part of an account ID can stand beside a name, so it is nothing but digits.
fn plain_id(id: &str) -> bool {
    (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RosterLine {
    Device(OwnDevice),
    Summary {},
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum PeopleLine {
    Member { account: String, signing: String, fingerprint: String, current: bool, stays: bool },
    Invite { account: String, id: Option<String>, signing: String, fingerprint: String, accepted: bool, expires: i64 },
    Summary { epoch: u32, frozen: bool },
}

fn lines<T: DeserializeOwned>(raw: &[u8]) -> Result<Vec<T>, SyncError> {
    raw.split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_slice(l).map_err(|_| "unexpected relay record".into()))
        .collect()
}

fn ask(org: Option<&str>, command: Action, input: &mut Input, out: &mut Output) -> Result<Vec<org::Item>, SyncError> {
    let mut raw = Vec::new();
    client::manage(org::Command { org: org.map(Into::into), command, offset: 0 }, input, out, &mut raw)?;
    lines(&raw)
}

fn org_rows(input: &mut Input, out: &mut Output) -> Result<Vec<OrgRow>, SyncError> {
    let items = ask(None, Action::List {}, input, out)?;
    Ok(items
        .into_iter()
        .filter_map(|i| match i {
            org::Item::Organization { org, role, approved } => Some(OrgRow { org: Name::new(&org)?, role, approved }),
            _ => None,
        })
        .collect())
}

fn org_threads(org: &str, input: &mut Input, out: &mut Output) -> Result<Vec<OrgThread>, SyncError> {
    let items = ask(Some(org), Action::ThreadList {}, input, out)?;
    Ok(items
        .into_iter()
        .filter_map(|i| match i {
            org::Item::Thread { thread, access } => Some(OrgThread { name: Name::new(&thread)?, access }),
            _ => None,
        })
        .collect())
}

impl Session {
    /// The 24 hours are over: sign in again. The local copy and its drafts stay.
    pub fn ended(&self) -> bool {
        !self.active()
    }

    pub fn account_info(&self, root: &Path) -> AccountInfo {
        let remote = self.remote(root);
        AccountInfo {
            // Signing in checked it. One kept from before a name was reserved is not shown.
            name: Name::new(&self.user.name).unwrap_or(Name("unnamed".into())),
            account: self.user.account.clone(),
            origin: self.origin.clone(),
            remote: remote.clone().ok().flatten(),
            unpinned: remote.err(),
            expires: self.user.expires,
            fingerprint: self.fingerprint().ok(),
        }
    }

    /// The pinned relay this session belongs to, by origin: the first by name if several are the same relay. None
    /// for this machine's own relay. Fails if the pin is gone, instead of starting an empty relay here.
    pub fn remote(&self, root: &Path) -> Result<Option<String>, String> {
        let pinned = super::remotes(root)?.into_iter().find(|r| r.origin == self.origin);
        match pinned {
            Some(r) => Ok(Some(r.name)),
            None if hosts_relay(root) && own_origin(root)? == self.origin => Ok(None),
            None => Err("This account's relay is no longer pinned. Add it again".into()),
        }
    }

    fn route(&self, root: &Path) -> Result<Route, String> {
        Route::find(root, self.remote(root)?.as_deref())
    }

    /// Revoke this session on the relay and forget it here. The device's keys, copies and drafts stay.
    pub fn sign_out(&self, root: &Path) -> Result<(), String> {
        self.sign_out_over(root, &self.route(root)?)
    }

    #[doc(hidden)]
    pub fn sign_out_over(&self, root: &Path, route: &Route) -> Result<(), String> {
        plain(Relay::default().exchange(route, |i, o| Ok(self.log_out(root, Forget::Session, i, o)?)))
    }

    /// Forget the session here when its relay cannot be reached. The relay honours the token until it expires.
    pub fn forget_session(&self, root: &Path) -> Result<(), String> {
        keychain::forget(root, Some(self), Forget::Session)
    }

    /// The account's own devices. Empty before [`Roster::Init`] has set up the first one.
    pub fn own_devices(&self, root: &Path) -> Result<Vec<OwnDevice>, String> {
        self.own_devices_over(root, &self.route(root)?)
    }

    #[doc(hidden)]
    pub fn own_devices_over(&self, root: &Path, route: &Route) -> Result<Vec<OwnDevice>, String> {
        self.once(root, route, |input, out| {
            self.resume(input, out)?;
            let mut raw = Vec::new();
            self.roster(Roster::List, input, out, &mut raw, |_| Err("unexpected prompt".into()))?;
            Ok(lines(&raw)?
                .into_iter()
                .filter_map(|l| match l {
                    RosterLine::Device(d) => Some(d),
                    RosterLine::Summary {} => None,
                })
                .collect())
        })
    }

    /// Change the account's own devices. `prompt` runs while the relay waits: it shows a new recovery kit once
    /// ([`Prompt::Save`], answered with the kit typed back) and asks for the kit or password a step needs.
    pub fn change_devices(
        &self,
        root: &Path,
        step: Roster<'_>,
        prompt: impl FnMut(Prompt<'_>) -> Result<Zeroizing<String>, String>,
    ) -> Result<(), String> {
        self.change_devices_over(root, step, prompt, &self.route(root)?)
    }

    #[doc(hidden)]
    pub fn change_devices_over(
        &self,
        root: &Path,
        step: Roster<'_>,
        prompt: impl FnMut(Prompt<'_>) -> Result<Zeroizing<String>, String>,
        route: &Route,
    ) -> Result<(), String> {
        self.once(root, route, |input, out| {
            self.resume(input, out)?;
            self.roster(step, input, out, &mut io::sink(), prompt).map(drop)
        })
    }

    /// Everything one organization lets this account see, over one connection.
    pub fn org(&self, root: &Path, org: &str) -> Result<Org, String> {
        self.org_over(root, org, &self.route(root)?)
    }

    #[doc(hidden)]
    pub fn org_over(&self, root: &Path, org: &str, route: &Route) -> Result<Org, String> {
        self.once(root, route, |input, out| {
            self.resume(input, out)?;
            let (org_name, role) = org_rows(input, out)?
                .into_iter()
                .find(|r| *r.org == *org && r.approved)
                .and_then(|r| Some((r.org, r.role?)))
                .ok_or("this device is not approved in the organization yet")?;
            let mut view =
                Org { org: org_name, role, members: vec![], devices: vec![], groups: vec![], threads: vec![] };
            let members = if role == Role::Member { vec![] } else { ask(Some(org), Action::Members {}, input, out)? };
            for item in members {
                if let org::Item::Member { account, role } = item
                    && let Some(name) = Name::new(&account)
                {
                    view.members.push(Member { name, role });
                }
            }
            for item in ask(Some(org), Action::Devices {}, input, out)? {
                if let org::Item::Device { account, device, approved, fingerprint, requires_owner } = item
                    && let Some(name) = Name::new(&account)
                {
                    view.devices.push(OrgDevice {
                        name,
                        signing: one_line(&device),
                        fingerprint: fingerprint.filter(|f| client::hex(f, 64)),
                        approved,
                        requires_owner,
                    });
                }
            }
            for item in ask(Some(org), Action::GroupList {}, input, out)? {
                if let org::Item::Group { group, account } = item
                    && let Some(group) = Name::new(&group)
                {
                    // Rows come sorted by group, one for each member.
                    if view.groups.last().is_none_or(|g| g.name != group) {
                        view.groups.push(Group { name: group, members: vec![] });
                    }
                    if let (Some(last), Some(name)) = (view.groups.last_mut(), account.as_deref().and_then(Name::new)) {
                        last.members.push(name);
                    }
                }
            }
            view.threads = org_threads(org, input, out)?;
            Ok(view)
        })
    }

    /// The organization's audit log, newest first, for its owners and admins.
    // ponytail: reads it whole, a page at a time. Ask from a sequence number if logs grow past some thousands.
    pub fn org_audit(&self, root: &Path, org: &str) -> Result<Vec<AuditRow>, String> {
        self.org_audit_over(root, org, &self.route(root)?)
    }

    #[doc(hidden)]
    pub fn org_audit_over(&self, root: &Path, org: &str, route: &Route) -> Result<Vec<AuditRow>, String> {
        self.once(root, route, |input, out| {
            self.resume(input, out)?;
            let items = ask(Some(org), Action::Audit {}, input, out)?;
            let mut rows: Vec<_> = items
                .into_iter()
                .filter_map(|i| match i {
                    org::Item::Audit { seq, at, actor, device, change } => {
                        Some(AuditRow { seq, at, actor: Name::new(&actor), device: one_line(&device), what: told(&change) })
                    }
                    _ => None,
                })
                .collect();
            rows.reverse();
            Ok(rows)
        })
    }

    /// Change an organization, its groups or whom a thread is shared with. The relay checks the names and the role.
    pub fn change_org(&self, root: &Path, org: &str, change: Action) -> Result<(), String> {
        self.change_org_over(root, org, change, &self.route(root)?)
    }

    #[doc(hidden)]
    pub fn change_org_over(&self, root: &Path, org: &str, change: Action, route: &Route) -> Result<(), String> {
        self.once(root, route, |input, out| {
            self.resume(input, out)?;
            ask(Some(org), change, input, out).map(drop)
        })
    }

    /// The relay's names for the accounts in a thread, by account ID, for anyone who may read it.
    pub fn thread_names(&self, root: &Path, log: &str) -> Result<BTreeMap<String, Name>, String> {
        self.thread_names_over(root, log, &self.route(root)?)
    }

    #[doc(hidden)]
    pub fn thread_names_over(&self, root: &Path, log: &str, route: &Route) -> Result<BTreeMap<String, Name>, String> {
        let (org, thread) = parts(log)?;
        self.once(root, route, |input, out| {
            self.resume(input, out)?;
            let items = ask(Some(org), Action::ThreadNames { thread: thread.into() }, input, out)?;
            Ok(items
                .into_iter()
                .filter_map(|i| match i {
                    org::Item::Name { account, name } => Some((account, Name::new(&name)?)),
                    _ => None,
                })
                .collect())
        })
    }

    /// Give up this account's own grant on a thread. Fails, saying so, if a group still gives access.
    pub fn leave_thread(&self, root: &Path, log: &str) -> Result<(), String> {
        self.leave_thread_over(root, log, &self.route(root)?)
    }

    #[doc(hidden)]
    pub fn leave_thread_over(&self, root: &Path, log: &str, route: &Route) -> Result<(), String> {
        let (org, thread) = parts(log)?;
        let leave =
            Action::ThreadUnshare { thread: thread.into(), kind: Target::Account, target: self.user.name.clone() };
        self.once(root, route, |input, out| {
            self.resume(input, out)?;
            match ask(Some(org), leave, input, out) {
                // Refused when there is no grant of its own to give up. The list below says what is left.
                Err(SyncError::Other(e)) if e == FORBIDDEN => {}
                done => drop(done?),
            }
            if org_threads(org, input, out)?.iter().any(|t| *t.name == *thread && t.access) {
                return Err("You still read this thread through a group. Ask an administrator to take you out of it".into());
            }
            Ok(())
        })
    }

    /// Who is in a thread's signed membership and who is on the way in.
    pub fn thread_people(&self, root: &Path, log: &str) -> Result<ThreadPeople, String> {
        self.thread_people_over(root, log, &self.route(root)?)
    }

    #[doc(hidden)]
    pub fn thread_people_over(&self, root: &Path, log: &str, route: &Route) -> Result<ThreadPeople, String> {
        let (org, thread) = parts(log)?;
        self.once(root, route, |input, out| {
            self.resume(input, out)?;
            let mut raw = Vec::new();
            self.membership(root, Membership::List { org, thread }, input, out, &mut raw)?;
            let mut people =
                ThreadPeople { log: log.into(), epoch: 0, frozen: false, members: vec![], leaving: vec![], invited: vec![] };
            for line in lines(&raw)? {
                match line {
                    PeopleLine::Member { account, signing, fingerprint, current, stays } => {
                        if !stays {
                            people.leaving.push(fingerprint.clone());
                        }
                        people.members.push(ThreadDevice { account, signing, fingerprint, you: current });
                    }
                    PeopleLine::Invite { account, id, signing, fingerprint, accepted, expires }
                        if client::hex(&fingerprint, 64) =>
                    {
                        // The relay's summary, not signed. Only an acceptance both sides signed comes with an account ID.
                        let device = ThreadDevice {
                            account: id.unwrap_or_default(),
                            signing: one_line(&signing),
                            fingerprint,
                            you: false,
                        };
                        people.invited.push(ThreadInvited { device, name: Name::new(&account), accepted, expires });
                    }
                    PeopleLine::Invite { .. } => {}
                    PeopleLine::Summary { epoch, frozen } => (people.epoch, people.frozen) = (epoch, frozen),
                }
            }
            Ok(people)
        })
    }

    /// The invitation waiting for this device in `log`, if there is one.
    pub fn thread_invite(&self, root: &Path, log: &str) -> Result<Option<ThreadInvite>, String> {
        self.thread_invite_over(root, log, &self.route(root)?)
    }

    #[doc(hidden)]
    pub fn thread_invite_over(&self, root: &Path, log: &str, route: &Route) -> Result<Option<ThreadInvite>, String> {
        let (org, thread) = parts(log)?;
        self.once(root, route, |input, out| {
            self.resume(input, out)?;
            send(out, &Request::Membership(membership::Command::LookupInvite { org: org.into(), thread: thread.into() }))?;
            let invite = match client::receive(input)? {
                Reply::Invite { invite } => invite,
                Reply::Forbidden => return Ok(None),
                Reply::Unauthorized => return Err(SyncError::Refused),
                _ => return Err("unexpected relay invitation reply".into()),
            };
            if !invite.valid(&self.origin, org, thread) || invite.invite.target != self.device_record()? {
                return Err("the relay sent an invitation that is not for this device".into());
            }
            let issuer = &invite.invite.issuer;
            Ok(Some(ThreadInvite {
                issuer: ThreadDevice {
                    account: issuer.account.clone(),
                    signing: issuer.signing.clone(),
                    fingerprint: issuer.fingerprint(),
                    you: false,
                },
                expires: invite.invite.expires,
            }))
        })
    }

    /// Start, invite to, accept, rotate or confirm a thread's signed membership.
    pub fn change_thread(&self, root: &Path, step: Membership<'_>) -> Result<(), String> {
        self.change_thread_over(root, step, &self.route(root)?)
    }

    #[doc(hidden)]
    pub fn change_thread_over(&self, root: &Path, step: Membership<'_>, route: &Route) -> Result<(), String> {
        self.once(root, route, |input, out| {
            self.resume(input, out)?;
            self.membership(root, step, input, out, &mut io::sink()).map(drop)
        })
    }

    /// The organizations, and every readable thread caught up, `skip` excepted: the open one follows itself.
    /// A thread that cannot be read yet is in `waiting`. Sends no draft.
    // ponytail: one connection for each thread. Read several logs on one pipe if people share dozens.
    pub fn refresh(&self, root: &Path, skip: Option<&str>) -> Result<Refreshed, String> {
        self.refresh_over(root, skip, &self.route(root)?)
    }

    #[doc(hidden)]
    pub fn refresh_over(&self, root: &Path, skip: Option<&str>, route: &Route) -> Result<Refreshed, String> {
        let (orgs, logs) = self.once(root, route, |input, out| {
            self.resume(input, out)?;
            let orgs = org_rows(input, out)?;
            let mut logs = Vec::new();
            for row in orgs.iter().filter(|r| r.approved) {
                let readable = org_threads(&row.org, input, out)?.into_iter().filter(|t| t.access);
                logs.extend(readable.map(|t| format!("{}/{}", row.org, t.name)));
            }
            Ok((orgs, logs))
        })?;
        for log in logs.iter().filter(|log| Some(log.as_str()) != skip && parts(log).is_ok()) {
            let pulled = self.once(root, route, |input, out| self.pull(root, log, input, out).map(drop));
            // A lost connection or session ends the round. Any other failure is this thread's own.
            match pulled {
                Err(e) if client::disconnected(&e) || e == client::DENIED => return Err(e),
                _ => {}
            }
        }
        let index = self.threads(root)?;
        let unverified = |log: &&String| !index.threads.iter().any(|t| t.log == **log && t.verified);
        let waiting = logs.iter().filter(unverified).cloned().collect();
        Ok(Refreshed { orgs, index, waiting, readable: logs })
    }
}
