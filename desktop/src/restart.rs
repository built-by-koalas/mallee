//! Where you were, so the next start opens there: the thread or page, and each thread's tabs. Written as it changes,
//! for the app may be ended at any time.
use crate::{Shell, ThreadKey, relay, tabs::Tab};
use gpui::{Context, Global};
use mallee::drafts;
use serde::{Deserialize, Serialize};
use std::{fs::{self, File, TryLockError}, io, path::{Path, PathBuf}, time::{Duration, Instant}};

/// The folder of what the app keeps for its next start. Without it, as in most tests, nothing is kept.
pub(crate) struct Keeps(pub PathBuf);
impl Global for Keeps {}

/// How long an app that is ending is waited for: a restart starts the new one before the old one is gone.
pub(crate) const ENDING: Duration = Duration::from_secs(5);

/// The one app that keeps its words in `dir`, for as long as the file is held; None while another is. Two would each
/// send the same queue, and write over each other's words. The system lets go of the lock however the app ends.
pub(crate) fn only_one(dir: &Path, wait: Duration) -> io::Result<Option<File>> {
    fs::create_dir_all(dir)?;
    let file = File::options().create(true).append(true).open(dir.join("desktop-open"))?;
    let until = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
}

/// How long a thread that is not listed yet is waited for: some agents' histories are slow to read.
const WAIT: Duration = Duration::from_secs(5);

/// How many threads' tabs are kept, the ones opened last.
const THREADS: usize = 200;

/// What was shown in place of a thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Page {
    /// The root of the project whose notes (none for yours), and the note open.
    Notes(Option<PathBuf>, Option<String>),
    /// The project's name and root, and the design open.
    Designs((String, PathBuf), Option<String>),
    /// New thread, or New koala.
    New { koala: bool },
    Account,
    Org(String),
    /// A team thread, by its log.
    Team(String),
    Machines,
    /// The workflows of the project with this root.
    Factory(PathBuf),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Kept {
    /// The project's root.
    project: String,
    thread: Option<ThreadKey>,
    page: Option<Page>,
    /// Each thread's tabs and which was in front, 0 being the thread.
    tabs: Vec<(ThreadKey, Vec<Tab>, usize)>,
}

/// What the last run left, while it is brought back.
#[derive(Default)]
pub(crate) struct Resume {
    /// Nothing is written down until the thread or page of the last run is open.
    pub on: bool,
    wait: Option<gpui::Task<()>>,
    /// The account's page, which waits for who is signed in while the person stays where they are.
    pub account: Option<Page>,
    /// The thread being selected has a page put over it at once.
    under: bool,
}

impl Shell {
    pub(crate) fn start_keeping(&mut self, cx: &mut Context<Self>) {
        let Some(Keeps(dir)) = cx.try_global() else { return };
        self.kept = drafts::kept(&dir.join("desktop-place"));
        self.resume.on = true;
        cx.observe_self(|shell, cx| shell.keep_place(cx)).detach();
    }

    /// Nothing is open yet, by the person or otherwise.
    fn nowhere(&self) -> bool {
        self.selected.is_none() && self.new_thread.is_none() && self.no_page()
    }

    /// Whether the selected thread is, or is about to be, what the person sees: one behind a page is not read by it.
    pub(crate) fn thread_shows(&self) -> bool {
        self.no_page() && !self.resume.under && self.resume.account.is_none()
    }

    fn no_page(&self) -> bool {
        !self.in_notes && !self.in_designs && self.machines.is_none() && self.page.is_none()
    }

