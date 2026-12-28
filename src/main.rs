//! mallee's terminal app: the screen over mallee's core (src/lib.rs).
//!
//! The agent itself (claude, codex, pi, opencode, agy) runs in a window of
//! mallee's own tmux session for the worktree. mallee reads its conversation
//! from the agent's own transcript, types what you say into its pane, reads
//! what it asks off its screen, and hands the conversation to another agent
//! with /harness. tmux.rs, readers/, asks.rs and handoff.rs are mallee's.

// what has no screen is mallee's library (src/lib.rs); named here as it was, for the screen's modules
pub use mallee::{agents, alone, asks, board, commands, compose, drafts, handoff, hc, headless, herdr, hooks, live, mcp, memory, models, places, mux, readers, recap, show, slash, sub, threads, tmux, types};
pub use mallee::session::*;
use mallee::plan::{Reply, Said};
use mallee::transcript::dropped_image;
#[cfg(test)]
mod no_tmux;
mod ask_card;
mod browser;
mod cut;
mod factory_cli;
mod routine;
mod frame;
mod grid;
mod hosted;
mod in_hand;
use mallee::key_cli;
use mallee::keys;
mod nav;
mod next;
mod pages;
mod popups;
mod projects;
mod review;
mod right;
mod sidebar;
mod stop;
mod stop_all;
mod subs;
mod tabs;
mod terminals;
use mallee::tui;
mod update;
mod usage_cmd;
mod view;

use next::{Queued, Telling};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use ratatui::crossterm::event::{self, Event as Term, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::DefaultTerminal;

use types::{ConversationHead, Turn};
use readers::Conversation;
use slash::Item;

const HELP: &str = "↑ on an empty prompt: up into the thread, line by line (on the home: the repository's threads) · Tab: the agents and their models\n\
⌃P, or ⌃K on an empty prompt: agent, model and effort; typing finds models, commands with their keys, threads and files · / mallee's commands, the agent's own, skills, and two letters on, every agent's models\n\
Enter sends, and steers it while it works · ⌥Enter waits for its turn to end · ⌥↑ takes the queue back · ⇧Enter or ⌃J a new line\n\
⌃Q by default, then c new tab · p/n previous/next · l last · | right · - down · arrows move · z zoom · b sidebar · e enter sidebar · f focus tree · v agent terminal\n\
⌃L Inbox · ↑↓ and Enter choose an answer · Space toggles checkboxes · ⌃Z L threads · ⌃Z D recover draft · ⌃Z R reconnect · ⌃Z i right sidebar (1–4 files, changes, review, notes)\n\
Esc stops it · ⌃G reads it (v chooses, y copies, c comments, m remembers) · ⌃S its subs · ⌃F forks its thread to a sub · ⌃←→ goes between it and them · ⌃O tool calls · ⌃T thinking · ⌃\\ its own screen and back\n\
⌃R review (O pick a review or pull request · R first pass · s side by side · /fix send findings) · ⌃⌥H the chat, ⌃⌥L the review · ⌃P agent and model · @ a file · ⌃Z then: p projects · w worktrees · n new worktree · j jobs · s stack · b toggle sidebar · e focus sidebar · v review · a agent · m model · o own screen · q queue · ? this\n\
Branch stack · ↑↓ select · Enter switch · n new layer · i insert · r restack · v review · p copy PR commands · x twice take out · Esc back\n\
⌃C clears, stops, or twice quits · PgUp/PgDn scroll";

/// What a click can land on, as the screen was last drawn.
/// The rules that can be dragged: mallee's beside a review, the review's files, the navigation, the agents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge { Review, Files, Nav, Agents }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HomeAction { Inbox, Resume, NewWorktree, Projects, Commands }

const BEHIND: &str = "Open this review from its own thread to send its agent something";

/// How much of the plan beside the thread was shown so far: of these words, laid out so wide, down to which row, and whether all of it.
#[derive(Default)]
pub struct PlanSeen { text: String, wide: u16, rows: usize, whole: bool }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// a sidebar menu's row: in its submenu, and which
    SideMenu(bool, usize),
    /// × on the row of the one worktree a project shows
    SideAll(usize),
    /// a key of the focused sidebar's, as a button
    SideKey(KeyCode),
    /// a rule between two parts, to drag
    Edge(Edge),
    /// home's "needs you": an agent of a worktree, by its place in App::dash_rows
    Needs(usize),
    /// home's i-th note changed since you read it
    NoteNew(usize),
    /// home's way to the koala agent
    MalleeAgent,
    /// the note that offers a terminal
    Offered,
    Home(HomeAction),
    /// the agent's plan for review beside the thread: its words (to scroll), Start, its ×
    PlanBody,
    /// a line of the plan, by its place in App::plan_lines: a click comments on it
    PlanLine(usize),
    PlanStart,
    PlanClose,
    /// a thread home lists, by its place in App::recent
    RecentThread(usize),
    Leader(char),
    Control(char),
    /// a [[buttons]] entry of tui.toml, by its place
    Custom(usize),
    Choice(usize),
    StackKey(KeyCode),
    Machines,
    RefreshMachines,
    ToggleLeft,
    TurnStats,
    /// ⌃Z's keys, as the key shows them
    ShowKeys,
    LayoutPage(tui::Page),
    LayoutExample(usize),
    LayoutRow(usize, KeyCode),
    LayoutKey(KeyCode),
    Palette,
    Document(usize),
    CloseDocument(usize),
    Popups,
    Job(usize),
    /// a terminal, job or preview tab's button, or the jobs popup's
    Term(terminals::Act),
    Shortcut(char),
    Terminal,
    Native,
    Shell,
    Draft(usize, usize),
    Send,
    /// the stop menu, and what is chosen in it
    Stop,
    StopAct(stop::Act),
    HaltAct(stop_all::Act),
    /// the line at the sidebar's foot
    HaltOpen,
    Latest,
    Question(usize),
    /// a place on the page shown, by its own number
    Page(u32),
    Inbox(usize),
    InboxAnswer(u64),
    InboxConfirm,
    RefreshInbox,
    Back,
    Worktree(usize, KeyCode),
    /// an agent on the dock over a thread not begun: taken
    Dock(usize),
    /// the agent and model at the right of the card: the ribbon
    Picker,
    /// a message waiting for the turn: back into the field
    Chip(usize),
    /// one of the two agents a switch that was cut off left; None: the one chosen stays
    Stays(Option<usize>),
    /// the switch that waits, taken back; the word of one that failed, put away
    SwitchBack,
    /// a row of the / or @ menu
    Menu(usize),
    /// a conversation on the timeline
    Timeline(usize),
    Archive,
    /// what was done before an answer, folded to a ▸ line: opens them all, or folds them again
    Fold,
    /// a line of the thread that does its own thing: a sub's, an answer to it, what is under it; by its
    /// key (view::row_id), which names the question an answer is for
    Row(u64),
    /// the agent's mode, as a chip in the card: its modes; a mode of them: taken
    Mode,
    /// the mallee's line, saying a recap: opens it under the line, or folds it
    Recap,
    ModeRow(usize),
    /// an agent on the ribbon, and a model of the one in hand
    Agent(usize),
    Model(usize),
    Effort(usize),
    Search,
    /// a row of the switch panel under its choices, or the choices taken
    RibbonRow(Row),
    /// an answer to what the agent asks
    Answer(u64),
    QuestionBody,
    AnswerText(usize, usize),
    AnswerBack,
    AddNote,
    ResetChecks,
    Submit,
    /// a row of the subs' panel: the main agent, or a sub
    /// a subagent the agent shown sent, in the agents column: its thread, in place (which of its subagents)
    Sub(usize),
    /// a row of the left sidebar: picked and opened
    Left(usize),
    RightSection(right::Section),
    RightRow(usize),
    RightBody,
    Tab(usize),
    /// the subs' count on the title line: their panel
    Subs,
}

/// What grows out of the prompt besides a / or @ menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Overlay {
    None,
    /// ↑: the repository's conversations
    Timeline,
    /// tab: the agents, and the one in hand's models
    Ribbon,
    /// shift+tab, or a click on the mode: the agent's modes
    Modes,
    /// ⌃W: every machine and its worktrees
    Places,
    /// ⌃S: the main agent and its subs, how each works; ⏎ goes into one's chat
    Subs,
    /// /memory: what every agent here starts with; typed, a fact to keep
    Memory,
    /// /stack: base first, as in the sidebar
    Stack,
    /// the new-worktree card: a branch, where from, on which machine, with what, and a first task
    NewWorktree,
    /// ⌃K on an empty card: every command, with its keys, then the conversations here; typed, narrowed
    Palette,
    /// ⌃⌥| (right, true) or ⌃⌥- (down): what a new pane of tmux's or Herdr's beside mallee holds
    Split(bool),
}

/// A row of the switch panel: a choice, or what can be done with the conversation, by its name. Those come and go while the
/// panel is open, and a key or a click means the one that was seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row { Agent, Model, Effort, Does(&'static str) }

/// The agent's terminal in a tmux pane beside mallee; its own screen where there is no tmux.
const SPLIT_TERMINAL: &str = "Agent terminal in a split";
/// The panel's row that sends the agent its own /clear or /new.
const CLEAR: &str = "Clear this thread";

/// What a command about a thread was called, so that typing the old word still finds it.
fn old_words(name: &str) -> String {
    if name.to_lowercase().contains("thread") { name.to_lowercase().replace("thread", "conversation") } else { String::new() }
}

/// ⌃K's commands: what each is called, and its keys as keys.toml writes them (or the command that does it).
pub const COMMANDS: &[(&str, &str)] = &[
    ("Threads here", "ctrl-z l"),
    ("New thread", ""),
    ("koala · runs your agents everywhere", ""),
    ("Show the plan", ""),
    ("Read the thread", "ctrl-g"),
    ("Switch agent and model", "ctrl-p"),
    ("Mode", "shift-tab"),
    ("Review changes", "ctrl-r"),
    ("Stack", "/stack"),
    ("Projects and worktrees", "/projects"),
    ("Switch worktree", "prefix w"),
    ("New worktree", "/worktree"),
    ("Toggle sidebar", "prefix b"),
    ("Focus sidebar", "prefix e"),
    ("Focus worktree / show all", "prefix f"),
    ("Show one worktree", ""),
    ("Jobs and servers", "ctrl-z j"),
    ("Popups", "/popup"),
    ("Open in the browser", "ctrl-z k"),
    ("Close mallee in the browser", "/web stop"),
    ("Agent commands", "ctrl-z /"),
    ("Reconnect", "ctrl-z r"),
    ("Keyboard shortcuts", "f1"),
    ("Agent hooks", "/mallee-hooks"),
    (keys::SETTINGS, "ctrl-z ,"),
    ("Open folder", "/open"),
    ("Recover private draft", "ctrl-z d"),
    ("Inbox · agents needing attention", "ctrl-l"),
    ("Usage", "ctrl-z %"),
    ("Team threads · experimental", ""),
    ("Links and bookmarked files", "/links"),
    ("Terminal", "/terminal"),
    ("Split right: a pane beside", "/split"),
    ("Split down: a pane under", "/split down"),
    // (the sidebar's own rows, so that typing what you see there finds it)
    ("Notes", ""),
    ("Designs", ""),
    ("Machines", ""),
    ("Right sidebar · Files, Changes, Review, Notes", "ctrl-z i"),
    ("Agents, board, memory", "ctrl-s"),
    ("Stop the turn, the agent or the thread", "ctrl-x"),
    ("Stop all agents", "ctrl-z !"),
    ("Places on every machine", "ctrl-w"),
    ("The agent's own screen", "ctrl-\\"),
    ("Close its terminal, drive it over its protocol", ""),
    (SPLIT_TERMINAL, ""),
    ("Fork this thread", "ctrl-f"),
    ("Recap the thread", "/recap"),
    ("Memory", "/memory"),
    ("Switch Chat / Canvas", "ctrl-n"),
    ("Toggle turn stats · time, tokens and cost", ""),
    ("Show or fold tool calls", "ctrl-o"),
    ("Show or fold thinking", "ctrl-t"),
    ("Paste an image", "ctrl-v"),
    ("Archived threads", ""),
    ("Edit keys…", ""),
    ("Quit", "ctrl-d"),
];

/// The look at a thread that the person is asked whether to delete.
struct DeleteLook {
    thread: String,
    n: u64,
    /// the sidebar's question, else ⌥X
    menu: bool,
    /// `kept::written`; None: opencode is being asked for it, beside the screen
    seen: Option<Result<String, String>>,
}

/// A thread being deleted, and what stops once it is.
struct Leaving {
    head: ConversationHead,
    subs: Vec<mux::Pane>,
    /// its agent's pane, and whether the row was an agent's own
    own: Option<(mux::Pane, bool)>,
}

const LOOKING: &str = "looking at opencode's messages…";

/// Another mallee is asked for this thread; the one in hand stays usable until it answers.
struct Asking {
    thread: String,
    /// the pane in hand as it was asked for
    from: String,
    /// keys went somewhere since
    typed: bool,
}

#[derive(Default)]
struct Help {
    hooks: Option<hooks::Status>,
    refresh: Option<ratatui::layout::Rect>,
    filter: String,
    offset: usize,
    page: usize,
}

impl Help {
    fn hooks() -> Self { Self { hooks: Some(hooks::status()), ..Self::default() } }
}

/// The new-worktree card: what is typed and chosen on each row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewWt {
    /// the row with the keys: 0 branch, 1 from, 2 on, 3 with, 4 first task
    pub row: usize,
    /// New sibling folders are named from the main root, even when we branch from a linked checkout.
    pub root: String,
    pub checkout: String,
    pub names: mallee::branch::Names,
    pub branch: compose::Composer,
    pub task: compose::Composer,
    pub command: compose::Composer,
    /// typed while it is made: the first message of the thread there
    pub first: compose::Composer,
    /// the base, then the branch here (where it is another)
    pub from: Vec<String>,
    pub from_i: usize,
    /// Local, then the machines Mallee reaches.
    pub on: Vec<String>,
    pub on_i: usize,
    /// Open in Mallee, start an agent, or run a shell.
    pub with: Vec<String>,
    pub with_i: usize,
    pub busy: bool,
    pub error: String,
}

impl NewWt {
    fn fits(width: u16, height: u16) -> bool {
        width >= 32 && height >= 9
    }

    fn rows(&self) -> usize {
        if self.on.is_empty() { 2 } else if self.with_i == 0 { 4 } else { 5 }
    }

    fn shell(&self) -> bool {
        self.with.get(self.with_i).is_some_and(|a| a == "shell")
    }

    fn field(&mut self) -> Option<&mut compose::Composer> {
        match self.row {
            0 => Some(&mut self.branch),
            4 if self.shell() => Some(&mut self.command),
            4 => Some(&mut self.task),
            _ => None,
        }
    }

    fn paste(&mut self, text: &str) {
        if self.busy { return self.first.insert(&text.replace("\r\n", "\n").replace('\r', "\n")); }
        let text = text.trim_end_matches(['\r', '\n']);
        self.error.clear();
        if text.chars().any(char::is_control) {
            self.error = "Paste a single line".into();
        } else if self.row == 0 {
            self.branch.insert(&text.replace(' ', "-"));
        } else if let Some(field) = self.field() {
            field.insert(text);
        }
    }
}

/// A row found by typing in the panel: a model, a command, or a conversation here (by its id).
#[derive(Clone, Debug, PartialEq)]
pub enum Go {
    /// an agent and one of its models
    Model(String, String),
    /// one of the panel's own rows
    Does(&'static str),
    Worktree(String, String),
    Agent(String),
    Machine(String, usize, bool),
    Connect(String),
    Draft(String, PathBuf),
    Link(String, view::Link),
    Do(&'static str, &'static str),
    Thread(String),
    /// the thread here carried to a machine (its branch, work and conversation) and taken up there
    Carry(String),
    /// a [[buttons]] entry of tui.toml: its label, its place
    Button(String, usize),
    Popup(popups::Popup),
    /// a thread of any repository that says what is typed: what is shown, its folder, its id
    Found(String, String, String),
    /// a fact of memory: what is shown, the thread it came from ("" for none)
    Fact(String, String),
    /// a file of this repository, by its path in it
    File(String),
    /// a note: what is shown, its .md file
    Note(String, PathBuf),
    Document(String, tabs::Tab),
    Shared(String, Option<mallee::web::terminal::Shared>),
}

/// A checkout keeps its identity when the diagnostics above it reflow or refresh.
#[derive(Clone, PartialEq)]
enum PlaceRow {
    Machine(String, usize),
    Checkout(String),
}

impl PlaceRow {
    fn index(&self, rows: &[Self]) -> usize {
        // When a wider window needs fewer lines, keep the same machine in view.
        rows.iter().rposition(|row| match (self, row) {
            (Self::Machine(a, line), Self::Machine(b, i)) => a == b && i <= line,
            _ => self == row,
        }).unwrap_or(0)
    }
}

fn place_target(machine: &str, wt: &places::Worktree) -> String {
    match machine {
        "local" => wt.name.clone(),
        "projects" => format!("project:{}", wt.path),
        _ => format!("{}@{machine}", wt.name),
    }
}

/// What mallee found of the worktrees and machines, as last read.
#[derive(Default, Debug, Clone)]
pub struct PlaceState {
    pub standing: places::Standing,
    pub worktrees: Vec<places::Worktree>,
    /// alone: the other projects mallee has been opened in (their folders), the last opened first
    pub projects: Vec<String>,
    pub inbox: Vec<places::Worktree>,
}

impl DashRow {
    pub fn key(&self) -> &str { &self.key }
    fn actor(&self) -> &str { if self.window.is_empty() { &self.agent } else { &self.window } }
    fn needs_you(&self) -> bool {
        !self.here && !self.agent.is_empty() && matches!(self.state, "asks" | "done")
    }
}

impl PlaceState {
    /// This folder's worktree, as mallee knows it.
    pub fn here(&self, root: &str) -> Option<&places::Worktree> {
        self.worktrees.iter().find(|w| w.path.trim_end_matches('/') == root.trim_end_matches('/'))
    }

    /// Every place: each machine (this one first) with its worktrees, and whether it answers.
    /// Worktrees an agent made for itself (under .claude/worktrees) are not places of yours.
    pub fn places(&self) -> Vec<(String, bool, Vec<places::Worktree>)> {
        let mine = |w: &&places::Worktree| !w.path.contains("/.claude/worktrees/");
        let mut out = vec![("local".to_string(), true, self.worktrees.iter().filter(mine).cloned().collect())];
        for m in self.standing.machines.iter().filter(|m| m.name != "local") {
            let wts = m.worktrees.iter().filter(mine).cloned().collect();
            out.push((m.name.clone(), m.answers == Some(true), wts));
        }
        // alone, the projects mallee keeps: one opens mallee there
        if !self.projects.is_empty() {
            let name = |p: &String| p.rsplit('/').next().unwrap_or(p).to_string();
            out.push(("projects".into(), true, self.projects.iter().map(|p| places::Worktree { name: name(p), path: p.clone(), ..Default::default() }).collect()));
        }
        out
    }

    /// What a worktree's agent is doing, as standing says: asks you, works, done unread, or nothing.
    pub fn state(&self, worktree: &str, machine: &str) -> Option<(&'static str, &places::Signal)> {
        let at = |s: &&places::Signal| s.worktree == worktree && (s.machine == machine || (machine == "local" && s.machine.is_empty()));
        let st = &self.standing;
        st.waiting.iter().find(at).map(|s| ("asks you", s)).or_else(|| st.working.iter().find(at).map(|s| ("working", s))).or_else(|| st.done_unread.iter().find(at).map(|s| ("done", s)))
    }
}

/// A line of the dashboard: a worktree, where it is, its agent and what that does.
#[derive(Clone, Debug)]
pub struct DashRow {
    /// Pane identity stays stable when a sibling in the same window closes.
    key: String,
    pane: String,
    /// name, or name@machine
    pub target: String,
    pub name: String,
    pub machine: String,
    pub up: bool,
    pub path: String,
    pub branch: String,
    pub agent: String,
    /// its agent's window, as mallee names it
    pub window: String,
    /// asks, working, done, rest
    pub state: &'static str,
    pub line: String,
    pub since: String,
    /// work not yet committed there
    pub dirty: bool,
    pub added: u64,
    pub deleted: u64,
    /// the worktree this mallee is in: its agent is the main one
    pub here: bool,
    /// of another repository: known by what mallee says stands there, and only gone to
    pub foreign: bool,
}

/// How long after a question answered elsewhere (in the browser, on a phone) is gone a key or a click can still be meant for it.
const CLOSED: Duration = Duration::from_millis(700);

/// This long or longer from one step of its loop to the next, where a quarter second is usual: this window stood still
/// (suspended, hung, or the computer slept). What it shows is from before, and another question can stand there by now, in the
/// same words. A slow computer is slow at each step, and adds up to more without that.
const PAUSE: Duration = Duration::from_secs(1);
/// A step as long as this always counts. A shorter one doesn't within `AGAIN` of the last that did: over a slow line each drawing
/// can take a second, and nothing could ever be answered.
const HUNG: Duration = Duration::from_secs(4);
const AGAIN: Duration = Duration::from_secs(10);
/// How long after that its keys can still be meant for the old one, and a new look at the screen may be on its way.
const AWAKE: Duration = Duration::from_millis(1500);
pub(crate) const STOOD: &str = "This window stood still for a while. Look, then choose again.";

fn inbox_key(machine: &str, path: &str, pane: &str) -> String {
    format!("{machine}:{path}#{pane}")
}

/// Reads what the dashboard shows of each worktree here, while it is open: every second and a half
/// its agent's screen, every nine its newest conversation.
fn watch_details(watch: Arc<Mutex<(bool, String, Vec<Watched>, Vec<String>)>>, tx: Sender<Msg>) {
    thread::spawn(move || {
        let mut round = 0u32;
        let mut history = Vec::new();
        let mut reading: Option<thread::JoinHandle<Vec<Conversation>>> = None;
        loop {
            let (on, _, places, _) = watch.lock().unwrap().clone();
            if on {
                let mut out = HashMap::new();
                let panes = mux::all_panes();
                // Live questions must not wait for every agent's transcript index.
                if reading.as_ref().is_some_and(|j| j.is_finished()) && let Some(job) = reading.take() {
                    history = job.join().unwrap_or_default();
                }
                if round.is_multiple_of(6) && reading.is_none() {
                    let mut paths: Vec<_> = places.iter().filter(|p| !p.remote).map(|p| p.path.clone()).collect();
                    paths.sort();
                    paths.dedup();
                    if !paths.is_empty() { reading = Some(thread::spawn(move || readers::list_all(&paths))); }
                }
                for Watched { target, path, agent, remote, pane, .. } in &places {
                    // SSH previews arrive with the machine list, off this thread.
                    if *remote { continue; }
                    let mut d = Detail::default();
                    let session = tmux::session(path);
                    if let Some(p) = panes.iter().find(|p| if pane.is_empty() {
                        p.session == session && (agent.is_empty() || p.agent == *agent)
                    } else { p.id == *pane && p.agent == *agent }) {
                        if mallee::wired::is(&p.id) {
                            d = mallee::wired::detail(&p.id);
                        } else {
                            let screen = mux::capture(&p.id);
                            d = detail_of(&p.agent, &screen);
                            // (each screen: a question that was answered is let go once it is seen gone)
                            let asks = asks::on_pane(&p.id, &p.agent, &screen);
                            d.asks = d.asks.and(asks);
                            d.pane = p.id.clone();
                        }
                        d.about = p.task.clone();
                        d.thread = if p.agent_session.is_empty() { &p.conv } else { &p.agent_session }.clone();
                    }
                    // Without a thread ID, a sibling's latest conversation cannot identify this sub.
                    if let Some(c) = history.iter().find(|c| c.cwd == *path && c.agent == *agent
                        && if d.thread.is_empty() { d.about.is_empty() } else { c.id == d.thread }) {
                        if !c.asked.is_empty() { d.about = c.asked.clone(); }
                        if d.said.is_empty() { d.said = c.said.clone(); }
                    }
                    out.insert(target.clone(), d);
                }
                round += 1;
                if tx.send(Msg::Details(out)).is_err() {
                    return;
                }
            }
            thread::sleep(Duration::from_millis(1500));
        }
    });
}

/// Starts an agent in a new pane and waits, off the screen's thread, until
/// its screen has settled: drawn, and the same for a moment.
/// How well a query matches: its letters in order, case aside; the lower the
/// closer (all of it together, then the shortest stretch holding them), None
/// when it does not.
/// The models of the agents that what is typed finds: (the agent's place, the model), the closest first,
/// each word matching the agent or the model, one used (`recent`) first among equals.
fn found_models(q: &str, agents: &[(String, Vec<String>)], recent: &[(String, String)]) -> Vec<(usize, String)> {
    let mut found = vec![];
    for (ai, (a, models)) in agents.iter().enumerate() {
        for m in models.iter().filter(|m| !m.is_empty()) {
            let text = format!("{a} {m}");
            // a word's letters spread far apart (neon in nemotron-3.5-lightning) is no match
            let score: Option<usize> = q.split_whitespace().map(|w| fuzzy(w, &text).filter(|s| *s < 1000 || *s <= 1001 + w.chars().count() * 3 / 2)).sum();
            if let Some(s) = score {
                let used = recent.iter().any(|(x, y)| x == a && y == m);
                found.push((s * 2 + usize::from(!used), ai, m.clone()));
            }
        }
    }
    // (the name typed whole, then one that begins so, then one that has every word as typed, then scattered letters)
    let typed = q.trim().to_lowercase();
    found.sort_by_cached_key(|(score, a, m)| {
        let (name, text) = (m.to_lowercase(), format!("{} {m}", agents[*a].0).to_lowercase());
        let rank = if name == typed { 0 } else if name.starts_with(&typed) { 1 } else if typed.split_whitespace().all(|w| text.contains(w)) { 2 } else { 3 };
        (rank, *score)
    });
    found.into_iter().map(|(_, a, m)| (a, m)).collect()
}

fn fuzzy(query: &str, text: &str) -> Option<usize> {
    let (q, t) = (query.to_lowercase(), text.to_lowercase());
    if let Some(at) = t.find(&q) {
        return Some(at);
    }
    let tc: Vec<char> = t.chars().collect();
    let mut best: Option<usize> = None;
    // the shortest stretch holding the letters in order, from each place the first one is
    for (start, c) in tc.iter().enumerate() {
        if !q.starts_with(*c) {
            continue;
        }
        let mut i = start;
        let mut ok = true;
        for qc in q.chars() {
            match tc[i..].iter().position(|c| *c == qc) {
                Some(k) => i += k + 1,
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            best = Some(best.map_or(i - start, |b| b.min(i - start)));
        }
    }
    best.map(|span| 1000 + span)
}

fn checkout_pane(panes: &str, dir: &str, follower: Option<&str>) -> Option<String> {
    panes.lines().filter_map(|line| {
        let mut cols = line.splitn(4, '\t');
        let (id, pid, program, path) = (cols.next()?, cols.next()?, cols.next()?, cols.next()?);
        if path != dir || pid.is_empty() { return None; }
        if let Some(wanted) = follower && (pid != wanted || program != "mallee") { return None; }
        let rank = match program {
            "mallee" => 0,
            "tmux" | "nvim" | "vim" => 1,
            "bash" | "zsh" | "sh" | "fish" => 2,
            _ => return None,
        };
        Some((rank, id))
    }).min_by_key(|p| p.0).map(|(_, id)| id.to_string())
}

#[test]
fn exact_thread_or_the_checkout_in_the_host_session() {
    let tabs = "%1\t11\tbash\t/tools lab\n%2\t22\tnvim\t/tools lab\n%3\t33\tmallee\t/tools lab\n%4\t44\tmallee\t/tools lab";
    assert_eq!(checkout_pane(tabs, "/tools lab", None).as_deref(), Some("%3"));
    assert_eq!(checkout_pane(tabs, "/tools lab", Some("44")).as_deref(), Some("%4"));
    assert_eq!(checkout_pane(tabs, "/tools lab", Some("")).as_deref(), None);
    assert_eq!(checkout_pane(tabs, "/tools", None), None);
    assert_eq!(checkout_pane("%1\t11\tnvim\t/tools", "/tools", None).as_deref(), Some("%1"));
}

// ---- the app ----

const CHOOSE_FIRST: &str = "Your words are in the message box. To answer, press ↑↓ or a number.";
/// A choice, or the Send, of a sub's card: which choice it would send says nothing of where it stands.
fn card_line(key: &str) -> Option<&str> {
    if key.starts_with("send|") { key.rsplit_once('|').map(|(at, _)| at) } else { Some(key).filter(|k| k.starts_with("pick|")) }
}

const CLICK_FIRST: &str = "Nothing was sent. Click a choice first, then Send.";
const ASKS_ANEW: &str = "Another question now. Look, then choose.";
const CHOOSE: &str = "Choose first, with an arrow or a number.";
const CARD_GONE: &str = "That question is gone. Esc, then Enter sends your message.";
const CARD_MOVED: &str = "The card just moved. Nothing was done. Try again.";
/// Why a sub's card did nothing, said in it in place of how it gets the keys.
const CARD_REFUSED: [&str; 4] = [CLICK_FIRST, CHOOSE, ASKS_ANEW, CARD_MOVED];
const ON_ITS_WAY: &str = "The answer before is still on its way.";
/// Enter where nothing was chosen, or a choice made before the question stood there for a moment.
const CHOOSE_ONE: &str = "Nothing was sent. Choose an answer first.";
const JUST_SHOWN: &str = "This question just appeared. Nothing was sent. Try again.";
const CHOOSE_AGAIN: &str = "The question changed. Choose again.";
const SWITCH_AFTER: &str = "Answer the question first, then switch the agent or model.";
const EARLY: &str = "That number came too soon and was not taken. Choose again.";
pub(crate) const LOOK_AGAIN: &str = "It may have arrived. Look, then choose it again.";

/// Question input never borrows the follow-up draft.
#[derive(Default)]
struct Question {
    pick: Option<usize>,
    ticks: Option<Vec<bool>>,
    words: Option<compose::Composer>,
    /// the words are a comment on a line of the plan, never an answer of their own
    on_plan: bool,
    /// its words have gone to the agent
    sent: bool,
    paused: Option<compose::Composer>,
    /// the numbers just typed, that chose an option: typed on at once they begin words of your own ("10 minutes")
    digits: String,
    /// they are only the number of those words themselves
    own_digit: bool,
    offset: std::cell::Cell<usize>,
    overflow: std::cell::Cell<usize>,
    offscreen: std::cell::Cell<bool>,
    /// where its Send was last drawn, and since when: a click right after it came, moved or grew was meant for what stood there
    send: std::cell::Cell<Option<(ratatui::layout::Rect, Instant)>>,
    /// rows PageUp and PageDown go: all but one of those its text has
    page: std::cell::Cell<usize>,
    /// how far its text was shown, row after row from the first, at that width; and that all of it was, once
    read: std::cell::Cell<(u16, usize)>,
    whole: std::cell::Cell<bool>,
    /// claude's plan as it was drawn over its question: another is read anew
    plan: std::cell::RefCell<Option<String>>,
    /// its plan couldn't be read when last looked at (`App::there`)
    blind: bool,
    /// blank rows its card has room for: 1 over what sends the answer, 2 between the choices as well
    air: std::cell::Cell<u8>,
    /// its choices are mallee's own (`App::there`), and have no numbers
    bare: std::cell::Cell<bool>,
    /// no agent cursor stands on a choice: a thread with no terminal
    no_cursor: std::cell::Cell<bool>,
    missing_since: Option<Instant>,
    follow: std::cell::Cell<bool>,
    /// the question last drawn, of which pane, and the choice in hand on it: what a key or a click answers
    shown: std::cell::RefCell<Option<(String, types::Asks, u64)>>,
    /// the card was given the keys, by an arrow or a click; the message box had words in it, or took a key since
    given: bool,
    /// something was chosen, and then the question changed: nothing goes till something is chosen in this one
    stale: bool,
    /// it was this window that stood still: the question needn't have changed
    stood: bool,
    /// an answer to the question before is still on its way: refused, it leaves this one stale
    pending: bool,
    /// its answer came back: a key may have gone all the same, and be read late. None goes till something is chosen, or written, anew
    refused: bool,
    /// so it was because its agent hasn't taken an answer yet (asks::ANSWERED), this one or the one before
    held: bool,
    /// since when its choices stand on this screen (`App::too_soon`)
    up: std::cell::Cell<Option<Instant>>,
    typing: bool,
    sending: bool,
    /// A navigation choice can leave its menu up. Never save an Escape for a later screen.
    menu: Option<(types::Asks, u64, Instant, u64)>,
    error: Option<String>,
}

impl Question {
    /// Nothing was chosen in it here: what its agent has marked or ticked itself is no choice, and Enter alone answers nothing.
    /// (Words of your own are an answer; a note goes with a choice.)
    fn unchosen(&self, a: &types::Asks) -> bool {
        (if a.ticked.is_empty() { self.pick.is_none() } else { self.ticks.is_none() }) && (self.words.is_none() || asks::takes_note(a))
    }

    fn too_soon(&mut self) -> bool { self.wait_if_new(CHOOSE_ONE) }

    /// It hasn't stood here for a moment: a key or a click can be meant for what was here before, an agent's question
    /// or none. Each such one begins the moment anew, so a key held down never counts.
    fn wait_if_new(&mut self, why: &str) -> bool {
        if self.up.get().is_some_and(|t| t.elapsed() >= CLOSED) { return false; }
        self.up.set(Some(Instant::now()));
        (self.pick, self.ticks) = (None, None);
        self.error = Some(why.into());
        true
    }

    fn edited_checks(&self, a: &types::Asks) -> bool {
        self.ticks.as_ref().is_some_and(|checks| *checks != a.ticked)
    }

    fn reset_checks(&mut self) {
        self.ticks = None;
        self.error = None;
    }

    fn scroll(&self, rows: isize) {
        self.follow.set(false);
        // several keys before one drawing pass no row by unshown
        let far = if self.whole.get() { self.overflow.get() } else { self.overflow.get().min(self.read.get().1) };
        self.offset.set(self.offset.get().saturating_add_signed(rows).min(far));
    }

    fn turn_page(&self, up: bool) {
        let rows = self.page.get().max(1) as isize;
        self.scroll(if up { -rows } else { rows });
    }

    fn back(&mut self) {
        self.on_plan = false;
        if let Some(field) = self.words.take() { self.paused = (!field.text.is_empty()).then_some(field); }
        self.error = None;
    }

    fn type_words(&mut self, text: &str) {
        let field = self.words.get_or_insert_with(|| self.paused.take().unwrap_or_default());
        self.error = None;
        let digits = std::mem::take(&mut self.digits);
        // (the number that chose these words is none of them where it stands alone: not in "30 minutes" or "13 beds")
        if !text.is_empty() && (!self.own_digit || text.starts_with(|c: char| c.is_ascii_digit())) { field.insert(&digits); }
        field.insert(text);
        self.refused = false;
    }
}

enum SelectionState {
    Dragging,
    Released,
    Copied(String),
}

struct Selection {
    start: (u16, u16), // row first for reading order
    end: (u16, u16),
    state: SelectionState,
}

/// How many of a thread's last turns are laid out at first: a long one's earlier turns when it is read up to.
const DEPTH: usize = 600;

#[derive(Default)]
struct ModeMenu {
    pane: String,
    current: String,
    rows: Vec<(String, String)>,
    pick: usize,
}

struct App {
    /// when mallee opened: the loading screen shows a while, till there is something to show
    opened: Instant,
    /// the agent followed and its conversation: mallee's core, which the screen shows
    session: mallee::Session,
    tabs: tabs::Tabs,
    frame: frame::Window,
    /// Only the private tmux host reserves space around its panes.
    host_socket: Option<String>,
    /// ⌃O and ⌃T: tool calls and thinking shown whole
    unfold_tools: bool,
    layout: tui::Layout,
    layout_edit: Option<tui::Editor>,
    unfold_thought: bool,
    /// Folds opened one at a time (↵ or o on one in reading mode), by their first step; and the thread's
    /// folds as last laid out, each row with its key.
    pub opened_folds: std::collections::HashSet<String>,
    /// a subagent's thread shown in place of the agent's (its call's id); esc goes back
    pub sub_open: Option<String>,
    /// the choice in hand for a sub's question in the thread: its pane, the question, which
    pub sub_answer: std::collections::HashMap<String, (u64, u64)>,
    /// where each choice and Send of the subs' cards was last drawn, and when it last moved from there
    pub card_rows: std::cell::RefCell<std::collections::HashMap<String, (u16, Option<Instant>)>>,
    /// the lines of cards the frame now drawn has on it: what it hasn't, comes anew
    card_seen: std::cell::RefCell<std::collections::HashSet<String>>,
    /// the subs that ask, the one asked first at the front, with each's question (a canvas draws one card at a time)
    pub asked_order: std::cell::RefCell<Vec<(String, u64)>>,
    /// a sub's question last answered, kept where another had taken its place: its pane, which
    pub sub_changed: std::collections::HashMap<String, u64>,
    /// the sub whose card in the thread has the keys (its pane), and for which question, by Tab or a choice clicked; what the
    /// message box takes ends it
    pub sub_card: Option<(String, u64)>,
    cut: cut::Cut,
    /// the Send buttons of subs' questions last drawn as such, by their keys: the others open the sub's thread
    pub sub_sends: std::cell::RefCell<std::collections::HashSet<String>>,
    /// the pane followed, and since when (seconds)
    pub followed: (String, i64),
    pub folds: Vec<(usize, String)>,
    /// ⌃Z was pressed: the next key is mallee's
    leader: bool,
    prefix: bool,
    /// the worktree's files, as git lists them, for @
    files: Arc<Mutex<Vec<String>>>,
    files_read: std::cell::Cell<Instant>,
    /// the footer: the worktree's folder from home, and its branch
    place: String,
    /// the repository's name
    repo: String,
    /// the repository's conversations have been read once (a repository's many take a while)
    heads_read: bool,
    /// threads set apart (mallee::kept, the window's too): pinned first, archived out of the list
    /// unless shown; the one ⌥X was pressed on once, to be deleted on the second
    pub pinned: Vec<String>,
    /// what another mallee is asked for
    asking: Option<Asking>,
    /// the terminal ⌃\ opens while the note that offers it stands: its pane, and the note
    offered: Option<(String, String)>,
    /// the machine it is on, if not this one
    offered_at: Option<(String, PathBuf)>,
    /// the key in hand is an Enter, or a number that answers: held, it goes on into whatever terminal it opens
    entered: bool,
    /// the thread in hand and its tabs, as last written (in_hand.rs)
    kept_in_hand: Option<in_hand::Thread>,
    /// when opencode's window last didn't say the thread in hand
    unsaid: Option<Instant>,
    pub archived: Vec<String>,
    pub show_archived: bool,
    /// the machines mallee reaches (mallee-machines' list), read as ⌃K opens
    pub reach: Vec<String>,
    machine_threads: Vec<mallee::context::Remote>,
    /// the new-worktree card, while it is open
    pub new_wt: NewWt,
    /// your keys ([terminal] in keys.toml), read again when it is written
    pub keys: keys::Keys,
    /// The branch tree in display order and the number of visible rows.
    pub stack: Vec<mallee_branches::stack::Layer>,
    pub stack_page: std::cell::Cell<usize>,
    /// A new layer's name being typed (true: under those on the one here), the PR lines
    /// asked for, and the layer x was pressed on once (again takes it out)
    pub stack_naming: Option<bool>,
    pub stack_pr: Vec<String>,
    pub stack_out: Option<String>,
    deleting: Option<DeleteLook>,
    /// deleted beside the screen, which opencode is asked for
    leaving: Option<Leaving>,
    looks: u64,
    overlay: Overlay,
    draft: Option<drafts::Draft>,
    /// Keep the autosave locked while waiting for the agent's transcript.
    outgoing: Option<(drafts::Draft, compose::Composer)>,
    /// it was the first of its thread, as far as was known
    outgoing_new: bool,
    /// the pane of a thread with no id yet, and the run of its agent there (App::run), None while not known
    pane_run: std::cell::RefCell<(String, Option<String>)>,
    /// what is kept while that is not known is this mallee's alone
    own_run: String,
    /// the conversation whose kept words were looked for, and those put in the field by themselves
    kept_for: Option<PathBuf>,
    put_back: Option<compose::Composer>,
    /// what waits in the queue as it is on disk, and under which conversation
    queue_draft: Option<drafts::Draft>,
    queue_kept: (PathBuf, Vec<drafts::Queued>),
    /// the files its words were taken from
    queue_took: Vec<String>,
    /// the comment half written in the review shown, as it is on disk
    comment_draft: Option<drafts::Draft>,
    comment_kept: (Option<PathBuf>, compose::Composer),
    picker_draft: Option<compose::Composer>,
    draft_choices: Vec<(String, PathBuf)>,
    popup_choices: Vec<popups::Popup>,
    links: Option<Vec<(String, view::Link)>>,
    /// the ribbon's agent and model in hand
    ribbon: (usize, usize),
    ribbon_row: Row,
    /// what is found by typing, as drawn, and the row in hand there; None the first
    found_drawn: std::cell::RefCell<Vec<Go>>,
    panel_shows: std::cell::Cell<view::PanelShows>,
    found_held: std::cell::RefCell<Option<Go>>,
    /// the models with their words and the person's rules, and what each agent starts on with none named, as the panel opened
    catalog: Vec<models::CatalogAgent>,
    unnamed: Vec<(String, Result<String, String>)>,
    /// what is at its limit, by agent and model ("" the agent as a whole), and when that ends
    at_limit: HashMap<(String, String), (String, i64)>,
    plan_left: HashMap<(String, String), models::Left>,
    /// an effort picked there that is no part of the model's name
    ribbon_effort: Option<String>,
    modes: ModeMenu,
    question: Question,
    /// the recap opened under the title line
    pub recap_open: bool,
    stop: Option<stop::Menu>,
    halting: Option<stop_all::Menu>,
    /// the composer's first row and the one after its last, as drawn: the stop menu keeps off them
    composer_at: std::cell::Cell<(u16, u16)>,
    help: Option<Help>,
    jobs: Option<JobMenu>,
    /// where each thing a click can land on was drawn, as the screen was last drawn
    hits: std::cell::RefCell<Vec<(ratatui::layout::Rect, Hit)>>,
    /// the panes beside mallee's in its tmux window, read again once the focus or size changes (the sidebar draws often)
    host_panes: std::cell::RefCell<(Option<(Instant, u64)>, Vec<(String, String)>)>,
    /// how wide the conversation is drawn: the terminal's width, at most view::READING
    reading: u16,
    /// the conversation as drawn, rebuilt only when something in it changes
    shown: Vec<ratatui::text::Line<'static>>,
    /// how many of the thread's last turns are laid out, and how many before them are not (view::lines)
    pub depth: usize,
    pub earlier: std::cell::Cell<usize>,
    /// how many rows each line of `shown` wraps to, at the width they were measured at (0: not yet):
    /// wrapping is most of a frame's work, and a line wraps the same until it or the width changes
    heights: std::cell::RefCell<(u16, Vec<u16>)>,
    /// reading the conversation as vim does (esc, ⌃G): the line in hand, the lines chosen
    pub nav: Option<nav::Nav>,
    /// the card's words edited as vim does (esc with words in it): its normal mode, and a first key of two
    pub vim: bool,
    /// vim's engine for the card's words
    pub vim_ed: mallee::vim::Vim,
    /// Viewport height and the editable rows after the transcript in Canvas.
    body_rows: u16,
    /// the rows a card may have over the writing line, however the page is laid out just now
    pub(crate) card_room: u16,
    inline_rows: usize,
    reveal_caret: bool,
    /// Screen rows of the thread, bottom up, and whether each wraps into the next.
    rows: std::cell::RefCell<Vec<(ratatui::layout::Rect, bool)>>,
    selection: Option<Selection>,
    /// what mallee found of every worktree on every machine
    pub world: Option<PlaceState>,
    /// the dashboard is up: every worktree's agent, in place of the conversation
    pub dash: bool,
    /// a page in the thread's place (pages.rs)
    app_location: (String,String),
    app_record: String,
    pub(crate) page: Option<(pages::Kind, Box<dyn pages::Page>)>,
    /// The note a page gave to its last key, click or paste: the next one takes it off, and no other note.
    page_said: String,
    #[allow(dead_code)] // until the factory's page is written
    pub(crate) factory: pages::factory::Runs,
    /// the line of it in hand
    /// the card is typed in; else keys are the list's
    pub dash_card: bool,
    /// worktrees with no agent are listed too (a)
    pub dash_all: bool,
    pub inbox_checking: bool,
    pub checking_machines: bool,
    refresh_machines: mpsc::SyncSender<()>,
    pub sending_choice: std::collections::HashSet<String>,
    /// a thread is on its way to its own terminal or back
    moving: bool,
    /// The question last drawn with choices a digit takes, and the row that asks it.
    pub dash_shown: std::cell::RefCell<Option<(String, types::Asks, Instant)>>,
    /// The row you answered last, till the answer is through: it alone moves you on to the next question.
    inbox_answered: Option<String>,
    /// The row in hand, known by its key (`held_at`).
    dash_held: Option<DashRow>,
    /// A row asked when the row in hand was last placed.
    dash_asked: bool,
    /// The rows as last drawn, which a click is on.
    pub dash_drawn: std::cell::RefCell<Vec<DashRow>>,
    /// You have moved on the dashboard since it opened.
    dash_moved: bool,
    /// The row you were on left the list: the one in hand is not one you picked, and takes no digit.
    dash_lost: bool,
    inbox_pick: Option<(String, types::Asks, u64)>,
    pub details: HashMap<String, Detail>,
    watch: Arc<Mutex<(bool, String, Vec<Watched>, Vec<String>)>>,
    /// agents seen at work when last read, and those that have stopped since and not been looked at
    was_working: std::collections::HashSet<String>,
    finished: std::collections::HashSet<String>,
    /// worktrees whose agent is answered yes without you (/auto), and what was last answered there
    pub auto: Vec<String>,
    answered: HashMap<String, (String, Instant)>,
    /// what is said to a worktree's agent once it stops working
    pub queued: Vec<Queued>,
    /// what waited before was looked for
    next_read: bool,
    /// one taken back into the field
    next_taken: Option<Queued>,
    /// the worktree mallee itself wrote after /next in the field, while that still begins with it
    next_for: Option<String>,
    place_pick: PlaceRow,
    drawn_places: std::cell::RefCell<Vec<PlaceRow>>,
    pub place_height: std::cell::Cell<usize>,
    /// the tab in hand on the subs' panel
    pub(crate) sub_pick: usize,
    /// a slow action waits a frame, so its note is on screen while it runs
    later: Option<Box<dyn FnOnce(&mut App)>>,
    /// the browser is being opened, and the address to open by hand where it can't be (browser.rs)
    browsing: Option<std::thread::JoinHandle<()>>,
    /// how many of the browser's jobs were begun: only the newest one's words are shown
    browser_jobs: std::sync::Arc<std::sync::atomic::AtomicU64>,
    address: Option<browser::Address>,
    /// when the question in front went by another's answer
    closed: Option<Instant>,
    /// when the last frame was written out (`on_screen`)
    written: Instant,
    /// when this window went on after it had stood still (`PAUSE`)
    stood: Option<Instant>,
    /// its loop's last step (`clocks`)
    step: (Instant, SystemTime),
    /// when it went, by whoever's answer
    gone: Option<Instant>,
    /// a number was dropped as it came too soon: the Enter behind it is no choice
    early: bool,
    /// the mark (`asks::mark`) on its pane as the question in front was first shown, and the last one that a question went by
    marks: (String, String),
    input: compose::Composer,
    scroll: usize,
    shown_id: String,
    pick: usize,
    /// the row of the `/` menu was moved to with the arrows
    arrowed: bool,
    menu_shut: bool,
    quit_armed: Option<Instant>,
    /// the review, on mallee's screen while it is open
    pub review: Option<review::Review>,
    /// the review put away (esc, q, ⌃R): kept as it was, ⌃R brings it back
    pub parked: Option<review::Review>,
    /// what agents showed beside you, in turn, and which of them is shown ([s ]s step through them, design GR4)
    pub showed: Vec<(show::Show, String)>,
    pub showed_at: usize,
    /// beside a review: the keys go to the agent's card, not the review
    pub on_agent: bool,
    /// Which edge mallee was last left by (⌃H from the agent, ⌃L from the review): where focus lands when it comes back.
    pub left_by: Option<bool>,
    /// the review sliding in (true) or out, since when
    pub review_slide: Option<(Instant, bool)>,
    /// mallee's width beside a review, as you dragged the rule between them (else view::side_width's)
    pub review_side: Option<u16>,
    /// the rule being dragged
    drag: Option<Edge>,
    /// the navigation's and the agents' widths, as dragged (else as set)
    pub nav_width: Option<u16>,
    pub agents_width: Option<u16>,
    /// a file and its line to open in the person's editor, mallee's screen let go meanwhile
    pub editing: Option<(String, u64)>,
    foreground: Option<Command>,
    pending_projects: Option<projects::Start>,
    /// this window was opened to pick what it is to be (--pick), and nothing is picked yet
    picking: bool,
    refresh_projects: Sender<()>,
    /// the checkout, the thread in it, and the review it opens on, by its name
    switch_to: Option<(PathBuf, Option<ThreadTarget>, Option<String>)>,
    /// the reviews here as last seen (their files' times), so one an agent opens or changes shows
    reviews_seen: Option<(PathBuf, std::collections::HashMap<String, std::time::SystemTime>)>,
    /// The commit each review was last opened at: a put-away one opened again (its head moved) shows again.
    review_heads: std::collections::HashMap<String, String>,
    /// when an agent last wrote in each, as its file says
    review_agents: std::collections::HashMap<String, String>,
    reviews_looked: Instant,
    refreshed_at: Instant,
    /// the next look only learns the times (after mallee's own changes, when the review closes)
    reviews_rebase: bool,
    quit: bool,
    /// /stop ended the agent and its subs: nothing keeps running to be said at the end, only what was ended
    stopped_all: bool,
    /// the repository mallee was run in, when it opened on koala first: its work is shown on koala's home
    pub opened_in: Option<PathBuf>,
    /// mallee opens on koala, and esc on an empty prompt goes back to it (MALLEE_START=here: the folder only)
    pub koala_first: bool,
    /// Keep the same action selected when an inbox row appears or disappears.
    pub home_pick: Option<HomeAction>,
    logo_visible: std::cell::Cell<bool>,
    /// the left sidebar open (⌃Z B), and its picked row while it has the keys
    pub left: bool,
    pub left_at: Option<sidebar::Item>,
    sidebar: sidebar::State,
    /// the recent threads on home, as last drawn (Hit::RecentThread is a place in it)
    pub recent: std::cell::RefCell<Vec<String>>,
    right: Option<right::Sidebar>,
    /// ⌃S toggles the agents. None opens them while there are subs.
    agents_open: Option<bool>,
    /// the terminal's width, as last drawn
    cols: u16,
    short_window: bool,
    /// ⌃K's threads of every repository saying what is typed
    found: Vec<(String, String, String)>,
    /// ⌃K's notes (the repository's, then yours) that say what is typed: what is shown, its file
    found_notes: Vec<(String, PathBuf)>,
    /// the note open in the right panel, by its file
    note_open: Option<PathBuf>,
    /// home's notes others wrote since you read them, and when they were last asked for
    notes_new: Vec<(String, PathBuf)>,
    notes_asked: Option<Instant>,
    /// the plan for review closed (its write's turn), and how far down it is read
    plan_closed: Option<(u64, String)>,
    plan_scroll: std::cell::Cell<usize>,
    /// the plan's lines as drawn, and the one picked to comment on (with the plan's version)
    plan_lines: std::cell::RefCell<Vec<String>>,
    /// the plan over its Start as it was drawn last, and its words
    plan_drawn: std::cell::RefCell<Option<(mallee::plan::Plan, String)>>,
    plan_seen: std::cell::RefCell<PlanSeen>,
    memory_drawn: std::cell::RefCell<(PathBuf, Vec<(bool, memory::Fact)>)>,
    plan_line: Option<((u64, String), String)>,
    /// the line a comment on its way is on, picked again when it is not delivered
    plan_sent: Option<((u64, String), String)>,
    /// the comment on it, sent through the agent's own approval: put in the message box if it does not arrive
    plan_words: Option<String>,
    /// an answer of your own on its way, and to which agent (its epoch): yours again should it fail
    answer_words: Option<(u64, String)>,
    /// how much was typed in the message box while a question could not take it
    ahead: usize,
    /// a wave, and what it says (hi as mallee opens, the agent that took the work over)
    pub(crate) wave: Option<(Instant, String)>,
    /// a handoff under way: the agent that starts waves once it runs
    native_command: Option<String>,
    wave_next: bool,
}

impl App {
    fn new(
        session: mallee::Session, layout: tui::Layout, files: Arc<Mutex<Vec<String>>>, watch: Arc<Mutex<(bool, String, Vec<Watched>, Vec<String>)>>,
        refresh_machines: mpsc::SyncSender<()>, refresh_projects: Sender<()>,
    ) -> App {
        App {
            session,
            tabs: Default::default(),
            frame: Default::default(),
            host_socket: own_host(),
            opened: Instant::now(),
            repo: String::new(),
            heads_read: false,
            pinned: mallee::kept::ids("pinned"),
            asking: None,
            offered: None,
            offered_at: None,
            entered: false,
            kept_in_hand: None,
            unsaid: None,
            archived: mallee::kept::ids("archived"),
            show_archived: false,
            reach: vec![],
            machine_threads: vec![],
            new_wt: NewWt::default(),
            keys: keys::Keys::default(),
            stack: vec![],
            stack_page: Default::default(),
            deleting: None,
            leaving: None,
            looks: 0,
            overlay: Overlay::None,
            draft: None,
            outgoing: None,
            outgoing_new: false,
            pane_run: Default::default(),
            own_run: format!("{} {:?}", std::process::id(), SystemTime::now()),
            kept_for: None,
            put_back: None,
            queue_draft: None,
            queue_kept: Default::default(),
            queue_took: vec![],
            comment_draft: None,
            comment_kept: Default::default(),
            picker_draft: None,
            draft_choices: Vec::new(),
            popup_choices: Vec::new(),
            links: None,
            ribbon: (0, 0),
            ribbon_row: Row::Model,
            found_drawn: Default::default(),
            panel_shows: Default::default(),
            found_held: Default::default(),
            catalog: vec![],
            unnamed: vec![],
            at_limit: HashMap::new(),
            plan_left: HashMap::new(),
            ribbon_effort: None,
            modes: ModeMenu::default(),
            question: Question::default(),
            recap_open: false,
            shown: Vec::new(),
            depth: DEPTH,
            earlier: Default::default(),
            nav: None,
            vim: false,
            vim_ed: mallee::vim::Vim::default(),
            body_rows: 20,
            card_room: u16::MAX,
            inline_rows: 0,
            reveal_caret: false,
            rows: std::cell::RefCell::new(Vec::new()),
            heights: std::cell::RefCell::new((0, Vec::new())),
            selection: None,
            world: None,
            dash: false,
            app_location: Default::default(),
            app_record:String::new(),
            page: None,
            page_said: String::new(),
            factory: Default::default(),
            dash_card: false,
            dash_all: false,
            inbox_checking: false,
            checking_machines: false,
            refresh_machines,
            sending_choice: Default::default(),
            moving: false,
            dash_shown: Default::default(),
            inbox_answered: None,
            dash_held: None,
            dash_asked: false,
            dash_drawn: Default::default(),
            dash_moved: false,
            dash_lost: false,
            inbox_pick: None,
            details: HashMap::new(),
            watch,
            was_working: Default::default(),
            finished: Default::default(),
            auto: Vec::new(),
            answered: HashMap::new(),
            queued: Vec::new(),
            next_read: false,
            next_taken: None,
            next_for: None,
            place_pick: PlaceRow::Machine("local".into(), 0),
            drawn_places: Default::default(),
            place_height: std::cell::Cell::new(1),
            sub_pick: 0,
            reading: view::READING,
            help: None,
            jobs: None,
            hits: Default::default(),
            host_panes: Default::default(),
            later: None,
            browsing: None,
            browser_jobs: Default::default(),
            address: None,
            closed: None,
            written: Instant::now(),
            stood: None,
            step: clocks(),
            gone: None,
            early: false,
            marks: Default::default(),
            files,
            files_read: std::cell::Cell::new(Instant::now()),
            unfold_tools: false,
            sub_answer: Default::default(),
            card_rows: Default::default(),
            card_seen: Default::default(),
            asked_order: Default::default(),
            stop: None,
            halting: None,
            composer_at: Default::default(),
            sub_changed: Default::default(),
            sub_card: None,
            cut: Default::default(),
            sub_sends: Default::default(),
            followed: Default::default(),
            opened_folds: Default::default(),
            sub_open: None,
            folds: Default::default(),
            unfold_thought: false,
            leader: false,
            prefix: false,
            place: String::new(),
            input: compose::Composer::default(),
            scroll: 0,
            shown_id: String::new(),
            pick: 0,
            arrowed: false,
            menu_shut: false,
            quit_armed: None,
            review: None,
            parked: None,
            showed: vec![],
            showed_at: 0,
            on_agent: false,
            left_by: None,
            review_slide: None,
            review_side: None,
            drag: None,
            nav_width: None,
            agents_width: None,
            editing: None,
            foreground: None,
            pending_projects: None,
            picking: false,
            refresh_projects,
            switch_to: None,
            stack_naming: None,
            stack_pr: Vec::new(),
            stack_out: None,
            reviews_seen: None,
            review_heads: Default::default(),
            review_agents: Default::default(),
            reviews_looked: Instant::now(),
            refreshed_at: Instant::now(),
            reviews_rebase: false,
            quit: false,
            stopped_all: false,
            opened_in: None,
            koala_first: false,
            home_pick: None,
            logo_visible: Default::default(),
            right: None,
            agents_open: None,
            // the sidebar: open at the start unless tui.toml says otherwise
            left: layout.sidebar_open,
            layout,
            layout_edit: None,
            left_at: None,
            sidebar: Default::default(),
            recent: Default::default(),
            cols: 0,
            short_window: false,
            found: Vec::new(),
            found_notes: Vec::new(),
            note_open: None,
            notes_new: Vec::new(),
            notes_asked: None,
            plan_closed: None,
            plan_scroll: std::cell::Cell::new(0),
            plan_lines: Default::default(),
            plan_drawn: Default::default(),
            plan_seen: Default::default(),
            memory_drawn: Default::default(),
            plan_line: None,
            plan_sent: None,
            plan_words: None,
            answer_words: None,
            ahead: 0,
            wave: Some((Instant::now(), "hi".into())),
            native_command: None,
            wave_next: false,
        }
    }


    /// The conversations ↑ lists, those whose words, agent or worktree hold what is typed, or any
    /// of whose turns say it (as the search in the background found).
    fn timeline(&self) -> Vec<&ConversationHead> {
        let q = self.input.text.to_lowercase();
        let mut heads: Vec<&ConversationHead> = self.session.heads
            .iter()
            .filter(|h| self.show_archived == self.archived.contains(&h.id))
            .filter(|h| q.is_empty() || self.session.said_in.contains_key(&h.id) || (q.len() >= 6 && h.id.trim_start_matches("ses_").starts_with(&q)) || [&h.asked, &h.said, &h.agent, &h.worktree].iter().any(|s| s.to_lowercase().contains(&q)))
            .collect();
        // pinned first, each part newest first as it came
        heads.sort_by_key(|h| !self.pinned.contains(&h.id));
        heads
    }

    /// ⌥P ⌥A ⌥X ⌥H on the conversations: the picked one pinned or not, archived or back, deleted (pressed
    /// twice: its file kept in ~/.local/share/mallee/deleted), the archived shown or not.
    fn set_apart(&mut self, c: char) {
        if c == 'h' {
            self.show_archived = !self.show_archived;
            self.pick = 0;
            return self.session.note = if self.show_archived { format!("{} archived: ⌥A takes one back", self.archived.len()) } else { String::new() };
        }
        let Some(h) = self.timeline().get(self.pick).map(|h| (*h).clone()) else { return };
        self.set_apart_head(c, h);
    }

    /// How a thread is written now, before the person says yes to deleting it.
    fn look_before_delete(&mut self, h: &ConversationHead, menu: bool) {
        self.looks += 1;
        let (n, conv, tx) = (self.looks, h.conv.clone(), self.session.tx.clone());
        let beside = conv.agent == "opencode";
        let seen = (!beside).then(|| mallee::kept::written(&conv));
        self.deleting = Some(DeleteLook { thread: h.id.clone(), n, menu, seen });
        if beside { std::thread::spawn(move || { let _ = tx.send(Msg::Written(n, mallee::kept::written(&conv))); }); }
    }

    /// A thread's transcript kept aside; then what the question named is stopped, so a refused delete stops nothing.
    /// opencode's beside the screen: it is asked twice more.
    fn delete_thread(&mut self, leaving: Leaving, seen: String) {
        if self.leaving.is_some() { return self.session.note = "another thread is being deleted: wait for it".into(); }
        let (conv, tx) = (leaving.head.conv.clone(), self.session.tx.clone());
        let beside = conv.agent == "opencode";
        self.leaving = Some(leaving);
        let delete = move || mallee::kept::delete(&conv, &seen).map(drop);
        if !beside { return self.deleted(delete()); }
        self.session.note = "opencode is deleting it…".into();
        std::thread::spawn(move || { let _ = tx.send(Msg::Deleted(delete())); });
    }

    /// The delete is done, or was refused: the thread off every list here.
    fn deleted(&mut self, done: Result<(), String>) {
        let Some(Leaving { head, subs, own }) = self.leaving.take() else { return };
        self.session.dirty = true;
        if let Err(e) = done { return self.session.note = e; }
        self.session.heads.retain(|x| x.id != head.id);
        self.sidebar.forget(&head.id);
        self.session.note = "deleted: kept in ~/.local/share/mallee/deleted".into();
        self.stop_named(&subs, own.as_ref());
    }

    /// What ⌥X says of its look.
    fn looked(&mut self) {
        let Some(d) = self.deleting.as_ref().filter(|d| !d.menu) else { return };
        self.session.note = match &d.seen {
            None => LOOKING.into(),
            Some(Ok(_)) => "⌥X again deletes it (its file kept in ~/.local/share/mallee/deleted)".into(),
            Some(Err(e)) => e.clone(),
        };
        if matches!(d.seen, Some(Err(_))) { self.deleting = None; }
    }

    /// set_apart on one thread, from this project or another the sidebar shows.
    fn set_apart_head(&mut self, c: char, h: ConversationHead) {
        let (list, selected, said) = match c {
            'p' if self.pinned.contains(&h.id) => ("pinned", false, "unpinned"),
            'p' => ("pinned", true, "pinned"),
            'a' if self.archived.contains(&h.id) => ("archived", false, "back from the archive"),
            'a' => ("archived", true, "archived · still searchable"),
            'x' => {
                match self.deleting.take().filter(|d| !d.menu && d.thread == h.id) {
                    None => self.look_before_delete(&h, false),
                    Some(d) if d.seen.is_none() => self.deleting = Some(d),
                    Some(_) if h.running => return self.session.note = "its agent is running: stop it first".into(),
                    Some(d) => return match d.seen.unwrap_or_else(|| Err(LOOKING.into())) {
                        Ok(seen) => self.delete_thread(Leaving { head: h, subs: vec![], own: None }, seen),
                        Err(e) => self.session.note = e,
                    },
                }
                return self.looked();
            }
            _ => return,
        };
        // Another Mallee tab may have archived other threads since this one opened.
        self.session.note = match mallee::kept::set(list, &h.id, selected) {
            Ok(ids) => {
                if list == "pinned" { self.pinned = ids; } else { self.archived = ids; }
                said.into()
            }
            Err(e) => e,
        };
        self.pick = self.pick.min(self.timeline().len().saturating_sub(1));
    }

    /// Every turn of the timeline's conversations searched for what is typed, in the background.
    fn search_turns(&mut self) {
        self.session.said_in.clear();
        let q = self.input.text.trim().to_lowercase();
        if q.chars().count() < 2 {
            return;
        }
        let (convs, tx): (Vec<Conversation>, _) = (self.session.heads.iter().map(|h| h.conv.clone()).collect(), self.session.tx.clone());
        // searched once typing rests a moment: a search a key would have them all read side by side
        static TYPED: AtomicU64 = AtomicU64::new(0);
        let mine = TYPED.fetch_add(1, Ordering::SeqCst) + 1;
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            if TYPED.load(Ordering::SeqCst) != mine {
                return;
            }
            let words: Vec<String> = q.split_whitespace().map(str::to_string).collect();
            let found = threads::search(&convs, &words).into_iter().collect();
            let _ = tx.send(Msg::Said(q, found));
        });
    }

    /// A note in the right panel, read by you: off home's new notes.
    fn open_note(&mut self, file: PathBuf) {
        let mut tab = None;
        if let (Some(dir), Some(slug)) = (file.parent().map(Path::to_path_buf), file.file_stem()) {
            // a nested note's slug is its path under the notes folder: walk up to the one holding notes.db
            let mut root = dir.clone();
            while !root.join("notes.db").exists() && root.pop() {}
            let slug = file.strip_prefix(&root).ok().map(|p| p.with_extension("").to_string_lossy().into_owned()).unwrap_or_else(|| slug.to_string_lossy().into_owned());
            if let Ok(mut notes) = mallee::notes::Notes::open(&root)
                && let Ok(Some(n)) = notes.read(&slug) {
                let _ = notes.seen(&slug, n.version);
                tab = Some(tabs::Tab::Note { title: n.title, slug, mine: root == mallee::notes::global_dir() });
            }
        }
        self.notes_new.retain(|(_, f)| *f != file);
        self.note_open = Some(file);
        self.plan_scroll.set(0);
        // the right panel shows it where it fits (the right sidebar always); a tab only where it does not, so never both
        let width = ratatui::crossterm::terminal::size().map_or(self.cols, |(w, _)| w);
        if let Some(tab) = tab && self.right.is_none() && !view::side_fits(self, width) { self.show_tab(tab); }
    }

    /// ⌃K's notes that say what is typed: a few files and a search of their database, as a key is pressed.
    fn search_notes(&mut self) {
        self.found_notes.clear();
        let words: Vec<String> = self.input.text.split_whitespace().map(str::to_string).collect();
        if self.input.text.trim().chars().count() < 2 { return; }
        let dirs = mallee::notes::repo_dir_in(&self.session.root).map(|d| ("note", d)).into_iter().chain([("my note", mallee::notes::global_dir())]);
        for (kind, dir) in dirs.filter(|(_, d)| d.join("notes.db").exists()) {
            let Ok(notes) = mallee::notes::Notes::open(&dir) else { continue };
            for n in notes.search(&words).unwrap_or_default().into_iter().take(10) {
                let file = dir.join(format!("{}.md", n.slug));
                self.found_notes.push((format!("{} · {}  {}", if kind == "note" { "Note" } else { "My note" }, n.title, n.slug), file));
            }
        }
    }

    /// ⌃K's words looked for in every repository's threads (not other machines': theirs come as
    /// machine threads), in the background once typing rests.
    fn search_everywhere(&mut self) {
        self.found.clear();
        let q = self.input.text.trim().to_lowercase();
        if q.chars().count() < 3 { return; }
        let tx = self.session.tx.clone();
        static TYPED: AtomicU64 = AtomicU64::new(0);
        let mine = TYPED.fetch_add(1, Ordering::SeqCst) + 1;
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(250));
            // one at a time (a search is 0.4–2.6 s): one overtaken while it waited is not begun
            static ONE: Mutex<()> = Mutex::new(());
            let _one = ONE.lock();
            if TYPED.load(Ordering::SeqCst) != mine { return; }
            let words: Vec<String> = q.split_whitespace().map(str::to_string).collect();
            // ponytail: every transcript's index read at each search (as `mallee thread search --all`); an index if it grows slow
            let found = threads::found_limited(&words, true, 1).unwrap_or_default().iter().take(20).map(|f| {
                let s = |k: &str| f[k].as_str().unwrap_or("").to_string();
                let said = readers::one_line(f["matches"][0]["text"].as_str().unwrap_or(""));
                let said = near(&said, words.first().map_or("", String::as_str));
                let place = s("cwd").rsplit('/').next().unwrap_or("").to_string();
                (format!("Said in {place} · {}  — {said}", readers::one_line(&s("asked"))), s("cwd"), s("session"))
            }).collect();
            let _ = tx.send(Msg::Everywhere(q, found));
        });
    }

    /// Returning to Koala uses the ordinary launch path, including its checkout instructions.
    fn koala_agent(&mut self) {
        let dir = config_file("agent");
        match std::fs::create_dir_all(&dir) {
            Ok(()) => self.open_checkout(dir, None),
            Err(e) => self.session.note = format!("Cannot set up Mallee: {e}"),
        }
    }

    /// koala's home is where this session runs.
    pub fn is_koala(&self) -> bool {
        self.session.root == mallee::session::config_file("agent")
    }

    /// Show Koala until there is a conversation, but leave home as soon as a message is sent.
    fn welcome(&self) -> bool {
        (self.session.home() || self.is_koala() && self.shown.is_empty() && !self.session.working())
            && !self.session.disconnected() && !self.session.starting.as_ref().is_some_and(|s| s.words.is_some() || s.conv.is_some())
    }

    fn koala_welcome(&self) -> bool {
        self.is_koala() && !self.dash && self.welcome()
    }

    /// Koala owns its conversation directory. Project actions belong to the checkout shown on home.
    fn checkout(&self) -> &Path {
        self.opened_in.as_deref().unwrap_or(&self.session.root)
    }

    /// Keyboard navigation follows precisely the actions that fit in the last frame.
    fn home_rows(&self) -> Vec<HomeAction> {
        self.hits.borrow().iter().filter_map(|(_, hit)| if let Hit::Home(row) = hit { Some(*row) } else { None }).collect()
    }

    fn open_home_row(&mut self, row: HomeAction) {
        self.home_pick = None;
        match row {
            HomeAction::Inbox => self.toggle_dash(),
            HomeAction::Resume => self.leader_key('l'),
            HomeAction::NewWorktree => self.leader_key('n'),
            HomeAction::Projects => self.leader_key('p'),
            HomeAction::Commands => self.open_palette(),
        }
    }

    pub fn ribbon_agents(&self) -> Vec<String> {
        let installed: Vec<String> = self.session.agents.iter().filter(|a| a.installed).map(|a| a.name.clone()).collect();
        if installed.is_empty() { ["claude", "pi", "opencode", "codex", "agy", "grok"].map(String::from).to_vec() } else { installed }
    }

    fn read_catalog(&mut self) {
        self.catalog = models::catalog_now(&self.session.agents, &self.session.recent);
        self.unnamed = self.ribbon_agents().into_iter().map(|a| { let on = self.session.unnamed(&a); (a, on) }).collect();
        // (read from the agents' files: not on the screen's thread)
        let models: Vec<_> = self.ribbon_agents().into_iter().flat_map(|a| self.session.models_of(&a).into_iter().map(move |m| (a.clone(), m))).collect();
        // (the agent that runs is on the account that has its conversation)
        let (tx, runs, conversation) = (self.session.tx.clone(), self.session.runs().to_string(), self.session.target().conversation);
        thread::spawn(move || {
            let on = |a: &str| if a == runs { conversation.as_str() } else { "" };
            let _ = tx.send(Msg::Left(models.iter().filter_map(|(a, m)| Some(((a.clone(), m.clone()), models::left_now(a, on(a), m)?))).collect()));
            let limit = |a: &str, m: &str| mallee::acts::at_limit(a, on(a), m);
            let _ = tx.send(Msg::AtLimit(models.into_iter().filter_map(|(a, m)| limit(&a, &m).map(|says| ((a, m), says))).collect()));
        });
    }

    /// The model in the catalog, with its place there. agy's stands there once for all its efforts.
    // ponytail: looked for from the start each time; a map by name if a list of thousands ever draws slowly
    fn listed(&self, agent: &str, model: &str) -> Option<(usize, &models::CatalogModel)> {
        let base = if agent == "agy" { agents::split_agy_effort(model).map(|(base, _)| base) } else { None };
        self.catalog.iter().find(|a| a.name == agent)?.models.iter().enumerate().find(|(_, m)| m.id == model || Some(m.id.as_str()) == base)
    }

    fn starts_on(&self, agent: &str) -> Option<&Result<String, String>> { self.unnamed.iter().find(|(a, _)| a == agent).map(|(_, on)| on) }

    /// Why this model can't be chosen; "" is the agent with none named.
    pub fn model_why(&self, agent: &str, model: &str) -> Option<String> {
        // (a rule comes before a limit: that one passes)
        self.ruled_out(agent, model).or_else(|| self.limit_of(agent, model).cloned())
    }

    /// (one can end while the panel is open)
    pub fn limit_of(&self, agent: &str, model: &str) -> Option<&String> {
        self.at_limit.get(&(agent.to_string(), model.to_string())).filter(|(_, ends)| mallee::session::now() < *ends).map(|(says, _)| says)
    }

    fn ruled_out(&self, agent: &str, model: &str) -> Option<String> {
        if model.is_empty() { return self.starts_on(agent)?.as_ref().err().cloned(); }
        let (_, m) = self.listed(agent, model)?;
        if !m.usable { return Some(m.why.clone()); }
        // (one effort alone can be ruled out)
        let effort = if m.id == model { None } else { agents::split_agy_effort(model).map(|(_, e)| e) };
        effort.filter(|e| m.efforts.as_ref().is_some_and(|es| !es.iter().any(|x| x == e))).map(|e| format!("your rule: never with {e}"))
    }

    /// What is left of the plan for it, in words.
    pub fn left_words(&self, agent: &str, model: &str) -> Option<String> {
        self.plan_left.get(&(agent.to_string(), model.to_string())).map(models::left_says)
    }

    /// The line about a model: why it can't be chosen, else the person's rule for it, else what it is for.
    pub fn model_says(&self, agent: &str, model: &str) -> String {
        // (what runs already on its default needs no model named)
        if model.is_empty() && agent == self.session.agent && (!self.session.home() || matches!(self.starts_on(agent), Some(Err(_)))) { return self.limit_of(agent, "").cloned().unwrap_or_default(); }
        if let Some(why) = self.model_why(agent, model) { return why; }
        if model.is_empty() {
            return match self.starts_on(agent) { Some(Ok(on)) if !on.is_empty() => format!("{on}, the one used last"), _ => String::new() };
        }
        match self.listed(agent, model) {
            Some((_, m)) if !m.rule.is_empty() => format!("your rule: {}", m.rule),
            Some((_, m)) => m.about.clone(),
            None => String::new(),
        }
    }

    /// The picker's families of the agent in hand, in the catalog's order, and which the model in hand is of.
    fn ribbon_families(&self) -> (Vec<(String, Vec<(String, usize)>)>, usize) {
        let agent = self.ribbon_agents().get(self.ribbon.0).cloned().unwrap_or_default();
        let models = self.session.models_of(&agent);
        let mut fams = view::families(&models);
        // ("" names none and comes first)
        fams.sort_by_key(|(name, es)| if name.is_empty() { 0 } else { es.iter().filter_map(|(_, i)| self.listed(&agent, &models[*i])).map(|(at, _)| at + 1).min().unwrap_or(usize::MAX) });
        let held = fams.iter().position(|(_, es)| es.iter().any(|(_, i)| *i == self.ribbon.1)).unwrap_or(0);
        (fams, held)
    }

    /// ↑↓ in the picker: the family before or after, at the same effort where it has one, else its first.
    fn ribbon_family(&mut self, down: bool) {
        let (fams, held) = self.ribbon_families();
        let to = if down { (held + 1).min(fams.len().saturating_sub(1)) } else { held.saturating_sub(1) };
        let Some((_, es)) = fams.get(to) else { return };
        let effort = fams[held].1.iter().find(|(_, i)| *i == self.ribbon.1).map(|(e, _)| e.clone()).unwrap_or_default();
        self.ribbon.1 = es.iter().find(|(e, _)| *e == effort).unwrap_or(&es[0]).1;
    }

    /// The efforts of the model in hand, and where each stands in the list if it is part of the model's name (agy's), else
    /// as the agent takes them beside any model.
    fn ribbon_efforts(&self) -> Vec<(String, Option<usize>)> {
        if !self.sidebar.switching.is_empty() { return vec![]; }
        let (fams, held) = self.ribbon_families();
        if let Some((_, es)) = fams.get(held).filter(|(_, es)| es.iter().any(|(e, _)| !e.is_empty())) {
            return es.iter().map(|(e, i)| (if e.is_empty() { "auto".into() } else { e.clone() }, Some(*i))).collect();
        }
        let agent = self.ribbon_agents().get(self.ribbon.0).cloned().unwrap_or_default();
        // (agy's go by the name alone)
        if agent == "agy" { return vec![]; }
        self.session.agents.iter().find(|a| a.name == agent).map(|a| a.efforts.iter().map(|e| (e.clone(), None)).collect()).unwrap_or_default()
    }

    /// Which of `ribbon_efforts` is in hand: the one picked, else the one that runs with this model.
    fn ribbon_effort_at(&self) -> Option<usize> {
        let runs = self.ribbon_agents().get(self.ribbon.0) == Some(&self.session.agent) && self.ribbon_stays();
        let named = self.ribbon_effort.as_ref().or(Some(&self.session.effort).filter(|_| runs));
        self.ribbon_efforts().iter().position(|(e, i)| i.map_or(named == Some(e), |i| i == self.ribbon.1))
    }

    fn take_effort(&mut self, at: usize) {
        match self.ribbon_efforts().get(at).cloned() {
            Some((_, Some(model))) => self.ribbon.1 = model,
            Some((effort, None)) => self.ribbon_effort = Some(effort),
            None => {}
        }
    }

    /// The model in hand is the one the thread's agent is on, or is going to; "" names none.
    fn ribbon_stays(&self) -> bool {
        let models = self.session.models_of(&self.session.agent);
        models.get(self.ribbon.1).is_none_or(|m| m.is_empty()) || view::current_model(&models, self.session.model_to_be()) == Some(self.ribbon.1)
    }

    /// The rows under the choice: what can be done with this conversation, its key, and why not now.
    fn ribbon_does(&self) -> Vec<(&'static str, &'static str, Option<String>)> {
        if !self.sidebar.switching.is_empty() { return vec![]; }
        let s = &self.session;
        if s.home() { return vec![]; }
        let (works, now) = (s.working(), &s.agent);
        // (a command is a message: it would go with the one on its way, or be the one another agent takes over with)
        let not_now = if s.state.asks.is_some() { Some("answer the question first".to_string()) }
            else if s.hand_next.is_some() { Some(format!("{now} starts with your next message")) }
            else if s.sending() { Some("after your message".into()) }
            else { None };
        let mut rows = if works { vec![("Stop", "esc", None)] } else { vec![] };
        if slash::builtins(now).iter().any(|(n, _)| *n == "compact") { rows.push(("Compact", "", not_now.clone().or(works.then(|| format!("when {now} is done"))))); }
        // (no new thread: this one is the agent's own /clear or /new, and ends the thread in place)
        rows.push((CLEAR, "", not_now.or(works.then(|| format!("stop {now} first")))));
        rows.push(("Fork to a helper", "ctrl-f", None));
        rows.push(("Review changes", "ctrl-r", None));
        rows.push(("Commands and skills", "/", None));
        rows
    }

    /// What stands at the right of one of these rows: why not now, or its key.
    fn does_right(&self, name: &str) -> String {
        match self.ribbon_does().into_iter().find(|(n, ..)| *n == name) {
            Some((.., Some(why))) => why,
            Some(_) if name == CLEAR => format!("the agent forgets what was said here  {}", slash::clear_word(&self.session.agent)),
            Some((_, key, _)) if name == "Fork to a helper" => format!("Both work in the same folder.  {}", self.keys.hint(key, "").trim_end()),
            // (as every screen spells it: Esc, ⌃R)
            Some((_, key, _)) if !key.is_empty() => self.keys.hint(key, "").trim_end().into(),
            _ => String::new(),
        }
    }

    /// ↑↓: the row before or after; one with nothing to choose is passed by.
    fn ribbon_step(&mut self, down: bool) {
        let mut rows = vec![Row::Agent, Row::Model];
        if !self.ribbon_efforts().is_empty() { rows.push(Row::Effort); }
        if self.panel_shows.get() == view::PanelShows::All { rows.extend(self.ribbon_does().into_iter().map(|(what, ..)| Row::Does(what))); }
        let at = rows.iter().position(|r| *r == self.ribbon_row).unwrap_or(1);
        self.ribbon_row = rows[if down { (at + 1).min(rows.len() - 1) } else { at.saturating_sub(1) }];
    }

    /// ←→: the choice before or after in the row in hand.
    fn ribbon_turn(&mut self, right: bool) {
        match self.ribbon_row {
            Row::Agent => {
                let n = self.ribbon_agents().len().max(1);
                self.ribbon_agent((self.ribbon.0 + if right { 1 } else { n - 1 }) % n);
            }
            Row::Model => self.ribbon_family(right),
            Row::Effort => {
                let last = self.ribbon_efforts().len().saturating_sub(1);
                self.take_effort(match self.ribbon_effort_at() {
                    Some(at) => if right { (at + 1).min(last) } else { at.saturating_sub(1) },
                    None => if right { 0 } else { last },
                });
            }
            Row::Does(_) => {}
        }
    }

    /// An agent in hand: on what runs now if it is the thread's own, else on its own default.
    fn ribbon_agent(&mut self, i: usize) {
        let own = self.ribbon_agents().get(i) == Some(&self.session.agent);
        let model = if own { view::current_model(&self.session.models_of(&self.session.agent), self.session.model_to_be()).unwrap_or(0) } else { 0 };
        (self.ribbon, self.ribbon_effort) = ((i, model), None);
    }

    /// A row under the choice, done once the panel is away. What is written stays in the box.
    fn ribbon_do(&mut self, what: &str) {
        let command = match what {
            "Stop" => return self.session.interrupt(),
            "Fork to a helper" => return self.session.fork_thread(),
            "Review changes" => {
                let r = self.unpark(false);
                return self.show_review(r, true);
            }
            "Commands and skills" => return self.native_menu("/".into()),
            "Compact" => "/compact",
            _ => slash::clear_word(&self.session.agent),
        };
        let draft = std::mem::take(&mut self.input);
        self.input.set(command);
        self.submit();
        self.input = draft;
        self.edited();
    }

    /// What is typed in the picker, found across every agent's models: (agent, model), the
    /// closest first, each word matching the agent or the model, one used here first among equals.
    pub fn ribbon_found(&self) -> Vec<(usize, String)> {
        let agents: Vec<(String, Vec<String>)> = self.ribbon_agents().into_iter().map(|a| { let m = self.session.models_of(&a); (a, m) }).collect();
        found_models(&self.input.text, &agents, &self.session.recent)
    }

    /// Everything what is typed finds: the models that have every word, the commands, conversations, files and the rest,
    /// then the models that only come close.
    pub fn panel_found(&self) -> Vec<Go> {
        let (q, agents) = (&self.input.text, self.ribbon_agents());
        let (mut rows, near): (Vec<Go>, Vec<Go>) = self.ribbon_found().into_iter().map(|(a, m)| Go::Model(agents[a].clone(), m))
            .partition(|g| matches!(g, Go::Model(a, m) if mallee::fits(q, &format!("{a} {m}"))));
        // (those that can't be chosen after the others)
        rows.sort_by_key(|g| matches!(g, Go::Model(a, m) if self.model_why(a, m).is_some()));
        let models = rows.len();
        // (those with a key are among the commands)
        let own = self.ribbon_does().into_iter().filter(|(name, key, _)| key.is_empty() && mallee::fits(q, &if *name == CLEAR { format!("{name} /clear new conversation") } else { name.to_string() })).map(|(name, ..)| Go::Does(name));
        for row in own.chain(self.palette()) {
            // (the row in hand is known by what it is: none stands there twice)
            if !rows[models..].contains(&row) { rows.push(row); }
        }
        // (of the commands, those with a word that begins so stand first: "re" is Review before "here")
        let begins = |label: &str| q.split_whitespace().all(|w| label.split_whitespace().any(|l| l.to_lowercase().starts_with(&w.to_lowercase())));
        let commands = rows[models..].iter().take_while(|r| matches!(r, Go::Do(..) | Go::Does(_))).count();
        // (and the one that clears a thread stands below them all, never first for "new" or "conversation")
        rows[models..models + commands].sort_by_key(|r| match r {
            Go::Does(CLEAR) => 2,
            Go::Do(name, _) | Go::Does(name) if begins(name) => 0,
            _ => 1,
        });
        rows.extend(near);
        rows
    }

    /// Where the row in hand stands among those found. None: it is gone, and Enter does nothing until another is chosen.
    fn found_at(&self, rows: &[Go]) -> Option<usize> {
        match &*self.found_held.borrow() {
            Some(held) => rows.iter().position(|r| r == held),
            None => (!rows.is_empty()).then_some(0),
        }
    }

    fn found_row(&self) -> Option<Go> {
        let rows = self.panel_found();
        self.found_at(&rows).map(|i| rows[i].clone())
    }

    /// The agent and model Enter would take, by name.
    fn ribbon_picked(&self) -> Option<(String, String)> {
        if self.input.text.is_empty() { return self.ribbon_chosen(); }
        if let Some(Go::Model(agent, model)) = self.found_row() { Some((agent, model)) } else { None }
    }

    /// The agent and model in the rows of choices, by name.
    fn ribbon_chosen(&self) -> Option<(String, String)> {
        let agent = self.ribbon_agents().get(self.ribbon.0)?.clone();
        let model = self.session.models_of(&agent).get(self.ribbon.1)?.clone();
        Some((agent, model))
    }

    /// The same in hand in a new list. Gone from it, what runs now is, and Enter changes nothing. What was drawn before
    /// takes no click any more.
    fn ribbon_again(&mut self, picked: Option<(String, String)>) {
        self.hits.borrow_mut().clear();
        let agents = self.ribbon_agents();
        let place = picked.and_then(|(agent, model)| {
            let ai = agents.iter().position(|a| *a == agent)?;
            self.session.models_of(&agent).iter().position(|m| *m == model).map(|k| (ai, k))
        });
        match place {
            Some(place) => self.ribbon = place,
            None => {
                self.ribbon_row = Row::Model;
                self.ribbon_agent(agents.iter().position(|a| *a == self.session.agent).unwrap_or(0));
            }
        }
    }

    /// The picker on an agent and one of its models.
    fn ribbon_to(&mut self, agent: &str, model: &str) {
        let ai = self.ribbon_agents().iter().position(|a| a == agent).unwrap_or(0);
        self.ribbon = (ai, self.session.models_of(agent).iter().position(|m| m == model).unwrap_or(0));
        self.ribbon_effort = None;
    }

    /// The dashboard's lines: every worktree mallee knows of this repository, on every machine, what
    /// needs you first: asking, working, finished unread, at rest.
    pub fn dash_rows(&self) -> Vec<DashRow> {
        let mut rows = self.dash_every();
        if !self.dash_all {
            rows.retain(|r| r.here || !r.agent.is_empty());
        }
        rows
    }

    /// Every line there could be: those with no agent too, which the dashboard leaves out until asked.
    pub fn dash_every(&self) -> Vec<DashRow> {
        let Some(m) = &self.world else { return vec![] };
        let root = self.checkout().to_string_lossy().trim_end_matches('/').to_string();
        let mut rows = Vec::new();
        let alone = true;
        let pane = self.session.pane();
        for (mach, up, wts) in m.places() {
            let project = mach == "projects";
            let (mach, wts) = if project { ("local".into(), m.inbox.clone()) } else { (mach, wts) };
            for (w, i) in wts.iter().flat_map(|w| (0..if alone && w.windows.iter().all(|w| !w.pane.is_empty()) { w.windows.len().max(1) } else { 1 }).map(move |i| (w, i))) {
                let win = w.windows.iter().filter(|x| x.kind == "agent" || readers::AGENTS.contains(&x.name.split('-').next().unwrap_or(""))).nth(i);
                let id = win.filter(|_| alone).map(|x| x.pane.clone()).unwrap_or_default();
                let sig = m.state(&w.name, &mach);
                // (its own screen, read from here, says so sooner than mallee does)
                let target = if mach == "local" { w.name.clone() } else { format!("{}@{mach}", w.name) };
                let key = if id.is_empty() { target.clone() } else { inbox_key(&mach, &w.path, &id) };
                let seen = self.details.get(&key).filter(|_| up);
                let state = match sig {
                    _ if !up => "rest",
                    _ if seen.is_some_and(|d| d.asks.is_some() || d.sign_in) => "asks",
                    _ if seen.is_some_and(|d| d.working) => "working",
                    _ if self.finished.contains(&key) || (mach == "local" && self.unread_pane(&id)) => "done",
                    Some(("asks you", _)) => "asks",
                    Some(("working", _)) => "working",
                    Some(("done", _)) => "done",
                    _ => self.sidebar.window_state(&mach, win),
                };
                rows.push(DashRow {
                    key,
                    pane: id.clone(),
                    target,
                    foreign: project || i > 0,
                    here: mach == "local" && w.path.trim_end_matches('/') == root && (id.is_empty() || id == pane),
                    // (a window mallee opened for an agent has the agent's name, or name-2 for a second)
                    agent: win.map(|x| if x.agent.is_empty() { x.name.split('-').next().unwrap_or("").to_string() } else { x.agent.clone() }).unwrap_or_default(),
                    window: win.map(places::Window::label).unwrap_or_default(),
                    line: sig.map(|(_, s)| s.line.clone()).unwrap_or_default(),
                    since: sig.map(|(_, s)| s.since.clone()).unwrap_or_default(),
                    name: w.name.clone(),
                    machine: mach.clone(),
                    up,
                    path: w.path.clone(),
                    branch: w.branch.clone(),
                    state,
                    dirty: w.dirty,
                    added: w.added,
                    deleted: w.deleted,
                });
            }
        }
        // the worktree this mallee is in: its agent is mallee's own, the main one
        if let Some(r) = rows.iter_mut().find(|r| r.here && r.agent.is_empty()).filter(|_| !self.session.home()) {
            r.agent = self.session.agent.clone();
            r.line = "the main agent".into();
            r.state = if self.session.state.asks.is_some() { "asks" } else if self.session.working() { "working" } else { "rest" };
        }
        // other repositories: what mallee says stands there (asks, works, finished unread)
        let main = m.worktrees.iter().find(|w| w.main).map(|w| w.path.trim_end_matches('/').to_string()).unwrap_or(root);
        let st = &m.standing;
        for (state, s) in st.waiting.iter().map(|s| ("asks", s)).chain(st.working.iter().map(|s| ("working", s))).chain(st.done_unread.iter().map(|s| ("done", s))) {
            let machine = if s.machine.is_empty() { "local".to_string() } else { s.machine.clone() };
            let ours = if machine == "local" { s.root.trim_end_matches('/') == main } else { rows.iter().any(|r| r.name == s.worktree && r.machine == machine) };
            if ours || s.repository.is_empty() {
                continue;
            }
            let target = format!("{}/{}", s.repository, if machine == "local" { s.worktree.clone() } else { format!("{}@{machine}", s.worktree) });
            rows.push(DashRow {
                pane: String::new(),
                key: target.clone(),
                target,
                name: format!("{}/{}", s.repository, s.worktree),
                up: true,
                path: s.root.clone(),
                branch: String::new(),
                agent: s.agent.clone(),
                window: String::new(),
                state,
                line: s.line.clone(),
                since: s.since.clone(),
                dirty: false,
                added: 0,
                deleted: 0,
                here: false,
                foreign: true,
                machine,
            });
        }
        rows.sort_by_key(|r| match r.state {
            "asks" => 0,
            "working" => 1,
            "done" => 2,
            _ => 3,
        });
        rows
    }

    /// ⌃L, /dash: the dashboard, or back to the conversation.
    fn toggle_dash(&mut self) {
        if !self.dash && (self.open_page(&pages::Kind::Inbox) || !self.leave_page()) { return; }
        self.inbox_pick = None;
        if self.world.is_none() {
            return self.session.note = "the dashboard is still reading the worktrees".into();
        }
        let waiting = if self.koala_welcome() {
            self.dash_rows().into_iter().find(DashRow::needs_you)
        } else { None };
        self.dash = !self.dash;
        self.dash_card = false;
        self.sync_watch();
        if self.dash {
            self.details.clear();
            self.hold(waiting.as_ref());
            (self.dash_moved, self.dash_asked) = (false, waiting.is_some());
            self.settle();
            self.refresh_inbox();
        }
    }

    /// Gone to another tab from it: this one shows its thread again, with what was typed there.
    fn leave_inbox(&mut self) {
        if self.dash && self.session.note.is_empty() { self.toggle_dash(); }
    }

    fn refresh_inbox(&mut self) {
        self.inbox_checking = self.refresh_projects.send(()).is_ok();
        let _ = self.refresh_machines.try_send(());
    }

    pub(crate) fn on_inbox(&self) -> bool { matches!(self.page, Some((pages::Kind::Inbox, _))) }

    /// Whether what the agents here show is read now.
    pub(crate) fn reads_agents(&self) -> bool { self.dash || self.on_inbox() || self.session.home() || !self.queued.is_empty() }

    /// What the dashboard's reader reads: the worktrees here, while it is up.
    fn sync_watch(&mut self) {
        let places = self.dash_rows().into_iter()
            .filter(|r| (!r.foreign || !r.pane.is_empty()) && r.up && r.machine == "local")
            .map(|r| Watched { remote: r.machine != "local", pane: r.pane, target: r.key, path: r.path, window: r.window, agent: r.agent }).collect();
        // home lists the agents that need you, as the dashboard does: read while either shows, or words wait for one
        let reads = self.reads_agents();
        // unread from here on, what was asked there can be answered or stopped: none of it is shown as asked on coming back
        if !reads { self.details.values_mut().for_each(|d| d.asks = None); }
        let mut watch = self.watch.lock().unwrap();
        let visible = std::mem::take(&mut watch.3);
        *watch = (reads, self.checkout().to_string_lossy().into_owned(), places, visible);
    }

    /// Where the row in hand stands among `rows`: the one place it is given a number, for the rows sort
    /// anew with every state.
    pub fn held_at(&self, rows: &[DashRow]) -> Option<usize> {
        let h = self.dash_held.as_ref()?;
        rows.iter().position(|r| r.key == h.key).or_else(|| {
            // a slow machine can list it without its pane, which its key goes by
            let mut like = (0..rows.len()).filter(|&i| {
                let r = &rows[i];
                r.pane.is_empty() != h.pane.is_empty() && (&r.machine, &r.path, &r.agent) == (&h.machine, &h.path, &h.agent)
            });
            like.next().filter(|_| like.next().is_none())
        })
    }

    /// The row in hand as it is now: before each draw, key and click, as a state can change with nothing said
    /// here. The first question to come is in hand, unless you have moved: then nothing but your own answer
    /// moves you to one. Of a row that left, the nearest drawn beside it is shown, for no digit until you move.
    fn settle(&mut self) {
        let rows = self.dash_rows();
        let asks = rows.iter().any(|r| r.state == "asks");
        let first = !self.dash_moved && asks && !std::mem::replace(&mut self.dash_asked, asks);
        self.dash_asked = asks;
        self.dash_held = if first || self.dash_held.is_none() {
            self.dash_lost &= !first;
            rows.first()
        } else if let Some(i) = self.held_at(&rows) {
            rows.get(i)
        } else {
            self.dash_lost = true;
            let drawn = self.dash_drawn.borrow();
            let at = self.held_at(&drawn).unwrap_or(0);
            let (above, below) = drawn.split_at(at);
            below.iter().chain(above.iter().rev()).find_map(|d| rows.iter().find(|r| r.key == d.key)).or(rows.first())
        }.cloned();
    }

    /// The row you moved to, or your answer moved you to.
    fn hold(&mut self, row: Option<&DashRow>) {
        self.dash_held = row.cloned();
        self.dash_lost = false;
    }

    /// The question last drawn with its choices, while it is still the one the row in hand asks.
    fn shown_question(&self) -> Option<&types::Asks> {
        let shown = self.dash_shown.borrow();
        let (key, was, _) = shown.as_ref()?;
        let held = self.dash_held.as_ref().filter(|h| !self.dash_lost && h.key == *key)?;
        self.details.get(&held.key)?.asks.as_ref().filter(|a| asks::same(a, was))
    }

    /// Local pane reads and remote inbox snapshots arrive independently. Replace only the
    /// polled set so a disconnected host loses its stale questions without losing local ones.
    fn update_details(&mut self, mut fresh: HashMap<String, Detail>, remote: bool) {
        let (mut begun, mut over) = (vec![], vec![]);
        for (key, now) in &fresh {
            if now.working {
                self.was_working.insert(key.clone());
                if self.finished.contains(key) { begun.push(key.clone()); }
            } else if self.was_working.remove(key) && now.asks.is_none() && !now.sign_in
                && !self.helper(key, now) && (remote || self.sidebar.panes.iter().any(|p| p.id == now.pane && p.state.is_empty())) {
                // (one of yours here, whose hooks say what it does, has it on its pane: `acts::turns`)
                over.push(key.clone());
            }
        }
        if !begun.is_empty() || !over.is_empty() {
            self.change_unread(|all| { all.retain(|k| !begun.contains(k)); all.extend(over); });
        }
        for r in self.dash_rows() {
            let polled = (r.machine != "local") == remote;
            if !polled && let Some(d) = self.details.remove(&r.key) {
                fresh.insert(r.key, d);
            }
        }
        self.was_working.retain(|key| fresh.contains_key(key));
        self.details = fresh;
        // (read for what waits too: yes is given for you only while you see it)
        if self.dash || self.session.home() { self.auto_answer(); }
        self.settle();
        self.run_queue();
        self.session.dirty = true;
    }

    /// A question's option taken for a worktree's agent: here by its pane, on a machine over ssh.
    fn answer_row(&mut self, target: &str, n: u64) -> Result<(), String> {
        if self.stood_still() { return Err(STOOD.into()); }
        let d = self.details.get(target).ok_or("nothing asks there")?;
        let a = d.asks.as_ref().ok_or("nothing asks there")?;
        let row = self.dash_rows().into_iter().find(|r| r.key == target).ok_or("it is gone")?;
        if !row.up || !asks::quick_choice(a, &row.agent, n) {
            return Err("Open this thread to answer".into());
        }
        let here = (!d.pane.is_empty()).then(|| (d.pane.clone(), a.clone()));
        if here.is_none() && (row.machine == "local" || row.pane.is_empty()) { return Err("Refresh to find the agent's terminal".into()); }
        let id = if here.is_some() { String::new() } else { d.prompt.clone().ok_or("Open this thread to answer")? };
        if !self.sending_choice.insert(row.key.clone()) { return Err("An answer is already on its way".into()); }
        let (tx, root) = (self.session.tx.clone(), self.checkout().to_string_lossy().into_owned());
        thread::spawn(move || {
            if let Some((pane, a)) = here {
                let sent = asks::reply(&pane, &row.agent, &a, &asks::Reply::Choices(vec![n]))
                    .map(|()| format!("Answered {} in {}", row.actor(), row.name));
                return drop(tx.send(Msg::InboxAnswered(row.key, sent)));
            }
            // what its machine says it did, and which machine that is
            let sent = alone::ask(&row.target, &root, "inbox-answer", &[&row.pane, &id, &n.to_string()])
                .map(|said| format!("{} on {}", said.trim(), row.machine));
            let _ = tx.send(Msg::InboxAnswered(row.key, sent));
        });
        Ok(())
    }

    /// What finished unread on other machines, as it is on disk: for the browser and the next mallee here too.
    fn change_unread(&mut self, change: impl FnOnce(&mut std::collections::HashSet<String>)) {
        self.finished = alone::change_unread(&config_file("unread"), &self.checkout().to_string_lossy(), change);
    }

    /// Whether another agent started it, here or on its machine: what it did its lead has read.
    fn helper(&self, key: &str, now: &Detail) -> bool {
        self.sidebar.panes.iter().any(|p| p.id == now.pane && p.helper())
            || self.world.iter().flat_map(|w| &w.standing.machines).any(|m| m.worktrees.iter()
                .any(|w| w.windows.iter().any(|x| x.parent.as_deref().is_some_and(|p| p != "-") && inbox_key(&m.name, &w.path, &x.pane) == key)))
    }

    /// Whether an agent here is done and nobody looked at it since.
    fn unread_pane(&self, pane: &str) -> bool { self.sidebar.panes.iter().any(|p| p.id == pane && p.unread()) }

    /// Looked at in the dashboard.
    fn looked_at(&mut self, r: &DashRow) {
        self.change_unread(|all| { all.remove(&r.key); });
        if let Some(p) = self.sidebar.panes.iter_mut().find(|p| r.machine == "local" && p.id == r.pane && p.unread()) {
            mallee::acts::read(&p.id);
            p.turn.clear();
        }
    }

    /// /auto: a worktree's agent is answered yes without you, each question once.
    fn auto_answer(&mut self) {
        if self.layout.questions.preview() { return; }
        for t in self.auto.clone() {
            let Some(row) = self.dash_rows().into_iter().find(|r| !r.foreign && r.target == t) else { continue };
            let Some(a) = self.details.get(&row.key).and_then(|d| d.asks.as_ref()) else { continue };
            if row.machine != "local" && mallee::wired::is(&row.pane) { continue; }
            if asks::manual_only(a) || mallee::plan::claudes(&row.agent, a) || pages::factory::has(self, &row.pane) { continue; }
            let Some(i) = a.options.iter().position(|o| o.to_lowercase().starts_with("yes")) else { continue };
            // (all agents are stopped: a yes would set it to work)
            let pane = self.details.get(&row.key).map_or("", |d| d.pane.as_str());
            if if pane.is_empty() { mallee::halt::over(&self.checkout().to_string_lossy()) } else { mallee::halt::of(pane) }.is_some() { continue; }
            let (text, n) = (a.text.clone(), i as u64 + 1);
            if self.answered.get(&t).is_some_and(|(q, at)| *q == text && at.elapsed() < Duration::from_secs(10)) {
                continue;
            }
            if self.answer_row(&row.key, n).is_ok() {
                self.session.note = format!("answering yes in {t}: {}", sub::on_one_row(&text));
            }
            self.answered.insert(t, (text, Instant::now()));
        }
    }

    /// The dashboard's choices haven't stood there for a moment, as those of the agent an answer moved you on to: `too_soon`.
    fn dash_too_soon(&mut self, r: &DashRow) -> bool {
        let soon = self.dash_shown.borrow_mut().as_mut().is_none_or(|(_, _, since)| {
            let soon = since.elapsed() < CLOSED;
            if soon { *since = Instant::now(); }
            soon
        });
        if soon { self.session.note = if self.marks_first(r) { CHOOSE_ONE } else { EARLY }.into(); }
        soon
    }

    fn send_inbox(&mut self, r: &DashRow, n: u64) {
        if self.dash_too_soon(r) { return; }
        self.session.note = match self.answer_row(&r.key, n) {
            Ok(()) => {
                self.inbox_answered = Some(r.key.clone());
                format!("Sending to {}…", r.target)
            }
            Err(e) => format!("could not answer: {e}"),
        };
    }

    /// Whether a number typed for this row's question marks its choice, for ↵ to send: choices are confirmed, or it
    /// could begin words of your own.
    pub fn marks_first(&self, r: &DashRow) -> bool {
        self.layout.questions.preview() || self.details.get(&r.key).and_then(|d| d.asks.as_ref()).is_some_and(|a| asks::own_key(a, &r.agent).is_some())
    }

    fn confirm_inbox(&mut self) {
        let Some((key, expected, n)) = self.inbox_pick.take() else { return };
        self.settle();
        if let Some(row) = self.dash_held.clone().filter(|r| r.key == key) && self.shown_question().is_some_and(|a| asks::same(a, &expected)) {
            self.send_inbox(&row, n);
        } else {
            self.session.note = "The question changed. Review the choices again.".into();
        }
    }

    /// A key on the dashboard's list: j k move, enter opens, a number answers the one that asks,
    /// m d x n do mallee's things with the line in hand, i goes to the card.
    fn dash_key(&mut self, key: KeyEvent) {
        if self.inbox_pick.is_some() && self.keys.questions.action(key.code) == Some(KeyCode::Enter) {
            return self.confirm_inbox();
        }
        if self.inbox_pick.take().is_some() && self.keys.questions.action(key.code) == Some(KeyCode::Esc) {
            return;
        }
        self.settle();
        let rows = self.dash_rows();
        let held = self.dash_held.clone();
        self.session.note.clear();
        self.dash_moved |= matches!(key.code, KeyCode::Down | KeyCode::Up | KeyCode::Char('j' | 'k' | 'g' | 'G'));
        // what is typed for a row is never for the one shown in its place
        if self.dash_lost && matches!(key.code, KeyCode::Char('1'..='9' | 'x' | 't')) {
            return self.session.note = "The agent you were on left the list. Pick one first".into();
        }
        match key.code {
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Up | KeyCode::Char('k') => {
                let at = self.held_at(&rows).unwrap_or(0);
                // the first press after your row left takes the one shown for it
                let to = if self.dash_lost { at }
                    else if matches!(key.code, KeyCode::Down | KeyCode::Char('j')) { (at + 1).min(rows.len().saturating_sub(1)) }
                    else { at.saturating_sub(1) };
                // what finished has been looked at once it is left
                if let Some(r) = held.filter(|_| to != at) { self.looked_at(&r); }
                self.hold(rows.get(to));
            }
            KeyCode::Char('a') => {
                self.dash_all = !self.dash_all;
                self.settle();
            }
            KeyCode::Char('g') => self.hold(rows.first()),
            KeyCode::Char('G') => self.hold(rows.last()),
            KeyCode::Char('i') | KeyCode::Tab => self.dash_card = true,
            KeyCode::Char('r') => self.refresh_inbox(),
            KeyCode::Char('/') => {
                self.dash_card = true;
                if self.input.text.is_empty() && self.session.state.asks.is_none() {
                    self.input.set("/".to_string());
                    self.edited();
                }
            }
            KeyCode::Enter => match held {
                Some(r) if r.here => self.toggle_dash(),
                Some(r) if !r.pane.is_empty() && r.machine != "local" && r.up => self.go_pane(&r.target, &r.pane),
                Some(r) if !r.pane.is_empty() && r.machine == "local" => {
                    match self.details.get(&r.key) {
                        Some(d) if !d.thread.is_empty() => {
                            self.open_checkout(r.path.into(), Some(d.thread.clone()));
                            self.leave_inbox();
                        }
                        // Trust and sign-in prompts can precede the first transcript.
                        Some(d) if !d.pane.is_empty() && mux::under() == mallee_mux::Mux::Tmux => self.screen_of(&d.pane.clone()),
                        _ => self.session.note = "Waiting for this agent's terminal · r to refresh".into(),
                    }
                }
                // another repository's: its session here
                Some(r) if r.foreign && r.machine == "local" => {
                    let session = format!("={}", tmux::session(&r.path));
                    if let Err(e) = tmux::run(&["switch-client", "-t", &session]) {
                        self.session.note = format!("could not go to {}: {e}", r.name);
                    }
                }
                Some(r) if r.foreign => self.session.note = format!("{} is on {}: mallee in that repository opens it", r.name, r.machine),
                Some(r) => {
                    self.looked_at(&r);
                    self.go_there(&r.target);
                    self.leave_inbox();
                }
                None => {}
            },
            KeyCode::Char(c) if c.is_ascii_digit() && c != '0' => {
                let Some(r) = held else { return };
                let n = c.to_digit(10).unwrap() as u64;
                if let Some(a) = self.shown_question().filter(|a| n <= a.options.len() as u64).cloned() {
                    if asks::own_key(&a, &r.agent) == Some(c.to_string()) {
                        if r.here && self.session.state.asks.as_ref().is_some_and(|q| asks::same(&a, q)) {
                            self.toggle_dash();
                            return self.answer(n);
                        }
                        return self.dash_key(KeyCode::Enter.into());
                    }
                    if self.marks_first(&r) {
                        if !self.dash_too_soon(&r) { self.inbox_pick = Some((r.key, a, n)); }
                    } else { self.send_inbox(&r, n); }
                } else if self.dash_shown.borrow().is_some() && self.shown_question().is_none() {
                    self.session.note = "The question changed. Review the choices again.".into();
                    self.session.dirty = true;
                } else if r.state == "asks" {
                    self.session.note = format!("{} asks in {} · {}", r.actor(), r.name, self.keys.hint("enter", "open to answer"));
                }
            }
            KeyCode::Char(c @ ('x' | 't')) => {
                let Some(r) = held.filter(|r| !r.foreign && !r.here) else { return };
                if !self.input.text.is_empty() || !self.input.images.is_empty() || self.session.state.asks.is_some() {
                    return self.session.note = "Finish the current draft or question first".into();
                }
                self.dash_card = true;
                self.fill(match c {
                    'x' => format!("/remove {}", r.target),
                    _ => format!("/next {} ", r.target),
                });
                self.edited();
            }
            KeyCode::Char('d') => {
                let Some(r) = held.filter(|r| r.machine == "local" && !r.foreign) else { return self.session.note = self.keys.hint("enter", "open diff on its machine") };
                let main = rows.iter().find(|x| x.machine == "local" && self.world.as_ref().is_some_and(|m| m.worktrees.iter().any(|w| w.main && w.name == x.name))).map(|x| x.branch.clone()).unwrap_or_else(|| "main".into());
                let show = format!("git diff --color=always --stat -p $(git merge-base HEAD {main} 2>/dev/null || echo HEAD) | less -R");
                if let Err(e) = tmux::run(&["display-popup", "-E", "-w", "90%", "-h", "90%", "-d", &r.path, &show]) {
                    self.session.note = format!("could not show its diff: {e}");
                }
            }
            KeyCode::Char('q') | KeyCode::Esc => self.toggle_dash(),
            _ => {}
        }
    }

    /// ⌃W: every machine and its worktrees; the one you are in, in hand.
    fn open_places(&mut self) {
        let Some(world) = &self.world else {
            return self.session.note = "the worktrees are still being read".into();
        };
        self.place_pick = world.here(&self.checkout().to_string_lossy())
            .map(|wt| PlaceRow::Checkout(wt.name.clone()))
            .unwrap_or_else(|| PlaceRow::Machine("local".into(), 0));
        self.overlay = Overlay::Places;
    }

    fn place_rows(&self) -> Vec<(String, bool)> {
        let Some(m) = &self.world else { return vec![] };
        let mut rows = Vec::new();
        for (mach, up, wts) in m.places() {
            rows.extend(wts.iter().map(|wt| (place_target(&mach, wt), up)));
        }
        rows
    }

    fn switch_checkout(&mut self, path: PathBuf) {
        self.open_checkout(path, None);
    }

    /// Prefer the existing host tab, including a shell-first checkout. A named thread must match exactly.
    fn open_checkout(&mut self, path: PathBuf, thread: Option<String>) { self.open_checkout_at(path, thread.map(|id| ThreadTarget { id, agent: None }), None); }

    /// On a review of that checkout, by its name: a window of its own then, as one already open there shows what it
    /// shows.
    fn open_checkout_at(&mut self, path: PathBuf, target: Option<ThreadTarget>, review: Option<String>) {
        let thread = target.as_ref().map(|t| t.id.clone());
        // (picked in a window of its own, a folder is opened there, whatever else shows it)
        let anew = self.picking && thread.is_none();
        if path == self.session.root && thread.is_none() && !anew {
            self.session.note = "Already here".into();
        } else if !path.is_dir() {
            self.session.note = format!("Missing folder: {}", path.display());
        } else if !self.session.queue.is_empty() || !self.queued.is_empty() {
            self.session.note = "Send or clear your queue before switching".into();
        } else if self.input.text.trim_start().starts_with('/') {
            self.session.note = "Finish or clear the command before switching".into();
        } else {
            let scope = self.draft_path();
            if (!self.input.text.is_empty() || !self.input.images.is_empty())
                && let Err(e) = drafts::checkpoint(&mut self.draft, &scope, &self.input)
            {
                return self.session.note = format!("Cannot switch · draft not saved: {e}");
            }
            let dir = path.to_string_lossy();
            let hosted = !self.layout.new_layout && std::env::var_os("TMUX").is_some();
            let agent = if let Some(id) = &thread {
                let matching: Vec<_> = mux::panes(&dir).into_iter().filter(|p| p.alive != Some(false)
                    && p.conversation() == id && p.in_directory(&dir)).collect();
                if matching.len() > 1 {
                    return self.session.note = "Multiple live agents · choose one in Agents or Ctrl+K then Ctrl+R to read".into();
                }
                if let Some(p) = matching.first() {
                    let project = mux::tagged(&p.id, "koala_project");
                    if !project.is_empty() && Path::new(&project) != self.checkout() {
                        return self.session.note = format!("Koala in {project} · open there or Ctrl+K then Ctrl+R to read");
                    }
                }
                matching.into_iter().next()
            } else { None };
            if hosted && !anew && review.is_none() {
                let pid = agent.as_ref().map(|p| p.follower.clone());
                if let Ok(out) = Command::new("tmux").args(["list-panes", "-s", "-F",
                    "#{pane_id}\t#{pane_pid}\t#{pane_current_command}\t#{pane_current_path}"]).output()
                    && let Some(id) = checkout_pane(&String::from_utf8_lossy(&out.stdout), &dir, thread.as_ref().map(|_| pid.as_deref().unwrap_or("")))
                {
                    return self.host(&["select-window", "-t", &id, ";", "select-pane", "-t", &id], &[]);
                }
            }
            if let (Some(id), Some(p)) = (&thread, &agent) && self.asks_for(&p.id, &path, id) { return; }
            if thread.is_none() && review.is_none() && mux::under() == mallee_mux::Mux::Tmux {
                let space = tmux::session(&dir);
                if tmux::run(&["list-panes", "-s", "-t", &format!("={space}:"), "-F", "#{pane_dead}\t#{pane_current_command}"])
                    .is_ok_and(|out| out.lines().any(|l| l.starts_with("0\t")))
                    && mux::panes(&dir).is_empty()
                {
                    return self.go_made(&dir);
                }
            }
            // Preserve a live conversation and any siblings. Reuse an empty home.
            self.host_panes.borrow_mut().0 = None;
            if !hosted || self.session.home() && self.host_panes().is_empty() && self.review.is_none() {
                self.switch_to = Some((path, target, review));
            } else {
                let exe = match mallee::executable() {
                    Ok(exe) => exe,
                    Err(e) => return self.session.note = e.to_string(),
                };
                if path == config_file("agent") {
                    let checkout = self.checkout().to_string_lossy().into_owned();
                    let exe = exe.to_string_lossy();
                    let mut command = vec!["new-window", "-c", &checkout, "env", "MALLEE_START=koala", &exe];
                    if let Some(id) = thread.as_deref() { command.extend(["--thread", id]); }
                    return self.new_mallee(&command[1..]);
                }
                let mut command = format!("exec {} --here", tmux::quote(&exe.to_string_lossy()));
                if let Some(id) = thread { command.push_str(&format!(" --thread {}", tmux::quote(&id))); }
                if let Some(slug) = review { command.push_str(&format!(" --review {}", tmux::quote(&slug))); }
                self.new_mallee(&["-c", &dir, &command]);
            }
        }
    }

    fn new_mallee(&mut self, args: &[&str]) {
        self.session.note = hosted::window(|| Command::new("tmux"), args).err().unwrap_or_default();
    }

    fn open_remote(&mut self, target: &str, root: &str) {
        let exe = mallee::executable().unwrap_or_else(|_| "mallee".into());
        let go = format!("{} go {} || sleep 10", tmux::quote(&exe.to_string_lossy()), tmux::quote(target));
        if std::env::var_os("TMUX").is_some() {
            return self.host(&["new-window", "-n", target, "-c", root, &go], &[]);
        }
        let line = format!("cd {} && {go}", tmux::quote(root));
        match herdr::in_tab(&line, target) {
            Some(Ok(_)) => self.session.note = format!("going to {target}…"),
            Some(Err(e)) => self.session.note = format!("could not go to {target}: {e}"),
            None => {
                let mut cmd = Command::new(exe);
                cmd.current_dir(root).args(["go", target]);
                self.foreground = Some(cmd);
            }
        }
    }

    fn go_there(&mut self, target: &str) {
        if let Some(path) = target.strip_prefix("project:") {
            return self.switch_checkout(path.into());
        }
        if target.contains('@') && self.place_rows().iter().any(|(t, up)| t == target && !up) {
            let m = target.split('@').nth(1).unwrap_or("");
            return self.session.note = format!("{m} does not answer: its agent may still run there, so it is not taken up here");
        }
        // here: mallee itself moves to the worktree
        if !target.contains('@') {
            let path = self.world.as_ref().and_then(|m| m.worktrees.iter().find(|w| w.name == target).map(|w| w.path.clone()));
            if let Some(dir) = path { return self.switch_checkout(dir.into()); }
            return self.session.note = format!("No local worktree called {target} · /worktrees to browse");
        }
        // on a machine: a window here on its session there (mallee go), else a tab beside this one
        let root = self.checkout().to_string_lossy().into_owned();
        self.open_remote(target, &root)
    }

    /// Whether what is in the field is for mallee to do now, and never waits as words for this thread's agent: its
    /// places' commands, and any while words taken back are there (`submit` refuses those that would lose them).
    fn own_command(&self) -> bool {
        let Some(typed) = self.input.text.trim_start().strip_prefix('/') else { return false };
        let words: Vec<&str> = typed.split_whitespace().collect();
        self.next_taken.is_some() || words == ["subs"] || words.first().is_some_and(|cmd| slash::PLACE_COMMANDS.contains(cmd) || matches!(*cmd, "open" | "memory"))
    }

    /// The worktree commands: /places, /go, /dash, /remove, /all, /next, /auto. None when the words are not one of them.
    /// `typed` is the same with its line breaks, after the /.
    fn place_command(&mut self, typed: &str, words: &[&str]) -> Option<()> {
        const USAGE: &str = "/go <worktree>[@<machine>] · /places · /dash · /all <words> · /next <worktree> <words> · /remove · /auto";
        let past = |n: usize| (0..n).fold(typed.trim_start(), |rest, _| rest.find(char::is_whitespace).map_or("", |i| rest[i..].trim_start()));
        let cmd = *words.first()?;
        // the agents and their subagents
        if words == ["subs"] {
            self.open_subs();
            return Some(());
        }
        if !slash::PLACE_COMMANDS.contains(&cmd) {
            return None;
        }
        let says = matches!(cmd, "all" | "next");
        if self.world.is_none() || says && !self.next_read {
            // its words are not lost
            if says { self.input.set(format!("/{typed}")); }
            self.session.note = format!("/{cmd}: the worktrees are still being read");
            return Some(());
        }
        match words {
            ["places"] => self.open_places(),
            ["dash"] => self.toggle_dash(),
            // its agent's questions are answered yes without you, or no longer
            ["auto", target] => {
                self.session.note = if let Some(i) = self.auto.iter().position(|t| t == target) {
                    self.auto.remove(i);
                    format!("{target} asks you again")
                } else if self.layout.questions.preview() {
                    "Question confirmation is on. Review each answer in the Inbox.".into()
                } else {
                    self.auto.push(target.to_string());
                    format!("{target} is answered yes without you while the dashboard is up: /auto {target} again stops it.\nPlans from claude still wait for you.")
                };
                self.auto_answer();
            }
            // one with work not committed is refused, and says so; nothing is forced from here
            ["remove", target] if target.contains('@') => self.session.note = format!("{target} is on a machine: bring it back (m), then remove it"),
            ["remove", target] => self.pending_projects = Some(projects::Start::Remove(target.to_string())),
            // said to every agent but this one
            ["all", said @ ..] if !said.is_empty() => {
                let to: Vec<DashRow> = self.dash_rows().into_iter().filter(|r| !r.here && !r.foreign && r.up && !r.window.is_empty()).collect();
                if to.is_empty() {
                    self.input.set(format!("/{typed}"));
                    self.session.note = "no other agent to tell".into();
                    return Some(());
                }
                self.say_all(to, past(1));
            }
            // said to one agent once it has stopped working
            ["next", first, said @ ..] if !said.is_empty() => {
                // the one mallee wrote there, else the longest name it begins with, as one can hold spaces: "my side" is
                // not "my", also with no agent there, with nothing said to it, or gone since its words were taken back
                let known = self.place_rows().into_iter().map(|(name, _)| name).chain(self.next_taken.as_ref().map(|q| q.target.clone()));
                let longest = known.filter(|name| words[1..].starts_with(&name.split_whitespace().collect::<Vec<_>>()))
                    .chain([first.to_string()]).max_by_key(String::len)?;
                let target = self.next_for.clone().unwrap_or(longest);
                let said = past(1 + target.split_whitespace().count());
                if said.is_empty() {
                    self.input.set(format!("/{typed}"));
                    self.session.note = USAGE.into();
                } else {
                    self.next_for = None;
                    self.say_next(&target, said.into());
                }
            }
            ["go", target] => self.go_there(target),
            _ => {
                if says { self.input.set(format!("/{typed}")); }
                self.session.note = USAGE.into();
            }
        }
        Some(())
    }

    /// shift+tab: the agent's modes, on the one it is in.
    fn open_modes(&mut self) {
        let pane = self.session.pane();
        // Keep the rows as drawn. An update before Enter must never move a different mode under the cursor.
        let (current, rows): (_, Vec<_>) = if mallee::wired::is(&pane) {
            mallee_driver::wire::modes(&mallee::wired::dir(&pane)).map(|s| {
                (s.current, s.choices.into_iter().map(|c| (c.value, c.about.replace(['\n', '\t'], " "))).collect())
            }).unwrap_or_default()
        } else {
            (self.session.mode.clone(), live::modes(&self.session.agent).iter().map(|&(m, d)| (m.to_string(), d.to_string())).collect())
        };
        if rows.is_empty() || pane.is_empty() {
            return self.session.note = format!("{} has no modes mallee knows, or is not running yet", self.session.agent);
        }
        let pick = rows.iter().position(|(m, _)| *m == current).unwrap_or(0);
        self.modes = ModeMenu { pane, current, rows, pick };
        self.overlay = Overlay::Modes;
    }

    /// tab on an empty prompt: the ribbon, on the agent and model in hand.
    fn open_ribbon(&mut self) {
        self.session.retry_opencode();
        if self.left_at.is_none() { self.sidebar.switching.clear(); }
        // (typing there finds these too)
        self.tabs.read_designs(&self.session.common);
        self.read_shared();
        self.left_at = None;
        self.draft_choices.clear();
        self.links = None;
        self.machine_threads = mallee::context::palette();
        self.reach = threads::machines().into_iter().map(|(name, _)| name).collect();
        self.read_catalog();
        let agents = self.ribbon_agents();
        let ai = agents.iter().position(|a| *a == self.session.agent).unwrap_or(0);
        let mi = view::current_model(&self.session.models_of(&agents[ai]), &self.session.model).unwrap_or(0);
        // (at its limit another agent is what is looked for)
        let limited = self.session.at_limit().is_some_and(|says| says != mallee::acts::OVER) || self.session.asks_of_limit();
        (self.ribbon, self.ribbon_row, self.ribbon_effort) = ((ai, mi), if limited { Row::Agent } else { Row::Model }, None);
        self.open_filter(Overlay::Ribbon);
    }

    fn open_filter(&mut self, picker: Overlay) {
        if self.overlay == Overlay::None { self.picker_draft = Some(std::mem::take(&mut self.input)); }
        else { self.input.clear(); }
        self.found.clear();
        self.overlay = picker;
    }

    fn filter_changed(&mut self) {
        if self.overlay == Overlay::Ribbon {
            self.found_held.take();
            self.search_everywhere();
            self.search_notes();
        } else if self.overlay == Overlay::Timeline {
            self.pick = 0;
            self.search_turns();
        } else {
            self.pick = 0;
            if self.popup_choices.is_empty() {
                self.search_everywhere();
                self.search_notes();
            }
        }
    }

    fn close_filter(&mut self) {
        self.sidebar.switching.clear();
        self.popup_choices.clear();
        self.show_archived = false;
        self.input = self.picker_draft.take().unwrap_or_default();
        self.overlay = Overlay::None;
    }

    /// enter on the ribbon: on the home it is the agent you start with; in a
    /// conversation the same agent switches model, another takes it over.
    /// The dock's agent `i` taken, on the model it was last used with.
    fn dock_to(&mut self, i: usize) {
        let Some(agent) = self.ribbon_agents().get(i).cloned() else { return };
        self.ribbon = (i, self.session.models_of(&agent).iter().position(|m| *m == self.session.model).unwrap_or(0));
        self.ribbon_effort = None;
        self.take_ribbon();
    }

    /// What Enter does with the agent and model in hand on the ribbon, or why it does nothing. None where nothing would
    /// change, or no conversation goes on: there it is only what the first message starts.
    // ponytail: at work it is refused; once a switch can wait (switch-state) the line says that it will
    fn switch_line(&self) -> Option<Result<String, String>> {
        let s = &self.session;
        let (ai, model) = if self.input.text.is_empty() { (self.ribbon.0, None) } else {
            let (agent, model) = self.ribbon_picked()?;
            (self.ribbon_agents().iter().position(|a| *a == agent)?, Some(model))
        };
        let agent = self.ribbon_agents().get(ai).cloned()?;
        let model = model.or_else(|| s.models_of(&agent).get(self.ribbon.1).cloned()).unwrap_or_default();
        if !self.sidebar.switching.is_empty() {
            if model.is_empty() { return Some(Err("Choose a model.".into())); }
            if let Some(why) = self.model_why(&agent, &model) { return Some(Err(why)); }
            return Some(Ok(format!("Switch {} marked agents to {agent} · {model}. Other agents hand over their conversations.", self.sidebar.switching.len())));
        }
        let (now, other) = (&s.agent, agent != s.agent);
        let models = s.models_of(now);
        let same = model.is_empty() || view::current_model(&models, s.model_to_be()).is_some_and(|i| models[i] == model);
        let effort = self.ribbon_effort.as_ref().filter(|e| self.input.text.is_empty() && (other || !same || **e != s.effort));
        // (the one that runs, chosen again: nothing waits any more)
        if !other && same && effort.is_none() && self.switch_waits() { return Some(Ok(format!("{now} stays as it is, and the switch that waits is taken back."))); }
        let on = if same && !other { s.model_to_be() } else { &model };
        let back = s.hand_next.as_ref().is_some_and(|h| h.from == agent);
        if (other || !same || effort.is_some() && !on.is_empty()) && !back && let Some(why) = self.model_why(&agent, on) {
            // (the limit's own end: one without is held against nothing, see `acts::at_limit`)
            if self.limit_of(&agent, on) == Some(&why) && let Some((_, ends)) = self.at_limit.get(&(agent.clone(), on.to_string())) {
                let who = if on.is_empty() || self.limit_of(&agent, "").is_some() { agent } else { format!("{agent}'s {on}") };
                let when = readers::clock(*ends, mallee::session::now(), readers::offset);
                // ("16:59" today, "Wed 01:00" another day)
                let at = if when.len() == 5 { "at " } else { "" };
                return Some(Err(format!("{who} has reached its limit. It goes on {at}{when}.")));
            }
            // (what is to be named says of which agent)
            return Some(Err(if on.is_empty() { why } else { format!("{agent} · {on}: {why}") }));
        }
        if s.home() && !(s.disconnected() && other) || !other && same && effort.is_none() { return None; }
        let named = [if same { s.model_to_be() } else { &model }].into_iter().chain(effort.map(|e| e.as_str())).collect::<Vec<_>>().join(" · ");
        // another one was picked already and starts with the next message: until then there is a way back, and nothing else to stop it
        if let Some(h) = &s.hand_next {
            if h.from == agent { return Some(Ok(format!("Back to {agent} as it was. Nothing has gone to {now}."))); }
            if !other { return Some(if named.is_empty() { Err("Choose a model with that effort.".into()) } else { Ok(format!("{now} starts on {named} with this message.")) }); }
        }
        let restarts = !other && mallee::agents::typed_switch(now, "", "").is_none();
        // (what `hand` and `try_switch` refuse is refused here, before Enter)
        if (other || restarts) && !s.home() {
            if self.thread_pane().is_some_and(|p| !p.machine.is_empty()) { return Some(Err(format!("{} runs on another machine and can't be switched from here.", s.runs()))); }
            if s.target().terminal.is_some() || self.thread_pane().is_some_and(mux::Pane::own_shell) { return Some(Err(format!("{} was started in your own terminal, which would close with it. End it there, or start a new thread.", s.runs()))); }
        }
        if let Some((_, sides)) = &s.cut { return Some(Err(format!("{} Choose first which one stays.", cut::cut_off(sides)))); }
        if s.state.asks.is_some() && !(other && s.asks_of_limit()) { return Some(Err("Answer the question first.".into())); }
        if s.switch.as_ref().is_some_and(|s| s.at == mallee::switching::At::Going) { return Some(Err(format!("{} is being switched. Choose again in a moment.", s.runs()))); }
        let turn = s.working() || s.told();
        if turn && other { return Some(Err(format!("Stop {} first.", s.runs()))); }
        if !turn && s.sending() { return Some(Err(format!("{now} is about to get your message. Switch after that."))); }
        if !other && same && s.model_to_be().is_empty() { return Some(Err("Choose a model with that effort.".into())); }
        if restarts && s.conv.is_none() { return Some(Err(format!("Say something first: {now} takes a model as it starts."))); }
        if turn { return Some(Ok(format!("{now} works to the end of this turn, then goes on with {named}."))); }
        let stay = format!("Thoughts and tool output stay with {}.", s.runs());
        // (with none named, the one used last where the agent's own choice could be a "never")
        let on = self.starts_on(&agent).and_then(|on| on.as_ref().ok()).filter(|on| model.is_empty() && !on.is_empty()).map(|on| format!(" on {on}")).unwrap_or_default();
        Some(Ok(if other && agent == "pi" {
            // (all of it in the first sentence, which stands in a narrow window too)
            if s.was_said_first("pi") { format!("pi takes over{on} with this message, and never asks first. {stay}") }
            else { format!("pi never asks first, and may want a second Enter; then it takes over{on} with this message. {stay}") }
        } else if other && agent == "grok" && s.conv.is_some() {
            let says = mallee::session::GROK_DECIDES;
            if s.was_said_first("grok") { format!("grok takes over{on} with this message. {says} {stay}") }
            else { format!("{says} It may want a second Enter; then grok takes over{on} with this message. {stay}") }
        } else if other {
            format!("{agent} takes over{on} with this message. {stay}")
        } else if restarts {
            format!("Starts {now} again on this thread, with {named}.")
        } else {
            format!("{now} goes on with {named} from your next message.")
        }))
    }

    fn take_ribbon(&mut self) {
        self.overlay = Overlay::None;
        let agents = self.ribbon_agents();
        let Some(agent) = agents.get(self.ribbon.0).cloned() else { return };
        let mut model = self.session.models_of(&agent).get(self.ribbon.1).cloned().filter(|m| !m.is_empty());
        let effort = self.ribbon_effort.take();
        // (what is being taken up would overwrite it)
        if self.session.home() && self.session.starting.as_ref().is_some_and(|s| s.conv.is_some()) {
            return self.session.refuse("Its agent is starting: pick once it is up.".into());
        }
        // (one that ended here still has its conversation: another agent takes that over)
        if self.session.home() && !(self.session.disconnected() && agent != self.session.agent) {
            if let Some(m) = model.as_deref() {
                match models::may_start_session(&self.session.agents, &agent, m, effort.as_deref().unwrap_or(""), None, None) {
                    Ok(started) => model = Some(started.model),
                    Err(e) => return self.session.note = e.to_string(),
                }
            }
            self.session.skills = slash::skills(&agent, &self.session.root);
            self.session.agent = agent;
            self.session.model = model.unwrap_or_default();
            self.session.effort = mallee::session::switch_effort_now(&self.session.agent, &self.session.model, effort.as_deref(), &self.session.effort);
            remember(&self.session.agent, &self.session.model);
            let (a, m) = (self.session.agent.clone(), self.session.model.clone());
            self.session.used(&a, &m);
        } else if agent == self.session.agent {
            let stays = self.ribbon_stays();
            let effort = effort.filter(|e| !stays || *e != self.session.effort);
            match model.filter(|_| !stays) {
                Some(m) => self.session.switch_model(&m, effort.as_deref()),
                None if effort.is_some() => self.session.switch_effort(&self.session.model_to_be().to_string(), effort.as_deref().unwrap_or_default()),
                None if self.switch_waits() => self.switch_back(),
                None => {}
            }
        } else {
            self.hand(&agent, model.as_deref(), effort.as_deref());
        }
    }

    /// enter on the timeline: join a conversation open here, or take it up
    /// with its own agent; alt enter hands it to the agent in hand.
    fn take_up(&mut self, id: &str, hand_to_mine: bool) {
        let Some(h) = self.session.heads.iter().find(|h| h.id == id).cloned() else {
            return self.session.note = "That thread is no longer available".into();
        };
        self.take_up_head(h, hand_to_mine);
    }

    fn take_up_head(&mut self, h: ConversationHead, hand_to_mine: bool) {
        if self.overlay == Overlay::Timeline { self.close_filter(); }
        if hand_to_mine && h.agent == self.session.agent {
            return self.session.note = format!("it is {}'s already: enter takes it up", h.agent);
        }
        self.pick = 0;
        if !hand_to_mine && !h.gone && h.cwd != self.session.root.to_string_lossy() && Path::new(&h.cwd).is_dir() {
            return self.open_checkout(h.cwd.into(), Some(h.id));
        }
        // refused before the draft here is put away
        if !hand_to_mine && h.pane.is_empty() && let Err(e) = mux::folder(&h.cwd) { return self.session.note = e; }
        if !hand_to_mine && (h.pane.is_empty() || !mux::alive(&h.pane)) && self.offers_terminal(&h.conv) { return; }
        // in another window here, or to be asked for
        if !hand_to_mine && !h.pane.is_empty() && mux::held_elsewhere(&h.pane) { return self.open_checkout(h.cwd.into(), Some(h.id)); }
        let kept_for = self.kept_for.clone();
        let Some(draft) = self.put_away() else { return };
        let epoch = self.session.target().epoch;
        self.session.take_up(h, hand_to_mine);
        self.session.show_waking();
        // refused all the same: this thread stays, and what was written in it
        if !hand_to_mine && self.session.starting.is_none() && self.session.target().epoch == epoch {
            // (nothing is put back anew: why it was refused stays to be read)
            self.kept_for = kept_for;
            if let Some(path) = draft {
                let why = std::mem::take(&mut self.session.note);
                self.load_draft(&path);
                self.session.note = why;
            }
        }
    }

    /// Where no agent may be started on this conversation, as one that runs may have it (`mux::can_resume`): says why,
    /// and offers that one's own terminal.
    fn offers_terminal(&mut self, c: &Conversation) -> bool {
        let mut panes = mux::all_panes();
        panes.retain(|p| !self.session.is_warm(p) && p.agent == c.agent && p.alive != Some(false) && p.in_directory(&c.cwd));
        // (one labelled with it is joined, and of two nobody's to choose: `Session::take_up` looks, and says so)
        if panes.iter().any(|p| mallee::session::matches_conversation(p, c)) { return false; }
        let Err(why) = mux::can_resume(c, &panes) else { return false };
        self.session.note = why;
        // (one that says it has it is joined by its thread, not by its terminal)
        if let Some(p) = panes.iter().find(|p| p.conversation().is_empty() && mux::can_resume(c, std::slice::from_ref(*p)).is_err()) {
            self.session.note = format!("⌃\\ opens the terminal of the {} that runs here · {}", c.agent, self.session.note);
            (self.offered, self.offered_at) = (Some((p.id.clone(), self.session.note.clone())), None);
        }
        self.session.dirty = true;
        true
    }

    /// Whether an agent's live terminal is not opened by the key in hand: an Enter held a moment too long, or pressed twice, would
    /// be a yes to whatever it asks there, a folder to trust as well. It is offered, for ⌃\ to open. Of another agent than the
    /// thread's own it isn't known here whether it asks just now.
    fn kept_out(&mut self, pane: &str, at: Option<(&str, &Path)>) -> bool {
        // (a thread with no terminal has none an Enter could go into)
        if !self.entered || mallee::wired::is(pane) { return false; }
        let own = at.is_none() && pane == self.session.pane();
        // (an agent just started may ask already what wasn't read yet)
        if own && self.session.state.asks.is_none() && !self.session.state.sign_in && !self.session.target().may_ask_now() { return false; }
        let note = self.keys.hint("ctrl-\\", "opens this agent's terminal, where Enter could answer for you");
        if own { self.question.error = Some(note.clone()); }
        (self.offered, self.offered_at) = (Some((pane.into(), note.clone())), at.map(|(target, root)| (target.into(), root.into())));
        self.session.note = note;
        self.session.dirty = true;
        true
    }

    /// The line about a screen mallee doesn't know, with the key (or a click) that opens its terminal.
    fn offers_first_screen(&mut self) {
        let line = format!("{}{}", self.session.agent, mallee::session::SHOWS_UNKNOWN);
        self.session.note = format!("{line} · {}", self.keys.hint("ctrl-\\", "opens its terminal"));
        (self.offered, self.offered_at) = (Some((self.session.pane(), self.session.note.clone())), None);
        self.session.dirty = true;
    }

    /// The terminal offered, while the note on the screen says so.
    fn takes_offer(&mut self) -> Option<String> {
        self.offered.take().filter(|(_, note)| self.session.note.starts_with(note.as_str())).map(|(pane, _)| pane)
    }

    /// Whether something else than the thread has the keys.
    fn behind(&self) -> bool {
        self.dash || self.left_at.is_some() || self.page.is_some() || self.overlay != Overlay::None
            || self.stop.is_some() || self.halting.is_some() || self.jobs.is_some() || self.tabs_listed()
    }

    /// Its thread is in front again: a key for what was there till now is no answer to what it asks.
    fn comes_back(&mut self) { self.question.up.set(None); }

    /// A frame has been written out. What a key or a click has to wait 0.7 s for stands on the screen from now, not from
    /// when it was drawn or heard of since the frame before: with a slow write the wait would run ahead of the eye.
    fn on_screen(&mut self) {
        let (written, now) = (self.written, Instant::now());
        let seen = move |at: Instant| if at > written { now } else { at };
        self.written = now;
        self.question.up.set(self.question.up.get().map(seen));
        self.question.send.set(self.question.send.get().map(|(rect, at)| (rect, seen(at))));
        for (_, at) in self.card_rows.get_mut().values_mut() { *at = at.map(seen); }
        if let Some((_, _, at)) = self.dash_shown.get_mut() { *at = seen(*at); }
        if let Some(menu) = &self.halting { menu.asked.set(menu.asked.get().map(seen)); }
        if let Some((_, page)) = &mut self.page { page.on_screen(&seen); }
        (self.closed, self.gone) = (self.closed.map(seen), self.gone.map(seen));
    }

    /// A draft stays with the conversation it was written for, including across subagent tabs.
    fn leave_thread(&mut self) -> bool { self.put_away().is_some() }

    /// Leaves the thread: the file of the draft left with it, if there was one. None where it can't be left.
    fn put_away(&mut self) -> Option<Option<PathBuf>> {
        // it would wait where nobody sends it
        let kept = if self.session.queue.is_empty() { self.keep_yours() } else { Err("send or clear your queue first".into()) };
        if let Err(e) = kept {
            self.session.note = format!("Cannot switch · {e}");
            return None;
        }
        // whatever takes another thread up comes by here: never behind a page
        if !self.leave_page() { return None; }
        self.close_right();
        self.input.clear();
        let draft = self.draft.take().map(|d| d.path().to_path_buf());
        // (back here before the next one's conversation was known, its words are put back as after any other)
        self.kept_for = None;
        self.outgoing = None;
        self.question = Question::default();
        self.sub_card = None;
        (self.plan_sent, self.plan_words) = (None, None);
        self.session.plan_left();
        self.nav = None;
        self.vim = false;
        Some(draft)
    }

    fn menu(&self) -> Vec<Item> {
        if self.menu_shut || self.session.state.asks.is_some() {
            return vec![];
        }
        if let Some(q) = self.input.text.strip_prefix("/popup ") {
            return popups::complete(self.checkout(), q.trim());
        }
        if self.input.text.starts_with('/') {
            // the place commands, offered as they are typed
            if self.world.is_some() {
                let places: Vec<String> = self.place_rows().into_iter().map(|(t, _)| t).collect();
                if let Some(rows) = slash::places(&self.input.text, &places) {
                    return rows;
                }
            }
            let mut rows = slash::complete(&self.input.text, &self.session.agent, &self.session.model, &self.session.agents, &self.session.skills);
            if mallee::wired::is(&self.session.pane()) {
                rows.retain_mut(|row| {
                    if !matches!(row.insert.as_str(), "/native plan" | "/plan") { return true; }
                    if self.input.text.starts_with("/native ") || self.session.plan_command() != slash::Plan::Mode { return false; }
                    row.insert = "/plan".into();
                    row.group = format!("{}'s own", self.session.agent);
                    row.hint = "switch to plan mode".into();
                    true
                });
            }
            if self.world.is_some() && !self.input.text.contains(' ') {
                rows.extend(slash::mallee_first(&self.input.text[1..]));
            }
            rows
        } else {
            if slash::naming(&self.input.text).is_some_and(|(_, q)| !q.contains(char::is_whitespace)) { self.read_files(); }
            slash::files(&self.input.text, &self.files.lock().unwrap())
        }
    }

    /// The files @ offers, read again while one is being named: those made since are among them.
    fn read_files(&self) {
        // (whoever reads them holds them too: one at a time)
        if self.files_read.get().elapsed() < Duration::from_secs(2) || Arc::strong_count(&self.files) > 1 { return; }
        self.files_read.set(Instant::now());
        list_files(self.files.clone(), self.session.root.clone());
    }

    /// /stop: the agent in hand and its subs ended (each sub's worktree as mallee sub stop leaves it),
    /// and mallee with them.
    fn stop_all(&mut self) {
        let root = self.session.root.to_string_lossy().into_owned();
        let main = self.session.tabs.first().map_or(self.session.pane(), |t| t.pane.clone());
        let panes = mux::all_panes();
        let lead = panes.iter().find(|p| p.id == main);
        let ended = || {
            if let Some(p) = lead { sub::may_end(p).map_err(|e| format!("Not stopped: {e}"))?; }
            let mut said = vec![];
            for p in mux::panes(&root).iter().filter(|p| p.parent == main) { said.push(sub::end(&root, p)?); }
            match lead { Some(p) => sub::end_agent(p).map_err(|e| format!("Not stopped: {e}"))?, None => mux::close(&main) }
            Ok::<_, String>(said)
        };
        match ended() {
            Ok(said) => self.session.said_at_end.extend(said),
            Err(e) => { self.session.dirty = true; self.session.note = e; return; }
        }
        self.session.unfollow();
        self.session.said_at_end.push(format!("{} stopped", self.session.agent));
        self.stopped_all = true;
        self.quit = true;
    }

    /// It said something of its own (what was queued, its subs' news, held first words): the view goes
    /// back down to it, as when you say something.
    fn went_down(&mut self, sent: Option<Instant>) {
        if self.session.sent != sent && self.session.sent.is_some() {
            self.recap_open = false;
            self.scroll = 0;
        }
    }

    /// Home's new notes, asked for again every 10 s while it shows (a git call and a database read, off the screen's thread).
    fn ask_notes_new(&mut self) {
        if !self.session.home() || self.notes_asked.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) { return; }
        self.notes_asked = Some(Instant::now());
        let (tx, root) = (self.session.tx.clone(), self.session.root.clone());
        thread::spawn(move || {
            let mut new = Vec::new();
            let dirs = mallee::notes::repo_dir_in(&root).into_iter().chain([mallee::notes::global_dir()]);
            for dir in dirs.filter(|d| d.join("notes.db").exists()) {
                let Ok(notes) = mallee::notes::Notes::open(&dir) else { continue };
                for n in notes.unseen().unwrap_or_default().into_iter().take(4) {
                    new.push((format!("{} · {}", n.title, n.by), dir.join(format!("{}.md", n.slug))));
                }
            }
            let _ = tx.send(Msg::NotesNew(new));
        });
    }

    fn drain(&mut self) {
        self.ask_notes_new();
        self.refresh_sidebar();
        self.cut_tick();
        while let Ok(msg) = self.session.rx.try_recv() {
            let mut unconfirmed = None;
            if let Some((draft, input)) = &self.outgoing {
                let epoch = self.session.target().epoch;
                match &msg {
                    Msg::Turns(e, turns) if *e == epoch => {
                        // A conversation taken up again is read from its start: a turn with no time is this one only
                        // where the thread was new, or the turns before it were here when it was sent.
                        let since = if self.outgoing_new { Some(0) } else { Some(self.session.sent_after).filter(|n| *n > 0) };
                        if has_turn(draft, input, turns.iter().filter(|t| !self.session.live.contains_key(&t.n)), since)
                            && let Some((draft, _)) = self.outgoing.take()
                            && let Err(e) = draft.delivered()
                        {
                            self.session.note = format!("Sent · cannot clear saved draft: {e}");
                        }
                    }
                    Msg::SendFailed(e, _) if *e == epoch => self.return_draft(),
                    // the one it is handed over from goes as its place is taken: `HandedOn` tells what came of these words
                    Msg::Ended(e, ..) if *e == epoch && self.session.starting.as_ref().is_some_and(|s| s.replaces.is_some() && s.words.is_some()) => {}
                    // held for an agent that was starting, it was never said to it
                    Msg::Ended(e, ..) if *e == epoch && self.session.first.is_some() => self.return_draft(),
                    // typed to one that is gone: it has it or not, and you choose
                    Msg::Ended(e, last, _) if *e == epoch => {
                        // (read again from its end, a long one's turns are not numbered as those here)
                        let arrived = has_turn(draft, input, self.session.read_again().iter(), self.outgoing_new.then_some(0));
                        self.session.rested = false;
                        if let Some((draft, _)) = self.outgoing.take() && !(arrived && draft.delivered().is_ok()) { unconfirmed = Some(last.clone()); }
                    }
                    Msg::Started(Err(_)) => self.return_draft(),
                    Msg::HandedOn(e, Err(_)) if *e == epoch => self.return_draft(),
                    // a command has no turn of its own
                    Msg::Delivered(e) if *e == epoch && input.text.trim_start().starts_with('/') => {
                        if let Some((draft, _)) = self.outgoing.take() { let _ = draft.delivered(); }
                    }
                    // the one started as mallee opened, which these words wait for
                    Msg::Warmed(Err(_)) if self.session.warm_awaited() => self.return_draft(),
                    _ => {}
                }
            }
            // A terminal repaint can briefly clear every option. Keep keystrokes in the answer field
            // until the next frame. Delivery still re-reads the pane before sending anything.
            if self.session.state.asks.is_some() && let Msg::State(e, state) = &msg && *e == self.session.target().epoch {
                let q = &mut self.question;
                if state.asks.is_none() && !state.sign_in && !state.interrupted
                    && !state.working && (q.words.is_some() || q.paused.is_some() || q.ticks.is_some() || q.pick.is_some() || q.stale || q.pending) {
                    if q.missing_since.get_or_insert_with(Instant::now).elapsed() < Duration::from_millis(750) { continue; }
                } else {
                    q.missing_since = None;
                }
            }
            let changing = matches!(msg, Msg::State(..) | Msg::Ended(..) | Msg::Answered(..) | Msg::Started(..) | Msg::HandedOn(..));
            let asked = self.session.state.asks.as_ref().filter(|_| changing).cloned();
            let sent = self.session.sent;
            if let Msg::Answered(e, expected, result) = &msg && *e == self.session.target().epoch
                && asked.as_ref().is_some_and(|q| asks::same(q, expected) || (result.is_err() && asks::same_content(q, expected))) {
                self.question.sending = false;
                self.question.error = result.as_ref().err().cloned();
                // (one chosen since in the question that took its place stays)
                if let Err(why) = result && !self.question.pending {
                    (self.question.refused, self.question.stale, self.question.pick) = (true, true, None);
                    self.question.held = why == asks::ANSWERED;
                }
            }
            if let Msg::Answered(e, _, result) = &msg && *e == self.session.target().epoch && std::mem::take(&mut self.question.pending) {
                self.question.stale |= result.is_err();
                // (the same question still, drawn anew: why it was refused is said above, and stays)
                if result.is_ok() { self.question.error.take_if(|e| e == ON_ITS_WAY); }
                else if self.question.error.as_ref() != result.as_ref().err() { self.question.error = Some(CHOOSE_AGAIN.into()); }
            }
            let mine = self.session.target().epoch;
            // (its key may have gone all the same: one held down is none for it as it is asked again)
            if let Msg::Answered(e, was, Err(_)) = &msg && *e == mine && asked.as_ref().is_some_and(|q| asks::same(q, was)) { self.question.up.set(None); }
            let answered = matches!(&msg, Msg::Answered(e, ..) if *e == mine).then(|| matches!(msg, Msg::Answered(_, _, Err(_))));
            let failed = matches!(&msg, Msg::SendFailed(e, _) | Msg::Answered(e, _, Err(_)) if *e == mine);
            // it arrived: a later failure is not this comment's
            if matches!(&msg, Msg::Delivered(e) | Msg::Answered(e, _, Ok(_)) if *e == mine) {
                (self.plan_sent, self.plan_words) = (None, None);
                if matches!(msg, Msg::Answered(..)) { self.question.on_plan &= self.question.sending; }
                // (the next question may be up already: that one is not answered)
                if let Msg::Answered(_, expected, _) = &msg && asked.as_ref().is_some_and(|q| asks::same(q, expected)) { self.question.sent = true; }
            }
            if failed && self.plan_line.is_none() {
                self.plan_line = self.plan_sent.take();
            }
            // (up, but not put in the old one's place: that was spoken to meanwhile)
            let began = matches!(msg, Msg::Started(Ok(_)));
            let (starts, looked, pane) = (matches!(msg, Msg::Started(_) | Msg::HandedOn(..) | Msg::Warmed(_)), matches!(msg, Msg::State(..)), self.session.pane());
            let refused = if let Msg::Unsent(_, _, mallee::session::Held::Queued(q, ..), _) = &msg { Some(q.clone()) } else { None };
            // (refused after its question had gone: there is nothing left to finish)
            let late = asked.is_none() && matches!(&msg, Msg::Answered(e, _, Err(why)) if *e == self.session.target().epoch && why == asks::ANSWERED);
            // (the list of agents comes anew while the panel is open: its choice is kept by name, not by its place)
            let picked = (self.overlay == Overlay::Ribbon && matches!(msg, Msg::Agents(_))).then(|| self.ribbon_chosen());
            // Turn zero also means empty history. Only a fresh thread can acknowledge that first echo.
            if let Msg::Unwritten(e, turns) = &msg
                && *e == mine && self.outgoing_new && self.session.live.is_empty() && self.session.sent_after == 0
                && let Some(first) = turns.first().filter(|t| t.n == 0 && t.kind == "asked")
                && self.session.pending.as_ref().is_some_and(|text| says(&first.text, text))
            {
                (self.session.pending, self.session.sent) = (None, None);
            }
            let msg = self.session.take(msg);
            if let Some(picked) = picked {
                self.read_catalog();
                self.ribbon_again(picked);
            }
            if began && self.session.starting.is_none() && self.session.pane() == pane { self.return_draft(); }
            // never opened by itself: a key on its way would answer a screen nobody has seen
            if self.session.note.ends_with(mallee::session::SHOWS_UNKNOWN) { self.offers_first_screen(); }
            if late { self.session.note = if self.sub_card.as_ref().is_some_and(|(pane, _)| pane.is_empty()) { CARD_GONE.into() } else { String::new() }; }
            // words for a thread whose agent ended, and none may be started for them
            if failed && self.session.disconnected() && let Some(c) = self.session.conv.clone() { self.offers_terminal(&c); }
            if let Some(last) = unconfirmed {
                self.session.note = format!("Delivery unconfirmed · {} ended · {}", self.session.agent, self.keys.hint("ctrl-z d", "recover private draft"));
                // what it last said is why
                if !last.is_empty() { self.session.note += &format!(" · {last}"); }
            }
            // (an answer from here, heard of, comes before the look that finds its own mark)
            if looked { self.answered_elsewhere(asked.as_ref()); }
            if let Some(q) = refused { self.back_in_queue(&q); }
            if starts && self.session.starting.is_none() && let Some(command) = self.native_command.take() && !self.session.home() {
                // (its terminal would take the keys meant for the page)
                if self.page.is_some() { self.session.note = format!("{command} was not opened: a page is in front"); } else { self.native_menu(command); }
            }
            if asked.as_ref().is_some_and(|old| self.session.state.asks.as_ref().is_none_or(|q| !asks::same(old, q))) {
                // an answer being written outlives its question
                // the card keeps the keys for the next one, till the message box takes one
                let old = std::mem::take(&mut self.question);
                self.question.given = old.given;
                if old.sent { self.question.menu = old.menu; }
                self.question.pending = old.sending || old.pending;
                // (another tab of the same questions is where you went yourself)
                self.question.stale = !old.sent && !old.sending && (old.stale || old.pick.is_some() || old.ticks.is_some() || old.words.is_some() || old.paused.is_some())
                    && self.session.state.asks.as_ref().zip(asked.as_ref()).is_some_and(|(now, was)| now.tab == was.tab);
                if self.question.stale { self.question.error = Some(CHOOSE_AGAIN.into()); }
                if self.early { self.question.error = Some(EARLY.into()); }
                if self.session.state.asks.is_none() { self.gone = Some(Instant::now()); }
                // the message box, or an answer in words, was being written; or it was answered, and nothing is left to choose
                let writing = old.sent || old.sending || old.words.is_some() || self.ahead > 0 || !old.given && !self.input.text.is_empty();
                if !old.sent && !old.sending && let Some(words) = old.words.or(old.paused) { self.keep_words(&words.text); }
                // gone, answered or by itself: an Enter meant for it (held, or a moment late) is not the draft's. As with a sub's
                // card whose question is gone, Esc, a click or a letter gives the message box the keys; to who writes, any key
                // but Enter. (vim's keys stay vim's; and with words typed since the answer, the next Enter is theirs)
                let typed_since = (old.sent || old.sending) && self.ahead > 0;
                // (what was said of its answer is over with it)
                let finished = self.session.note == asks::ANSWERED && !self.session.state.asks.as_ref().zip(asked.as_ref()).is_some_and(|(now, was)| asks::same_content(now, was));
                if finished { self.session.note.clear(); }
                if self.session.state.asks.is_none() && !self.input.text.is_empty() && !self.vim && !typed_since {
                    self.to_card("", writing.into());
                    if finished { self.session.note = CARD_GONE.into(); }
                }
            }
            if failed && let Some(words) = self.plan_words.take() && self.question.words.as_ref().is_none_or(|w| w.text != words) {
                self.keep_words(&words);
            }
            // the question may be gone, and its field with it
            // (an agent that ended meanwhile says nothing of the answer: the words are yours to send or not)
            let failed = answered.or(self.answer_words.as_ref().and_then(|(epoch, _)| (*epoch != self.session.target().epoch).then_some(true)));
            if let Some(failed) = failed && let Some((_, words)) = self.answer_words.take()
                && failed && self.question.words.as_ref().is_none_or(|w| w.text != words) {
                self.keep_words(&words);
            }
            self.went_down(sent);
            // a handoff's agent runs (its pane is the one followed now): it waves
            if starts && self.session.pane() != pane && !self.session.home() && std::mem::take(&mut self.wave_next) {
                self.wave = Some((Instant::now(), format!("{} has it", self.session.agent)));
            }
            let Some(msg) = msg else { continue };
            match msg {
                Msg::Made(to) => self.go_there(&to),
                Msg::Worktree(result) => {
                    let _ = self.refresh_projects.send(());
                    self.new_wt.busy = false;
                    match result {
                        Err(e) => self.new_wt.error = e,
                        Ok(path) => {
                            let mut w = std::mem::take(&mut self.new_wt);
                            self.overlay = Overlay::None;
                            self.session.note.clear();
                            // kept as that thread's draft, which it opens with
                            if w.on_i == 0 && w.with_i == 0 && !w.first.text.trim_start().starts_with('/') {
                                let root = std::fs::canonicalize(&path).unwrap_or_else(|_| PathBuf::from(&path));
                                match drafts::checkpoint(&mut None, &Self::path_of(&root, "terminal-drafts", ""), &w.first) {
                                    Ok(()) => w.first.clear(),
                                    Err(e) => log(format!("keep the first words of {path}: {e}")),
                                }
                            }
                            if w.on_i > 0 {
                                let name = path.rsplit_once('.').map(|(_, name)| name.to_string()).unwrap_or_else(|| alone::worktree_name(&w.branch.text));
                                self.open_remote(&format!("{name}@{}", w.on[w.on_i]), &w.checkout);
                            } else if w.with_i == 0 {
                                self.switch_checkout(path.into());
                            } else {
                                self.go_made(&path);
                            }
                            self.keep_words(&w.first.text);
                        }
                    }
                }
                Msg::LiveJobs(jobs) => self.tabs.update_jobs(jobs),
                Msg::Sought(e, q, found) if e == self.session.target().epoch => {
                    if !found {
                        self.session.note = format!("{q} is not in the thread");
                    } else if self.nav.is_some() {
                        // what was read from where they are laid out (it came since the last, so laid out as it is
                        // first, to say there is more), and looked for again from here
                        self.layout_thread();
                        let gained = self.laid_deeper(true);
                        let lines = view::plain(&self.shown);
                        let page = self.body_rows.max(4) as usize;
                        if let Some(mut n) = self.nav.take() {
                            n.at = (n.at + gained).min(lines.len().saturating_sub(1));
                            let next = KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE);
                            // found only where nothing is shown of it (a tool's output): looked for further back
                            self.session.note = match n.key(next, &lines, page) {
                                nav::Did::NotFound(q) if self.session.search_earlier(&q) => format!("looking for {q} earlier in the thread…"),
                                nav::Did::NotFound(q) => format!("{q} is not in the thread"),
                                _ => String::new(),
                            };
                            self.nav = Some(n);
                            self.follow_nav();
                        }
                    }
                }
                Msg::Sought(..) => {}
                Msg::Heads(heads) => {
                    let held = (self.overlay == Overlay::Timeline).then(|| self.timeline().get(self.pick).map(|h| h.id.clone())).flatten();
                    self.session.heads = heads;
                    if let Some(id) = held { self.pick = self.timeline().iter().position(|h| h.id == id).unwrap_or(0); }
                    self.heads_read = true;
                }
                // kept only while it is still what is typed
                Msg::Said(q, found) if q == self.input.text.trim().to_lowercase() => self.session.said_in = found,
                Msg::Said(..) => {}
                Msg::Everywhere(q, found) if q == self.input.text.trim().to_lowercase() => self.found = found,
                Msg::Everywhere(..) => {}
                Msg::AtLimit(all) => (self.at_limit, self.session.dirty) = (all, true),
                Msg::Left(all) => (self.plan_left, self.session.dirty) = (all, true),
                Msg::ModelsChanged(said) => self.session.note = said,
                Msg::NotesNew(new) => self.notes_new = new,
                Msg::Browser(said, address) => self.browser_said(said, address),
                Msg::Recap(kind, text) => self.recap_open = text.is_some() && kind == recap::Kind::Whole,
                Msg::Freed(path, thread, said) => self.freed(path, thread, said),
                Msg::Place(q, v) => {
                    let m = self.world.get_or_insert_with(Default::default);
                    if q == "checking" {
                        self.checking_machines = true;
                    } else if q.starts_with("worktrees") {
                        m.worktrees = serde_json::from_value(v).unwrap_or_default();
                        self.places_read();
                        if !self.next_read { self.next_back(); }
                        if let Some(here) = self.world.as_ref().and_then(|m| m.here(&self.checkout().to_string_lossy())) {
                            if self.opened_in.is_none() { self.session.branch.clone_from(&here.branch); }
                            if self.overlay == Overlay::Stack && !self.stack.iter().any(|l| l.current && l.branch == here.branch) {
                                self.open_stack();
                            }
                        }
                    } else if q.starts_with("machines") {
                        self.checking_machines = false;
                        m.standing.machines = serde_json::from_value(v).unwrap_or_default();
                        if q == "machines-inbox" {
                            let mut fresh = HashMap::new();
                            for machine in m.standing.machines.iter_mut().filter(|m| m.answers == Some(true) && m.name != "local") {
                                for wt in &mut machine.worktrees {
                                    for win in &mut wt.windows {
                                        if let Some(preview) = win.inbox.take() && !win.pane.is_empty() {
                                            let key = inbox_key(&machine.name, &wt.path, &win.pane);
                                            fresh.insert(key, preview.terminal_detail(&win.pane, win.working));
                                        }
                                    }
                                }
                            }
                            // the sidebar shows them too: kept current whatever shows
                            self.update_details(fresh, true);
                        }
                    } else if q.starts_with("projects") {
                        m.projects = serde_json::from_value(v).unwrap_or_default();
                    } else if q == "inbox" {
                        m.inbox = serde_json::from_value(v).unwrap_or_default();
                        self.inbox_checking = false;
                    }
                    if q.starts_with("machines") { self.places_read(); }
                    self.session.dirty = true;
                    self.sync_watch();
                    if q != "machines-inbox" {
                        self.settle();
                        self.run_queue();
                    }
                }
                Msg::Written(n, seen) => if let Some(d) = self.deleting.as_mut().filter(|d| d.n == n) {
                    d.seen = Some(seen);
                    self.session.dirty = true;
                    self.looked();
                }
                Msg::Deleted(done) => self.deleted(done),
                Msg::Moved(from, name, done) => {
                    self.moving = false;
                    let on = self.session.pane();
                    match done {
                        // gone to another thread meanwhile: it stays in front, and a line says where the moved one is
                        Ok(to) if !still_on(&on, &from, to.as_deref()) => self.session.note = format!("{name} {}", if to.is_some() { "is in its own terminal now" } else { "is back from its terminal" }),
                        Ok(Some(pane)) => self.screen_of(&pane),
                        Ok(None) => self.session.note.clear(),
                        Err(e) => self.session.note = e,
                    }
                    self.session.dirty = true;
                }
                Msg::InboxAnswered(key, result) => {
                    self.sending_choice.remove(&key);
                    // the choice went: the next question has none yet, and is no changed one (one chosen in it meanwhile stays)
                    // (or it came back: its key may have gone all the same, and an Enter still held would send a second. Where the
                    // question changed the choice stays, for the card to say so: its key fits no other)
                    if !result.as_ref().is_err_and(|e| e.contains("question changed")) && let Some(asked) = self.sub_changed.get(&key) && self.sub_answer.get(&key).is_some_and(|(chosen, _)| chosen == asked) {
                        self.sub_answer.remove(&key);
                    }
                    if !result.as_ref().is_err_and(|e| e.contains("question changed")) { self.sub_changed.remove(&key); }
                    self.settle();
                    self.dash_shown.replace(None);
                    let yours = self.inbox_answered.take_if(|k| *k == key).is_some();
                    if result.is_ok() {
                        if let Some(d) = self.details.get_mut(&key).filter(|d| !d.pane.is_empty()) { d.asks = None; }
                        // on to the next one, unless you have moved on yourself meanwhile
                        if yours && self.dash_held.as_ref().is_some_and(|r| r.key == key) {
                            let rows = self.dash_rows();
                            self.hold(rows.iter().find(|r| r.state == "asks" && r.key != key).or(rows.first()));
                        }
                    }
                    self.session.note = match result {
                        Ok(s) => s.trim().into(),
                        // (these are sure)
                        Err(e) if e == sub::CHANGED || e.starts_with(sub::ANSWER_WENT) => e,
                        Err(e) => format!("Answer unconfirmed · {e}"),
                    };
                    if self.dash { self.refresh_inbox(); }
                    self.session.dirty = true;
                }
                Msg::Told(id, target, said) => self.told(id, target, said),
                Msg::Details(d) if self.reads_agents() => self.update_details(d, false),
                _ => {}
            }
        }
    }

    fn recap_thread(&mut self) {
        if self.session.live.is_empty() {
            return self.session.note = "nothing to recap yet".into();
        }
        self.session.thaw();
        let all: Vec<Turn> = self.session.live.values().map(|t| &**t).cloned().collect();
        self.session.ask_recap(recap::Kind::Whole, all);
    }

    fn submit(&mut self) {
        if self.uses_frame() && mallee::api::panes::missing_checkout(self.checkout()) {
            self.pending_projects = Some(projects::Start::Folder);
            return;
        }
        // words taken back are kept by no other command
        let first = self.input.text.split_whitespace().next().unwrap_or_default();
        if self.next_taken.is_some() && first.starts_with('/') && !matches!(first, "/next" | "/all") {
            return self.session.note = "What you took back is still here: send it with /next or /all, or clear it first".into();
        }
        if self.queue_waits_for_you() {
            let other = self.session.queue.first().filter(|q| self.to_be_read_first(q)).map(|q| q.to.clone());
            if !self.unqueue(0) { return; }
            // (in the box again, to be read before it goes)
            if let Some(to) = other {
                let words = self.input.text.clone();
                if self.not_started_yet(&words) { return; }
                return self.session.note = format!("Written for {to} · {}", self.keys.hint("enter", &format!("sends it to {} all the same", self.session.agent)));
            }
        }
        // a command is what was typed starting with /, not a message an image's path begins once sent
        let command = self.input.text.trim_start().starts_with('/');
        if !command && self.session.state.asks.is_some() && !self.session.leaves_limit() {
            // said where the note's place is the question's keys
            return self.question.error = Some("Answer the question before sending another message".into());
        }
        if !command && self.session.unseen_screen() { return self.offers_first_screen(); }
        if command && self.preview_run() { return; }
        if !command && self.send_comments() { return; }
        let mut left = false;
        if !command && !self.input.text.trim().is_empty() {
            let in_vain = self.session.waits_in_vain();
            if self.outgoing.is_some() && self.session.pending.is_some() && !in_vain {
                return self.session.note = "Waiting for delivery · Alt+Enter queues your follow-up".into();
            }
            let scope = self.draft_path();
            if let Err(e) = drafts::checkpoint(&mut self.draft, &scope, &self.input) {
                return self.session.note = format!("Cannot send · draft not saved: {e}");
            }
            // That one is never sent again by itself: it stays on the disk as sent, to recover, until its turn is seen.
            if in_vain && self.outgoing.take().is_some() {
                self.session.pending = None;
                left = true;
            }
            self.outgoing_new = self.session.target().conversation.is_empty();
            self.outgoing = self.draft.take().map(|mut d| {
                if let Err(e) = d.mark(drafts::Kept::Sent) { log(format!("mark a sent draft: {e}")); }
                (d, self.input.clone())
            });
        }
        // one taken from the queue is off it before it goes
        self.keep_queue();
        let typed = std::mem::take(&mut self.input).sent();
        let text = typed.trim();
        self.menu_shut = false;
        self.pick = 0;
        if text.is_empty() {
            return;
        }
        // on the dashboard: words go to the main agent, and its conversation shows; a command stays
        if self.dash {
            self.dash_card = false;
            if !command {
                self.dash = false;
                self.sync_watch();
            }
        }
        if let Some(cmd) = text.strip_prefix('/').filter(|_| command) {
            let words: Vec<&str> = cmd.split_whitespace().collect();
            if words.first() == Some(&"native") && !slash::native(&self.session.agent).is_empty() {
                return self.native_menu(format!("/{}", cmd["native".len()..].trim_start().trim_start_matches('/')));
            }
            // /agent or /model alone: the ribbon, here or on the home
            if matches!(words.as_slice(), ["agent" | "harness" | "switch" | "model"]) {
                return self.open_ribbon();
            }
            // the places, and doing things there
            if let Some(done) = self.place_command(cmd, &words) {
                return done;
            }
            // /recap: the whole conversation so far, said by the mallee, opened under its line
            if matches!(words.as_slice(), ["recap"]) {
                return self.recap_thread();
            }
            // /open <folder>: a project, mallee opened there (it keeps it in the list); /terminal: a shell here
            match words.as_slice() {
                ["inbox"] => { if !self.dash { self.toggle_dash(); } return; }
                ["mallee-hooks"] => return self.help = Some(Help::hooks()),
                ["layout"] => { self.open_layout(); return; }
                ["layout", "undo"] => {
                    match tui::source().and_then(|text| tui::undo(&text)) {
                        Ok(layout) => { self.apply_layout(layout); self.session.note = "Previous layout restored".into(); }
                        Err(e) => self.session.note = e,
                    }
                    return;
                }
                ["links"] => return self.thread_links(),
                ["web"] => return self.open_in_browser(),
                ["web", "stop"] => return self.stop_browser(),
                ["web", "address"] => return self.open_browser(true),
                ["web", ..] => return self.session.note = "/web opens this thread in the browser, /web address shows its address, /web stop closes mallee there".into(),
                ["projects" | "open"] => return self.pending_projects = Some(projects::Start::Projects),
                ["koala"] => return self.koala_agent(),
                ["worktrees"] => return self.pending_projects = Some(projects::Start::Trees(None)),
                _ => {}
            }
            if let ["open", rest @ ..] = words.as_slice() {
                let typed = rest.join(" ");
                let dir = match typed.strip_prefix("~") {
                    Some(r) => format!("{}{r}", std::env::var("HOME").unwrap_or_default()),
                    None if typed.starts_with('/') => typed.clone(),
                    None => self.session.root.join(&typed).to_string_lossy().into_owned(),
                };
                return match std::fs::canonicalize(&dir).ok().filter(|d| d.is_dir()) {
                    Some(d) if !typed.is_empty() => self.go_there(&format!("project:{}", d.to_string_lossy())),
                    _ => self.session.note = if typed.is_empty() { "/open <folder>: mallee opened there".into() } else { format!("no folder {dir}") },
                };
            }
            if let ["terminal"] = words.as_slice() {
                return self.terminal(None);
            }
            // /split, /split down: a pane of tmux's or Herdr's beside mallee, asking what it holds
            if let ["split", rest @ ..] = words.as_slice() {
                self.pick = 0;
                self.overlay = Overlay::Split(rest.first() != Some(&"down"));
                return;
            }
            // /left, /right: a sidebar opened or closed
            if let ["left"] = words.as_slice() {
                return self.toggle_left();
            }
            if let ["right"] = words.as_slice() {
                return self.toggle_right();
            }
            // /worktree: the new-worktree card; /worktree <branch> with the branch written in it
            if let ["worktree", rest @ ..] = words.as_slice() {
                self.open_new_wt();
                self.new_wt.branch.set(rest.join("-"));
                return;
            }
            // /stack: the branch's stack; /stack new <name>, go <branch>, restack as mallee stack does
            if let ["stack", rest @ ..] = words.as_slice() {
                if rest.is_empty() {
                    return self.open_stack();
                }
                let args: Vec<String> = rest.iter().map(|w| w.to_string()).collect();
                return self.stack_do(&args);
            }
            // /memory: what every agent here starts with; /memory <fact> keeps one at once
            if let ["memory", rest @ ..] = words.as_slice() {
                if rest.is_empty() {
                    self.input.clear();
                    self.pick = 0;
                    self.overlay = Overlay::Memory;
                    self.session.suggest_facts();
                } else {
                    let dir = self.checkout().to_path_buf();
                    self.session.keep_fact_in(&dir, &rest.join(" "), "");
                }
                return;
            }
            // /resume, here or on the home: the repository's conversations, narrowed by what follows it
            if let ["resume" | "continue", rest @ ..] = words.as_slice() {
                self.input.set(rest.join(" "));
                self.pick = 0;
                self.overlay = Overlay::Timeline;
                return;
            }
            // /review: on this screen (its reviews and pull requests); /fix: what it found, to the agent
            if let ["review"] = words.as_slice() {
                let r = self.unpark(false);
                return self.show_review(r, true);
            }
            // /review 123 (or #123): that pull request, opened beside the repository if it has not been
            if let ["review", n] = words.as_slice() && let Ok(n) = n.trim_start_matches('#').parse::<u64>() {
                let r = review::Review::opening(self.checkout().to_path_buf(), mallee_review::Open::Pr(n));
                return self.show_review(r, true);
            }
            if let ["popup", ..] = words.as_slice() {
                return self.popup(cmd["popup".len()..].trim());
            }
            if let ["files"] = words.as_slice() {
                let r = self.unpark(true);
                return self.show_review(r, true);
            }
            if let ["canvas-mode"] = words.as_slice() {
                return self.toggle_canvas();
            }
            if let ["fix"] = words.as_slice() {
                self.fix_findings(&[]);
                return;
            }
            if let ["width", rest @ ..] = words.as_slice() {
                let w = match rest {
                    ["full"] => Some(0),
                    [n] => n.parse::<u16>().ok().filter(|n| *n >= 40),
                    _ => None,
                };
                self.session.note = match w {
                    Some(w) => {
                        if let Err(e) = self.change_layout(|l| l.width = w) { return self.session.note = e; }
                        if w == 0 { "the thread takes the whole width".into() } else { format!("the thread reads {w} columns wide") }
                    }
                    None => format!("/width 100, or /width full · now {}", if self.layout.width == 0 { "full".into() } else { self.layout.width.to_string() }),
                };
                return;
            }
            if self.session.home() {
                // nothing runs yet: only mallee's own commands mean anything
                match words.as_slice() {
                    ["quit" | "q" | "exit"] => return self.quit = true,
                    ["help" | "h"] => return self.help = Some(Help::default()),
                    // (what is being taken up would overwrite it, as in the ribbon)
                    ["agent" | "harness" | "switch" | "model" | "effort", ..] if self.session.starting.as_ref().is_some_and(|s| s.conv.is_some()) => {
                        return self.session.refuse("Its agent is starting: pick once it is up.".into());
                    }
                    // it ended here: its conversation goes to that one
                    ["agent" | "harness" | "switch", agent, rest @ ..] if self.session.disconnected() => {
                        return self.hand(agent, rest.first().copied(), rest.get(1).copied());
                    }
                    ["agent" | "harness" | "switch", agent, rest @ ..] => {
                        self.session.agent = agent.to_string();
                        self.session.model = rest.first().map(|m| m.to_string()).unwrap_or_default();
                        self.session.effort = rest.get(1).map(|e| e.to_string()).unwrap_or_default();
                        self.session.skills = slash::skills(agent, &self.session.root);
                        return remember(&self.session.agent, &self.session.model);
                    }
                    ["model", model, rest @ ..] => {
                        self.session.model = model.to_string();
                        remember(&self.session.agent, &self.session.model);
                        return self.session.effort = rest.first().map(|e| e.to_string()).unwrap_or_default();
                    }
                    ["effort", effort] => return self.session.effort = effort.to_string(),
                    _ => return self.session.note = format!("say something first: {} starts with it", self.session.agent),
                }
            }
            match words.as_slice() {
                ["quit" | "q" | "exit"] => return self.quit = true,
                ["stop"] => return self.stop_all(),
                ["clear" | "new"] => {
                    if self.not_started_yet(text) { return; }
                    // a new conversation: the screen is cleared at once, and the
                    // one left is not shown again while the agent still has it
                    let t = self.session.target();
                    self.session.cleared_from = Some(t.conversation.clone());
                    self.session.unfollow();
                    self.session.before.clear();
                    self.session.clear_turns();
                    self.session.live_from = None;
                    self.session.dirty = true;
                    {
                        let mut t = self.session.target.lock().unwrap();
                        t.conversation.clear();
                        t.since = now();
                    }
                    // the agent's own word for it, whichever was typed
                    return self.send(slash::clear_word(&self.session.agent));
                }
                ["own"] => return self.own_screen(),
                ["help" | "h"] => return self.help = Some(Help::default()),
                ["agent" | "harness" | "switch", agent, rest @ ..] => {
                    return self.hand(agent, rest.first().copied(), rest.get(1).copied());
                }
                ["fork", rest @ ..] => return self.session.fork(rest.first().copied(), rest.get(1).copied(), rest.get(2).copied(), None),
                ["model", model, rest @ ..] => return self.session.switch_model(model, rest.first().copied()),
                ["effort", effort] => {
                    let model = if self.session.model_to_be().is_empty() {
                        self.session.agents.iter().find(|a| a.name == self.session.agent).map(|a| a.model.clone()).unwrap_or_default()
                    } else {
                        self.session.model_to_be().to_string()
                    };
                    if model.is_empty() {
                        return self.session.note = "say a model first: /model <model> <effort>".into();
                    }
                    return self.session.switch_effort(&model, effort);
                }
                [name, rest @ ..] if !slash::builtins(&self.session.agent).iter().any(|(b, _)| b == name)
                    && self.session.skills.iter().any(|s| s.name == *name) => {
                        if self.not_started_yet(text) { return; }
                        let line = slash::call_skill(&self.session.agent, name, &rest.join(" "));
                        return self.send(&line);
                    }
                _ => {}
            }
            // (not a command of mallee's: where the agent has its own, that one goes to it)
            if cmd.trim() == "plan" && self.session.plan_command() == slash::Plan::Mode { return self.session.take_mode("plan"); }
            // Anything else is the agent's own command.
        }
        let commented = if command { None } else { self.plan_commented(text) };
        let planned = if command || commented.is_some() { text.to_string() } else { self.session.planned(text.to_string()) };
        let planned = if !command && commented.is_none() && let Some(place) = self.focus_about().or_else(||self.document_about()) {
            match mallee::api::composer::pack(planned, Some(place), vec![]) {
                Ok(message) => message,
                Err(error) => {
                    if self.outgoing.is_some() { self.return_draft(); } else { self.input.set(text.to_string()); }
                    self.session.note = error;
                    return;
                }
            }
        } else { planned };
        let text = planned.as_str();
        // a handoff's agent waves once it runs
        self.wave_next |= self.session.hand_next.is_some();
        let asked = self.session.state.asks.is_some();
        match commented {
            Some(reply) => {
                self.plan_words = None;
                if let Err(why) = self.session.reply_plan(reply) {
                    if self.outgoing.is_some() { self.return_draft(); } else { self.input.set(text.to_string()); }
                    self.plan_line = self.plan_sent.take();
                    self.session.note = why;
                }
            }
            None => {
                (self.plan_sent, self.plan_words) = (None, None);
                if self.session.agent == "opencode" { self.session.retry_opencode(); }
                self.session.say(text)
            }
        }
        // (said now: what is sent clears the line)
        if left && self.session.note.is_empty() {
            self.session.note = format!("Delivery unconfirmed · {}", self.keys.hint("ctrl-z d", "recover private draft"));
        }
        if asked && self.session.state.asks.is_none() {
            self.question = Question::default();
        }
        if self.session.sent.is_some_and(|t| t.elapsed() < Duration::from_millis(50)) {
            self.recap_open = false;
            self.scroll = 0;
        }
    }

    fn current_sub(&self) -> Option<&sub::Tab> {
        let tabs = self.session.tabs.get(1..)?;
        let pane = self.session.pane();
        tabs.iter().find(|t| t.pane == pane)
    }

    fn active_title(&self) -> Option<String> {
        self.current_sub().map(|s| s.name.clone()).or_else(|| view::conversation_title(self))
    }

    fn agent_name(&self) -> &str {
        if let Some(t) = self.current_sub() { &t.name }
        else if self.is_koala() { "koala" }
        else { &self.session.agent }
    }

    /// Who works or asks in this thread now, by name (`Session::runs`).
    fn running_name(&self) -> &str { if self.current_sub().is_none() && !self.is_koala() { self.session.runs() } else { self.agent_name() } }

    /// Goes to a tab: the main agent, or a sub of it; its conversation shown, what you say said to it.
    pub(crate) fn to_tab(&mut self, i: usize) {
        let Some(t) = self.session.tabs.get(i).cloned() else { return };
        self.to_thread_of(&t.pane, &t.agent, &t.name, &t.task, i == 0);
    }

    fn to_thread_of(&mut self, pane: &str, agent: &str, name: &str, task: &str, first: bool) {
        if !self.leave_page() { return; }
        if pane == self.session.pane() {
            return;
        }
        // another mallee may have it in hand: said before anything here changes
        let had = mux::tagged(pane, "follower") == std::process::id().to_string();
        match if pane.is_empty() { Ok(true) } else { mux::claim(pane, None) } {
            Ok(true) => {}
            Ok(false) => return self.session.note = format!("{} is open in another Mallee", name),
            Err(why) => return self.session.note = why,
        }
        if !self.leave_thread() {
            if !had { mux::release(pane); }
            return;
        }
        self.session.before.clear();
        self.session.clear_turns();
        self.session.live_from = None;
        self.session.hand_next = None;
        self.session.agent = agent.to_string();
        self.session.model.clear();
        self.session.skills = slash::skills(&self.session.agent, &self.session.root);
        let conv = mux::last_conv(pane, agent);
        self.session.retarget(pane.to_string());
        // its conversation as tagged on its pane; else looked for from when it began
        let root = self.session.root.to_string_lossy().to_string();
        match readers::list(agent, &[root]).into_iter().find(|c| !conv.is_empty() && c.id == conv) {
            Some(c) => self.session.found(head(c, &[])),
            None => self.session.target.lock().unwrap().since = mux::tagged(pane, "since").parse().unwrap_or_else(|_| now() - 86400),
        }
        self.session.note = if first { format!("back with {}", name) } else { format!("{} · {} · {}", name, agent, task) };
    }

    /// The subs: their sidebar opened or closed where there is room for it, else their
    /// panel, the main agent and its subs, the one shown in hand.
    fn open_subs(&mut self) {
        self.close_right();
        let has_subagents = self.session.before.iter().chain(self.session.live.values().map(|t| &**t)).any(|t| t.kind == "sub");
        // where there is room: the right sidebar opened or closed, subs or none
        if view::side_fits(self, self.cols) {
            self.agents_open = Some(!view::side_open(self, self.cols));
            self.session.dirty = true;
            return;
        }
        if self.session.tabs.is_empty() && has_subagents {
            self.sub_pick = 0;
            self.overlay = Overlay::Subs;
            return;
        }
        if self.session.tabs.is_empty() {
            return self.session.note = format!("{} has no subs: it starts them with mallee sub start <agent> <task> (mallee sub --help)", self.session.agent);
        }
        self.sub_pick = self.session.tabs.iter().position(|t| t.pane == self.session.pane()).unwrap_or(0);
        self.overlay = Overlay::Subs;
    }

    /// A question temporarily takes over the editor with its own answer card.
    pub fn canvas_on(&self) -> bool {
        let question = self.session.state.asks.as_ref().is_some_and(|a| !a.options.is_empty());
        self.layout.mode == tui::Mode::Canvas && !question
    }

    fn apply_layout(&mut self, layout: tui::Layout) {
        if self.layout.questions != layout.questions { self.inbox_pick = None; }
        if self.layout.mode != layout.mode || self.layout.thread() != layout.thread() {
            view::clear_lines();
        }
        if self.layout.mode != layout.mode || !self.layout.thread().same_tools(layout.thread()) {
            self.unfold_tools = false;
        }
        if self.layout.mode != layout.mode || self.layout.thread().thoughts != layout.thread().thoughts {
            self.unfold_thought = false;
        }
        if self.layout.sidebar_open != layout.sidebar_open {
            self.left = layout.sidebar_open;
        }
        if self.layout.sidebar != layout.sidebar || self.layout.projects != layout.projects || !self.left {
            self.left_at = None;
        }
        self.layout = layout;
        view::use_accent(&self.layout.accent);
        view::use_theme(self.layout.theme);
        self.selection = None;
        self.session.dirty = true;
    }

    fn change_layout(&mut self, change: impl FnOnce(&mut tui::Layout)) -> Result<(), String> {
        let text = tui::source()?;
        let saved = tui::parse(&text)?;
        let mut next = saved.clone();
        change(&mut next);
        tui::save(&text, &saved, &next)?;
        self.apply_layout(next);
        Ok(())
    }

    fn open_layout(&mut self) {
        self.session.thaw();
        let mut agent = self.session.before.iter().find(|t| t.kind == "switch").map_or(self.session.agent.as_str(), |t| &t.from);
        let mut tools = std::collections::BTreeSet::new();
        let mut events = std::collections::BTreeSet::new();
        for turn in self.session.before.iter().chain(self.session.live.values().map(|t| &**t)) {
            if turn.kind == "switch" { agent = &turn.to; }
            if matches!(turn.kind.as_str(), "tool" | "did") && !turn.name.is_empty() && !turn.name.contains(char::is_control) {
                tools.insert(format!("{agent}:{}", turn.name));
            } else if tui::extra_event(&turn.kind) {
                events.insert(format!("{agent}:{}", turn.kind));
            }
        }
        match tui::Editor::open(self.left, tools, events) {
            Ok(editor) => {
                self.left_at = None;
                self.selection = None;
                if editor.saved != self.layout { self.apply_layout(editor.saved.clone()); }
                self.layout_edit = Some(editor);
            }
            Err(e) => self.session.note = e,
        }
    }

    fn layout_input(&mut self, hit: Hit) {
        let Some(mut edit) = self.layout_edit.take() else { return };
        let n = edit.rows.len().saturating_sub(1);
        let key = match hit {
            Hit::LayoutRow(i, key) => { edit.selected = i.min(n); key }
            Hit::LayoutKey(key) => key,
            Hit::LayoutExample(i) => { edit.example = i; KeyCode::Null }
            _ => KeyCode::Null,
        };
        let tab = match hit {
            Hit::LayoutPage(page) => Some(page),
            _ if matches!(key, KeyCode::Tab | KeyCode::BackTab) => {
                let pages = tui::PAGES;
                let i = pages.iter().position(|(p, _)| *p == edit.page).unwrap_or(0);
                Some(pages[(i + if key == KeyCode::Tab { 1 } else { pages.len() - 1 }) % pages.len()].0)
            }
            _ => None,
        };
        if key == KeyCode::Char('/') {
            if let Err(e) = edit.find(&self.layout) { edit.error = Some(e); }
            self.layout_edit = Some(edit);
            return;
        }
        if edit.search.is_some() && matches!(key, KeyCode::Esc | KeyCode::Enter) {
            if key == KeyCode::Enter {
                let Some(&(page, i)) = edit.results.get(edit.selected) else {
                    self.layout_edit = Some(edit);
                    return;
                };
                edit.page = page;
                edit.selected = i;
            } else { edit.selected = 0; }
            edit.search = None;
            if let Err(e) = edit.refresh(&self.layout) { edit.error = Some(e); }
            self.layout_edit = Some(edit);
            return;
        }
        if let Some(page) = tab {
            edit.search = None;
            edit.page = page;
            edit.selected = 0;
            if let Err(e) = edit.refresh(&self.layout) { edit.error = Some(e); }
        }
        match key {
            KeyCode::Esc => {
                self.apply_layout(edit.saved);
                self.left = edit.was_left;
                return;
            }
            KeyCode::Enter => match edit.save(&self.layout) {
                Ok(()) => { self.session.note = "Layout saved".into(); return; }
                Err(e) => edit.error = Some(e),
            },
            KeyCode::Char('u') if self.layout != edit.saved => edit.error = Some("Save or cancel your preview before undoing".into()),
            KeyCode::Char('u') => match edit.undo() {
                Ok(layout) => {
                    self.apply_layout(layout);
                    self.session.note = "Previous layout restored".into();
                    return;
                }
                Err(e) => edit.error = Some(e),
            },
            KeyCode::Up => edit.selected = edit.selected.saturating_sub(1),
            KeyCode::Down => edit.selected = (edit.selected + 1).min(n),
            KeyCode::PageUp => edit.selected = edit.selected.saturating_sub(6),
            KeyCode::PageDown => edit.selected = (edit.selected + 6).min(n),
            KeyCode::Home => edit.selected = 0,
            KeyCode::End => edit.selected = n,
            KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') if edit.search.is_none() => {
                let by = match key { KeyCode::Left => -1, KeyCode::Char(' ') => 0, _ => 1 };
                match edit.adjust(&self.layout, by) {
                    Ok(next) if next != self.layout => self.apply_layout(next),
                    Err(e) => edit.error = Some(e),
                    _ => {}
                }
            }
            _ => {}
        }
        self.layout_edit = Some(edit);
    }

    fn toggle_canvas(&mut self) {
        if self.uses_frame() { return self.frame_mode(); }
        if let Err(e) = self.change_layout(tui::Layout::switch) { return self.session.note = e; }
        let mode = if self.layout.mode == tui::Mode::Canvas { "Canvas" } else { "Chat" };
        self.session.note = format!("{mode} · {} · {}", self.keys.hint("enter", "send"), self.keys.hint("shift-enter", "new line"));
        self.session.dirty = true;
    }

    pub(crate) fn step_tab(&mut self, by: isize) {
        let n = self.session.tabs.len() as isize;
        if n < 2 { return; }
        // (from a sub that ended, heard of or not yet, it goes back to the main agent, never to another sub)
        let front = self.session.in_hand();
        match self.session.tabs.iter().position(|t| t.pane == front) {
            Some(at) if at == 0 || !self.session.disconnected() && mux::alive(&front) => self.to_tab((at as isize + by).rem_euclid(n) as usize),
            _ => self.to_tab(0),
        }
    }

    /// Whether the question in hand takes no yes from here, and then the choice that is its no, where one can be sent. Its
    /// card has two rows then: its own terminal (`pick` 0, the one in hand), and that no.
    pub(crate) fn there(&self) -> Option<Option<u64>> {
        let a = self.session.state.asks.as_ref()?;
        // (with no screen there is nothing a screen's rules can find cut off: its request says whether all of it is there)
        (self.session.plan_question() == Some(None) || !mallee::wired::is(&self.session.pane()) && asks::unread(self.session.runs(), a)).then(|| asks::no(self.session.runs(), a).filter(|_| a.prompt.is_some()))
    }

    /// At each step of the loop, and before each key. A choice made before it stood still is made anew; words of yours stay.
    fn goes_on(&mut self) {
        // claude's plan came: what is pressed now can be meant for the row that led to its terminal
        let blind = self.session.plan_question() == Some(None);
        if std::mem::replace(&mut self.question.blind, blind) && !blind && self.session.state.asks.is_some() {
            (self.question.pick, self.question.ticks, self.question.stale) = (None, None, true);
            self.question.error = Some(CHOOSE_AGAIN.into());
        }
        let (at, clock) = std::mem::replace(&mut self.step, clocks());
        // (a clock set back says nothing)
        let still = at.elapsed().max(clock.elapsed().unwrap_or_default());
        if still < PAUSE || still < HUNG && self.stood.is_some_and(|t| t.elapsed() < AGAIN) { return; }
        self.stood = Some(Instant::now());
        self.inbox_pick = None;
        if self.question.pick.is_some() || self.question.ticks.is_some() { self.choose_anew(); }
    }

    fn choose_anew(&mut self) {
        (self.question.pick, self.question.ticks, self.question.stale, self.question.stood) = (None, None, true, true);
        self.question.error = Some(STOOD.into());
    }

    /// Whether it stood still till just now: then no answer goes.
    pub(crate) fn stood_still(&self) -> bool { self.stood.is_some_and(|t| t.elapsed() < AWAKE) }

    fn reply(&mut self, answer: asks::Reply) {
        if self.question.sending { return; }
        if self.stood_still() {
            self.answer_words = None;
            return self.choose_anew();
        }
        if self.there().is_some_and(|no| no.is_none_or(|n| answer != asks::Reply::Choices(vec![n]))) {
            return self.question.error = Some(self.keys.hint("ctrl-\\", "opens its own terminal, where this one is answered"));
        }
        if self.question.too_soon() { return self.answer_words = None; }
        if let asks::Reply::Choices(ns) = &answer {
            // claude's plan as it was drawn last, no other and none that came since
            if self.question.plan.borrow().as_deref() != self.session.plan_question().flatten() {
                (self.question.pick, self.question.ticks, self.question.stale) = (None, None, true);
                return self.question.error = Some(CHOOSE_AGAIN.into());
            }
            // (told so of this very question, the next key is for it)
            if ns.iter().any(|&n| self.unread(n)) { return self.closed = None; }
            // meant for the one answered elsewhere a moment ago. An Enter held longer sends nothing either: it has to be chosen anew
            if self.closed.is_some_and(|t| t.elapsed() < CLOSED) {
                (self.question.pick, self.question.ticks, self.question.stale) = (None, None, true);
                return self.question.error = Some(CHOOSE_AGAIN.into());
            }
        }
        self.question.menu = None;
        if let asks::Reply::Choices(ns) = &answer && let [n] = ns.as_slice()
            && let Some(a) = &self.session.state.asks && !a.numbered && !a.across && a.keys.is_empty()
            && a.ticked.is_empty() && a.tabs.is_empty() && a.selected != *n && !mallee_driver::asks::approval(self.session.runs(), a) {
            self.question.menu = Some((a.clone(), *n, Instant::now(), self.session.target().epoch));
        }
        self.question.sending = true;
        // (from here on what is typed ahead is typed after the answer)
        self.ahead = 0;
        self.early = false;
        self.question.error = None;
        self.session.note.clear();
        self.session.answer(answer, self.question.ticks.clone());
    }

    /// `was` stood in front till now. Gone by another's key, one pressed here just now can be meant for it: that key's mark came
    /// since the question was shown here, or is for its very words, answered before that by an agent slow to take it away.
    fn answered_elsewhere(&mut self, was: Option<&types::Asks>) {
        let (now, mark) = (self.session.state.asks.as_ref(), &self.session.state.moved_on);
        // the same one, drawn anew under another id: it is not gone. (An agy's id is its call's: another is another question,
        // and there the hold on the pane lets a second answer go)
        let anew = was.zip(now).is_some_and(|(was, now)| asks::same_content(was, now) && (self.session.runs() != "agy" || was.prompt == now.prompt));
        if anew { return; }
        if let Some(was) = was && asks::by_another(mark) && *mark != self.marks.1 && (*mark != self.marks.0 || asks::marks(mark, was)) {
            self.closed = Some(Instant::now());
            // each holds one question. (one gone from the screen for a moment is not over, nor one in front that has its answer already)
            if now.is_some_and(|now| !asks::marks(mark, now)) { self.marks.1 = mark.clone(); }
        }
        if now.is_some() { self.marks.0 = mark.clone(); }
    }

    /// Whether `n` is a yes to more than was shown of the question; its card says so then, and shows where it left off.
    fn unread(&mut self, n: u64) -> bool {
        let q = &mut self.question;
        if q.whole.get() || !self.session.state.asks.as_ref().is_some_and(|a| sub::grants(a, n)) { return false; }
        q.follow.set(false);
        q.offset.set(q.offset.get().min(q.read.get().1));
        q.error = Some(self.keys.questions.hint(&self.keys, KeyCode::PageDown, "shows the rest. A yes is only to what was shown whole"));
        true
    }

    fn answer(&mut self, n: u64) {
        if self.question.sending || n == 0 || self.session.state.asks.as_ref().is_none_or(|a| n as usize > a.options.len()) || self.question.too_soon() { return; }
        let Some(a) = self.session.state.asks.as_ref() else { return };
        let i = n as usize - 1;
        self.question.pick = Some(i);
        self.question.digits.clear();
        self.question.follow.set(true);
        self.question.error = None;
        if self.session.own_key() == Some(n.to_string()) {
            self.question.type_words("");
            self.question.on_plan = false;
        } else if !a.ticked.is_empty() {
            let ticks = self.question.ticks.get_or_insert_with(|| a.ticked.clone());
            if let Some(t) = ticks.get_mut(i) { *t = !*t; }
        } else if self.question.words.is_some() {
            if !asks::takes_note(a) { self.question.back(); }
        } else if !self.layout.questions.preview() {
            self.reply(asks::Reply::Choices(vec![n]));
        }
    }

    fn submit_question(&mut self) {
        let Some(a) = self.session.state.asks.as_ref() else { return };
        if self.question.sending || a.options.is_empty() { return; }
        // (an Enter held, or pressed twice: what it would send again, the agent could take for its next question)
        if self.question.refused && self.question.pick.is_none() { return self.question.error = Some(if self.question.held { asks::ANSWERED } else { LOOK_AGAIN }.into()); }
        let unchosen = self.question.unchosen(a);
        if self.early && unchosen {
            return self.question.error = Some(EARLY.into());
        }
        if self.question.stale && unchosen {
            return self.question.error = Some(if self.question.stood { STOOD } else { CHOOSE_AGAIN }.into());
        }
        if let Some(no) = self.there() {
            return match no.filter(|_| self.question.pick == Some(1)) {
                Some(n) => self.reply(asks::Reply::Choices(vec![n])),
                None => self.question.error = Some(self.keys.hint("ctrl-\\", "opens its own terminal, where this one is answered")),
            };
        }
        // the choice as it was drawn: the agent's own cursor may have moved since
        let drawn = self.question.shown.borrow().as_ref().map(|(_, _, n)| *n);
        let n = self.question.pick.map_or(drawn.unwrap_or(a.selected.max(1)), |i| i as u64 + 1);
        // Enter alone answers nothing, however long it has stood: the agent's own mark can be on a yes
        if unchosen {
            let why = if self.question.pending { ON_ITS_WAY }
                else if self.question.words.is_none() && !self.input.text.trim().is_empty() { CHOOSE_FIRST } else { CHOOSE_ONE };
            if !self.unread(n) { self.question.error = Some(why.into()); }
            return;
        }
        if let Some(words) = &self.question.words {
            if words.text.trim().is_empty() { return self.question.error = Some("Type your answer first".into()); }
            // the agent's own approval of its plan, a line of the plan picked: a comment on that line
            if self.question.on_plan && self.plan_pick().is_none() {
                return self.question.error = Some("The plan changed. Pick its line again".into());
            }
            if self.question.on_plan && mallee::plan::approval(self.session.runs(), a) {
                let text = words.text.clone();
                if let Some(reply) = self.plan_commented(&text) {
                    let sent = self.session.reply_plan(reply);
                    self.question.sending = sent.is_ok();
                    if sent.is_ok() { (self.plan_words, self.ahead) = (Some(text), 0); } else { self.plan_line = self.plan_sent.take(); }
                    self.question.error = sent.err();
                }
                return;
            }
            let (note, words) = (asks::takes_note(a), words.text.clone());
            if note && self.unread(n) { return; }
            self.answer_words = Some((self.session.target().epoch, words.clone()));
            return self.reply(if note { asks::Reply::Note(n, words) } else { asks::Reply::Words(words) });
        }
        if !a.ticked.is_empty() { return self.submit_ticks(); }
        if self.question.offscreen.get() && sub::grants(a, n) {
            self.question.pick = Some(n as usize - 1);
            self.question.follow.set(true);
            return;
        }
        if self.session.own_key() == Some(n.to_string()) { return self.answer(n); }
        self.reply(asks::Reply::Choices(vec![n]));
    }

    fn submit_ticks(&mut self) {
        let Some(a) = self.session.state.asks.as_ref() else { return };
        let ticks = self.question.ticks.as_ref().unwrap_or(&a.ticked);
        let ns = ticks.iter().enumerate().filter(|(_, t)| **t).map(|(i, _)| i as u64 + 1).collect::<Vec<_>>();
        if ns.is_empty() { return self.question.error = Some("Choose at least one option".into()); }
        self.reply(asks::Reply::Choices(ns));
    }

    fn question_tab(&mut self, i: usize) {
        let Some(a) = self.session.state.asks.as_ref() else { return };
        if self.question.sending || i > a.tabs.len() || i == a.tab || (i == a.tabs.len() && asks::takes_note(a)) { return; }
        if self.question.words.as_ref().is_some_and(|w| !w.text.trim().is_empty()) {
            return self.question.error = Some(format!("{} · {}", self.keys.hint("enter", "use your answer"), self.keys.hint("esc", "back")));
        }
        if self.question.edited_checks(a) {
            return self.question.error = Some("Use Next or Reset before changing questions".into());
        }
        if !self.question.wait_if_new(JUST_SHOWN) { self.question.error = self.session.question_tab(i).err(); }
    }

    /// Another agent picked. The keys an arrow gave the card before are the message box's again (`box_has_keys`).
    fn hand(&mut self, agent: &str, model: Option<&str>, effort: Option<&str>) {
        self.question.given = false;
        self.session.hand(agent, model, effort);
    }

    /// The message box keeps the keys it had as a question came, until the card is given them. So it does where another agent
    /// takes over from one at its limit: a message that begins with a number is no choice in that one's menu.
    fn box_has_keys(&self) -> bool {
        let q = &self.question;
        self.session.state.asks.is_some() && !q.given && !q.sending && q.words.is_none() && (q.typing || !self.input.text.is_empty() || self.session.leaves_limit())
    }

    /// Whether the question answered is the one on the screen; else nothing is sent, and its card says so.
    fn question_shown(&mut self) -> bool {
        let same = self.question_drawn();
        if !same { self.question.error = Some(subs::CHANGED.into()); }
        same
    }

    fn question_drawn(&self) -> bool {
        self.question.shown.borrow().as_ref().zip(self.session.state.asks.as_ref())
            .is_some_and(|((pane, shown, _), a)| *pane == self.session.pane() && asks::same(shown, a))
    }

    /// Whether what is typed now is for the message box, as no question can take it. A draft begun before the
    /// question came has its keys as ever.
    fn typing_ahead(&self) -> bool {
        self.question.sending || !self.question_drawn() && (self.ahead > 0 || !self.box_has_keys())
    }

    /// Whether an answer is on its way, its question still up or not.
    fn answering(&self) -> bool {
        self.question.sending || self.answer_words.as_ref().is_some_and(|(epoch, _)| *epoch == self.session.target().epoch)
    }

    /// Typed while an answer is on its way, or before the question that came next was on the screen: words for the
    /// message box, never sent by the ↵ among them.
    fn type_ahead(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char(c) if (key.modifiers - KeyModifiers::SHIFT).is_empty() => self.paste_ahead(c.encode_utf8(&mut [0; 4])),
            KeyCode::Enter if self.ahead > 0 => self.paste_ahead("\n"),
            // only what was typed here: not a draft from before
            KeyCode::Backspace if self.ahead > 0 => {
                self.ahead -= 1;
                self.input.back();
                self.edited();
            }
            _ => {}
        }
    }

    fn paste_ahead(&mut self, text: &str) {
        self.input.insert(text);
        self.ahead += text.chars().count();
        self.edited();
    }

    /// Words begun at a question that takes none: the message box has the keys from here, till an arrow gives them back.
    fn words_beside(&mut self, text: &str) {
        self.question.given = false;
        self.question.typing = true;
        self.input.insert(text);
        self.edited();
    }

    fn question_key(&mut self, key: KeyCode) {
        if self.question.sending || self.session.state.asks.is_none() || !self.question_shown() { return; }
        let Some(a) = self.session.state.asks.as_ref() else { return };
        self.question.error = None;
        if let Some(field) = &mut self.question.words {
            let was = field.text.clone();
            match key {
                KeyCode::Esc => self.question.back(),
                KeyCode::Enter => self.submit_question(),
                KeyCode::Up | KeyCode::Down => { field.vertical(key == KeyCode::Up); }
                KeyCode::PageUp | KeyCode::PageDown => self.question.turn_page(key == KeyCode::PageUp),
                _ => {
                    field.field_key(key);
                    // (other words are another answer)
                    self.question.refused &= field.text == was;
                }
            }
            return;
        }
        let action = self.keys.questions.action(key);
        if action == Some(KeyCode::Esc) && self.question.wait_if_new(JUST_SHOWN) { return; }
        if let Some(no) = self.there() {
            match action.unwrap_or(KeyCode::Null) {
                KeyCode::Up | KeyCode::Down if self.question.too_soon() => {}
                KeyCode::Up => self.question.pick = Some(0),
                KeyCode::Down if no.is_some() => self.question.pick = Some(1),
                KeyCode::PageUp | KeyCode::PageDown => self.question.turn_page(action == Some(KeyCode::PageUp)),
                // (never into that terminal: held a moment too long, or pressed twice, it is a yes there)
                KeyCode::Enter if no.is_some() && self.question.pick == Some(1) => self.submit_question(),
                KeyCode::Esc => self.question.error = self.session.target().close_menu(a, None).err(),
                _ if let KeyCode::Char(c) = key && !c.is_whitespace() && !c.is_ascii_digit() => self.words_beside(&c.to_string()),
                // no number: one meant for the agent's own list would be another answer here
                _ => self.question.error = Some(self.keys.hint("ctrl-\\", "opens its own terminal, where this one is answered")),
            }
            return;
        }
        // (with nothing marked, the first Up or Down marks the first)
        let marked = self.question.pick.or_else(|| (!self.question.no_cursor.get()).then(|| (a.selected as usize).saturating_sub(1)));
        let i = marked.unwrap_or(0);
        let multi = !a.ticked.is_empty();
        let own = self.session.own_key().is_some();
        // (any key but the next one typed on lets go of them)
        let mut digits = std::mem::take(&mut self.question.digits);
        self.question.follow.set(true);
        match action.unwrap_or(KeyCode::Null) {
            // (pressed for the message box as it came, one is no choice: Enter behind it would send that)
            KeyCode::Up | KeyCode::Down if self.question.too_soon() => {}
            KeyCode::Up => self.question.pick = Some(marked.map_or(0, |i| i.saturating_sub(1))),
            KeyCode::Down => self.question.pick = Some(marked.map_or(0, |i| (i + 1).min(a.options.len() - 1))),
            KeyCode::PageUp | KeyCode::PageDown => self.question.turn_page(action == Some(KeyCode::PageUp)),
            KeyCode::Left if !a.tabs.is_empty() => self.question_tab(a.tab.saturating_sub(1)),
            KeyCode::Tab if asks::takes_note(a) => self.question.type_words(""),
            KeyCode::Right | KeyCode::Tab if !a.tabs.is_empty() => self.question_tab(a.tab + 1),
            KeyCode::Enter => self.submit_question(),
            KeyCode::Char(' ') if multi => self.answer(i as u64 + 1),
            KeyCode::Backspace if multi => self.question.reset_checks(),
            KeyCode::Esc => self.question.error = self.session.target().close_menu(a, None).err(),
            _ => if let KeyCode::Char(c) = key {
                // a number chooses: beside words of your own Enter sends the choice, and typed on at once it was their
                // beginning (type_words)
                if let Some(n) = c.to_digit(10).filter(|&n| n > 0 && n as usize <= a.options.len()) {
                    // (words begun before stay aside, for when their own choice is taken)
                    if self.question.too_soon() { (self.early, self.question.error) = (true, Some(EARLY.into())); }
                    else if own && !multi {
                        self.question.pick = Some(n as usize - 1);
                        digits.push(c);
                        self.question.own_digit = self.session.own_key().as_ref() == Some(&digits);
                        self.question.digits = digits;
                    } else { self.answer(n.into()); }
                }
                else if own {
                    self.question.digits = digits;
                    self.question.type_words(&c.to_string());
                }
                // no field for words here: they are the message box's, and no digit or ↵ among them answers
                else if !c.is_whitespace() { self.words_beside(&c.to_string()); }
            }
        }
    }

    /// Words to the agent as the card sends them (on the home, that starts it), what you were writing kept.
    fn tell(&mut self, text: &str) -> bool {
        // the review beside a page is another checkout's: this thread's agent isn't the one to ask
        if self.page.is_some() {
            self.session.note = BEHIND.into();
            return false;
        }
        if self.session.state.asks.is_some() && !self.session.leaves_limit() {
            self.session.note = "Answer the question before sending another message".into();
            return false;
        }
        let kept = std::mem::take(&mut self.input);
        let draft = self.draft.take();
        // said as it is, not as a comment on a line of the plan picked meanwhile
        let picked = self.plan_line.take();
        self.input.set(text.to_string());
        self.submit();
        let accepted = self.input.text.is_empty();
        self.input = kept;
        self.draft = draft;
        self.plan_line = picked;
        accepted
    }

    /// Words said while a line of the plan is picked: a comment on it, as its own plan box says
    /// one; the line let go.
    fn plan_commented(&mut self, text: &str) -> Option<Reply> {
        let line = self.plan_pick()?.to_string();
        self.plan_sent = self.plan_line.take();
        Some(Reply::Comment { line, words: text.into() })
    }

    /// Words that could not go where they were written, before what the message box holds.
    fn keep_words(&mut self, words: &str) {
        if words.trim().is_empty() { return; }
        let rest = &self.input.text;
        let text = if rest.is_empty() { words.to_string() } else { format!("{words}\n{rest}") };
        self.input.set(text);
        self.edited();
    }

    /// An answer half written goes to the message box, so it is kept as the draft is; one on its way has to land first.
    pub(crate) fn keep_answer(&mut self) -> Result<(), String> {
        let q = &mut self.question;
        if q.sent || q.words.is_none() && q.paused.is_none() { return Ok(()); }
        if q.sending { return Err("your answer is still on its way".into()); }
        if let Some(words) = q.words.take().or_else(|| q.paused.take()) { self.keep_words(&words.text); }
        Ok(())
    }

    /// The line of the plan picked to comment on, while that version of it is shown.
    pub(crate) fn plan_pick(&self) -> Option<&str> {
        let (plan, line) = self.plan_line.as_ref()?;
        view::plan_shown(self).filter(|now| now.key() == *plan).map(|_| line.as_str())
    }

    /// Another agent is picked and starts with the next message: a command typed to an agent would go to the one that still
    /// runs. It is in the box again, and nothing was sent or cleared.
    fn not_started_yet(&mut self, typed: &str) -> bool {
        let Some(from) = self.session.hand_next.as_ref().map(|h| h.from.clone()) else { return false };
        self.input.set(typed);
        self.edited();
        self.session.note = format!("{} hasn't started yet: write it a message first, or /harness {from} goes back.", self.session.agent);
        true
    }

    fn send(&mut self, text: &str) {
        let asked = self.session.state.asks.is_some();
        self.session.send(text);
        if asked && self.session.state.asks.is_none() {
            self.question = Question::default();
        }
        self.recap_open = false;
        self.scroll = 0;
    }

    /// ⌃V, or a paste with no words: the clipboard's image, saved, its path where the cursor is.
    fn paste_image(&mut self) {
        match nav::paste_image() {
            Some(path) => {
                self.input.attach(path);
                self.edited();
            }
            None => self.session.note = "no image on the clipboard".into(),
        }
    }

    /// Something is on its way out of here this moment: nothing here ends, or gives its agent up, before it has gone.
    fn sending(&self) -> bool {
        self.outgoing.is_some() || self.going()
    }

    /// The same, but for a message its agent has taken and whose turn is not known here (it may have dropped a letter of
    /// it): never found, it would keep another mallee waiting for good. It is on the disk as sent: see `keep_yours`.
    fn going(&self) -> bool {
        self.session.sending() || self.answering() || !self.sending_choice.is_empty() || self.later.is_some() || self.new_wt.busy
    }

    /// What must hold before the thread here is left or stopped, or this mallee ends: nothing of yours is on its way, and
    /// what waits or is half written is kept with the thread. Else why not. (One sent whose turn is not known here, as
    /// the agent may have dropped a letter of it, is on the disk as sent: offered when the thread opens again.)
    pub(crate) fn keep_yours(&mut self) -> Result<(), String> {
        let s = &self.session;
        if s.pending.is_some() || s.first.is_some() || s.starting.is_some() { return Err("a message is on its way. Let it go first".into()); }
        if self.answering() { return Err("your answer is still on its way".into()); }
        // a picker's filter stands in the draft's place
        if self.picker_draft.is_some() { self.close_filter(); }
        if !self.keep_queue() { return Err("its queue is not saved".into()); }
        self.keep_answer()?;
        // (one is kept nowhere)
        if self.input.text.trim_start().starts_with('/') { return Err("finish or clear the command first".into()); }
        let scope = self.draft_path();
        drafts::checkpoint(&mut self.draft, &scope, &self.input).map_err(|e| format!("the draft is not saved: {e}"))
    }

    /// Words are written where no draft is kept.
    fn unsaved(&self) -> bool {
        let written = |c: &compose::Composer| !c.text.trim().is_empty();
        let command = |c: &compose::Composer| c.text.trim().len() > 1 && c.text.trim_start().starts_with('/');
        let field = match self.overlay {
            Overlay::NewWorktree => [&self.new_wt.branch, &self.new_wt.task, &self.new_wt.command, &self.new_wt.first].into_iter().any(written),
            Overlay::Stack => self.stack_naming.is_some() && written(&self.input),
            Overlay::Memory => written(&self.input),
            _ => written(&self.new_wt.task),
        };
        field || self.page.as_ref().is_some_and(|(_, p)| p.unsaved())
            || [&self.question.words, &self.question.paused].into_iter().flatten().any(written)
            || command(self.picker_draft.as_ref().unwrap_or(&self.input))
    }

    /// A comment is half written in this review.
    fn commenting(r: &Option<review::Review>) -> bool {
        r.as_ref().is_some_and(|r| r.unsent() != compose::Composer::default())
    }

    /// These words are the comment on disk. Where it was said of counts, not where you are now.
    fn comment_is_kept(&self, unsent: &compose::Composer) -> bool {
        let kept = &self.comment_kept.1;
        (&unsent.text, unsent.images.get(1..)) == (&kept.text, kept.images.get(1..))
    }

    /// Whether this mallee may end by itself (`hosted`): nothing of yours is lost with it. What you were
    /// writing is kept first, to be recovered in the next one.
    fn can_end(&mut self) -> bool {
        // /auto's answers are this mallee's to give
        if self.session.unfinished() || self.sending() || !self.queued.is_empty() || !self.auto.is_empty() || self.tabs.shells.iter().any(|s| tmux::run(&["has-session", "-t", &format!("={s}")]).is_ok()) { return false; }
        // nowhere is left to keep a draft, and nothing here to come back to
        if !hosted::home_there() { return true; }
        if self.unsaved() || Self::commenting(&self.review) || Self::commenting(&self.parked) { return false; }
        // (a lone / says nothing)
        if self.picker_draft.as_ref().unwrap_or(&self.input).text.trim() == "/" { return true; }
        self.keep_yours().is_ok()
    }

    /// The draft written down as it is now, in a mallee that may stay as it is.
    fn save_draft(&mut self) -> std::io::Result<()> {
        let scope = self.draft_path();
        // a picker's filter stands in the draft's place
        drafts::checkpoint(&mut self.draft, &scope, self.picker_draft.as_ref().unwrap_or(&self.input))
    }

    /// Another mallee asks for this one's agent, and no terminal shows this one: whether to end for it, with what
    /// was written kept. None while a message is on its way. (An agent at work, its subs and their news need no
    /// mallee: the next one follows them.)
    fn lets_go(&mut self) -> Option<Result<(), String>> {
        let s = &self.session;
        if self.going() || s.recapping || matches!(s.warm, Some(Warm::Starting(..))) { return None; }
        let back = self.host_socket.as_deref().map_or(String::new(), hosted::back);
        let queue = self.keep_queue();
        self.keep_comment();
        let comment = Self::commenting(&self.parked) || Self::commenting(&self.review)
            && self.review.as_ref().is_some_and(|r| r.browse || !self.comment_is_kept(&r.unsent()));
        // (those for other agents, from the dashboard, are this mallee's to send)
        Some(if !queue || !self.queued.is_empty() { Err(format!("{back}queued messages wait there")) }
            else if self.unsaved() || comment { Err(format!("{back}half-written words are there")) }
            else if !self.auto.is_empty() { Err(format!("{back}/auto answers for you there")) }
            else if self.save_draft().is_err() { Err(format!("{back}the draft there can't be saved")) }
            else if !self.keep_shells() { Err(format!("{back}a shell there would end with it")) }
            else { Ok(()) })
    }

    /// Another mallee asks for this agent, and no terminal shows this one. The one in hand, though it ended, or one
    /// whose sub is in hand: this mallee ends for it, as its subs go with it. One it left for another thread: only that is given up, once nothing here is meant for it.
    fn asked_for(&mut self, pane: &str) {
        let mine = self.session.in_hand();
        if pane == mine || mux::is_sub_of(&mine, pane) {
            match self.lets_go() {
                Some(Ok(())) => {
                    let Some(socket) = self.host_socket.clone() else { return };
                    self.goes(&socket, false, None);
                    // it stays: someone came, or it is asked again a second from now
                    hosted::answer(pane, hosted::reached(Some(&socket)).as_deref());
                }
                Some(Err(why)) => hosted::answer(pane, Some(&why)),
                None => {}
            }
        } else if self.going() {
        } else if !self.queued.is_empty() || Self::commenting(&self.parked) {
            let back = self.host_socket.as_deref().map_or(String::new(), hosted::back);
            hosted::answer(pane, Some(&format!("{back}half-written words are there")));
        } else if self.left_shell(pane) {
            // the next mallee can't take it from one that runs, and here no tab would show it
            let back = self.host_socket.as_deref().map_or(String::new(), hosted::back);
            hosted::answer(pane, Some(&format!("{back}a shell of that thread runs there")));
        } else if let Some(why) = hosted::reached(self.host_socket.as_deref()) {
            // someone came since it was asked for
            hosted::answer(pane, Some(&why));
        } else {
            let given = self.session.gives_up(pane);
            hosted::answer(pane, (!given).then_some("Another Mallee still has this thread · try again in a moment"));
        }
    }

    /// Ends by the one way out (`hosted::leave`). Returns where this mallee stays, all in it as it was.
    fn goes(&mut self, socket: &str, gone: bool, since: Option<u64>) {
        self.save_place();
        // the agent ready for a first message has none: it ends with this mallee
        let warm = if let Some(Warm::Ready(.., pane)) = &self.session.warm { Some(pane.clone()) } else { None };
        if warm.is_none() || mux::under() == mallee_mux::Mux::Tmux { return hosted::leave(socket, gone, since, warm.as_deref()); }
        // (another multiplexer's is ended before, as nothing runs here after, and started again)
        if let Some(pane) = &warm { mux::close(pane); }
        self.session.warm = None;
        hosted::leave(socket, gone, since, None);
        self.session.warm_up();
    }

    /// Ends this mallee where no one is left to see it, or another asks for its agent. Returns where it stays.
    fn gives_way(&mut self) {
        self.ends();
        for pane in hosted::asked() { self.asked_for(&pane); }
    }

    /// Whether another mallee has this thread's agent: that one is asked for it, off the screen's thread, before
    /// anything here changes (Msg::Freed).
    fn asks_for(&mut self, pane: &str, path: &Path, thread: &str) -> bool {
        if pane.is_empty() || !mux::held_elsewhere(pane) { return false; }
        let (pane, path, thread, tx) = (pane.to_string(), path.to_path_buf(), thread.to_string(), self.session.tx.clone());
        // (picked once more, what was typed since the first time is still the thread's here)
        let typed = self.asking.as_ref().is_some_and(|a| a.thread == thread && a.typed);
        let was = self.asking.replace(Asking { thread: thread.clone(), from: self.session.pane(), typed });
        if was.is_none_or(|a| a.thread != thread) {
            self.session.note = "Taking it over from the window you closed…".into();
            std::thread::spawn(move || { let said = mux::ask_free(&pane); let _ = tx.send(Msg::Freed(path, thread, said)); });
        }
        true
    }

    fn freed(&mut self, path: PathBuf, thread: String, said: Result<(), String>) {
        // another was picked since
        let Some(asked) = self.asking.take_if(|a| a.thread == thread) else { return };
        match said {
            Err(why) => self.session.note = why,
            // the rest of a sentence would go to the other thread's agent
            // (nor is a page taken from under you)
            Ok(()) if asked.typed || self.page.is_some() || asked.from != self.session.pane() => self.session.note = "That thread is free now, open it again".into(),
            Ok(()) if path == self.session.root && self.session.heads.iter().any(|h| h.id == thread) => self.take_up(&thread, false),
            Ok(()) => self.open_checkout(path, Some(thread)),
        }
        self.session.dirty = true;
    }

    /// It ends itself now.
    fn ends(&mut self) {
        if !hosted::over() || !self.can_end() { return; }
        let Some(socket) = self.host_socket.clone() else { return };
        let Some(since) = hosted::ready(&socket, &self.session.root) else { return };
        self.goes(&socket, hosted::gone(&self.session.root), Some(since));
    }

    /// The terminal's word on whether anyone looks here.
    fn attend(ev: &Term) {
        use mallee::attention;
        match ev {
            Term::FocusLost => attention::looked(false),
            Term::Resize(..) => attention::looked(attention::on()),
            _ if !attention::on() => attention::looked(true),
            _ => {}
        }
    }

    /// opencode is started to be asked: every few seconds for a thread of its own shown or at work, seldom else.
    fn pace(&self) {
        let (s, on) = (&self.session, mallee::attention::on());
        let shown = s.agent == "opencode" && !s.home() || s.tabs.iter().any(|t| t.agent == "opencode");
        let every = if shown && (on || s.working() || s.tabs.iter().any(|t| t.state == "working")) { 3 } else if on { 60 } else { 300 };
        mallee_threads::opencode::pace(Duration::from_secs(every));
    }

    fn draft_path(&self) -> PathBuf {
        self.here("terminal-drafts")
    }

    /// Where what is kept of the thread here is. Before it has an id, it is its agent's: this process in this pane.
    fn here(&self, folder: &str) -> PathBuf {
        let t = self.session.target();
        if !t.conversation.is_empty() || t.pane.is_empty() { return self.thread_path(folder, &t.conversation); }
        self.unnamed(folder, self.run(&t.pane).as_ref().unwrap_or(&self.own_run))
    }

    /// The run of the agent in this pane, as no other is ever named; None when its process is not known.
    fn run(&self, pane: &str) -> Option<String> {
        let mut known = self.pane_run.borrow_mut();
        if known.0 != pane || known.1.is_none() {
            let run = mux::pid(pane).filter(|&pid| pid != 0).and_then(|pid| Some(Self::run_of(pane, pid, &mux::server_began()?)));
            *known = (pane.into(), run);
        }
        known.1.clone()
    }

    fn run_of(pane: &str, pid: u32, began: &str) -> String { format!("{pane} {pid} {began}") }

    fn unnamed(&self, folder: &str, run: &str) -> PathBuf {
        let mut name = self.thread_path(folder, "").into_os_string();
        name.push(format!("@{}", Self::path_of(&self.session.root, "", run).file_name().unwrap_or_default().to_string_lossy()));
        name.into()
    }

    /// On the page of a new thread: what is kept of threads whose agent is gone and whose id was never known.
    fn left(&self, folder: &str) -> Vec<PathBuf> {
        if !self.session.home() || !self.session.target().conversation.is_empty() { return vec![]; }
        let mut scopes = drafts::under(&self.thread_path(folder, ""));
        if scopes.is_empty() { return scopes; }
        let Ok(panes) = mux::try_all_panes() else { return vec![] };
        // (no panes, no server: none of them runs)
        let Some(began) = mux::server_began().or(panes.is_empty().then(String::new)) else { return vec![] };
        // a pane kept open after its program ended runs nothing
        let run: Vec<PathBuf> = panes.iter().filter(|p| p.alive != Some(false)).map(|p| self.unnamed(folder, &Self::run_of(&p.id, p.pid, &began))).collect();
        scopes.retain(|s| !run.contains(s));
        scopes
    }

    /// Another tab writing in the conversation this draft path is of: its pane, and what its tab says.
    fn held_in(path: &Path) -> Option<(String, String)> {
        let name = path.file_name()?.to_str()?;
        let mine = std::env::var("TMUX_PANE").ok()?;
        let out = Command::new("tmux").args(["list-panes", "-s", "-F", "#{?pane_dead,,#{@mallee_draft}}\t#{pane_id}\t#{?@mallee_tab,#{@mallee_tab},#{window_index}:#{window_name}}"]).output().ok()?;
        String::from_utf8_lossy(&out.stdout).lines().find_map(|l| {
            let mut cols = l.splitn(3, '\t');
            let (draft, pane, tab) = (cols.next()?, cols.next()?, cols.next()?);
            (draft == name && pane != mine).then(|| (pane.to_string(), tab.to_string()))
        })
    }

    fn thread_path(&self, folder: &str, id: &str) -> PathBuf {
        Self::path_of(&self.session.root, folder, id)
    }

    /// Where what is kept of one conversation in a checkout is; "" is a new thread's.
    fn path_of(root: &Path, folder: &str, id: &str) -> PathBuf {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(root.as_os_str().as_encoded_bytes());
        hash.update([0]);
        hash.update(id.as_bytes());
        let name: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        config_file(folder).join(name)
    }

    fn bookmark(&self) -> Option<nav::Bookmark> {
        let width = self.heights.borrow().0;
        nav::Bookmark::at(&self.shown, self.scroll.saturating_sub(self.inline_rows), |i| self.height(i, width))
    }

    // Include the inline editor in scrolling, never in the persisted transcript bookmark.
    fn page_rows(&self, limit: usize) -> usize {
        let mut rows = self.inline_rows;
        if self.welcome() { return rows; }
        for i in (0..self.shown.len()).rev() {
            if rows >= limit { break; }
            rows += self.height(i, self.reading) as usize;
        }
        rows
    }

    // Keep the same transcript row in view when changing layout or opening the picker.
    fn fit_page(&mut self, height: u16, tail: usize, after_caret: usize) -> u16 {
        let changed = tail != self.inline_rows;
        if self.scroll > self.inline_rows {
            self.scroll = self.scroll - self.inline_rows + tail;
        } else if tail == 0 || self.overlay == Overlay::Modes {
            self.scroll = 0;
        }
        // The caret may be several pages above the end. Follow edits, not deliberate scrolling.
        if tail > 0 && (self.reveal_caret || self.scroll == 0 && (changed || height < self.body_rows)) {
            let min = after_caret.saturating_sub(height.saturating_sub(1) as usize);
            self.scroll = self.scroll.clamp(min, after_caret);
        }
        self.reveal_caret = false;
        self.inline_rows = tail;
        self.body_rows = height;
        let total = self.page_rows(height as usize + self.scroll);
        self.scroll = self.scroll.min(total.saturating_sub(height as usize));
        (total - self.scroll).min(height as usize) as u16
    }

    fn scroll_up(&mut self, by: usize) {
        let want = self.scroll.saturating_add(by);
        let body = self.body_rows as usize;
        let rows = self.page_rows(want + body);
        self.scroll = want.min(rows.saturating_sub(body));
        // at the top of what is laid out, with more before it: more laid out, the view where it is
        if rows < want + body { self.deeper(); }
    }

    /// More of a long thread laid out: four times as many turns, or all of them.
    fn deeper(&mut self) -> bool {
        // all of what is read laid out: the part of the transcript before it read, laid out as it comes
        if self.earlier.get() == 0 { return self.session.read_earlier(); }
        self.depth = self.depth.saturating_mul(4);
        self.session.dirty = true;
        true
    }

    /// The thread laid out again now, more of it if `all`: how many lines it gained at the top.
    fn laid_deeper(&mut self, all: bool) -> usize {
        // all of what is read laid out: read up to, the part before it is read; a search looks for its
        // words in the rest itself (Session::search_earlier)
        if self.earlier.get() == 0 {
            if !all { self.session.read_earlier(); }
            return 0;
        }
        let before = self.shown.len();
        if all { self.depth = usize::MAX; } else { self.deeper(); }
        self.session.fit(self.depth);
        (self.shown, self.folds) = view::lines(self);
        self.heights.borrow_mut().1.clear();
        self.shown.len().saturating_sub(before)
    }

    fn save_place(&self) {
        if self.shown_id.is_empty() { return; }
        let file = self.thread_path("terminal-scroll", &self.shown_id);
        let Some(mark) = self.bookmark() else {
            if let Err(e) = std::fs::remove_file(file) && e.kind() != std::io::ErrorKind::NotFound {
                log(format!("clear reading position: {e}"));
            }
            return;
        };
        let save = || -> std::io::Result<()> {
            let dir = file.parent().unwrap();
            std::fs::create_dir_all(dir)?;
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            serde_json::to_writer(&mut tmp, &mark)?;
            tmp.persist(&file)?;
            Ok(())
        };
        if let Err(e) = save() { log(format!("save reading position: {e}")); }
    }

    fn layout_thread(&mut self) {
        let id = self.session.conv.as_ref().filter(|_| !self.session.live.is_empty()).map_or("", |c| c.id.as_str());
        // back at the end and not reading up: a long thread's tail again, what was read up to let go
        if id != self.shown_id || (self.scroll == 0 && self.nav.is_none()) { self.depth = DEPTH; }
        let same = id == self.shown_id;
        let mut place = if same {
            self.bookmark()
        } else {
            self.save_place();
            self.shown_id = id.into();
            self.scroll = 0;
            if id.is_empty() { None } else {
                std::fs::read(self.thread_path("terminal-scroll", id)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok())
            }
        };
        let pane = self.session.pane();
        if pane != self.followed.0 { self.followed = (pane, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)); }
        self.session.fit(self.depth);
        let next = view::lines(self);
        if same && let Some(mark) = &mut place { mark.reflow(&self.shown, &next.0); }
        (self.shown, self.folds) = next;
        self.heights.borrow_mut().1.clear();
        if let Some(mark) = place {
            self.scroll = self.inline_rows + mark.offset(&self.shown, |i| self.height(i, self.reading));
        }
    }

    /// What was sent waits for an agent that isn't up yet: Esc takes it back into the empty field.
    fn takes_back_held(&self) -> bool {
        self.input.text.is_empty() && self.outgoing.is_some() && self.session.pending.is_some() && self.session.holds_words()
    }

    fn recover_draft(&mut self) {
        if !self.input.text.is_empty() || !self.input.images.is_empty() {
            self.session.note = if self.session.disconnected() && self.session.conv.is_some() {
                format!("Draft kept · {}", self.keys.hint("ctrl-z r", "to reconnect"))
            } else {
                "Draft kept · recover another in an empty composer".into()
            };
            return;
        }
        if self.outgoing.is_some() && self.session.pending.is_some() {
            // not typed yet: it comes back in a moment, and only then can be sent again
            if self.session.call_off() { return; }
            self.return_draft();
            self.session.note = if self.session.withdraw_prompt() {
                "Draft recovered · send cancelled"
            } else {
                // Only retract the local preview. The terminal may have received it.
                self.session.pending = None;
                self.session.dirty = true;
                "Draft recovered · check Terminal before sending again"
            }.into();
            return;
        }
        // sent, and its turn never seen (an agent stopped before it began can let go of it)
        if self.outgoing.is_some() {
            self.return_draft();
            return self.session.note = "Draft recovered · check Terminal before sending again".into();
        }
        let scope = self.draft_path();
        match self.kept() {
            Ok(paths) if paths.is_empty() => self.session.note = match Self::held_in(&scope) {
                Some((_, tab)) => format!("The draft is in another tab · {tab}"),
                None => "No saved draft here".into(),
            },
            Ok(paths) if paths.len() == 1 => self.load_draft(&paths[0]),
            Ok(paths) => {
                self.draft_choices = paths.into_iter().enumerate().map(|(i, path)| {
                    let preview = drafts::read(&path.with_extension(""), &path).map_or_else(|e| e.to_string(), |(_, input)| {
                        if input.text.is_empty() { return format!("{} attachments", input.images.len()); }
                        input.text.chars().take(80).map(|c| if c.is_control() { ' ' } else { c }).collect()
                    });
                    (format!("{}  {preview}", i + 1), path)
                }).collect();
                self.pick = 0;
                self.overlay = Overlay::Palette;
            }
            Err(e) => self.session.note = format!("Cannot list drafts: {e}"),
        }
    }

    fn return_draft(&mut self) {
        // Never overwrite a follow-up typed while the send was in flight.
        // Dropping the lock leaves that earlier draft available through ⌃Z d.
        // what waits behind it waits for you too
        self.session.rested = false;
        if let Some((mut draft, input)) = self.outgoing.take()
            && draft.mark(drafts::Kept::Unsent).is_ok() && self.overlay == Overlay::None && self.input == compose::Composer::default()
        {
            self.input = input;
            self.draft = Some(draft);
            self.menu_shut = true;
        }
    }

    /// The words put in the field by themselves are there as they came, with nothing attached since.
    fn untouched(&self) -> bool {
        let input = &self.input;
        self.put_back.as_ref().is_some_and(|w| (&w.text, &w.images) == (&input.text, &input.images))
    }

    /// A thread, or the page of a new one, opened: what was typed there and not sent is in the field again.
    /// Several of them, or one that may have been sent, are chosen by you (⌃Z D).
    fn put_words_back(&mut self) {
        // (a list's filter stands in the field: once it is closed)
        if self.picker_draft.is_some() { return; }
        let scope = self.draft_path();
        // sent before its thread was there: with that thread now
        if let Some((draft, _)) = &mut self.outgoing && !draft.is_of(&scope) && let Err(e) = draft.move_to(&scope) { log(format!("move a sent draft: {e}")); }
        // typed before the conversation was found: saved as its words now, not at the next letter
        if self.draft.as_ref().is_some_and(|d| !d.is_of(&scope)) && !self.untouched()
            && let Err(e) = drafts::checkpoint(&mut self.draft, &scope, &self.input)
        {
            self.session.note = format!("Draft not saved: {e}");
        }
        // its conversation is not known yet: its words come back with that
        // (an opencode whose window never says it: they are its process's)
        let unnamed = self.session.target().conversation.is_empty() && !self.session.home();
        if unnamed && self.session.agent != "opencode" { return; }
        if self.kept_for.as_ref() == Some(&scope) {
            // its turn came after all
            // (behind what was said of a queue too, which stays)
            let note = &self.session.note;
            let said = if note.starts_with("Delivery unconfirmed") { Some(0) } else { note.find(" · Delivery unconfirmed") };
            if !self.session.home() && let Some(at) = said && self.kept().is_ok_and(|p| p.iter().all(|p| drafts::kind(p) != drafts::Kept::Sent)) {
                self.session.note.truncate(at);
                self.session.dirty = true;
            }
            return;
        }
        // what was sent is told by its turn
        if !self.session.home() && !unnamed && self.session.live.is_empty() { return; }
        // another conversation came: words nobody touched stay with their own
        let untouched = self.untouched();
        self.put_back = None;
        if untouched {
            self.input.clear();
            self.draft = None;
        }
        self.kept_for = Some(scope.clone());
        let t = self.session.target();
        if !t.conversation.is_empty() && !t.pane.is_empty() {
            for run in self.run(&t.pane).iter().chain([&self.own_run]) {
                for folder in ["terminal-drafts", "terminal-queues"] {
                    if let Err(e) = drafts::move_all(&self.unnamed(folder, run), &self.here(folder)) { log(format!("move what was kept: {e}")); }
                }
            }
            self.pane_run.take();
        }
        let was = std::mem::take(&mut self.session.note);
        self.queue_back();
        // (a message that didn't go: said beside what follows, never under it)
        let said = self.session.note.clone();
        if said.is_empty() { self.session.note = was; }
        let mut paths = self.kept().unwrap_or_default();
        paths.retain(|path| drafts::kind(path) != drafts::Kept::Cleared);
        let unconfirmed = paths.iter().any(|p| drafts::kind(p) == drafts::Kept::Sent);
        let (own, left): (Vec<_>, Vec<_>) = paths.iter().partition(|p| p.file_stem() == scope.file_name());
        if let [path] = own[..] && drafts::kind(path) == drafts::Kept::Unsent && self.input == compose::Composer::default()
            && self.session.starting.is_none() && self.session.pending.is_none() && self.session.first.is_none() {
            self.load_draft(path);
            self.put_back = Some(self.input.clone());
            if !left.is_empty() { self.session.note = self.keys.hint("ctrl-z d", "recover private draft"); }
        } else if unconfirmed || !paths.is_empty() && self.session.note.is_empty() {
            let hint = self.keys.hint("ctrl-z d", "recover private draft");
            self.session.note = if unconfirmed { format!("Delivery unconfirmed · {hint}") } else { hint };
        }
        if !said.is_empty() && self.session.note != said { self.session.note = format!("{said} · {}", self.session.note); }
    }

    /// What waited when Mallee ended waits again. It goes by itself once the agent was at work and rests, or by ⏎.
    fn queue_back(&mut self) {
        let mut files: Vec<(drafts::Draft, _)> = Vec::new();
        for scope in std::iter::once(self.here("terminal-queues")).chain(self.left("terminal-queues")) {
            // each window's own file, held while it is open: no two send the same message
            let paths = drafts::available(&scope).unwrap_or_else(|e| {
                self.session.note = format!("What waited here can't be read, and was not sent · {}: {e}", scope.display());
                vec![]
            });
            for path in paths.iter().rev() {
                match drafts::read(&scope, path) {
                    Ok((file, kept)) => files.push((file, drafts::queued(kept))),
                    // (another window took it just now)
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::NotFound) => {}
                    Err(e) => self.session.note = format!("What waited here can't be read, and was not sent · {}: {e}", path.display()),
                }
            }
        }
        // a file names those its words were taken from, should they be here still
        let taken: Vec<String> = files.iter().flat_map(|(_, (took, _))| took.clone()).collect();
        let (mut merged, mut waits) = (Vec::new(), Vec::new());
        for (file, (_, queue)) in files {
            if !taken.contains(&file.name()) { waits.extend(queue.into_iter().filter(|q| !self.off_queue(&file, &q.id))); }
            merged.push(file);
        }
        if merged.is_empty() { return; }
        if self.session.home() && self.session.target().conversation.is_empty() {
            // its agent is gone and its conversation never known: yours to send or not (⌃Z D), never by itself to another
            let page = self.draft_path();
            for q in waits {
                if let Err(e) = drafts::unqueued(&page, &q, true) { return self.session.note = format!("Queue not read: {e}"); }
            }
        } else { self.session.queue.extend(waits); }
        self.session.dirty = true;
        self.queue_took.extend(merged.iter().map(drafts::Draft::name));
        if self.keep_queue() {
            for file in merged { let _ = file.delivered(); }
        }
    }

    /// Mallee ended between writing a message down as sent or as yours again and taking it off its queue, or before the
    /// field's own copy of it went: the draft is the message, beside the queue's file or on this page already.
    fn off_queue(&self, file: &drafts::Draft, id: &str) -> bool {
        let beside = config_file("terminal-drafts").join(file.scope().file_name().unwrap_or_default());
        [beside, self.draft_path()].into_iter().chain(self.left("terminal-drafts")).any(|scope| drafts::has(&scope, id))
    }

    /// The queue written down as it is now; false when it could not be.
    fn keep_queue(&mut self) -> bool {
        self.let_next_go();
        let queue = self.session.queue.clone();
        if queue.is_empty() && self.queue_kept.1.is_empty() { return true; }
        let scope = self.here("terminal-queues");
        if self.queue_kept == (scope.clone(), queue.clone()) { return true; }
        // /new in an opencode: what waited for the conversation before stays with that
        let before = self.queue_kept.0.clone();
        let named = before != self.thread_path("terminal-queues", "") && !before.file_name().unwrap_or_default().to_string_lossy().contains('@');
        if self.session.agent == "opencode" && !self.queue_kept.1.is_empty() && before != scope && named {
            if let Err(e) = drafts::checkpoint(&mut self.queue_draft, &before, &drafts::queue_file(&self.queue_took, &queue)) {
                self.session.note = format!("Queue not saved: {e}");
                return false;
            }
            (self.queue_draft, self.queue_kept) = (None, Default::default());
            self.queue_took.clear();
            self.session.queue.clear();
            self.session.note = "What waited stays with the thread before".into();
            return true;
        }
        let words = if queue.is_empty() { self.queue_took.clear(); Default::default() } else {
            self.queue_took.extend(self.queue_draft.iter().filter(|d| !d.is_of(&scope)).map(drafts::Draft::name));
            drafts::queue_file(&self.queue_took, &queue)
        };
        match drafts::checkpoint(&mut self.queue_draft, &scope, &words) {
            Ok(()) => { self.queue_kept = (scope, queue); true }
            Err(e) => { self.session.note = format!("Queue not saved: {e}"); false }
        }
    }

    /// The queue let go of here, as last written down: it waits with its thread.
    fn leave_queue(&mut self) {
        self.session.queue.clear();
        self.queue_took.clear();
        (self.queue_draft, self.queue_kept) = (None, Default::default());
    }

    /// A comment half written in a review, kept as a message's draft is, and offered when that review opens again.
    fn keep_comment(&mut self) {
        let open = self.review.as_mut().filter(|r| !r.browse && !r.slug.is_empty());
        let scope = open.as_ref().map(|r| Self::path_of(&r.root, "terminal-reviews", &r.slug));
        if self.comment_kept.0 != scope {
            self.comment_draft = None;
            self.comment_kept = (scope.clone(), Default::default());
            // never over what is written there now
            if let (Some(r), Some(scope)) = (&mut self.review, &scope) && r.unsent() == compose::Composer::default()
            {
                // of every window closed here, the newest first
                let mut files: Vec<_> = drafts::available(scope).unwrap_or_default().iter().filter_map(|p| drafts::read(scope, p).ok()).collect();
                if files.is_empty() { return; }
                // killed as they became one: that one names those it has the words of
                let taken: Vec<String> = files.iter().flat_map(|(_, w)| review::Review::made_of(w).map(String::from)).collect();
                files.sort_by_key(|(file, _)| taken.contains(&file.name()));
                for (_, words) in files.iter().filter(|(file, _)| !taken.contains(&file.name())) { r.offer(words); }
                let words = r.unsent();
                let mut files = files.into_iter().map(|(file, _)| file).collect::<Vec<_>>().into_iter();
                self.comment_draft = files.next();
                if files.len() > 0 {
                    let mut one = words.clone();
                    for file in files.as_slice() { one.text.insert_str(0, &format!("{}\n", file.name())); }
                    match drafts::checkpoint(&mut self.comment_draft, scope, &one) {
                        Ok(()) => for file in files { let _ = file.delivered(); },
                        Err(e) => self.session.note = format!("Comment not saved: {e}"),
                    }
                }
                self.comment_kept.1 = words;
                return self.session.dirty = true;
            }
        }
        let (Some(r), Some(scope)) = (&self.review, scope) else { return };
        let unsent = r.unsent();
        if self.comment_is_kept(&unsent) { return; }
        match drafts::checkpoint(&mut self.comment_draft, &scope, &unsent) {
            Ok(()) => self.comment_kept.1 = unsent,
            Err(e) => self.session.note = format!("Comment not saved: {e}"),
        }
    }

    /// The first that waits, when nothing but you sends it: the agent rests, or has ended.
    pub fn queue_waits_for_you(&self) -> bool {
        let s = &self.session;
        !s.queue.is_empty() && self.input == compose::Composer::default() && !s.working() && s.state.asks.is_none()
            && s.pending.is_none() && s.starting.is_none() && s.first.is_none()
    }

    /// A command that waits belongs to the agent it was written for: after a hand-over /clear would throw away what was
    /// handed over. By itself it goes to the agent that runs.
    fn for_another(q: &drafts::Queued, agent: &str) -> bool { !q.to.is_empty() && q.to != agent }

    /// Enter puts it in the box first: a command for another agent, or while the one picked hasn't started yet.
    pub fn to_be_read_first(&self, q: &drafts::Queued) -> bool {
        Self::for_another(q, &self.session.agent) || !q.to.is_empty() && self.session.hand_next.is_some()
    }

    fn session_settles(&mut self) {
        self.session.settle();
        if !self.session.working() && self.session.refused_at_work() { self.session.note.clear(); }
        self.send_queued();
    }

    /// A turn ended: the first that waits goes, unless one sent before it is still unconfirmed. Written down as sent,
    /// then off the queue, then sent: after a kill anywhere between it is never sent again by itself.
    fn send_queued(&mut self) {
        if self.session.stopped.is_some() { self.session.rested = false; }
        if !self.session.rested || self.session.home() || self.session.tries_later() || self.outgoing.is_some() || self.session.state.asks.is_some() { return; }
        let Some(q) = self.session.queue.first().cloned() else { return };
        self.session.rested = false;
        // an opencode is in the conversation its window says, after /new another: not known to be this one, you send it
        let t = self.session.target();
        // stopped, here or in the browser: it goes once you go on (then a turn ends again)
        if let Some(why) = mallee::acts::why_held(&t.pane) { return self.session.note = why; }
        // (what stands behind it was written to come after it, and waits too)
        let runs = self.session.runs();
        if Self::for_another(&q, runs) {
            return self.session.note = format!("{} was written for {} and is not sent to {runs} · {}", q.words, q.to, self.keys.hint("enter", "takes it back"));
        }
        if t.agent == "opencode" && (t.conversation.is_empty() || mux::tagged(&t.pane, "session") != t.conversation) {
            return self.session.note = format!("opencode does not say which thread it is in · {}", self.keys.hint("enter", "sends what waits"));
        }
        self.outgoing_new = self.session.target().conversation.is_empty();
        match drafts::unqueued(&self.draft_path(), &q, true) {
            Ok(sent) => self.outgoing = Some(sent),
            Err(e) => return self.session.note = format!("Queue not sent: {e}"),
        }
        self.session.queue.remove(0);
        if !self.keep_queue() {
            self.session.queue.insert(0, q);
            if let Some((draft, _)) = self.outgoing.take() { let _ = draft.delivered(); }
            return;
        }
        self.session.send_queued(q);
    }

    /// One from the queue was refused and is first there again, its draft let go of; or it stays a draft alone, where
    /// its agent ended first and it is offered already. In one place wherever Mallee is killed.
    fn back_in_queue(&mut self, back: &drafts::Queued) {
        if self.session.queue.first().is_none_or(|q| q.id != back.id) { return; }
        match self.outgoing.take_if(|(draft, _)| draft.id() == back.id) {
            Some((mut draft, _)) => if draft.mark(drafts::Kept::Unsent).is_ok() && self.keep_queue() { let _ = draft.delivered(); },
            None => {
                self.session.queue.remove(0);
                // it is known now that it never went
                if drafts::not_sent(&self.draft_path(), &back.id).is_ok_and(|yours| yours) {
                    let why = self.session.note.trim_end_matches("Kept, to send later.").trim_end();
                    self.session.note = format!("{why} {}", self.keys.hint("ctrl-z d", "recover private draft"));
                }
                self.keep_queue();
            }
        }
    }

    /// The words kept here, less those whose turn is seen.
    fn kept(&self) -> std::io::Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        for scope in std::iter::once(self.draft_path()).chain(self.left("terminal-drafts")) { paths.extend(drafts::available(&scope)?); }
        paths.retain(|path| drafts::kind(path) != drafts::Kept::Sent || !self.arrived(path));
        Ok(paths)
    }

    /// Whether a sent draft has its turn in the conversation: it is let go of then.
    fn arrived(&self, path: &Path) -> bool {
        let Ok((draft, input)) = drafts::read(&path.with_extension(""), path) else { return false };
        has_turn(&draft, &input, self.session.live.values().map(|t| &**t), None) && draft.delivered().is_ok()
    }

    fn load_draft(&mut self, path: &Path) {
        let scope = path.with_extension("");
        if scope != self.draft_path() && !self.left("terminal-drafts").contains(&scope) { return self.session.note = "Cannot recover draft: Thread changed".into(); }
        match drafts::read(&scope, path) {
            Ok((mut draft, input)) => {
                if drafts::kind(path) != drafts::Kept::Unsent && let Err(e) = draft.mark(drafts::Kept::Unsent) {
                    return self.session.note = format!("Cannot recover draft: {e}");
                }
                self.draft = Some(draft);
                self.input = input;
                self.session.note = if drafts::kind(path) == drafts::Kept::Sent { "Draft recovered · check Terminal before sending again" } else { "Draft recovered · review before sending" }.into();
            }
            Err(e) => self.session.note = format!("Cannot recover draft: {e}"),
        }
    }

    fn edited(&mut self) {
        if self.input.text.is_empty() && self.vim {
            self.vim = false;
            self.vim_ed.reset();
        }
        if self.session.note.starts_with("Send or clear your queue") || self.session.note.starts_with("Finish or clear the command") || self.session.note.starts_with("Cannot switch · ") || self.session.note.starts_with("No saved draft") || self.session.note.starts_with("Draft recovered") || self.session.note.starts_with("Draft kept") || self.session.note.ends_with("brings it back") || self.session.note.contains("recover private draft") { self.session.note.clear(); }
        self.menu_shut = false;
        self.sub_card = None;
        self.pick = 0;
        self.arrowed = false;
        self.quit_armed = None;
        self.check_next_for();
    }

    /// ⌃\ and ⌃Z o: the agent's own window takes mallee's pane, exactly as
    /// it draws itself; ⌃\ there swaps them back. tmux does it, so mallee
    /// keeps running behind and the agent is never drawn by anyone else.
    fn native_menu(&mut self, command: String) {
        // (a command typed into an agent's own box: one driven over its protocol has none, and is not moved for it)
        if mallee::wired::is(&self.session.pane()) {
            self.session.note = format!("{} has no screen for {command} · ⌃\\ opens it in its own terminal", self.session.agent);
        } else if self.session.starting.is_some() || self.session.pending.is_some() || self.session.first.is_some() {
            self.session.note = "Wait for delivery before opening agent commands".into();
        } else if self.session.disconnected() {
            self.session.note = "Reconnect the agent first".into();
        } else if self.session.home() {
            self.native_command = Some(command);
            self.session.start(None);
        } else {
            if !self.session.working() && self.session.state.asks.is_none()
                && let Err(e) = self.session.target().stage_command(&command) {
                self.session.note = e;
            }
            self.own_screen();
        }
    }

    fn own_screen(&mut self) {
        let agent = self.session.pane();
        if agent.is_empty() {
            return self.session.note = "no agent runs yet".into();
        }
        if mallee::wired::is(&agent) { return self.open_in_terminal(&agent); }
        self.screen_of(&agent);
    }

    /// The way back from that. The screen follows it (switching::follows).
    fn close_terminal(&mut self) {
        let pane = self.thread_pane().cloned();
        self.moves("Closing its terminal…", pane, |root, p, who| sub::to_protocol(root, p, who).map(|_| None));
    }

    /// One driven over its protocol has no screen: ⌃\ opens it in its own terminal, which it moves to.
    fn open_in_terminal(&mut self, pane: &str) {
        let pane = self.thread_pane().filter(|p| p.id == pane).cloned();
        self.moves("Opening its terminal…", pane, |root, p, who| sub::to_terminal(root, p, who).map(Some));
    }

    /// A move takes a start of the agent: said at once, and done beside the screen.
    fn moves(&mut self, says: &str, pane: Option<mux::Pane>, run: fn(&str, &mux::Pane, mallee::halt::Who) -> Result<Option<String>, String>) {
        let Some(pane) = pane else { return self.session.note = "no agent runs yet".into() };
        if std::mem::replace(&mut self.moving, true) { return; }
        self.session.note = says.into();
        let (tx, root, who) = (self.session.tx.clone(), self.checkout().to_string_lossy().into_owned(), mallee::halt::Who::Person(mallee::acts::now()));
        thread::spawn(move || drop(tx.send(Msg::Moved(pane.id.clone(), pane.name.clone(), run(&root, &pane, who)))));
    }

    /// ⌃\: the terminal its note offers, else the thread's own. No other way takes the offer: a button in a thread is its agent's.
    fn offered_screen(&mut self) {
        let at = self.offered_at.take();
        match (self.takes_offer(), at) {
            (Some(pane), Some((at, root))) => self.go_pane_at(&root, &at, &pane),
            (Some(pane), None) => self.screen_of(&pane),
            (None, _) => self.own_screen(),
        }
    }

    /// An agent's own terminal in mallee's place, by its pane.
    fn screen_of(&mut self, agent: &str) {
        if self.kept_out(agent, None) { return; }
        // one with no screen of its own is shown as its thread here
        if mallee::wired::is(agent) {
            match mux::all_panes().into_iter().find(|p| p.id == agent) {
                Some(p) => self.to_thread_of(&p.id, &p.agent, &p.name, &p.task, false),
                None => self.session.note = "The agent is no longer there".into(),
            }
            return;
        }
        if mux::through_hc() {
            // Herdr shows the agent's terminal in mallee's pane; its Terminal | mallee switch (or ⌘\\) brings mallee back
            let shown = Command::new("herdr-app").args(["do", "terminal.show", "--terminal", agent]).stdin(std::process::Stdio::null()).output();
            if !shown.is_ok_and(|o| o.status.success()) {
                self.session.note = format!("Herdr would not show it: hc attach {agent} does");
            }
            return;
        }
        self.show_terminal(agent);
    }

    fn show_terminal(&mut self, pane: &str) {
        match tmux::agent_screen(pane, false) {
            Ok(command) => self.foreground = Some(command),
            Err(e) => self.session.note = e,
        }
    }

    /// The review put away, if it is the kind asked for (the files browsed, or a review); else a new one.
    fn unpark(&mut self, browse: bool) -> review::Review {
        match self.parked.take() {
            // a picture or checklist an agent showed is no files browser
            Some(mut p) if p.root == self.checkout() && p.browse == browse && !matches!(p.slug.as_str(), "picture" | "checklist") => {
                p.refresh();
                p
            }
            other => {
                self.parked = other;
                if browse { review::Review::files(self.checkout().to_path_buf()) } else { review::Review::open(self.checkout().to_path_buf()) }
            }
        }
    }

    /// A review opened beside the agent, sliding in; with the keys, or leaving them with the agent.
    fn show_review(&mut self, mut r: review::Review, keys: bool) {
        self.close_right();
        r.agent = self.session.agent.clone();
        self.review = Some(r);
        self.on_agent = !keys;
        self.review_slide = Some((Instant::now(), true));
        if !keys { self.beside_thread(); }
        self.sync_review_tab();
        self.session.dirty = true;
    }

    /// The review that was closing is put away: the slide is over, or ⌃R didn't wait for it.
    fn slid_out(&mut self) {
        self.review_slide = None;
        self.parked = self.review.take();
        self.on_agent = false;
        self.reviews_rebase = true;
    }

    /// What the agent asked to be shown (mallee show): the review beside the thread moved to it, the keys
    /// left with you; what it is and why said in the note.
    fn watch_show(&mut self) {
        let pane = self.session.pane();
        // (shown once the page in its place has gone)
        if pane.is_empty() || self.page.is_some() {
            return;
        }
        let Some((what, why)) = show::take(&pane) else { return };
        // kept, to be stepped back to: the same thing again is not kept twice running
        if self.showed.last().is_none_or(|(w, _)| *w != what) {
            self.showed.push((what.clone(), why.clone()));
        }
        self.showed_at = self.showed.len() - 1;
        self.show_it(what, &why);
    }

    /// The one shown before (or after) the one in hand, of what agents showed, as it was shown.
    fn step_shown(&mut self, by: isize) {
        let Some(to) = self.showed_at.checked_add_signed(by).filter(|&i| i < self.showed.len()) else {
            return self.session.note = if self.showed.is_empty() { "nothing shown yet".into() } else if by < 0 { "the first one shown".into() } else { "the last one shown".into() };
        };
        self.showed_at = to;
        let (what, why) = self.showed[to].clone();
        self.show_it(what, &why);
        self.on_agent = false;
        self.session.note = format!("shown {} of {} · {}", to + 1, self.showed.len(), self.session.note);
    }

    /// What is asked to be shown, beside the thread, the keys left where they are; said in the note.
    fn show_it(&mut self, what: show::Show, why: &str) {
        let said = match what {
            show::Show::File(path, line) => {
                self.open_link_keys(view::Link::File(path.clone(), line), false);
                format!("{path}:{line}")
            }
            show::Show::Review(slug) => {
                self.open_link_keys(view::Link::Review(slug.clone()), false);
                slug
            }
            show::Show::Finding(id) => {
                let mut r = self.current_review();
                let done = r.show_finding(&id);
                self.show_review(r, false);
                if let Err(e) = done {
                    return self.session.note = format!("{} asked to show {id}: {e}", self.session.agent);
                }
                if id.starts_with('t') { id } else { format!("finding {id}") }
            }
            show::Show::Stop(n) => {
                let mut r = self.current_review();
                let done = r.show_stop(n.saturating_sub(1));
                self.show_review(r, false);
                if let Err(e) = done {
                    return self.session.note = format!("{} asked to show stop {n}: {e}", self.session.agent);
                }
                format!("stop {n} of the path")
            }
            show::Show::Checklist(file, title) => {
                let checks = show::checks(&std::fs::read_to_string(&file).unwrap_or_default());
                let r = review::Review::checklist(self.session.root.clone(), checks, &title);
                if let Some(old) = self.review.take().filter(|o| !matches!(o.slug.as_str(), "picture" | "checklist")) {
                    self.parked = Some(old);
                }
                self.show_review(r, false);
                title
            }
            show::Show::Picture(path, title) => {
                let r = review::Review::picture(self.session.root.clone(), &path, &title);
                if let Some(old) = self.review.take().filter(|o| !matches!(o.slug.as_str(), "picture" | "checklist")) {
                    self.parked = Some(old);
                }
                self.show_review(r, false);
                title
            }
            show::Show::Path => {
                let mut r = self.current_review();
                r.show_path();
                self.show_review(r, false);
                "the reading path".into()
            }
        };
        self.session.note = if why.is_empty() { format!("{} shows you {said}", self.session.agent) } else { format!("{} shows you {said}: {why}", self.session.agent) };
        self.session.dirty = true;
    }

    /// The review beside the thread, else the one put away, else this worktree's: for a finding or a stop.
    fn current_review(&mut self) -> review::Review {
        match self.review.take() {
            Some(r) if !r.browse => r,
            Some(files) => {
                self.parked = Some(files);
                self.last_review()
            }
            None => self.last_review(),
        }
    }

    /// The review put away, else the one last changed (an agent that writes a path and shows a stop of
    /// it means that one), else this worktree's.
    fn last_review(&mut self) -> review::Review {
        if self.parked.as_ref().is_some_and(|p| !p.browse && !matches!(p.slug.as_str(), "picture" | "checklist")) {
            return self.unpark(false);
        }
        // the newest of this worktree's (or a pull request's): another worktree's is theirs
        let mine = |p: &std::path::Path| std::fs::read_to_string(p).ok().and_then(|f| serde_json::from_str::<serde_json::Value>(&f).ok()).is_some_and(|v| ours(&v, &self.session.root));
        let newest = self.reviews_seen.as_ref().and_then(|(dir, _)| {
            std::fs::read_dir(dir).ok()?.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json") && mine(&e.path())).max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok()).and_then(|e| Some(e.path().file_stem()?.to_string_lossy().into_owned()))
        });
        match newest {
            Some(slug) => review::Review::kept(self.session.root.clone(), &slug),
            None => review::Review::open(self.session.root.clone()),
        }
    }

    /// Every second: a review an agent opened shows beside it, and the one open follows what is
    /// filed in it, as the review records change.
    fn watch_reviews(&mut self) {
        if self.page.is_some() || self.reviews_looked.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.reviews_looked = Instant::now();
        let dir = match &self.reviews_seen {
            Some((d, _)) => d.clone(),
            None => {
                let Some(git) = mallee_branches::common_dir(&self.session.root) else { return };
                git.join("mallee-review/reviews")
            }
        };
        let now: std::collections::HashMap<String, std::time::SystemTime> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                (p.extension()? == "json").then_some(())?;
                Some((p.file_stem()?.to_string_lossy().into_owned(), e.metadata().ok()?.modified().ok()?))
            })
            .collect();
        let learn = self.reviews_seen.is_none() || std::mem::take(&mut self.reviews_rebase);
        let before = self.reviews_seen.replace((dir.clone(), now.clone())).map(|(_, m)| m).unwrap_or_default();
        let mut changed: Vec<(&String, &std::time::SystemTime)> = now.iter().filter(|(k, t)| before.get(*k) != Some(*t)).collect();
        // the commit each changed one is opened at, read from its file
        let mut reopened = Vec::new();
        // reviews are shared by the repository's worktrees: one opened in another worktree is not this one's,
        // nor is a pull request's description kept beside them
        let mut theirs = std::collections::HashSet::new();
        // (what you did in another tab opens nothing here)
        let mut by_agent = std::collections::HashSet::new();
        for (slug, _) in &changed {
            let v = std::fs::read_to_string(dir.join(format!("{slug}.json"))).ok().and_then(|f| serde_json::from_str::<serde_json::Value>(&f).ok()).unwrap_or_default();
            if !ours(&v, &self.session.root) {
                theirs.insert((*slug).clone());
            }
            let at = v["agent_at"].as_str().unwrap_or_default();
            if self.review_agents.insert((*slug).clone(), at.into()).unwrap_or_default() != at { by_agent.insert((*slug).clone()); }
            let head = v["head"].as_str().map(String::from).unwrap_or_default();
            if let Some(was) = self.review_heads.insert((*slug).clone(), head.clone()) && was != head && !head.is_empty() && by_agent.contains(*slug) {
                reopened.push((*slug).clone());
            }
        }
        if learn {
            return;
        }
        changed.retain(|(k, _)| !theirs.contains(*k));
        changed.sort_by_key(|(_, t)| std::cmp::Reverse(**t));
        if changed.is_empty() { return; }
        let newest = changed.iter().map(|(k, _)| *k).find(|k| by_agent.contains(*k));
        let closing = matches!(self.review_slide, Some((_, false)));
        match self.review.as_mut() {
            Some(r) if !closing && changed.iter().any(|(k, _)| **k == r.slug) => r.load(),
            // another review opened while the agent has the keys: that one, then
            Some(r) if !closing && self.on_agent && !r.named => if let Some(newest) = newest {
                *r = review::Review::kept(self.session.root.clone(), newest);
                r.agent = self.session.agent.clone();
            },
            // put away, then opened again on a newer commit: asked for again, so it shows
            None if self.parked.as_ref().is_some_and(|p| reopened.contains(&p.slug)) => {
                if let Some(mut p) = self.parked.take() {
                    p.load();
                    self.session.note = format!("{} opened the review again · {}", self.session.agent, self.keys.hint("ctrl-alt-l", "go to review"));
                    self.show_review(p, false);
                }
            }
            // put away: it follows what is filed in it, out of sight, until ⌃R
            None if self.parked.as_ref().is_some_and(|p| changed.iter().any(|(k, _)| **k == p.slug)) => {
                if let Some(p) = self.parked.as_mut() {
                    p.load();
                }
                self.session.note = format!("Review changed · {}", self.keys.hint("ctrl-r", "open review"));
            }
            None => if let Some(newest) = newest {
                let r = review::Review::kept(self.session.root.clone(), newest);
                self.session.note = format!("{} opened a review · {}", self.session.agent, self.keys.hint("ctrl-alt-l", "go to review"));
                self.parked = None;
                self.show_review(r, false);
            } else {
                self.session.note = format!("Review changed · {}", self.keys.hint("ctrl-r", "open review"));
            },
            _ => {}
        }
        self.session.dirty = true;
    }

    /// The review's open findings (or these), as an agent is told to fix them, sent to the agent.
    fn fix_findings(&mut self, ids: &[&str]) -> bool {
        // the review in hand, which need not be the current one (/review opens the working tree's first)
        let slug = self.review.as_ref().map(|r| r.slug.clone()).filter(|s| !s.is_empty());
        let reviews = mallee_review::Reviews::at(&self.session.root);
        let reviews = slug.as_deref().map_or(reviews.clone(), |s| reviews.on(s));
        match reviews.fix(ids) {
            Ok(said) if !said.is_empty() => self.tell(&said),
            Ok(_) => {
                self.session.note = "review: nothing open to fix".into();
                false
            }
            // the words name it already ("nothing here is an agent's to fix")
            Err(e) => {
                self.session.note = format!("review: {e}");
                false
            }
        }
    }

    fn leader_key(&mut self, c: char) {
        self.leader = false;
        // what is done to the thread is not done behind a page
        if !matches!(c, 'b' | 'e' | 'f' | 'i' | 'j' | 'k' | ':' | '?') && !self.leave_page() { return; }
        if !matches!(c, 'i' | 'k' | 'v' | 'b' | 'c' | 'y') { self.close_right(); }
        match c {
            'r' if self.session.disconnected() && self.session.starting.is_none() => {
                if let Some(c) = self.session.conv.clone() {
                    self.session.take_up(head(c, &[]), false);
                } else {
                    self.session.note = "No transcript yet · choose a thread with /resume".into();
                }
            }
            'd' if self.overlay == Overlay::None => self.recover_draft(),
            'j' => {
                let mut menu = JobMenu::default();
                menu.refresh(self.checkout());
                self.jobs = Some(menu);
            }
            // your own buttons (tui.toml), in their order
            '1'..='9' if !self.session.home() => self.custom(c as usize - '1' as usize),
            'u' => self.popup(""),
            'k' => self.open_in_browser(),
            'c' => self.toggle_canvas(),
            'x' => if !self.dash { self.toggle_dash(); },
            'g' => self.open_subs(),
            '$' => self.terminal(None),
            '/' => self.native_menu("/".into()),
            'y' => self.tool(Hit::TurnStats),
            '%' => { self.open_page(&pages::Kind::Usage); }
            '!' => self.open_halt(),
            ':' => self.open_palette(),
            's' => self.open_stack(),
            'v' => self.tool(Hit::Control('r')),
            'p' => self.pending_projects = Some(projects::Start::Projects),
            'w' => self.pending_projects = Some(projects::Start::Trees(self.sidebar_checkout())),
            'n' if self.overlay == Overlay::None => self.open_new_wt(),
            'a' | 'm' => self.open_ribbon(),
            'o' => self.own_screen(),
            'l' => {
                self.pick = 0;
                self.open_filter(Overlay::Timeline);
            }
            'q' => self.take_back(),
            'b' => self.toggle_left(),
            'e' => self.focus_left(),
            'i' => self.toggle_right(),
            'f' => self.focus_tree(),
            't' => { self.unfold_tools = !self.unfold_tools; self.session.dirty = true; }
            'h' => { self.unfold_thought = !self.unfold_thought; self.session.dirty = true; }
            ',' => self.open_layout(),
            '?' => self.help = Some(Help::default()),
            _ => {}
        }
    }

    /// Reading the conversation as vim does, from its last line.
    fn enter_nav(&mut self) {
        self.nav = Some(nav::Nav::at_end(self.shown.len()));
        self.session.note.clear();
        self.session.dirty = true;
        self.follow_nav();
    }

    /// The key of the fold or action on a line of the thread (they are in the lines' order).
    fn fold_at(&self, line: usize) -> Option<&str> {
        let i = self.folds.partition_point(|(row, _)| *row < line);
        self.folds.get(i).filter(|(row, _)| *row == line).map(|(_, key)| key.as_str())
    }

    /// The key of a line's end (`⏎ send` on a choice), where it has one of its own.
    pub fn fold_end(&self, line: usize) -> Option<&str> {
        let i = self.folds.partition_point(|(row, _)| *row <= line).checked_sub(2)?;
        (self.folds[i].0 == line && self.folds[i + 1].0 == line).then(|| self.folds[i + 1].1.as_str())
    }

    /// The sub a Send button is for, and whether it sends a plain no.
    pub fn sends(&self, key: &str) -> Option<(String, bool)> {
        let (rest, n) = key.strip_prefix("send|")?.rsplit_once('|')?;
        let (pane, asked) = rest.rsplit_once('|')?;
        let (p, tab) = self.running_subs().into_iter().find(|(p, _)| p.id == pane)?;
        let no = tab.and_then(|t| t.question).is_some_and(|q| q.key().to_string() == asked && n.parse::<u64>().is_ok_and(|n| !sub::grants(&q.asks, n)));
        Some((p.name, no))
    }

    /// A line of a sub's card is drawn at this row.
    pub fn card_drawn(&self, key: &str, y: u16) {
        let Some(at) = card_line(key) else { return };
        self.card_seen.borrow_mut().insert(at.into());
        let mut rows = self.card_rows.borrow_mut();
        let row = rows.entry(at.into()).or_insert((y, Some(Instant::now())));
        if row.0 != y { *row = (y, Some(Instant::now())); }
    }

    /// A sub's card has the keys and did nothing with the last one: why is said also while the agent works.
    pub fn refused_card(&self) -> bool {
        let note = &self.session.note;
        self.sub_card.as_ref().is_some_and(|(pane, _)| !pane.is_empty() || note == CARD_GONE) && !note.is_empty() && !note.starts_with("Answered ") && !note.starts_with("Sending to ")
    }

    /// Tab: the keys to the card of the next sub up that asks in the thread, after the topmost one back to the message box.
    fn next_card(&mut self) -> bool {
        // no room for its choices on a canvas: Tab goes to where they are
        if let Some(pane) = self.folds.iter().find_map(|(_, k)| k.strip_prefix("fit|"))
            && let Some(i) = self.session.tabs.iter().position(|t| t.pane == pane) {
            self.to_tab(i);
            return true;
        }
        let mut cards: Vec<(String, u64)> = self.folds.iter().filter_map(|(_, k)| {
            let mut of = k.strip_prefix("pick|")?.split('|');
            Some((of.next()?.into(), of.next()?.parse().ok()?))
        }).collect();
        cards.dedup();
        // the lowest first: that is the one in view, whose words say Tab
        cards.reverse();
        // on a canvas only one is drawn: the others are the ones that wait behind it
        if self.canvas_on() { cards = self.asked_order.borrow().clone(); }
        let i = self.sub_card.as_ref().and_then(|on| cards.iter().position(|c| c.0 == on.0)).map_or(0, |i| i + 1);
        let (next, any) = (cards.get(i).cloned(), !cards.is_empty());
        // (its question gone, the card keeps them as its words say: till Esc)
        if !any { return self.sub_card.is_some(); }
        self.sub_card = None;
        if let Some((pane, asked)) = next {
            self.scroll = self.card_scroll(&pane);
            self.to_card(&pane, asked);
        } else { self.scroll = 0; }
        self.session.dirty = true;
        any
    }

    /// How far up a sub's card stands: 0 where the end of the thread shows it, else the row under it is the last shown.
    fn card_scroll(&self, pane: &str) -> usize {
        let start = format!("pick|{pane}|");
        let Some(card) = self.folds.iter().find(|(_, k)| k.starts_with(&start)).and_then(|(row, _)| subs::card_at(&self.shown, *row)) else { return 0 };
        // (in Canvas the draft stands under it, and may cover it)
        if self.inline_rows == 0 && subs::last_card(&self.shown).is_some_and(|last| last == card) { return 0; }
        let rows = |lines: std::ops::Range<usize>| lines.map(|i| self.height(i, self.reading) as usize).sum::<usize>();
        // (the row under it, for a new layout keeps the page by its last line's words: the card's own change as it gets the keys,
        // and another card's foot has the ones it had)
        let end = self.shown.len();
        let under = self.inline_rows + rows(card.end..end);
        if under + rows(card.clone()) <= self.body_rows as usize { 0 } else { self.inline_rows + rows((card.end + 1).min(end)..end) }
    }

    /// The keys to a sub's card, for this question, by Tab or a click. Vim's keys would take what the card says it takes, and Enter
    /// send the draft.
    fn to_card(&mut self, pane: &str, asked: u64) {
        self.sub_card = Some((pane.into(), asked));
        if self.vim { self.vim = false; self.vim_ed.reset(); }
    }

    /// A key while a sub's card has them: arrows and numbers choose, Enter sends what was chosen in this very question and
    /// never the sub's own mark. By the question's keys, not its rows: those move while the agent works.
    fn card_key(&mut self, key: KeyCode) -> bool {
        let Some((pane, seen)) = self.sub_card.clone() else { return false };
        self.session.dirty = true;
        // the thread's own question went while the message box was written in: only Enter is held (and the Esc its note asks for)
        if pane.is_empty() && seen == 1 && key != KeyCode::Enter && !(key == KeyCode::Esc && self.session.note == CARD_GONE) {
            self.sub_card = None;
            if self.session.note == CARD_GONE { self.session.note.clear(); }
            return false;
        }
        // (the keys a thread's own question has)
        let action = self.keys.questions.action(key);
        // a letter is the message box's again, and what goes over the whole page keeps the keys where they are. No other key gives
        // them back unseen (→, End, a number with no choice): the next Enter would send the draft
        let letter = matches!(key, KeyCode::Char(c) if !c.is_ascii_digit()) && !matches!(action, Some(KeyCode::Up | KeyCode::Down | KeyCode::Enter | KeyCode::Esc));
        let passes = matches!(key, KeyCode::PageUp | KeyCode::PageDown | KeyCode::F(_));
        let of = format!("pick|{pane}|");
        let choices: Vec<(u64, u64)> = self.folds.iter().filter_map(|(_, k)| k.strip_prefix(&of)?.split_once('|'))
            .filter_map(|(asked, n)| Some((asked.parse().ok()?, n.parse().ok()?))).collect();
        let Some(&(asked, _)) = choices.first() else {
            // meant for a question that is gone: not for the message box, nor to stop the agent. However many come (Enter
            // held or pressed again would send the draft there): Esc, a click or a letter gives the keys back
            if action.unwrap_or(key) == KeyCode::Esc {
                self.sub_card = None;
                if self.canvas_on() { self.scroll = 0; }
                self.session.note.clear();
                return true;
            }
            if letter {
                self.sub_card = None;
                if self.session.note == CARD_GONE { self.session.note.clear(); }
            } else if !passes { self.session.note = CARD_GONE.into(); }
            return !letter && !passes;
        };
        // pressed for the question before, maybe in the same words: this one is looked at first
        if asked != seen && (key == KeyCode::Enter || matches!(key, KeyCode::Char('0'..='9')) || matches!(action, Some(KeyCode::Enter | KeyCode::Up | KeyCode::Down))) {
            self.sub_card = Some((pane, asked));
            self.session.note = ASKS_ANEW.into();
            return true;
        }
        let last = choices.iter().map(|c| c.1).max().unwrap_or(1);
        let mine = self.sub_answer.get(&pane).filter(|(of, _)| *of == asked).map(|(_, n)| *n);
        let n = match action.unwrap_or(key) {
            // (the sub's own mark isn't shown, nor counted from: the first ↓ is the first choice, the first ↑ the last)
            KeyCode::Up => mine.map_or(last, |n| n.saturating_sub(1).max(1)),
            KeyCode::Down => mine.map_or(1, |n| (n + 1).min(last)),
            // another key sends here: this one is not the message box's all the same
            KeyCode::Enter if action.is_none() => return true,
            KeyCode::Enter => {
                let Some(n) = mine else {
                    self.session.note = CHOOSE.into();
                    return true;
                };
                if self.sending_choice.contains(&pane) { return true; }
                // what stands at the end of the very choice made, never another's
                let row = self.folds.iter().find(|(_, k)| *k == format!("pick|{pane}|{asked}|{n}")).map(|(row, _)| *row);
                let Some(key) = row.and_then(|row| self.fold_end(row)).map(|k| self.drawn_key(k)) else {
                    // chosen in the same moment, it isn't drawn yet
                    self.session.note = "Enter again sends it.".into();
                    return true;
                };
                // (sent, or its thread not opened, the card keeps the keys: a second Enter isn't the draft's)
                self.open_row(&key);
                return true;
            }
            KeyCode::Esc => {
                self.sub_card = None;
                // (in Canvas the draft that enter sends now is at the end of the page)
                if self.canvas_on() { self.scroll = 0; }
                // ("Enter again sends it" isn't so any more: enter is the message box's)
                self.session.note.clear();
                return true;
            }
            KeyCode::Char(c) if let Some(n) = c.to_digit(10).map(u64::from).filter(|n| (1..=last).contains(n)) => n,
            _ if letter => { self.sub_card = None; return false; }
            _ => return !passes,
        };
        self.session.note.clear();
        self.open_row(&format!("pick|{pane}|{asked}|{n}"));
        true
    }

    /// A key can reach a row that was laid out but did not make it onto the screen.
    fn card_moved(&self, key: &str) -> bool {
        card_line(key).is_some_and(|line| !self.card_seen.borrow().contains(line)
            || self.card_rows.borrow().get(line).is_none_or(|(_, at)| at.is_some_and(|at| at.elapsed() < CLOSED)))
    }

    /// A line's key as the line was drawn: a Send button drawn as one that opens the sub's thread does that.
    fn drawn_key(&self, key: &str) -> String {
        match key.strip_prefix("send|").and_then(|rest| rest.rsplitn(3, '|').nth(2)) {
            Some(pane) if !self.sub_sends.borrow().contains(key) => format!("tab|{pane}"),
            _ => key.into(),
        }
    }

    /// What a line of the thread does, by its key: a fold opens or closes; a sub's line goes into it,
    /// answers it, or puts words about it in the message box.
    fn open_row(&mut self, key: &str) {
        self.session.dirty = true;
        match key.split_once('|') {
            Some(("remark", at)) if self.uses_frame() => {
                if let Some((line, file)) = at.split_once('|') && let Ok(line) = line.parse() {
                    self.show_comment(file, line);
                }
            }
            Some(("sub", id)) => self.sub_open = Some(id.into()),
            Some(("tab" | "fit", pane)) => if let Some(i) = self.session.tabs.iter().position(|t| t.pane == pane) { self.to_tab(i) },
            Some(("stage", words)) => {
                if !self.input.text.trim().is_empty() { return self.session.note = "Send or clear your draft first".into(); }
                self.input.set(words.to_owned());
                self.session.note = "Not sent yet: enter sends it".into();
            }
            Some((kind @ ("pick" | "send"), rest)) => if let Some((pane, n)) = rest.rsplit_once('|') && let Ok(n) = n.parse()
                && let Some((pane, asked)) = pane.rsplit_once('|') && let Ok(asked) = asked.parse() {
                if self.card_moved(key) {
                    // A later Enter is for this card, never the choice before a refused pick.
                    if kind == "pick" { self.sub_answer.remove(pane); }
                    self.to_card(pane, asked);
                    return self.session.note = CARD_MOVED.into();
                }
                if kind == "pick" {
                    self.sub_answer.insert(pane.into(), (asked, n));
                    // Send is new even where one stood before.
                    self.card_rows.borrow_mut().remove(&format!("send|{pane}|{asked}"));
                    self.to_card(pane, asked);
                    if CARD_REFUSED.contains(&self.session.note.as_str()) { self.session.note.clear(); }
                    self.sub_changed.remove(pane);
                } else if self.sub_answer.get(pane) == Some(&(asked, n)) {
                    self.answer_sub(pane, asked, n);
                } else {
                    // Send may still be drawn for the previous choice.
                    self.to_card(pane, asked);
                    self.session.note = CLICK_FIRST.into();
                }
            },
            _ => if !self.opened_folds.remove(key) { self.opened_folds.insert(key.into()); },
        }
    }

    /// An option of the question a sub asks (`asked`, its key), sent to the sub itself as `mallee sub answer` does.
    fn answer_sub(&mut self, pane: &str, asked: u64, n: u64) {
        if self.stood_still() { return self.session.note = STOOD.into(); }
        let now = self.running_subs().into_iter().find(|(p, _)| p.id == pane).and_then(|(p, t)| Some((p, t?.question?)));
        self.sub_changed.insert(pane.into(), asked);
        let Some((p, question)) = now.filter(|(_, q)| q.key() == asked) else {
            return self.session.note = subs::CHANGED.into();
        };
        if !self.sending_choice.insert(p.id.clone()) { return; }
        self.session.note = format!("Sending to {}…", p.name);
        let tx = self.session.tx.clone();
        thread::spawn(move || {
            let ticks = question.asks.ticked.clone();
            let sent = sub::answer_shown(&p, &question, ticks, asks::Reply::Choices(vec![n])).map(|()| format!("Answered {}", p.name));
            let _ = tx.send(Msg::InboxAnswered(p.id, sent));
        });
    }

    fn nav_key(&mut self, key: KeyEvent) {
        // looking for words: in the whole thread, not only its laid-out end
        let searching = self.nav.as_ref().is_some_and(|n| n.finding.is_some()) && key.code == KeyCode::Enter
            || self.nav.as_ref().is_some_and(|n| n.finding.is_none() && !n.found.is_empty()) && matches!(key.code, KeyCode::Char('n' | 'N'));
        if searching {
            let gained = self.laid_deeper(true);
            if let Some(n) = self.nav.as_mut() { n.at += gained; }
        }
        let lines = view::plain(&self.shown);
        let page = self.body_rows.max(4) as usize;
        let Some(mut n) = self.nav.take() else { return };
        n.at = n.at.min(lines.len().saturating_sub(1));
        // ↵ or o on a fold (thinking, tool calls): opens it in place, or closes it again
        let fold = self.fold_at(n.at).map(|k| self.drawn_key(k));
        if n.anchor.is_none() && n.finding.is_none() && matches!(key.code, KeyCode::Enter | KeyCode::Char('o')) && let Some(f) = fold {
            // a subagent's card: its thread, in place of this one
            if f.starts_with("sub|") {
                self.open_row(&f);
                (self.shown, self.folds) = view::lines(self);
                self.nav = Some(nav::Nav::at_end(self.shown.len()));
                return self.follow_nav();
            }
            self.open_row(&f);
            // gone into a sub, or words put in the message box: reading is over
            if f.starts_with("tab|") || f.starts_with("fit|") || f.starts_with("stage|") { return; }
            (self.shown, self.folds) = view::lines(self);
            self.nav = Some(n);
            return self.follow_nav();
        }
        // esc in a subagent's thread: back to the one that sent it, its card in hand
        if key.code == KeyCode::Esc && n.anchor.is_none() && n.finding.is_none() && let Some(id) = self.sub_open.take() {
            (self.shown, self.folds) = view::lines(self);
            let card = self.folds.iter().find(|(_, k)| *k == format!("sub|{id}")).map(|(r, _)| *r);
            let mut back = nav::Nav::at_end(self.shown.len());
            if let Some(r) = card {
                back.at = r;
            }
            self.nav = Some(back);
            return self.follow_nav();
        }
        // ↵ on a line with a link (a file, a review): it, opened beside the thread
        if n.anchor.is_none() && n.finding.is_none() && key.code == KeyCode::Enter
            && let Some(l) = view::link_in(&lines[n.at.min(lines.len().saturating_sub(1))])
        {
            self.nav = Some(n);
            return self.open_link(l);
        }
        // tab, ⇧tab: the next fold, the one before (a tool call, thinking, a subagent's card), for ↵ to open
        if n.anchor.is_none() && n.finding.is_none() && matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            let rows: Vec<usize> = self.folds.iter().map(|(r, _)| *r).collect();
            if let Some(r) = nav::next_fold(&rows, n.at, key.code == KeyCode::Tab) {
                n.at = r;
            }
            self.nav = Some(n);
            return self.follow_nav();
        }
        match n.key(key, &lines, page) {
            nav::Did::Leave => {
                self.session.dirty = true;
                return self.session.note.clear();
            }
            nav::Did::Copy(text, count) => {
                self.session.note = match nav::copy(&nav::clean(&text)) {
                    Ok(()) => format!("copied {count} line{}", if count == 1 { "" } else { "s" }),
                    Err(e) => format!("could not copy: {e}"),
                }
            }
            // not in what is read of a long one: looked for in the rest of its transcript (Msg::Sought)
            nav::Did::NotFound(q) if self.session.search_earlier(&q) => self.session.note = format!("looking for {q} earlier in the thread…"),
            nav::Did::NotFound(q) => self.session.note = format!("{q} is not in the thread"),
            // the lines go into the card, quoted, for what you say of them; the agent answers in the thread
            nav::Did::Comment(text) => {
                let quoted: Vec<String> = nav::clean(&text).lines().map(|l| format!("> {l}")).collect();
                self.input.set(format!("{}\n\n", quoted.join("\n")));
                return self.session.note = "say what of it; enter sends it to the agent".into();
            }
            // a fact made of them, to say in one sentence before enter keeps it
            nav::Did::Remember(text) => {
                self.input.set(format!("/memory {}", readers::one_line(&nav::clean(&text))));
                return self.session.note = "say it as one sentence; enter keeps it for every agent here".into();
            }
            nav::Did::Nothing => {}
        }
        // read up to the first line laid out: more of the thread above it, the line in hand kept
        if n.at == 0 {
            n.at += self.laid_deeper(false);
        }
        self.nav = Some(n);
        self.follow_nav();
    }

    /// A link in the thread opened: a file in the browser at its line, a review as it stands.
    fn thread_links(&mut self) {
        let mut links = Vec::new();
        for line in view::plain(&self.shown).iter().rev() {
            for word in line.split_whitespace() {
                if let Some(link) = view::link(word) {
                    let label = match &link {
                        view::Link::File(path, n) => format!("{path}:{n}"),
                        view::Link::Review(slug) => slug.clone(),
                    };
                    if !links.iter().any(|(_, l)| *l == link) { links.push((label, link)); }
                }
            }
        }
        if links.is_empty() {
            let files = self.unpark(true);
            self.show_review(files, true);
        } else {
            self.links = Some(links);
            self.pick = 0;
            self.open_filter(Overlay::Palette);
        }
    }

    fn open_link(&mut self, l: view::Link) {
        self.open_link_keys(l, true)
    }

    /// A link opened beside the thread, the keys given to it or left where they are.
    fn open_link_keys(&mut self, l: view::Link, keys: bool) {
        match l {
            view::Link::File(path, line) => {
                let mut r = self.unpark(true);
                if !r.go_to(&path, line) {
                    self.parked = Some(r);
                    return self.session.note = format!("{path} is not among the files here");
                }
                self.show_review(r, keys);
            }
            view::Link::Review(slug) => {
                // a review as a whole: its overview first
                let mut r = review::Review::kept(self.session.root.clone(), &slug);
                r.home = true;
                self.show_review(r, keys);
            }
        }
    }

    /// The conversation's line drawn on a row of the screen.
    /// How many rows line `i` of the conversation wraps to at `width`, measured once.
    fn height(&self, i: usize, width: u16) -> u16 {
        let mut h = self.heights.borrow_mut();
        if h.0 != width || h.1.len() != self.shown.len() {
            *h = (width, vec![0; self.shown.len()]);
        }
        if h.1[i] == 0 {
            h.1[i] = view::rows(&self.shown[i], width);
        }
        h.1[i]
    }

    /// The conversation scrolled so the line in hand shows.
    fn follow_nav(&mut self) {
        let Some(at) = self.nav.as_ref().map(|n| n.at.min(self.shown.len().saturating_sub(1))) else { return };
        if self.shown.is_empty() {
            return;
        }
        let after = self.inline_rows + (at + 1..self.shown.len()).map(|i| self.height(i, self.reading) as usize).sum::<usize>();
        let mine = self.height(at, self.reading) as usize;
        let body = self.body_rows.max(1) as usize;
        if after < self.scroll {
            self.scroll = after;
        } else if after + mine > self.scroll + body {
            self.scroll = (after + mine).saturating_sub(body);
        }
    }

    /// The card's words in vim's normal mode (mallee::vim: motions, operators, text objects, visual
    /// mode, counts, undo): moved about, changed, typed into again; ⏎ sends.
    fn vim_key(&mut self, key: KeyEvent) {
        use mallee::vim::{Did, Mode};
        let k = match key.code {
            KeyCode::Enter if key.modifiers.is_empty() => {
                self.vim = false;
                self.vim_ed.reset();
                return self.submit();
            }
            KeyCode::Esc => {
                // a command half typed, or visual mode, dropped; else normal mode stays
                self.vim_ed.pending.clear();
                self.vim_ed.mode = Mode::Normal;
                return;
            }
            KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => "ctrl-r".to_string(),
            KeyCode::Char(c) if (key.modifiers - KeyModifiers::SHIFT).is_empty() => c.to_string(),
            KeyCode::Left | KeyCode::Backspace => "h".into(),
            KeyCode::Right => "l".into(),
            KeyCode::Up => "k".into(),
            KeyCode::Down => "j".into(),
            KeyCode::Home => "0".into(),
            KeyCode::End => "$".into(),
            KeyCode::Delete => "x".into(),
            _ => return,
        };
        // the engine counts in bytes, the card in characters
        let mut at = self.input.text.char_indices().nth(self.input.at).map_or(self.input.text.len(), |(i, _)| i);
        let mut text = std::mem::take(&mut self.input.text);
        let did = self.vim_ed.key(&mut text, &mut at, &k);
        self.input.at = text[..at].chars().count();
        self.input.text = text;
        match did {
            Did::Insert => self.vim = false,
            Did::Yanked(words) => {
                if let Err(e) = nav::copy(&words) {
                    self.session.note = e;
                }
            }
            _ => {}
        }
        if self.input.text.is_empty() {
            self.vim = false;
        }
        if !self.vim {
            self.vim_ed.reset();
        }
        self.edited();
    }

    fn open_new_wt(&mut self) {
        let selected = self.sidebar_checkout();
        let source = selected.as_deref().map(Path::new).unwrap_or_else(|| self.checkout());
        let ctx = match mallee::branch::new_worktree_context(source) {
            Ok(ctx) => ctx,
            Err(e) => return self.session.note = e,
        };
        let from_i = ctx.current_from.filter(|_| selected.is_some() || self.opened_in.is_some()).unwrap_or(0);
        let mut w = NewWt {
            root: ctx.root, checkout: ctx.checkout,
            names: ctx.names, from: ctx.from, from_i, ..Default::default()
        };
        w.on.push("Local".into());
        w.on.extend(threads::machines().into_iter().map(|(name, _)| name));
        w.with.push("Mallee".into());
        w.with.extend(self.session.agents.iter().filter(|a| a.installed).map(|a| a.name.clone()));
        w.with.push("shell".into());

        self.new_wt = w;
        self.overlay = Overlay::NewWorktree;
    }

    fn new_wt_key(&mut self, key: KeyEvent) {
        let w = &mut self.new_wt;
        if w.busy {
            if (key.modifiers - KeyModifiers::SHIFT).is_empty() { w.first.field_key(key.code); }
            return;
        }
        w.error.clear();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if key.code == KeyCode::Esc || (ctrl && key.code == KeyCode::Char('c')) {
            self.overlay = Overlay::None;
            let w = std::mem::take(&mut self.new_wt);
            return self.keep_words(&w.first.text);
        }
        if ctrl {
            if let Some(field) = w.field() {
                match key.code {
                    KeyCode::Char('u') => field.clear(),
                    KeyCode::Char('w') => field.kill_word(),
                    _ => {}
                }
            }
            return;
        }
        match key.code {
            KeyCode::Up | KeyCode::BackTab => w.row = (w.row + w.rows() - 1) % w.rows(),
            KeyCode::Down | KeyCode::Tab => w.row = (w.row + 1) % w.rows(),
            KeyCode::Left | KeyCode::Right if (1..=3).contains(&w.row) => {
                let (i, n, first) = match w.row {
                    1 => (&mut w.from_i, w.from.len(), 0),
                    2 => (&mut w.on_i, w.on.len(), 0),
                    _ => (&mut w.with_i, w.with.len(), usize::from(w.on_i > 0)),
                };
                *i = if key.code == KeyCode::Right {
                    if *i + 1 == n { first } else { *i + 1 }
                } else if *i == first { n - 1 } else { *i - 1 };
                if w.on_i > 0 && w.with_i == 0 { w.with_i = w.with.len() - 1; }
            }
            KeyCode::Enter => self.make_wt(),
            KeyCode::Char(' ') if w.row == 0 => w.branch.insert("-"),
            code if !key.modifiers.contains(KeyModifiers::ALT) => {
                if let Some(field) = w.field() { field.field_key(code); }
            }
            _ => {}
        }
    }

    fn make_wt(&mut self) {
        if ratatui::crossterm::terminal::size().is_ok_and(|(width, height)| !NewWt::fits(width, height)) {
            return;
        }
        let w = &mut self.new_wt;
        let branch = w.branch.text.trim().to_string();
        if branch.is_empty() {
            w.row = 0;
            return w.error = "Enter a branch name".into();
        }
        let spec = mallee::branch::WorktreeSpec {
            checkout: w.checkout.clone(),
            branch,
            from: (w.from_i > 0).then(|| w.from[w.from_i].clone()),
            prefix: (!w.names.prefix.is_empty()).then(|| w.names.prefix.clone()),
            machine: (w.on_i > 0).then(|| w.on[w.on_i].clone()),
            with: (w.with_i > 0).then(|| w.with[w.with_i].clone()),
            say: if w.with_i > 0 {
                let task = if w.shell() { &w.command } else { &w.task };
                task.text.trim().to_string()
            } else {
                String::new()
            },
        };
        w.busy = true;
        let tx = self.session.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Msg::Worktree(alone::create_worktree(&spec)));
        });
    }

    /// The thread here carried to a machine (mallee::carry): its branch's commits,
    /// its work not committed and its conversation, to the same branch's worktree there (made where there is
    /// none); taken up there by the agent, with mallee beside it, and this terminal taken there. Here it
    /// stays as it was.
    fn carry_to(&mut self, m: String) {
        let Some(c) = self.session.conv.clone() else { return self.session.note = "no thread to carry yet".into() };
        let root = self.session.root.clone();
        let tx = self.session.tx.clone();
        self.session.note = format!("carrying it to {m}…");
        thread::spawn(move || {
            let done = (|| -> Result<String, String> {
                let repo = mallee_branches::Repo::open(&root)?;
                let here = repo.here(&root)?;
                let from = here.path.to_string_lossy().into_owned();
                let branch = here.branch.clone().unwrap_or_default();
                let name = repo.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut spots: Vec<mallee::carry::Spot> = repo.worktrees()?.into_iter().map(|w| mallee::carry::Spot { path: w.path.to_string_lossy().into_owned(), branch: w.branch.unwrap_or_default(), main: w.main }).collect();
                let there = alone::machines(&repo.root.to_string_lossy()).into_iter().find(|x| x.name == m).ok_or(format!("{m} is not a machine mallee reaches"))?;
                if there.answers != Some(true) {
                    return Err(format!("{m}: {}", if there.detail.is_empty() { "does not answer" } else { &there.detail }));
                }
                spots.extend(there.worktrees.iter().map(|w| mallee::carry::Spot { path: mallee::remote::place(&m, &w.path), branch: w.branch.clone(), main: w.main }));
                let (place, conv) = mallee::carry::carry(&spots, &name, &c, &from, Some(&m))?;
                // the agent there takes it up in the worktree's session, mallee beside it joins it
                let run = |program: &str, args: &[&str]| -> Result<String, String> {
                    let o = mallee::remote::command(&place, program, args).stdin(std::process::Stdio::null()).output().map_err(|e| e.to_string())?;
                    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).into_owned()) } else { Err(format!("{m}: {}", String::from_utf8_lossy(&o.stderr).trim())) }
                };
                run("mallee", &["thread", "resume", &conv.id])?;
                let dir = mallee::remote::split(&place).1.to_string();
                let session = tmux::session(&dir);
                let _ = run("tmux", &["new-window", "-t", &format!("={session}"), "-n", "mallee", &format!("mallee {}", conv.agent)]);
                // its name there: as listed, or the one carrying made it with
                let wt = there.worktrees.iter().find(|w| w.path == dir).map_or_else(|| alone::worktree_name(&branch), |w| w.name.clone());
                Ok(format!("{wt}@{m}"))
            })();
            let _ = tx.send(match done {
                Ok(to) => Msg::Made(to),
                Err(e) => Msg::Failed(e),
            });
        });
    }

    /// Attach a new local session on the server that actually owns it.
    fn go_made(&mut self, path: &str) {
        let to = tmux::session(path);
        let command = tmux::attach_command(&to);
        // zsh expands an unquoted =session as an executable path.
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
        let line = format!("exec tmux {}", mallee_machines::run::shell_join(&args));
        if let Ok(host) = std::env::var("TMUX") {
            if let Ok(socket) = std::env::var("MALLEE_MUX_TMUX_SOCKET")
                && !socket.is_empty() && host.split(',').next() != Some(&socket)
            {
                return self.host(&["new-window", "-n", &to, "-c", path, &format!("unset TMUX; {line}")], &[]);
            }
            return self.host(&["switch-client", "-t", &format!("={to}")], &[]);
        }
        match herdr::in_tab(&line, &to) {
            Some(Ok(_)) => {}
            Some(Err(e)) => self.session.note = format!("Created, but could not open {to}: {e}"),
            None => self.foreground = Some(command),
        };
    }

    /// A shell in this worktree beside mallee: a tmux pane at its right, or (outside tmux) a Herdr tab.
    fn terminal(&mut self, tool: Option<&str>) {
        let root = self.checkout().to_string_lossy().into_owned();
        if let Err(e) = mux::folder(&root) { return self.session.note = e; }
        let pane = std::env::var("TMUX_PANE").unwrap_or_default();
        if !pane.is_empty() {
            let mut args = vec!["split-window", "-t", &pane, "-h", "-l", "45%", "-c", &root];
            args.extend(tool);
            self.host(&args, &[]);
            self.host_panes.borrow_mut().0 = None;
            return;
        }
        self.session.note = {
            let command = tool.unwrap_or("\"${SHELL:-sh}\" -l");
            match herdr::in_tab(&format!("cd {} && exec {command}", tmux::quote(&root)), tool.unwrap_or("shell")) {
                Some(Ok(_)) => String::new(),
                Some(Err(e)) => format!("no shell: {e}"),
                None => {
                    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
                    let mut cmd = Command::new(tool.unwrap_or(&shell));
                    cmd.current_dir(&root);
                    self.foreground = Some(cmd);
                    String::new()
                }
            }
        };
    }

    /// What a new pane beside mallee holds (Overlay::Split): a shell here, the agent's own screen, or Review
    /// (mallee's own, at its right: it is not a program to put in a pane).
    fn split(&mut self, right: bool, pick: usize) {
        let root = self.checkout().to_string_lossy().into_owned();
        let agents = self.ribbon_agents();
        let argv: Vec<String> = match pick.checked_sub(agents.len()) {
            // an agent: a mallee of its own beside this one, on a new thread with it
            None => {
                if let Err(e) = mux::folder(&root) { return self.session.note = e; }
                let me = mallee::executable().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "mallee".into());
                vec![me, agents[pick].clone(), "--new".into()]
            }
            Some(0) => {
                if let Err(e) = mux::folder(&root) { return self.session.note = e; }
                vec![]
            }
            Some(1) if self.kept_out(&self.session.pane(), None) => return,
            Some(1) => {
                let cmd = match tmux::agent_screen(&self.session.pane(), true) {
                    Ok(cmd) => cmd,
                    Err(e) => return self.session.note = e,
                };
                let args: Vec<_> = cmd.get_args().map(|arg| arg.to_string_lossy()).collect();
                vec!["sh".into(), "-c".into(), format!("unset TMUX TMUX_PANE; exec tmux {}", mallee_machines::run::shell_join(&args))]
            }
            _ => {
                let r = self.unpark(false);
                return self.show_review(r, true);
            }
        };
        let flag = if right { "-h" } else { "-v" };
        let mut t: Vec<&str> = vec!["split-window", flag, "-c", &root];
        t.extend(argv.iter().map(String::as_str));
        let json = serde_json::to_string(&argv).unwrap_or_default();
        let mut h = vec!["pane.split", "--direction", if right { "right" } else { "down" }];
        if !argv.is_empty() {
            h.extend(["--argv", &json]);
        }
        self.host(&t, &h);
    }

    /// One thing done to the panes mallee is among: by tmux when mallee is in tmux, else by Herdr (`herdr-app do`),
    /// else said not to be anyone's here. The host's own tmux, not the one mallee keeps its agents in.
    fn host(&mut self, tmux_args: &[&str], herdr: &[&str]) {
        let run = |cmd: &str, args: &[&str]| match Command::new(cmd).args(args).stdin(std::process::Stdio::null()).output() {
            Ok(o) if o.status.success() => String::new(),
            Ok(o) => String::from_utf8_lossy(&o.stderr).trim().to_string(),
            Err(e) => format!("{cmd}: {e}"),
        };
        self.session.note = if std::env::var_os("TMUX").is_some() && !tmux_args.is_empty() {
            run("tmux", tmux_args)
        } else if std::env::var_os("HC_TERMINAL_ID").is_some() && !herdr.is_empty() {
            run("herdr-app", &[&["do"], herdr].concat())
        } else {
            "panes are tmux's or Herdr's: mallee is in neither here".into()
        };
    }

    /// The keys to the pane beside mallee that way: tmux's, or Herdr's.
    fn host_go(&mut self, way: &str) {
        let flag = match way { "left" => "-L", "right" => "-R", "up" => "-U", _ => "-D" };
        if std::env::var_os("TMUX").is_none() && herdr::go(way) {
            return;
        }
        self.host(&["select-pane", flag], &[]);
    }

    /// The other panes of the tmux window mallee is in: each its id, and what runs there in which folder.
    /// ponytail: tmux's only; Herdr's panes when mallee in Herdr misses them.
    fn host_panes(&self) -> Vec<(String, String)> {
        let mut kept = self.host_panes.borrow_mut();
        // a pane beside it opened or closed moves the focus or changes the size; what runs in one may
        // change with neither
        let turn = mallee::attention::turn();
        if kept.0.is_some_and(|(t, at)| at == turn && (!mallee::attention::on() || t.elapsed() < Duration::from_secs(30))) {
            return kept.1.clone();
        }
        let me = std::env::var("TMUX_PANE").unwrap_or_default();
        let list = if me.is_empty() {
            vec![]
        } else {
            Command::new("tmux")
                .args(["list-panes", "-t", &me, "-F", "#{pane_id}\t#{pane_current_command}\t#{pane_current_path}"])
                .stdin(std::process::Stdio::null())
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default()
                .lines()
                .filter_map(|l| {
                    let mut f = l.split('\t');
                    let (id, cmd, dir) = (f.next()?, f.next()?, f.next()?);
                    (id != me).then(|| (id.to_string(), format!("{cmd} · {}", dir.rsplit('/').next().unwrap_or(dir))))
                })
                .collect()
        };
        *kept = (Some((Instant::now(), turn)), list.clone());
        list
    }

    fn toggle_left(&mut self) {
        (self.sidebar.menu, self.sidebar.pick) = (None, None);
        if self.left_at.is_some() || view::left_open(self, self.cols) {
            self.left = false;
            self.left_at = None;
            self.session.dirty = true;
        } else {
            self.focus_left();
        }
    }

    /// This terminal on an agent's pane on another machine (`mallee go`), mallee back after.
    fn go_pane(&mut self, target: &str, pane: &str) {
        self.go_pane_at(&self.checkout().to_owned(), target, pane);
    }

    fn go_pane_at(&mut self, root: &Path, target: &str, pane: &str) {
        if self.kept_out(pane, Some((target, root))) { return; }
        let mut cmd = Command::new(mallee::executable().unwrap_or_else(|_| "mallee".into()));
        cmd.current_dir(root).args(["go", target, "--pane", pane]);
        self.foreground = Some(cmd);
    }

    /// A popup opened by name: over mallee in tmux, else in mallee's screen until it exits.
    fn popup(&mut self, name: &str) {
        if self.uses_frame() { return self.frame_popup(name); }
        let all = popups::list(self.checkout());
        if name.is_empty() {
            self.left_at = None;
            self.pick = 0;
            self.popup_choices = all;
            return self.open_filter(Overlay::Palette);
        }
        if let Some(p) = all.iter().find(|p| p.name == name) {
            self.launch_popup(p);
        } else {
            self.session.note = format!("No popup {name} · /popup to browse");
        }
    }

    fn launch_popup(&mut self, p: &popups::Popup) {
        if self.uses_frame() { return self.frame_popup(&p.name); }
        match popups::open(p, self.checkout(), &self.session.agent) {
            Ok(Some(command)) => self.foreground = Some(command),
            Ok(None) => {}
            Err(e) => self.session.note = e,
        }
    }

    fn read_stack(&mut self) -> Result<(), String> {
        self.stack = mallee::stack::layers(self.checkout())?;
        // Use the actual checkout immediately, even if the command failed or restored another branch.
        if self.opened_in.is_none() && let Some(here) = self.stack.iter().find(|l| l.current) {
            self.session.branch.clone_from(&here.branch);
        }
        Ok(())
    }

    fn open_stack(&mut self) {
        match self.read_stack() {
            Ok(()) => {
                self.pick = self.stack.iter().position(|l| l.current).unwrap_or(0);
                self.stack_out = None;
                self.stack_pr.clear();
                if self.overlay != Overlay::Stack {
                    let _ = self.refresh_projects.send(());
                    self.session.note.clear();
                    self.stack_naming = None;
                    self.left_at = None;
                    self.open_filter(Overlay::Stack);
                }
            }
            Err(e) => {
                if self.overlay == Overlay::Stack { self.close_filter(); }
                self.session.note = e;
            }
        }
    }

    /// `mallee stack <args>` in this worktree; what it did said, the stack read again where it is open.
    fn stack_do(&mut self, args: &[String]) {
        self.session.note = match mallee::stack::run_in(self.checkout(), args) {
            Ok(said) => said.lines().last().unwrap_or_default().to_string(),
            Err(e) => e,
        };
        let _ = self.refresh_projects.send(());
        if self.overlay == Overlay::Stack {
            let note = std::mem::take(&mut self.session.note);
            self.open_stack();
            self.session.note = note;
        } else {
            let _ = self.read_stack();
        }
        self.session.dirty = true;
    }

    /// ⌃K, and wherever else something is looked for: the panel, over a page, a file or a diff too.
    fn open_palette(&mut self) {
        if self.overlay != Overlay::None || self.dash || self.mid_comment() { return; }
        self.open_ribbon();
    }

    /// What is typed found among all but the models: the commands whose names have every word, then the conversations here.
    pub fn palette(&self) -> Vec<Go> {
        let q = self.input.text.to_lowercase();
        let fits = |s: &str| mallee::fits(&q, s);
        let popup_fits = |p: &popups::Popup| fits(&format!("Popups {} {}", p.name, p.hint()));
        if !self.popup_choices.is_empty() {
            return self.popup_choices.iter().filter(|p| popup_fits(p)).cloned().map(Go::Popup).collect();
        }
        if !self.draft_choices.is_empty() {
            return self.draft_choices.iter().filter(|(label, _)| fits(label)).map(|(label, path)| Go::Draft(label.clone(), path.clone())).collect();
        }
        if let Some(links) = &self.links {
            return links.iter().filter(|(label, _)| fits(label)).map(|(label, link)| Go::Link(label.clone(), link.clone())).collect();
        }
        let mut rows: Vec<Go> = COMMANDS.iter().filter(|(n, k)| fits(&format!("{n} {k} {} {}", self.keys.shown(k), old_words(n)))).map(|(n, k)| Go::Do(n, k)).collect();
        self.tab_choices(&mut rows, fits);
        rows.extend(self.layout.buttons.iter().enumerate().filter(|(_, b)| fits(&b.label)).map(|(i, b)| Go::Button(b.label.clone(), i)));
        rows.extend(popups::list(self.checkout()).into_iter().filter(popup_fits).map(Go::Popup));
        if !q.trim().is_empty() {
            if let Some(m) = &self.world {
                for w in m.worktrees.iter().filter(|w| !w.path.contains("/.claude/worktrees/")) {
                    let place = w.label.as_deref().unwrap_or(&w.name);
                    let label = format!("Worktree · {place}  {}", w.branch);
                    if fits(&format!("switch {label} {}", w.name)) {
                        rows.push(Go::Worktree(label, w.path.clone()));
                    }
                }
            }
            rows.extend(self.ribbon_agents().into_iter().filter(|a| fits(&format!("switch agent {a}"))).map(Go::Agent));
        }
        // a thread under way: on to each machine mallee reaches
        if self.session.conv.as_ref().is_some_and(|c| mallee::carry::can(c.agent)) {
            rows.extend(self.reach.iter().filter(|m| fits(&format!("continue on {m} carry"))).map(|m| Go::Carry(m.clone())));
        }
        rows.extend(self.session.heads.iter().filter(|h| !self.archived.contains(&h.id) && fits(&format!("{} {} {} {}", h.asked, h.said, h.agent, h.worktree))).take(30).map(|h| Go::Thread(h.id.clone())));
        if q.trim().chars().count() >= 2 {
            rows.extend(self.found_notes.iter().map(|(l, f)| Go::Note(l.clone(), f.clone())));
            let shown: Vec<String> = rows.iter().filter_map(|r| if let Go::Thread(id) = r { Some(id.clone()) } else { None }).collect();
            rows.extend(self.found.iter().filter(|(_, _, id)| !shown.iter().any(|s| id.trim_start_matches("ses_").starts_with(s.trim_start_matches("ses_")))).map(|(l, cwd, id)| Go::Found(l.clone(), cwd.clone(), id.clone())));
            rows.extend(mallee::memory::listed_in(self.checkout()).into_iter().filter(|(_, f)| fits(&f.fact)).map(|(_, f)| Go::Fact(format!("Memory · {}", f.fact), f.from)));
            self.file_choices(&mut rows, fits);
        }
        for name in &self.reach {
            if fits(&format!("connect machine context {name}")) {
                rows.push(Go::Connect(name.clone()));
            }
        }
        let local_rows = rows.len();
        for (i, remote) in self.machine_threads.iter().enumerate() {
            for (action, here) in [("Open", false), ("Continue here", true)] {
                let label = format!("{action} {}", remote.label());
                let title = label.to_lowercase();
                if q.split_whitespace().all(|w| title.contains(w) || remote.search.contains(w)) {
                    rows.push(Go::Machine(label, i, here));
                    if rows.len() >= local_rows + 60 { return rows; }
                }
            }
        }
        rows
    }

    /// One of the rows found done: the panel put away first, so what the command opens is in its place.
    fn go(&mut self, row: Go) {
        if self.overlay == Overlay::Ribbon && !self.sidebar.switching.is_empty() {
            let Go::Model(agent, model) = row else { return };
            let selected = std::mem::take(&mut self.sidebar.switching);
            self.close_filter();
            self.session.note = format!("Switching {} agents…", selected.len());
            let tx = self.session.tx.clone();
            std::thread::spawn(move || {
                let results = selected.into_iter().map(|(_, p)| {
                    let who = if p.name.is_empty() { sub::id_of(&p.id) } else { p.name.clone() };
                    format!("{who}: {}", sub::switch_selected(&p, &agent, &model))
                }).collect::<Vec<_>>();
                let _ = tx.send(Msg::ModelsChanged(results.join(" · ")));
            });
            return;
        }
        self.close_filter();
        self.pick = 0;
        // (these are beside a page or over it; anything else is of the thread, or takes its place)
        let beside = matches!(row, Go::Do("Toggle sidebar" | "Focus sidebar" | "Focus worktree / show all" | "Show one worktree" | "Jobs and servers"
            | "Keyboard shortcuts" | "Right sidebar · Files, Changes, Review, Notes", _));
        let tab = self.page.is_some() && self.tabs.strip.active != 0;
        if !beside && !self.leave_page() { return; }
        // the thread itself, not a tab that was behind the page
        if !beside && tab { self.select_tab(0); }
        match row {
            Go::Does(what) => self.ribbon_do(what),
            Go::Model(agent, model) => {
                let effort = self.ribbon_effort.take();
                if !self.session.home() {
                    self.session.note = if agent == self.session.agent { format!("switching {agent}'s model…") } else { format!("handing over to {agent}…") };
                }
                // (by name: the list can come anew before it is taken)
                self.later = Some(Box::new(move |app: &mut App| {
                    if !app.ribbon_agents().contains(&agent) || !app.session.models_of(&agent).contains(&model) {
                        return app.session.note = format!("{} isn't offered any more. Nothing was changed.", if model.is_empty() { &agent } else { &model });
                    }
                    app.ribbon_to(&agent, &model);
                    app.ribbon_effort = effort;
                    app.take_ribbon();
                }));
            }
            Go::Worktree(_, path) => {
                let Some(_) = self.world.as_ref().and_then(|m| m.here(&path)) else {
                    return self.session.note = "This worktree is no longer available".into();
                };
                self.switch_checkout(path.into());
            }
            Go::Agent(agent) => {
                self.open_ribbon();
                self.ribbon_to(&agent, "");
            }
            Go::Draft(_, path) => self.load_draft(&path),
            Go::Link(_, link) => self.open_link(link),
            Go::Connect(name) => {
                let tx = self.session.tx.clone();
                let root = self.session.root.clone();
                self.session.note = format!("Reading context from {name}…");
                let key = self.keys.shown("ctrl-k");
                thread::spawn(move || {
                    let note = mallee::context::connect(&root, &name)
                        .map(|_| format!("Linked {name} · {key} then @{name} for threads"))
                        .unwrap_or_else(|e| e);
                    let _ = tx.send(Msg::Failed(note));
                });
            }
            Go::Machine(_, i, here) => {
                let Some(remote) = self.machine_threads.get(i) else { return };
                if here {
                    let cursor = self.input.at;
                    self.input.at = 0;
                    self.input.insert(&format!("Context from {} (files have not been copied):\n{}\n\n", remote.label(), remote.thread.recent));
                    self.input.at += cursor;
                    self.session.note = "Review this draft and add your task before sending".into();
                    self.edited();
                } else {
                    let Ok(exe) = mallee::executable() else { return self.session.note = "Cannot locate Mallee".into() };
                    let args = ["context", "open", &remote.name, &remote.thread.key];
                    if std::env::var_os("TMUX").is_some() {
                        let dir = self.checkout().to_string_lossy().into_owned();
                        let line = format!("{} {} || sleep 5", tmux::quote(&exe.to_string_lossy()), mallee_machines::run::shell_join(&args));
                        self.host(&["new-window", "-c", &dir, &line], &[]);
                    } else {
                        let mut cmd = Command::new(exe);
                        cmd.args(args);
                        self.foreground = Some(cmd);
                    }
                }
            }
            Go::Carry(m) => self.carry_to(m),
            Go::Button(_, i) => self.custom(i),
            Go::Popup(p) => self.launch_popup(&p),
            Go::Thread(id) => self.take_up(&id, false),
            Go::Found(_, cwd, id) if let Some(h) = self.session.heads.iter().find(|h| Path::new(&cwd) == self.session.root
                && id.trim_start_matches("ses_").starts_with(h.id.trim_start_matches("ses_"))) => self.take_up(&h.id.clone(), false),
            Go::Found(_, cwd, id) => self.open_checkout(cwd.into(), Some(id)),
            Go::Fact(fact, from) if from.is_empty() => self.session.note = fact,
            Go::Fact(_, from) => self.take_up(&from, false),
            Go::File(path) => self.show_tab(tabs::Tab::File(path)),
            Go::Note(_, file) => self.open_note(file),
            Go::Shared(_, tab) => self.open_shared(tab),
            Go::Document(_, tab) => {
                let shell = matches!(tab, tabs::Tab::Terminal(_));
                self.show_tab(tab);
                if shell { self.term_act(terminals::Act::Attach); }
            }
            Go::Do(name, _) => match name {
                "Threads here" => self.open_filter(Overlay::Timeline),
                "Popups" => self.popup(""),
                "Open in the browser" => self.open_in_browser(),
                "Close mallee in the browser" => self.stop_browser(),
                "Agent commands" => self.leader_key('/'),
                "Reconnect" => self.leader_key('r'),
                "koala · runs your agents everywhere" => self.koala_agent(),
                "Show the plan" if self.session.plan().is_some() => {
                    self.plan_closed = None;
                    self.plan_scroll.set(0);
                }
                "Show the plan" => self.session.note = "No plan waiting to start in this thread".into(),
                "Read the thread" if !self.shown.is_empty() => self.enter_nav(),
                "Read the thread" => self.session.note = "nothing to read yet".into(),
                "Switch agent and model" => self.open_ribbon(),
                "Mode" => self.open_modes(),
                "Review changes" => {
                    let r = self.unpark(false);
                    self.show_review(r, true);
                }
                "Stack" => self.open_stack(),
                "Projects and worktrees" => self.leader_key('p'),
                "Open folder" => self.pending_projects = Some(projects::Start::Folder),
                "Switch worktree" => self.leader_key('w'),
                "New worktree" => self.open_new_wt(),
                "Toggle sidebar" => self.toggle_left(),
                "Focus sidebar" => self.focus_left(),
                "Focus worktree / show all" => self.focus_tree(),
                "Show one worktree" => self.open_picker(None),
                "Jobs and servers" => self.leader_key('j'),
                "Keyboard shortcuts" => self.leader_key('?'),
                keys::SETTINGS => self.open_layout(),
                "Agent hooks" => self.help = Some(Help::hooks()),
                "Split right: a pane beside" | "Split down: a pane under" => self.overlay = Overlay::Split(name.starts_with("Split right")),
                "Terminal" => self.terminal(None),
                "Recover private draft" => self.recover_draft(),
                "Inbox · agents needing attention" => if !self.dash { self.toggle_dash(); },
                "Usage" => { self.open_page(&pages::Kind::Usage); }
                "New thread" => self.left_do(sidebar::Row::new(sidebar::Item::New, name)),
                "Notes" => self.left_do(sidebar::Row::new(sidebar::Item::Notes, name)),
                "Designs" => self.left_do(sidebar::Row::new(sidebar::Item::Designs, name)),
                "Machines" => self.left_do(sidebar::Row::new(sidebar::Item::Machines, name)),
                "Team threads · experimental" => { self.open_page(&pages::Kind::Team); }
                "Links and bookmarked files" => self.thread_links(),
                "Right sidebar · Files, Changes, Review, Notes" => self.toggle_right(),
                "Agents, board, memory" => self.open_subs(),
                "Stop the turn, the agent or the thread" => self.open_stop(),
                "Stop all agents" => self.open_halt(),
                "Places on every machine" => self.open_places(),
                "The agent's own screen" => self.own_screen(),
                "Close its terminal, drive it over its protocol" => self.close_terminal(),
                SPLIT_TERMINAL => self.tool(Hit::Terminal),
                "Fork this thread" => self.session.fork_thread(),
                "Recap the thread" => self.recap_thread(),
                "Memory" => {
                    self.open_filter(Overlay::Memory);
                    self.session.suggest_facts();
                }
                "Switch Chat / Canvas" => self.toggle_canvas(),
                "Toggle turn stats · time, tokens and cost" => self.tool(Hit::TurnStats),
                "Show or fold tool calls" => self.unfold_tools = !self.unfold_tools,
                "Show or fold thinking" => self.unfold_thought = !self.unfold_thought,
                "Paste an image" => self.paste_image(),
                "Archived threads" => {
                    self.show_archived = true;
                    self.open_filter(Overlay::Timeline);
                }
                "Edit keys…" => self.session.note = key_cli::edit(),
                "Quit" => self.quit = true,
                _ => {}
            },
        }
        self.session.dirty = true;
    }

    /// The choices the agent's last reply ends on (mallee::offered), while it waits on you: ⌥1… says one.
    pub fn offered(&self) -> Vec<String> {
        if self.session.working() || self.dash {
            return vec![];
        }
        self.session.live.values().map(|t| &**t).rev().find(|t| t.kind != "thought").filter(|t| t.kind == "said").map_or(vec![], |t| mallee::offered::offered(&t.text))
    }

    /// What vim's visual mode has chosen in the card, in characters.
    pub fn vim_chosen(&self) -> Option<std::ops::Range<usize>> {
        let t = &self.input.text;
        let at = t.char_indices().nth(self.input.at).map_or(t.len(), |(i, _)| i);
        let r = self.vim_ed.chosen(t, at).filter(|_| self.vim)?;
        Some(t[..r.start].chars().count()..t[..r.end].chars().count())
    }

    /// alt ↑: the last thing queued comes back into the field.
    fn take_back(&mut self) {
        if let Some(last) = self.session.queue.len().checked_sub(1) { self.unqueue(last); }
        else if self.switch_shown().is_some_and(|s| s.at != mallee::switching::At::Going) { self.switch_back(); }
        else if let Some(i) = self.queued.iter().rposition(|q| q.telling != Telling::Now) {
            self.take_next_back(i);
        } else if let Some(q) = self.queued.last() {
            self.session.note = format!("{} is being told now", q.target);
        }
    }

    /// One that waits, in the field instead. What was written there is kept as a draft of its own.
    fn unqueue(&mut self, i: usize) -> bool {
        let written = !self.input.text.trim().is_empty() || !self.input.images.is_empty();
        if written && self.input.text.trim_start().starts_with('/') {
            self.session.note = "Finish or clear the command first".into();
            return false;
        }
        let (scope, q) = (self.draft_path(), self.session.queue[i].clone());
        // a command is kept nowhere, as when it is typed
        let kept = drafts::checkpoint(&mut self.draft, &scope, &self.input)
            .and_then(|()| if q.words.trim_start().starts_with('/') { Ok(None) } else { drafts::unqueued(&scope, &q, false).map(|(d, _)| Some(d)) });
        match kept {
            Ok(draft) => self.draft = draft,
            Err(e) => {
                self.session.note = format!("Still queued · draft not saved: {e}");
                return false;
            }
        }
        self.session.queue.remove(i);
        self.input.clear();
        self.input.set(q.words);
        self.edited();
        self.keep_queue();
        if written { self.session.note = format!("Draft kept · {}", self.keys.hint("ctrl-z d", "recover private draft")); }
        true
    }

    /// Keys while the timeline or the ribbon is open.
    fn overlay_key(&mut self, key: KeyEvent) {
        // only what stands on the screen is reached
        if self.overlay == Overlay::Ribbon {
            let away = key.code == KeyCode::Esc || matches!(key.code, KeyCode::Char('p' | 'k')) && key.modifiers.contains(KeyModifiers::CONTROL);
            match self.panel_shows.get() {
                view::PanelShows::Nothing if !away => return,
                view::PanelShows::Choice if matches!(self.ribbon_row, Row::Does(_)) => self.ribbon_row = Row::Model,
                _ => {}
            }
        }
        match (self.overlay, key.code) {
            (Overlay::Modes | Overlay::Places | Overlay::Split(_) | Overlay::Subs | Overlay::NewWorktree, KeyCode::Esc) => self.overlay = Overlay::None,
            (Overlay::Stack, KeyCode::Esc) if !self.stack_pr.is_empty() => {
                self.stack_pr.clear();
                self.pick = self.stack.iter().position(|l| l.current).unwrap_or(0);
                self.session.note.clear();
            }
            (Overlay::Stack, KeyCode::Esc) if self.stack_naming.is_some() => {
                self.stack_naming = None;
                self.input.clear();
            }
            (_, KeyCode::Esc) => self.close_filter(),
            (Overlay::Timeline, KeyCode::Char(c @ ('p' | 'a' | 'x' | 'h'))) if key.modifiers.contains(KeyModifiers::ALT) => self.set_apart(c),
            (Overlay::Split(_), KeyCode::Up | KeyCode::Left | KeyCode::Char('k' | 'h')) => self.pick = self.pick.checked_sub(1).unwrap_or(self.ribbon_agents().len() + 2),
            (Overlay::Split(_), KeyCode::Down | KeyCode::Right | KeyCode::Char('j' | 'l')) => self.pick = (self.pick + 1) % (self.ribbon_agents().len() + 3),
            (Overlay::Split(right), KeyCode::Enter) => {
                self.overlay = Overlay::None;
                self.split(right, self.pick);
            }
            (Overlay::Palette, KeyCode::Up) => self.pick = self.pick.checked_sub(1).unwrap_or(self.palette().len().saturating_sub(1)),
            (Overlay::Palette, KeyCode::Down | KeyCode::Tab) => self.pick = (self.pick + 1) % self.palette().len().max(1),
            (Overlay::Palette, KeyCode::Enter) => {
                if let Some(row) = self.palette().get(self.pick).cloned() {
                    self.open_choice(row, key.modifiers);
                }
            }
            (Overlay::Palette, KeyCode::Char('k')) if key.modifiers.contains(KeyModifiers::CONTROL) => self.close_filter(),
            (Overlay::Ribbon, KeyCode::Char('p' | 'k')) if key.modifiers.contains(KeyModifiers::CONTROL) => self.close_filter(),
            (Overlay::Palette | Overlay::Ribbon, k @ (KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End)) if !self.input.text.is_empty() => self.input.field_key(k),
            (Overlay::Ribbon, KeyCode::Char('u')) if self.layout.new_layout && self.input.text.is_empty() && key.modifiers.is_empty() => {
                self.close_filter();
                self.show_usage();
            }
            (Overlay::Palette | Overlay::Ribbon, k @ (KeyCode::Backspace | KeyCode::Delete | KeyCode::Char(_))) => {
                match k {
                    KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => self.input.clear(),
                    KeyCode::Char('w') if key.modifiers.contains(KeyModifiers::CONTROL) => self.input.kill_word(),
                    _ if (key.modifiers - KeyModifiers::SHIFT).is_empty() => self.input.field_key(k),
                    _ => return,
                }
                self.filter_changed();
            }
            (Overlay::Stack, KeyCode::Enter) if self.stack_naming.is_some() => {
                let name = self.input.text.trim().to_string();
                if name.is_empty() { return; }
                self.input.clear();
                // i (or ⌥⏎): under the layers on this one, not beside them
                let mut args = vec!["new".to_string(), name];
                if self.stack_naming == Some(true) || key.modifiers.contains(KeyModifiers::ALT) {
                    args.push("--insert".into());
                }
                self.stack_naming = None;
                self.stack_do(&args);
            }
            (Overlay::Stack, k) if self.stack_naming.is_some() => match k {
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => self.input.clear(),
                _ if (key.modifiers - KeyModifiers::SHIFT).is_empty() => self.input.field_key(k),
                _ => {}
            },
            (Overlay::Stack, KeyCode::Up | KeyCode::Down | KeyCode::Home | KeyCode::End | KeyCode::PageUp | KeyCode::PageDown) => {
                let last = if self.stack_pr.is_empty() { self.stack.len() } else { self.stack_pr.len() }.saturating_sub(1);
                let page = self.stack_page.get().max(1);
                self.pick = match key.code {
                    KeyCode::Up => self.pick.saturating_sub(1),
                    KeyCode::Down => (self.pick + 1).min(last),
                    KeyCode::PageUp => self.pick.saturating_sub(page),
                    KeyCode::PageDown => (self.pick + page).min(last),
                    KeyCode::Home => 0,
                    _ => last,
                };
                self.stack_out = None;
                if self.stack_pr.is_empty() { self.session.note.clear(); }
            }
            (Overlay::Stack, _) if !self.stack_pr.is_empty() => {}
            (Overlay::Stack, KeyCode::Char('r')) if key.modifiers == KeyModifiers::ALT => self.stack_do(&["restack".into()]),
            (Overlay::Stack, KeyCode::Char(_)) if !key.modifiers.is_empty() => {}
            (Overlay::Stack, KeyCode::Char('n' | 'i')) => {
                self.pick = self.stack.iter().position(|l| l.current).unwrap_or(0);
                self.stack_naming = Some(key.code == KeyCode::Char('i'));
                self.stack_out = None;
                self.session.note.clear();
            }
            (Overlay::Stack, KeyCode::Char('r')) => self.stack_do(&["restack".into()]),
            (Overlay::Stack, KeyCode::Char('p')) => {
                // A displayed fork can include siblings outside the checked-out branch's PR series.
                self.stack_out = None;
                self.stack_pr = match mallee::stack::run_in(self.checkout(), &["pr".into()]) {
                    Ok(lines) => lines.lines().map(String::from).collect(),
                    Err(e) => return self.session.note = e,
                };
                self.session.note = if self.stack_pr.is_empty() {
                    "No layer to open a PR for".into()
                } else {
                    self.pick = 0;
                    match crate::compose::copy(&self.stack_pr.join("\n")) {
                        Ok(()) => "Copied PR commands · run in order after pushing".into(),
                        Err(e) => format!("Could not copy · {e}"),
                    }
                };
            }
            (Overlay::Stack, KeyCode::Char('v' | 'x') | KeyCode::Enter) => {
                let c = if let KeyCode::Char(c) = key.code { c } else { '\n' };
                let Some(l) = self.stack.get(self.pick).cloned() else { return };
                match c {
                    // the layer reviewed against the one under it
                    'v' if l.parent != l.branch && !l.parent.is_empty() => {
                        self.close_filter();
                        let r = review::Review::opening(self.checkout().to_path_buf(), mallee_review::Open::Range(format!("{}..{}", l.parent, l.branch)));
                        self.show_review(r, true);
                    }
                    'v' => self.session.note = format!("{} is the base: pick a layer on it", l.branch),
                    'x' if l.parent == l.branch || l.parent.is_empty() => self.session.note = "The base stays".into(),
                    'x' if self.stack_out.as_deref() == Some(l.branch.as_str()) => {
                        self.stack_out = None;
                        self.stack_do(&["forget".into(), l.branch.clone()]);
                    }
                    'x' => {
                        self.session.note = format!("x again removes {} from the stack. The branch stays.", l.branch);
                        self.stack_out = Some(l.branch.clone());
                    }
                    _ if l.current => {}
                    _ => {
                        let b = l.branch.clone();
                        if l.worktree.is_some() {
                            let tree = self.world.as_ref().and_then(|m| m.worktrees.iter().find(|w| w.branch == b)).cloned();
                            let Some(w) = tree else {
                                return self.session.note = "Checkout changed · reopen the stack".into();
                            };
                            self.close_filter();
                            self.switch_checkout(w.path.into());
                        } else {
                            self.stack_do(&["go".into(), b]);
                        }
                    }
                }
            }
            (Overlay::Timeline, KeyCode::Up) => self.pick = self.pick.saturating_sub(1),
            (Overlay::Timeline, KeyCode::Down) => self.pick = (self.pick + 1).min(self.timeline().len().saturating_sub(1)),
            (Overlay::Timeline, KeyCode::Enter | KeyCode::Tab) => {
                let Some(id) = self.timeline().get(self.pick).map(|h| h.id.clone()) else { return };
                let mine = key.code == KeyCode::Tab;
                self.session.note = if mine { format!("handing it to {}…", self.session.agent) } else { "taking it up…".into() };
                self.later = Some(Box::new(move |app: &mut App| app.take_up(&id, mine)));
            }
            (Overlay::Memory, KeyCode::Up) => self.pick = self.pick.saturating_sub(1),
            (Overlay::Memory, KeyCode::Down) => self.pick = self.pick.saturating_add(1).min(memory::listed_in(self.checkout()).len().saturating_sub(1)),
            (Overlay::Memory, KeyCode::Enter) => {
                let typed = self.input.text.trim().to_string();
                let dir = self.checkout().to_path_buf();
                if typed.is_empty() {
                    // the picked fact's thread: the conversations list, on it (⏎ there takes it up)
                    let from = memory::listed_in(&dir).get(self.pick).map(|(_, f)| f.from.clone()).unwrap_or_default();
                    if from.is_empty() {
                        self.session.note = "this fact names no thread".into();
                    } else {
                        self.input.set(from);
                        self.pick = 0;
                        self.session.said_in.clear();
                        self.overlay = Overlay::Timeline;
                    }
                } else {
                    self.session.keep_fact_in(&dir, &typed, "");
                    self.input.clear();
                }
            }
            (Overlay::Memory, KeyCode::Delete) => {
                let (dir, drawn) = {
                    let d = self.memory_drawn.borrow();
                    (d.0.clone(), d.1.get(self.pick).cloned())
                };
                if let Some((global, f)) = drawn {
                    // (refused, the cursor stays: on another fact the next Delete would take that one)
                    self.session.note = match memory::rm_fact_in(&dir, global, &f) {
                        Ok(f) => {
                            self.pick = self.pick.saturating_sub(1);
                            format!("taken out: {}", f.fact)
                        }
                        Err(e) => e,
                    };
                }
            }
            // ⌃A: the first suggestion kept, with the thread it came from
            (Overlay::Memory, KeyCode::Char('a')) if key.modifiers.contains(KeyModifiers::CONTROL) => {
                let dir = self.checkout().to_path_buf();
                if let Some((from, Some(facts))) = self.session.suggested.as_mut().filter(|(_, f)| f.as_ref().is_some_and(|f| !f.is_empty())) {
                    let (from, fact) = (from.clone(), facts.remove(0));
                    self.session.keep_fact_in(&dir, &fact, &from);
                }
            }
            (Overlay::Memory, KeyCode::Backspace) => self.input.back(),
            (Overlay::Memory, KeyCode::Char(c)) if !key.modifiers.contains(KeyModifiers::CONTROL) => self.input.insert(&c.to_string()),
            (Overlay::Timeline, KeyCode::Backspace) => {
                self.input.back();
                self.filter_changed();
            }
            (Overlay::Timeline, KeyCode::Char(c)) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.input.insert(&c.to_string());
                self.filter_changed();
            }
            // searching: ↑↓ through what was found; the choices stay as they were until it is let go
            (Overlay::Ribbon, KeyCode::Up | KeyCode::Down | KeyCode::Tab | KeyCode::BackTab) if !self.input.text.is_empty() => {
                let rows = self.panel_found();
                let (at, last) = (self.found_at(&rows), rows.len().saturating_sub(1));
                let next = match key.code {
                    KeyCode::Up | KeyCode::BackTab => at.map_or(last, |i| i.checked_sub(1).unwrap_or(last)),
                    _ => at.map_or(0, |i| if i < last { i + 1 } else { 0 }),
                };
                self.found_held.replace(rows.get(next).cloned());
            }
            (Overlay::Ribbon, k @ (KeyCode::Right | KeyCode::Left)) => self.ribbon_turn(k == KeyCode::Right),
            (Overlay::Ribbon, k @ (KeyCode::Tab | KeyCode::BackTab)) => self.ribbon_step(k == KeyCode::Tab),
            (Overlay::Subs, KeyCode::Up | KeyCode::Char('k')) => self.sub_pick = self.sub_pick.saturating_sub(1),
            (Overlay::Subs, KeyCode::Down | KeyCode::Char('j')) => self.sub_pick = (self.sub_pick + 1).min(self.session.sub_rows().len().saturating_sub(1)),
            // an agent: into its chat; a subagent of the one shown: its thread, in place
            (Overlay::Subs, KeyCode::Enter) => {
                self.overlay = Overlay::None;
                match self.session.sub_rows().get(self.sub_pick) {
                    Some(SubRow::Tab(i)) => self.to_tab(*i),
                    Some(SubRow::Sub(id)) => {
                        self.sub_open = Some(id.clone());
                        self.session.dirty = true;
                    }
                    None => {}
                }
            }
            (Overlay::Subs, KeyCode::Char(c)) if c.is_ascii_digit() && c != '0' => {
                self.overlay = Overlay::None;
                self.to_tab(c as usize - '1' as usize);
            }
            (Overlay::Places, KeyCode::Char('r')) => {
                let _ = self.refresh_machines.try_send(());
                let _ = self.refresh_projects.send(());
            }
            (Overlay::Places, KeyCode::Enter) => {
                if let PlaceRow::Checkout(target) = self.place_pick.clone()
                    && self.place_rows().iter().any(|(t, _)| t == &target)
                {
                    self.overlay = Overlay::None;
                    self.go_there(&target);
                }
            }
            (Overlay::Places, code) => {
                let rows = self.drawn_places.borrow();
                let last = rows.len().saturating_sub(1);
                let i = self.place_pick.index(&rows);
                let page = self.place_height.get().saturating_sub(1).max(1);
                // Skip plain group titles, but let arrows and the wheel read every diagnostic line.
                let stop = |k: usize| !matches!(rows[k], PlaceRow::Machine(_, 0))
                    || !matches!(rows.get(k + 1), Some(PlaceRow::Checkout(_)));
                let next = match code {
                    KeyCode::Home => rows.iter().position(|r| matches!(r, PlaceRow::Checkout(_))).unwrap_or(0),
                    KeyCode::End => last,
                    KeyCode::PageUp => i.saturating_sub(page),
                    KeyCode::PageDown => (i + page).min(last),
                    KeyCode::Down | KeyCode::Char('j') => (i + 1..=last).find(|&k| stop(k)).unwrap_or(i),
                    KeyCode::Up | KeyCode::Char('k') => (0..i).rev().find(|&k| stop(k)).unwrap_or(0),
                    _ => i,
                };
                if let Some(row) = rows.get(next) { self.place_pick = row.clone(); }
            }
            (Overlay::Modes, KeyCode::Char('n')) if key.modifiers == KeyModifiers::CONTROL => self.toggle_canvas(),
            (Overlay::Modes, KeyCode::Up) => self.modes.pick = self.modes.pick.saturating_sub(1),
            (Overlay::Modes, KeyCode::Down | KeyCode::BackTab | KeyCode::Tab) => {
                let n = self.modes.rows.len().max(1);
                self.modes.pick = if key.code == KeyCode::Down { (self.modes.pick + 1).min(n - 1) } else { (self.modes.pick + 1) % n };
            }
            (Overlay::Modes, KeyCode::Enter) => {
                self.overlay = Overlay::None;
                if self.session.pane() != self.modes.pane {
                    self.session.note = "The thread changed. Open its modes again".into();
                } else if let Some((m, _)) = self.modes.rows.get(self.modes.pick) {
                    self.session.take_mode(m);
                }
            }
            (Overlay::Ribbon, KeyCode::Up | KeyCode::Down) => self.ribbon_step(key.code == KeyCode::Down),
            (Overlay::Ribbon, KeyCode::Enter) if self.input.text.is_empty() && matches!(self.ribbon_row, Row::Does(_)) => {
                let Row::Does(what) = self.ribbon_row else { return };
                match self.ribbon_does().into_iter().find(|(name, ..)| *name == what) {
                    Some((_, _, None)) => self.open_choice(Go::Does(what), key.modifiers),
                    Some(_) => {}
                    // the turn ended this moment, and Stop with it: never what stands in its place now
                    None => self.ribbon_row = Row::Model,
                }
            }
            (Overlay::Ribbon, KeyCode::Enter) => {
                // (the line under the models says why)
                if matches!(self.switch_line(), Some(Err(_))) { return; }
                let row = if self.input.text.is_empty() { self.ribbon_chosen().map(|(a, m)| Go::Model(a, m)) } else {
                    self.ribbon_effort = None;
                    self.found_row()
                };
                let Some(row) = row else { return };
                // (it says why not at its right)
                if let Go::Does(what) = row && !self.ribbon_does().iter().any(|(name, _, why)| *name == what && why.is_none()) { return; }
                self.open_choice(row, key.modifiers);
            }
            _ => {}
        }
    }

    fn tool(&mut self, action: Hit) {
        match action {
            Hit::Leader('i') => self.click_right(),
            Hit::Leader(c) => self.leader_key(c),
            Hit::HaltOpen => self.open_halt(),
            Hit::Control(c) => {
                self.left_at = None;
                self.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
            }
            Hit::ToggleLeft => self.toggle_left(),
            Hit::Palette => self.open_palette(),
            Hit::ShowKeys => self.leader = true,
            Hit::Popups => self.popup(""),
            Hit::TurnStats => {
                if let Err(e) = self.change_layout(|l| l.thread_mut().turn_stats = !l.thread().turn_stats) { self.session.note = e; }
            }
            Hit::Native => self.native_menu("/".into()),
            Hit::Terminal => {
                if std::env::var_os("TMUX").is_some() && mux::under() == mallee_mux::Mux::Tmux {
                    self.split(true, self.ribbon_agents().len() + 1);
                } else { self.own_screen(); }
            }
            Hit::Shell => self.terminal(None),
            Hit::Custom(i) => self.custom(i),
            _ => {}
        }
    }

    /// A button of your own: what it sends goes as the draft would, its action as its key, its run as a job.
    fn custom(&mut self, i: usize) {
        let Some(b) = self.layout.buttons.get(i).cloned() else { return };
        if !b.send.is_empty() && !b.send.starts_with('/') && self.session.home() {
            // words start a thread; the draft in hand, and its recovery, wait
            self.tell(&b.send);
        } else if b.send.starts_with('/') {
            // a command runs as typed; the draft in hand waits
            let kept = std::mem::take(&mut self.input);
            self.input.text = b.send.clone();
            self.submit();
            if self.input.text.is_empty() { self.input = kept; }
        } else if !b.send.is_empty() {
            // words go straight to the agent, leaving the draft (and its recovery) alone
            if self.session.state.asks.is_some() { return self.session.note = "Answer the question first".into(); }
            if self.session.agent == "opencode" { self.session.retry_opencode(); }
            self.session.say(&b.send);
        } else if let Some(c) = keys::workspace_action(&b.action) {
            self.leader_key(c);
        } else if !b.run.is_empty() {
            let root = self.session.root.to_string_lossy().into_owned();
            match mallee::jobs::start(&root, &b.job(), &b.run) {
                Ok(pane) => self.show_terminal(&pane),
                Err(e) => self.session.note = format!("{}: {e}", b.label),
            }
        }
    }

    /// A click, the wheel: what was drawn under it does what its key does.
    /// A rule dragged to column `x`: the part it bounds as wide as that leaves it, room kept on both sides.
    fn drag_to(&mut self, edge: Edge, x: u16) {
        let cols = self.cols;
        let agents = if view::side_open(self, cols) { view::side_w(self) } else { 0 };
        let room = view::thread_room(self, cols);
        match edge {
            Edge::Review => self.review_side = Some(x),
            Edge::Files => if let Some(r) = &mut self.review {
                // the review's width: the screen's past its start (cols is mallee's own beside it)
                let screen = ratatui::crossterm::terminal::size().map_or(cols, |(w, _)| w);
                // in a tab: the tab's body, which a sidebar either side narrows
                let w = self.tabs.body_width().unwrap_or(screen.saturating_sub(r.x.get() + if self.right.is_some() { 1 } else { grid::MARGIN }));
                r.tree_width = Some(w.saturating_sub(x.saturating_sub(r.x.get()) + 1).clamp(20, w.saturating_sub(51).max(20)));
            },
            Edge::Nav => {
                let w = if self.layout.sidebar == tui::Side::Right { cols.saturating_sub(agents + x) } else { x + 1 };
                self.nav_width = Some(w.clamp(24, cols.saturating_sub(room + agents).clamp(24, 80)));
            }
            Edge::Agents => {
                let nav = if view::left_open(self, cols) { view::left_width(self) } else { 0 };
                self.agents_width = Some(cols.saturating_sub(x).clamp(24, cols.saturating_sub(room + nav).clamp(24, 60)));
            }
        }
    }

    fn mouse(&mut self, m: MouseEvent) {
        if self.frame_mouse(m) { return; }
        // (a click beside it would take away what can't be shown again)
        if self.address.is_some() { return; }
        let card = self.sub_card.clone();
        if matches!(m.kind, MouseEventKind::Down(_)) {
            (self.home_pick, self.sub_card, self.entered) = (None, None, false);
            if self.session.note == CARD_GONE { self.session.note.clear(); }
        }
        if let Some(help) = &mut self.help {
            match m.kind {
                MouseEventKind::ScrollUp => help.offset = help.offset.saturating_sub(3),
                MouseEventKind::ScrollDown => help.offset = help.offset.saturating_add(3),
                MouseEventKind::Down(MouseButton::Left) if help.refresh.is_some_and(|r| r.contains((m.column, m.row).into())) =>
                    help.hooks = Some(hooks::status()),
                MouseEventKind::Down(_) => self.help = None,
                _ => {}
            }
            return;
        }
        let point = (m.row, m.column);
        match m.kind {
            MouseEventKind::Moved => return self.document_hover(m),
            MouseEventKind::Down(_) | MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => self.selection = None,
            MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left)
                if let Some(sel) = &mut self.selection && matches!(sel.state, SelectionState::Dragging) =>
            {
                sel.end = point;
                if m.kind == MouseEventKind::Up(MouseButton::Left) {
                    if point == sel.start { self.selection = None; } else { sel.state = SelectionState::Released; }
                }
                return;
            }
            _ => {}
        }
        self.session.dirty = true;
        let at = ratatui::layout::Position { x: m.column, y: m.row };
        let target = self.hits.borrow().iter().rev().find(|(r, _)| r.contains(at)).copied();
        let hit = target.map(|(_, h)| h);
        if matches!(m.kind, MouseEventKind::Down(_)) && !matches!(hit, Some(Hit::Term(terminals::Act::Attach) | Hit::Leader('i'))) { self.tabs.typing = None; }
        // a rule held: what it parts as wide as where it is let go
        if let Some(edge) = self.drag {
            match m.kind {
                MouseEventKind::Drag(MouseButton::Left) => self.drag_to(edge, m.column),
                MouseEventKind::Moved => {}
                _ => self.drag = None,
            }
            return;
        }
        if m.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(edge) = self.hits.borrow().iter().find_map(|(r, h)| match h { Hit::Edge(e) if r.contains(at) => Some(*e), _ => None })
        {
            self.drag = Some(edge);
            return;
        }
        if self.layout_edit.is_some() {
            match (m.kind, hit) {
                (MouseEventKind::ScrollUp, _) => self.layout_input(Hit::LayoutKey(KeyCode::Up)),
                (MouseEventKind::ScrollDown, _) => self.layout_input(Hit::LayoutKey(KeyCode::Down)),
                (MouseEventKind::Down(MouseButton::Left), Some(Hit::Search)) => {
                    if let Some(field) = self.layout_edit.as_mut().and_then(|e| e.search.as_mut()) && let Some((rect, _)) = target {
                        field.field_click(rect.width, m.column - rect.x, true);
                    }
                }
                (MouseEventKind::Down(MouseButton::Left), Some(action)) => self.layout_input(action),
                _ => {}
            }
            return;
        }
        if self.prefix {
            if let MouseEventKind::Down(button) = m.kind {
                self.prefix = false;
                if button == MouseButton::Left && let Some(Hit::Shortcut(c)) = hit {
                    self.pane_key(KeyCode::Char(c));
                }
            }
            return;
        }
        if self.leader || self.jobs.is_some() {
            match (m.kind, hit) {
                (MouseEventKind::Down(MouseButton::Left), Some(Hit::Shortcut(c))) => self.leader_key(c),
                (MouseEventKind::Down(MouseButton::Left), Some(Hit::Job(i))) => self.open_job(i),
                (MouseEventKind::Down(MouseButton::Left), Some(Hit::Term(act))) => self.term_act(act),
                (MouseEventKind::ScrollDown | MouseEventKind::ScrollUp, _) if self.jobs.is_some() =>
                    self.key(KeyEvent::from(if m.kind == MouseEventKind::ScrollDown { KeyCode::Down } else { KeyCode::Up })),
                (MouseEventKind::Down(_), _) => { self.jobs = None; self.leader = false; }
                _ => {}
            }
            return;
        }
        if self.halting.is_some() {
            if let MouseEventKind::Down(button) = m.kind {
                match hit {
                    Some(Hit::HaltAct(act)) if button == MouseButton::Left => self.halt_act(act),
                    _ => self.halting = None,
                }
            }
            return;
        }
        if self.stop.is_some() {
            if let MouseEventKind::Down(button) = m.kind {
                match hit {
                    Some(Hit::StopAct(act)) if button == MouseButton::Left => self.stop_act(act),
                    _ => self.stop = None,
                }
            }
            return;
        }
        if self.overlay == Overlay::NewWorktree {
            if let Some(Hit::Worktree(row, key)) = hit
                && m.kind == MouseEventKind::Down(MouseButton::Left) && !self.new_wt.busy
            {
                let active = self.new_wt.row == row;
                self.new_wt.row = row;
                if key == KeyCode::Null && let Some(input) = self.new_wt.field() && let Some((r, _)) = target {
                    if m.column >= r.x + 9 { input.field_click(r.width - 9, m.column - r.x - 9, active); }
                } else {
                    self.new_wt_key(key.into());
                }
            }
            return;
        }
        // The sidebar over the thread, or the whole screen: the wheel moves its cursor, and nothing under it is reached.
        let over = self.left_at.is_some() && self.overlay == Overlay::None && !view::left_open(self, self.cols);
        if over && let Some(key) = match m.kind { MouseEventKind::ScrollUp => Some(KeyCode::Up), MouseEventKind::ScrollDown => Some(KeyCode::Down), _ => None } {
            if let Some(Hit::Left(i)) = hit { self.scroll_left(i, key); }
            return;
        }
        if !over && (self.document_click(m, hit) || self.right_mouse(m, hit)) { return; }
        // beside a review: what lands on it is the review's (and gives it the keys); on mallee, mallee's
        if let Some(r) = self.review.as_mut().filter(|_| !over && self.review_slide.is_none() && self.overlay == Overlay::None) {
            let rx = r.x.get();
            if let Some((x, y)) = self.tabs.review_point(m, rx, right::review_top(self.right.as_ref())) {
                let out = match m.kind {
                    MouseEventKind::ScrollUp => {
                        r.wheel(false);
                        review::Out::Stay
                    }
                    MouseEventKind::ScrollDown => {
                        r.wheel(true);
                        review::Out::Stay
                    }
                    MouseEventKind::Down(MouseButton::Left) => {
                        self.on_agent = false;
                        r.click(x, y)
                    }
                    _ => review::Out::Stay,
                };
                match out {
                    review::Out::Leave => self.key(KeyEvent::from(KeyCode::Char('q'))),
                    review::Out::Fix => self.key(KeyEvent::from(KeyCode::Char('f'))),
                    _ => {}
                }
                return;
            }
            if self.split_review() && matches!(m.kind, MouseEventKind::Down(MouseButton::Left)) {
                self.on_agent = true;
            }
        }
        if matches!(m.kind, MouseEventKind::ScrollUp | MouseEventKind::ScrollDown) {
            let key = if m.kind == MouseEventKind::ScrollUp { KeyCode::Up } else { KeyCode::Down };
            if self.overlay != Overlay::None { return self.overlay_key(key.into()); }
            if self.dash && !self.dash_card { return self.dash_key(key.into()); }
            if let Some(Hit::Left(i)) = hit {
                return self.scroll_left(i, key);
            }
            if self.page.is_some() { return self.page_scroll(key == KeyCode::Down); }
            if matches!(hit, Some(Hit::Menu(_))) { return self.key(key.into()); }
            if matches!(hit, Some(Hit::PlanBody | Hit::PlanLine(_))) {
                let at = self.plan_scroll.get();
                return self.plan_scroll.set(if key == KeyCode::Up { at.saturating_sub(3) } else { at + 3 });
            }
            if self.hits.borrow().iter().any(|(rect, h)| matches!(h, Hit::QuestionBody) && rect.contains(at)) {
                return self.question.scroll(if key == KeyCode::Up { -3 } else { 3 });
            }
        }
        match m.kind {
            MouseEventKind::ScrollUp => return self.scroll_up(3),
            MouseEventKind::ScrollDown => return self.scroll = self.scroll.saturating_sub(3),
            MouseEventKind::Down(MouseButton::Left) => {}
            // A thread's menu, from its row in the sidebar.
            MouseEventKind::Down(MouseButton::Right) => {
                if let Some(Hit::Left(i)) = hit && let Some(row) = self.sidebar_row(i) { self.open_menu(row); }
                return;
            }
            _ => return,
        }
        // A click off an open sidebar menu closes it.
        if !matches!(hit, Some(Hit::SideMenu(..))) && (self.sidebar.menu.take().is_some() || self.sidebar.pick.take().is_some()) {
            return self.session.dirty = true;
        }
        // a click that is not one of these is the thread's (the head stays drawn over a page): the page goes first
        let beside = match hit {
            None | Some(Hit::Page(_) | Hit::Left(_) | Hit::SideMenu(..) | Hit::SideAll(_) | Hit::SideKey(_) | Hit::ToggleLeft | Hit::Palette | Hit::Popups | Hit::ShowKeys | Hit::Leader(_) | Hit::HaltOpen) => true,
            Some(Hit::Choice(_) | Hit::Timeline(_) | Hit::Archive | Hit::Back | Hit::Search | Hit::Draft(..) | Hit::Document(_) | Hit::CloseDocument(_)) => self.overlay != Overlay::None,
            _ => false,
        };
        if !beside && !self.leave_page() { return; }
        let enter = KeyEvent::from(KeyCode::Enter);
        // a question's card clicked: it has the keys now, and answers only what it showed
        let answers = matches!(hit, Some(Hit::Question(_) | Hit::Answer(_) | Hit::Submit | Hit::AddNote | Hit::ResetChecks));
        if answers || matches!(hit, Some(Hit::QuestionBody)) { self.question.given = true; }
        if answers && !self.question.sending && !self.question_shown() { return; }
        match hit {
            Some(Hit::Picker) if self.overlay == Overlay::Ribbon => self.overlay_key(KeyCode::Esc.into()),
            Some(Hit::Picker) => self.open_ribbon(),
            Some(Hit::Stays(Some(i))) => self.cut_choose(i),
            Some(Hit::Stays(None)) => self.cut_keep(),
            Some(Hit::SwitchBack) => self.switch_back(),
            Some(Hit::Chip(i)) if i < self.session.queue.len() => {
                self.unqueue(i);
            }
            Some(Hit::Menu(i)) => {
                self.pick = i;
                self.key(enter);
            }
            Some(Hit::Mode) => self.open_modes(),
            Some(Hit::Recap) => self.recap_open = !self.recap_open,
            Some(Hit::Sub(k)) => {
                self.overlay = Overlay::None;
                self.sub_open = self.session.before.iter().chain(self.session.live.values().map(|t| &**t)).filter(|t| t.kind == "sub").nth(k).map(|t| t.to.clone());
                self.session.dirty = true;
            }
            Some(Hit::Tab(i)) => {
                self.overlay = Overlay::None;
                self.to_tab(i);
            }
            Some(action @ (Hit::ShowKeys | Hit::Leader(_) | Hit::Control(_) | Hit::ToggleLeft | Hit::Palette | Hit::Popups | Hit::Native | Hit::Terminal | Hit::Shell | Hit::Custom(_))) => self.tool(action),
            Some(Hit::Send) if !self.input.text.trim().is_empty() => {
                self.left_at = None;
                self.submit();
            }
            Some(Hit::Stop) => self.open_stop(),
            // what you were writing kept, and the line it comments on
            Some(Hit::PlanStart) if view::plan_shown(self).is_some() && !self.plan_seen.borrow().whole => self.session.note = view::PLAN_UNSEEN.into(),
            Some(Hit::PlanStart) => if view::plan_shown(self).is_some() {
                (self.plan_sent, self.plan_words) = (None, None);
                let drawn = self.plan_drawn.borrow().clone();
                match drawn.ok_or_else(|| mallee::plan::CHANGED.to_string()).and_then(|drawn| self.session.start_plan(&drawn)) {
                    Ok(()) => self.wave_next = true,
                    Err(why) => self.session.note = why,
                }
            },
            Some(Hit::PlanLine(i)) => {
                let line = self.plan_lines.borrow().get(i).cloned();
                self.plan_line = if self.plan_pick() == line.as_deref() { None } else { self.session.plan().map(|p| p.key()).zip(line) };
                if self.session.state.asks.as_ref().is_some_and(|a| mallee::plan::approval(self.session.runs(), a)) {
                    if self.plan_line.is_some() { self.question.type_words(""); } else { self.question.back(); }
                    self.question.on_plan = self.plan_line.is_some();
                }
            }
            Some(Hit::PlanClose) if self.note_open.is_some() => self.note_open = None,
            Some(Hit::Offered) => self.offered_screen(),
            Some(Hit::PlanClose) => {
                self.plan_closed = self.session.plan().map(|p| p.key());
                self.plan_line = None;
                if self.question.on_plan { self.question.back(); }
            }
            Some(Hit::Latest) => self.scroll = 0,
            Some(Hit::Back) => self.overlay_key(KeyCode::Esc.into()),
            Some(Hit::StackKey(key)) => self.overlay_key(key.into()),
            Some(Hit::Draft(start, len)) => {
                if self.overlay == Overlay::Modes { self.overlay = Overlay::None; }
                self.left_at = None;
                self.nav = None;
                if let Some((r, _)) = target {
                    let text: String = self.input.text.chars().skip(start).take(len).collect();
                    self.input.at = start + compose::chars_at(&text, m.column - r.x);
                }
            }
            Some(Hit::Question(i)) => self.question_tab(i),
            Some(Hit::Page(n)) => self.page_click(n),
            Some(Hit::Inbox(i)) => {
                self.inbox_pick = None;
                self.dash_card = false;
                let Some(row) = self.dash_drawn.borrow().get(i).cloned() else { return };
                if !self.dash_lost && self.dash_held.as_ref().is_some_and(|r| r.key == row.key) { return self.dash_key(KeyCode::Enter.into()); }
                self.dash_moved = true;
                self.hold(Some(&row));
                self.settle();
            }
            Some(Hit::InboxAnswer(n)) => {
                self.dash_key(KeyCode::Char(char::from_digit(n as u32, 10).unwrap()).into());
                // a click can be nothing but the choice
                if self.inbox_pick.is_some() && !self.layout.questions.preview() { self.confirm_inbox(); }
            }
            Some(Hit::InboxConfirm) => self.confirm_inbox(),
            Some(Hit::RefreshInbox) => self.refresh_inbox(),
            Some(Hit::MalleeAgent) => self.koala_agent(),
            Some(Hit::Home(row)) => self.open_home_row(row),
            Some(Hit::NoteNew(i)) => if let Some((_, f)) = self.notes_new.get(i).cloned() { self.open_note(f) },
            Some(Hit::Needs(i)) => {
                let Some(row) = self.dash_drawn.borrow().get(i).cloned() else { return };
                self.dash_moved = true;
                self.hold(Some(&row));
                self.settle();
                if self.dash_lost { return; }
                self.dash_key(KeyCode::Enter.into());
            }
            Some(Hit::RecentThread(i)) => {
                let id = self.recent.borrow().get(i).cloned();
                if let Some(id) = id { self.take_up(&id, false); }
            }
            Some(Hit::Machines) => {
                self.left_at = None;
                if self.picker_draft.is_some() { self.close_filter(); }
                self.open_places();
            }
            Some(Hit::RefreshMachines) => self.overlay_key(KeyCode::Char('r').into()),
            Some(Hit::Choice(i)) => {
                if self.overlay == Overlay::Places {
                    let Some(row) = self.drawn_places.borrow().get(i).cloned() else { return };
                    self.place_pick = row;
                } else if self.overlay == Overlay::Ribbon {
                    // (the row that was drawn there, whatever was found since)
                    let Some(row) = self.found_drawn.borrow().get(i).cloned() else { return };
                    self.found_held.replace(Some(row));
                } else { self.pick = i; }
                self.overlay_key(enter);
            }
            Some(Hit::SideMenu(sub, i)) => self.click_menu(sub, i),
            Some(Hit::SideAll(i)) => self.show_all(i),
            Some(Hit::SideKey(c)) => self.left_key(c.into()),
            Some(Hit::Left(i)) => {
                if self.overlay != Overlay::None { self.overlay_key(KeyCode::Esc.into()); }
                let area = target.map_or_else(Default::default, |(area, _)| area);
                self.click_left(i, m.column.saturating_sub(area.x), area.width);
            }
            Some(Hit::Subs) => self.open_subs(),
            Some(Hit::Dock(i)) => self.dock_to(i),
            Some(Hit::ModeRow(i)) => {
                self.modes.pick = i;
                self.overlay_key(enter);
            }
            Some(Hit::Row(id)) => match self.folds.iter().find(|(_, k)| view::row_id(k) == id).map(|(_, k)| self.drawn_key(k)) {
                Some(key) => self.open_row(&key),
                // (the card keeps the keys it had: an Enter after it is no draft's)
                None => (self.sub_card, self.session.note) = (card, "That line changed. Nothing was done.".into()),
            },
            Some(Hit::Fold) => {
                self.unfold_tools = !self.unfold_tools;
                self.unfold_thought = self.unfold_tools;
            }
            Some(Hit::Archive) if self.overlay == Overlay::Timeline => self.set_apart('a'),
            Some(Hit::Archive) if self.left_at.is_some() => self.left_key(KeyCode::Char('a').into()),
            Some(Hit::Timeline(i)) => {
                self.pick = i;
                self.overlay_key(enter);
            }
            // an agent: in hand; clicked again, taken
            Some(Hit::Agent(i)) if self.input.text.is_empty() && self.ribbon.0 == i => self.overlay_key(enter),
            Some(Hit::Agent(i)) => {
                self.input.clear();
                self.ribbon_row = Row::Agent;
                self.ribbon_agent(i);
            }
            Some(Hit::Effort(i)) => {
                self.ribbon_row = Row::Effort;
                self.take_effort(i);
            }
            Some(Hit::RibbonRow(k)) => {
                self.ribbon_row = k;
                self.overlay_key(enter);
            }
            // (one that is in hand, or found by typing: taken)
            Some(Hit::Model(k)) if self.input.text.is_empty() && self.ribbon.1 != k => (self.ribbon_row, self.ribbon.1) = (Row::Model, k),
            Some(Hit::Search) => if let Some((rect, _)) = target {
                self.input.field_click(rect.width, m.column - rect.x, true);
            }
            Some(Hit::Model(k)) => {
                self.ribbon.1 = k;
                self.overlay_key(enter);
            }
            Some(Hit::Answer(n)) if self.there().is_some() => {
                self.question.pick = Some(usize::from(n == 2));
                if n == 2 { self.submit_question(); } else { self.own_screen(); }
            }
            Some(Hit::Answer(n)) => self.answer(n),
            Some(Hit::Submit) if self.question.send.get().is_some_and(|(_, at)| at.elapsed() < Duration::from_millis(700)) =>
                self.question.error = Some(CARD_MOVED.into()),
            Some(Hit::Submit) => self.submit_question(),
            Some(Hit::AnswerBack) if !self.question.sending => self.question.back(),
            Some(Hit::AddNote) if !self.question.sending && self.session.state.asks.as_ref().is_some_and(asks::takes_note) => {
                self.question.follow.set(true);
                self.question.type_words("");
            }
            Some(Hit::ResetChecks) if !self.question.sending => self.question.reset_checks(),
            Some(Hit::AnswerText(start, len)) => {
                let mine = self.question.words.is_none();
                if let Some(field) = self.question.words.as_mut().or(Some(&mut self.input)) && let Some((rect, _)) = target {
                    if mine { (self.question.given, self.question.typing) = (false, true); }
                    let text = field.text.chars().skip(start).take(len).collect::<String>();
                    field.at = start + compose::chars_at(&text, m.column - rect.x);
                }
            }
            Some(Hit::QuestionBody) => self.left_at = None,
            _ if self.overlay == Overlay::Stack => {}
            _ => {
                // elsewhere: what is open closes
                if self.overlay != Overlay::None {
                    self.overlay_key(KeyCode::Esc.into());
                } else if !self.menu().is_empty() {
                    self.menu_shut = true;
                } else if self.rows.borrow().iter().any(|(r, _)| r.contains(at)) {
                    self.selection = Some(Selection { start: point, end: point, state: SelectionState::Dragging });
                }
            }
        }
    }

    /// Chords belong to the host of this TUI. Never bind keys in the agent's tmux or the user's editor.
    fn pane_key(&mut self, key: KeyCode) {
        use KeyCode::*;
        // the thread's own screen, reading it, and a shell of its own
        if matches!(key, Char('v' | '[' | 'C' | 'T')) && !self.leave_page() { return; }
        if matches!(key, Char(':' | '[')) { self.close_right(); }
        let dir = self.checkout().to_string_lossy().into_owned();
        match key {
            Char(c @ ('b' | 'e' | 'f' | 'w')) => self.leader_key(c),
            Char(c @ ('g' | 'X')) => self.document_key(c),
            // the thread's tabs; with only the thread, the host's tabs as before
            Char(c @ ('n' | 'p')) if !self.only_thread() || self.page.is_some() => self.document_key(c),
            Enter => self.open_tab_list(),
            Char(c @ ('C' | 'T')) => self.terminal_key(c),
            Char(':') => self.open_palette(),
            Char('c') if std::env::var_os("TMUX").is_none() => self.terminal(None),
            // in mallee's own host, the + menu: an agent, a terminal or a tool of yours in the new tab
            Char('c') if self.host_socket.is_some() => {
                self.host(&["mallee-new"], &[]);
                // a host without the menu (an older mallee started it): a plain new tab
                if self.session.note.contains("unknown command") { self.host(&["new-window", "-c", &dir], &[]); }
            }
            Char('c') => self.host(&["new-window", "-c", &dir], &[]),
            Char('n') => self.host(&["next-window"], &[]),
            Char('p') => self.host(&["previous-window"], &[]),
            Char('l') => self.host(&["last-window"], &[]),
            Char(n @ '0'..='9') => {
                self.host(&["select-window", "-t", &format!(":{n}")], &[]);
                if self.session.note.starts_with("can't find window") {
                    self.session.note = format!("No tab {n} · {} new tab", self.keys.shown("prefix c"));
                }
            }
            Char('%' | '"' | '|' | '-') => self.split(matches!(key, Char('%' | '|')), self.ribbon_agents().len()),
            Left | Right if std::env::var_os("TMUX").is_some() =>
                self.host(if key == Left { &GO_LEFT } else { &GO_RIGHT }, &[]),
            Left | Char('h') => self.host_go("left"),
            Right => self.host_go("right"),
            Down | Char('j') => self.host_go("down"),
            Up | Char('k') => self.host_go("up"),
            Char('o') => self.host(&["select-pane", "-t", ":.+"], &[]),
            Char('z') => self.host(&["resize-pane", "-Z"], &["pane.zoom"]),
            Char('q') => self.host(&["display-panes"], &[]),
            Char('!') => self.host(&["break-pane"], &[]),
            Char(',') => self.host(&RENAME_TAB, &[]),
            Char('v') => self.own_screen(),
            Char('?') => self.help = Some(Help::default()),
            Char('[') if !self.shown.is_empty() => self.enter_nav(),
            Esc => {}
            _ => self.session.note = format!("No pane action · {} shortcuts", self.keys.shown("f1")),
        }
    }

    fn key(&mut self, key: KeyEvent) {
        if self.panel_key(key) { return; }
        self.entered = key.code == KeyCode::Enter || !key.modifiers.contains(KeyModifiers::CONTROL)
            && (matches!(key.code, KeyCode::Char('0'..='9')) || self.keys.questions.action(key.code) == Some(KeyCode::Enter));
        if !matches!(key.code, KeyCode::Up | KeyCode::Down | KeyCode::Enter | KeyCode::Esc) || !key.modifiers.is_empty() {
            self.home_pick = None;
        }
        if self.address.is_some() { return self.address_key(key); }
        if let Some(edit) = &mut self.layout_edit {
            if let Some(search) = &mut edit.search && matches!(key.code, KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Delete | KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End) {
                match key.code {
                    KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => search.clear(),
                    KeyCode::Char('w') if key.modifiers.contains(KeyModifiers::CONTROL) => search.kill_word(),
                    k if (key.modifiers - KeyModifiers::SHIFT).is_empty() => search.field_key(k),
                    _ => return,
                }
                if !matches!(key.code, KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End) {
                    self.layout_input(Hit::LayoutKey(KeyCode::Char('/')));
                }
            } else if edit.search.is_some() && matches!(key.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Up | KeyCode::Down) {
                self.layout_input(Hit::LayoutKey(key.code));
            } else if (key.modifiers - KeyModifiers::SHIFT).is_empty() && let Some(action) = self.keys.layout.action(key.code) {
                self.layout_input(Hit::LayoutKey(action));
            }
            return;
        }
        if let Some(help) = &mut self.help {
            match key.code {
                KeyCode::Esc | KeyCode::F(1) => self.help = None,
                KeyCode::Enter if help.hooks.is_some() => help.hooks = Some(hooks::status()),
                KeyCode::Up => help.offset = help.offset.saturating_sub(1),
                KeyCode::Down => help.offset = help.offset.saturating_add(1),
                KeyCode::PageUp => help.offset = help.offset.saturating_sub(help.page),
                KeyCode::PageDown => help.offset = help.offset.saturating_add(help.page),
                KeyCode::Home => help.offset = 0,
                KeyCode::End => help.offset = usize::MAX,
                KeyCode::Backspace => { help.filter.pop(); help.offset = 0; }
                KeyCode::Char(c) if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                    help.filter.push(c);
                    help.offset = 0;
                }
                _ => {}
            }
            return;
        }
        if key.code == KeyCode::F(1) && !self.keys.starts_panes(key) && !self.keys.starts_workspace(key) {
            self.leader = false;
            self.prefix = false;
            self.help = Some(Help::default());
            return;
        }
        if let Some(menu) = &mut self.jobs {
            let i = menu.selected;
            match key.code {
                KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => menu.selected = (i + 1).min(menu.rows.len().saturating_sub(1)),
                KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => menu.selected = i.saturating_sub(1),
                KeyCode::Enter if !menu.rows.is_empty() => return self.open_job(i),
                KeyCode::Char('s') if !menu.rows.is_empty() => return self.term_act(terminals::Act::StopRow(i)),
                KeyCode::Esc | KeyCode::Char('q') => self.jobs = None,
                _ => {}
            }
            return;
        }
        if self.tabs_listed() { return self.tab_list_key(key); }
        if self.halting.is_some() { return self.halt_key(key); }
        if self.stop.is_some() { return self.stop_key(key); }
        if self.frame_key(key) { return; }
        if std::mem::take(&mut self.prefix) {
            if !self.keys.starts_panes(key) {
                if !(key.modifiers - KeyModifiers::SHIFT).is_empty() { return; }
                // CSI u can report the base key plus Shift instead of the printed symbol.
                let code = match (key.code, key.modifiers.contains(KeyModifiers::SHIFT)) {
                    (KeyCode::Char('5'), true) => KeyCode::Char('%'),
                    (KeyCode::Char(';'), true) => KeyCode::Char(':'),
                    (KeyCode::Char('\\'), true) => KeyCode::Char('|'),
                    (KeyCode::Char('\''), true) => KeyCode::Char('"'),
                    (KeyCode::Char(c), true) if c.is_ascii_lowercase() => KeyCode::Char(c.to_ascii_uppercase()),
                    _ => key.code,
                };
                if let Some(action) = self.keys.panes.action(code) { return self.pane_key(action); }
                if matches!(code, KeyCode::Char('0'..='9')) { return self.pane_key(code); }
                return;
            }
        } else if !self.leader && self.keys.starts_panes(key) {
            self.prefix = true;
            return;
        }
        if !self.leader && self.keys.starts_workspace(key) && self.overlay == Overlay::None
            && (self.left_at.is_some() || (self.right.is_some() || self.page.is_some() || self.nav.is_none())
                && (self.on_agent || self.review.as_ref().is_none_or(|r| r.writing.is_none() && !r.filtering))) {
            self.leader = true;
            return;
        }
        if self.overlay == Overlay::NewWorktree {
            return self.new_wt_key(key);
        }
        if self.overlay == Overlay::Stack { return self.overlay_key(key); }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if (self.sidebar.menu.is_some() || self.sidebar.pick.is_some()) && self.overlay == Overlay::None && !self.leader {
            if self.left_at.is_some() || view::left_open(self, self.cols) { return self.menu_key(key); }
            // Its sidebar went (a narrower screen): a menu not on the screen takes no keys.
            (self.sidebar.menu, self.sidebar.pick) = (None, None);
        }
        if self.left_at.is_some() && self.overlay == Overlay::None && !self.leader {
            if !(key.modifiers - KeyModifiers::SHIFT).is_empty() { return self.left_key(key); }
            // Tab always goes back to the draft.
            if key.code == KeyCode::Tab && self.keys.sidebar.action(key.code) == Some(KeyCode::Esc) {
                self.left_at = None;
                return self.session.dirty = true;
            }
            if let Some(action) = self.keys.sidebar.action(key.code) { return self.left_key(action.into()); }
            self.left_at = None;
            return self.key(key);
        }
        if self.leader {
            self.leader = false;
            if !(key.modifiers - KeyModifiers::SHIFT).is_empty() { return; }
            let code = match (key.code, key.modifiers.contains(KeyModifiers::SHIFT)) {
                (KeyCode::Char('5'), true) => KeyCode::Char('%'),
                _ => key.code,
            };
            if let KeyCode::Char(c @ '1'..='9') = code { return self.leader_key(c); }
            if let Some(KeyCode::Char(c)) = self.keys.workspace.action(code) {
                return self.leader_key(c);
            }
            return;
        }
        // an overlay over a file or diff tab has the keys, not the review behind it
        if matches!(self.overlay, Overlay::Palette | Overlay::Ribbon) || self.overlay != Overlay::None && self.review.is_some() && !self.split_review() {
            return self.overlay_key(key);
        }
        if self.uses_frame() && self.offered_at.is_some() && ctrl && matches!(key.code, KeyCode::Char('\\' | '4'))
            && self.offered.as_ref().is_some_and(|(_, note)| self.session.note.starts_with(note)) {
            return self.offered_screen();
        }
        if self.page_key(key) { return; }
        // (over the thread the right sidebar closes for a chord: ⌃K is still not the draft's)
        let elsewhere = !self.on_agent && (self.right.is_some() || self.review.is_some()) && self.review.as_ref().is_none_or(|r| !r.filtering);
        if self.right_key(key) { return; }
        if self.document_input(key) { return; }
        // a thread not begun, nothing written: ⌥← ⌥→ the agent it starts with, as the dock over the card shows
        // ← → alone too: a terminal often sends ⌥← as a word's move, and with nothing written there is none
        if !ctrl && !key.modifiers.contains(KeyModifiers::SHIFT) && self.input.text.is_empty() && self.overlay == Overlay::None && self.session.home()
            && (self.review.is_none() || self.on_agent) && matches!(key.code, KeyCode::Left | KeyCode::Right) {
            let n = self.ribbon_agents().len().max(1);
            let at = self.ribbon_agents().iter().position(|a| *a == self.session.agent).unwrap_or(0);
            return self.dock_to(if key.code == KeyCode::Right { (at + 1) % n } else { (at + n - 1) % n });
        }
        // ⌥1… with nothing written: the choice the last reply offers, said back
        if alt && !ctrl && self.input.text.is_empty() && self.overlay == Overlay::None && let KeyCode::Char(c @ '1'..='9') = key.code
            && let Some(o) = self.offered().get(c as usize - '1' as usize) {
                self.tell(&o.clone());
                return;
            }
        // the panes mallee is among, tmux's or Herdr's: ⌃⌥| or ⌃⌥\\ one at the right, ⌃⌥- one under (asking what
        // it holds), ⌃⌥J ⌃⌥K up and down, ⌃⌥Z zoomed, ⌃⌥Q numbered (tmux)
        // (⌃\\ without the kitty keyboard protocol is the byte 0x1c, which crossterm reads as ⌃4)
        if ctrl && alt && self.overlay == Overlay::None && let KeyCode::Char(c @ ('|' | '\\' | '4' | '-' | 'j' | 'k' | 'z' | 'q')) = key.code {
            match c {
                '|' | '\\' | '4' | '-' => {
                    self.pick = 0;
                    self.overlay = Overlay::Split(c != '-');
                }
                'z' => self.host(&["resize-pane", "-Z"], &["pane.zoom"]),
                'q' => self.host(&["display-panes"], &[]),
                _ => self.host_go(if c == 'j' { "down" } else { "up" }),
            }
            return;
        }
        // ⌃⌥H the chat, ⌃⌥L the review: always between the two, never out to Herdr, whatever has the keys
        if ctrl && alt && let KeyCode::Char(c @ ('h' | 'l')) = key.code {
            match self.review.as_mut() {
                Some(r) => {
                    self.on_agent = c == 'h';
                    if c == 'l' {
                        r.side = review::Side::Diff;
                    }
                    // closing (sliding out): kept open after all
                    if matches!(self.review_slide, Some((_, false))) {
                        self.review_slide = None;
                    }
                }
                // put away: shown again, with the keys
                None if c == 'l' && let Some(p) = self.parked.take() => self.show_review(p, true),
                // no review: the pane beside mallee, tmux's or Herdr's
                None => self.host_go(if c == 'h' { "left" } else { "right" }),
            }
            return;
        }
        // ⌃H from the thread (or the agent beside a review): the left sidebar, opened if it is not, with the keys
        if ctrl && key.code == KeyCode::Char('h') && (self.review.is_none() || matches!(self.review_slide, Some((_, false))) || self.on_agent) {
            return self.focus_left();
        }
        // ⌃K finds from a file, a diff or the right sidebar too, not only from the thread
        if key == KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL) && self.overlay == Overlay::None && elsewhere && !self.dash && !self.writing_review()
        {
            return self.open_palette();
        }
        // in Herdr ⌃H ⌃J ⌃K ⌃L come to mallee (its nav mod hands them on), and go back to Herdr at mallee's edge:
        // with no review all of them, beside one ⌃H from the agent, ⌃L from the diff, ⌃J ⌃K from the agent
        if ctrl && mux::through_hc() && let KeyCode::Char(c @ ('h' | 'j' | 'k' | 'l')) = key.code {
            let review = self.review.as_ref().filter(|_| !matches!(self.review_slide, Some((_, false))));
            let edge = match (review, c) {
                (None, _) => true,
                (Some(_), 'h' | 'j' | 'k') => self.on_agent,
                // the right edge: the files, or the stream when there is no room for them
                (Some(r), _) => !self.on_agent && (r.side == review::Side::Files || !r.tree_shown.get()),
            };
            if edge {
                // by its left edge (from the agent) or its right (from the review); up or down says nothing
                self.left_by = match c { 'h' => Some(false), 'l' => Some(true), _ => None };
                herdr::go(match c { 'h' => "left", 'j' => "down", 'k' => "up", _ => "right" });
                return;
            }
        }
        // beside a review, ⌃H ⌃L move between the panes as vim's windows (agent, tree, diff); ⌃H may come as backspace
        if let Some(r) = self.review.as_mut().filter(|_| !matches!(self.review_slide, Some((_, false)))) {
            let left = (ctrl && key.code == KeyCode::Char('h')) || (key.code == KeyCode::Backspace && !key.modifiers.contains(KeyModifiers::SHIFT) && !self.on_agent && !r.writing.is_some() && !r.filtering);
            let right = ctrl && key.code == KeyCode::Char('l');
            if left || right {
                // the agent at the left, then the review's stream, then its files (as Delta has them)
                match (self.on_agent, r.side, right) {
                    (true, _, true) => {
                        self.on_agent = false;
                        r.side = review::Side::Diff;
                    }
                    (false, review::Side::Diff, false) => self.on_agent = true,
                    (false, review::Side::Files, false) => r.side = review::Side::Diff,
                    (false, review::Side::Diff, true) if r.tree_shown.get() => r.side = review::Side::Files,
                    _ => {}
                }
                return;
            }
        }
        // one still sliding out has gone already: ⌃R opens the review as ever, and no key goes back to what closes
        let closing = matches!(self.review_slide, Some((_, false)));
        if closing && ctrl && key.code == KeyCode::Char('r') { self.slid_out(); }
        // beside a review, the agent's card has the keys until ⌃R, or esc on it empty, gives them back
        if self.review.is_some() && self.on_agent {
            // a question's own Esc first: out of its note, or closing it
            let asks = self.session.state.asks.as_ref().is_some_and(|a| !a.options.is_empty());
            let back = (ctrl && key.code == KeyCode::Char('r')) || (key.code == KeyCode::Esc && self.input.text.is_empty() && !self.session.working() && !asks);
            if back {
                self.on_agent = closing;
                return;
            }
        }
        if let Some(r) = self.review.as_mut().filter(|_| !self.on_agent) {
            let side = r.side;
            match r.key(key) {
                review::Out::Stay if key.code == KeyCode::Enter && side == review::Side::Files => self.review_entered(),
                review::Out::Stay => {}
                review::Out::Pass => r.pick_reviewer(&self.session.agents),
                review::Out::Split => {
                    if let Err(e) = tui::review_diff(r.split) {
                        r.note = format!("could not save diff layout: {e}");
                    }
                }
                review::Out::Leave => {
                    if self.right.is_some() { return self.close_right(); }
                    let open = r.open_count();
                    let key = self.keys.hint("ctrl-r", "reopen review");
                    self.session.note = if open > 0 { format!("{open} open · {key} · /fix sends them to {}", self.session.agent) } else { key };
                    self.leave_review();
                }
                review::Out::Fix => {
                    self.on_agent = true;
                    self.fix_findings(&[]);
                }
                review::Out::Agent => self.on_agent = true,
                // (what this thread's agent showed is not for beside a page)
                review::Out::Shown(_) | review::Out::Show(_) if self.page.is_some() => {}
                review::Out::Shown(by) => self.step_shown(by),
                review::Out::Edit(path, line) => self.editing = Some((path, line)),
                // a checklist's item: where it says so, the keys kept on the review
                review::Out::Show(at) => match show::parse(std::slice::from_ref(&at)) {
                    Ok((what, _)) => {
                        self.show_it(what, "");
                        self.on_agent = false;
                    }
                    Err(_) => self.session.note = format!("{at}: not a finding or a file's line"),
                },
                // lines of a file browsed: into the draft, on a line of their own, the keys to it to say what of them
                review::Out::Attach(_) if self.page.is_some() => self.session.note = BEHIND.into(),
                review::Out::Attach(text) => {
                    let sep = if self.input.text.is_empty() || self.input.text.ends_with('\n') { "" } else { "\n" };
                    self.input.insert(&format!("{sep}{text}\n"));
                    self.edited();
                    self.on_agent = true;
                    self.session.note = format!("Attached · {}", self.keys.hint("ctrl-alt-l", "back to the files"));
                }
                // a change asked at the lines chosen: to the agent, the review kept in front to watch it come
                review::Out::Ask(words, at) => {
                    if self.tell(&format!("{words}\n\n{at}")) {
                        self.session.note = format!("asked {}: the review follows its changes", self.session.agent);
                    } else if let Some(r) = &mut self.review {
                        r.put_aside(review::Mode::Ask, &words);
                    }
                }
                review::Out::FixOne(id) => {
                    if self.fix_findings(&[&id]) {
                        self.session.note = format!("{id} sent to {} to fix", self.session.agent);
                    }
                }
            }
            return;
        }
        if self.nav.is_some() {
            return self.nav_key(key);
        }
        // (the key a note offers works also while vim or the thread's own question has the keys)
        if ctrl && matches!(key.code, KeyCode::Char('\\' | '4')) && self.overlay == Overlay::None && self.offered.is_some() { return self.offered_screen(); }
        if self.overlay != Overlay::None {
            return self.overlay_key(key);
        }
        if !self.dash && self.cut_key(key) { return; }
        if self.vim && !self.dash {
            // Tab has no use in it: the card's, as the card says
            if key.code == KeyCode::Tab && key.modifiers.is_empty()
                && self.session.state.asks.is_none() && self.next_card() { return; }
            let vim_takes = key == KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL)
                || (key.modifiers - KeyModifiers::SHIFT).is_empty()
                    && !matches!(key.code, KeyCode::Tab | KeyCode::BackTab | KeyCode::PageUp | KeyCode::PageDown | KeyCode::F(_))
                    && !(key.code == KeyCode::Enter && key.modifiers.contains(KeyModifiers::SHIFT));
            if vim_takes { return self.vim_key(key); }
        }
        if self.dash {
            if !self.dash_card && !ctrl {
                return self.dash_key(key);
            }
            if self.dash_card && key.code == KeyCode::Esc && self.input.text.is_empty() {
                return self.dash_card = false;
            }
        }
        if !ctrl && self.keys.questions.action(key.code) == Some(KeyCode::Esc)
            && self.input.text.is_empty() && self.question.words.is_none() && self.sub_card.is_none()
            && let Some((menu, selected, at, epoch)) = self.question.menu.take()
            && at.elapsed() < Duration::from_secs(2) && self.session.target().epoch == epoch
            && self.session.state.asks.as_ref().is_none_or(|a| asks::same_content(a, &menu)) {
            return self.question.error = self.session.target().close_menu(&menu, Some(selected)).err();
        }
        // a number while no question can take it (an answer is on its way, the next one isn't drawn, or one went just now) is for one
        // of them, not for a message. ("2 more things" loses its 2 there: it is said)
        let soon = match &self.session.state.asks {
            Some(a) => !a.options.is_empty() && (self.question.sending || !self.question_drawn()),
            None => self.gone.is_some_and(|t| t.elapsed() < CLOSED),
        };
        if soon && key.modifiers.is_empty() && matches!(key.code, KeyCode::Char('0'..='9')) && self.input.text.is_empty()
            && self.sub_card.is_none() && !self.dash {
            (self.session.dirty, self.early, self.question.error) = (true, true, Some(EARLY.into()));
            return self.session.note = EARLY.into();
        }
        // (words in the message box and no question up: they went on. No key ends it at a question: only a choice made there does)
        if self.session.state.asks.is_none() && !self.input.text.trim().is_empty() && std::mem::take(&mut self.early) {
            self.question.error.take_if(|e| e == EARLY);
        }
        if self.session.state.asks.as_ref().is_some_and(|a| !a.options.is_empty()) {
            // meant for a sub's card, it would answer the thread's own question
            if self.sub_card.take().is_some_and(|on| on != (String::new(), 1) || key.code == KeyCode::Enter) && !ctrl && (matches!(key.code, KeyCode::Enter | KeyCode::Char('0'..='9')) || self.keys.questions.action(key.code).is_some()) {
                self.session.dirty = true;
                return self.session.note = format!("{} asks as well: the keys are for its question now.", self.session.agent);
            }
            if self.typing_ahead() { return self.type_ahead(key); }
            // its first arrow gives the card the keys; every other key is still the message box's
            let boxed = self.box_has_keys();
            if boxed && key.modifiers.is_empty() && matches!(key.code, KeyCode::Up | KeyCode::Down) {
                if !self.input.vertical(key.code == KeyCode::Up) { self.question.given = true; }
                return;
            }
            self.question.typing = boxed;
            if boxed { self.question.error = None; }
            if !boxed && (key.code == KeyCode::Enter && key.modifiers.contains(KeyModifiers::SHIFT)
                || ctrl && key.code == KeyCode::Char('j')) && self.session.own_key().is_some() {
                return self.question.type_words("\n");
            }
            if !ctrl && !boxed { return self.question_key(key.code); }
            match key.code {
                _ if boxed => {}
                KeyCode::Char('c') => return self.question.back(),
                KeyCode::Char('u' | 'a' | 'e' | 'k' | 'w') if self.question.words.is_some() => {
                    self.question.refused &= matches!(key.code, KeyCode::Char('a' | 'e'));
                    if let Some(field) = &mut self.question.words {
                        match key.code {
                            KeyCode::Char('u') => field.clear(),
                            KeyCode::Char('a') => field.home(),
                            KeyCode::Char('e') => field.end(),
                            KeyCode::Char('k') => field.kill_end(),
                            _ => field.kill_word(),
                        }
                    }
                    return;
                }
                // (at its limit another agent can take over: that is chosen in the panel)
                KeyCode::Char('p') if self.session.asks_of_limit() => {}
                // (⌃K is the panel's on an empty box alone: else it would cut the draft behind the card)
                KeyCode::Char('k') if !self.input.text.is_empty() => return,
                KeyCode::Char('k') if self.session.asks_of_limit() => {}
                KeyCode::Char('p' | 'k') => {
                    if !self.question.sending { self.question.error = Some(SWITCH_AFTER.into()); }
                    return self.session.dirty = true;
                }
                KeyCode::Char('u' | 'a' | 'e' | 'j') => return,
                KeyCode::Char('v') => return self.question.error = Some("Paste text here. Attach images in the next message.".into()),
                _ => {}
            }
        }
        if self.session.state.asks.is_none() { self.question.given = false; }
        self.ahead = 0;
        let menu = self.menu();
        // (a draft that begins a command or names a file has its menu open: Tab is the card's as the card says, and with the keys on
        // it so are the others. What was meant as an answer would go with the draft)
        if key.modifiers.is_empty() && (menu.is_empty() || key.code == KeyCode::Tab || self.sub_card.is_some()) && self.session.state.asks.is_none() && !self.dash {
            if key.code == KeyCode::Tab && self.next_card() || key.code != KeyCode::Tab && self.card_key(key.code) { return; }
        } else if matches!(key.code, KeyCode::Enter | KeyCode::Char('j')) || self.session.state.asks.is_some() { self.sub_card = None; }
        match key.code {
            // ↑ on an empty card goes up into the thread, line by line as Delta's; on the home, the conversations here
            KeyCode::Down | KeyCode::Up if self.is_koala() && self.input.text.is_empty() && menu.is_empty()
                && key.modifiers.is_empty() && (key.code == KeyCode::Down || self.home_pick.is_some())
                && let rows = self.home_rows() && !rows.is_empty() => {
                let i = self.home_pick.and_then(|h| rows.iter().position(|&row| row == h));
                self.home_pick = match (i, key.code) {
                    (Some(i), KeyCode::Down) => rows.get(i + 1).or(rows.last()).copied(),
                    (Some(i), _) => i.checked_sub(1).map(|i| rows[i]),
                    (None, _) => rows.first().copied(),
                };
            }
            KeyCode::Enter if self.input.text.is_empty() && let Some(row) = self.home_pick.take() => {
                if self.home_rows().contains(&row) { self.open_home_row(row); }
            }
            KeyCode::Esc if self.home_pick.is_some() => self.home_pick = None,
            KeyCode::Up if self.input.text.is_empty() && menu.is_empty() && !alt && self.session.state.asks.is_none() && !self.shown.is_empty() => {
                if self.layout.vim_keys { self.enter_nav(); } else { self.scroll_up(3); }
            }
            KeyCode::Down if self.input.text.is_empty() && menu.is_empty() && !alt && self.scroll > 0 => self.scroll = self.scroll.saturating_sub(3),
            KeyCode::Up if self.input.text.is_empty() && menu.is_empty() && !alt && self.session.state.asks.is_none() => {
                self.pick = 0;
                self.overlay = Overlay::Timeline;
            }
            KeyCode::Tab if self.input.text.is_empty() && menu.is_empty() => self.open_ribbon(),
            KeyCode::BackTab if menu.is_empty() => self.open_modes(),
            // ⌃N: the card, or canvas (the thread a long note); the one chosen is kept for next time
            KeyCode::Char('n') if ctrl => self.toggle_canvas(),
            // ↩ sends, ⇧↩ a new line, in canvas as on the card (⌘↩ is the terminal's own: kitty's full screen)
            KeyCode::Enter if key.modifiers.contains(KeyModifiers::SHIFT) && !alt => {
                self.vim = false;
                self.vim_ed.reset();
                self.input.insert("\n");
                self.edited();
            }
            KeyCode::Enter if self.canvas_on() && menu.is_empty() && !alt => self.submit(),
            KeyCode::Char('p') if ctrl => self.open_ribbon(),
            KeyCode::Char('\\' | '4') if ctrl => self.offered_screen(),
            KeyCode::Char('o') if ctrl => { self.unfold_tools = !self.unfold_tools; self.session.dirty = true; }
            KeyCode::Char('t') if ctrl => { self.unfold_thought = !self.unfold_thought; self.session.dirty = true; }
            KeyCode::Char('j') if ctrl => {
                self.vim = false;
                self.vim_ed.reset();
                self.input.insert("\n");
                self.edited();
            }
            KeyCode::Char('v') if ctrl => self.paste_image(),
            KeyCode::Up if alt => self.take_back(),
            KeyCode::Enter if alt && self.own_command() => {
                self.vim = false;
                self.vim_ed.reset();
                self.submit();
            }
            KeyCode::Enter if alt => {
                self.vim = false;
                self.vim_ed.reset();
                // (by what was typed: an image's path begins with a / too, once it is sent)
                let command = self.input.text.trim_start().starts_with('/');
                let text = std::mem::take(&mut self.input).sent().trim().to_string();
                if !text.is_empty() {
                    if self.session.working() {
                        let reply = if text.starts_with('/') { None } else { self.plan_commented(&text) };
                        let plan = self.session.plan();
                        let mut q = drafts::Queued::from(reply.zip(plan).map_or(text, |(r, p)| p.words(&r)));
                        // the field's own copy, till it goes
                        if let Some(draft) = self.draft.as_ref().filter(|d| !d.id().is_empty()) { q.id = draft.id(); }
                        if command { q.to = self.session.runs().into(); }
                        self.session.queue.push(q);
                        // before the field's own copy goes
                        self.keep_queue();
                        self.plan_sent = None;
                        self.session.dirty = true;
                    } else {
                        self.input.set(text);
                        self.submit();
                    }
                }
            }
            KeyCode::Char('c') if ctrl => {
                if !self.input.text.is_empty() {
                    let scope = self.draft_path();
                    let kept = drafts::checkpoint(&mut self.draft, &scope, &self.input).is_ok()
                        && self.draft.take().is_some_and(|mut d| d.mark(drafts::Kept::Cleared).is_ok());
                    self.input.clear();
                    self.edited();
                    if kept { self.session.note = self.keys.hint("ctrl-z d", "brings it back"); }
                } else if self.takes_back_held() {
                    self.recover_draft();
                } else if self.session.working() {
                    self.session.interrupt();
                } else if self.quit_armed.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                    self.quit = true;
                } else {
                    self.quit_armed = Some(Instant::now());
                    self.session.note = format!("{} again to quit, {} kept running · /stop ends it too", self.keys.shown("ctrl-c"), self.session.agent);
                }
            }
            KeyCode::Char('d') if ctrl && self.input.text.is_empty() => self.quit = true,
            KeyCode::Char('u') if ctrl => {
                self.input.clear();
                self.edited();
            }
            KeyCode::Esc if !menu.is_empty() => self.menu_shut = true,
            // out of a subagent's thread, back to its caller's
            KeyCode::Esc if self.sub_open.is_some() => {
                self.sub_open = None;
                self.session.dirty = true;
            }
            KeyCode::Esc if self.recap_open => self.recap_open = false,
            KeyCode::Esc if self.takes_back_held() => self.recover_draft(),
            KeyCode::Esc if self.uses_frame() && self.layout.vim_keys && !self.shown.is_empty() => self.frame_read(),
            KeyCode::Esc if self.session.working() || self.session.passing() => self.session.interrupt(),
            // at rest, with vim's keys on: esc reads the conversation as vim does, or edits the card's words so
            KeyCode::Esc if self.layout.vim_keys && self.input.text.is_empty() && !self.shown.is_empty() => self.enter_nav(),
            KeyCode::Esc if self.layout.vim_keys && !self.input.text.is_empty() => {
                let mut at = self.input.text.char_indices().nth(self.input.at).map_or(self.input.text.len(), |(i, _)| i);
                self.vim_ed.leave_insert(&self.input.text, &mut at);
                self.input.at = self.input.text[..at].chars().count();
                self.vim = true;
            }
            KeyCode::Char('g') if ctrl && !self.shown.is_empty() => self.enter_nav(),
            KeyCode::Char('w') if ctrl => self.open_places(),
            // ⌃R: the review, as it was put away, or the current one
            KeyCode::Char('r') if ctrl => {
                let r = self.unpark(false);
                self.show_review(r, true);
            }
            KeyCode::Char('s') if ctrl => self.open_subs(),
            KeyCode::Char('x') if ctrl => self.open_stop(),
            KeyCode::Char('f') if ctrl => self.session.fork_thread(),
            KeyCode::Char('l') if ctrl => self.toggle_dash(),
            // esc with nothing typed or said: back to koala, the work left running
            KeyCode::Esc if self.koala_first && !self.is_koala() && self.shown.is_empty() && self.input.text.is_empty() && self.session.note.is_empty() && menu.is_empty() => self.koala_agent(),
            KeyCode::Esc => self.session.note.clear(),
            KeyCode::Up if !menu.is_empty() => (self.pick, self.arrowed) = (self.pick.checked_sub(1).unwrap_or(menu.len() - 1), true),
            KeyCode::Down if !menu.is_empty() => (self.pick, self.arrowed) = ((self.pick + 1) % menu.len(), true),
            KeyCode::Tab if !menu.is_empty() => {
                self.fill(menu[self.pick.min(menu.len() - 1)].insert.clone());
                self.pick = 0;
            }
            KeyCode::Enter => {
                if let Some(item) = menu.get(self.pick.min(menu.len().saturating_sub(1)))
                    && item.insert.trim_end() != self.input.text.trim_end() {
                        if !self.arrowed && slash::only_contains(&self.input.text, item) {
                            let word = self.input.text.trim();
                            self.session.note = match word {
                                "/plan" => format!("{} has no plan mode · ↑↓ then Enter takes a model named with it", self.session.agent),
                                _ => format!("no command {word} · ↑↓ then Enter takes a model named with it"),
                            };
                            return;
                        }
                        self.fill(item.insert.clone());
                        self.pick = 0;
                        if !item.run {
                            return;
                        }
                    }
                if self.input.text.trim() == "/plan" && self.session.plan_command() == slash::Plan::None {
                    return self.session.note = format!("{} has no plan mode", self.session.agent);
                }
                self.submit();
            }
            KeyCode::Backspace => {
                self.input.back();
                self.edited();
            }
            KeyCode::Delete => {
                self.input.delete();
                self.edited();
            }
            KeyCode::Right if ctrl && self.session.tabs.len() > 1 => self.step_tab(1),
            KeyCode::Left if ctrl && self.session.tabs.len() > 1 => self.step_tab(-1),
            KeyCode::Left if alt => self.input.word_left(),
            KeyCode::Right if alt => self.input.word_right(),
            KeyCode::Char('b') if alt => self.input.word_left(),
            KeyCode::Char('f') if alt => self.input.word_right(),
            KeyCode::Left if menu.is_empty() => self.input.left(),
            KeyCode::Right if menu.is_empty() => self.input.right(),
            KeyCode::Home => self.input.home(),
            KeyCode::End => self.input.end(),
            KeyCode::Char('a') if ctrl => self.input.home(),
            KeyCode::Char('e') if ctrl => self.input.end(),
            KeyCode::Char('w') if ctrl => {
                self.input.kill_word();
                self.edited();
            }
            // ⌃K: with nothing written, every command (the palette); in words, the rest of the line cut
            KeyCode::Char('k') if ctrl && self.input.text.is_empty() => self.open_palette(),
            KeyCode::Char('k') if ctrl => {
                self.input.kill_end();
                self.edited();
            }
            KeyCode::Up if menu.is_empty() && self.input.text.contains('\n') && self.input.vertical(true) => {}
            KeyCode::Down if menu.is_empty() && self.input.text.contains('\n') && self.input.vertical(false) => {}
            KeyCode::PageUp => self.scroll_up(10),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::Char(c) if (key.modifiers - KeyModifiers::SHIFT).is_empty() && !c.is_control() => {
                self.input.insert(&c.to_string());
                self.edited();
            }
            _ => {}
        }
    }
}

// ---- start ----------------------------------------------------------------

struct Args {
    /// mallee dash: a platform, the dashboard first and the agent here the main one
    dash: bool,
    agent: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    /// --say: words said to the agent once mallee is open (a worktree made with its first task)
    say: Option<String>,
    thread: Option<String>,
    /// --review: the review shown once this checkout is open, by its name
    review: Option<String>,
    /// --new: a thread of its own, joining no agent running here
    new: bool,
    /// --here: open on this folder, not koala's home first
    here: bool,
    /// --pick projects|machines|threads: this window, opened by the + menu, is for what is picked there
    pick: Option<String>,
}

struct ThreadTarget {
    id: String,
    agent: Option<String>,
}

fn args() -> Result<Args, String> {
    let mut a = Args { dash: false, agent: None, model: None, effort: None, say: None, thread: None, review: None, new: false, here: false, pick: None };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--model" | "-m" => a.model = it.next(),
            "--effort" | "-e" => a.effort = it.next(),
            "--say" => a.say = it.next(),
            "--thread" => a.thread = Some(it.next().ok_or("--thread needs a thread id")?),
            "--review" => a.review = Some(it.next().ok_or("--review needs a review's name")?),
            "--new" => a.new = true,
            "--here" => a.here = true,
            "--pick" => a.pick = Some(it.next().filter(|p| ["projects", "machines", "threads"].contains(&p.as_str())).ok_or("--pick projects|machines|threads")?),
            "-h" | "--help" => {
                println!(
                    "mallee version · mallee update [--check]\n\
                     mallee layout [show | check | test | undo | set KEY VALUE …]  ·  customize Chat, Canvas, questions and the window\n\
                     mallee keys [show | check]  ·  terminal bindings and named actions in keys.toml\n\
mallee [agent] [--here] [--model <m>] [--effort <e>] [--say <words>]  ·  mallee dash [agent]  ·  mallee hooks [status] [--json]  ·  mallee hooks on|off [--dry-run]\n\
                     mallee queue [--build <profile>] -- <command…>  ·  mallee queue list  ·  mallee queue cancel <waiting-id>\n\
                     mallee storage [clean [--apply <preview-id>]]\n\
                     mallee run <name> [--wait | --ready <text>] -- <command…>  ·  mallee jobs [--all] [--json] [stop|clear|history <name>]  ·  mallee logs <name> [--lines N]  ·  mallee wait <name> [--timeout s]\n\
                     mallee sub <start|wait|ask|answer|read|list|rename|stop> …  ·  mallee thread <list|search|show|resume|why|fork> …  ·  mallee mcp  ·  mallee memory <list|add|rm|suggest> …  ·  mallee apps <list|inspect|install|update|remove> …  ·  mallee routine --help  ·  mallee factory <list|preview|start|show|answer|stop> …  ·  mallee popup [list | new <name> | open <name>]  ·  mallee notes [list|read|write|patch|search|history|revert|comment] …  ·  mallee design [list|path|shot|comments|reply] …  ·  mallee agents [--json]  ·  mallee go <worktree>@<machine>  ·  mallee stop\n\
                     mallee context [connect [machine] | list [words…] | show machine key | open machine key | pull machine key --with-files | refresh | disconnect [machine]]\n\
                     mallee machine [list | add <name> <ssh-target> | check <name> | map <name> <folder> | unmap <name>]\n\
                     mallee worktree rename [<worktree>] <display-name|--clear>  ·  mallee worktree new <branch> [--from <base>]  ·  mallee worktree prefix [<prefix> | --clear]  ·  mallee worktrees [--json] [<dir>]  ·  mallee connect [<dir> | --koala [--new | --sessions]]  ·  mallee web [<thread> | stop] [--no-open]  ·  mallee stack [show|new <name>|go <branch>|restack] [--json]  ·  mallee projects [--json]  ·  mallee usage [--days N] [--by …] [--ask] [--json]  ·  mallee env <show|up|down|rm|shell|host …> [-C <worktree>]\n\
                     mallee relay …  ·  team threads over a relay, experimental (mallee relay --help)\n\
                     mallee review <verb> [args…]  ·  code review (mallee review help)\n\n\
                     mallee keeps its own worktrees, projects, and other machines' mallee, reached over ssh.\n\
                     mallee dash is the platform: every agent in every worktree on every machine,\n\
                     the agent here the main one; ⌃L goes between it and the thread.\n\n\
                     Mallee opens on the agent that runs the others, with this repository's work under it;\n\
                     --here, an agent's name, --thread or --new open on this folder instead: mallee joins the agent\n\
                     left running in this worktree, else opens on its home:\n\
                     say something to start the agent, ↑ for the repository's threads, tab\n\
                     for another agent. `mallee <agent>` joins that agent's window when there is one.\n\n\
                     mallee sub: an agent's subagents, of any harness (mallee sub for its commands).\n\
                     mallee go: this terminal on a worktree's session on another machine.\n\
                     mallee worktrees: the repository's worktrees and mallee's agents in them, as another machine's mallee asks.\n\
                     mallee projects: the folders mallee was opened in, the last first.\n\
                     Leaving: ⌃C ⌃C or /quit leaves the agent running; /stop ends it and its subs and leaves;\n\
                     mallee stop ends every agent mallee runs here.\nmallee stop --work stops their work and leaves them open; mallee lift lifts that.\n\nDefault shortcuts · use /help for your current keys and /layout for appearance\n{HELP}"
                );
                std::process::exit(0);
            }
            "dash" if a.agent.is_none() && !a.dash => a.dash = true,
            _ if a.agent.is_none() && mux::AGENTS.contains(&arg.as_str()) => a.agent = Some(arg),
            _ => return Err(format!("mallee: unknown argument {arg}")),
        }
    }
    Ok(a)
}

// musl's own malloc held 110 MB more of a long thread than macOS's, and is slow: the static Linux builds
// use mimalloc
#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    mallee::init_cli();
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "queue") {
        if let Err(e) = mallee::queue::run(&std::env::args_os().skip(2).collect::<Vec<_>>()) {
            eprintln!("mallee queue: {e}");
            std::process::exit(1);
        }
        return;
    }
    // and hand freed pages back at once, not 10 ms later at its next busy moment: opening a long thread
    // left 20 MB it no longer used held. ponytail: option 15 is mi_option_purge_delay in the mimalloc v2
    // that libmimalloc-sys 0.1.49 builds; look again when it moves
    #[cfg(target_env = "musl")]
    {
        unsafe extern "C" {
            fn mi_option_set(option: std::ffi::c_int, value: std::ffi::c_long);
        }
        // SAFETY: mimalloc's own setting, set before any thread of ours starts
        unsafe { mi_option_set(15, 0) }
    }
    if std::env::args().nth(1).as_deref() == Some("review") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        let agent = std::env::var_os("MALLEE_REVIEW_AGENT").is_some_and(|v| !v.is_empty());
        let here = std::env::current_dir().unwrap_or_default();
        let input = || { let mut s = String::new(); let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut s); s };
        // `pass AGENT …`: the first pass's words handed to that agent, started as a sub
        let mut words = args.clone();
        if let Some(i) = words.iter().position(|a| a == "-t") { words.drain(i..(i + 2).min(words.len())); }
        words.retain(|a| a != "--json");
        let handed = (words.first().map(String::as_str) == Some("pass") && words.len() > 1).then(|| words[1..].to_vec());
        match mallee_review::cli::run(&here, &args, agent, input) {
            Ok(prompt) if let Some(mut start) = handed => {
                // a fresh reviewer here, never an idle sub of another worktree or machine that would take it
                start.insert(0, "start".into());
                start.insert(2, "--new".into());
                start.push(prompt);
                if let Err(e) = mallee::sub::run(&start) { eprintln!("mallee review pass: {e}"); std::process::exit(1) }
                return;
            }
            Ok(out) => return if !out.is_empty() { println!("{out}") },
            Err(e) => { eprintln!("mallee review: {e}"); std::process::exit(1) }
        }
    }
    // (claude waits for it with each reply: before all that a mallee reads as it starts)
    if std::env::args().nth(1).as_deref() == Some("observe-claude") {
        mallee::asks::observe_claude();
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("status-line") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        if let Err(e) = mallee::status_line::run(&args) { eprintln!("{e}"); std::process::exit(1) }
        return;
    }
    // codex's app server, its socket turned into the lines a stream folder holds (mallee_driver::wire::codex)
    if let [_, cmd, run] = &std::env::args().collect::<Vec<_>>()[..] && cmd == "wire-codex" {
        let stdin = std::io::BufReader::new(std::io::stdin());
        // the plan's limits it says on the way are kept for `mallee usage`
        struct Limits(std::io::Stdout, PathBuf);
        impl std::io::Write for Limits {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> { self.0.write(buf) }
            fn flush(&mut self) -> std::io::Result<()> { self.0.flush() }
            // (the bridge writes one message whole)
            fn write_all(&mut self, line: &[u8]) -> std::io::Result<()> {
                if line.windows(10).any(|w| w == b"rateLimits") { let _ = mallee_threads::usage::keep_told(&self.1, line); }
                self.0.write_all(line)
            }
        }
        let home = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".codex"));
        if let Err(e) = mallee_driver::wire::codex::bridge(Path::new(run), stdin, Limits(std::io::stdout(), home)) { eprintln!("{e}"); std::process::exit(1) }
        return;
    }
    if let Ok(mallee) = std::env::current_exe() { mallee_driver::wire::codex::bridge_with(mallee) }
    trace("began");
    if let Err(e) = run() {
        hosted::cooked();
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// A name of the person's own for a tab: an option of its window, so neither the thread's title nor tmux writes over
/// it; empty gives the tab its own name back. (No comma in -p or -I: tmux splits them there.)
const RENAME_TAB: [&str; 6] = ["command-prompt", "-p", "Tab name (empty for its own):", "-I", "#{@mallee_name}", "set-option -w @mallee_name \"%%%\""];

// Use the same rule on both sides of a shell/chat switch.
const GO_LEFT: [&str; 5] = ["if-shell", "-F", "#{==:#{window_panes},1}", "previous-window", "select-pane -L"];
const GO_RIGHT: [&str; 5] = ["if-shell", "-F", "#{==:#{window_panes},1}", "next-window", "select-pane -R"];

fn shell_prefixes(keys: &keys::Keys) -> impl Iterator<Item = String> + '_ {
    keys.pane_prefixes().filter_map(|key| match key {
        (KeyCode::Char(c), KeyModifiers::CONTROL) if c.is_ascii_lowercase() => Some(format!("C-{c}")),
        (KeyCode::Char(c), KeyModifiers::ALT) if c.is_ascii_alphanumeric() => Some(format!("M-{c}")),
        (KeyCode::F(n), KeyModifiers::NONE) => Some(format!("F{n}")),
        _ => None,
    })
}

fn status_right_format(shortcut: &str) -> String {
    if shortcut.is_empty() {
        "#{?#{e|>:#{client_width},80},  + New tab ▾  ,  + ▾  }".to_owned()
    } else {
        format!("#{{?#{{e|>:#{{client_width}},80}},  + New tab ▾#[fg=colour117 nobold]  {shortcut}  ,  + ▾  }}")
    }
}

/// The private host handles these actions while a shell, rather than Mallee, has the keyboard.
fn shell_keys(host: &mut Command, keys: &keys::Keys) {
    use KeyCode::*;
    let shortcut = keys.shortcut("prefix c").replace('#', "##").replace(',', "#,").replace('}', "#}");
    host.args([";", "set", "-g", "status-right", &status_right_format(&shortcut)]);
    let mut prefixes = shell_prefixes(keys).peekable();
    if prefixes.peek().is_none() { return; }
    for prefix in prefixes {
        host.args([";", "bind-key", "-n", &prefix, "if-shell", "-F",
                   "#{m/r:^(bash|zsh|sh|fish|dash|ksh|nu)$,#{pane_current_command}}",
                   "switch-client -T mallee-shell", &format!("send-keys {prefix}"),
                   ";", "bind-key", "-T", "mallee-shell", &prefix, "send-keys", &prefix]);
    }
    let mut bind = |key: &str, cmd: &[&str]| {
        host.args([";", "bind-key", "-T", "mallee-shell", "--", key]).args(cmd);
    };
    for (key, action) in keys.panes.bindings() {
        let key = match key { Char(c) => c.to_string(), _ => format!("{key:?}") };
        let cmd: &[&str] = match action {
            Char('c') => &["mallee-new"],
            Char('p') => &["previous-window"],
            Char('n') => &["next-window"],
            Char('l') => &["last-window"],
            Char(',') => &RENAME_TAB,
            Char('|') => &["split-window", "-h", "-c", "#{pane_current_path}"],
            Char('-') => &["split-window", "-v", "-c", "#{pane_current_path}"],
            Left => &GO_LEFT,
            Right => &GO_RIGHT,
            Up => &["select-pane", "-U"],
            Down => &["select-pane", "-D"],
            Char('o') => &["select-pane", "-t", ":.+"],
            Char('z') => &["resize-pane", "-Z"],
            Char('!') => &["break-pane"],
            Char('q') => &["display-panes"],
            Char('[') => &["copy-mode"],
            _ => continue,
        };
        bind(&key, cmd);
    }
    for n in 0..=9 { bind(&n.to_string(), &["select-window", "-t", &format!(":{n}")]); }
}

/// The socket of mallee's own host, when this mallee runs in it: never an inherited or nested tmux.
fn own_host() -> Option<String> {
    let (Ok(name), Ok(tmux)) = (std::env::var("MALLEE_UI_HOST"), std::env::var("TMUX")) else { return None };
    let socket = tmux.rsplitn(3, ',').nth(2)?;
    (name.starts_with("mallee-ui-") && Path::new(socket).file_name() == Some(name.as_ref())).then(|| socket.to_string())
}

/// Where the hosts' sockets are.
fn host_folder() -> PathBuf {
    let tmp = std::env::var_os("TMUX_TMPDIR").filter(|d| !d.is_empty()).unwrap_or_else(|| "/tmp".into());
    PathBuf::from(tmp).join(format!("tmux-{}", rustix::process::getuid().as_raw()))
}

/// Whether this terminal is shown in a mallee host already: a tab of it, or a session of the agents' server open in
/// one of its tabs. The name in MALLEE_UI_HOST alone says nothing: a tmux server hands it on to every shell long
/// after that host is gone. Only the terminal nearest to this one is looked at, and only hosts whose sockets are
/// where this one's would be; a session open both in a host and outside counts as in it.
fn in_a_host() -> bool {
    if own_host().is_some() { return true; }
    let (Ok(tmux), Ok(pane)) = (std::env::var("TMUX"), std::env::var("TMUX_PANE")) else { return false };
    let Some(socket) = tmux.rsplitn(3, ',').nth(2) else { return false };
    // a server that doesn't answer must not hold the start
    let ttys = |socket: &Path, args: &[&str]| {
        let socket = socket.to_string_lossy();
        let mut argv = vec!["tmux", "-S", &*socket];
        argv.extend(args);
        let said = mallee_machines::machines::run(&mallee_machines::Where::Here, &argv, Some(Duration::from_secs(1)));
        said.unwrap_or_default().lines().filter(|l| !l.is_empty()).map(String::from).collect::<Vec<_>>()
    };
    let clients = ttys(Path::new(socket), &["list-clients", "-t", &pane, "-F", "#{client_tty}"]);
    if clients.is_empty() {
        // begun before a tab attaches to it (alone::start_in), or drawn from its screen (a Terminal tab, a job)
        let real = |p: &str| std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
        return real(socket) == real(&mallee_mux::tmux::socket());
    }
    let hosts = std::fs::read_dir(host_folder()).into_iter().flatten().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("mallee-ui-"));
    hosts.into_iter().any(|host| ttys(&host.path(), &["list-panes", "-a", "-F", "#{pane_tty}"]).iter().any(|tty| clients.contains(tty)))
}

fn reload_host(setup: impl FnOnce(&mut Command)) -> Result<(), String> {
    // Only the server created by this launch. Never modify an inherited or nested tmux.
    let Some(socket) = own_host() else { return Ok(()) };
    let socket = socket.as_str();
    let mut host = Command::new("tmux");
    host.args(["-S", socket]);
    setup(&mut host);
    let out = host.output().map_err(|e| e.to_string())?;
    if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()); }
    Ok(())
}

fn reload_shell_keys(old: &keys::Keys, next: &keys::Keys) -> Result<(), String> {
    reload_host(|host| {
        host.args(["unbind-key", "-q", "-a", "-T", "mallee-shell"]);
        for key in shell_prefixes(old) { host.args([";", "unbind-key", "-q", "-n", &key]); }
        shell_keys(host, next);
    })
}

/// The host tab's title words: sanitized so nothing in them begins a tmux style, format or shell command.
fn tab_label(app: &App) -> String {
    let mut label = String::new();
    // the agent's own name for the conversation ("Mallee issue #11") over the first words it was given,
    // which a lead's task opens the same way each time ("You are the lead on ONE …")
    if let Some(task) = app.active_title() {
        label.extend(task.chars().filter(|c| !c.is_control()).take(64));
    } else if app.is_koala() {
        label.push_str("Mallee");
    } else {
        let place = app.session.root.file_name().unwrap_or_default().to_string_lossy();
        label.push_str(&format!("{} · {place}", app.session.agent));
    }
    unstyled(label)
}

/// Without "#[", "#{" or "#(", which tmux reads as a style, format or shell command even doubled.
fn unstyled(mut label: String) -> String {
    loop {
        let next = label.replace("#[", "[").replace("#{", "{").replace("#(", "(");
        if next == label { return label; }
        label = next;
    }
}

fn tmux_esc(expr: &str) -> String {
    format!(r"#{{s|[#]|\0\0|:{expr}}}")
}

/// State sign in a host tab: always two cells (sign + space) so the tab width never jumps when state changes.
fn tmux_state_sign(accent: &str, text_style: &str) -> String {
    let cases = [
        ("blocked", format!("#[fg=colour220 bold]◆#[{text_style}] ")),
        ("failed", format!("#[fg=colour203]✕#[{text_style}] ")),
        ("working", format!("#[fg={accent}]●#[{text_style}] ")),
        ("done", format!("#[fg=colour114]✓#[{text_style}] ")),
    ];
    cases.into_iter().rev().fold("  ".to_owned(), |rest, (state, mark)| {
        format!("#{{?#{{==:#{{@mallee_tab_state}},{state}}},{mark},{rest}}}")
    })
}

/// Host window tab format for tmux: agent tabs (optional number/sign/project + title + agent/machine), machines, shells.
fn tmux_tab_format(current: bool, accent: &str, layout: &tui::Layout) -> String {
    let text_style = if current { "fg=colour255 bold" } else { "fg=colour250 nobold" };
    let number = if layout.tabs_number {
        format!("#[fg=colour246 nobold]#{{window_index}} #[{text_style}]")
    } else {
        String::new()
    };
    let sign = if layout.tabs_state { tmux_state_sign(accent, text_style) } else { String::new() };
    let project = if layout.tabs_project {
        format!("#{{?@mallee_tab_project,#[fg=colour246 nobold]{} #[{text_style}],}}", tmux_esc("#{@mallee_tab_project}"))
    } else {
        String::new()
    };
    // Double literal hashes after measuring, so e.g. #42 neither moves × nor injects tmux styles.
    let title = match layout.tabs_width {
        0 => tmux_esc("#{?@mallee_name,#{@mallee_name},#{@mallee_tab}}"),
        w => {
            let mid = w.min(17);
            let narrow = w.min(11);
            let width = format!("#{{?#{{e|>:#{{client_width}},80}},{w},#{{?#{{e|>=:#{{client_width}},60}},{mid},{narrow}}}}}");
            tmux_esc(&format!("#{{=/#{{e|-:{width},1}}/…:#{{?@mallee_name,#{{@mallee_name}},#{{@mallee_tab}}}}}}"))
        }
    };
    let agent = if layout.tabs_agent {
        format!(
            "#{{?#{{&&:#{{e|>:#{{client_width}},80}},#{{@mallee_tab_agent}}}}, #[fg=colour246 nobold]{},}}",
            tmux_esc("#{@mallee_tab_agent}")
        )
    } else {
        String::new()
    };
    let machine = match layout.tabs_machine {
        tui::MachineTag::Off => String::new(),
        tui::MachineTag::Another => format!(
            "#{{?@mallee_tab_machine, #[fg=colour246 nobold]⌂ {},}}",
            tmux_esc("#{@mallee_tab_machine}")
        ),
        tui::MachineTag::Always => format!(
            " #[fg=colour246 nobold]⌂ #{{?@mallee_tab_machine,{},this computer}}",
            tmux_esc("#{@mallee_tab_machine}")
        ),
    };
    let zoomed = "#{?window_zoomed_flag,⊕ ,}";
    let mallee_tab = format!("{number}{sign}{project}{title}{agent}{machine}");
    let quiet_style = if current { "fg=colour255 bold" } else { "fg=colour246 nobold" };
    let machine_tab = format!("#[{quiet_style}]⌂ {}", tmux_esc("#{s|^.*@||:#{window_name}}"));
    let shell_folder = format!("#{{?#{{e|>:#{{client_width}},80}}, {},}}", tmux_esc("#{b:pane_current_path}"));
    let shell_tab = format!("#[{quiet_style}]$ {}{shell_folder}", tmux_esc("#{window_name}"));
    let fallback = tmux_esc("#{b:pane_current_path}");
    let named = format!("#[{quiet_style}]{}", tmux_esc("#{@mallee_name}"));
    let other = format!("#{{?@mallee_name,{named},#{{?#{{m:*@*,#{{window_name}}}},{machine_tab},#{{?#{{m/i:mallee,#{{window_name}}}},{fallback},{shell_tab}}}}}}}");
    format!("  {zoomed}#{{?@mallee_tab,{mallee_tab},{other}}}")
}

/// tmux 3.4's top row with dim ‹ and › list markers when windows clip past the edge.
/// (tmux 3.4 has no format variable for the number of clipped windows.)
fn status_row(layout: &tui::Layout) -> String {
    let mut s = String::from("\
#[align=left range=left #{E:status-left-style}]#[push-default]#{T;=/#{status-left-length}:status-left}#[pop-default]#[norange default]\
#[list=on align=#{status-justify}]#[list=left-marker]#[fg=colour246]‹ #[list=right-marker]#[fg=colour246] ›\
#[list=on]#{W:#[range=window|#{window_index} #{E:window-status-style}]#[push-default]#{T:window-status-format}#[pop-default]#[norange default],\
#[range=window|#{window_index} list=focus #{E:window-status-current-style}]#[push-default]#{T:window-status-current-format}#[pop-default]#[norange list=on default]}");
    if layout.tabs_new_button {
        s.push_str("#[nolist align=right range=right #{E:status-right-style}]#[push-default]#{T;=/#{status-right-length}:status-right}#[pop-default]#[norange default]");
    } else {
        s.push_str("#[nolist]");
    }
    s
}

/// State shown on the host tab: asking (it or a sub), its own failure, working (it or a sub), a sub's failure, done, idle.
fn host_tab_state(own: Option<sub::State>, subs: &[&str]) -> &'static str {
    if own == Some(sub::State::Waiting) || subs.contains(&"asks") { "blocked" }
    else if own == Some(sub::State::Failed) { "failed" }
    else if own == Some(sub::State::Working) || subs.contains(&"working") { "working" }
    else if subs.contains(&"failed") || subs.contains(&"ended") { "failed" }
    else if own == Some(sub::State::Done) { "done" }
    else { "idle" }
}

/// Arguments for updating a pane's host tab options; `@mallee_tab` stays last so a trailing ';' never splits a command.
#[allow(clippy::too_many_arguments)]
fn host_tab_args(socket: &str, pane: &str, checkout: &std::ffi::OsStr, tab_state: &str, agent: &str, project: &str, machine: &str, tab: &str) -> Vec<std::ffi::OsString> {
    vec![
        "-S".into(), socket.into(), "set".into(), "-pq".into(), "-t".into(), pane.into(), "@mallee_checkout".into(), checkout.to_os_string(),
        ";".into(), "set".into(), "-pq".into(), "-t".into(), pane.into(), "@mallee_tab_state".into(), tab_state.into(),
        ";".into(), "set".into(), "-pq".into(), "-t".into(), pane.into(), "@mallee_tab_agent".into(), agent.into(),
        ";".into(), "set".into(), "-pq".into(), "-t".into(), pane.into(), "@mallee_tab_project".into(), project.into(),
        ";".into(), "set".into(), "-pq".into(), "-t".into(), pane.into(), "@mallee_tab_machine".into(), machine.into(),
        ";".into(), "set".into(), "-pq".into(), "-t".into(), pane.into(), "@mallee_tab".into(), tab.into(),
    ]
}

/// The strip, shell and Mallee all open the same chooser. A popup can handle a click
/// without tmux's display-menu treating the opening button release as a selection.
fn new_tab_menu(exe: &str) -> String {
    let exe = exe.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$");
    // tmux rejects an oversized popup and only accepts literal dimensions.
    let fits = |w: u16, h: u16| format!("#{{&&:#{{e|>=:#{{client_width}},{w}}},#{{e|>=:#{{client_height}},{h}}}}}");
    let (whole, small) = (fits(44, 21), fits(40, 14));
    let popup = format!(r##"-E -x R -y S -T " New tab " -d "{}" "{exe}" --tab-menu"##, popups::TAB_FOLDER);
    format!(r#"mallee-new=if-shell -F "{whole}" {{ display-popup -w 44 -h 20 {popup} }} {{ if-shell -F "{small}" {{ display-popup -w 40 -h 13 {popup} }} {{ display-popup -w 34 -h 11 {popup} }} }}"#)
}

fn shell_style(host: &mut Command, layout: &tui::Layout) {
    use tui::Bar;
    let accent = if layout.accent.is_empty() { "colour117" } else { &layout.accent };
    let accent = view::lit_tmux(layout.theme, accent);
    let accent = accent.as_str();
    let bg = view::background(layout.background).map_or("default".to_owned(), |c| c.to_string());
    let base = format!("bg={bg},fg=default");
    let tab = tmux_tab_format(false, accent, layout);
    let current_tab = tmux_tab_format(true, accent, layout);
    let row = status_row(layout);
    let position = if layout.tabs == Bar::Bottom { "bottom" } else { "top" };
    let rows = if layout.new_layout { "off" } else { match layout.tabs { Bar::Top => "2", Bar::Bottom => "on", Bar::Hidden => "off" } };
    let args: &[&str] = &["set", "-g", "status-position", position,
               ";", "set", "-g", "status", rows,
               ";", "set", "-g", "status-format[0]", &row,
               ";", "set", "-g", "status-format[1]", " ",
               ";", "set", "-g", "status-style", &base,
               ";", "set", "-g", "status-left", "",
               ";", "set", "-g", "status-right-style", "fg=colour255,bg=#2a343f,bold",
               ";", "set", "-gw", "window-status-style", "fg=colour250",
               ";", "set", "-gw", "window-status-current-style", "fg=colour255,bg=#35414d,bold",
               ";", "set", "-gw", "window-status-format", &format!("{tab}   "),
               ";", "set", "-gw", "window-status-current-format", &format!("{current_tab}#[range=left fg={accent}] × #[norange]"),
               ";", "set", "-gw", "window-style", &base,
               ";", "set", "-gw", "window-active-style", &base,
               ";", "set", "-gwq", "popup-style", &base,
               ";", "set", "-gwq", "popup-border-lines", "rounded",
               ";", "set", "-gwq", "popup-border-style", &format!("fg={accent},bg={bg}"),
               ";", "set", "-gw", "pane-border-style", &format!("fg=colour240,bg={bg}"),
               ";", "set", "-gw", "pane-active-border-style", &format!("fg={accent},bg={bg}"),
               // Reserve two real cells per pane without changing shell prompts or obscuring output.
               ";", "set", "-gwq", "pane-scrollbars-position", "left",
               ";", "set", "-gwq", "pane-scrollbars-style", &format!("fg={bg},bg={bg},width=1,pad=1"),
               ";", "set", "-gwq", "pane-scrollbars", "on"];
    host.args(args.iter().map(|a| view::lit_tmux(layout.theme, a)));
}

/// koala's home, made ready, entered; the repository mallee was run in, so work said without a place is done there.
fn enter_koala() -> Result<PathBuf, String> {
    let repo = PathBuf::from(sub::root()?);
    let dir = mallee::session::koala_home()?;
    std::env::set_current_dir(&dir).map_err(|e| format!("mallee: koala's home: {e}"))?;
    Ok(repo)
}

/// Give a bare terminal a host for tabs and splits. Keep the agent socket independent
/// so closing the last UI pane doesn't take the worktree's agents with it.
fn standalone_host(args: &[String]) -> Result<bool, String> {
    // in your own tmux too: mallee's host opens inside its pane, its tabs and keys apart from yours.
    // Not inside a mallee host already, nor when told to start right here (MALLEE_START=here).
    let inside = std::env::var_os("TMUX").is_some_and(|v| !v.is_empty());
    if (inside && (std::env::var("MALLEE_START").as_deref() == Ok("here") || in_a_host()))
        || mux::under() != mallee_mux::Mux::Tmux
    {
        return Ok(false);
    }
    let name = format!("mallee-ui-{:x}", getrandom::u64().map_err(|e| e.to_string())?);
    let exe = mallee::executable().map_err(|e| e.to_string())?;
    let mut host = Command::new("tmux");
    // Kitty placeholders carry the image id as a 24-bit foreground colour.
    if std::env::var("TERM").is_ok_and(|t| t.contains("kitty") || t.contains("ghostty")) {
        host.args(["-T", "RGB"]);
    }
    // tmux in tmux: the new server is told it is not nested
    host.env_remove("TMUX").env_remove("TMUX_PANE");
    host.env("MALLEE_UI_HOST", &name).env("MALLEE_MUX_TMUX_SOCKET", mallee_mux::tmux::socket())
        .args(["-u", "-L", &name, "-f", "/dev/null", "new-session", "-s", &name, "-n", "Mallee"])
        .arg(format!("exec {} {}", tmux::quote(&exe.to_string_lossy()), mallee_machines::run::shell_join(args)))
        .args([";", "set", "-g", "prefix", "None",
               ";", "set", "-g", "mouse", "on",
               ";", "set", "-gwq", "allow-passthrough", "on",
               ";", "set", "-s", "escape-time", "10",
               ";", "set", "-g", hosted::OPENER, &std::process::id().to_string(),
               // a mallee behind asks for less (attention.rs)
               ";", "set", "-s", "focus-events", "on",
               ";", "set", "-s", "extended-keys", "on",
               // Crossterm reads Shift+Enter as CSI-u. Older tmux lacks this option.
               ";", "set", "-sq", "extended-keys-format", "csi-u",
               // On hosts with scrollbars, the shell gutter is empty space, not a scroll control.
               ";", "if-shell", "-F", "#{pane-scrollbars}",
               "unbind-key -nq MouseDown1ScrollbarUp ; unbind-key -nq MouseDown1ScrollbarDown ; unbind-key -nq MouseDrag1ScrollbarSlider",
               ";", "set", "-s", "command-alias[90]", &new_tab_menu(&exe.to_string_lossy())]);
    // A separate tmux client sees an existing popup instead of queueing a second one behind it.
    // tmux counts quick presses even when they land on different tabs or controls.
    for click in ["MouseDown1", "SecondClick1", "TripleClick1"] {
        host.args([";", "bind-key", "-n", &format!("{click}Status"), "switch-client", "-t", "=",
                   ";", "bind-key", "-n", &format!("{click}StatusLeft"), "confirm-before", "-p",
                   "#{?#{e|>:#{window_panes},1},Close all #{window_panes} panes in tab?,Close this tab?} [y/N]", "kill-window",
                   ";", "bind-key", "-n", &format!("{click}StatusRight"), "run-shell", "-b", "exec tmux mallee-new"]);
    }
    host.arg(";");

    shell_style(&mut host, &tui::load().unwrap_or_default());
    shell_keys(&mut host, &keys::Keys::read().0);
    hosted::cooked();
    let status = host.status().map_err(|e| format!("mallee: could not start tmux: {e}"))?;
    // tmux leaves the socket after its last pane exits. Never unlink a detached session.
    let socket = host_folder().join(&name);
    // its last tab closed, this client ends a moment before the server does: one with no session left is let go first
    let ending = || Command::new("tmux").arg("-S").arg(&socket).arg("list-sessions").output().is_ok_and(|o| o.stdout.is_empty())
        && std::os::unix::net::UnixStream::connect(&socket).is_ok();
    let since = Instant::now();
    while ending() && since.elapsed() < Duration::from_secs(1) { thread::sleep(Duration::from_millis(10)); }
    match std::os::unix::net::UnixStream::connect(&socket) {
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => { let _ = std::fs::remove_file(socket); }
        // it stays for as long as it was told how to come back: not when the terminal is what went. Marked
        // before the words, so none reads them of a host that may end; taken off where they weren't said
        Ok(_) => if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
            let mark = |args: &[&str]| Command::new("tmux").arg("-S").arg(&socket).args(args).status().is_ok_and(|s| s.success());
            if mark(&["set", "-g", hosted::TOLD, "1"])
                && std::io::Write::write_all(&mut std::io::stderr(), format!("Resume with tmux -L {name} attach\n").as_bytes()).is_err()
            {
                mark(&["set", "-gu", hosted::TOLD]);
            }
        },
        _ => {}
    }
    if !status.success() { return Err(format!("mallee: tmux exited with {status}")); }
    Ok(true)
}

fn run() -> Result<(), String> {
    let all: Vec<String> = std::env::args().skip(1).collect();
    if all == ["--tab-menu"] && own_host().is_some() {
        return popups::tab_menu();
    }
    if all.first().is_some_and(|a| a == "layout") {
        return tui::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "keys") {
        return key_cli::run(&all[1..]);
    }
    if matches!(all.first().map(String::as_str), Some("--version" | "-V" | "version" | "update")) {
        return update::run(&all).map_err(|e| format!("mallee: {e}"));
    }
    if all.first().is_some_and(|a| a == "context") {
        return mallee::context::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "machine") {
        use mallee::remote::machine;
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let repo = || mallee_branches::Repo::open(&cwd).map(|r| r.root.to_string_lossy().into_owned());
        let args: Vec<_> = all[1..].iter().map(String::as_str).collect();
        match args.as_slice() {
            [] | ["list"] => for m in mallee_machines::Store::mallee().all()? {
                let dir = repo().and_then(|root| machine::folder(&root, &m.name)).unwrap_or_default();
                println!("{}\t{}\t{}", m.name, m.ssh, dir);
            },
            ["add", name, ssh] => println!("{}", machine::add(name, ssh)?),
            ["map", name, path] => println!("{}", machine::map(&repo()?, name, Some(path))?),
            ["remove", name] => println!("{}", machine::remove(name)?),
            ["unmap", name] => println!("{}", machine::map(&repo()?, name, None)?),
            ["check", name] => {
                let root = repo()?;
                println!("{}", machine::check(&root, name, &machine::folder(&root, name)?)?);
            }
            _ => return Err("mallee machine [list | add NAME SSH | check NAME | map NAME PATH | unmap NAME | remove NAME]".into()),
        }
        return Ok(());
    }
    if matches!(all.first().map(String::as_str), Some("run" | "jobs" | "logs" | "wait")) {
        let result = mallee::jobs::run(&all);
        // A long wait can attach a control client. Losing it on exit can take down the tmux server.
        mallee_mux::tmux::let_go();
        let code = result?;
        if code != 0 { std::process::exit(code); }
        return Ok(());
    }
    if let [go, target, flag, id] = all.as_slice() && go == "go" && flag == "--pane" {
        return alone::go_to_pane(target, Some(id));
    }
    if let [go, target] = all.as_slice()
        && go == "go" {
            return alone::go(target);
        }
    if all.first().is_some_and(|a| a == "storage") {
        return mallee::storage::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "manage") {
        return mcp::cli(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "sub") {
        return sub::run(&all[1..]);
    }
    if let [api, flag, tool, id] = all.as_slice() && api == "api" && flag == "--peer-tab" {
        return mallee::terminal::peer(tool, id);
    }
    if all.as_slice() == ["api", "--ws"] { return mallee::api::rpc::websocket(); }
    if all.as_slice() == ["api", "--rpc"] { return mallee::api::rpc::stdio(); }
    if all.as_slice() == ["api"] { return mallee::api::stdio(); }
    if all.first().is_some_and(|a| a == "apps") { return mallee::apps::run(&all); }
    if all.first().is_some_and(|a| a == "routine") { return routine::run(&all); }
    if all.first().is_some_and(|a| a == "factory") {
        return factory_cli::run(&all);
    }
    if all.first().is_some_and(|a| a == "memory") {
        return memory::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "notes" || a == "note") {
        return mallee::notes::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "design" || a == "designs") {
        return mallee::design::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "popup" || a == "popups") {
        return popups::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "show") {
        return show::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "env") {
        return mallee::env::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "thread" || a == "threads") {
        return threads::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "usage") {
        return usage_cmd::run(&all[1..]);
    }
    // the session with no screen, in JSON lines: for any other interface to be built on
    if all.first().is_some_and(|a| a == "serve") {
        return mallee::serve::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "web") {
        return mallee::web::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "mcp") {
        return mcp::run();
    }
    if all.first().is_some_and(|a| a == "agents") {
        return models::run_cli(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "stop") {
        // (a word it doesn't know ends nobody: it can be a slip in --work)
        return if all.len() == 1 { sub::stop_all() } else { mallee::halt::stop_command(&all[1..]) };
    }
    if all.first().is_some_and(|a| a == "lift") {
        return mallee::halt::lift_command(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "halt") {
        return mallee::halt::there_command(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "projects") {
        // the folders mallee has been opened in, alone, the last opened first (mallee keeps them)
        let list = alone::projects(&config_file("projects"));
        if all.iter().any(|a| a == "--json") {
            println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
        } else {
            list.iter().for_each(|p| println!("{p}"));
        }
        return Ok(());
    }
    if all.first().is_some_and(|a| a == "worktree") {
        // what another machine's mallee asks of a worktree here (mallee to mallee)
        println!("{}", alone::run(&all[1..])?);
        return Ok(());
    }
    if all.first().is_some_and(|a| a == "relay") {
        return mallee::relay::run(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "connect") {
        // the phone's key runs this and nothing else, whatever is asked over it. An older mallee takes it for a folder,
        // and its greeting tells the phone that it is too old
        if all[1..] == ["--phone"] {
            mallee::serve::enter_asked()?;
            return mallee::serve::run_with_project(&["--sessions".into(), "--phone".into()], Some(enter_koala()?));
        }
        if all.get(1).is_some_and(|a| a == "--koala") {
            return mallee::serve::run_with_project(&all[2..], Some(enter_koala()?));
        }
        if all.len() > 2 { return Err("mallee connect [<dir> | --koala [--new | --sessions]]".into()); }
        // this repository's worktrees and agents as one stream, for another machine's mallee
        return alone::connect(&alone::home_dir(all.get(1).map_or(".", |d| d.as_str())));
    }
    if all.first().is_some_and(|a| a == "worktrees") {
        // the repository's worktrees and mallee's agents in them, as mallee alone finds them: what another
        // machine's mallee asks this one (mallee to mallee); a folder given as ~/… is under this home
        let dir = alone::home_dir(all.iter().skip(1).find(|a| !a.starts_with('-')).map_or(".", |d| d.as_str()));
        let mut list = alone::worktrees(&dir);
        if all.iter().any(|a| a == "--json") {
            if all.iter().any(|a| a == "--inbox") {
                for w in list.iter_mut().filter(|w| !w.path.contains("/.claude/worktrees/")) {
                    for win in &mut w.windows { InboxPreview::read(win); }
                }
            }
            println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
        } else {
            for w in &list {
                let label = w.label.as_ref().map(|s| format!(" · {s}")).unwrap_or_default();
                println!("{:<14} {:<28} {}{label}", w.name, w.branch, w.path);
            }
        }
        return Ok(());
    }
    if all.first().is_some_and(|a| a == "stack") {
        println!("{}", mallee::stack::run(&all[1..])?);
        return Ok(());
    }
    if all.first().is_some_and(|a| a == "adopt") {
        // `mallee adopt <agent> [--off]`, from its hooks: an agent started by hand in a terminal is mallee's too
        let agent = all.get(1).filter(|a| mux::AGENTS.contains(&a.as_str())).ok_or("mallee adopt <agent> [--off]")?;
        mux::adopt(agent, &mallee::sub::root()?, all.iter().any(|a| a == "--off"));
        return Ok(());
    }
    if all.first().is_some_and(|a| a == "hooks") {
        println!("{}", hooks::run(&all[1..])?);
        return Ok(());
    }
    let args = args()?;
    trace("args");
    // its screen needs a terminal: from a script or a pipe, say so (and what works there) rather than panic
    {
        use std::io::IsTerminal;
        if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
            return Err("mallee: its screen needs a terminal; from a script, mallee sub, mallee thread and mallee memory work (mallee --help)".into());
        }
    }
    mux::missing()?;
    if standalone_host(&all)? { return Ok(()); }
    // mallee's hooks go in by themselves, for every agent here that lacks them
    match hooks::ensure() {
        Ok(put) if !put.is_empty() => eprintln!("mallee: its hooks put into {} (mallee hooks off takes them out)", put.join(", ")),
        Ok(_) => {}
        Err(e) => eprintln!("mallee: hooks: {e}"),
    }
    trace("hooks");
    // the screen at once, the mallee on it while the session opens (its agent's pane found, git asked)
    // koala first: plain `mallee` opens koala's home; the folder it was run in is kept, its work shown there
    let start = std::env::var("MALLEE_START");
    let koala_first = start.as_deref() != Ok("here");
    let local_thread = args.thread.is_some() && start.as_deref() != Ok("koala");
    // before anything is started: what a restart took is offered, once
    sub::back::ask();
    let opened_in = if koala_first && !(args.here || args.dash || args.agent.is_some() || local_thread || args.new || args.say.is_some()) {
        Some(enter_koala()?)
    } else {
        None
    };
    hosted::found();
    let mut terminal = ratatui::init();
    let mut open = mallee::Open { agent: args.agent.clone(), model: args.model.clone(), effort: args.effort.clone(), new: args.new || args.thread.is_some() };
    let project = opened_in.clone();
    // `mallee claude`, no more said: its thread last in hand here
    let again = args.agent.clone().filter(|_| !open.new && !args.dash && args.say.is_none() && args.model.is_none() && args.effort.is_none()
        && std::env::var_os("MALLEE_JOIN").is_none());
    let opening = thread::spawn(move || {
        let last = again.map_or(Ok(None), |a| in_hand::last(&a));
        open.new |= matches!(last, Ok(Some(_)));
        mallee::Session::open_in_project(open, project).map(|s| (s, last))
    });
    while !opening.is_finished() {
        let _ = terminal.draw(|f| view::loading_screen(f, "opening"));
        thread::sleep(Duration::from_millis(40));
    }
    let (opened, last) = match opening.join().unwrap_or_else(|_| Err("mallee: opening it failed".into())) {
        Ok(s) => s,
        Err(e) => {
            hosted::give_back();
            return Err(e);
        }
    };
    let (tx, root, common) = (opened.tx.clone(), opened.root.to_string_lossy().into_owned(), opened.common.clone());
    let jobs_tx = tx.clone();
    thread::spawn(move || {
        let mut last = vec![];
        loop {
            if let Ok(mut jobs) = mallee::jobs::list() {
                jobs.sort_by_key(|j| j.run.started);
                if jobs != last {
                    last = jobs.clone();
                    if jobs_tx.send(Msg::LiveJobs(jobs)).is_err() { return; }
                }
            }
            thread::sleep(Duration::from_secs(2));
        }
    });
    let context_root = opened.root.clone();
    thread::spawn(move || loop {
        mallee::context::refresh(&context_root);
        mallee::attention::wait(Duration::from_secs(30), Duration::from_secs(300));
    });
    let (refresh_projects, refresh) = mpsc::channel();
    let (refresh_machines, refresh_ssh) = mpsc::sync_channel(1);
    let watch = Arc::new(Mutex::new((args.dash || opened.home(), String::new(), Vec::new(), Vec::new())));
    // the repository's worktrees and mallee's agents in them, as mallee finds them every few seconds
    let project = opened_in.as_ref().map_or(root.clone(), |p| p.to_string_lossy().into_owned());
    let launcher = opened_in.is_some() && mallee::api::side::enabled();
    let (wtx, wroot, local_watch) = (tx.clone(), project.clone(), watch.clone());
    thread::spawn(move || {
        // this folder's project is put first among those mallee keeps, off the screen's way (it reads
        // git); the others are places to go
        let cwd = Path::new(&wroot);
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let here = if launcher && alone::app_projects(cwd, vec![], &home, Vec::new).is_empty() {
            String::new()
        } else {
            alone::opened(&config_file("projects"), &wroot)
        };
        let (mut list, mut listed, mut asked) = (vec![], None::<Instant>, false);
        loop {
            let others: Vec<String> = alone::projects(&config_file("projects")).into_iter().filter(|p| *p != here).collect();
            let _ = wtx.send(Msg::Place("projects".into(), serde_json::json!(others)));
            if local_watch.lock().unwrap().0 {
                let _ = wtx.send(Msg::Place("inbox".into(), serde_json::json!(alone::inbox(&others))));
            }
            // Active agents keep their status current even when this window is not in front.
            let every = Duration::from_secs(10);
            if asked || listed.is_none_or(|t| t.elapsed() >= every) {
                let (_, current, _, mut visible) = local_watch.lock().unwrap().clone();
                visible.push(std::fs::canonicalize(&current).unwrap_or_else(|_| current.into()).to_string_lossy().into_owned());
                (list, listed) = (if asked { alone::worktrees(&wroot) } else { alone::worktrees_polled(&wroot, &visible) }, Some(Instant::now()));
            } else {
                alone::refresh_windows(&mut list);
            }
            let said = serde_json::to_value(&list).unwrap_or_default();
            if wtx.send(Msg::Place("worktrees".into(), said)).is_err() {
                return;
            }
            asked = match refresh.recv_timeout(Duration::from_secs(10)) {
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                said => said.is_ok(),
            };
        }
    });
    // every other machine's own stream (mallee connect there), each kept open and heard as it changes
    let (mtx, mroot) = (tx.clone(), project);
    let _ = mtx.send(Msg::Place("checking".into(), serde_json::Value::Null));
    thread::spawn(move || alone::follow_machines(&mroot, refresh_ssh, move |machines| {
        mtx.send(Msg::Place("machines-inbox".into(), serde_json::to_value(machines).unwrap_or_default())).is_ok()
    }));
    let home = std::env::var("HOME").unwrap_or_default();
    let place = match root.strip_prefix(&home) {
        _ if opened_in.is_some() => "Mallee".to_string(),
        Some(rest) if !home.is_empty() => format!("~{rest}"),
        _ => root.clone(),
    };
    // the repository's files, for @: read after mallee is up, not before
    let files = Arc::new(Mutex::new(Vec::new()));
    list_files(files.clone(), PathBuf::from(&root));
    let repo = root.rsplit('/').next().unwrap_or("").split('.').next().unwrap_or("").to_string();
    let root = PathBuf::from(root);
    // links in the thread: the repository's files and its reviews
    let _ = view::LINK_ROOT.set((root.clone(), common.join("mallee-review/reviews")));
    asks::IN_TERMINAL.store(true, std::sync::atomic::Ordering::Relaxed);
    trace("app built");
    let layout = tui::load();
    let layout_error = layout.as_ref().err().cloned();
    let layout = layout.unwrap_or_default();
    view::use_accent(&layout.accent);
    view::use_theme(layout.theme);
    let mut app = App::new(opened, layout, files, watch, refresh_machines, refresh_projects);
    (app.repo, app.place, app.opened_in, app.koala_first, app.inbox_checking) = (repo, place, opened_in.clone(), koala_first, args.dash);

    if let Some(id) = &args.thread {
        app.frame.selected_koala = app.opened_in.is_some();
        let roots = [app.session.root.to_string_lossy().into_owned()];
        let thread = match readers::find(args.agent.as_deref(), &roots, id) {
            Some(c) => Ok(Some((c, None))),
            None => mallee::wired::live_thread(args.agent.as_deref(), &roots[0], id)
                .map(|found| found.map(|(c, pane)| (c, Some(pane)))),
        };
        match thread {
            Ok(Some((c, pane))) => {
                let conv = c.clone();
                // never an empty chat that takes the words meant for it
                match in_hand::free(c) {
                    Ok(h) => match pane {
                        Some(pane) => app.session.take_up_live(h, &pane),
                        None => app.session.take_up(h, false),
                    },
                    Err(e) => app.session.note = e,
                }
                // (another that asked at the same moment may have it)
                match std::mem::take(&mut app.session.note) {
                    note if !app.session.home() || app.session.starting.is_some() => app.session.note = note,
                    e if args.say.is_none() && app.layout.new_layout => {
                        app.session.note = format!("{e} · Ctrl+K search · Ctrl+R read only");
                        app.frame_tick();
                        app.open_panel(false);
                    }
                    e => {
                        hosted::give_back();
                        if app.offers_terminal(&conv) && let Some((pane, _)) = app.offered.take() {
                            // (⌃C closes this)
                            eprintln!("mallee: {e}\n\nEnter opens that {}'s terminal · ⌃C closes this", conv.agent);
                            if std::io::stdin().read_line(&mut String::new()).is_ok_and(|n| n > 0) {
                                tmux::agent_screen(&pane, false)?.status().map_err(|e| format!("mallee: {e}"))?;
                            }
                        // its own tmux would close over the reason
                        } else if app.host_socket.is_some() {
                            eprintln!("mallee: {e}\n\nEnter closes this");
                            let _ = std::io::stdin().read_line(&mut String::new());
                        }
                        return Err(format!("mallee: {e}"));
                    }
                }
            }
            Ok(None) => app.session.note = "That thread is no longer in this checkout".into(),
            Err(e) => app.session.note = e,
        }
    } else if let Ok(Some(h)) = last {
        let conv = h.conv.clone();
        app.session.take_up(h, false);
        if app.session.home() && app.session.starting.is_none() { app.offers_terminal(&conv); }
        if app.session.home() && app.session.starting.is_none() { app.session.note.push_str(" · a new thread here"); }
    } else if !args.dash && args.agent.is_some() {
        app.session.warm_up();
        if let Err(why) = last { app.session.note = format!("{why} · a new thread here"); }
    }
    if let Some(slug) = &args.review { app.show_named_review(slug); }
    // a first task: said as you would say it, which starts the agent with it
    app.session.show_waking();
    if (args.thread.is_none() || app.session.starting.is_some() || app.session.conv.is_some())
        && let Some(say) = args.say.clone().filter(|s| !s.trim().is_empty())
    {
        app.later = Some(Box::new(move |app: &mut App| { app.tell(&say); }));
    }
    // places and the dashboard are mallee's own, there from the start
    app.world = Some(PlaceState::default());
    app.finished = alone::unread(&config_file("unread"), &app.checkout().to_string_lossy());

    // mallee dash: the platform, the dashboard first
    if args.dash {
        app.session.platform = true;
        app.dash = true;
    }
    app.picking = args.pick.is_some();
    match args.pick.as_deref() {
        Some("projects") => app.leader_key('p'),
        Some("machines") => app.open_places(),
        Some(_) => app.leader_key('l'),
        None => {}
    }
    watch_details(app.watch.clone(), app.session.tx.clone());
    mallee::switching::watch();
    hosted::listen(app.host_socket.clone());
    if let Some(socket) = &app.host_socket {
        hosted::sweep(socket);
        hosted::watch(socket.clone(), app.session.root.clone());
    }
    if let Some(e) = layout_error { app.session.note = e; }
    if app.left && !app.layout.new_layout { let _ = app.read_stack(); }
    app.sync_watch();
    // clicks and the wheel come to mallee (shift and drag still selects text in most terminals)
    let _ = ratatui::crossterm::execute!(std::io::stdout(), ratatui::crossterm::event::EnableMouseCapture, ratatui::crossterm::event::EnableBracketedPaste, ratatui::crossterm::event::EnableFocusChange);
    // ⇧↩ told apart from ↩ (a new line, not sent): kitty's keyboard protocol where the terminal speaks it,
    // and xterm's modifyOtherKeys, which is how tmux is asked for its extended keys
    let _ = ratatui::crossterm::execute!(std::io::stdout(), ratatui::crossterm::event::PushKeyboardEnhancementFlags(ratatui::crossterm::event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES));
    print!("\x1b[>4;1m");
    let result = ui(&mut app, &mut terminal);
    // a page whose words could not be kept says so where it can still be read
    if !app.leave_page() { app.session.said_at_end.push(app.session.note.clone()); }
    // it ended among keys just taken: what they wrote is kept too
    if result.is_err() {
        let _ = app.keep_answer();
        if app.overlay == Overlay::None && !app.input.text.is_empty() && !app.input.text.trim_start().starts_with('/') {
            let scope = app.draft_path();
            let _ = drafts::checkpoint(&mut app.draft, &scope, &app.input);
        }
        app.keep_queue();
        app.keep_comment();
    }
    app.save_place();
    // its terminal went and no hang-up was heard: nothing can be put back or said there, where print! would abort
    let mut out = std::io::stdout();
    let gone = std::io::Write::write_all(&mut out, b"\x1b[>4;0m").and_then(|()| std::io::Write::flush(&mut out)).is_err();
    if !gone {
        let _ = ratatui::crossterm::execute!(std::io::stdout(), ratatui::crossterm::event::DisableMouseCapture, ratatui::crossterm::event::DisableBracketedPaste, ratatui::crossterm::event::DisableFocusChange, ratatui::crossterm::event::PopKeyboardEnhancementFlags);
        // another mallee takes this terminal over: raw till then, or what is typed meanwhile is read as lines
        if app.switch_to.is_some() {
            let _ = ratatui::crossterm::execute!(std::io::stdout(), ratatui::crossterm::terminal::LeaveAlternateScreen, ratatui::crossterm::cursor::Show);
        } else {
            hosted::give_back();
        }
    }
    app.session.unfollow();
    // ponytail: one still starting as mallee quits is left open; closed when its launch ends would need the thread waited for
    if let Some(Warm::Ready(.., pane)) = app.session.warm.take() {
        mux::close(&pane);
    }
    if gone {
        // as a hang-up ends it: its agent and shells run on
        mallee_mux::tmux::let_go();
        std::process::exit(129);
    }
    app.close_shells();
    // tmux's client let go of as a client asks (one lost as mallee ends crashes the server of tmux 3.4 to 3.7b)
    mallee_mux::tmux::let_go();
    for l in &app.session.said_at_end {
        eprintln!("mallee: {l}\r");
    }
    if !app.session.home() && !app.stopped_all {
        eprintln!("mallee: {} keeps running (its pane {}); `mallee {}` joins it again, `mallee stop` ends every agent here\r", app.session.agent, app.session.pane(), app.session.agent);
    }
    if let Some((path, thread, review)) = app.switch_to.take() {
        use std::os::unix::process::CommandExt;
        let exe = mallee::executable().map_err(|e| { let _ = ratatui::crossterm::terminal::disable_raw_mode(); hosted::cooked(); e.to_string() })?;
        let mut cmd = Command::new(exe);
        cmd.env(hosted::BORN_RAW, hosted::born());
        if path == config_file("agent") {
            cmd.current_dir(app.checkout()).env("MALLEE_START", "koala");
        } else {
            cmd.current_dir(path).arg("--here");
        }
        if let Some(target) = thread {
            // Begin already identified the provider. Don't wait for unrelated agents' histories.
            if let Some(agent) = target.agent.filter(|a| mallee::agents::AGENTS.contains(&a.as_str())) {
                cmd.arg(agent);
            }
            cmd.args(["--thread", &target.id]);
        }
        if let Some(slug) = review { cmd.args(["--review", &slug]); }
        let why = cmd.exec();
        let _ = ratatui::crossterm::terminal::disable_raw_mode();
        hosted::cooked();
        return Err(why.to_string());
    }
    result
}

/// The wait for what is typed already: at zero, crossterm's reader keeps back what it has read.
const NOW: Duration = Duration::from_micros(100);

/// How often an open review or file list is read again, looked at and not.
const REFRESH: (Duration, Duration) = (Duration::from_secs(3), Duration::from_secs(30));

fn list_files(files: Arc<Mutex<Vec<String>>>, root: PathBuf) {
    thread::spawn(move || {
        let listed = alone::checkout_files(&root).unwrap_or_else(|_| alone::files_under(&root));
        *files.lock().unwrap() = listed;
    });
}

/// Lend this terminal to an editor, shell or Git client until it exits.
fn foreground(terminal: &mut DefaultTerminal, app: &mut App, mut command: Command) -> Result<(), String> {
    use ratatui::crossterm::{event, execute};
    print!("\x1b[>4;0m");
    let _ = execute!(std::io::stdout(), event::DisableMouseCapture, event::DisableBracketedPaste, event::DisableFocusChange, event::PopKeyboardEnhancementFlags);
    hosted::give_back();
    if command.get_current_dir().is_none() { command.current_dir(&app.session.root); }
    mallee::attention::looked(false); // the focus is told to it, not here
    // a view of an agent's terminal, not a program of yours: it goes with mallee when no one can come back to
    // it, as both lose their pane, and is never closed by itself
    let view = command.get_program() == "tmux";
    let result = command.spawn().and_then(|mut child| {
        while view && child.try_wait()?.is_none() {
            app.gives_way();
            thread::sleep(Duration::from_millis(50));
        }
        child.wait()
    });
    if !hosted::over() { mallee::attention::looked(true); }
    *terminal = ratatui::init();
    let _ = execute!(std::io::stdout(), event::EnableMouseCapture, event::EnableBracketedPaste, event::EnableFocusChange, event::PushKeyboardEnhancementFlags(event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES));
    print!("\x1b[>4;1m");
    let _ = terminal.clear();
    match result {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{}: {status}", command.get_program().to_string_lossy())),
        Err(e) => Err(format!("{}: {e}", command.get_program().to_string_lossy())),
    }
}

#[derive(Default)]
struct JobMenu {
    rows: Vec<mallee::job::Job>,
    selected: usize,
    updated: Option<(usize, Instant)>,
}

impl JobMenu {
    fn refresh(&mut self, root: &Path) {
        if self.updated.is_some_and(|(i, t)| i == self.selected && t.elapsed() < Duration::from_secs(1)) { return; }
        let mut rows = match mallee::jobs::list() {
            Ok(rows) => rows,
            Err(e) => {
                self.rows.clear();
                self.selected = 0;
                log(format!("jobs: {e}"));
                self.updated = Some((0, Instant::now()));
                return;
            }
        };
        rows.retain(|j| Path::new(&j.run.wt) == root);
        rows.sort_by_key(|j| std::cmp::Reverse(j.run.started));
        self.selected = self.rows.get(self.selected)
            .and_then(|old| rows.iter().position(|j| j.run.id == old.run.id))
            .or_else(|| rows.iter().position(|j| j.status.live())).unwrap_or(0);
        self.rows = rows;
        self.updated = Some((self.selected, Instant::now()));
    }
}

fn ui(app: &mut App, terminal: &mut DefaultTerminal) -> Result<(), String> {
    let mut ticked = Instant::now();
    // when a key or the mouse last came
    let mut touched = Instant::now();
    // your keys ([terminal] in keys.toml): what it gets wrong, said
    let (keys, wrong) = keys::Keys::read();
    app.keys = keys;
    if !wrong.is_empty() {
        app.session.note = wrong.join(" · ");
    }
    let mut picker_said = app.session.note.clone();
    // read again when it is written (looked at once a second)
    let (mut keys_seen, mut keys_written) = (Instant::now(), keys::Keys::written());
    let mut layout_written = tui::written();
    let host_key = |l: &tui::Layout| {
        (l.tabs, l.background, l.accent.clone(), l.tabs_state, l.tabs_agent, l.tabs_number, l.tabs_project, l.tabs_machine, l.tabs_width, l.tabs_new_button, l.theme)
    };
    let mut host_style = host_key(&app.layout);
    let mut laid = Duration::ZERO;
    // when the screen was last drawn, and whether keys or the mouse came since
    let (mut framed, mut input) = (Instant::now(), true);
    let mut resized: Option<Instant> = None;
    let (mut drawn, mut drawn_turns) = (false, false);
    let opened = Instant::now();
    let mut pictures = false;
    // what the terminal was last told (state and title): told again only when it changes
    let mut told = String::new();
    let mut tabbed = String::new();
    let mut writing = String::new();
    // the picture the review shows: another in the same cells is written whole (see below)
    let mut pictured = String::new();
    let in_tmux = std::env::var_os("TMUX").is_some(); // tmux would take the title for its window's name
    let in_herdr = mux::through_hc();
    let mut looks = mallee::attention::looks();
    app.step = clocks();
    while !app.quit {
        app.gives_way();
        app.pace();
        // someone looks again: what waited is read now
        if looks != mallee::attention::looks() {
            looks = mallee::attention::looks();
            app.refreshed_at = Instant::now().checked_sub(REFRESH.1).unwrap_or(app.refreshed_at);
            let _ = app.refresh_projects.send(());
            app.sidebar.polled = None; // the focus another tab set meanwhile, from the first picture on
        }
        if let Some(start) = app.pending_projects.take() {
            let (here, keys, fill) = (app.checkout().to_path_buf(), app.keys.clone(), app.host_socket.is_none().then(|| view::background(app.layout.background)).flatten());
            match projects::browse(terminal, &here, start, &keys, fill, &mut || app.gives_way()) {
                Ok(Some((path, thread))) => {
                    // pinned and archived may have changed on the page
                    app.pinned = mallee::kept::ids("pinned");
                    app.archived = mallee::kept::ids("archived");
                    match thread {
                        Some(id) if app.session.heads.iter().any(|h| h.id == id) => app.take_up(&id, false),
                        thread => app.open_checkout(path, thread),
                    }
                }
                Ok(None) => {
                    app.pinned = mallee::kept::ids("pinned");
                    app.archived = mallee::kept::ids("archived");
                }
                Err(e) => app.session.note = e,
            }
            let _ = app.refresh_projects.send(());
            terminal.clear().map_err(|e| e.to_string())?;
            app.session.dirty = true;
            continue;
        }
        if let Some((path, line)) = app.editing.take() {
            let editor = std::env::var("EDITOR").ok().filter(|e| !e.trim().is_empty()).unwrap_or_else(|| "nvim".into());
            let mut command = Command::new("sh");
            command.arg("-c").arg(format!("{editor} +{line} \"$1\"")).arg("mallee").arg(path);
            app.foreground = Some(command);
        }
        if let Some(command) = app.foreground.take() {
            if let Err(e) = foreground(terminal, app, command) { app.session.note = e; }
            if app.dash { app.refresh_inbox(); }
            if let Some(r) = app.review.as_mut() {
                r.refresh();
            }
            app.session.dirty = true;
        }
        // (also where the last round ended before its keys)
        app.goes_on();
        app.drain();
        app.goes_on();
        app.frame_tick();
        app.page_tick();
        if pages::factory::turn(app) { app.session.dirty = true; }
        if app.picking {
            // (a click into the sidebar closes the picker, and what is picked there counts too)
            let picks = app.overlay != Overlay::None || app.later.is_some() || app.asking.is_some() || app.switch_to.is_some() || app.foreground.is_some()
                || app.left_at.is_some() || app.page.is_some() || app.sidebar.menu.is_some();
            if picks { picker_said.clone_from(&app.session.note); } else {
                // nothing picked, or it is in another window: this one has no use. One that could not be opened says why here
                app.picking = false;
                let said = !app.session.note.is_empty() && app.session.note != picker_said;
                if app.session.home() && app.session.starting.is_none() && !said { app.quit = true; continue; }
            }
        }
        // (the words of a new thread here are not for a window that only picks)
        if !app.picking { app.put_words_back(); }
        app.follow_thread_tabs();
        app.sync_job_tabs();
        // nothing goes on without a page's words
        if app.switch_to.is_some() && !app.leave_page() { app.switch_to = None; }
        if let Some((path, ..)) = &app.switch_to {
            if !path.is_dir() || !mallee::executable().is_ok_and(|exe| exe.is_file()) {
                app.session.note = format!("Cannot switch to {} · check the folder and Mallee installation", path.display());
                app.switch_to = None;
            } else if let Err(e) = app.keep_yours() {
                app.switch_to = None;
                app.session.note = format!("Cannot switch · {e}");
            } else if matches!(app.session.warm, Some(Warm::Starting(..))) {
                // Keep receiving Warmed so the unused pane can be closed before exec.
                terminal.draw(|f| f.render_widget("Switching checkout…   Esc cancel", f.area())).map_err(|e| e.to_string())?;
                if event::poll(Duration::from_millis(50)).map_err(|e| e.to_string())?
                    && matches!(event::read(), Ok(Term::Key(KeyEvent { code: KeyCode::Esc, .. }))) {
                    app.switch_to = None;
                }
                continue;
            } else {
                break;
            }
        }
        let sent = app.session.sent;
        app.session_settles();
        app.went_down(sent);
        app.watch_reviews();
        app.watch_show();
        app.poll_right();
        // Changes can come from another terminal or editor even when the agent is idle.
        if let Some(r) = app.review.as_mut() {
            r.poll();
            if app.refreshed_at.elapsed() >= mallee::attention::every(REFRESH.0, REFRESH.1) {
                app.refreshed_at = Instant::now();
                r.refresh();
            }
        }
        app.sync_review_tab();
        app.keep_in_hand();
        if let Some((at, opening)) = app.review_slide
            && at.elapsed() >= view::SLIDE
        {
            app.review_slide = None;
            if !opening { app.slid_out(); }
            app.session.dirty = true;
        }
        // the conversation is built again only when it changed, or for the
        // spinner while the agent works or wakes
        // a thread slow to lay out (a long one) only each second: laid out every 200 ms it held the screen
        // most of a turn, and keys and the scroll waited on it
        // spinners and running times are drawn in as frames go (view::live): laid out again only for a running
        // subagent's card, read from its transcript as it goes; a slow thread more seldom still
        let every = if app.session.hand_started.is_some() { 100 } else if laid > Duration::from_millis(40) { 5000 } else { 1000 };
        if (app.session.working() || !app.session.sub_waits.is_empty() || app.session.hand_started.is_some() || app.session.starting.is_some()) && ticked.elapsed() >= Duration::from_millis(every) {
            app.session.dirty = true;
            ticked = Instant::now();
        }
        // pictures on or off now (tmux's terminal in front came or went): the thread laid out again
        if review::pictures() != pictures {
            pictures = !pictures;
            view::clear_lines();
            app.session.dirty = true;
        }
        if keys_seen.elapsed() > Duration::from_millis(250) {
            keys_seen = Instant::now();
            let before = app.session.note.clone();
            let layout_now = tui::written();
            if app.layout_edit.is_none() && layout_now != layout_written {
                let next = tui::load();
                let pending = next.as_ref().is_ok_and(|l| app.layout.new_layout && !l.new_layout && app.editing_frame());
                if !pending { layout_written = layout_now; }
                app.settings_changed();
                match next {
                    Ok(_) if pending => {}
                    Ok(next) if next != app.layout => {
                        app.apply_layout(next);
                        app.session.note = "Layout reloaded".into();
                    }
                    Err(e) => { app.session.note = e; app.session.dirty = true; }
                    _ => {}
                }
            }
            let now = keys::Keys::written();
            if now != keys_written {
                keys_written = now;
                let (next, wrong) = keys::Keys::read();
                app.session.note = if !wrong.is_empty() {
                    wrong.join(" · ")
                } else if let Err(e) = reload_shell_keys(&app.keys, &next) {
                    format!("Could not reload shell keys · {e}")
                } else {
                    app.keys = next;
                    view::clear_lines();
                    app.prefix = false;
                    app.leader = false;
                    "Keys reloaded".into()
                };
                app.session.dirty = true;
            }
            // not what came of a pick: the + menu's window doesn't stay for it
            if app.session.note != before { picker_said.clone_from(&app.session.note); }
        }
        let next_host_style = host_key(&app.layout);
        if host_style != next_host_style {
            if let Err(e) = reload_host(|host| shell_style(host, &app.layout)) {
                app.session.note = format!("Could not update the tab bar · {e}");
            }
            host_style = next_host_style;
        }
        // Measure after a layout reload so the thread and its hit targets change together.
        let size = terminal.size().unwrap_or_default();
        let width = right::main_width(app, size.width);
        app.cols = width;
        // The frame measures the conversation inside its pane, after splitting.
        let reading = if app.uses_frame() { app.reading } else { view::column(app, width).1 };
        let short = size.height < 14;
        if reading != app.reading || short != app.short_window {
            app.short_window = short;
            app.reading = reading;
            app.session.dirty = true;
        }
        let relaid = app.session.dirty;
        if app.session.dirty {
            let t = Instant::now();
            app.layout_thread();
            laid = t.elapsed();
            // a slow thread said where it can be found out (a long conversation, many pictures)
            if t.elapsed() > Duration::from_millis(100) {
                log(format!("the thread took {:?} to lay out: {} lines; most on {}", t.elapsed(), app.shown.len(), view::COSTS.with(|c| c.borrow().clone())));
            }
            app.session.dirty = false;
        }
        // another picture where one was (a design's next page): kitty keeps drawing the old one in
        // placeholder cells only recoloured, so every cell is written again
        let now = app.review.as_ref().filter(|r| r.slug == "picture").map(|r| r.shown_path.clone()).unwrap_or_default();
        if now != pictured {
            if !pictured.is_empty() && !now.is_empty() {
                terminal.clear().map_err(|e| e.to_string())?;
            }
            pictured = now;
        }
        let t = Instant::now();
        let mut copy = None;
        // the checkout's jobs, as its tabs and the status line have them
        if app.jobs.is_some() {
            let here = app.checkout().to_path_buf();
            if let Some(menu) = &mut app.jobs { menu.refresh(&here); }
        }
        // nothing typed or moved, nothing laid out: at most 25 frames a second. Woken every 12 ms while an
        // agent works, to take what it writes at once, it drew the whole screen each time
        let due = input || relaid || framed.elapsed() >= Duration::from_millis(40);
        if due { framed = Instant::now(); }
        // another size is drawn whole by itself, but not one made smaller and back before a look, where what was
        // drawn between is cut: whole once more as the size has settled, not at each step of a window dragged
        if due && resized.is_some_and(|t| t.elapsed() >= Duration::from_millis(100)) {
            resized = None;
            let size = terminal.size().map_err(|e| e.to_string())?;
            terminal.resize(size.into()).map_err(|e| e.to_string())?;
        }
        app.goes_on();
        if due { terminal.draw(|f| {
            if let Some(t) = &mut app.tabs.typing { t.cursor = None; }
            view::draw(app, f);
            // a shell no longer on the screen has the keys no more
            match app.tabs.typing.as_ref().map(|t| t.cursor) {
                Some(Some(at)) if app.help.is_none() && app.layout_edit.is_none() && app.address.is_none() => f.set_cursor_position(at),
                _ => app.tabs.typing = None,
            }
            if let Some(pick) = app.home_pick && !app.home_rows().contains(&pick) { app.home_pick = None; }
            if app.uses_frame() && (app.prefix || app.leader) { frame::menu(app, f); }
            else if app.prefix || app.leader || app.jobs.is_some() { view::workspace_popup(app, f); }
            if app.uses_frame() { app.draw_panel(f); }
            if let Some(help) = &mut app.help { view::help(help, &app.keys, app.layout.vim_keys, f); }
            if let Some(edit) = &app.layout_edit { view::layout_editor(app, edit, f); }
            if let Some(address) = &app.address { browser::draw(address, &app.keys, f); }
            // In another host, paint only Mallee's own cells and leave its tmux settings alone.
            // In a light hosted frame, plain replies would inherit the outer terminal's foreground on white.
            if (app.host_socket.is_none() || (app.layout.new_layout && app.layout.theme == tui::Theme::Light))
                && let Some(bg) = view::background(app.layout.background) {
                view::fill_ground(f.buffer_mut(), bg);
            }
            if let Some(sel) = &app.selection && sel.start != sel.end {
                let text = view::mouse_selection(f, &app.rows.borrow(), sel);
                match &sel.state {
                    SelectionState::Released => copy = Some(text),
                    SelectionState::Copied(old) if *old != text => app.selection = None,
                    _ => {}
                }
            }
            view::lit(f.buffer_mut());
            if app.layout.new_layout && std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
                for cell in &mut f.buffer_mut().content {
                    if !cell.symbol().starts_with('\u{10EEEE}') {
                        cell.fg = ratatui::style::Color::Reset;
                        cell.bg = ratatui::style::Color::Reset;
                        cell.underline_color = ratatui::style::Color::Reset;
                    }
                }
            }
        }).map_err(|e| e.to_string())?;
            app.on_screen();
        }
        app.goes_on();
        if let Some(text) = copy && let Some(sel) = &mut app.selection {
            if !text.is_empty() {
                app.session.note = match nav::copy(&text) {
                    Ok(()) => "copied selection".into(),
                    Err(e) => format!("could not copy: {e}"),
                };
            }
            sel.state = SelectionState::Copied(text);
        }
        // a frame three of the screen's long (50 ms) said, as a slow layout is: scrolling stutters on it
        if t.elapsed() > Duration::from_millis(50) {
            log(format!("a frame took {:?} to draw: {} lines, {} up", t.elapsed(), app.shown.len(), app.scroll));
        }
        if !app.session.live.is_empty() && !std::mem::replace(&mut drawn_turns, true) {
            trace("turns drawn");
        } else if !std::mem::replace(&mut drawn, true) {
            trace("first frame");
        }
        // images the frame placed, sent once each by kitty's graphics: its placeholders show them
        let sending = review::kitty_sending();
        if !sending.is_empty() {
            use std::io::Write;
            let mut out = std::io::stdout();
            let _ = out.write_all(sending.as_bytes()).and_then(|_| out.flush());
        }
        // a sub that asks wants you as the agent does; one at work keeps mallee at work
        let subs: Vec<&str> = app.session.tabs.iter().skip(1).map(|t| t.state).collect();
        let state = if app.session.state.asks.is_some() || subs.contains(&"asks") { "blocked" } else if app.session.working() || subs.contains(&"working") { "working" } else if app.session.done.is_some() { "done" } else { "idle" };
        let mut tell = if in_herdr { herdr::status(state) } else { String::new() };
        if !in_tmux {
            // what the subs do first: the title is cut at 60
            let asked = app.active_title().unwrap_or_default();
            let said = herdr::subs(&subs);
            tell += &herdr::title(&if said.is_empty() { asked } else { format!("{said} · {asked}") });
        }
        if tell != told {
            use std::io::Write;
            let mut out = std::io::stdout();
            let _ = out.write_all(tell.as_bytes()).and_then(|()| out.flush());
            told = tell;
        }
        // its tab on mallee's own strip: state sign, title words, agent name
        if let Some(socket) = &app.host_socket {
            let tab_state = host_tab_state(app.thread_state(), &subs);
            let tab = tab_label(app);
            let agent = unstyled(app.session.agent.clone());
            let project = unstyled(app.sidebar_root().rsplit('/').next().unwrap_or_default().to_owned());
            let machine = app.thread_pane()
                .map(|p| p.machine.as_str())
                .filter(|s| !s.is_empty() && *s != mallee_machines::LOCAL)
                .map(|s| unstyled(s.to_owned()))
                .unwrap_or_default();
            let key = format!("{tab_state}\0{agent}\0{project}\0{machine}\0{tab}");
            if key != tabbed {
                // on its pane: closed, the tab goes back to the window's own name
                if let Ok(pane) = std::env::var("TMUX_PANE") {
                    let _ = Command::new("tmux")
                        .args(host_tab_args(socket, &pane, app.checkout().as_os_str(), tab_state, &agent, &project, &machine, &tab))
                        .output();
                }
                tabbed = key;
            }
        }
        // where unsent words are, for mallee in another tab
        if let Ok(pane) = std::env::var("TMUX_PANE") {
            let words = !app.input.text.trim_start().starts_with('/') && (!app.input.text.trim().is_empty() || !app.input.images.is_empty());
            let now = words.then(|| app.draft_path()).and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned())).unwrap_or_default();
            if now != writing {
                let _ = Command::new("tmux").args(["set", "-pq", "-t", &pane, "@mallee_draft", &now]).output();
                writing = now;
            }
        }
        if let Some(slow) = app.later.take() {
            slow(app);
            continue;
        }
        // what the threads find is taken at once while a thread opens and while the agent writes
        let quick = app.frame.loading_since.is_some() || app.review_slide.is_some() || app.review.as_ref().is_some_and(|r| r.waiting()) || (app.session.live.is_empty() && !app.session.home() && opened.elapsed() < Duration::from_secs(5)) || app.session.working();
        // every event already waiting taken before the next frame: a trackpad's scroll comes many to a
        // frame, and one a frame left them queued, the thread still scrolling after the fingers stopped
        // at rest (nothing typed or moved for 2 s, nothing coming): 4 frames a second, not 10; a key still
        // wakes it at once, and what changes meanwhile shows within a quarter second
        // Keep the home logo moving at 10 fps only while it is on screen and may move.
        let rest = if app.page.as_ref().is_some_and(|(_, page)| page.streaming()) { 65 } else if !app.logo_visible.get() && touched.elapsed() > Duration::from_secs(2) { 250 } else { 100 };
        let mut waiting = event::poll(Duration::from_millis(if quick { 12 } else if app.shell_busy() { 30 } else { rest })).map_err(|e| e.to_string())?;
        if waiting {
            touched = Instant::now();
        }
        let before = (waiting && app.overlay == Overlay::None).then(|| (app.draft_path(), app.input.clone()));
        let scroll_before = app.scroll;
        let places_open = app.overlay == Overlay::Places;
        let inbox_row = app.dash_held.as_ref().map(|r| r.key.clone());
        let mut taken = 0;
        // (a program about to take the window takes the keys after the one that opened it)
        while waiting && taken < 256 && app.switch_to.is_none() && app.pending_projects.is_none() && app.foreground.is_none() {
            taken += 1;
            let mut ev = event::read().map_err(|e| e.to_string())?;
            app.goes_on();
            if let Term::Paste(text) = &mut ev && text.contains('\r') {
                *text = text.replace("\r\n", "\n").replace('\r', "\n");
            }
            App::attend(&ev);
            if let Some(asked) = &mut app.asking
                && (matches!(ev, Term::Paste(_)) || matches!(ev, Term::Key(key) if key.kind == KeyEventKind::Press)) { asked.typed = true; }
            // back in sight, or another size: the terminal may have let go of the pictures; sent again
            if matches!(ev, Term::FocusGained | Term::Resize(..)) {
                review::send_again();
                app.session.dirty = true;
            }
            // a thread in a window of its own, come back to
            if matches!(ev, Term::FocusGained) { app.comes_back(); }
            let behind = app.behind();
            if matches!(ev, Term::Resize(..)) { resized = Some(Instant::now()); }
            if matches!(ev, Term::Paste(_) | Term::FocusLost) { app.home_pick = None; }
            if matches!(ev, Term::Paste(_) | Term::Resize(..) | Term::FocusLost) { app.jobs = None; app.leader = false; app.selection = None; }
            match ev {
                Term::Key(key) if key.kind == KeyEventKind::Press && app.shell_key(key) => {}
                Term::Paste(text) if app.panel_paste(&text) || app.program_paste(&text) || app.task_paste(&text) => {}
                Term::Paste(text) if app.builder_paste(&text) || app.run_paste(&text) || app.picker_paste(&text) || app.document_paste(&text) || app.changes_paste(&text) || app.decision_paste(&text) || app.shell_paste(&text) || app.begin_paste(&text) || app.frame_waiting() => {}
                Term::Key(key) if key.kind == KeyEventKind::Press => {
                    if app.selection.take().is_some() && key.code == KeyCode::Esc { break; }
                    if app.prefix || app.leader {
                        app.key(key)
                    } else if let Some(key) = app.keys.map(key) {
                        app.key(key)
                    }
                }
                Term::Mouse(m) => app.mouse(m),
                Term::FocusLost => app.prefix = false,
                // focus come back from Herdr: beside a review, to the side it was left by (the review's from the
                // right, else the agent), so ⌃L from the sidebar lands on the agent; a click then goes where it lands
                // only a return through the edge mallee was left by: any other (⌘-Tab, a click, another
                // workspace) leaves the keys where they were
                Term::FocusGained if app.review.is_some() => {
                    if let Some(r) = app.review.as_mut() { r.refresh(); }
                    if let Some(right) = app.left_by.take() {
                        app.on_agent = !right;
                        if let Some(r) = app.review.as_mut().filter(|_| right) {
                            r.side = if r.tree_shown.get() { review::Side::Files } else { review::Side::Diff };
                        }
                    }
                }
                Term::Paste(_) if app.address.is_some() => {}
                Term::Paste(text) if app.help.is_some() || app.layout_edit.is_some() => {
                    if let Some(query) = app.layout_edit.as_mut().and_then(|edit| edit.search.as_mut()) {
                        query.insert(text.lines().next().unwrap_or_default());
                        app.layout_input(Hit::LayoutKey(KeyCode::Char('/')));
                    }
                }
                Term::Paste(text) if matches!(app.overlay, Overlay::Ribbon | Overlay::Palette | Overlay::Timeline) => {
                    app.input.insert(text.lines().next().unwrap_or_default());
                    app.filter_changed();
                }
                Term::Paste(text) if app.overlay == Overlay::NewWorktree => app.new_wt.paste(&text),
                Term::Paste(text) if app.overlay == Overlay::Stack => {
                    if app.stack_pr.is_empty() && !text.is_empty() {
                        if app.stack_naming.is_none() { app.overlay_key(KeyCode::Char('n').into()); }
                        app.input.insert(text.lines().next().unwrap_or_default());
                    }
                }
                // over a page nothing is pasted behind it
                Term::Paste(text) if app.page.is_some() => if app.overlay == Overlay::None { app.page_paste(&text); },
                Term::Paste(text) if app.paste_right(&text) => {}
                Term::Paste(_) if app.dash && !app.dash_card && app.overlay == Overlay::None => {
                    app.session.note = "Open a thread before pasting".into();
                }
                Term::Paste(_) if !app.thread_visible() && !app.writing_review() => {}
                Term::Paste(text) if app.overlay == Overlay::None && (app.review.is_none() || app.on_agent) && app.session.state.asks.is_some() && (app.typing_ahead() || !app.box_has_keys()) => {
                    if app.typing_ahead() {
                        if text.is_empty() { app.paste_image(); } else if let Some(image) = dropped_image(&text) { app.input.attach(image); app.edited(); } else { app.paste_ahead(&text); }
                    } else if text.is_empty() || dropped_image(&text).is_some() {
                        app.question.error = Some("Attach images in the next message".into());
                    } else if app.session.own_key().is_some() {
                        // (pasted is never typed on: a number before it only chose)
                        app.question.digits.clear();
                        app.question.type_words(&text);
                    } else {
                        app.words_beside(&text);
                    }
                }
                // a terminal pastes an image as nothing
                Term::Paste(text) if text.is_empty() => app.paste_image(),
                // pasted while a comment is being written in the review: it is the comment's
                Term::Paste(text) if !app.on_agent && app.review.as_mut().is_some_and(|r| r.paste(&text)) => {}
                // an image file dropped in (its path pasted, as a terminal does): attached as ⌃V attaches one
                Term::Paste(text) if dropped_image(&text).is_some() => {
                    app.input.attach(dropped_image(&text).unwrap_or_default());
                    app.edited();
                }
                Term::Paste(text) => {
                    if app.session.state.asks.is_none() { app.question.given = false; }
                    if app.uses_frame() { app.input.paste(&text); } else { app.input.insert(&text); }
                    app.edited();
                }
                _ => {}
            }
            // the thread in hand come back to, from the Inbox, the sidebar, a page or a menu
            if behind && !app.behind() { app.comes_back(); }
            // a digit in the Inbox answers what was last drawn: the row just moved to is drawn before the next key
            if app.dash && app.dash_held.as_ref().map(|r| &r.key) != inbox_row.as_ref() { break; }
            // Measure wrapped rows before handling a navigation key queued with Ctrl+W.
            if !places_open && app.overlay == Overlay::Places { break; }
            waiting = event::poll(NOW).map_err(|e| e.to_string())?;
        }
        input = taken > 0;
        if app.overlay == Overlay::None && app.picker_draft.is_some() { app.close_filter(); }
        // Editing (including paste and cursor motion) brings the inline caret back into view.
        if app.canvas_on() && app.scroll == scroll_before && app.overlay == Overlay::None
            && before.as_ref().is_some_and(|(_, old)| old.at != app.input.at || old.text != app.input.text)
        {
            if app.scroll > app.inline_rows { app.scroll = 0; }
            app.reveal_caret = true;
        }
        if scroll_before != app.scroll { app.save_place(); }
        if app.overlay != Overlay::Palette { app.draft_choices.clear(); }
        if let Some((path, old)) = before
            && app.overlay == Overlay::None
            && path == app.draft_path()
            && (old.text != app.input.text || old.images != app.input.images)
            && !old.text.trim_start().starts_with('/')
            && let Err(e) = drafts::checkpoint(&mut app.draft, &path, &app.input)
        {
            app.session.note = format!("Draft not saved: {e}");
        }
        app.keep_queue();
        app.keep_comment();
    }
    Ok(())
}


/// Now, by the clock that stops while the computer sleeps, and by the one that doesn't.
fn clocks() -> (Instant, SystemTime) { (Instant::now(), SystemTime::now()) }

/// Whether a sent draft has its turn among these. One with no time is it only where it is known to have come `since`:
/// with a higher number than that. Else it can't be known, and you choose.
fn has_turn<'a>(draft: &drafts::Draft, input: &compose::Composer, mut turns: impl Iterator<Item = &'a Turn>, since: Option<u64>) -> bool {
    let body = input.clone().sent();
    turns.any(|t| t.kind == "asked" && draft.before(&t.at).unwrap_or(since.is_some_and(|n| t.n > n)) && says(&t.text, &body))
}

/// Whether a message is these words. A comment on the plan, an ask for one and a handoff are said with more around them.
fn says(message: &str, words: &str) -> bool {
    let is = |said: &str| said.trim() == words.trim();
    is(message) || matches!(mallee::plan::said(message), Some(Said::Comment { words, .. } | Said::Asked(words)) if is(words))
        || handoff::said(message).is_some_and(is)
}

/// Whether a file in the reviews' folder is a review of `root`'s: a review (a pull request's
/// description is kept there too), opened in this worktree, as every worktree's reviews share one folder.
/// One that names no worktree (a pull request's) is anyone's.
fn ours(review: &serde_json::Value, root: &std::path::Path) -> bool {
    review["target"].is_object() && review["target"]["worktree"].as_str().filter(|w| !w.is_empty()).is_none_or(|w| root.starts_with(w))
}

/// What is said, from a little before where `word` is (any case), so the match shows in a short row.
fn near(said: &str, word: &str) -> String {
    let at = said.to_lowercase().find(&word.to_lowercase()).unwrap_or(0);
    // ponytail: lowercasing keeps byte places for ASCII; a match past other letters starts at a char boundary at or before it
    let from = said.char_indices().map(|(i, _)| i).take_while(|&i| i + 24 <= at).last().unwrap_or(0);
    if from == 0 { said.to_string() } else { format!("…{}", &said[from..]) }
}

#[cfg(test)]
mod killed;
#[cfg(test)]
mod plan_comments;
#[cfg(test)]
mod dash_moves;

#[cfg(test)]
mod sizes;

#[cfg(test)]
mod tests {
    #[test]
    fn a_tabs_words_begin_no_style() {
        for (title, tab) in [
            ("Review #[bg=red] #3", "Review [bg=red] #3"),
            ("##[x", "[x"),
            ("#{pane_id}", "{pane_id}"),
            ("#(id)", "(id)"),
            ("##{x}", "{x}"),
            ("#42", "#42"),
        ] {
            assert_eq!(super::unstyled(title.into()), tab);
        }
    }

    #[test]
    fn top_tab_format_is_balanced_and_has_state_shell_and_machine_marks() {
        let balanced = |s: &str| {
            let mut depth = 0isize;
            for ch in s.chars() {
                if ch == '{' { depth += 1; }
                else if ch == '}' { depth -= 1; assert!(depth >= 0, "extra closing brace in {s}"); }
            }
            assert_eq!(depth, 0, "unbalanced braces in {s}");
        };
        // tmux splits a prompt and its first words at a comma
        assert!(!super::RENAME_TAB[..5].iter().any(|a| a.contains(',')));
        let def = crate::tui::Layout::default();
        for current in [false, true] {
            let fmt = super::tmux_tab_format(current, "#87c0ba", &def);
            balanced(&fmt);
            for mark in ["#[fg=colour220 bold]◆", "#[fg=colour203]✕", "#[fg=#87c0ba]●", "#[fg=colour114]✓", "⌂ ", "$ "] {
                assert!(fmt.contains(mark), "missing {mark:?} in {fmt}");
            }
            assert!(fmt.contains("@mallee_tab_agent"), "missing agent slot in {fmt}");
            assert_eq!(fmt.matches("?@mallee_name,").count(), 2, "a name of your own wins on a thread's tab and on a shell's: {fmt}");
            assert!(fmt.contains(r"s|[#]|\0\0|"), "missing hash escaping in {fmt}");
            assert!(!fmt.contains("#{window_index}") && !fmt.contains("@mallee_tab_project") && !fmt.contains("this computer"), "{fmt}");
        }
        // Optional fields only appear when asked; braces stay balanced across all combinations.
        for state in [false, true] {
            for agent in [false, true] {
                for number in [false, true] {
                    for project in [false, true] {
                        for machine in [crate::tui::MachineTag::Off, crate::tui::MachineTag::Another, crate::tui::MachineTag::Always] {
                            for width in [0u16, 10, 25, 40] {
                                for new_btn in [false, true] {
                                    let l = crate::tui::Layout {
                                        tabs_state: state, tabs_agent: agent, tabs_number: number,
                                        tabs_project: project, tabs_machine: machine, tabs_width: width,
                                        tabs_new_button: new_btn, ..def.clone()
                                    };
                                    for current in [false, true] {
                                        let fmt = super::tmux_tab_format(current, "#87c0ba", &l);
                                        balanced(&fmt);
                                        assert_eq!(fmt.contains("#{window_index}"), number, "{fmt}");
                                        assert_eq!(fmt.contains("@mallee_tab_project"), project, "{fmt}");
                                        assert_eq!(fmt.contains("@mallee_tab_machine"), machine != crate::tui::MachineTag::Off, "{fmt}");
                                        assert_eq!(fmt.contains("this computer"), machine == crate::tui::MachineTag::Always, "{fmt}");
                                        assert_eq!(fmt.contains("@mallee_tab_agent"), agent, "{fmt}");
                                    }
                                    let row = super::status_row(&l);
                                    balanced(&row);
                                    assert_eq!(row.contains("range=right"), new_btn, "{row}");
                                }
                            }
                        }
                    }
                }
            }
        }
        let right = super::status_right_format("Ctrl+Q then C");
        balanced(&right);
        assert!(right.contains("+ New tab ▾") && right.contains("+ ▾"));
        let row = super::status_row(&def);
        for marker in ["#[list=left-marker]", "#[list=right-marker]", "‹", "›"] {
            assert!(row.contains(marker), "missing {marker:?} in status_row");
        }
    }

    #[test]
    fn host_tab_state_follows_thread_and_sub_precedence() {
        use mallee::sub::State;
        let s = super::host_tab_state;
        // 1. Asking (own or sub) always wins.
        assert_eq!(s(Some(State::Waiting), &[]), "blocked");
        assert_eq!(s(Some(State::Failed), &["asks"]), "blocked");
        assert_eq!(s(Some(State::Working), &["asks"]), "blocked");
        // 2. Own failure beats a working sub.
        assert_eq!(s(Some(State::Failed), &["working"]), "failed");
        // 3. Working (own or sub) beats a failed or ended sub.
        assert_eq!(s(Some(State::Working), &["failed"]), "working");
        assert_eq!(s(Some(State::Working), &["ended"]), "working");
        assert_eq!(s(Some(State::Done), &["working", "failed"]), "working");
        // 4. Sub failure/end when thread itself is not working.
        assert_eq!(s(Some(State::Done), &["failed"]), "failed");
        assert_eq!(s(Some(State::Done), &["ended"]), "failed");
        // 5. Done, else idle.
        assert_eq!(s(Some(State::Done), &[]), "done");
        assert_eq!(s(None, &[]), "idle");
    }

    #[test]
    fn host_tab_sends_title_last_so_trailing_semicolon_cannot_split_commands() {
        let args = super::host_tab_args("/tmp/s", "%1", std::ffi::OsStr::new("/w"), "done", "claude", "shop", "box", "fix a; b;");
        assert_eq!(args.len(), 8 + 5 * 7);
        assert_eq!(args[args.len() - 2], "@mallee_tab");
        assert_eq!(args[args.len() - 1], "fix a; b;");
    }

    #[test]
    fn what_waits_is_taken_back_past_what_is_being_sent() {
        use super::{Queued, Telling};
        let (mut app, _tx) = super::plan_comments::app();
        let q = |target: &str, telling| Queued::new(target, "go on".into(), telling);
        // one waiting, then /all to two agents
        app.queued = vec![q("side", Telling::Waits(std::time::Instant::now())), q("side", Telling::Now), q("near", Telling::Now)];
        app.take_back();
        assert_eq!((app.input.text.as_str(), app.queued.len()), ("/next side go on", 2));
        app.input.clear();
        app.take_back();
        assert_eq!((app.input.text.as_str(), app.queued.len(), app.session.note.as_str()), ("", 2, "near is being told now"));
        // one that may have arrived stays, to be looked at, and is taken back in its turn
        app.told(app.queued[1].id, "near".into(), Err(format!("mini is slow. It {} there.", mallee::remote::machine::MAYBE_SENT)));
        app.queued.push(q("near", Telling::Waits(std::time::Instant::now())));
        assert!(app.session.note.ends_with("⌥↑ takes back what waits, the last first."), "{}", app.session.note);
        app.take_back();
        assert!(app.queued.len() == 2 && app.queued[1].telling == Telling::Look);
    }

    #[test]
    fn a_match_far_in_is_shown_from_a_little_before_it() {
        assert_eq!(super::near("short and sweet", "sweet"), "short and sweet");
        let long = format!("{} the Release notes are here", "x".repeat(60));
        assert_eq!(super::near(&long, "release"), format!("…{} the Release notes are here", "x".repeat(19)));
    }

    #[test]
    fn a_shells_children_are_read_from_ps() {
        assert_eq!(super::children(" 96830 96407\n   12  1\n  501 96407\n", "96407"), ["96830", "501"]);
    }



    #[test]
    fn alone_the_projects_mallee_keeps_are_places() {
        use super::PlaceState;
        let m = PlaceState { projects: vec!["/src/notes".into()], ..Default::default() };
        let places = m.places();
        let (group, up, wts) = places.last().unwrap();
        assert_eq!((group.as_str(), *up, wts[0].name.as_str(), wts[0].path.as_str()), ("projects", true, "notes", "/src/notes"));
        assert_eq!(PlaceState::default().places().len(), 1, "with none, only this machine");
    }

    #[test]
    fn a_review_opened_in_another_worktree_is_not_this_ones() {
        use super::ours;
        let at = |w: &str| serde_json::json!({ "target": { "kind": "range", "worktree": w } });
        let here = std::path::Path::new("/src/shop.subiaco");
        assert!(!ours(&at("/src/shop.bourke"), here));
        assert!(ours(&at("/src/shop.subiaco"), here));
        assert!(ours(&at("/src/shop.subiaco"), &here.join("web")));
        // the main checkout is not its worktrees, nor they it
        assert!(!ours(&at("/src/shop"), here));
        // a pull request's names no worktree: anyone's
        assert!(ours(&serde_json::json!({ "target": { "kind": "pr" } }), here));
        // a pull request's description, kept in the same folder, is no review
        assert!(!ours(&serde_json::json!({ "title": "add cafe", "body": "" }), here));
    }

    #[test]
    fn what_is_typed_in_the_picker_is_found_across_the_agents() {
        let agents = vec![
            ("claude".to_string(), vec!["".into(), "opus".into(), "haiku".into()]),
            ("agy".to_string(), vec!["".into(), "gemini-4-neon-high".into(), "gemini-4-neon-xhigh".into(), "gemini-4-carbon-low".into()]),
            ("codex".to_string(), vec!["".into(), "gpt-5.5-high".into()]),
        ];
        let names = |f: Vec<(usize, String)>| f.into_iter().map(|(a, m)| format!("{} {m}", agents[a].0)).collect::<Vec<_>>();
        assert_eq!(names(super::found_models("neon hi", &agents, &[])), ["agy gemini-4-neon-high", "agy gemini-4-neon-xhigh"]);
        // the agent's name counts as a word too
        assert_eq!(names(super::found_models("codex", &agents, &[])), ["codex gpt-5.5-high"]);
        // one used here comes first among equals
        let recent = [("agy".to_string(), "gemini-4-neon-xhigh".to_string())];
        assert_eq!(names(super::found_models("neon", &agents, &recent))[0], "agy gemini-4-neon-xhigh");
        assert!(super::found_models("zzz", &agents, &[]).is_empty());
        let claude = [("claude".to_string(), vec!["opus[1m]".to_string(), "opus".to_string()])];
        let used = [("claude".to_string(), "opus[1m]".to_string())];
        assert_eq!(super::found_models("opus", &claude, &used)[0].1, "opus");
        let many = [("claude".to_string(), ["my-opus", "opus-mini", "opus"].map(String::from).to_vec())];
        let order: Vec<_> = super::found_models("opus", &many, &[("claude".into(), "my-opus".into())]).into_iter().map(|f| f.1).collect();
        assert_eq!(order, ["opus", "opus-mini", "my-opus"]);
        let far = vec![("opencode".to_string(), vec!["opencode/nemotron-3.5-lightning-free".to_string()])];
        assert!(super::found_models("neon", &far, &[]).is_empty());
    }

    #[test]
    fn a_handoff_names_the_agent_and_conversation_it_came_from() {
        let told = "Read /r/.git/mallee/handoffs/agy-1f2e-33.md first: it is my conversation so far with agy";
        assert_eq!(super::handed_from(told), Some(("agy".into(), "1f2e-33".into())));
        assert_eq!(super::handed_from("Read /r/.git/mallee/handoffs/claude-new.md first"), None);
        assert_eq!(super::handed_from("Read the README first"), None);
    }

    #[test]
    fn a_dropped_image_file_is_attached_and_other_text_is_not() {
        let dir = std::env::temp_dir().join(format!("mallee drop {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("a shot.png");
        image::RgbaImage::new(1, 1).save(&png).unwrap();
        let p = png.to_string_lossy().to_string();
        assert_eq!(super::dropped_image(&p).as_deref(), Some(p.as_str()));
        assert_eq!(super::dropped_image(&format!("'{p}'")).as_deref(), Some(p.as_str()));
        assert_eq!(super::dropped_image(&p.replace(' ', "\\ ")).as_deref(), Some(p.as_str()));
        assert_eq!(super::dropped_image(&format!("file://{}", p.replace(' ', "%20"))).as_deref(), Some(p.as_str()));
        assert_eq!(super::dropped_image("file://remote/image.png"), None);
        assert_eq!(super::dropped_image("look at this"), None);
        assert_eq!(super::dropped_image(&dir.join("gone.png").to_string_lossy()), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_outside_git_gives_its_files_not_its_hidden_ones() {
        let dir = std::env::temp_dir().join(format!("mallee-files-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
        std::fs::create_dir_all(dir.join("target/debug")).unwrap();
        std::fs::write(dir.join("src/a.rs"), "").unwrap();
        std::fs::write(dir.join(".hidden/b"), "").unwrap();
        std::fs::write(dir.join("node_modules/pkg/index.js"), "").unwrap();
        std::fs::write(dir.join("target/debug/bin"), "").unwrap();
        std::fs::write(dir.join("c.md"), "").unwrap();
        let mut f = super::alone::files_under(&dir);
        f.sort();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(f, ["c.md", "src/a.rs"]);
    }

    #[test]
    fn forked_same_agent_stays_on_its_own_conversation() {
        let conv = |id: &str, active: i64| super::Conversation { id: id.into(), agent: "claude", active, ..Default::default() };
        let started = |c: &super::Conversation| if c.id == "old" { 100 } else { 112 };
        let mut t = super::Target { epoch: 2, pane: "%2".into(), conversation: String::new(), agent: "claude".into(), since: 110, ..Default::default() };
        // before the fork writes anything, the old pane writing does not hijack it
        let all = vec![conv("old", 111)];
        assert_eq!(super::pick_conv(&t, "", &["old"], &all, started), None);
        // once the fork writes, it picks its own conversation
        let all = vec![conv("new", 112), conv("old", 111)];
        assert_eq!(super::pick_conv(&t, "", &["old"], &all, started).map(|c| c.id).as_deref(), Some("new"));
        // even when the old agent keeps writing after the fork, mallee stays on the new one
        t.conversation = "new".into();
        let all = vec![conv("old", 120), conv("new", 112)];
        assert_eq!(super::pick_conv(&t, "new", &["old"], &all, started).map(|c| c.id).as_deref(), Some("new"));
        // and even after the old pane exits
        assert_eq!(super::pick_conv(&t, "new", &[], &all, started).map(|c| c.id).as_deref(), Some("new"));
    }

    #[test]
    fn fuzzy_finds_models() {
        use super::fuzzy;
        assert_eq!(fuzzy("astra", "openai/gpt-6-astra"), Some(13));
        assert!(fuzzy("g6ah", "openai/gpt-6-astra-healthcare").is_some());
        assert!(fuzzy("g6ah", "openai/gpt-5.6-sol").is_none());
        // together beats spread out, a short stretch beats a long one
        assert!(fuzzy("sol", "gpt-5.6-sol").unwrap() < fuzzy("sol", "gpt-5.6-s-o-l").unwrap());
        assert!(fuzzy("gaf", "gpt-6-astra-fast").unwrap() < fuzzy("gaf", "gpt-6-astra-healthcare-flex").unwrap());
    }

    /// A word after `/` takes a model only where the model's name begins with it, or the arrows chose it.
    #[test]
    fn enter_takes_no_model_that_only_contains_the_word() {
        crate::plan_comments::alone("tests::enter_takes_no_model_that_only_contains_the_word", || {
            use ratatui::crossterm::event::KeyCode;
            let (mut app, _tx) = crate::plan_comments::app();
            (app.session.state.asks, app.session.model) = (None, "sol".into());
            let type_in = |app: &mut super::App, words: &str| {
                app.input.clear();
                app.edited();
                words.chars().for_each(|c| app.key(KeyCode::Char(c).into()));
            };
            let with = |app: &mut super::App, agent: &str| {
                app.session.agent = agent.into();
                let model = mallee::agents::Model { id: "google-ai-plan/gemini".into(), label: "Gemini".into(), ..Default::default() };
                app.session.agents = vec![mallee::agents::AgentInfo { name: agent.into(), installed: true, models: vec![model], ..Default::default() }];
            };
            // one with a plan mode and no command of its own for it: /plan is the mode
            with(&mut app, "opencode");
            type_in(&mut app, "/plan");
            app.key(KeyCode::Enter.into());
            assert_eq!(app.session.model, "sol", "{}", app.session.note);
            assert!(app.session.note.contains("goes into plan"), "{}", app.session.note);
            // one with none: nothing happens, and it says so
            with(&mut app, "other");
            type_in(&mut app, "/plan");
            app.key(KeyCode::Enter.into());
            assert_eq!((app.input.text.as_str(), app.session.model.as_str()), ("/plan", "sol"));
            assert!(app.session.note.contains("no plan mode"), "{}", app.session.note);
            type_in(&mut app, "/emin");
            app.key(KeyCode::Enter.into());
            assert_eq!((app.input.text.as_str(), app.session.model.as_str()), ("/emin", "sol"), "{}", app.session.note);
            assert!(app.session.note.contains("↑↓"), "{}", app.session.note);
            // chosen with the arrows, or begun by its name, it is taken
            app.key(KeyCode::Down.into());
            app.key(KeyCode::Enter.into());
            assert_ne!(app.input.text, "/emin", "{}", app.session.note);
            type_in(&mut app, "/gem");
            app.key(KeyCode::Enter.into());
            assert_ne!(app.input.text, "/gem", "{}", app.session.note);
        });
    }

    /// An effort can be picked alone where the agent takes one beside its model; agy's is part of the name.
    #[test]
    fn an_effort_is_picked_beside_the_model() {
        crate::plan_comments::alone("tests::an_effort_is_picked_beside_the_model", || {
            use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
            let (mut app, tx) = crate::plan_comments::app();
            let agent = |name: &str, models: &[&str], efforts: &[&str]| mallee::agents::AgentInfo {
                name: name.into(), installed: true, model: String::new(), efforts: efforts.iter().map(|e| e.to_string()).collect(),
                models: models.iter().map(|m| mallee::agents::Model { id: m.to_string(), label: m.to_string(), ..Default::default() }).collect(),
            };
            app.session.agents = vec![agent("codex", &["sol", "luna"], &["low", "high"]), agent("agy", &["neon-low", "neon-high", "carbon"], &["low", "high"])];
            (app.session.model, app.session.effort) = ("sol".into(), "low".into());
            app.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
            assert_eq!((app.ribbon, app.ribbon_effort_at(), app.switch_line()), ((0, 1), Some(0), None));
            for key in [KeyCode::Down, KeyCode::Right] { app.key(key.into()); }
            assert_eq!(app.switch_line(), Some(Ok("codex goes on with sol · high from your next message.".into())));
            // let go of: the next choice is without it
            app.key(KeyCode::Esc.into());
            app.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
            app.key(KeyCode::Right.into());
            assert_eq!(app.switch_line(), Some(Ok("codex goes on with luna from your next message.".into())));
            // the list comes anew with others before them: the same one is in hand, and one that is gone is not replaced
            let was = app.session.agents.clone();
            let mut now = vec![agent("claude", &["opus"], &[]), agent("codex", &["astra", "sol", "luna"], &["low", "high"])];
            crate::plan_comments::hear(&mut app, &tx, mallee::Msg::Agents(now.clone()));
            assert_eq!((app.ribbon, app.switch_line()), ((1, 3), Some(Ok("codex goes on with luna from your next message.".into()))));
            now[1].models.pop();
            crate::plan_comments::hear(&mut app, &tx, mallee::Msg::Agents(now));
            assert_eq!((app.ribbon, app.switch_line()), ((1, 2), None));
            crate::plan_comments::hear(&mut app, &tx, mallee::Msg::Agents(was.clone()));
            assert_eq!(app.ribbon, (0, 1));
            // typed before the list has it: the words stay, and it is found as it comes
            app.input.set("plum");
            app.filter_changed();
            assert_eq!(app.ribbon_picked(), None);
            let plum = vec![agent("claude", &["opus"], &[]), agent("codex", &["sol", "plum"], &["low", "high"])];
            crate::plan_comments::hear(&mut app, &tx, mallee::Msg::Agents(plum));
            assert_eq!((app.input.text.as_str(), app.ribbon_picked()), ("plum", Some(("codex".into(), "plum".into()))));
            // gone while it is in hand: Enter does nothing, and what was chosen before the words stands as it was
            app.found_held.replace(app.found_row());
            crate::plan_comments::hear(&mut app, &tx, mallee::Msg::Agents(was.clone()));
            assert_eq!((app.input.text.as_str(), app.ribbon, app.ribbon_picked()), ("plum", (0, 1), None));
            app.key(KeyCode::Enter.into());
            assert!(app.overlay == super::Overlay::Ribbon && app.later.is_none());
            // the list comes between Enter and the switch: the one chosen is taken, or none, and what is written stays
            app.close_filter();
            for (list, model, effort) in [(vec![agent("codex", &["astra", "sol", "luna"], &["low", "high"])], "luna", Some("high")), (vec![agent("codex", &["astra", "sol"], &["low", "high"])], "sol", None)] {
                app.session.agents = was.clone();
                app.session.conv = None;
                // (the one used last would stand first)
                app.session.recent.clear();
                (app.session.agent, app.session.model, app.session.effort) = ("codex".into(), "sol".into(), "low".into());
                app.session.target.lock().unwrap().pane.clear();
                app.input.set("add mul");
                app.open_ribbon();
                for key in [KeyCode::Right, KeyCode::Down, KeyCode::Right, KeyCode::Right] { app.key(key.into()); }
                assert_eq!(app.ribbon_picked(), Some(("codex".into(), "luna".into())));
                app.key(KeyCode::Enter.into());
                let later = app.later.take().unwrap();
                crate::plan_comments::hear(&mut app, &tx, mallee::Msg::Agents(list));
                later(&mut app);
                assert_eq!((app.session.model.as_str(), app.session.effort.as_str()), (model, effort.unwrap_or("low")), "{}", app.session.note);
                assert_eq!(app.input.text, "add mul");
            }
            app.input.clear();
            app.session.agents = was;
            app.session.target.lock().unwrap().pane = "no such pane".into();
            app.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
            // agy: the effort chooses the name, and a model without one has no such row
            for key in [KeyCode::Up, KeyCode::Right, KeyCode::Down, KeyCode::Right] { app.key(key.into()); }
            assert_eq!((app.ribbon, app.ribbon_efforts().len()), ((1, 1), 2));
            for key in [KeyCode::Down, KeyCode::Right] { app.key(key.into()); }
            assert_eq!((app.ribbon, app.ribbon_effort.is_none()), ((1, 2), true));
            for key in [KeyCode::Up, KeyCode::Right, KeyCode::Down] { app.key(key.into()); }
            assert_eq!(app.ribbon, (1, 3));
            assert!(matches!(app.ribbon_row, super::Row::Does(_)), "past the row that isn't there");
        });
    }

    #[test]
    fn the_panel_stands_whole_on_both_sides_of_each_width_where_its_place_changes() {
        crate::plan_comments::alone("tests::the_panel_stands_whole_on_both_sides_of_each_width_where_its_place_changes", || {
            use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}};
            let (mut app, _tx) = crate::plan_comments::app();
            // no sidebar at either side: a plan has one of its own
            (app.left, app.plan_closed) = (false, app.session.plan().map(|p| p.key()));
            app.input.set("keep this message");
            app.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
            // (the longest row there is, with its key)
            app.input.set("right sidebar");
            app.filter_changed();
            let mut under = Vec::new();
            // on the window's edges, in line with the text, and from 124 on a box of 96 in the middle
            for (cols, left, right) in [(61, 0, 60), (62, 2, 59), (123, 2, 120), (124, 14, 109), (125, 14, 109)] {
                let mut t = Terminal::new(TestBackend::new(cols, 40)).unwrap();
                t.draw(|f| super::view::draw(&mut app, f)).unwrap();
                let screen = t.backend().buffer();
                let rows: Vec<String> = (0..40).map(|y| (0..cols).map(|x| screen[(x, y)].symbol()).collect()).collect();
                let all = rows.join("\n");
                let row = |with: &str| rows.iter().position(|r| r.contains(with)).unwrap_or_else(|| panic!("{cols}: no {with:?}\n{all}")) as u16;
                for y in [row("right sidebar"), row("Files, Changes, Review, Notes ")] {
                    assert_eq!((screen[(left, y)].symbol(), screen[(right, y)].symbol()), ("│", "│"), "{cols}\n{all}");
                }
                let y = row("keep this message");
                assert_eq!(screen[(2, y)].symbol(), "❯", "{cols}\n{all}");
                under.push(y);
            }
            assert!(under.iter().all(|y| *y == under[0]), "the person's words jump: {under:?}");
        });
    }

    #[test]
    fn ctrl_p_opens_the_switch_over_a_message_and_says_what_enter_does() {
        crate::plan_comments::alone("tests::ctrl_p_opens_the_switch_over_a_message_and_says_what_enter_does", || {
            use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
            let (mut app, _tx) = crate::plan_comments::app();
            let ctrl_p = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL);
            // the words are there again, however it is left
            for leave in [ctrl_p, KeyCode::Esc.into()] {
                app.input.set("keep this message");
                app.key(ctrl_p);
                assert!(app.overlay == super::Overlay::Ribbon && app.input.text.is_empty());
                app.key(leave);
                assert!(app.overlay == super::Overlay::None);
                assert_eq!(app.input.text, "keep this message");
            }
            // on what runs now there is nothing to say
            app.session.target.lock().unwrap().pane = "no such pane".into();
            app.key(ctrl_p);
            assert_eq!(app.switch_line(), None);
            app.ribbon = (app.ribbon_agents().iter().position(|a| a == "claude").unwrap(), 0);
            assert_eq!(app.switch_line(), Some(Ok("claude takes over with this message. Thoughts and tool output stay with codex.".into())));
            app.ribbon.0 = app.ribbon_agents().iter().position(|a| a == "pi").unwrap();
            assert!(app.switch_line().is_some_and(|l| l.is_ok_and(|l| l.starts_with("pi never asks first, and may want a second Enter;"))));
            app.ribbon.0 = app.ribbon_agents().iter().position(|a| a == "claude").unwrap();
            // at work Enter does nothing, and the line says why
            app.session.busy = true;
            app.key(KeyCode::Enter.into());
            assert!(app.overlay == super::Overlay::Ribbon && app.later.is_none() && app.session.agent == "codex");
            assert_eq!(app.switch_line(), Some(Err("Stop codex first.".into())));
            // rows under it are walked with ↑↓, and one that can't be done now does nothing either
            let stop = super::Row::Does("Stop");
            for _ in 0..3 { if app.ribbon_row != stop { app.key(KeyCode::Down.into()); } }
            assert_eq!(app.ribbon_row, stop);
            assert_eq!((app.does_right("Stop").as_str(), app.does_right("Review changes").as_str()), ("Esc", "⌃R"));
            app.ribbon_row = super::Row::Does("Clear this thread");
            app.key(KeyCode::Enter.into());
            assert!(app.overlay == super::Overlay::Ribbon);
            // the turn ends as Stop is pressed: not what stands in its place now
            app.ribbon_row = stop;
            app.session.busy = false;
            app.key(KeyCode::Enter.into());
            assert!(app.overlay == super::Overlay::Ribbon && app.session.pending.is_none() && !app.session.sending());
            assert_eq!(app.ribbon_row, super::Row::Model);
            app.key(KeyCode::Enter.into());
            assert!(app.later.take().is_some());
            assert_eq!(app.input.text, "keep this message");
            // what is refused after Enter is said before it
            app.key(ctrl_p);
            app.ribbon = (app.ribbon_agents().iter().position(|a| a == "claude").unwrap(), 0);
            app.session.target.lock().unwrap().terminal = Some(Default::default());
            assert!(app.switch_line().is_some_and(|l| l.is_err_and(|l| l.contains("your own terminal"))));
            app.session.target.lock().unwrap().terminal = None;
            app.close_filter();
            app.session.hand("claude", None, None);
            assert!(app.session.hand_next.is_some(), "{}", app.session.note);
            app.key(ctrl_p);
            app.ribbon = (app.ribbon_agents().iter().position(|a| a == "codex").unwrap(), 0);
            assert_eq!(app.switch_line(), Some(Ok("Back to codex as it was. Nothing has gone to claude.".into())));
            app.ribbon = (app.ribbon_agents().iter().position(|a| a == "claude").unwrap(), 0);
            assert_eq!(app.switch_line(), None);
            // another agent starts with the next message: a command would be that message
            for row in ["Compact", "Clear this thread"] {
                assert!(app.ribbon_does().iter().any(|r| r.0 == row && r.2.as_deref() == Some("claude starts with your next message")), "{row}");
                app.ribbon_row = super::Row::Does(row);
                app.key(KeyCode::Enter.into());
                assert!(app.overlay == super::Overlay::Ribbon && app.session.hand_next.is_some() && !app.session.sending(), "{row}");
            }
            // ⌃K never has two rows of one name, and the row that clears this thread is below New thread, never first
            for typed in ["", "new", "new thread", "conversation", "thread", "clear"] {
                app.input.set(typed);
                let names: Vec<&str> = app.panel_found().iter().filter_map(|r| match r { super::Go::Do(name, _) | super::Go::Does(name) => Some(*name), _ => None }).collect();
                assert_eq!(names.iter().collect::<std::collections::HashSet<_>>().len(), names.len(), "{typed}: {names:?}");
                let at = |name| names.iter().position(|n| *n == name);
                if let (Some(new), Some(clear)) = (at("New thread"), at("Clear this thread")) { assert!(new < clear, "{typed}: {names:?}"); }
                if ["new", "new thread", "conversation"].contains(&typed) { assert!(at("New thread").is_some() && at("Clear this thread").is_some_and(|c| c > 0), "{typed}: {names:?}"); }
                if typed == "clear" { assert!(at("Clear this thread").is_some(), "{names:?}"); }
            }
        });
    }

    #[test]
    fn a_conversation_is_the_window_started_last_before_it() {
        // the main agent from 100, a sub from 500: one begun at 505 is the sub's, one at 300 (a /clear) the main's
        let starts = [(true, 100), (false, 500)];
        assert_eq!(crate::owner(&starts, 505), Some(false));
        assert_eq!(crate::owner(&starts, 300), Some(true));
        assert_eq!(crate::owner(&starts, 499), Some(false), "begun as its first words went in");
    }
}

#[cfg(test)]
mod says_error_tests {
    #[test]
    fn an_error_is_a_word_said_not_code_shown() {
        assert!(super::says_error("Error: credit balance is too low"));
        assert!(super::says_error("API Error: 529 overloaded"));
        assert!(super::says_error("error 401 unauthorized"));
        assert!(!super::says_error("3 -import ServerError from \"../ServerError\";"));
        assert!(!super::says_error("  on_error: retry()"));
        assert!(!super::says_error("handles the error case"));
    }
}

#[cfg(test)]
mod input_tests {
    #[test]
    fn keys_that_come_with_a_resize_are_all_taken_at_once() {
        crate::plan_comments::alone("input_tests::keys_that_come_with_a_resize_are_all_taken_at_once", || {
            use ratatui::crossterm::{event::{self, Event, KeyCode}, terminal};
            use rustix::{process, pty};
            use std::{fs::File, thread::sleep, time::Duration};
            let keyboard = pty::openpt(pty::OpenptFlags::RDWR | pty::OpenptFlags::NOCTTY).unwrap();
            pty::grantpt(&keyboard).unwrap();
            pty::unlockpt(&keyboard).unwrap();
            let tty = File::options().read(true).write(true).open(pty::ptsname(&keyboard, Vec::new()).unwrap().to_str().unwrap()).unwrap();
            rustix::stdio::dup2_stdin(&tty).unwrap();
            terminal::enable_raw_mode().unwrap();
            assert!(!event::poll(super::NOW).unwrap());
            // the resize first, then the keys, both there before anyone looks
            process::kill_process(process::getpid(), process::Signal::WINCH).unwrap();
            sleep(Duration::from_millis(50));
            rustix::io::write(&keyboard, b"abc").unwrap();
            sleep(Duration::from_millis(50));
            let mut keys = String::new();
            let mut waiting = event::poll(Duration::from_secs(1)).unwrap_or(false);
            while waiting {
                if let Event::Key(key) = event::read().unwrap() && let KeyCode::Char(c) = key.code { keys.push(c); }
                waiting = event::poll(super::NOW).unwrap_or(false);
            }
            assert_eq!(keys, "abc");
        });
    }
}

#[cfg(test)]
mod models_door_tests {
    use super::*;

    #[test]
    fn ribbon_refuses_never_model_and_return_draft_restores_words() {
        if std::env::var_os("MALLEE_MAIN_DOOR_TEST").is_none() {
            let home = tempfile::tempdir().unwrap();
            let cfg = home.path().join("mallee");
            std::fs::create_dir_all(&cfg).unwrap();
            std::fs::write(cfg.join("models.toml"), "\"*:*fable*\" = \"never\"\n").unwrap();
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "models_door_tests::ribbon_refuses_never_model_and_return_draft_restores_words", "--nocapture"])
                .current_dir(home.path())
                .env("MALLEE_MAIN_DOOR_TEST", "1")
                .env("HOME", home.path())
                .env("XDG_CONFIG_HOME", home.path())
                .env("XDG_DATA_HOME", home.path())
                .env_remove("TMUX")
                .env_remove("TMUX_PANE")
                .env_remove("MALLEE_MUX_TMUX_SOCKET")
                .output()
                .unwrap();
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        let root = std::env::current_dir().unwrap();
        let (tx, _rx) = mpsc::channel();
        let mut session = mallee::Session::new(root.clone(), "claude".into(), Arc::new(Mutex::new(Default::default())), tx, mpsc::channel().1);
        session.agents = vec![
            mallee::agents::AgentInfo {
                name: "claude".into(),
                installed: true,
                models: vec![
                    mallee::agents::Model { id: "sonnet".into(), label: "Sonnet".into(), ..Default::default() },
                    mallee::agents::Model { id: "fable".into(), label: "Fable".into(), ..Default::default() },
                ],
                ..Default::default()
            },
            mallee::agents::AgentInfo {
                name: "agy".into(),
                installed: true,
                efforts: vec!["low".into(), "high".into()],
                models: vec![
                    mallee::agents::Model { id: "gemini-4-carbon-low".into(), label: "Gemini 4 Carbon (Low)".into(), ..Default::default() },
                    mallee::agents::Model { id: "gemini-4-carbon-high".into(), label: "Gemini 4 Carbon (High)".into(), ..Default::default() },
                ],
                ..Default::default()
            },
        ];
        session.model = "sonnet".into();
        let (refresh_machines, _) = mpsc::sync_channel(1);
        let (refresh_projects, _) = mpsc::channel();
        let mut app = App::new(session, tui::Layout::default(), Arc::default(), Arc::default(), refresh_machines, refresh_projects);
        // Ribbon index: agent 0 = claude; model 0 = "", 1 = sonnet, 2 = fable.
        app.ribbon = (0, 2);
        app.take_ribbon();
        assert!(app.session.note.contains("never"), "{}", app.session.note);
        assert_eq!(app.session.model, "sonnet");
        assert!(mallee::session::last_chosen().is_none_or(|(_, m)| m != "fable"));
        // Must 3 case 1: picking agy gemini-4-carbon-low on home replaces old effort "max" with "low".
        app.session.effort = "max".into();
        app.ribbon = (1, 1);
        app.take_ribbon();
        assert_eq!(
            (app.session.agent.as_str(), app.session.model.as_str(), app.session.effort.as_str()),
            ("agy", "gemini-4-carbon-low", "low"),
            "{}",
            app.session.note
        );
        // return_draft restores unsent words into the composer box.
        let scope = root.join("drafts/shop-conv");
        let mut sent = compose::Composer::default();
        sent.set("shop unsent words");
        let mut active = None;
        drafts::checkpoint(&mut active, &scope, &sent).unwrap();
        let draft = active.unwrap();
        app.outgoing = Some((draft, sent));
        app.input = compose::Composer::default();
        app.return_draft();
        assert_eq!(app.input.text, "shop unsent words");
        assert!(app.outgoing.is_none());
    }
}

#[cfg(test)]
mod moves {
    #[test]
    fn a_finished_move_opens_only_on_the_thread_it_was_asked_on() {
        // on the old one, or followed already to the new: yes. Elsewhere, or on none: no
        assert!(super::still_on("%5", "%5", Some("w-new111")) && super::still_on("w-new111", "%5", Some("w-new111")) && super::still_on("%5", "%5", None));
        assert!(!super::still_on("%9", "%5", Some("w-new111")) && !super::still_on("", "%5", None));
    }
}

/// Whether the person is still on the thread that moved: `on` what they look at, `from` it was, `to` it went.
fn still_on(on: &str, from: &str, to: Option<&str>) -> bool {
    on == from || to == Some(on)
}

#[cfg(test)]
#[test]
fn a_thread_with_no_terminal_is_not_kept_out_of_one() {
    let (tx, rx) = mpsc::channel();
    let target = Arc::new(std::sync::Mutex::new(mallee::session::Target { pane: "w-abc123".into(), agent: "opencode".into(), ..Default::default() }));
    let session = Session::new("/shop".into(), "opencode".into(), target, tx, rx);
    let (refresh_machines, _) = mpsc::sync_channel(1);
    let (refresh_projects, _) = mpsc::channel();
    let mut app = App::new(session, tui::Layout::default(), Arc::default(), Arc::default(), refresh_machines, refresh_projects);
    app.entered = true;
    app.session.state.asks = Some(Default::default());
    assert!(!app.kept_out("w-abc123", None), "{}", app.session.note);
}
