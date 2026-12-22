//! Words for other agents (/next, /all). Each is a file of its own till its agent has it, held by the window that is to
//! say it: after a kill none is lost, none is said twice, and none goes by itself to another conversation.
use super::*;

pub struct Queued {
    pub target: String,
    pub words: String,
    pub(super) telling: Telling,
    /// its file, named as sent from before it is said until it is known that it was not
    pub(super) kept: Option<drafts::Draft>,
    /// the pane and agent it is for, as this mallee first saw them
    at: String,
    /// their conversation, once known: after a restart that alone says who it is for
    to: String,
    /// when it was queued: they go in that order
    since: u128,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Telling {
    /// for it to rest, and not before then
    Waits(Instant),
    /// on their way: not to be taken back
    Now,
    /// some of them may be there, or it is not known to be the agent they were for: yours to send again or not
    Look,
}

impl Queued {
    pub(super) fn new(target: &str, words: String, telling: Telling) -> Self {
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        Self { target: target.into(), words, telling, kept: None, at: String::new(), to: String::new(), since }
    }

    /// What `keep` wrote.
    fn read(file: drafts::Draft, sent: bool, kept: &str) -> Option<Self> {
        let (head, words) = kept.split_once('\n')?;
        let mut head = head.strip_prefix("to ")?.splitn(3, ' ');
        let (since, target, to) = (head.next()?.parse::<u128>().ok()?, head.next()?, head.next()?.to_string());
        let telling = if sent || to.is_empty() { Telling::Look } else { Telling::Waits(Instant::now()) };
        Some(Self { kept: Some(file), to, since, ..Self::new(target, words.into(), telling) })
    }

    fn keep(&mut self, scope: &Path) -> std::io::Result<()> {
        let mut kept = compose::Composer::default();
        kept.set(format!("to {} {} {}\n{}", self.since, self.target, self.to, self.words));
        drafts::checkpoint(&mut self.kept, scope, &kept)
    }

    fn mark(&mut self, as_: drafts::Kept) -> std::io::Result<()> {
        self.kept.as_mut().map_or(Ok(()), |file| file.mark(as_))
    }
}

/// The conversation a row's agent is in now, "" while it is not known.
fn conversation(r: &DashRow, d: &Detail) -> String {
    if r.machine != "local" { return d.thread.clone(); }
    let now = mux::in_conversation(&d.pane, &r.agent);
    if now.is_empty() && r.agent != "opencode" { d.thread.clone() } else { now }
}

impl App {
    /// The project's, whichever of its worktrees Mallee is opened in.
    fn next_scope(&self) -> PathBuf {
        Self::path_of(Path::new(&self.sidebar_root()), "terminal-next", "")
    }

    /// Once, as the worktrees are known: what waited when Mallee ended waits again.
    pub(super) fn next_back(&mut self) {
        self.next_read = true;
        let scope = self.next_scope();
        for path in drafts::available(&scope).unwrap_or_default() {
            if let Ok((file, kept)) = drafts::read(&scope, &path)
                && let Some(q) = Queued::read(file, drafts::kind(&path) == drafts::Kept::Sent, &kept.text) { self.queued.push(q); }
        }
        self.queued.sort_by_key(|q| q.since);
        if let Some(i) = self.queued.iter().position(|q| q.telling == Telling::Look) { self.hold_back(i, "may have been told already"); }
        self.sync_watch();
    }

    /// It does not go by itself any more.
    fn hold_back(&mut self, i: usize, why: &str) {
        self.queued[i].telling = Telling::Look;
        self.session.note = format!("{} {why} · {}", self.queued[i].target, self.keys.hint("alt-up", "takes back what waits"));
        self.session.dirty = true;
    }

    /// Said to one agent once it has stopped working.
    pub(super) fn say_next(&mut self, target: &str, words: String) {
        let mut q = Queued::new(target, words, Telling::Waits(Instant::now()));
        // one taken back is the same message still
        q.kept = self.next_taken.take();
        let kept = if self.next_read { q.keep(&self.next_scope()).and_then(|()| q.mark(drafts::Kept::Unsent)) }
            else { Err(std::io::Error::other("the worktrees are still being read")) };
        if let Err(e) = kept {
            self.next_taken = q.kept.take();
            self.input.set(format!("/next {target} {}", q.words));
            return self.session.note = format!("Not queued: {e}");
        }
        self.session.note = format!("{target} is told once it stops working");
        let watched = self.dash || self.session.home() || !self.queued.is_empty();
        self.queued.push(q);
        if watched { self.run_queue(); } else {
            // nobody read the agents' screens till now: what was read of them before is old
            self.details.retain(|key, _| !key.starts_with("local:"));
            self.sync_watch();
        }
    }