    /// Opens what was open when the app last ended. True while its thread is not listed yet.
    fn resume(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.resume.on {
            return false;
        }
        let Some(data) = &self.data else { return true };
        if !self.nowhere() {
            self.resume = Resume::default();
            return false;
        }
        if let Some(i) = data.projects.iter().position(|p| p.root == self.kept.project) {
            self.project = i;
        }
        if let Some(key) = &self.kept.thread {
            match data.now(key) {
                Some(key) => {
                    self.resume.under = self.kept.page.is_some();
                    self.select(key, cx);
                }
                None if self.awaited(key) => {
                    self.resume.wait.get_or_insert_with(|| {
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(WAIT).await;
                            this.update(cx, |shell, cx| {
                                shell.kept.thread = None;
                                shell.show_listed(cx);
                            })
                            .ok();
                        })
                    });
                    return true;
                }
                None => {}
            }
        }
        self.resume.on = false;
        match self.kept.page.clone() {
            Some(Page::Notes(root, slug)) => self.resume_notes(root, slug, cx),
            Some(Page::Designs(place, slug)) => self.resume_designs(place, slug, cx),
            Some(Page::New { koala }) => self.open_new_thread(koala, "", cx),
            Some(Page::Machines) => self.open_machines(crate::machines::At::List, cx),
            Some(Page::Factory(root)) => {
                if let Some(i) = self.data.as_ref().and_then(|d| d.projects.iter().position(|p| root == std::path::Path::new(&p.root))) {
                    self.open_factory(i, cx);
                }
            }
            page @ Some(Page::Account | Page::Org(_) | Page::Team(_)) => {
                self.resume.account = page;
                self.resume_account(cx);
            }
            None => {}
        }
        self.resume.under = false;
        false
    }

    /// Whether the thread is there and only not listed yet: runs are read after the first listing.
    fn awaited(&self, key: &ThreadKey) -> bool {
        match key {
            ThreadKey::Transcript(_, file) => file.exists(),
            ThreadKey::Pane(pane) => crate::factory::is_run_pane(pane) && !self.runs_read(&self.kept.project),
        }
    }

    /// After each reading of the sidebar: where the person is, or was when the app last ended.
    pub(crate) fn show_listed(&mut self, cx: &mut Context<Self>) {
        self.settle_new_threads(cx);
        if !self.resume(cx) && !self.follow_new_thread(cx) {
            self.open_selected(cx);
        }
    }

    /// The account's page once it is known who is signed in, unless the person has gone to another page.
    pub(crate) fn resume_account(&mut self, cx: &mut Context<Self>) {
        let Some(relay) = &self.relay else { return };
        if relay.read(cx).me.is_none() {
            // Nobody is, or it can't be told: there is nothing to wait for.
            if relay.read(cx).asked() {
                self.resume.account = None;
            }
            return;
        }
        let free = self.no_page() && self.new_thread.as_ref().is_none_or(|v| v.read(cx).blank());
        match self.resume.account.take().filter(|_| free) {
            Some(Page::Org(org)) => self.open_org(org, cx),
            Some(Page::Team(log)) => self.open_team(log, cx),
            Some(_) => self.open_account(cx),
            None => {}
        }
    }

    /// The thread's tabs of the last run, the first time it is shown.
    pub(crate) fn resume_tabs(&mut self) {
        let (Some(key), Some(data)) = (&self.selected, &self.data) else { return };
        if self.tabs.contains_key(key) {
            return;
        }
        let kept = self.kept.tabs.iter_mut().find(|(old, ..)| data.now(old).as_ref() == Some(key));
        if let Some((old, other, active)) = kept {
            old.clone_from(key);
            self.tabs.insert(key.clone(), crate::tabs::Tabs::back(other.clone(), *active));
        }
    }

    fn place(&self, cx: &gpui::App) -> Kept {
        let page = if self.in_notes {
            self.notes.as_ref().map(|v| v.read(cx).at()).map(|(root, slug)| Page::Notes(root, slug))
        } else if self.in_designs {
            self.designs.as_ref().map(|v| v.read(cx).at()).map(|(place, slug)| Page::Designs(place, slug))
        } else {
            match (&self.page, &self.new_thread) {
                _ if self.machines.is_some() => Some(Page::Machines),
                (Some(relay::Page::Factory(page)), _) => Some(Page::Factory(page.read(cx).root().to_owned())),
                (Some(relay::Page::Team(page)), _) => Some(Page::Team(page.read(cx).log.clone())),
                (Some(relay::Page::Account(_)), _) => Some(Page::Account),
                (Some(relay::Page::Org(page)), _) => Some(Page::Org(page.read(cx).org.clone())),
                // The thread behind it is what there is to come back to.
                (Some(relay::Page::SignIn(_) | relay::Page::Share(_)), _) => None,
                (None, Some(new)) => Some(new.read(cx)).filter(|v| !v.offered).map(|v| Page::New { koala: v.koala }),
                (None, None) => None,
            }
        };
        // Until it is back, the app may be ended.
        let page = page.or_else(|| self.resume.account.clone());
        // Tabs of threads not opened since the start are kept as they were.
        let mut tabs = self.kept.tabs.clone();
        for (key, open) in &self.tabs {
            let (other, active) = open.kept();
            match tabs.iter_mut().find(|(k, ..)| k == key) {
                Some(kept) => (kept.1, kept.2) = (other, active),
                None => tabs.push((key.clone(), other, active)),
            }
        }
        tabs.retain(|(_, other, _)| !other.is_empty());
        tabs.drain(..tabs.len().saturating_sub(THREADS));
        let project = self.project().map_or_else(|| self.kept.project.clone(), |p| p.root.clone());
        Kept { project, thread: self.selected.clone(), page, tabs }
    }

    pub(crate) fn keep_place(&mut self, cx: &mut Context<Self>) {
        if self.resume.on && self.nowhere() {
            return;
        }
        // The person went to another page.
        if !self.no_page() {
            self.resume.account = None;
        }
        let Some(Keeps(dir)) = cx.try_global() else { return };
        let now = self.place(cx);
        if now != self.kept {
            // Nothing to say when it can't be: the next start opens the newest thread.
            drafts::keep(&dir.join("desktop-place"), &now).ok();
            self.kept = now;
        }
    }
}

#[cfg(test)]
mod tests;
