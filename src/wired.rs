//! A thread driven over its agent's protocol (mallee_driver::wire): no terminal of any multiplexer. Its id is `w-…`, its
//! stream folder is named for it, and its labels, a pane's on tmux, are a file in there. mux.rs sends such ids here.
// ponytail: the folders are the computer's, not one tmux server's: two servers here list the same ones

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mallee_driver::headless;

use crate::session::Detail;
use mallee_driver::wire::{self, Event, Image, Kind, State, Status};

/// The labels, kept in the folder. A folder without them is no thread: closed, or another's stream.
const LABELS: &str = "labels.json";

/// The labels of one that was closed: kept, so that it can go on over its protocol.
const CLOSED: &str = "labels.closed";

/// It could not be taken up over its protocol, and that was said: the next time it goes to a terminal.
const REFUSED: &str = "refused";

/// The words of its screen that are kept: what a screen would show.
const SHOWN: usize = 4000;

pub use mallee_mux::tmux::is_wired as is;

/// Whether tui.toml names this agent to be driven over its protocol (`protocol = ["grok"]`).
pub(crate) fn on(agent: &str, mode: &str) -> bool {
    let table = std::fs::read_to_string(crate::config_file("tui.toml")).ok().and_then(|t| toml::from_str::<toml::Table>(&t).ok());
    table.and_then(|t| t.get("protocol")?.as_array().map(|all| all.iter().any(|a| a.as_str() == Some(agent)))).unwrap_or(mode == "ask" && agent != "claude")
}

/// Where the stream folders are, mallee's headless claude ones among them.
pub(crate) fn streams() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"));
    base.join("mallee").join("streams")
}

pub fn dir(pane: &str) -> PathBuf {
    streams().join(pane)
}

/// A new, empty folder for one, named as its id.
pub(crate) fn fresh() -> Result<(String, PathBuf), String> {
    let base = streams();
    let dir = std::fs::create_dir_all(&base).and_then(|()| tempfile::Builder::new().prefix("w-").tempdir_in(&base))
        .map(tempfile::TempDir::keep).map_err(|e| format!("{}: {e}", base.display()))?;
    let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| is(n)).ok_or("no name for its folder")?;
    Ok((id, dir))
}

fn read(dir: &Path) -> Option<BTreeMap<String, String>> {
    read_at(&dir.join(LABELS))
}

fn read_at(file: &Path) -> Option<BTreeMap<String, String>> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

/// The labels of one that runs no more (closed, or its process gone) and can go on over its protocol.
pub(crate) fn past(pane: &str) -> Option<BTreeMap<String, String>> {
    if !is(pane) || alive(pane) || dir(pane).join(REFUSED).exists() { return None; }
    read(&dir(pane)).or_else(|| read_at(&dir(pane).join(CLOSED)))
}

/// A hidden replacement takes precedence over an older record, so resume can't fall through to a terminal.
pub(crate) fn last_of(agent: &str, session: &str) -> Option<String> {
    let entries = std::fs::read_dir(streams()).ok()?;
    entries.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|w| is(w))
        .filter_map(|w| {
            let at = dir(&w);
            let open = labels(&w);
            let hidden = open.as_ref().and_then(|l| l.get("mallee_parent")).is_some_and(|p| p == crate::mux::SWITCHING);
            let labels = if hidden { open } else { past(&w) }?;
            if labels.get("mallee_agent")? != agent || wire::at(&at).session(&at).as_deref() != Some(session) { return None; }
            Some((hidden, std::fs::metadata(at.join("session")).and_then(|m| m.modified()).ok(), w))
        }).max().map(|(_, _, w)| w)
}

/// Said once that it can't go on over its protocol: `past` offers it no more.
pub(crate) fn refused(pane: &str) {
    let _ = std::fs::write(dir(pane).join(REFUSED), "");
}

/// It went on elsewhere (a terminal of its own): nothing of it is to be taken up from here.
pub(crate) fn forget(pane: &str) {
    let _ = std::fs::remove_file(dir(pane).join(CLOSED));
}

/// Every label it has, or None where it is no thread.
pub(crate) fn labels(pane: &str) -> Option<BTreeMap<String, String>> {
    is(pane).then(|| read(&dir(pane))).flatten()
}

fn lock_labels(dir: &Path) -> std::io::Result<std::fs::File> {
    let lock = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("labels.lock"))?;
    lock.lock()?;
    Ok(lock)
}

/// Changes its labels, one mallee at a time, the file always whole. `make` begins them where there are none.
fn change(pane: &str, make: bool, with: impl FnOnce(&mut BTreeMap<String, String>)) -> Result<(), String> {
    let dir = dir(pane);
    let said = |e: std::io::Error| format!("{}: {e}", dir.display());
    let _lock = lock_labels(&dir).map_err(said)?;
    let mut all = match read(&dir) { Some(all) => all, None if make => BTreeMap::new(), None => return Ok(()) };
    with(&mut all);
    let new = dir.join("labels.new");
    std::fs::write(&new, serde_json::to_vec(&all).map_err(|e| e.to_string())?).and_then(|()| std::fs::rename(&new, dir.join(LABELS))).map_err(said)
}

/// It is a thread from now on, with these labels.
pub(crate) fn open(pane: &str, labels: &[(&str, &str)]) -> Result<(), String> {
    change(pane, true, |all| all.extend(labels.iter().map(|(k, v)| (k.to_string(), v.to_string()))))
}

/// A label of a pane's by mux's key (mallee_x). Its state is its protocol's where that can tell (claude's hooks do),
/// and its conversation too.
pub(crate) fn labelled(pane: &str, key: &str) -> String {
    labels(pane).map_or_else(String::new, |all| shown(pane, key, &all))
}

/// The same, of labels already read: a listing asks for every one of them, of every thread.
pub(crate) fn shown(pane: &str, key: &str, all: &BTreeMap<String, String>) -> String {
    told(pane, key).unwrap_or_else(|| all.get(key).cloned().unwrap_or_default())
}

fn told(pane: &str, key: &str) -> Option<String> {
    if !matches!(key, "mallee_state" | "mallee_session") { return None; }
    let dir = dir(pane);
    let wire = wire::at(&dir);
    match key {
        "mallee_state" => wire.state(&dir).map(|s| match s {
            State::Working => "busy".into(),
            State::Waiting => "asks".into(),
            State::Failed(_) => "failed".into(),
            // at rest after a turn: done, as a hook says it
            State::Resting => if wire.last_said(&dir).is_empty() { "idle".into() } else { "done".into() },
        }),
        "mallee_session" => wire.session(&dir),
        _ => None,
    }
}

/// The model list this Codex actually returned, scoped to its own stream.
pub(crate) fn live_codex(agent: &str, pane: &str) -> Option<crate::agents::AgentInfo> {
    if agent != "codex" || !is(pane) { return None; }
    let dir = dir(pane);
    let wire = wire::at(&dir);
    if wire.name() != "codex" { return None; }
    let offered = wire.settings(&dir).into_iter().find(|s| s.kind == Kind::Model)?;
    let models = offered.choices.into_iter().map(|c| crate::agents::Model {
        id: c.value, label: c.name, about: c.about, ..Default::default()
    }).collect();
    Some(crate::agents::AgentInfo { name: agent.into(), models, ..Default::default() })
}

#[derive(Debug)]
pub(crate) enum SetError {
    Unchanged(String),
    ModelOnly { model: String, why: String },
}

/// Another model, or effort, where its protocol offers it; "" leaves that one. Holds from its next turn.
pub(crate) fn set_model(pane: &str, model: &str, effort: &str) -> Result<(), SetError> {
    use SetError::*;
    let dir = dir(pane);
    let wire = wire::at(&dir);
    let agent = labelled(pane, "mallee_agent");
    let [(_, base), (_, level)] = wire::model_and_effort(&agent, model, effort);
    if base != model && !effort.is_empty() && model != format!("{base}-{effort}") {
        return Err(Unchanged("the model and effort disagree".into()));
    }
    let set = |kind, word: &str, label: &str| -> Result<(), String> {
        // The selected model can change which efforts the agent offers.
        let offered = wire.settings(&dir);
        let setting = offered.iter().find(|s| s.kind == kind).ok_or_else(|| format!("its {label} can't be changed while it runs"))?;
        let choice = setting.choices.iter().find(|c| c.value.eq_ignore_ascii_case(word) || c.name.eq_ignore_ascii_case(word))
            .ok_or_else(|| format!("it offers no {label} {word}"))?;
        wire.set(&dir, &setting.id, &choice.value)
    };
    let mark = |name: &str, effort: &str| {
        let _ = change(pane, false, |labels| {
            if !name.is_empty() { labels.insert("mallee_model".into(), name.into()); }
            if !level.is_empty() { labels.insert("mallee_effort".into(), effort.into()); }
        });
    };
    if wire.name() == "codex" {
        wire::codex::set_model(&dir, base, level).map_err(Unchanged)?;
        mark(model, level);
        return Ok(());
    }
    if !base.is_empty() { set(Kind::Model, base, "model").map_err(Unchanged)?; }
    if !level.is_empty() && let Err(why) = set(Kind::Effort, level, "effort") {
        if base.is_empty() { return Err(Unchanged(why)); }
        mark(base, "");
        let why = format!("The agent accepted model {base} but could not confirm effort {level}: {why}");
        return Err(ModelOnly { model: base.into(), why });
    }
    mark(model, level);
    Ok(())
}

/// Only the exact id that was shown. A different mode can have that id as its label.
pub(crate) fn set_mode(pane: &str, mode: &str) -> Result<(), String> {
    let dir = dir(pane);
    let setting = wire::modes(&dir).ok_or("Its mode can't be changed while it runs")?;
    if !setting.choices.iter().any(|c| c.value == mode) { return Err(format!("It offers no mode {mode}")); }
    wire::at(&dir).set(&dir, &setting.id, mode)
}

/// Whether `pane` is a live protocol thread whose agent accepts image attachments.
pub(crate) fn takes_images(pane: &str) -> bool {
    there(pane) && {
        let dir = dir(pane);
        wire::at(&dir).can(&dir).images
    }
}

