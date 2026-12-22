//! What the relay screens ask of `mallee::relay::ui`. Every call may block on ssh, SQLite or the keychain, so it
//! only ever runs in the background. Tests answer these themselves.
use mallee::relay::ui::{self, AccountInfo, AuditRow, Name, Org, OrgAction, OwnDevice, Drafts, Handoff, Index, LiveUpdate, PresencePeer, PublishOutcome, Reader, Review, Refreshed, RemoteInfo, ThreadInvite, ThreadPeople, ThreadRow, Zeroizing};
use mallee::relay::{Membership, Prompt, Roster, client::Session};
use std::{
    collections::BTreeMap,
    any::Any,
    path::PathBuf,
    sync::{Arc, mpsc},
};

/// What a step asks the person for while the relay waits.
pub(crate) enum Secret {
    /// A new recovery kit, shown this once. The answer is the kit, given back.
    Save(Zeroizing<String>),
    Kit,
    Password,
    NewPassword,
    ConfirmPassword,
}

/// Asks the person, from a background thread, and waits. An error is a refusal: nothing changes then.
pub(crate) type Ask = Box<dyn FnMut(Secret) -> Result<Zeroizing<String>, String> + Send>;

fn prompt(mut ask: Ask) -> impl FnMut(Prompt<'_>) -> Result<Zeroizing<String>, String> {
    move |p| {
        let secret = match p {
            Prompt::Save(kit) => Secret::Save(Zeroizing::new(kit.to_owned())),
            Prompt::Code => Secret::Kit,
            Prompt::Password => Secret::Password,
            Prompt::NewPassword => Secret::NewPassword,
            Prompt::ConfirmPassword => Secret::ConfirmPassword,
        };
        ask(secret)
    }
}

/// A change to the account's own devices. A fingerprint is the whole one the person compared.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DeviceStep {
    Init(String),
    Request(String),
    Approve(String),
    Retire(String),
    Replace(String),
    Renew,
    Backup,
    Check,
}

/// A change the person asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
    Devices(DeviceStep),
    Org(String, OrgAction),
    /// Start `org/thread`, this device alone in it.
    Start(String),
    Thread(String, ThreadStep),
    Leave(String),
}

/// A change to a thread's signed membership. A fingerprint is the whole one the person compared.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ThreadStep {
    Init,
    Invite(String, String),
    Accept(String),
    /// A new key, for exactly who was shown to stay and to come in. It fails if that changed since.
    Rotate(NewKey),
    /// The drafts held for an earlier audience go to the one that was shown, by its epoch and head.
    Confirm(u32, String),
}

/// Whom a new key is for, and whom it leaves out: who they are said to be, and their whole fingerprints.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NewKey {
    pub joins: Vec<(String, String)>,
    pub stays: Vec<(String, String)>,
    pub leaves: Vec<(String, String)>,
}

/// A followed thread's updates, and what ends it when dropped.
pub(crate) type Watching = (mpsc::Receiver<LiveUpdate>, Aside);

/// Dropped on a thread of its own, wherever it is let go: ending a subscription waits up to a quarter of a second.
pub(crate) struct Aside(pub Option<Box<dyn Any + Send>>);

impl Drop for Aside {
    fn drop(&mut self) {
        let inner = self.0.take();
        std::thread::spawn(move || drop(inner));
    }
}

fn parts(log: &str) -> Result<(&str, &str), String> {
    log.split_once('/').ok_or_else(|| "not a relay thread".into())
}

/// Before anyone is signed in.
pub(crate) trait Door: Send + Sync {
    /// Who is signed in. Without a relay on this machine it answers None and never touches the keychain.
    fn signed_in(&self) -> Result<Option<Arc<dyn Api>>, String>;
    fn remotes(&self) -> Result<Vec<RemoteInfo>, String>;
    /// This machine keeps a relay of its own.
    fn hosts_relay(&self) -> bool;
    fn probe(&self, name: &str, target: &str) -> Result<RemoteInfo, String>;
    fn pin(&self, remote: &RemoteInfo) -> Result<(), String>;
    fn sign_up(&self, name: &str, password: &Zeroizing<String>, remote: Option<&str>) -> Result<(), String>;
    fn sign_in(&self, name: &str, password: &Zeroizing<String>, remote: Option<&str>) -> Result<Arc<dyn Api>, String>;
    fn recover(&self, name: &str, remote: Option<&str>, ask: Ask) -> Result<(), String>;
}

