//! The one thread a phone has open off its list. One of this machine's is its session (`serve`); another
//! machine's is that machine's own stream, passed on with its ids and names made this list's.
use crate::{
    Msg, asks, delivery,
    home::{HOST, Home, Link, News, Reach, Row, State, Thread, Word},
    koala, mux,
    job::Job,
    serve::{Refusal, session_request},
    session::Session,
    start::PLACES,
    sub,
    transcript, types,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) struct Opened {
    /// the id the phone opened it by
    asked: String,
    t: Thread,
    helpers: Vec<Row>,
    /// the background commands that run in its checkout. None: not known
    jobs: Option<Vec<Job>>,
    /// what was said to it at rest, while its agent starts
    starting: Option<String>,
    /// the model and effort it is started with, where they were chosen with those words
    chosen: Option<(String, String)>,
    /// whether a review is kept of its checkout, and when that was looked for
    review: std::cell::Cell<Option<(Instant, bool)>>,
}

impl Opened {
    pub(crate) fn opened_unnamed(&self, pane: &mux::Pane) -> bool {
        pane.pid != 0 && pane.conversation().is_empty() && self.asked == crate::home::unnamed(pane)
            && self.t.row.thread == self.asked
    }

    fn is(&self, id: &str) -> bool { self.asked == id || self.t.row.is(id) }

    /// The machine its agent works on, run from a pane here.
    fn elsewhere(&self) -> Option<&str> { self.t.pane.as_ref().map(|p| p.machine.as_str()).filter(|m| !m.is_empty()) }

    /// Where it works: on another machine, the folder its pane was given there.
    fn folder(&self) -> &str {
        self.t.pane.as_ref().filter(|p| !p.machine.is_empty()).map_or(self.t.head.cwd.as_str(), |p| p.folder())
    }

    fn missing_folder(&self) -> bool {
        if self.t.away || self.t.row.koala || self.elsewhere().is_some() { return false; }
        crate::api::panes::missing_checkout(Path::new(self.folder()))
    }

    /// Where a command it asks leave for runs, unless its call names another: a thread's own folder can be one inside
    /// its checkout, which is what the list has.
    pub(crate) fn works_in(&self) -> String {
        let conv = &self.t.head.conv;
        if self.elsewhere().is_some() { return self.folder().into(); }
        let now = if conv.agent == "claude" { crate::readers::claude::folder_now(conv) } else { None };
        let pane = || self.t.pane.as_ref().map(|p| p.folder().to_owned());
        now.or_else(|| Some(conv.cwd.clone()).filter(|c| !c.is_empty())).or_else(pane).filter(|c| !c.is_empty()).unwrap_or_else(|| self.folder().into())
    }

    /// Whether there are changes to read: its own edits, or a review kept of its checkout.
    // ponytail: a changed checkout with neither is not known here
    fn reviewed(&self, edited: bool) -> bool {
        if self.elsewhere().is_some() || self.folder().is_empty() { return false; }
        edited || self.kept()
    }

    /// Looked for every 10 s.
    fn kept(&self) -> bool {
        if let Some((at, kept)) = self.review.get() && at.elapsed() < Duration::from_secs(10) { return kept; }
        let kept = crate::phone_review::kept(self.folder());
        self.review.set(Some((Instant::now(), kept)));
        kept
    }

    /// The modes the browser may choose from: where the agent's own screen says which one it is in. codex's doesn't, and what pi
    /// steps through is how long it thinks.
    fn modes(&self, s: &Session) -> &'static [(&'static str, &'static str)] {
        let there = s.target();
        let own_screen = !there.pane.is_empty() && there.terminal.is_none() && there.opened.as_ref().is_none_or(|p| p.stream.is_empty());
        if self.t.row.parent.is_some() || self.elsewhere().is_some() || !own_screen || matches!(s.agent.as_str(), "codex" | "pi") { return &[]; }
        crate::live::modes(&s.agent)
    }

    /// What the session's state says more of a thread off the list.
    pub(crate) fn tell(&self, s: &Session, state: &mut Value) {
        let row = &self.t.row;
        let folder = self.folder();
        state["thread"] = json!(row.thread);
        if self.asked != row.thread { state["was"] = json!(self.asked); }
        // (its row has no room for all of it)
        let title = self.t.pane.as_ref().filter(|p| p.left_over_row().as_ref() == Some(&row.title)).map_or(&row.title, |p| &p.task);
        for (key, value) in [("title", title), ("machine", &row.machine), ("project", &row.project), ("worktree", &row.worktree)] {
            state[key] = json!(value);
        }
        state["cwd"] = json!(tilde(folder));
        if self.t.head.gone {
            state["folder_gone"] = json!(true);
            if s.new_layout_web && !self.t.away && self.elsewhere().is_none()
                && std::fs::read_to_string(crate::config_file("projects")).is_ok_and(|p| p.lines().any(|line| line == folder))
            {
                state["missing_project"] = json!(folder);
            }
        }
        if s.new_layout_web && self.elsewhere().is_none() && let Some((last, screen)) = s.ended_early() {
            state["ended"] = json!(last);
            state["final_screen"] = json!(screen);
        }
        state["helpers"] = json!(self.helpers);
        if let Some(live) = crate::wired::live_codex(&s.agent, &s.pane()) {
            state["models"] = json!(live.models);
        }
        let modes = self.modes(s);
        if !modes.is_empty() {
            state["modes"] = modes.iter().map(|(id, does)| json!({"id": id, "does": does, "free": crate::live::free(id)})).collect();
            let why = if s.state.asks.is_some() { "asks something. Answer that first." } else { "is at work. Its mode can be changed once it rests." };
            if s.busy || s.state.asks.is_some() { state["mode_why"] = json!(format!("{} {why}", s.agent)); }
        }
        // (its hook's word comes in the same line as that it no longer works: the list is up to 2 s behind it, and doesn't
        // have every thread. With no hook to go by, at rest or its agent gone, what was last seen of it)
        state["failed"] = json!(if s.hook.is_empty() { row.state == State::Failed } else { sub::State::word(&s.hook) == Some(sub::State::Failed) });
        if let Some(halt) = crate::halt::of(&s.pane()) { state["held"] = crate::web::halt_said(&halt); }
        // what it may do without the person: pi in its place asks for nothing, which the page says first
        if !s.pane().is_empty() { state["may"] = json!(crate::agents::may(s.runs(), &s.mode, &crate::mux::tagged(&s.pane(), "mode"))); }
        if let Some(says) = s.at_limit() { state["limit"] = json!({"says": says, "over": says == crate::acts::OVER}); }
        // (its program alone: a job's arguments are kept nowhere, they can hold a secret)
        if let Some(jobs) = &self.jobs {
            state["jobs"] = jobs.iter().map(|j| json!({"name": j.run.name, "program": j.run.program, "status": j.status.label(), "started": j.run.started})).collect();
        }
        // only where the agent says how much it can hold: codex, claude to its status line, and pi by its extension. Once
        // compacted, and when its window is full, it says 0: not known until its next reply
        let full = s.full.or_else(|| s.live.values().rev().find_map(|t| t.usage.as_ref()).and_then(|u| Some((u.input + u.cache_read + u.cache_write + u.out, s.holds(u)?))));
        if let Some((held, most)) = full.filter(|f| f.0 > 0) { state["context"] = json!({"held": held, "most": most}); }
        // run on another machine from a pane here: its conversation is kept there
        if self.elsewhere().is_some() { state["transcript"] = json!(false); }
        // ponytail: counted again at each change; kept per turn if a thread of many thousand edits is slow to tell
        let files = transcript::files_changed(s.live.values().map(|t| &**t), folder);
        if !files.is_empty() { state["files"] = json!(files); }
        if s.busy && let Some(at) = s.live.values().rev().find(|t| t.kind == "asked").and_then(|t| types::seconds(&t.at)) {
            state["since"] = json!(at);
        }
        (state["plan"], state["review"]) = (json!(s.plan().is_some()), json!(self.reviewed(!files.is_empty())));
        if !state["target"].is_null() {
            state["target"]["machine"] = json!(row.machine);
            state["agent_terminal"] = json!(self.t.pane.as_ref().is_some_and(|p|
                p.managed && p.machine.is_empty() && p.terminal.is_none()
                && (p.stream.is_empty() || (crate::wired::is(&p.id) && p.agent == "codex"))));
        }
        if state["asks"].is_object() { self.tell_leave(s, &mut state["asks"], &self.works_in()); }
        if let Some(words) = &self.starting { (state["starting"], state["pending"]) = (json!(true), json!(crate::plan::shown(words))); }
    }
}

impl Opened {
    /// Of what it asks: who does, where, and for a permission what exactly it lets run and for how long.
    fn tell_leave(&self, s: &Session, asks: &mut Value, folder: &str) {
        let Some(a) = &s.state.asks else { return };
        // asked again alike, `request` is read before the poll's own: one identity, the one an answer is held to
        if asks["request"].is_string() { asks["prompt"] = asks["request"].clone(); }
        asks["asked_by"] = json!({"name": self.t.row.name, "agent": s.agent});
        asks["machine"] = json!(self.t.row.machine);
        asks["project"] = json!(self.t.row.project);
        asks["worktree"] = json!(self.t.row.worktree);
        asks["cwd"] = json!(tilde(folder));
        // over a protocol of its own, the request says all of it, and which of its choices are once and no
        if let Some(p) = s.target().opened.filter(|p| !p.stream.is_empty()) {
            let now = sub::wire_pending(&p.stream).filter(|q| Some(&q.id) == a.prompt.as_ref());
            let question = now.as_ref().is_some_and(|q| !q.permission);
            asks["kind"] = json!(if question { "question" } else { "permission" });
            // only where the request takes words of one's own
            asks["custom"] = json!(now.as_ref().is_some_and(|q| q.custom));
            // (one with no yes at all can approve none)
            asks["no_plan"] = json!(now.as_ref().is_some_and(|q| !q.plan || q.permission && q.once.is_none() && q.always.is_none()));
            // not all of it shown, it is not allowed from here: its protocol gives no yes then, and the rest can be opened
            let whole = now.as_ref().is_some_and(|q| q.whole.is_none() && (q.once.is_some() || !q.permission));
            asks["whole"] = json!(whole && asks["request"].is_string());
            if let Some(all) = now.as_ref().and_then(|q| q.whole.as_deref()) { asks["full"] = json!(mallee_driver::wire::clean(all, 200_000)); }
            // a command is drawn as claude's are, where all of it is shown: what is judged and answered stays as it is
            if whole && !question && let Some((command, rest)) = now.as_ref().and_then(crate::wired::split) {
                (asks["command"], asks["text"]) = (json!(crate::wired::marked(&command)), json!(rest));
            }
            if let Some(q) = &now { tell_where(asks, q, folder); }
            // as drawn: its agent's long runs of spaces marked
            if let Some(text) = asks["text"].as_str() { asks["text"] = json!(crate::wired::marked(text)); }
            if let Some(q) = now.filter(|_| !question) {
                if let Some(n) = q.once { asks["once"] = json!(n + 1); }
                // (a yes for good alone is still a yes the terminal lists)
                if q.once.is_none() && q.always.is_none() { asks["only_no"] = json!(true); }
                if let Some(n) = q.deny { asks["deny"] = json!(n + 1); }
            }
            return;
        }
        // no part of which question it is: it goes with the next look
        if asks::held(&s.pane(), &s.agent, a) { asks["held"] = json!(true); }
        let (once, deny) = asks::leave::once_and_deny(&s.agent, a);
        let once = once.filter(|_| !asks::unchecked(a));
        // its Start and comments answer this one
        let approval = crate::plan::approval(&s.agent, a);
        if approval {
            asks["plan"] = json!(true);
            if let Some(version) = plan_asked(s) { asks["plan_version"] = json!(version); }
        }
        let question = !asks::unchecked(a)
            && ((once.is_none() && !sub::permission(a)) || (s.agent == "claude" && asks::own_key(a, &s.agent).is_some()) || approval);
        asks["kind"] = json!(if question { "question" } else { "permission" });
        let observed = question && s.agent == "claude" && asks["request"].is_string() && asks::observed_question(&s.pane(), folder, a);
        asks["no_plan"] = json!(!approval && no_plan_open(&s.agent, s.live.values().map(|t| &**t), question, observed));
        if question { return; }
        if s.agent == "claude" && self.elsewhere().is_none() && asks["request"].is_string()
            && asks::claude_folder(a, folder) && mux::cwd(&s.pane()) == folder {
            asks["whole"] = json!(true);
            asks["deny"] = json!(1);
            asks["why"] = if a.text == "Trust this repository?" { json!(a.drawn) }
                else { json!("Files here can run code without asking.") };
            return;
        }
        // `reply` would refuse a yes, so none is offered (claude's cut box is told by its transcript)
        let unseen = asks::unread(&s.agent, a);
        let there = unseen && s.agent != "claude";
        if let Some(n) = once.filter(|_| !there) { asks["once"] = json!(n); }
        if let Some(n) = if there { asks::no(&s.agent, a).map(|n| n as usize) } else { deny } { asks["deny"] = json!(n); }
        let turns = || s.live.values().map(|t| &**t);
        // looked at after `request` was taken, so a newer question's command never goes with an older one's
        let command = Some(mux::capture(&s.pane())).filter(|screen| asks::on_screen(&s.agent, screen).is_some_and(|now| now.options == a.options))
            .and_then(|screen| asks::leave::on_pane(&s.pane(), &s.agent, &screen, turns()));
        // its call can be written after `request` was looked for: told so once it can be answered as well. Of an edit whose
        // box isn't all on the screen only `change` says what it is
        let file = if !unseen && command.is_none() && asks["request"].is_string() {
            asks::leave::file_question(&a.text, folder, turns(), (s.agent == "claude").then(|| s.pane()).as_deref())
        } else { None };
        asks["whole"] = json!(!there && asks["request"].is_string() && command.as_ref().map_or(file.is_some(), |c| c.whole));
        if let Some(text) = file { asks["text"] = json!(text); }
        // shown whole beside its box, that very change can be allowed this once (`phone_answer`). `whole` stays false: who
        // doesn't know of `change` has only the no
        if unseen && !there && command.is_none() && asks["request"].is_string() && asks["once"].is_u64()
            && let Some(change) = asks::leave::change(&s.pane(), a) { asks["change"] = change; }
        if let Some(run) = command {
            asks["command"] = json!(run.command);
            if let Some(at) = run.folder { asks["cwd"] = json!(tilde(&Path::new(folder).join(at).to_string_lossy())); }
        }
    }
}

/// The one that resumes this conversation, in whatever process: a second one is told so, and sends nothing.
// ponytail: an empty file stays for each conversation ever resumed; its lock ends with whoever holds it
pub(crate) fn held(dir: &Path, conversation: &str) -> Result<std::fs::File, String> {
    use sha2::{Digest, Sha256};
    let failed = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(failed)?;
    let path = dir.join(crate::hex(&Sha256::digest(conversation)));
    let file = std::fs::File::options().write(true).create(true).truncate(false).open(path).map_err(failed)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err("Its agent is starting. Nothing was sent.".into()),
        Err(std::fs::TryLockError::Error(e)) => Err(failed(e)),
    }
}

/// The version of the plan its agent's own approval is about. None: not known, or not in the transcript yet.
fn plan_asked(s: &Session) -> Option<String> {
    // (one picked to take over isn't the one that asks)
    if s.runs() != s.agent { return None; }
    let (plan, text, version) = s.phone_plan()?;
    // claude's call for the approval is open as long as it asks: one that has ended was of the plan before
    let since = s.live.values().rev().find(|t| t.kind == "asked").map(|t| t.n);
    // the others can ask before their plan is in the transcript: one from before the person's last words is not it
    let log = s.conv.as_ref().map_or(Path::new(""), |c| c.file.as_path());
    crate::plan::find(&s.agent, log, s.live.values().map(Box::as_ref).filter(|t| since.is_none_or(|n| t.n > n)))?;
    // claude's is the words of its call, as they are shown: whatever its file says by now. Without them there is none
    if let Some(words) = s.plan_question() { return words.filter(|_| !plan.started).map(|_| version); }
    let ended = s.agent == "claude" && s.live.values().rev().find(|t| t.name == "ExitPlanMode").is_some_and(|t| !t.status.is_empty());
    (!plan.started && !ended && plan.may_start(&text).is_ok()).then_some(version)
}

/// Whether the transcript says that what is asked approves no plan, however its box words it: no plan was given for approval
/// and has no answer yet, and a question is one that the agent asked with its tool for questions, the last thing it did.
/// pi has no such tool, so a question of its is never known to be none.
fn no_plan_open<'a>(agent: &str, turns: impl DoubleEndedIterator<Item = &'a crate::types::Turn> + Clone, question: bool, observed: bool) -> bool {
    // a call left without an end before the person's last words (its agent was ended there) waits for nobody
    let since = turns.rev().take_while(|t| t.kind != "asked");
    let open = |t: &crate::types::Turn| matches!(t.status.as_str(), "" | "running");
    if since.clone().any(|t| t.name == "ExitPlanMode" && open(t)) { return false; }
    if !question { return true; }
    // the others' plans have no end of their own: codex's words, grok's CreatePlan, agy's file it wants feedback on
    if since.clone().any(|t| t.name == "CreatePlan" || t.plan.is_some() && t.name != "ExitPlanMode") { return false; }
    if observed { return true; }
    let mut steps = since.filter(|t| matches!(t.kind.as_str(), "said" | "tool" | "did" | "sub" | "question" | "answer"));
    // codex works on while this one stands: only its words say that it is past it
    let beside = |t: &crate::types::Turn| agent == "codex" && t.name == "request_user_input_async";
    if steps.clone().find(|t| beside(t) || matches!(t.kind.as_str(), "said" | "question" | "answer")).is_some_and(beside) { return true; }
    steps.next().is_some_and(|t| t.kind == "question" // claude's AskUserQuestion, opencode's question
        || t.kind == "tool" && open(t) && t.output.is_empty()
            && matches!((agent, t.name.as_str()), ("codex", "request_user_input") | ("agy", "ask_question") | ("grok", "AskQuestion")))
}

/// Whether an answer to that approval is to the plan as it is now. A phone's that names none is not held to it.
pub(crate) fn plan_as_read(s: &Session, question: &Value, shown: &Value) -> bool {
    let Some(read) = question.get("plan_version") else { return true };
    if shown["plan"] != true { return read.is_null(); }
    // the whole transcript is read for it, and the file, as they are by now
    read.is_string() && *read == json!(plan_asked(s)) && s.phone_plan().is_some_and(|(plan, ..)| match s.plan_question().flatten() {
        Some(words) => plan.still_asks(words),
        None => plan.current(),
    })
}

/// So many comments go with one message.
pub(crate) const COMMENTS: usize = 20;

/// Comments on lines of the plan as one reply: the first is the reply's own, the others follow in its words. All or none.
fn comments(all: &Value, plan: &str) -> Result<crate::plan::Reply, Refusal> {
    use crate::plan::{Reply, quote_line, steps};
    let all = all.as_array().filter(|all| (1..=COMMENTS).contains(&all.len())).ok_or_else(|| format!("Send 1 to {COMMENTS} comments. Nothing was sent."))?;
    let steps = steps(plan);
    let read = |c: &Value| -> Result<(String, String), Refusal> {
        let line = c["line"].as_str().filter(|l| !l.trim().is_empty() && plan.lines().any(|t| t == *l)).ok_or("Choose a line of the plan. Nothing was sent.")?;
        let step = c["n"].as_u64().map(|n| n as usize);
        if step.is_some_and(|n| n.checked_sub(1).and_then(|n| steps.get(n)).is_none_or(|(of, _)| *of != line)) { return Err("Choose a line of the plan. Nothing was sent.".into()); }
        let words = crate::start::words(&json!({"text": c["words"]})).map_err(|e| format!("{} Nothing was sent.", e.said()))?;
        // (a plan can have the same line twice)
        let twice = plan.lines().filter(|t| *t == line).count() > 1;
        Ok((quote_line(line), match step { Some(n) if twice => format!("(step {n}) {words}"), _ => words }))
    };
    let mut read = all.iter().map(read).collect::<Result<Vec<_>, _>>()?.into_iter();
    let (line, mut words) = read.next().ok_or("There is no comment. Nothing was sent.")?;
    for (line, more) in read { words += &format!("\n\nOn the line {}: {more}", json!(line)); }
    Ok(Reply::Comment { line, words })
}