/// The pictures the words name by path, as a protocol takes them. Their paths stay in the words.
pub(crate) fn pictures(words: &str) -> Vec<Image> {
    use base64::Engine;
    mallee_mux::tmux::image_paths(words).into_iter().filter_map(|w| {
        let mime = match w.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            _ => return None,
        };
        std::fs::metadata(&w).ok().filter(|m| m.is_file() && m.len() <= crate::web::FILE_LIMIT)?;
        Some(Image { mime: mime.into(), data: base64::engine::general_purpose::STANDARD.encode(std::fs::read(&w).ok()?) })
    }).collect()
}

/// Whether its protocol itself says its turn is over.
pub(crate) fn rests(pane: &str) -> bool {
    let dir = dir(pane);
    there(pane) && wire::at(&dir).state(&dir) == Some(State::Resting)
}

/// Why it failed, where it did.
pub(crate) fn failure(pane: &str) -> Option<String> {
    let dir = dir(pane);
    match wire::at(&dir).state(&dir) {
        Some(State::Failed(why)) => {
            let name = labelled(pane, "mallee_name");
            Some(if name.is_empty() { why } else { format!("{why} · Open the session with mallee sub terminal {name}") })
        }
        _ => None,
    }
}

pub(crate) fn label(pane: &str, key: &str, value: &str) {
    let _ = change(pane, false, |all| { all.insert(key.into(), value.into()); });
}

pub(crate) fn unlabel(pane: &str, key: &str) -> Result<(), String> {
    change(pane, false, |all| { all.remove(key); })
}

/// Every one of them.
pub(crate) fn all() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(streams()) else { return Vec::new() };
    entries.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| is(n) && dir(n).join(LABELS).exists()).collect()
}

fn live_agent(pane: &str, cwd: &str, id: &str) -> Option<&'static str> {
    let labels = labels(pane)?;
    if id.is_empty() || labels.get("mallee_cwd")?.as_str() != cwd || !alive(pane) { return None; }
    let dir = dir(pane);
    if wire::at(&dir).session(&dir).as_deref() != Some(id) { return None; }
    let agent = labels.get("mallee_agent")?;
    mallee_driver::agents::AGENTS.iter().copied().find(|a| a == agent)
}

pub(crate) fn may_hand_over(over: &crate::switching::Over) -> Result<(), crate::session::NotSwitched> {
    use crate::session::NotSwitched;
    let pane = &over.pane;
    if !is(pane) || over.pid == 0 || pid(pane) != Some(over.pid) || live_agent(pane, &over.folder, &over.conv) != Some("agy") {
        return Err(NotSwitched::Gone("The live thread changed. Nothing was sent.".into()));
    }
    let dir = dir(pane);
    if wire::at(&dir).name() != "acp" || wire::at(&dir).mode(&dir).as_deref() != Ok("ask") || labelled(pane, "mallee_mode") != "ask" {
        return Err(NotSwitched::Unsupported("Switch to Ask mode before handing this thread to Codex. Nothing was sent.".into()));
    }
    if !rests(pane) { return Err(NotSwitched::Busy("Wait for the current reply. Nothing was sent.".into())); }
    Ok(())
}

/// Only this stream. The first raw prompt can include private startup instructions.
pub(crate) fn handover(over: &crate::switching::Over) -> Result<Vec<crate::types::Turn>, crate::session::NotSwitched> {
    may_hand_over(over)?;
    let dir = dir(&over.pane);
    let mut heard = Heard::default();
    heard.hear(&over.pane);
    let mut turns = heard.turns(labelled(&over.pane, "mallee_task"), &wire::at(&dir).last_said(&dir), None, &[], &said(&dir));
    turns.retain(|t| matches!(t.kind.as_str(), "asked" | "said") && !t.text.trim().is_empty());
    if !turns.iter().any(|t| t.kind == "asked") {
        return Err(crate::session::NotSwitched::Failed("No readable task to hand over. Nothing was sent.".into()));
    }
    Ok(turns)
}

pub(crate) fn running_thread(thread: &crate::api::ThreadKey) -> bool {
    all().into_iter().any(|pane| live_agent(&pane, &thread.cwd, &thread.id) == Some(thread.agent.as_str()))
}

/// A protocol session can have an identity before the provider saves a transcript.
pub fn live_thread(agent: Option<&str>, cwd: &str, id: &str) -> Result<Option<(crate::readers::Conversation, String)>, String> {
    let mut matches = all().into_iter().filter_map(|pane| {
        let found = live_agent(&pane, cwd, id).filter(|a| agent.is_none_or(|agent| agent == *a))?;
        Some((found, pane))
    });
    let Some((agent, pane)) = matches.next() else { return Ok(None) };
    if matches.next().is_some() {
        return Err("More than one live agent matches this thread · choose its exact session in Agents".into());
    }
    Ok(Some((crate::readers::Conversation { agent, cwd: cwd.into(), id: id.into(), ..Default::default() }, pane)))
}

pub(crate) fn alive(pane: &str) -> bool {
    there(pane) && wire::alive(&dir(pane))
}

pub(crate) fn there(pane: &str) -> bool {
    is(pane) && dir(pane).join(LABELS).exists()
}

pub(crate) fn pid(pane: &str) -> Option<u32> {
    there(pane).then(|| std::fs::read_to_string(dir(pane).join("pid")).ok()?.trim().parse().ok()).flatten()
}

/// Ends its process and it is a thread no more; what it said stays in the folder.
pub(crate) fn close(pane: &str) {
    if let Err(e) = try_close(pane) { crate::session::log(format!("not closed: {e}")); }
}

pub(crate) fn try_close(pane: &str) -> Result<(), String> {
    if !there(pane) { return Ok(()); }
    let dir = dir(pane);
    // A refresh can notice the holder leaving while a deliberate stop is waiting for its exit.
    let _lock = lock_labels(&dir).map_err(|e| e.to_string())?;
    if !dir.join(LABELS).try_exists().map_err(|e| e.to_string())? { return Ok(()); }
    // A failed start can leave labels with no process.
    if dir.join("pid").try_exists().map_err(|e| e.to_string())? || wire::alive(&dir) {
        headless::stop(&dir)?;
    }
    std::fs::rename(dir.join(LABELS), dir.join(CLOSED)).map_err(|e| e.to_string())
}

#[derive(Clone)]
struct Step {
    id: String,
    title: String,
    status: Status,
    command: String,
    files: Option<Vec<String>>,
    questions: Vec<(String, Option<String>)>,
    todos: Option<Vec<crate::readers::turn::Todo>>,
    before: String,
}

/// What it says and does, gathered as its stream grows: `from` is where to read on.
#[derive(Default)]
pub(crate) struct Heard {
    pub from: u64,
    /// the reply being written, emptied as a turn ends
    pub writing: String,
    message_ended: bool,
    /// Claude's last_said is only its final result. Codex and ACP return the whole turn.
    final_only: bool,
    /// the tool it runs
    pub doing: String,
    step: String,
    /// the tool calls of the turn: id, what each did, and how it went
    steps: Vec<Step>,
    /// each ended turn's steps and its last words
    done: Vec<(Vec<Step>, String)>,
    /// Codex and ACP give a replacement list, independently of tool calls.
    plans: BTreeMap<usize, Vec<crate::readers::turn::Todo>>,
    tasks: crate::readers::claude::Tasks,
    /// Follow-ups typed in the attached Codex client don't pass through note_said.
    echoes: Vec<(usize, String)>,
    saw_codex_prompt: bool,
    ended: bool,
    /// the turns it has ended: what is noted of a command is of its turn
    turn: usize,
    /// the context's fill and size, where it says them
    pub full: Option<(u64, u64)>,
    pub mode: String,
    pub failed: Option<String>,
}

impl Heard {
    /// The turn under way, by what it has heard: the stream isn't read again for it.
    pub fn turn(&self) -> usize { self.turn }

    /// Whether the turn that ended left its last call with no result: it was stopped there.
    pub fn cut(&self) -> bool {
        self.ended && self.steps.last().is_some_and(|s| matches!(s.status, Status::Pending | Status::Running))
    }

    /// Takes in what came since; whether anything did.
    pub fn hear(&mut self, pane: &str) -> bool {
        let dir = dir(pane);
        let driver = wire::at(&dir);
        self.final_only = driver.name() == "claude";
        let (events, at) = driver.events(&dir, self.from);
        let news = at != self.from;
        self.from = at;
        for e in events {
            if let Event::You(text) = &e && driver.name() == "codex" {
                let steer = self.saw_codex_prompt && !self.ended;
                self.saw_codex_prompt = true;
                // Only the opening can contain private startup instructions.
                if (self.turn > 0 || steer) && !text.is_empty() {
                    self.echoes.push((self.turn, text.clone()));
                }
                if steer { continue; } // The same turn keeps its words and steps.
            }
            self.take_from(driver.name(), e);
        }
        news
    }

    #[cfg(test)]
    fn take(&mut self, e: Event) { self.take_from("", e); }

