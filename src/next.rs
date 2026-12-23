//! Words for other agents (/next, /all). Each is a file of its own till its agent has it, held by the window that is to
//! say it: after a kill none is lost, none is said twice, and none goes by itself to another conversation.
use super::*;

pub struct Queued {
    /// this message's own, while Mallee runs: another can have the same words for the same agent
    pub(super) id: u64,
    pub target: String,
    pub words: String,
    pub(super) telling: Telling,
    /// its file, named as sent from before it is said until it is known that it was not
    pub(super) kept: Option<drafts::Draft>,
    /// the conversation it was written for, "" where that was not known: then it never goes by itself
    pub(super) to: String,
    /// when it was queued: they go in that order
    since: u128,
    /// it was said that a Stop holds it
    held: bool,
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
        static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        Self { id, target: target.into(), words, telling, kept: None, to: String::new(), since, held: false }
    }

    /// What `keep` wrote, or a Mallee before it: "to 17 side t1", where a target can hold a space and a conversation none.
    fn read(file: drafts::Draft, sent: bool, kept: &str) -> Option<Self> {
        let (head, words) = kept.split_once('\n')?;
        let (since, target, to): (u128, String, String) = match head.strip_prefix("to ") {
            Some(head) => {
                let (since, rest) = head.split_once(' ')?;
                let (target, to) = rest.rsplit_once(' ')?;
                (since.parse().ok()?, target.into(), to.into())
            }
            None => serde_json::from_str(head).ok()?,
        };
        let telling = if sent || to.is_empty() { Telling::Look } else { Telling::Waits(Instant::now()) };
        Some(Self { kept: Some(file), to, since, ..Self::new(&target, words.into(), telling) })
    }

    fn written(&self) -> std::io::Result<String> {
        Ok(format!("{}\n{}", serde_json::to_string(&(self.since, &self.target, &self.to))?, self.words))
    }

    fn keep(&mut self, scope: &Path) -> std::io::Result<()> {
        let mut kept = compose::Composer::default();
        kept.set(self.written()?);
        drafts::checkpoint(&mut self.kept, scope, &kept)
    }

    /// The first time, and named as sent from the start if it is about to be: a kill never leaves it to go by itself.
    fn keep_new(&mut self, scope: &Path, sent: bool) -> std::io::Result<()> {
        self.kept = Some(drafts::unqueued(scope, &self.written()?.into(), sent)?.0);
        Ok(())
    }

    fn mark(&mut self, as_: drafts::Kept) -> std::io::Result<()> {
        self.kept.as_mut().map_or(Ok(()), |file| file.mark(as_))
    }
}

const SILENT: &str = "does not say which conversation it is in";
const OLDER: &str = "may have changed conversation or been stopped: the Mallee there is older and does not check";

fn pane_of(r: &DashRow, d: Option<&Detail>) -> String {
    if r.pane.is_empty() && r.machine == "local" { d.map(|d| d.pane.clone()).unwrap_or_default() } else { r.pane.clone() }
}

/// The conversation a row's agent is in now, "" while it is not known.
fn conversation(r: &DashRow, d: Option<&Detail>) -> String {
    if r.machine != "local" { return d.map(|d| d.thread.clone()).unwrap_or_default(); }
    let pane = pane_of(r, d);
    let now = mux::in_conversation(&pane, &r.agent);
    if !now.is_empty() || r.agent == "opencode" { return now; }
    match d {
        Some(d) => d.thread.clone(),
        None => mux::all_panes().iter().find(|p| p.id == pane && p.agent == r.agent).map(|p| p.conversation().to_string()).unwrap_or_default(),
    }
}