/// One signed-in session.
pub(crate) trait Api: Send + Sync {
    fn info(&self) -> AccountInfo;
    fn sign_out(&self) -> Result<(), String>;
    /// Forget the session on this machine alone, when its relay cannot be reached.
    fn forget(&self) -> Result<(), String>;
    fn devices(&self) -> Result<Vec<OwnDevice>, String>;
    fn org(&self, org: &str) -> Result<Org, String>;
    fn audit(&self, org: &str) -> Result<Vec<AuditRow>, String>;
    /// Organizations and threads after one round with the relay, `skip` not read.
    fn refresh(&self, skip: Option<&str>) -> Result<Refreshed, String>;
    /// This machine's copy, without the network.
    fn threads(&self) -> Result<Index, String>;
    fn watch(&self, log: &str) -> Result<Watching, String>;
    fn presence(&self, log: &str) -> Result<Vec<PresencePeer>, String>;
    fn mark_read(&self, reader: &Reader) -> Result<(), String>;
    /// Sends the thread's ready drafts. Fails if one is held.
    fn sync(&self, log: &str) -> Result<ThreadRow, String>;
    fn people(&self, log: &str) -> Result<ThreadPeople, String>;
    /// The relay's names for the people in it, by account ID.
    fn names(&self, log: &str) -> Result<BTreeMap<String, Name>, String>;
    fn invite(&self, log: &str) -> Result<Option<ThreadInvite>, String>;
    /// Who would get `text`, and the code that approves exactly that. Nothing is sent.
    fn review(&self, log: &str, text: &str) -> Result<Review, String>;
    fn publish(&self, log: &str, text: &str, code: &str) -> Result<PublishOutcome, String>;
    fn drafts(&self, log: &str) -> Result<Drafts, String>;
    /// A post quoted for one agent's `conversation`. Nothing is delivered.
    fn handoff(&self, log: &str, seq: i64, agent: &str, conversation: Option<&str>) -> Result<Handoff, String>;
    fn act(&self, step: &Step, ask: Ask) -> Result<(), String>;
}

pub(crate) struct Live {
    pub root: PathBuf,
}

struct SignedIn {
    root: PathBuf,
    session: Arc<Session>,
}

impl Live {
    fn api(&self, session: Session) -> Arc<dyn Api> {
        Arc::new(SignedIn { root: self.root.clone(), session: Arc::new(session) })
    }
}

impl Door for Live {
    fn signed_in(&self) -> Result<Option<Arc<dyn Api>>, String> {
        Ok(ui::signed_in(&self.root)?.filter(|s| !s.ended()).map(|s| self.api(s)))
    }
    fn remotes(&self) -> Result<Vec<RemoteInfo>, String> {
        ui::remotes(&self.root)
    }
    fn hosts_relay(&self) -> bool {
        ui::hosts_relay(&self.root)
    }
    fn probe(&self, name: &str, target: &str) -> Result<RemoteInfo, String> {
        ui::probe_remote(name, target)
    }
    fn pin(&self, remote: &RemoteInfo) -> Result<(), String> {
        ui::pin_remote(&self.root, remote)
    }
    fn sign_up(&self, name: &str, password: &Zeroizing<String>, remote: Option<&str>) -> Result<(), String> {
        ui::sign_up(&self.root, name, password, remote)
    }
    fn sign_in(&self, name: &str, password: &Zeroizing<String>, remote: Option<&str>) -> Result<Arc<dyn Api>, String> {
        ui::sign_in(&self.root, name, password, remote).map(|s| self.api(s))
    }
    fn recover(&self, name: &str, remote: Option<&str>, ask: Ask) -> Result<(), String> {
        ui::recover_account(&self.root, name, remote, prompt(ask))
    }
}