    fn take_from(&mut self, driver: &str, e: Event) {
        match e {
            Event::You(_) => {
                (self.writing, self.doing, self.failed) = (String::new(), String::new(), None);
                (self.ended, _) = (false, self.steps.clear());
            }
            Event::MessageEnd => self.message_ended = true,
            Event::Mode(mode) => self.mode = mode,
            Event::Words(words) => {
                if words.is_empty() { return; }
                if std::mem::take(&mut self.message_ended) && !self.writing.is_empty() { self.writing.push_str("\n\n"); }
                self.writing.push_str(&words);
                if self.writing.len() > SHOWN * 4 {
                    let cut = self.writing.char_indices().rev().nth(SHOWN).map_or(0, |(i, _)| i);
                    self.writing = format!("…{}", &self.writing[cut..]);
                }
            }
            Event::Patch { id, files } => {
                if self.ended || id.is_empty() { return; }
                if let Some(step) = self.steps.iter_mut().find(|s| s.id == id && s.files.is_some() && matches!(s.status, Status::Pending | Status::Running)) {
                    step.files = Some(files);
                }
            }
            Event::Step { id, title, detail, files, status } => {
                // a call that begins after a turn's end is the next turn's, also under an id used before; a late word
                // of one that ran is not
                if self.ended && (matches!(status, Status::Pending | Status::Running) || !self.steps.iter().any(|s| s.id == id)) {
                    (self.ended, _) = (false, self.steps.clear());
                }
                // the command its input names, where it does (codex says it as it is)
                let input = serde_json::from_str::<serde_json::Value>(&detail).unwrap_or_default();
                let command = input["command"].as_str().map(String::from)
                    .or_else(|| (title == "Ran").then_some(detail));
                let at = self.steps.iter().position(|s| s.id == id).unwrap_or_else(|| {
                    let before = std::mem::take(&mut self.writing);
                    self.steps.push(Step { id: id.clone(), title: String::new(), status, command: String::new(), files: None, questions: Vec::new(), todos: None, before });
                    self.steps.len() - 1
                });
                let (step, later) = self.steps[at..].split_first_mut().unwrap();
                step.status = status;
                if !title.is_empty() {
                    step.todos = crate::readers::todos(&title, &input);
                } else if status == Status::Done && !id.is_empty() && let Some(list) = self.tasks.changed(&step.title, &input) {
                    if let Some(last) = later.iter_mut().rfind(|s| s.todos.is_some() && matches!(s.title.as_str(), "TaskCreate" | "TaskUpdate")) {
                        last.todos = Some(list.clone());
                    }
                    step.todos = Some(list);
                }
                // A decline can omit the changes. Keep the last patch the person saw.
                if let Some(paths) = files && (!paths.is_empty() || step.files.is_none()) { step.files = Some(paths); }
                if title == "AskUserQuestion" && !id.is_empty() {
                    step.questions = crate::readers::claude::questions(&input).map(|(_, q, _)| (q.to_owned(), None)).collect();
                } else if !step.questions.is_empty() && title.is_empty() && status == Status::Done {
                    for (i, text, answer) in crate::readers::claude::questions(&input) {
                        if let Some((q, choice)) = step.questions.get_mut(i) && q == text {
                            *choice = answer.map(String::from);
                        }
                    }
                }
                match command.filter(|c| !c.is_empty()) {
                    Some(c) => step.command = mallee_driver::asks::visible(&c),
                    None => if !title.is_empty() { step.title = title.clone(); }
                }
                // Claude's result names the call, not its tool. Codex also calls a patch "Edit".
                if driver == "claude" && status == Status::Done && title.is_empty() && !id.is_empty()
                    && matches!(step.files.as_deref(), Some([file]) if !file.is_empty()) {
                    match step.title.as_str() {
                        "Edit" => step.title = "Edited".into(),
                        "Write" => step.title = "Wrote".into(),
                        _ => {}
                    }
                }
                if matches!(status, Status::Pending | Status::Running) {
                    if !title.is_empty() { (self.step, self.doing) = (id, title); }
                } else if id == self.step { self.doing.clear(); }
            }
            Event::Usage { used, size, .. } => self.full = (size > 0).then_some((used, size)),
            Event::Ended { failed } => {
                // Without a user echo or a tool, the steps still here belong to the previous turn.
                if self.ended { self.steps.clear(); }
                self.done.push((self.steps.clone(), self.writing.clone()));
                (self.writing, self.doing, self.failed, self.ended) = (String::new(), String::new(), failed, true);
                self.turn += 1;
            }
            Event::Plan(rows) => {
                use crate::readers::turn::{Todo, TodoStatus};
                let rows = rows.into_iter().map(|(text, state)| {
                    if text.trim().is_empty() { return None; }
                    let status = match state {
                        Status::Pending => TodoStatus::Pending,
                        Status::Running => TodoStatus::InProgress,
                        Status::Done => TodoStatus::Completed,
                        Status::Failed | Status::Declined => return None,
                    };
                    Some(Todo { text, status })
                }).collect::<Option<Vec<_>>>();
                self.plans.insert(self.turn, rows.unwrap_or_default());
            }
            Event::Thought(_) | Event::Limit { .. } | Event::Settings(_) | Event::Notice(_) => {}
        }
    }
}

impl Heard {
    /// What a thread with no transcript shows: every message it was told, each with its turn's steps and last words.
    /// `asking` is the call it asks a yes for now (the card says that one), `notes` what was asked and answered.
    pub(crate) fn turns(&self, task: String, reply: &str, asking: Option<&str>, notes: &[Note], said: &[(usize, String)]) -> Vec<crate::types::Turn> {
        // the turn whose steps these are
        let turns = self.turn - usize::from(self.ended);
        // said since the last turn's end, and nothing of it here yet
        let begun = self.ended && said.iter().any(|s| s.0 == self.turn);
        let current = if begun { self.turn } else { turns };
        let mut all = Vec::new();
        for k in 0..=current {
            if k == 0 && !task.is_empty() { all.push(turn("asked", task.clone())); }
            // ponytail: one said while a turn works heads that turn, as a steer does; a queued one only early
            // One echo accounts for one local send. A steer from Terminal can share its turn.
            let mut local = said.iter().filter(|s| s.0 == k).map(|s| &s.1).peekable();
            for (_, echo) in self.echoes.iter().filter(|s| s.0 == k) {
                let own = local.next_if(|s| *s == echo || wire::clean(s, wire::codex::WORDS) == *echo);
                all.push(turn("asked", own.unwrap_or(echo).clone()));
            }
            all.extend(local.map(|text| turn("asked", text.clone())));
            let (steps, ended, asking, words) = if k < current {
                let Some((steps, words)) = self.done.get(k) else { continue };
                (steps, true, None, words.as_str())
            } else if begun {
                continue;
            } else {
                (&self.steps, self.ended, asking, reply)
            };
            for step in steps {
                // Words before a tool have left the live line. Keep them while it asks
                // and when the result doesn't carry them, as in Claude's final reply.
                if !step.before.is_empty() && (k < current || words.is_empty() || self.final_only && words != step.before) {
                    all.push(turn("said", step.before.clone()));
                }
                let Some(t) = drawn(step, k, ended, asking, notes) else { continue };
                if step.questions.is_empty() {
                    all.push(t);
                } else {
                    for (text, choice) in &step.questions {
                        let answer = match t.status.as_str() {
                            "rejected" => "Refused",
                            "ok" => choice.as_deref().unwrap_or("No answer confirmed"),
                            _ if ended => "No answer confirmed",
                            _ => continue,
                        };
                        all.push(crate::types::Turn { answer: mallee_driver::asks::visible(answer), ..turn("question", mallee_driver::asks::visible(text)) });
                    }
                }
            }
            if let Some(rows) = self.plans.get(&k).filter(|rows| !rows.is_empty()) {
                all.push(crate::types::Turn {
                    todos: Some(rows.clone()), status: "ok".into(), ..turn("tool", "Updated its to-do list".into())
                });
            }
            if !words.is_empty() { all.push(turn("said", words.to_string())); }
        }
        all.iter_mut().zip(0..).for_each(|(t, n)| t.n = n);
        all
    }
}

fn turn(kind: &str, text: String) -> crate::types::Turn {
    crate::types::Turn { kind: kind.into(), text, ..Default::default() }
}

/// A step of turn `turns` as it is drawn, or None where the card or nothing says it.
fn drawn(Step { id, title, status, command, files, todos, .. }: &Step, turns: usize, ended: bool, asking: Option<&str>, notes: &[Note]) -> Option<crate::types::Turn> {
    let noted = || notes.iter().filter(|n| n.0 == turns && n.1 == *id);
    let (said, status) = (noted().filter_map(|n| n.2).next_back(), *status);
    let done = status == Status::Done;
    if command.is_empty() && title.is_empty() || !done && asking == Some(id.as_str()) { return None; }
    // never done, and refused, or its turn over before anything let it begin: it is not said to have run
    let (words, how) = if status == Status::Declined || !done && said == Some(false) {
        ("You refused ", "rejected")
    } else if command.is_empty() {
        ("", match status { Status::Done => "ok", Status::Failed => "error", _ if ended => "interrupted", _ => "running" })
    } else if done {
        ("Ran ", "ok")
    } else if ended && (status == Status::Pending || said.is_none() && noted().next().is_some()) {
        ("Not run: ", "interrupted")
    } else if status == Status::Failed {
        ("Ran ", "error")
    } else if ended {
        ("Stopped ", "interrupted")
    } else {
        ("Running ", "running")
    };
    let what = if command.is_empty() { title } else { command };
    let mut t = match what.split_once('\n') {
        Some((first, _)) => crate::types::Turn { note: what.clone(), ..turn("tool", format!("{words}{first}")) },
        None => turn("tool", format!("{words}{what}")),
    };
    t.status = how.into();
    if how == "ok" && todos.is_some() {
        t.text = "Updated its to-do list".into();
        t.todos = todos.clone();
    }
    if how == "rejected" && command.is_empty() && let Some(files) = files.as_ref().filter(|f| !f.is_empty()) {
        t.note = files.join("\n");
        if let [file] = files.as_slice() {
            t.text = "Rejected edit".into();
            t.file = file.clone();
        } else {
            t.text = format!("Not edited: {} files", files.len());
            t.files = files.clone();
        }
    } else if done && command.is_empty() && matches!(title.as_str(), "Edited" | "Wrote") && let Some([file]) = files.as_deref() {
        t.text = format!("{title} {file}");
        t.file = file.clone();
        // Keep the path list too: without a patch, files_changed knows no line totals.
        t.files.push(file.clone());
    }
    Some(t)
}

/// The words before the stream's replies, including any earlier streams.
const BEFORE: &str = "before.json";

fn keep_earlier(dir: &Path, turns: &[crate::types::Turn]) {
    if let Ok(bytes) = serde_json::to_vec(turns) { let _ = std::fs::write(dir.join(BEFORE), bytes); }
}

pub(crate) fn remember_opening(dir: &Path, text: String) {
    keep_earlier(dir, &[turn("asked", text)]);
}

pub(crate) fn earlier(dir: &std::path::Path) -> Vec<crate::types::Turn> {
    std::fs::read(dir.join(BEFORE)).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
}

