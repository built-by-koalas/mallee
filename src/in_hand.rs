//! Each project's threads as this app last had them in hand, the last first, each with its tabs and the one in
//! front: a file a project, written as they change. With two mallees on one project the last change wins, and
//! neither moves the other. Not the desktop's, which can be open beside this one.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mallee::drafts::{keep, kept};
use mallee::files::turn;
use mallee::session::{config_file, head, matches_conversation};
use mallee::types::ConversationHead;
use mallee::{mux, readers};
use sha2::{Digest, Sha256};

use crate::tabs::Tab;
use crate::{App, review, terminals};

/// Threads whose tabs are kept.
const THREADS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Thread {
    pub id: String,
    pub agent: String,
    pub cwd: String,
    pub tabs: Vec<Tab>,
    pub front: usize,
    /// a terminal beside the thread
    pub split: Option<Tab>,
    /// its terminals' shells, by their number
    pub shells: HashMap<u32, Shell>,
    /// the tmux server they ran on; none once they were closed with their mallee
    pub server: String,
}

/// A terminal's tmux session and the mark its mallee left on it, both empty where one is to be started.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Shell {
    pub session: String,
    pub mark: String,
}

fn file(common: &Path) -> PathBuf {
    let name: String = Sha256::digest(common.as_os_str().as_encoded_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    config_file("terminal-places").join(name)
}

/// The kept threads changed, no other mallee's change between the read and the write; as they were where `f` says
/// that it changed none.
fn change(file: &Path, f: impl FnOnce(&mut Vec<Thread>) -> bool) -> Result<(), String> {
    let _turn = turn(file)?;
    let mut all: Vec<Thread> = kept(file);
    if f(&mut all) { keep(file, &all).map_err(|e| e.to_string())?; }
    Ok(())
}

/// `t` in hand now.
fn put(all: &mut Vec<Thread>, t: Thread) {
    all.retain(|o| o.id != t.id);
    all.insert(0, t);
    all.truncate(THREADS);
}

/// This agent's thread last in hand in this folder, its agent let go of by a mallee whose terminal was closed.
/// None where there is none to open; why, where another has it.
pub fn last(agent: &str) -> Result<Option<ConversationHead>, String> {
    let root = PathBuf::from(mallee::sub::root()?);
    let common = mallee_branches::common_dir(&root).unwrap_or_else(|| root.join(".git"));
    let (root, archived) = (root.to_string_lossy().into_owned(), mallee::kept::ids("archived"));
    let all: Vec<Thread> = kept(&file(&common));
    let Some(c) = all.iter().filter(|t| t.agent == agent && t.cwd == root && !archived.contains(&t.id))
        .find_map(|t| readers::find(Some(agent), std::slice::from_ref(&root), &t.id)) else { return Ok(None) };
    free(c).map(Some)
}

/// This conversation to be taken up here, once no other mallee has its agent.
pub fn free(c: readers::Conversation) -> Result<ConversationHead, String> {
    let here = mux::panes(&c.cwd);
    // no one of them to ask for
    if here.iter().filter(|p| p.alive != Some(false) && matches_conversation(p, &c)).count() > 1 {
        return Err("This thread is open in two places · close one of them first".into());
    }
    let h = head(c, &here);
    mux::ask_free(&h.pane)?;
    Ok(ConversationHead { pane: String::new(), ..h })
}

impl App {
    fn in_hand(&self) -> Option<Thread> {
        let c = self.session.conv.as_ref()?;
        let row = &self.tabs.strip;
        // jobs and previews are there only while they run
        let stays = |t: &&Tab| !matches!(t, Tab::Job(_) | Tab::Preview(_));
        let tabs: Vec<Tab> = row.open.iter().filter(stays).cloned().collect();
        Some(Thread {
            id: c.id.clone(),
            agent: c.agent.to_string(),
            cwd: self.session.root.to_string_lossy().into_owned(),
            front: tabs.iter().position(|t| *t == row.open[row.active]).unwrap_or(0),
            split: row.split.as_ref().filter(stays).cloned(),
            // (one whose shell ended has none)
            shells: tabs.iter().filter_map(|t| match t {
                Tab::Terminal(n) => Some(self.shell(*n)).filter(|s| self.tabs.shells.contains(s))
                    .map(|session| (*n, Shell { session, mark: terminals::mark().into() }))
                    .or_else(|| row.shells.get(n).filter(|s| s.is_empty()).map(|_| (*n, Shell::default()))),
                _ => None,
            }).collect(),
            server: self.tabs.server.clone(),
            tabs,
        })
    }

    /// Written when it is not as this mallee last wrote it.
    pub(super) fn keep_in_hand(&mut self) {
        let Some(now) = self.in_hand().filter(|t| self.kept_in_hand.as_ref() != Some(t)) else { return };
        if !self.says(&now) { return; }
        if let Err(e) = change(&file(&self.session.common), |all| { put(all, now.clone()); true }) { crate::log(format!("keep the thread in hand: {e}")); }
        self.kept_in_hand = Some(now);
    }

    /// opencode's window alone says its conversation, and /new leaves the one mallee last saw there: its place is kept
    /// only while the window says this one. Asked again a second later where it doesn't.
    fn says(&mut self, t: &Thread) -> bool {
        if t.agent != "opencode" { return true; }
        if self.unsaid.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) { return false; }
        let pane = self.session.pane();
        let says = !pane.is_empty() && mux::tagged(&pane, "session") == t.id;
        self.unsaid = (!says).then(Instant::now);
        says
    }

    /// The tabs this thread had, where it has none here. The one in front only while nothing is being written.
    pub(super) fn tabs_again(&mut self, id: &str) {
        let all: Vec<Thread> = kept(&file(&self.session.common));
        let here = self.session.root.to_string_lossy();
        // (another worktree's tabs show its files, not these)
        let Some(t) = all.into_iter().find(|t| t.id == id && t.cwd == here && t.tabs.first() == Some(&Tab::Thread)) else { return };
        let front = t.tabs.get(t.front).cloned();
        let now = if t.shells.is_empty() { String::new() } else { terminals::server() };
        let mut shells = HashMap::new();
        let mut open: Vec<Tab> = vec![];
        for tab in &t.tabs {
            let there = match tab {
                Tab::Terminal(n) => match t.shells.get(n) {
                    None => false,
                    Some(s) if terminals::take(s) => {
                        if !self.tabs.shells.contains(&s.session) { self.tabs.shells.push(s.session.clone()); }
                        self.tabs.server = now.clone();
                        shells.insert(*n, s.session.clone());
                        true
                    }
                    // gone with its mallee, or with the computer: a new one, once the tab is opened. Not one that
                    // ended by itself, nor a name that is no shell's of a mallee's
                    Some(s) => {
                        let again = s.session.is_empty() || s.session.starts_with("mallee-shell-") && (t.server.is_empty() || t.server != now);
                        if again { shells.insert(*n, String::new()); }
                        again
                    }
                },
                tab => self.still(tab),
            };
            if there && !open.contains(tab) { open.push(tab.clone()); }
        }
        if open.len() < 2 { return; }
        let front = front.and_then(|f| open.iter().position(|t| *t == f)).unwrap_or(0);
        let row = &mut self.tabs.strip;
        row.split = t.split.filter(|t| matches!(t, Tab::Terminal(_)) && open.contains(t));
        (row.open, row.shells) = (open, shells);
        let writing = !self.input.text.is_empty() && self.put_back.as_ref() != Some(&self.input);
        if front > 0 && !writing && !self.is_koala() { self.select_tab(front); }
        self.session.dirty = true;
    }

    /// What this tab shows is still there.
    fn still(&self, tab: &Tab) -> bool {
        let common = &self.session.common;
        let named = |n: &str| mallee::notes::checked(n).is_ok();
        match tab {
            Tab::Thread => true,
            Tab::File(path) => self.checkout().join(path).is_file(),
            Tab::Diff { slug, .. } => matches!(slug.as_str(), review::CHANGES | review::UNCOMMITTED)
                || slug.starts_with("worktree")
                || !slug.contains('/') && common.join("mallee-review/reviews").join(format!("{slug}.json")).is_file(),
            Tab::Note { slug, mine, .. } => {
                let dir = if *mine { Some(mallee::notes::global_dir()) } else { mallee::notes::repo_dir_in(&self.session.root) };
                named(slug) && dir.is_some_and(|d| d.join(format!("{slug}.md")).is_file())
            }
            Tab::Design(name) => named(name) && common.join("mallee-designs").join(format!("{name}.mled")).is_file(),
            Tab::Terminal(_) | Tab::Job(_) | Tab::Preview(_) => false,
        }
    }

    /// Before it ends for another mallee: whether each shell that runs here is written down for that one.
    pub(super) fn keep_shells(&mut self) -> bool {
        self.tabs.shells.retain(|s| terminals::mine(s));
        self.keep_in_hand();
        let all: Vec<Thread> = kept(&file(&self.session.common));
        self.tabs.shells.iter().all(|s| all.iter().any(|t| t.shells.values().any(|k| k.session == *s)))
    }

    /// As mallee closes its shells: their tabs get new ones when their thread is opened again.
    pub(super) fn start_again(&mut self) {
        if self.tabs.shells.is_empty() { return; }
        let closed = change(&file(&self.session.common), |all| {
            let mut changed = false;
            for t in all.iter_mut().filter(|t| t.shells.values().any(|s| self.tabs.shells.contains(&s.session))) {
                (t.server, changed) = (String::new(), true);
            }
            changed
        });
        if let Err(e) = closed { crate::log(format!("keep the closed shells: {e}")); }
    }
}

#[cfg(test)]
#[test]
fn the_thread_in_hand_is_first_and_the_oldest_go() {
    let t = |id: usize| Thread { id: id.to_string(), ..Default::default() };
    let mut all = vec![];
    for id in 0..THREADS + 1 { put(&mut all, t(id)); }
    put(&mut all, Thread { front: 1, ..t(7) });
    assert_eq!((all[0].id.as_str(), all[0].front, all.len()), ("7", 1, THREADS));
    assert!(!all.iter().any(|t| t.id == "0") && all.iter().filter(|t| t.id == "7").count() == 1);
}

#[cfg(test)]
#[test]
fn of_two_mallees_that_write_at_once_neither_loses_its_thread() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("places");
    std::thread::scope(|s| for who in ["a", "b"] {
        let file = &file;
        s.spawn(move || for n in 0..THREADS / 2 {
            change(file, |all| { put(all, Thread { id: format!("{who}{n}"), ..Default::default() }); true }).unwrap();
        });
    });
    assert_eq!(kept::<Vec<Thread>>(&file).len(), THREADS);
}