    /// Said to every other agent now.
    pub(super) fn say_all(&mut self, to: Vec<DashRow>, words: &str) {
        let (scope, root, before) = (self.next_scope(), self.checkout().to_string_lossy().into_owned(), self.queued.len());
        let mut failed = None;
        for r in to {
            let mut q = Queued::new(&r.target, words.into(), Telling::Now);
            if let Err(e) = q.keep(&scope).and_then(|()| q.mark(drafts::Kept::Sent)) { failed = Some(e); }
            else if tell(&self.details, &self.session.tx, &root, &r, words) { self.queued.push(q); continue; }
            if let Some(file) = q.kept { let _ = file.delivered(); }
        }
        let n = self.queued.len() - before;
        if n == 0 { self.input.set(format!("/all {words}")); }
        self.session.note = match failed {
            Some(e) => format!("told {n}, not the others: {e}"),
            None => format!("telling {n} agent{}", if n == 1 { "" } else { "s" }),
        };
    }

    /// What waits for a worktree's agent to stop is said to it once it has: to the conversation it was for alone.
    pub(super) fn run_queue(&mut self) {
        if self.queued.is_empty() {
            return;
        }
        let rows = self.dash_rows();
        let root = self.checkout().to_string_lossy().into_owned();
        let scope = self.next_scope();
        for i in 0..self.queued.len() {
            let Telling::Waits(after) = self.queued[i].telling else { continue };
            let Some(r) = rows.iter().find(|r| !r.foreign && r.target == self.queued[i].target && r.up && !r.window.is_empty()) else { continue };
            let Some(d) = self.details.get(&r.key) else { continue };
            let pane = if r.machine == "local" { &d.pane } else { &r.pane };
            if pane.is_empty() { continue; }
            let (at, now) = (format!("{pane} {}", r.agent), conversation(r, d));
            let q = &mut self.queued[i];
            if q.at.is_empty() && q.to.is_empty() { q.at.clone_from(&at); }
            if q.to.is_empty() && q.at == at && !now.is_empty() {
                q.to.clone_from(&now);
                if let Err(e) = q.keep(&scope) { self.session.note = format!("Queue not saved: {e}"); }
            }
            let q = &self.queued[i];
            let another = if q.to.is_empty() { q.at != at } else { !now.is_empty() && q.to != now };
            if another {
                self.hold_back(i, "is in another conversation now");
                continue;
            }
            // each target's first, which stays here until it is told
            if self.queued[..i].iter().any(|x| x.target == r.target) || Instant::now() < after || !matches!(r.state, "rest" | "done") { continue; }
            if now.is_empty() {
                if r.agent == "opencode" { self.hold_back(i, "does not say which conversation it is in"); continue; }
                if !q.to.is_empty() { continue; }
            }
            // written down as sent before it is: after a kill it is never said again by itself
            if let Err(e) = self.queued[i].mark(drafts::Kept::Sent) {
                self.session.note = format!("{} not told: {e}", r.target);
                continue;
            }
            if tell(&self.details, &self.session.tx, &root, r, &self.queued[i].words) { self.queued[i].telling = Telling::Now; }
            else if let Err(e) = self.queued[i].mark(drafts::Kept::Unsent) { log(format!("mark what waits: {e}")); }
        }
    }

    /// Words said to a row's agent went, or did not: then they wait for it, tried again in a while.
    pub(super) fn told(&mut self, target: String, words: String, said: Result<(), String>) {
        let at = self.queued.iter().position(|q| q.telling == Telling::Now && q.target == target && q.words == words);
        self.session.dirty = true;
        match said {
            Ok(()) => {
                if let Some(file) = at.and_then(|i| self.queued.remove(i).kept) && let Err(e) = file.delivered() { log(format!("clear what was told: {e}")); }
                self.session.note = format!("told {target}");
                self.run_queue();
            }
            Err(e) => {
                let look = mallee::sub::maybe_sent(&e);
                self.session.note = format!("{target}: {e} {}", if look { "Look there: it is not sent again. alt ↑ takes back what waits, the last first." } else { "Kept, to send later." });
                if let Some(i) = at {
                    let q = &mut self.queued[i];
                    q.telling = if look { Telling::Look } else { Telling::Waits(Instant::now() + Duration::from_secs(30)) };
                    if !look && let Err(e) = q.mark(drafts::Kept::Unsent) { log(format!("mark what waits: {e}")); }
                }
            }
        }
    }

    /// The last that waits in the field again, as the command it was. A command is kept nowhere, so its file stays till
    /// it is queued again or no longer in the field: should Mallee end before, it is yours to send or not.
    pub(super) fn take_next_back(&mut self, i: usize) {
        if self.input.text.trim_start().starts_with('/') { return self.session.note = "Finish or clear the command first".into(); }
        // what was written stays a draft of its own
        let scope = self.draft_path();
        if let Err(e) = drafts::checkpoint(&mut self.draft, &scope, &self.input).and_then(|()| self.queued[i].mark(drafts::Kept::Sent)) {
            return self.session.note = format!("Still queued: {e}");
        }
        self.draft = None;
        self.let_next_go();
        let q = self.queued.remove(i);
        self.next_taken = q.kept;
        self.input.clear();
        self.input.set(format!("/next {} {}", q.target, q.words));
    }

    /// One taken back, and no longer in the field: you let go of it.
    pub(super) fn let_next_go(&mut self) {
        let field = self.picker_draft.as_ref().unwrap_or(&self.input);
        if !field.text.trim_start().starts_with("/next") && let Some(file) = self.next_taken.take() && let Err(e) = file.delivered() {
            log(format!("clear what was taken back: {e}"));
        }
    }
}