/// What the thread shows: the talk before (`earlier`), then this stream's. The task began the talk, and stands once.
pub(crate) fn talk(heard: &Heard, earlier: &[crate::types::Turn], task: String, reply: &str, asking: Option<&str>, notes: &[Note], said: &[(usize, String)]) -> Vec<crate::types::Turn> {
    let mut all = earlier.to_vec();
    all.extend(heard.turns(if earlier.is_empty() { task } else { String::new() }, reply, asking, notes, said));
    all.iter_mut().zip(0..).for_each(|(t, n)| t.n = n);
    all
}

/// It goes on in `new`: what `old` showed goes along.
pub(crate) fn carry(old: &str, new: &std::path::Path, task: String) {
    let at = dir(old);
    let mut heard = Heard::default();
    heard.hear(old);
    let reply = wire::at(&at).last_said(&at);
    let all = talk(&heard, &earlier(&at), task, &reply, None, &notes(&at), &said(&at));
    keep_earlier(new, &all);
    // one record of a thread, the new one's: the old would bring back an older mode, model and talk
    let _ = std::fs::remove_file(at.join(LABELS));
    forget(old);
}

/// Of a tool call that asked for a yes: its turn, its id, and what was said (None: asked, nothing said).
/// Its stream says neither that the person said no, nor afterwards that it ever asked.
pub(crate) type Note = (usize, String, Option<bool>);

/// What was said to a thread, by the turn it began or went into: its stream does not say it.
pub(crate) fn note_said(dir: &std::path::Path, words: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("said.jsonl")) {
        let _ = writeln!(f, "{}", serde_json::json!((turn_of(dir), words)));
    }
}

