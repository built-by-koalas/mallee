//! What the relay screens ask of `mallee::relay::ui`. Every call may block on ssh, SQLite or the keychain, so it
//! only ever runs in the background. Tests answer these themselves.
use mallee::relay::ui::{self, AccountInfo, AuditRow, Org, OrgAction, OwnDevice, Refreshed, RemoteInfo, Zeroizing};
use mallee::relay::{Prompt, Roster, client::Session};
use std::{path::PathBuf, sync::Arc};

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
        }
    }
}