/// Words said to a row's agent, off the screen's thread: by its pane here, or on another machine by the mallee there.
/// Where they are typed it is asked once more whether it is in the conversation they are for. How it went comes as
/// `Msg::Told`.
fn tell(tx: &Sender<Msg>, root: &str, r: &DashRow, pane: String, q: &Queued, waited: bool) {
    let (tx, root, r, id, to, words) = (tx.clone(), root.to_string(), r.clone(), q.id, q.to.clone(), q.words.clone());
    thread::spawn(move || {
        let said = if r.machine == "local" { mux::say_in(&pane, &r.agent, &to, &words, waited) }
            else {
                if waited && mallee::halt::over(&root).is_some() { return drop(tx.send(Msg::Told(id, r.target, Err(mallee::halt::HELD.into())))); }
                let args: [&str; 5] = [&pane, &r.agent, &words, &to, "waited"];
                alone::ask(&r.target, &root, "inbox-tell", &args[..if waited { 5 } else { 4 }]).map(|_| ()).map_err(told_there)
            };
        let _ = tx.send(Msg::Told(id, r.target, said));
    });
}

/// A Mallee from before the check takes the conversation for a word too many: it types nothing, and says how it is used.
pub(super) fn told_there(e: String) -> String {
    if e.contains("mallee worktree <read|") { OLDER.into() }
    else if let Some((why, _)) = e.split_once(mallee::acts::WAITS) { format!("{} there: open that thread and send something.", why.trim_end_matches([':', ' '])) }
    else { e }
}

impl App {
    /// The project's, whichever of its worktrees Mallee is opened in, and before they are read too.
    pub(super) fn next_scope(&self) -> PathBuf {
        let main = |all: &[places::Worktree]| all.iter().find(|w| w.main).map(|w| w.path.clone());
        let here = self.checkout().to_string_lossy();
        let root = self.world.as_ref().and_then(|m| main(&m.worktrees)).or_else(|| main(&alone::worktree_names(&here)));
        Self::path_of(Path::new(root.as_deref().unwrap_or(&here)), "terminal-next", "")
    }

    /// What was read of the agents here is old where nobody reads their screens: neither shown, nor waited for.
    pub(super) fn drop_old_details(&mut self) {
        if !self.reads_agents() { self.details.retain(|key, _| !key.starts_with("local:")); }
    }

