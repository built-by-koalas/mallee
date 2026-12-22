//! Each project's threads as this app last had them in hand, the last first, each with its tabs and the one in
//! front: a file a project, written as they change. With two mallees on one project the last change wins, and
//! neither moves the other. Not the desktop's, which can be open beside this one.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use mallee::drafts::{keep, kept};
use mallee::session::{config_file, head};
use mallee::types::ConversationHead;
use mallee::{mux, readers, tmux};
use sha2::{Digest, Sha256};

use crate::App;
use crate::tabs::Tab;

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
    /// its terminals' tmux sessions, by their number
    pub shells: HashMap<u32, String>,
}

fn file(common: &Path) -> PathBuf {
    let name: String = Sha256::digest(common.as_os_str().as_encoded_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    config_file("terminal-places").join(name)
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
    let h = head(c, &here);
    mux::ask_free(&h.pane)?;
    Ok(ConversationHead { pane: String::new(), ..h })
}

/// The mallee that started this shell has ended.
fn left(session: &str) -> bool {
    let pid = session.rsplit('-').nth(2).unwrap_or_default();
    !pid.is_empty() && !mux::followed_elsewhere(pid) && tmux::run(&["has-session", "-t", &format!("={session}")]).is_ok()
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
            shells: tabs.iter().filter_map(|t| match t {
                Tab::Terminal(n) => Some((*n, self.shell(*n))).filter(|(_, s)| self.tabs.shells.contains(s)),
                _ => None,
            }).collect(),
            tabs,
        })
    }

    /// Written when it is not as this mallee last wrote it.
    pub(super) fn keep_in_hand(&mut self) {
        let Some(now) = self.in_hand().filter(|t| self.kept_in_hand.as_ref() != Some(t)) else { return };
        let file = file(&self.session.common);
        let mut all: Vec<Thread> = kept(&file);
        put(&mut all, now.clone());
        if let Err(e) = keep(&file, &all) { crate::log(format!("keep the thread in hand: {e}")); }
        self.kept_in_hand = Some(now);
    }

    /// The tabs this thread had, where it has none here. The one in front only while nothing is being written.
    pub(super) fn tabs_again(&mut self, id: &str) {
        let all: Vec<Thread> = kept(&file(&self.session.common));
        let Some(t) = all.into_iter().find(|t| t.id == id && t.tabs.len() > 1 && t.tabs[0] == Tab::Thread) else { return };
        let shells: HashMap<u32, String> = t.shells.into_iter().filter(|(_, s)| left(s)).collect();
        self.tabs.shells.extend(shells.values().cloned());
        let row = &mut self.tabs.strip;
        (row.open, row.split, row.shells) = (t.tabs, t.split, shells);
        let writing = !self.input.text.is_empty() && self.put_back.as_ref() != Some(&self.input.text);
        if t.front > 0 && !writing && !self.is_koala() { self.select_tab(t.front); }
        self.session.dirty = true;
    }

    /// As it ends for another mallee: the shells of threads kept stay for that one, the rest end.
    pub(super) fn leave_shells(&mut self) {
        let all: Vec<Thread> = kept(&file(&self.session.common));
        self.tabs.shells.retain(|s| !all.iter().any(|t| t.shells.values().any(|k| k == s)));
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