/// Words of several lines as one, for a field that may take only that.
fn one_line(words: &str) -> String {
    words.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Why a plan's reply didn't arrive. A part of it can have gone.
fn undelivered(e: String) -> Refusal { if e == crate::plan::CHANGED { Refusal::PlanChanged } else { e.into() } }

/// For a page: `failed` is only what says itself that nothing went, for that one may be pressed again. Of all else nobody knows it.
fn surely(e: Refusal) -> Refusal {
    match e {
        Refusal::Message(why) if why.contains("Nothing was sent.") => Refusal::NotSwitched("failed", why),
        Refusal::Message(why) => Refusal::Maybe(why),
        e => e,
    }
}

/// The plan of the open thread, as the phone shows it.
pub(crate) fn plan(s: &Session) -> Result<Value, Refusal> {
    let (plan, text, version) = s.phone_plan().ok_or("This thread has no plan.")?;
    let title = text.lines().find_map(|l| l.strip_prefix("# ")).map(str::trim).filter(|t| !t.is_empty())
        .or(s.opened.as_ref().map(|o| o.t.row.title.as_str())).unwrap_or("");
    let steps: Vec<Value> = crate::plan::steps(&text).into_iter().enumerate().map(|(i, (line, shown))| json!({"n": i + 1, "line": line, "text": shown})).collect();
    Ok(json!({"version": version, "agent": plan.agent, "started": plan.started, "title": title, "markdown": text, "steps": steps}))
}

/// A folder as a person reads it.
pub(crate) fn tilde(path: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    match path.strip_prefix(&home).filter(|rest| !home.is_empty() && (rest.is_empty() || rest.starts_with('/'))) {
        Some(rest) => format!("~{rest}"),
        None => path.into(),
    }
}

/// What a phone asked for that takes a while, and another machine's thread while that is the open one.
#[derive(Default)]
pub(crate) struct Phone {
    /// an `open` not found or passed on yet: the list may not be read, or that machine not reached
    waiting: Option<Waiting>,
    asked: Vec<Asked>,
    pub far: Option<Far>,
    /// threads at rest being taken up, and the words said to them
    resuming: HashMap<String, String>,
    /// lines for the phone, in order
    pub out: Vec<Value>,
    /// another thread is open: all of it is told, from a reset
    afresh: bool,
    /// `places` not answered yet, each until when it waits
    pub places: Vec<(Value, Instant)>,
    pub work: crate::start::Work,
    /// held by a search that is on its way
    pub searching: std::sync::Arc<()>,
    pub names: Arc<crate::names::Names>,
    /// the threads begun from here: in the list soon, if they aren't yet
    begun: Vec<String>,
    /// it was told that a switch left the open thread two agents
    two: bool,
    /// the open thread is shown in the inbox: its question, not the thread. It isn't read by that
    glance: bool,
}

/// To whoever has no such choice: a phone, and the browser for a thread on another machine.
const CHOOSE_THERE: &str = "A switch was cut off and left two agents. Choose in the terminal which one stays.";

impl Phone {
    pub fn asks(&self, id: &str) -> bool { self.asked.iter().any(|a| a.id == json!(id)) }
}

/// The model and effort the browser chose, where the list and the person's rules allow them. The one the thread runs on may be
/// one that no list has any more, and only its effort changes: just a "never" refuses that.
fn wanted(s: &Session, to: &Value) -> Result<(String, String), Refusal> {
    let mut live = crate::wired::live_codex(&s.agent, &s.pane());
    let agents = if let Some(info) = live.as_mut() && to["agent"] == info.name
        && let Some(known) = s.agents.iter().find(|a| a.name == info.name)
    {
        info.installed = known.installed;
        info.efforts.clone_from(&known.efforts);
        std::slice::from_ref(info)
    } else { &s.agents };
    let own = !s.model.is_empty() && to["agent"] == json!(s.agent) && to["model"] == json!(s.model);
    let effort = to["effort"].as_str().filter(|e| own && (e.is_empty() || s.agents.iter().any(|a| a.name == s.agent && a.installed && a.efforts.iter().any(|known| known == e))));
    match effort {
        Some(effort) => crate::models::may_start_session(agents, &s.agent, &s.model, effort, Some(&s.model), None).map(|started| (started.model, effort.into())),
        None => crate::serve::choice_no(agents, to).map(|(_, model, effort)| (model, effort)),
    }.map_err(crate::serve::not_offered)
}

/// What an ended agent is started on: the page names the model it shows as well, where only the effort was chosen.
fn wakes_on(shown: &str, (model, effort): (String, String)) -> (String, String, bool) {
    let alone = model == shown && !effort.is_empty();
    (model, effort, alone)
}

struct Waiting { id: Value, thread: String, until: Instant, reads: u64 }

/// So long at least a thread that isn't in the list is looked for: as a phone connects, its first readings follow each
/// other at once, and hold only what was read by then.
const LOOKED_FOR: Duration = Duration::from_secs(4);

/// A request passed on to another machine.
struct Asked {
    machine: String,
    id: Value,
    /// an `open`: of which thread, and when it is given up
    open: Option<(String, Instant)>,
    /// answered already: the phone went on to another
    dropped: bool,
    /// an `open`: that machine may have a thread open which nobody looks at, unless this one takes its place
    stray: bool,
}

pub(crate) struct Far {
    machine: String,
    thread: String,
    asked: String,
    /// it is open there, on the connection there is now
    ready: bool,
}

const REOPEN: &str = "reopen";
const WAIT: Duration = Duration::from_secs(10);

/// Beside whatever has the agent on this computer, by any name and in any tmux: only another phone or browser window
/// keeps this one out. One of an older mallee may hold no lock, and has its tag.
fn lease(pane: &mux::Pane) -> Result<std::fs::File, Refusal> {
    let lease = mux::pane_lock(&pane.id, "phone")?.ok_or(Refusal::Occupied)?;
    if mux::held_elsewhere(&pane.id) && !mux::in_a_terminal(&pane.id) { return Err(Refusal::Occupied); }
    Ok(lease)
}

/// Its agent's pane as it is now, when that is still the agent and conversation listed.
fn running(t: &Thread) -> Option<mux::Pane> {
    let old = t.pane.as_ref().filter(|_| t.row.live)?;
    mux::all_panes().into_iter().find(|p| still(old, p))
}

/// Whether `p` is the agent listed as `old`, in the conversation it had then. One started by hand in a shell counts only
/// while its job says what it said, codex without a hook by its title: /new changes no process, and the pane of a list
/// doesn't hold which conversation a title told.
fn still(old: &mux::Pane, p: &mux::Pane) -> bool {
    p.id == old.id && p.pid == old.pid && p.agent == old.agent && p.alive != Some(false)
        && match (&old.terminal, &p.terminal) {
            (Some(a), Some(b)) => a.same_process(b) && a.session == b.session && (!a.session.is_empty() || a.title == b.title),
            (None, None) => old.conversation().is_empty() || p.conversation() == old.conversation(),
            _ => false,
        }
}

/// The session follows this agent. Nothing is typed.
fn attach(s: &mut Session, lease: std::fs::File, p: mux::Pane, t: &Thread) {
    let mut conv = koala::Target::of(&p).conv;
    if conv.is_empty() && p.terminal.is_some() { conv.clone_from(&t.head.conv.id); }
    let known = !t.head.conv.file.as_os_str().is_empty() && conv == t.head.conv.id;
    s.agent.clone_from(&p.agent);
    // (`found` and the turns to come put a later reply's in its place)
    s.model = if p.model.is_empty() { t.head.model.clone() } else { p.model.clone() };
    s.marked(&p);
    s.effort.clone_from(&p.effort);
    s.phone_lease = Some(lease);
    // its shell as it was compared: read again, a /new since would go unseen
    let (pane, terminal) = (p.id.clone(), p.terminal.clone());
    {
        let mut target = s.target.lock().unwrap();
        target.observing = Some((p.pid, conv));
        target.opened = Some(Arc::new(p));
    }
    s.retarget_with(pane, terminal);
    if known { s.found(head(t)); }
}

/// The open thread's agent was started again in this pane, on the same conversation: the thread is open there now, with the
/// new target in the same line as the new model. False: somebody has it this moment.
pub(crate) fn goes_along(s: &mut Session, new: &str) -> bool {
    let Some(t) = s.opened.as_ref().map(|o| o.t.clone()) else { return false };
    let Some(p) = mux::all_panes().into_iter().find(|p| p.id == new && p.agent == s.agent && p.alive != Some(false)) else { return false };
    let Ok(lease) = lease(&p) else { return false };
    if let Some(o) = &mut s.opened { o.t.pane = Some(p.clone()); }
    attach(s, lease, p, &t);
    true
}

/// A thread open in a session whose agent runs in this pane.
#[cfg(test)]
pub(crate) fn sample_in(s: &mut Session, p: mux::Pane, head: types::ConversationHead) {
    let row = Row { thread: format!("{}:{}", head.agent, head.id), live: true, ..Default::default() };
    let t = Thread { row, head, pane: Some(p.clone()), ..Default::default() };
    s.opened = Some(Box::new(Opened { asked: t.row.thread.clone(), helpers: vec![], jobs: None, t: t.clone(), starting: None, chosen: None, review: Default::default() }));
    attach(s, lease(&p).unwrap(), p, &t);
}

fn head(t: &Thread) -> types::ConversationHead {
    types::ConversationHead { id: t.head.conv.id.clone(), ..t.head.clone() }
}

impl Home {
    /// The local checkout folder of `p["thread"]` when it is the open thread and may be inspected by this browser.
    pub(crate) fn open_folder(&self, s: &Session, p: &Value) -> Option<String> {
        if !self.web { return None; }
        let thread = p["thread"].as_str()?;
        let o = s.opened.as_ref().filter(|o| o.is(thread))?;
        if o.elsewhere().is_some() || o.t.row.koala || o.folder().is_empty() || crate::names::holds_home(Path::new(o.folder())) {
            return None;
        }
        Some(o.folder().to_owned())
    }

    pub(crate) fn request(&mut self, s: &mut Session, method: &str, p: &Value, id: &Value) -> Option<Result<Value, Refusal>> {
        let thread = p["thread"].as_str();
        Some(match method {
            // (`local`: another machine's host asks, and reaches the rest itself. `marks`: only `mallee web` does, on this one)
            "watch" => { self.watch(p["local"] == true, p["changes"] == true, p["marks"] == true, &s.tx); Ok(json!(true)) }
            // for `mallee web`: whether its window can be seen
            "visible" => { crate::attention::looked(p["visible"] != false); Ok(json!(true)) }
            // for `mallee web`: an agent was installed since, or is gone
            "look" => {
                let tx = s.tx.clone();
                std::thread::spawn(move || crate::agents::discover(|list| { let _ = tx.send(Msg::Agents(list)); }));
                Ok(json!(true))
            }
            "read" => match self.mark_read(thread.unwrap_or("")) {
                None => Err(Refusal::Gone),
                Some(done) => done.map(|()| json!(true)).map_err(Refusal::from),
            },
            "open" => {
                let Some(thread) = thread.filter(|_| self.watched) else { return Some(Err("Ask for the list of threads first.".into())) };
                self.drop_opens();
                self.phone.glance = p["glance"] == true;
                self.phone.waiting = Some(Waiting { id: id.clone(), thread: thread.into(), until: Instant::now() + WAIT, reads: self.reads });
                return None; // `tick` answers, before anything of the thread
            }
            "places" => {
                if p["models"] == true { s.retry_opencode(); }
                return self.ask_places(id, p["models"] == true).err().map(Err);
            }
            "thread_ends" | "thread_end" | "thread_delete" => return self.ends(s, method, p, id).err().map(Err),
            "older" | "search" | "rename" | "mark" => return self.finds(s, method, p, id),
            "start" => return self.start(s, p, id).err().map(Err),
            "home" | "select" | "new" => {
                self.drop_opens();
                self.leave_far(None);
                session_request(s, method, p)
            }
            "state" if let Some(far) = &self.phone.far => {
                let machine = far.machine.clone();
                return self.pass(&machine, method, json!({}), id).err().map(Err);
            }
            // (Stop works on both of two agents: the other one than the window is at isn't the open thread's)
            "interrupt" if self.web && self.other_of_two(s, p).is_some() => return self.of_a_switch(s, method, p, id).err().map(Err),
            "say" | "answer" | "interrupt" if thread.is_some() || self.phone.far.is_some() => return self.to_open(s, method, p, id),
            "switch" if self.web && self.phone.far.is_some() => return self.to_open(s, "switch_live", p, id),
            "handoff" if self.web && self.phone.far.is_some() => return self.to_open(s, "handoff_live", p, id),
            "handoff_live" if self.peer_models && self.only_here => return self.handoff_live(s, p, id).err().map(Err),
            "switch_live" if self.peer_models && self.only_here => self.switch_live(s, p),
            "switch" => self.may_switch(s, p),
            // (from anywhere else it is the session's own, as `hand` is)
            "fork" if self.web => self.may_fork(s, p),
            "take_back" | "keep" => return self.of_a_switch(s, method, p, id).err().map(Err),
            // (the terminal's own stream has no thread open)
            "mode" if thread.is_some() => return self.change_mode(s, p, id).err().map(Err),
            "plan" | "plan-comment" | "plan-start" | "review" | "fix" | "agents" => return self.to_open(s, method, p, id),
            // (the browser alone draws one)
            "picture" | "file" if self.web => return self.to_open(s, method, p, id),
            "commands" | "names" | "here" if self.web => return self.to_open(s, method, p, id),
            _ => session_request(s, method, p),
        })
    }

    /// Of two agents a cut off switch left, the one this names, where it is not the one that is open: its pane and process.
    fn other_of_two(&self, s: &Session, p: &Value) -> Option<(String, u32)> {
        let of = &p["target"];
        let side = s.cut.as_ref()?.1.iter().find(|side| of["pane"] == *side.pane && of["pid"] == side.pid && side.pane != s.pane())?;
        Some((side.pane.clone(), side.pid))
    }

    /// A waiting or failed switch put away, or one of two agents kept after one that was cut off. For the browser of this
    /// machine alone, and for what its window was shown last. Done beside, and answered then: it can take seconds.
    fn of_a_switch(&mut self, s: &Session, method: &str, p: &Value, id: &Value) -> Result<(), Refusal> {
        use crate::switching;
        if !self.web { return Err(Refusal::Unsupported("Two agents, or a switch that waits: choose in the terminal.".into())); }
        let thread = p["thread"].as_str().unwrap_or("");
        if self.phone.far.is_some() { return Err(Refusal::Unsupported("That is on another machine. Use Mallee in a terminal for it.".into())); }
        s.opened.as_ref().filter(|o| o.is(thread)).ok_or(Refusal::Gone)?;
        let changed = || Refusal::NotSwitched("changed", switching::SETTLED.into());
        let of = p["id"].as_str().unwrap_or("").to_owned();
        let work: Box<dyn FnOnce() -> Result<(), String> + Send> = if method == "keep" {
            let (at, sides) = s.cut.as_ref().filter(|(at, _)| *at == of).ok_or_else(changed)?;
            let two = sides.each_ref().map(|side| (side.pane.clone(), side.pid));
            if p["sides"] != json!(two.each_ref().map(|(pane, pid)| json!({"pane": pane, "pid": pid}))) { return Err(changed()); }
            let (stays, at) = (two.iter().find(|(pane, _)| p["pane"] == **pane).ok_or_else(changed)?.0.clone(), at.clone());
            Box::new(move || switching::keep(&stays, &at, two.each_ref().map(|(pane, pid)| (pane.as_str(), *pid))))
        } else if method == "interrupt" {
            let (pane, pid) = self.other_of_two(s, p).ok_or(Refusal::Gone)?;
            Box::new(move || crate::sub::stop_turn(mux::all_panes().iter().find(|p| p.id == pane && p.pid == pid).ok_or("The agent has ended")?))
        } else {
            let target = serde_json::from_value::<koala::Target>(p["target"].clone()).map_err(|_| Refusal::Gone)?;
            if s.phone_lease.is_none() || koala::Target::selected(s).as_ref() != Some(&target) { return Err(Refusal::Gone); }
            Box::new(move || switching::take_back(&target.pane, &of))
        };
        let (tx, id) = (s.tx.clone(), id.clone());
        self.phone.work.go(move || {
            let told = match work() {
                Ok(()) => json!({"id": id, "result": true}),
                Err(e) if e == crate::acts::ANOTHER_TURN => Refusal::AnotherTurn(e).reply(id),
                Err(e) => Refusal::NotSwitched(switching::code(&e), e).reply(id),
            };
            let _ = tx.send(Msg::Home(News::Answered(told)));
        });
        Ok(())
    }

    /// The mode the browser chose for the open thread's agent. Done beside, and answered then: it can take seconds.
    fn change_mode(&mut self, s: &Session, p: &Value, id: &Value) -> Result<(), Refusal> {
        let to = self.may_mode(s, p)?;
        let (target, from, tx, id) = (s.target(), p["from"].as_str().unwrap_or("").to_owned(), s.tx.clone(), id.clone());
        self.phone.work.go(move || {
            let told = crate::session::change_mode(&target, &from, &to).map_or_else(|no| no.reply(id.clone()), |mode| json!({"id": id, "result": {"mode": mode}}));
            let _ = tx.send(Msg::Home(News::Answered(told)));
        });
        Ok(())
    }

    fn may_mode(&self, s: &Session, p: &Value) -> Result<String, Refusal> {
        self.shown_here(s, p, "Change its mode in the terminal.", "A helper's mode is its lead's choice. Change it in the terminal.")?;
        let modes = s.opened.as_ref().map_or(&[][..], |o| o.modes(s));
        // (from any it says it is in, also one that can't be chosen here: held to its screen right before the key)
        let to = modes.iter().find(|(m, _)| p["to"] == **m).map(|(m, _)| (*m).to_owned());
        let (true, Some(to)) = (p["from"].as_str().is_some_and(|from| !from.is_empty()), to) else { return Err(Refusal::Unsupported("Change its mode in its own terminal.".into())) };
        if crate::live::free(&to) && p["never_asks"] != true { return Err(Refusal::NotSwitched("never_asks", format!("In {to} {} doesn't ask before all it does.", s.agent))); }
        Ok(to)
    }

    /// The open thread's agent, where the browser asks for something of it and names it as its window was shown it. Not a helper:
    /// that one is its lead's.
    fn as_shown(&self, s: &Session, p: &Value, elsewhere: &str, helper: &str) -> Result<koala::Target, Refusal> {
        let target = self.shown_here(s, p, elsewhere, helper)?;
        if p["from"] != json!({"agent": s.agent, "model": s.model, "effort": s.effort}) { return Err(Refusal::NotSwitched("changed", "It runs on something else by now. Look again.".into())); }
        Ok(target)
    }

    fn shown_here(&self, s: &Session, p: &Value, elsewhere: &str, helper: &str) -> Result<koala::Target, Refusal> {
        let no = |why: &str| Err(Refusal::Unsupported(why.into()));
        if !self.web { return no(elsewhere); }
        self.live_target(s, p, helper)
    }

    fn live_target(&self, s: &Session, p: &Value, helper: &str) -> Result<koala::Target, Refusal> {
        let no = |why: &str| Err(Refusal::Unsupported(why.into()));
        if self.phone.far.is_some() { return no("That is on another machine. Use Mallee in a terminal for it."); }
        let o = s.opened.as_ref().filter(|o| o.is(p["thread"].as_str().unwrap_or(""))).ok_or(Refusal::Gone)?;
        let target = serde_json::from_value::<koala::Target>(p["target"].clone()).map_err(|_| Refusal::Gone)?;
        if s.phone_lease.is_none() || koala::Target::selected(s).as_ref() != Some(&target) { return Err(Refusal::Gone); }
        if o.starting.is_some() { return Err(Refusal::Busy("Its agent is starting.".into())); }
        if o.t.row.parent.is_some() { return no(helper); }
        Ok(target)
    }

    /// Whether the open thread may be forked to a helper of its agent, as the browser asks; at rest only. What is to be started
    /// is told to `mallee web`, which does it.
    fn may_fork(&self, s: &Session, p: &Value) -> Result<Value, Refusal> {
        let no = |why: &str| Err(Refusal::Unsupported(why.into()));
        let target = self.as_shown(s, p, "Fork it in the terminal.", "A helper can't be forked from here.")?;
        let (o, there) = (s.opened.as_ref().ok_or(Refusal::Gone)?, s.target());
        if there.terminal.is_some() || o.elsewhere().is_some() || there.opened.as_ref().is_some_and(|p| !p.stream.is_empty()) {
            return no("Its agent has no place for helpers here. Nothing was started.");
        }
        if target.conv.is_empty() { return no("Nothing was said there yet. Nothing was started."); }
        if s.cut.is_some() { return Err(Refusal::NotSwitched("cut", crate::switching::CUT.into())); }
        if s.switch.as_ref().is_some_and(|w| w.at == crate::switching::At::Going) { return Err(Refusal::Busy(crate::switching::GOING.into())); }
        if s.state.asks.is_some() { return Err(Refusal::NotSwitched("asks", "Answer its question first. Nothing was started.".into())); }
        if s.working() || crate::acts::just_sent(&target.pane) { return Err(Refusal::Busy(format!("Stop {} first, or wait until it is done. Nothing was started.", s.agent))); }
        let to = Some(&p["to"]).filter(|to| !to.is_null()).unwrap_or(&p["from"]);
        let agent = to["agent"].as_str().unwrap_or("");
        let (model, effort) = wanted(s, to)?;
        if !crate::switching::plain(&model) || !crate::switching::plain(&effort) { return no("That is no model's name. Nothing was started."); }
        // one of its own that no list has: `mallee thread fork` takes that by itself, and by its name it wouldn't
        // (a list that isn't read yet says nothing: just after a switch the conversation can still name the model before)
        let unlisted = s.agents.iter().any(|a| a.name == agent && !a.models.is_empty() && a.models.iter().all(|m| m.id != model));
        let model = if agent == s.agent && model == s.model && unlisted { String::new() } else { model };
        // never more allowed than the thread it comes from
        let may = s.may(&s.agent);
        if (agent == "pi" || agent == "grok" && s.agent != "grok") && !may.is_empty() && p["never_asks"] != true {
            let says = if agent == "pi" { "pi never asks before it does something." } else { crate::session::GROK_DECIDES };
            return Err(Refusal::NotSwitched("never_asks", format!("{says} Nothing was started.")));
        }
        let mode = if agent == "pi" { "" } else { crate::agents::helper_mode(agent, may) };
        crate::start::words(p).map_err(|e| Refusal::NotSwitched("failed", e.said()))?;
        crate::models::check_slash_model(agent, p["text"].as_str().unwrap_or("")).map_err(|e| Refusal::NotSwitched("rule", e))?;
        let head = head(&o.t);
        let folder = if head.conv.cwd.is_empty() { head.cwd } else { head.conv.cwd };
        Ok(json!(crate::threads::Fork { lead: target.pane, conv: target.conv, folder, agent: agent.into(), model, effort, mode: mode.into() }))
    }

    /// Whether the open thread's agent may go on with another model, as the browser asks: by what its window was shown, and by
    /// the list as it is here. What is to be done is told to `mallee web`, which does it itself: a window can close.
    fn may_switch(&self, s: &Session, p: &Value) -> Result<Value, Refusal> {
        if !self.web { return Err(Refusal::Unsupported("Switch its model in the terminal.".into())); }
        let (target, model, effort) = self.switch_choice(s, p)?;
        Ok(json!({"pane": target.pane, "pid": target.pid, "conv": target.conv, "model": model, "effort": effort, "was": [s.model, s.effort],
            "waits": s.switch.as_ref().filter(|w| w.at == crate::switching::At::Waits).map(|w| &w.id)}))
    }

    fn switch_choice(&self, s: &Session, p: &Value) -> Result<(koala::Target, String, String), Refusal> {
        let no = |why: &str| Err(Refusal::Unsupported(why.into()));
        let changed = |why: &str| Err(Refusal::NotSwitched("changed", why.into()));
        let target = self.live_target(s, p, "A helper's model is its lead's choice. Switch it in the terminal.")?;
        if p["from"] != json!({"agent": s.agent, "model": s.model, "effort": s.effort}) {
            return changed("It runs on something else by now. Look again.");
        }
        let to = &p["to"];
        if to["agent"] != p["from"]["agent"] { return no("Another agent takes over with a message."); }
        let (model, effort) = wanted(s, to)?;
        if model.is_empty() { return Err(Refusal::NotSwitched("not_offered", "Choose a model.".into())); }
        if s.state.background > 0 && p["ends_programs"] != true && crate::agents::typed_switch(&s.agent, &model, &effort).is_none() {
            return changed("Programs it left running would end with it. Look again, then switch.");
        }
        Ok((target, model, effort))
    }

    fn handoff_live(&mut self, s: &Session, p: &Value, id: &Value) -> Result<(), Refusal> {
        let key = p["key"].as_str().filter(|k| crate::web::is_key(k)).ok_or(Refusal::Gone)?;
        if p["target"]["machine"] != self.host || p["with"]["agent"] == p["from"]["agent"] { return Err(Refusal::Gone); }
        let text = crate::start::words(p)?;
        let choice = self.checked_choice(s, p)?.ok_or(Refusal::Gone)?;
        let over = self.over(s, p, choice)?;
        s.target().check_phone()?;
        if mux::in_a_terminal(&over.pane) || s.hand_next.is_some() || s.switch.is_some() {
            return Err(Refusal::Busy("The thread is in use or already switching. Nothing was sent.".into()));
        }
        // Preparing context can take a minute. Keep serving the peer while the new agent starts.
        let (tx, id, key, pressed) = (s.tx.clone(), id.clone(), key.to_owned(), crate::acts::now());
        self.phone.work.go(move || {
            let told = match crate::switching::hand_over(&key, &over, &text, pressed) {
                Ok(new) => json!({"id":id,"result":{"id":key,"thread":new.thread,"unsaid":new.unsaid}}),
                Err(e) => crate::serve::not_switched(e).reply(id),
            };
            let _ = tx.send(Msg::Home(News::Answered(told)));
        });
        Ok(())
    }

    fn switch_live(&self, s: &mut Session, p: &Value) -> Result<Value, Refusal> {
        let key = p["key"].as_str().filter(|k| crate::web::is_key(k)).ok_or(Refusal::Gone)?;
        if p["target"]["machine"] != self.host { return Err(Refusal::Gone); }
        let (target, model, effort) = self.switch_choice(s, p)?;
        s.target().check_phone()?;
        if mux::in_a_terminal(&target.pane) || s.hand_next.is_some() || s.cut.is_some() || s.switch.is_some() {
            return Err(Refusal::Busy("The thread is in use or already switching. Check it before switching again.".into()));
        }
        let at = match s.try_switch(&model, Some(&effort)).map_err(crate::serve::not_switched)? {
            crate::session::Switch::Next => "now",
            crate::session::Switch::Typing | crate::session::Switch::Starting => "waits",
        };
        Ok(json!({"at":at,"id":key}))
    }

    /// Model and effort that go with a message, for a thread whose agent doesn't run. Held to what the window was shown and to
    /// the list, as a switch is. Whoever can't have that is refused: without it the words would go to a model nobody chose.
    fn chosen(&self, s: &Session, p: &Value) -> Result<Option<(String, String)>, Refusal> {
        let no = |why: &str| Err(Refusal::Unsupported(why.into()));
        if p["with"].is_null() { return Ok(None); }
        if !self.web { return no("Its model can't be chosen from here. Nothing was sent."); }
        if self.phone.far.is_some() { return no("That is on another machine. Use Mallee in a terminal for it. Nothing was sent."); }
        self.checked_choice(s, p)
    }

    fn checked_choice(&self, s: &Session, p: &Value) -> Result<Option<(String, String)>, Refusal> {
        let no = |why: &str| Err(Refusal::Unsupported(why.into()));
        s.opened.as_ref().filter(|o| o.is(p["thread"].as_str().unwrap_or(""))).ok_or(Refusal::Gone)?;
        let over = p["with"]["agent"] != p["from"]["agent"];
        // (it runs by now, or did as this was chosen: that one is switched, not started. Another one takes over from either)
        if !p["target"].is_null() {
            let target = serde_json::from_value::<koala::Target>(p["target"].clone()).map_err(|_| Refusal::Gone)?;
            if !over || s.phone_lease.is_none() || koala::Target::selected(s).as_ref() != Some(&target) { return Err(Refusal::Gone); }
        } else if !s.home() { return Err(Refusal::Gone); }
        if p["from"] != json!({"agent": s.agent, "model": s.model, "effort": s.effort}) {
            // (not `changed`: to a page that means that mallee never had these words)
            return Err(Refusal::NotSwitched("gone", "This thread shows another model by now. Look again, then send this. Nothing was sent.".into()));
        }
        let (model, effort) = wanted(s, &p["with"])?;
        if model.is_empty() && !over { return Err(Refusal::NotSwitched("not_offered", "Choose a model.".into())); }
        if !crate::switching::plain(&model) || !crate::switching::plain(&effort) { return no("That is no model's name. Nothing was sent."); }
        Ok(Some((model, effort)))
    }

    /// What the server needs to hand the open thread over to another agent: it does that itself, for this process ends with its
    /// window. `chosen` has looked at the rest.
    fn over(&self, s: &Session, p: &Value, (model, effort): (String, String)) -> Result<crate::switching::Over, Refusal> {
        let no = |why: &str| Err(Refusal::Unsupported(why.into()));
        let o = s.opened.as_ref().ok_or(Refusal::Gone)?;
        let to = p["with"]["agent"].as_str().unwrap_or("");
        if o.t.row.parent.is_some() { return no("A helper's agent is its lead's choice. Nothing was sent."); }
        if o.starting.is_some() { return Err(Refusal::Busy("Its agent is starting. Nothing was sent.".into())); }
        if s.cut.is_some() { return Err(Refusal::NotSwitched("cut", crate::switching::CUT.into())); }
        let head = head(&o.t);
        let (pane, pid, conv) = if s.home() { (String::new(), 0, head.id.clone()) } else {
            let target = koala::Target::selected(s).ok_or(Refusal::Gone)?;
            (target.pane, target.pid, target.conv)
        };
        if conv.is_empty() { return no("Nothing was said there yet: begin a new thread with that agent. Nothing was sent."); }
        if (to == "pi" || to == "grok" && s.agent != "grok") && !s.may(&s.agent).is_empty() && p["never_asks"] != true {
            let says = if to == "pi" { "pi never asks before it does something." } else { crate::session::GROK_DECIDES };
            return Err(Refusal::NotSwitched("never_asks", format!("{says} Nothing was sent.")));
        }
        if s.state.background > 0 && p["ends_programs"] != true {
            return Err(Refusal::NotSwitched("gone", "Programs it left running would end with it. Look again, then send this. Nothing was sent.".into()));
        }
        let project = s.koala_project.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(crate::switching::Over { pane, pid, conv, folder: if head.conv.cwd.is_empty() { head.cwd } else { head.conv.cwd }, project, from: s.agent.clone(), was: (s.model.clone(), s.effort.clone()), agent: to.into(), model, effort })
    }

    /// Something for the open thread: for no other one, wherever it is.
    fn to_open(&mut self, s: &mut Session, method: &str, p: &Value, id: &Value) -> Option<Result<Value, Refusal>> {
        if self.new_layout && method == "say" && s.opened.as_ref().is_some_and(|o| o.is(p["thread"].as_str().unwrap_or("")) && o.missing_folder()) {
            return Some(Err("The folder is gone. Nothing was sent.".into()));
        }
        // before it goes to another machine: an older mallee there would say the words to a model nobody chose
        let chosen = match if method == "handoff_live" { Ok(None) } else { self.chosen(s, p) } {
            Ok(chosen) => chosen,
            Err(no) => return Some(Err(no)),
        };
        if method == "say" && let Some(chosen) = chosen.as_ref().filter(|_| p["with"]["agent"] != p["from"]["agent"]) {
            return Some(crate::start::words(p).and_then(|_| self.over(s, p, chosen.clone())).map(|over| json!({"over": over})));
        }
        let thread = p["thread"].as_str().unwrap_or("");
        if let Some(far) = &self.phone.far {
            if far.thread != thread && far.asked != thread { return Some(Err(Refusal::Gone)); }
            let machine = far.machine.clone();
            if matches!(method, "commands" | "names" | "here" | "file") { return Some(Err(Refusal::Unsupported(format!("Its agent works on {machine}.")))); }
            if !far.ready { return Some(Err(Refusal::Busy(format!("{machine} is not connected. Nothing was sent.")))); }
            return self.pass(&machine, method, p.clone(), id).err().map(Err);
        }
        let Some(o) = s.opened.as_ref().filter(|o| o.is(thread)) else { return Some(Err(Refusal::Gone)) };
        if method == "plan" { return Some(plan(s)); }
        if matches!(method, "review" | "fix" | "picture" | "file") && let Some(machine) = o.elsewhere() {
            return Some(Err(Refusal::Unsupported(format!("Its changes are on {machine}. Open the thread there."))));
        }
        if matches!(method, "commands" | "names" | "here") {
            if let Some(machine) = o.elsewhere() { return Some(Err(Refusal::Unsupported(format!("Its agent works on {machine}.")))); }
            // (asked by `mallee web` itself, before it takes a file for it)
            if method == "here" { return Some(Ok(json!(true))); }
            let agent = p["agent"].as_str().unwrap_or(&s.agent).to_owned();
            if method == "commands" && !mux::AGENTS.contains(&&*agent) { return Some(Err(Refusal::Unsupported("Mallee doesn't know that agent.".into()))); }
            let (commands, typed) = (method == "commands", p["typed"].as_str().unwrap_or("").to_owned());
            let (folder, names, tx, id) = (o.folder().to_owned(), self.phone.names.clone(), s.tx.clone(), id.clone());
            // (a disk can be slow, and git: as with `agents`, nobody waits for it)
            std::thread::spawn(move || {
                let told = if commands { Ok(crate::serve::commands(&agent, Path::new(&folder))) } else { names.told(&folder, &typed) };
                let _ = tx.send(Msg::Home(News::Answered(match told {
                    Ok(told) => json!({"id": id, "result": told}),
                    Err(no) => no.reply(id),
                })));
            });
            return None;
        }
        if method == "agents" {
            if let Some(machine) = o.elsewhere() {
                return Some(Err(Refusal::Unsupported(format!("Its agent works on {machine}. Open the thread there."))));
            }
            let (folder, host, tx, id) = (o.folder().to_owned(), self.host.clone(), s.tx.clone(), id.clone());
            // a list of models can take its agent some seconds, or hang: not `work`, which a phone that left would wait for,
            // the thread still held
            std::thread::spawn(move || {
                let agents = crate::agents::requested(mallee_threads::opencode::Discovery::retry());
                let told = crate::serve::composer(&agents, &host, Path::new(&folder));
                let _ = tx.send(Msg::Home(News::Reviewed(id, Ok(told))));
            });
            return None;
        }
        if method == "review" {
            let (folder, tx, id) = (o.folder().to_owned(), s.tx.clone(), id.clone());
            self.phone.work.go(move || { let _ = tx.send(Msg::Home(News::Reviewed(id, crate::phone_review::read(&folder)))); });
            return None;
        }
        if method == "picture" {
            let (folder, tx, id) = (o.folder().to_owned(), s.tx.clone(), id.clone());
            let (path, before) = (p["path"].as_str().unwrap_or("").to_owned(), p["before"] == true);
            self.phone.work.go(move || { let _ = tx.send(Msg::Home(News::Reviewed(id, crate::phone_review::picture(&folder, &path, before)))); });
            return None;
        }
        if method == "file" {
            if !self.web { return Some(Err(Refusal::Unsupported("Use Mallee in a terminal for it.".into()))); }
            if o.t.row.koala || o.folder().is_empty() { return Some(Err(Refusal::Unsupported("This thread has no checkout.".into()))); }
            let (folder, tx, id) = (o.folder().to_owned(), s.tx.clone(), id.clone());
            let path = p["path"].as_str().unwrap_or("").to_owned();
            self.phone.work.go(move || { let _ = tx.send(Msg::Home(News::Reviewed(id, crate::phone_review::file(&folder, &path)))); });
            return None;
        }
        if o.starting.is_some() { return Some(Err(Refusal::Busy("Its agent is starting. Nothing was sent.".into()))); }
        // "Go on" is said to what stopped after this message, by its time: a turn's number isn't the same in every window
        if let Some(at) = p["goes_on"].as_str() {
            let last = s.live.values().rev().map(|t| &**t).chain(s.before.iter().rev()).find(|t| t.kind == "asked");
            let Some(last) = last else { return Some(Err(Refusal::Busy("Its thread isn't read yet. Nothing was sent. Try again in a moment.".into()))) };
            if at.is_empty() || at != last.at { return Some(Err(Refusal::WentOn)); }
        }
        if method.starts_with("plan-") {
            return Some(self.may_reply_plan(s, method, p).and_then(|()| self.reply_plan(s, method, p)).map_err(|e| if self.web { surely(e) } else { e }));
        }
        if method == "fix" {
            let through = s.live.keys().next_back().copied().unwrap_or(0);
            return Some(crate::phone_review::fix(o.folder(), p).and_then(|words| {
                if s.home() { return self.resume(s, words, None, None); }
                s.target().check_phone()?;
                s.phone_prompt(&words, p["steer"] == true, false)?;
                Ok(json!({"through": through}))
            }));
        }
        // its target is the old agent's until the new one is there: neither of them gets it
        if method == "say" && s.cut.is_none() && s.switch.as_ref().is_some_and(|w| w.at == crate::switching::At::Going) { return Some(Err(Refusal::Busy(crate::switching::GOING.into()))); }
        if p["target"].is_null() {
            if method != "say" || !s.home() { return Some(Err(Refusal::Gone)); }
            // whatever refuses here comes before its agent starts: nothing was typed, and the code says so
            return Some(crate::start::words(p).and_then(|words| self.resume(s, words, None, chosen)).map_err(|e| match e {
                Refusal::Message(why) => Refusal::Busy(why),
                e => e,
            }));
        }
        if p["target"].get("machine").is_some_and(|m| *m != json!(o.t.row.machine)) { return Some(Err(Refusal::Gone)); }
        Some(session_request(s, method, p).map_err(|e| match e {
            // the browser shows the two beside it; a phone has no such choice yet, and knows `busy`
            Refusal::Busy(why) if why == crate::switching::CUT => if self.web { Refusal::NotSwitched("cut", why) }
                else { Refusal::Busy(CHOOSE_THERE.into()) },
            e => e,
        }))
    }

    /// Whether the plan's reply is for the agent that was shown. A phone may name none; the browser has to.
    fn may_reply_plan(&self, s: &Session, method: &str, p: &Value) -> Result<(), Refusal> {
        let no = |code, why: &str| Err(Refusal::NotSwitched(code, why.into()));
        // ponytail: a thread at rest isn't taken up by it: `say` looks at model, limit and a press tried again, `resume` from here doesn't
        if self.web && s.home() { return no("gone", "Its agent has ended. Write to it first. Nothing was sent."); }
        if self.web || !p["target"].is_null() {
            let target = serde_json::from_value::<koala::Target>(p["target"].clone()).map_err(|_| Refusal::Gone)?;
            if s.phone_lease.is_none() || koala::Target::selected(s).as_ref() != Some(&target) { return Err(Refusal::Gone); }
        }
        if !self.web { return Ok(()); }
        if s.switch.as_ref().is_some_and(|w| w.at == crate::switching::At::Going) { return Err(Refusal::Busy(crate::switching::GOING.into())); }
        // its own choices say which mode it goes on in: one of those is picked, by `answer`
        if method == "plan-start" && s.state.asks.is_some() { return no("asks", "Pick one of its own answers. Nothing was sent."); }
        Ok(())
    }

    /// Why a plan's reply didn't arrive: for a page, `failed` where it is the no that comes before any key.
    fn unpressed(&self, agent: &str, e: String) -> Refusal {
        if self.web && e == crate::plan::unseen(agent) { Refusal::NotSwitched("failed", e) } else { undelivered(e) }
    }

    /// Start, or a comment on a line, for the version of the plan the phone was shown and no other.
    fn reply_plan(&mut self, s: &mut Session, method: &str, p: &Value) -> Result<Value, Refusal> {
        use crate::plan::Reply;
        let (plan, text, version) = s.phone_plan().ok_or(Refusal::PlanChanged)?;
        if p["version"].as_str() != Some(&version) { return Err(Refusal::PlanChanged); }
        if plan.started { return Err("This plan is started already. Nothing was sent.".into()); }
        if method == "plan-start" && crate::sub::by_an_agent() { return Err("Only the person can start a plan. Nothing was sent.".into()); }
        let mut reply = if method == "plan-start" {
            // (before any key)
            s.may_approve(false).map_err(|e| self.unpressed(&s.agent, e))?;
            Reply::Start
        }
            else if p["comments"].is_null() { comments(&json!([{"line": p["line"], "words": p["text"]}]), &text)? }
            else { comments(&p["comments"], &text)? };
        // (whether claude's own field takes a line break isn't known: it could send the first line alone)
        if self.web && s.agent == "claude" && s.state.asks.is_some() && let Reply::Comment { words, .. } = &mut reply { *words = one_line(words); }
        if s.home() {
            if !plan.current() { return Err(Refusal::PlanChanged); }
            self.resume(s, plan.words(&reply), Some((plan, reply)), None)?;
        } else {
            s.phone_reply_plan(&plan, &reply).map_err(|e| self.unpressed(&plan.agent, e))?;
        }
        Ok(json!(true))
    }

    /// Says something to a thread at rest: its agent is started on that conversation, off this thread.
    fn resume(&mut self, s: &mut Session, words: String, plan: Option<(crate::plan::Plan, crate::plan::Reply)>, chosen: Option<(String, String)>) -> Result<Value, Refusal> {
        let Some(o) = &mut s.opened else { return Err(Refusal::Gone) };
        let head = head(&o.t);
        if head.id.is_empty() || head.conv.file.as_os_str().is_empty() { return Err("There is no thread to resume.".into()); }
        // held until its agent says it has the conversation: a phone that lost this connection asks on another
        let held = held(&crate::config_file("phone-resumes"), &format!("{}:{}", head.agent, head.id)).map_err(Refusal::Busy)?;
        // taken up since, on the desktop or by an earlier say: shown as it is now, and nothing sent
        if let Some(pane) = mux::all_panes().into_iter().find(|p| p.agent == head.agent && p.alive != Some(false) && koala::Target::of(p).conv == head.id) {
            let t = o.t.clone();
            // (only its process said so: labelled, the next reading lists it there)
            if pane.conversation() != head.id && pane.terminal.is_none() { mux::tag(&pane.id, "conv", &head.id); }
            if let Ok(lease) = lease(&pane) { attach(s, lease, pane, &t); }
            return Err(Refusal::Gone);
        }
        // the agent it was listed with still runs, and nothing says which conversation it has: a second one must not start
        if let Some(old) = o.t.pane.as_ref().filter(|_| o.t.row.live)
            && mux::all_panes().iter().any(|p| p.id == old.id && p.pid == old.pid && p.alive != Some(false) && p.conversation().is_empty()) {
            return Err("Its agent may still have this thread open. Nothing was sent. Say it on its machine.".into());
        }
        mux::can_resume(&head.conv, &mux::try_all_panes()?)?;
        if !Path::new(&head.cwd).is_dir() { return Err("Its folder is gone, so it can't be resumed.".into()); }
        let key = o.t.row.thread.clone();
        o.starting = Some(words.clone());
        o.chosen.clone_from(&chosen);
        if head.agent == "opencode" { s.retry_opencode(); }
        self.phone.resuming.insert(key.clone(), words.clone());
        s.dirty = true;
        let (tx, project, pressed) = (s.tx.clone(), s.koala_project.clone(), crate::acts::now());
        let chosen = chosen.map(|to| wakes_on(&s.model, to));
        self.phone.work.go(move || {
            let _held = held;
            let _ = crate::hooks::ensure();
            let mut session = delivery::session(&head, None);
            (session.koala_project, session.wakes_on, session.pressed) = (project, chosen, Some(pressed));
            let mut pane = None;
            let typed = std::cell::Cell::new(false);
            let mut unnamed = None;
            let result = delivery::resume(&mut session, &head, &mut pane, |s, p| {
                unnamed = s.refusal().map(String::from);
                let mut say = |words: &str| {
                    typed.set(true);
                    s.say(words);
                    delivery::finish(s)
                };
                match &plan {
                    Some((plan, reply)) => crate::plan::deliver(p, plan, reply, say),
                    None => say(&words),
                }
            });
            let _ = tx.send(Msg::Home(News::Resumed(key, pane, result.map_err(|e| (e, typed.get())))));
            // (after it: the thread is there again by then)
            if let Some(why) = unnamed { let _ = tx.send(Msg::Failed(why)); }
        });
        Ok(json!({"through": s.live.keys().next_back().copied().unwrap_or(0)}))
    }

    /// Opens one of this machine's. Refused, the thread open before stays.
    fn open_here(&self, s: &mut Session, t: &Thread, asked: &str) -> Result<(), Refusal> {
        let pane = running(t);
        let held = match &pane {
            Some(p) if s.phone_lease.is_some() && s.pane() == p.id => s.phone_lease.take(),
            Some(p) => Some(lease(p)?),
            None if t.head.conv.file.as_os_str().is_empty() => return Err(Refusal::Gone),
            None => None,
        };
        let cwd = if t.head.conv.cwd.is_empty() { &t.head.cwd } else { &t.head.conv.cwd };
        s.phone_open(if t.row.koala { "" } else { cwd });
        match (pane, held) {
            (Some(p), Some(lease)) => attach(s, lease, p, t),
            _ => {
                (s.agent, s.model) = (t.head.agent.clone(), t.head.model.clone());
                s.found(head(t));
            }
        }
        s.opened = Some(Box::new(Opened { asked: asked.into(), t: t.clone(), helpers: self.helpers(&t.row.thread), jobs: self.jobs_of(t),
            starting: self.phone.resuming.get(&t.row.thread).cloned(), chosen: None, review: Default::default() }));
        if self.new_layout && let Some(o) = &mut s.opened { o.t.head.gone = o.missing_folder(); }
        s.dirty = true;
        Ok(())
    }

    /// The sample's first thread open, as if by the id it had.
    #[cfg(test)]
    pub(crate) fn sample_open(&self, s: &mut Session) {
        let t = self.threads[0].clone();
        s.opened = Some(Box::new(Opened { asked: "pane:7:%2".into(), helpers: self.helpers(&t.row.thread), jobs: None, t, starting: None, chosen: None, review: Default::default() }));
    }

    /// A codex helper's approval, of a command longer than a screen.
    #[cfg(test)]
    pub(crate) fn sample_leave(&self, s: &mut Session) -> Value {
        let command = "cargo test --workspace \\\n  --locked";
        let a = types::Asks { text: "Would you like to run the following command?".into(), prompt: Some("5f0c".into()), numbered: true, selected: 1,
            options: ["Yes, proceed (y)", "Yes, and don't ask again for commands that start with `cargo test` (p)", "No, and tell Codex what to do differently (esc)"].map(String::from).to_vec(), ..Default::default() };
        let mut asks = asks::describe(&a, "codex");
        asks["request"] = json!("5f0c");
        let (once, deny) = asks::leave::once_and_deny("codex", &a);
        let row = self.threads.iter().map(|t| &t.row).find(|r| r.agent == "codex" && r.parent.is_some()).unwrap();
        for (key, value) in [("kind", json!("permission")), ("command", json!(command)), ("whole", json!(true)), ("once", json!(once.unwrap())), ("deny", json!(deny.unwrap())),
            ("asked_by", json!({"name": row.name, "agent": "codex"})), ("machine", json!(row.machine)), ("cwd", json!("~/src/mallee.factory"))] { asks[key] = value; }
        let mut state = crate::serve::state(s);
        (state["event"], state["asks"]) = (json!("state"), asks);
        state
    }

    /// claude at its own approval of the plan it gave.
    #[cfg(test)]
    pub(crate) fn sample_approval(&self, s: &mut Session) -> Value {
        let a = types::Asks { text: "Would you like to proceed?".into(), prompt: Some("77d0".into()), numbered: true, selected: 1,
            options: ["Yes, and use auto mode", "Yes, manually approve edits", "Tell Claude what to change"].map(String::from).to_vec(), ..Default::default() };
        let mut asks = asks::describe(&a, "claude");
        asks["request"] = json!("77d0");
        s.state.asks = Some(a);
        s.opened.as_ref().unwrap().tell_leave(s, &mut asks, "/srv/mallee.factory");
        s.state.asks = None;
        let mut state = crate::serve::state(s);
        (state["event"], state["asks"]) = (json!("state"), asks);
        state
    }

    /// The same thread, as one run on another machine from a pane here.
    #[cfg(test)]
    pub(crate) fn sample_elsewhere(&self, s: &mut Session) {
        if let Some(o) = &mut s.opened {
            o.t.pane = Some(mux::Pane { machine: "box".into(), ..Default::default() });
            o.t.row.machine = "box".into();
        }
    }

    fn helpers(&self, parent: &str) -> Vec<Row> {
        self.threads.iter().filter(|t| t.row.parent.as_deref() == Some(parent)).map(|t| Row { at: None, was: None, ..t.row.clone() }).collect()
    }

    /// Those of its checkout, when that is on this machine.
    fn jobs_of(&self, t: &Thread) -> Option<Vec<Job>> {
        if t.pane.as_ref().is_some_and(|p| !p.machine.is_empty()) { return None; }
        Some(self.jobs.as_ref()?.iter().filter(|j| j.run.wt == t.head.cwd).cloned().collect())
    }

    /// The open thread as the list now has it: named, with other helpers, taken up on the desktop.
    fn refresh(&self, s: &mut Session) {
        let Some(o) = &mut s.opened else { return };
        let gone = self.new_layout && o.missing_folder();
        if gone != o.t.head.gone { o.t.head.gone = gone; s.dirty = true; }
        let Some(t) = self.threads.iter().find(|t| t.row.is(&o.t.row.thread)) else { return };
        let (helpers, jobs) = (self.helpers(&t.row.thread), self.jobs_of(t));
        // a review can come while its thread does nothing
        let review = o.review.get().is_some_and(|(_, was)| o.kept() != was);
        if t.row != o.t.row || helpers != o.helpers || jobs != o.jobs || review { s.dirty = true; }
        (o.t, o.helpers, o.jobs) = (t.clone(), helpers, jobs);
        o.t.head.gone = gone;
        if o.starting.is_none() && s.home() && let Some(p) = running(t) && let Ok(lease) = lease(&p) {
            attach(s, lease, p, t);
        }
    }

    pub(crate) fn news(&mut self, s: &mut Session, news: News) {
        let mut link = None;
        match &news {
            News::Resumed(key, pane, result) => {
                self.phone.resuming.remove(key);
                if let Err((e, typed)) = result {
                    let mut event = json!({"event": "send_failed", "thread": key, "error": e, "disconnected": pane.is_none(), "typed": typed});
                    if !typed && e == crate::delivery::STARTUP && let Some(p) = pane {
                        event["startup"] = json!(crate::koala::Target::of(p));
                    }
                    self.phone.out.push(event);
                }
                if let Some(o) = s.opened.as_mut().filter(|o| o.is(key)) {
                    o.starting = None;
                    let chosen = o.chosen.take();
                    s.dirty = true;
                    let t = o.t.clone();
                    if s.home() && let Some(p) = pane.as_ref().filter(|p| p.conversation() == t.head.conv.id) && let Ok(lease) = lease(p) {
                        attach(s, lease, (**p).clone(), &t);
                        // (the list still says the one from before)
                        if let Some((model, effort)) = chosen.filter(|(model, _)| !model.is_empty()) { s.is_on(model, Some(effort).filter(|e| !e.is_empty())); }
                    }
                }
                return;
            }
            News::Began(id, thread, unsaid) => {
                if let Ok(thread) = thread {
                    self.phone.begun.push(thread.clone());
                    // its folder can be new too
                    crate::attention::look_again();
                }
                self.phone.out.push(match thread {
                    Ok(thread) => json!({"id": id, "result": {"thread": thread}}),
                    Err(e) => e.clone().reply(id.clone()),
                });
                if let (Ok(thread), Some((e, typed, startup))) = (thread, unsaid) {
                    let mut event = json!({"event": "send_failed", "thread": thread, "error": e, "disconnected": false, "typed": typed});
                    if let Some(to) = startup { event["startup"] = json!(to); }
                    self.phone.out.push(event);
                }
                return;
            }
            News::Answered(told) => self.phone.out.push(told.clone()),
            News::Reviewed(id, read) => {
                self.phone.out.push(match read {
                    Ok(review) => json!({"id": id, "result": review}),
                    Err(e) => json!({"id": id, "error": e}),
                });
                return;
            }
            News::There(name, Word::Up(..)) => link = Some((name.clone(), true)),
            News::There(name, Word::Down(..)) => link = Some((name.clone(), false)),
            _ => {}
        }
        let here = matches!(news, News::Here(..));
        if let Some((name, line)) = self.hear(news) { self.passed(s, &name, line); }
        if here { self.refresh(s); }
        match link {
            Some((name, true)) => self.reopen(&name),
            Some((name, false)) => self.lost(&name),
            None => {}
        }
    }

    /// Answers an `open` that can be by now. What it gives goes to the phone before anything of its session.
    pub(crate) fn tick(&mut self, s: &mut Session) -> (Vec<Value>, bool) {
        *self.front.lock().unwrap() = self.in_sight(s.pane(), crate::attention::on() && !self.phone.glance);
        if let Some(w) = self.phone.waiting.take() {
            match self.try_open(s, &w) {
                None => self.phone.waiting = Some(w),
                Some(Ok(true)) => self.phone.out.push(json!({"id": w.id, "result": true})),
                Some(Ok(false)) => {} // passed on: that machine's answer is its
                Some(Err(why)) => self.phone.out.push(why.reply(w.id)),
            }
        }
        // said as they are seen, not only once a message is refused. (The apps that are out show a note over the thread)
        if std::mem::replace(&mut self.phone.two, s.cut.is_some()) != s.cut.is_some() && s.cut.is_some() && !self.web {
            self.phone.out.push(json!({"event": "note", "text": CHOOSE_THERE}));
        }
        let now = Instant::now();
        while let Some(i) = self.phone.asked.iter().position(|a| a.open.as_ref().is_some_and(|(_, until)| *until <= now)) {
            let a = self.phone.asked.remove(i);
            if !a.dropped { self.phone.out.push(json!({"id": a.id, "error": format!("{} did not answer. Try again.", a.machine)})); }
            self.undo_open(&a.machine);
        }
        self.places_told(&s.agents);
        (std::mem::take(&mut self.phone.out), std::mem::take(&mut self.phone.afresh))
    }

    /// None: not yet. False: another machine opens it.
    fn try_open(&mut self, s: &mut Session, w: &Waiting) -> Option<Result<bool, Refusal>> {
        let late = Instant::now() >= w.until;
        if w.thread.starts_with('@') {
            let Some((link, _)) = self.elsewhere(&w.thread) else { return Some(Err(Refusal::Gone)) };
            let machine = link.name.clone();
            return match link.state {
                Reach::Connecting if !late => None,
                Reach::Connecting => Some(Err(format!("{machine} is not connected yet. Try again.").into())),
                Reach::Offline => Some(Err(format!("{machine} is offline.").into())),
                Reach::Old => Some(Err(Refusal::Unsupported(format!("Mallee on {machine} is older. Update it to open its threads.")))),
                Reach::Ok => {
                    let sent = self.pass(&machine, "open", json!({"thread": w.thread}), &w.id);
                    if sent.is_ok() && let Some(a) = self.phone.asked.last_mut() {
                        a.open = Some((w.thread.clone(), Instant::now() + WAIT + Duration::from_secs(5)));
                    }
                    Some(sent.map(|()| false))
                }
            };
        }
        // one just started may have had its name before the list first held it
        let named = || self.threads.iter().find(|t| t.pane.as_ref().is_some_and(|p| crate::home::unnamed(p) == w.thread));
        let Some(t) = self.threads.iter().find(|t| t.row.is(&w.thread)).or_else(named).cloned() else {
            // one just begun may be in the next reading, and one begun from here is waited for
            let begun = self.phone.begun.contains(&w.thread);
            let looked = w.until <= Instant::now() + WAIT - LOOKED_FOR;
            return (late || (!begun && looked && self.read && self.reads >= w.reads + 2)).then_some(Err(Refusal::Gone));
        };
        let opened = self.open_here(s, &t, &w.thread);
        if opened.is_ok() {
            self.leave_far(None);
            self.phone.afresh = true;
        }
        Some(opened.map(|()| true))
    }

    /// The phone goes on to something else before these were answered.
    fn drop_opens(&mut self) {
        let why = "Another thread was opened.";
        if let Some(w) = self.phone.waiting.take() { self.phone.out.push(json!({"id": w.id, "error": why})); }
        for a in self.phone.asked.iter_mut().filter(|a| a.open.is_some() && !a.dropped) {
            a.dropped = true;
            self.phone.out.push(json!({"id": a.id, "error": why}));
        }
    }

    /// Lets the other machine's thread go, unless the next is there too.
    fn leave_far(&mut self, next: Option<&str>) {
        let Some(far) = self.phone.far.take() else { return };
        if next != Some(far.machine.as_str()) { self.tell(&far.machine, "home", json!({})); }
        self.phone.afresh = true;
    }

    /// A request of this host's own, whose answer nobody waits for.
    fn tell(&self, machine: &str, method: &str, params: Value) {
        if let Some(link) = self.links.iter().find(|l| l.name == machine) {
            let _ = link.send(&json!({"id": HOST, "method": method, "params": params}));
        }
    }

    /// A thread opened there after the phone gave it up: closed, or the one open before opened again. Not while
    /// another is being opened there: that one takes its place, or is refused and then this is done.
    fn undo_open(&mut self, machine: &str) {
        if let Some(next) = self.phone.asked.iter_mut().rfind(|a| a.machine == machine && a.open.is_some()) { next.stray = true; return; }
        if self.phone.far.as_ref().is_some_and(|f| f.machine == machine) { self.reopen(machine); } else { self.tell(machine, "home", json!({})); }
    }

    fn reopen(&mut self, machine: &str) {
        let Some(far) = self.phone.far.as_mut().filter(|f| f.machine == machine) else { return };
        far.ready = false;
        let thread = far.thread.clone();
        let _ = self.pass(machine, "open", json!({"thread": thread}), &json!(REOPEN));
    }

    /// Passes a request on, with the names that machine has for things.
    pub(crate) fn pass(&mut self, machine: &str, method: &str, mut params: Value, id: &Value) -> Result<(), Refusal> {
        let link = self.links.iter().find(|l| l.name == machine).ok_or(Refusal::Gone)?;
        if let Some(thread) = params["thread"].as_str() {
            params["thread"] = json!(thread.strip_prefix(&link.id("")).ok_or(Refusal::Gone)?);
        }
        if (matches!(method, "answer" | "interrupt" | "switch_live" | "handoff_live") || method == "say" && !params["target"].is_null()) && params["target"]["machine"] != link.name {
            return Err(Refusal::Gone);
        }
        if method == "answer" {
            if let Some(machine) = params.get_mut("question").and_then(|q| q.get_mut("machine")) {
                if *machine != link.name { return Err(Refusal::Changed); }
                *machine = json!(link.calls);
            }
        }
        if params["target"].get("machine").is_some_and(|m| *m == json!(link.name)) { params["target"]["machine"] = json!(link.calls); }
        link.send(&json!({"id": id, "method": method, "params": params}))?;
        self.phone.asked.push(Asked { machine: machine.into(), id: id.clone(), open: None, dropped: false, stray: false });
        Ok(())
    }

    /// What another machine said besides its list: an answer to what was passed on, or news of its open thread.
    fn passed(&mut self, s: &mut Session, name: &str, mut line: Value) {
        let Some(link) = self.links.iter_mut().find(|l| l.name == name) else { return };
        if line.get("event").is_none() {
            let Some(i) = self.phone.asked.iter().position(|a| a.machine == name && a.id == line["id"]) else { return };
            let a = self.phone.asked.remove(i);
            let failed = line.get("error").is_some();
            if a.id == json!(PLACES) {
                if let Some(m) = line["result"]["machines"].get_mut(0) { link.places = Some(m.take()); }
                return;
            }
            if a.id == json!(REOPEN) {
                // the phone may have gone on to a thread of another machine
                let Some(far) = self.phone.far.as_mut().filter(|f| f.machine == name) else { return };
                if !failed { far.ready = true; return; }
                // given up there for one opened since: what comes of that decides
                if self.phone.asked.iter().any(|a| a.machine == name && a.open.is_some()) { return self.undo_open(name); }
                self.phone.out.push(json!({"event": "note", "text": line["error"]}));
                self.phone.far = None;
                self.phone.afresh = true;
                return;
            }
            if a.dropped { return if !failed || a.stray { self.undo_open(name) }; }
            if line["result"]["agents"].is_array() {
                line["result"]["machine"] = json!(link.name);
                crate::serve::say_missing(&mut line["result"]["agents"], &link.name);
            }
            if line["result"]["event"] == "state" { link.adopt_state(&mut line["result"]); }
            else if let Some(thread) = line["result"]["thread"].as_str() { line["result"]["thread"] = json!(link.id(thread)); }
            if let Some((thread, _)) = a.open && !failed {
                self.leave_far(Some(name));
                s.phone_home();
                self.phone.far = Some(Far { machine: name.into(), thread: thread.clone(), asked: thread, ready: true });
            }
            self.phone.out.push(line);
            if failed && a.stray { self.undo_open(name); }
            return;
        }
        // words lost in a thread the phone has left since: told whatever is open
        if line["event"] == "send_failed" {
            if let Some(thread) = line["thread"].as_str() { line["thread"] = json!(link.id(thread)); }
            self.phone.out.push(line);
            return;
        }
        let Some(far) = self.phone.far.as_mut().filter(|f| f.machine == name && f.ready) else { return };
        match line["event"].as_str() {
            Some("state") => {
                link.adopt_state(&mut line);
                if let Some(now) = line["thread"].as_str() { far.thread = now.into(); }
                if far.asked != far.thread { line["was"] = json!(far.asked); }
            }
            Some("reset" | "turn" | "note" | "recap") => {}
            _ => return,
        }
        self.phone.out.push(line);
    }

    /// The connection to a machine ended: nothing asked of it will be answered.
    fn lost(&mut self, machine: &str) {
        if let Some(far) = self.phone.far.as_mut().filter(|f| f.machine == machine) { far.ready = false; }
        let (gone, kept) = std::mem::take(&mut self.phone.asked).into_iter().partition(|a: &Asked| a.machine == machine);
        self.phone.asked = kept;
        for a in gone {
            if !a.dropped && a.id != json!(REOPEN) && a.id != json!(PLACES) {
                self.phone.out.push(json!({"id": a.id, "error": format!("The connection to {machine} was lost. Check the thread before you send it again.")}));
            }
        }
    }
}

impl Link {
    /// Its state with the ids and names this list has for them.
    fn adopt_state(&self, state: &mut Value) {
        for key in ["thread", "was"] {
            if let Some(id) = state[key].as_str() { state[key] = json!(self.id(id)); }
        }
        let calls = json!(self.calls);
        let rename = |v: Option<&mut Value>| if let Some(v) = v.filter(|v| **v == calls) { *v = json!(self.name); };
        rename(state.get_mut("machine"));
        rename(state.get_mut("target").and_then(|t| t.get_mut("machine")));
        rename(state.get_mut("asks").and_then(|a| a.get_mut("machine")));
        if let Some(helpers) = state["helpers"].as_array_mut() {
            for h in helpers {
                if let Ok(row) = serde_json::from_value::<Row>(h.clone()) { *h = json!(self.adopt(row)); }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn session() -> Session {
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/agent".into(), String::new(), Default::default(), tx, rx);
        (s.sessions, s.koala_project) = (true, Some("/project".into()));
        s
    }

    fn at_rest(id: &str, dir: &Path) -> Thread {
        let conv = crate::readers::Conversation { agent: "claude", id: id.into(), file: dir.join(format!("{id}.jsonl")), cwd: dir.to_string_lossy().into(), ..Default::default() };
        let row = Row { thread: format!("claude:{id}"), machine: "MacBook".into(), title: "Fix it".into(), project: "shop".into(), ..Default::default() };
        Thread { row, head: types::ConversationHead { id: id.into(), agent: "claude".into(), cwd: conv.cwd.clone(), conv, ..Default::default() }, ..Default::default() }
    }

    fn ask(home: &mut Home, s: &mut Session, id: u64, method: &str, p: Value) -> Vec<Value> {
        let mut lines: Vec<Value> = match home.request(s, method, &p, &json!(id)) {
            Some(Ok(result)) => vec![json!({"id": id, "result": result})],
            Some(Err(e)) => vec![e.reply(json!(id))],
            None => vec![],
        };
        lines.extend(home.tick(s).0);
        lines
    }

    #[test]
    fn missing_folder_keeps_the_thread_and_refuses_a_stale_send() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("library");
        std::fs::create_dir(&folder).unwrap();
        let (mut home, mut s) = (Home::new(root.path().into()), session());
        (home.watched, home.read, home.web, home.new_layout) = (true, true, true, true);
        home.threads = vec![at_rest("a", &folder)];
        ask(&mut home, &mut s, 1, "open", json!({"thread":"claude:a"}));
        assert!(crate::serve::state(&s).get("folder_gone").is_none());
        std::fs::rename(&folder, root.path().join("moved")).unwrap();
        let reply = ask(&mut home, &mut s, 2, "say", json!({"thread":"claude:a","text":"keep this"}));
        assert_eq!(reply[0]["error"], "The folder is gone. Nothing was sent.");
        s.dirty = false;
        home.threads.clear();
        home.refresh(&mut s);
        let state = crate::serve::state(&s);
        assert!(s.dirty && state["folder_gone"] == true && state["thread"] == "claude:a");
        assert!(state.get("missing_project").is_none());
        std::fs::rename(root.path().join("moved"), folder).unwrap();
        s.dirty = false;
        home.refresh(&mut s);
        assert!(s.dirty && crate::serve::state(&s).get("folder_gone").is_none());
    }

    #[test]
    fn headless_pane_has_no_agent_terminal() {
        let (mut home, mut s) = (Home::new("/project".into()), session());
        let mut t = at_rest("a", Path::new("/shop"));
        for (stream, expected) in [("", true), ("stream", false)] {
            t.pane = Some(mux::Pane { id: "%5".into(), agent: "claude".into(), managed: true, stream: stream.into(), ..Default::default() });
            home.threads = vec![t.clone()];
            home.sample_open(&mut s);
            let mut state = json!({"target":{"pane":"%5","agent":"claude"}});
            s.opened.as_ref().unwrap().tell(&s, &mut state);
            assert_eq!(state["agent_terminal"], expected);
        }
    }

    #[test]
    fn a_request_reaches_only_the_thread_open_now() {
        let dir = tempfile::tempdir().unwrap();
        let (mut home, mut s) = (Home::new("/project".into()), session());
        assert!(ask(&mut home, &mut s, 1, "open", json!({"thread": "claude:a"}))[0]["error"].is_string(), "no list was asked for");
        (home.watched, home.read, home.reads) = (true, true, 1);
        home.threads = vec![at_rest("a", dir.path()), at_rest("b", dir.path())];
        assert_eq!(ask(&mut home, &mut s, 2, "open", json!({"thread": "claude:a"})), [json!({"id": 2, "result": true})]);
        let state = crate::serve::state(&s);
        assert_eq!((state["thread"].as_str(), state["target"].is_null(), state["title"].as_str(), state.get("was")), (Some("claude:a"), true, Some("Fix it"), None));
        assert_eq!((s.root.as_path(), s.koala_project.is_none()), (dir.path(), true), "a checkout's thread knows nothing of koala");
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude", "conv": "a"});
        for (method, p) in [
            ("say", json!({"thread": "claude:b", "text": "x"})),
            ("say", json!({"thread": "claude:a", "target": target, "text": "x"})),
            ("answer", json!({"thread": "claude:a", "n": [1]})),
            ("interrupt", json!({"thread": "claude:a"})),
            ("say", json!({"thread": "@box/claude:a", "text": "x"})),
            ("say", json!({"target": target, "text": "x"})),
        ] {
            assert_eq!(ask(&mut home, &mut s, 3, method, p.clone())[0]["code"], "gone", "{method} {p}");
        }
        // to go on from the message it stopped after, and from none before it; and not before they are read
        assert_eq!(ask(&mut home, &mut s, 3, "say", json!({"thread": "claude:a", "target": target, "text": "Go on", "goes_on": "t3"}))[0]["code"], "busy");
        for (n, at) in [(1, "t1"), (3, "t3")] { s.live.insert(n, Box::new(types::Turn { n, kind: "asked".into(), at: at.into(), ..Default::default() })); }
        for (at, code) in [("t1", "went_on"), ("", "went_on"), ("t3", "gone")] {
            assert_eq!(ask(&mut home, &mut s, 3, "say", json!({"thread": "claude:a", "target": target, "text": "Go on", "goes_on": at}))[0]["code"], code, "{at}");
        }
        s.live.clear();
        // while it starts a second say is refused, and it is not at rest for anyone who opens it again
        s.opened.as_mut().unwrap().starting = Some("first".into());
        let second = ask(&mut home, &mut s, 4, "say", json!({"thread": "claude:a", "text": "second"}));
        assert!(second[0]["error"].as_str().unwrap().contains("starting") && home.phone.resuming.is_empty());
        assert_eq!((crate::serve::state(&s)["starting"].as_bool(), crate::serve::state(&s)["pending"].as_str()), (Some(true), Some("first")));
        s.opened.as_mut().unwrap().starting = None;
        // refused before its agent starts: why, with a code, for nothing was typed
        let file = std::mem::take(&mut s.opened.as_mut().unwrap().t.head.conv.file);
        for (text, why) in [("And the plums", "There is no thread to resume."), ("\u{1b}[A", "Remove control characters from the message.")] {
            assert_eq!(ask(&mut home, &mut s, 4, "say", json!({"thread": "claude:a", "text": text}))[0], json!({"id": 4, "code": "busy", "error": why}));
        }
        s.opened.as_mut().unwrap().t.head.conv.file = file;
        // one that is not there: gone once the list was read again, and the one open stays
        assert_eq!(ask(&mut home, &mut s, 5, "open", json!({"thread": "claude:nobody"})), Vec::<Value>::new());
        home.reads += 2;
        assert_eq!(home.tick(&mut s).0, Vec::<Value>::new(), "two quick readings say nothing yet");
        home.phone.waiting.as_mut().unwrap().until -= LOOKED_FOR;
        assert_eq!(home.tick(&mut s).0[0]["code"], "gone");
        // one begun from here is waited for, however often the list was read
        home.phone.begun.push("claude:begun".into());
        assert_eq!(ask(&mut home, &mut s, 5, "open", json!({"thread": "claude:begun"})), Vec::<Value>::new());
        home.reads += 2;
        home.phone.waiting.as_mut().unwrap().until -= LOOKED_FOR;
        assert_eq!(home.tick(&mut s).0, Vec::<Value>::new());
        home.phone.waiting = None;
        assert_eq!(crate::serve::state(&s)["thread"], "claude:a");
        ask(&mut home, &mut s, 6, "home", json!({}));
        assert!(crate::serve::state(&s).get("thread").is_none());
        assert_eq!((s.root.as_path(), s.koala_project.as_deref()), (Path::new("/agent"), Some(Path::new("/project"))));
    }

    #[test]
    fn a_thread_put_away_while_it_is_open_stays_open_and_opens_by_its_address() {
        let dir = tempfile::tempdir().unwrap();
        let (mut home, mut s) = (Home::new("/project".into()), session());
        (home.watched, home.read, home.reads) = (true, true, 1);
        home.threads = vec![at_rest("a", dir.path()), at_rest("b", dir.path())];
        ask(&mut home, &mut s, 1, "open", json!({"thread": "claude:a"}));
        s.state.asks = Some(types::Asks { prompt: Some("one".into()), text: "Which bed first?".into(), options: vec!["Peas".into(), "Corn".into()], ..Default::default() });
        for t in &mut home.threads { t.away = true; }
        home.refresh(&mut s);
        let state = crate::serve::state(&s);
        assert_eq!((state["thread"].as_str(), state["title"].as_str(), state["asks"]["text"].as_str()), (Some("claude:a"), Some("Fix it"), Some("Which bed first?")));
        assert_eq!(home.changed().unwrap()["threads"], json!([]), "neither is listed");
        assert_eq!(ask(&mut home, &mut s, 2, "open", json!({"thread": "claude:b"})), [json!({"id": 2, "result": true})]);
    }

    #[test]
    fn exit_snapshot_is_local_to_the_active_turn_and_new_web_layout() {
        let dir = tempfile::tempdir().unwrap();
        for (busy, stopped, enabled) in [(true,false,true),(false,false,true),(true,true,true),(true,false,false)] {
            let (mut home, mut s) = (Home::new("/project".into()), session());
            (home.watched, home.read, home.reads) = (true, true, 1);
            s.new_layout_web = enabled;
            home.threads = vec![at_rest("a", dir.path())];
            ask(&mut home, &mut s, 1, "open", json!({"thread": "claude:a"}));
            s.target.lock().unwrap().pane = "%999999".into();
            s.busy = busy;
            s.stopped = stopped.then(Instant::now);
            let screen = "working\nconnection closed\nPane is dead";
            s.take(Msg::Ended(s.target().epoch, "connection closed".into(), Some(screen.into())));
            let state = crate::serve::state(&s);
            assert_eq!(state["interrupted"], true);
            if busy && !stopped && enabled {
                assert_eq!(state["ended"], "connection closed");
                assert_eq!(state["final_screen"], screen);
            } else {
                assert!(state.get("ended").is_none() && state.get("final_screen").is_none());
            }
        }
    }

    #[test]
    fn an_open_threads_state_says_that_its_agent_failed_as_it_stops_working() {
        let dir = tempfile::tempdir().unwrap();
        let (mut home, mut s) = (Home::new("/project".into()), session());
        (home.watched, home.read, home.reads) = (true, true, 1);
        home.threads = vec![Thread { away: true, ..at_rest("a", dir.path()) }];
        ask(&mut home, &mut s, 1, "open", json!({"thread": "claude:a"}));
        let says = |s: &Session| { let state = crate::serve::state(s); (state["busy"].as_bool(), state["failed"].as_bool()) };
        let hook = |s: &mut Session, word: &str| { let epoch = s.target().epoch; s.take(Msg::Pane(epoch, word.into(), String::new())); };
        assert_eq!(home.changed().unwrap()["threads"], json!([]), "archived, it is in no list");
        hook(&mut s, "busy");
        assert_eq!(says(&s), (Some(true), Some(false)));
        // before the list was read again
        hook(&mut s, "failed");
        assert_eq!(says(&s), (Some(false), Some(true)));
        hook(&mut s, "busy");
        assert_eq!(says(&s), (Some(true), Some(false)));
        hook(&mut s, "done");
        assert_eq!(says(&s), (Some(false), Some(false)));
        // what it may do, once an agent is there
        assert!(crate::serve::state(&s).get("may").is_none());
        s.target.lock().unwrap().pane = "%999999".into();
        for (mode, may) in [("", "ask"), ("accept edits", "edits"), ("plan", "plan")] {
            s.mode = mode.into();
            assert_eq!(crate::serve::state(&s)["may"], may, "{mode}");
        }
        s.target.lock().unwrap().pane.clear();
        // refused at its limit: said beside the box until another turn begins
        for (refused, says) in [(Some((9, "limit reached: goes on 16:59".to_string())), json!({"says": "limit reached: goes on 16:59", "over": false})),
            (Some((9, crate::acts::OVER.to_string())), json!({"says": crate::acts::OVER, "over": true})), (None, Value::Null)] {
            let epoch = s.target().epoch;
            s.take(Msg::Refused(epoch, refused));
            assert_eq!(crate::serve::state(&s)["limit"], says);
        }
        // its agent gone, no hook speaks: what was last seen of it
        hook(&mut s, "");
        home.threads[0].row.state = State::Failed;
        home.refresh(&mut s);
        assert_eq!(says(&s).1, Some(true));
    }

    /// What is done about a switch goes by what the window was shown, and from the browser alone. That it is done: tests/switch_calls.py
    #[test]
    fn only_the_browser_puts_a_switch_away_or_keeps_one_of_two_agents_and_only_those_it_shows() {
        let dir = tempfile::tempdir().unwrap();
        let (mut home, mut s) = (Home::new("/project".into()), session());
        (home.watched, home.read, home.reads) = (true, true, 1);
        home.threads = vec![at_rest("a", dir.path())];
        ask(&mut home, &mut s, 1, "open", json!({"thread": "claude:a"}));
        let side = |pane: &str, pid| crate::switching::Side { pane: pane.into(), pid, agent: "claude".into(), model: "opus".into(), effort: String::new(), works: false, acted: None, untold: false };
        s.cut = Some(("s1".into(), [side("%1", 7), side("%2", 8)]));
        let notes = |home: &mut Home, s: &mut Session| home.tick(s).0.iter().filter(|l| l["event"] == "note").count();
        assert_eq!((notes(&mut home, &mut s), notes(&mut home, &mut s)), (1, 0), "a phone hears where to choose, once");
        let two = json!([{"pane": "%1", "pid": 7}, {"pane": "%2", "pid": 8}]);
        let keep = |id: &str, pane: &str, sides: &Value| json!({"thread": "claude:a", "id": id, "pane": pane, "sides": sides});
        let back = json!({"thread": "claude:a", "id": "s1", "target": {"pane": "%1", "pid": 7, "agent": "claude", "conv": "a"}});
        let mut code = |home: &mut Home, method: &str, p: &Value| ask(home, &mut s, 2, method, p.clone())[0]["code"].clone();
        for (method, p) in [("keep", &keep("s1", "%1", &two)), ("take_back", &back)] { assert_eq!(code(&mut home, method, p), "unsupported", "a phone"); }
        home.web = true;
        let others = json!([{"pane": "%1", "pid": 7}, {"pane": "%2", "pid": 9}]);
        for p in [keep("s0", "%1", &two), keep("s1", "%3", &two), keep("s1", "%1", &others), keep("s1", "%1", &json!([]))] { assert_eq!(code(&mut home, "keep", &p), "changed", "{p}"); }
        assert_eq!(code(&mut home, "keep", &json!({"thread": "claude:b", "id": "s1", "pane": "%1", "sides": two})), "gone");
        // (it has no agent in hand)
        assert_eq!(code(&mut home, "take_back", &back), "gone");
        // its agent ended in the middle of a switch: what is said next wakes it, and isn't refused as to one being switched
        // (there is nothing to wake here, which is said instead)
        s.cut = None;
        s.switch = Some(crate::switching::Switch { id: "s1".into(), pid: 7, conv: "a".into(), model: "opus".into(), effort: String::new(), was: Default::default(), at: crate::switching::At::Going, why: None, put_away: false, fresh: false, browser: false, agent: String::new() });
        s.opened.as_mut().unwrap().t.head.conv.file = Default::default();
        let says = json!({"thread": "claude:a", "text": "Go on"});
        let error = |home: &mut Home, s: &mut Session| ask(home, s, 3, "say", says.clone())[0]["error"].clone();
        assert_eq!(error(&mut home, &mut s), crate::switching::GOING);
        let epoch = s.target().epoch;
        s.take(Msg::Ended(epoch, String::new(), None));
        assert_eq!(error(&mut home, &mut s), "There is no thread to resume.");
        // Stop on either of them, and on no third
        s.cut = Some(("s1".into(), [side("%1", 7), side("%2", 8)]));
        let stop = |pane: &str, pid: u32| json!({"thread": "claude:a", "target": {"pane": pane, "pid": pid, "agent": "claude", "conv": "a"}});
        let other = |home: &Home, s: &Session, p: &Value| home.other_of_two(s, p).map(|(pane, _)| pane);
        assert_eq!([stop("%2", 8), stop("%2", 9), stop("%3", 8)].map(|p| other(&home, &s, &p)), [Some("%2".into()), None, None]);
        let was = std::mem::replace(&mut s.target.lock().unwrap().pane, "%2".into());
        assert_eq!([stop("%2", 8), stop("%1", 7)].map(|p| other(&home, &s, &p)), [None, Some("%1".into())], "the open one goes the usual way");
        s.target.lock().unwrap().pane = was;
    }

    #[test]
    fn codex_offers_only_this_streams_models_and_refuses_a_pair_together() {
        let (id, dir) = crate::wired::fresh().unwrap();
        crate::wired::open(&id, &[("mallee_agent", "codex")]).unwrap();
        std::fs::write(dir.join("wire"), "codex").unwrap();
        let offered = json!({"id":"models-1","result":{"data":[
            {"model":"old","displayName":"Old","supportedReasoningEfforts":[{"reasoningEffort":"high"}]},
            {"model":"new","displayName":"New","supportedReasoningEfforts":[{"reasoningEffort":"low"}]},
            {"model":"private","hidden":true}
        ]}});
        std::fs::write(dir.join("out.jsonl"), format!("{offered}\n")).unwrap();
        let mut s = session();
        s.agent = "codex".into();
        s.model = "old".into();
        s.target.lock().unwrap().pane = id.clone();
        s.agents = vec![crate::agents::AgentInfo { name: "codex".into(), installed: true, efforts: vec!["low".into(), "high".into()],
            models: vec![crate::agents::Model { id: "stale".into(), ..Default::default() }], ..Default::default() }];
        let mut state = json!({});
        let opened = Opened { asked: "codex:a".into(), t: at_rest("a", &dir), helpers: vec![], jobs: None, starting: None, chosen: None, review: Default::default() };
        opened.tell(&s, &mut state);
        assert_eq!(state["models"].as_array().unwrap().len(), 2);
        assert_eq!(state["models"][1]["id"], "new");
        let choose = |id: &str| wanted(&s, &json!({"agent":"codex","model":id,"effort":"low"}));
        assert!(choose("new").is_ok());
        assert!(choose("stale").is_err() && choose("private").is_err());
        let before = r#"{"model":"old","effort":"high"}"#;
        std::fs::write(dir.join("settings.json"), before).unwrap();
        assert!(matches!(crate::wired::set_model(&id, "new", "high"), Err(crate::wired::SetError::Unchanged(_))));
        assert_eq!(std::fs::read_to_string(dir.join("settings.json")).unwrap(), before);
        crate::wired::set_model(&id, "new", "low").unwrap();
        assert_eq!(crate::wired::labelled(&id, "mallee_model"), "new");
        s.target.lock().unwrap().pane.clear();
        assert!(choose("stale").is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Only what stands in the list, for the agent and the model the window was shown. (No name goes from here to a command line)
    #[test]
    fn the_browser_switches_only_what_it_was_shown_to_what_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let (mut home, mut s) = (Home::new("/project".into()), session());
        (home.watched, home.read, home.reads) = (true, true, 1);
        home.threads = vec![at_rest("a", dir.path())];
        ask(&mut home, &mut s, 1, "open", json!({"thread": "claude:a"}));
        s.agents = vec![crate::agents::AgentInfo { name: "opencode".into(), installed: true, efforts: vec!["high".into()],
            models: ["one", "two"].map(|id| crate::agents::Model { id: id.into(), ..Default::default() }).into(), ..Default::default() }];
        (s.agent, s.model, s.effort) = ("opencode".into(), "one".into(), "high".into());
        *s.target.lock().unwrap() = crate::session::Target { pane: "%1".into(), agent: "opencode".into(), conversation: "a".into(), observing: Some((7, "a".into())), ..Default::default() };
        s.phone_lease = Some(std::fs::File::create(dir.path().join("lease")).unwrap());
        let choice = |agent: &str, model: &str, effort: &str| json!({"agent": agent, "model": model, "effort": effort});
        let good = json!({"thread": "claude:a", "target": {"pane": "%1", "pid": 7, "agent": "opencode", "conv": "a"}, "from": choice("opencode", "one", "high"), "to": choice("opencode", "two", "high")});
        let but = |key: &str, v: Value| { let mut p = good.clone(); p[key] = v; p };
        let code = |home: &Home, s: &Session, p: &Value| home.may_switch(s, p).map_or_else(|e| e.reply(json!(1))["code"].clone(), |v| v);
        assert_eq!(code(&home, &s, &good), "unsupported", "a phone");
        home.web = true;
        assert_eq!(code(&home, &s, &good), json!({"pane": "%1", "pid": 7, "conv": "a", "model": "two", "effort": "high", "was": ["one", "high"], "waits": null}));
        s.switch = Some(crate::switching::Switch { id: "s1".into(), pid: 7, conv: "a".into(), model: "two".into(), effort: String::new(), was: Default::default(), at: crate::switching::At::Waits, why: None, put_away: false, fresh: false, browser: true, agent: String::new() });
        assert_eq!(code(&home, &s, &but("to", choice("opencode", "one", "high")))["waits"], "s1", "back to what runs: the one it was shown is put away");
        s.switch = None;
        for (p, why) in [
            (but("thread", json!("claude:b")), "gone"), (but("target", Value::Null), "gone"), (but("target", json!({"pane": "%1", "pid": 8, "agent": "opencode", "conv": "a"})), "gone"),
            (but("from", choice("opencode", "two", "high")), "changed"), (but("from", choice("opencode", "one", "")), "changed"), (but("from", Value::Null), "changed"),
            (but("to", choice("codex", "two", "high")), "unsupported"), (but("to", choice("opencode", "--auto", "")), "not_offered"), (but("to", choice("opencode", "", "")), "not_offered"),
            (but("to", choice("opencode", "two", "most")), "not_offered"),
        ] { assert_eq!(code(&home, &s, &p), why, "{p}"); }
        // its mode: one of its own, from one of its own, and one that does things unasked only if that was said
        let mode = |home: &Home, s: &Session, p: &Value| home.may_mode(s, p).map_or_else(|e| e.reply(json!(1))["code"].clone(), Value::from);
        let turns = |from: &str, to: &str| { let mut p = good.clone(); (p["from"], p["to"]) = (json!(from), json!(to)); p };
        let mut yes = turns("plan", "build");
        assert_eq!(mode(&home, &s, &yes), "never_asks");
        yes["never_asks"] = json!(true);
        assert_eq!((mode(&home, &s, &yes), mode(&home, &s, &turns("build", "plan"))), (json!("build"), json!("plan")));
        assert_eq!((mode(&home, &s, &turns("build", "auto")), mode(&home, &s, &turns("", "plan"))), (json!("unsupported"), json!("unsupported")));
        // a plan's reply: to the agent that was shown, and no start over its own question
        let reply = |home: &Home, s: &Session, method: &str, p: &Value| home.may_reply_plan(s, method, p).err().map(|e| e.reply(json!(1))["code"].clone());
        let other_pid = but("target", json!({"pane": "%1", "pid": 8, "agent": "opencode", "conv": "a"}));
        assert_eq!([reply(&home, &s, "plan-start", &good), reply(&home, &s, "plan-start", &other_pid), reply(&home, &s, "plan-comment", &but("target", Value::Null))],
            [None, Some(json!("gone")), Some(json!("gone"))]);
        s.state.asks = Some(types::Asks { text: "Would you like to proceed?".into(), ..Default::default() });
        assert_eq!([reply(&home, &s, "plan-start", &good), reply(&home, &s, "plan-comment", &good)], [Some(json!("asks")), None]);
        home.web = false;
        assert_eq!([reply(&home, &s, "plan-start", &but("target", Value::Null)), reply(&home, &s, "plan-start", &other_pid)], [None, Some(json!("gone"))], "a phone may name none");
        (home.web, s.state.asks) = (true, None);
        let mut other = turns("build", "plan");
        other["target"]["pid"] = json!(8);
        assert_eq!(mode(&home, &s, &other), "gone");
        for agent in ["codex", "pi"] {
            s.agent = agent.into();
            assert!(s.opened.as_ref().unwrap().modes(&s).is_empty(), "{agent}'s screen doesn't say its mode");
        }
        s.agent = "opencode".into();
        // a fork: the agent stays as it is, and the new one is told what this process found
        let fork = |home: &Home, s: &Session, p: &Value| home.may_fork(s, p).map_or_else(|e| e.reply(json!(1))["code"].clone(), |v| v);
        let mut forks = good.clone();
        forks["text"] = json!("Try the other way");
        // (its mode is read off its screen: one that no tmux has)
        s.target.lock().unwrap().pane = "no such pane".into();
        forks["target"]["pane"] = json!("no such pane");
        let started = fork(&home, &s, &forks);
        assert_eq!([&started["lead"], &started["conv"], &started["agent"], &started["model"], &started["mode"]], ["no such pane", "a", "opencode", "two", "ask"], "it asks, for nothing says that the old one doesn't");
        let forks_but = |key: &str, v: Value| { let mut p = forks.clone(); p[key] = v; p };
        assert_eq!(fork(&home, &s, &forks_but("to", Value::Null))["model"], "one", "none named: what the thread runs on");
        for (p, why) in [(forks_but("from", choice("opencode", "two", "high")), "changed"), (forks_but("to", choice("opencode", "--auto", "")), "not_offered"),
            (forks_but("thread", json!("claude:b")), "gone"), (forks_but("text", json!(" ")), "failed")] { assert_eq!(fork(&home, &s, &p), why, "{p}"); }
        s.model = "of-old".into();
        let own = fork(&home, &s, &{ let mut p = forks_but("from", choice("opencode", "of-old", "high")); p["to"] = Value::Null; p });
        assert_eq!([&own["agent"], &own["model"]], ["opencode", ""], "its own, that is listed no more");
        let listed = std::mem::take(&mut s.agents[0].models);
        let own = fork(&home, &s, &{ let mut p = forks_but("from", choice("opencode", "of-old", "high")); p["to"] = Value::Null; p });
        assert_eq!(own["model"], "of-old", "no list yet: it goes by its name");
        (s.model, s.agents[0].models) = ("one".into(), listed);
        s.agents.push(crate::agents::AgentInfo { name: "pi".into(), ..s.agents[0].clone() });
        let mut pi = forks_but("to", choice("pi", "two", "high"));
        assert_eq!(fork(&home, &s, &pi), "never_asks");
        pi["never_asks"] = json!(true);
        assert_eq!(fork(&home, &s, &pi)["mode"], "", "pi has no mode that asks");
        s.agents.push(crate::agents::AgentInfo { name: "grok".into(), ..s.agents[0].clone() });
        let mut grok = forks_but("to", choice("grok", "two", "high"));
        assert_eq!(fork(&home, &s, &grok), "never_asks");
        grok["never_asks"] = json!(true);
        assert_eq!(fork(&home, &s, &grok)["agent"], "grok");
        s.busy = true;
        assert_eq!(fork(&home, &s, &forks), "busy");
        s.busy = false;
        home.web = false;
        assert_eq!(fork(&home, &s, &forks), "unsupported", "a phone");
        home.web = true;
        s.target.lock().unwrap().pane = "%1".into();
        s.state.background = 1;
        assert_eq!(code(&home, &s, &good), "changed", "programs would end, and the page didn't say so");
        assert_eq!(code(&home, &s, &but("ends_programs", json!(true)))["model"], "two");
        s.opened.as_mut().unwrap().t.row.parent = Some("claude:lead".into());
        assert_eq!(code(&home, &s, &but("ends_programs", json!(true))), "unsupported", "a helper");
    }

    /// A thread at rest, and the model it is to go on with: it goes with the words, or they don't go.
    #[test]
    fn words_for_a_chosen_model_never_wake_an_agent_on_another() {
        let dir = tempfile::tempdir().unwrap();
        let (mut home, mut s) = (Home::new("/project".into()), session());
        (home.watched, home.read, home.reads) = (true, true, 1);
        home.threads = vec![at_rest("a", dir.path())];
        ask(&mut home, &mut s, 1, "open", json!({"thread": "claude:a"}));
        s.agents = vec![crate::agents::AgentInfo { name: "claude".into(), installed: true, efforts: vec!["high".into()],
            models: ["one", "two", "--auto"].map(|id| crate::agents::Model { id: id.into(), ..Default::default() }).into(), ..Default::default() }];
        (s.model, s.effort) = ("one".into(), String::new());
        let choice = |agent: &str, model: &str| json!({"agent": agent, "model": model, "effort": ""});
        let good = json!({"thread": "claude:a", "text": "Go on", "from": choice("claude", "one"), "with": choice("claude", "two")});
        let but = |key: &str, v: Value| { let mut p = good.clone(); p[key] = v; p };
        assert_eq!(ask(&mut home, &mut s, 2, "say", good.clone())[0]["code"], "unsupported", "a phone's is refused, not said without it");
        home.web = true;
        for (p, why) in [(but("with", choice("claude", "three")), "not_offered"), (but("with", choice("claude", "")), "not_offered"), (but("with", choice("claude", "--auto")), "not_offered"), (but("with", choice("codex", "two")), "not_offered"), (but("from", choice("claude", "two")), "gone"),
            (but("from", Value::Null), "gone"), (but("thread", json!("claude:b")), "gone"), (but("target", json!({"pane": "%1", "pid": 7, "agent": "claude", "conv": "a"})), "gone")] {
            assert_eq!(ask(&mut home, &mut s, 3, "say", p.clone())[0]["code"], why, "{p}");
        }
        assert_eq!(home.chosen(&s, &good), Ok(Some(("two".into(), String::new()))));
        // (the last: whether only the effort was chosen, which chooses no model)
        for (model, effort, alone) in [("one", "high", true), ("two", "high", false), ("two", "", false), ("one", "", false)] {
            assert_eq!(wakes_on("one", (model.into(), effort.into())), (model.into(), effort.into(), alone));
        }
        assert_eq!(home.chosen(&s, &json!({"thread": "claude:a", "text": "Go on"})), Ok(None));
        // another agent: this process starts none, it says what is to be handed over
        for name in ["codex", "pi"] { let there = crate::agents::AgentInfo { name: name.into(), ..s.agents[0].clone() }; s.agents.push(there); }
        let over = ask(&mut home, &mut s, 4, "say", but("with", choice("codex", "two")))[0]["result"]["over"].clone();
        assert_eq!((&over["pane"], &over["conv"], &over["from"], &over["agent"], &over["model"], &over["was"]), (&json!(""), &json!("a"), &json!("claude"), &json!("codex"), &json!("two"), &json!(["one", ""])));
        let mut pi = but("with", choice("pi", "two"));
        assert_eq!(ask(&mut home, &mut s, 5, "say", pi.clone())[0]["code"], "never_asks");
        pi["never_asks"] = json!(true);
        assert_eq!(ask(&mut home, &mut s, 6, "say", pi)[0]["result"]["over"]["agent"], "pi");
        s.agents.push(crate::agents::AgentInfo { name: "grok".into(), ..s.agents[0].clone() });
        let mut grok = but("with", choice("grok", "two"));
        assert_eq!(ask(&mut home, &mut s, 8, "say", grok.clone())[0]["code"], "never_asks");
        grok["never_asks"] = json!(true);
        assert_eq!(ask(&mut home, &mut s, 9, "say", grok)[0]["result"]["over"]["agent"], "grok");
        s.state.background = 1;
        assert_eq!(ask(&mut home, &mut s, 7, "say", but("with", choice("codex", "two")))[0]["code"], "gone", "a program would end with it");
        assert!(home.phone.resuming.is_empty(), "none was started");
    }

    #[test]
    fn a_thread_opened_by_its_panes_id_says_the_one_it_has_now() {
        let dir = tempfile::tempdir().unwrap();
        let (mut home, mut s) = (Home::new("/project".into()), session());
        (home.watched, home.read) = (true, true);
        let mut t = at_rest("a", dir.path());
        t.row.was = Some("pane:7:%1".into());
        home.threads = vec![t];
        assert_eq!(ask(&mut home, &mut s, 1, "open", json!({"thread": "pane:7:%1"}))[0]["result"], true);
        let state = crate::serve::state(&s);
        assert_eq!((state["thread"].as_str(), state["was"].as_str()), (Some("claude:a"), Some("pane:7:%1")));
        for id in ["claude:a", "pane:7:%1"] { assert!(s.opened.as_ref().unwrap().is(id)); }
    }

    #[test]
    fn an_opened_thread_tells_the_jobs_of_its_checkout_and_what_codex_holds() {
        let dir = tempfile::tempdir().unwrap();
        let (mut home, mut s) = (Home::new("/project".into()), session());
        (home.watched, home.read) = (true, true);
        home.threads = vec![at_rest("a", dir.path())];
        let job = |name: &str, wt: &str| Job { session: String::new(), pane: "%9".into(), status: crate::job::Status::Running,
            run: crate::job::Run { id: "1".into(), name: name.into(), wt: wt.into(), cwd: wt.into(), owner: "claude %1".into(), thread: None, program: "cargo".into(), head: String::new(), branch: None, started: 1796032000 } };
        let here = dir.path().to_str().unwrap();
        home.jobs = Some(vec![job("phone-tests", here), job("others", "/src/elsewhere")]);
        ask(&mut home, &mut s, 1, "open", json!({"thread": "claude:a"}));
        let state = crate::serve::state(&s);
        assert_eq!(state["jobs"], json!([{"name": "phone-tests", "program": "cargo", "status": "running", "started": 1796032000}]));
        assert!(state.get("context").is_none());
        // over: none runs. Not to be read: no field, which is not the same
        (home.jobs, s.dirty) = (Some(vec![]), false);
        home.refresh(&mut s);
        assert!(s.dirty && crate::serve::state(&s)["jobs"] == json!([]));
        home.jobs = None;
        home.refresh(&mut s);
        assert!(crate::serve::state(&s).get("jobs").is_none());
        // a job here is none of a thread that works on another machine, in a folder of the same name
        home.jobs = Some(vec![job("phone-tests", here)]);
        let mut away = at_rest("a", dir.path());
        away.pane = Some(mux::Pane { machine: "box".into(), ..Default::default() });
        assert!(home.jobs_of(&away).is_none());

        let said = |n, window| Box::new(types::Turn { n, kind: "said".into(), usage: Some(Box::new(types::Usage { input: 500, cache_read: 95_000, cache_write: 200, out: 300, window, ..Default::default() })), ..Default::default() });
        s.live.insert(1, said(1, 258_000));
        s.live.insert(2, Box::new(types::Turn { n: 2, kind: "asked".into(), ..Default::default() }));
        assert_eq!(crate::serve::state(&s)["context"], json!({"held": 96_000, "most": 258_000}));
        // compacted, codex says 0 of each and only the sum anew; with a full window, the sum is the window
        let file = dir.path().join("codex.jsonl");
        for total in [33_859, 258_000] {
            let zero = json!({"input_tokens": 0, "cached_input_tokens": 0, "output_tokens": 0, "total_tokens": total});
            let lines = [json!({"type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"text": "Done."}]}}),
                json!({"type": "event_msg", "payload": {"type": "token_count", "info": {"last_token_usage": zero, "model_context_window": 258_000}}})];
            std::fs::write(&file, lines.map(|l| format!("{l}\n")).concat()).unwrap();
            let conv = crate::readers::Conversation { agent: "codex", id: "c".into(), file: file.clone(), ..Default::default() };
            let turn = crate::readers::Follower::new(conv).changes().pop().unwrap();
            assert_eq!(turn.usage.as_ref().map(|u| u.window), Some(258_000));
            s.live.insert(3, Box::new(turn));
            assert!(crate::serve::state(&s).get("context").is_none(), "{total}: not 0");
        }
        // one that doesn't say how much it can hold is not guessed at
        s.live.insert(3, said(3, 0));
        assert!(crate::serve::state(&s).get("context").is_none());
        // pi's own count, from its pane; 0 once it summed up; and none of a thread that was here before
        let epoch = s.target().epoch;
        for (of, full, told) in [(epoch, Some((24_000, 200_000)), json!({"held": 24_000, "most": 200_000})), (epoch + 1, Some((9, 10)), json!({"held": 24_000, "most": 200_000})),
            (epoch, Some((0, 200_000)), Value::Null), (epoch, None, Value::Null)] {
            s.take(Msg::Full(of, full));
            assert_eq!(crate::serve::state(&s)["context"], told, "{full:?}");
        }
    }

    #[test]
    fn the_agents_of_a_thread_are_those_of_its_machine_by_the_name_it_has_here() {
        let dir = tempfile::tempdir().unwrap();
        let (mut home, mut s) = (Home::new("/project".into()), session());
        (home.watched, home.read) = (true, true);
        home.threads = vec![at_rest("a", dir.path())];
        home.links = vec![Link::new("box".into())];
        ask(&mut home, &mut s, 1, "open", json!({"thread": "claude:a"}));
        assert_eq!(ask(&mut home, &mut s, 2, "agents", json!({"thread": "claude:b"}))[0]["code"], "gone");
        // the page's `/` and `@`: of the thread that is open, and a phone hasn't them
        assert!(ask(&mut home, &mut s, 9, "commands", json!({"thread": "claude:a"}))[0]["error"].is_string());
        home.web = true;
        std::fs::write(dir.path().join("cart.ts"), "").unwrap();
        for (method, p, told) in [("commands", json!({"agent": "grok"}), json!({"agent": "grok"})), ("names", json!({"typed": "ca"}), json!({"names": [{"path": "cart.ts", "text": "@cart.ts "}]}))] {
            let with = |thread: &str| { let mut p = p.clone(); p["thread"] = json!(thread); p };
            assert_eq!(ask(&mut home, &mut s, 9, method, with("claude:b"))[0]["code"], "gone");
            assert!(ask(&mut home, &mut s, 9, method, with("claude:a")).is_empty());
            let line = loop { if let Msg::Home(News::Answered(line)) = s.rx.recv_timeout(Duration::from_secs(20)).unwrap() { break line; } };
            assert_eq!(line, json!({"id": 9, "result": told}));
        }
        assert_eq!(ask(&mut home, &mut s, 9, "commands", json!({"thread": "claude:a", "agent": "sh"}))[0]["code"], "unsupported");
        // run on another machine from a pane here: what is installed here says nothing of it
        home.sample_elsewhere(&mut s);
        for method in ["commands", "names", "here"] { assert_eq!(ask(&mut home, &mut s, 9, method, json!({"thread": "claude:a"}))[0]["code"], "unsupported"); }
        home.web = false;
        let refused = ask(&mut home, &mut s, 3, "agents", json!({"thread": "claude:a"}));
        assert!(refused[0]["code"] == "unsupported" && refused[0]["error"].as_str().unwrap().contains("box"), "{refused:?}");

        let box_ = far(&mut home, &mut s, "box");
        let said = |home: &mut Home, s: &mut Session, line: Value| { home.news(s, News::There("box".into(), Word::Said(line))); home.tick(s).0 };
        ask(&mut home, &mut s, 4, "open", json!({"thread": "@box/claude:c"}));
        said(&mut home, &mut s, json!({"id": 4, "result": true}));
        assert!(ask(&mut home, &mut s, 5, "agents", json!({"thread": "@box/claude:c"})).is_empty());
        let sent: Value = serde_json::from_str(&box_.try_iter().last().unwrap()).unwrap();
        assert_eq!(sent, json!({"id": 5, "method": "agents", "params": {"thread": "claude:c"}}));
        let told = said(&mut home, &mut s, json!({"id": 5, "result": {"machine": "box.local", "agents": [
            {"name": "claude", "installed": true}, {"name": "pi", "installed": false, "missing": "Not installed on box.local"}]}}));
        assert_eq!(told[0]["result"], json!({"machine": "box", "agents": [{"name": "claude", "installed": true}, {"name": "pi", "installed": false, "missing": "Not installed on box"}]}));
        // where a thread can start, too: also of a host that doesn't say it itself yet
        home.links[0].places = Some(json!({"projects": [], "agents": [{"name": "pi", "installed": false}]}));
        let pi = crate::agents::AgentInfo { name: "pi".into(), ..Default::default() };
        home.host = "MacBook".into();
        let places = home.places(&[pi]);
        assert_eq!(places["machines"][0]["agents"][0]["missing"], "Not installed on MacBook");
        assert_eq!(places["machines"][1]["agents"][0]["missing"], "Not installed on box");
    }

    /// Another machine: what it is sent, and a way to say what it answers.
    fn far(home: &mut Home, s: &mut Session, name: &str) -> mpsc::Receiver<String> {
        let (send, sent) = mpsc::channel();
        home.news(s, News::There(name.into(), Word::Up(send, format!("{name}.local"))));
        sent
    }

    #[test]
    fn remote_start_uses_the_selected_owner_and_returns_its_address() {
        let (mut home, mut s) = (Home::new("/project".into()), session());
        (home.watched, home.read) = (true, true);
        home.links = vec![Link::new("box".into()), Link::new("attic".into())];
        let (peer, other) = (far(&mut home, &mut s, "box"), far(&mut home, &mut s, "attic"));
        let p = json!({"machine":"box","project":"/srv/shop","worktree":"","key":"start-123","text":"hello","agent":"codex","model":""});
        assert!(ask(&mut home, &mut s, 2, "start", p).is_empty());
        let sent: Value = serde_json::from_str(&peer.try_recv().unwrap()).unwrap();
        assert_eq!(sent["params"]["machine"], "box.local");
        assert_eq!(sent["params"]["project"], "/srv/shop");
        assert_eq!(sent["params"]["key"], "start-123");
        assert!(other.try_recv().is_err());
        home.news(&mut s, News::There("box".into(), Word::Said(json!({"id":2,"result":{"thread":"codex:new"}}))));
        assert_eq!(home.tick(&mut s).0[0]["result"]["thread"], "@box/codex:new");
    }

    #[test]
    fn another_machines_thread_is_passed_on_in_order_and_to_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let (mut home, mut s) = (Home::new("/project".into()), session());
        (home.watched, home.read) = (true, true);
        home.threads = vec![at_rest("a", dir.path())];
        home.links = vec![Link::new("box".into()), Link::new("attic".into())];
        ask(&mut home, &mut s, 1, "open", json!({"thread": "claude:a"}));
        let (box_, attic) = (far(&mut home, &mut s, "box"), far(&mut home, &mut s, "attic"));
        let next = |sent: &mpsc::Receiver<String>| serde_json::from_str::<Value>(&sent.try_recv().unwrap()).unwrap();
        let said = |home: &mut Home, s: &mut Session, name: &str, line: Value| { home.news(s, News::There(name.into(), Word::Said(line))); home.tick(s).0 };
        assert!(ask(&mut home, &mut s, 2, "open", json!({"thread": "@box/claude:c"})).is_empty());
        assert_eq!(next(&box_), json!({"id": 2, "method": "open", "params": {"thread": "claude:c"}}));
        // what it says before it answers is of no thread of the phone's
        assert!(said(&mut home, &mut s, "box", json!({"event": "state", "agent": ""})).is_empty());
        assert_eq!(crate::serve::state(&s)["thread"], "claude:a", "the earlier one stays open until then");
        assert_eq!(said(&mut home, &mut s, "box", json!({"id": 2, "result": true})), [json!({"id": 2, "result": true})]);
        assert!(s.opened.is_none() && home.phone.far.is_some());
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude", "conv": "c", "machine": "box.local"});
        let state = said(&mut home, &mut s, "box", json!({"event": "state", "thread": "claude:c", "machine": "box.local", "target": target,
            "helpers": [{"thread": "codex:h", "parent": "claude:c", "machine": "box.local"}]}));
        assert_eq!((state[0]["thread"].as_str(), state[0]["machine"].as_str(), state[0]["target"]["machine"].as_str()), (Some("@box/claude:c"), Some("box"), Some("box")));
        assert_eq!((state[0]["helpers"][0]["parent"].as_str(), state[0]["helpers"][0]["machine"].as_str()), (Some("@box/claude:c"), Some("box")));
        home.web = true;
        let mut switch = json!({"thread":"@box/claude:c","target":state[0]["target"],"key":"switch-123","to":{"agent":"claude","model":"haiku"}});
        switch["target"]["machine"] = json!("attic");
        assert_eq!(ask(&mut home, &mut s, 31, "switch", switch.clone())[0]["code"], "gone");
        switch["target"]["machine"] = json!("box");
        switch["thread"] = json!("@box/claude:old");
        assert_eq!(ask(&mut home, &mut s, 32, "switch", switch.clone())[0]["code"], "gone");
        switch["thread"] = json!("@box/claude:c");
        assert!(ask(&mut home, &mut s, 33, "switch", switch.clone()).is_empty());
        switch["target"]["machine"] = json!("box.local");
        switch["thread"] = json!("claude:c");
        assert_eq!(next(&box_), json!({"id":33,"method":"switch_live","params":switch}));
        assert!(attic.try_recv().is_err());
        said(&mut home, &mut s, "box", json!({"id":33,"result":{"at":"now","id":"switch-123"}}));
        let mut hand = json!({"thread":"@box/claude:c","target":state[0]["target"],"key":"handoff-1","with":{"agent":"codex"},"text":"go"});
        hand["target"]["machine"] = json!("attic");
        assert_eq!(ask(&mut home, &mut s, 34, "handoff", hand.clone())[0]["code"], "gone");
        hand["target"]["machine"] = json!("box");
        hand["thread"] = json!("@box/claude:old");
        assert_eq!(ask(&mut home, &mut s, 35, "handoff", hand.clone())[0]["code"], "gone");
        hand["thread"] = json!("@box/claude:c");
        assert!(ask(&mut home, &mut s, 36, "handoff", hand.clone()).is_empty());
        hand["thread"] = json!("claude:c");
        hand["target"]["machine"] = json!("box.local");
        assert_eq!(next(&box_), json!({"id":36,"method":"handoff_live","params":hand}));
        assert!(attic.try_recv().is_err());
        assert_eq!(said(&mut home, &mut s, "box", json!({"id":36,"result":{"thread":"codex:new"}}))[0]["result"]["thread"], "@box/codex:new");
        home.web = false;
        // news of a machine whose thread is not open is dropped
        assert!(said(&mut home, &mut s, "attic", json!({"event": "turn", "turn": {}})).is_empty());
        // the same pane and conversation elsewhere is another thread
        for thread in ["claude:c", "@attic/claude:c"] {
            assert_eq!(ask(&mut home, &mut s, 3, "answer", json!({"thread": thread, "target": state[0]["target"], "n": [1]}))[0]["code"], "gone");
        }
        assert!(box_.try_recv().is_err() && attic.try_recv().is_err());
        assert!(ask(&mut home, &mut s, 4, "answer", json!({"thread": "@box/claude:c", "target": state[0]["target"], "n": [1]})).is_empty());
        assert_eq!(next(&box_), json!({"id": 4, "method": "answer", "params": {"thread": "claude:c", "target": target, "n": [1]}}));
        let mut message = json!({"thread":"@box/claude:c","target":state[0]["target"],"text":"follow up"});
        message["target"]["machine"] = json!("attic");
        assert_eq!(ask(&mut home, &mut s, 43, "say", message.clone())[0]["code"], "gone");
        assert!(box_.try_recv().is_err() && attic.try_recv().is_err());
        assert_eq!(ask(&mut home, &mut s, 45, "interrupt", message.clone())[0]["code"], "gone");
        assert!(box_.try_recv().is_err());
        let stop = json!({"thread":"@box/claude:c","target":state[0]["target"]});
        assert!(ask(&mut home, &mut s, 46, "interrupt", stop).is_empty());
        assert_eq!(next(&box_), json!({"id":46,"method":"interrupt","params":{"thread":"claude:c","target":target}}));
        said(&mut home, &mut s, "box", json!({"id":46,"result":true}));
        message["target"]["machine"] = json!("box");
        assert!(ask(&mut home, &mut s, 44, "say", message).is_empty());
        assert_eq!(next(&box_), json!({"id":44,"method":"say","params":{"thread":"claude:c","target":target,"text":"follow up"}}));
        said(&mut home, &mut s, "box", json!({"id":44,"result":true}));
        let mut answer = json!({"thread":"@box/claude:c","target":state[0]["target"],"question":{"machine":"attic"},"n":[1]});
        assert_eq!(ask(&mut home, &mut s, 41, "answer", answer.clone())[0]["code"], "changed");
        answer["question"]["machine"] = json!("box");
        assert!(ask(&mut home, &mut s, 42, "answer", answer).is_empty());
        assert_eq!(next(&box_)["params"]["question"]["machine"], "box.local");
        said(&mut home, &mut s, "box", json!({"id":42,"result":true}));
        // refused there: the phone hears why, and the thread open before stays
        ask(&mut home, &mut s, 5, "open", json!({"thread": "@attic/claude:x"}));
        assert_eq!(said(&mut home, &mut s, "attic", json!({"id": 5, "error": "no", "code": "gone"}))[0]["code"], "gone");
        assert_eq!(home.phone.far.as_ref().unwrap().thread, "@box/claude:c");
        // the connection drops: what was asked is answered, nothing more is sent, and it is opened again once back
        home.news(&mut s, News::There("box".into(), Word::Down(Reach::Offline, "no route".into())));
        let lost = home.tick(&mut s).0;
        assert!(lost[0]["id"] == 4 && lost[0]["error"].as_str().unwrap().contains("Check the thread"));
        assert!(ask(&mut home, &mut s, 6, "say", json!({"thread": "@box/claude:c", "text": "x"}))[0]["error"].is_string());
        let box_ = far(&mut home, &mut s, "box");
        assert_eq!(next(&box_)["params"]["thread"], "claude:c");
        assert!(said(&mut home, &mut s, "box", json!({"event": "state"})).is_empty());
        assert!(said(&mut home, &mut s, "box", json!({"id": REOPEN, "result": true})).is_empty());
        assert_eq!(said(&mut home, &mut s, "box", json!({"event": "reset", "count": 0})).len(), 1);
        // back to one here: the other machine lets go
        assert_eq!(ask(&mut home, &mut s, 7, "open", json!({"thread": "claude:a"}))[0]["result"], true);
        assert_eq!((next(&box_)["method"].as_str(), home.phone.far.is_none()), (Some("home"), true));
        // offline or older: said at once
        home.news(&mut s, News::There("box".into(), Word::Down(Reach::Old, "older".into())));
        assert_eq!(ask(&mut home, &mut s, 8, "open", json!({"thread": "@box/claude:c"}))[0]["code"], "unsupported");
        // an open given up for another, that succeeds late, is undone there
        ask(&mut home, &mut s, 9, "open", json!({"thread": "@attic/claude:x"}));
        assert_eq!(ask(&mut home, &mut s, 10, "open", json!({"thread": "claude:a"})).len(), 2);
        while attic.try_recv().is_ok() {}
        assert!(said(&mut home, &mut s, "attic", json!({"id": 9, "result": true})).is_empty());
        assert_eq!((next(&attic)["method"].as_str(), crate::serve::state(&s)["thread"].as_str()), (Some("home"), Some("claude:a")));
    }

    #[test]
    fn a_question_says_when_it_is_the_plans_own_approval() {
        let dir = std::env::temp_dir();
        let ask = |text: &str, options: &[&str], own: &str| types::Asks { text: text.into(), options: options.iter().map(|o| o.to_string()).collect(), own: own.into(), numbered: true, ..Default::default() };
        let told = |agent: &str, a: &types::Asks| {
            let mut s = session();
            (s.agent, s.state.asks) = (agent.into(), Some(a.clone()));
            let mut asks = asks::describe(a, agent);
            let before = asks.clone();
            Opened { asked: "claude:a".into(), t: at_rest("a", &dir), helpers: vec![], jobs: None, starting: None, chosen: None, review: Default::default() }.tell_leave(&s, &mut asks, "/srv/shop");
            assert!(asks::unchanged(&asks, &before) && asks::unchanged(&before, &asks), "echoed with or without it");
            asks.get("plan").cloned()
        };
        for (agent, a) in [
            ("claude", ask("Would you like to proceed?", &["Yes, and use auto mode", "Yes, manually approve edits", "Tell Claude what to change"], "")),
            ("codex", ask("Implement this plan?", &["Yes, implement this plan", "Yes, clear context and implement", "No, stay in Plan mode"], "")),
            ("grok", ask(mallee_driver::asks::GROK_PLAN, &["Approve and build", "Quit the plan"], "s")),
        ] { assert_eq!(told(agent, &a), Some(json!(true)), "{agent}"); }
        for (agent, a) in [
            ("claude", ask("Do you want to proceed?", &["Yes", "Yes, and don't ask again", "No"], "")),
            ("claude", ask("Which tap first?", &["The north one", "The south one"], "")),
            ("codex", ask("Would you like to run the following command?", &["Yes, proceed (y)", "No, and tell Codex what to do differently (esc)"], "")),
            ("agy", ask("Implement this plan?", &["Yes, implement this plan", "No, stay in Plan mode"], "")),
        ] { assert_eq!(told(agent, &a), None, "{agent}: {}", a.text); }
    }

    #[test]
    fn a_question_is_known_to_approve_no_plan_by_its_tool_alone() {
        use crate::readers;
        let (dir, n) = (tempfile::tempdir().unwrap(), std::cell::Cell::new(0));
        // the transcript as each agent writes it, through its own reader (which keeps what it read of a file: each its own)
        let is = |agent: &'static str, lines: &[&Value], question| {
            n.set(n.get() + 1);
            let file = dir.path().join(format!("agent-transcripts/one/{}.jsonl", n.get()));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
            let c = readers::Conversation { agent, id: "one".into(), file, ..Default::default() };
            let turns = match agent { "claude" => readers::claude::read(&c), "codex" => readers::codex::read(&c), "agy" => readers::agy::read(&c), _ => readers::grok::read(&c) };
            assert!(!turns.is_empty());
            no_plan_open(agent, turns.iter(), question, false)
        };
        let questions = json!([{"question": "Which fruit?", "options": [{"label": "Apple", "description": "Crisp."}, {"label": "Pear", "description": "Soft."}]}]);

        let claude = |id: &str, name: &str, input: Value| json!({"type": "assistant", "timestamp": "t", "message": {"id": id, "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}});
        let words = json!({"type": "user", "timestamp": "t", "message": {"content": "Plant the bed"}});
        let said = json!({"type": "assistant", "timestamp": "t", "message": {"id": "m9", "content": [{"type": "text", "text": "Then I go on."}]}});
        let (ask, plan) = (claude("q1", "AskUserQuestion", json!({"questions": questions})), claude("p1", "ExitPlanMode", json!({"plan": "# Beds"})));
        assert!(is("claude", &[&words, &ask], true));
        // its call isn't in the transcript yet, it is another one's, or the agent is past it
        let answered = json!({"type": "user", "timestamp": "t", "toolUseResult": {"questions": questions, "answers": {"Which fruit?": "Pear"}}, "message": {"content": [{"type": "tool_result", "tool_use_id": "q1", "content": "Pear"}]}});
        for lines in [vec![&words], vec![&ask, &words], vec![&words, &ask, &answered], vec![&words, &ask, &said], vec![&words, &ask, &claude("b1", "Bash", json!({"command": "ls"}))]] {
            assert!(!is("claude", &lines, true), "{lines:?}");
            assert!(is("claude", &lines, false), "{lines:?}");
        }
        for question in [true, false] { assert!(!is("claude", &[&words, &plan, &ask], question)); }
        // one left open by an agent that was ended there
        assert!(is("claude", &[&words, &plan, &words, &ask], true) && is("claude", &[&words, &plan, &words], false));

        let codex = |payload: Value| json!({"type": "response_item", "timestamp": "2026-12-22T21:12:00.000Z", "payload": payload});
        let call = |id: &str, name: &str, args: Value| codex(json!({"type": "function_call", "name": name, "call_id": id, "arguments": args.to_string()}));
        let gave = |id: &str, output: &str| codex(json!({"type": "function_call_output", "call_id": id, "output": output}));
        let says = |role: &str, text: &str| codex(json!({"type": "message", "role": role, "content": [{"text": text}]}));
        let words = says("user", "Plant the bed");
        let ask = call("c1", "request_user_input", json!({"questions": questions}));
        let plan = says("assistant", "<proposed_plan>\n# Beds\n</proposed_plan>");
        assert!(is("codex", &[&words, &ask], true));
        assert!(!is("codex", &[&words, &ask, &gave("c1", "{\"answers\":{}}")], true));
        assert!(!is("codex", &[&words, &plan], true) && !is("codex", &[&words, &plan, &ask], true) && is("codex", &[&words, &plan, &words, &ask], true));
        // the one it works on beside: its call ends at once
        let beside = [&words, &call("c2", "request_user_input_async", json!({"questions": [{"title": "Which fruit?", "options": ["Apple", "Pear"]}]})), &gave("c2", "{\"accepted\":true}"),
            &call("c3", "shell", json!({"command": ["ls"]}))];
        assert!(is("codex", &beside, true));
        for next in [&says("assistant", "Then I go on."), &plan, &words] { assert!(!is("codex", &[&beside[..], &[next]].concat(), true), "{next}"); }

        let agy = |step: u64, calls: Value| json!({"step_index": step, "type": "PLANNER_RESPONSE", "source": "MODEL", "created_at": "2026-12-22T21:12:00.000Z", "tool_calls": calls});
        let ask = agy(1, json!([{"name": "ask_question", "args": {"questions": questions}}]));
        assert!(is("agy", &[&ask], true));
        assert!(!is("agy", &[&ask, &json!({"step_index": 2, "type": "GENERIC", "source": "MODEL", "content": "Created At: x\nPear"})], true));
        assert!(!is("agy", &[&agy(1, json!([{"name": "run_command", "args": {"CommandLine": "ls"}}]))], true));

        let grok = |name: &str, input: Value| json!({"role": "assistant", "message": {"content": [{"type": "tool_use", "id": name, "name": name, "input": input}]}});
        let ask = grok("AskQuestion", json!({"questions": questions}));
        assert!(is("grok", &[&ask], true));
        assert!(!is("grok", &[&grok("CreatePlan", json!({"plan": "# Beds"}))], true) && !is("grok", &[&grok("CreatePlan", json!({"plan": "# Beds"})), &ask], true));
    }

    #[test]
    fn comments_on_a_plan_go_as_one_message_or_not_at_all() {
        use crate::plan::Reply;
        let plan = "# Beds\n\n1. Dig\n2. Water\n3. Run the tests\n2. Water\n";
        let steps: Vec<_> = crate::plan::steps(plan).into_iter().map(|(line, _)| line).collect();
        assert_eq!(steps, ["1. Dig", "2. Water", "3. Run the tests", "2. Water"]);
        let of = |all: Value| match comments(&all, plan) { Ok(Reply::Comment { line, words }) => Ok((line, words)), Ok(Reply::Start) => panic!(), Err(e) => Err(e.said()) };
        let one = |line: &str, words: &str| json!({"line": line, "words": words});
        let quoted = |line: &str| crate::plan::quote_line(line);
        assert_eq!(of(json!([one("1. Dig", "Deeper")])), Ok((quoted("1. Dig"), "Deeper".into())));
        let two = format!("Deeper\n\nOn the line {}: By hand", json!(quoted("3. Run the tests")));
        assert_eq!(of(json!([one("1. Dig", "Deeper"), one("3. Run the tests", "By hand")])), Ok((quoted("1. Dig"), two)));
        let (_, all) = of(json!([one("1. Dig", "Deeper\nand wider"), one("3. Run the tests", "By hand")])).unwrap();
        assert_eq!(one_line(&all), format!("Deeper · and wider · On the line {}: By hand", json!(quoted("3. Run the tests"))), "as claude is told while it asks");
        // the same line twice: its number says which
        assert_eq!(of(json!([{"n": 4, "line": "2. Water", "words": "Less"}])), Ok((quoted("2. Water"), "(step 4) Less".into())));
        for bad in [json!([]), json!(null), json!([one("1. Dig", "Deeper"), one("9. Sow", "Now")]), json!([one("1. Dig", " ")]), json!([one("1. Dig", "\u{1b}[31m")]),
            json!([{"n": 1, "line": "2. Water", "words": "Less"}]), json!([{"n": 0, "line": "1. Dig", "words": "Less"}]), json!(vec![one("1. Dig", "Deeper"); COMMENTS + 1])] {
            assert!(of(bad.clone()).is_err_and(|why| why.contains("Nothing was sent.")), "{bad}");
        }
    }

    #[test]
    fn a_plans_approval_answers_the_plan_that_was_read_and_no_other() {
        let mut s = session();
        s.agent = "claude".into();
        let options = ["Yes, and use auto mode", "Yes, manually approve edits", "Tell Claude what to change"].map(String::from).to_vec();
        s.state.asks = Some(types::Asks { text: "Would you like to proceed?".into(), options, numbered: true, ..Default::default() });
        let o = Opened { asked: "claude:a".into(), t: at_rest("a", &std::env::temp_dir()), helpers: vec![], jobs: None, starting: None, chosen: None, review: Default::default() };
        let told = |s: &Session| { let mut asks = asks::describe(s.state.asks.as_ref().unwrap(), "claude"); o.tell_leave(s, &mut asks, "/srv/shop"); asks };
        let give = |s: &mut Session, n: u64, text: &str, status: &str| {
            s.live.insert(n, Box::new(types::Turn { n, kind: "tool".into(), name: "ExitPlanMode".into(), plan: Some(text.into()), status: status.into(), ..Default::default() }));
        };
        // asked before its plan is in the transcript: none is known, and none can be answered to
        let early = told(&s);
        assert_eq!((&early["plan"], early.get("plan_version")), (&json!(true), None));
        give(&mut s, 1, "# Mend the cart", "");
        let first = told(&s);
        assert!(first["plan_version"].is_string() && plan(&s).unwrap()["version"] == first["plan_version"]);
        assert!(plan_as_read(&s, &first, &first));
        let mut none = first.clone();
        none["plan_version"] = Value::Null;
        assert!(!plan_as_read(&s, &none, &first) && plan_as_read(&s, &early, &first), "a phone that knows no versions");
        // the same approval stands, and its text is another
        give(&mut s, 1, "# Mend the cart and drop the table", "");
        assert!(!plan_as_read(&s, &first, &told(&s)));
        // refused, and asked again before the new plan is there: the old one is not what it asks about
        give(&mut s, 1, "# Mend the cart", "rejected");
        assert!(told(&s).get("plan_version").is_none() && !plan_as_read(&s, &first, &told(&s)));
        give(&mut s, 2, "# Mend the search", "");
        assert!(!plan_as_read(&s, &first, &told(&s)) && plan_as_read(&s, &told(&s), &told(&s)));
        // the person said something since, and the next plan is not there yet
        s.live.insert(3, Box::new(types::Turn { n: 3, kind: "asked".into(), text: "And the prices".into(), ..Default::default() }));
        assert!(told(&s).get("plan_version").is_none());
        // so with an agent that has no call for it
        s.agent = "codex".into();
        s.live.insert(4, Box::new(types::Turn { n: 4, kind: "said".into(), plan: Some("# Mend the prices".into()), ..Default::default() }));
        assert!(plan_asked(&s).is_some());
        s.live.insert(5, Box::new(types::Turn { n: 5, kind: "asked".into(), text: "Shorter".into(), ..Default::default() }));
        assert_eq!(plan_asked(&s), None);
    }

    #[test]
    fn claudes_approval_is_of_the_words_of_its_call_whatever_its_file_says() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().canonicalize().unwrap();
        let file = at.join("p.md");
        std::fs::write(&file, "# Mend the cart").unwrap();
        let mut s = session();
        s.agent = "claude".into();
        s.conv = Some(crate::readers::Conversation { agent: "claude", id: "t".into(), file: at.join("t.jsonl"), ..Default::default() });
        let call = |words: Option<&str>| Box::new(types::Turn { n: 1, kind: "tool".into(), name: "ExitPlanMode".into(), file: file.display().to_string(), plan: words.map(Into::into), ..Default::default() });
        s.live.insert(1, call(Some("# Mend the cart")));
        let (rests, given) = (plan(&s).unwrap(), json!({"plan": true}));
        let options = ["Yes, and use auto mode", "Yes, manually approve edits", "Tell Claude what to change"].map(String::from).to_vec();
        s.state.asks = Some(types::Asks { text: "Would you like to proceed?".into(), options, numbered: true, ..Default::default() });
        let version = plan_asked(&s).unwrap();
        // written to since: the same question, the same words, and the same version
        std::fs::write(&file, "# Drop the table").unwrap();
        assert_eq!((plan(&s).unwrap()["markdown"].clone(), plan_asked(&s)), (json!("# Mend the cart"), Some(version.clone())));
        assert!(plan_as_read(&s, &json!({"plan_version": version}), &given));
        // Start goes by the file, and says no
        let (found, text, _) = s.phone_plan().unwrap();
        assert!(crate::plan::Plan { asked: Some(text.clone()), ..found }.may_start(&text).is_err());
        // without its words, or before they are there, there is nothing a yes could be to
        for words in [None, Some(" ")] {
            s.live.insert(1, call(words));
            assert_eq!(plan_asked(&s), None, "{words:?}");
            assert!(!plan_as_read(&s, &json!({"plan_version": version}), &given));
        }
        // at rest the plan is its file
        s.state.asks = None;
        s.live.insert(1, call(Some("# Mend the cart")));
        let now = plan(&s).unwrap();
        assert!(now["markdown"] == "# Drop the table" && now["version"] != rests["version"]);
    }

    #[test]
    fn a_reply_to_a_plan_that_may_have_gone_is_told_as_that() {
        let code = |e: &str| surely(undelivered(e.into())).reply(json!(1))["code"].clone();
        for e in ["The no went. Your comment was not sent. Answer the pending question first.", crate::remote::machine::MAYBE_SENT, "tmux: no server"] { assert_eq!(code(e), "maybe", "{e}"); }
        assert_eq!([code("Answer the pending question first. Nothing was sent."), code(crate::plan::CHANGED)], ["failed", "changed"]);
        // the no at claude's box comes before any key: that sentence, and none that only has it in it
        let mut home = Home::new("/project".into());
        let no = crate::plan::unseen("claude");
        let told = |home: &Home, e: &str| surely(home.unpressed("claude", e.into())).reply(json!(1))["code"].clone();
        home.web = true;
        assert_eq!([told(&home, &no), told(&home, &format!("The no went. {no}"))], ["failed", "maybe"]);
    }

    #[test]
    fn claudes_plan_without_words_gets_no_yes_from_a_phone_either() {
        let mut home = Home::new("/project".into());
        let mut s = session();
        s.agent = "claude".into();
        let options = ["Yes, and use auto mode", "Yes, manually approve edits", "Tell Claude what to change"].map(String::from).to_vec();
        s.state.asks = Some(types::Asks { text: "Would you like to proceed?".into(), options, numbered: true, ..Default::default() });
        let call = |n, words: Option<&str>, status: &str| Box::new(types::Turn { n, kind: "tool".into(), name: "ExitPlanMode".into(), plan: words.map(Into::into), status: status.into(), ..Default::default() });
        let start = |home: &mut Home, s: &mut Session| { let version = s.phone_plan().map(|(.., v)| v); home.reply_plan(s, "plan-start", &json!({"version": version})).unwrap_err().said() };
        // there is none at all, then one that was sent back before, then the call as well, its words missing
        assert!(s.may_approve(false).is_err() && s.may_approve(true).is_err());
        start(&mut home, &mut s);
        s.live.insert(1, call(1, Some("# Mend the cart"), "error"));
        for _ in 0..2 {
            assert!(s.may_approve(false).unwrap_err().contains("another version"));
            assert!(start(&mut home, &mut s).contains("another version"));
            s.live.insert(2, call(2, None, ""));
        }
        s.live.insert(2, call(2, Some("# Mend the search"), ""));
        assert_eq!(s.may_approve(false), Ok(()));
        // nobody asks: the one that was sent back can be started
        s.state.asks = None;
        s.live.remove(&2);
        assert_eq!(s.may_approve(false), Ok(()));
    }

    #[test]
    fn a_question_just_answered_is_not_told_again_and_a_new_one_is() {
        let ask = |text: &str| types::Asks { text: text.into(), options: vec!["Yes".into(), "No".into()], numbered: true, ..Default::default() };
        let mut s = session();
        let told = |s: &Session| !crate::serve::state(s)["asks"].is_null();
        s.state.asks = Some(ask("Do you want to proceed?"));
        assert!(told(&s), "nothing was answered yet");
        let now = Instant::now();
        s.answered = Some((types::Asks { prompt: Some("one".into()), ..ask("Do you want to proceed?") }, false, now));
        assert!(!told(&s), "its box, read as it goes");
        assert!(s.answered_just_now(&json!("one")) && !s.answered_just_now(&json!("two")), "asked again it has a request of its own");
        s.answered.as_mut().unwrap().1 = true;
        assert!(s.answered_just_now(&json!("two")), "a redraw is no new question where its agent names each");
        s.state.asks = Some(ask("Do you want to push?"));
        assert!(told(&s), "another one, at once");
        s.state.asks = Some(ask("Do you want to proceed?"));
        s.answered.as_mut().unwrap().2 = now.checked_sub(Duration::from_secs(4)).unwrap();
        assert!(told(&s), "it stayed: the key did not reach it");
    }

    #[test]
    fn a_question_that_is_gone_says_where_it_was_answered() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session();
        s.opened = Some(Box::new(Opened { asked: "claude:a".into(), t: at_rest("a", dir.path()), helpers: vec![], jobs: None, starting: None, chosen: None, review: Default::default() }));
        let asked = types::Asks { text: "Do you want to proceed?".into(), options: vec!["Yes".into(), "No".into()], numbered: true, ..Default::default() };
        let told = |s: &Session| crate::serve::state(s)["answered"].clone();
        s.state.moved_on = format!("{} terminal one", asks::mark(&asked));
        assert_eq!(told(&s), json!({"request": "one", "where": "terminal"}));
        s.state.asks = Some(asked.clone());
        assert_eq!(told(&s)["request"], "one", "with the next one asked at once as well");
        s.state.asks = None;
        for nobody in [String::new(), asks::mark(&asked)] {
            s.state.moved_on = nobody;
            assert!(told(&s).is_null(), "no answer from mallee took it away");
        }
    }

    #[test]
    fn a_shells_agent_is_the_one_listed_only_while_it_says_the_same() {
        let pane = |agent: &str, session: &str, title: &str| {
            let shell = crate::terminal_link::Shell { pane: "%7".into(), agent: agent.into(), session: session.into(), title: title.into(), group: 9, ..Default::default() };
            mux::Pane { id: "%7".into(), pid: 7, agent: agent.into(), agent_session: session.into(), terminal: Some(shell), ..Default::default() }
        };
        let listed = pane("opencode", "A", "");
        assert!(still(&listed, &listed));
        assert!(!still(&listed, &pane("opencode", "", "")), "/new took its label off");
        assert!(!still(&listed, &pane("opencode", "B", "")));
        let listed = pane("codex", "", "Fix it");
        assert!(still(&listed, &listed) && !still(&listed, &pane("codex", "", "Another")));
        assert!(!still(&listed, &pane("codex", "B", "Fix it")), "its hook says one: the next list tells which");
        assert!(still(&pane("codex", "A", "Fix it"), &pane("codex", "A", "Fixed")), "named anew, in the same thread");
        // one mallee started, or a sub: its conversation can be known a moment later
        let own = |conv: &str| mux::Pane { terminal: None, ..pane("claude", conv, "") };
        assert!(still(&own(""), &own("A")) && still(&own("A"), &own("A")) && !still(&own("A"), &own("B")));
    }

    #[test]
    fn a_conversation_is_resumed_by_one_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let first = held(dir.path(), "claude:a").unwrap();
        assert!(held(dir.path(), "claude:a").unwrap_err().contains("starting") && held(dir.path(), "claude:b").is_ok());
        drop(first);
        // a child that another test starts holds the open file too, for the moment until it runs its program
        let free = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while held(dir.path(), "claude:a").is_err() {
            assert!(std::time::Instant::now() < free, "still held");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn an_approval_names_the_folder_its_agent_is_in() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.jsonl");
        std::fs::write(&file, "{\"cwd\":\"/srv/shop\"}\n{\"cwd\":\"/srv/shop/packages/api\"}\n{\"type\":\"summary\"}\n").unwrap();
        let mut o = Opened { asked: "claude:a".into(), t: at_rest("a", dir.path()), helpers: vec![], jobs: None, starting: None, chosen: None, review: Default::default() };
        (o.t.head.cwd, o.t.head.conv.cwd, o.t.head.conv.agent, o.t.head.conv.file) = ("/srv/shop".into(), "/srv/shop".into(), "claude", file);
        assert_eq!(o.works_in(), "/srv/shop/packages/api");
        // of another agent, the folder it began in, not its checkout
        (o.t.head.conv.agent, o.t.head.conv.cwd) = ("codex", "/srv/shop/web".into());
        assert_eq!(o.works_in(), "/srv/shop/web");
    }

    #[test]
    fn a_request_that_cannot_be_read_is_a_permission_nobody_can_give_in_one_tap() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session();
        s.agent = "claude".into();
        s.target.lock().unwrap().opened = Some(Arc::new(mux::Pane { stream: dir.path().to_string_lossy().into_owned(), ..Default::default() }));
        s.state.asks = Some(types::Asks { text: "Do you want to proceed?".into(), options: vec!["Yes".into(), "No".into()], prompt: Some("r1".into()), numbered: true, ..Default::default() });
        let told = |s: &Session| {
            let mut asks = asks::describe(s.state.asks.as_ref().unwrap(), "claude");
            asks["request"] = json!("r1");
            Opened { asked: "claude:a".into(), t: at_rest("a", dir.path()), helpers: vec![], jobs: None, starting: None, chosen: None, review: Default::default() }.tell_leave(s, &mut asks, "/srv/shop");
            asks
        };
        let lost = told(&s);
        assert_eq!((lost["kind"].as_str(), lost["whole"].as_bool(), lost.get("once"), lost.get("command")), (Some("permission"), Some(false), None, None), "{lost}");
        let mut card = |tool: &str, input: Value| {
            let line = json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": tool, "input": input}});
            std::fs::write(dir.path().join("out.jsonl"), line.to_string()).unwrap();
            let p = crate::headless::pending(dir.path()).unwrap();
            s.state.asks = Some(types::Asks { prompt: Some(p.id.clone()), ..crate::headless::asks(&p) });
            told(&s)
        };
        let field = json!({"question": "Which?", "options": [{"label": "Here"}, {"label": "There"}]});
        assert_eq!(card("AskUserQuestion", json!({"questions": [field]}))["kind"], "question");
        let named = card("publish", json!({"include":"docs"}));
        assert!(named["text"].as_str().unwrap().contains("include") && named["whole"] == true && named["once"] == 1);
        let plan = card("ExitPlanMode", json!({}));
        assert!(plan["no_plan"] == true && plan["text"].as_str().unwrap().contains("plan"));
        for held in [plan, card("AskUserQuestion", json!({"questions": [field, field]}))] {
            assert!(held["only_no"] == true && held["custom"] == false, "{held}");
            assert!(held["kind"] == "permission" && held["whole"] == false && held["deny"] == 1 && held.get("once").is_none(), "{held}");
        }
    }

    /// What the terminal's card can say yes to, the browser's can: claude's stream goes by the one rule of every
    /// protocol, what its request says of itself (`Request::whole`).
    #[test]
    fn a_request_of_claudes_stream_that_the_card_shows_whole_can_be_allowed_from_the_browser() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("cwd"), "/srv/shop").unwrap();
        let stream = dir.path().to_string_lossy().into_owned();
        let mut s = session();
        s.agent = "claude".into();
        s.target.lock().unwrap().opened = Some(Arc::new(mux::Pane { stream: stream.clone(), ..Default::default() }));
        for (tool, input, command) in [("Write", json!({"file_path": "/srv/shop/hello.txt", "content": "hi"}), None),
            ("Bash", json!({"command": "touch made.txt", "description": "make it"}), Some("touch made.txt"))] {
            let line = json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": tool, "input": input}});
            std::fs::write(dir.path().join("out.jsonl"), line.to_string() + "\n").unwrap();
            let mut a = sub::wire_pending(&stream).unwrap().asks;
            a.prompt = Some("r1".into());
            let mut asks = asks::describe(&a, "claude");
            asks["request"] = json!("one");
            s.state.asks = Some(a);
            Opened { asked: "claude:a".into(), t: at_rest("a", dir.path()), helpers: vec![], jobs: None, starting: None, chosen: None, review: Default::default() }.tell_leave(&s, &mut asks, "/srv/shop");
            assert_eq!((asks["kind"].as_str(), asks["whole"].as_bool(), asks["once"].as_u64(), asks["deny"].as_u64(), asks["command"].as_str()),
                (Some("permission"), Some(true), Some(1), Some(2), command), "{asks}");
        }
        // one with no yes at all approves no plan: the browser says nothing of one that may (the terminal's card doesn't)
        let line = json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": "ExitPlanMode", "input": {"plan": "Dig"}}});
        std::fs::write(dir.path().join("out.jsonl"), line.to_string() + "\n").unwrap();
        let mut a = sub::wire_pending(&stream).unwrap().asks;
        a.prompt = Some("r1".into());
        let mut asks = asks::describe(&a, "claude");
        asks["request"] = json!("two");
        s.state.asks = Some(a);
        Opened { asked: "claude:a".into(), t: at_rest("a", dir.path()), helpers: vec![], jobs: None, starting: None, chosen: None, review: Default::default() }.tell_leave(&s, &mut asks, "/srv/shop");
        assert_eq!((asks["no_plan"].as_bool(), asks["only_no"].as_bool(), asks.get("once"), asks["deny"].as_u64()), (Some(true), Some(true), None, Some(1)), "{asks}");
    }

    #[test]
    fn what_auto_mode_cannot_check_is_a_permission_without_a_yes_for_once() {
        let mut s = session();
        s.agent = "claude".into();
        let notice = "Auto mode can't check actions in this session";
        let boxes = [
            asks::on_screen("claude", &format!("{notice}\nThe check isn't getting through.\nYou can stay in auto mode and approve each action.\nenter to stay in auto mode · shift+tab to leave for accept edits mode and stop · esc to cancel")).unwrap(),
            types::Asks { text: format!("Bash command\n{notice}, so this one needs your approval\nDo you want to proceed?"), options: vec!["Yes".into(), "No".into()], numbered: true, ..Default::default() },
        ];
        for a in boxes {
            let mut asks = asks::describe(&a, "claude");
            s.state.asks = Some(a);
            Opened { asked: "claude:a".into(), t: at_rest("a", &std::env::temp_dir()), helpers: vec![], jobs: None, starting: None, chosen: None, review: Default::default() }.tell_leave(&s, &mut asks, "/srv/shop");
            assert_eq!((asks["kind"].as_str(), asks.get("once")), (Some("permission"), None), "{asks}");
        }
    }

    #[test]
    fn an_edit_card_names_the_file_in_the_threads_folder() {
        let o = Opened { asked: "claude:a".into(), t: at_rest("a", Path::new("/srv/shop")), helpers: vec![], jobs: None, starting: None, chosen: None, review: Default::default() };
        let mut s = session();
        s.agent = "claude".into();
        s.state.asks = asks::on_screen("claude", "────────\n Edit file\n src/cart.ts\n\n Do you want to make this edit to cart.ts?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel");
        let mut card = |file: &str| {
            s.live.insert(1, Box::new(types::Turn { n: 1, kind: "tool".into(), name: "Edit".into(), file: file.into(), ..Default::default() }));
            let mut asks = asks::describe(s.state.asks.as_ref().unwrap(), "claude");
            asks["request"] = json!("one");
            o.tell_leave(&s, &mut asks, "/srv/shop");
            asks
        };
        let other = card("/srv/stall/src/cart.ts");
        assert_eq!((other["kind"].as_str(), other["whole"].as_bool(), other["deny"].as_u64()), (Some("permission"), Some(false), Some(2)), "{other}");
        let here = card("/srv/shop/src/cart.ts");
        assert!(here["whole"] == true && here["text"].as_str().unwrap().contains("/srv/shop/src/cart.ts"), "{here}");
        assert!(!asks::unchanged(&here, &other));
    }

    #[test]
    fn an_edit_whose_box_is_taller_than_the_window_is_offered_no_yes() {
        let mut s = session();
        s.agent = "claude".into();
        s.live.insert(1, Box::new(types::Turn { n: 1, kind: "tool".into(), name: "Edit".into(), file: "/srv/shop/cart.ts".into(), ..Default::default() }));
        for (drawn, whole) in [("Edit file\ncart.ts\n41 + const total = 0;", true), ("", false)] {
            let a = types::Asks { text: "Do you want to make this edit to cart.ts?".into(), drawn: drawn.into(), options: vec!["Yes".into(), "No".into()], numbered: true, ..Default::default() };
            let mut asks = asks::describe(&a, "claude");
            asks["request"] = json!("one");
            s.state.asks = Some(a);
            Opened { asked: "claude:a".into(), t: at_rest("a", &std::env::temp_dir()), helpers: vec![], jobs: None, starting: None, chosen: None, review: Default::default() }.tell_leave(&s, &mut asks, "/srv/shop");
            assert_eq!((asks["kind"].as_str(), asks["whole"].as_bool(), asks["deny"].as_u64()), (Some("permission"), Some(whole), Some(2)), "{asks}");
        }
    }

    /// A host with box and attic connected, what each is sent, and `open`ed there as a phone does.
    fn two_machines() -> (Home, Session, mpsc::Receiver<String>, mpsc::Receiver<String>) {
        let (mut home, mut s) = (Home::new("/project".into()), session());
        (home.watched, home.read) = (true, true);
        home.links = vec![Link::new("box".into()), Link::new("attic".into())];
        let (box_, attic) = (far(&mut home, &mut s, "box"), far(&mut home, &mut s, "attic"));
        (home, s, box_, attic)
    }

    fn hears(home: &mut Home, s: &mut Session, name: &str, line: Value) -> Vec<Value> {
        home.news(s, News::There(name.into(), Word::Said(line)));
        home.tick(s).0
    }

    fn methods(sent: &mpsc::Receiver<String>) -> Vec<String> {
        sent.try_iter().map(|l| serde_json::from_str::<Value>(&l).unwrap()["method"].as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn a_late_answer_of_one_machine_says_nothing_of_a_thread_open_on_another() {
        for late in [json!({"id": REOPEN, "error": "gone"}), json!({"id": REOPEN, "result": true})] {
            let (mut home, mut s, _first, _attic) = two_machines();
            ask(&mut home, &mut s, 1, "open", json!({"thread": "@box/claude:c"}));
            hears(&mut home, &mut s, "box", json!({"id": 1, "result": true}));
            // box comes back, and the phone goes on to attic before it has opened its thread again
            home.news(&mut s, News::There("box".into(), Word::Down(Reach::Offline, "no route".into())));
            let _box = far(&mut home, &mut s, "box");
            ask(&mut home, &mut s, 2, "open", json!({"thread": "@attic/claude:t2"}));
            hears(&mut home, &mut s, "attic", json!({"id": 2, "result": true}));
            home.news(&mut s, News::There("attic".into(), Word::Down(Reach::Offline, "no route".into())));
            home.tick(&mut s);
            assert!(hears(&mut home, &mut s, "box", late.clone()).is_empty(), "{late}");
            let open = home.phone.far.as_ref().map(|f| (f.thread.as_str(), f.ready));
            assert_eq!(open, Some(("@attic/claude:t2", false)), "{late}");
        }
    }

    #[test]
    fn an_open_given_up_for_another_on_that_machine_does_not_close_the_other() {
        for (answer, sent) in [(json!({"id": 2, "result": true}), vec![]), (json!({"id": 2, "error": "no"}), vec!["home"])] {
            let (mut home, mut s, box_, _attic) = two_machines();
            ask(&mut home, &mut s, 1, "open", json!({"thread": "@box/claude:c"}));
            ask(&mut home, &mut s, 2, "open", json!({"thread": "@box/claude:d"}));
            assert_eq!(methods(&box_), ["open", "open"]);
            assert!(hears(&mut home, &mut s, "box", json!({"id": 1, "result": true})).is_empty());
            assert!(methods(&box_).is_empty(), "the second is on its way there");
            assert_eq!(hears(&mut home, &mut s, "box", answer.clone()).len(), 1);
            // refused, the first is still open there with nobody to see it
            assert_eq!(methods(&box_), sent, "{answer}");
            assert_eq!(home.phone.far.as_ref().map(|f| f.thread.as_str()), sent.is_empty().then_some("@box/claude:d"));
        }
    }

    #[test]
    fn words_that_failed_on_a_machine_no_longer_looked_at_are_told() {
        let (mut home, mut s, _box, _attic) = two_machines();
        let failed = json!({"event": "send_failed", "thread": "claude:c", "error": "It ended.", "disconnected": false});
        let told = json!({"event": "send_failed", "thread": "@box/claude:c", "error": "It ended.", "disconnected": false});
        assert_eq!(hears(&mut home, &mut s, "box", failed.clone()), [told.clone()], "nothing is open");
        ask(&mut home, &mut s, 1, "open", json!({"thread": "@attic/claude:x"}));
        hears(&mut home, &mut s, "attic", json!({"id": 1, "result": true}));
        assert_eq!(hears(&mut home, &mut s, "box", failed), [told]);
        assert!(hears(&mut home, &mut s, "box", json!({"event": "note", "text": "x"})).is_empty());
    }

    #[test]
    fn a_review_kept_since_is_told_of_a_thread_that_does_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (mut home, mut s) = (Home::new("/project".into()), session());
        home.threads = vec![at_rest("a", dir.path())];
        let looked = |ago, kept| std::cell::Cell::new(Some((Instant::now().checked_sub(Duration::from_secs(ago)).unwrap(), kept)));
        for (ago, kept, told) in [(11, true, true), (11, false, false), (1, true, false)] {
            s.opened = Some(Box::new(Opened { asked: "claude:a".into(), t: home.threads[0].clone(), helpers: vec![], jobs: None, starting: None, chosen: None, review: looked(ago, kept) }));
            s.dirty = false;
            home.refresh(&mut s);
            assert_eq!(s.dirty, told, "{ago} {kept}");
        }
    }

    #[test]
    fn search_and_file_follow_terminal_order_and_keep_shut_files_hidden() {
        let top = tempfile::tempdir().unwrap();
        let shop = top.path().join("shop");
        let outside = top.path().join("secret.txt");
        std::fs::write(&outside, "outside secret\n").unwrap();
        std::fs::create_dir_all(shop.join("src/sub")).unwrap();
        std::fs::create_dir_all(shop.join(".ssh")).unwrap();
        for (rel, body) in [
            ("till.rs", "top till\n"),
            ("src/till_extra.rs", "extra\n"),
            ("src/till.rs", "fn till() {}\n"),
            ("src/sub/cart.rs", "cart\n"),
            ("tracked_dir/config", "tracked ok\n"),
            (".env", "API_KEY=secret\nDB_PASS=xyz\n"),
            ("secrets.yaml", "token: 123\n"),
            (".ssh/id_rsa", "PRIVATE\n"),
            ("ignored.log", "ignored\n"),
            (".gitignore", "ignored.log\n"),
        ] {
            std::fs::create_dir_all(shop.join(rel).parent().unwrap()).unwrap();
            std::fs::write(shop.join(rel), body).unwrap();
        }
        std::os::unix::fs::symlink(&outside, shop.join("link_out.txt")).unwrap();
        let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&shop)
            .args(["-c", "user.name=A", "-c", "user.email=a@example.com"]).args(args).output().unwrap().status.success(), "{args:?}");
        git(&["init", "-q", "-b", "main"]);
        git(&["add", "."]);
        git(&["commit", "-qm", "init"]);

        // Test FIFO and >4 MB file on disk
        assert!(std::process::Command::new("mkfifo").arg(shop.join("tracked_fifo")).status().unwrap().success());
        std::fs::write(shop.join("big.txt"), vec![b'a'; (4 << 20) + 1]).unwrap();

        let (mut home, mut s) = (Home::new("/project".into()), session());
        (home.host, home.watched, home.read, home.web) = ("MacBook".into(), true, true, true);
        home.threads = vec![at_rest("a", &shop)];
        ask(&mut home, &mut s, 1, "open", json!({"thread": "claude:a"}));

        let search = |home: &mut Home, s: &mut Session, params: Value| -> Value {
            let sync = ask(home, s, 10, "search", params);
            if !sync.is_empty() { return sync[0].clone(); }
            loop { if let Msg::Home(News::Answered(line)) = s.rx.recv_timeout(Duration::from_secs(20)).unwrap() { return line; } }
        };

        // Matches terminal order + exact-first, multi-word case-insensitive, names only, no shut files
        let r = search(&mut home, &mut s, json!({"words": "src/till.rs", "thread": "claude:a"}));
        assert_eq!(r["result"]["files"], json!(["src/till.rs"]));
        let r = search(&mut home, &mut s, json!({"words": "till", "thread": "claude:a"}));
        assert_eq!(r["result"]["files"], json!(["src/till.rs", "src/till_extra.rs", "till.rs"]));
        let r = search(&mut home, &mut s, json!({"words": "CART SRC", "thread": "claude:a"}));
        assert_eq!(r["result"]["files"], json!(["src/sub/cart.rs"]));
        for shut_q in [".env", "secrets", "id_rsa"] {
            let r = search(&mut home, &mut s, json!({"words": shut_q, "thread": "claude:a"}));
            assert_eq!(r["result"]["files"], json!([]), "{shut_q} must never be named");
        }
        // Without matching open thread or on remote thread: no files named
        let r = search(&mut home, &mut s, json!({"words": "till"}));
        assert_eq!(r["result"]["files"].as_array().map_or(0, Vec::len), 0);
        let r = search(&mut home, &mut s, json!({"words": "till", "thread": "claude:b"}));
        assert_eq!(r["result"]["files"].as_array().map_or(0, Vec::len), 0);

        // Opening an open file works; opening shut/ignored/escaped files is refused
        assert!(ask(&mut home, &mut s, 11, "file", json!({"thread": "claude:a", "path": "src/till.rs"})).is_empty());
        let opened = loop { if let Msg::Home(News::Reviewed(id, res)) = s.rx.recv_timeout(Duration::from_secs(20)).unwrap() && id == 11 { break res.unwrap(); } };
        assert_eq!(opened["file"], "src/till.rs");
        assert_eq!(opened["rows"][0]["text"], "fn till() {}");
        for bad in [".env", "secrets.yaml", ".ssh/id_rsa", "ignored.log", "../secret.txt", "link_out.txt", "tracked_fifo", ""] {
            assert!(ask(&mut home, &mut s, 12, "file", json!({"thread": "claude:a", "path": bad})).is_empty());
            let res = loop { if let Msg::Home(News::Reviewed(id, res)) = s.rx.recv_timeout(Duration::from_secs(20)).unwrap() && id == 12 { break res; } };
            assert!(res.is_err(), "{bad} must be refused");
        }
        // >4 MB returns only a notice, never its lines
        assert!(ask(&mut home, &mut s, 15, "file", json!({"thread": "claude:a", "path": "big.txt"})).is_empty());
        let big = loop { if let Msg::Home(News::Reviewed(id, res)) = s.rx.recv_timeout(Duration::from_secs(20)).unwrap() && id == 15 { break res.unwrap(); } };
        assert_eq!(big["rows"].as_array().unwrap().len(), 1);
        assert!(big["rows"][0]["text"].as_str().unwrap().starts_with("too large to show"));

        // Subfolder thread: search and file() share checkout root, distinguishing top till.rs from src/till.rs
        let mut sub_thread = at_rest("sub", &shop.join("src"));
        sub_thread.row.thread = "claude:sub".into();
        home.threads.push(sub_thread);
        ask(&mut home, &mut s, 16, "open", json!({"thread": "claude:sub"}));
        let r = search(&mut home, &mut s, json!({"words": "till", "thread": "claude:sub"}));
        assert_eq!(r["result"]["files"], json!(["src/till.rs", "src/till_extra.rs", "till.rs"]));
        assert!(ask(&mut home, &mut s, 17, "file", json!({"thread": "claude:sub", "path": "till.rs"})).is_empty());
        let top_till = loop { if let Msg::Home(News::Reviewed(id, res)) = s.rx.recv_timeout(Duration::from_secs(20)).unwrap() && id == 17 { break res.unwrap(); } };
        assert_eq!(top_till["rows"][0]["text"], "top till");
        assert!(ask(&mut home, &mut s, 18, "file", json!({"thread": "claude:sub", "path": "src/till.rs"})).is_empty());
        let sub_till = loop { if let Msg::Home(News::Reviewed(id, res)) = s.rx.recv_timeout(Duration::from_secs(20)).unwrap() && id == 18 { break res.unwrap(); } };
        assert_eq!(sub_till["rows"][0]["text"], "fn till() {}");

        // Tracked dir swapped for a symlink to .git inside the checkout must be refused by its real path
        std::fs::remove_dir_all(shop.join("tracked_dir")).unwrap();
        std::os::unix::fs::symlink(shop.join(".git"), shop.join("tracked_dir")).unwrap();
        assert!(ask(&mut home, &mut s, 19, "file", json!({"thread": "claude:sub", "path": "tracked_dir/config"})).is_empty());
        let dir_link = loop { if let Msg::Home(News::Reviewed(id, res)) = s.rx.recv_timeout(Duration::from_secs(20)).unwrap() && id == 19 { break res; } };
        assert!(dir_link.is_err(), "symlinked dir to .git must be refused");

        // Renamed kept-shut file (.env -> env.bak) hidden by Changes must also be refused by file()
        std::fs::rename(shop.join(".env"), shop.join("env.bak")).unwrap();
        assert!(ask(&mut home, &mut s, 20, "file", json!({"thread": "claude:sub", "path": "env.bak"})).is_empty());
        let renamed_shut = loop { if let Msg::Home(News::Reviewed(id, res)) = s.rx.recv_timeout(Duration::from_secs(20)).unwrap() && id == 20 { break res; } };
        assert!(renamed_shut.is_err(), "renamed kept-shut file must be refused");

        // Restore claude:a open before checking remote/phone refusal
        ask(&mut home, &mut s, 21, "open", json!({"thread": "claude:a"}));

        // Phone (!self.web) and remote threads are refused
        home.sample_elsewhere(&mut s);
        assert_eq!(search(&mut home, &mut s, json!({"words": "till", "thread": "claude:a"}))["result"]["files"].as_array().map_or(0, Vec::len), 0);
        assert_eq!(ask(&mut home, &mut s, 13, "file", json!({"thread": "claude:a", "path": "src/till.rs"}))[0]["code"], "unsupported");
        home.web = false;
        assert_eq!(search(&mut home, &mut s, json!({"words": "till", "thread": "claude:a"}))["code"], "unsupported");
        let r = ask(&mut home, &mut s, 14, "file", json!({"thread": "claude:a", "path": "src/till.rs"}));
        assert_eq!(r[0]["error"], "no koala method file");
        assert!(!r[0].to_string().contains("till"), "{r:?}");
    }
}

/// Where the request would run and why it is asked, beside its text.
fn tell_where(asks: &mut Value, q: &mallee_driver::wire::Request, folder: &str) {
    // the request's folder is the one that counts. The text is never cut: what it says already, the card's own line
    // leaves out, but never that it is another folder than the thread's
    if let Some(its) = q.folder.as_deref() {
        if its != folder { asks["elsewhere"] = json!(true); }
        else if q.folder_said { asks["folder_said"] = json!(true); }
        asks["cwd"] = json!(tilde(its));
    }
    // a reason is always in the text, unless that was cut short
    if let Some(why) = q.reason.as_deref().filter(|_| q.whole.is_some()) { asks["why"] = json!(crate::wired::one_line_reason(why)); }
}

#[test]
fn no_line_of_a_requests_text_is_left_out_of_the_browsers_card() {
    let text = "Allow it? write:\ncontent: a\npath: /data\npath: /data\ncwd: /shop\nworkdir: /shop\npath: /shop/a\npath: /shop/a\nwhy: tidy\nin: /shop";
    let q = mallee_driver::wire::Request { folder: Some("/shop".into()), reason: Some("tidy".into()), ..Default::default() };
    let mut asks = json!({"text": text});
    tell_where(&mut asks, &q, "/shop");
    assert_eq!(asks["text"], text);
}
