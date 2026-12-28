//! mallee's session: the agent a mallee follows, read in the background (its pane's screen, as it changes;
//! its conversation, as it is written; what it asks), told as `Msg`s to whatever shows it.

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod watch;

use crate::halt::Who;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::readers::{self, Conversation};
use crate::types::{self, AgentInfo, ConversationHead, Turn, WindowState};

use crate::slash::Skill;
use crate::{agents, asks, handoff, hc, live, memory, mux, recap, slash, sub, threads, tmux};

// ---- what the background tells the screen --------------------------------

/// Why a number said to an agent that asks leave for something was not taken as a yes: nothing was typed, and the words
/// went back (`Msg::Unsent` to who held them, `Msg::SendFailed` where nobody did).
pub const ON_CARD: &str = "Answer it on its card.";

/// What mallee sends when its turn comes, not as you say it.
#[derive(Clone)]
pub enum Held {
    /// of the queue: as it waited there, as it is said (an ask for a plan), and whether it took `plan_next`
    Queued(crate::drafts::Queued, String, bool),
    /// first words, held while it started or asked
    First(String),
    /// what its subs came to: each its pane, key and words
    News(Vec<(String, String, String)>),
}

impl Held {
    /// As the agent is told it.
    fn words(&self) -> String {
        match self {
            Held::Queued(_, words, _) | Held::First(words) => words.clone(),
            Held::News(news) => format!("[mallee] what your subs came to, while you were at rest:\n\n{}", news.iter().map(|n| n.2.as_str()).collect::<Vec<_>>().join("\n\n")),
        }
    }
}

/// The messages on their way that nothing is typed of yet (their agent is still starting), and the last one called off.
#[derive(Default)]
struct Waits { now: u32, off: u32 }

/// One of them, by its number (`Session::sends`).
struct Waiting(Arc<Mutex<Waits>>, u32);

impl Waiting {
    /// Waits for its agent. Ok: it is typed now, and can't be called off any more.
    fn goes(self, pane: &str) -> Result<(), String> {
        let Waiting(waits, nth) = self;
        let up = mux::wait_started(pane, || waits.lock().unwrap().off >= nth);
        let mut w = waits.lock().unwrap();
        w.now -= 1;
        if w.off >= nth { Err(CALLED_OFF.into()) } else { up }
    }
}

/// Why words you stopped as they waited are back.
pub const CALLED_OFF: &str = "Cancelled before sending.";

/// How long what could not go waits to be tried again; and where the agent was only at work, for another's turn just begun
/// ends as any does.
const AGAIN: Duration = Duration::from_secs(30);
const SOON: Duration = Duration::from_secs(3);

/// Its agent was started again by another mallee, which has it in hand.
const ELSEWHERE: &str = "It goes on in another window of mallee.";

pub enum Msg {
    /// One line for serve, or EOF when its caller closes stdin.
    Request(Option<String>),
    /// A connect snapshot alongside the session events.
    Snapshot(String),
    /// The phone's list of threads: what is here, or what another machine said.
    Home(crate::home::News),
    /// what the dashboard's reader read of each worktree here
    Details(HashMap<String, Detail>),
    InboxAnswered(String, Result<String, String>),
    /// a thread moved to its own terminal (the pane to show) or back (none), beside the screen; or why it didn't
    Moved(String, String, Result<Option<String>, String>),
    /// a thread as it was written when the person was asked whether to delete it: which look, and `kept::written`
    Written(u64, Result<String, String>),
    /// what came of the delete that was done beside the screen
    Deleted(Result<(), String>),
    /// words said to a dashboard row's agent: which message, its target, and whether they were
    Told(u64, String, Result<(), String>),
    /// turns of the conversation followed under this epoch
    Turns(u64, Vec<Turn>),
    /// what a thread with no terminal told its stream, while no transcript of it is read
    Unwritten(u64, Vec<Turn>),
    /// the name the agent gave the conversation followed under this epoch
    Named(u64, String),
    /// when the last turn of the conversation followed under this epoch was refused at its agent's limit, as its file says;
    /// None once another begins. And until when, in words
    Refused(u64, Option<(i64, String)>),
    /// a part of a long transcript before what is read of it (none at first), and where it begins
    Earlier(u64, Vec<Turn>, Option<u64>),
    /// words looked for in the part of a long transcript not read yet: whether they are there (read
    /// from where they are, Msg::Earlier before this)
    Sought(u64, String, bool),
    /// what came before the handoff its conversation began with
    Before(u64, Vec<Turn>),
    /// the window's state under this epoch
    State(u64, WindowState),
    Answered(u64, Box<crate::types::Asks>, Result<Option<u64>, String>),
    /// the conversation the window has open, found under this epoch
    Found(u64, ConversationHead),
    Identified(u64, String),
    /// the agent under this epoch was told to go on with this model, and this effort if one was named
    Switched(u64, String, Option<String>),
    /// the same, by a record on its pane: that says who chose it
    SwitchedBy(u64, crate::switching::Switch),
    /// this agent was to be told this model, and wasn't, or perhaps
    NotSwitched(u64, String, String, NotSwitched),
    /// the agent under this epoch gave its place to the one in this pane, which goes on with the conversation
    Replaced(u64, String),
    /// what came of a switch or a hand-over begun here (`switching`): the new agent's pane, and all it was told. None: it waits
    HandedOn(u64, Result<Option<(String, String)>, String>),
    /// how the switch of the agent under this epoch stands now, and the two to choose from where it was cut off
    Switch(u64, Option<crate::switching::Switch>, Option<(String, [crate::switching::Side; 2])>),
    /// the conversation followed is on another model now (grok switched to one in its usage)
    Model(u64, String, i64),
    /// every agent mallee knows, with its models and efforts
    Agents(Vec<AgentInfo>),
    /// the repository's conversations, the last written to first
    Heads(Vec<ConversationHead>),
    LiveJobs(Vec<crate::job::Job>),
    /// what was typed on the timeline, and the turns of each conversation (by id) that say it
    Said(String, HashMap<String, Vec<Turn>>),
    /// the models that are at their limit, by agent and id ("" the agent as a whole), each with the words for it and its end
    AtLimit(HashMap<(String, String), (String, i64)>),
    /// what is left of each agent's plan for a model, where a reading says so
    Left(HashMap<(String, String), crate::models::Left>),
    /// what was typed in ⌃K, and the threads of every repository here that say it: (what to show, its folder, its id)
    Everywhere(String, Vec<(String, String, String)>),
    ModelsChanged(String),
    /// the notes written by others since you last read them: what is shown, its file
    NotesNew(Vec<(String, std::path::PathBuf)>),
    /// what came of opening or closing mallee in the browser, and the address to show where none opened
    Browser(String, Option<String>),
    /// facts proposed from a thread (its short id) for /memory to keep
    Suggested(String, Vec<String>),
    /// the agent's pane under this epoch ended, its last line
    Ended(u64, String, Option<String>),
    /// what a sub of the agent came to, not yet told it: the sub's pane, the outcome's key, the words
    Sub(String, String, String),
    /// the main agent's tab, then its subs'; none while it has no subs
    Tabs(Vec<sub::Tab>, Vec<crate::board::Task>),
    /// what mallee found of the worktrees and machines (standing, worktrees, machines)
    Place(String, serde_json::Value),
    /// the handoff's recap is written (or could not be): its first words may go
    Recapped,
    /// a recap the mallee says, or none could be written
    Recap(recap::Kind, Option<String>),
    /// what something done in the background said, for the note line (most often, that it failed)
    Failed(String),
    /// The terminal rejected a send, distinct from an unrelated background error.
    /// A checked write reached the bound pane. Transcript and stop confirmation follow separately.
    Delivered(u64),
    SendFailed(u64, String),
    /// What mallee sent by itself did not go, which send it was, and why: it is held again, to be sent later.
    Unsent(u64, u32, Held, String),
    /// a reply about a plan is no longer on its way; what came of it was said before
    PlanReplied,
    /// the held Start of this plan (its key) went or was refused, and isn't tried again: said before that is
    StartSettled((u64, String)),
    InterruptFailed(u64, Instant, String),
    /// Where a carried conversation went.
    Made(String),
    /// The new checkout path or a recoverable error for the worktree form.
    Worktree(Result<String, String>),
    /// the agent's turn ended in an error its screen says
    NoReply(u64, u32, String),
    /// what the agent's pane says: mallee's hooks' @mallee_state, and its title
    Pane(u64, String, String),
    /// how full pi's context is, as mallee's extension says on its pane: see `Session::full`
    Full(u64, Option<(u64, u64)>),
    /// an agent mallee started is ready in this pane, or did not start
    Started(Result<String, String>),
    /// the agent started as mallee opened (`Warm`) is ready, or failed
    Warmed(Result<String, String>),
    /// the mallee that had this thread's agent let go of it, or said why not: its folder, the thread
    Freed(PathBuf, String, Result<(), String>),
}

/// Says PlanReplied once dropped, however the thread that has it ends.
struct Replying(Sender<Msg>);

impl Drop for Replying {
    fn drop(&mut self) { let _ = self.0.send(Msg::PlanReplied); }
}

/// Runs something slow (typing into tmux) off the screen's thread; a failure comes back as a note.
pub fn later(tx: &Sender<Msg>, f: impl FnOnce() -> Result<(), String> + Send + 'static) {
    let tx = tx.clone();
    thread::spawn(move || {
        if let Err(e) = f() {
            let _ = tx.send(Msg::Failed(e));
        }
    });
}

/// What the dashboard knows of a worktree here beyond what mallee says: read from its agent's
/// window (what it writes, does, asks) and from its newest conversation (what it is about).
#[derive(Default, Clone, Debug)]
pub struct Detail {
    pub pane: String,
    pub prompt: Option<String>,
    pub thread: String,
    pub about: String,
    pub said: String,
    pub doing: String,
    pub working: bool,
    /// its screen asks for a sign-in
    pub sign_in: bool,
    pub asks: Option<types::Asks>,
}

/// Only the inbox fields travel over SSH. Multi-step questions open in the agent's own terminal.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InboxPreview {
    said: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) permission: bool,
    doing: String,
    sign_in: bool,
    question: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    write_in: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wire_choice: Option<String>,
    options: Vec<String>,
    notes: Vec<String>,
    own: String,
    /// the conversation it is in, "" where not known (or from an older Mallee)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    thread: String,
}

impl InboxPreview {
    pub fn read(win: &mut crate::places::Window) {
        if crate::wired::is(&win.pane) {
            let dir = crate::wired::dir(&win.pane);
            let wire = mallee_driver::wire::at(&dir);
            let mut preview = Self { thread: wire.session(&dir).unwrap_or_default(), ..Default::default() };
            if let Some(q) = wire.pending(&dir) {
                if asks::quick_choice(&q.asks, &win.agent, 1) {
                    preview.wire_choice = asks::shown_id(&win.pane, &win.agent, &q.asks, Some(&q.id));
                    preview.options = q.asks.options;
                    preview.notes = q.asks.notes;
                }
                preview.question = Some(q.asks.text);
                preview.prompt = Some(q.id);
                preview.permission = q.permission;
            }
            let state = wire.state(&dir);
            win.working = matches!(state, Some(mallee_driver::wire::State::Working));
            win.failed = matches!(state, Some(mallee_driver::wire::State::Failed(_)));
            win.inbox = Some(preview);
            return;
        }
        let screen = mux::capture(&win.pane);
        if screen.trim().is_empty() { return; }
        let d = detail_of(&win.agent, &screen);
        win.working = d.working;
        let mut preview = Self { said: d.said, doing: d.doing, sign_in: d.sign_in, thread: mux::in_conversation(&win.pane, &win.agent), ..Default::default() };
        if let Some(a) = asks::on_pane(&win.pane, &win.agent, &screen) {
            // answered later, by an id: without one that a second question in the same words would not share, its choices stay
            // here and it is answered in its terminal
            if a.tabs.is_empty() && a.ticked.is_empty() && !asks::unread(&win.agent, &a)
                && let Some(prompt) = asks::pane_prompt(&win.pane, &win.agent, &a) {
                if (1..=a.options.len()).any(|n| asks::quick_choice(&a, &win.agent, n as u64)) {
                    preview.prompt = Some(asks::exact_id(&prompt, &a));
                    preview.write_in = asks::own_key(&a, &win.agent).and_then(|k| k.parse().ok());
                }
                preview.options = a.options;
                preview.notes = a.notes;
                preview.own = a.own;
            }
            preview.permission = crate::asks::permission(&win.pane).is_some();
            preview.question = Some(a.text);
        }
        win.inbox = Some(preview);
    }

    pub fn terminal_detail(mut self, pane: &str, working: bool) -> Detail {
        if crate::wired::is(pane) {
            // The API tracks the request id. A numbered answer also binds the exact choices shown.
            self.prompt = self.wire_choice.take();
        }
        self.detail(working)
    }

    pub fn detail(self, working: bool) -> Detail {
        let asks = self.question.map(|text| types::Asks {
            // the same words asked again are another question
            prompt: self.prompt.clone(), text, options: self.options, notes: self.notes, own: self.own, ..Default::default()
        });
        Detail { said: self.said, doing: self.doing, sign_in: self.sign_in, working, asks, prompt: self.prompt, thread: self.thread, ..Default::default() }
    }
}

/// A worktree the dashboard's reader reads: here by its agent's pane, on a machine as mallee reads its window.
#[derive(Clone, Debug)]
pub struct Watched {
    pub target: String,
    pub pane: String,
    pub path: String,
    pub window: String,
    pub agent: String,
    pub remote: bool,
}

impl Detail {
    /// With nothing being written: the last thing the screen shows it said (claude's ⏺ lines).
    pub fn said_or(mut self, screen: &str) -> Detail {
        if self.said.is_empty() {
            self.said = screen.lines().rev().find_map(|l| l.strip_prefix("⏺ ").filter(|t| !live::TOOL_VERBS.iter().any(|v| t.starts_with(v)))).unwrap_or("").trim().to_string();
        }
        self
    }
}

/// What an agent's screen says of it.
pub fn detail_of(agent: &str, screen: &str) -> Detail {
    let l = live::read(agent, screen);
    Detail {
        said: l.writing.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string(),
        working: if agent == "codex" { codex_status(screen).0 } else { live::working(agent, screen) || !l.doing.is_empty() },
        doing: l.doing,
        sign_in: live::sign_in(screen),
        asks: asks::on_screen(agent, screen),
        ..Default::default()
    }
    .said_or(screen)
}

/// What the background threads work on: which window, which conversation.
/// `epoch` grows on every switch so late answers about the old window are dropped.
#[derive(Clone, Default)]
pub struct Target {
    pub epoch: u64,
    /// Pin the process and the conversation selected by the phone, even before the first poll.
    pub observing: Option<(u32, String)>,
    /// Of a thread a phone opened: the folder its conversation is kept in ("" koala's own), and its pane then.
    pub folder: String,
    pub opened: Option<Arc<mux::Pane>>,
    /// the agent's tmux pane, "" on the home
    pub pane: String,
    /// A terminal's shell outlives the job we joined. Only that job may receive input.
    pub terminal: Option<crate::terminal_link::Shell>,
    /// An embedded client binds a particular live pane before queuing input.
    pub recipient: Option<Arc<mux::Pane>>,
    pub conversation: String,
    /// the agent in the pane, and when mallee began to follow it: a
    /// conversation of that agent begun since is taken for the pane's
    pub agent: String,
    pub since: i64,
    /// something was just said to it with no conversation known yet: looked for quickly until then
    pub hurry: Option<Instant>,
}

impl Target {
    /// SessionStart can precede the first line of a transcript. Keep that pin for delivery.
    pub(crate) fn address(&self) -> &str {
        if self.conversation.is_empty() && let Some((_, id)) = &self.observing { id } else { &self.conversation }
    }

    pub(crate) fn terminal(&self) -> Result<Option<crate::terminal_link::Shell>, String> {
        let Some(old) = &self.terminal else { return Ok(None) };
        let sh = tmux::terminal(&self.pane).filter(|sh| sh.same_process(old)
            && (old.session.is_empty() || sh.session == old.session)
            && (sh.session.is_empty() || self.conversation.is_empty() || sh.session == self.conversation))
            .ok_or("The terminal agent changed or exited. Open its terminal to reconnect.")?;
        Ok(Some(sh))
    }

    /// /resume can replace a conversation without changing the terminal's foreground process.
    /// Stage only in an empty prompt. A startup dialog, a draft or an unknown
    /// terminal gets the live view untouched. Enter always belongs to the user.
    pub fn stage_command(&self, command: &str) -> Result<(), String> {
        let _input = mux::input_known(&self.pane)?;
        self.check_input()?;
        if mux::under() != mallee_mux::Mux::Tmux || command.chars().any(char::is_control) {
            return Err("Use the terminal to enter this command".into());
        }
        let pos = tmux::run(&["display-message", "-pt", &self.pane, "#{cursor_x} #{cursor_y}"])?;
        let screen = mux::capture(&self.pane);
        let prompt = pos.trim().strip_prefix("2 ").and_then(|y| y.parse::<usize>().ok())
            .and_then(|y| screen.lines().nth(y)).unwrap_or("").trim();
        let empty = match self.agent.as_str() {
            "claude" => prompt == "❯" || prompt.strip_prefix('❯').is_some_and(|s| s.trim_start().starts_with("Try ")),
            "codex" => prompt == "›" || prompt.starts_with("› Ask Codex "),
            "agy" => prompt == ">",
            _ => false,
        };
        if !empty || asks::may_ask(&self.agent, &screen) || live::sign_in(&screen) {
            return Err("Finish the current prompt in Terminal".into());
        }
        mux::may_key(&self.pane, &self.agent)?;
        mux::under().press(&self.pane, command)
    }

    /// Whether its screen may be asking something just now, read or not: a folder to trust, a sign-in.
    pub fn may_ask_now(&self) -> bool {
        let screen = mux::capture(&self.pane);
        asks::may_ask(&self.agent, &screen) || live::sign_in(&screen)
    }

    pub fn close_menu(&self, expected: &mallee_driver::Asks, selected: Option<u64>) -> Result<(), String> {
        let _input = mux::input_known(&self.pane)?;
        self.check_input()?;
        let screen = mux::capture(&self.pane);
        // a menu that stays up after a choice is drawn anew, and has another id then: Esc only closes it, so its words are enough.
        // (to claude's notice Esc is a no)
        let (notice, menu) = (asks::auto_notice(expected), closes_with_esc(&screen));
        if !(notice || menu)
            || !asks::on_pane(&self.pane, &self.agent, &screen).is_some_and(|a| {
                if let Some(n) = selected {
                    return menu && !notice && a.selected == n && asks::same_content(&a, expected);
                }
                asks::same(&a, expected)
            })
        {
            return Err("Open the agent's terminal to check this prompt".into());
        }
        asks::moves_on(&self.pane, expected);
        mux::keys(&self.pane, &["Escape"])
    }

    pub(crate) fn check_input(&self) -> Result<(), String> { self.check(false) }

    /// As `check_input`, for one who follows it beside a terminal: a refusal says that nothing was typed, and why.
    pub(crate) fn check_phone(&self) -> Result<(), crate::serve::Refusal> {
        self.check_unattached()?;
        self.check_input().map_err(|_| match crate::koala::there_unsaid(self) {
            Some(true) => crate::serve::Refusal::Busy(format!("{0} is working, and Mallee can't tell until it is done which thread it shows. Nothing was sent. Send it again then, or in {0}'s own terminal.", self.agent)),
            Some(false) => crate::serve::Refusal::Unsupported(format!("{0} is there, but Mallee can't tell whether it still shows this thread. Nothing was sent. Send it in {0}'s own terminal.", self.agent)),
            None => crate::serve::Refusal::Gone,
        })
    }

    pub(crate) fn check_unattached(&self) -> Result<(), crate::serve::Refusal> {
        if self.observing.is_none() || !mux::there(&self.pane) { return Ok(()); }
        tmux::check_unattached(&self.pane).map_err(crate::serve::Refusal::OwnScreen)
    }

    /// Before a key that only stops its turn, no words.
    pub(crate) fn check_stop(&self) -> Result<(), String> { self.check(true) }

    fn check(&self, stop: bool) -> Result<(), String> {
        if let Some((pid, _)) = &self.observing {
            let (parent, stream) = self.opened.as_ref().map_or(("", ""), |p| (p.parent.as_str(), p.stream.as_str()));
            // an agent started by hand in a terminal is known by that terminal's job, looked at below
            let own = self.terminal.is_some() || (mux::tagged(&self.pane, "agent") == self.agent
                && mux::tagged(&self.pane, "started") == "1" && crate::koala::matches(self, *pid, stop));
            if mux::pid(&self.pane) != Some(*pid) || !own
                || mux::tagged(&self.pane, "parent") != parent || mux::tagged(&self.pane, "stream") != stream {
                return Err(if self.opened.is_some() { "This thread changed. Open it again before sending." } else { "This koala changed. Open it again before sending." }.into());
            }
            tmux::check_unattached(&self.pane)?;
        }
        if let Some(owner) = &self.recipient { owner.current(&mux::all_panes())?; }
        if !self.pane.is_empty() && !mux::alive(&self.pane) {
            return Err("Agent exited · /resume to reconnect".into());
        }
        if let Some(sh) = self.terminal()? && sh.session.is_empty() && !self.conversation.is_empty()
            && self.terminal.as_ref().is_some_and(|old| old.title != sh.title) {
            let threads = readers::list(&self.agent, std::slice::from_ref(&sh.wt));
            if sh.thread(threads.iter()).is_none_or(|c| c.id != self.conversation) {
                return Err("The thread in this terminal changed. Open it in Chat again.".into());
            }
        }
        Ok(())
    }
}

/// `check` between a paste and its Enter, for 5 seconds until it passes: it reads tmux several times, and one read that
/// failed looks like an agent that is gone, whose words would be left in its box. Someone seen at its own screen is no such.
fn looked_again(check: impl Fn() -> Result<(), String>) -> Result<(), String> {
    let began = Instant::now();
    loop {
        match check() {
            Err(e) if e != tmux::OWN_SCREEN && began.elapsed() < Duration::from_secs(5) => thread::sleep(Duration::from_millis(100)),
            said => return said,
        }
    }
}

/// One line in ~/.cache/mallee/log: what mallee did and what came back, to find out after where a window
/// was lost; with the process's id, as every mallee writes there.
pub fn log(what: impl AsRef<str>) {
    use std::io::Write;
    let dir = PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache/mallee");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("log")) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let _ = writeln!(f, "{now} {} {}", std::process::id(), what.as_ref());
    }
}

// when a conversation was begun is mallee-threads'
use readers::thread::begun;

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub fn matches_conversation(p: &mux::Pane, c: &Conversation) -> bool {
    p.agent == c.agent && !c.id.is_empty() && p.conversation() == c.id && p.in_directory(&c.cwd)
}

fn same_stream(p: &mux::Pane, c: &Conversation) -> bool {
    p.factory.is_empty() && p.alive == Some(true)
        && Path::new(&p.stream) == crate::wired::dir(&p.id) && matches_conversation(p, c)
}

/// An offline local thread may only rejoin its own top-level agent.
pub fn resume_recipient(p: &mux::Pane, c: &Conversation, launched: bool) -> bool {
    if crate::wired::is(&p.id) {
        // Only the stream this delivery started. Check the reported session because we set conv ourselves.
        return launched && p.managed && !p.helper() && p.agent_session == c.id && same_stream(p, c);
    }
    p.parent.is_empty() && p.stream.is_empty() && p.alive != Some(false)
        && p.agent == c.agent && p.in_directory(&c.cwd)
        && (p.conversation() == c.id || (launched && p.conversation().is_empty()))
}

// Interactive recovery may also rejoin a stream that is already running.
fn recoverable(p: &mux::Pane, c: &Conversation) -> bool {
    if crate::wired::is(&p.id) { return p.parent.is_empty() && same_stream(p, c); }
    resume_recipient(p, c, false)
}

/// A conversation as the timeline lists it, with the pane of mallee's that has it open. tmux keeps the panes of
/// agents that ended: the one it was taken up in again comes before those, else the last of them.
pub fn head(c: Conversation, panes: &[mux::Pane]) -> ConversationHead {
    let (ended, live): (Vec<_>, Vec<_>) = panes.iter().filter(|p| matches_conversation(p, &c)).partition(|p| p.alive == Some(false));
    let pane = match live[..] {
        [] => ended.last().copied(),
        [p] => Some(p),
        _ => None,
    };
    ConversationHead {
        id: c.id.clone(),
        agent: c.agent.into(),
        cwd: c.cwd.clone(),
        running: pane.is_some(),
        activity: match pane.map(|p| sub::State::hook(&p.state)) {
            Some(sub::State::Waiting) => "ask",
            Some(sub::State::Working) => "run",
            Some(_) => "open",
            None => "",
        },
        window: pane.map(|p| types::WinRef { index: p.window }),
        model: pane.filter(|p| p.alive == Some(true) && p.marks_after(c.model_at))
            .map_or_else(|| c.model.clone(), |p| p.model.clone()),
        asked: crate::compose::title(crate::plan::title(&c.asked)).into(),
        said: c.said.clone(),
        active: types::rfc3339(c.active),
        worktree: c.cwd.rsplit('/').next().unwrap_or("").into(),
        turns: c.turns,
        pane: pane.map(|p| p.id.clone()).unwrap_or_default(),
        conv: c,
        ..Default::default()
    }
}

/// Picks the conversation for `t` from `all` (newest active first), ignoring any
/// conversation owned by another pane and only switching to one begun after the current one.
pub fn pick_conv(t: &Target, mine_conv: &str, others: &[&str], all: &[Conversation], started: impl Fn(&Conversation) -> i64) -> Option<Conversation> {
    // another is taken only when it began after the one followed (a /clear, a /new): two at work at
    // once are not gone between, each time the other wrote last
    let after = all.iter().find(|c| c.id == t.conversation).map_or(t.since - 5, |c| started(c) + 1);
    let fresh = all.iter().find(|c| !others.contains(&c.id.as_str()) && started(c) >= after);
    fresh.or_else(|| all.iter().find(|c| c.id == mine_conv)).cloned()
}

/// Whose a conversation begun at `at` is, of windows started at these times (mine first): the one
/// started last before it (a moment's grace: it is written as its first words go in).
pub fn owner(starts: &[(bool, i64)], at: i64) -> Option<bool> {
    starts.iter().filter(|(_, s)| *s <= at + 2).max_by_key(|(_, s)| *s).map(|(m, _)| *m)
}

/// The conversation the agent in a pane says it has open: its process is the pane's, or one the pane's
/// shell started.
pub fn said_session(pid: u32, agent: &str) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let p = pid.to_string();
    crate::threads::session(&p, agent).or_else(|| {
        // ps, not pgrep -P: macOS's pgrep misses a claude under its shell
        let out = Command::new("ps").args(["-A", "-o", "pid=,ppid="]).stdin(std::process::Stdio::null()).output().ok()?;
        let ps = String::from_utf8_lossy(&out.stdout);
        let mut started = children(&ps, &p).into_iter();
        if agent == "agy" {
            // an agy with none open yet may have started another, whose is not its; so may its shell have
            if program(&p).is_none_or(|c| c == agent) { return None; }
            let mut agys = started.filter(|c| program(c).is_some_and(|c| c == agent));
            let one = agys.next()?;
            return if agys.next().is_none() { crate::threads::session(one, agent) } else { None };
        }
        started.find_map(|c| crate::threads::session(c, agent))
    })
}

/// The program a process runs, by its name; None when ps cannot say.
fn program(pid: &str) -> Option<String> {
    let out = Command::new("ps").args(["-o", "comm=", "-p", pid]).stdin(std::process::Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&out.stdout).trim().rsplit('/').next().filter(|c| !c.is_empty()).map(str::to_string)
}

/// The processes `ps -o pid=,ppid=` says `parent` started.
pub fn children<'a>(ps: &'a str, parent: &str) -> Vec<&'a str> {
    ps.lines().filter_map(|l| {
        let mut fields = l.split_whitespace();
        let pid = fields.next()?;
        (fields.next()? == parent && fields.next().is_none()).then_some(pid)
    }).collect()
}

/// The conversation a pane has open: one of its agent's, here, begun since
/// mallee began following it and not another pane's; else the one it was tagged with.
pub fn find(t: &Target, root: &str) -> Option<Conversation> {
    // An observer follows the desktop's exact transcript, never a newer sibling's.
    if let Some((pid, _)) = &t.observing && t.terminal.is_none() {
        let id = crate::koala::identity(&t.pane, &t.agent, *pid);
        if id.is_empty() { return None; }
        let root = if t.folder.is_empty() { root } else { &t.folder };
        return readers::find(Some(&t.agent), &[root.to_owned()], &id).or_else(|| {
            // agy can hold the transcript open before recording its workspace.
            if t.agent == "agy" && said_session(*pid, "agy").as_ref() == Some(&id) {
                return readers::agy::pending(&id);
            }
            None
        });
    }
    // a sub in a worktree of its own has its conversations there; one started in a worktree's
    // folder, where its pane is
    let wt = Some(mux::tagged(&t.pane, "worktree")).filter(|w| !w.is_empty()).unwrap_or_else(|| mux::cwd(&t.pane));
    let mut dirs = vec![root.to_string(), wt];
    dirs.retain(|d| !d.is_empty());
    dirs.dedup();
    let mut all = readers::list(&t.agent, &dirs);
    if t.terminal.is_some() {
        return t.terminal().ok()??.thread(all.iter()).cloned();
    }
    // its hooks say which session it is in: that one, and no guess (another of the same agent here, a
    // sub or another mallee's, begins conversations too); none while its transcript is not written yet.
    // So does its process (claude's session file, grok's lease): the newest begun here was taken for a
    // /clear of its, and the thread shown was another agent's. Both asked of its pane alone, at once.
    let session = Some(mux::tagged(&t.pane, "session")).filter(|s| !s.is_empty()).or_else(|| match t.agent.as_str() {
        // Only these agents identify a session through the pane's process.
        "claude" | "claude-code" | "grok" | "agy" => said_session(mux::pid(&t.pane)?, &t.agent),
        _ => None,
    });
    if let Some(id) = session {
        return all.into_iter().find(|c| c.id == id).or_else(|| {
            if t.agent == "agy" { readers::agy::pending(&id) } else { None }
        });
    }
    // agy's process says it, or it has none yet: another agy's here (one it started, a reviewer) was
    // taken for its own, and what that one said was told as its reply. So does opencode's window
    if t.agent == "agy" || mux::says_itself(&t.agent) { return None; }
    // the guess needs every pane: one in a worktree's folder is not among the repository's
    let panes = mux::all_panes();
    // its own labels read from it: the list of every pane may lack it (a multiplexer that could not list
    // them all); the others are only so as not to take their conversations
    let mine = panes.iter().find(|p| p.id == t.pane).cloned().unwrap_or_else(|| mux::Pane { id: t.pane.clone(), conv: mux::tagged(&t.pane, "conv"), ..Default::default() });
    let others: Vec<&str> = panes.iter().filter(|p| p.id != t.pane).flat_map(|p| [p.conv.as_str(), p.agent_session.as_str()]).filter(|c| !c.is_empty()).collect();
    // a conversation begun since is the window's of its agent that started last before it: a sub
    // started a moment ago, not yet read, has the one begun then, not the main agent (which took it,
    // and left the sub's reply empty). ponytail: two of one agent started within a second share a guess
    let starts: Vec<(bool, i64)> = std::iter::once((true, t.since))
        .chain(panes.iter().filter(|p| p.id != t.pane && p.agent == t.agent && p.conv.is_empty() && p.agent_session.is_empty()).filter_map(|p| {
            mux::tagged(&p.id, "since").parse::<i64>().ok().map(|s| (false, s))
        }))
        .collect();
    all.retain(|c| c.id == t.conversation || c.id == mine.conv || owner(&starts, begun(c)) != Some(false));
    pick_conv(t, &mine.conv, &others, &all, begun)
}

// Codex does not fire its Stop hook for an aborted turn. Read only the
// status above the last prompt, never an interruption in older scrollback.
// A numbered choice under the mark ("› 1. Yes") is no prompt, unless it is a message in its box that begins so.
// ponytail: a question mallee doesn't know whose choices have no numbers ("› Go ahead") still reads as a prompt; none is known
pub(crate) fn codex_status(screen: &str) -> (bool, bool) {
    let choice = |line: &str| {
        let said = line.trim_start_matches('›').trim_start();
        let rest = said.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.len() < said.len() && rest.starts_with(['.', ')'])
    };
    // Stopped while words steered into the turn waited for it, it says so as it says a reply. So only all of it counts, from its
    // first column to the prompt. Not "Model interrupted to submit steer instructions.": there it goes on by itself.
    // Only its line about terminals in the background can stand between, right above the prompt.
    // ponytail: a reply that is one of these and nothing else reads as a stop: what waits stays. Not seen as one: cut off at the
    // top of a small window, or with a subagent's "! Approval needed in …", a banner or queued messages between
    let notice = |said: &str| ["Interrupted.", "Interrupted. Send a follow-up to continue."].contains(&said);
    let (mut prompt, mut under) = (false, String::new());
    for (whole, line) in screen.lines().rev().map(|l| (l, l.trim())).filter(|(_, l)| !l.is_empty()).take(14) {
        // (its box's sign at effort "ultra", which is never a choice's)
        if line.starts_with('›') || whole.starts_with('»') {
            if prompt || (choice(line) && mallee_driver::asks::beside_box("codex", screen).is_some()) { break; }
            prompt = true;
        } else if line.starts_with("■ Conversation interrupted") && prompt {
            return (false, true);
        } else if prompt && whole.strip_prefix("• ").is_some_and(|said| notice(format!("{} {under}", said.trim()).trim())) {
            return (false, true);
        } else if line.starts_with('•') && line.contains("esc to interrupt") {
            return (true, false);
        } else if prompt && line.starts_with(['•', '■']) {
            break;
        } else if prompt && !line.chars().all(|c| c == '─') && !(under.is_empty() && jobs_told(line).is_some()) {
            under = format!("{line} {under}");
        }
    }
    (false, false)
}

// Neither does claude, stopped with ⌃C: its prompt's hook stays busy. It is stopped when what it
// says last, just above its prompt (between the last two rules), is that it was interrupted.
pub(crate) fn claude_interrupted(screen: &str) -> bool {
    let mut rules = 0;
    // Claude can draw a side panel with a vertical divider even on otherwise empty rows.
    let mut lines = screen.lines().rev().map(|line| line.trim().trim_end_matches('│').trim_end()).filter(|l| !l.is_empty());
    for _ in 0..14 {
        let Some(line) = lines.next() else { return false };
        if line.starts_with('─') {
            rules += 1;
        } else if rules == 2 {
            if line.contains("Interrupted · What should Claude do instead?") { return true; }
            // Claude 2.1.358 leaves the numbered preview below a rejected Write.
            let mut row = line;
            while row.split_whitespace().next().is_some_and(|n| n.parse::<u32>().is_ok()) {
                let Some(next) = lines.next() else { return false };
                row = next;
            }
            let Some(path) = row.strip_prefix('⎿').and_then(|s| s.trim_start().strip_prefix("Rejected write to ")) else { return false };
            return !path.is_empty() && lines.next().is_some_and(|call| call.strip_prefix(['⏺', '●']).is_some_and(|text| text == format!(" Write({path})")));
        }
    }
    false
}

/// A screen that will do, looked at for half a second: an agent draws in pieces. The last look when none does.
pub(crate) fn settled(read: impl Fn() -> String, will_do: impl Fn(&str) -> bool) -> String {
    let mut screen = read();
    for _ in 0..5 {
        if will_do(&screen) { break; }
        thread::sleep(Duration::from_millis(100));
        screen = read();
    }
    screen
}

/// Whether an agent whose hooks said last that it asks or works does neither: claude or codex, stopped or refused a
/// permission, and no hook says so. Its screen does, with nothing asked on it.
pub(crate) fn stopped_short(agent: &str, screen: &str) -> bool {
    (match agent { "claude" => claude_interrupted(screen) && !live::working(agent, screen), "codex" => codex_status(screen).1, _ => false })
        && !asks::may_ask(agent, screen)
}

/// Says on its pane, as a hook would, that an agent stopped short rests: whoever looks later, when its words have left the
/// screen, would else find it at work for ever, and nothing would go to it. Looked at twice, the hook's word last: a turn that
/// began meanwhile, or a request, isn't drawn yet. `stood`: the look before had its words too, so they may be of a stop before
/// a message that has only just gone. One that goes between the two looks is told by its mark.
pub(crate) fn rests_stopped(pane: &str, agent: &str, seen: &str, stood: bool) {
    let busy = || mux::tagged(pane, "state") == "busy";
    let acted = || mux::tagged(pane, "acted");
    let was = acted();
    if !stopped_short(agent, seen) || !busy() || (stood && crate::acts::just_sent(pane)) { return; }
    thread::sleep(Duration::from_millis(500));
    if stopped_short(agent, &mux::capture(pane)) && busy() && acted() == was {
        mux::tag(pane, "state", "done");
        mux::untag(pane, "turn"); // stopped by a person: nothing to tell them of
    }
}

/// What an agent says last, above its prompt, where that is that its limit is reached: its own words, with the time it goes
/// on where it says one. No hook of codex's says so ("busy" stays); claude's says that the turn failed, not why.
pub(crate) fn at_limit(agent: &str, screen: &str) -> Option<String> {
    limit_said(agent, screen).filter(|_| !asks::may_ask(agent, screen))
}

/// `at_limit`, also while it asks what to do about it.
pub(crate) fn limit_said(agent: &str, screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen.lines().map(str::trim).collect();
    let (prompt, starts, own): (_, &[char], &[char]) = match agent {
        "codex" => (lines.iter().rposition(|l| l.starts_with('›'))?, &['■', '•', '›'], &['■']),
        "claude" => (lines.iter().rposition(|l| l.starts_with('❯'))?, &['⏺', '●', '⎿', '❯'], &['⏺', '●', '⎿']),
        _ => return None,
    };
    let from = lines[..prompt].iter().rposition(|l| l.starts_with(starts)).filter(|&i| lines[i].starts_with(own))?;
    let words = lines[from..prompt].iter().take_while(|l| !l.is_empty() && !l.starts_with('─')).copied().collect::<Vec<_>>().join(" ");
    let words = words.trim_start_matches(own).trim();
    let low = words.to_lowercase();
    (low.contains("limit") && (low.contains("hit your") || low.contains("limit reached") || low.contains("reached your")))
        .then(|| sentences(words, 320))
}

/// Whether an agent whose hooks said last that it asks works on: no hook says that what it asked was allowed, and the
/// next word comes when the command ends. Its screen shows it at work, with nothing on it that may be a question.
/// Not agy: what says it works stands under its questions too.
pub(crate) fn asks_but_works(agent: &str, screen: &str) -> bool {
    agent != "agy" && if agent == "codex" { codex_status(screen).0 } else { live::working(agent, screen) }
        && !live::sign_in(screen) && !asks::may_ask(agent, screen)
}

pub(crate) fn background_jobs(screen: &str) -> usize {
    screen.lines().rev().map(str::trim).filter(|l| !l.is_empty()).take(8).find_map(jobs_told).unwrap_or(0)
}

/// How many terminals codex runs in the background, where this line of its own says so.
fn jobs_told(line: &str) -> Option<usize> {
    let (n, rest) = line.split_once(' ')?;
    if !rest.starts_with("background terminal running") && !rest.starts_with("background terminals running") { return None; }
    n.parse().ok()
}

/// What a thread with no screen says and does, from its protocol's stream, sent as it changes while it is the one shown.
/// The new lines alone are read at each look, so its words are on the screen within a moment of their coming.
fn wired_screen(target: &Mutex<Target>, t: &Target, tx: &Sender<Msg>) -> Result<(), ()> {
    let dir = crate::wired::dir(&t.pane).to_string_lossy().into_owned();
    let (mut heard, mut last, mut sent) = (crate::wired::Heard::default(), String::new(), Instant::now());
    let (mut asked, mut closed) = (false, String::new());
    let (mut told, mut reply) = (Vec::new(), String::new());
    let mut model = String::new();
    let mut effort = None;
    let earlier = crate::wired::earlier(std::path::Path::new(&dir));
    while target.lock().unwrap().epoch == t.epoch {
        let news = heard.hear(&t.pane);
        // what it was given and said last, for one whose transcript isn't read: never an empty talk
        let working = mux::tagged(&t.pane, "state") == "busy";
        // Codex keeps a switch locally until the next turn. Check on the existing heartbeat too.
        let heartbeat = sent.elapsed() > Duration::from_secs(1);
        if last.is_empty() || news || t.agent == "codex" && heartbeat {
            use mallee_driver::wire::Kind;
            let at = std::path::Path::new(&dir);
            let wire = mallee_driver::wire::at(at);
            if news { reply = wire.last_said(at); }
            let (settings, mode) = wire.screen(at);
            if let Some(mode) = mode { heard.mode = mode; }
            let current = |kind| settings.iter().find(|s| s.kind == kind && !s.current.is_empty()).map(|s| s.current.clone());
            if let Some(now) = current(Kind::Model) {
                let level = current(Kind::Effort);
                if t.agent == "codex" && !model.is_empty() && (now != model || level != effort) {
                    tx.send(Msg::Switched(t.epoch, now.clone(), level.clone())).map_err(drop)?;
                } else if now != model {
                    tx.send(Msg::Model(t.epoch, now.clone(), 0)).map_err(drop)?;
                }
                (model, effort) = (now, level);
            }
        }
        let pending = sub::wire_pending(&dir);
        let (at, asking) = (std::path::Path::new(&dir), pending.as_ref().and_then(|q| q.call.as_deref()));
        let mut notes = crate::wired::notes(at);
        // that it asked is written down once: stopped there, its stream says no more than that it began
        if let Some(call) = asking {
            let note = (heard.turn(), call.to_string(), None);
            if !notes.contains(&note) { crate::wired::note_command(at, &note); notes.push(note); }
        }
        let said = crate::wired::talk(&heard, &earlier, mux::tagged(&t.pane, "task"), if working { "" } else { &reply }, asking, &notes, &crate::wired::said(at));
        if said != told {
            tx.send(Msg::Unwritten(t.epoch, said.clone())).map_err(drop)?;
            told = said;
        }
        let (asks, whole) = pending.map_or((None, None), |q| (Some(types::Asks { prompt: Some(q.id), ..q.asks }), q.whole));
        // a request that went with its agent or its turn says why: nobody answered it
        if asks.is_some() { closed.clear(); }
        else if asked && let Some(why) = crate::wired::failure(&t.pane) { closed = format!("The question closed unanswered: {why}"); }
        asked = asks.is_some();
        // a turn that failed, or an agent that died at work, is said whether or not it was asking
        let failed = heard.failed.clone().or_else(|| crate::wired::failure(&t.pane)).filter(|_| asks.is_none());
        let state = WindowState {
            closed: if closed.is_empty() { failed.map(|why| format!("It failed: {why}")).unwrap_or_default() } else { closed.clone() },
            whole,
            working,
            limit: None,
            interrupted: false,
            cut: heard.cut(),
            background: 0,
            asks,
            live: live::Live { writing: heard.writing.clone(), doing: heard.doing.clone(), detail: String::new() },
            mode: heard.mode.clone(),
            sign_in: false,
            works_on: false,
            draws_work: false,
            moved_on: mux::tagged(&t.pane, "moved_on"),
        };
        let now = format!("{state:?}");
        // (once a second too: a question answered elsewhere and asked again alike is told apart by when)
        if now != last || heartbeat {
            tx.send(Msg::State(t.epoch, state)).map_err(drop)?;
            if heard.full.is_some() { tx.send(Msg::Full(t.epoch, heard.full)).map_err(drop)?; }
            (last, sent) = (now, Instant::now());
        }
        thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

/// The agent's screen as it changes, streamed by the multiplexer: what it does, writes and asks, sent at
/// each change (and again each second, for what waits on time), so an answer comes in as it is written.
fn screens(target: Arc<Mutex<Target>>, tx: Sender<Msg>, interactive: bool) {
    let (mut epoch, mut stream, mut screen, mut stood, mut asked, mut moved_on) = (None, None, None, true, false, String::new());
    loop {
        let t = target.lock().unwrap().clone();
        if crate::wired::is(&t.pane) {
            (epoch, stream) = (None, None);
            if wired_screen(&target, &t, &tx).is_err() { return; }
            continue;
        }
        if epoch != Some(t.epoch) {
            epoch = Some(t.epoch);
            stream = (!t.pane.is_empty()).then(|| {
                let current = target.clone();
                mux::under().watch_while(&t.pane, Duration::from_millis(120), move || current.lock().unwrap().epoch == t.epoch)
            });
            (screen, stood) = (None, true);
        }
        let Some(rx) = &stream else {
            thread::sleep(Duration::from_millis(200));
            continue;
        };
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(s) => screen = Some(s),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            // the pane is gone: poll says so
            Err(_) => {
                stream = None;
                continue;
            }
        }
        let Some(mut seen) = screen.clone() else { continue };
        // codex asks in the background, its question waiting under "Queued follow-up inputs"
        // until ⇧← opens it: opened, so it is asked as any question is
        if interactive && t.agent == "codex" && seen.lines().rev().take(12).any(|l| l.contains("⇧← to answer"))
            && let Ok(_input) = mux::input_known(&t.pane) && t.check_input().is_ok() {
            // (another can have opened it meanwhile)
            if mux::capture(&t.pane).lines().rev().take(12).any(|l| l.contains("⇧← to answer")) {
                let _ = mux::keys(&t.pane, &["S-Left"]);
                thread::sleep(Duration::from_millis(300));
            }
            seen = mux::capture(&t.pane);
        }
        // a phone's question does not go and come back while its box is drawn again
        if asked && t.opened.is_some() { seen = settled(|| mux::capture(&t.pane), |now| asks::on_screen(&t.agent, now).is_some()); }
        let (working, interrupted) = match t.agent.as_str() {
            "codex" => codex_status(&seen),
            "claude" => (live::working(&t.agent, &seen), claude_interrupted(&seen)),
            _ => (live::working(&t.agent, &seen), false),
        };
        // (a question under the banner: it asks, whatever was stopped before)
        let interrupted = interrupted && !asks::may_ask(&t.agent, &seen);
        let background = if t.agent == "codex" { background_jobs(&seen) } else { 0 };
        // refused at its limit: said on its pane, as claude's hook does. Looked at twice, for a message just sent isn't drawn yet
        if t.agent == "codex" && at_limit("codex", &seen).is_some() && mux::tagged(&t.pane, "state") == "busy" {
            thread::sleep(Duration::from_millis(500));
            if at_limit("codex", &mux::capture(&t.pane)).is_some() { mux::tag(&t.pane, "state", "failed"); }
        }
        // after a screen with no question, or another, and before the look that finds one standing: who answered the one that is
        // gone is told with it, and nobody who answers from here on
        if asked || t.opened.as_ref().is_some_and(|p| !p.stream.is_empty()) || asks::may_ask(&t.agent, &seen) { moved_on = mux::tagged(&t.pane, "moved_on"); }
        // a sub with no screen of its own asks in its stream
        let asks = match t.opened.as_ref().filter(|p| !p.stream.is_empty()) {
            Some(p) => sub::observe(p).1.map(|q| types::Asks { prompt: q.request, ..q.asks }),
            None => asks::on_pane(&t.pane, &t.agent, &seen),
        };
        asked = asks.is_some();
        let limit = crate::acts::menu_says(&t.pane, &t.agent, || seen.clone());
        let state = WindowState { working: working && limit.is_none(), limit, interrupted, cut: false, background, asks, live: live::read(&t.agent, &seen), mode: mux::mode_now(&t.agent, &seen).unwrap_or_default(), sign_in: live::sign_in(&seen), works_on: asks_but_works(&t.agent, &seen),
            // (not `acts::shows_work` of all: the call that claude's turn broke off at stands there for good)
            draws_work: t.agent == "pi" && crate::koala::pi_works(&seen), moved_on: moved_on.clone(), closed: String::new(), whole: None };
        if tx.send(Msg::State(t.epoch, state)).is_err() {
            return;
        }
        // (once it is told: it looks twice)
        if interrupted { rests_stopped(&t.pane, &t.agent, &seen, stood); }
        stood = interrupted;
    }
}

pub fn poll(target: Arc<Mutex<Target>>, root: String, tx: Sender<Msg>) {
    poll_with_timeline(target, root, tx, true);
}

pub(crate) fn link_terminals(panes: &mut [mux::Pane], threads: &[Conversation]) {
    for p in panes {
        if let Some(sh) = &p.terminal && p.agent_session.is_empty()
            && let Some(c) = sh.thread(threads.iter())
        {
            p.agent_session = c.id.clone();
        }
    }
}

pub(crate) fn heads(root: &str) -> Vec<ConversationHead> {
    list_heads(readers::list_all(&[root.to_string()]), mux::panes(root))
}

/// How many threads of a folder are listed.
pub(crate) const A_FOLDER: usize = 60;

fn recent(threads: Vec<Conversation>) -> impl Iterator<Item = Conversation> {
    let mut counts = HashMap::new();
    threads.into_iter().filter(move |c| {
        let n = counts.entry(c.cwd.clone()).or_insert(0);
        *n += 1;
        *n <= A_FOLDER
    })
}

/// Match the timeline to one snapshot of agent panes, keeping the latest threads per checkout.
pub fn list_heads(threads: Vec<Conversation>, mut panes: Vec<mux::Pane>) -> Vec<ConversationHead> {
    link_terminals(&mut panes, &threads);
    recent(threads).map(|c| head(c, &panes)).collect()
}

/// As `list_heads`, of every thread there is.
pub(crate) fn every_head(threads: Vec<Conversation>, mut panes: Vec<mux::Pane>) -> Vec<ConversationHead> {
    link_terminals(&mut panes, &threads);
    threads.into_iter().map(|c| head(c, &panes)).collect()
}

/// Timeline folders and their branches (checkout name when detached), from the same Git listing.
pub fn project_checkouts(root: &str) -> Vec<(String, String)> {
    checkout_heads(root, mallee_branches::Repo::open(Path::new(root)).ok().as_ref())
        .into_iter().map(|(path, name, _)| (path, name)).collect()
}

/// A detached checkout bears its folder's name, but never offers it as a branch.
pub(crate) fn checkout_heads(root: &str, repo: Option<&mallee_branches::Repo>) -> Vec<(String, String, String)> {
    let trees = repo.and_then(|r| r.listed().ok()).unwrap_or_default();
    let mut roots: Vec<_> = trees.into_iter().map(|w| {
        let tip = if w.branch.is_some() && !w.head.bytes().all(|c| c == b'0') { w.head } else { String::new() };
        (w.path.to_string_lossy().into_owned(), w.branch.unwrap_or(w.name), tip)
    }).filter(|(p, _, _)| !p.contains("/.claude/worktrees/")).collect();
    match roots.as_mut_slice() {
        [] => roots.push((root.to_owned(), String::new(), String::new())),
        [(path, _, _)] => root.clone_into(path),
        _ => {}
    }
    roots
}

/// Folders included in the project timeline, also used to read several projects in one pass.
fn project_roots(root: &str) -> Vec<String> {
    project_checkouts(root).into_iter().map(|(path, _)| path).collect()
}

fn project_sources(root: &str) -> (Vec<String>, Vec<mux::Pane>) {
    let roots = project_roots(root);
    let panes = checkout_panes(root, &roots);
    (roots, panes)
}

fn checkout_panes(root: &str, roots: &[String]) -> Vec<mux::Pane> {
    if roots.len() == 1 { mux::panes(root) } else { mux::all_panes() }
}

/// Publish the first folder before looking up any other project's worktrees.
pub fn load_project_heads(folders: &[String], tx: Sender<(String, Vec<ConversationHead>)>) {
    load_projects(folders, project_roots, checkout_panes, readers::list,
        |folder, heads| tx.send((folder.to_owned(), heads)).is_ok());
}

fn load_projects(folders: &[String], roots: impl Fn(&str) -> Vec<String>,
    panes: impl Fn(&str, &[String]) -> Vec<mux::Pane>,
    read: impl Fn(&'static str, &[String]) -> Vec<Conversation> + Sync,
    mut publish: impl FnMut(&str, Vec<ConversationHead>) -> bool) {
    let (first, rest) = folders.split_at(folders.len().min(1));
    for batch in std::iter::once(first).chain(rest.chunks(4)) {
        let projects: Vec<_> = batch.iter().map(|f| roots(f)).collect();
        // Account readers compare exact cwd strings. Keep aliases distinct and allow multiple owners.
        let mut owners = HashMap::<&str, Vec<usize>>::new();
        let mut paths = Vec::new();
        for (i, checkouts) in projects.iter().enumerate() {
            for path in checkouts {
                let indices = owners.entry(path).or_default();
                if indices.is_empty() { paths.push(path.clone()); }
                if indices.last() != Some(&i) { indices.push(i); }
            }
        }
        let mut shared = HashMap::new();
        for (i, (folder, checkouts)) in batch.iter().zip(&projects).enumerate() {
            let snapshot = panes(folder, checkouts);
            let mut threads = thread::scope(|scope| {
                // OpenCode exports can block. Grok deduplicates prompt IDs across its input.
                let reads: Vec<_> = readers::AGENTS.iter().map(|&agent| {
                    let account = batch.len() > 1 && matches!(agent, "codex" | "agy");
                    let dirs = if account { &paths } else { checkouts };
                    let read = &read;
                    let job = (!shared.contains_key(agent)).then(|| scope.spawn(move || read(agent, dirs)));
                    (agent, account, job)
                }).collect();
                let mut all = Vec::new();
                for (agent, account, job) in reads {
                    if let Some(job) = job {
                        let rows = job.join().unwrap_or_default();
                        if !account { all.extend(rows); continue; }
                        // An older duplicate can invalidate a terminal match. Only list_heads may trim.
                        let mut groups = vec![Vec::new(); batch.len()];
                        for row in rows {
                            if let Some((last, others)) = owners.get(row.cwd.as_str()).and_then(|ids| ids.split_last()) {
                                for &owner in others { groups[owner].push(row.clone()); }
                                groups[*last].push(row);
                            }
                        }
                        shared.insert(agent, groups);
                    }
                    all.append(&mut shared.get_mut(agent).unwrap()[i]);
                }
                all
            });
            // Stable ties follow AGENTS order, as in readers::list_all.
            threads.sort_by(|a, b| b.active.cmp(&a.active));
            if !publish(folder, list_heads(threads, snapshot)) { return; }
        }
    }
}

pub fn project_heads(root: &str) -> Vec<ConversationHead> {
    let (roots, panes) = project_sources(root);
    list_heads(readers::list_all(&roots), panes)
}

fn watch_heads(root: &str, tx: &Sender<Msg>) {
    watch_histories(|| project_sources(root), |panes, all| {
        let mut panes = panes.clone();
        crate::catalog::name_begun(&mut panes, &all);
        tx.send(Msg::Heads(list_heads(all, panes))).is_ok()
    });
}

/// What was seen of the agents' panes, for a thread begun or ended since the histories were read.
#[derive(Default)]
struct Begun {
    /// each pane, its conversation, and whether it ended
    who: Option<Vec<(String, String, bool)>>,
    /// the conversations not read yet, and what their agents do: one is written down as its first turn begins
    new: Vec<(String, String)>,
    /// how often each of those was looked for: one that is never listed not for ever, and it keeps no other from it
    tries: HashMap<String, u8>,
}

impl Begun {
    /// Whether one began or ended: its folder can be new too. And the conversations not read yet whose file can be there now,
    /// each with its reader (of AGENTS), to be asked again.
    fn look(&mut self, panes: &[mux::Pane], roots: &HashSet<String>, known: &HashSet<&str>) -> (bool, HashSet<(usize, String)>) {
        let mut who: Vec<_> = panes.iter().map(|p| (p.id.clone(), p.conversation().to_owned(), p.alive == Some(false))).collect();
        who.sort();
        let others = self.who.as_ref().is_some_and(|was| *was != who);
        self.who = Some(who);
        let new = panes.iter().filter(|p| p.machine.is_empty() && !p.conversation().is_empty() && !known.contains(p.conversation()) && roots.contains(p.folder()));
        let (new, agents): (Vec<_>, Vec<_>) = new.map(|p| ((p.conversation().to_owned(), p.state.clone()), p.agent.as_str())).unzip();
        let ask = new.iter().zip(agents).filter(|(n, _)| n.1 == "busy" || !self.new.contains(n))
            .filter_map(|(n, agent)| Some((readers::AGENTS.iter().position(|a| *a == agent)?, n.0.clone()))).collect();
        self.tries.retain(|conv, _| new.iter().any(|n| n.0 == *conv));
        self.new = new;
        (others, ask)
    }

    /// The readers to ask for these now.
    fn readers(&mut self, owed: HashSet<(usize, String)>) -> HashSet<usize> {
        owed.into_iter().filter_map(|(reader, conv)| {
            let tries = self.tries.entry(conv).or_default();
            *tries = tries.saturating_add(1);
            (*tries <= 10).then_some(reader)
        }).collect()
    }
}

/// Publish fast providers first, keeping each provider's last result while a read is pending.
/// Take the caller's pane and project snapshot once per refresh. Returning false ends the watch.
pub fn watch_histories<S>(sources: impl FnMut() -> (Vec<String>, S), publish: impl FnMut(&S, Vec<Conversation>) -> bool) {
    watch_with(sources, publish, |agent, roots| recent(readers::list(agent, roots)).collect(), looked_at);
}

/// As `watch_histories`, with every thread of a folder: one that isn't listed can still be opened by its address.
pub(crate) fn watch_all_histories<S>(sources: impl FnMut() -> (Vec<String>, S), publish: impl FnMut(&S, Vec<Conversation>) -> bool) {
    watch_with(sources, publish, |agent, roots| readers::list(agent, roots), looked_at);
}

fn looked_at() -> Option<Vec<mux::Pane>> { crate::attention::on().then(|| mux::try_all_panes().ok()).flatten() }

fn watch_with<S>(mut sources: impl FnMut() -> (Vec<String>, S), mut publish: impl FnMut(&S, Vec<Conversation>) -> bool,
    read: impl Fn(&'static str, &[String]) -> Vec<Conversation> + Clone + Send + 'static, mut panes: impl FnMut() -> Option<Vec<mux::Pane>>) {
    const APART: Duration = Duration::from_millis(500);
    const LOOK: Duration = Duration::from_millis(200);
    let (send, results) = std::sync::mpsc::channel();
    // read now; to be read once more as soon as that is done; and to be read again
    let (mut pending, mut again, mut owed) = (HashSet::new(), HashSet::new(), HashSet::<(usize, String)>::new());
    let mut latest = BTreeMap::new();
    let mut begun = Begun::default();
    let (mut looked, mut pause) = (Instant::now(), LOOK);
    // someone began or ended, or looks again: this round is for that
    let mut due = false;
    loop {
        // (before the sources are read: a look meanwhile begins the next round)
        let looks = crate::attention::looks();
        let (roots, snapshot) = sources();
        let began = Instant::now();
        let next = began + Duration::from_secs(10);
        let ask = |i: usize| {
            let (send, roots, read) = (send.clone(), roots.clone(), read.clone());
            thread::spawn(move || {
                let threads = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(readers::AGENTS[i], &roots)));
                let _ = send.send((i, threads.ok()));
            });
        };
        for i in 0..readers::AGENTS.len() {
            // (what one still reading brings is from before)
            if pending.insert(i) { ask(i); } else if due || owed.iter().any(|(reader, _)| *reader == i) { again.insert(i); }
        }
        owed.clear();
        due = false;
        let mut asked = began;
        let folders: HashSet<_> = roots.iter().cloned().collect();
        let mut changed = true;
        while let Some(wait) = next.checked_duration_since(Instant::now()) {
            // Coalesce fast local reads into a single paint.
            // someone looks again: all of it is read at once
            if crate::attention::looks() != looks { due = true; }
            if due && (began.elapsed() >= APART || crate::attention::looks() != looks) { break; }
            let wait = wait.min(Duration::from_millis(if changed { 80 } else { 200 }));
            if let Ok((i, threads)) = results.recv_timeout(wait) {
                pending.remove(&i);
                if again.remove(&i) { pending.insert(i); ask(i); }
                if let Some(threads) = threads { latest.insert(i, threads); }
                changed = true;
                if !pending.is_empty() { continue; }
            }
            if changed {
                let mut all: Vec<_> = latest.values().flatten().filter(|c| folders.contains(&c.cwd)).cloned().collect();
                all.sort_by(|a, b| b.active.cmp(&a.active));
                if !publish(&snapshot, all) { return; }
                changed = false;
            }
            // a thread begun or ended, here or in the browser. (a look costs a program or two for each shell: a tenth of the time at most)
            if looked.elapsed() >= pause {
                let at = Instant::now();
                let now = panes();
                (looked, pause) = (Instant::now(), LOOK.max(at.elapsed() * 10));
                if let Some(now) = now {
                    let known = latest.values().flatten().map(|c| c.id.as_str()).collect();
                    let (others, files) = begun.look(&now, &folders, &known);
                    due |= others;
                    owed.extend(files);
                }
            }
            // its folder is known: its own agent's reader is enough
            if !owed.is_empty() && asked.elapsed() >= APART {
                asked = Instant::now();
                for i in begun.readers(std::mem::take(&mut owed)) {
                    if pending.insert(i) { ask(i); } else { again.insert(i); }
                }
            }
        }
    }
}

fn poll_with_timeline(target: Arc<Mutex<Target>>, root: String, tx: Sender<Msg>, timeline: bool) {
    let mut model = Default::default();
    use crate::switching::At;
    let mut switch: Option<(u64, Option<crate::switching::Switch>, Option<(String, [crate::switching::Side; 2])>)> = None;
    // A slow history provider must not hold up exit detection or following a new conversation.
    let history = timeline.then(|| {
        let (root, tx) = (root.clone(), tx.clone());
        thread::spawn(move || watch_heads(&root, &tx))
    });
    // what told the pane watched apart, taken while it stood: by it the one that took its place is found
    let mut was: (String, Option<String>) = Default::default();
    for tick in 0u64.. {
        let t = target.lock().unwrap().clone();
        if was.0 != t.pane && !t.pane.is_empty() && mux::alive(&t.pane) { was = (t.pane.clone(), mux::stamp(&t.pane, mux::pid(&t.pane))); }
        // (one opened on a phone or in the browser goes along too, but not to another conversation; a koala selected there by its
        // pane doesn't)
        let over = |last, screen| match crate::switching::follows(&t.pane, t.address())
            .filter(|new| t.observing.is_none() || t.opened.is_some() && !crate::switching::handed(new, t.address())) {
            Some(new) => Msg::Replaced(t.epoch, new),
            // gone to its own terminal or back: no conversation may be known of it yet
            None => match mux::successor(&t.pane, was.1.as_deref().filter(|_| was.0 == t.pane)) {
                Some(new) => Msg::Replaced(t.epoch, new),
                None => Msg::Ended(t.epoch, last, screen),
            },
        };
        if !t.pane.is_empty() && let Err(e) = t.terminal() {
            let _ = tx.send(Msg::Ended(t.epoch, e, None));
        } else if !t.pane.is_empty() && let Some((pid, _)) = &t.observing && t.terminal.is_none()
            // no pid once the program ended (tmux 3.8): its last words are told below
            && (mux::pid(&t.pane).map_or(!mux::there(&t.pane), |now| now != *pid) || (!t.address().is_empty() && t.address() != crate::koala::identity(&t.pane, &t.agent, *pid))) {
            // (its label goes along, or the one it left would still be joined there)
            if mux::pid(&t.pane) == Some(*pid) { label_watched(&t.pane, &t.agent, *pid); }
            let _ = tx.send(over("The koala changed".into(), None));
        } else if !t.pane.is_empty() && !mux::alive(&t.pane) {
            let screen = mux::final_screen(&t.pane);
            let last = mux::last_line(&screen).to_owned();
            let _ = tx.send(over(last, Some(screen)));
        } else if !t.pane.is_empty() {
            // (tmux not answering is no news)
            if let Ok(now) = crate::switching::read(&t.pane) {
                // (on the new one stands no switch, only which one it was started for)
                let half = now.as_ref().map_or_else(|| !mux::tagged(&t.pane, crate::switching::MADE_FOR).is_empty(), |s| s.at == At::Going);
                let cut = if half { crate::switching::choice(&t.pane).unwrap_or_default() } else { None };
                // typed there by another mallee: the name that is shown is its model's from here on
                let done = now.as_ref().filter(|s| s.at == At::Done && switch.as_ref().is_some_and(|(e, was, _)| *e == t.epoch && was.as_ref().is_none_or(|w| (&w.id, w.at) != (&s.id, At::Done))));
                if let Some(s) = done { let _ = tx.send(Msg::SwitchedBy(t.epoch, s.clone())); }
                let now = (t.epoch, now, cut);
                if switch.as_ref() != Some(&now) {
                    let _ = tx.send(Msg::Switch(now.0, now.1.clone(), now.2.clone()));
                    switch = Some(now);
                }
            }
            // what the agent's own pane says: its hooks' state and its title; what its screen asks
            if let Some((state, title)) = mux::state_and_title(&t.pane) {
                let _ = tx.send(Msg::Pane(t.epoch, state, title));
            }
            if t.agent == "pi" && let Ok(said) = mux::try_tagged(&t.pane, "context") { let _ = tx.send(Msg::Full(t.epoch, full(&said))); }
            // its conversation, looked for at once while there is none, then
            // every few seconds: /clear, /new or a resume open another
            if t.conversation.is_empty() || tick % 3 == 0 {
                look(&t, &root, &mut model, &tx);
            }
        }
        if history.as_ref().is_some_and(|job| job.is_finished()) {
            return;
        }
        // just said to, with no conversation yet: looked for every 150 ms, so its reply shows as it comes
        for _ in 0..6 {
            thread::sleep(Duration::from_millis(150));
            let t = target.lock().unwrap().clone();
            if t.conversation.is_empty() && !t.pane.is_empty() && t.hurry.is_some_and(|h| Instant::now() < h) {
                look(&t, &root, &mut model, &tx);
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// "96000 200000": what is in pi's context, and how much it can hold.
fn full(said: &str) -> Option<(u64, u64)> {
    let (held, most) = said.split_once(' ')?;
    Some((held.parse().ok()?, most.parse().ok().filter(|n| *n > 0)?))
}

#[test]
fn how_full_pis_context_is_takes_two_numbers() {
    assert_eq!(["96000 200000", "0 200000", "", "96000", "96000 0", "many 200000", "1 2 3"].map(full), [Some((96_000, 200_000)), Some((0, 200_000)), None, None, None, None, None]);
}

/// One who only watches a pane labels it with what its agent says, never with what the label said: another may have written
/// a newer one meanwhile.
fn label_watched(pane: &str, agent: &str, pid: u32) {
    if let Some(id) = crate::koala::said(pane, agent, pid) { mux::tag(pane, "conv", &id); }
}

/// The conversation of `t`'s pane looked for: one found told, or its model when that changed.
pub(crate) fn look(t: &Target, root: &str, model: &mut (String, i64), tx: &Sender<Msg>) {
    trace("find");
    let found = find(t, root);
    if found.is_none() && let Some((pid, _)) = &t.observing && t.address().is_empty() {
        let id = crate::koala::identity(&t.pane, &t.agent, *pid);
        if !id.is_empty() { let _ = tx.send(Msg::Identified(t.epoch, id)); }
    }
    trace("found");
    match found {
        Some(c) if c.id != t.conversation => {
            match &t.observing {
                _ if t.terminal.is_some() => {}
                Some((pid, _)) => label_watched(&t.pane, &t.agent, *pid),
                None => mux::tag(&t.pane, "conv", &c.id),
            }
            if ((t.terminal.is_some() || t.observing.is_some()) && !t.conversation.is_empty())
                || t.observing.as_ref().is_some_and(|(_, id)| !id.is_empty() && *id != c.id) {
                let _ = tx.send(Msg::Ended(t.epoch, "The thread changed. Open the new one from its terminal.".into(), None));
                return;
            }
            *model = (c.model.clone(), c.model_at);
            let _ = tx.send(Msg::Found(t.epoch, head(c, &[])));
        }
        // (a later reply on the same one too: the one before can have been older than a switch that then didn't hold)
        Some(c) if !c.model.is_empty() && (&c.model, c.model_at) != (&model.0, model.1) => {
            *model = (c.model.clone(), c.model_at);
            let _ = tx.send(Msg::Model(t.epoch, c.model, c.model_at));
        }
        _ => {}
    }
}

/// Tool calls compressed together, and the last of them.
struct Frozen {
    last: u64,
    count: usize,
    bytes: Vec<u8>,
}

/// How many tool calls go into one compressed chunk, and how many turns past what is laid out stay whole.
const CHUNK: usize = 512;

impl Session {
    /// Keeps whole the last `depth` turns and some, every turn but a tool call, and the tool calls before
    /// them compressed: a long thread's tool calls were three quarters of its memory. More is let out as
    /// more is laid out; `usize::MAX` lets all of it out.
    pub fn fit(&mut self, depth: usize) {
        let end = self.live.keys().next_back().copied().unwrap_or(0);
        let from = end.saturating_sub(depth.saturating_add(CHUNK) as u64);
        while self.frozen.last().is_some_and(|f| f.last >= from) {
            self.thaw_one();
        }
        let mut moved = false;
        loop {
            let after = self.frozen.last().map_or(0, |f| f.last);
            if after + 1 >= from {
                break;
            }
            let calls: Vec<u64> = self.live.range(after + 1..from).filter(|(_, t)| t.kind == "tool").map(|(&n, _)| n).take(CHUNK).collect();
            // ponytail: a part chunk stays whole, at most CHUNK calls; frozen once it fills
            if calls.len() < CHUNK {
                break;
            }
            let turns: Vec<Turn> = calls.iter().filter_map(|n| self.live.remove(n)).map(|b| *b).collect();
            // written whole, then compressed in one go: serde's many small writes into the compressor took
            // 39 s for a long thread on Linux
            let squeeze = || -> Option<Vec<u8>> {
                use std::io::Write as _;
                let json = serde_json::to_vec(&turns).ok()?;
                let mut z = flate2::write::DeflateEncoder::new(Vec::with_capacity(json.len() / 4), flate2::Compression::default());
                z.write_all(&json).ok()?;
                z.finish().ok()
            };
            let Some(bytes) = squeeze() else {
                self.live.extend(turns.into_iter().map(|t| (t.n, Box::new(t))));
                break;
            };
            self.frozen.push(Frozen { last: calls[calls.len() - 1], count: turns.len(), bytes });
            moved = true;
        }
        // what stays, copied out of the reading thread's memory: its pages, where it sat among the calls let
        // go of, are then empty and handed back (left there, a long thread held 93 MB on Linux, not 78)
        if moved {
            for t in self.live.values_mut() {
                **t = (**t).clone();
            }
        }
    }

    /// All of the thread whole again, for what reads every turn.
    pub fn thaw(&mut self) {
        while !self.frozen.is_empty() {
            self.thaw_one();
        }
    }

    fn thaw_one(&mut self) {
        let Some(f) = self.frozen.pop() else { return };
        let turns: Vec<Turn> = serde_json::from_reader(flate2::read::DeflateDecoder::new(&f.bytes[..])).unwrap_or_default();
        for t in turns {
            // one come again since is the newer
            self.live.entry(t.n).or_insert_with(|| Box::new(t));
        }
    }

    /// How many tool calls are compressed, not laid out.
    pub fn frozen(&self) -> usize {
        self.frozen.iter().map(|f| f.count).sum()
    }

    /// The end of the conversation as its transcript has it now, for one no longer followed.
    pub fn read_again(&self) -> Vec<Turn> {
        self.conv.clone().map_or(vec![], |c| readers::Follower::from_end(c, END_FIRST).0.changes())
    }

    /// No conversation's turns.
    pub fn clear_turns(&mut self) {
        self.plan_read.take();
        self.live.clear();
        self.unwritten = false;
        self.frozen.clear();
        self.unread = None;
        self.reading_earlier = false;
        self.seek = None;
        // numbers of the turns that were here: read again, an old turn is not what was sent last, or its reply
        (self.sent_after, self.last_said) = (0, 0);
    }

    /// Words looked for in the part of the transcript not read yet, and if they are there, it read from
    /// there (Msg::Earlier, then Msg::Sought); false when it is all read.
    pub fn search_earlier(&mut self, words: &str) -> bool {
        let (Some((end, below)), Some(conv)) = (self.unread, self.conv.clone()) else { return false };
        if self.reading_earlier {
            self.seek = Some(words.to_string());
            return true;
        }
        self.reading_earlier = true;
        let (tx, epoch, words) = (self.tx.clone(), self.target().epoch, words.to_string());
        thread::spawn(move || {
            let at = readers::find_before(&conv, end, &words);
            if let Some(at) = at {
                let (turns, from) = readers::read_before(&conv, end, end - at, below);
                let _ = tx.send(Msg::Earlier(epoch, turns, from));
            } else {
                let _ = tx.send(Msg::Earlier(epoch, vec![], Some(end)));
            }
            let _ = tx.send(Msg::Sought(epoch, words, at.is_some()));
        });
        true
    }

    /// The plan the agent gave for approval, while it is not started (see plan::find).
    pub fn plan(&self) -> Option<crate::plan::Plan> {
        self.plan_and_text().map(|(p, _)| p)
    }

    /// That plan with its markdown, while claude asks about it in the words of its call, whatever its file says by now: a draw asks several times, so read at most four times a second, and after any news.
    pub fn plan_and_text(&self) -> Option<PlanText> {
        let mut read = self.plan_read.borrow_mut();
        if read.as_ref().is_none_or(|(at, _)| at.elapsed() > Duration::from_millis(250)) {
            *read = Some((Instant::now(), self.plan_now().map(|p| { let text = p.asked.clone().unwrap_or_else(|| p.text()); (p, text) })));
        }
        read.as_ref().and_then(|(_, p)| p.clone())
    }

    /// While claude asks about its plan: the words of the call it asks for, `Some(None)` where that isn't in the transcript yet.
    pub fn plan_question(&self) -> Option<Option<&str>> {
        self.state.asks.as_ref().filter(|a| crate::plan::claudes(self.runs(), a))?;
        let call = self.live.values().rev().take_while(|t| t.kind != "asked").find(|t| t.name == "ExitPlanMode");
        Some(call.filter(|t| matches!(t.status.as_str(), "" | "running")).and_then(|t| t.plan.as_deref()).filter(|p| !p.trim().is_empty()))
    }

    fn plan_now(&self) -> Option<crate::plan::Plan> {
        let file = self.conv.as_ref().map(|c| c.file.as_path()).unwrap_or(std::path::Path::new(""));
        crate::plan::waiting(&self.agent, file, self.live.values().map(Box::as_ref)).map(|p| self.no_box(p))
    }

    /// A call left open by an agent that has ended asks nobody: a Start goes as words that name the file.
    fn no_box(&self, mut plan: crate::plan::Plan) -> crate::plan::Plan {
        if self.pane().is_empty() { plan.asked = None; }
        plan
    }

    /// Whether the transcript has more before what is read of it.
    pub fn more_before(&self) -> bool {
        self.unread.is_some()
    }

    /// The part of the transcript before what is read of it, read in the background (Msg::Earlier);
    /// false when there is none.
    pub fn read_earlier(&mut self) -> bool {
        let (Some((end, below)), Some(conv)) = (self.unread, self.conv.clone()) else { return false };
        if !self.reading_earlier {
            self.reading_earlier = true;
            let (tx, epoch) = (self.tx.clone(), self.target().epoch);
            thread::spawn(move || {
                let (turns, from) = readers::read_before(&conv, end, END_FIRST, below);
                let _ = tx.send(Msg::Earlier(epoch, turns, from));
            });
        }
        true
    }
}

/// A transcript longer than this is read from its end, this much at a time as it is read up to.
const END_FIRST: u64 = 4 << 20;

/// Follows one conversation: its turns read again from its transcript (only
/// what is new is read), the changed ones sent on, until `stop`.
fn follow(epoch: u64, conv: Conversation, mut earlier_of: Option<(String, String)>, tx: Sender<Msg>, preview: bool) -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    thread::spawn(move || {
        let (agent, id) = (conv.agent.clone(), conv.id.clone());
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let mut writes = watch::writes(&conv);
        // a long one followed from its end, what is before it read when read up to (Session::read_earlier);
        // a client's stream numbers turns from the start, so it reads all of it
        let mut follower = if preview {
            let (follower, start) = readers::Follower::from_end(conv, END_FIRST);
            if start.is_some() && tx.send(Msg::Earlier(epoch, vec![], start)).is_err() {
                return;
            }
            follower
        } else {
            readers::Follower::new(conv)
        };
        let mut first = true;
        let (mut named, mut refused) = (String::new(), None);
        let (mut limit, mut looked) = (None, Instant::now());
        while !stopped.load(Ordering::Relaxed) {
            if first {
                trace("reading");
            }
            let fresh = follower.changes();
            if follower.title() != named {
                named = follower.title().to_string();
                if tx.send(Msg::Named(epoch, named.clone())).is_err() {
                    return;
                }
            }
            if first {
                trace(&format!("read {} turns", fresh.len()));
            }
            if !fresh.is_empty() {
                first = false;
                let before = earlier_of.take().map(|(agent, root)| (agent, root, handoff(&fresh)));
                if tx.send(Msg::Turns(epoch, fresh)).is_err() {
                    return;
                }
                if let Some((agent, root, from)) = before {
                    let _ = tx.send(Msg::Before(epoch, history(from, &agent, &root, 0)));
                }
            }
            // (after the turns: until when can take a look through the week's files. Asked again, for that time comes)
            if refused != follower.refused() || refused.is_some() && looked.elapsed() >= Duration::from_secs(60) {
                (refused, looked) = (follower.refused(), Instant::now());
                let until = refused.map(|at| (at, crate::acts::until(&agent, &id)));
                if until != limit {
                    limit.clone_from(&until);
                    if tx.send(Msg::Refused(epoch, until)).is_err() { return; }
                }
            }
            if stopped.load(Ordering::Relaxed) {
                break;
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            watch::wait(&mut writes);
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            thread::sleep(Duration::from_millis(300));
        }
    });
    stop
}

/// A file of mallee's settings: $XDG_CONFIG_HOME/mallee/<name>, else ~/.config/mallee/<name>.
pub fn config_file(name: &str) -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    base.join("mallee").join(name)
}

/// koala's home, made ready: a folder of its own, its instructions there for whichever agent reads them.
pub fn koala_home() -> Result<PathBuf, String> {
    use std::io::Write;
    let dir = config_file("agent");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // The phone, terminal and desktop share this directory. Never expose a partial file to a starting agent.
    for (name, text) in [("AGENTS.md", include_str!("agent/AGENTS.md")), ("CLAUDE.md", include_str!("agent/CLAUDE.md"))] {
        let file = dir.join(name);
        if std::fs::read_to_string(&file).is_ok_and(|old| old == text) { continue; }
        let mut tmp = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
        tmp.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        tmp.persist(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(dir)
}

pub fn launch(root: String, agent: String, argv: Vec<String>, tx: Sender<Msg>) {
    launch_as(root, agent, argv, tx, Msg::Started);
}

pub fn launch_as(root: String, agent: String, argv: Vec<String>, tx: Sender<Msg>, done: fn(Result<String, String>) -> Msg) {
    launch_pane(root, agent, argv, tx, done, None, None, false, String::new(), None);
}

/// `ahead`: of any message, so it is nobody's but this mallee's till one takes it in hand.
/// `resumes`: the turn to take a conversation up, and its id, "" where the pane it is taken from still says it.
/// `replaces`: the agent that is closed for it once it is up, and whether that is a helper.
fn launch_pane(root: String, agent: String, argv: Vec<String>, tx: Sender<Msg>, done: fn(Result<String, String>) -> Msg, replaces: Option<(String, bool)>, resumes: Option<(std::fs::File, String)>, ahead: bool, made_for: String, protocol: Option<mallee_driver::wire::Start>) {
    // (nothing is said to it here: its first words ask for themselves)
    let pressed = Who::now();
    thread::spawn(move || {
        // A missing command can exit before tmux labels the pane, leaving checkout switches waiting for readiness.
        if mux::under() == mallee_mux::Mux::Tmux && agents::AGENTS.contains(&agent.as_str()) && agents::found(&agent) == Ok(false) {
            let _ = tx.send(done(Err(agents::missing(&agent, &root))));
            return;
        }
        let sub = replaces.as_ref().filter(|(_, helper)| *helper).map(|_| (mux::SWITCHING, ""));
        let (turn, conv) = match resumes { Some((turn, conv)) => (Ok(Some(turn)), conv), None => (mux::starts(&agent), String::new()) };
        let result = turn.and_then(|turn| {
            let pane = if let Some(start) = protocol {
                mux::open_wired(&root, sub.map_or("", |(parent, _)| parent), "", start, pressed)
            } else {
                mux::open_with_parent(&root, &root, &agent, &argv, sub, &made_for, pressed)
            }?;
            Ok((pane, turn))
        }).and_then(|(pane, turn)| {
            // (first of all: whoever finds its switch left in the middle knows it by this)
            if !made_for.is_empty() { mux::tag(&pane, crate::switching::MADE_FOR, &made_for); }
            // before anyone can find it by its conversation: what they say waits for `ready`
            mux::starts_up(&pane);
            if ahead { mux::tag(&pane, "ahead", "1"); }
            // this mallee's from the start: no other mallee opened meanwhile takes it
            let claimed = mux::claim(&pane, None);
            // before its hooks say it: who takes the conversation up next finds it here, and starts no other
            if !conv.is_empty() { mux::tag(&pane, "conv", &conv); }
            drop(turn);
            if !claimed? { return Err("This agent already has a chat open.".into()); }
            crate::trace("agent opened");
            // Only the pane we just launched is ours to clean up on a failed resume.
            let up = ready(&pane, &agent).map_err(|e| match &replaces {
                Some((old, _)) if (e == NOT_UP || e == UNKNOWN) && *old == agent => format!("The new {agent} didn't come up. The old one stays."),
                Some((old, _)) if e == NOT_UP || e == UNKNOWN => format!("{agent} didn't come up. {old} stays."),
                _ => e,
            });
            mux::untag(&pane, "starting");
            if let Err(e) = up && e != UNKNOWN {
                mux::release(&pane);
                // (one that was to take another's place was told nothing, and nobody would find it)
                if replaces.is_some() || agent == "codex" && codex_locked(&mux::capture(&pane)) { mux::close(&pane); }
                return Err(e);
            }
            Ok(pane)
        });
        crate::trace("agent ready");
        log(format!("launched {agent} {argv:?} -> {result:?}"));
        let _ = tx.send(done(result));
    });
}

/// Said before a thread that asks is handed to grok.
pub const GROK_DECIDES: &str = "Grok decides by its own settings what it asks.";

/// A menu that says so at its foot.
fn closes_with_esc(screen: &str) -> bool {
    screen.lines().rev().filter(|l| !l.trim().is_empty()).take(4).any(|l| l.to_lowercase().contains("esc to close"))
}

pub(crate) const CODEX_LOCKED: &str = "Codex has this conversation open in another app. Close it there, then resume here.";

pub(crate) fn codex_locked(screen: &str) -> bool {
    if !screen.contains("retry") || !screen.contains("fork") { return false; }
    let mut last = screen.trim_end().lines().rev().take(10).collect::<Vec<_>>();
    last.reverse();
    let footer = last.iter().flat_map(|l| l.split_whitespace()).collect::<Vec<_>>().join(" ");
    footer.rsplit_once("r retry f fork").is_some_and(|(before, after)|
        before.contains("This conversation is open in another app") && !after.contains('›'))
}

pub(crate) fn check_started(pane: &str, agent: &str) -> Result<(), String> {
    if mux::alive(pane) { return Ok(()); }
    let last = mux::last_said(pane);
    mux::close(pane);
    Err(format!("{agent} ended as it started: {}", if last.is_empty() { "it gave no reason" } else { &last }))
}

/// Waits until a just-started agent takes what is typed: its prompt drawn (the mode it shows under it,
/// claude's shortcuts hint, what it asks first, a sign-in) and holding still for two looks 100 ms apart;
/// one that shows its box in another form, its screen still for 900 ms (and 1.5 s gone), at most 30 s. A screen that
/// only stands still is no sign: one that is loading takes nothing typed, or takes it late, its Enter with it. An
/// agent that ended as it started is closed, and why said.
pub fn ready(pane: &str, agent: &str) -> Result<(), String> {
    if crate::wired::is(pane) { check_started(pane, agent) } else { comes_up(pane, agent, UP_WITHIN) }
}

const UP_WITHIN: Duration = Duration::from_secs(30);
pub(crate) const NOT_UP: &str = "It didn't come up.";
/// What it draws is no box of its, and holds still: a screen of its own that a person answers (an update, a first run).
pub(crate) const UNKNOWN: &str = "it waits at its first screen";
/// What the person reads then, after the agent's name, their words back in the box.
pub const SHOWS_UNKNOWN: &str = " shows something Mallee doesn't know";
/// How many looks, 100 ms apart, such a screen holds still before it is taken for one. A loading screen holds less long.
const UNKNOWN_AFTER: u32 = 80;

/// `ready`, in another time. Slow, or never standing still, it is up once its box is there, or what it asks first. Else
/// its pane says so (`BOXLESS`), and nothing is typed there till the box is.
// ponytail: an agent whose box is drawn in a form not known here never comes up: its words stay, to be typed in Terminal
pub(crate) fn comes_up(pane: &str, agent: &str, within: Duration) -> Result<(), String> {
    let (mut seen, mut same, began) = (String::new(), 0, Instant::now());
    let there = || box_there(agent, &tmux::screen(pane, agent));
    while began.elapsed() < within {
        thread::sleep(Duration::from_millis(100));
        check_started(pane, agent)?;
        let screen = mux::capture(pane);
        if agent == "codex" && codex_locked(&screen) { return Err(CODEX_LOCKED.into()); }
        same = if screen == seen && !screen.trim().is_empty() { same + 1 } else { 0 };
        seen = screen;
        if same >= 2 && takes_words(agent, &seen) || same >= 9 && began.elapsed() > Duration::from_millis(1500) && there() {
            return Ok(());
        }
        if same >= UNKNOWN_AFTER && !there() { break; }
    }
    if there() { return Ok(()); }
    mux::tag(pane, mux::BOXLESS, "1");
    // nothing drawn at all is another matter: there is nothing to answer
    Err(if seen.trim().is_empty() { NOT_UP } else { UNKNOWN }.into())
}

/// Whether the box an agent is written to in is on its screen, or what it asks before that. For one whose mode isn't known too.
/// Of any other program no box is known: none is looked for.
pub(crate) fn box_there(agent: &str, screen: &str) -> bool {
    let lines: Vec<_> = screen.lines().collect();
    let starts = |mark: char| lines.iter().any(|l| l.trim_start().starts_with(mark));
    !mux::AGENTS.contains(&agent) || !no_models(agent, screen) && (takes_words(agent, screen) || tmux::editor(agent, &lines).is_some_and(|r| r.start > 0) || agent == "codex" && starts('›') || agent == "opencode" && starts('┃'))
}

/// opencode before its models are there.
pub(crate) fn no_models(agent: &str, screen: &str) -> bool { agent == "opencode" && screen.contains("No provider selected") }

/// Whether an answer that failed so is sure not to have gone: `sub::CHANGED` is said only before any key, also where the
/// mark for it is there already (`typed`).
fn unanswered(e: &str, typed: bool) -> bool { e == sub::CHANGED || !typed && e.starts_with("The question") }

/// Whether an agent's screen shows it is up: its prompt with the mode under it (claude's shortcuts hint
/// when it shows no mode), something it asks first, or a sign-in. Not opencode before its models are there: what is
/// sent to it then opens its list of providers, and stays unsent.
pub(crate) fn takes_words(agent: &str, screen: &str) -> bool {
    if no_models(agent, screen) { return false; }
    live::mode(agent, screen).is_some() || screen.contains("? for shortcuts") || asks::on_screen(agent, screen).is_some() || live::sign_in(screen)
}

/// When MALLEE_TRACE names a file: how long since mallee began, at each step of opening, written there.
pub fn trace(step: &str) {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let start = *START.get_or_init(Instant::now);
    if let Some(f) = std::env::var_os("MALLEE_TRACE") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(f, "{:>6}ms {step}", start.elapsed().as_millis());
        }
    }
}

/// What came before a conversation that began with mallee's handoff: the conversation the handoff names
/// (its agent and id are in the file's name, mallee/handoffs/<agent>-<id>.md), before that whatever it
/// began with in turn, each followed by the band it changed hands on. Nothing for one begun afresh.
pub fn earlier(turns: &[Turn], to: &str, root: &str, depth: usize) -> Vec<Turn> {
    history(handoff(turns), to, root, depth)
}

fn handoff(turns: &[Turn]) -> Option<(String, String)> {
    handed_from(&turns.iter().find(|t| t.kind == "asked")?.text)
}

fn history(from: Option<(String, String)>, to: &str, root: &str, depth: usize) -> Vec<Turn> {
    let Some((from, id)) = from else { return vec![] };
    let Some(conv) = readers::list(&from, &[root.to_string()]).into_iter().find(|c| c.id == id) else { return vec![] };
    // The session will own this history. Drop its parser instead of retaining another full copy.
    let prev = readers::Follower::new(conv).changes();
    // a chain handed round and round stops somewhere
    let mut out = if depth < 8 { earlier(&prev, &from, root, depth + 1) } else { vec![] };
    out.extend(prev);
    out.push(Turn { kind: "switch".into(), from, to: to.to_string(), ..Default::default() });
    out
}

/// The agent and conversation a handoff message hands over: its file is mallee/handoffs/<agent>-<id>.md.
pub fn handed_from(text: &str) -> Option<(String, String)> {
    if !crate::handoff::is_handoff(text) {
        return None;
    }
    let name = text.split("/mallee/handoffs/").nth(1)?.split(".md").next()?;
    let (agent, id) = name.trim_end_matches("-full").split_once('-')?;
    (readers::AGENTS.contains(&agent) && id != "new").then(|| (agent.to_string(), id.to_string()))
}

/// A conversation switched to another agent and not yet sent: it goes over,
/// written out, with the next thing said, so the new agent starts only then
/// and answers that instead of reporting on the handoff by itself.
pub struct Hand {
    pub from: String,
    pub id: String,
    pub turns: Vec<Turn>,
    /// what the agent in hand was before, for switching back before anything is said
    pub was: (String, String, String),
    /// a fork: the agent it comes from keeps running in its window
    pub fork: bool,
}

/// The agent started as mallee opens, before anything is said (an agent takes seconds to start):
/// the first thing said to it, on that model and effort, takes it; any other start closes it.
pub enum Warm {
    Starting(String, String, String),
    Ready(String, String, String, String),
}

const OTHER_WINDOW: &str = "in another window of mallee";

/// A switch of the model that was begun. How it ends comes as news: `Msg::Switched` or `Msg::NotSwitched` for a typed one,
/// `Msg::Started` for an agent that starts again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Switch {
    Typing,
    Starting,
    /// no news comes: another agent takes over with the next message, and starts on it
    Next,
}

/// Why a model wasn't switched, said to a person. Nothing was done, but for `Maybe`.
#[derive(Clone, Debug, PartialEq)]
pub enum NotSwitched {
    /// it works, starts, or a message is on its way: passes by itself
    Busy(String),
    /// it asks something, a person answers that first
    Asks(String),
    /// words stand in its own box, or that can't be read
    Draft(String),
    /// its own screen is open
    OwnScreen(String),
    /// never for this agent, as it was started
    Unsupported(String),
    /// no agent runs there, or it is in another conversation by now
    Gone(String),
    /// typed, and nobody knows whether it arrived
    Maybe(String),
    /// by the agent's list or the person's rules
    NotOffered(crate::models::No),
    Failed(String),
}

impl std::fmt::Display for NotSwitched {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let said: &str = match self {
            Self::Busy(e) | Self::Asks(e) | Self::Draft(e) | Self::OwnScreen(e) | Self::Unsupported(e) | Self::Gone(e) | Self::Maybe(e) | Self::Failed(e) => e,
            Self::NotOffered(no) => no.message(),
        };
        f.write_str(said)
    }
}

/// Typed and taken, with no question about it on a screen that can be read: the pane says from now what its agent runs on.
/// Whoever opens the thread next goes by that, and what a helper is started again on, till a later reply names another.
// ponytail: refused without a question, or asked about later than this look, the mark is wrong until that reply
/// `alone`: of the two only the effort was typed.
pub(crate) fn mark_switched(t: &Target, model: &str, effort: &str, alone: bool) {
    let screen = mux::capture(&t.pane);
    if !screen.trim().is_empty() && !asks::may_ask(&t.agent, &screen) {
        // (a model nobody typed is only thought to be the one: it isn't marked anew over a reply that says another)
        crate::switching::names(&t.pane, if alone { "" } else { model }, effort, None);
        crate::switching::chosen(&t.pane, &t.agent, &t.conversation, model, effort, alone);
    }
}

/// The switch typed into an agent that takes it so, looked at under its input lock right before. For a thread of its own.
/// Of model and effort only what isn't as it `was` is typed, and only that is marked: a window can have the effort of the thread it
/// had in hand before.
pub(crate) fn type_switch(t: &Target, model: &str, effort: &str, was: (&str, &str), by: Option<&crate::switching::Held>) -> Result<(), NotSwitched> {
    let effort = if effort == was.1 { "" } else { effort };
    let alone = model == was.0 && !effort.is_empty();
    let lines = agents::typed_switch(&t.agent, if alone { "" } else { model }, effort).ok_or_else(|| NotSwitched::Unsupported(format!("Not switched: {} takes a model only as it starts.", t.agent)))?;
    mux::wait_started(&t.pane, || false).map_err(NotSwitched::Busy)?;
    // (an effort named right after a model waits for that one)
    let _input = mux::queued_input(&t.pane).map_err(NotSwitched::Failed)?;
    sub::takes_switch(&t.pane, Some(&t.conversation))?;
    for (n, line) in lines.iter().enumerate() {
        t.check_input().and_then(|_| mux::say_locked(&t.pane, &t.agent, line, by, Who::now()))
            // (the model may be there, and the effort not)
            .map_err(|e| {
                // (the model went, and its effort didn't)
                if n > 0 { mark_switched(t, model, "", alone); }
                if n > 0 || sub::maybe_sent(&e) { NotSwitched::Maybe(e) } else { NotSwitched::Failed(e) }
            })?;
        if t.agent == "claude" && line == "/model" {
            pick_claude(t, model)?;
        }
    }
    thread::sleep(Duration::from_millis(300));
    mark_switched(t, model, effort, alone);
    Ok(())
}

/// Read the visible rows, including Default, so aliases never select the recommended row by accident.
fn claude_picker(screen: &str, model: &str) -> Option<(usize, usize)> {
    let (_, menu) = screen.rsplit_once("Select model")?;
    if !menu.trim_end().ends_with("esc to cancel") || !menu.contains("· s to use this session only ·") { return None; }
    let (mut cursor, mut target) = (None, None);
    for line in menu.lines() {
        let mut words = line.split_whitespace();
        let Some(first) = words.next() else { continue };
        let selected = first == "❯";
        let number = if selected { words.next()? } else { first };
        let Some(row) = number.strip_suffix('.').and_then(|n| n.parse::<usize>().ok()) else { continue };
        if selected && cursor.replace(row).is_some() { return None; }
        if words.next()?.eq_ignore_ascii_case(model) && target.replace(row).is_some() { return None; }
    }
    Some((cursor?, target?))
}

fn pick_claude(t: &Target, model: &str) -> Result<(), NotSwitched> {
    let press = |key| t.check_input().and_then(|_| mux::keys(&t.pane, &[key])).map_err(NotSwitched::Maybe);
    let mut previous = None;
    let mut picked = false;
    let mut agreed = false;
    for _ in 0..40 {
        thread::sleep(Duration::from_millis(100));
        let screen = mux::capture(&t.pane);
        if !picked {
            let Some((at, to)) = claude_picker(&screen, model) else { continue };
            if previous == Some(at) { continue; }
            previous = Some(at);
            match at.cmp(&to) {
                std::cmp::Ordering::Less => press("Down")?,
                std::cmp::Ordering::Greater => press("Up")?,
                std::cmp::Ordering::Equal => { press("s")?; picked = true; }
            }
        } else if let Some(a) = asks::on_screen("claude", &screen) {
            if !asks_to_switch(&a, model) { break; }
            if agreed { continue; }
            press("1")?;
            agreed = true;
        } else if let Some((_, last)) = screen.rsplit_once("❯ /model") {
            let reply = last.trim_start().trim_start_matches('⎿').trim_start();
            if reply.strip_prefix("Set model to ").and_then(|s| s.split_whitespace().next()).is_some_and(|name| name.eq_ignore_ascii_case(model))
                && reply.lines().next().is_some_and(|line| line.contains("for this session only")) { return Ok(()); }
        }
    }
    if picked { Err(NotSwitched::Maybe("Check Claude’s terminal. The session-only model switch was not confirmed.".into())) }
    else { Err(NotSwitched::Failed(format!("Could not select {model} for this session only. Check Claude’s model picker."))) }
}

fn asks_to_switch(a: &crate::types::Asks, model: &str) -> bool {
    a.numbered && a.text == "Switch model?" && matches!(a.options.as_slice(), [yes, no] if no == "No, go back"
        && yes.strip_prefix("Yes, switch to ").and_then(|s| s.split_whitespace().next()).is_some_and(|name| name.eq_ignore_ascii_case(model)))
}

/// Shift+tab until the agent says that it is in `to`, once round at most: gives what it said last, and whether a key went.
/// `press` gives None where no key may go.
fn steps_mode(to: &str, was: Option<String>, most: usize, mut press: impl FnMut() -> Option<Option<String>>) -> (Option<String>, bool) {
    let (mut now, mut pressed) = (was.clone(), false);
    for _ in 0..=most {
        if now.as_deref() == Some(to) { break; }
        let Some(says) = press() else { break };
        (now, pressed) = (says, true);
        // once round without it: left in the mode it was in
        if now == was { break; }
    }
    (now, pressed)
}

/// One shift+tab, for `steps_mode`.
fn press_mode(t: &Target) -> Option<Option<String>> {
    t.check_input().ok()?;
    match mux::next_mode(&t.pane, &t.agent) {
        Err(e) if e == mux::NO_MODE => None,
        // (a key that failed may have gone)
        said => Some(said.unwrap_or(None)),
    }
}

/// The mode a person chose in the browser, for an agent at rest that is still in the one they saw: gives the mode it says it is in
/// after. A refusal other than `maybe` comes before any key. At work it isn't done, for on the way it can be in a mode that asks nothing.
pub(crate) fn change_mode(t: &Target, from: &str, to: &str) -> Result<String, crate::serve::Refusal> {
    use crate::serve::{Refusal, not_switched};
    let _input = mux::queued_input(&t.pane).map_err(|e| not_switched(NotSwitched::Failed(e)))?;
    sub::takes_switch(&t.pane, Some(&t.conversation)).map_err(not_switched)?;
    let was = mux::mode_there(&t.pane, &t.agent);
    if was.as_deref() != Some(from) { return Err(Refusal::NotSwitched("changed", format!("{} is in another mode by now. Nothing was changed.", t.agent))); }
    let (now, pressed) = steps_mode(to, was, live::modes(&t.agent).len(), || press_mode(t));
    if !pressed && from != to { return Err(not_switched(NotSwitched::Asks(format!("{} asks something. Answer that first. Nothing was changed.", t.agent)))); }
    // (nobody chose this one: nothing that waits goes there by itself, until a person sends something)
    if pressed && now.as_deref().is_none_or(|now| now != from && now != to && live::free(now)) { crate::acts::hold(&t.pane); }
    now.ok_or_else(|| Refusal::Maybe(format!("Nobody knows which mode {} is in now. Look in its own terminal.", t.agent)))
}

/// An agent being started, and what to do once it is ready.
pub struct Starting {
    pub agent: String,
    pub model: String,
    pub effort: String,
    /// said to it once it is ready (and has asked nothing)
    pub words: Option<String>,
    /// the pane it takes over from, closed once it runs, and the band's note
    pub replaces: Option<(String, String)>,
    /// the conversation it takes up
    pub conv: Option<Conversation>,
}

/// A plan and its markdown as last read.
type PlanText = (crate::plan::Plan, String);

/// A mallee's session: the agent it follows, its conversation, what was said to it and what it is doing.
pub struct Session {
    pub root: PathBuf,
    /// The checkout on koala's home screen. Its conversation directory is shared across projects.
    pub koala_project: Option<PathBuf>,
    pub(crate) phone_lease: Option<std::fs::File>,
    /// the thread a phone opened off its list, and where it goes back to after a checkout's: koala's home and project
    pub(crate) opened: Option<Box<crate::open::Opened>>,
    koala_home: Option<(PathBuf, PathBuf)>,
    /// panes this session followed and moved on from without releasing them
    left: HashSet<String>,
    /// the pane whose agent ended here: this mallee's still, till another is in hand
    ended: Option<String>,
    final_screen: Option<String>,
    pub(crate) new_layout_web: bool,
    pub(crate) sessions: bool,
    pub target: Arc<Mutex<Target>>,
    pub tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    pub follower: Option<Arc<AtomicBool>>,
    /// A client's live stream needs stable turn numbers from the start.
    preview: bool,
    /// an agent being started, and the conversation the pane has open
    pub starting: Option<Starting>,
    pub warm: Option<Warm>,
    pub conv: Option<Conversation>,
    /// the name its agent gave the conversation ("" none yet): what names its tab
    pub named: String,
    /// switched to another agent: it is started with the next thing said
    pub hand_next: Option<Hand>,
    /// pi was picked in place of an agent that asks, and it was said that it never does: picked again, it is meant
    first_said: String,
    /// what the agent being started was started in, for its pane (`mode_of`)
    mode_next: String,
    /// the model being typed into the agent under this epoch, not yet the one shown
    model_next: Option<(u64, String)>,
    /// the agent, model and effort before the hand-over that is being started, shown again if it fails
    hand_was: Option<(String, String, String)>,
    /// when the person sent the message a hand-over goes with (`acts::now`), till it is there
    pub(crate) hand_began: Option<u128>,
    /// When a person said what is held for an agent that starts (`acts::now`).
    said_at: u128,
    /// Made to carry out one press of a person's, from the browser or a phone: when that was (`acts::now`). None: as it is pressed
    pub(crate) pressed: Option<u128>,
    /// the waiting switch this session was made to carry out, "" for every other one (`switching::Job`)
    pub(crate) made_for: String,
    /// a conversation goes over to another agent with a message, on a thread of its own: only that one knows whether the words went
    pub(crate) passing: bool,
    /// model and effort for the agent of the conversation taken up next, and for no agent that runs already; and whether of the two
    /// only the effort was chosen
    pub(crate) wakes_on: Option<(String, String, bool)>,
    /// what the one being started again on its conversation is started on: that conversation, and the model and effort, or why
    /// they aren't sent; and whether of the two only the effort was chosen. Set anew at each such start
    woken: Option<(String, Result<(String, String), String>, bool)>,
    /// the model and effort a new thread is started on, where the page named a model: noted on its pane once it is up
    begins_on: Option<(String, String)>,
    /// the model and effort shown as the agent ended: others by now were picked since
    ended_on: (String, String),
    /// the switch that waits, goes on or failed there, by whichever mallee it was chosen
    pub switch: Option<crate::switching::Switch>,
    /// the id of the last one chosen here to wait, or perhaps here: it stood there at the first look, as after mallee was
    /// closed and opened again
    switch_chosen: String,
    /// the thread (its epoch) that was looked at for one
    switch_looked: Option<u64>,
    /// after a switch that was cut off: its id and the two agents, for a person to choose (`switching::keep`)
    pub cut: Option<(String, [crate::switching::Side; 2])>,
    /// another agent has the place of this thread's since then, and isn't free to be followed yet
    pub(crate) replaced: Option<Instant>,
    /// the last refusal, and when
    refused: Option<(String, Instant)>,
    /// an agent is being started (or reads what it was handed) since then: the baton runs
    pub hand_started: Option<Instant>,
    pub agent: String,
    pub model: String,
    pub effort: String,
    pub agents: Vec<AgentInfo>,
    pub skills: Vec<Skill>,
    /// turns of conversations gone on from, and the bands between them
    pub before: Vec<Turn>,
    pub(crate) before_revision: u64,
    /// the open conversation's turns, by n: a turn that grew comes again
    pub live: BTreeMap<u64, Box<Turn>>,
    /// `live` is what a stream was told, not yet what a transcript says (`Msg::Unwritten`)
    unwritten: bool,
    /// the tool calls long behind what is laid out, a long thread's bulk, compressed a chunk at a time,
    /// oldest first, until read up to (`fit`): every call up to the last one's n is in one (but those of
    /// a part read since from before)
    /// the version of the plan Start was sent for, until it fails
    plan_starting: Option<(u64, String)>,
    /// that plan, while its Start is held for an agent that comes up: looked at again as the words go
    start_held: Option<crate::plan::Plan>,
    /// what a phone answered last, whether its agent named it (asks::named), and when: its box can be read once more
    /// as it goes
    pub(crate) answered: Option<(types::Asks, bool, Instant)>,
    /// the request of what is asked where only the redraw counter names it, since when it stands, and
    /// whether it was told: once it rested
    resting: std::cell::RefCell<Option<(String, Instant, bool)>>,
    /// messages and replies about a plan still being typed
    plan_replies: usize,
    /// the next message asks pi for a plan (it has no plan mode)
    pub plan_next: bool,
    /// the message on its way took plan_next: given back if it does not arrive
    plan_asked: bool,
    pub(crate) plan_read: std::cell::RefCell<Option<(Instant, Option<PlanText>)>>,
    frozen: Vec<Frozen>,
    /// a long transcript read from its end: where what is read of it begins, the number of its first turn
    /// (the next part before it is numbered beneath), and whether that part is being read
    unread: Option<(u64, u64)>,
    reading_earlier: bool,
    /// words to look for once the part being read has come: read side by side, both were numbered alike
    seek: Option<String>,
    /// the handoff message mallee typed into the new agent, shown as a band
    pub handed: String,
    /// An unsent handoff's context, without the draft the user took back.
    withheld_context: Option<String>,
    /// what was just sent, shown until the transcript has it
    pub pending: Option<String>,
    pub sent: Option<Instant>,
    /// the words that went then; empty where it was no message (an answer, a command)
    sent_words: String,
    /// what waits for the agent's turn to end (alt enter)
    pub queue: Vec<crate::drafts::Queued>,
    /// a turn ended and none has begun since: what waits may go
    pub rested: bool,
    /// the repository's conversations, for ↑
    pub heads: Vec<ConversationHead>,
    /// the agent's mode, as its screen last said it (it says none while it asks), and the one in hand on its list
    pub mode: String,
    /// /clear or /new was said: the conversation it left is not shown again
    pub cleared_from: Option<String>,
    /// mallee stopped the agent: it rests until something new happens
    pub stopped: Option<Instant>,
    /// Stop was requested but the agent has not yet returned to its prompt.
    pub stopping: Option<Instant>,
    /// whether its pane has said yet what its hooks say; and that it came to rest by its screen alone before that
    hook_read: bool,
    /// when its last turn was refused at a limit, by its file, and whether its pane has been read busy since
    refused_limit: Option<(i64, bool)>,
    /// and until when, in words
    limit: Option<String>,
    rest_unread: bool,
    /// a turn from elsewhere is in the transcript, and it was not seen at work: one can be shorter than a look at it
    unseen_turn: bool,
    /// What a person sent last, typed for sure, went while its agent's screen still said that it was stopped, and no look since
    /// was without that: the second of that Stop, and whether a reply to it was read.
    old_banner: Option<(i64, bool)>,
    /// the last message went to claude while it worked
    steered: bool,
    /// the last turn ended (not stopped): when, and how long it took
    pub done: Option<(Instant, u64)>,
    /// when a model was last chosen (seconds since 1970): replies before it do not say the model
    pub model_chosen: i64,
    /// at work, as settle decides it; seen at work since the last send; the
    /// newest reply's n and the last turn's n at the send; when a turn last changed
    pub busy: bool,
    /// something was sent and no reply has come since: a turn that ends so
    /// ended in an error the agent's own screen shows
    pub awaiting: bool,
    /// after a switch, when it was: the new conversation's turns from before
    /// are already shown above the band
    pub live_from: Option<i64>,
    /// what the agent's pane says: mallee's hooks' state, and its title
    pub hook: String,
    pub title: String,
    /// tokens in its context, 0 where it doesn't know, and how many it can hold: pi's own count. None: it doesn't say
    pub full: Option<(u64, u64)>,
    pub worked: bool,
    pub last_said: u64,
    pub sent_after: u64,
    pub changed: Instant,
    /// the first thing said, held while the new agent asks something first,
    /// and when it may be said once the question is answered
    pub first: Option<String>,
    pub first_after: Option<Instant>,
    pub state: WindowState,
    pub said_at_end: Vec<String>,
    /// since when the agent's own screen has shown it resting, while it has
    pub resting_since: Option<Instant>,
    /// when what its screen writes or does last changed
    pub screen_moved: Instant,
    /// when its last turn ended in an error
    pub failed: Option<Instant>,
    /// the turn ended with no reply seen: not shown as done
    pub done_quiet: bool,
    /// since when its question has waited for you
    pub asked_at: Option<Instant>,
    /// what its subs came to, said to it once it rests: (sub's pane, key, words)
    pub sub_news: Vec<(String, String, String)>,
    /// what mallee sends by itself could not go: not tried again before then
    retry: Option<Instant>,
    /// the main agent and its subs, as tabs over the card (none while it has no subs)
    pub tabs: Vec<sub::Tab>,
    /// First seen in this window, per helper and question.
    pub sub_waits: HashMap<String, Instant>,
    pub board: Vec<crate::board::Task>,
    /// the models used with each agent, in the order first used, for the panel
    pub recent: Vec<(String, String)>,
    /// the turns of each conversation that say what is typed on the timeline, by id
    pub said_in: HashMap<String, Vec<Turn>>,
    /// /memory's suggestions from the conversation in hand: its thread and the facts (None: asking)
    pub suggested: Option<(String, Option<Vec<String>>)>,
    /// a handoff's recap is being written: what is handed over waits for it
    pub recapping: bool,
    /// a recap the mallee says (coming back, after a long turn, /recap): what of, its words
    pub recap: Option<(recap::Kind, String)>,
    /// a recap asked for with /recap is being written
    pub recap_writing: bool,
    /// what had been sent when the last recap was asked for: one of a turn, or coming back, written
    /// while something more was sent is of a conversation gone on, and not said
    pub recap_asked: u32,
    /// how many times something was sent: what a recap is compared by (sent itself goes back to none
    /// once a turn ends, or fails)
    pub sends: u32,
    waits: Arc<Mutex<Waits>>,
    /// the conversation a coming-back recap was thought of for: once each
    pub recap_for: String,
    /// started as a platform (mallee dash): the agent here is the main one, and is told so
    pub platform: bool,
    pub dirty: bool,
    pub note: String,
    pub since: Option<Instant>,
    pub branch: String,
    /// where the repository keeps what its worktrees share (its .git)
    pub common: PathBuf,
}

impl Session {
    pub(crate) fn attach_terminal(&mut self, pane: &str, group: u32, id: Option<&str>) -> Result<(), String> {
        if !self.home() || self.starting.is_some() || self.target().terminal.is_some() || mux::under() != mallee_mux::Mux::Tmux {
            return Err("Open the terminal from a new local chat.".into());
        }
        let root = self.root.to_string_lossy();
        let sh = tmux::terminal(pane).filter(|sh| sh.group == group && sh.agent == self.agent && sh.wt == root)
            .ok_or("The selected agent is no longer in that terminal.")?;
        if !mux::tagged(pane, "parent").is_empty() {
            return Err("This agent already has a chat open.".into());
        }
        if let Some(id) = id && sh.session != id {
            let threads = readers::list(&self.agent, std::slice::from_ref(&sh.wt));
            if sh.thread(threads.iter()).is_none_or(|c| c.id != id) {
                return Err("This terminal no longer matches that chat.".into());
            }
        }
        if !mux::claim(pane, None)? { return Err("This agent already has a chat open.".into()); }
        self.retarget_with(pane.into(), Some(sh));
        Ok(())
    }

    /// A conversation taken up: joined where its agent runs, else started again on it; or, `hand_to_mine`,
    /// handed to the agent in hand, started with what is said next.
    pub fn take_up(&mut self, h: ConversationHead, hand_to_mine: bool) {
        self.take_up_at(h, hand_to_mine, None);
    }

    pub fn take_up_live(&mut self, h: ConversationHead, pane: &str) {
        self.take_up_at(h, false, Some(pane));
    }

    fn take_up_at(&mut self, h: ConversationHead, hand_to_mine: bool, live: Option<&str>) {
        self.withheld_context = None;
        // (for this one alone, also where it isn't taken up)
        let wakes_on = self.wakes_on.take();
        if hand_to_mine {
            if h.agent == self.agent {
                return self.note = format!("it is {}'s already: enter takes it up", h.agent);
            }
            if self.said_first(&h.agent, &self.agent.clone()) { return; }
            let turns = readers::Follower::new(h.conv.clone()).changes();
            let (agent, model, effort) = (self.agent.clone(), self.model.clone(), self.effort.clone());
            // that conversation, handed to the agent in hand: started with what is said next
            let was = (agent.clone(), model.clone(), effort.clone());
            *self.edit_before() = turns.clone();
            self.clear_turns();
            return self.pass_to(Hand { from: h.agent.clone(), id: h.id.clone(), turns, was, fork: false }, &agent, &model, &effort);
        }
        // from the look at the panes till one of its own is there, if it comes to that
        let turn = match mux::start_turn() {
            Ok(turn) => turn,
            Err(e) => return self.note = e,
        };
        // The sidebar is a snapshot. The agent may have exited, or a shell
        // started it, since the last refresh.
        let mut panes = mux::all_panes();
        panes.retain(|p| p.agent == h.agent && p.in_directory(&h.conv.cwd) && p.alive != Some(false));
        // a label nobody looked after since a /clear there: its agent has another by now, and this one's words are not for it
        for p in panes.iter_mut().filter(|p| p.terminal.is_none() && p.conversation() == h.conv.id) {
            let has = crate::koala::Target::of(p).conv;
            if has != h.conv.id {
                mux::tag(&p.id, "conv", &has);
                p.conv = has;
            }
        }
        if panes.iter().any(|p| p.terminal.is_some() && p.agent_session.is_empty()) {
            link_terminals(&mut panes, &readers::list(&h.agent, std::slice::from_ref(&h.conv.cwd)));
        }
        let selected = h.pane;
        let h = head(h.conv, &panes);
        if panes.iter().filter(|p| matches_conversation(p, &h.conv)).any(|p| {
            let exact_stream = live == Some(p.id.as_str()) && !p.helper() && p.factory.is_empty()
                && p.alive == Some(true) && Path::new(&p.stream) == crate::wired::dir(&p.id);
            p.id != h.pane || (selected.is_empty() && !exact_stream && !recoverable(p, &h.conv))
                || (!selected.is_empty() && p.id != selected)
        }) {
            let two = panes.iter().filter(|p| matches_conversation(p, &h.conv)).count() > 1;
            return self.note = if two { "This thread is open in two places · close one of them first" }
                else { "The active agent is ambiguous or changed. Select the live thread again." }.into();
        }
        let runs = !h.pane.is_empty() && mux::alive(&h.pane);
        if live.is_some_and(|pane| pane != h.pane || !runs) {
            return self.note = "The live agent changed or disconnected before its transcript was saved.".into();
        }
        // (started from elsewhere since: what was said is for the chosen model, not for whatever that one is on)
        if wakes_on.is_some() && runs { return self.note = "Its agent runs by now. Look at its model, then send this again.".into(); }
        // said before the thread on screen is cleared for it
        if !runs && let Err(e) = mux::folder(&h.cwd) { return self.note = e; }
        if runs && (selected.is_empty() || self.phone_lease.is_none()) {
            // picked with its agent, or left for another thread and not let go: this session's to come back to
            let claimed = if !selected.is_empty() || self.left.contains(&h.pane) { mux::claim(&h.pane, None) } else { mux::claim_available(&h.pane) };
            match claimed {
                Ok(true) => {}
                // a phone reads and writes beside who has it, and it stays theirs
                Ok(false) if mux::beside() && !self.phone() => {}
                Ok(false) => return self.note = "This agent already has a chat open.".into(),
                Err(why) => return self.note = why,
            }
        }
        if !runs && let Err(e) = mux::unopened(&h.conv, |p| self.is_warm(p)) { return self.note = e; }
        self.before.clear();
        self.clear_turns();
        self.live_from = None;
        // what was to go to another agent was the thread's that was here
        self.hand_next = None;
        if runs {
            self.agent = h.agent.clone();
            self.model = h.model.clone();
            self.model_chosen = 0;
            if let Some(p) = mux::all_panes().into_iter().find(|p| p.id == h.pane) {
                if p.marks_after(h.conv.model_at) { self.model.clone_from(&p.model); }
                self.marked(&p);
            }
            self.skills = slash::skills(&self.agent, &self.root);
            self.retarget(h.pane.clone());
            return self.found(h);
        }
        self.note = format!("taking it up with {}…", h.agent);
        if let Some(old) = crate::wired::last_of(&h.agent, &h.conv.id) {
            let model = h.model.clone();
            return self.go_on_over_protocol(old, Some(h.conv), model, wakes_on.map(|(model, effort, _)| (model, effort)), Some(turn));
        }
        // (what was picked since it ended isn't known to fit: the choice from before is not put in its place)
        let picked = self.ended.is_some() && self.conv.as_ref().is_some_and(|c| c.id == h.conv.id) && (&self.model, &self.effort) != (&self.ended_on.0, &self.ended_on.1);
        self.woken = match wakes_on {
            Some((model, effort, alone)) => Some((String::new(), Ok((model, effort)), alone)),
            None if picked => None,
            None => crate::switching::again_on(&h.conv).map(|(conv, to)| (conv, to, false)),
        };
        let (model, effort) = self.woken.as_ref().and_then(|(_, to, _)| to.as_ref().ok()).cloned().unwrap_or_default();
        let argv = agents::argv(&h.agent, &model, &effort, &readers::resume(&h.conv));
        let model = if model.is_empty() { h.model.clone() } else { model };
        // taken up with nothing said: nothing to wait for an answer to (starting covers its start)
        self.starting = Some(Starting { agent: h.agent.clone(), model, effort, words: None, replaces: None, conv: Some(h.conv.clone()) });
        let start = self.starting.as_ref().unwrap();
        let protocol = self.codex_launch(&h.conv.cwd, &start.agent, &start.model, &start.effort, "", Some(h.conv.id.clone()));
        launch_pane(h.conv.cwd, h.agent.clone(), self.in_project(argv), self.tx.clone(), Msg::Started, None, Some((turn, h.conv.id)), false, String::new(), protocol);
    }
    /// A thread that was driven over its protocol goes on over it (`sub::go_on_wired`), off the screen's thread.
    /// `turn`: held till it says its conversation, so that of two that ask at once one starts it.
    fn go_on_over_protocol(&mut self, old: String, conv: Option<Conversation>, model: String, chosen: Option<(String, String)>, turn: Option<std::fs::File>) {
        // (it may be another agent's than the one on screen)
        let of = crate::wired::past(&old).unwrap_or_default();
        let of = |k: &str| of.get(k).cloned().unwrap_or_default();
        self.starting = Some(Starting { agent: of("mallee_agent"), model, effort: of("mallee_effort"), words: None, replaces: None, conv });
        let (tx, who) = (self.tx.clone(), Who::now());
        thread::spawn(move || {
            let done = crate::sub::go_on_wired(&old, chosen, who);
            drop(turn);
            let _ = tx.send(Msg::Started(done));
        });
    }

    /// The words of a thread being taken up, at once: its agent can take seconds to come up. For a window of mallee's own: what a
    /// browser or a phone streams is told of the thread once its agent is there. (Read again then: turns go by their number.)
    pub fn show_waking(&mut self) {
        let Some(s) = &self.starting else { return };
        let Some(c) = s.conv.clone() else { return };
        // (of the woken thread from here on: it is named so, and a start that fails leaves it that agent's)
        (self.agent, self.model, self.effort) = (s.agent.clone(), s.model.clone(), s.effort.clone());
        self.skills = slash::skills(&self.agent, &self.root);
        self.retarget(String::new());
        self.found(head(c, &[]));
    }

    fn pressed_at(&self) -> u128 { self.pressed.unwrap_or_else(crate::acts::now) }

    /// An explicit model request or message can retry a failed lookup without waiting on the provider.
    pub fn retry_opencode(&self) {
        // Another window may have recovered and filled the shared cache already.
        let retry = mallee_threads::opencode::Discovery::retry();
        if retry.is_some() || self.agents.iter().any(|a| a.name == "opencode" && a.installed && a.models.is_empty()) {
            let tx = self.tx.clone();
            thread::spawn(move || { let _ = tx.send(Msg::Agents(agents::requested(retry))); });
        }
    }

    /// What you say, to the agent: held for one starting, starting it where there is none yet, else sent.
    pub fn say(&mut self, text: &str) {
        self.said_at = self.pressed_at();
        // (another agent picked since it ended: these words are for that one, below)
        if self.disconnected() && self.starting.is_none() && self.hand_next.is_none() {
            // (handed over: this one isn't woken beside the other by a message meant for that. One started again is on this same
            // conversation, and is found and joined below)
            if let (Some(old), Some(c)) = (&self.ended, &self.conv)
                && let Some(new) = crate::switching::follows(old, &c.id).filter(|new| crate::switching::handed(new, &c.id)) {
                let why = format!("{} took this over, in another window of mallee. Open its thread to go on. Nothing was sent.", mux::tagged(&new, "agent"));
                let _ = self.tx.send(Msg::SendFailed(self.target().epoch, why));
                return;
            }
            // its conversation taken up again, these words said to it once it runs
            if let Some(old) = self.ended.clone().filter(|old| crate::wired::past(old).is_some()) {
                // (also where no transcript says which conversation it was: its own stream does)
                let (conv, model) = (self.conv.clone(), self.model.clone());
                self.note = format!("taking it up with {}…", self.agent);
                self.go_on_over_protocol(old, conv, model, None, None);
            } else if let Some(c) = self.conv.clone() { self.take_up(head(c, &[]), false); }
            if self.home() && self.starting.is_none() {
                let why = if self.conv.is_some() { std::mem::take(&mut self.note) } else { "Agent exited · Reconnect or /resume".into() };
                let _ = self.tx.send(Msg::SendFailed(self.target().epoch, why));
                return;
            }
        }
        if let Some(h) = self.hand_next.take() {
            return self.hand_now(h, text);
        }
        if self.passing {
            let why = format!("{} is taking over with your last message. Send this once it has. Nothing was sent.", self.agent);
            let _ = self.tx.send(Msg::SendFailed(self.target().epoch, why));
            return;
        }
        if let Some(prefix) = self.withheld_context.take() {
            self.handed = format!("{prefix}{}{text}", handoff::SAID);
            // (sent by a person after that Stop)
            self.hand_began = None;
            self.pending = Some(text.to_string());
            if let Some(st) = self.starting.as_mut() {
                st.words = Some(self.handed.clone());
            } else {
                self.first = Some(self.handed.clone());
                self.first_after = Some(Instant::now());
            }
            self.note.clear();
            self.dirty = true;
            return;
        }
        if let Some(st) = self.starting.as_mut() {
            // one is starting already (a conversation taken up, slow to open): said to it once it runs,
            // where a second agent was started for it
            st.words = Some(st.words.take().map_or(text.to_string(), |w| format!("{w}\n\n{text}")));
            self.pending = st.words.clone();
            self.dirty = true;
            return;
        }
        if self.home() {
            // on screen at once, started after this frame
            self.note = format!("starting {}…", self.agent);
            self.pending = Some(text.to_string());
            self.dirty = true;
            self.start(Some(text));
            return;
        }
        self.send(text);
    }
    /// A reply about the plan waiting here (Start is sent once a version): through plan::deliver to an agent
    /// that runs, else as words for the one it starts. False when there is nothing to reply to.
    /// Why not, when nothing was sent.
    pub fn reply_plan(&mut self, reply: crate::plan::Reply) -> Result<(), String> {
        let plan = self.plan_now().ok_or("The plan changed. Nothing was sent.")?;
        self.reply_to(plan, reply)
    }

    /// Start, for the plan that was drawn and no other.
    pub fn start_plan(&mut self, (drawn, text): &(crate::plan::Plan, String)) -> Result<(), String> {
        let plan = self.plan_now().filter(|now| now.key() == drawn.key()).ok_or(crate::plan::CHANGED)?;
        plan.may_start(text)?;
        self.reply_to(plan, crate::plan::Reply::Start)
    }

    fn reply_to(&mut self, plan: crate::plan::Plan, reply: crate::plan::Reply) -> Result<(), String> {
        if self.plan_starting.as_ref() == Some(&plan.key()) { return Err("Start is sent".into()); }
        // taken up again it can be in its Plan agent still, which refuses to build: switched only on a live screen
        if self.pane().is_empty() && plan.agent == "opencode" && reply == crate::plan::Reply::Start {
            return Err("opencode is not running: /resume, then Start. Nothing was sent.".into());
        }
        if self.refuses_to_wait() { return Err(mux::STILL_STARTING.into()); }
        self.plan_asked = false;
        let words = plan.words(&reply);
        if reply == crate::plan::Reply::Start { self.plan_starting = Some(plan.key()); }
        if self.pane().is_empty() || self.home() || self.starting.is_some() || self.hand_next.is_some() || self.withheld_context.is_some() {
            // ponytail: with what is handed over to another agent it isn't looked at again: refused there, the conversation it goes
            // with would be lost. Better once that is held back for the next words
            let alone = self.hand_next.is_none() && self.withheld_context.is_none();
            if reply == crate::plan::Reply::Start { self.start_held = alone.then_some(plan); }
            self.say(&words);
            return Ok(());
        }
        let (tx, target, agent) = (self.tx.clone(), self.target(), self.agent.clone());
        let to = target.recipient.as_deref().cloned().unwrap_or_else(|| mux::Pane { id: target.pane.clone(), agent: agent.clone(), ..Default::default() });
        let through = self.state.asks.clone();
        let answered = through.is_some();
        self.plan_replies += 1;
        let sent_at = crate::acts::now();
        let waiting = (!answered).then(|| self.waits_to_go());
        let start = reply == crate::plan::Reply::Start;
        thread::spawn(move || {
            let _replying = Replying(tx.clone());
            let say = |words: &str| match &target.recipient {
                _ if agent == "codex" && codex_locked(&mux::capture(&to.id)) => Err(CODEX_LOCKED.into()),
                // (started elsewhere at the same moment, it would be told to start twice)
                owner if start => mux::say_if(&to.id, &agent, owner.as_deref(), words, Who::Person(sent_at), crate::acts::at_rest),
                Some(p) => mux::say_to(p, words, Who::Person(sent_at)),
                None => mux::say(&to.id, &agent, words, Who::Person(sent_at)),
            };
            let result = waiting.map_or(Ok(()), |w| w.goes(&to.id)).and_then(|()| target.check_input()).and_then(|_| crate::plan::deliver(&to, &plan, &reply, say));
            if result.is_ok() { crate::acts::goes_on(&to.id, sent_at); }
            if let Some(expected) = through {
                let _ = tx.send(Msg::Answered(target.epoch, Box::new(expected), result.map(|_| None)));
                return;
            }
            match result {
                Err(e) => { let _ = tx.send(Msg::SendFailed(target.epoch, e)); }
                Ok(()) => { let _ = tx.send(Msg::Delivered(target.epoch)); }
            }
        });
        if !answered { self.record_send(&words, None, false); }
        Ok(())
    }

    /// The plan last given here, started or not, its markdown (while claude asks about it the words of its call, never its file's), and what names this version of it to a phone.
    pub(crate) fn phone_plan(&self) -> Option<(crate::plan::Plan, String, String)> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let file = self.conv.as_ref().map(|c| c.file.as_path()).unwrap_or(Path::new(""));
        let mut plan = self.no_box(crate::plan::find(&self.agent, file, self.live.values().map(Box::as_ref))?);
        plan.started |= self.plan_starting.as_ref() == Some(&plan.key());
        let mut hash = DefaultHasher::new();
        let text = match self.plan_question().flatten().filter(|_| self.runs() == self.agent) {
            // (its file may be written to while it asks: that is no other question)
            Some(words) => words.to_owned(),
            None => { plan.key().hash(&mut hash); plan.text() }
        };
        text.hash(&mut hash);
        Some((plan, text, format!("{:016x}", hash.finish())))
    }

    /// Whether a yes that comes from a phone or a page is to the plan its agent asks about. `named`: with the version it was shown, held
    /// to what is asked now already (`open::plan_as_read`). Without the words of claude's call no plan here is known to be that one.
    pub(crate) fn may_approve(&self, named: bool) -> Result<(), String> {
        match self.plan_question() {
            Some(None) => Err(crate::plan::unseen(self.runs())),
            Some(Some(_)) if named => Ok(()),
            _ => self.phone_plan().map_or(Ok(()), |(plan, text, _)| plan.may_start(&text)),
        }
    }

    /// A phone's reply about that plan, to the agent that runs: through its own approval, else as a phone's words.
    pub(crate) fn phone_reply_plan(&mut self, plan: &crate::plan::Plan, reply: &crate::plan::Reply) -> Result<(), String> {
        let target = self.target();
        target.check_input()?;
        let pane = mux::all_panes().into_iter().find(|p| p.id == target.pane).ok_or("The agent exited. Nothing was sent.")?;
        let approval = self.state.asks.as_ref().is_some_and(|a| crate::plan::approval(&self.agent, a));
        let asked = self.state.asks.clone().map(|a| { let named = asks::named(&target.pane, self.runs(), &a); (a, named, Instant::now()) });
        let start = *reply == crate::plan::Reply::Start;
        let mut typed = false;
        crate::plan::deliver(&pane, plan, reply, |words| {
            typed = true;
            // put away just now, it is still what was last read of the screen
            if approval { self.state.asks = None; }
            // several comments in a row reach it while it works on the first
            self.phone_prompt(words, !start, false).map_err(crate::serve::Refusal::said)
        })?;
        if approval { self.answered = asked; }
        if !typed { self.record_send("", None, true); }
        if start { self.plan_starting = Some(plan.key()); }
        Ok(())
    }

    /// Words as an agent with no plan of its own is asked for one, while it is in its plan mode (opencode)
    /// or the next message is to be a plan (pi); the words as they are otherwise.
    pub fn planned(&mut self, text: String) -> String {
        self.plan_asked = false;
        if text.starts_with('/') { return text; }
        let next = std::mem::take(&mut self.plan_next);
        let wants = next || (self.agent == "opencode" && self.mode == "plan");
        if !wants || self.plan().is_some() || self.state.asks.is_some() { return text; }
        let asked = crate::plan::ask(&self.agent, &text);
        self.plan_asked = next && asked.is_some();
        asked.unwrap_or(text)
    }

    pub fn plan_command(&self) -> crate::slash::Plan {
        let pane = self.pane();
        if !crate::wired::is(&pane) || self.skills.iter().any(|s| s.name == "plan") {
            return crate::slash::plan(&self.agent, &self.skills);
        }
        if mallee_driver::wire::modes(&crate::wired::dir(&pane)).is_some_and(|s| s.choices.iter().any(|c| c.value == "plan")) {
            crate::slash::Plan::Mode
        } else {
            crate::slash::Plan::None
        }
    }

    /// Says `text` to the agent: a number while it asks answers that (never with leave: `ON_CARD`), words where it takes your own
    /// go there, anything else is typed in as what you say.
    pub fn send(&mut self, text: &str) {
        // (the browser's words come here without the card's commands)
        if text.trim() == "/plan" {
            match self.plan_command() {
                crate::slash::Plan::Mode => return self.take_mode("plan"),
                crate::slash::Plan::None if crate::wired::is(&self.pane()) => return self.note = format!("{} has no plan mode", self.agent),
                _ => {}
            }
        }
        // (sent after any Stop there was)
        self.hand_began = None;
        self.send_held(text, None);
    }

    /// The first words of a hand-over typed now, for one who waits for that. A Stop pressed since they were sent holds them.
    pub(crate) fn says_first(&mut self) {
        self.first_after = None;
        if let Some(text) = self.first.take() { self.send_held(&text, None); }
    }

    /// The next message, as one that can still be called off.
    fn waits_to_go(&self) -> Waiting {
        self.waits.lock().unwrap().now += 1;
        Waiting(self.waits.clone(), self.sends + 1) // as record_send counts it
    }

    /// Calls off what is on its way and not typed yet: true where there was any. Its words come back as they do when they
    /// can't go (`Msg::SendFailed`, `Msg::Unsent`), and count as on their way until then.
    pub fn call_off(&mut self) -> bool {
        {
            let mut w = self.waits.lock().unwrap();
            if w.now == 0 { return false; }
            w.off = self.sends;
        }
        let pending = self.pending.take();
        self.confirm_stop();
        self.pending = pending;
        self.note = CALLED_OFF.into();
        true
    }

    /// A client of `mallee serve` hears `true` and may be gone before a wait is over: it is told at once.
    fn refuses_to_wait(&self) -> bool { mux::beside() && !self.home() && mux::starting(&self.pane()) }

    fn send_held(&mut self, text: &str, held: Option<Held>) {
        let (pane, agent) = (self.pane(), self.runs().to_string());
        // A number while it asks answers the question
        let question = self.state.asks.clone();
        let answer = question.as_ref().filter(|a| !a.options.is_empty()).and_then(|_| text.parse::<u64>().ok()).filter(|&n| n >= 1);
        // but gives no leave: here nobody knows whether the question was seen, let alone all of it
        if let (Some(n), Some(a)) = (answer, &question) && (sub::leave(a) || mallee_driver::asks::approval(&agent, a))
            && (sub::grants(a, n) || n as usize > a.options.len()) {
            let (at, why) = (self.target().epoch, ON_CARD.to_string());
            // (no send has the number 0: what is on its way, or goes before this is heard, is not touched)
            let _ = self.tx.send(match held { Some(held) => Msg::Unsent(at, 0, held, why), None => Msg::SendFailed(at, why) });
            return;
        }
        // words while it asks, where it offers to take your own (claude's Type something): that option, then the words
        let owned = answer.is_none() && !text.starts_with('/') && question.as_ref().is_some_and(|a| asks::own_key(a, &agent).is_some());
        // typed into the agent off the screen's thread: the screen answers at once
        if answer.is_none() && !owned && held.is_none() && self.refuses_to_wait() {
            let _ = self.tx.send(Msg::SendFailed(self.target().epoch, mux::STILL_STARTING.into()));
            return;
        }
        let line = text.to_string();
        let start = self.start_held.clone().filter(|p| text.contains(&p.words(&crate::plan::Reply::Start)));
        let key = start.as_ref().map(crate::plan::Plan::key);
        let seen = move || if start.is_none_or(|p| p.current()) { Ok(()) } else { Err(crate::plan::CHANGED.to_string()) };
        let (tx, target, sent_at) = (self.tx.clone(), self.target(), self.pressed_at());
        // (first words are for an agent this mallee started itself, up by now)
        let waiting = (answer.is_none() && !owned && !matches!(held, Some(Held::First(_)))).then(|| self.waits_to_go());
        let at = pane.clone();
        let owner = target.recipient.clone();
        // sent by itself, not by you as you say it
        let by_itself = matches!(held, Some(Held::Queued(..) | Held::News(_)));
        let may = if matches!(held, Some(Held::News(_))) { crate::acts::may_report } else { crate::acts::may_go };
        // the message of a hand-over, held by a Stop pressed since it was sent
        let since = self.hand_began.filter(|_| !by_itself);
        // (first words were sent as you said them, however long their agent took to come up)
        let first = matches!(held, Some(Held::First(_))).then_some(self.said_at);
        let who = if by_itself { Who::Itself } else { Who::Person(since.or(first).unwrap_or(sent_at)) };
        let unstopped = move |p: &str| if since.is_some_and(|at| crate::acts::stopped_since(p, at)) { Err(crate::acts::STOPPED_FIRST.to_string()) } else { Ok(()) };
        let send = move || match (answer, question) {
            _ if unstopped(&pane).is_err() => Err(crate::acts::STOPPED_FIRST.into()),
            // Codex can draw its lock screen after the first prompt has settled.
            _ if agent == "codex" && codex_locked(&mux::capture(&pane)) => Err(CODEX_LOCKED.into()),
            (Some(n), Some(a)) => asks::pick(&pane, &agent, &a, n),
            (None, Some(a)) if owned => asks::reply(&pane, &agent, &a, &asks::Reply::Words(line)),
            _ if by_itself => mux::say_if(&pane, &agent, owner.as_deref(), &line, who, may),
            _ if since.is_some() => mux::say_if(&pane, &agent, owner.as_deref(), &line, who, |p| unstopped(&p.id)),
            _ => match owner {
                Some(p) => mux::say_to(&p, &line, who),
                None => mux::say(&pane, &agent, &line, who),
            },
        };
        let nth = self.sends + 1; // as record_send counts it
        crate::drafts::step();
        // on its way until it is typed, whatever turn is read meanwhile (a command has none)
        self.plan_replies += 1;
        let replying = Replying(tx.clone());
        thread::spawn(move || {
            let _replying = replying;
            let settled = || if let Some(key) = &key { let _ = tx.send(Msg::StartSettled(key.clone())); };
            if let Err(e) = waiting.map_or(Ok(()), |w| w.goes(&at)).and_then(|()| seen()).and_then(|()| target.check_input()).and_then(|_| send()) {
                let _ = tx.send(match held {
                    // (some of it typed: it is on its screen, not to be typed again)
                    // (stopped, or a Start of a plan that changed since, it isn't tried again by itself)
                    Some(held) if !sub::maybe_sent(&e) && e != crate::acts::STOPPED_FIRST && e != crate::plan::CHANGED => Msg::Unsent(target.epoch, nth, held, e),
                    _ => { settled(); Msg::SendFailed(target.epoch, e) }
                });
            } else {
                settled();
                if !by_itself { crate::acts::goes_on(&target.pane, sent_at); }
                if let Some(Held::News(news)) = held { for (pane, key, _) in news { mux::tag(&pane, "reported", &key); } }
                let _ = tx.send(Msg::Delivered(target.epoch));
            }
        });
        self.record_send(text, answer, owned);
        crate::drafts::step();
    }

    /// A phone prompt may never double as a choice in a newly appeared permission dialog.
    /// `steer`: said while it works, as Enter in its own screen does. `waited`: it goes by itself, as its turn came.
    /// Every refusal before the paste has a code: nothing was typed. After it, none.
    pub(crate) fn phone_prompt(&mut self, words: &str, steer: bool, waited: bool) -> Result<(), crate::serve::Refusal> {
        if self.agent == "opencode" && !waited { self.retry_opencode(); }
        use crate::serve::Refusal::{Busy, Draft, Held, Unsupported};
        const CHECK: &str = "Check the active koala and any pending question before sending.";
        let (target, sent_at) = (self.target(), self.pressed_at());
        let who = if waited { Who::Itself } else { Who::Person(sent_at) };
        // (a person's own words that came too late don't wait here)
        let stopped = |e: String| if waited { Held(e) } else { Busy(e) };
        if mux::starting(&target.pane) { return Err(Busy(mux::STILL_STARTING.into())); }
        let helper = target.opened.as_ref().is_some_and(|p| !p.parent.is_empty());
        if words.chars().any(|c| c.is_control() && c != '\n' && c != '\t') { return Err(Unsupported("These words hold signs that can't be typed.".into())); }
        // (typed here and not by `say`, which asks the same)
        crate::models::check_slash_model(&target.agent, words).map_err(Unsupported)?;
        if let Some(p) = target.opened.as_ref().filter(|p| !p.stream.is_empty()) {
            // no screen of its own: its stream takes each message as its next turn
            target.check_phone()?;
            if waited && let Some(why) = crate::acts::why_held(&p.id) { return Err(Held(why)); }
            let state = sub::state(&mux::Pane { state: mux::tagged(&p.id, "state"), ..(**p).clone() });
            let can_steer = mallee_driver::wire::at(std::path::Path::new(&p.stream)).name() != "acp";
            if state == sub::State::Waiting || self.stopping.is_some() || (state == sub::State::Working && (!steer || !can_steer)) {
                return Err(Busy(if state == sub::State::Working && steer && !can_steer {
                    "it is at work: stop its turn, or wait for it to end".into()
                } else {
                    CHECK.into()
                }));
            }
            mux::reach(&p.id).map_err(Busy)?;
            crate::halt::may(&p.id, who).map_err(stopped)?;
            mux::say_stream(p, words, who)?;
            mux::tag(&p.id, "sent", &now().to_string());
            if !waited { crate::acts::goes_on(&p.id, sent_at); }
            self.record_send(words, None, false);
            return Ok(());
        }
        let _input = mux::input(&target.pane).map_err(Busy)?;
        mux::check_opencode_mode(&target.pane, &target.agent).map_err(Unsupported)?;
        crate::switching::may_type(&target.pane, None).map_err(Busy)?;
        target.check_phone()?;
        let listed = mux::all_panes().into_iter().find(|p| p.id == target.pane).ok_or(crate::serve::Refusal::Gone)?;
        let mut limited = false;
        if waited {
            crate::acts::may_go(&listed).map_err(|e| if e.contains(crate::acts::WAITS) { Held(e) } else { Busy(e) })?;
        } else if !steer {
            limited = crate::acts::takes_a_persons(&listed).map_err(|e| Busy(if e == crate::acts::JUST { format!("{e} Send it again in a moment.") } else { e }))?;
        }
        // the last permission its hooks told of: another one can come before its box is drawn
        let permission = asks::permission(&target.pane);
        let asked = mux::try_asked(&target.pane).map_err(Busy)?;
        let ready = |screen: &str| {
            // (not read, it may ask)
            let Ok(hook) = mux::try_tagged(&target.pane, "state") else { return false };
            let interrupted = self.stopped.is_some() && match self.agent.as_str() {
                "codex" => codex_status(screen).1,
                "claude" => claude_interrupted(screen),
                _ => false,
            };
            // (asked again at each look: a turn begun in its own window meanwhile is in its file)
            let limited = limited && crate::acts::last_refused(&listed);
            let refused = hook == "asks" && stopped_short(&self.agent, screen) && asks::permission(&target.pane) == permission;
            (hook != "asks" || refused) && (steer || limited || hook != "busy" || interrupted)
                // the call it stopped at still stands above, as if it did that
                && !screen.trim().is_empty() && (steer || limited || refused || interrupted || !detail_of(&self.agent, screen).working)
                && !asks::may_ask(self.runs(), screen)
                // (its box stands above the menu, and looks empty)
                && !mallee_threads::usage::menu_stands(&self.agent, screen)
                && !live::sign_in(screen) && (self.agent != "codex" || !codex_locked(screen))
        };
        // the question just answered can still be what was last read: the screen looked at now says whether it is there
        let asks = self.state.asks.is_some() && !self.answered_just_now(&serde_json::Value::Null);
        if (self.busy && !steer && !limited) || self.stopping.is_some() || asks || self.state.sign_in || self.first.is_some() {
            // (which check said busy, in a failed test's output: both say the same words to the person)
            #[cfg(test)]
            eprintln!("busy, before the screen: busy {} limited {limited} stopping {} asks {asks} sign-in {} first {}", self.busy, self.stopping.is_some(), self.state.sign_in, self.first.is_some());
            return Err(Busy(CHECK.into()));
        }
        mux::may_key(&target.pane, &self.agent).map_err(Busy)?;
        let read = || tmux::screen(&target.pane, &self.agent);
        if let Some(request) = permission.as_ref().filter(|_| ready(&read())) { thread::sleep(mux::undrawn(request)); }
        let empty = |screen: &str| tmux::check_phone_input(&target.pane, &self.agent, screen).is_ok();
        let mut screen = settled(read, |screen| ready(screen) && empty(screen));
        while ready(&screen) && !empty(&screen) && crate::acts::just_sent(&target.pane) { screen = settled(read, |screen| ready(screen) && empty(screen)); }
        if !ready(&screen) {
            #[cfg(test)]
            eprintln!("busy, the screen isn't ready: hook {:?} limited {limited}\n{screen}", mux::try_tagged(&target.pane, "state"));
            return Err(Busy(CHECK.into()));
        }
        tmux::check_phone_input(&target.pane, &self.agent, &screen).map_err(Draft)?;
        let canonical = tmux::line_input(&target.pane).map_err(Busy)?;
        if canonical && words.contains('\n') {
            return Err(Unsupported("A line-mode terminal cannot safely paste multiple lines.".into()));
        }
        if target.address().is_empty() && !mux::tagged(&target.pane, "phone_first").is_empty() {
            return Err(Busy("Wait for the first message to appear in this koala before sending again.".into()));
        }
        // Local commands such as /thinking may never create a transcript.
        let first = target.address().is_empty() && !words.trim_start().starts_with('/');
        if first {
            mux::tag(&target.pane, "phone_first", "1");
            if mux::tagged(&target.pane, "phone_first") != "1" { return Err(crate::serve::Refusal::Gone); }
        }
        crate::halt::may(&target.pane, who).map_err(stopped)?;
        // The agent can ask for approval while the paste settles. Enter must not answer it.
        let act = crate::acts::said_to(&listed);
        crate::acts::mark(&target.pane, act);
        let deliver = || {
            // from the first paste on the words are there: whoever sent them hears that they didn't go
            let unsure = |why: &str| format!("Text may already be in Terminal. Check it before retrying. {why}");
            let unsent = |why: String| unsure(&format!("Mallee didn't press Enter. {}", why.trim_end_matches("Nothing was sent.").trim_end()));
            let there = || crate::halt::may(&target.pane, who).and_then(|()| looked_again(|| target.check_input()));
            // a picture goes in by itself, as from the terminal. Only where the sign it leaves in the box is known
            let (rest, pictures) = if !canonical && matches!(self.agent.as_str(), "claude" | "codex") {
                let files = crate::config_file("web-files");
                mallee_mux::tmux::paste_images(words, |path| added_file(&files, path),
                    |path, one| mux::under().paste(&target.pane, path).map_err(|e| if one { unsure(&e) } else { e }),
                    // after each the same is asked as before Enter
                    || there().and_then(|()| if ready(&read()) && mux::try_asked(&target.pane)? == asked { Ok(()) } else { Err("The agent asks something now, or works.".into()) }).map_err(unsent))?
            } else { (words.to_string(), 0) };
            if !rest.is_empty() { mux::under().paste(&target.pane, &rest).map_err(|e| if pictures > 0 { unsure(&e) } else { e })?; }
            thread::sleep(Duration::from_millis(if matches!(self.agent.as_str(), "claude" | "codex") { 400 } else { 80 }));
            there().map_err(unsent)?;
            let sent = |shown: &str| tmux::after_pictures(&self.agent, &screen, shown, &rest, canonical, pictures).is_some_and(|ui| ready(&ui));
            // each look is at the same thread still: Enter follows the last one at once
            let look = || there().map(|()| read());
            if !tmux::arrived(&self.agent, &rest, look, sent).map_err(unsent)? {
                return Err(unsent("The prompt changed after paste.".into()));
            }
            // the words stand in its message box: a question answered before them is gone (as in `mux::stands`)
            if !canonical { mux::untag(&target.pane, "tried"); }
            // a question that came since would take this Enter as its answer; never pressed a second time
            match mux::enter_unless_asked(&target.pane, &asked) {
                Ok(true) => Ok(()),
                Ok(false) => Err(unsent("The agent asks something now.".into())),
                Err(e) => Err(unsure(&e)),
            }
        };
        if let Err(e) = deliver() {
            if first { mux::untag(&target.pane, "phone_first"); }
            return Err(e.into());
        }
        crate::acts::mark(&target.pane, act);
        if !waited { crate::acts::goes_on(&target.pane, sent_at); }
        if helper { mux::tag(&target.pane, "sent", &now().to_string()); }
        self.typed(words, waited);
        Ok(())
    }

    /// Typed, and Enter pressed. (The agent may still not have taken it: a \ at its end, an open list of files.)
    // ponytail: the terminal counts what it sends before it is typed, and it can still fail: a Stop taken from the old banner
    // stands there until the agent is seen at work. Told by Msg::Delivered if that is ever in the way
    fn typed(&mut self, words: &str, waited: bool) {
        let before = self.stopped_at();
        self.record_send(words, None, false);
        // (a command has no words to know its turn by)
        self.old_banner = before.filter(|_| !waited && self.state.interrupted && !self.sent_words.is_empty()).map(|at| (at, false));
    }

    /// The second it was stopped in, or the one after.
    fn stopped_at(&self) -> Option<i64> { self.stopped.map(|s| now() - s.elapsed().as_secs() as i64) }

    /// A client needs delivery errors before it dismisses a question.
    pub fn reply(&mut self, a: &types::Asks, reply: &asks::Reply, request: Option<&str>) -> Result<(), String> {
        let (target, who) = (self.target(), Who::of_command());
        let input = mux::input(&target.pane)?;
        target.check_input()?;
        if self.phone_lease.is_some() && (request.is_none() || asks::pane_prompt(&target.pane, self.runs(), a).as_deref() != request) {
            return Err("The question changed. Review it again.".into());
        }
        // A redraw can hide a digit still buffered by the tty. Never append a remote answer to it.
        if self.phone_lease.is_some() && tmux::line_input(&target.pane)? {
            return Err("Finish this line-mode question in Terminal.".into());
        }
        asks::reply_locked(input, &target.pane, self.runs(), a, reply, request, None, who)?;
        let choice = match reply {
            asks::Reply::Choices(ns) if a.ticked.is_empty() => ns.first().copied(),
            _ => None,
        };
        self.record_send("", choice, true);
        Ok(())
    }

    /// Answers what an opened thread asks, if it still does: a sub's or a stream's as `mallee sub answer` does.
    /// False, nothing sent: it changed, closed, or was asked again. Once a key may have gone for it, no other goes before
    /// its agent has shown to have taken that (asks::ANSWERED): one that is late would take it for its next question's.
    pub(crate) fn phone_answer(&mut self, a: &types::Asks, reply: asks::Reply, request: &str, card: &serde_json::Value, change: Option<&str>, refuses: bool) -> Result<bool, String> {
        let target = self.target();
        let trust = self.opened.as_ref().filter(|_| self.agent == "claude" && card["whole"] == true
            && matches!(&reply, asks::Reply::Choices(ns) if matches!(ns.as_slice(), [1] | [2])))
            .map(|o| o.works_in()).filter(|folder| asks::claude_folder(a, folder));
        if trust.is_none() { target.check_input()?; }
        let stream = target.opened.as_ref().is_some_and(|p| !p.stream.is_empty());
        if !stream {
            if asks::pane_prompt(&target.pane, self.runs(), a).as_deref() != Some(request) { return Ok(false); }
            if tmux::line_input(&target.pane)? { return Err("Finish this line-mode question in Terminal.".into()); }
            // several keys, and no hook that says it is still the same one between them
            if asks::permission(&target.pane).is_none() && (!a.ticked.is_empty() || !matches!(reply, asks::Reply::Choices(_))) {
                return Err("Finish this question in Terminal. Its identity changes on redraw.".into());
            }
        }
        let Some(pane) = mux::all_panes().into_iter().find(|p| p.id == target.pane) else { return Ok(false) };
        if trust.is_some() {
            let Some(original) = &target.opened else { return Ok(false) };
            if !original.same_recipient(&pane) || !pane.managed || pane.agent != "claude"
                || !pane.machine.is_empty() || !pane.stream.is_empty() || pane.terminal.is_some()
                || pane.conversation() != target.address()
                // Before the first message, only the exact process and pane identify this startup question.
                || (target.address().is_empty() && !self.opened.as_ref().is_some_and(|o| o.opened_unnamed(&pane))) {
                return Ok(false);
            }
            tmux::check_unattached(&target.pane)?;
        }
        let asks = types::Asks { prompt: (!stream).then(|| request.to_owned()), ..a.clone() };
        let shown = sub::Question { asks, request: stream.then(|| request.to_owned()), custom: false };
        let choice = match &reply {
            asks::Reply::Choices(ns) if a.ticked.is_empty() => ns.first().copied(),
            _ => None,
        };
        let named = !stream && asks::named(&target.pane, self.runs(), a);
        // the transcript as it is by then, not as this thread last read it
        let read = || self.conv.as_ref().map(|c| readers::read_end(c, 256 * 1024)).unwrap_or_default();
        let command = card["command"].as_str().filter(|_| card["whole"] == true);
        let run = || {
            let turns = read();
            let now = |screen: &str| asks::leave::on_pane(&target.pane, &self.agent, screen, turns.iter()).filter(|r| r.whole);
            now(&settled(|| mux::capture(&target.pane), |screen| now(screen).is_some_and(|r| Some(r.command.as_str()) == command)))
        };
        let first = command.filter(|_| !stream).map(|_| run());
        if first.as_ref().is_some_and(|r| r.as_ref().map(|r| r.command.as_str()) != command) { return Ok(false); }
        // the only open edit that fits its box, by the transcripts as they are by then, and the one that was shown
        let edits = || asks::leave::change(&target.pane, a).is_some_and(|c| c["id"].as_str() == change);
        if change.is_some() && (stream || !edits()) { return Ok(false); }
        // a no to a command that could not be read whole stops nothing but that
        let file = !stream && !refuses && card["kind"] == "permission" && card["whole"] == true && command.is_none();
        let asked = (first.is_some() || change.is_some() || file || refuses && !stream).then_some(|| {
            if change.is_some() { return edits(); }
            if let Some(folder) = &trust {
                return mux::cwd(&target.pane) == *folder && card["cwd"] == crate::open::tilde(folder);
            }
            if file {
                return self.opened.as_ref().and_then(|o| asks::leave::file_question(&a.text, &o.works_in(), read().iter(), (self.agent == "claude").then_some(target.pane.as_str())))
                    .is_some_and(|text| card["text"] == text);
            }
            first.as_ref().is_none_or(|first| run() == *first)
        });
        let mine = || Some(mux::tagged(&target.pane, "acted")).filter(|m| m.split(' ').nth(1) == Some(std::process::id().to_string().as_str()));
        let was = mine();
        let said = sub::answer_for(&pane, &shown, a.ticked.clone(), reply, asked.as_ref().map(|f| f as &dyn Fn() -> bool));
        // every key of an answer comes after its mark, but for the Escape of a no, and that is the last thing that can find
        // another question. Where another was quicker the mark is not this one's
        let typed = mine().is_some_and(|m| was.as_ref() != Some(&m));
        let left = match said {
            Err(e) if unanswered(&e, typed) => return Ok(false),
            // it went: what is still to come is no doubt about it
            Err(e) if e.starts_with(sub::ANSWER_WENT) => e,
            said => { said?; String::new() }
        };
        self.answered = Some((types::Asks { prompt: Some(request.to_owned()), ..a.clone() }, named, Instant::now()));
        self.record_send("", choice, true);
        self.note = left;
        Ok(true)
    }

    /// An agent can draw on as it asks (opencode fades its tab bar), each time another request where nothing but the
    /// redraw counter names one: only one that stood still a while is told. None: not yet, looked at again at `rests`.
    pub(crate) fn rested(&self, request: Option<String>, a: &types::Asks) -> Option<String> {
        let was = self.resting.take();
        let request = request?;
        let since = match was {
            Some((id, since, _)) if id == request => since,
            _ if asks::named(&self.pane(), self.runs(), a) => return Some(request),
            _ => Instant::now(),
        };
        let still = since.elapsed() >= RESTS;
        *self.resting.borrow_mut() = Some((request.clone(), since, still));
        still.then_some(request)
    }

    /// When the request held back is to be looked at again.
    pub(crate) fn rests(&self) -> Option<Instant> {
        self.resting.borrow().as_ref().filter(|(_, _, told)| !told).map(|(_, since, _)| *since + RESTS)
    }

    /// Whether what is asked is what was just answered, drawn a moment longer: the same words with no `request`, with
    /// the one answered, or no longer named by its agent. Asked anew it has a request of its own. One that stays, its
    /// key lost, is told again after these seconds.
    pub(crate) fn answered_just_now(&self, request: &serde_json::Value) -> bool {
        let (Some((was, named, at)), Some(now)) = (&self.answered, &self.state.asks) else { return false };
        at.elapsed() < Duration::from_secs(3) && asks::same_content(was, now)
            && request.as_str().is_none_or(|r| was.prompt.as_deref() == Some(r) || (*named && !asks::named(&self.pane(), self.runs(), now)))
    }

    pub fn question_tab(&self, i: usize) -> Result<(), String> {
        let Some(a) = &self.state.asks else { return Ok(()) };
        if i > a.tabs.len() || i == a.tab { return Ok(()); }
        let t = self.target();
        // (whoever looks whether an answered one is gone has the lock for a moment)
        let mut input = mux::input_known(&t.pane);
        for _ in 0..4 {
            if input.is_ok() { break; }
            thread::sleep(Duration::from_millis(50));
            input = mux::input_known(&t.pane);
        }
        let _input = input?;
        t.check_input()?;
        asks::current(&t.pane, &t.agent, a)?;
        asks::leaves(&t.pane, &t.agent, a)?;
        mux::keys(&t.pane, &vec![if i < a.tab { "Left" } else { "Right" }; i.abs_diff(a.tab)])
    }

    /// The terminal stays responsive while the agent redraws between individual toggles.
    pub fn answer(&self, reply: asks::Reply, ticks: Option<Vec<bool>>) {
        let Some(mut expected) = self.state.asks.clone() else { return };
        if let Some(ticks) = ticks { expected.ticked = ticks; }
        let (tx, target) = (self.tx.clone(), self.target());
        thread::spawn(move || {
            let result = target.check_input()
                .and_then(|_| asks::reply(&target.pane, &target.agent, &expected, &reply))
                .map(|_| match reply {
                    asks::Reply::Choices(ns) if expected.ticked.is_empty() => ns.first().copied(),
                    _ => None,
                });
            let _ = tx.send(Msg::Answered(target.epoch, Box::new(expected), result));
        });
    }

    fn record_send(&mut self, text: &str, answer: Option<u64>, owned: bool) {
        self.sends += 1;
        self.steered = self.agent == "claude" && self.busy && answer.is_none() && !owned;
        self.stopping = None;
        self.stopped = None;
        self.old_banner = None;
        self.failed = None;
        self.worked = false;
        self.recap = None;
        self.awaiting = !text.starts_with('/');
        self.sent_after = self.live.keys().next_back().copied().unwrap_or(0);
        // answered: the question is gone until the agent's screen says it still asks, so a key after it
        // (enter, as after a number) is not taken for another answer
        if answer.is_some() || owned { self.state.asks = None; }
        if answer.is_some() && self.first.is_some() {
            self.first_after = Some(Instant::now() + Duration::from_secs(3));
        }
        if answer.is_none() && !owned && !text.starts_with('/') && text != self.handed {
            self.pending = Some(text.to_string());
        }
        self.sent = Some(Instant::now());
        self.sent_words = if answer.is_none() && !owned && !text.starts_with('/') { text.to_string() } else { String::new() };
        self.target.lock().unwrap().hurry = Some(Instant::now() + Duration::from_secs(5));
        crate::trace("sent");
        self.note.clear();
        self.dirty = true;
    }

    /// A session in `root` following `agent`, told by its background on `tx`, read from `rx`; working on
    /// what `target` says.
    pub fn new(root: PathBuf, agent: String, target: Arc<Mutex<Target>>, tx: Sender<Msg>, rx: Receiver<Msg>) -> Session {
        Session {
            root,
            koala_project: None,
            phone_lease: None,
            opened: None,
            koala_home: None,
            left: HashSet::new(),
            ended: None,
            final_screen: None,
            new_layout_web: false,
            sessions: false,
            preview: true,
            target,
            tx,
            rx,
            agent,
            common: PathBuf::new(),
            branch: String::new(),
            skills: Vec::new(),
            model: String::new(),
            effort: String::new(),
            state: WindowState::default(),
            dirty: false,
            note: String::new(),
            heads: Vec::new(),
            mode: String::new(),
            cleared_from: None,
            first: None,
            first_after: None,
            stopped: None,
            stopping: None,
            hook_read: false,
            refused: None,
            rest_unread: false,
            unseen_turn: false,
            old_banner: None,
            steered: false,
            done: None,
            model_chosen: 0,
            busy: false,
            awaiting: false,
            live_from: None,
            hook: String::new(),
            title: String::new(),
            full: None,
            worked: false,
            last_said: 0,
            sent_after: 0,
            changed: Instant::now(),
            follower: None,
            starting: None,
            warm: None,
            conv: None,
            named: String::new(),
            hand_next: None,
            first_said: String::new(),
            mode_next: String::new(),
            hand_was: None,
            hand_began: None,
            said_at: 0,
            pressed: None,
            made_for: String::new(),
            passing: false,
            wakes_on: None,
            woken: None,
            begins_on: None,
            ended_on: Default::default(),
            switch: None,
            switch_chosen: String::new(),
            switch_looked: None,
            cut: None,
            replaced: None,
            refused_limit: None,
            limit: None,
            model_next: None,
            hand_started: None,
            agents: Vec::new(),
            before: Vec::new(),
            before_revision: 0,
            live: BTreeMap::new(),
            plan_starting: None,
            start_held: None,
            answered: None,
            resting: Default::default(),
            plan_replies: 0,
            plan_next: false,
            plan_asked: false,
            plan_read: Default::default(),
            frozen: Vec::new(),
            unwritten: false,
            unread: None,
            reading_earlier: false,
            seek: None,
            handed: String::new(),
            withheld_context: None,
            pending: None,
            sent: None,
            sent_words: String::new(),
            queue: Vec::new(),
            rested: false,
            said_at_end: Vec::new(),
            resting_since: None,
            screen_moved: Instant::now(),
            failed: None,
            done_quiet: false,
            asked_at: None,
            sub_news: Vec::new(),
            retry: None,
            tabs: Vec::new(),
            sub_waits: HashMap::new(),
            board: Vec::new(),
            said_in: HashMap::new(),
            suggested: None,
            recapping: false,
            recap: None,
            recap_writing: false,
            recap_asked: 0,
            sends: 0,
            waits: Default::default(),
            recap_for: String::new(),
            platform: false,
            recent: Vec::new(),
            since: None,
        }
    }

    /// What the background tells, taken in: what is the session's (the conversation's turns, the
    /// agent's model, …) changes it and is done; the rest is given back, to show.
    pub fn take(&mut self, msg: Msg) -> Option<Msg> {
        self.take_with_changes(msg, |_, _| {})
    }

    // The JSON stream needs the turns changed in a batch, including edits to older tool calls.
    pub(crate) fn take_with_changes(&mut self, msg: Msg, mut changed: impl FnMut(u64, Option<Turn>)) -> Option<Msg> {
        if matches!(msg, Msg::PlanReplied) { self.plan_replies -= 1; return None; }
        let msg = match msg { Msg::Tabs(tabs, board) if tabs.is_empty() => Msg::Tabs(self.way_back(), board), msg => msg };
        self.plan_read.take();
        // from the agent as it was before a switch, too: Start can be pressed again
        if matches!(msg, Msg::SendFailed(..) | Msg::Answered(_, _, Err(_))) { self.plan_starting = None; }
        // (not at any message's result: one sent earlier can be heard while a Start is held, which then went unlooked at)
        if let Msg::StartSettled(key) = &msg { self.start_held.take_if(|p| p.key() == *key); return None; }
        let epoch = self.target().epoch;
        // a look at the agent's screen, its pane or its tabs that says what is known already lays nothing out
        // again: three times a second they laid a long thread out whole. (settle says when being at work changes.)
        // ponytail: the screen compared as its Debug text, Asks having no PartialEq
        let same = match &msg {
            // what a phone is told of a question is read off the screen as it is told, which may be half drawn:
            // read again each second while it asks
            Msg::State(e, s) => *e != epoch || (format!("{s:?}") == format!("{:?}", self.state) && !(self.opened.is_some() && s.asks.is_some())),
            Msg::Pane(e, hook, title) => *e != epoch || (*hook == self.hook && *title == self.title),
            Msg::Full(e, full) => *e != epoch || *full == self.full,
            Msg::Tabs(tabs, board) => *tabs == self.tabs && *board == self.board,
            _ => false,
        };
        if !same { self.dirty = true; }
        match msg {
            Msg::Unwritten(e, turns) if e == epoch && (self.unwritten || self.live.is_empty()) => {
                // each one said as changed: `mallee web` is told only what is
                let gone: Vec<u64> = self.live.keys().copied().filter(|n| !turns.iter().any(|t| t.n == *n)).collect();
                for n in gone { changed(n, self.live.remove(&n).map(|b| *b)); }
                // with no transcript, mallee's own record is what says that what was sent arrived
                if self.pending.as_deref().is_some_and(|words| turns.iter().any(|t| t.kind == "asked" && t.n > self.sent_after && t.text.trim().ends_with(words.trim()))) {
                    self.pending = None; // the echo confirms delivery, not the end of the turn
                }
                for t in turns { changed(t.n, self.live.insert(t.n, Box::new(t)).map(|b| *b)); }
                (self.unwritten, self.dirty) = (true, true);
            }
            Msg::Turns(e, turns) if e == epoch => {
                // the transcript is read: it alone says what was said
                if !turns.is_empty() && std::mem::take(&mut self.unwritten) {
                    for (n, t) in std::mem::take(&mut self.live) { changed(n, Some(*t)); }
                }
                if turns.iter().any(|t| t.kind == "asked") { self.plan_asked = false; }
                if self.frozen.last().is_some_and(|f| turns.iter().any(|t| t.n <= f.last)) {
                    self.thaw();
                }
                let last = self.live.keys().next_back().copied().unwrap_or(0);
                // a conversation mallee comes back to, of a few exchanges already: the mallee says where it stands
                let id = self.conv.as_ref().map(|c| c.id.clone()).unwrap_or_default();
                if !self.phone() && self.live.is_empty() && !id.is_empty() && id != self.recap_for && self.sends == 0 && self.pending.is_none() {
                    self.recap_for = id;
                    if turns.iter().filter(|t| t.kind == "asked").count() >= 2 {
                        self.ask_recap(recap::Kind::Back, &turns);
                    }
                }
                // Gone on from elsewhere since it was stopped: one said before that can be read late, whoever sent it.
                // (its time is in seconds: one of the Stop's own second is taken for one before)
                let stopped = self.stopped_at();
                let elsewhere = turns.iter().any(|t| t.n > last && t.kind == "asked"
                    && stopped.is_none_or(|stopped| types::seconds(&t.at).is_none_or(|at| at > stopped)));
                if !self.state.interrupted && elsewhere && self.stopped.is_some_and(|s| s.elapsed() > Duration::from_secs(2)) {
                    self.stopped = None; // it writes again
                    self.note.clear();
                }
                self.unseen_turn |= last > 0 && !self.busy && self.pending.is_none() && elsewhere
                    && self.stopped.is_none_or(|s| s.elapsed() > Duration::from_secs(2));
                // Just after a send only a reply to it ends it: one of the turn before can come late, and with the
                // hook's word of a very short turn missed, nobody would hear that it worked. (Its words at the end:
                // several messages can become one turn.) A wrong guess lasts as long as SENT_GRACE.
                let just_sent = !self.sent_words.is_empty() && self.sent.is_some_and(|at| at.elapsed() < SENT_GRACE);
                let (words, after) = (self.sent_words.trim().to_string(), self.sent_after);
                let to_it = |t: &Turn| t.n > after && t.text.trim().ends_with(&words);
                if let Some((stop, answered)) = &mut self.old_banner {
                    // (the same words said before that Stop can be read late, their reply with them)
                    let its = |t: &Turn| (to_it(t) && types::seconds(&t.at).is_some_and(|at| at > *stop)).then_some(t.n);
                    let mut asked = self.live.values().rev().find(|t| t.kind == "asked").and_then(|t| its(t));
                    for t in &turns {
                        if t.kind == "asked" { asked = its(t); }
                        *answered |= t.kind == "said" && asked.is_some_and(|n| t.n > n);
                    }
                }
                let mut replies = !just_sent || turns.first().and_then(|f| self.live.range(..f.n).rev().find(|(_, t)| t.kind == "asked")).is_some_and(|(_, t)| to_it(t));
                // a whole transcript come (to an empty thread, or over its end read first): its map built at once,
                // its nodes full. Put in one by one they were left half empty (11 MB of a long thread's)
                let mut whole: Option<(Vec<(u64, Box<Turn>)>, BTreeMap<u64, Box<Turn>>)> = (turns.len() >= 256 && turns.len() > self.live.len())
                    .then(|| (Vec::with_capacity(turns.len()), std::mem::take(&mut self.live)));
                for turn in turns {
                    // What was sent is in the transcript once a new turn of
                    // yours is: the agent may have dropped a character of it.
                    if turn.kind == "asked" && turn.n > last {
                        // the task that was still to come is there
                        if self.note.starts_with(sub::ANSWER_WENT) { self.note.clear(); }
                        // seen before the screen said it was stopped
                        if self.stopping.is_some() && self.steered && self.pending.is_some() { self.goes_on(); }
                        self.pending = None;
                    }
                    if turn.kind == "asked" {
                        replies = !just_sent || to_it(&turn);
                    } else if replies {
                        self.sent = None; // it answered: the pane says the rest
                    }
                    // the model it ran on, as its reply says (an agent started on its own default names none);
                    // only a reply since the model was last chosen: older ones say the one before
                    let since_chosen = types::seconds(&turn.at).is_none_or(|at| at >= self.model_chosen);
                    if let Some(m) = turn.usage.as_ref().map(|u| u.model.clone()).filter(|m| since_chosen && !m.is_empty() && !m.starts_with('<') && model_name(m) != model_name(self.runs_on().0)) {
                        *self.runs_on().0 = m;
                    }
                    if turn.kind == "said" {
                        crate::trace("reply read");
                        self.hand_started = None; // it answered: the baton has come
                        self.last_said = self.last_said.max(turn.n);
                        self.awaiting = false;
                        self.done_quiet = false;
                    }
                    if let Some((whole, old)) = whole.as_mut() {
                        let again = whole.last().is_some_and(|(n, _)| *n == turn.n);
                        let was = if again { whole.pop().map(|(_, b)| *b) } else { old.remove(&turn.n).map(|b| *b) };
                        if was.as_ref() != Some(&turn) {
                            self.changed = Instant::now();
                            changed(turn.n, was);
                        }
                        whole.push((turn.n, Box::new(turn)));
                    } else if self.live.get(&turn.n).map(|t| &**t) != Some(&turn) {
                        self.changed = Instant::now();
                        changed(turn.n, self.live.insert(turn.n, Box::new(turn)).map(|b| *b));
                    }
                }
                if let Some((whole, old)) = whole {
                    self.live = old.into_iter().chain(whole).collect();
                }
            }
            Msg::Named(e, name) if e == epoch => self.named = name,
            Msg::Refused(e, at) if e == epoch => (self.refused_limit, self.limit) = at.map(|(at, until)| ((at, false), until)).unzip(),
            Msg::Earlier(e, turns, from) if e == epoch => {
                trace(&format!("read {} turns before, more: {}", turns.len(), from.is_some()));
                let below = turns.first().map(|t| t.n).or(self.unread.map(|u| u.1)).unwrap_or(readers::FROM_END + 1);
                self.unread = from.map(|f| (f, below));
                self.reading_earlier = false;
                self.live.extend(turns.into_iter().map(|t| (t.n, Box::new(t))));
                self.dirty = true;
                if let Some(words) = self.seek.take() && !self.search_earlier(&words) {
                    self.note = format!("{words} is not in the thread");
                }
            }
            Msg::Identified(e, id) => {
                let mut t = self.target.lock().unwrap();
                if e == epoch && t.address().is_empty() && let Some((_, pin)) = &mut t.observing { *pin = id; }
            }
            Msg::Found(e, head) if e == epoch => self.found(head),
            Msg::Before(e, before) if e == epoch && self.before.is_empty() && !before.is_empty() => {
                *self.edit_before() = before;
                self.dirty = true;
            }
            Msg::Model(e, model, at) if e == epoch && self.replied_since(at) && model != *self.runs_on().0 => {
                self.runs_on().0.clone_from(&model);
                let agent = self.runs().to_string();
                self.used(&agent, &model);
            }
            Msg::Switch(e, switch, cut) if e == epoch => {
                if self.switch_looked.replace(e) != Some(e) && let Some(s) = switch.as_ref().filter(|s| !s.browser) { self.switch_chosen.clone_from(&s.id); }
                if let Some(s) = switch.as_ref().filter(|s| s.agent.is_empty() && s.at == crate::switching::At::Waits && s.why.is_none() && self.switch.as_ref().is_none_or(|was| was.id != s.id)) {
                    self.note = format!("{} switches to {} when it is done", self.runs(), model_name(&s.model));
                }
                (self.switch, self.cut) = (switch, cut);
                self.dirty = true;
            }
            // (words on their way to the one before come back first: told again in a second)
            // (the old one goes as its place is taken, and its end is no news: `HandedOn` tells what came of it)
            Msg::Replaced(e, _) | Msg::Ended(e, ..) if e == epoch && self.starting.as_ref().is_some_and(|s| s.replaces.is_some()) => {}
            Msg::Replaced(e, new) if e == epoch && self.plan_replies == 0 => self.goes_on_in(new),
            Msg::Switched(e, model, effort) if e == epoch => {
                self.model_next.take_if(|(_, next)| *next == model);
                self.is_on(model, effort);
            }
            Msg::SwitchedBy(e, s) if e == epoch => {
                self.model_next.take_if(|(_, next)| *next == s.model);
                self.is_on(s.model.clone(), Some(s.effort.clone()).filter(|e| !e.is_empty()));
                self.switched_elsewhere(&s);
            }
            Msg::Agents(agents) => self.agents = agents,
            Msg::Suggested(from, facts) => self.suggested = Some((from, Some(facts))),
            Msg::NotSwitched(e, _, model, why) if e == epoch => {
                self.model_next.take_if(|(_, next)| *next == model);
                self.refuse(why.to_string());
            }
            // (another thread was opened meanwhile: said here, or nobody hears it)
            Msg::NotSwitched(_, agent, model, why) => self.refuse(format!("{agent} to {model}, in another thread: {why}")),
            Msg::Failed(e) => self.refuse(e),
            Msg::InterruptFailed(at, sent, why) => {
                if at == epoch && self.stopping == Some(sent) {
                    self.stopping = None;
                    // no reason given: it was a menu, and it is closed
                    if !why.is_empty() { self.note = self.not_stopped(&why); }
                }
            }
            Msg::SendFailed(at, e) if at == epoch => {
                self.plan_not_sent();
                self.pending = None;
                self.sent = None;
                self.awaiting = false;
                self.hand_started = None;
                // (what came before goes with the message once it is sent again)
                if e == crate::acts::STOPPED_FIRST { self.withhold_context(); }
                self.refuse(e);
            }
            // (its pane may have ended or been opened again meanwhile: still this thread's, for none is left with
            // words on their way but by a phone. First words were only for that pane: its end gave them back.)
            Msg::Unsent(at, nth, held, why) if at == epoch || !(self.phone() || matches!(held, Held::First(_))) => {
                // (you may have sent something since: that is still on its way)
                if nth == self.sends {
                    self.sent = None;
                    self.awaiting = false;
                    self.hand_started = None;
                }
                // (first words stay shown as on their way, and can be taken back)
                if !matches!(held, Held::First(_)) { self.pending.take_if(|p| *p == held.words()); }
                self.retry = Some(Instant::now() + if crate::acts::passes(&why) { SOON } else { AGAIN });
                self.refuse(format!("{why} Kept, to send later."));
                self.dirty = true;
                match held {
                    Held::First(words) => (self.first, self.first_after) = (Some(words), self.retry),
                    Held::Queued(next, _, plan) => {
                        // it is to ask for a plan still, whatever you sent since
                        self.plan_next |= plan;
                        self.queue.insert(0, next);
                        // tried again once `retry` is over, or as the turn of what you sent since ends
                        self.rested |= nth == self.sends && !self.busy;
                    }
                    Held::News(news) => drop(self.sub_news.splice(0..0, news)),
                }
            }
            Msg::NoReply(at, send, e) => {
                if at == epoch && send == self.sends && self.last_said <= self.sent_after
                    && !self.busy && self.stopped.is_none() && self.state.asks.is_none()
                {
                    self.note = e;
                    self.failed = Some(Instant::now());
                }
            }
            Msg::Recapped => {
                self.recapping = false;
                self.dirty = true;
            }
            Msg::Ended(e, last, screen) if e == epoch => {
                self.final_screen = screen.filter(|_| self.busy && self.stopping.is_none() && self.stopped.is_none()
                    && !self.state.interrupted && self.switch.is_none() && self.at_limit().is_none());
                // (whatever is said below: one that stood at `Going` would refuse every message here from now on)
                let switch = self.switch.take();
                self.plan_not_sent();
                if self.sessions { self.phone_lease = None; }
                {
                    self.unfollow();
                    let mut t = self.target.lock().unwrap();
                    t.epoch += 1;
                    self.ended = Some(std::mem::take(&mut t.pane)).filter(|p| !p.is_empty());
                    self.ended_on = (self.model.clone(), self.effort.clone());
                    self.state = WindowState::default();
                }
                // (one of two that has ended leaves nothing to choose)
                self.cut = None;
                // it is not at work: it is gone; what it last said is why
                if last == ELSEWHERE { self.note = last; } else if self.stopped.is_none() || self.busy {
                    let not = if switch.is_some_and(|s| s.at == crate::switching::At::Waits) { "Not switched: " } else { "" };
                    self.note = format!("{not}{} ended · your next message goes on", self.agent);
                    if !last.is_empty() { self.note += &format!(" · {last}"); }
                }
                self.replaced = None;
                // A prompt waiting for trust or sign-in belonged only to the old pane.
                self.first = None;
                self.first_after = None;
                self.sent = None;
                self.busy = false;
                self.since = None;
                self.pending = None;
                self.hook.clear();
                self.title.clear();
                self.stopping = None;
                self.stopped = Some(Instant::now());
                self.old_banner = None;
                self.dirty = true;
            }
            Msg::Tabs(tabs, board) => {
                if !same {
                    self.sub_waits = tabs.iter().filter_map(|t| {
                        let q = t.question.as_ref()?;
                        let before = self.tabs.iter().find(|old| old.pane == t.pane && old.pid == t.pid)
                            .and_then(|old| old.question.as_ref());
                        let since = before.filter(|old| old.request == q.request && asks::same(&old.asks, &q.asks))
                            .and_then(|_| self.sub_waits.get(&t.pane)).copied().unwrap_or_else(Instant::now);
                        Some((t.pane.clone(), since))
                    }).collect();
                }
                (self.tabs, self.board) = (tabs, board);
            }
            Msg::Sub(pane, key, words) => {
                self.sub_news.retain(|n| n.0 != pane);
                self.sub_news.push((pane, key, words));
            }
            Msg::Turns(..) | Msg::Unwritten(..) | Msg::Earlier(..) | Msg::Found(..) | Msg::Before(..) | Msg::Model(..) | Msg::Switched(..) | Msg::SwitchedBy(..) | Msg::Switch(..) | Msg::Replaced(..) | Msg::Ended(..) => {}
            Msg::State(e, state) if e == epoch => self.see(state),
            // said even when the question has gone since: nothing else tells that a plan's Start did not go
            Msg::Answered(e, _, Err(why)) if e == epoch => self.note = why,
            Msg::Answered(e, expected, Ok(choice)) if e == epoch && self.state.asks.as_ref().is_some_and(|q| asks::same(q, &expected)) => self.record_send("", choice, true),
            Msg::Pane(e, state, title) if e == epoch => {
                if self.stopped.is_some() && !self.state.interrupted && state == "busy" && self.hook != "busy" {
                    self.stopped = None;
                    self.note.clear();
                }
                self.hook = state;
                self.title = title;
                self.hook_read = true;
                self.refused_yet();
                self.settle();
                if std::mem::take(&mut self.rest_unread) && !self.busy { self.rested = true; }
            }
            Msg::Started(result) => self.started(result),
            Msg::HandedOn(e, result) => self.handed_on(e == epoch, result),
            Msg::Warmed(result) => self.warmed(result),
            Msg::Full(e, full) if e == epoch => self.full = full,
            Msg::State(..) | Msg::Pane(..) | Msg::Full(..) => {}
            // the recap kept (or why there is none); shown as the screen will
            Msg::Recap(kind, text) => {
                self.recap_writing = false;
                let stale = kind != recap::Kind::Whole && self.sends != self.recap_asked;
                match &text {
                    // of a turn no longer the last: said to no one
                    Some(_) if stale => return None,
                    Some(t) => self.recap = Some((kind, t.clone())),
                    None if kind == recap::Kind::Whole => self.note = "no recap: claude did not write one".into(),
                    None => {}
                }
                return Some(Msg::Recap(kind, text));
            }
            other => return Some(other),
        }
        None
    }

    /// What the agent's screen says now, taken in.
    pub fn see(&mut self, mut state: WindowState) {
        // a transcript that keeps no results (grok) can't say it: the stream did
        if state.cut && !state.working && let Some(mut last) = self.live.last_entry()
            && last.get().kind == "tool" && last.get().status.is_empty() {
            last.get_mut().stopped();
            self.dirty = true;
        }
        // (one look that couldn't tell its conversation doesn't make it anybody's)
        if let (Some(was), Some(now)) = (&self.state.asks, &mut state.asks) && now.conv.is_empty() && asks::same(was, now) { now.conv = was.conv.clone(); }
        self.resting_since = if state.working || state.draws_work { None } else { self.resting_since.or(Some(Instant::now())) };
        if state.live != self.state.live {
            self.screen_moved = Instant::now();
        }
        let asks = state.asks.as_ref().is_some_and(|a| !a.options.is_empty());
        if asks != self.asked_at.is_some() { self.dirty = true; }
        self.asked_at = if asks { self.asked_at.or(Some(Instant::now())) } else { None };
        if !state.closed.is_empty() && state.closed != self.state.closed {
            self.note = state.closed.clone();
            self.dirty = true;
        } else if state.closed.is_empty() && !self.state.closed.is_empty() && self.note == self.state.closed {
            self.note.clear();
            self.dirty = true;
        }
        // A protocol's display id must not change the permissions inherited by the next agent.
        if !state.mode.is_empty() && state.mode != self.mode && !crate::wired::is(&self.pane()) {
            self.mode = state.mode.clone();
            self.dirty = true;
        }
        // its screen asks for a sign-in: it is not at work, and only you can do that, on its own screen
        let sign_in = format!("{} needs you to sign in: ⌃\\ shows its own screen, and ⌃\\ again comes back", self.agent);
        if state.sign_in {
            self.sent = None;
            self.awaiting = false;
            self.hand_started = None;
            self.note = sign_in;
            self.dirty = true;
        } else if self.note == sign_in {
            self.note.clear();
            self.dirty = true;
        }
        self.state = state;
        // Answered before this look, it was taken for stopped again by the banner of the Stop before it: as just sent, so that
        // it is told at work, however short its turn was. Without a reply that Stop may be a new one, and stays.
        if !self.state.interrupted && self.old_banner.take().is_some_and(|(_, answered)| answered) && self.stopped.take().is_some() {
            self.note.clear();
            self.goes_on();
        }
        // stopped, and gone on from elsewhere: what waits may go. (At work after all, it is refused as it is to be typed)
        if self.unseen_turn && self.hook_read && !self.state.interrupted && self.state.asks.is_none() {
            self.unseen_turn = false;
            if !self.busy {
                if self.stopped.take().is_some() { self.note.clear(); }
                self.rested = !self.phone();
            }
        }
        self.settle();
        if !self.phone() { self.tell_subs(); }
        // The first words, held while it asked, go once that is answered.
        if self.phone_lease.is_none() && self.state.asks.is_none()
            && !self.state.sign_in
            && !self.recapping
            && self.first_after.is_some_and(|t| Instant::now() >= t)
            && let Some(text) = self.first.take()
        {
            self.first_after = None;
            // (a phone is told they did not go, and keeps them itself)
            self.send_held(&text, (!self.phone()).then(|| Held::First(text.clone())));
        }
    }
    /// What the background works on now.
    pub fn target(&self) -> Target {
        self.target.lock().unwrap().clone()
    }
    /// What the agent is started on where no model is named: "" leaves it to the agent. Refused: a "never" could be meant.
    pub fn unnamed(&self, agent: &str) -> Result<String, String> {
        let last = self.last_model_for(agent);
        crate::models::may_start_session(&self.agents, agent, "", "", None, last.as_deref()).map(|s| s.model).map_err(|e| e.to_string())
    }
    fn last_model_for(&self, agent: &str) -> Option<String> {
        self.recent
            .iter()
            .rev()
            .find(|(a, m)| a == agent && !m.is_empty())
            .map(|(_, m)| m.clone())
            .or_else(|| last_chosen().filter(|(a, m)| a == agent && !m.is_empty()).map(|(_, m)| m))
    }

    /// A replacement helper starts in the old helper's checkout, even from koala's tab.
    fn launch_next(&mut self, start: Starting, argv: Vec<String>, turn: Option<std::fs::File>) {
        let sub = start.replaces.as_ref().filter(|(p, _)| !mux::tagged(p, "parent").is_empty());
        let cwd = sub.map(|(p, _)| mux::cwd(p)).filter(|cwd| !cwd.is_empty()).unwrap_or_else(|| self.root.to_string_lossy().into_owned());
        let replaces = start.replaces.as_ref().map(|_| (self.target().agent, sub.is_some()));
        // (two panes that say one conversation are nobody's to open: the one it replaces says it till it is closed)
        let conv = start.conv.as_ref().filter(|_| start.replaces.is_none()).map_or(String::new(), |c| c.id.clone());
        let protocol = self.codex_launch(&cwd, &start.agent, &start.model, &start.effort, &self.mode_next, start.conv.as_ref().map(|c| c.id.clone()));
        self.starting = Some(start);
        self.hand_started = Some(Instant::now());
        launch_pane(cwd, self.agent.clone(), self.in_project(argv), self.tx.clone(), Msg::Started, replaces, turn.map(|turn| (turn, conv)), false, self.made_for.clone(), protocol);
    }

    /// The agent started again on its conversation with argv, in place of its pane.
    /// `alone`: nobody chose the model, only the effort.
    fn again(&mut self, argv: Vec<String>, model: &str, effort: &str, alone: bool, conv: Conversation, turn: std::fs::File) {
        // (ended: what was chosen for it is kept as it comes up, as with one taken up)
        if self.home() { self.woken = Some((String::new(), Ok((model.into(), effort.into())), alone)); }
        self.launch_next(Starting {
            agent: self.agent.clone(),
            model: model.into(),
            effort: effort.into(),
            words: None,
            replaces: (!self.home()).then(|| (self.pane(), String::new())),
            conv: Some(conv),
        }, argv, Some(turn));
    }

    /// A recap written off the screen's thread, said by the mallee when it comes.
    pub fn ask_recap(&mut self, kind: recap::Kind, turns: impl AsRef<[Turn]>) {
        self.recap_text(kind, recap::transcript(&self.agent, turns.as_ref()));
    }

    pub(crate) fn recap_text(&mut self, kind: recap::Kind, text: String) {
        let tx = self.tx.clone();
        self.recap_writing = kind == recap::Kind::Whole;
        self.recap_asked = self.sends;
        let root = self.root.to_string_lossy().into_owned();
        thread::spawn(move || {
            // (all agents are stopped: no claude is run for one either)
            let may = crate::halt::over(&root).is_none();
            let _ = tx.send(Msg::Recap(kind, may.then(|| recap::write_text(kind, text)).flatten()));
        });
    }

    // The stream can detect changes to carried history without keeping a second transcript.
    pub(crate) fn edit_before(&mut self) -> &mut Vec<Turn> {
        self.before_revision += 1;
        &mut self.before
    }

    pub fn band(&mut self, from: String, note: &str) {
        self.thaw();
        let live = std::mem::take(&mut self.live);
        let to = self.agent.clone();
        let before = self.edit_before();
        before.extend(live.into_values().map(|b| *b));
        before.push(Turn { kind: "switch".into(), from, to, note: note.into(), ..Default::default() });
    }

    /// The agent that runs in this thread's pane. One picked to take over is `agent` from then on, but until it has started
    /// the one before works, asks and is answered.
    pub fn runs(&self) -> &str {
        match (&self.hand_next, &self.hand_was) {
            (Some(h), _) => &h.from,
            (None, Some(was)) if self.starting.is_some() => &was.0,
            _ => &self.agent,
        }
    }

    /// The model and effort of the agent that `runs`: news of it says nothing of the one picked to take over.
    fn runs_on(&mut self) -> (&mut String, &mut String) {
        match (&mut self.hand_next, &mut self.hand_was) {
            (Some(h), _) => (&mut h.was.1, &mut h.was.2),
            (None, Some(was)) if self.starting.is_some() => (&mut was.1, &mut was.2),
            _ => (&mut self.model, &mut self.effort),
        }
    }

    /// Another agent takes over with the next message, and the one that runs only asks what to do about its limit: that
    /// question doesn't stand in the way of the message, for nothing is typed there.
    pub fn leaves_limit(&self) -> bool {
        self.hand_next.is_some() && self.asks_of_limit()
    }

    /// Why something you wanted isn't done, said also over what the agent does or asks (`refusal`).
    pub fn refuse(&mut self, why: String) {
        self.refused = Some((why.clone(), Instant::now()));
        self.note = why;
    }

    /// Whether pi can be picked now without being told first that it never asks (`said_first`).
    pub fn was_said_first(&self, agent: &str) -> bool { self.first_said == agent }

    /// claude asks what to do about its limit, no other question.
    pub fn asks_of_limit(&self) -> bool { self.state.asks.as_ref().is_some_and(|a| sub::asks_of_limit(self.runs(), a)) }

    /// A refusal said a moment ago, while it is still the note: for what else stands in the note's place.
    pub fn refusal(&self) -> Option<&str> {
        self.refused.as_ref().filter(|(why, at)| !why.is_empty() && *why == self.note && at.elapsed() < Duration::from_secs(20)).map(|(why, _)| why.as_str())
    }

    /// The note refuses something only because the agent works: said while it does, and not after.
    pub fn refused_at_work(&self) -> bool { self.note.contains(" is at work: Esc stops it") }

    /// A new agent with this conversation, started with what is said next; the one
    /// it comes from is left running in its window. The same agent when none is named.
    /// `keep`: only the first so many turns carried (a fork from a point in it, design 75), else all.
    pub fn fork(&mut self, agent: Option<&str>, model: Option<&str>, effort: Option<&str>, keep: Option<usize>) {
        self.thaw();
        if self.working() {
            return self.note = format!("{} is at work: Esc stops it, then fork", self.agent);
        }
        // (a second start would leave the first with nobody)
        if let Some(s) = &self.starting { return self.note = format!("{} is starting: fork once it runs", s.agent); }
        let (was_agent, was_model, was_effort) = match &self.hand_next {
            Some(h) => h.was.clone(),
            None => (self.agent.clone(), self.model.clone(), self.effort.clone()),
        };
        let to = agent.unwrap_or(&was_agent).to_string();
        let from = self.hand_next.as_ref().map_or(self.agent.clone(), |h| h.from.clone());
        if self.said_first(&from, &to) { return; }
        // the same agent keeps its model and effort unless others are named
        let same = to == was_agent;
        let model_named = model.is_some();
        let model = model.map(String::from).unwrap_or_else(|| if same { was_model.clone() } else { String::new() });
        let effort = match effort {
            Some(e) => e.to_string(),
            None if to == "agy" && model_named => agents::split_agy_effort(&model).map(|(_, e)| e.to_string()).unwrap_or_default(),
            None if same => was_effort.clone(),
            None => String::new(),
        };
        let last = self.last_model_for(&to);
        let current = same.then_some(was_model.as_str());
        let model = match crate::models::may_start_session(&self.agents, &to, &model, &effort, current, last.as_deref()) {
            Ok(started) => started.model,
            Err(e) => return self.note = e.to_string(),
        };
        let h = match self.hand_next.take() {
            Some(mut h) => {
                if self.before.last().is_some_and(|t| t.kind == "switch") {
                    self.edit_before().pop();
                }
                h.fork = true;
                h
            }
            None => Hand {
                from: self.agent.clone(),
                id: self.target().conversation,
                turns: self.before.iter().chain(self.live.values().map(|t| &**t)).take(keep.unwrap_or(usize::MAX)).cloned().collect(),
                was: (was_agent, was_model, was_effort),
                fork: true,
            },
        };
        let mut h = h;
        if let Some(n) = keep {
            h.turns.truncate(n);
        }
        self.pass_to(h, &to, &model, &effort);
    }

    /// ⌃F: the main agent's thread forked to a sub of it, in the same agent, which
    /// carries it on; the thread stays as it was. As `mallee thread fork`, from the main agent's pane.
    pub fn fork_thread(&mut self) {
        if self.home() {
            return self.note = "no thread here to fork yet".into();
        }
        let main = self.tabs.first().map_or(self.pane(), |t| t.pane.clone());
        let session = mux::tagged(&main, "session");
        if session.is_empty() {
            return self.note = "its thread is not known yet: say something to it first".into();
        }
        let short: String = session.trim_start_matches("ses_").chars().take(8).collect();
        self.note = format!("forking thread {short} to a sub…");
        let tx = self.tx.clone();
        let agent = mux::tagged(&main, "agent");
        let shown = live::mode(&agent, &mux::capture(&main)).unwrap_or_default();
        let mode = agents::helper_mode(&agent, agents::may(&agent, &shown, &mux::tagged(&main, "mode")));
        thread::spawn(move || {
            let out = crate::executable().and_then(|me| Command::new(me)
                .args(["thread", "fork", &session]).args(if mode.is_empty() { vec![] } else { vec!["--mode", mode] }).env("TMUX_PANE", &main).output());
            let said = match out {
                Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).lines().last().unwrap_or("").to_string(),
                Ok(o) => String::from_utf8_lossy(&o.stderr).trim().to_string(),
                Err(e) => e.to_string(),
            };
            let _ = tx.send(Msg::Failed(said));
        });
    }

    /// The conversation the pane has open was found: followed from now.
    pub fn found(&mut self, head: ConversationHead) {
        // after /clear, the conversation it left is still open a moment
        if self.cleared_from.as_deref() == Some(head.id.as_str()) {
            return;
        }
        let had = !self.target().conversation.is_empty() && self.cleared_from.is_none();
        self.cleared_from = None;
        if !head.model.is_empty() && (self.replied_since(head.conv.model_at) || self.runs_on().0.is_empty()) {
            // (agy's name says its effort as well)
            let runs = self.runs().to_string();
            let (model, effort) = self.runs_on();
            model.clone_from(&head.model);
            *effort = switch_effort_now(&runs, model, None, effort);
        }
        let (agent, model) = (self.runs().to_string(), self.runs_on().0.clone());
        self.used(&agent, &model);
        if had {
            self.band(self.agent.clone(), "a new thread");
        }
        log(format!("found {} {} in {}", self.agent, head.id, self.pane()));
        self.unfollow();
        let epoch = {
            let mut t = self.target.lock().unwrap();
            t.conversation = head.id.clone();
            t.epoch
        };
        // (its pane is labelled with it already, by poll that found it)
        // taken up afresh (mallee started again, or joined it): what came before a handoff it began with is
        // read back by the follower, after its own turns, each agent's with the band it changed hands on
        let earlier_of = self.before.is_empty().then(|| (self.runs().to_string(), self.root.to_string_lossy().into_owned()));
        self.named.clear();
        self.follower = Some(follow(epoch, head.conv.clone(), earlier_of, self.tx.clone(), self.preview));
        self.conv = Some(head.conv);
    }

    /// Switches the conversation to another agent: nothing starts yet. The
    /// band says it goes over with what is said next; switching back before
    /// that undoes it.
    pub fn hand(&mut self, agent: &str, model: Option<&str>, effort: Option<&str>) {
        self.thaw();
        if let Some(h) = self.hand_next.take_if(|h| h.from == agent) {
            if self.before.last().is_some_and(|t| t.kind == "switch") {
                self.edit_before().pop();
            }
            (self.agent, self.model, self.effort) = h.was;
            self.skills = slash::skills(&self.agent, &self.root);
            self.dirty = true;
            return self.note = format!("back with {agent}");
        }
        if agent == self.agent {
            return self.refuse(format!("already with {agent}: /model switches its model"));
        }
        // A harness switch starts a local agent and passes it a local handoff file.
        if !self.home() && !mux::tagged(&self.pane(), "machine").is_empty() {
            return self.refuse("Use mallee sub pass to hand work from a remote agent to another sub".into());
        }
        // (as in `switch_model`; a fork leaves it as it is)
        if self.own_shell() && !self.home() { return self.refuse(format!("{} was started in your own terminal, which would close with it: /fork leaves it open", self.agent)); }
        if self.working() {
            return self.refuse(format!("{} is at work: Esc stops it, then switch", self.agent));
        }
        if let Some(s) = &self.starting { return self.refuse(format!("{} is starting: switch once it runs", s.agent)); }
        let last = self.last_model_for(agent);
        let model = match crate::models::may_start_session(&self.agents, agent, model.unwrap_or(""), effort.unwrap_or(""), None, last.as_deref()) {
            Ok(started) => (!started.model.is_empty()).then_some(started.model),
            Err(e) => return self.refuse(e.to_string()),
        };
        let from = self.hand_next.as_ref().map_or(self.agent.clone(), |h| h.from.clone());
        // (on the home with nothing said, it takes nobody's place)
        if !(self.home() && self.before.is_empty() && self.live.is_empty()) && self.said_first(&from, agent) { return; }
        let h = match self.hand_next.take() {
            // switched again before saying anything: the same conversation, another agent
            Some(mut h) => {
                if self.before.last().is_some_and(|t| t.kind == "switch") {
                    self.edit_before().pop();
                }
                h.fork = false;
                h
            }
            None => Hand {
                from: self.agent.clone(),
                id: self.target().conversation,
                turns: self.before.iter().chain(self.live.values().map(|t| &**t)).cloned().collect(),
                was: (self.agent.clone(), self.model.clone(), self.effort.clone()),
                fork: false,
            },
        };
        self.pass_to(h, agent, model.as_deref().unwrap_or(""), effort.unwrap_or(""));
    }

    /// No agent is started yet: mallee is on its home.
    pub fn home(&self) -> bool {
        self.target().pane.is_empty()
    }

    /// Only the screen captured at exit. A pane id may now belong to someone else.
    pub fn ended_early(&self) -> Option<(&str, &str)> {
        let screen = self.final_screen.as_deref()?;
        (self.ended.is_some() && self.stopped.is_some() && !self.busy && self.starting.is_none())
            .then(|| (mux::last_line(screen), screen.trim()))
    }

    pub fn disconnected(&self) -> bool {
        self.stopped.is_some() && self.home() && (self.conv.is_some() || self.target().terminal.is_some()
            // (one driven over its protocol says in its own stream which conversation it was)
            || self.ended.as_deref().is_some_and(crate::wired::is))
    }

    /// Another thread comes next: asking for a plan was this one's.
    pub fn plan_left(&mut self) {
        (self.plan_next, self.plan_asked) = (false, false);
    }

    /// What was on its way did not arrive: a Start can be pressed again, and a message that was to ask for a plan still is.
    fn plan_not_sent(&mut self) {
        self.plan_starting = None;
        self.plan_next |= std::mem::take(&mut self.plan_asked);
    }

    /// Words wait for an agent that isn't up yet, and nothing of them was typed: Esc takes them back (`withdraw_prompt`),
    /// for there is no turn to stop. Not while it asks something: Esc is that question's then.
    pub fn holds_words(&self) -> bool {
        !self.passing && self.state.asks.is_none() && !self.state.sign_in && (self.first.is_some() || self.starting.as_ref().is_some_and(|st| st.words.is_some()))
    }

    fn withhold_context(&mut self) {
        self.withheld_context = self.handed.split_once(handoff::SAID).map(|(context, _)| context.to_string());
        self.handed.clear();
    }

    /// During startup no terminal key can retract the words held for first delivery.
    pub fn withdraw_prompt(&mut self) -> bool {
        if self.passing { return false; }
        let Some(words) = self.starting.as_mut().and_then(|st| st.words.take()).or_else(|| self.first.take()) else { return false; };
        self.plan_not_sent();
        if !self.handed.is_empty() && words.starts_with(&self.handed) { self.withhold_context(); }
        self.first_after = None;
        self.pending = None;
        self.hand_started = None;
        self.note = "Cancelled before sending".into();
        self.dirty = true;
        true
    }

    /// Busy by its pane, refused at its limit by its file: said on the pane, as claude's hook does, for codex's says nothing
    /// and its screen can be in other words. Only where it is read so twice and nothing was sent since: a turn just begun is
    /// busy a moment before its file has it.
    // ponytail: a refusal within the second it was sent in counts; one quicker than mallee's mark after its Enter, over the turn
    // of a second, doesn't, and is left to the screen
    fn refused_yet(&mut self) {
        let Some((at, twice)) = self.refused_limit else { return };
        if self.hook == "busy" && twice && (self.home() || crate::acts::last_at(&self.pane()).is_none_or(|sent| at >= sent)) {
            if !self.home() { mux::tag(&self.pane(), "state", "failed"); }
            self.hook = "failed".into();
        }
        self.refused_limit = Some((at, self.hook == "busy"));
    }

    /// That it is at its limit and until when, or that this is over, in words, while its last turn has ended so.
    pub fn at_limit(&self) -> Option<&str> { self.limit.as_deref().or(self.state.limit.as_deref()).filter(|_| self.hook != "busy") }

    /// A stop it has not followed for a while, so that it is said and can be tried again.
    pub fn stop_failed(&mut self) -> bool {
        if self.stopping.is_none_or(|when| when.elapsed() < STOP_TIMEOUT) { return false; }
        self.stopping = None;
        self.note = "Stop not confirmed · check the agent's screen or try again".into();
        self.dirty = true;
        true
    }

    pub fn interrupt(&mut self) {
        if self.stopping.is_some() || self.stopped.is_some() { return; }
        // over a protocol no key is pressed: the turn is stopped there, and what it asks is cancelled with it
        let pane = self.pane();
        if crate::wired::is(&pane) && !self.phone() {
            if !matches!(mux::tagged(&pane, "state").as_str(), "busy" | "asks") { return self.note = "No turn to stop".into(); }
            crate::acts::hold(&pane);
            // off the screen's thread: an agent may take long to say its turn is stopped
            let (tx, stream) = (self.tx.clone(), crate::wired::dir(&pane).to_string_lossy().into_owned());
            thread::spawn(move || drop(tx.send(Msg::Failed(sub::wire_stop(&stream,&pane).map_or_else(|e| e, |()| "Stopped".into())))));
            self.note = "Stopping…".into();
            return;
        }
        if self.state.asks.is_some() || self.state.sign_in {
            self.note = format!("{} is waiting for you", self.agent);
            return;
        }
        if !self.home() { crate::acts::hold(&self.pane()); }
        // (the mark holds the new one too. Nothing here knows yet whether the words went)
        if self.passing { return self.note = "Stop asked. Your message comes back if it hasn't gone.".into(); }
        // an agent that starts has no turn of yours yet, and a key could stop its start
        let busy = self.busy;
        if self.call_off() {
            if !busy || mux::starting(&self.pane()) { return; }
            (self.stopped, self.busy) = (None, true);
        }
        if self.home() || self.starting.is_some() || self.hand_next.is_some() || !self.busy {
            self.note = "No turn to stop".into();
            return;
        }
        let t = self.target();
        let (tx, sent) = (self.tx.clone(), Instant::now());
        let phone = self.phone();
        let (epoch, delivered) = (t.epoch, t.recipient.is_some());
        let stop = move || {
            // after a message still being typed in; a phone is told at once, and can try again
            let _input = if phone { mux::input(&t.pane)? } else { mux::queued_input(&t.pane)? };
            t.check_stop()?;
            // a menu the last look missed closes, as its own words say; anything else is a turn to stop
            let screen = mux::capture(&t.pane);
            if t.observing.is_none() && t.recipient.is_none() && closes_with_esc(&screen)
                && asks::on_pane(&t.pane, &t.agent, &screen).is_some_and(|a| !asks::auto_notice(&a)) {
                mux::keys(&t.pane, &["Escape"])?;
                return Err(String::new());
            }
            if let Some(p) = t.opened.as_ref().filter(|p| !p.stream.is_empty()) {
                if mux::tagged(&t.pane, "state") != "busy" { return Err("The turn has ended".into()); }
                return sub::wire_stop(&p.stream,&p.id);
            }
            if let Some(p) = &t.recipient {
                let panes = mux::all_panes();
                let live = p.current(&panes)?;
                if !live.stream.is_empty() {
                    if sub::observe(live).0 != sub::State::Working { return Err("The turn has ended".into()); }
                    return sub::interrupt(live);
                }
            }
            if t.observing.is_some() {
                let screen = tmux::screen(&t.pane, &t.agent);
                if detail_of(&t.agent, &screen).sign_in || asks::may_ask(&t.agent, &screen) || screen.trim().is_empty() {
                    return Err("The agent asks something now.".into());
                }
                tmux::check_phone_input(&t.pane, &t.agent, &screen)?;
            }
            crate::acts::stop(&t.pane, &t.agent)
        };
        if phone {
            // a phone is told true only once the key went
            if let Err(why) = stop() {
                self.note = self.not_stopped(if why.is_empty() { "a menu was open, and is closed" } else { &why });
                return;
            }
        } else {
            thread::spawn(move || {
                if let Err(why) = stop() {
                    let _ = tx.send(Msg::InterruptFailed(epoch, sent, why));
                } else if delivered {
                    let _ = tx.send(Msg::Delivered(epoch));
                }
            });
        }
        self.stopping = Some(sent);
        self.note.clear();
        self.dirty = true;
    }

    fn not_stopped(&self, why: &str) -> String {
        if why == crate::acts::STILL { why.into() } else { format!("Couldn't stop {} · {why}", self.agent) }
    }

    /// claude, stopped, begins at once on the message that was steering it: its next turn, not a rest.
    fn goes_on(&mut self) {
        self.stopping = None;
        self.sent = Some(Instant::now());
        self.since = self.sent;
        self.dirty = true;
    }

    fn confirm_stop(&mut self) {
        if self.stopping.take().is_some() { self.old_banner = None; } // pressed here: no old one
        self.stopped = Some(Instant::now());
        self.unseen_turn = false; // read before this Stop: no going on after it
        // why the last message did not go says more
        if self.note.is_empty() || self.note == crate::acts::STILL { self.note = "Interrupted".into(); }
        self.awaiting = false;
        self.busy = false;
        self.pending = None;
        self.hand_started = None;
        self.sent = None;
        self.since = None;
        self.done = None;
        self.recap = None;
        self.dirty = true;
    }

    /// Keeps a fact in `dir`'s repository memory, and says so.
    pub fn keep_fact_in(&mut self, dir: &Path, fact: &str, from: &str) {
        self.note = match memory::repo_file_in(dir).ok_or("mallee memory: not in a git repository".to_string()).and_then(|f| memory::add(&f, fact.trim(), from)) {
            Ok(n) => format!("fact {n} kept: every agent started here from now has it"),
            Err(e) => e,
        };
    }

    pub fn models_of(&self, agent: &str) -> Vec<String> {
        let listed = self.agents.iter().find(|a| a.name == agent).map(|a| a.models.iter().map(|m| m.id.clone()).collect::<Vec<_>>()).unwrap_or_default();
        std::iter::once(String::new()).chain(listed).collect()
    }

    pub fn pane(&self) -> String {
        self.target().pane
    }

    /// The mode the thread's agent is in this moment by its screen (the last one seen, where that is gone), and the one
    /// mallee started it in. Both "" where `agent` isn't the one in hand.
    fn mode_of(&self, agent: &str) -> (String, String) {
        let t = self.target();
        if t.agent != agent { return Default::default(); }
        if t.pane.is_empty() { return (self.mode.clone(), String::new()); }
        (live::mode(agent, &mux::capture(&t.pane)).unwrap_or_else(|| self.mode.clone()), mux::tagged(&t.pane, "mode"))
    }

    /// What the agent a conversation comes from may do, for the one that goes on with it.
    pub(crate) fn may(&self, from: &str) -> &'static str {
        let (shown, started) = self.mode_of(from);
        agents::may(from, &shown, &started)
    }

    /// pi can't be made to ask, and grok decides by its own settings. In place of one that asks, that is said
    /// first, and it takes a second pick.
    fn said_first(&mut self, from: &str, to: &str) -> bool {
        let said = std::mem::take(&mut self.first_said);
        let says = match to {
            "pi" => agents::asks("pi", ""),
            "grok" if from != "grok" => GROK_DECIDES.trim_end_matches('.').into(),
            _ => return false,
        };
        if said == to || self.may(from).is_empty() { return false; }
        self.first_said = to.into();
        self.note = format!("{says}. Pick {to} again to go on");
        true
    }

    /// The agent in hand is `to` from now; the conversation goes with what is said next.
    pub fn pass_to(&mut self, h: Hand, to: &str, model: &str, effort: &str) {
        self.withheld_context = None;
        let from = h.from.clone();
        self.agent = to.into();
        self.model = model.into();
        self.effort = effort.into();
        self.skills = slash::skills(to, &self.root);
        let said = h.turns.iter().any(|t| t.kind == "asked" || t.kind == "said");
        self.band(from.clone(), if said { "goes over with what you say next" } else { "nothing said yet" });
        self.note = if h.fork {
            format!("a fork: {to} starts with what you say next, {from} keeps running in its window · /harness {from} undoes it")
        } else {
            format!("{to} starts with what you say next · /harness {from} goes back")
        };
        self.hand_next = Some(h);
        self.dirty = true;
    }

    /// The tabs where the watcher tells of none: with a sub in front that ended it has no agent to follow, and the main agent's
    /// stays, to go back to, with that sub's own.
    fn way_back(&self) -> Vec<sub::Tab> {
        let front = self.ended.clone().unwrap_or_else(|| self.pane());
        let Some(ended) = self.tabs.iter().skip(1).find(|t| t.pane == front) else { return Vec::new() };
        let state = if self.ended.is_some() { "ended" } else { ended.state };
        vec![self.tabs[0].clone(), sub::Tab { state, ..ended.clone() }]
    }

    /// The pane of the thread in hand, though its agent ended there; "" where there is none.
    pub fn in_hand(&self) -> String {
        if self.disconnected() { self.ended.clone().unwrap_or_default() } else { self.pane() }
    }

    /// An agent left for another thread is let go of, for another mallee to have. False where this isn't one.
    pub fn gives_up(&mut self, pane: &str) -> bool {
        let left = self.left.remove(pane) || self.ended.take_if(|p| *p == pane).is_some();
        if left { mux::release(pane); }
        left
    }

    /// Started again by another mallee, or a waiting switch: the same conversation in another pane. What waits here goes on
    /// waiting, for that one.
    pub(crate) fn goes_on_in(&mut self, new: String) {
        let watches = self.opened.is_some();
        // (the old one, where a person kept that, is on what it was on)
        let switch = crate::switching::read(&new).ok().flatten();
        let done = switch.clone().filter(|s| s.at == crate::switching::At::Done);
        let on = switch.map(|s| if s.at == crate::switching::At::Done { (s.model, s.effort) } else { s.was })
            // (a terminal started it again by itself: no record, but maybe a name)
            .or_else(|| Some((mux::tagged(&new, "model"), mux::tagged(&new, "effort"))).filter(|(model, _)| !model.is_empty()));
        if !(if watches { crate::open::goes_along(self, &new) } else { mux::claim(&new, None).unwrap_or(false) }) {
            // (whoever started it lets go of it in a moment)
            if self.replaced.get_or_insert_with(Instant::now).elapsed() < Duration::from_secs(10) { return self.note = format!("Switching {}", self.runs()); }
            // (by the channel: who has words on their way there settles them as it hears this)
            let _ = self.tx.send(Msg::Ended(self.target().epoch, ELSEWHERE.into(), None));
            return;
        }
        if let Some(old) = self.conv.as_ref().filter(|c| crate::switching::handed(&new, &c.id)) {
            log(format!("handed over: {} -> {new}", old.id));
            return self.goes_over_to(new);
        }
        if !watches {
            let conv = self.conv.clone();
            // another agent may be picked to take over: the one followed there is still the one that runs
            let runs = self.runs().to_string();
            let picked = std::mem::replace(&mut self.agent, runs);
            self.retarget(new);
            self.agent = picked;
            if let Some(c) = conv { self.found(head(c, &[])); }
        }
        self.note.clear();
        match on {
            Some((model, _)) if model.is_empty() => {
                let on = self.runs_on();
                on.0.clear();
                on.1.clear();
            }
            Some((model, effort)) => self.is_on(model, Some(effort).filter(|e| !e.is_empty())),
            None => {}
        }
        if let Some(s) = done { self.switched_elsewhere(&s); }
    }

    /// Another mallee handed the conversation in hand to this agent: what is on screen stays above, and its own comes below.
    fn goes_over_to(&mut self, new: String) {
        let from = self.runs().to_string();
        // (one picked here to take over had this conversation from the agent that is gone)
        let picked = self.hand_next.take().map(|_| self.agent.clone());
        if picked.is_some() && self.before.last().is_some_and(|t| t.kind == "switch") { self.edit_before().pop(); }
        self.agent = mux::tagged(&new, "agent");
        (self.model, self.effort) = (mux::tagged(&new, "model"), mux::tagged(&new, "effort"));
        self.band(from.clone(), "context handed over");
        // (all of its conversation is new, and began before this was heard)
        self.live_from = None;
        self.skills = slash::skills(&self.agent, &self.root);
        self.retarget(new);
        let place = if mux::tagged(&self.pane(), "handed") == "browser" { "in the browser" } else { OTHER_WINDOW };
        self.note = format!("{} took over from {from}, {place}", self.agent);
        if let Some(picked) = picked.filter(|p| *p != self.agent) { self.note += &format!(" · {picked} is no longer picked"); }
    }

    /// Follows this pane's agent, claimed before (`mux::claim`: of two terminals one has it), or on a phone beside who has it.
    pub fn retarget(&mut self, pane: String) {
        let terminal = tmux::terminal(&pane);
        self.retarget_with(pane, terminal);
    }

    pub(crate) fn retarget_with(&mut self, pane: String, terminal: Option<crate::terminal_link::Shell>) {
        log(format!("retarget {} -> {pane} ({})", self.pane(), self.agent));
        self.plan_read.take();
        if !pane.is_empty() { mux::untag(&pane, "ahead"); }
        // (a phone is beside who has a thread: it keeps none that it left)
        if (mux::beside() || self.preview && self.koala_project.is_some()) && self.pane() != pane {
            mux::release(&self.pane());
        } else if self.pane() != pane {
            self.left.insert(self.pane());
        }
        // no one follows an agent that ended once its thread is not in hand, or has another
        self.final_screen = None;
        if let Some(ended) = self.ended.take().filter(|p| *p != pane) { mux::release(&ended); }
        self.dirty = true;
        (self.switch, self.cut, self.replaced) = (None, None, None);
        self.unfollow();
        self.conv = None;
        self.named.clear();
        let mut t = self.target.lock().unwrap();
        t.epoch += 1;
        t.pane = pane;
        t.terminal = terminal;
        t.recipient = None;
        t.conversation.clear();
        t.agent = self.agent.clone();
        t.since = now();
        drop(t);
        self.state = WindowState::default();
        self.mode.clear();
        self.first_said.clear();
        self.since = None;
        self.sent = None;
        self.busy = false;
        self.stopping = None;
        self.stopped = None;
        self.hook.clear();
        self.title.clear();
        self.full = None;
        (self.hook_read, self.rest_unread, self.unseen_turn, self.old_banner) = (false, false, false, None);
    }


    /// The first thing said on the home starts the agent, told it once it
    /// is ready; what you said is on screen at once.
    pub fn start(&mut self, text: Option<&str>) {
        // (one that is filled in below was shown to nobody)
        let named = !self.model.is_empty() && !(self.agent == "grok" && self.model == "default");
        let last = self.last_model_for(&self.agent);
        let current = last.as_deref().filter(|m| !self.model.is_empty() && *m == self.model);
        match crate::models::may_start_session(&self.agents, &self.agent, &self.model, &self.effort, current, last.as_deref()) {
            Ok(started) => {
                if !started.model.is_empty() {
                    self.model = started.model;
                }
            }
            Err(e) => {
                let msg = e.to_string();
                self.note = msg.clone();
                let _ = self.tx.send(Msg::SendFailed(self.target().epoch, msg));
                return;
            }
        }
        self.hand_started = text.map(|_| Instant::now());
        // (not koala, and not one that takes over what another said)
        let new = named && !self.sessions && self.koala_project.is_none() && self.before.is_empty() && self.root != config_file("agent");
        self.begins_on = new.then(|| (self.model.clone(), self.effort.clone()));
        self.starting = Some(Starting { agent: self.agent.clone(), model: self.model.clone(), effort: self.effort.clone(), words: text.map(str::to_owned), replaces: None, conv: None });
        let now = (self.agent.clone(), self.model.clone(), self.effort.clone());
        match self.warm.take() {
            // started as mallee opened: it is the one (still starting, it is taken as it is ready)
            // taken after this frame: what you said is on screen at once
            Some(Warm::Ready(a, m, e, pane)) if (&a, &m, &e) == (&now.0, &now.1, &now.2) => return drop(self.tx.send(Msg::Started(Ok(pane)))),
            Some(Warm::Starting(a, m, e)) if (&a, &m, &e) == (&now.0, &now.1, &now.2) => return self.warm = Some(Warm::Starting(a, m, e)),
            Some(Warm::Ready(.., pane)) => mux::close(&pane),
            // one still starting on another model is closed as it is ready (`warmed`)
            Some(Warm::Starting(..)) | None => {}
        }
        self.launch_new(Msg::Started, false);
    }

    fn codex_launch(&self, cwd: &str, agent: &str, model: &str, effort: &str, mode: &str, resume: Option<String>) -> Option<mallee_driver::wire::Start> {
        (agent == "codex").then(|| mallee_driver::wire::Start {
            cwd: cwd.into(), agent: agent.into(), model: model.into(), effort: effort.into(), mode: mode.into(), resume,
            env: self.koala_project.iter().map(|p| ("MALLEE_KOALA_PROJECT".into(), p.to_string_lossy().into_owned())).collect(),
            ..Default::default()
        })
    }

    fn launch_new(&self, done: fn(Result<String, String>) -> Msg, ahead: bool) {
        let root = self.root.to_string_lossy();
        let protocol = self.codex_launch(&root, &self.agent, &self.model, &self.effort, "", None);
        launch_pane(root.into_owned(), self.agent.clone(), self.start_argv(), self.tx.clone(), done, None, None, ahead, String::new(), protocol);
    }

    fn in_project(&self, mut argv: Vec<String>) -> Vec<String> {
        if let Some(project) = &self.koala_project {
            argv.splice(0..0, ["env".into(), format!("MALLEE_KOALA_PROJECT={}", project.display())]);
        }
        argv
    }

    /// How many tokens the agent can hold, as it says itself: with this reply, claude to its status line, opencode when asked.
    pub fn holds(&self, reply: &types::Usage) -> Option<u64> {
        if reply.window > 0 { return Some(reply.window); }
        self.conv.as_ref().and_then(|c| readers::usage::holds(c.agent, &c.id, &reply.model))
    }

    pub fn start_argv(&self) -> Vec<String> {
        let mut argv = self.in_project(agents::argv(&self.agent, &self.model, &self.effort, &[]));
        // a platform's main agent is told what it is (claude takes it as its own instructions)
        if self.platform && self.agent == "claude" {
            argv.extend(["--append-system-prompt".into(), BRIEF.into()]);
        }
        argv
    }

    /// The ribbon's models of an agent: first "" (none named: the agent's own
    /// default, as its settings say), then those it lists.
    /// On the ribbon, what is typed narrows them, the closest first.
    /// The agents column's rows: each agent, the one shown with its subagents under it.
    pub fn sub_rows(&self) -> Vec<SubRow> {
        let subagents = || self.before.iter().chain(self.live.values().map(|t| &**t)).filter(|t| t.kind == "sub").map(|t| SubRow::Sub(t.to.clone()));
        // no subs of mallee's: the agent shown's subagents alone
        if self.tabs.is_empty() {
            return subagents().collect();
        }
        let mut rows = Vec::new();
        for (i, t) in self.tabs.iter().enumerate() {
            rows.push(SubRow::Tab(i));
            if t.pane == self.pane() {
                rows.extend(subagents());
            }
        }
        rows
    }

    /// /memory's suggestions: facts the conversation in hand came to, asked of claude in the background.
    pub fn suggest_facts(&mut self) {
        let id = self.target().conversation;
        let Some(c) = self.heads.iter().find(|h| h.id == id).map(|h| h.conv.clone()) else { return self.suggested = None };
        let from = threads::id_of(&c);
        // asked once a thread, while mallee runs
        if self.suggested.as_ref().is_some_and(|(f, _)| *f == from) {
            return;
        }
        self.suggested = Some((from.clone(), None));
        let tx = self.tx.clone();
        thread::spawn(move || {
            let facts = memory::suggest(&c).unwrap_or_default();
            let _ = tx.send(Msg::Suggested(from, facts));
        });
    }

    /// `try_switch`, a refusal said in the note.
    pub fn switch_model(&mut self, model: &str, effort: Option<&str>) {
        if (self.working() || self.told()) && !self.home() && self.hand_next.is_none() { return self.switch_waits(model, effort); }
        if let Err(why) = self.try_switch(model, effort) { self.refuse(why.to_string()); }
    }

    /// The effort alone was chosen, for the agent thought to be on this `model`: the person can have set another in its own screen,
    /// so none is typed. One on its way to it goes along.
    pub fn switch_effort(&mut self, model: &str, effort: &str) {
        let alone = model == self.model;
        if (self.working() || self.told()) && !self.home() && self.hand_next.is_none() { return self.switch_waits(model, Some(effort)); }
        if let Err(why) = self.try_to(model, Some(effort), alone) { self.refuse(why.to_string()); }
    }

    /// A message is on its way to the agent that is there: a turn as well, before it is seen at work.
    pub fn told(&self) -> bool {
        self.pending.is_some() && self.starting.is_none() && self.first.is_none() && self.state.asks.is_none() && !self.home() && self.hand_next.is_none()
    }

    /// The model by its whole name and the effort it goes on with, where the list and the person's rules allow them.
    fn allowed(&self, model: &str, effort: Option<&str>) -> Result<(String, String), NotSwitched> {
        // (agy's own is in the model's name)
        let asked = effort.unwrap_or(if self.agent == "agy" { "" } else { &self.effort });
        let live = crate::wired::live_codex(&self.agent, &self.pane());
        let agents = if live.is_some() { live.as_slice() } else { &self.agents };
        let started = crate::models::may_start_session(agents, &self.agent, model, asked, Some(&self.model), None).map_err(NotSwitched::NotOffered)?;
        let model = if started.model.is_empty() { model.to_string() } else { started.model };
        let effort = switch_effort_now(&self.agent, &model, effort, &self.effort);
        Ok((model, effort))
    }

    /// Chosen while the agent is at work: it waits on its pane, and is carried out as it rests by whoever sees that first.
    fn switch_waits(&mut self, model: &str, effort: Option<&str>) {
        let (t, tx) = (self.target(), self.tx.clone());
        // (the effort it has goes along: an agent that is started again would lose it)
        let (model, effort) = match self.allowed(model, effort) { Ok(to) => to, Err(why) => return self.refuse(why.to_string()) };
        let switch = crate::switching::Switch {
            id: match sub::session_id() { Ok(id) => id, Err(e) => return self.refuse(e) },
            pid: 0, conv: t.conversation.clone(), model, effort,
            was: (self.model.clone(), self.effort.clone()), at: crate::switching::At::Waits, why: None, put_away: false, fresh: false, browser: false, agent: String::new(),
        };
        self.switch_chosen = switch.id.clone();
        thread::spawn(move || match crate::switching::choose(&t.pane, switch) {
            Ok(None) => {}
            // (it came to rest meanwhile)
            Ok(Some(job)) => job.run(),
            Err(why) => { let _ = tx.send(Msg::NotSwitched(t.epoch, t.agent, String::new(), why)); }
        });
    }

    /// Switches the agent in hand to another model: typed into it where it
    /// takes that, else it is started again on its conversation with it.
    /// Only at rest, for every agent. The name shown stays the one it runs on until it goes on with the other.
    pub fn try_switch(&mut self, model: &str, effort: Option<&str>) -> Result<Switch, NotSwitched> { self.try_to(model, effort, false) }

    /// `alone`: nobody chose the model, only the effort.
    fn try_to(&mut self, model: &str, effort: Option<&str>, alone: bool) -> Result<Switch, NotSwitched> {
        use NotSwitched::*;
        // (one that takes over with the next message isn't there yet: nothing is typed into the one that is)
        if self.hand_next.is_some() {
            (self.model, self.effort) = self.allowed(model, effort)?;
            self.dirty = true;
            self.note = format!("{} starts on {} with what you say next", self.agent, self.model);
            return Ok(Switch::Next);
        }
        // over a protocol it is set there, also while it works: it holds from the next turn
        let pane = self.pane();
        if crate::wired::is(&pane) {
            let (model, level) = self.allowed(model, effort)?;
            use crate::wired::SetError::*;
            match crate::wired::set_model(&pane, &model, effort.unwrap_or("")) {
                Ok(()) => (self.model, self.effort, self.dirty) = (model, level, true),
                Err(Unchanged(why)) => return Err(Unsupported(format!("Not switched: {why}"))),
                Err(ModelOnly { model, why }) => {
                    (self.model, self.effort, self.dirty) = (model, String::new(), true);
                    return Err(Failed(why));
                }
            }
            self.note = format!("{} is on {} from its next turn", self.agent, self.model);
            return Ok(Switch::Next);
        }
        let typed = agents::typed_switch(&self.agent, model, effort.unwrap_or("")).is_some();
        // (a turn, or one that waits for an answer, would be lost with an agent that is closed; one that is typed into takes
        // it in the middle of its turn, or not, each in its own way)
        if self.working() { return Err(Busy(format!("{} is at work: Esc stops it, then switch its model", self.agent))); }
        if self.state.asks.is_some() { return Err(Asks("Answer the question first, then switch the model".into())); }
        // (what is on its way would go to the one that is closed, and a second start would lose the first)
        if self.sending() { return Err(Busy(format!("{} is about to get your message or to start: switch its model after that", self.agent))); }
        let (model, effort_now) = self.allowed(model, effort)?;
        let model = model.as_str();
        let switch = if typed {
            if self.home() { return Err(Gone(format!("{} isn't running: say something first, then switch its model", self.agent))); }
            let (t, tx) = (self.target(), self.tx.clone());
            let (model, effort) = (model.to_string(), effort.map(String::from));
            self.model_next = Some((t.epoch, model.clone()));
            self.model_chosen = now();
            thread::spawn(move || {
                let was = if alone { model.as_str() } else { "" };
                let _ = tx.send(match type_switch(&t, &model, effort.as_deref().unwrap_or(""), (was, ""), None) {
                    Ok(()) => Msg::Switched(t.epoch, model, effort),
                    Err(why) => Msg::NotSwitched(t.epoch, t.agent.clone(), model, why),
                });
            });
            Switch::Typing
        } else {
            // (closed, its pane would take the person's shell with it)
            if self.own_shell() { return Err(Unsupported(format!("{} was started in your own terminal: switch its model there", self.agent))); }
            if !self.home() && !mux::tagged(&self.pane(), "machine").is_empty() {
                return Err(Unsupported("A remote agent cannot restart locally to switch models".into()));
            }
            let conv = self.conv.clone().ok_or_else(|| Gone(format!("say something first: {} takes a model as it starts", self.agent)))?;
            // (its own one is closed for the new one)
            let own = self.pane();
            if !self.home() { sub::closable_now(&own, Some(&conv.id))?; }
            if self.made_for.is_empty() && !self.home() && mux::alive(&own) {
                self.starts_again(conv, model, &effort_now)?;
                self.note = format!("Switching {} to {model}{}", self.agent, effort.map(|e| format!(" · {e}")).unwrap_or_default());
                return Ok(Switch::Starting);
            }
            let turn = mux::resuming(&conv, |p| p.id == own || self.is_warm(p)).map_err(Failed)?;
            let (shown, started) = self.mode_of(&self.agent);
            if self.agent == "opencode" && (shown == "plan" || started == "ask") {
                agents::opencode_ask_allowed(std::path::Path::new(&conv.cwd), &[]).map_err(Failed)?;
            }
            let argv = agents::in_shown_mode(&self.agent, &shown, &started, model, agents::argv(&self.agent, model, &effort_now, &readers::resume(&conv)));
            self.mode_next = started;
            // (agy's effort is another model, and that one was chosen)
            let alone = alone && model == self.model;
            self.again(argv, model, &effort_now, alone, conv, turn);
            Switch::Starting
        };
        self.note = format!("Switching {} to {model}{}", self.agent, effort.map(|e| format!(" · {e}")).unwrap_or_default());
        Ok(switch)
    }

    /// The model to go on from: the one on its way to the agent, else the one it is on.
    pub fn model_to_be(&self) -> &str {
        let epoch = self.target().epoch;
        // (on its way to the one that runs, not to one picked to take over)
        self.model_next.as_ref().filter(|(e, _)| *e == epoch && self.runs() == self.agent).map_or(&self.model, |(_, model)| model)
    }

    /// Said of a switch that wasn't chosen in this terminal. (a page says it in its own words)
    fn switched_elsewhere(&mut self, s: &crate::switching::Switch) {
        if self.opened.is_some() || s.id == self.switch_chosen { return; }
        let effort = if s.effort.is_empty() { String::new() } else { format!(" · {}", s.effort) };
        self.note = format!("{} was switched to {}{effort} {}", self.runs(), model_name(&s.model), if s.browser { "in the browser" } else { OTHER_WINDOW });
    }

    /// What was seen last is true: from here on only a reply made after this pane's mark names another model.
    pub(crate) fn marked(&mut self, p: &mux::Pane) {
        // (a reply of the mark's own second was made before it: a switch is typed only at rest)
        self.model_chosen = if p.model.is_empty() { 0 } else { p.marked_at() + 1 };
    }

    /// Whether a reply of this time says what the agent runs on now. (0: its time isn't known, and it is believed)
    fn replied_since(&self, at: i64) -> bool { at == 0 || at >= self.model_chosen }

    /// The agent goes on with this model now, and this effort if one was named.
    pub(crate) fn is_on(&mut self, model: String, effort: Option<String>) {
        let on = format!("{} is on {model}{}", self.runs(), effort.as_ref().map(|e| format!(" · {e}")).unwrap_or_default());
        self.note = still_unsent(on, self.refused.as_ref());
        self.model_chosen = now();
        if let Some(effort) = effort { *self.runs_on().1 = effort; }
        let agent = self.runs().to_string();
        self.used(&agent, &model);
        *self.runs_on().0 = model;
        self.dirty = true;
    }

    /// The agent put into a mode: shift+tab on its own screen until it says that mode.
    pub fn take_mode(&mut self, mode: &str) {
        if self.agent == "pi" && mode == "plan" {
            self.plan_next = !self.plan_next;
            self.note = if self.plan_next { "pi has no plan mode: your next message asks it for a plan to approve".into() } else { "your next message goes as it is".into() };
            return;
        }
        if self.state.asks.is_some() { return self.note = "Answer the question first".into(); }
        let pane = self.pane();
        if crate::wired::is(&pane) {
            match crate::wired::set_mode(&pane, mode) {
                Ok(()) => (self.mode, self.note, self.dirty) = (mode.into(), format!("{} in {mode} from its next turn", self.agent), true),
                Err(e) => self.note = e,
            }
            return;
        }
        // codex's own command: its modes are not read off its screen
        if self.agent == "codex" && mode == "plan" { return self.send("/plan"); }
        let target = self.target();
        let (pane, agent, mode) = (self.pane(), self.agent.clone(), mode.to_string());
        self.note = format!("{agent} goes into {mode}…");
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _input = match mux::input(&pane) {
                Ok(lock) => lock,
                Err(e) => return drop(tx.send(Msg::Failed(e))),
            };
            let was = mux::mode_there(&pane, &agent);
            let (now, pressed) = steps_mode(&mode, was, live::modes(&agent).len(), || press_mode(&target));
            if now.as_deref() == Some(mode.as_str()) {
                let does = live::modes(&agent).iter().find(|(m, _)| *m == mode).map_or("", |(_, d)| d);
                let _ = tx.send(Msg::Failed(format!("{agent} in {mode}: {does}")));
                return;
            }
            let screen = mux::capture(&pane);
            // the way not gone to its end: it can stand in a mode that nobody chose. Said first, for the end of a line can be cut off
            let left = if !pressed { String::new() } else {
                mux::mode_now(&agent, &screen).or(now).map_or(format!("Look which mode {agent} is in · "), |now| format!("{agent} is in {now} now · "))
            };
            let no_key = if pressed { "No further key pressed" } else { "No key pressed" };
            let _ = tx.send(Msg::Failed(left + &if let Err(e) = target.check_input() {
                e
            } else if asks::may_ask(&agent, &screen) {
                "Answer the question first".into()
            } else if agent == "claude" && tmux::claude_offers_tab(&screen) {
                format!("{no_key}: claude's screen offers Shift+Tab for something else · ⌃\\ shows its screen")
            } else if mux::mode_said(&agent, &screen).is_none() {
                let what = if agent == "claude" { "message box isn't empty, or can't be read" } else { "mode can't be read" };
                format!("{no_key}: {agent}'s {what} · ⌃\\ shows its screen")
            } else if agent == "claude" && mode == "plan" {
                "claude's plan mode cannot be set from here: ask it for a plan in words".into()
            } else {
                format!("{agent} would not go into {mode}: ⌃\\ shows its own screen")
            }));
        });
    }

    /// What enter does to a conversation in the timeline.
    pub fn take_up_says(&self, h: &ConversationHead) -> String {
        if h.running && h.cwd == self.root.to_string_lossy() {
            "join it".into()
        } else if h.gone {
            format!("take it up with {} here (its folder is gone)", h.agent)
        } else {
            format!("take it up with {}", h.agent)
        }
    }

    pub fn unfollow(&mut self) {
        self.refused_limit = None;
        self.limit = None;
        if let Some(stop) = self.follower.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Keeps a model as used with the agent it is of, for the panel.
    pub fn used(&mut self, agent: &str, model: &str) {
        if !model.is_empty() && !self.recent.iter().any(|(a, m)| a == agent && m == model) {
            self.recent.push((agent.to_string(), model.to_string()));
        }
    }

    /// On the home as mallee opens: the agent started at once, the first message then needs not wait for it.
    pub fn warm_up(&mut self) {
        if !self.home() || self.agent.is_empty() || self.starting.is_some() {
            return;
        }
        let last = self.last_model_for(&self.agent);
        let current = last.as_deref().filter(|m| !self.model.is_empty() && *m == self.model);
        let Ok(started) = crate::models::may_start_session(&self.agents, &self.agent, &self.model, &self.effort, current, last.as_deref()) else {
            return;
        };
        if !started.model.is_empty() {
            self.model = started.model;
        }
        self.warm = Some(Warm::Starting(self.agent.clone(), self.model.clone(), self.effort.clone()));
        self.launch_new(Msg::Warmed, true);
    }

    /// Reads the agent's own screen for why its turn ended with no reply,
    /// off the screen's thread, and says it as a note.
    pub fn why_no_reply(&self) {
        let (pane, agent, tx) = (self.pane(), self.agent.clone(), self.tx.clone());
        let (epoch, send) = (self.target().epoch, self.sends);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(800)); // a reply may still be on its way
            let screen = mux::capture(&pane);
            // the line that says Error first, else any that says what failed
            let lines: Vec<&str> = screen.lines().map(str::trim).collect();
            let has = |l: &str, words: &[&str]| words.iter().any(|w| l.to_lowercase().contains(w));
            let error = lines.iter().rposition(|l| says_error(l)).or_else(|| {
                lines.iter().rposition(|l| has(l, &["credits", "rate limit", "unauthorized", "not logged in", "quota", "api key", "not supported"]))
            });
            let says = match error.map(|i| unwrapped(&lines[i..])) {
                Some(line) => {
                    let line = line.as_str();
                    // a JSON error says it best in its "message"
                    let plain = line
                        .split_once("\"message\":\"")
                        // the screen may wrap it before its closing quote
                        .map_or(line.to_string(), |(_, rest)| rest.split('"').next().unwrap_or(rest).to_string());
                    format!("{agent}: {}", sentences(&plain, 320))
                }
                // nothing on its screen says it failed: nothing to say
                None => return,
            };
            log(format!("no reply: {says}"));
            let _ = tx.send(Msg::NoReply(epoch, send, says));
        });
    }

    /// Something said here is on its way to the agent this moment.
    pub fn sending(&self) -> bool {
        self.starting.is_some() || self.pending.is_some() || self.first.is_some() || self.plan_replies > 0
    }

    /// Something said here is still on its way, or its subs' news is still to be passed on: only this mallee
    /// does either. (An agent at work needs no mallee.)
    pub fn unfinished(&self) -> bool {
        self.sending() || self.recapping || !self.queue.is_empty()
            || matches!(self.warm, Some(Warm::Starting(..))) || !self.sub_news.is_empty()
            || self.tabs.iter().skip(1).any(|t| t.state == "working")
    }

    /// Another agent takes over with a message of yours, and a Stop can still hold that.
    pub fn passing(&self) -> bool { self.passing }

    pub fn working(&self) -> bool {
        self.busy && self.stopped.is_none() && self.state.asks.is_none() && !self.state.sign_in
    }

    /// The terminal accepted input but the conversation hasn't acknowledged it.
    pub fn unconfirmed(&self) -> bool {
        self.pending.is_some() && self.starting.is_none() && self.first.is_none()
            && self.stopped.is_none() && self.stopping.is_none() && self.state.asks.is_none() && !self.state.sign_in
            && !self.state.working && self.sent.is_none_or(|t| t.elapsed() >= STALLED)
            && (!self.busy || self.screen_moved.max(self.changed).elapsed() >= STALLED)
    }
    /// Whether another message may go though that one was never seen to arrive: it is typed, not on its way, and may never
    /// have a turn (a stop in the agent's own terminal drops what waited there).
    pub fn waits_in_vain(&self) -> bool { self.unconfirmed() && self.plan_replies == 0 }

    /// The key that opens the field for an answer of your own, where what it asks offers one:
    /// its key where it draws one (grok's z), else the number of claude's "Type something.",
    /// opencode's "Type your own answer", agy's "Write-in...", codex's "Other".
    pub fn own_key(&self) -> Option<String> {
        asks::own_key(self.state.asks.as_ref()?, self.runs())
    }
    /// The next time settle can change its answer without news from the pane or transcript.
    pub(crate) fn next_settle(&self, checked: Instant) -> Option<Instant> {
        if let Some(request) = self.stopping {
            return [request + SENT_GRACE, request + STOP_TIMEOUT].into_iter().find(|&at| at > checked);
        }
        let sent = self.sent?;
        let quiet = sent.max(self.changed).max(self.resting_since.unwrap_or(sent));
        [sent + SENT_GRACE, self.changed + STILL, quiet + STALLED, quiet.max(self.screen_moved) + STALLED, sent + AWAITS]
            .into_iter().filter(|&at| at > checked).min()
    }

    /// Whether the agent works: sent something, it works at once;
    /// it is done once the window was seen working and stopped, or a reply
    /// came and the conversation has been still for two seconds, or after
    /// ninety. With nothing sent from here, the window says.
    pub fn settle(&mut self) {
        let was = self.busy;
        let just_sent = self.sent.is_some_and(|at| at.elapsed() < SENT_GRACE);
        if self.state.interrupted && self.stopping.is_some() && self.steered && self.pending.is_some() { return self.goes_on(); }
        if self.state.interrupted && (!just_sent || self.stopping.is_some()) && self.state.asks.is_none() {
            // (claude and codex say nothing to their hooks after a no, or stopped in a command they were allowed: "asks" stays.
            // After a no it is only read as rest here: the pane's own mark may be of a request whose box isn't drawn yet)
            if matches!(self.hook.as_str(), "busy" | "asks") {
                let ours = self.hook == "busy" || self.stopping.is_some();
                if ours && !self.home() && (!self.phone() || self.stopping.is_some()) {
                    mux::tag(&self.pane(), "state", "done");
                    mux::untag(&self.pane(), "turn"); // as in `rests_stopped`
                }
                self.hook = "done".into();
            }
            if self.stopped.is_none() { self.confirm_stop(); }
            return;
        }
        if self.stopped.is_some() && self.state.working {
            self.stopped = None;
            self.note.clear();
        }
        if self.stopped.is_some() { return; }
        if let Some(when) = self.stopping {
            // claude stopped before it answers takes the turn back (what was said goes back in its prompt)
            // and says nothing of it: no banner, its hook still busy. Resting a while after the stop is it.
            let claude_rests = self.agent == "claude" && when.elapsed() >= SENT_GRACE;
            if !self.state.working && (self.hook != "busy" || claude_rests) && (self.hook == "done" || when.elapsed() >= SENT_GRACE) {
                if self.hook == "busy" {
                    if !self.home() { mux::tag(&self.pane(), "state", "done"); }
                    self.hook = "done".into();
                    // what it gave back to its prompt, cleared: left there, the next send was refused
                    // (only the message that was stopped, and that is in the thread: it doesn't vanish)
                    if self.agent == "claude" && mux::under() == mallee_mux::Mux::Tmux && !self.home() {
                        let words = self.live.values().rev().find(|t| t.kind == "asked").map(|t| t.text.clone()).unwrap_or_default();
                        let (pane, tx) = (self.pane(), self.tx.clone());
                        thread::spawn(move || if let Err(e) = mux::input(&pane).and_then(|_input| crate::tmux::clear_returned(&pane, &words)) {
                            log(format!("clear claude's prompt: {e}"));
                            let _ = tx.send(Msg::Failed(e));
                        });
                    }
                }
                self.confirm_stop();
                return;
            }
            if !self.stop_failed() { return; }
        }
        // The agent's own pane says first: what mallee's hooks
        // last said there, or a braille spinner before its title. (claude puts
        // ✳ there both resting and at work, so ✳ says nothing.) Just after a
        // send the hook has not had time to say anything.
        let mark = self.title.trim_start().chars().next();
        // a hook's busy outlasted by a resting, unmoving screen and a still conversation: the turn ended
        // without the hook that says so (codex refusing its model ends it before it begins)
        let stalled = self.sent.is_some_and(|t| t.elapsed() >= STALLED)
            && self.changed.elapsed() >= STALLED
            && self.resting_since.is_some_and(|t| t.elapsed() >= STALLED);
        if self.hook == "busy" && stalled && self.screen_moved.elapsed() >= STALLED {
            // said on its pane too, as its hook would have, so the next read does not say busy again, here or elsewhere
            mux::tag(&self.pane(), "state", "done");
            self.hook = "done".into();
        }
        let pane_says = match mark {
            _ if !self.hook.is_empty() => Some(self.hook == "busy" || (self.hook == "asks" && self.state.works_on)),
            Some(c) if ('\u{2800}'..='\u{28ff}').contains(&c) => Some(true),
            _ => None,
        };
        self.busy = match (self.sent, pane_says) {
            (Some(_), _) if just_sent => true,
            // (refused at its limit, by its file: then its screen says "Working" of a turn that has ended)
            _ if self.agent == "codex" && self.state.working && self.at_limit().is_none() => true,
            // The stream reports work before the next pane poll replaces the previous turn's done hook.
            _ if self.unwritten && self.state.working && self.agent != "codex" => true,
            (_, Some(on)) => {
                if !on {
                    self.sent = None;
                }
                on
            }
            (None, None) => self.state.working || self.state.draws_work,
            (Some(_), None) if self.state.working => {
                self.worked = true;
                true
            }
            // (a long command, with no news of it)
            (Some(_), None) if self.state.draws_work => true,
            (Some(at), None) => {
                let replied = self.last_said > self.sent_after && self.changed.elapsed() >= STILL;
                // never seen at work, its screen resting since: it refused before it began (opencode's model not found)
                if self.worked || replied || stalled || at.elapsed() >= AWAITS {
                    self.sent = None;
                    false
                } else {
                    true
                }
            }
        };
        if self.busy != was {
            self.dirty = true;
            if !self.busy && self.stopped.is_none() {
                // how long the turn took: since it was asked, as its transcript says (an agent may rest
                // between a task it left running and its end), else since it was seen at work
                let asked_at = self.live.values().map(|t| &**t).rev().find(|t| t.kind == "asked").and_then(|t| types::seconds(&t.at));
                let secs = asked_at.map_or(0, |a| (now() - a).max(0) as u64).max(self.since.map_or(0, |s| s.elapsed().as_secs()));
                self.done = Some((Instant::now(), secs));
                // with no reply yet it is not cheered: one coming late cheers it, an error says it failed
                self.done_quiet = self.awaiting;
                // a long turn: what it did, in a line; only once its transcript holds this turn's ask (an agent's
                // file can lag its screen, and the ask it shows then is the turn before's)
                let this_turn = asked_at.is_some_and(|a| self.since.is_none_or(|s| now() - a <= s.elapsed().as_secs() as i64 + 30));
                if !self.phone() && secs >= 60 && this_turn {
                    let from = self.live.iter().rev().find(|(_, t)| t.kind == "asked").map_or(0, |(&n, _)| n);
                    let text = recap::excerpt(&self.agent, self.live.range(from..).map(|(_, t)| &**t));
                    self.recap_text(recap::Kind::Turn, text);
                }
            }
            self.since = self.busy.then(Instant::now);
            // a turn ended with nothing said (a resume, an error): the baton stops
            if !self.busy && self.starting.is_none() && self.first.is_none() {
                self.hand_started = None;
            }
            self.dirty = true;
            // a turn ended with no reply: what went wrong is on the agent's own screen
            if !self.busy && self.awaiting && self.stopped.is_none() && self.state.asks.is_none() {
                self.awaiting = false;
                self.why_no_reply();
            }
            // (a first look at the screen alone can be of one half drawn)
            let rests = !self.busy && !self.phone();
            (self.rested, self.rest_unread) = (rests && self.hook_read, rests && !self.hook_read);
        }
    }

    /// What mallee sends by itself could not go: not tried again yet.
    pub fn tries_later(&self) -> bool {
        self.retry.is_some_and(|t| Instant::now() < t)
    }

    /// What was first in the queue, said now that its turn came. Refused, it is first there again (`Msg::Unsent`).
    pub fn send_queued(&mut self, next: crate::drafts::Queued) {
        self.retry = None;
        let words = self.planned(next.words.clone());
        self.send_held(&words, Some(Held::Queued(next, words.clone(), self.plan_asked)));
    }

    /// What its subs came to, said to the agent once it rests (nothing asked, nothing on its way to
    /// it), as one message; each told once, whether here or by its own mallee sub wait.
    pub fn tell_subs(&mut self) {
        // said to the main agent, while it is the one shown
        let on_main = self.tabs.first().is_none_or(|t| t.pane == self.pane());
        if self.sub_news.is_empty() || self.tries_later() || (self.rested && !self.queue.is_empty()) || !on_main || self.busy || self.stopped.is_some() || self.state.asks.is_some() || self.starting.is_some() || self.pending.is_some() || self.first.is_some() || self.pane().is_empty() {
            return;
        }
        let parent = self.pane();
        if crate::acts::why_no_report(&parent).is_some() { return self.retry = Some(Instant::now() + SOON); }
        let mut news: Vec<(String, String, String)> = std::mem::take(&mut self.sub_news).into_iter().filter(|(p, k, _)| sub::reported(p) != *k && mux::tagged(p, "parent") == parent).collect();
        for (p, k, words) in &mut news {
            if let Some(update) = sub::question_update(p, k) {
                let who = words.lines().next().unwrap_or("").trim_end_matches(" asks:").to_string();
                *words = format!("{who}: {update}");
            }
        }
        if news.is_empty() {
            return;
        }
        let news = Held::News(news);
        // (sent by itself: what is said to you meanwhile, as why an Enter sent nothing, stays to be read.
        // Not that this very news was kept)
        let said = Some(std::mem::take(&mut self.note)).filter(|n| !n.ends_with("Kept, to send later.")).unwrap_or_default();
        self.send_held(&news.words(), Some(news));
        if self.note.is_empty() { self.note = said; }
    }

    /// An agent mallee started is ready (or not): it is the one in hand now.
    pub fn started(&mut self, result: Result<String, String>) { self.started_as(result, false); }

    /// Whether the thread's agent has shown no box yet: what would be typed to it would land in a screen nobody here has seen.
    pub fn unseen_screen(&self) -> bool {
        let (pane, agent) = (self.pane(), self.runs());
        !pane.is_empty() && !mux::tagged(&pane, mux::BOXLESS).is_empty() && !box_there(agent, &tmux::screen(&pane, agent))
    }

    /// The end of what `hand_on` or `starts_again` began. `here`: in the thread that is still in hand.
    fn handed_on(&mut self, here: bool, result: Result<Option<(String, String)>, String>) {
        self.passing = false;
        // (a Stop pressed meanwhile was for that message, not for what is said next)
        self.hand_began = None;
        if !here { self.starting.take_if(|s| s.replaces.is_some()); return; }
        match result {
            Err(why) => self.started(Err(why)),
            // (it went to work meanwhile, and switches when that is done)
            Ok(None) => (self.starting, self.hand_started) = (None, None),
            Ok(Some((new, words))) => {
                let told = self.starting.as_ref().is_some_and(|s| s.conv.is_none());
                if !mux::claim(&new, None).unwrap_or(false) {
                    (self.starting, self.hand_started) = (None, None);
                    if told { let _ = self.tx.send(Msg::Delivered(self.target().epoch)); }
                    let _ = self.tx.send(Msg::Ended(self.target().epoch, ELSEWHERE.into(), None));
                    return;
                }
                if words.contains(handoff::SAID) { self.handed = words; }
                self.started_as(Ok(new), true);
                if told { let _ = self.tx.send(Msg::Delivered(self.target().epoch)); }
            }
        }
    }

    /// `placed`: it has the old one's place already, and its message.
    fn started_as(&mut self, result: Result<String, String>, placed: bool) {
        let Some(s) = self.starting.take() else { return };
        let (mode, was) = (std::mem::take(&mut self.mode_next), self.hand_was.take());
        let woken = self.woken.take().filter(|_| s.conv.is_some() && s.replaces.is_none());
        let begins_on = self.begins_on.take().filter(|_| s.conv.is_none() && s.replaces.is_none());
        log(format!("started {} -> {result:?}", s.agent));
        if let Some(Warm::Ready(.., pane)) = self.warm.take() {
            mux::close(&pane);
        }
        // (started again on its conversation there is no such message, and any Stop holds)
        self.hand_began.take_if(|_| s.conv.is_some() || s.replaces.is_none());
        let since = self.hand_began.unwrap_or(0);
        let result = result.and_then(|pane| {
            // (handed over, a living one is closed only once the new one has the message: `switching::hands`)
            if let Some((old, _)) = s.replaces.as_ref().filter(|(old, _)| !placed && (s.conv.is_some() || self.made_for.is_empty() && !mux::alive(old))) {
                let replace = || {
                    // till the new one says the conversation in the old one's place, nobody else starts an agent on it.
                    // (not without that: the old one stays, and what was said meanwhile is back in the box)
                    let _turn = s.conv.is_some().then(mux::start_turn).transpose().map_err(|e| format!("Not switched: {e}"))?;
                    sub::replace(&self.root.to_string_lossy(), old, &pane, &s.model, s.conv.as_ref().map(|c| c.id.as_str()), since)?;
                    Ok::<_, String>(())
                };
                replace().inspect_err(|_| mux::close(&pane))?;
            }
            Ok(pane)
        });
        let pane = match result {
            Ok(pane) => pane,
            Err(e) => {
                if let Some((conv, Ok(_), _)) = &woken && !conv.is_empty() { crate::switching::unchosen(conv); }
                // the next message goes to the conversation that is here: its agent is the one shown
                if s.replaces.is_some() || self.conv.is_some() { self.agent = self.target().agent; }
                if let Some((_, model, effort)) = was.filter(|(agent, ..)| *agent == self.agent) { (self.model, self.effort) = (model, effort); }
                self.pending = None;
                self.hand_started = None;
                self.handed.clear();
                self.withheld_context = None;
                self.plan_not_sent();
                // taken up, its words already here: they stay, as of an agent that ended, and what is said takes it up again
                let shown = s.conv.as_ref().is_some_and(|c| self.conv.as_ref().is_some_and(|here| here.id == c.id));
                if shown && s.replaces.is_none() && self.home() { self.stopped = Some(Instant::now()); }
                return self.note = e;
            }
        };
        if !mode.is_empty() { mux::tag(&pane, "mode", &mode); }
        if let Some((model, effort)) = &begins_on { crate::switching::begins(&pane, &s.agent, model, effort); }
        if let Some(project) = &self.koala_project {
            mux::tag(&pane, "koala_project", &project.to_string_lossy());
            crate::switching::names(&pane, &s.model, &s.effort, None);
        }
        if self.sessions {
            let claim = mux::pane_lock(&pane, "phone");
            mux::release(&pane);
            match (claim, mux::pid(&pane)) {
                (Ok(Some(lock)), Some(pid)) => {
                    self.phone_lease = Some(lock);
                    self.target.lock().unwrap().observing = Some((pid, crate::koala::identity(&pane, &s.agent, pid)));
                }
                _ => return self.note = "Could not open the new koala. Check the koala list.".into(),
            }
        }
        if let Some((_, note)) = &s.replaces && !note.is_empty() {
            let from = std::mem::replace(&mut self.agent, s.agent.clone());
            self.band(from, note);
        }
        if s.conv.is_none() && (s.replaces.is_some() || !self.before.is_empty()) {
            // (told before this was heard: all of its conversation is new)
            self.live_from = (!placed).then(|| now() - 2);
        }
        self.agent = s.agent;
        // started again on its conversation for another model
        let switched_on = s.conv.is_some();
        let switched = (s.conv.is_some() && s.replaces.is_some()).then(|| (s.model.clone(), s.effort.clone()));
        self.model = s.model;
        if !self.phone() { remember(&self.agent, &self.model); }
        self.effort = s.effort;
        self.skills = slash::skills(&self.agent, &self.root);
        self.note.clear();
        if let Some((model, effort)) = switched { self.is_on(model, (!effort.is_empty()).then_some(effort)); }
        self.retarget_with(pane.clone(), tmux::terminal(&pane));
        if let Some(c) = s.conv {
            // A resumed thread bypasses look(). Keep its title and turns out of other panes.
            mux::tag(&self.pane(), "conv", &c.id);
            // (it may end again)
            if let Some((_, Ok((model, effort)), alone)) = &woken { crate::switching::chosen(&pane, &self.agent, &c.id, model, effort, *alone); }
            let head = head(c, &[]);
            self.found(head);
        }
        // said once it shows no question (claude asks to trust a new folder first, codex to update itself):
        // its screen read now, not the last pane's state, so a question already there holds the words
        let told = placed && !switched_on;
        // at a screen mallee doesn't know nothing is typed, and nothing goes by itself once its box comes
        let unknown = !mux::tagged(&pane, mux::BOXLESS).is_empty() && !box_there(&self.agent, &tmux::screen(&pane, &self.agent));
        if unknown {
            (self.pending, self.hand_started) = (None, None);
            self.note = format!("{}{SHOWS_UNKNOWN}", self.agent);
            if s.words.is_some() && !told { let _ = self.tx.send(Msg::SendFailed(self.target().epoch, self.note.clone())); }
        }
        if let Some(words) = s.words.filter(|_| !told && !unknown) {
            if words != self.handed {
                self.pending = Some(words.clone());
            }
            let pane = self.pane();
            if let Some(a) = asks::on_pane(&pane, &self.agent, &mux::capture(&pane)).filter(|a| !a.options.is_empty()) {
                self.state.asks = Some(a);
                self.dirty = true;
            }
            self.first = Some(words);
            self.first_after = Some(Instant::now());
        }
        if let Some((_, Err(why), _)) = woken { self.refuse(why); }
    }

    /// The agent started here ahead of any message: it shows no conversation, and is closed for one taken up.
    pub fn is_warm(&self, p: &mux::Pane) -> bool {
        match &self.warm {
            Some(Warm::Ready(.., pane)) => *pane == p.id,
            // (its pane is told once it is ready: till then it is one of this mallee's that never was in hand)
            Some(Warm::Starting(agent, ..)) => p.agent == *agent && p.follower == std::process::id().to_string()
                && p.conversation().is_empty() && p.id != self.pane() && !self.left.contains(&p.id),
            None => false,
        }
    }

    /// Its agent was started by hand in a shell of the person's, whatever that session is called: never closed for another.
    fn own_shell(&self) -> bool {
        let t = self.target();
        t.terminal.is_some() || !t.pane.is_empty() && mux::alive(&t.pane) && mux::try_tagged(&t.pane, "started").is_ok_and(|mark| mark != "1")
    }

    /// Whether the first message waits for the agent started as mallee opened.
    pub fn warm_awaited(&self) -> bool {
        let (Some(Warm::Starting(a, m, e)), Some(s)) = (&self.warm, &self.starting) else { return false };
        (&s.agent, &s.model, &s.effort) == (a, m, e) && s.conv.is_none() && s.replaces.is_none()
    }

    /// The agent started as mallee opened is ready: taken where the first message waits for it,
    /// kept for it on the home, and closed where something else was started meanwhile.
    pub fn warmed(&mut self, result: Result<String, String>) {
        let waited = self.warm_awaited();
        let Some(Warm::Starting(a, m, e)) = self.warm.take() else {
            return if let Ok(pane) = result { mux::close(&pane) };
        };
        match result {
            // found by mallee's own look at its session meanwhile: it is the one in hand already
            Ok(pane) if pane == self.pane() => {}
            _ if waited => self.started(result),
            Ok(pane) if self.home() && self.starting.is_none() => self.warm = Some(Warm::Ready(a, m, e, pane)),
            Ok(pane) => mux::close(&pane),
            // not said: nothing was asked of it yet; the first message starts it as before
            Err(e) => log(format!("warm start failed: {e}")),
        }
    }
    /// The living agent started again on its conversation, by the record every mallee reads: ended in the middle, the two are still
    /// tied to each other, and a person chooses.
    fn starts_again(&mut self, conv: Conversation, model: &str, effort: &str) -> Result<(), NotSwitched> {
        let (t, tx) = (self.target(), self.tx.clone());
        let switch = crate::switching::Switch {
            id: sub::session_id().map_err(NotSwitched::Failed)?, pid: 0, conv: conv.id.clone(), model: model.into(), effort: effort.into(),
            was: (self.model.clone(), self.effort.clone()), at: crate::switching::At::Waits, why: None, put_away: false, fresh: false, browser: false, agent: String::new(),
        };
        self.switch_chosen = switch.id.clone();
        self.starting = Some(Starting { agent: self.agent.clone(), model: model.into(), effort: effort.into(), words: None, replaces: Some((t.pane.clone(), String::new())), conv: Some(conv.clone()) });
        self.hand_started = Some(Instant::now());
        thread::spawn(move || {
            let ended = crate::switching::choose(&t.pane, switch).map_err(|e| e.to_string()).and_then(|job| job.map_or(Ok(None), |job| job.run_on(conv)));
            let _ = tx.send(Msg::HandedOn(t.epoch, ended.map(|new| new.map(|new| (new, String::new())))));
        });
        Ok(())
    }

    /// The conversation goes over to the agent in hand with these words, by the way the browser takes: the old one lives till the
    /// new one has them.
    fn hand_on(&mut self, h: Hand, text: &str, pid: u32) {
        let t = self.target();
        let id = match sub::session_id() {
            Ok(id) => id,
            Err(e) => {
                self.hand_next = Some(h);
                let _ = self.tx.send(Msg::SendFailed(t.epoch, e));
                return;
            }
        };
        let over = crate::switching::Over {
            pane: t.pane.clone(), pid, conv: t.conversation.clone(), folder: self.root.to_string_lossy().into_owned(),
            project: self.koala_project.as_ref().map_or(String::new(), |p| p.to_string_lossy().into_owned()),
            from: t.agent.clone(), was: (h.was.1.clone(), h.was.2.clone()),
            agent: self.agent.clone(), model: self.model.clone(), effort: self.effort.clone(),
        };
        let said = h.turns.iter().any(|t| t.kind == "asked" || t.kind == "said");
        if let Some(band) = self.edit_before().iter_mut().rev().find(|t| t.kind == "switch") {
            band.note = if said { "context handed over".into() } else { String::new() };
        }
        self.switch_chosen = id.clone();
        self.pending = Some(text.to_string());
        self.note = format!("starting {}…", self.agent);
        self.hand_was = Some(h.was.clone());
        self.starting = Some(Starting {
            agent: self.agent.clone(), model: self.model.clone(), effort: self.effort.clone(), words: Some(text.to_string()),
            replaces: Some((t.pane.clone(), String::new())), conv: None,
        });
        (self.passing, self.hand_started) = (true, Some(Instant::now()));
        let (tx, text, pressed) = (self.tx.clone(), text.to_string(), self.said_at);
        thread::spawn(move || {
            let ended = crate::switching::hand_on(&id, &over, &text, h, pressed).map_err(|e| e.to_string()).and_then(|new| match new.unsaid {
                None => Ok(Some((new.pane, new.words))),
                Some((_, why, _)) => Err(why),
            });
            let _ = tx.send(Msg::HandedOn(t.epoch, ended));
        });
    }

    /// What was said after a switch: the conversation written out, the agent
    /// started, and the two said to it as one message.
    pub fn hand_now(&mut self, h: Hand, text: &str) {
        let last = self.last_model_for(&self.agent);
        let current = (self.agent == h.was.0).then_some(h.was.1.as_str());
        match crate::models::may_start_session(&self.agents, &self.agent, &self.model, &self.effort, current, last.as_deref()) {
            Ok(started) => {
                if !started.model.is_empty() {
                    self.model = started.model;
                }
            }
            Err(e) => {
                let msg = e.to_string();
                self.hand_next = Some(h);
                self.note = msg.clone();
                let _ = self.tx.send(Msg::SendFailed(self.target().epoch, msg));
                return;
            }
        }
        self.said_at = self.pressed_at();
        self.hand_began = Some(self.said_at);
        // (one the browser hands over: its own switch stands there, and it was looked at under that)
        // (gone with its tmux, no switch stands on it. Its program ended, one can: the new agent may be hidden)
        let goes = || if !self.made_for.is_empty() { Ok(()) } else { (if mux::there(&self.pane()) { crate::switching::may_type(&self.pane(), None) } else { Ok(()) }).and_then(|()| sub::closable_now(&self.pane(), None).map_err(|e| e.to_string())) };
        if !h.fork && !self.home() && let Err(e) = goes() {
            // still to be handed over, as below
            self.hand_next = Some(h);
            let _ = self.tx.send(Msg::SendFailed(self.target().epoch, e));
            return;
        }
        if !h.fork && !self.home() && self.made_for.is_empty() && mux::alive(&self.pane()) && let Some(pid) = mux::pid(&self.pane()) {
            return self.hand_on(h, text, pid);
        }
        let root = self.root.to_string_lossy().to_string();
        let said = h.turns.iter().any(|t| t.kind == "asked" || t.kind == "said");
        let words = if said {
            match handoff::write(&handoff::dir(&root), &h.from, &h.id, &root, &h.turns) {
                Ok((file, told)) => {
                    // a recap over it, written meanwhile; what is handed over waits for it
                    self.recapping = true;
                    let (prompt, tx) = (recap::transcript(&h.from, &h.turns), self.tx.clone());
                    thread::spawn(move || {
                        if let Some(r) = recap::write_text(recap::Kind::Handoff, prompt) {
                            let _ = handoff::add_recap(&file, &r);
                        }
                        let _ = tx.send(Msg::Recapped);
                    });
                    format!("{told}{}{text}", handoff::SAID)
                }
                Err(e) => {
                    // still to be handed over: the words come back, and go with it when said again
                    self.hand_next = Some(h);
                    let _ = self.tx.send(Msg::SendFailed(self.target().epoch, e));
                    return;
                }
            }
        } else {
            text.to_string()
        };
        if said {
            self.handed = words.clone();
        }
        if let Some(band) = self.edit_before().iter_mut().rev().find(|t| t.kind == "switch") {
            band.note = match (said, h.fork) {
                (true, true) => "forked with its context".into(),
                (true, false) => "context handed over".into(),
                (false, _) => String::new(),
            };
        }
        self.pending = Some(text.to_string());
        self.note = format!("starting {}…", self.agent);
        // it may do no more than the one before, as that is now
        let may = if self.home() && !said { "" } else { self.may(&h.from) };
        self.hand_was = Some(h.was.clone());
        let (argv, mode) = agents::held_to(&self.agent, may, &self.model, agents::argv(&self.agent, &self.model, &self.effort, &[]));
        if self.agent == "opencode" && matches!(mode, "ask" | "plan")
            && let Err(e) = agents::opencode_ask_allowed(&self.root, &[])
        {
            self.pending = None;
            self.hand_next = Some(h);
            self.hand_was = None;
            let _ = self.tx.send(Msg::SendFailed(self.target().epoch, e));
            return;
        }
        self.mode_next = mode.into();
        self.launch_next(Starting {
            agent: self.agent.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            words: Some(words),
            replaces: (!h.fork && !self.home()).then(|| (self.pane(), String::new())),
            conv: None,
        }, argv, None);
    }
}

/// Effective effort after picking or switching a model: for `agy`, when no effort was named,
/// keep the id's own ending rather than carrying an older effort beside it.
pub fn switch_effort_now(agent: &str, model: &str, effort: Option<&str>, current_effort: &str) -> String {
    if agent == "agy" && let Some((_, level)) = agents::split_agy_effort(model) {
        return effort.filter(|e| !e.is_empty()).unwrap_or(level).into();
    }
    effort.unwrap_or(current_effort).into()
}

/// A row of the agents column (⌃S, design SA2): an agent of this place (its tab), or a subagent the
/// agent shown sent (its call's id).
pub enum SubRow {
    Tab(usize),
    Sub(String),
}

/// What the main agent of a platform is told when it starts: to run the project's agents with mallee's own subs.
pub const BRIEF: &str = "You are the main agent of this project's coding agents, run through mallee. \
When asked to start, steer or check on other agents, do it with mallee sub: `mallee sub start <agent> [--name <name>] --worktree <branch> <task>` starts one \
in a worktree of its own, `mallee sub ask <name> <words>` tells one more, `mallee sub wait <name>` waits for its reply, `mallee sub read <name>` reads it, \
`mallee sub list` says who works and who asks, `mallee sub stop <name>` ends one. Pane IDs from `mallee sub list --json` also work. `mallee sub` prints every command: read it before the first such task. \
Never push, and never remove a worktree unasked.";

/// A screen line that reports an error: "error" as a word of its own (not ServerError, not
/// on_error), said as the line's start or followed by a colon; code on the screen is not one.
/// A line the screen wrapped, with the lines it went on onto (up to a blank one or a box's edge).
fn unwrapped(lines: &[&str]) -> String {
    let mut out = lines[0].to_string();
    for l in &lines[1..] {
        if l.is_empty() || l.starts_with(['─', '│', '╭', '╰', '>', '❯']) || out.ends_with(['.', '!']) {
            break;
        }
        out.push(' ');
        out.push_str(l);
    }
    out
}

/// Text cut to its whole sentences within `n` characters (its first, cut, when that alone is longer).
fn sentences(t: &str, n: usize) -> String {
    let head: String = t.chars().take(n).collect();
    if head.len() == t.len() {
        return head;
    }
    match head.rfind(". ") {
        Some(i) => head[..=i].to_string(),
        None => format!("{head}…"),
    }
}

pub fn says_error(line: &str) -> bool {
    let l = line.to_lowercase();
    l.match_indices("error").any(|(i, _)| {
        let before = l[..i].chars().next_back();
        let after = l[i + 5..].chars().next();
        let word = !before.is_some_and(|c| c.is_alphanumeric() || c == '_') && !after.is_some_and(|c| c.is_alphanumeric() || c == '_');
        word && (l[..i].trim().is_empty() || after == Some(':'))
    })
}

/// A model as a person says it: claude-haiku-5-5 is haiku 5.5,
/// anthropic/claude-sonnet-5 is sonnet 5, gpt-6-luna stays gpt-6-luna.
pub fn model_name(m: &str) -> String {
    let m = m.rsplit('/').next().unwrap_or(m);
    let m = m.strip_prefix("claude-").unwrap_or(m);
    let mut parts: Vec<&str> = m.split('-').collect();
    let nums: Vec<&str> = parts.iter().rev().take_while(|p| p.chars().all(|c| c.is_ascii_digit())).copied().collect();
    if nums.is_empty() || nums.len() == parts.len() {
        return m.to_string();
    }
    parts.truncate(parts.len() - nums.len());
    let version: Vec<&str> = nums.into_iter().rev().collect();
    format!("{} {}", parts.join("-"), version.join("."))
}

/// Whether a path in words that came from the browser or a phone is of a file added there, which mallee names. Only such
/// a picture is pasted by itself: a path somebody typed stays in the words, for the page knows its own message again by
/// them, and would offer to send it a second time.
fn added_file(files: &std::path::Path, path: &str) -> bool { std::path::Path::new(path).parent() == Some(files) }

/// What says that a switch is done takes the place of the line that refused an Enter pressed while it went on: it says so
/// too, or those words look sent.
fn still_unsent(said: String, refused: Option<&(String, Instant)>) -> String {
    match refused {
        Some((why, at)) if why.contains(crate::switching::GOING) && at.elapsed() < Duration::from_secs(5) => format!("{said} · not sent: press Enter again"),
        _ => said,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn project_reads_share_account_scans_after_the_first_delivery() {
        let folders = ["first", "both", "copy", "alias", "empty", "last"].map(String::from);
        let scans = Mutex::new(Vec::new());
        let mut results = Vec::new();
        let roots = |f: &str| match f {
            "both" => vec!["/a".into(), "/b".into()],
            "copy" => vec!["/b".into()],
            "alias" => vec!["/b/".into()],
            _ => vec![f.to_owned()],
        };
        let panes = |f: &str, _: &[String]| if f == "copy" {
            vec![mux::Pane { id: "%7".into(), agent: "codex".into(), agent_session: "0".into(), session: tmux::session("/b"), ..Default::default() }]
        } else if f == "both" {
            let shell = crate::terminal_link::Shell { wt: "/b".into(), agent: "codex".into(), title: "same".into(), ..Default::default() };
            vec![mux::Pane { id: "%8".into(), agent: "codex".into(), terminal: Some(shell), session: tmux::session("/b"), ..Default::default() }]
        } else { vec![] };
        let read = |agent: &'static str, paths: &[String]| {
            scans.lock().unwrap().push((agent, paths.to_vec()));
            let row = |cwd: &str, i: usize| Conversation {
                agent, cwd: cwd.into(), id: i.to_string(), active: 100 - i as i64,
                asked: if i == 0 || i == A_FOLDER { "same".into() } else { String::new() }, ..Default::default()
            };
            match agent {
                "codex" => (0..=A_FOLDER).map(|i| row("/b", i)).chain([row("/a", 1), row("/b/", 2)])
                    .filter(|c| paths.contains(&c.cwd)).collect(),
                "pi" if paths.len() == 2 => vec![row("/a", 0)],
                _ => vec![],
            }
        };
        // Original project_heads: one list_all per project, then match panes and trim.
        let before: Vec<_> = folders.iter().map(|folder| {
            let paths = roots(folder);
            let mut rows: Vec<_> = readers::AGENTS.iter().flat_map(|&agent| read(agent, &paths)).collect();
            rows.sort_by(|a, b| b.active.cmp(&a.active));
            list_heads(rows, panes(folder, &paths))
        }).collect();
        assert_eq!(std::mem::take(&mut *scans.lock().unwrap()).len(), folders.len() * readers::AGENTS.len());
        load_projects(&folders, roots, panes, read, |f, heads| {
            assert_eq!(f, folders[results.len()]);
            let key = |h: &ConversationHead| (h.conv.clone(), h.pane.clone());
            assert!(heads.iter().map(key).eq(before[results.len()].iter().map(key)));
            if results.is_empty() { assert_eq!(scans.lock().unwrap().len(), readers::AGENTS.len()); }
            results.push(heads);
            true
        });
        let scans = scans.into_inner().unwrap();
        for &agent in readers::AGENTS {
            let calls: Vec<_> = scans.iter().filter(|(a, _)| *a == agent).map(|(_, paths)| paths.clone()).collect();
            if matches!(agent, "codex" | "agy") {
                assert_eq!(calls.len(), 3);
                assert_eq!(calls[1], ["/a", "/b", "/b/", "empty"]);
                assert_eq!(calls[2], ["last"]);
            } else {
                assert_eq!(calls, folders.iter().map(|f| roots(f)).collect::<Vec<_>>());
            }
        }
        assert_eq!(results.iter().map(Vec::len).collect::<Vec<_>>(), [0, A_FOLDER + 2, A_FOLDER, 1, 0, 0]);
        assert_eq!(results[1][0].agent, "codex");
        assert_eq!(results[1][1].agent, "pi");
        assert!(!results[1][0].running);
        assert_eq!(results[2][0].pane, "%7");
        assert_eq!(results[2].last().unwrap().id, (A_FOLDER - 1).to_string());
    }

    #[test]
    fn cancelled_project_load_never_opens_the_next_batch() {
        let folders = ["first", "stop", "b", "c", "d", "later"].map(String::from);
        let mut sent = Vec::new();
        load_projects(&folders, |f| {
            assert_ne!(f, "later");
            vec![f.to_owned()]
        }, |f, _| {
            assert!(matches!(f, "first" | "stop"));
            vec![]
        }, |_, _| vec![], |f, _| {
            sent.push(f.to_owned());
            f != "stop"
        });
        assert_eq!(sent, ["first", "stop"]);
    }

    #[test]
    fn claude_confirms_only_the_selected_session_model() {
        let screen = "──────────\n  Switch model?\n  Your next response will be slower and use more tokens\n\n  This conversation is cached for the current model. Switching to Haiku 5.5 means the full history gets re-read.\n\n  ❯ 1. Yes, switch to Haiku 5.5\n    2. No, go back\n\n  enter to confirm · esc to cancel";
        let mut a = super::asks::on_screen("claude", screen).unwrap();
        assert!(super::asks_to_switch(&a, "haiku"));
        assert!(!super::asks_to_switch(&a, "opus"));
        a.text = "Trust this folder?".into();
        assert!(!super::asks_to_switch(&a, "haiku"));
    }

    #[test]
    fn claude_picker_requires_the_session_key_and_a_unique_model() {
        use super::claude_picker;
        let screen = "Select model
  1. Default (recommended) Sonnet
❯ 2. Opus 5.6 ✔
  4. Sonnet 5.6
↑/↓ to navigate · s to use this session only · enter to save · esc to cancel";
        assert_eq!(claude_picker(screen, "sonnet"), Some((2, 4)));
        assert_eq!(claude_picker(screen, "haiku"), None);
        assert_eq!(claude_picker(&screen.replace("s to use", "x to use"), "sonnet"), None);
        assert_eq!(claude_picker(&screen.replace("Default", "Sonnet"), "sonnet"), None);
        assert_eq!(claude_picker(&format!("{screen}\nAllow this command?"), "sonnet"), None);
    }

    #[test]
    fn a_switch_done_still_says_that_the_enter_before_it_sent_nothing() {
        let said = |why: &str| super::still_unsent("claude is on haiku".into(), Some(&(why.into(), std::time::Instant::now())));
        assert_eq!(said(crate::switching::GOING), "claude is on haiku · not sent: press Enter again");
        assert_eq!(said("The agent asks something now."), "claude is on haiku");
        assert_eq!(super::still_unsent("claude is on haiku".into(), None), "claude is on haiku");
    }

    #[test]
    fn of_words_from_the_browser_only_an_added_picture_is_pasted_by_itself() {
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("web-files");
        std::fs::create_dir(&files).unwrap();
        let (typed, added) = (dir.path().join("bed.png"), files.join("0123456789ab.png"));
        for p in [&typed, &added] { std::fs::write(p, "x").unwrap(); }
        let (typed, added) = (typed.display(), added.to_string_lossy().into_owned());
        let pasted = std::cell::RefCell::new(Vec::new());
        let told = mallee_mux::tmux::paste_images(&format!("Look at {typed} before noon {added}"), |p| super::added_file(&files, p), |p, _| { pasted.borrow_mut().push(p.to_owned()); Ok(()) }, || Ok(()));
        assert_eq!(told, Ok((format!("Look at {typed} before noon"), 1)));
        assert_eq!(*pasted.borrow(), [added]);
    }

    #[test]
    fn what_was_said_is_shown_before_there_is_a_transcript() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = super::Session::new("/x".into(), "grok".into(), Default::default(), tx, rx);
        let turn = |n, kind: &str, text: &str| super::Turn { n, kind: kind.into(), text: text.into(), ..Default::default() };
        let e = s.target().epoch;
        let shown = |s: &super::Session| s.live.values().map(|t| t.text.clone()).collect::<Vec<_>>();
        let mut told = Vec::new();
        s.take_with_changes(super::Msg::Unwritten(e, vec![turn(0, "asked", "count the apples")]), |n, _| told.push(n));
        assert_eq!((shown(&s), told), (vec!["count the apples".to_string()], vec![0]), "`mallee web` is told what changed, and nothing else");
        s.take(super::Msg::Unwritten(e, vec![turn(0, "asked", "count the apples"), turn(1, "said", "Three.")]));
        assert_eq!(shown(&s), ["count the apples", "Three."]);
        // its transcript has the say from then on
        s.take(super::Msg::Turns(e, vec![turn(7, "asked", "count the apples")]));
        assert_eq!(shown(&s), ["count the apples"]);
        assert_eq!(s.live.keys().copied().collect::<Vec<_>>(), [7]);
        s.take(super::Msg::Unwritten(e, vec![turn(0, "asked", "count the apples")]));
        assert_eq!(s.live.keys().copied().collect::<Vec<_>>(), [7]);
    }

    #[test]
    fn an_idle_codex_reports_model_and_effort_without_waiting_for_output() {
        let (pane, dir) = crate::wired::fresh().unwrap();
        std::fs::write(dir.join("wire"), "codex").unwrap();
        std::fs::write(dir.join("mode"), "").unwrap();
        std::fs::write(dir.join("out.jsonl"), concat!(
            "{\"id\":\"open-1\",\"result\":{\"model\":\"old\",\"thread\":{\"id\":\"shop\"},\"approvalPolicy\":\"on-request\",\"approvalsReviewer\":\"user\",\"sandbox\":{\"type\":\"workspaceWrite\"}}}\n",
            "{\"id\":\"models-1\",\"result\":{\"data\":[{\"model\":\"new\",\"supportedReasoningEfforts\":[{\"reasoningEffort\":\"low\"}]}]}}\n"
        )).unwrap();
        let t = super::Target { pane: pane.clone(), agent: "codex".into(), epoch: 1, ..Default::default() };
        let target = std::sync::Mutex::new(t.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| super::wired_screen(&target, &t, &tx));
            let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
            let mut received = std::iter::from_fn(|| rx.recv_timeout(until.checked_duration_since(std::time::Instant::now())?).ok());
            let opened = received.any(|m| matches!(m, super::Msg::Model(1, ref model, _) if model == "old"));
            let default = received.any(|m| matches!(m, super::Msg::State(1, ref state) if state.mode == "edits"));
            let kept = mallee_driver::wire::at(&dir).mode(&dir);
            let switched = crate::wired::set_model(&pane, "new", "low");
            let planned = crate::wired::set_mode(&pane, "plan");
            let shown = received.any(|m| matches!(m, super::Msg::Switched(1, ref model, Some(ref level)) if model == "new" && level == "low"));
            let plan = received.any(|m| matches!(m, super::Msg::State(1, ref state) if state.mode == "plan"));
            target.lock().unwrap().epoch = 2;
            assert!(opened && switched.is_ok() && shown);
            assert_eq!(kept.unwrap(), "", "account defaults are still inherited as defaults");
            assert!(default && planned.is_ok() && plan);
        });
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_thread_with_no_terminal_shows_the_model_its_agent_last_confirmed() {
        let (pane, dir) = crate::wired::fresh().unwrap();
        let options = |model: &str, mode: &str| serde_json::json!({"configOptions": [
            {"id": "model", "category": "model", "type": "select", "name": "Model", "currentValue": model, "options": [{"value": "a", "name": "A"}, {"value": "b", "name": "B"}]},
            {"id": "mode", "category": "mode", "currentValue": mode, "options": [{"value":"default"}, {"value":"plan"}]}
        ]});
        std::fs::write(dir.join("wire"), "acp").unwrap();
        std::fs::write(dir.join("session"), "shop").unwrap();
        std::fs::write(dir.join("session.json"), options("a", "default").to_string()).unwrap();
        let mut window = crate::places::Window { pane: pane.clone(), agent: "grok".into(), ..Default::default() };
        super::InboxPreview::read(&mut window);
        assert!(window.inbox.is_some(), "protocol threads have no screen to capture");
        let t = super::Target { pane, epoch: 1, ..Default::default() };
        let (target, (tx, rx)) = (std::sync::Arc::new(std::sync::Mutex::new(t.clone())), std::sync::mpsc::channel());
        let (held, its) = (target.clone(), t.clone());
        let looks = std::thread::spawn(move || super::wired_screen(&held, &its, &tx));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut received = std::iter::from_fn(|| rx.recv_timeout(until.checked_duration_since(std::time::Instant::now())?).ok());
        let opening = received.any(|m| matches!(m, super::Msg::State(_, ref state) if state.mode == "default"));
        let mut update = options("b", "plan");
        update["sessionUpdate"] = "config_option_update".into();
        let ours = serde_json::json!({"method": "session/update", "params": {"sessionId": "shop", "update": update}});
        let other = serde_json::json!({"method": "session/update", "params": {"sessionId": "other", "update": {"sessionUpdate":"current_mode_update","currentModeId":"auto"}}});
        std::fs::write(dir.join("out.jsonl"), format!("{ours}\n{other}\n")).unwrap();
        let heard = received.any(|m| matches!(m, super::Msg::Model(_, ref model, _) if model == "b"));
        let plan = received.any(|m| matches!(m, super::Msg::State(_, ref state) if state.mode == "plan"));
        target.lock().unwrap().epoch = 2;
        let _ = looks.join();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(opening && heard && plan);
    }

    #[test]
    fn words_held_for_an_agent_that_starts_are_there_to_take_back_until_they_go() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = super::Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        assert!(!s.holds_words());
        s.first = Some("one".into());
        assert!(s.holds_words());
        s.state.sign_in = true;
        assert!(!s.holds_words(), "Esc is what it asks there");
        s.state.sign_in = false;
        assert!(s.withdraw_prompt() && !s.holds_words());
    }

    #[test]
    fn a_request_is_told_once_it_stood_still_and_a_redraw_begins_again() {
        let (tx, rx) = std::sync::mpsc::channel();
        let s = Session::new("/x".into(), "opencode".into(), Default::default(), tx, rx);
        let told = |id: &str| s.rested(Some(id.into()), &types::Asks::default());
        assert!(told("a").is_none() && s.rests().is_some());
        thread::sleep(RESTS);
        assert!(told("b").is_none(), "it was drawn again");
        thread::sleep(RESTS);
        assert_eq!(told("b").as_deref(), Some("b"));
        assert!(s.rests().is_none() && told("b").is_some(), "nothing more to wait for");
        assert!(told("c").is_none() && s.rested(None, &types::Asks::default()).is_none() && s.rests().is_none(), "its question is gone");
    }

    #[test]
    fn only_a_menu_that_says_so_closes_with_esc() {
        assert!(closes_with_esc("  ❯ Manage permissions\n    Turn off\n\n  ↑/↓ to navigate · enter to select · Esc to close\n\n"));
        assert!(!closes_with_esc("  ❯ 1. Yes\n    2. No\n  Esc to cancel"));
        assert!(!closes_with_esc("press esc to close it\none\ntwo\nthree\n● Working… (esc to interrupt)"));
    }

    use super::*;

    #[test]
    fn what_is_on_its_way_from_here_is_unfinished_and_a_turn_is_not() {
        let new = || { let (tx, rx) = std::sync::mpsc::channel(); Session::new("/x".into(), "claude".into(), Default::default(), tx, rx) };
        assert!(!new().unfinished());
        let tab = |state| sub::Tab { state, ..Default::default() };
        let each: [(&str, fn(&mut Session), bool); 9] = [
            ("an agent starting", |s| s.starting = Some(Starting { agent: "claude".into(), model: String::new(), effort: String::new(), words: None, replaces: None, conv: None }), true),
            ("one warming up", |s| s.warm = Some(Warm::Starting(String::new(), String::new(), String::new())), true),
            ("words not yet in the thread", |s| s.pending = Some("hi".into()), true),
            ("a first task", |s| s.first = Some("hi".into()), true),
            ("a queued message", |s| s.queue.push("hi".to_string().into()), true),
            ("a recap", |s| s.recapping = true, true),
            ("a sub's news", |s| s.sub_news.push(Default::default()), true),
            ("one warmed up", |s| s.warm = Some(Warm::Ready(String::new(), String::new(), String::new(), String::new())), false),
            ("nothing", |_| {}, false),
        ];
        for (what, with, unfinished) in each {
            let mut s = new();
            with(&mut s);
            assert_eq!(s.unfinished(), unfinished, "{what}");
        }
        let mut s = new();
        s.tabs = vec![tab("working"), tab("resting")];
        assert!(!s.unfinished(), "the main agent's own turn goes on without mallee");
        s.tabs[1].state = "working";
        assert!(s.unfinished(), "a sub at work reports here");
    }

    #[test]
    fn a_recovered_turn_clears_only_its_own_failure_note() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "codex".into(), Default::default(), tx, rx);
        let failed = || super::WindowState { closed: "It failed: Codex workspace unavailable".into(), ..Default::default() };
        s.see(failed());
        assert_eq!(s.note, failed().closed);
        s.see(Default::default());
        assert!(s.note.is_empty());
        s.see(failed());
        s.note = "Draft saved".into();
        s.see(Default::default());
        assert_eq!(s.note, "Draft saved");
    }

    #[test]
    fn a_message_typed_as_a_phone_goes_home_is_counted_once() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        s.plan_replies = 1;
        s.phone_home();
        assert!(s.sending());
        s.take(Msg::PlanReplied);
        assert!(!s.sending());
    }

    #[test]
    fn koala_carries_the_project_as_a_single_argument_on_launch_and_resume() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/agent".into(), "claude".into(), Default::default(), tx, rx);
        let plain = s.start_argv();
        s.koala_project = Some("/tmp/a folder with 'quotes'".into());
        let start = s.start_argv();
        assert_eq!(start[..2], ["env", "MALLEE_KOALA_PROJECT=/tmp/a folder with 'quotes'"]);
        assert_eq!(start[2..], plain);
        assert_eq!(s.in_project(vec!["resume".into()])[..2], start[..2]);
    }

    #[test]
    fn the_agents_name_for_the_conversation_is_kept_and_a_stale_one_is_not() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        let e = s.target().epoch;
        s.take(Msg::Named(e + 1, "an old thread".into()));
        assert_eq!(s.named, "");
        s.take(Msg::Named(e, "Mallee issue #11".into()));
        assert_eq!(s.named, "Mallee issue #11");
    }

    #[test]
    fn a_turn_its_file_says_was_refused_at_a_limit_is_not_at_work() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "codex".into(), Default::default(), tx, rx);
        let e = s.target().epoch;
        let read = |s: &mut Session| { s.take(Msg::Pane(e, "busy".into(), String::new())); s.busy };
        // refused before anyone looked: its first look at the file says so, its pane only then that it is busy
        let refused = |at| Some((at, "limit reached: goes on 16:59".to_string()));
        s.take(Msg::Refused(e + 1, refused(7)));
        assert!(read(&mut s) && read(&mut s), "another thread's");
        s.take(Msg::Refused(e, refused(7)));
        assert!(read(&mut s), "a turn just begun, its file not written yet");
        s.take(Msg::Refused(e, None));
        assert!(read(&mut s) && read(&mut s));
        s.take(Msg::Refused(e, refused(9)));
        // its screen goes on saying "Working"
        s.state.working = true;
        assert!(read(&mut s) && !read(&mut s));
        assert_eq!((s.hook.as_str(), s.at_limit()), ("failed", Some("limit reached: goes on 16:59")));
        // (agy: by its screen alone, for as long as it stands there)
        (s.limit, s.state.limit) = (None, Some("at its limit until Sun 18:40".into()));
        assert_eq!(s.at_limit(), Some("at its limit until Sun 18:40"));
        s.state.limit = None;
        assert_eq!(s.at_limit(), None);
        s.take(Msg::Refused(e, None));
        assert!(read(&mut s), "another turn");
    }

    #[test]
    fn a_long_transcript_read_from_its_end_takes_each_part_before_beneath_it() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        let e = s.target().epoch;
        let top = readers::FROM_END + 1;
        let turn = |n: u64| Turn { n, kind: "said".into(), text: format!("t{n}"), ..Default::default() };
        s.take(Msg::Earlier(e, vec![], Some(900)));
        s.take(Msg::Turns(e, (top..top + 3).map(turn).collect()));
        assert!(s.more_before());
        assert_eq!(s.unread, Some((900, top)), "the end's first turn: the next part goes beneath it");
        s.take(Msg::Earlier(e, (top - 2..top).map(turn).collect(), Some(400)));
        assert_eq!(s.unread, Some((400, top - 2)));
        s.take(Msg::Earlier(e, vec![], Some(100)));
        assert_eq!(s.unread, Some((100, top - 2)), "a part with no turns in it: still beneath the last");
        s.take(Msg::Earlier(e, vec![turn(top - 3)], None));
        assert!(!s.more_before(), "read from its start");
        assert_eq!(s.live.values().map(|t| t.text.clone()).collect::<Vec<_>>(), (top - 3..top + 3).map(|n| format!("t{n}")).collect::<Vec<_>>());
    }

    #[test]
    fn tool_calls_far_behind_are_compressed_and_come_back_as_they_were() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        let e = s.target().epoch;
        let turn = |n: u64| {
            let kind = if n % 3 == 0 { "said" } else { "tool" };
            Turn { n, kind: kind.into(), text: format!("t{n}"), note: "x".repeat(n as usize % 50), usage: (n % 7 == 0).then(Default::default), ..Default::default() }
        };
        s.take(Msg::Turns(e, (1..=100).map(turn).collect()));
        s.fit(600);
        assert_eq!(s.frozen(), 0, "a short one: nothing to compress");
        let all: Vec<Turn> = (1..=4000).map(turn).collect();
        s.take(Msg::Turns(e, all.clone()));
        s.fit(600);
        assert!(s.frozen() >= 1024, "{} compressed", s.frozen());
        assert!((2800..=4000).all(|n| s.live.contains_key(&n)), "what is laid out and some stays whole");
        assert!(s.live.values().filter(|t| t.n < 1000).all(|t| t.kind == "said"), "every turn but a call stays whole");
        s.fit(3000);
        assert!(s.frozen() < 1024 && (1000..=4000).all(|n| s.live.contains_key(&n)), "read up to: let out");
        s.fit(600);
        // a call come again among the compressed ones: all let out, the newer kept
        s.take(Msg::Turns(e, vec![Turn { text: "again".into(), ..turn(5) }]));
        assert_eq!((s.frozen(), s.live[&5].text.as_str()), (0, "again"));
        s.fit(600);
        s.thaw();
        let back: Vec<Turn> = s.live.values().map(|t| (**t).clone()).collect();
        assert_eq!(back.len(), 4000);
        assert!(back.iter().zip(&all).all(|(a, b)| a == b || a.n == 5), "whole again, as they were");
        s.clear_turns();
        assert_eq!((s.live.len(), s.frozen()), (0, 0));
    }

    #[test]
    fn pending_helpers_keep_their_wait_through_redraws_only() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "grok".into(), Default::default(), tx, rx);
        s.busy = true;
        let asking = |pane: &str, request: &str, selected| sub::Tab {
            pane: pane.into(), agent: "grok".into(), state: "asks",
            question: Some(sub::Question { request: Some(request.into()), custom: false,
                asks: types::Asks { text: "Allow?".into(), selected, ..Default::default() } }),
            ..Default::default()
        };
        s.take(Msg::Tabs(vec![asking("a", "1", 0), asking("b", "2", 0)], vec![]));
        let start = Instant::now() - Duration::from_secs(60);
        assert_eq!(s.sub_waits.len(), 2);
        s.sub_waits.values_mut().for_each(|at| *at = start);
        s.take(Msg::Tabs(vec![asking("a", "1", 1), asking("b", "3", 0)], vec![]));
        assert_eq!(s.sub_waits["a"], start);
        assert!(s.sub_waits["b"] > start);
        s.take(Msg::Tabs(vec![asking("b", "3", 0)], vec![]));
        assert!(!s.sub_waits.contains_key("a"));
    }

    #[test]
    fn a_screen_pane_or_tabs_saying_nothing_new_lay_nothing_out_again() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        let e = s.target().epoch;
        s.take(Msg::Pane(e, "done".into(), "t".into()));
        s.take(Msg::State(e, WindowState::default()));
        s.dirty = false;
        s.take(Msg::Pane(e, "done".into(), "t".into()));
        s.take(Msg::State(e, WindowState::default()));
        s.take(Msg::Tabs(Vec::new(), Vec::new()));
        assert!(!s.dirty);
        s.take(Msg::State(e, WindowState { mode: "plan".into(), ..Default::default() }));
        assert!(s.dirty, "a screen that says something new");
    }

    #[test]
    fn what_could_not_be_sent_comes_back_to_who_holds_it() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        let at = s.target().epoch;
        s.queue = vec!["after it".to_string().into()];
        // its pane ends before the send is refused
        s.take(Msg::Ended(at, String::new(), None));
        s.take(Msg::Unsent(at, 0, Held::Queued("queued".to_string().into(), "queued".into(), false), "mini is offline.".into()));
        s.take(Msg::Unsent(at, 0, Held::News(vec![("%1".into(), "k".into(), "news".into())]), "mini is offline.".into()));
        s.take(Msg::Unsent(at, 0, Held::First("for that pane".into()), "mini is offline.".into()));
        assert_eq!((s.queue.len(), s.queue[0].words.as_str(), s.sub_news.len(), s.first.as_ref()), (2, "queued", 1, None));
        // what you sent since stays on its way
        s.record_send("sent since", None, false);
        s.take(Msg::Unsent(s.target().epoch, s.sends - 1, Held::Queued("before it".to_string().into(), "before it".into(), false), "mini is offline.".into()));
        assert_eq!((s.pending.as_deref(), s.awaiting, s.queue[0].words.as_str()), (Some("sent since"), true, "before it"));
        // and an answer since does not keep them shown as on theirs
        s.record_send("before it", None, false);
        s.record_send("1", Some(1), false);
        s.take(Msg::Unsent(s.target().epoch, s.sends - 1, Held::Queued("before it".to_string().into(), "before it".into(), false), "mini is offline.".into()));
        assert_eq!((s.pending.as_deref(), s.awaiting), (None, true));
        // one that asked for a plan comes back as it was written, and asks for it again
        let mut pi = Session::new("/x".into(), "pi".into(), Default::default(), s.tx.clone(), std::sync::mpsc::channel().1);
        pi.record_send("add retries, as a plan", None, false);
        // even when you sent an ordinary message meanwhile
        let plain = pi.planned("thanks".into());
        assert_eq!(plain, "thanks");
        pi.take(Msg::Unsent(pi.target().epoch, pi.sends, Held::Queued("add retries".to_string().into(), "add retries, as a plan".into(), true), "mini is offline.".into()));
        assert_eq!((pi.queue[0].words.as_str(), pi.pending.as_ref(), pi.plan_next), ("add retries", None, true));
        // a phone holds nothing here: it is told, and keeps its words
        let (tx, rx) = std::sync::mpsc::channel();
        let target = Arc::new(Mutex::new(Target { pane: "%none".into(), agent: "claude".into(), ..Default::default() }));
        let mut s = Session::new("/x".into(), "claude".into(), target, tx, rx);
        (s.preview, s.koala_project) = (false, Some("/x".into()));
        assert!(s.phone());
        (s.first, s.first_after) = (Some("from a phone".into()), Some(Instant::now()));
        s.see(WindowState::default());
        assert!(matches!(s.rx.recv_timeout(Duration::from_secs(20)), Ok(Msg::SendFailed(..))));
    }

    #[test]
    fn that_it_needs_a_sign_in_is_said_only_until_somebody_did() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        s.see(WindowState { sign_in: true, ..Default::default() });
        assert!(s.note.starts_with("claude needs you to sign in"), "{}", s.note);
        s.see(WindowState::default());
        assert_eq!(s.note, "");
        // what was said since stays
        s.see(WindowState { sign_in: true, ..Default::default() });
        s.note = "mini is offline.".into();
        s.see(WindowState::default());
        assert_eq!(s.note, "mini is offline.");
    }

    #[test]
    fn a_held_prompt_cannot_follow_a_dead_pane_to_its_replacement() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        s.first = Some("only for this terminal".into());
        s.pending = s.first.clone();
        s.first_after = Some(Instant::now());
        s.take(Msg::Ended(s.target().epoch, String::new(), None));
        assert!(s.pending.is_none() && s.first.is_none() && s.first_after.is_none());
        assert!(s.note.contains("goes on"));
    }

    #[test]
    fn a_half_drawn_screen_is_looked_at_again() {
        let left = std::cell::RefCell::new(vec!["whole", "half", ""]);
        assert_eq!(settled(|| left.borrow_mut().pop().unwrap().into(), |s| s == "whole"), "whole");
        assert_eq!(settled(|| "draft".into(), |s| s.is_empty()), "draft");
    }

    #[test]
    fn claude_stopped_says_so_just_above_its_prompt() {
        let rule = "─".repeat(40);
        let stopped = format!("❯ run the bash command: sleep 45\n  ⎿  $ sleep 45\n  ⎿  Interrupted · What should Claude do instead?\n{rule}\n❯ \n{rule}\n  ⏵⏵ auto mode on (shift+tab to cycle)\n");
        assert!(claude_interrupted(&stopped) && stopped_short("claude", &stopped) && !stopped_short("codex", &stopped));
        let asked = format!("{stopped}\n Bash command\n\n   rm -rf build\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n");
        assert!(!stopped_short("claude", &asked) && !stopped_short("claude", ""));
        let asked_again = format!("  ⎿  Interrupted · What should Claude do instead?\n\n❯ go on\n\n✻ Thinking…\n{rule}\n❯ \n{rule}\n  ? for shortcuts\n");
        assert!(!claude_interrupted(&asked_again), "an interruption before the last turn: not this one's");
        let working = format!("⏺ Sleeping\n  ⎿  $ sleep 45 (11s)\n✻ Coalescing… (19s)\n{rule}\n❯ \n{rule}\n  esc to interrupt\n");
        assert!(!claude_interrupted(&working));
        let rejected = format!("⏺ Write(notes.txt)\n  ⎿  Rejected write to notes.txt\n      1 hello\n      2 world\n{rule}\n❯ \n{rule}\n  -- INSERT -- ⏸ manual mode on · ← 4 agents\n");
        let split = format!("● Write(notes.txt)     │\n ⎿  Rejected write to notes.txt   │\n  1 hello    │\n      │\n{rule}\n❯ \n{rule}\n -- INSERT -- ⏸ manual mode on");
        assert!(stopped_short("claude", &split));
        assert!(!stopped_short("claude", &split.replace("1 hello", "✻ Thinking…")));
        assert!(stopped_short("claude", &rejected));
        assert!(stopped_short("claude", &rejected.replace('⏺', "●")));
        assert!(!stopped_short("claude", &rejected.replace("Write(notes.txt)", "Write(other.txt)")));
        assert!(!stopped_short("claude", &rejected.replace("2 world", "✻ Thinking…")));
    }

    #[test]
    fn a_limit_is_told_in_the_agents_own_words() {
        let rule = "─".repeat(40);
        let codex = |above: &str| at_limit("codex", &format!("› Trim the API\n\n{above}\n\n{rule}\n› Ask Codex to do anything\n{rule}\n  GPT-6.3-Astra · ~/shop"));
        let said = "■ You've hit your usage limit. Visit https://chatgpt.com/settings/usage to purchase more credits or try again at\n  Dec 26th, 2026 4:59 PM.";
        assert_eq!(codex(said).as_deref(), Some("You've hit your usage limit. Visit https://chatgpt.com/settings/usage to purchase more credits or try again at Dec 26th, 2026 4:59 PM."));
        // told more since, at work again, only said by it, or another trouble
        for other in [&format!("{said}\n\n› Go on"), &format!("{said}\n\n• Working (3s • esc to interrupt)"), "• You've hit your usage limit, it says.", "■ Conversation interrupted"] { assert_eq!(codex(other), None, "{other}"); }
        let claude = |above: &str| at_limit("claude", &format!("❯ Trim the API\n\n{above}\n\n{rule}\n❯ \n{rule}\n  ⏵⏵ auto mode on"));
        for mark in ["⏺ ", "  ⎿  "] { assert_eq!(claude(&format!("{mark}You've hit your limit · resets 4:59pm\n\n✻ Worked for 3s")).as_deref(), Some("You've hit your limit · resets 4:59pm")); }
        assert_eq!(claude("⏺ Done."), None);
    }

    #[test]
    fn interrupted_turn_and_background_jobs_are_independent() {
        let screen = "■ Conversation interrupted\n────────\n› Ask Codex to do anything\n────────\n1 background terminal running · /ps to view · /stop to close";
        assert_eq!(codex_status(screen), (false, true));
        assert_eq!(background_jobs(screen), 1);
        assert_eq!(background_jobs("2 background terminals running · /ps to view"), 2);
        assert_eq!(background_jobs("• You have 1 background terminal running"), 0);
    }

    #[test]
    fn codex_lock_needs_both_the_warning_and_the_live_retry_menu() {
        let banner = "🔒  This conversation is open in\n another app\n r to retry\n Close it there and press R to continue here.";
        let menu = "r retry   f fork   ←/esc command center   ⌃c/q\n exit   ⌃t transcript";
        assert!(codex_locked(&format!("{banner}\n{menu}\n\n")));
        assert!(!codex_locked(banner));
        assert!(!codex_locked(menu));
        assert!(!codex_locked(&format!("{banner}\n{menu}\n› Ask me anything")));
        assert!(!codex_locked(&format!("{banner}\n{menu}\n{}› Ask me anything", "reply\n".repeat(10))));
    }

    #[test]
    fn offline_delivery_only_joins_the_wire_it_started_on_that_session() {
        let c = Conversation { agent: "agy", id: "shop".into(), cwd: "/shop".into(), ..Default::default() };
        let id = "w-Abc123";
        let wire = mux::Pane {
            id: id.into(), agent: c.agent.into(), cwd: c.cwd.clone(), agent_session: c.id.clone(), conv: c.id.clone(),
            stream: crate::wired::dir(id).display().to_string(), managed: true, alive: Some(true), ..Default::default()
        };
        assert!(resume_recipient(&wire, &c, true));
        assert!(resume_recipient(&mux::Pane { parent: "-".into(), ..wire.clone() }, &c, true));
        assert!(!resume_recipient(&wire, &c, false));
        for other in [
            mux::Pane { parent: "%7".into(), ..wire.clone() },
            mux::Pane { factory: "run".into(), ..wire.clone() },
            mux::Pane { machine: "away".into(), ..wire.clone() },
            mux::Pane { cwd: "/other".into(), ..wire.clone() },
            mux::Pane { agent: "grok".into(), ..wire.clone() },
            mux::Pane { agent_session: "other".into(), ..wire.clone() },
            // The tag alone is set optimistically before delivery.
            mux::Pane { agent_session: String::new(), ..wire.clone() },
            mux::Pane { managed: false, ..wire.clone() },
            mux::Pane { stream: String::new(), ..wire.clone() },
            mux::Pane { stream: format!("{}-other", wire.stream), ..wire.clone() },
            mux::Pane { alive: None, ..wire.clone() },
            mux::Pane { alive: Some(false), ..wire },
        ] {
            assert!(!resume_recipient(&other, &c, true), "{other:?}");
        }
    }

    #[test]
    fn resumed_copies_only_target_their_own_worktree() {
        let copy = |cwd: &str| Conversation { id: "copied".into(), agent: "claude", cwd: cwd.into(), file: PathBuf::from(cwd).join("copied.jsonl"), ..Default::default() };
        let pane = |id: &str, cwd: &str| mux::Pane { id: id.into(), agent: "claude".into(), agent_session: "copied".into(), session: tmux::session(cwd), cwd: cwd.into(), ..Default::default() };
        let heads = list_heads(vec![copy("/a"), copy("/b"), copy("/c")], vec![pane("%7", "/b"), pane("%8", "/a")]);
        assert_eq!(heads.iter().map(|h| h.pane.as_str()).collect::<Vec<_>>(), ["%8", "%7", ""]);
        assert!(!heads[2].running);
        let wrong = mux::Pane { session: tmux::session("/a"), ..pane("%7", "/b") };
        let sub = mux::Pane { parent: "%9".into(), worktree: "/b".into(), ..wrong.clone() };
        for p in [wrong.clone(), sub.clone(), mux::Pane { machine: "other".into(), ..pane("%8", "/a") }] {
            assert!(!list_heads(vec![copy("/a")], vec![p])[0].running);
        }
        assert!(!head(copy("/b"), &[wrong]).running);
        assert!(!resume_recipient(&sub, &copy("/b"), false));
        assert!(!resume_recipient(&sub, &copy("/a"), false));
        assert!(resume_recipient(&pane("%1", "/a"), &copy("/a"), false));
        let id = "w-Abc123";
        let mut wire = mux::Pane { stream: crate::wired::dir(id).display().to_string(), alive: Some(true), ..pane(id, "/a") };
        assert!(recoverable(&wire, &copy("/a")));
        wire.model = "new".into();
        wire.model_at = 20;
        let recorded = |model_at| Conversation { model: "old".into(), model_at, ..copy("/a") };
        assert_eq!(head(recorded(10), std::slice::from_ref(&wire)).model, "new");
        assert_eq!(head(recorded(30), std::slice::from_ref(&wire)).model, "old");
        assert!(!resume_recipient(&wire, &copy("/a"), false));
        assert!(!recoverable(&wire, &copy("/b")));
        wire.parent = "%7".into();
        assert!(!recoverable(&wire, &copy("/a")));
        wire.parent.clear();
        wire.stream.push_str("-other");
        assert!(!recoverable(&wire, &copy("/a")));
        assert_eq!(head(copy("/b"), &[sub]).pane, "%7");
        assert!(!head(copy("/a"), &[pane("%7", "/a"), pane("%8", "/a")]).running);
        // Taken up again after its agents ended: the one that runs has it, else the last.
        let ended = |id| mux::Pane { alive: Some(false), ..pane(id, "/a") };
        assert_eq!(head(copy("/a"), &[ended("%7"), pane("%9", "/a"), ended("%8")]).pane, "%9");
        assert_eq!(head(copy("/a"), &[ended("%7"), ended("%8")]).pane, "%8");
    }

    #[test]
    fn a_live_session_supersedes_the_cached_conversation_on_its_own_agent() {
        let panes = [mux::Pane { id: "%7".into(), cwd: "/here".into(), agent: "codex".into(), conv: "old".into(), agent_session: "now".into(), ..Default::default() }];
        let thread = |agent, id: &str| Conversation { id: id.into(), cwd: "/here".into(), agent, ..Default::default() };
        assert_eq!(head(thread("codex", "now"), &panes).pane, "%7");
        assert!(!head(thread("codex", "old"), &panes).running);
        assert!(!head(thread("claude", "now"), &panes).running);
        let mut unhooked = panes;
        for (state, label) in [("busy", "run"), ("asks", "ask"), ("done", "open")] {
            unhooked[0].state = state.into();
            assert_eq!(head(thread("codex", "now"), &unhooked).activity, label);
            assert_eq!(head(thread("codex", "old"), &unhooked).activity, "");
        }
        unhooked[0].agent_session.clear();
        assert!(head(thread("codex", "old"), &unhooked).running);
    }

    #[test]
    fn codex_interruption_wins_over_stale_busy_until_the_next_turn() {
        let banner = "› run\n• Ran 4 commands\n■ Conversation interrupted - tell the model what to do differently.\n───────\n› next prompt\n───────\n";
        assert_eq!(codex_status(banner), (false, true));
        assert_eq!(codex_status(&format!("{banner}• New reply\n›")), (false, false));
        assert_eq!(codex_status(&format!("{banner}• Working (7m 11s • esc to interrupt)\n───\n›")), (true, false));
        assert_eq!(codex_status("› ■ Conversation interrupted\n›"), (false, false));
        // at effort "ultra": stopped just now, and an older stop above the last message
        let ultra = "» Ask Codex to do anything\n\n  GPT-6.3-Astra ultra · ~/shop\n";
        assert_eq!(codex_status(&format!("› 1. Water\n  2. Weed\n\n■ Conversation interrupted\n\n{ultra}")), (false, true));
        assert_eq!(codex_status(&format!("■ Conversation interrupted\n\n› Go on\n\n{ultra}")), (false, false));
        // stopped while words steered into the turn waited for it; the second is wrapped
        for line in ["• Interrupted.", "• Interrupted. Send a follow-up to\n  continue.", "• Interrupted. Send a follow-up to continue."] {
            let stopped = format!("› run\n• Ran 4 commands\n{line}\n\n› next prompt\n");
            assert_eq!(codex_status(&stopped), (false, true), "{line}");
            assert_eq!(codex_status(&format!("{stopped}• New reply\n›")), (false, false), "{line}");
            assert_eq!(codex_status(&format!("{stopped}• Working (2s • esc to interrupt)\n›")), (true, false), "{line}");
            // seen as a stop, however long after the steer: what waits doesn't go, its line gone too
            let (tx, rx) = std::sync::mpsc::channel();
            let mut s = Session::new("/x".into(), "codex".into(), Arc::default(), tx, rx);
            s.take(Msg::Pane(0, "busy".into(), String::new()));
            s.record_send("water them too", None, false);
            s.sent = Some(Instant::now() - STALLED);
            s.see(WindowState { interrupted: codex_status(&stopped).1, ..Default::default() });
            s.see(WindowState::default());
            assert!(s.stopped.is_some() && !s.busy && !s.rested, "{line}");
        }
        assert_eq!(codex_status("› run\n────\n• Interrupted.\n────\n› next prompt\n"), (false, true));
        // with terminals in the background: their line right above the prompt, cut off in a narrow window
        for jobs in ["1 background terminal running · /ps to view · /stop to close", "2 background terminals running · /ps to view · /stop to close", "1 background terminal running"] {
            for line in ["• Interrupted.", "• Interrupted. Send a follow-up to\n  continue."] {
                assert_eq!(codex_status(&format!("› run\n{line}\n\n  {jobs}\n\n› next prompt\n")), (false, true), "{line} {jobs}");
            }
            assert_eq!(codex_status(&format!("› run\n• Interrupted.\n\n  The shop closed.\n\n  {jobs}\n\n› next prompt\n")), (false, false), "{jobs}");
            assert_eq!(codex_status(&format!("› run\n• Interrupted.\n  {jobs}\n  They water the plants.\n\n› next prompt\n")), (false, false), "{jobs}");
        }
        // it goes on by itself; a reply, a file or a command's output that only holds the words
        for other in ["• Model interrupted to submit steer instructions.", "• Interrupted. Send a mail to the shop?", "• Interrupted.\n\n  The shop closed at noon.",
            "• Interrupted. Send a follow-up to continue.\n  That is what it says.", "• It said:\n  • Interrupted.", "• Ran cat notes\n  └ • Interrupted.",
            "• Ran cat notes\n  • Interrupted. Send a follow-up to continue.", "• The turn was Interrupted.", "› Interrupted.\n• Fine."] {
            assert_eq!(codex_status(&format!("› run\n{other}\n\n› next prompt\n")), (false, false), "{other}");
        }
        // a question mallee doesn't know, one choice of it left on the screen: nobody's prompt, whatever stands above
        let above = "■ Conversation interrupted - tell the model what to do differently.\n";
        assert_eq!(codex_status(&format!("{above}\n  Something new?\n\n› 1. Go ahead\n")), (false, false));
        assert_eq!(codex_status(&format!("{above}› go on\n• Ran ls\n\n  Something new?\n\n› 1. Go ahead\n")), (false, false));
        // a message that begins so: in its box as it is sent, and as the last one before the interruption
        let rule = "─".repeat(120);
        let boxed = |words: &str| format!("{rule}\n› {words}\n{rule}\n  GPT-6.3-Astra · ~/src/shop\n");
        for screen in [format!("{above}{}", boxed("1. Fix the id")), format!("› 1. Fix the id\n{above}{}", boxed(""))] {
            assert_eq!(codex_status(&screen), (false, true), "{screen}");
            assert!(stopped_short("codex", &screen), "{screen}");
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "codex".into(), Arc::default(), tx, rx);
        s.take(Msg::Pane(0, "busy".into(), String::new()));
        assert!(s.busy);
        s.stopping = Some(Instant::now());
        s.see(WindowState { interrupted: true, ..Default::default() });
        s.take(Msg::Pane(0, "busy".into(), String::new()));
        assert!(!s.busy && s.stopped.is_some() && s.stopping.is_none() && s.done.is_none());
        assert_eq!(s.note, "Interrupted");
        // after a no its hooks still say it asks
        s.hook = "asks".into();
        s.settle();
        assert_eq!(s.hook, "done");
        s.record_send("continue", None, false);
        s.settle();
        assert!(s.working() && s.note.is_empty());
        s.see(WindowState { working: true, ..Default::default() });
        assert!(s.working());
        s.stopping = Some(Instant::now() - STOP_TIMEOUT);
        s.settle();
        assert!(s.working() && s.stopping.is_none() && s.note.contains("not confirmed"));
    }

    #[test]
    fn a_plans_start_is_sent_once_and_again_only_when_it_was_not_delivered() {
        use crate::plan::Reply;
        let (tx, rx) = std::sync::mpsc::channel();
        let target = Arc::new(Mutex::new(Target { pane: "no such pane".into(), agent: "codex".into(), ..Default::default() }));
        let mut s = Session::new("/x".into(), "codex".into(), target, tx, rx);
        let plan = |n: u64| Box::new(Turn { n, kind: "said".into(), plan: Some("# Plan".into()), ..Default::default() });
        assert!(s.reply_plan(Reply::Start).is_err(), "no plan, nothing to start");
        s.live.insert(1, plan(1));
        assert!(s.reply_plan(Reply::Start).is_ok());
        assert!(s.reply_plan(Reply::Start).is_err(), "already on its way");
        s.take(Msg::SendFailed(0, "offline".into()));
        assert!(s.reply_plan(Reply::Start).is_ok(), "it was not sent");
        // through its own approval, which closed before the answer came back
        s.take(Msg::Answered(0, Box::default(), Err("it moved".into())));
        assert_eq!(s.note, "it moved");
        assert!(s.reply_plan(Reply::Start).is_ok(), "not stuck on Start is sent");
        s.live.insert(2, plan(2));
        assert!(s.reply_plan(Reply::Start).is_ok(), "another version");
    }

    #[test]
    fn start_in_the_terminal_is_for_the_plan_that_was_drawn() {
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("mallee-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("p.md");
        let write = |text: &str, secs: u64| {
            std::fs::write(&file, text).unwrap();
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
        };
        write("# Beds", 1_700_000_000);
        let (tx, rx) = std::sync::mpsc::channel();
        let target = Arc::new(Mutex::new(Target { pane: "no such pane".into(), agent: "claude".into(), ..Default::default() }));
        let mut s = Session::new("/x".into(), "claude".into(), target.clone(), tx, rx);
        s.conv = Some(readers::Conversation { agent: "claude", file: dir.join("t.jsonl"), ..Default::default() });
        s.live.insert(1, Box::new(Turn { n: 1, kind: "tool".into(), name: "ExitPlanMode".into(), file: file.display().to_string(), plan: Some("# Beds".into()), ..Default::default() }));
        let drawn = s.plan_and_text().unwrap();
        assert_eq!(drawn.1, "# Beds");
        // rewritten between the look and the click, also where its time stays the same
        write("# Beds and the table", 1_700_000_000);
        assert!(s.start_plan(&drawn).unwrap_err().contains("another version"));
        write("# Beds and the table", 1_700_000_005);
        assert_eq!(s.start_plan(&drawn), Err(crate::plan::CHANGED.into()));
        // drawn anew, it is what claude asks about still, and not its file (koala)
        s.plan_read.take();
        let anew = s.plan_and_text().unwrap();
        assert_eq!(anew.1, "# Beds");
        assert!(s.start_plan(&anew).unwrap_err().contains("another version"));
        assert!(s.plan_starting.is_none() && s.rx.try_recv().is_err(), "nothing on its way");
        write("# Beds\n", 1_700_000_000);
        assert_eq!(s.start_plan(&drawn), Ok(()), "the file ends in a line break, the call's words don't");
        // (what came of it is heard before the file changes again, or it is taken below for what came of another)
        while !matches!(s.rx.recv_timeout(Duration::from_secs(20)).unwrap(), Msg::PlanReplied) {}
        // claude has ended, its call still open: the plan as it was seen may start, though it is another than it asked about, and
        // one changed since it was seen may not (koala). (Not started here: that would start a claude)
        (target.lock().unwrap().pane, s.plan_starting) = (String::new(), None);
        write("# Beds and the table", 1_700_000_005);
        s.plan_read.take();
        let seen = s.plan_and_text().unwrap();
        assert_eq!((seen.1.as_str(), seen.0.may_start(&seen.1)), ("# Beds and the table", Ok(())));
        for secs in [1_700_000_005, 1_700_000_010] {
            write("# Beds, no table", secs);
            assert_eq!(s.start_plan(&seen), Err(crate::plan::CHANGED.into()));
        }
        assert!(s.plan_starting.is_none() && s.starting.is_none());
        // held while a claude comes up, it is looked at once more as it goes: changed by then, it isn't sent, nor kept to be tried again
        target.lock().unwrap().pane = "no such pane".into();
        let words = seen.0.words(&crate::plan::Reply::Start);
        // (one written anew counts as changed, in the same words too)
        for (text, secs, changed) in [("# Beds and the table", 1_700_000_005, false), ("# Beds and the table", 1_700_000_010, true), ("# Beds, no table", 1_700_000_015, true)] {
            write(text, secs);
            s.start_held = Some(seen.0.clone());
            // what came of a message sent before it is heard only now
            s.take(if changed { Msg::SendFailed(0, "offline".into()) } else { Msg::Delivered(0) });
            s.send_held(&words, Some(Held::First(words.clone())));
            let came = loop {
                let msg = s.rx.recv_timeout(Duration::from_secs(20)).unwrap();
                if matches!(msg, Msg::StartSettled(_)) { s.take(msg); continue; }
                if matches!(msg, Msg::SendFailed(..) | Msg::Unsent(..)) { break msg; }
            };
            let why = match &came { Msg::SendFailed(_, why) => format!("failed: {why}"), Msg::Unsent(_, _, _, why) => format!("unsent: {why}"), _ => String::new() };
            assert_eq!(matches!(&came, Msg::SendFailed(_, why) if why == crate::plan::CHANGED), changed, "{text} {secs}: {why}");
            assert_eq!(s.start_held.is_none(), changed, "to be tried again, it is looked at again");
        }
        // a comment said meanwhile goes with it, and it is looked at still
        s.starting = Some(Starting { agent: "claude".into(), model: String::new(), effort: String::new(), words: Some(words.clone()), replaces: None, conv: None });
        (s.plan_starting, s.start_held) = (None, Some(seen.0.clone()));
        s.reply_plan(crate::plan::Reply::Comment { line: "Beds".into(), words: "Deeper".into() }).unwrap();
        assert!(s.start_held.is_some() && s.starting.take().unwrap().words.is_some_and(|w| w.contains(&words) && w.contains("Deeper")));
        // along with a conversation handed over it goes whole, changed or not: that one stands in the same words
        s.withheld_context = Some("Read the file first.".into());
        (s.plan_starting, s.start_held) = (None, Some(seen.0.clone()));
        s.reply_plan(crate::plan::Reply::Start).unwrap();
        assert!(s.start_held.is_none());
        let first = s.first.take().unwrap();
        assert!(first.starts_with("Read the file first.") && first.contains(&words), "{first}");
        write("# Sheds", 1_700_000_020);
        s.send_held(&first, Some(Held::First(first.clone())));
        let came = loop {
            let msg = s.rx.recv_timeout(Duration::from_secs(20)).unwrap();
            if matches!(msg, Msg::SendFailed(..) | Msg::Unsent(..)) { break msg; }
        };
        assert!(!matches!(&came, Msg::SendFailed(_, why) if why == crate::plan::CHANGED));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_start_through_the_plans_approval_is_unfinished_until_it_is_sent() {
        let (tx, rx) = std::sync::mpsc::channel();
        let target = Arc::new(Mutex::new(Target { pane: "no such pane".into(), agent: "codex".into(), ..Default::default() }));
        let mut s = Session::new("/x".into(), "codex".into(), target, tx, rx);
        s.live.insert(1, Box::new(Turn { n: 1, kind: "said".into(), plan: Some("# Plan".into()), ..Default::default() }));
        s.state.asks = Some(Default::default());
        s.reply_plan(crate::plan::Reply::Start).unwrap();
        assert!(s.pending.is_none() && s.unfinished(), "on its way");
        // what came of it is heard first, then that it is over
        let came = s.rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(matches!(came, Msg::Answered(..)));
        s.take(came);
        assert!(s.unfinished(), "its answer may still be to keep");
        let over = s.rx.recv_timeout(Duration::from_secs(20)).unwrap();
        s.take(over);
        // as after one that went through, which stays marked as sent
        s.plan_starting = Some(s.plan_now().unwrap().key());
        assert!(!s.unfinished());
    }

    #[test]
    fn a_message_that_was_to_ask_for_a_plan_still_does_when_sent_again() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "pi".into(), Arc::default(), tx, rx);
        s.plan_next = true;
        assert_eq!(s.planned("/compact".into()), "/compact");
        assert!(s.plan_next, "a command is not that message");
        s.planned("add mul".into());
        assert!(!s.plan_next);
        s.take(Msg::SendFailed(0, "offline".into()));
        assert!(s.plan_next);
        s.planned("add mul".into());
        s.planned("and more".into());
        s.take(Msg::SendFailed(0, "offline".into()));
        assert!(!s.plan_next, "that one was an ordinary message");
        s.plan_next = true;
        s.planned("add div".into());
        s.live.insert(1, Box::new(Turn { n: 1, kind: "said".into(), plan: Some("# Plan".into()), ..Default::default() }));
        let _ = s.reply_plan(crate::plan::Reply::Start);
        s.take(Msg::SendFailed(0, "offline".into()));
        assert!(!s.plan_next, "the Start failed, not that message");
    }

    #[test]
    fn an_agent_is_up_by_its_box_where_another_is_closed_for_it() {
        let rule = "─".repeat(40);
        for (agent, box_) in [("claude", format!("{rule}\n❯ \n{rule}")), ("codex", "› Ask for anything\n\n  gpt-6 · ~/shop".into()), ("agy", format!("{rule}\n>\n{rule}")),
            ("pi", format!("{rule}\n \n{rule}\n0.0%/1.0M (auto)   gemini-4-neon")), ("grok", "  ╭────╮\n  │ ❯  │\n  ╰────╯".into()), ("opencode", "  ┃\n  ┃  Shopkeeper · Kimi\n  ╹▀▀▀▀".into())] {
            assert!(box_there(agent, &box_), "{agent}");
            // (nothing, a word that stands for good, a line across)
            for not in ["", "Loading…", format!("Welcome\n{rule}").as_str()] { assert!(!box_there(agent, not), "{agent}: {not}"); }
        }
        assert!(!box_there("opencode", "  ┃\n  ┃  Build · No provider selected"));
        assert!(box_there("codex", "› 1. Update now\n  2. Skip"), "it asks first");
    }

    #[test]
    fn an_agent_that_starts_again_for_a_model_is_not_cut_off_at_work() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "agy".into(), Arc::default(), tx, rx);
        s.model = "one".into();
        // (with a conversation to take up again, else it is refused for want of one)
        s.conv = Some(Conversation { agent: "agy", id: "c1".into(), cwd: "/x".into(), ..Default::default() });
        s.busy = true;
        assert!(matches!(s.try_switch("two", None), Err(NotSwitched::Busy(_))));
        s.switch_model("two", None);
        assert_eq!((s.note.as_str(), s.model.as_str(), s.starting.is_none()), ("agy is at work: Esc stops it, then switch its model", "one", true));
        s.busy = false;
        s.state.asks = Some(types::Asks::default());
        s.switch_model("two", None);
        assert_eq!((s.note.as_str(), s.model.as_str()), ("Answer the question first, then switch the model", "one"));
        // sent a moment ago: its agent isn't seen at work yet
        s.state.asks = None;
        s.pending = Some("add mul".into());
        s.switch_model("two", None);
        assert_eq!((s.note.as_str(), s.model.as_str(), s.starting.is_none()),
            ("agy is about to get your message or to start: switch its model after that", "one", true));
    }

    #[test]
    fn an_effort_named_right_after_a_model_is_for_that_model() {
        let (tx, rx) = std::sync::mpsc::channel();
        let target = Arc::new(Mutex::new(Target { pane: "no such pane".into(), agent: "claude".into(), ..Default::default() }));
        let mut s = Session::new("/x".into(), "claude".into(), target, tx, rx);
        s.model = "sonnet".into();
        s.switch_model("opus", None);
        assert_eq!((s.model.as_str(), s.model_to_be()), ("sonnet", "opus"));
        // something else failed meanwhile: that one is on its way still
        s.take(Msg::Failed("The browser did not open".into()));
        assert_eq!(s.model_to_be(), "opus");
        // it did not go: the one it is on
        let came = s.rx.recv_timeout(Duration::from_secs(20)).unwrap();
        s.take(came);
        assert_eq!(s.model_to_be(), "sonnet");
        s.switch_model("haiku", None);
        s.take(Msg::Switched(0, "haiku".into(), None));
        assert_eq!((s.model.as_str(), s.model_to_be()), ("haiku", "haiku"));
    }

    /// A thread opened anew names what was seen last: the pane's mark, or the model of a reply made after it.
    #[test]
    fn a_thread_opened_anew_names_the_model_seen_last() {
        let opened = |replied: &str, at: i64| {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut s = Session::new("/x".into(), "claude".into(), Arc::default(), tx, rx);
            let p = mux::Pane { model: "haiku".into(), since: Some(10), model_at: 100, ..Default::default() };
            s.model.clone_from(&p.model);
            s.marked(&p);
            let c = Conversation { agent: "claude", id: "c1".into(), model: replied.into(), model_at: at, ..Default::default() };
            s.found(head(c, &[]));
            s
        };
        // replied before the switch, and in its very second: the mark stands, also as that reply is read once more
        for at in [90, 100] {
            let mut s = opened("claude-opus-5-6", at);
            assert_eq!(s.model, "haiku");
            s.take(Msg::Model(s.target().epoch, "claude-opus-5-6".into(), at));
            assert_eq!(s.model, "haiku");
            // the switch hadn't held, and the next reply is the old one's again
            let mut same = opened("claude-opus-5-6", at);
            same.take(Msg::Model(same.target().epoch, "claude-opus-5-6".into(), 200));
            assert_eq!(same.model, "claude-opus-5-6");
            // the person typed /model there, or the switch had been refused and nothing was asked: the next reply says so
            s.take(Msg::Model(s.target().epoch, "claude-sonnet-5-6".into(), 200));
            assert_eq!(s.model, "claude-sonnet-5-6");
        }
        assert_eq!(opened("claude-opus-5-6", 200).model, "claude-opus-5-6");
    }

    #[test]
    fn an_agent_in_a_persons_own_terminal_is_not_closed_for_another() {
        let (tx, rx) = std::sync::mpsc::channel();
        let target = Target { pane: "no such pane".into(), agent: "agy".into(), terminal: Some(Default::default()), ..Default::default() };
        let mut s = Session::new("/x".into(), "agy".into(), Arc::new(Mutex::new(target)), tx, rx);
        s.model = "one".into();
        s.conv = Some(Conversation { agent: "agy", id: "c1".into(), cwd: "/x".into(), ..Default::default() });
        s.switch_model("two", None);
        assert!(s.starting.is_none() && s.model == "one" && s.note.contains("your own terminal"), "{}", s.note);
        s.note.clear();
        s.hand("claude", None, None);
        assert!(s.hand_next.is_none() && s.agent == "agy" && s.note.contains("your own terminal"), "{}", s.note);
        s.fork(Some("claude"), None, None, None);
        assert!(s.hand_next.is_some(), "a fork leaves it open: {}", s.note);
    }

    #[test]
    fn a_mode_is_stepped_to_and_no_key_goes_into_a_question() {
        let modes = ["manual", "accept edits", "plan", "auto"];
        // (its screen after each key, and how many keys may go before it asks something)
        let steps = |to: &str, asks_after: usize| {
            let keys = std::cell::Cell::new(0);
            let (now, pressed) = steps_mode(to, Some("manual".into()), modes.len(), || {
                if keys.get() == asks_after { return None; }
                keys.set(keys.get() + 1);
                Some(Some(modes[keys.get() % modes.len()].into()))
            });
            (now.unwrap(), pressed, keys.get())
        };
        assert_eq!(steps("plan", 9), ("plan".into(), true, 2));
        assert_eq!(steps("manual", 9), ("manual".into(), false, 0), "it is there");
        assert_eq!(steps("plan", 0), ("manual".into(), false, 0), "it asks: no key");
        assert_eq!(steps("plan", 1), ("accept edits".into(), true, 1), "it asks on the way: it stays where it is, and that is said");
        // by way of one that nobody chooses here
        let mut round = ["bypass permissions", "auto", "manual"].into_iter();
        assert_eq!(steps_mode("manual", Some("plan".into()), 4, || round.next().map(|m| Some(m.into()))), (Some("manual".into()), true));
        assert_eq!(steps("no such mode", 9), ("manual".into(), true, 4), "once round, and no further");
    }

    #[test]
    fn a_model_is_named_only_once_the_agent_was_told_it() {
        let (tx, rx) = std::sync::mpsc::channel();
        let target = Arc::new(Mutex::new(Target { pane: "no such pane".into(), agent: "claude".into(), ..Default::default() }));
        let mut s = Session::new("/x".into(), "claude".into(), target, tx, rx);
        (s.model, s.effort) = ("sonnet".into(), "low".into());
        s.switch_model("opus", Some("high"));
        assert_eq!((s.note.as_str(), s.model.as_str(), s.effort.as_str()), ("Switching claude to opus · high", "sonnet", "low"));
        // it could not be typed: the old name stays, the reason stands there
        let came = s.rx.recv_timeout(Duration::from_secs(20)).unwrap();
        let Msg::NotSwitched(_, _, _, why) = &came else { panic!("not told that it failed") };
        let why = why.to_string();
        s.take(came);
        assert_eq!((s.note.as_str(), s.model.as_str(), s.effort.as_str()), (why.as_str(), "sonnet", "low"));
        // refused in another thread: said, with whose it was, and nothing changes here
        s.take(Msg::NotSwitched(7, "pi".into(), "opus".into(), NotSwitched::Busy("Not switched: it works.".into())));
        assert_eq!((s.note.as_str(), s.model.as_str()), ("pi to opus, in another thread: Not switched: it works.", "sonnet"));
        // told to another thread's agent: not this one's
        s.take(Msg::Switched(1, "opus".into(), None));
        assert_eq!(s.model, "sonnet");
        s.take(Msg::Switched(0, "opus".into(), Some("high".into())));
        assert_eq!((s.note.as_str(), s.model.as_str(), s.effort.as_str()), ("claude is on opus · high", "opus", "high"));
    }

    #[test]
    fn a_switch_chosen_elsewhere_says_where() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Arc::new(Mutex::new(Target::default())), tx, rx);
        s.switch_chosen = "mine".into();
        let done = |id: &str, browser| crate::switching::Switch { id: id.into(), pid: 7, conv: "c1".into(), model: "opus".into(), effort: "high".into(), was: Default::default(),
            at: crate::switching::At::Done, why: None, put_away: false, fresh: false, browser, agent: String::new() };
        for (id, browser, says) in [("s1", true, "claude was switched to opus · high in the browser"), ("s2", false, "claude was switched to opus · high in another window of mallee"),
            ("mine", false, "claude is on opus · high")] {
            s.model.clear();
            s.take(Msg::SwitchedBy(0, done(id, browser)));
            assert_eq!((s.note.as_str(), s.model.as_str()), (says, "opus"));
        }
        // one that waited there as the thread was opened can have been chosen here before; one that came later wasn't
        for (id, says) in [("s3", "claude is on opus · high"), ("s4", "claude was switched to opus · high in another window of mallee")] {
            s.take(Msg::Switch(0, Some(crate::switching::Switch { at: crate::switching::At::Waits, ..done(id, false) }), None));
            s.take(Msg::SwitchedBy(0, done(id, false)));
            assert_eq!(s.note, says);
        }
        s.note = "claude is on opus · high".into();
        // another thread's agent
        s.take(Msg::SwitchedBy(1, done("s1", true)));
        assert_eq!(s.note, "claude is on opus · high");
    }

    /// pi can't be made to ask, and grok decides by its own settings: in place of one that asks, that is said first.
    /// grok's transcript keeps no results: what was cut is told by the stream, and is not said to have run.
    #[test]
    fn a_call_cut_over_a_protocol_is_stopped_not_ran() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "grok".into(), Arc::new(Mutex::new(Target::default())), tx, rx);
        s.live.insert(1, Box::new(Turn { n: 1, kind: "tool".into(), text: "Ran sleep 300".into(), ..Default::default() }));
        s.see(WindowState { cut: true, working: true, ..Default::default() });
        assert_eq!(s.live[&1].text, "Ran sleep 300");
        s.see(WindowState { cut: true, ..Default::default() });
        assert_eq!((s.live[&1].text.as_str(), s.live[&1].status.as_str()), ("Stopped sleep 300", "interrupted"));
    }

    /// A thread with no transcript: the message sent is pending till mallee's record of it is drawn.
    #[test]
    fn a_message_is_seen_to_arrive_by_mallees_own_record_too() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "grok".into(), Arc::new(Mutex::new(Target::default())), tx, rx);
        let e = s.target().epoch;
        let asked = |n, text: &str| Turn { n, kind: "asked".into(), text: text.into(), ..Default::default() };
        s.take(Msg::Unwritten(e, vec![asked(0, "again")]));
        s.take(Msg::Pane(e, "done".into(), String::new()));
        s.record_send("again", None, false);
        s.take(Msg::Unwritten(e, vec![asked(0, "again")]));
        assert_eq!(s.pending.as_deref(), Some("again"), "the same words said before are not this one");
        s.take(Msg::Unwritten(e, vec![asked(0, "again"), asked(1, "again")]));
        assert_eq!(s.pending, None);
        s.settle();
        assert!(s.busy, "the echo precedes the first working update");
        s.sent = Some(Instant::now() - SENT_GRACE);
        s.see(WindowState { working: true, ..Default::default() });
        assert!(s.busy, "the previous turn's done hook must not release a queued message");
        s.see(WindowState::default());
        assert!(!s.busy, "release the queue once the agent rests");
    }

    #[test]
    fn pi_and_grok_take_the_place_of_an_agent_that_asks_only_when_picked_twice() {
        let new = |agent: &str, mode: &str| {
            let (tx, rx) = std::sync::mpsc::channel();
            let target = Arc::new(Mutex::new(Target { agent: agent.into(), ..Default::default() }));
            let mut s = Session::new("/x".into(), agent.into(), target, tx, rx);
            s.mode = mode.into();
            s.live.insert(1, Box::new(Turn { n: 1, kind: "asked".into(), text: "add mul".into(), ..Default::default() }));
            s
        };
        type Go = fn(&mut Session);
        let picks: [(&str, &str, Go, Go); 4] = [
            ("pi", "pi never asks", |s| s.hand("pi", None, None), |s| _ = s),
            ("pi", "pi never asks", |s| s.fork(Some("pi"), None, None, None), |s| _ = s),
            ("grok", "Grok decides by its own settings what it asks.", |s| s.hand("grok", None, None), |s| _ = s),
            ("grok", "Grok decides by its own settings what it asks.", |s| s.fork(Some("grok"), None, None, None), |s| _ = s),
        ];
        // said for one of the two is not said for the other
        let mut s = new("claude", "manual");
        s.hand("pi", None, None);
        s.hand("grok", None, None);
        assert!(s.hand_next.is_none() && s.note.starts_with("Grok decides"), "{}", s.note);
        for (to, says, go, _) in picks {
            let mut s = new("claude", "manual");
            go(&mut s);
            assert!(s.hand_next.is_none() && s.agent == "claude" && s.note.starts_with(says), "{}", s.note);
            // another picked meanwhile: said again for the next one
            s.hand("codex", None, None);
            assert!(s.hand_next.is_some());
            s.hand("claude", None, None);
            go(&mut s);
            assert!(s.hand_next.is_none(), "{}", s.note);
            go(&mut s);
            assert!(s.hand_next.is_some() && s.agent == to, "{}", s.note);
            // nothing held the one before
            let mut s = new("pi", "high");
            if to == "grok" {
                go(&mut s);
                assert!(s.hand_next.is_some() && s.agent == to, "{}", s.note);
            }
        }
    }

    fn check_no_resend(pane: &str, a: types::Asks) {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "grok".into(), Default::default(), tx, rx);
        s.target.lock().unwrap().pane = pane.into();
        s.record_send("review the note", None, false);
        s.state.asks = Some(a.clone());
        s.take(Msg::Answered(s.target().epoch, Box::new(a), Ok(Some(2))));
        assert!(s.state.asks.is_none(), "the answer was recorded");
        assert!(s.first.is_none() && s.first_after.is_none(), "queued again: {:?}", s.first);
        // A first message held at startup still goes after a question.
        s.first = Some("held".into());
        s.record_send("", Some(1), true);
        assert_eq!(s.first.as_deref(), Some("held"));
        assert!(s.first_after.is_some());
    }

    #[test]
    fn a_protocol_label_cannot_resend_the_last_prompt() {
        check_no_resend("w-a12345", types::Asks { prompt: Some("9".into()), text: "Allow it? Edit".into(),
            options: vec!["Yes".into(), "Reject once (agent label “Do not send your prompt again”)".into()],
            ..Default::default() });
    }

    #[test]
    fn a_screen_option_cannot_resend_the_last_prompt() {
        for label in ["Do not send your prompt again", "Switch to Grok 4.7  Then send your prompt again"] {
            let screen = format!("  ┃  Continue?\n  ┃\n  ┃  1 (○) Continue\n  ┃  2 (○) {label}\n  ┃\n  ┃  ↑/↓ navigate · y copy   Enter:submit\n");
            let a = mallee_driver::asks::by("grok", &screen).unwrap();
            assert_eq!(a.options[1], label);
            check_no_resend("%1", a);
        }
    }

    #[test]
    fn just_after_a_send_only_a_reply_to_it_ends_it() {
        let new = || {
            let (tx, rx) = std::sync::mpsc::channel();
            Session::new("/x".into(), "claude".into(), Arc::default(), tx, rx)
        };
        let turn = |n, kind: &str, text: &str| Turn { n, kind: kind.into(), text: text.into(), ..Default::default() };
        // its hook, read once a second, missed the turn: it says done all the time
        let works = |s: &mut Session, turns: Vec<Turn>| {
            s.take(Msg::Turns(0, turns));
            s.take(Msg::Pane(0, "done".into(), String::new()));
            s.busy
        };
        // the turn before was typed in the agent's own terminal, and is read late
        let mut s = new();
        s.record_send("Sweep the shop", None, false);
        assert!(works(&mut s, vec![turn(1, "asked", "Count the till"), turn(2, "said", "Forty.")]), "that was no reply to it");
        assert!(!works(&mut s, vec![turn(3, "asked", "Sweep the shop"), turn(4, "said", "Swept.")]));
        // the same words again: the reply to the first is none to the second
        s.record_send("Sweep the shop", None, false);
        assert!(works(&mut s, vec![turn(5, "tool", "Looked"), turn(6, "said", "All clean.")]));
        // its turn first, its reply a moment later
        assert!(works(&mut s, vec![turn(7, "asked", "Count the till\nSweep the shop")]));
        assert!(!works(&mut s, vec![turn(8, "said", "Swept again.")]));
        // the agent dropped a character: for that moment only
        s.record_send("Lock the door", None, false);
        assert!(works(&mut s, vec![turn(9, "asked", "Lock the dor"), turn(10, "said", "Locked.")]));
        s.sent = Some(Instant::now() - SENT_GRACE);
        assert!(!works(&mut s, vec![]));
        // an answer has no turn of its own: any reply ends it
        s.record_send("1", Some(1), false);
        assert!(!works(&mut s, vec![turn(11, "said", "Done.")]));
    }

    #[test]
    fn an_answer_is_called_unsent_only_where_no_key_went() {
        let after_a_key = "The question or agent changed. Check Terminal before answering.";
        assert!(unanswered(sub::CHANGED, false) && unanswered(sub::CHANGED, true), "said before any key");
        assert!(unanswered(after_a_key, false) && !unanswered(after_a_key, true));
        assert!(!unanswered(sub::ANSWER_WENT, true) && !unanswered(asks::ANSWERED, false));
    }

    #[test]
    fn that_a_task_is_still_to_come_is_said_until_it_is_there() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Arc::default(), tx, rx);
        let turn = |n, kind: &str| Msg::Turns(0, vec![Turn { n, kind: kind.into(), text: "Count the till".into(), ..Default::default() }]);
        s.note = format!("{} Its task was not sent yet.", sub::ANSWER_WENT);
        s.take(turn(1, "said"));
        assert!(!s.note.is_empty(), "not its task");
        s.take(turn(2, "asked"));
        assert_eq!(s.note, "");
        s.note = "Interrupted".into();
        s.take(turn(3, "asked"));
        assert_eq!(s.note, "Interrupted", "another's words stay");
    }

    #[test]
    fn an_old_delivery_error_cannot_replace_a_reply_or_a_new_turn() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Arc::default(), tx, rx);
        s.record_send("first", None, false);
        let first = s.sends;
        s.record_send("second", None, false);
        s.take(Msg::NoReply(0, first, "old error".into()));
        s.take(Msg::NoReply(9, s.sends, "other pane".into()));
        assert!(s.note.is_empty() && s.failed.is_none());
        s.last_said = s.sent_after + 1;
        s.take(Msg::NoReply(0, s.sends, "late".into()));
        assert!(s.note.is_empty() && s.failed.is_none());
        s.record_send("third", None, false);
        s.last_said = s.sent_after;
        s.take(Msg::NoReply(0, s.sends, "current".into()));
        assert_eq!(s.note, "current");
    }

    #[test]
    fn claude_stopped_before_it_answers_is_stopped_once_its_screen_rests() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Arc::default(), tx, rx);
        s.take(Msg::Pane(0, "busy".into(), String::new()));
        s.stopping = Some(Instant::now());
        s.see(WindowState::default());
        assert!(s.stopped.is_none(), "just stopped: its screen may not have caught up");
        s.stopping = Some(Instant::now() - SENT_GRACE);
        s.see(WindowState { working: true, ..Default::default() });
        assert!(s.stopped.is_none(), "still at work: not stopped");
        s.see(WindowState::default());
        assert!(s.stopped.is_some() && !s.busy && s.hook == "done");
        assert_eq!(s.note, "Interrupted");
    }

    #[test]
    fn a_command_allowed_at_its_box_is_work_while_its_hook_still_says_asks() {
        let rule = "─".repeat(40);
        let works = format!("● Bash(count)\n  ⎿  Running…\n\n✻ Crystallizing… (10s · ↓ 110 tokens)\n\n{rule}\n❯ \n{rule}\n  -- INSERT -- ⏸ manual mode on\n");
        assert!(asks_but_works("claude", &works) && asks_but_works("claude", &format!("{works}{}", "\n".repeat(30))));
        assert!(asks_but_works("codex", "› run\n• Working (7m 11s • esc to interrupt)\n───\n›"));
        let asks = format!("✻ Crystallizing… (10s)\n{rule}\n Bash command\n   rm -rf build\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n esc to cancel\n");
        assert!(!asks_but_works("claude", &asks) && !asks_but_works("claude", &works.replace("Crystallizing… (10s · ↓ 110 tokens)", "Churned for 1s")));
        // its questions have that foot as well
        assert!(!asks_but_works("agy", "Something new to choose\nesc to cancel   auto · Gemini Neon · high\n"));
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Arc::default(), tx, rx);
        s.take(Msg::Pane(0, "asks".into(), String::new()));
        s.see(WindowState { working: true, ..Default::default() });
        assert!(!s.busy, "it may be asking");
        s.see(WindowState { working: true, works_on: true, ..Default::default() });
        assert!(s.working());
        s.stopping = Some(Instant::now());
        s.see(WindowState { interrupted: true, ..Default::default() });
        assert!(!s.busy && s.stopped.is_some() && s.hook == "done");
    }

    #[test]
    fn claude_stopped_goes_on_with_the_message_that_steered_it() {
        let banner = || WindowState { interrupted: true, ..Default::default() };
        let steered = || {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut s = Session::new("/x".into(), "claude".into(), Arc::default(), tx, rx);
            s.record_send("work", None, false);
            s.take(Msg::Turns(0, vec![Turn { n: 1, kind: "asked".into(), text: "work".into(), ..Default::default() }]));
            s.take(Msg::Pane(0, "busy".into(), String::new()));
            s.record_send("water them too", None, false);
            s.stopping = Some(Instant::now());
            s
        };
        let mut s = steered();
        s.see(banner());
        assert!(s.working() && s.stopping.is_none() && s.note.is_empty());
        assert_eq!(s.pending.as_deref(), Some("water them too"), "still shown");
        // it did not go on after all
        s.sent = Some(Instant::now() - SENT_GRACE);
        s.see(banner());
        assert!(s.stopped.is_some() && s.note == "Interrupted");
        // its next turn read before its screen
        let mut s = steered();
        s.take(Msg::Turns(0, vec![Turn { n: 3, kind: "asked".into(), text: "water them too".into(), ..Default::default() }]));
        assert!(s.working() && s.stopping.is_none() && s.pending.is_none());
        // why a message was refused stays in sight
        s.take(Msg::SendFailed(0, "Unsent text in Terminal".into()));
        s.see(banner());
        assert_eq!(s.note, "Unsent text in Terminal");
    }

    #[test]
    fn a_second_stop_is_not_said_to_have_failed_while_the_first_one_works() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Arc::default(), tx, rx);
        for (why, note) in [(crate::acts::STILL, crate::acts::STILL), ("The turn has ended", "Couldn't stop claude · The turn has ended")] {
            let sent = Instant::now();
            s.stopping = Some(sent);
            s.take(Msg::InterruptFailed(0, sent, why.into()));
            assert!(s.stopping.is_none());
            assert_eq!(s.note, note);
            // it has stopped: that it may still be at work is over, a reason stays
            s.confirm_stop();
            assert_eq!(s.note, if why == crate::acts::STILL { "Interrupted" } else { note });
        }
    }

    #[test]
    fn a_late_stop_acknowledgement_cannot_clear_a_newer_turn() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Arc::default(), tx, rx);
        let sent = Instant::now();
        s.take(Msg::Pane(0, "busy".into(), String::new()));
        s.stopping = Some(sent);
        s.take(Msg::Pane(0, "done".into(), String::new()));
        assert!(!s.busy && s.stopped.is_some());
        s.take(Msg::Pane(0, "busy".into(), String::new()));
        s.take(Msg::InterruptFailed(0, sent, "old terminal".into()));
        assert!(s.working() && s.note.is_empty());
    }

    #[test]
    fn an_error_wrapped_on_the_screen_is_read_whole() {
        let lines = ["Error: This request requires more credits, or fewer max_tokens. You requested up to 128000 tokens, but can only afford 80982. To", "increase, visit https://example.invalid/billing.", "", "> "];
        assert_eq!(unwrapped(&lines), "Error: This request requires more credits, or fewer max_tokens. You requested up to 128000 tokens, but can only afford 80982. To increase, visit https://example.invalid/billing.");
        assert_eq!(sentences("One. Two three four.", 10), "One.");
    }

    /// One long command: the thread and the screen's words stand still. Ended without its hook (codex refusing its model), it is over
    /// all the same, once the agent has drawn no work for a while.
    #[test]
    fn a_quiet_turn_is_over_only_when_the_agent_draws_no_work() {
        for (agent, hook) in [("pi", "busy"), ("pi", ""), ("codex", "busy")] {
            let (tx, rx) = std::sync::mpsc::channel();
            let target = Arc::new(Mutex::new(Target { pane: "no such pane".into(), agent: agent.into(), ..Default::default() }));
            let mut s = Session::new("/x".into(), agent.into(), target, tx, rx);
            let long_ago = Instant::now() - STALLED - Duration::from_secs(1);
            (s.hook, s.sent, s.changed, s.screen_moved, s.resting_since) = (hook.into(), Some(long_ago), long_ago, long_ago, Some(long_ago));
            s.see(WindowState { working: agent == "codex", draws_work: agent == "pi", ..Default::default() });
            assert!(s.busy && s.hook == hook, "{agent} {hook:?}: at work");
            s.see(WindowState::default());
            assert!(s.busy && s.hook == hook, "{agent} {hook:?}: only just not drawn");
            s.resting_since = Some(long_ago);
            s.settle();
            assert!(!s.busy && s.hook == if hook.is_empty() { "" } else { "done" }, "{agent} {hook:?}: over");
            // the next one begun in its own terminal
            s.see(WindowState { draws_work: true, ..Default::default() });
            assert_eq!(s.busy, hook.is_empty(), "{agent} {hook:?}: its hooks say it, where it has any");
        }
    }

    #[test]
    fn only_a_pending_send_needs_a_timer_between_events() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new(PathBuf::from("/x"), "claude".into(), Arc::default(), tx, rx);
        let now = Instant::now();
        assert_eq!(s.next_settle(now), None);
        s.sent = Some(now);
        s.changed = now;
        s.resting_since = Some(now + Duration::from_secs(3));
        s.screen_moved = now + Duration::from_secs(4);
        let mut checked = now;
        for wait in [SENT_GRACE, STILL, Duration::from_secs(13), Duration::from_secs(14), AWAITS] {
            assert_eq!(s.next_settle(checked), Some(now + wait));
            checked = now + wait;
        }
        assert_eq!(s.next_settle(checked), None);
    }

    #[test]
    fn a_session_takes_its_turns_and_gives_back_the_screens_news() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new(PathBuf::from("/x"), "claude".into(), Arc::default(), tx, rx);
        let said = Turn { n: 1, kind: "said".into(), text: "hi".into(), ..Default::default() };
        assert!(s.take(Msg::Turns(0, vec![said])).is_none());
        assert_eq!(s.live[&1].text, "hi");
        assert_eq!(s.last_said, 1);
        // an old window's answer is dropped
        assert!(s.take(Msg::Turns(7, vec![Turn { n: 2, ..Default::default() }])).is_none());
        assert!(!s.live.contains_key(&2));
        assert!(matches!(s.take(Msg::Heads(vec![])), Some(Msg::Heads(_))));
    }

    #[test]
    fn a_recap_written_while_more_was_said_is_not_said() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new(PathBuf::from("/x"), "claude".into(), Arc::default(), tx, rx);
        s.recap_asked = s.sends;
        s.take(Msg::Recap(recap::Kind::Turn, Some("did a".into())));
        assert_eq!(s.recap.as_ref().map(|(_, t)| t.as_str()), Some("did a"));
        // asked, then something more sent before it came: the turn it is of is not the last
        s.recap = None;
        s.sends += 1;
        // the turn sent then failed, so nothing is being sent now: still not the conversation it was of
        s.sent = None;
        assert!(s.take(Msg::Recap(recap::Kind::Back, Some("did b".into()))).is_none());
        assert!(s.recap.is_none());
        // one asked for (/recap) is said all the same
        s.take(Msg::Recap(recap::Kind::Whole, Some("all of it".into())));
        assert!(s.recap.is_some());
    }

    #[test]
    fn a_question_from_another_machine_is_known_by_its_prompt() {
        let ask = |prompt: &str| InboxPreview { question: Some("Run ls?".into()), prompt: Some(prompt.into()), ..Default::default() }.detail(false).asks.unwrap();
        assert!(asks::same(&ask("p1"), &ask("p1")) && !asks::same(&ask("p1"), &ask("p2")));
    }

    #[test]
    fn a_thread_just_begun_is_read_before_the_next_round() {
        let pane = |id: &str, conv: &str, state: &str| mux::Pane { id: id.into(), agent: "claude".into(), conv: conv.into(), state: state.into(), cwd: "/shop".into(), ..Default::default() };
        let (roots, known) = (HashSet::from(["/shop".to_owned()]), HashSet::from(["old"]));
        let claude = readers::AGENTS.iter().position(|a| *a == "claude").unwrap();
        // one look after another: did one begin or end, and is claude's reader to be asked
        let looks = |all: &[Vec<mux::Pane>]| {
            let mut begun = Begun::default();
            all.iter().map(|panes| { let (others, ask) = begun.look(panes, &roots, &known); (others, ask == HashSet::from([(claude, "new".to_owned())])) }).last().unwrap()
        };
        let old = |state: &str| pane("%1", "old", state);
        assert_eq!(looks(&[vec![old("busy")], vec![old("done")]]), (false, false), "what a known one does is no news here");
        assert_eq!(looks(&[vec![old(""), pane("%2", "", "")], vec![pane("%2", "", ""), old("")]]), (false, false), "in another order");
        assert_eq!(looks(&[vec![old("")], vec![old(""), pane("%2", "", "")]]), (true, false));
        assert_eq!(looks(&[vec![old("")], vec![mux::Pane { alive: Some(false), ..old("") }]]), (true, false), "ended, its pane still there");
        // not read yet: at work, or when it does something else
        let new = |state: &str| pane("%2", "new", state);
        assert_eq!(looks(&[vec![new("busy")], vec![new("busy")]]), (false, true));
        assert_eq!(looks(&[vec![new("busy")], vec![new("done")]]), (false, true));
        assert_eq!(looks(&[vec![new("done")], vec![new("done")]]), (false, false));
        // nor one of a folder that isn't read, or on another machine: it would never come
        for p in [mux::Pane { cwd: "/other".into(), ..new("busy") }, mux::Pane { machine: "box".into(), ..new("busy") }] { assert_eq!(looks(&[vec![p]]), (false, false)); }
        // one that is never listed is given up after ten, and one beside it is still looked for
        let mut begun = Begun::default();
        let mut asks = |panes: &[mux::Pane]| { let ask = begun.look(panes, &roots, &known).1; begun.readers(ask) == HashSet::from([claude]) };
        assert!((0..10).all(|_| asks(&[new("busy")])) && !asks(&[new("busy")]));
        assert!(asks(&[new("busy"), pane("%3", "later", "busy")]) && !asks(&[new("busy")]));
    }

    /// `watch_with` for so long: when each round began and what its folders were read with, and each list.
    fn watched(ms: u64, now: impl Fn(u64) -> Vec<mux::Pane> + Send + 'static, read: impl Fn(u64) -> Vec<Conversation> + Clone + Send + 'static) -> (Vec<(u64, usize)>, Vec<(u64, Vec<String>)>) {
        let start = Instant::now();
        let at = move || start.elapsed().as_millis() as u64;
        let now = Arc::new(now);
        let (rounds, mut lists) = (std::cell::RefCell::new(vec![]), vec![]);
        let looks = now.clone();
        // (a slow claude; the others have nothing. Each publish is a chance to end: a change comes at least with the next round)
        watch_with(|| { rounds.borrow_mut().push((at(), now(at()).len())); (vec!["/shop".into()], ()) },
            |(), all| { lists.push((at(), all.into_iter().map(|c| c.id).collect())); at() < ms },
            move |agent, _| if agent == "claude" { read(at()) } else { vec![] }, move || Some(looks(at())));
        (rounds.into_inner(), lists)
    }

    #[test]
    fn many_changes_are_few_rounds_and_none_is_lost() {
        let pane = |n: u64| mux::Pane { id: format!("%{n}"), agent: "claude".into(), cwd: "/shop".into(), ..Default::default() };
        let (rounds, _) = watched(3300, move |at| (0..=(at / 100).min(30)).map(pane).collect(), |_| vec![]);
        assert!(rounds.iter().filter(|(at, _)| *at < 3000).count() <= 8, "{rounds:?}");
        assert_eq!(rounds.last().unwrap().1, 31, "{rounds:?}");
    }

    #[test]
    fn a_reader_that_was_busy_as_a_thread_began_is_asked_once_more() {
        let new = || mux::Pane { id: "%1".into(), agent: "claude".into(), conv: "new".into(), state: "done".into(), cwd: "/shop".into(), ..Default::default() };
        let asked = Arc::new(Mutex::new(vec![]));
        let heard = asked.clone();
        // it takes 2 s each time, and brings what was there as it began
        let read = move |at: u64| {
            heard.lock().unwrap().push(at);
            thread::sleep(Duration::from_secs(2));
            if at < 700 { vec![] } else { vec![Conversation { agent: "claude", id: "new".into(), cwd: "/shop".into(), ..Default::default() }] }
        };
        let (_, lists) = watched(3900, move |at| if at < 700 { vec![] } else { vec![new()] }, read);
        let listed = lists.iter().find(|(_, all)| all.contains(&"new".to_owned())).unwrap_or_else(|| panic!("{lists:?}")).0;
        assert!(listed < 7000, "{listed} {lists:?}");
        assert!(asked.lock().unwrap().len() <= 3, "{asked:?}");
    }

    #[test]
    fn a_turn_from_elsewhere_too_short_to_be_seen_lets_what_waits_go() {
        let asked = |n| Turn { n, kind: "asked".into(), ..Default::default() };
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new(PathBuf::from("/x"), "claude".into(), Arc::default(), tx, rx);
        s.take(Msg::Pane(0, "done".into(), String::new()));
        s.take(Msg::Turns(0, vec![asked(1)]));
        s.stopped = Some(Instant::now() - Duration::from_secs(3));
        // its turn is read before the screen is without the banner
        s.see(WindowState { interrupted: true, ..Default::default() });
        s.take(Msg::Turns(0, vec![asked(2)]));
        s.see(WindowState { interrupted: true, ..Default::default() });
        assert!(s.stopped.is_some() && !s.rested);
        s.see(WindowState::default());
        assert!(s.stopped.is_none() && s.rested);
        // seen at work, its end says it
        s.rested = false;
        s.take(Msg::Turns(0, vec![asked(3)]));
        s.see(WindowState { working: true, ..Default::default() });
        s.take(Msg::Pane(0, "busy".into(), String::new()));
        assert!(s.busy && !s.rested);
    }

    #[test]
    fn a_message_said_before_a_stop_and_read_late_takes_it_not_away() {
        let turn = |n, kind: &str, text: &str, ago| Turn { n, kind: kind.into(), text: text.into(), at: types::rfc3339(now() - ago), ..Default::default() };
        let banner = || WindowState { interrupted: true, ..Default::default() };
        // sent from here, or by the other side: the terminal's session and the browser's know nothing of each other's.
        // The banner is still there as the turn is read, or gone already (a menu opened there).
        for (here, gone) in [(true, false), (true, true), (false, false), (false, true)] {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut s = Session::new(PathBuf::from("/x"), "claude".into(), Arc::default(), tx, rx);
            s.take(Msg::Pane(0, "done".into(), String::new()));
            s.take(Msg::Turns(0, vec![turn(1, "asked", "Count the till", 60), turn(2, "said", "Forty.", 50)]));
            if here {
                s.record_send("Sweep the shop", None, false);
                s.sent = Some(Instant::now() - SENT_GRACE);
            }
            // Esc in its own terminal, more than 2 s before the message is read
            s.see(banner());
            assert!(s.stopped.is_some() && !s.busy);
            s.stopped = Some(Instant::now() - Duration::from_secs(4));
            if gone { s.see(WindowState::default()); }
            s.take(Msg::Turns(0, vec![turn(3, "asked", "Sweep the shop", 6), turn(4, "said", "I begin at the door.", 5)]));
            s.see(WindowState::default());
            assert!(s.stopped.is_some() && !s.rested, "here: {here}, gone: {gone}");
            // gone on since, with the same words even
            s.take(Msg::Turns(0, vec![turn(5, "asked", "Sweep the shop", 0)]));
            s.see(WindowState::default());
            assert!(s.stopped.is_none(), "here: {here}, gone: {gone}");
        }
    }

    #[test]
    fn a_turn_from_elsewhere_read_just_before_a_stop_takes_it_not_away() {
        let asked = |n| Turn { n, kind: "asked".into(), at: types::rfc3339(now()), ..Default::default() };
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new(PathBuf::from("/x"), "claude".into(), Arc::default(), tx, rx);
        s.take(Msg::Pane(0, "done".into(), String::new()));
        s.take(Msg::Turns(0, vec![asked(1)]));
        // the other side's, read before its agent is seen at work; then Esc in its own terminal
        s.take(Msg::Turns(0, vec![asked(2)]));
        assert!(s.unseen_turn && s.stopped.is_none());
        s.see(WindowState { interrupted: true, ..Default::default() });
        s.see(WindowState::default());
        assert!(s.stopped.is_some() && !s.rested);
    }

    #[test]
    fn only_a_reply_read_takes_a_stop_by_the_old_banner_away() {
        let turn = |n, kind: &str, text: &str, ago| Turn { n, kind: kind.into(), text: text.into(), at: types::rfc3339(now() - ago), ..Default::default() };
        let banner = || WindowState { interrupted: true, ..Default::default() };
        let without = WindowState::default;
        let over = || Some(Instant::now() - SENT_GRACE);
        let stopped = || {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut s = Session::new(PathBuf::from("/x"), "claude".into(), Arc::default(), tx, rx);
            s.take(Msg::Pane(0, "done".into(), String::new()));
            s.take(Msg::Turns(0, vec![turn(1, "asked", "Count the till", 60)]));
            s.see(banner());
            assert!(s.stopped.is_some());
            s.stopped = Some(Instant::now() - Duration::from_secs(9));
            s
        };
        let sent = || {
            let mut s = stopped();
            s.typed("Sweep the shop", false);
            s
        };
        let (asked, said) = (|| turn(2, "asked", "Sweep the shop", 0), || turn(3, "said", "Swept.", 0));
        // answered before the next look at the screen, its reply read with it or after it
        for apart in [false, true] {
            let mut s = sent();
            if apart { s.take(Msg::Turns(0, vec![asked()])); }
            s.take(Msg::Turns(0, if apart { vec![said()] } else { vec![asked(), said()] }));
            s.see(banner());
            assert!(s.stopped.is_some(), "the old one is all that was seen");
            s.see(without());
            assert!(s.stopped.is_none() && s.busy && s.note.is_empty(), "apart: {apart}");
            s.sent = over();
            s.see(without());
            assert!(s.stopped.is_none() && !s.busy && s.rested, "apart: {apart}");
        }
        // its agent shows nothing for longer than SENT_GRACE, then its work
        let mut s = sent();
        s.sent = over();
        s.see(banner());
        s.see(WindowState { working: true, ..Default::default() });
        assert!(s.stopped.is_none() && !s.rested);
        // No reply to it: the words can stand in its box still, or Esc came before it was drawn. Then a look without the banner,
        // as of a menu opened there.
        let earlier = vec![turn(2, "asked", "Sweep the shop", 20), turn(3, "said", "I begin at the door.", 19)];
        for (why, read) in [("not read", vec![]), ("no reply", vec![asked()]), ("the same words, before the Stop", earlier), ("a reply to another", vec![said()])] {
            let mut s = sent();
            if !read.is_empty() { s.take(Msg::Turns(0, read)); }
            s.sent = over();
            s.see(banner());
            s.see(without());
            s.see(without());
            assert!(s.stopped.is_some() && !s.rested, "{why}");
        }
        // Esc in its own terminal, after a look without the old one; Stop pressed here, while the old one stands
        for pressed in [false, true] {
            let mut s = sent();
            s.take(Msg::Turns(0, vec![asked(), said()]));
            if pressed { s.stopping = Some(Instant::now()); } else { s.see(without()); }
            s.sent = over();
            s.see(banner());
            s.see(without());
            assert!(s.stopped.is_some() && !s.rested, "pressed: {pressed}");
        }
        // sent from the terminal, where it can still fail; by itself; a command
        let mut s = stopped();
        s.record_send("Sweep the shop", None, false);
        assert!(s.old_banner.is_none());
        for (words, waited) in [("Sweep the shop", true), ("/model", false)] {
            let mut s = stopped();
            s.typed(words, waited);
            assert!(s.old_banner.is_none(), "{words}");
        }
    }

    #[test]
    fn what_found_the_agent_at_work_on_anothers_message_is_tried_again_soon() {
        for (why, soon) in [(crate::acts::BUSY, true), ("mini is offline.", false)] {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut s = Session::new(PathBuf::from("/x"), "claude".into(), Arc::default(), tx, rx);
            s.take(Msg::Unsent(0, 0, Held::Queued("next".to_string().into(), "next".into(), false), why.into()));
            assert_eq!(s.queue.len(), 1, "it is first again");
            assert_eq!(s.retry.is_some_and(|t| t <= Instant::now() + SOON), soon, "{why}");
        }
    }

    #[test]
    fn nothing_that_waits_goes_by_the_screen_alone_before_its_hooks_were_read() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new(PathBuf::from("/x"), "claude".into(), Arc::default(), tx, rx);
        // opened on one at work, its screen caught half drawn
        s.see(WindowState { working: true, ..Default::default() });
        s.see(WindowState::default());
        assert!(!s.busy && !s.rested);
        s.take(Msg::Pane(0, "busy".into(), String::new()));
        assert!(s.busy && !s.rested);
        s.take(Msg::Pane(0, "done".into(), String::new()));
        assert!(!s.busy && s.rested);
        // one that did come to rest before they were read: what waits goes with them
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::new(PathBuf::from("/x"), "claude".into(), Arc::default(), tx, rx);
        s.see(WindowState { working: true, ..Default::default() });
        s.see(WindowState::default());
        s.take(Msg::Pane(0, "done".into(), String::new()));
        assert!(s.rested);
    }

    #[test]
    fn an_agent_is_up_once_its_prompt_shows() {
        assert!(!takes_words("claude", "Claude Code v2\n\nloading…"));
        assert!(takes_words("claude", "❯ \n  ? for shortcuts"));
        assert!(takes_words("claude", "❯ \n  ⏵⏵ auto mode on (shift+tab to cycle)"));
        assert!(takes_words("opencode", "┃ Build · gpt-5"));
        assert!(!takes_words("opencode", "┃ Build · No provider selected Connect a provider"));
    }

    #[test]
    fn launch_next_does_not_recheck_model() {
        if std::env::var_os("MALLEE_LAUNCH_NEXT_TEST").is_none() {
            let home = tempfile::tempdir().unwrap();
            let cfg = home.path().join("mallee");
            std::fs::create_dir_all(&cfg).unwrap();
            std::fs::write(cfg.join("models.toml"), "\"*:*fable*\" = \"never\"\n").unwrap();
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "session::tests::launch_next_does_not_recheck_model", "--nocapture"])
                .current_dir(home.path())
                .env("MALLEE_LAUNCH_NEXT_TEST", "1")
                .env("HOME", home.path())
                .env("XDG_CONFIG_HOME", home.path())
                .env("PATH", "")
                .env_remove("TMUX")
                .env_remove("TMUX_PANE")
                .env_remove("MALLEE_MUX_TMUX_SOCKET")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
            return;
        }
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut s = Session::new(std::env::current_dir().unwrap(), "agy".into(), Arc::new(Mutex::new(Default::default())), tx, std::sync::mpsc::channel().1);
        s.agents = vec![agents::AgentInfo {
            name: "agy".into(),
            installed: true,
            models: vec![agents::Model { id: "gemini-4-carbon-low".into(), label: "Gemini 4 Carbon (Low)".into(), ..Default::default() }],
            ..Default::default()
        }];
        s.launch_next(
            Starting { agent: "agy".into(), model: "hidden-shop-model".into(), effort: "high".into(), words: None, replaces: None, conv: None },
            vec!["agy".into()],
            None,
        );
        assert!(s.starting.is_some() && !s.note.contains("has no model"), "{}", s.note);
    }

    #[test]
    fn found_and_fork_use_agy_model_ending_instead_of_old_effort() {
        if std::env::var_os("MALLEE_AGY_EFFORT_TEST").is_none() {
            let home = tempfile::tempdir().unwrap();
            let cfg = home.path().join("mallee");
            std::fs::create_dir_all(&cfg).unwrap();
            std::fs::write(cfg.join("models.toml"), "").unwrap();
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "session::tests::found_and_fork_use_agy_model_ending_instead_of_old_effort", "--nocapture"])
                .current_dir(home.path())
                .env("MALLEE_AGY_EFFORT_TEST", "1")
                .env("HOME", home.path())
                .env("XDG_CONFIG_HOME", home.path())
                .env("XDG_CACHE_HOME", home.path().join("cache"))
                .env("PATH", "")
                .env_remove("TMUX")
                .env_remove("TMUX_PANE")
                .env_remove("MALLEE_MUX_TMUX_SOCKET")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
            return;
        }
        let agy_info = vec![agents::AgentInfo {
            name: "agy".into(),
            installed: true,
            efforts: vec!["low".into(), "high".into()],
            models: vec![
                agents::Model { id: "gemini-4-carbon-low".into(), label: "Gemini 4 Carbon (Low)".into(), ..Default::default() },
                agents::Model { id: "gemini-4-carbon-high".into(), label: "Gemini 4 Carbon (High)".into(), ..Default::default() },
            ],
            ..Default::default()
        }];
        // Case 2: found sets effort from the agy model's ending.
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut s = Session::new(std::env::current_dir().unwrap(), "agy".into(), Arc::new(Mutex::new(Default::default())), tx, std::sync::mpsc::channel().1);
        s.agents = agy_info.clone();
        s.effort = "low".into();
        s.found(ConversationHead { id: "shop-agy".into(), agent: "agy".into(), model: "gemini-4-carbon-high".into(), ..Default::default() });
        assert_eq!((s.model.as_str(), s.effort.as_str()), ("gemini-4-carbon-high", "high"));
        // Case 3: fork with a model named and no effort does not carry the old effort.
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut s = Session::new(std::env::current_dir().unwrap(), "agy".into(), Arc::new(Mutex::new(Default::default())), tx, std::sync::mpsc::channel().1);
        s.agents = agy_info;
        s.model = "gemini-4-carbon-high".into();
        s.effort = "high".into();
        s.fork(Some("agy"), Some("gemini-4-carbon-low"), None, None);
        assert_eq!((s.model.as_str(), s.effort.as_str()), ("gemini-4-carbon-low", "low"), "{}", s.note);
    }

    #[test]
    fn steering_an_acp_wired_thread_while_working_returns_busy() {
        use std::os::unix::process::CommandExt;
        let (id, dir) = crate::wired::fresh().unwrap();
        let mut child = std::process::Command::new("sleep").arg("30").process_group(0).spawn().unwrap();
        std::fs::write(dir.join("wire"), "acp").unwrap();
        std::fs::write(dir.join("session"), "ses_1").unwrap();
        std::fs::write(dir.join("pid"), child.id().to_string()).unwrap();
        std::fs::write(dir.join("in.jsonl"), "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"session/prompt\",\"params\":{\"sessionId\":\"ses_1\",\"prompt\":[{\"type\":\"text\",\"text\":\"hi\"}]}}\n").unwrap();
        crate::wired::open(&id, &[("mallee_agent", "grok"), ("mallee_state", "busy"), ("mallee_stream", &dir.to_string_lossy())]).unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let pane = mux::Pane { id: id.clone(), agent: "grok".into(), stream: dir.to_string_lossy().into_owned(), alive: Some(true), ..Default::default() };
        let target = Arc::new(Mutex::new(Target {
            epoch: 1,
            pane: id.clone(),
            agent: "grok".into(),
            opened: Some(Arc::new(pane)),
            ..Default::default()
        }));
        let mut s = Session::new(std::env::current_dir().unwrap(), "grok".into(), target, tx, rx);
        let err = s.phone_prompt("steer", true, false).unwrap_err();
        let _ = child.kill();
        let _ = child.wait();
        crate::wired::close(&id);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(err, crate::serve::Refusal::Busy(_)), "expected Busy, got {err:?}");
    }
}

/// After something is sent, how long the conversation is still once a reply
/// came for the reply to be done (one is written as it is said), and how long
/// the agent is taken for at work at most when nothing shows it.
pub const STILL: Duration = Duration::from_secs(2);

pub const AWAITS: Duration = Duration::from_secs(90);
const SENT_GRACE: Duration = Duration::from_millis(1500);
pub(crate) const STOP_TIMEOUT: Duration = Duration::from_secs(6);
const RESTS: Duration = Duration::from_millis(300);
const STALLED: Duration = Duration::from_secs(10);

/// The agent and model last chosen, kept as two lines, for mallee started with none named.
pub fn remember(agent: &str, model: &str) {
    let _ = choose(agent, model);
}
/// The same, picked in Settings: said when it could not be kept.
pub fn choose(agent: &str, model: &str) -> Result<(), String> {
    crate::files::write(&config_file("last"), &format!("{agent}\n{model}\n"))
}
pub fn last_chosen() -> Option<(String, String)> {
    let t = std::fs::read_to_string(config_file("last")).ok()?;
    let mut l = t.lines();
    let agent = l.next().filter(|a| !a.is_empty())?.to_string();
    Some((agent, l.next().unwrap_or("").to_string()))
}

/// What a session is opened with: the agent to follow (else the one running here, else the one last
/// chosen), and the model and effort it starts on.
#[derive(Default, Clone, Debug)]
pub struct Open {
    pub agent: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// a thread of its own: no agent running here joined, now or as one comes (a second mallee split beside the first)
    pub new: bool,
}

impl Session {
    pub(crate) fn phone(&self) -> bool {
        !self.preview && (self.sessions || self.koala_project.is_some())
    }

    /// Keep the SSH connection, model catalog and pollers. Everything else, including a
    /// pending answer and transcript, belongs to the old koala. Discard its late events.
    pub(crate) fn phone_home(&mut self) {
        self.unfollow();
        if let Some((root, project)) = self.koala_home.take() { (self.root, self.koala_project) = (root, Some(project)); }
        let mut t = self.target.lock().unwrap();
        *t = Target { epoch: t.epoch + 1, ..Default::default() };
        drop(t);
        let rx = std::mem::replace(&mut self.rx, std::sync::mpsc::channel().1);
        *self = Session {
            sessions: true, preview: false, dirty: true,
            new_layout_web: self.new_layout_web,
            koala_project: self.koala_project.take(),
            agents: std::mem::take(&mut self.agents),
            // (what is still typed says so on the channel kept)
            plan_replies: self.plan_replies,
            ..Session::new(self.root.clone(), String::new(), self.target.clone(), self.tx.clone(), rx)
        };
    }

    /// From there to a thread kept in `folder`. One in a checkout is told nothing of koala's home or project.
    pub(crate) fn phone_open(&mut self, folder: &str) {
        self.phone_home();
        if Path::new(folder) == self.root { return; }
        self.target.lock().unwrap().folder = folder.into();
        self.koala_home = self.koala_project.take().map(|project| (std::mem::replace(&mut self.root, folder.into()), project));
    }

    pub(crate) fn project_panes(root: &str, project: Option<&Path>) -> Vec<mux::Pane> {
        let mut panes = mux::panes(root);
        if let Some(project) = project {
            panes.retain(|p| {
                let tag = mux::tagged(&p.id, "koala_project");
                tag.is_empty() || Path::new(&tag) == project
            });
        }
        panes
    }

    /// A session for the folder mallee is in: its agent's pane joined where one runs here (MALLEE_JOIN names
    /// a Herdr terminal to adopt), and the background that follows it started. Nothing is started in a
    /// pane before something is said.
    pub fn open(open: Open) -> Result<Session, String> {
        Self::open_in_project(open, None)
    }

    pub fn open_in_project(open: Open, project: Option<PathBuf>) -> Result<Session, String> {
        let s = Self::open_with_pickers(open, true, project)?;
        s.watch(true);
        Ok(s)
    }

    // The terminal also needs the timeline on its home screen. A serve tab can wait for a pane.
    pub(crate) fn watch(&self, timeline: bool) {
        let (target, tx) = (self.target.clone(), self.tx.clone());
        let interactive = !self.phone();
        thread::spawn(move || screens(target, tx, interactive));
        let (target, tx, root) = (self.target.clone(), self.tx.clone(), self.root.to_string_lossy().into_owned());
        thread::spawn(move || poll_with_timeline(target, root, tx, timeline));
        if !interactive { return; }
        let (target, tx, root) = (self.target.clone(), self.tx.clone(), self.root.to_string_lossy().into_owned());
        thread::spawn(move || sub::watch(root, || target.lock().unwrap().pane.clone(), |pane, key, words| {
            let _ = tx.send(Msg::Sub(pane, key, words));
        }, |tabs, board| {
            let _ = tx.send(Msg::Tabs(tabs, board));
        }));
    }

    // Only the terminal needs the timeline and model picker.
    pub(crate) fn open_with_pickers(open: Open, pickers: bool, koala_project: Option<PathBuf>) -> Result<Session, String> {
        // the worktree and its branch, in one call of git
        // (a repository with no commit yet says its folder, then fails on HEAD);
        // outside git, the folder mallee is opened in, with no branch
        // and where its repository keeps what its worktrees share, in the same call
        // Koala's own directory is a hard boundary, even inside a dotfiles checkout.
        let said_by_git = if koala_project.is_some() { String::new() } else {
            Command::new("git").args(["rev-parse", "--path-format=absolute", "--git-common-dir", "--show-toplevel", "--abbrev-ref", "HEAD"])
                .output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
        };
        let mut said_by_git = said_by_git.lines().map(str::trim);
        let common = said_by_git.next().filter(|r| r.starts_with('/')).map(PathBuf::from);
        let in_git = said_by_git.next().filter(|r| r.starts_with('/')).map(String::from);
        let root = match &in_git {
            Some(r) => r.clone(),
            None => std::env::current_dir().map_err(|e| format!("mallee: the folder it is in: {e}"))?.to_string_lossy().into_owned(),
        };
        let branch = match said_by_git.next() {
            Some(b) if b != "HEAD" => b.to_string(),
            _ if in_git.is_none() => String::new(),
            // detached, or no commit yet: the branch it is on, if any
            _ => Command::new("git").args(["branch", "--show-current"]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default(),
        };

        // `mallee <agent>` joins that agent's pane when this worktree has one open; `mallee` alone, the agent
        // running here; with none, mallee opens on its home. Nothing is started before you say something.
        // none named: the one last chosen, on the model it was on
        let last = if open.agent.is_none() && open.model.is_none() { last_chosen() } else { None };
        let mut agent = open.agent.clone().or_else(|| last.as_ref().map(|l| l.0.clone())).unwrap_or_else(|| "claude".into());
        // a pane someone is looking at (a tmux client is on it) is theirs: not joined
        let mut said = String::new();
        // MALLEE_JOIN=<terminal>: an agent Herdr runs that mallee did not start, followed as one of its own
        let joined = std::env::var("MALLEE_JOIN").ok().filter(|t| !t.is_empty() && mux::through_hc());
        if let Some(t) = &joined {
            agent = hc::adopt(t, &root)?;
        }
        // the panes here, to join one: only now, for later the person may be writing to the agent this home names
        let here = if joined.is_some() || open.new { vec![] } else { Self::project_panes(&root, koala_project.as_deref()) };
        // one started ahead of any message, whose mallee went before it had one: nobody asked for it here
        let ahead = |p: &mux::Pane| !mux::tagged(&p.id, "ahead").is_empty();
        let desktop = if !pickers && koala_project.is_some() && !here.is_empty() {
            crate::koala::current(&here, open.agent.as_deref())
        } else { None };
        let mut phone_lease = None;
        let observing = desktop.map(|p| (p.pid, crate::koala::Target::of(p).conv));
        let mut pane = if let Some(p) = desktop {
            phone_lease = Some(mux::pane_lock(&p.id, "phone")?.ok_or("This koala is already open on a phone.")?);
            agent = p.agent.clone();
            p.id.clone()
        } else if let Some(t) = joined { t } else { match &open.agent {
            Some(a) => {
                let mine: Vec<&mux::Pane> = here.iter().filter(|p| p.agent == *a && p.parent.is_empty() && !mux::held_elsewhere(&p.id) && mux::alive(&p.id) && !ahead(p)).collect();
                let free = mine.iter().filter(|p| !p.watched).max_by_key(|p| p.window).map(|p| p.id.clone());
                if free.is_none() && !mine.is_empty() {
                    said = format!("{a} is open in window {} and someone is on it", mine[0].window);
                    if pickers { said.push_str(": ↑ joins it anyway"); }
                }
                free.unwrap_or_default()
            }
            // none named: an agent left running here that no other mallee follows is joined (the one last
            // chosen first, else the newest), its subs with it; with none, mallee opens on its home
            None => {
                let free: Vec<&mux::Pane> = here.iter().filter(|p| !p.agent.is_empty() && p.parent.is_empty() && !p.watched && !mux::held_elsewhere(&p.id) && mux::alive(&p.id) && !ahead(p)).collect();
                let pick = free.iter().filter(|p| p.agent == agent).max_by_key(|p| p.window).or_else(|| free.iter().max_by_key(|p| p.window));
                match pick {
                    Some(p) => {
                        agent = p.agent.clone();
                        p.id.clone()
                    }
                    None => String::new(),
                }
            }
        } };
        if observing.is_none() && !pane.is_empty() && !crate::koala::claim(&pane, koala_project.as_deref(), !pickers && koala_project.is_some())? {
            pane.clear();
        }
        crate::trace("pane chosen");
        let (tx, rx) = std::sync::mpsc::channel();
        let target = Arc::new(Mutex::new(Target {
            epoch: 1,
            observing,
            terminal: tmux::terminal(&pane),
            pane,
            conversation: String::new(),
            agent: agent.clone(),
            since: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) - 86400,
            ..Default::default()
        }));
        if pickers {
            let tx = tx.clone();
            thread::spawn(move || {
                agents::discover(|list| { let _ = tx.send(Msg::Agents(list)); });
            });
        }
        let root = PathBuf::from(root);
        let mut s = Session {
            koala_project,
            phone_lease,
            preview: pickers,
            skills: if pickers { slash::skills(&agent, &root) } else { Vec::new() },
            model: open.model.or_else(|| last.filter(|l| l.0 == agent).map(|l| l.1)).unwrap_or_default(),
            effort: open.effort.unwrap_or_default(),
            dirty: true,
            note: said,
            branch,
            common: common.unwrap_or_else(|| root.join(".git")),
            ..Session::new(root, agent, target, tx, rx)
        };
        let (agent, model) = (s.agent.clone(), s.model.clone());
        s.used(&agent, &model);
        Ok(s)
    }
}
