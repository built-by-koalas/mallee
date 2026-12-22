//! What the relay screens ask of `mallee::relay::ui`. Every call may block on ssh, SQLite or the keychain, so it
//! only ever runs in the background. Tests answer these themselves.
use mallee::relay::ui::{self, AccountInfo, RemoteInfo, Zeroizing};
use mallee::relay::{Prompt, client::Session};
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

fn prompt(mut ask: Ask) -> impl FnMut(Prompt<'_>) -> Result<String, String> {
    move |p| {
        let secret = match p {
            Prompt::Save(kit) => Secret::Save(Zeroizing::new(kit.to_owned())),
            Prompt::Code => Secret::Kit,
            Prompt::Password => Secret::Password,
            Prompt::NewPassword => Secret::NewPassword,
            Prompt::ConfirmPassword => Secret::ConfirmPassword,
        };
        ask(secret).map(|answer| answer.to_string())
    }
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
}