    /// Once, as the worktrees are known: what waited when Mallee ended waits again.
    pub(super) fn next_back(&mut self) {
        self.next_read = true;
        let scope = self.next_scope();
        let mut unread = None;
        let files = drafts::available(&scope).unwrap_or_else(|e| { unread = Some(e.to_string()); vec![] });
        for path in files {
            match drafts::read(&scope, &path) {
                Ok((file, kept)) => match Queued::read(file, drafts::kind(&path) == drafts::Kept::Sent, &kept.text) {
                    Some(q) => self.queued.push(q),
                    None => unread = Some(path.display().to_string()),
                },
                // (another window took it just now)
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::NotFound) => {}
                Err(e) => unread = Some(format!("{}: {e}", path.display())),
            }
        }
        self.queued.sort_by_key(|q| q.since);
        if let Some(i) = self.queued.iter().position(|q| q.telling == Telling::Look) { self.hold_back(i, "may have been told already"); }
        if let Some(why) = unread {
            self.session.note = format!("A message that waits for another agent can't be read, and was not sent · {why}");
            self.session.dirty = true;
        }
        self.sync_watch();
    }

    /// It does not go by itself, or not any more: yours to send or not.
    fn hold_back(&mut self, i: usize, why: &str) {
        self.queued[i].telling = Telling::Look;
        self.session.note = format!("{} {why} · {}", self.queued[i].target, self.keys.hint("alt-up", "takes back what waits"));
        self.session.dirty = true;
    }

    /// Said to one agent once it has stopped working, in the conversation it is in as this is written.
    pub(super) fn say_next(&mut self, target: &str, words: String) {
        self.drop_old_details();
        let row = self.dash_rows().into_iter().find(|r| !r.foreign && r.target == target && !r.window.is_empty());
        let pane = row.as_ref().filter(|r| r.machine == "local").map(|r| pane_of(r, self.details.get(&r.key)));
        let to = row.map(|r| conversation(&r, self.details.get(&r.key))).unwrap_or_default();
        let known = !to.is_empty();
        let telling = if known { Telling::Waits(Instant::now()) } else { Telling::Look };
        // one taken back is the same message still
        let mut q = Queued { to, kept: self.next_taken.take().and_then(|q| q.kept), ..Queued::new(target, words, telling) };
        if let Err(e) = q.keep(&self.next_scope()).and_then(|()| q.mark(drafts::Kept::Unsent)) {
            self.input.set(format!("/next {target} {}", q.words));
            self.next_for = Some(target.into());
            self.next_taken = Some(q);
            return self.session.note = format!("Not queued: {e}");
        }
        // written after a Stop, it is how you go on
        if let Some(pane) = pane { mallee::acts::goes_on(&pane, mallee::acts::now()); }
        self.session.note = format!("{target} is told once it stops working");
        self.queued.push(q);
        if !known { self.hold_back(self.queued.len() - 1, SILENT); }
        self.sync_watch();
        self.run_queue();
    }

    /// Said to every other agent now, each in the conversation it is in as this is written.
    pub(super) fn say_all(&mut self, to: Vec<DashRow>, words: &str) {
        self.drop_old_details();
        let (scope, root, before) = (self.next_scope(), self.checkout().to_string_lossy().into_owned(), self.queued.len());
        let (mut told, mut unkept, mut why) = (0, Vec::new(), String::new());
        for r in to {
            let d = self.details.get(&r.key);
            let (pane, to) = (pane_of(&r, d), conversation(&r, d));
            let known = !pane.is_empty() && !to.is_empty();
            let mut q = Queued { to, ..Queued::new(&r.target, words.into(), Telling::Look) };
            if let Err(e) = q.keep_new(&scope, known) {
                why = format!(" · not saved: {e}");
                unkept.push(q);
                continue;
            }
            if known {
                q.telling = Telling::Now;
                tell(&self.session.tx, &root, &r, pane, &q, false);
                told += 1;
            }
            self.queued.push(q);
        }
        if self.queued.len() == before {
            self.input.set(format!("/all {words}"));
            return self.session.note = format!("told nobody{why}");
        }
        // some were told: the whole command again would tell those twice
        self.queued.append(&mut unkept);
        let yours = self.queued.len() - before - told;
        self.session.note = format!("telling {told} agent{}", if told == 1 { "" } else { "s" });
        if yours > 0 { self.session.note += &format!(" · {yours} not told, yours to send{why} · {}", self.keys.hint("alt-up", "takes back what waits")); }
        self.sync_watch();
    }

    /// What waits for a worktree's agent to stop is said to it once it has: to the conversation it was for alone.
    pub(super) fn run_queue(&mut self) {
        if self.queued.is_empty() {
            return;
        }
        let rows = self.dash_rows();
        let root = self.checkout().to_string_lossy().into_owned();
        for i in 0..self.queued.len() {
            let Telling::Waits(after) = self.queued[i].telling else { continue };
            let Some(r) = rows.iter().find(|r| !r.foreign && r.target == self.queued[i].target && r.up && !r.window.is_empty()) else { continue };
            let Some(d) = self.details.get(&r.key) else { continue };
            let (pane, now) = (pane_of(r, Some(d)), conversation(r, Some(d)));
            if pane.is_empty() { continue; }
            if !now.is_empty() && self.queued[i].to != now {
                self.hold_back(i, mux::ANOTHER);
                continue;
            }
            // each target's first, which stays here until it is told
            if self.queued[..i].iter().any(|x| x.target == r.target) || Instant::now() < after || !(matches!(r.state, "rest" | "done") || r.state == "failed" && r.machine == "local") { continue; }
            if now.is_empty() {
                if r.agent == "opencode" { self.hold_back(i, SILENT); }
                continue;
            }
            // stopped, here or in the browser: it waits till you go on
            // (an agent on another machine is of the project it is listed in here: the mallee there knows nothing of this stop)
            let why = if r.machine == "local" { mallee::acts::why_held(&pane) } else { mallee::halt::over(&root).map(|_| mallee::halt::HELD.into()) };
            let new = !std::mem::replace(&mut self.queued[i].held, why.is_some());
            if let Some(why) = why {
                if new { self.session.note = format!("{} · {why}", r.target); }
                continue;
            }
            // written down as sent before it is: after a kill it is never said again by itself
            if let Err(e) = self.queued[i].mark(drafts::Kept::Sent) {
                self.session.note = format!("{} not told: {e}", r.target);
                continue;
            }
            self.queued[i].telling = Telling::Now;
            tell(&self.session.tx, &root, r, pane, &self.queued[i], true);
        }
    }

    /// One message went to its agent, or did not: then it waits for it, tried again in a while.
    pub(super) fn told(&mut self, id: u64, target: String, said: Result<(), String>) {
        let at = self.queued.iter().position(|q| q.id == id);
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
                let Some(i) = at else { return };
                let q = &mut self.queued[i];
                q.telling = if look { Telling::Look } else { Telling::Waits(Instant::now() + Duration::from_secs(if mallee::acts::passes(&e) { 3 } else { 30 })) };
                if !look && let Err(e) = q.mark(drafts::Kept::Unsent) { log(format!("mark what waits: {e}")); }
                // refused where it was to be typed
                if let Some(why) = [mux::ANOTHER, OLDER].into_iter().find(|why| !look && e.contains(*why)) { self.hold_back(i, why); }
            }
        }
    }

    /// The last that waits in the field again, as the command it was. A command is kept nowhere, so its file stays till
    /// it is queued again, or `let_next_go`: should Mallee end before, it is yours to send or not.
    pub(super) fn take_next_back(&mut self, i: usize) {
        if self.input.text.trim_start().starts_with('/') { return self.session.note = "Finish or clear the command first".into(); }
        // what was written stays a draft of its own
        let scope = self.draft_path();
        if let Err(e) = drafts::checkpoint(&mut self.draft, &scope, &self.input).and_then(|()| self.queued[i].mark(drafts::Kept::Sent)) {
            return self.session.note = format!("Still queued: {e}");
        }
        self.let_next_go();
        self.draft = None;
        let q = self.queued.remove(i);
        self.input.clear();
        self.input.set(format!("/next {} {}", q.target, q.words));
        self.next_for = Some(q.target.clone());
        self.next_taken = Some(q);
    }

    /// A command mallee writes into the field for you: after /next the worktree you picked, whatever you say to it.
    pub(super) fn fill(&mut self, command: String) {
        self.next_for = command.strip_prefix("/next ").map(|name| name.trim_end().to_string()).filter(|name| !name.is_empty());
        self.input.set(command);
    }

    /// Changed or emptied, what follows /next is typed by you.
    pub(super) fn check_next_for(&mut self) {
        let field = self.picker_draft.as_ref().unwrap_or(&self.input);
        let said = |name: &String| field.text.strip_prefix("/next ").and_then(|rest| rest.strip_prefix(name.as_str()));
        if !self.next_for.as_ref().and_then(said).is_some_and(|said| said.is_empty() || said.starts_with(char::is_whitespace)) { self.next_for = None; }
    }

    /// One taken back is let go of once the field is empty (you cleared it, or what it became was sent) or holds words
    /// that are a draft by now. Not while it holds a command, whichever: that is kept nowhere.
    pub(super) fn let_next_go(&mut self) {
        self.check_next_for();
        let field = self.picker_draft.as_ref().unwrap_or(&self.input);
        let empty = field.text.trim().is_empty() && field.images.is_empty();
        let elsewhere = !field.text.trim_start().starts_with('/') && self.draft.is_some();
        if (empty || elsewhere) && let Some(file) = self.next_taken.take().and_then(|q| q.kept) && let Err(e) = file.delivered() {
            log(format!("clear what was taken back: {e}"));
        }
    }
}