pub(crate) fn said(dir: &std::path::Path) -> Vec<(usize, String)> {
    std::fs::read_to_string(dir.join("said.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

pub(crate) fn note_command(dir: &std::path::Path, note: &Note) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("commands.jsonl")) {
        let _ = writeln!(f, "{}", serde_json::json!(note));
    }
}

pub(crate) fn notes(dir: &std::path::Path) -> Vec<Note> {
    std::fs::read_to_string(dir.join("commands.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// The turns a stream has ended: the number of the one under way.
pub(crate) fn turn_of(dir: &std::path::Path) -> usize {
    wire::at(dir).events(dir, 0).0.iter().filter(|e| matches!(e, Event::Ended { .. })).count()
}

/// The request's reason as a card draws it, on one line.
pub fn one_line_reason(reason: &str) -> String { marked(&reason.replace("\\n", " ⏎ ")) }

/// Mark tabs, long runs of spaces and the blanks a screen would trim off each line. Only for drawing.
pub fn marked(text: &str) -> String {
    let line = |raw: &str| {
        let l = raw.trim_end();
        let lead = l.len() - l.trim_start_matches(' ').len();
        let mut out = if lead > 8 { format!("  ‹{lead} spaces›") } else { l[..lead].to_string() };
        let mut run = 0;
        for c in l[lead..].chars() {
            if c == ' ' { run += 1; continue; }
            if run > 8 { out += &format!(" ‹{run} spaces› "); } else { out.extend(std::iter::repeat_n(' ', run)); }
            // Double a literal opening quote so a file cannot spell a mark of our own.
            match c {
                '‹' => out += "‹‹",
                '\t' => out += "‹1 tab›",
                _ => out.push(c),
            }
            run = 0;
        }
        if l.is_empty() && !raw.is_empty() { out.push(' '); }
        let trailing: Vec<_> = raw[l.len()..].chars().collect();
        for blanks in trailing.chunk_by(|a, b| a == b) {
            let what = match blanks[0] {
                ' ' => "space",
                '\t' => "tab",
                c => {
                    let n = blanks.len();
                    if n == 1 { out += &format!(" ‹U+{:04X}›", c as u32); }
                    else { out += &format!(" ‹{n} × U+{:04X}›", c as u32); }
                    continue;
                }
            };
            let plural = if blanks.len() == 1 { "" } else { "s" };
            out += &format!(" ‹{} {what}{plural}›", blanks.len());
        }
        out
    };
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// The command a permission carries, and what its text says beside it: for drawing alone (the text is what is judged
/// and answered). None where it carries none, or the text doesn't say all of it: then the text is drawn.
pub fn split(q: &wire::Request) -> Option<(String, String)> {
    let command = q.command.as_deref()?;
    let rest = q.asks.text.strip_prefix("Allow it? Ran ")?.strip_prefix(command)?;
    (rest.is_empty() || rest.starts_with('\n')).then(|| (command.to_string(), rest.trim_start_matches('\n').to_string()))
}

/// What a card draws apart from a question's text, all of it fields of the pending request.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Apart {
    /// the command, and what the text says beside it
    pub command: Option<(String, String)>,
    pub folder: Option<String>,
    pub reason: Option<String>,
    /// the text says the folder itself, and the whole of the request is in it
    pub folder_said: bool,
    pub cut: bool,
    /// the folder of the thread that asks, which is not the one a screen was opened on
    pub own: String,
}

/// The same for the question shown, from the request that is pending under its own id.
fn apart_of(dir: &std::path::Path, a: &crate::types::Asks) -> Apart {
    let q = wire::at(dir).pending(dir).filter(|q| Some(&q.id) == a.prompt.as_ref() && q.asks.text == a.text);
    q.map_or_else(Apart::default, |q| Apart { command: split(&q), folder_said: q.folder_said, cut: q.whole.is_some(), folder: q.folder, reason: q.reason, ..Default::default() })
}

/// The same for a thread's pane, as the card draws it.
pub fn apart(pane: &str, a: &crate::types::Asks) -> Apart {
    // asked for at each frame: the stream is read once for each question, also with two threads' questions in turns
    type Found = (Option<String>, String, Apart);
    static LAST: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Found>>> = std::sync::LazyLock::new(Default::default);
    if !is(pane) { return Apart::default(); }
    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((prompt, text, found)) = last.get(pane) && *prompt == a.prompt && *text == a.text { return found.clone(); }
    let found = Apart { own: labelled(pane, "mallee_cwd"), ..apart_of(&dir(pane), a) };
    last.insert(pane.to_string(), (a.prompt.clone(), a.text.clone(), found.clone()));
    found
}

/// What the Inbox and the dashboard show of one, as read off a screen for the others: its last line, what it does and
/// what it asks, from its stream.
pub fn detail(pane: &str) -> Detail {
    // what was heard of each, so that the next look reads only what is new
    static HEARD: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (Heard, String)>>> = std::sync::LazyLock::new(Default::default);
    let dir = dir(pane);
    let wire = wire::at(&dir);
    let mut all = HEARD.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (heard, said) = all.entry(pane.to_string()).or_default();
    if heard.hear(pane) {
        *said = if heard.writing.is_empty() { wire.last_said(&dir) } else { heard.writing.clone() };
    }
    Detail {
        pane: pane.into(),
        said: said.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().into(),
        doing: heard.doing.clone(),
        working: labelled(pane, "mallee_state") == "busy",
        asks: wire.pending(&dir).map(|q| crate::types::Asks { prompt: Some(q.id), ..q.asks }),
        ..Default::default()
    }
}

/// What `mallee sub screen` shows of one: it has no screen, so its last words and what it does.
pub(crate) fn screen(pane: &str) -> String {
    let mut heard = Heard::default();
    heard.hear(pane);
    let dir = dir(pane);
    let said = if heard.writing.is_empty() { wire::at(&dir).last_said(&dir) } else { heard.writing };
    let mut shown: String = said.chars().skip(said.chars().count().saturating_sub(SHOWN)).collect();
    if !heard.doing.is_empty() { shown = format!("{shown}\n· {}", heard.doing); }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_questions_show_only_the_result_for_that_call_and_turn() {
        use serde_json::json;
        let (pane, dir) = fresh().unwrap();
        let ask = json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"q","name":"AskUserQuestion",
            "input":{"questions":[{"question":"Fruit?"},{"question":"Size?"}],"answers":{"Fruit?":"Unconfirmed"}}}]}});
        let result = |id, failed, value| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"is_error":failed}]},"tool_use_result":value});
        let chosen = json!({"questions":[{"question":"Fruit?"},{"question":"Size?"}],"answers":{"Fruit?":"Cherry","Size?":"Small"}});
        let end = json!({"type":"result"});
        let mut heard = Heard::default();
        let mut log = String::new();
        for events in [
            vec![ask.clone(), result("q", false, chosen.clone()), end.clone()],
            vec![ask.clone(), result("other", false, chosen.clone()), result("q", true, json!("User rejected tool use")), end.clone()],
            vec![ask, result("q", true, chosen), end],
        ] {
            for e in events { log += &format!("{e}\n"); }
            std::fs::write(dir.join("out.jsonl"), &log).unwrap();
            assert!(heard.hear(&pane));
        }
        let mut reopened = Heard::default();
        assert!(reopened.hear(&pane));
        for h in [heard, reopened] {
            let turns = h.turns(String::new(), "", None, &[], &[]);
            let answers: Vec<_> = turns.iter().filter(|t| t.kind == "question").map(|t| (t.text.as_str(), t.answer.as_str())).collect();
            assert_eq!(answers, [("Fruit?", "Cherry"), ("Size?", "Small"), ("Fruit?", "Refused"), ("Size?", "Refused"),
                ("Fruit?", "No answer confirmed"), ("Size?", "No answer confirmed")]);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_id_is_no_multiplexers() {
        assert!(is("w-3fAc9x") && !["w-", "w-3fAc9", "w-checkout", "w3", "%3", "t5f", "web:claude-k1", "w-../x", ""].iter().any(|p| is(p)));
    }

    #[test]
    fn agy_switches_the_model_and_effort_without_claiming_a_refused_effort() {
        let (id, dir) = fresh().unwrap();
        open(&id, &[("mallee_agent", "agy")]).unwrap();
        for (file, value) in [("wire", "acp"), ("agent", "agy"), ("session", "shop")] {
            std::fs::write(dir.join(file), value).unwrap();
        }
        std::fs::write(dir.join("session.json"), serde_json::json!({"configOptions":[
            {"id":"model","category":"model","options":[{"value":"gemini-helium"},{"value":"gemini-4-neon"}]},
            {"id":"level","category":"thought_level","options":[{"value":"medium"},{"value":"high"}]}
        ]}).to_string()).unwrap();
        let replies = [
            r#"{"id":0,"result":{}}"#, r#"{"id":1,"result":{}}"#, r#"{"id":2,"result":{}}"#,
            r#"{"id":3,"error":{"message":"high is unavailable"}}"#,
            r#"{"id":4,"result":{}}"#,
            r#"{"id":5,"result":{"configOptions":[{"id":"level","currentValue":"low"}]}}"#,
        ];
        std::fs::write(dir.join("out.jsonl"), replies.join("\n") + "\n").unwrap();

        assert!(set_model(&id, "gemini-helium-medium", "high").is_err());
        set_model(&id, "gemini-helium-medium", "medium").unwrap();
        assert_eq!(labelled(&id, "mallee_model"), "gemini-helium-medium");
        assert_eq!(labelled(&id, "mallee_effort"), "medium");
        let Err(SetError::ModelOnly { model, why }) = set_model(&id, "gemini-4-neon-high", "") else { panic!("expected partial switch") };
        assert_eq!(model, "gemini-4-neon");
        assert!(why.contains("accepted model gemini-4-neon") && why.contains("could not confirm effort high") && why.contains("high is unavailable"), "{why}");
        assert_eq!(labelled(&id, "mallee_model"), "gemini-4-neon");
        assert_eq!(labelled(&id, "mallee_effort"), "");
        let Err(SetError::ModelOnly { why, .. }) = set_model(&id, "gemini-helium-medium", "") else { panic!("expected partial switch") };
        assert!(why.contains("effort medium") && why.contains("low"), "{why}");
        assert_eq!(labelled(&id, "mallee_model"), "gemini-helium");
        assert_eq!(labelled(&id, "mallee_effort"), "");

        let (requests, _) = wire::read(&dir.join("in.jsonl"), 0);
        let sent: Vec<_> = requests.iter().map(|call| {
            let p = &call["params"];
            (p["configId"].as_str().unwrap(), p["value"].as_str().unwrap())
        }).collect();
        assert_eq!(sent, [
            ("model", "gemini-helium"), ("level", "medium"),
            ("model", "gemini-4-neon"), ("level", "high"),
            ("model", "gemini-helium"), ("level", "medium"),
        ]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_reused_pid_retires_the_old_thread_without_signalling_the_new_group() {
        use std::{fs, os::unix::process::CommandExt, process::Command};
        let mut sleep = Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
        let pid = sleep.id();
        let mut results = vec![];
        for identity in [Some(format!("{pid} previous start")), Some(String::new()), None] {
            let (id, dir) = fresh().unwrap();
            open(&id, &[("mallee_agent", "claude")]).unwrap();
            fs::write(dir.join("pid"), pid.to_string()).unwrap();
            if let Some(saved) = identity {
                fs::write(dir.join("held"), saved).unwrap();
            } else {
                fs::write(dir.join("exit"), "0").unwrap();
            }
            let result = try_close(&id);
            let retired = !there(&id) && dir.join(CLOSED).exists() && !dir.join("pid").exists();
            results.push((result, retired));
            fs::remove_dir_all(dir).unwrap();
        }
        let alive = sleep.try_wait().unwrap().is_none();
        if alive { sleep.kill().unwrap(); }
        sleep.wait().unwrap();
        assert!(alive && results.iter().all(|(r, retired)| r.is_ok() && *retired), "{results:?}, alive: {alive}");
    }

    #[test]
    fn a_group_with_no_leader_is_not_a_reused_pid() {
        use std::{fs, os::unix::process::CommandExt, process::Command};
        let (id, dir) = fresh().unwrap();
        open(&id, &[("mallee_agent", "claude")]).unwrap();
        let mut leader = Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
        let pid = leader.id();
        let mut member = Command::new("sleep").arg("60").process_group(pid as i32).spawn().unwrap();
        fs::write(dir.join("pid"), pid.to_string()).unwrap();
        fs::write(dir.join("held"), []).unwrap();
        leader.kill().unwrap();
        leader.wait().unwrap();
        let result = try_close(&id);
        let kept = there(&id) && dir.join("pid").exists() && !dir.join(CLOSED).exists();
        let alive = member.try_wait().unwrap().is_none();
        if alive { member.kill().unwrap(); }
        member.wait().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(result.is_err() && kept && alive, "{result:?}, kept: {kept}, alive: {alive}");
    }

    #[test]
    fn a_refresh_retiring_the_same_holder_cannot_race_a_stop() {
        let (id, dir) = fresh().unwrap();
        open(&id, &[("mallee_agent", "claude")]).unwrap();
        wire::hold(&dir, &["sleep".into(), "15".into()], &dir, &[]).unwrap();
        let start = std::sync::Barrier::new(2);
        let close = || { start.wait(); try_close(&id) };
        let (one, two) = std::thread::scope(|s| {
            let refresh = s.spawn(close);
            (close(), refresh.join().unwrap())
        });
        assert!(!there(&id) && !dir.join("pid").exists() && dir.join(CLOSED).exists());
        std::fs::remove_dir_all(dir).unwrap();
        one.unwrap();
        two.unwrap();
    }

    #[test]
    fn stop_keeps_the_live_thread_for_retry_when_the_start_time_does_not_match() {
        let (id, dir) = fresh().unwrap();
        open(&id, &[("mallee_started", "1"), ("mallee_agent", "claude")]).unwrap();
        let group = wire::hold(&dir, &["sleep".into(), "15".into()], &dir, &[]).unwrap();
        let pane = crate::mux::Pane { id: id.clone(), pid: group, ..Default::default() };
        let held = dir.join("held");
        let identity = std::fs::read(&held).unwrap();
        std::fs::write(&held, format!("{group} a different start time")).unwrap();
        let result = crate::sub::end_agent(&pane);
        let kept = alive(&id) && pid(&id) == Some(group) && !dir.join(CLOSED).exists();
        std::fs::write(held, identity).unwrap();
        // An absent group is not proof either while the holder still runs.
        std::fs::write(dir.join("pid"), i32::MAX.to_string()).unwrap();
        let stale = crate::sub::end_agent(&pane);
        std::fs::write(dir.join("pid"), group.to_string()).unwrap();
        crate::sub::end_agent(&pane).unwrap();
        assert!(result.is_err() && kept, "stop returned {result:?}, kept for retry: {kept}");
        assert!(stale.is_err(), "a live holder was put away");
        assert!(!there(&id) && !dir.join("pid").exists() && dir.join(CLOSED).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn its_labels_are_kept_until_it_is_closed() {
        let (id, dir) = fresh().unwrap();
        // (not yet a thread: a hook's label makes none)
        label(&id, "mallee_state", "busy");
        assert!(!there(&id) && labelled(&id, "mallee_state").is_empty());
        open(&id, &[("mallee_agent", "claude"), ("mallee_state", "busy")]).unwrap();
        label(&id, "mallee_name", "till");
        unlabel(&id, "mallee_agent").unwrap();
        assert_eq!([labelled(&id, "mallee_state"), labelled(&id, "mallee_name"), labelled(&id, "mallee_agent")], ["busy", "till", ""]);
        assert!(all().contains(&id) && !alive(&id));
        close(&id);
        assert!(!there(&id) && dir.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_inbox_shows_what_it_asks_and_said() {
        let (id, dir) = fresh().unwrap();
        let lines = [
            serde_json::json!({"type": "stream_event", "event": {"delta": {"type": "text_delta", "text": "Looking.\nNow running it"}}}),
            serde_json::json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "ls"}}}),
        ];
        std::fs::write(dir.join("out.jsonl"), lines.map(|l| l.to_string() + "\n").concat()).unwrap();
        std::fs::write(dir.join("in.jsonl"), "").unwrap();
        open(&id, &[("mallee_agent", "claude")]).unwrap();
        let d = detail(&id);
        assert_eq!((d.pane.as_str(), d.said.as_str()), (id.as_str(), "Now running it"));
        assert!(d.asks.is_some_and(|a| a.text.contains("Ran ls") && a.prompt.as_deref() == Some("r1")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_inbox_reads_only_what_is_new() {
        let (id, dir) = fresh().unwrap();
        let line = serde_json::json!({"type": "stream_event", "event": {"delta": {"type": "text_delta", "text": "Looking."}}}).to_string() + "\n";
        std::fs::write(dir.join("out.jsonl"), &line).unwrap();
        open(&id, &[("mallee_agent", "claude")]).unwrap();
        assert_eq!(detail(&id).said, "Looking.");
        // what was read is not read again: blanked, it is still known
        std::fs::write(dir.join("out.jsonl"), " ".repeat(line.len())).unwrap();
        assert_eq!(detail(&id).said, "Looking.");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_command_is_drawn_from_the_pending_request_alone() {
        let (pane, dir) = fresh().unwrap();
        std::fs::write(dir.join("wire"), "acp").unwrap();
        std::fs::write(dir.join("session"), "shop").unwrap();
        // one at work there, as `held` says it
        let held = std::fs::File::create(dir.join("held")).unwrap();
        held.lock().unwrap();
        let asks = |id: u64, command: &str, kind: &str| serde_json::json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": {
            "sessionId": "shop",
            "toolCall": {"toolCallId": id.to_string(), "kind": kind, "rawInput": {"command": command}, "locations": [{"path": "/w"}]},
            "options": [{"optionId": "y", "name": "Yes", "kind": "allow_once"}, {"optionId": "n", "name": "No", "kind": "reject_once"}]}}).to_string() + "\n";
        // one asked and answered before, whose command reads like all of what is asked now
        std::fs::write(dir.join("out.jsonl"), asks(5, "make clean\npath: /w", "execute") + &asks(6, "make clean", "execute")).unwrap();
        let line = |v: serde_json::Value| v.to_string() + "\n";
        std::fs::write(dir.join("in.jsonl"), line(serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "session/prompt", "params": {"sessionId": "shop"}}))
            + &line(serde_json::json!({"jsonrpc": "2.0", "id": 5, "result": {"_meta": {"mallee": 1}}}))).unwrap();
        let q = wire::at(&dir).pending(&dir).unwrap();
        let mut window = crate::places::Window { pane: pane.clone(), agent: "grok".into(), ..Default::default() };
        crate::session::InboxPreview::read(&mut window);
        let preview = window.inbox.unwrap();
        assert_eq!(preview.clone().detail(false).prompt.as_ref(), Some(&q.id));
        let d = preview.terminal_detail(&pane, false);
        assert_eq!(d.asks.unwrap().options, ["Yes", "No"]);
        assert_eq!(d.prompt, crate::asks::shown_id(&pane, "grok", &q.asks, Some(&q.id)));
        let mut reordered = q.asks.clone();
        reordered.options.reverse();
        assert_ne!(d.prompt, crate::asks::shown_id(&pane, "grok", &reordered, Some(&q.id)));
        let shown = crate::types::Asks { prompt: Some(q.id.clone()), ..q.asks.clone() };
        assert_eq!(apart_of(&dir, &shown).command, Some(("make clean".to_string(), "path: /w".to_string())), "{}", shown.text);
        // another question than the pending one has none
        assert_eq!(apart_of(&dir, &crate::types::Asks { prompt: Some("1".into()), ..shown }), Apart::default());
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn heard_from(agent: &str, lines: &[serde_json::Value]) -> Heard {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("out.jsonl"), lines.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
        let mut h = Heard::default();
        let driver = wire::of(agent).unwrap();
        for event in driver.events(dir.path(), 0).0 { h.take_from(driver.name(), event); }
        h
    }

    #[test]
    fn claude_protocol_mode_follows_the_lead_and_clears_an_unknown_mode() {
        use serde_json::json;
        let lead = |mode: &str| json!({"type":"system","permissionMode":mode});
        let child = json!({"type":"system","permissionMode":"acceptEdits","parent_tool_use_id":"helper"});
        assert_eq!(heard_from("claude", &[lead("plan"), child]).mode, "plan");
        assert_eq!(heard_from("claude", &[lead("plan"), lead("default")]).mode, "ask");
        assert_eq!(heard_from("claude", &[lead("plan"), lead("unknown")]).mode, "");
        assert_eq!(heard_from("claude", &[]).mode, "");
    }

    #[test]
    fn todos_replace_within_a_turn_and_never_reappear_in_the_next() {
        use serde_json::json;
        let update = |step: &str| json!({"method":"turn/plan/updated","params":{"plan":[{"step":step,"status":"inProgress"}]}});
        let mut heard = heard_from("codex", &[update("first"), update("second")]);
        heard.take(Event::Ended { failed: None });
        heard.take(Event::You("next".into()));
        let ts = heard.turns(String::new(), "next reply", None, &[], &[]);
        assert_eq!(ts.iter().filter(|t| t.todos.is_some()).count(), 1);
        let rows = ts[0].todos.as_ref().unwrap();
        assert_eq!(rows[0].text, "second");
        assert_eq!(rows[0].status, crate::readers::turn::TodoStatus::InProgress);
        let mut h = heard_from("claude", &[json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"t","name":"TodoWrite","input":{"todos":[{"content":"Cart","status":"completed"}]}}]}})]);
        assert!(h.turns(String::new(), "", None, &[], &[])[0].todos.is_none());
        h.take(Event::Step { id:"t".into(), title:String::new(), detail:String::new(), files:None, status:Status::Done });
        assert_eq!(h.turns(String::new(), "", None, &[], &[])[0].todos.as_ref().unwrap()[0].text, "Cart");
    }

    #[test]
    fn claude_tasks_change_only_on_their_own_successful_results() {
        use serde_json::json;
        let call = |id: &str, name: &str| json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id,"name":name,"input":{}}]}});
        let result = |id: &str, data: serde_json::Value, failed: bool| json!({"type":"user","tool_use_result":data,
            "message":{"content":[{"type":"tool_result","tool_use_id":id,"is_error":failed}]}});
        let update = |n: &str, status: &str| json!({"success":true,"taskId":n,"updatedFields":["status"],"statusChange":{"from":"pending","to":status}});
        let h = heard_from("claude", &[
            call("make", "TaskCreate"), result("make", json!({"task":{"id":"7","subject":"Check totals"}}), false),
            json!({"type":"result","is_error":false}),
            call("other", "TaskUpdate"), result("other", update("1", "completed"), false),
            call("failed", "TaskUpdate"), result("failed", update("7", "completed"), true),
            call("start", "TaskUpdate"), result("start", update("7", "in_progress"), false),
            call("remove", "TaskUpdate"), result("remove", json!({"success":true,"taskId":"7","updatedFields":["deleted"],
                "statusChange":{"from":"in_progress","to":"deleted"}}), false),
        ]);
        let turns = h.turns(String::new(), "", None, &[], &[]);
        let lists: Vec<_> = turns.iter().filter_map(|t| t.todos.as_ref()).collect();
        assert_eq!(serde_json::to_value(lists).unwrap(), json!([
            [{"text":"Check totals","status":"pending"}],
            [{"text":"Check totals","status":"in_progress"}],
            []
        ]));
    }

    #[test]
    fn refused_edits_keep_the_files_the_agent_named() {
        use serde_json::json;
        let path = "/shop/plum, red.txt";
        let item = |method: &str, status: &str, paths: &[&str]| json!({"method":method,"params":{"item":{
            "id":"f","type":"fileChange","status":status,"changes":paths.iter().map(|p| json!({"path":p})).collect::<Vec<_>>()}}});
        let start = item("item/started", "inProgress", &[path]);
        let h = heard_from("codex", std::slice::from_ref(&start));
        assert!(h.turns(String::new(), "", Some("f"), &[], &[]).is_empty());
        let mut h = heard_from("codex", &[start, item("item/completed", "declined", &[path])]);
        h.take(Event::Ended { failed: None });
        let refused = |h: Heard| {
            let turns = h.turns(String::new(), "", None, &[], &[]);
            assert_eq!(turns.len(), 1);
            let t = &turns[0];
            assert_eq!((t.text.as_str(), t.file.as_str(), t.status.as_str()), ("Rejected edit", path, "rejected"));
            assert_eq!(t.note, path);
        };
        refused(h);
        let h = heard_from("codex", &[item("item/completed", "declined", &[path, "/shop/pear.txt"])]);
        let turns = h.turns(String::new(), "", None, &[], &[]);
        assert!(turns[0].file.is_empty());
        assert_eq!(turns[0].text, "Not edited: 2 files");
        assert_eq!(turns[0].status, "rejected");
        assert_eq!(turns[0].files, [path, "/shop/pear.txt"]);
        assert_eq!(turns[0].note, format!("{path}\n/shop/pear.txt"));
        let h = heard_from("codex", &[
            json!({"method":"item/started","params":{"item":{"id":"m","type":"mcpToolCall","tool":"Edit","server":path}}}),
            json!({"method":"item/fileChange/patchUpdated","params":{"itemId":"m","changes":[{"path":"unrelated"}]}}),
            json!({"method":"item/completed","params":{"item":{"id":"m","type":"mcpToolCall","tool":"Edit","server":path,"status":"declined"}}}),
            json!({"method":"item/completed","params":{"item":{"id":"c","type":"commandExecution","command":"printf Edit","status":"completed"}}}),
        ]);
        let turns = h.turns(String::new(), "", None, &[], &[]);
        assert_eq!(turns[0].text, "You refused Edit");
        assert!(turns[0].file.is_empty());
        assert_eq!(turns[1].text, "Ran printf Edit");
        for tool in ["Write", "Edit"] {
            refused(heard_from("claude", &[
                json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"e","name":tool,"input":{"content":"x".repeat(5000),"file_path":path}}]}}),
                json!({"type":"user","tool_use_result":"User rejected tool use","message":{"content":[{"type":"tool_result","tool_use_id":"e","is_error":true}]}}),
            ]));
        }
    }

    #[test]
    fn only_a_completed_claude_edit_or_write_reports_a_changed_file() {
        use serde_json::json;
        let path = "/shop/red, plum.txt";
        for (tool, verb) in [("Edit", "Edited"), ("Write", "Wrote")] {
            // The input preview can end before the path.
            let call = json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"e","name":tool,
                "input":{"content":"x".repeat(5000),"file_path":path}}]}});
            let result = |error, text| json!({"type":"user","tool_use_result":text,
                "message":{"content":[{"type":"tool_result","tool_use_id":"e","is_error":error}]}});
            let shown = |lines: &[serde_json::Value]| heard_from("claude", lines).turns(String::new(), "", None, &[], &[]);
            let turns = shown(&[call.clone(), result(false, "ok"), json!({"type":"result"})]);
            assert_eq!(turns.len(), 1);
            assert_eq!(turns[0].text, format!("{verb} {path}"));
            assert_eq!(turns[0].file, path);
            assert_eq!(crate::transcript::files_changed(&turns, "/shop"), [crate::transcript::Changed {
                path: "red, plum.txt".into(), added: None, removed: None,
            }]);
            let dir = tempfile::tempdir().unwrap();
            let (file, _) = crate::handoff::write(dir.path(), "claude", "c", "/shop", &turns).unwrap();
            assert_eq!(std::fs::read_to_string(file).unwrap().matches(path).count(), 1);
            for (turns, status) in [
                (shown(std::slice::from_ref(&call)), "running"),
                (shown(&[call.clone(), result(true, "disk full")]), "error"),
                (shown(&[call, result(true, "User rejected tool use")]), "rejected"),
            ] {
                assert_eq!(turns[0].status, status);
                assert!(!turns[0].is_edit());
                assert!(crate::transcript::files_changed(&turns, "/shop").is_empty());
            }
        }
        let codex = heard_from("codex", &[json!({"method":"item/completed","params":{"item":{"id":"f","type":"fileChange",
            "status":"completed","changes":[{"path":path}]}}})]);
        assert_eq!(codex.turns(String::new(), "", None, &[], &[])[0].text, "Edit");
    }

    #[test]
    fn a_patch_update_only_replaces_targets_of_its_open_edit() {
        use serde_json::json;
        let update = |id, path| json!({"method":"item/fileChange/patchUpdated","params":{"itemId":id,
            "changes":[{"path":path,"kind":{"type":"update","move_path":"/shop/new, name.txt"}}]}});
        let h = heard_from("codex", &[
            update("missing", "orphan"),
            json!({"method":"item/started","params":{"item":{"id":"f","type":"fileChange","changes":[{"path":"stale"}]}}}),
            update("f", "/shop/old.txt"),
            json!({"method":"item/completed","params":{"item":{"id":"f","type":"fileChange","status":"declined"}}}),
            update("f", "late"),
        ]);
        let turns = h.turns(String::new(), "", None, &[], &[]);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].files, ["/shop/old.txt", "/shop/new, name.txt"]);
        assert_eq!(turns[0].note, "/shop/old.txt\n/shop/new, name.txt");
        assert_eq!(turns[0].status, "rejected");
    }

    #[test]
    fn a_command_is_a_step_in_the_words_of_what_became_of_it() {
        let step = |title: &str, detail: &str, status| Event::Step { id: "c".into(), title: title.into(), detail: detail.into(), files: None, status };
        let told = |h: &Heard, asking: Option<&str>, notes: &[Note]| {
            h.turns("count".into(), "", asking, notes, &[]).iter().skip(1).map(|t| format!("{} / {}", t.text, t.status)).collect::<Vec<_>>()
        };
        let echo = || step("Run echo stand-1", r#"{"command":"echo stand-1"}"#, Status::Pending);
        let said = |yes| [(0, "c".to_string(), Some(yes))];
        let mut h = Heard::default();
        h.take(echo());
        // the card says it while it asks
        assert!(told(&h, Some("c"), &[]).is_empty());
        assert_eq!(told(&h, None, &said(true)), ["Running echo stand-1 / running"]);
        // an update that says no more of it keeps what was said
        h.take(step("", "", Status::Done));
        assert_eq!(told(&h, None, &said(true)), ["Ran echo stand-1 / ok"]);
        h.take(step("", "", Status::Failed));
        assert_eq!(told(&h, None, &said(true)), ["Ran echo stand-1 / error"]);
        // no: refused, whether its agent says it failed or says nothing more
        assert_eq!(told(&h, None, &said(false)), ["You refused echo stand-1 / rejected"]);
        // its turn stopped at the question: it never began
        let mut h = Heard::default();
        h.take(step("Ran", "make shop", Status::Running));
        h.take(Event::Ended { failed: None });
        assert_eq!(told(&h, None, &[(0, "c".into(), None)]), ["Not run: make shop / interrupted"]);
        // the next turn's steps stand under the turn before's, which keeps what became of it
        h.take(Event::Step { id: "d".into(), title: "Read x".into(), detail: String::new(), files: None, status: Status::Done });
        assert_eq!(told(&h, None, &[(0, "c".into(), None)]), ["Not run: make shop / interrupted", "Read x / ok"]);
        // a no is of its call: the same command run after it, in the same turn or a later one, ran
        let again = |id: &str, status| Event::Step { id: id.into(), title: "Run".into(), detail: r#"{"command":"echo stand-1"}"#.into(), files: None, status };
        let mut h = Heard::default();
        h.take(again("c", Status::Pending));
        h.take(again("e", Status::Done));
        assert_eq!(told(&h, None, &said(false)), ["You refused echo stand-1 / rejected", "Ran echo stand-1 / ok"]);
        h.take(Event::Ended { failed: None });
        h.take(again("c", Status::Running));
        assert_eq!(told(&h, None, &said(false)), ["You refused echo stand-1 / rejected", "Ran echo stand-1 / ok", "Running echo stand-1 / running"]);
        // so is one that runs no command
        let mut h = Heard::default();
        h.take(Event::Step { id: "c".into(), title: "Write".into(), detail: r#"{"file_path":"hello.txt"}"#.into(), files: None, status: Status::Failed });
        assert_eq!(told(&h, None, &said(false)), ["You refused Write / rejected"]);
    }

    #[test]
    fn a_refused_call_that_is_no_command_says_so_too() {
        let mut h = Heard::default();
        h.take(Event::Step { id: "w".into(), title: "write".into(), detail: r#"{"path":"/shop/hello.txt"}"#.into(), files: None, status: Status::Failed });
        let told = h.turns("t".into(), "", None, &[(0, "w".into(), Some(false))], &[]);
        assert_eq!((told[1].text.as_str(), told[1].status.as_str()), ("You refused write", "rejected"));
    }

    #[test]
    fn the_first_message_keeps_the_lines_its_tab_cannot_show() {
        let ((old, was), (_, now)) = (fresh().unwrap(), fresh().unwrap());
        for dir in [&was, &now] { std::fs::write(dir.join("wire"), "acp").unwrap(); }
        let title = "Kiwi ".repeat(16);
        let task = format!("{title}and pears\nCount the fruit.");
        remember_opening(&was, task.clone());
        let mut heard = Heard::default();
        heard.take(Event::You(format!("Private startup instructions\n{task}")));
        let shown = talk(&heard, &earlier(&was), title.clone(), "", None, &[], &[]);
        assert_eq!(shown.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), [task.as_str()]);
        carry(&old, &now, title.clone());
        let resumed = talk(&Heard::default(), &earlier(&now), title, "", None, &[], &[]);
        assert_eq!(resumed.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), [task.as_str()]);
        for dir in [was, now] { std::fs::remove_dir_all(dir).unwrap(); }
    }

    /// Taken up again it has a new stream: the talk before comes along, the task once.
    #[test]
    fn a_thread_that_goes_on_keeps_the_talk_it_had() {
        let ((old, was), (_, now)) = (fresh().unwrap(), fresh().unwrap());
        for dir in [&was, &now] { std::fs::write(dir.join("wire"), "acp").unwrap(); }
        note_said(&was, "and two?");
        carry(&old, &now, "one?".into());
        note_said(&now, "and three?");
        let told = talk(&Heard::default(), &earlier(&now), "one?".into(), "", None, &[], &said(&now));
        assert_eq!(told.iter().map(|t| (t.n, t.text.as_str())).collect::<Vec<_>>(), [(0, "one?"), (1, "and two?"), (2, "and three?")]);
        for dir in [was, now] { std::fs::remove_dir_all(dir).unwrap(); }
    }

    /// Once it went on, only the new stream is its: an old one would bring back an older mode, model and talk.
    #[test]
    fn a_stream_that_was_gone_on_from_is_offered_no_more() {
        let ((old, was), (new, now)) = (fresh().unwrap(), fresh().unwrap());
        let session = format!("sess-{old}");
        for (id, dir) in [(&old, &was), (&new, &now)] {
            std::fs::write(dir.join("wire"), "acp").unwrap();
            std::fs::write(dir.join("session"), &session).unwrap();
            open(id, &[("mallee_agent", "grok")]).unwrap();
            close(id);
        }
        carry(&old, &now, String::new());
        forget(&new);
        assert_eq!(last_of("grok", &session), None);
        for dir in [was, now] { std::fs::remove_dir_all(dir).unwrap(); }
    }

    /// mallee sent them, so every one of the person's messages is there, with what each got, transcript or none.
    #[test]
    fn every_turn_stands_under_its_own_prompt() {
        let step = |id: &str| Event::Step { id: id.into(), title: "read".into(), detail: String::new(), files: None, status: Status::Done };
        let mut h = Heard::default();
        h.take(step("a"));
        h.take(Event::Words("One.".into()));
        h.take(Event::Ended { failed: None });
        let asked = [(1, "And two?".to_string()), (2, "And three?".to_string())];
        let told = |h: &Heard, said: &[(usize, String)]| h.turns("One?".into(), "", None, &[], said).into_iter().map(|t| t.text).collect::<Vec<_>>();
        // said, and nothing of it yet: the steps before are not under it
        assert_eq!(told(&h, &asked[..1]), ["One?", "read", "One.", "And two?"]);
        // a turn of words alone, then one at work
        h.take(Event::Words("Two.".into()));
        h.take(Event::Ended { failed: None });
        h.take(step("c"));
        assert_eq!(told(&h, &asked), ["One?", "read", "One.", "And two?", "Two.", "And three?", "read"]);
    }

    #[test]
    fn fallback_history_keeps_a_refused_command_out_of_the_next_reply() {
        let mut h = Heard::default();
        h.take(Event::Step { id: "t".into(), title: "Ran".into(), detail: "pwd".into(), files: None, status: Status::Failed });
        h.take(Event::Ended { failed: None });
        h.take(Event::Words("Two.".into()));
        h.take(Event::Ended { failed: None });
        let told = h.turns("One?".into(), "Two.", None, &[(0, "t".into(), Some(false))], &[(1, "Two?".into())]);
        assert_eq!(told.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["One?", "You refused pwd", "Two?", "Two."]);
    }

    #[test]
    fn codex_terminal_follow_up_is_shown_once_without_the_private_opening() {
        use serde_json::json;
        let (pane, dir) = fresh().unwrap();
        std::fs::write(dir.join("wire"), "codex").unwrap();
        let user = |text| json!({"method":"item/started","params":{"item":{"type":"userMessage","content":[{"type":"text","text":text}]}}});
        let lines = [user("Private instructions. Count pears."),
            json!({"method":"item/agentMessage/delta","params":{"delta":"Two."}}),
            user("Count only ripe ones."),
            json!({"method":"turn/completed","params":{"turn":{"status":"completed"}}}),
            user("And plums?"), user("And plums?"), user("And figs?")];
        std::fs::write(dir.join("out.jsonl"), lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let mut h = Heard::default();
        assert!(h.hear(&pane));
        assert!(!h.hear(&pane));
        for said in [vec![], vec![(1, "And plums?".into())], vec![(1, "And figs?".into())]] {
            let shown = h.turns("Count pears.".into(), "Three.", None, &[], &said);
            assert_eq!(shown.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
                ["Count pears.", "Count only ripe ones.", "Two.", "And plums?", "And plums?", "And figs?", "Three."]);
        }
        let waiting = [(1, "And plums?".into()), (1, "More?".into())];
        let shown = h.turns("Count pears.".into(), "", None, &[], &waiting);
        assert_eq!(shown.last().unwrap().text, "More?");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn codex_keeps_messages_apart_and_their_deltas_together() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let codex = wire::of("codex").unwrap();
        let mut log = String::new();
        let mut h = Heard::default();
        let mut hear = |h: &mut Heard, lines: &[serde_json::Value]| {
            for line in lines { log += &format!("{line}\n"); }
            std::fs::write(dir.path().join("out.jsonl"), &log).unwrap();
            let (events, at) = codex.events(dir.path(), h.from);
            h.from = at;
            for event in events { h.take(event); }
        };
        let delta = |id, text| json!({"method":"item/agentMessage/delta","params":{"threadId":"t","itemId":id,"delta":text}});
        let end = |id, phase, text| json!({"method":"item/completed","params":{"threadId":"t",
            "item":{"type":"agentMessage","id":id,"phase":phase,"text":text}}});
        hear(&mut h, &[json!({"id":"open-1","result":{"thread":{"id":"t"}}}), delta("a", "May I run it on"),
            delta("a", "ce?"), end("a", "commentary", "May I run it once?")]);
        assert_eq!(h.writing, "May I run it once?");
        hear(&mut h, &[delta("b", "Appro"), delta("b", "val required."), end("b", "final_answer", "Approval required.")]);
        let expected = "May I run it once?\n\nApproval required.";
        assert_eq!(h.writing, expected);
        assert_eq!(codex.last_said(dir.path()), expected);
        hear(&mut h, &[json!({"method":"turn/completed","params":{"threadId":"t","turn":{"status":"completed"}}})]);
        let turns = h.turns("First".into(), "", None, &[], &[(1, "Next".into())]);
        assert_eq!(turns.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["First", expected, "Next"]);
    }

    #[test]
    fn claude_keeps_the_plan_before_its_question_and_after_no() {
        use serde_json::json;
        let (pane, dir) = fresh().unwrap();
        let claude = wire::at(&dir);
        let delta = |text: &str| json!({"type":"stream_event","event":{"delta":{"type":"text_delta","text":text}}});
        let plan = "## Plan\n\nCheck the cart.";
        let mut log = [
            delta("## Plan\n\n"), delta("Check the cart."),
            json!({"type":"assistant","message":{"content":[{"type":"text","text":plan}]}}),
            json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"p","name":"ExitPlanMode","input":{}}]}}),
            json!({"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","tool_use_id":"p","tool_name":"ExitPlanMode","input":{}}}),
        ].map(|l| format!("{l}\n")).concat();
        std::fs::write(dir.join("out.jsonl"), &log).unwrap();
        let mut h = Heard::default();
        assert!(h.hear(&pane));
        let request = claude.pending(&dir).unwrap();
        assert_eq!(request.asks.options, ["No"]);
        assert!(h.writing.is_empty() && claude.last_said(&dir).is_empty());
        let shown = talk(&h, &[], "Plan it.".into(), "", request.call.as_deref(), &[], &[]);
        assert_eq!(shown.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["Plan it.", plan]);
        for line in [
            json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"p","is_error":true}]},"tool_use_result":"User rejected tool use"}),
            delta("I stopped."), json!({"type":"result","result":"I stopped."}),
        ] { log += &format!("{line}\n"); }
        std::fs::write(dir.join("out.jsonl"), log).unwrap();
        assert!(h.hear(&pane));
        let reply = claude.last_said(&dir);
        let words = |said: &[(usize, String)]| talk(&h, &[], "Plan it.".into(), &reply, None, &[], said)
            .into_iter().filter(|t| t.kind == "said").map(|t| t.text).collect::<Vec<_>>();
        assert_eq!(words(&[]), [plan, "I stopped."]);
        assert_eq!(words(&[(1, "Next".into())]), [plan, "I stopped."]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn claude_keeps_a_table_before_a_task_update_once() {
        let table = "| Item | Price |\n| --- | --- |\n| Kiwi | $2 |";
        let mut h = Heard { final_only: true, ..Default::default() };
        h.take(Event::Words(table.into()));
        h.take(Event::Step { id: "t".into(), title: "TaskUpdate".into(), detail: String::new(), files: None, status: Status::Done });
        h.take(Event::Ended { failed: None });
        let words = |reply| h.turns(String::new(), reply, None, &[], &[])
            .into_iter().filter(|t| t.kind == "said").map(|t| t.text).collect::<Vec<_>>();
        assert_eq!(words("Use $2.00."), [table, "Use $2.00."]);
        assert_eq!(words(table), [table]);
    }

    #[test]
    fn fallback_history_keeps_words_around_tools() {
        let mut h = Heard::default();
        let step = |status| Event::Step { id: "a".into(), title: "Read".into(), detail: String::new(), files: None, status };
        h.take(Event::Words("Warning. ".into()));
        h.take(step(Status::Running));
        h.take(Event::Words("Do".into()));
        h.take(step(Status::Done));
        h.take(Event::Words("ne".into()));
        h.take(Event::Ended { failed: None });
        let history = |said: &[(usize, String)]| h.turns("First".into(), "Warning. Done", None, &[], said).into_iter().map(|t| t.text).collect::<Vec<_>>();
        assert_eq!(history(&[]), ["First", "Read", "Warning. Done"]);
        assert_eq!(history(&[(1, "Next".into())]), ["First", "Warning. ", "Read", "Done", "Next"]);
    }

    #[test]
    fn fallback_history_marks_a_cut() {
        let mut h = Heard::default();
        h.take(Event::Words("a".repeat(SHOWN * 4) + "梨"));
        h.take(Event::Ended { failed: None });
        let kept = &h.turns("First".into(), "", None, &[], &[(1, "Next".into())])[1].text;
        assert!(kept.starts_with('…') && kept.ends_with('梨') && kept.len() < SHOWN * 4);
    }

    #[test]
    fn a_reason_is_drawn_on_one_line() { assert_eq!(one_line_reason("one\\ntwo"), "one ⏎ two"); }

    #[test]
    fn each_threads_card_is_told_against_its_own_folder() {
        let asks = crate::types::Asks { prompt: Some("1".into()), text: "Allow it?".into(), ..Default::default() };
        let panes: Vec<_> = ["/shop", "/shop.till"].into_iter().map(|at| {
            let (id, dir) = fresh().unwrap();
            open(&id, &[("mallee_cwd", at)]).unwrap();
            (id, dir, at)
        }).collect();
        // switching between them and back again
        for i in [0, 1, 0] { assert_eq!(apart(&panes[i].0, &asks).own, panes[i].2); }
        panes.iter().for_each(|p| std::fs::remove_dir_all(&p.1).unwrap());
    }

    #[test]
    fn long_runs_of_spaces_are_drawn_as_marks() {
        let many = " ".repeat(200);
        assert_eq!(marked(&format!("  note:{many}in: /etc\n{many}why: no\n  a    b")), "  note: ‹200 spaces› in: /etc\n  ‹200 spaces›why: no\n  a    b");
    }

    #[test]
    fn a_literal_space_mark_stays_distinct_from_spaces() {
        assert_eq!(marked("  line ‹2 spaces›\n  line  "), "  line ‹‹2 spaces›\n  line ‹2 spaces›");
        assert_ne!(marked("path: /a ‹1 space›"), marked("path: /a "));
    }

    #[test]
    fn a_nonbreaking_space_at_the_end_of_a_path_is_visible() {
        assert_eq!(marked("path: /a\u{a0}"), "path: /a ‹U+00A0›");
    }

    #[test]
    fn the_card_marks_trailing_spaces_in_edits_paths_and_commands() {
        assert_eq!(marked("old:\n  line\nnew:\n  line  \npath: /work/report "), "old:\n  line\nnew:\n  line ‹2 spaces›\npath: /work/report ‹1 space›");
        assert_eq!(marked("   \n\nend\t "), "  ‹3 spaces›\n\nend ‹1 tab› ‹1 space›");
        let mut q = wire::Request { command: Some("echo a  \necho b ".into()), ..Default::default() };
        q.asks.text = "Allow it? Ran echo a  \necho b ".into();
        assert_eq!(marked(&split(&q).unwrap().0), "echo a ‹2 spaces›\necho b ‹1 space›");
    }

    #[test]
    fn what_it_does_is_gathered() {
        let step = |id: &str, title: &str, status| Event::Step { id: id.into(), title: title.into(), detail: String::new(), files: None, status };
        let mut h = Heard::default();
        for e in [Event::Words("one".into()), step("a", "Read x", Status::Running), Event::Words("two".into())] { h.take(e); }
        assert_eq!((h.writing.as_str(), h.doing.as_str()), ("two", "Read x"));
        h.take(step("a", "", Status::Done));
        h.take(Event::Ended { failed: Some("limit".into()) });
        assert_eq!((h.writing.as_str(), h.doing.as_str(), h.failed.as_deref()), ("", "", Some("limit")));
    }

    #[test]
    fn pictures_handles_quoted_paths_spaces_and_20mb_limit() {
        let top = tempfile::tempdir().unwrap();
        let dir = top.path().join("my shots");
        std::fs::create_dir(&dir).unwrap();
        let (a, b, c, d, big, too_big) = (
            dir.join("a.png"), dir.join("b.jpg"), top.path().join("c.png"), dir.join("d.webp"),
            top.path().join("11mb.png"), top.path().join("21mb.png"),
        );
        for p in [&a, &b, &c, &d] { std::fs::write(p, "img").unwrap(); }
        std::fs::write(&big, vec![0u8; 11 << 20]).unwrap();
        std::fs::write(&too_big, vec![0u8; 21 << 20]).unwrap();
        let esc = d.to_string_lossy().replace(' ', "\\ ");
        let words = format!("'{}' look '{}' \"{}\" {} {} {}", c.display(), a.display(), b.display(), esc, big.display(), too_big.display());
        let got = pictures(&words);
        assert_eq!(got.len(), 5, "should include all 4 quoted/escaped paths + 11MB, excluding 21MB");
        assert_eq!(got[0].mime, "image/png");
        assert_eq!(got[1].mime, "image/png");
        assert_eq!(got[2].mime, "image/jpeg");
        assert_eq!(got[3].mime, "image/webp");
        assert_eq!(got[4].mime, "image/png");
    }
}