impl Api for SignedIn {
    fn info(&self) -> AccountInfo {
        self.session.account_info(&self.root)
    }
    fn sign_out(&self) -> Result<(), String> {
        self.session.sign_out(&self.root)
    }
    fn forget(&self) -> Result<(), String> {
        self.session.forget_session(&self.root)
    }
    fn devices(&self) -> Result<Vec<OwnDevice>, String> {
        self.session.own_devices(&self.root)
    }
    fn org(&self, org: &str) -> Result<Org, String> {
        self.session.org(&self.root, org)
    }
    fn audit(&self, org: &str) -> Result<Vec<AuditRow>, String> {
        self.session.org_audit(&self.root, org)
    }
    fn refresh(&self, skip: Option<&str>) -> Result<Refreshed, String> {
        self.session.refresh(&self.root, skip)
    }
    fn threads(&self) -> Result<Index, String> {
        self.session.threads(&self.root)
    }
    fn watch(&self, log: &str) -> Result<Watching, String> {
        let remote = self.session.remote(&self.root)?;
        let (rx, stop) = ui::watch_thread(self.root.clone(), self.session.clone(), log.into(), remote)?.into_parts();
        Ok((rx, Aside(Some(Box::new(stop)))))
    }
    fn presence(&self, log: &str) -> Result<Vec<PresencePeer>, String> {
        self.session.presence_peers(&self.root, log, self.session.remote(&self.root)?.as_deref())
    }
    fn names(&self, log: &str) -> Result<BTreeMap<String, Name>, String> {
        self.session.thread_names(&self.root, log)
    }
    fn mark_read(&self, reader: &Reader) -> Result<(), String> {
        self.session.mark_read(&self.root, reader)
    }
    fn sync(&self, log: &str) -> Result<ThreadRow, String> {
        self.session.sync_thread(&self.root, log, self.session.remote(&self.root)?.as_deref())
    }
    fn people(&self, log: &str) -> Result<ThreadPeople, String> {
        self.session.thread_people(&self.root, log)
    }
    fn invite(&self, log: &str) -> Result<Option<ThreadInvite>, String> {
        self.session.thread_invite(&self.root, log)
    }
    fn review(&self, log: &str, text: &str) -> Result<Review, String> {
        self.session.review(&self.root, log, text.as_bytes())
    }
    fn publish(&self, log: &str, text: &str, code: &str) -> Result<PublishOutcome, String> {
        self.session.publish_reviewed(&self.root, log, text.as_bytes(), code, self.session.remote(&self.root)?.as_deref())
    }
    fn drafts(&self, log: &str) -> Result<Drafts, String> {
        self.session.drafts(&self.root, log)
    }
    fn handoff(&self, log: &str, seq: i64, agent: &str, conversation: Option<&str>) -> Result<Handoff, String> {
        self.session.handoff(&self.root, log, seq, agent, None, conversation)
    }
    fn act(&self, step: &Step, ask: Ask) -> Result<(), String> {
        match step {
            Step::Devices(step) => {
                let step = match step {
                    DeviceStep::Init(f) => Roster::Init(f),
                    DeviceStep::Request(f) => Roster::Request(f),
                    DeviceStep::Approve(f) => Roster::Approve(f),
                    DeviceStep::Retire(f) => Roster::Retire(f),
                    DeviceStep::Replace(f) => Roster::Replace(f),
                    DeviceStep::Renew => Roster::Renew,
                    DeviceStep::Backup => Roster::Backup,
                    DeviceStep::Check => Roster::Check,
                };
                self.session.change_devices(&self.root, step, prompt(ask))
            }
            Step::Org(org, action) => self.session.change_org(&self.root, org, action.clone()),
            Step::Start(log) => {
                let (org, thread) = parts(log)?;
                self.session.change_org(&self.root, org, OrgAction::ThreadCreate { thread: thread.into() })?;
                self.session.change_thread(&self.root, Membership::Init { org, thread })
            }
            Step::Thread(log, step) => {
                let (org, thread) = parts(log)?;
                let mut devices = vec![];
                let step = match step {
                    ThreadStep::Init => Membership::Init { org, thread },
                    ThreadStep::Invite(account, fingerprint) => Membership::Invite { org, thread, account, fingerprint },
                    ThreadStep::Accept(issuer_fingerprint) => Membership::Accept { org, thread, issuer_fingerprint },
                    ThreadStep::Rotate(key) => {
                        devices.extend(key.joins.iter().chain(&key.stays).map(|(_, fingerprint)| fingerprint.clone()));
                        Membership::Admit { org, thread, devices: &devices }
                    }
                    ThreadStep::Confirm(epoch, head) => Membership::Confirm { org, thread, reviewed: Some((*epoch, head)) },
                };
                self.session.change_thread(&self.root, step)
            }
            Step::Leave(log) => self.session.leave_thread(&self.root, log),
        }
    }
}
