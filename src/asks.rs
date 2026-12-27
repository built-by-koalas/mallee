//! What an agent's screen asks, and the keys that answer it, are mallee-driver's, pressed on the pane
//! through mallee-mux; mallee adds claude's own question as its transcript has it, found by the session
//! its hooks label the pane with.

pub use mallee_driver::asks::{unread, visible};
mod codex;
pub(crate) mod leave;
pub use codex::takes_note;
use mallee_driver::Asks;
use serde_json::{Value, json};
use std::time::Duration;

/// grok's letter opens a field we cannot identify, except on its plan.
pub fn terminal_write_in(a: &Asks, agent: &str) -> bool {
    agent == "grok" && !a.own.is_empty() && (a.numbered || a.own != "s" || a.text != mallee_driver::asks::GROK_PLAN)
}

pub fn own_key(a: &Asks, agent: &str) -> Option<String> {
    if terminal_write_in(a, agent) { return None; }
    mallee_driver::asks::own_key(a, agent)
}

/// The same question and one-based option numbers serve threads and subs.
pub fn describe(a: &Asks, agent: &str) -> Value {
    let tabs: Vec<_> = a.tabs.iter().filter(|_| !a.ambiguous_tab).map(|(name, done)| json!({"name": name, "done": done})).collect();
    let own = own_key(a, agent);
    json!({"prompt": a.prompt, "text": a.text, "options": a.options, "notes": a.notes, "selected": a.selected,
        "multi": !a.ticked.is_empty(), "ticked": a.ticked, "tabs": tabs, "tab": a.tab,
        "custom": own.is_some(), "write_in": own.and_then(|k| k.parse::<usize>().ok())})
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Choices(Vec<u64>),
    Words(String),
    Note(u64, String),
}

impl Reply {
    pub fn read(params: &Value, current: &Value) -> Result<Self, String> {
        if let Some(asked) = params.get("question") && !unchanged(asked, current) {
            return Err("The question changed. Check the new choices before answering.".into());
        }
        match (params.get("n"), params.get("text")) {
            (Some(n), None) => Ok(Self::Choices(serde_json::from_value(n.clone()).map_err(|_| "Invalid choice numbers")?)),
            (None, Some(Value::String(t))) if !t.trim().is_empty() => Ok(Self::Words(t.clone())),
            _ => Err("Choose an option or enter a reply".into()),
        }
    }

    /// CLI replies can still name an option. Extra words are never implicit permission.
    pub fn cli(words: &str, a: &Asks) -> Result<Self, String> {
        let words = words.trim();
        if words.is_empty() { return Err("Missing answer".into()); }
        if let Ok(ns) = words.split([' ', ',']).filter(|w| !w.is_empty()).map(str::parse).collect::<Result<Vec<u64>, _>>() {
            return Ok(Self::Choices(ns));
        }
        if let Some(i) = a.options.iter().position(|o| words.eq_ignore_ascii_case(o)) {
            return Ok(Self::Choices(vec![i as u64 + 1]));
        }
        Ok(Self::Words(words.to_owned()))
    }
}

/// Whether the question a client echoes is the one asked now. A moving cursor or different ticks don't change it.
pub(crate) fn unchanged(asked: &Value, current: &Value) -> bool {
    ["request", "prompt", "text", "options", "notes", "multi", "tab", "tabs"].iter().all(|&k| asked[k] == current[k])
        // approved by the command it was shown with (an older phone was shown none)
        && (asked["whole"] != true || ["command", "cwd"].iter().all(|&k| asked.get(k).is_none_or(|was| *was == current[k])))
}

/// The UI sends the final selection. The pane takes toggles, including unchecking defaults.
pub(crate) fn changes(a: &Asks, ns: &[u64]) -> Result<Vec<u64>, String> {
    if ns.is_empty() || (a.ticked.is_empty() && ns.len() != 1)
        || ns.iter().enumerate().any(|(i, &n)| n == 0 || n > a.options.len() as u64 || ns[..i].contains(&n)) {
        return Err("Select valid options before answering".into());
    }
    if a.ticked.is_empty() { return Ok(ns.to_vec()); }
    Ok((1..=a.options.len() as u64).filter(|n| ns.contains(n) != a.ticked.get(*n as usize - 1).copied().unwrap_or(false)).collect())
}

/// Ticks, completion marks and the highlighted row can move while answering the same question.
pub fn same(a: &Asks, b: &Asks) -> bool {
    a.prompt == b.prompt && (a.conv == b.conv || a.conv.is_empty() || b.conv.is_empty()) && same_content(a, b)
}

/// The conversation a pane's agent has now, as its hook, its process or mallee's label says.
fn conversation(pane: &str, agent: &str) -> String {
    let hook = crate::mux::tagged(pane, "session");
    if !hook.is_empty() { return hook; }
    // (a process of another machine is nobody here)
    if !mallee_mux::at::At::now().is_here() { return crate::mux::last_conv(pane, agent); }
    crate::mux::pid(pane).map_or_else(String::new, |pid| crate::koala::identity(pane, agent, pid))
}

/// Whether two texts off a screen are one, a line broken elsewhere in another width: at a space or inside a word.
/// Any other space counts: `rm -rf / tmp` is not `rm -rf /tmp`.
// ponytail: a screen shows no difference between a line that was wrapped and one the command broke itself
fn rewrapped(a: &str, b: &str) -> bool {
    let whole = |s: &str| s.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
    let (a, b) = (whole(a), whole(b));
    let (mut a, mut b) = (a.as_str(), b.as_str());
    loop {
        match (a.chars().next(), b.chars().next()) {
            (None, None) => return true,
            (Some(x), Some(y)) if x == y => (a, b) = (&a[x.len_utf8()..], &b[y.len_utf8()..]),
            (Some('\n'), _) => (a, b) = (&a[1..], b.trim_start_matches(' ')),
            (_, Some('\n')) => (a, b) = (a.trim_start_matches(' '), &b[1..]),
            _ => return false,
        }
    }
}

/// An option and what stands under it: where one is too long for its line, the rest of its words.
fn offered(a: &Asks, i: usize) -> String {
    let at = |list: &[String]| list.get(i).cloned().unwrap_or_default();
    format!("{}\n{}", at(&a.options), at(&a.notes))
}

/// For displaying delivery errors across a redraw only. Input always requires the prompt identity.
pub fn same_content(a: &Asks, b: &Asks) -> bool {
    rewrapped(&a.text, &b.text) && rewrapped(&a.drawn, &b.drawn)
        && a.options.len() == b.options.len() && (0..a.options.len().max(a.notes.len()).max(b.notes.len())).all(|i| rewrapped(&offered(a, i), &offered(b, i)))
        && a.numbered == b.numbered && a.keys == b.keys && a.own == b.own && a.across == b.across
        && a.tab == b.tab && a.ambiguous_tab == b.ambiguous_tab && a.ticked.is_empty() == b.ticked.is_empty()
        && a.tabs.iter().map(|t| &t.0).eq(b.tabs.iter().map(|t| &t.0))
}

pub fn quick_choice(a: &Asks, agent: &str, n: u64) -> bool {
    (1..=9).contains(&a.options.len()) && (1..=a.options.len() as u64).contains(&n)
        && a.ticked.is_empty() && a.tabs.is_empty() && own_key(a, agent) != Some(n.to_string()) && !crate::plan::claudes(agent, a)
}

// A permission hook identifies the same prompt through cosmetic redraws.
pub(crate) fn permission(pane: &str) -> Option<String> {
    use crate::mux;
    if mux::tagged(pane, "state") == "asks" {
        let request = mux::tagged(pane, "permission");
        if !request.is_empty() { return Some(request); }
    }
    None
}

/// Claude can delay its transcript until after the answer. Keep only a fingerprint,
/// bound to the permission hook's live request. This observer never answers Claude.
pub fn observe_claude() {
    use std::io::Read;
    let Ok(pane) = std::env::var("TMUX_PANE") else { return };
    if !pane.starts_with('%') || crate::mux::tagged(&pane, "agent") != "claude" { return; }
    let mut data = Vec::new();
    let _ = std::io::stdin().lock().take((1 << 20) + 1).read_to_end(&mut data);
    let event = (data.len() <= 1 << 20).then(|| serde_json::from_slice::<Value>(&data).ok()).flatten();
    let proof = event.as_ref().and_then(|event| {
        let subject = claude_subject(event)?;
        // Claude runs the state hook concurrently. An absent stamp cannot identify an answer.
        let request = (0..10).find_map(|i| {
            if i > 0 { std::thread::sleep(Duration::from_millis(25)); }
            permission(&pane)
        })?;
        Some(digest(json!([request, event["session_id"], event["cwd"], subject]).to_string()))
    });
    crate::mux::tag(&pane, "review", proof.as_deref().unwrap_or("-"));
}

fn claude_subject(event: &Value) -> Option<Value> {
    if event["hook_event_name"] != "PermissionRequest" || event.get("agent_id").is_some() { return None; }
    let input = &event["tool_input"];
    match event["tool_name"].as_str()? {
        "Write" | "Edit" => {
            let path = input["file_path"].as_str()?;
            let allowed: &[&str] = if event["tool_name"] == "Write" { &["file_path", "content"] }
                else { &["file_path", "old_string", "new_string", "replace_all"] };
            if !input.as_object()?.keys().all(|k| allowed.contains(&k.as_str())) { return None; }
            Some(json!([event["tool_name"], path]))
        }
        "AskUserQuestion" => {
            let [q] = input["questions"].as_array()?.as_slice() else { return None };
            let options = q["options"].as_array()?.iter().map(|o| o["label"].as_str()).collect::<Option<Vec<_>>>()?;
            Some(json!([q["question"].as_str()?, options, q["multiSelect"].as_bool()?]))
        }
        _ => None,
    }
}

fn observed(pane: &str, folder: &str, subject: Value) -> bool {
    let Some(request) = permission(pane) else { return false };
    let session = crate::mux::tagged(pane, "session");
    !session.is_empty() && crate::mux::tagged(pane, "review") == digest(json!([request, session, folder, subject]).to_string())
}

pub(crate) fn observed_question(pane: &str, folder: &str, a: &Asks) -> bool {
    if manual_only(a) || !a.tabs.is_empty() || crate::plan::wants_yes("claude", a) { return false; }
    let mut options = a.options.as_slice();
    if options.last().is_some_and(|o| o == "Type something else") { options = &options[..options.len()-1]; }
    !options.is_empty() && observed(pane, folder, json!([a.text, options, !a.ticked.is_empty()]))
}

#[test]
fn delayed_claude_requests_only_identify_the_exact_tool_and_choices() {
    let mut event = json!({"hook_event_name":"PermissionRequest", "tool_name":"AskUserQuestion",
        "tool_input":{"questions":[{"question":"Fruit?", "multiSelect":false, "options":[{"label":"Pear"},{"label":"Plum"}]}]}});
    assert_eq!(claude_subject(&event), Some(json!(["Fruit?", ["Pear","Plum"], false])));
    event["tool_name"] = json!("ExitPlanMode");
    assert_eq!(claude_subject(&event), None);
    event["tool_name"] = json!("Write");
    event["tool_input"] = json!({"file_path":"/a/b", "content":"hi"});
    assert_eq!(claude_subject(&event), Some(json!(["Write","/a/b"])));
    event["tool_input"]["extra"] = json!("other");
    assert_eq!(claude_subject(&event), None);
    event["tool_input"] = json!({"file_path":"/a/b", "content":"hi"});
    event["agent_id"] = json!("helper");
    assert_eq!(claude_subject(&event), None);
}

/// Whether the agent itself says which question `a` is, by its hook or the call in its transcript, not only its screen.
pub(crate) fn named(pane: &str, agent: &str, a: &Asks) -> bool {
    permission(pane).is_some() || appearance(pane, agent, a).is_some_and(|now| now.called)
}

/// The hook survives cursor redraws. Without one, only the next expected redraw can advance the counter.
#[derive(Debug, PartialEq)]
struct Appearance {
    owner: String,
    generation: Option<u64>,
    /// the owner says by itself which question it is (the call its transcript waits on, or that it comes before its
    /// task): enough without a counter, and each answered once
    called: bool,
    /// it is the same however often it is drawn: only its answers, counted, tell it from the next in the same words
    still: bool,
}

impl Appearance {
    /// What it is about says which question it is. An agy's of which nobody knows that is as on a tmux that doesn't count:
    /// answered here, where the person sees it, and offered to nobody else. By its redraws it would be another every 2 seconds.
    fn about(self, agent: &str, about: Option<String>) -> Self {
        match about {
            Some(about) => Self { owner: format!("{}:{about}", self.owner), generation: None, called: true, still: true },
            None if agent == "agy" => Self { generation: None, still: true, ..self },
            None => self,
        }
    }

    fn nonce(&self) -> String {
        format!("{}:{:?}", self.owner, self.generation)
    }

    fn accepts(&self, next: &Self, redraw: bool) -> bool {
        self == next || (redraw && self.owner == next.owner
            && self.generation.is_some_and(|n| n.checked_add(1).is_some_and(|n| Some(n) == next.generation)))
    }
}

/// agy draws its box anew every 2 seconds: what it is about says which question it is, not how often it was drawn.
/// Whether it may be answered from here is another matter (`unread`).
fn appearance(pane: &str, agent: &str, a: &Asks) -> Option<Appearance> {
    let now = steady(redraws(pane)?, a);
    // Claude redraws its startup menu several times while moving the selection.
    let about = if agent == "claude" && claude_folder(a, &crate::mux::cwd(pane))
        && crate::mux::tagged(pane, "machine").is_empty() { Some("folder at startup".into()) }
        else if before_its_task(pane, agent, a) { Some("before its task".into()) }
        else if agent == "agy" { leave::called(pane, a) } else { None };
    Some(now.about(agent, about))
}

/// Only Claude's complete startup card for this exact directory, never a tool request.
pub(crate) fn claude_folder(a: &Asks, folder: &str) -> bool {
    if a.numbered || !a.ticked.is_empty() || !a.tabs.is_empty() || manual_only(a)
        || !std::path::Path::new(folder).is_absolute() || visible(folder) != folder || folder.contains(['\n', '\t']) {
        return false;
    }
    let mut body = a.drawn.lines().filter(|line| !line.is_empty());
    if body.next() != Some(a.text.as_str()) { return false; }
    let matches = |shown: &str, path: &str| shown == path || shown == crate::open::tilde(path);
    let Some(path) = body.next() else { return false };
    match a.text.as_str() {
        "Trust this folder?" if a.options == ["No, exit", "Yes, I trust this folder"] && matches(path, folder) => {}
        "Trust this repository?" if a.options == ["No, exit", "Yes, I trust this repository"] => {
            let dir = std::path::Path::new(folder);
            let Ok(repo) = mallee_branches::Repo::open(dir) else { return false };
            let Some(root) = repo.root.to_str() else { return false };
            if visible(root) != root || root.contains(['\n', '\t']) || !matches(path, root) { return false; }
            if root != folder && (!body.next().and_then(|l| l.strip_prefix("Opened from ")).is_some_and(|p| matches(p, folder))
                || !repo.worktrees().is_ok_and(|trees| trees.iter().any(|w| w.path == dir))) { return false; }
        }
        _ => return false,
    }
    body.next() == Some("Files here can run code without asking. Learn more") && body.next().is_none()
}

#[test]
fn repository_trust_requires_the_actual_root_and_worktree() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("repo");
    let wt = base.join("review");
    let git = |args: &[&str]| assert!(std::process::Command::new("git").current_dir(&base).args(args).status().unwrap().success());
    git(&["init","-q","repo"]);
    git(&["-C","repo","-c","user.name=t","-c","user.email=t@example.invalid","-c","commit.gpgsign=false","commit","-q","--allow-empty","-m","base"]);
    git(&["-C","repo","worktree","add","-q","../review"]);
    let screen = format!("──────────────\n Trust this repository?\n {}\n Opened from {}\n Files here can run code without asking. Learn more\n ❯ No, exit\n   Yes, I trust this repository\n enter to confirm · esc to cancel\n", root.display(), wt.display());
    let valid = |s: &str| on_screen("claude", s).is_some_and(|a| claude_folder(&a, wt.to_str().unwrap()));
    assert!(valid(&screen));
    assert!(!valid(&screen.replace("/repo", "/other")));
    assert!(!valid(&screen.replace("/review", "/other")));
    assert!(!valid(&screen.replace("Learn more", "Changed")));
}

#[test]
fn trust_is_bound_to_the_folder_and_full_warning() {
    let screen = "──────────────────\n Trust this folder?\n\n /tmp/my project\n\n Files here can run code without asking. Learn more\n\n ❯ No, exit\n   Yes, I trust this folder\n\n enter to confirm · esc to cancel\n";
    let a = on_screen("claude", screen).unwrap();
    assert!(claude_folder(&a, "/tmp/my project"), "{a:?}");
    assert!(!claude_folder(&a, "/tmp/my"));
    let changed = on_screen("claude", &screen.replace("Learn more", "and other actions")).unwrap();
    assert!(!claude_folder(&changed, "/tmp/my project"));
}

/// Whether a sub asks this before it was ever told anything: mallee still holds its first task. Only whether to trust
/// its folder: that names the folder, and is asked once by an agent as it starts.
fn before_its_task(pane: &str, agent: &str, a: &Asks) -> bool {
    use crate::mux::tagged;
    // (on another machine nothing here says when its agent was started again)
    trusts_a_folder(agent, a) && permission(pane).is_none()
        && !tagged(pane, "pending").is_empty() && tagged(pane, "sent").is_empty() && tagged(pane, "machine").is_empty()
}

/// In the words of each agent's own question, however they wrap. An approval of a command that holds them is none.
fn trusts_a_folder(agent: &str, a: &Asks) -> bool {
    let said = squeezed(&a.text);
    !mallee_driver::asks::approval(agent, a) && ["Do you trust the contents of this project?", "Do you trust the contents of this directory?", "Trust this folder?",
        "Is this a project you trust?", "Is this a project you created or one you trust?"].iter().any(|q| said.contains(&squeezed(q)))
}

/// How often this question was answered from here, where what it is about says which it is: once more in the same words,
/// about the same, is another question.
// ponytail: known gap: answered in its own terminal nobody counts it, so the same call asking once more in the same words
// still takes the id it was read with before. It allows what was read, for the very call it was read of
fn answered(pane: &str, id: &str) -> usize {
    crate::mux::tagged(pane, "answered").split_whitespace().filter(|was| id.starts_with(*was)).count()
}

/// The id of `a` as it stands on the pane, and how often it was answered before.
fn standing_id(pane: &str, agent: &str, a: &Asks, now: &Appearance) -> (String, usize) {
    let id = prompt_id(a, agent, &now.nonce());
    let before = if now.still { answered(pane, &id) } else { 0 };
    match before {
        0 => (id, 0),
        n => (prompt_id(a, agent, &format!("{}:{n}", now.nonce())), n),
    }
}

/// Whether grok's review has its prompt in hand, where a letter is a letter: no other question, nor its keys.
fn takes_words(now: Option<&Asks>) -> bool {
    now.is_some_and(|a| a.text == mallee_driver::asks::GROK_PLAN && a.own.is_empty())
}

/// grok draws its review of a plan anew many times a second: its pane, agent and words are what it is.
/// That it is of the plan that was seen, plan::deliver checks; another machine is not offered it (pane_prompt).
fn steady(now: Appearance, a: &Asks) -> Appearance {
    if a.text == mallee_driver::asks::GROK_PLAN { Appearance { generation: None, ..now } } else { now }
}

fn redraws(pane: &str) -> Option<Appearance> {
    use crate::mux;
    if mux::under() != mallee_mux::Mux::Tmux {
        let request = mux::tagged(pane, "permission");
        return (!request.is_empty() && mux::tagged(pane, "state") == "asks")
            .then(|| Appearance { owner: format!("{pane}:{request}"), generation: None, called: false, still: false });
    }
    // (not mallee's own label of its conversation: that can come while it asks, and the question is the same one. After /clear
    // the hook's session and request, an agy's call or the redraws tell the next one from it)
    let stamp = crate::tmux::run(&["display", "-p", "-t", pane, concat!(
        "#{pid}:#{pane_id}:#{pane_pid}:", crate::terminal::foreground!(), ":#{@mallee_agent}:#{@mallee_session}:",
        "#{@mallee_parent}:#{@mallee_machine}:#{@mallee_since}:#{@mallee_worktree}:",
        "#{@mallee_stream}:#{pane_current_path}\t#{@mallee_state}\t#{@mallee_permission}\t#{pane_output_generation}"
    )]).ok()?;
    let mut fields = stamp.trim_end_matches(['\r', '\n']).rsplitn(4, '\t');
    let (generation, request, state, owner) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?);
    if state == "asks" && !request.is_empty() {
        Some(Appearance { owner: format!("{owner}:{request}"), generation: None, called: false, still: false })
    } else {
        // A tmux without pane_output_generation (Ubuntu's 3.4) leaves only the pane and its agent:
        // enough to answer here, where the person sees the screen, as before. pane_prompt refuses it.
        Some(Appearance { owner: owner.into(), generation: generation.parse().ok(), called: false, still: false })
    }
}

/// Said once a key has gone (`Prompt::changed`): before that, `sub::CHANGED` says that nothing did.
const CHANGED: &str = "The question or agent changed. Check Terminal before answering.";
pub const ANSWERED: &str = "Finish it in its own terminal if this stays: the agent hasn't taken your answer yet.";

/// This process, among all that press keys for a person, on other machines as well.
fn me() -> &'static str {
    static ME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ME.get_or_init(|| getrandom::u64().map_or_else(|_| format!("p{}", std::process::id()), |id| format!("{id:016x}")))
}

/// A mark that no other key has: whose it is, and which of its.
fn own_mark() -> String {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!("{}.{}", me(), LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

/// Kept on a pane (`moved_on`) as a key goes that can move its question on, and left there when the question is gone: whose
/// key it was, and for which words. Who sees the question go finds there whether another answered it.
pub fn mark(a: &Asks) -> String { format!("{} {}", own_mark(), words(a)) }

pub(crate) fn moves_on(pane: &str, a: &Asks) { crate::mux::tag(pane, "moved_on", &mark(a)); }

/// This mallee is the window in the terminal: what is answered in it was answered there.
pub static IN_TERMINAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// As `moves_on`, for an answer to the question of this id: with it, and whether it was given in the terminal.
pub(crate) fn answers(pane: &str, a: &Asks, id: &str) -> String {
    let from = if IN_TERMINAL.load(std::sync::atomic::Ordering::Relaxed) { "terminal" } else { "elsewhere" };
    let mark = format!("{} {from} {id}", mark(a));
    crate::mux::tag(pane, "moved_on", &mark);
    mark
}

/// Unlike moved_on, this is written only after a successful send. A raw terminal key has no known author.
pub(crate) fn confirmed(pane: &str, prompt: Option<&str>, who: crate::halt::Who) {
    use crate::halt::Who;
    let Some(id) = prompt.filter(|id| !id.is_empty()) else { return };
    let author = match who {
        Who::Itself => "manager",
        Who::Person(_) if IN_TERMINAL.load(std::sync::atomic::Ordering::Relaxed) => "person",
        _ => return,
    };
    crate::mux::tag(pane, "answered_by", &format!("{author} {id}"));
}

/// The answer that left `mine` was refused: what stood there `before` is so again, who was quicker, unless another came since.
pub(crate) fn refused(pane: &str, mine: &str, before: &str) {
    if crate::mux::tagged(pane, "moved_on") != mine { return; }
    if before.is_empty() { crate::mux::untag(pane, "moved_on"); } else { crate::mux::tag(pane, "moved_on", before); }
}

/// The question that a mark's key answered, by its request, and where. None: that key was no answer.
pub(crate) fn answered_from(mark: &str) -> Option<Value> {
    let [_, _, from, id] = mark.splitn(4, ' ').collect::<Vec<_>>()[..] else { return None };
    Some(json!({"request": id, "where": from}))
}

pub fn by_another(mark: &str) -> bool { mark.split_once('.').is_some_and(|(who, _)| who != me()) }

pub fn marks(mark: &str, a: &Asks) -> bool { mark.split(' ').nth(1).is_some_and(|of| of == words(a)) }

fn digest(s: String) -> String {
    use sha2::{Digest, Sha256};
    crate::hex(&Sha256::digest(s))
}

/// A question's words and choices, as far as `same_content` looks at them, without what only the transcript adds.
fn words(a: &Asks) -> String {
    let (options, tabs): (Vec<_>, Vec<_>) = (a.options.iter().map(|o| squeezed(o)).collect(), a.tabs.iter().map(|t| &t.0).collect());
    digest(json!([squeezed(&a.text), options, a.numbered, a.keys, a.own, a.across, a.tab, tabs, a.ticked.is_empty()]).to_string())
}

/// Which question a pane was answered at: who names it, "-" where nobody does, and its content as far as `same_content`
/// looks at it, without what only the transcript adds: its words and choices, and apart from them what its box draws.
fn answered_at(pane: &str, agent: &str, a: &Asks) -> String {
    // an agy's by its call (@), the last one in its transcript: once that is another, the one before is over
    let name = permission(pane).map(digest).or_else(|| if agent == "agy" { leave::called(pane, a).map(|call| format!("@{}", digest(call))) } else { None });
    // an edit taller than its window by its change ("!", with nothing after it where that isn't known): its box says nothing
    let drawn = if leave::tall_edit(agent, a) { format!("!{}", leave::change(pane, a).and_then(|c| Some(c["id"].as_str()?.to_owned())).unwrap_or_default()) } else { digest(squeezed(&a.drawn)) };
    format!("{} {} {drawn}", name.unwrap_or("-".into()), words(a))
}

/// Whether what is asked now may be what the pane was answered at: the same words under the same name, or under any other
/// where its box is the same too. Two of claude's helpers can ask at once, and the second one's hook comes while the first
/// one's box still stands: its name says nothing of whether that was answered. Only an agy's next call does.
// ponytail: the same command asked again before anyone saw a second without its box is held too, for its own terminal; but for
// claude's, once the call it was answered for has its result (`stands`)
fn still_answered(was: &str, now: &str) -> bool {
    let (was, now): (Vec<_>, Vec<_>) = (was.split(' ').collect(), now.split(' ').collect());
    let (&[of, words, drawn, ..], &[by, same, again, ..]) = (&was[..], &now[..]) else { return false };
    let unsure = |one: &str, other: &str| one == "!" && other.starts_with('!');
    let alike = drawn == again || unsure(drawn, again) || unsure(again, drawn);
    words == same && (of == by && of != "-" || alike && !(of.starts_with('@') && by.starts_with('@')))
}

/// `still_answered` for a question on this pane, unless claude's transcript says that the one before is over.
fn stands(pane: &str, agent: &str, was: &str, a: &Asks) -> bool { still_answered(was, &answered_at(pane, agent, a)) && !leave::over(was) }

/// Nothing typed lies unread, or it can't be seen from here.
fn all_read(pane: &str) -> bool { crate::tmux::unread(pane).is_none_or(|n| n == 0) }

/// Whether this question has an answer that its agent hasn't shown to have taken: its next question would take a second
/// one. However long that is: then it is finished in its own terminal. Asked under the pane's input lock.
fn waits_for_agent(pane: &str, agent: &str, a: &Asks) -> bool {
    !crate::mux::tagged(pane, "tried").is_empty() && (!all_read(pane) || held(pane, agent, a))
}

/// Whether an answer from here would be refused for that, told with the question before anyone presses.
pub(crate) fn held(pane: &str, agent: &str, a: &Asks) -> bool {
    let was = crate::mux::tagged(pane, "tried");
    !was.is_empty() && stands(pane, agent, &was, a)
}

/// Whoever reads a pane tells when the question it was answered at is gone: another or none on its screen, at each look
/// for a second and more, for an agent clears its screen before it draws the same one again.
fn seen_gone(pane: &str, agent: &str, screen: &str, now: Option<&Asks>) {
    use std::{collections::HashMap, sync::Mutex, time::Instant};
    static GONE: Mutex<Option<HashMap<String, (String, Instant)>>> = Mutex::new(None);
    if pane.is_empty() || screen.trim().is_empty() { return; }
    let was = crate::mux::tagged(pane, "tried");
    let there = !was.is_empty() && now.is_some_and(|a| stands(pane, agent, &was, a));
    {
        let mut gone = GONE.lock().unwrap_or_else(|e| e.into_inner());
        let gone = gone.get_or_insert_default();
        if was.is_empty() || there { gone.remove(pane); return; }
        let (mark, since) = gone.entry(pane.into()).or_insert_with(|| (was.clone(), Instant::now()));
        if *mark != was { (*mark, *since) = (was.clone(), Instant::now()); }
        if since.elapsed() < Duration::from_secs(1) { return; }
    }
    forget(pane, agent, &was);
}

/// Whether the question that `was` marks stands on this screen, or may: a blank one is being drawn.
fn shows(pane: &str, agent: &str, was: &str, screen: &str) -> bool {
    screen.trim().is_empty() || parse(pane, agent, screen).is_some_and(|a| stands(pane, agent, was, &a))
}

/// The question the pane was answered at is gone, by one more look. Never the mark of an answer since; and while someone
/// answers it is left, for the next look.
fn forget(pane: &str, agent: &str, was: &str) {
    let Ok(_input) = crate::mux::input_known(pane) else { return };
    if all_read(pane) && crate::mux::tagged(pane, "tried") == was && !shows(pane, agent, was, &crate::mux::capture(pane)) { crate::mux::untag(pane, "tried"); }
}

/// Under the pane's input lock, before a key that only goes to another tab: not from a box that has its answer. Another there
/// shows that the one answered before was taken, and it can be come back to at once.
pub(crate) fn leaves(pane: &str, agent: &str, a: &Asks) -> Result<(), String> {
    if waits_for_agent(pane, agent, a) { return Err(ANSWERED.into()); }
    crate::mux::untag(pane, "tried");
    moves_on(pane, a);
    Ok(())
}

/// Whether the last answer from here was seen taken: `look_gone` or a later reader took its mark off. Keys that went are no
/// proof, and a terminal that doesn't answer isn't either.
pub(crate) fn taken(pane: &str) -> bool { crate::mux::try_tagged(pane, "tried").is_ok_and(|t| t.is_empty()) }

/// Whoever answered a question looks whether it is gone: there may be no other reader. (An agy's next call tells it.) Without
/// the pane's lock: the next question can stand there already, and is answered meanwhile.
fn look_gone(pane: &str, agent: &str, was: &str) {
    if was.is_empty() || was.starts_with('@') { return; }
    let screen = || crate::mux::capture(pane);
    let there = |screen: &str| shows(pane, agent, was, screen);
    if there(&screen()) { return; }
    std::thread::sleep(Duration::from_millis(500));
    // (and at each look for half a second more)
    if !there(&crate::session::settled(screen, there)) { forget(pane, agent, was); }
}

/// Not another conversation than the one it was shown in: after /clear the same words can be asked again, and with no hook and
/// a tmux that doesn't count redraws the id is the same. One that nobody could name when it was shown may have a name by now.
// ponytail: known gap: a codex without hooks says nothing itself, so there it is told only once mallee's label has followed; an
// opencode without mallee's plugin has no label either
fn in_its_conversation(pane: &str, agent: &str, a: &Asks, now: &Appearance) -> bool {
    now.called || a.conv.is_empty() || a.conv == conversation(pane, agent)
}

struct Prompt<'a> {
    pane: &'a str,
    agent: String,
    asks: Asks,
    stamp: std::cell::RefCell<Appearance>,
    /// its id was marked as used
    told: std::cell::Cell<bool>,
    /// a key went that can answer it: kept on the pane, for whoever answers next
    answers: std::cell::Cell<bool>,
    /// any key went, also one that only moves the mark
    went: std::cell::Cell<bool>,
    /// what `tried` will say of an edit taller than its window: its transcripts are read before the last look, never after
    tall: Option<String>,
    /// claude's calls that wait for a result, as read first and before the last look (`reads`): reading them can take long
    open: [std::cell::RefCell<Option<leave::Open>>; 2],
}

impl<'a> Prompt<'a> {
    /// Before any key: answered on the other side meanwhile, its words say that nothing was sent.
    fn new(pane: &'a str, agent: &str, expected: &Asks) -> Result<Self, String> {
        let id = expected.prompt.as_ref().ok_or("Cannot verify this question. Answer it in Terminal.")?;
        let stamp = appearance(pane, agent, expected).filter(|s| &standing_id(pane, agent, expected, s).0 == id).ok_or(crate::sub::CHANGED)?;
        if !in_its_conversation(pane, agent, expected, &stamp) { return Err(crate::sub::CHANGED.into()); }
        let open = leave::open(pane, agent);
        Ok(Self { pane, agent: agent.into(), asks: expected.clone(), stamp: std::cell::RefCell::new(stamp), told: Default::default(), answers: Default::default(), went: Default::default(), tall: leave::tall_edit(agent, expected).then(|| answered_at(pane, agent, expected)),
            open: [open.clone(), open].map(std::cell::RefCell::new) })
    }

    /// The open calls anew, before a look at the question that a key can follow: never between the two, where it can be answered
    /// in its own terminal and the next one be drawn.
    fn reads(&self) { if !self.answers.get() { *self.open[1].borrow_mut() = leave::open(self.pane, &self.agent); } }

    /// Why it isn't answered, or not to its end: whoever chose is told that nothing was sent wherever that is known.
    fn changed(&self) -> &'static str { if self.went.get() { CHANGED } else { crate::sub::CHANGED } }

    /// From here on nobody else answers it. Kept before the key goes, were this ended in between.
    fn goes(&self) {
        match &self.asks.prompt { Some(id) => { answers(self.pane, &self.asks, id); } None => moves_on(self.pane, &self.asks) }
        if !self.answers.replace(true) {
            let at = self.tall.clone().unwrap_or_else(|| answered_at(self.pane, &self.agent, &self.asks));
            let calls = leave::answered(&self.asks, self.open[0].borrow().clone(), self.open[1].borrow().clone()).map_or(String::new(), |c| format!(" {c}"));
            crate::mux::tag(self.pane, "tried", &format!("{at} {}{calls}", own_mark()));
        }
    }

    /// As `keys`, for one that can answer it: not a tick, nor what only opens a field or moves the mark.
    fn answer(&self, keys: &[&str], redraw: bool) -> Result<(), String> {
        self.check(redraw)?;
        self.goes();
        self.used();
        self.went.set(true);
        crate::mux::keys(self.pane, keys)
    }

    fn check(&self, redraw: bool) -> Result<(), String> {
        let mut stamp = self.stamp.borrow_mut();
        *stamp = appearance(self.pane, &self.agent, &self.asks)
            .filter(|s| stamp.accepts(s, redraw) && in_its_conversation(self.pane, &self.agent, &self.asks, s)).ok_or_else(|| self.changed())?;
        Ok(())
    }

    /// Its id is used up before the first key goes: were this ended in between, nobody could use it again.
    // ponytail: the last 64 are kept. One asked about an older call doesn't come back
    fn used(&self) {
        let now = self.stamp.borrow();
        if !now.still || self.told.replace(true) { return; }
        let id = prompt_id(&self.asks, &self.agent, &now.nonce());
        let was = crate::mux::tagged(self.pane, "answered");
        let mut ids: Vec<&str> = was.split_whitespace().collect();
        ids.push(&id[..16]);
        crate::mux::tag(self.pane, "answered", &ids[ids.len().saturating_sub(64)..].join(" "));
    }

    fn keys(&self, keys: &[&str], redraw: bool) -> Result<(), String> {
        self.check(redraw)?;
        self.used();
        // (sent on from its ticks, a set of questions shows the next)
        if keys == ["Right"] { moves_on(self.pane, &self.asks); }
        self.went.set(true);
        crate::mux::keys(self.pane, keys)
    }

    fn paste(&self, text: &str, redraw: bool) -> Result<(), String> {
        self.check(redraw)?;
        self.used();
        self.went.set(true);
        crate::mux::under().paste(self.pane, text)
    }
}

/// Never offer a remote choice if the question changed during capture or has no stable identity.
pub fn pane_prompt(pane: &str, agent: &str, a: &Asks) -> Option<String> {
    if a.ambiguous_tab { return None; }
    if permission(pane).is_none() {
        let now = appearance(pane, agent, a)?;
        // answered from here before: the same box, drawn a moment longer, or the same asked again. Nothing says which
        if now.generation.is_none() && !now.called || standing_id(pane, agent, a, &now).1 > 0 { return None; }
    }
    identity(pane, agent, a).map(|(id, _)| id)
}

/// The pane's screen and what it asks, while that is `a`. An agent clears its screen before it draws the same box
/// again: a look that finds another question, or none, is taken again before it counts.
fn look(pane: &str, agent: &str, a: &Asks) -> Option<(String, Asks)> {
    let same = |screen: &str| parse(pane, agent, screen).filter(|now| same_content(a, now));
    let screen = crate::session::settled(|| crate::mux::capture(pane), |screen| same(screen).is_some());
    same(&screen).map(|now| (screen, now))
}

/// The person can still answer an ambiguous tab locally, where the screen is in front of them.
/// With it, whether it names by itself what it is about (`Appearance::called`), and so its conversation.
fn identity(pane: &str, agent: &str, a: &Asks) -> Option<(String, bool)> {
    let nonce = appearance(pane, agent, a)?;
    look(pane, agent, a)?;
    (appearance(pane, agent, a)? == nonce).then(|| (standing_id(pane, agent, a, &nonce).0, nonce.called))
}

pub(crate) fn squeezed(s: &str) -> String { s.split_whitespace().collect() }

/// What a caller that answers later passes back, to say which question it saw. None: another in the same words would
/// have the same, so it is answered in its terminal.
pub(crate) fn shown_id(pane: &str, agent: &str, a: &Asks, request: Option<&str>) -> Option<String> {
    let prompt = match request {
        Some(request) => prompt_id(a, agent, &format!("{pane} {request}")),
        None => pane_prompt(pane, agent, a)?,
    };
    // A stream has no screen wraps. Even the last space can name a different file.
    let id = if crate::wired::is(pane) {
        digest(json!([prompt, a.text, a.drawn, a.options, a.notes]).to_string())
    } else {
        exact_id(&prompt, a)
    };
    Some(id[..8].into())
}

/// The id of a question for a caller that has only the id to go by: a space in the command counts.
// A box wrapped at another space gets a new one: that answer is refused, and the question told again.
pub(crate) fn exact_id(prompt: &str, a: &Asks) -> String {
    use sha2::{Digest, Sha256};
    let lines = |s: &str| s.lines().map(str::trim).collect::<String>();
    crate::hex(&Sha256::digest(json!([prompt, lines(&a.text), lines(&a.drawn)]).to_string()))
}

fn prompt_id(a: &Asks, agent: &str, nonce: &str) -> String {
    use sha2::{Digest, Sha256};
    // a box drawn at another width is the same question
    // two commands that differ in a space share it: whoever has only an id gets exact_id
    let (text, drawn) = (squeezed(&a.text), squeezed(&a.drawn));
    let options: Vec<_> = (0..a.options.len().max(a.notes.len())).map(|i| squeezed(&offered(a, i))).collect();
    let prompt = json!([nonce, agent, text, drawn, options, a.numbered, a.keys, a.own, a.across,
        a.tab, a.ticked.is_empty(), a.tabs]);
    crate::hex(&Sha256::digest(prompt.to_string()))
}

pub(crate) fn current(pane: &str, agent: &str, expected: &Asks) -> Result<Asks, String> {
    if expected.prompt.is_none() { return Err("Cannot verify this question. Answer it in Terminal.".into()); }
    on_pane(pane, agent, &crate::mux::capture(pane))
        .filter(|a| same(a, expected))
        .ok_or_else(|| "The question changed. Check the agent’s screen.".to_string())
}

/// Why a request that is `unread` gets no yes from here.
pub fn elsewhere(agent: &str, a: &Asks) -> String {
    if mallee_driver::asks::cut(agent, a) { return "The whole command isn't on the screen. Open this thread in Terminal to answer.".into(); }
    format!("This request is answered in {agent}'s own terminal. Open this thread in Terminal to answer.")
}

/// The choice, from 1, that is the no to a request that is `unread`: the one answer it takes from here (`refuse`). None
/// where Escape isn't known to be the agent's no.
// ponytail: Escape was never tried at grok's boxes nor at agy's (one of agy's says "esc Skip", others nothing), so their
// no is given in Terminal. Once somebody has seen that it refuses there, the agent goes in the list below.
pub fn no(agent: &str, a: &Asks) -> Option<u64> {
    if !matches!(agent, "claude" | "codex" | "opencode") || !a.tabs.is_empty() || !a.ticked.is_empty() { return None; }
    // codex's leave for a tool says it in a word that is a no only there
    let tool = agent == "codex" && mallee_driver::asks::approval(agent, a) && a.options.first().is_some_and(|o| o.starts_with("Allow"));
    let n = if tool { a.options.iter().position(|o| leave::label(o) == "Cancel").map(|i| i + 1) } else { leave::once_and_deny(agent, a).1 };
    n.map(|n| n as u64)
}

/// A no to a request nobody here has seen whole. Escape and nothing else: a number or Enter could be a yes to one that
/// came in its place, Escape is a no to that one too.
fn refuse(prompt: &Prompt<'_>, expected: &Asks) -> Result<(), String> {
    let (pane, agent) = (prompt.pane, prompt.agent.as_str());
    let screen = look(pane, agent, expected).ok_or_else(|| prompt.changed())?.0;
    // its box says what Escape does there; opencode's doesn't, and it is its Reject (mallee_driver::asks::answer)
    let says = agent == "opencode" || screen.lines().rev().filter(|l| !l.trim().is_empty()).take(6).any(|l| { let l = l.to_lowercase(); l.contains("esc to ") || l.contains("(esc)") });
    if !says || codex::noting(&screen) || crate::tmux::line_input(pane)? { return Err("Say no in Terminal. Nothing was answered.".into()); }
    let before = permission(pane);
    prompt.answer(&["Escape"], false)?;
    // time for what it draws next: half drawn, it could pass for no question at all
    std::thread::sleep(Duration::from_millis(400));
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(100));
        let screen = crate::mux::capture(pane);
        if screen.trim().is_empty() { continue; }
        let Some(now) = on_screen(agent, &screen) else {
            // a sub of opencode's own refused, it asks what to say to that first
            if crate::sub::wants_reason(agent, &screen) { continue; }
            return Ok(());
        };
        // the next request. A box of opencode's as high as the window only shrinks at Escape, and is the same one then
        if before.is_some() && permission(pane) != before || agent != "opencode" && !same_content(&now, expected) { return Ok(()); }
    }
    Err(format!("{agent} still asks. Check in Terminal whether the no was taken."))
}

/// Re-read the pane just before sending. Never type a stale choice into the agent's next prompt.
pub fn reply(pane: &str, agent: &str, expected: &Asks, reply: &Reply) -> Result<(), String> {
    reply_for(pane, agent, expected, reply, None)
}

/// Whether the box still asks for the very command that was shown, by its transcript as well: looked at before each key.
pub(crate) type Asked<'a> = Option<&'a dyn Fn() -> bool>;

pub(crate) fn reply_for(pane: &str, agent: &str, expected: &Asks, reply: &Reply, asked: Asked) -> Result<(), String> {
    // no terminal to type into: the answer goes to the request it was shown for
    if crate::wired::is(pane) { return crate::sub::answer_wired(pane, expected, reply.clone()); }
    // (as of now: waiting for the pane takes time, and a stop pressed meanwhile is the later word)
    let who = crate::halt::Who::of_command();
    // The next tab can appear while the last answer still waits for its redraw.
    let before = permission(pane);
    let input = crate::mux::queued_input(pane)?;
    if permission(pane) != before { return Err(crate::sub::CHANGED.into()); }
    reply_locked(input, pane, agent, expected, reply, None, asked, who)
}

/// With the pane's input lock, given back as soon as the answer is out: from then on `tried` holds this question, and no other.
/// `who` answers, and when: the one a person answers goes on, whatever else is stopped.
#[allow(clippy::too_many_arguments)]
pub(crate) fn reply_locked(input: std::fs::File, pane: &str, agent: &str, expected: &Asks, reply: &Reply, request: Option<&str>, asked: Asked, who: crate::halt::Who) -> Result<(), String> {
    let before = crate::mux::tagged(pane, "tried");
    let said = reply_under(pane, agent, expected, reply, request, asked);
    let was = crate::mux::tagged(pane, "tried");
    // (before a stop that still looks for agents at work gets the lock, and breaks off what was just allowed)
    if said.is_ok() {
        if was != before { confirmed(pane, expected.prompt.as_deref(), who); }
        who.went(pane);
    }
    drop(input);
    // (one that pressed nothing has nothing to look for)
    if was != before { look_gone(pane, agent, &was); }
    said
}

fn reply_under(pane: &str, agent: &str, expected: &Asks, reply: &Reply, request: Option<&str>, asked: Asked) -> Result<(), String> {
    if request.is_some() && permission(pane).is_none() && (!expected.ticked.is_empty() || !matches!(reply, Reply::Choices(_))) {
        return Err("Finish this question in Terminal. Its identity changes on redraw.".into());
    }
    if request.is_some_and(|id| expected.prompt.as_deref() != Some(id)) { return Err(CHANGED.into()); }
    // an unread key is never safe to add to, whatever it was for
    if !all_read(pane) || waits_for_agent(pane, agent, expected) { return Err(ANSWERED.into()); }
    // claude's box can show less than its command: enough where the transcript says the rest, as it takes the number alone
    let asks_it = || if asked.is_none_or(|is| is()) { Ok(()) } else { Err(CHANGED.to_string()) };
    asks_it()?;
    let told = asked.is_some() && agent == "claude";
    if !told && unread(agent, expected) {
        if no(agent, expected).is_none_or(|n| *reply != Reply::Choices(vec![n])) { return Err(elsewhere(agent, expected)); }
        return refuse(&Prompt::new(pane, agent, expected)?, expected);
    }
    let mut prompt = Prompt::new(pane, agent, expected)?;
    // answered, it goes on: a message that waits elsewhere is not for this turn
    crate::acts::mark(pane, crate::acts::Act::Steered);
    let current = || {
        prompt.reads();
        parse(pane, agent, &crate::mux::capture(pane)).filter(|a| same_content(a, expected)).ok_or_else(|| prompt.changed())
    };
    let mut a = look(pane, agent, expected).ok_or_else(|| prompt.changed())?.1;
    if agent == "codex" && takes_note(expected) { return codex::reply(&prompt, expected, reply); }
    let (ns, custom) = match reply {
        Reply::Note(..) => return Err("This question does not take notes".into()),
        Reply::Words(text) if a.ticked.is_empty() => {
            if terminal_write_in(&a, agent) { return Err("Write this answer in Terminal.".into()); }
            let key = own_key(&a, agent).ok_or("This question only takes one of the listed options")?;
            if key.len() > 1 { return Err(mallee_driver::asks::PAST_NINE.into()); }
            if agent == "grok" && a.text == mallee_driver::asks::GROK_PLAN && request.is_none() {
                prompt.keys(&[&key], false)?;
                std::thread::sleep(Duration::from_millis(400));
                // Its plan stays up while its keys give way to an editor. A letter outside it could approve.
                let field = || {
                    let screen = crate::mux::capture(pane);
                    if !takes_words(parse(pane, agent, &screen).as_ref()) { return Err(CHANGED); }
                    crate::tmux::boxed(agent, &screen).ok_or(CHANGED)
                };
                let (empty, plan) = field()?;
                if !empty.is_empty() { return Err(CHANGED.into()); }
                prompt.paste(text, true)?;
                std::thread::sleep(Duration::from_millis(400));
                prompt.reads();
                let (words, now) = field()?;
                if plan != now || words.is_empty() || !rewrapped(&words, text) { return Err(CHANGED.into()); }
                return prompt.answer(&["Enter"], true);
            }
            let n = key.parse::<u64>().map_err(|_| "Open this write-in field in Terminal.")?;
            let moved = a.selected != n;
            if moved { prompt.keys(&[&key], false)?; }
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(100));
                if current().is_ok_and(|q| q.selected == n) {
                    crate::mux::may_key(pane, agent)?;
                    prompt.paste(text, moved)?;
                    std::thread::sleep(Duration::from_millis(400));
                    prompt.reads();
                    let live = parse(pane, agent, &crate::mux::capture(pane)).ok_or(CHANGED)?;
                    if !written(&a, &live, n, text) { return Err("Check the write-in answer in Terminal before submitting".into()); }
                    // agy's call is matched against the box as it stands now, with the answer in place of the hint.
                    if agent == "agy" {
                        prompt.asks.options = live.options;
                        prompt.asks.notes = live.notes;
                    }
                    return prompt.answer(&["Enter"], true);
                }
            }
            return Err("Check the write-in field in Terminal".into());
        }
        Reply::Words(text) => {
            let n = own_key(&a, agent).and_then(|k| k.parse::<u64>().ok()).ok_or("No write-in choice")?;
            let ns = (1..=a.options.len() as u64).filter(|&i| i == n || expected.ticked.get(i as usize - 1) == Some(&true)).collect();
            (ns, Some((n, text)))
        }
        Reply::Choices(ns) => (ns.clone(), None),
    };
    let keys = changes(&a, &ns)?;
    if a.ticked.is_empty() {
        let n = keys[0];
        if auto_notice(&a) {
            // Claude can ignore Enter while mounting the notice: it has to stand a while. Never retry into the approval.
            std::thread::sleep(Duration::from_secs(1));
            prompt.reads();
            look(pane, agent, expected).ok_or_else(|| prompt.changed())?;
            prompt.answer(&[&a.keys[n as usize - 1]], false)?;
            for _ in 0..10 {
                std::thread::sleep(Duration::from_millis(80));
                if current().is_err() { return Ok(()); }
            }
            return Err("Claude still shows its notice. If this stays, answer it in claude's own terminal.".into());
        }
        if a.numbered && crate::tmux::line_input(pane)? {
            return prompt.answer(&[&n.to_string(), "Enter"], false);
        }
        // A digit may submit one question before a second, identical one appears.
        let mux = crate::mux::under();
        let previous = std::cell::Cell::new(a.selected);
        let hook = permission(pane);
        let hooked = hook.is_some();
        // known by what it is about, not by its redraws: once a key has gone, the same words can be the next one's
        let called = !hooked && a.numbered && prompt.stamp.borrow().still;
        // grok's number may only fill its button, and one can be filled from the start
        let picks = agent == "grok" && (a.numbered || a.text.starts_with("grok asks to"));
        let marked = (called || picks) && a.selected == n;
        return mallee_driver::asks::answer(agent, n, || mux.capture(pane), |keys| {
            // the choice marked takes Enter alone: whether its number would do, or only move there, nobody has to know
            if marked && keys != ["Enter"] {
                asks_it()?;
                if current()?.selected != n { return Err("The menu moved. Check the selected option.".into()); }
                return prompt.answer(&["Enter"], false);
            }
            if called && keys == ["Enter"] {
                // (one press, one key that answers: its mark on the choice doesn't say that the number only moved it there)
                // (by the clock: a look can take half a second on a machine at work)
                let sent = std::time::Instant::now();
                while sent.elapsed() < Duration::from_secs(2) {
                    if look(pane, agent, &a).is_none() || prompt.check(false).is_err() { return Ok(()); }
                    std::thread::sleep(Duration::from_millis(100));
                }
                return Err(format!("{agent} still asks this, or asks it again. Look before you answer."));
            }
            // Line-oriented pickers echo the chosen number on its own input line.
            if keys == ["Enter"] && a.numbered
                && let Some((body, echo)) = mux.capture(pane).trim_end().rsplit_once('\n')
                && echo == n.to_string() && parse(pane, agent, body).is_some_and(|q| same_content(&q, expected)) {
                return prompt.answer(keys, true);
            }
            // the number was enough: its hook says it goes on, or asks the next already; its box is drawn a moment longer
            if keys == ["Enter"] && hooked && permission(pane) != hook { return Ok(()); }
            // grok's number may only fill its button, and a slow one fills it later than this look
            if picks && keys == ["Enter"] {
                for _ in 0..16 {
                    match current() { Err(_) => return Ok(()), Ok(q) if q.selected == n => break, Ok(_) => std::thread::sleep(Duration::from_millis(100)) }
                }
            }
            let live = current()?;
            asks_it()?;
            // A number that went may have been the answer, whatever is marked: then it is waited for below
            let still = || format!("{agent} still asks this, or asks it again. Look before you answer. Finish this in Terminal.");
            let waits = a.numbered && matches!(agent, "claude" | "codex" | "opencode") || picks;
            let went = prompt.answers.get();
            // Horizontal and hotkey-only pickers have no cursor in the captured text.
            if keys == ["Enter"] && live.selected != n && !live.across && live.keys.is_empty() && agent != "opencode" && !(waits && went) {
                return Err(if went { still() } else { "The menu moved. Check the selected option.".into() });
            }
            let changed = previous.replace(live.selected) != live.selected;
            let redraw = changed && (keys == ["Enter"] || !live.numbered);
            // The number was the answer, or may have been, and the box can be slow to go: an Enter would be the next question's,
            // wherever the mark stands and however long the wait. With no hook to name each question, one standing there now
            // may be another in the same words that nobody has seen
            if keys == ["Enter"] && waits {
                // (drawn anew since, the same box can't be told from the next one in the same words: that is what is said below)
                let anew = prompt.check(redraw).is_err();
                // (gone only where a second look says so as well: an agent clears its screen before it draws the same box again)
                let sent = std::time::Instant::now();
                while sent.elapsed() < Duration::from_secs(2) {
                    std::thread::sleep(Duration::from_millis(100));
                    if hooked && permission(pane) != hook || look(pane, agent, &a).is_none() { return Ok(()); }
                }
                // seen to be marked by the number, that was read and answered nothing: its Enter may still go
                if picks && !marked && !anew && all_read(pane) && current().is_ok_and(|q| q.selected == n) {
                    crate::mux::untag(pane, "tried");
                    moves_on(pane, &a);
                    prompt.answers.set(false);
                    return Err("It may only be marked now. Look, then choose it again.".into());
                }
                return Err(if picks { ANSWERED.into() } else { still() });
            }
            if keys.iter().all(|k| matches!(*k, "Up" | "Down" | "Left" | "Right")) { prompt.keys(keys, redraw) } else { prompt.answer(keys, redraw) }
        });
    }
    if keys.iter().any(|&n| n > 9) { return Err(mallee_driver::asks::PAST_NINE.into()); }
    // A tick is a toggle. Wait for the redraw, never send it twice on a slow pane.
    for n in keys {
        if current()?.ticked != a.ticked { return Err("The selection changed. Review the choices.".into()); }
        prompt.keys(&[&n.to_string()], false)?;
        let i = n as usize - 1;
        a.ticked[i] = !a.ticked[i];
        if !(0..15).any(|_| {
            std::thread::sleep(Duration::from_millis(70));
            current().is_ok_and(|q| q.ticked == a.ticked) && prompt.check(true).is_ok()
        }) {
            return Err("The agent didn’t confirm the selection. Review the choices.".into());
        }
    }
    if !changes(&current()?, &ns)?.is_empty() {
        return Err("The agent didn’t accept all selections. Check the choices and retry.".into());
    }
    if let Some((n, text)) = custom {
        let mux = crate::mux::under();
        mallee_driver::asks::focus_write_in(n, || mux.capture(pane), |k| prompt.keys(k, false))?;
        let field = current()?;
        if field.selected != n || field.ticked != a.ticked { return Err(CHANGED.into()); }
        prompt.paste(text, field.selected != a.selected)?;
        std::thread::sleep(Duration::from_millis(300));
        let live = parse(pane, agent, &mux.capture(pane)).ok_or(CHANGED)?;
        if !written(&a, &live, n, text) || live.ticked != a.ticked {
            return Err("Check the write-in answer in Terminal before submitting".into());
        }
        prompt.keys(&["Enter"], true)?;
        a = live;
        std::thread::sleep(Duration::from_millis(300));
    }
    let mux = crate::mux::under();
    mallee_driver::asks::submit(|| mux.capture(pane), |keys| {
        prompt.reads();
        let live = parse(pane, agent, &mux.capture(pane)).ok_or(CHANGED)?;
        if !same_content(&live, &a) || live.ticked != a.ticked { return Err(CHANGED.into()); }
        if keys == ["Right"] { prompt.keys(keys, false) } else { prompt.answer(keys, false) }
    })
}

/// One press sends one key that answers, however late the agent takes its box away: the next question stands there then, on its yes.
#[test]
fn a_late_box_leaves_no_enter_to_the_next_question() {
    let name = "asks::a_late_box_leaves_no_enter_to_the_next_question";
    let Some(dir) = std::env::var_os("MALLEE_TEST_LATE").map(std::path::PathBuf::from) else {
        let tmp = tempfile::tempdir().unwrap();
        let mut run = std::process::Command::new(std::env::current_exe().unwrap());
        run.args(["--exact", name, "--nocapture"]).env("MALLEE_TEST_LATE", tmp.path()).env("MALLEE_MUX_TMUX_SOCKET", tmp.path().join("mux"));
        for var in ["HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "TMUX_TMPDIR"] { run.env(var, tmp.path()); }
        for var in ["TMUX", "TMUX_PANE", "MALLEE_MUX", "CLAUDE_CONFIG_DIR"] { run.env_remove(var); }
        let out = run.output().unwrap();
        let _ = std::process::Command::new("tmux").arg("-S").arg(tmp.path().join("mux")).arg("kill-server").output();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
        return;
    };
    // the first key moves the mark to the choice; 3 s later the next question stands there. Every key is written down
    std::fs::write(dir.join("late.py"), r#"import os, select, sys, time, tty
from pathlib import Path
box = Path(sys.argv[1])
def draw(name): os.write(1, ("\033[2J\033[H" + (box / name).read_text().replace("\n", "\r\n")).encode())
tty.setraw(0)
draw("asked")
steps = [(0, "marked"), (3, "next")]
at = None
while True:
    if select.select([0], [], [], .05)[0]:
        with (box / "keys").open("ab") as f: f.write(os.read(0, 64))
        at = at or time.monotonic()
    while at and steps and time.monotonic() - at >= steps[0][0]: draw(steps.pop(0)[1])
"#).unwrap();
    let mark = |on: bool, yes: &'static str, no: &'static str| if on { yes } else { no };
    let agy = |what: &str, n: u64| format!("{}\nRead: /tmp/shop/{what}\nAllow access to this file?\n\n{} 1. Yes, allow access\n{} 2. No, deny access\n\n  ↑/↓ Navigate\nesc to cancel          auto · Gemini Neon · high\n",
        "─".repeat(40), mark(n == 1, ">", " "), mark(n == 2, ">", " "));
    let grok = |what: &str, n: u64| format!("  ┃  ›  Tidy up\n  ┃  │ {what}\n  ┃\n  ┃  2 ({}) Yes, proceed\n  ┃  3 ({}) No, reject\n  ┃\n  2/3:select  │  Tab:next option  │  Esc:scrollback\n",
        mark(n == 1, "●", "○"), mark(n == 2, "●", "○"));
    let codex = |what: &str, n: u64| format!("  Which {what}?\n\n{} 1. Red\n{} 2. Blue\n\n  Press enter to confirm or esc to cancel\n", mark(n == 1, "›", " "), mark(n == 2, "›", " "));
    let opencode = "  ┃  Questions\n  ┃\n  ┃  Red or blue?\n  ┃\n  ┃  1. Red\n  ┃     Choose red.\n  ┃  2. Blue\n  ┃     Choose blue.\n  ┃  3. Type your own answer\n  ┃\n  ┃  ↑↓ select  enter submit  esc dismiss\n  ┃\n".to_string();
    let allows = "  ┃  △ Permission required\n  ┃\n  ┃  $ rm -rf build\n  ┃\n  ┃   Allow once   Always allow   Reject        ⇆ select  enter confirm\n  ┃\n\n".to_string();
    // the agent, the choice, what goes; its question, that with the mark on the choice, and the next
    let tries = [
        ("agy", 2, "2", agy("a", 1), agy("a", 2), agy("b", 1)),
        ("agy", 2, "\r", agy("a", 2), agy("a", 2), agy("b", 1)),
        ("grok", 2, "3", grok("ls", 1), grok("ls", 2), grok("rm -rf build", 1)),
        ("grok", 1, "\r", grok("ls", 1), grok("ls", 1), grok("rm -rf build", 1)),
        ("codex", 2, "2", codex("colour", 1), codex("colour", 2), codex("style", 1)),
        ("codex", 1, "1", codex("colour", 1), codex("colour", 1), codex("style", 1)),
        ("opencode", 2, "2", opencode.clone(), opencode.clone(), allows.clone()),
        ("opencode", 1, "1", opencode.clone(), opencode, allows),
    ];
    std::thread::scope(|threads| for (i, (agent, n, sent, asked, marked, next)) in tries.into_iter().enumerate() {
        let dir = &dir;
        threads.spawn(move || {
            let own = dir.join(i.to_string());
            std::fs::create_dir(&own).unwrap();
            for (name, text) in [("asked", asked), ("marked", marked), ("next", next)] { std::fs::write(own.join(name), text).unwrap(); }
            // (each on a server that is there: the first makes it)
            if i > 0 { while !dir.join("0/pane").exists() { std::thread::sleep(Duration::from_millis(20)); } }
            let run = format!("exec python3 {} {}", dir.join("late.py").display(), own.display());
            let pane = crate::tmux::run(&["new-session", "-d", "-x", "130", "-y", "30", "-P", "-F", "#{pane_id}", "-n", agent, &run]).unwrap().trim().to_string();
            crate::mux::tag(&pane, "agent", agent);
            std::fs::write(own.join("pane"), &pane).unwrap();
            let a = (0..100).find_map(|_| on_pane(&pane, agent, &crate::mux::capture(&pane)).filter(|a| a.prompt.is_some())
                .or_else(|| { std::thread::sleep(Duration::from_millis(50)); None })).unwrap_or_else(|| panic!("{agent} asks nothing\n{}", crate::mux::capture(&pane)));
            let said = reply(&pane, agent, &a, &Reply::Choices(vec![n]));
            std::thread::sleep(Duration::from_secs(4));
            assert_eq!(std::fs::read_to_string(own.join("keys")).unwrap_or_default(), sent, "{agent} {n}: {said:?}\n{}", crate::mux::capture(&pane));
        });
    });
    write_ins_wait_for_the_words_in_the_same_field(&dir);
    one_answer_until_the_agent_took_it(&dir, &codex("colour", 1), &codex("colour", 2));
    ticks_and_a_notice_are_held_by_what_answers_them(&dir);
    a_long_comment_on_claudes_plan_goes(&dir);
}

/// A made-up agent: it draws the frames of its `mode` in turn, reads its keys once there is a file `reads`, and a key moves
/// it on to the mode in `then`.
#[cfg(test)]
struct Late { pane: String, agent: &'static str, own: std::path::PathBuf }

#[cfg(test)]
impl Late {
    fn new(dir: &std::path::Path, agent: &'static str, modes: Value) -> Self {
        let own = dir.join(format!("late-{agent}"));
        let _ = std::fs::remove_dir_all(&own);
        std::fs::create_dir(&own).unwrap();
        std::fs::write(own.join("modes"), modes.to_string()).unwrap();
        std::fs::write(own.join("run.py"), r#"import json, os, select, sys, time, tty
from pathlib import Path
box = Path(sys.argv[1])
modes, was, turn = json.loads((box / "modes").read_text()), None, 0
if "lock" in modes: held = open(modes["lock"], "w")
tty.setraw(0)
while True:
    mode = (box / "mode").read_text() if (box / "mode").exists() else "asked"
    if mode in modes and (mode != was or len(modes[mode]) > 1):
        turn += 1
        text = modes[mode][turn % len(modes[mode])]
        os.write(1, ("\033[H" + "".join(line + "\033[K\r\n" for line in text.split("\n")) + "\033[J").encode())
        was = mode
    if (box / "reads").exists() and select.select([0], [], [], 0)[0]:
        with (box / "keys").open("ab") as f: f.write(os.read(0, 64))
        if (box / "then").exists():
            (box / "then").rename(box / "mode")
            if (box / "after").exists(): (box / "after").rename(box / "then")
            continue
    time.sleep(.01 if (box / "then").exists() else .1)
"#).unwrap();
        let run = format!("exec python3 {} {}", own.join("run.py").display(), own.display());
        let pane = crate::tmux::run(&["new-session", "-d", "-x", "130", "-y", "30", "-P", "-F", "#{pane_id}", "-n", agent, &run]).unwrap().trim().to_string();
        crate::mux::tag(&pane, "agent", agent);
        Self { pane, agent, own }
    }

    fn put(&self, file: &str, text: &str) {
        std::fs::write(self.own.join("new"), text).unwrap();
        std::fs::rename(self.own.join("new"), self.own.join(file)).unwrap();
        std::thread::sleep(Duration::from_millis(400));
    }

    /// Its hook says that it asks, and by which name.
    fn hook(&self, name: &str) { for (key, value) in [("permission", name), ("state", "asks")] { crate::mux::tag(&self.pane, key, value); } }

    fn look(&self) -> Option<Asks> { on_pane(&self.pane, self.agent, &crate::mux::capture(&self.pane)) }

    fn asks(&self) -> Asks {
        (0..100).find_map(|_| self.look().filter(|a| a.prompt.is_some()).or_else(|| { std::thread::sleep(Duration::from_millis(50)); None }))
            .unwrap_or_else(|| panic!("asks nothing\n{}", crate::mux::capture(&self.pane)))
    }

    fn answer(&self, a: &Asks, n: u64) -> Result<(), String> { reply(&self.pane, self.agent, a, &Reply::Choices(vec![n])) }

    #[track_caller]
    fn typed(&self, want: &str) {
        // (and nothing comes after it)
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(std::fs::read_to_string(self.own.join("keys")).unwrap_or_default(), want, "{}", crate::mux::capture(&self.pane));
    }
}

#[cfg(test)]
fn one_answer_until_the_agent_took_it(dir: &std::path::Path, asked: &str, marked: &str) {
    let late = Err(ANSWERED.to_string());
    let agent = Late::new(dir, "codex", json!({"asked": [asked], "moves": [asked, marked], "again": [asked], "gone": ["Working"]}));
    agent.hook("one");
    let first = agent.asks();
    assert!(!held(&agent.pane, agent.agent, &first));
    // two at the same moment
    let both = std::thread::scope(|t| [t.spawn(|| agent.answer(&first, 1)), t.spawn(|| agent.answer(&first, 1))].map(|t| t.join().unwrap()));
    assert_eq!(both.iter().filter(|said| **said == late).count(), 1, "{both:?}");
    // whoever sees it gone can say where it was answered
    let said = |a: &Asks, from: &str| assert_eq!(answered_from(&crate::mux::tagged(&agent.pane, "moved_on")), Some(json!({"request": a.prompt, "where": from})));
    said(&first, "elsewhere");
    assert!(held(&agent.pane, agent.agent, &first), "told before anyone presses");
    assert!(!taken(&agent.pane), "its key went, and it lies unread");
    // a no would be its next question's as well, and so would an answer under another name while the first lies unread
    assert_eq!(agent.answer(&first, 2), late);
    agent.hook("two");
    assert_eq!(agent.answer(&agent.asks(), 1), late);
    agent.hook("one");
    // read and not acted on, while its screen moves; also while another tool's hook says that it works
    agent.put("reads", "");
    agent.put("mode", "moves");
    agent.typed("1");
    assert_eq!(agent.answer(&first, 1), late);
    crate::mux::tag(&agent.pane, "state", "busy");
    assert_eq!(agent.answer(&agent.asks(), 1), late);
    // two helpers ask at once, in the same words: the second one's name is there, and the first one's box as well
    agent.put("mode", "again");
    agent.hook("two");
    assert_eq!(agent.answer(&agent.asks(), 1), late);
    agent.typed("1");
    // gone a while, it goes; and whoever answers sees it gone by itself
    let gone = || {
        agent.put("mode", "gone");
        for _ in 0..15 { assert!(agent.look().is_none()); std::thread::sleep(Duration::from_millis(100)); }
        agent.put("mode", "asked");
    };
    gone();
    assert!(!held(&agent.pane, agent.agent, &agent.asks()));
    agent.put("then", "gone");
    let second = agent.asks();
    let input = crate::mux::queued_input(&agent.pane).unwrap();
    reply_locked(input, &agent.pane, agent.agent, &second, &Reply::Choices(vec![1]), None, None, crate::halt::Who::Itself).unwrap();
    let update = |a: &Asks| crate::sub::question_update(&agent.pane, &format!("123:asks:{}", a.prompt.as_ref().unwrap()));
    assert_eq!(update(&second), Some("the manager answered its question"));
    assert_eq!(update(&first), Some("the question is no longer visible"));
    assert!(taken(&agent.pane));
    agent.typed("11");
    agent.put("mode", "asked");
    agent.hook("three");
    let third = agent.asks();
    IN_TERMINAL.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = agent.answer(&third, 1);
    IN_TERMINAL.store(false, std::sync::atomic::Ordering::Relaxed);
    said(&third, "terminal");
    assert_eq!(update(&third), None, "a still visible question stays open");
    agent.typed("111");
    // with no hook the same words are held, until a reader has seen them gone a while
    crate::mux::tag(&agent.pane, "state", "busy");
    assert_eq!(agent.answer(&agent.asks(), 1), late);
    gone();
    let fourth = agent.asks();
    agent.put("then", "gone");
    IN_TERMINAL.store(true, std::sync::atomic::Ordering::Relaxed);
    agent.answer(&fourth, 1).unwrap();
    IN_TERMINAL.store(false, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(update(&fourth), Some("the person answered its question"));
    agent.typed("1111");
    // a choice that isn't the one marked is told in the same words as one that is
    gone();
    let said = [1, 2].map(|n| { agent.hook(&format!("late {n}")); let said = agent.answer(&agent.asks(), n); gone(); said });
    assert!(said[0].as_ref().is_err_and(|e| e.contains("still asks this")) && said[0] == said[1], "{said:?}");
    agent.typed("111112");
    the_look_after_an_answer_keeps_nobody_waiting(dir, asked);
    a_box_drawn_again_after_a_blank_screen_still_asks(dir, asked);
    a_question_gone_before_any_key_says_that_nothing_was_sent(dir, asked);
    an_agent_stopped_in_its_own_screen_is_said_to_rest(dir);
    a_label_that_comes_while_it_asks_makes_no_other_question(dir, asked);
    the_same_box_again_is_answered_once_the_call_before_has_its_result(dir);
}

/// claude asks the same again at once, and nobody saw a second without its box. Two of its helpers can ask in the same words:
/// a result of one of them alone doesn't say whose box was answered.
#[cfg(test)]
fn the_same_box_again_is_answered_once_the_call_before_has_its_result(dir: &std::path::Path) {
    let rule = "─".repeat(100);
    let agent = Late::new(dir, "claude", json!({"asked": [format!("{rule}\n Bash command\n\n   rm -r out\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel · Tab to amend\n")]}));
    agent.put("reads", "");
    let project = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join(".claude/projects/-shop");
    let write = |session: &str, helper: &str, part: Value| {
        use std::io::Write;
        let file = if helper.is_empty() { project.join(format!("{session}.jsonl")) } else { project.join(session).join(format!("subagents/{helper}.jsonl")) };
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        writeln!(std::fs::OpenOptions::new().create(true).append(true).open(file).unwrap(), "{}", json!({"message": {"content": [part]}})).unwrap();
    };
    let call = |id: &str, name: &str, command: &str| json!({"type": "tool_use", "id": id, "name": name, "input": {"command": command}});
    let done = |id: &str| json!({"type": "tool_result", "tool_use_id": id});
    let begins = |session: &str| { crate::mux::untag(&agent.pane, "tried"); crate::mux::tag(&agent.pane, "session", session); write(session, "", json!({"type": "text"})); };
    let holds = || held(&agent.pane, "claude", &agent.asks());
    let presses = || { let _ = agent.answer(&agent.asks(), 1); };
    // two helpers in the same words, each under a call of its own that is open as long as it works
    begins("two");
    for helper in ["one", "other"] {
        write("two", "", call(&format!("task-{helper}"), "Task", ""));
        write("two", helper, call(helper, "Bash", "rm -r out"));
    }
    presses();
    agent.typed("1");
    let mut held_by = vec![holds()];
    write("two", "other", done("other"));
    held_by.push(holds());
    assert_eq!(agent.answer(&agent.asks(), 1), Err(ANSWERED.to_string()), "nobody knows whose result it is");
    agent.typed("1");
    write("two", "one", done("one"));
    held_by.push(holds());
    assert_eq!(held_by, [true, true, false]);
    presses();
    agent.typed("11");
    // the next one, begun while the answer is still looked for, is not waited for; nor does another conversation say anything
    begins("next");
    write("next", "", call("a", "Bash", "rm -r out"));
    std::thread::scope(|t| {
        let answer = t.spawn(presses);
        let went = || std::fs::read_to_string(agent.own.join("keys")).unwrap_or_default().len() == 3;
        while !went() && !answer.is_finished() { std::thread::sleep(Duration::from_millis(10)); }
        assert!(went() && !answer.is_finished());
        write("next", "", call("b", "Bash", "rm -r out"));
    });
    crate::mux::tag(&agent.pane, "session", "two");
    let elsewhere = holds();
    crate::mux::tag(&agent.pane, "session", "next");
    let before = holds();
    write("next", "", done("a"));
    assert_eq!((elsewhere, before, holds()), (true, true, false));
    // its own call isn't written down yet: what else is open says nothing of it
    begins("late");
    write("late", "", call("a", "Bash", "ls"));
    presses();
    write("late", "", done("a"));
    assert!(holds());
    // as the key goes nothing is read any more: a call that began since the last look isn't named
    begins("looks");
    write("looks", "", call("a", "Bash", "rm -r out"));
    let asks = agent.asks();
    let names = |looks: bool| {
        crate::mux::untag(&agent.pane, "tried");
        let prompt = Prompt::new(&agent.pane, "claude", &asks).unwrap();
        write("looks", "", call(if looks { "c" } else { "b" }, "Bash", "rm -r out"));
        if looks { prompt.reads(); }
        prompt.goes();
        crate::mux::tagged(&agent.pane, "tried").rsplit(' ').next().unwrap_or_default().to_owned()
    };
    assert_eq!([names(false), names(true)], ["looks:a", "looks:a,b,c"]);
}

/// Its thread is written and its pane labelled with it while the question stands there: an answer to it still goes, and one
/// of several keys goes on.
#[cfg(test)]
fn a_label_that_comes_while_it_asks_makes_no_other_question(dir: &std::path::Path, asked: &str) {
    let agent = Late::new(dir, "codex", json!({"asked": [asked], "gone": ["Working"]}));
    agent.hook("one");
    let a = agent.asks();
    let begun = Prompt::new(&agent.pane, agent.agent, &a).unwrap();
    crate::mux::tag(&agent.pane, "conv", "c1");
    assert_eq!(begun.check(false), Ok(()));
    assert_eq!(pane_prompt(&agent.pane, agent.agent, &a), a.prompt);
    // (its hook's word for another conversation is one)
    crate::mux::tag(&agent.pane, "session", "c2");
    assert!(begun.check(false).is_err());
    crate::mux::untag(&agent.pane, "session");
    // after /clear it asks in the very same words: the old answer is not for that, also where nothing else tells the two apart
    agent.put("reads", "");
    let shown = agent.asks();
    let begun = Prompt::new(&agent.pane, agent.agent, &shown).unwrap();
    crate::mux::tag(&agent.pane, "conv", "c2");
    assert_eq!(pane_prompt(&agent.pane, agent.agent, &shown), shown.prompt, "the id is the same");
    assert_eq!(agent.answer(&shown, 1), Err(crate::sub::CHANGED.to_string()));
    assert!(begun.check(false).is_err() && !same(&shown, &agent.asks()) && same(&a, &shown));
    // under another request the one nobody had a name for is refused as well
    agent.hook("two");
    assert_eq!(agent.answer(&a, 1), Err(crate::sub::CHANGED.to_string()));
    agent.typed("");
    agent.hook("one");
    // the agent's own process knows before the label follows
    let says = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join(".claude/sessions");
    std::fs::create_dir_all(&says).unwrap();
    let file = says.join(format!("{}.json", crate::mux::pid(&agent.pane).unwrap()));
    std::fs::write(&file, r#"{"sessionId":"c3"}"#).unwrap();
    assert_eq!(["claude", "codex"].map(|a| conversation(&agent.pane, a)), ["c3", "c2"]);
    std::fs::remove_file(file).unwrap();
    agent.put("then", "gone");
    let _ = agent.answer(&a, 1);
    agent.typed("1");
}

/// No hook tells of the Stop: its pane says busy until somebody who looks says otherwise.
#[cfg(test)]
fn an_agent_stopped_in_its_own_screen_is_said_to_rest(dir: &std::path::Path) {
    let screen = |last: &str| format!("› Count the till\n\n{last}\n\n› Ask Codex to do anything\n");
    let stopped = screen("■ Conversation interrupted - tell the model what to do differently.");
    let agent = Late::new(dir, "codex", json!({"asked": [stopped], "works": [screen("• Working (3s • esc to interrupt)")]}));
    for _ in 0..100 { if crate::session::stopped_short("codex", &crate::mux::capture(&agent.pane)) { break; } std::thread::sleep(Duration::from_millis(50)); }
    let after = |state: &str, stood: bool| {
        crate::mux::tag(&agent.pane, "state", state);
        crate::session::rests_stopped(&agent.pane, "codex", &stopped, stood);
        crate::mux::tagged(&agent.pane, "state")
    };
    assert_eq!((after("busy", true), after("asks", true)), ("done".into(), "asks".into()), "a request may not be drawn yet");
    // a message has just gone, and the words may be of the stop before it; not where the screen was without them since
    crate::acts::mark(&agent.pane, crate::acts::Act::Began);
    assert_eq!((after("busy", true), after("busy", false)), ("busy".into(), "done".into()));
    // one that goes between the two looks, not drawn yet by the second
    let between = std::thread::scope(|t| {
        t.spawn(|| { std::thread::sleep(Duration::from_millis(250)); crate::acts::mark(&agent.pane, crate::acts::Act::Began); });
        after("busy", false)
    });
    assert_eq!(between, "busy");
    // at work again by the second look
    agent.put("mode", "works");
    assert_eq!(after("busy", false), "busy");
    crate::acts::a_turn_that_ended_is_unread_once(&agent.pane);
}

/// Another stands there as the answer comes, and what names it is still the first one's: its words are looked for, and not found.
#[cfg(test)]
fn a_question_gone_before_any_key_says_that_nothing_was_sent(dir: &std::path::Path, asked: &str) {
    let agent = Late::new(dir, "codex", json!({"asked": [asked], "next": [asked.replace("colour", "style")]}));
    agent.put("reads", "");
    agent.hook("one");
    let first = agent.asks();
    agent.put("mode", "next");
    assert_eq!(agent.answer(&first, 1), Err(crate::sub::CHANGED.to_string()));
    agent.typed("");
}

/// The number goes, and a second later its box is gone for a moment, and drawn again: that is no answer taken.
#[cfg(test)]
fn a_box_drawn_again_after_a_blank_screen_still_asks(dir: &std::path::Path, asked: &str) {
    // (a frame each tenth of a second, from the third one on)
    let frames: Vec<&str> = (0..60).map(|i| if (12..14).contains(&i) { "" } else { asked }).collect();
    let agent = Late::new(dir, "codex", json!({"asked": [asked], "blinks": frames}));
    agent.put("reads", "");
    agent.put("then", "blinks");
    let said = agent.answer(&agent.asks(), 1);
    assert!(said.as_ref().is_err_and(|e| e.contains("still asks this")), "{said:?}");
    agent.typed("1");
}

/// The pane's lock is free as soon as an answer is out, and `tried` alone holds its question while it is looked for.
#[cfg(test)]
fn the_look_after_an_answer_keeps_nobody_waiting(dir: &std::path::Path, asked: &str) {
    let agent = Late::new(dir, "codex", json!({"asked": [asked], "next": [asked.replace("colour", "style")], "gone": ["Working"]}));
    agent.put("reads", "");
    // answers what is asked, and goes on once the lock is free, with the look still running
    let meanwhile = |then: &str, during: &dyn Fn()| {
        agent.put("then", then);
        let first = agent.asks();
        std::thread::scope(|t| {
            let answer = t.spawn(|| agent.answer(&first, 1));
            while std::fs::read_to_string(agent.own.join("mode")).unwrap_or_default() != then { std::thread::sleep(Duration::from_millis(10)); }
            while crate::mux::input_known(&agent.pane).is_err() { std::thread::sleep(Duration::from_millis(10)); }
            assert!(!answer.is_finished(), "the lock was kept for the look");
            during();
            let _ = answer.join().unwrap();
        });
    };
    // the next question's own answer goes, and holds it
    agent.hook("one");
    meanwhile("next", &|| {
        agent.hook("two");
        let _ = agent.answer(&agent.asks(), 1);
    });
    agent.typed("11");
    assert_eq!(agent.answer(&agent.asks(), 1), Err(ANSWERED.to_string()));
    // the same box, drawn again after a moment: no second key, and its mark stays; nor is another tab gone to from it
    agent.put("mode", "asked");
    agent.hook("three");
    meanwhile("gone", &|| {
        agent.put("mode", "asked");
        let again = agent.asks();
        assert_eq!(agent.answer(&again, 1), Err(ANSWERED.to_string()));
        assert_eq!(leaves(&agent.pane, agent.agent, &again), Err(ANSWERED.to_string()));
    });
    agent.typed("111");
    let same = answered_at(&agent.pane, agent.agent, &agent.asks());
    assert!(crate::mux::tagged(&agent.pane, "tried").starts_with(&same));
    // whose key moved it on stays there; one that only moves its mark is none
    let a = agent.asks();
    let on = || crate::mux::tagged(&agent.pane, "moved_on");
    let answered = on();
    assert!(marks(&answered, &a) && !by_another(&answered) && by_another(&format!("x{answered}")) && !by_another(""));
    let press = |key: &str| Prompt::new(&agent.pane, agent.agent, &agent.asks()).unwrap().keys(&[key], false).unwrap();
    press("Down");
    assert_eq!(on(), answered);
    press("Right");
    let right = on();
    assert!(right != answered && marks(&right, &a) && answered_from(&right).is_none());
    // one in the same words, answered while the first is still looked for: only its own look takes its mark off, and none
    // while someone has the lock
    agent.put("mode", "gone");
    while agent.look().is_some() { std::thread::sleep(Duration::from_millis(50)); }
    let [first, second] = [(); 2].map(|()| format!("{same} {}", own_mark()));
    let look = |was: &str| look_gone(&agent.pane, agent.agent, was);
    crate::mux::tag(&agent.pane, "tried", &first);
    std::thread::scope(|t| {
        t.spawn(|| look(&first));
        std::thread::sleep(Duration::from_millis(200));
        crate::mux::tag(&agent.pane, "tried", &second);
    });
    assert_eq!(crate::mux::tagged(&agent.pane, "tried"), second);
    let input = crate::mux::input_known(&agent.pane).unwrap();
    look(&second);
    assert_eq!(crate::mux::tagged(&agent.pane, "tried"), second);
    drop(input);
    look(&second);
    assert_eq!((crate::mux::tagged(&agent.pane, "tried"), on()), (String::new(), right.clone()));
    // an answer that was refused leaves the mark of the one before it, and never takes a later one's place
    let mine = answers(&agent.pane, &a, "one");
    refused(&agent.pane, &mine, &right);
    assert_eq!(on(), right);
    refused(&agent.pane, &mine, "");
    assert_eq!(on(), right);
    // gone to another tab from here
    agent.put("mode", "next");
    agent.hook("four");
    let next = agent.asks();
    leaves(&agent.pane, agent.agent, &next).unwrap();
    assert!(on() != right && marks(&on(), &next) && !marks(&on(), &a));
}

#[test]
fn a_question_is_held_by_its_name_or_by_its_box() {
    // the name, the words, what the box draws
    for now in ["a w d", "a w cut", "b w d", "- w d", "@b w d"] { assert!(still_answered("a w d", now), "{now}"); }
    for now in ["a x d", "b w e", "- w e", ""] { assert!(!still_answered("a w d", now), "{now}"); }
    assert!(still_answered("- w d", "- w d") && !still_answered("- w d", "- w e"));
    assert!(still_answered("@a w d", "@a w d") && !still_answered("@a w d", "@b w d"), "an agy's next call");
    // an edit taller than its window: another change is another question, one that isn't known may be the same
    for now in ["b w !one", "b w !", "a w !two"] { assert!(still_answered("a w !one", now), "{now}"); }
    assert!(still_answered("a w !", "b w !one") && !still_answered("a w !one", "b w !two") && !still_answered("a w !", "b w d"));
    // (whose answer it was, and which, says nothing of the question)
    assert!(still_answered("a w d me.1", "a w d") && !still_answered("a w d me.1", "a x d"));
}

#[cfg(test)]
fn ticks_and_a_notice_are_held_by_what_answers_them(dir: &std::path::Path) {
    let colour = |bar: &str, what: &str| format!("{bar}\nWhich {what}?\n❯ 1. Red\n  2. Green\n  3. Type something.\n────────\n  4. Chat about this\nEnter to select · ↑/↓ to navigate · Esc to cancel\n");
    // (once it is ticked the mark is on Submit, where Enter answers)
    let fruit = |tick: &str| format!("Which fruits?\n{} 1. [{tick}] Apple\n  2. [ ] Banana\n  3. [ ] Type something\n{}  Submit\n────────\n  4. Chat about this\nEnter to select · ↑/↓ to navigate · Esc to cancel\n", if tick == " " { "❯" } else { " " }, if tick == " " { "   " } else { "❯" });
    let agent = Late::new(dir, "claude", json!({
        "asked": [colour("←  ☐ Wall  ☐ Door  ✔ Submit  →", "wall")], "door": [colour("←  ☒ Wall  ☐ Door  ✔ Submit  →", "door")],
        "fruit": [fruit(" ")], "ticked": [fruit("✔")], "gone": ["Working"],
        "notice": [format!("{AUTO_NOTICE}\nThe check isn't getting through.\nYou can stay in auto mode and approve each action.\nenter to stay in auto mode · shift+tab to leave for accept edits mode and stop · esc to cancel")],
    }));
    agent.hook("one");
    agent.put("reads", "");
    // two questions in one call have one name
    agent.put("then", "door");
    let _ = agent.answer(&agent.asks(), 1);
    agent.typed("1");
    let _ = agent.answer(&agent.asks(), 2);
    agent.typed("12");
    // a tick that isn't confirmed leaves it open
    agent.put("mode", "fruit");
    agent.hook("two");
    assert!(agent.answer(&agent.asks(), 1).unwrap_err().contains("confirm the selection"));
    agent.typed("121");
    agent.put("then", "ticked");
    let said = agent.answer(&agent.asks(), 1);
    std::thread::sleep(Duration::from_millis(500));
    let keys = std::fs::read_to_string(agent.own.join("keys")).unwrap();
    assert!(keys.starts_with("1211") && keys.ends_with('\r'), "{keys:?} {said:?}");
    // the notice's Enter is an answer: read late, a second one would allow what comes next
    agent.put("mode", "notice");
    agent.hook("three");
    std::fs::remove_file(agent.own.join("reads")).unwrap();
    let notice = agent.asks();
    assert!(auto_notice(&notice));
    assert!(agent.answer(&notice, 1).unwrap_err().contains("still shows its notice"));
    assert_eq!(agent.answer(&notice, 1), Err(ANSWERED.to_string()));
    agent.put("reads", "");
    assert_eq!(agent.answer(&notice, 1), Err(ANSWERED.to_string()));
    agent.typed(&format!("{keys}\r"));
}

/// One loses its editor after the paste; the other keeps the editor but misses the paste.
#[cfg(test)]
fn write_ins_wait_for_the_words_in_the_same_field(dir: &std::path::Path) {
    let agy = "────────────────\nQuestion\n────────────────\nQuestion 1/1: Which fruit?\n\n> 1. Apple\n  2. Pear\n  3. Write-in...\n\n  ↑/↓ Navigate · enter Select · esc Skip\nesc to cancel   auto · model · low\n";
    let claude = "Which fruit?\n❯ 1. Apple\n  2. Pear\n  3. Type something.\nEnter to select · ↑/↓ to navigate · Esc to cancel\n";
    let base = dir.join(".gemini/antigravity-cli");
    let logs = base.join("brain/fruit/.system_generated/logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::create_dir_all(base.join("presence")).unwrap();
    std::fs::write(logs.join("transcript.jsonl"), json!({"step_index": 1, "type":"PLANNER_RESPONSE",
        "tool_calls":[{"name":"ask_question","args":{"questions":[{"question":"Which fruit?"}]}}]}).to_string()).unwrap();
    for (kind, ask, mark, takes) in [("agy", agy, ">", false), ("claude", claude, "❯", false), ("agy", agy, ">", true)] {
        let field = ask.replace(&format!("{mark} 1."), "  1.").replace("  3.", &format!("{mark} 3."));
        let next = if takes { field.replace("Write-in...", "plum") }
            else if kind == "agy" { ask.replace("Which fruit?", "Go ahead?").replace("Apple", "Yes") } else { field.clone() };
        let mut frames = json!({"asked": [ask], "field": [field], "next": [next]});
        if kind == "agy" { frames["lock"] = json!(base.join("presence/fruit.lock")); }
        let agent = Late::new(dir, kind, frames);
        if kind == "claude" { agent.hook("fruit"); }
        agent.put("after", "next");
        agent.put("then", "field");
        agent.put("reads", "");
        let asked = agent.asks();
        if kind == "agy" { assert!(leave::called(&agent.pane, &asked).is_some()); }
        let said = reply(&agent.pane, kind, &asked, &Reply::Words("plum".into()));
        agent.typed(if takes { "3plum\r" } else { "3plum" });
        assert_eq!(said.is_ok(), takes, "{kind}: {said:?}");
    }
    // grok's plan has an identifiable editor. Keep it, but never submit the same words under a different plan.
    let review = |plan: &str, words: &str, keys: &str| format!("  │ {plan} │\n  ╰──────────╯\n  ╭──────────╮\n  │ ❯ {words} │\n  ╰───────── model · plan approval ─╯\n  {keys}\n");
    let asked = review("Plant", "", "a:approve  │  Tab:prompt");
    let field = review("Plant", "", "Tab:plan  │  Esc:back");
    for (plan, takes) in [("Plant", true), ("Pick", false)] {
        let next = review(plan, "plum", "Tab:plan  │  Esc:back");
        let agent = Late::new(dir, "grok", json!({"asked": [asked], "field": [field], "next": [next]}));
        agent.put("after", "next");
        agent.put("then", "field");
        agent.put("reads", "");
        let said = reply(&agent.pane, "grok", &agent.asks(), &Reply::Words("plum".into()));
        agent.typed(if takes { "splum\r" } else { "splum" });
        assert_eq!(said.is_ok(), takes, "{plan}: {said:?}");
    }
}

/// A comment takes as many rows in claude's field as it needs. Enter goes only where all of it stands there, the mark on its row.
#[cfg(test)]
fn a_long_comment_on_claudes_plan_goes(dir: &std::path::Path) {
    let plan = |on: u64, rows: &[String]| {
        let mark = |n| if n == on { "❯" } else { " " };
        format!("{}\n   Ready to code?\n   Here is Claude's plan:\n\n   1. Dig the bed\n   2. Water it\n\n  ────────────\n   Would you like to proceed?\n\n   {} 1. Yes, and use auto mode\n   {} 2. Yes, manually approve edits\n   {} 3. {}\n        shift+tab to approve with this feedback\n\n   ctrl+g to edit in Nvim · ~/.claude/plans/shop.md · esc to cancel",
            "▔".repeat(100), mark(1), mark(2), mark(3), rows.join("\n        "))
    };
    let empty = ["Tell Claude what to change".to_string()];
    // its rows; the row marked once it stands there, and how many of its rows are missing
    for (n, on, missing) in [(1, 3, 0), (3, 3, 0), (8, 3, 0), (8, 1, 0), (8, 3, 1)] {
        let rows: Vec<String> = (1..=n).map(|i| format!("bed {i} first,")).collect();
        let text = rows.join(" ");
        let agent = Late::new(dir, "claude", json!({"asked": [plan(1, &empty)], "field": [plan(3, &empty)], "words": [plan(on, &rows[..n - missing])]}));
        agent.hook("plan");
        agent.put("then", "field");
        agent.put("reads", "");
        let asked = agent.asks();
        let said = std::thread::scope(|t| {
            let said = t.spawn(|| reply(&agent.pane, "claude", &asked, &Reply::Words(text.clone())));
            while agent.own.join("then").exists() && !said.is_finished() { std::thread::sleep(Duration::from_millis(5)); }
            agent.put("then", "words");
            said.join().unwrap()
        });
        let goes = on == 3 && missing == 0;
        assert_eq!(said.is_ok(), goes, "{n} {on} {missing}: {said:?}\n{}", crate::mux::capture(&agent.pane));
        agent.typed(&format!("3{text}{}", if goes { "\r" } else { "" }));
    }
}

fn written(before: &Asks, after: &Asks, n: u64, text: &str) -> bool {
    if after.selected != n || text.trim().is_empty() || same_content(before, after) { return false; }
    let mut expected = before.clone();
    let Some(option) = expected.options.get_mut(n as usize - 1) else { return false };
    *option = text.trim().to_owned();
    same_content(&expected, after)
}

#[test]
fn only_a_folders_trust_can_come_before_the_task() {
    let trusts = |agent: &str, screen: &str| trusts_a_folder(agent, &on_screen(agent, screen).unwrap());
    assert!(trusts("agy", "Accessing workspace:\n/tmp/k/r\nDo you trust the contents of this project?\nAntigravity CLI requires permission to read, edit, and execute files here.\n> Yes, I trust this folder\n  No, exit\n  ↑/↓ Navigate · enter Confirm\n                    auto · Gemini 4 Neon · low\n"));
    assert!(trusts("codex", "  Folder access\n  /tmp/k/tally\n  Trust this folder? Codex can read, edit, and run files here.\n› 1. Trust and continue\n  2. Back to Agent Command Center\n  enter continue · esc back · ⌃c quit\n"));
    assert!(trusts("claude", " Quick safety check: Is this a project you created or one you trust?\n\n ❯ No, exit\n   Yes, I trust this folder\n\n Enter to confirm · Esc to cancel\n"));
    // a command that says the words, and one of its other questions
    assert!(!trusts("codex", "  Would you like to run the following command?\n\n  $ echo Trust this folder?\n\n› 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel\n"));
    assert!(!trusts("agy", "────────\nRequesting permission for:\n   echo Do you trust the contents of this project?\n\nRun this command?\n> 1. Yes, run command\n  2. No, cancel\n\n  ↑/↓ Navigate · enter Confirm\nesc to cancel          auto · Gemini Neon · high\n"));
}

#[test]
fn only_an_expected_redraw_can_advance_a_pane_counter() {
    let stamp = |s: &str, n| Appearance { owner: s.into(), generation: n, called: false, still: false };
    let old = stamp("pane", Some(12));
    assert!(old.accepts(&old, false));
    assert!(old.accepts(&stamp("pane", Some(13)), true));
    assert!(!old.accepts(&stamp("pane", Some(13)), false));
    assert!(!old.accepts(&stamp("pane", Some(14)), true));
    assert!(!old.accepts(&stamp("other", Some(13)), true));
    assert!(!stamp("one", None).accepts(&stamp("two", None), true));
}

#[test]
fn a_yes_is_to_the_command_and_folder_it_was_shown_with() {
    let shown = |command: &str, cwd: &str| json!({"request": "one-hook", "text": "Run it?", "options": ["Yes", "No"], "whole": true, "command": command, "cwd": cwd});
    let first = shown("ls build", "~/shop");
    assert!(unchanged(&first, &first));
    assert!(!unchanged(&first, &shown("rm -rf build", "~/shop")) && !unchanged(&first, &shown("ls build", "~")));
}

#[test]
fn an_agys_question_is_the_same_however_often_it_is_drawn() {
    let drawn = |agent: &str, n| Appearance { owner: "p".into(), generation: Some(n), called: false, still: false }.about(agent, None);
    assert_eq!(drawn("agy", 1).nonce(), drawn("agy", 2).nonce());
    assert!(!drawn("agy", 1).called, "and still nobody knows which it is: not offered elsewhere");
    assert_ne!(drawn("pi", 1).nonce(), drawn("pi", 2).nonce());
}

#[test]
fn a_lettered_answer_without_a_known_editor_stays_in_terminal() {
    let screen = "  ┃  Which color do you prefer?\n  ┃\n  ┃  1 (○) Red\n  ┃  2 (○) Blue\n  ┃  z (○) Type your answer here\n  ┃\n  ┃  ↑/↓ navigate · y copy     Enter:submit\n";
    let a = on_screen("grok", screen).unwrap();
    assert_eq!(a.options, ["Red", "Blue"]);
    assert_eq!(a.own, "z");
    assert!(terminal_write_in(&a, "grok"));
    assert_eq!(own_key(&a, "grok"), None);
    assert_eq!(describe(&a, "grok")["custom"], false);
    let plan = Asks { text: mallee_driver::asks::GROK_PLAN.into(), own: "s".into(), ..Default::default() };
    assert_eq!(own_key(&plan, "grok").as_deref(), Some("s"));
}

#[test]
fn groks_review_is_the_same_question_however_often_it_is_drawn() {
    let at = |n| Appearance { owner: "p:grok".into(), generation: Some(n), called: false, still: false };
    let review = Asks { text: mallee_driver::asks::GROK_PLAN.into(), ..Default::default() };
    let other = Asks { text: "Allow this?".into(), ..Default::default() };
    assert_eq!(steady(at(1), &review), steady(at(9), &review));
    assert_ne!(steady(at(1), &other), steady(at(9), &other));
    // words go in only once its prompt is in hand
    assert!(takes_words(Some(&review)));
    assert!(!takes_words(Some(&Asks { own: "s".into(), ..review })), "a would approve");
    assert!(!takes_words(Some(&other)) && !takes_words(None));
}

#[test]
fn a_wire_answer_token_keeps_the_targets_final_spaces() {
    let shown = |pane: &str, path: &str| {
        let a = Asks { text: format!("Allow it? Delete\npath: {path}"), options: vec!["Yes".into(), "No".into()], ..Default::default() };
        shown_id(pane, "grok", &a, Some("1")).unwrap()
    };
    assert_ne!(shown("w-a12345", "/work/a"), shown("w-a12345", "/work/a "));
    assert_eq!(shown("%1", "/work/a"), shown("%1", "/work/a "));
}

#[test]
fn an_approval_is_for_the_command_its_box_draws() {
    let screen = |command: &str| format!("  Would you like to run the following command?\n\n  $ {command}\n\n› 1. Yes, proceed (y)\n  2. Yes, and don't ask again for this command (a)\n  3. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel\n");
    let codex = |command: &str| on_screen("codex", &screen(command)).unwrap();
    let id = |a: &Asks| prompt_id(a, "codex", "one hook");
    let (a, b) = (codex("ls build"), codex("rm -rf build"));
    assert!(a.text.lines().next() == b.text.lines().next() && a.options == b.options);
    assert!(!same_content(&a, &b) && id(&a) != id(&b), "a late answer to the first is none to the second");
    // wrapped at another width it is the same question
    let wrapped = on_screen("codex", &screen("ls\n    build").replace("again for", "again\n     for")).unwrap();
    assert!(id(&a) == id(&wrapped) && same_content(&a, &wrapped) && same_content(&wrapped, &a));
    for (one, other) in [("rm -rf /tmp/a", "rm -rf / tmp/a"), ("cat a |\n  sh", "cat a\n  sh")] { assert!(!same_content(&codex(one), &codex(other)), "{one}"); }
    // with only the id, a space counts too, and so does whose question it is
    let shown = |pane: &str, command: &str| shown_id(pane, "codex", &codex(command), Some("one hook"));
    assert_eq!(shown("%1", "rm -rf /tmp"), shown("%1", "rm -rf /t\nmp"), "broken inside a word");
    assert!(shown("%1", "rm -rf /tmp") != shown("%1", "rm -rf / tmp") && shown("%1", "ls") != shown("%2", "ls"));
    assert!(a.text.ends_with("\n$ ls build"), "told with the question: {}", a.text);
    let hidden = codex("ls \u{202e}build");
    assert!(hidden.text.ends_with("\n$ ls \\u{202e}build") && !same_content(&a, &hidden), "{}", hidden.text);
    let grok = on_screen("grok", "   ›  Tidy up\n   │ ls \u{202e}build\n   2 (●) Yes, proceed\n   3 (○) No, reject\n   2/3:select  │  Tab:next option\n").unwrap();
    assert!(grok.text.starts_with("grok asks to: Tidy up") && grok.text.contains("ls \\u{202e}build"), "{}", grok.text);
    let own = on_screen("claude", " Which emoji do you allow?\n\n ❯ 1. 👩\u{200d}💻\n   2. None\n   3. Type something.\n\n Enter to select · ↑/↓ to navigate · Esc to cancel\n").unwrap();
    assert_eq!(own.options[0], "👩\u{200d}💻", "claude's own question stays as its transcript has it");
    let cut = on_screen("codex", "  rm -rf build\n\n› 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel\n").unwrap();
    assert!(mallee_driver::asks::unread("codex", &cut) && mallee_driver::asks::unread("codex", &codex("cargo test …")) && !mallee_driver::asks::cut("codex", &a) && mallee_driver::asks::unread("codex", &a));
}

#[test]
fn a_request_that_is_not_read_whole_has_one_no() {
    let ask = |options: &[&str], text: &str| Asks { text: text.into(), options: options.iter().map(|o| o.to_string()).collect(), numbered: true, ..Default::default() };
    let tool = ["Allow", "Allow for this session", "Cancel"];
    for (agent, a, want) in [
        ("claude", ask(&["Yes", "Yes, and don't ask again", "No, and tell Claude what to do differently (esc)"], "Bash command\nrm …\nDo you want to proceed?"), Some(3)),
        ("codex", ask(&["Yes, proceed (y)", "No, and tell Codex what to do differently (esc)"], "Would you like to run the following command?"), Some(2)),
        ("codex", ask(&tool, "Allow shop to run tool \"refund\"?"), Some(3)),
        // its list scrolled, or a question of its own with such a choice
        ("codex", ask(&tool[..2], "Allow shop to run tool \"refund\"?"), None),
        ("codex", ask(&["Keep", "Cancel"], "Which?"), None),
        ("opencode", ask(&["Allow once", "Always allow", "Reject"], "Allow $ ls"), Some(3)),
        ("grok", ask(&["Yes, proceed", "No, reject"], "grok asks to go on"), None),
        // a no in words known here, but not that Escape says it
        ("agy", ask(&["Yes, run command", "No, cancel"], "Requesting permission for:\nrm …\n\nRun this command?"), None),
        ("agy", ask(&["Yes, allow access", "No, deny access"], "Allow access to this file?"), None),
        ("pi", ask(&["Yes", "No"], "Do you want to proceed?"), None),
    ] {
        assert_eq!(no(agent, &a), want, "{agent} {a:?}");
        assert!(want.is_none_or(|n| !crate::sub::grants(&a, n)), "{agent} {a:?}");
    }
    let tabs = Asks { tabs: vec![("Q1".into(), false), ("Q2".into(), false)], ..ask(&tool, "Allow shop to run tool \"refund\"?") };
    assert_eq!(no("codex", &tabs), None);
}

#[test]
fn prompt_identity_includes_the_keys_layout_and_selection_mode() {
    let a = Asks { text: "Approve?".into(), options: vec!["Yes".into(), "No".into()], ..Default::default() };
    let id = |q: &Asks| prompt_id(q, "claude", "1");
    assert_ne!(id(&a), prompt_id(&a, "claude", "2"));
    assert_eq!(id(&a), id(&Asks { selected: 2, ..a.clone() }));
    for changed in [
        Asks { numbered: true, ..a.clone() }, Asks { across: true, ..a.clone() },
        Asks { keys: vec!["y".into(), "n".into()], ..a.clone() },
        Asks { ticked: vec![false, true], ..a.clone() },
        Asks { tabs: vec![("Build".into(), false)], ..a.clone() }, Asks { tab: 1, ..a.clone() },
    ] {
        assert!(!same(&a, &changed));
        assert_ne!(id(&a), id(&changed));
    }
}

#[test]
fn matching_questions_stay_on_the_current_tab() {
    let mut a = Asks { text: "Which?".into(), options: vec!["All".into()],
        tabs: vec![("Client".into(), false), ("Server".into(), false)], ..Default::default() };
    let questions = json!([
        {"question":"Which?", "options":[{"label":"All", "description":"Client files"}]},
        {"question":"Which?", "options":[{"label":"All", "description":"Server files"}]}
    ]);
    let mut uncertain = a.clone();
    mallee_driver::asks::as_asked(&mut uncertain, questions.as_array().unwrap());
    assert!(uncertain.ambiguous_tab);
    assert!(uncertain.notes.is_empty(), "completion marks cannot tell which unfinished tab the user navigated to");
    assert!(describe(&uncertain, "claude")["tabs"].as_array().unwrap().is_empty());
    let first = prompt_id(&a, "claude", "request");
    a.tabs[0].1 = true;
    let changed = prompt_id(&a, "claude", "request");
    a.tab = 1;
    mallee_driver::asks::as_asked(&mut a, questions.as_array().unwrap());
    assert_eq!(a.tab, 1);
    assert!(a.ambiguous_tab, "a completed tab may still be selected");
    assert!(a.notes.is_empty());
    a.text = "Server?".into();
    let mut distinct = questions;
    distinct[1]["question"] = json!("Server?");
    mallee_driver::asks::as_asked(&mut a, distinct.as_array().unwrap());
    assert!(!a.ambiguous_tab);
    assert_eq!(a.notes, ["Server files"]);
    assert_ne!(first, changed);
}

#[test]
fn two_tabs_can_ask_the_same_question() {
    let a = Asks { tabs: vec![("Client".into(), false), ("Server".into(), false)], ticked: vec![false], ..Default::default() };
    let mut b = a.clone();
    b.ticked[0] = true;
    b.tabs[0].1 = true;
    b.selected = 1;
    assert!(same(&a, &b));
    b.tab = 1;
    assert!(!same(&a, &b));
    b.tab = 0;
    b.keys.push("a".into());
    assert!(!same(&a, &b));
    b.keys.clear();
    b.notes.push("All worktrees".into());
    assert!(!same(&a, &b));
}

#[test]
fn replies_follow_the_question_and_the_final_selection() {
    let mut a = Asks { text: "Where?".into(), options: vec!["Here".into(), "There".into(), "Type something.".into()], ..Default::default() };
    let q = describe(&a, "claude");
    let replacement = Asks { prompt: Some("new".into()), ..a.clone() };
    assert!(!same(&a, &replacement));
    assert!(Reply::read(&json!({"question":q,"n":[1]}), &describe(&replacement, "claude")).is_err());
    assert!(reply("", "claude", &a, &Reply::Choices(vec![1])).unwrap_err().contains("Terminal"));
    assert_eq!(q["write_in"], 3);
    assert_eq!(Reply::read(&json!({"question":q,"text":"2"}), &q), Ok(Reply::Words("2".into())));
    assert_eq!(Reply::cli("Here, but wait", &a), Ok(Reply::Words("Here, but wait".into())));
    assert!(Reply::read(&json!({"question":q,"n":[1,"2"]}), &q).is_err());
    assert!(Reply::read(&json!({"question":q,"n":[1]}), &json!({"text":"Next"})).is_err());
    assert!(changes(&a, &[1, 2]).is_err());
    a.ticked = vec![true, false, false];
    assert_eq!(changes(&a, &[1, 2]).unwrap(), [2]);
    assert_eq!(changes(&a, &[2]).unwrap(), [1, 2]);
    assert!(changes(&a, &[1]).unwrap().is_empty());
    for ns in [vec![], vec![0], vec![4], vec![2, 2]] { assert!(changes(&a, &ns).is_err()); }
}

/// One click toggles a checkbox rather than submitting the whole checklist.
pub(crate) fn pick(pane: &str, agent: &str, a: &Asks, n: u64) -> Result<(), String> {
    if !a.ticked.is_empty() && crate::wired::is(pane) { return Err("Several can be chosen here: type them, separated by \", \".".into()); }
    if !a.ticked.is_empty() {
        let _input = crate::mux::input(pane)?;
        return toggle(pane, agent, a, n);
    }
    reply(pane, agent, a, &Reply::Choices(vec![n]))
}

fn toggle(pane: &str, agent: &str, a: &Asks, n: u64) -> Result<(), String> {
    if n == 0 || n > a.ticked.len() as u64 { return Err("Missing checkbox".into()); }
    if current(pane, agent, a)?.ticked != a.ticked { return Err("The selection changed. Review the choices.".into()); }
    if n > 9 { return Err(mallee_driver::asks::PAST_NINE.into()); }
    if waits_for_agent(pane, agent, a) { return Err(ANSWERED.into()); }
    let keys = mallee_driver::asks::keys(a, n);
    Prompt::new(pane, agent, a)?.keys(&[&keys[0]], false)
}

const AUTO_NOTICE: &str = "Auto mode can't check actions in this session";

pub fn auto_notice(a: &Asks) -> bool {
    a.text.starts_with(AUTO_NOTICE) && a.keys == ["Enter", "Escape"] && a.options.len() == 2
}

fn has_notice(text: &str) -> bool { squeezed(text).contains(&squeezed(AUTO_NOTICE)) }

/// The notice, which changes what is allowed from then on, or the approval that follows it.
pub fn unchecked(a: &Asks) -> bool { has_notice(&a.text) }

/// The approval that follows the notice also explicitly requires the person to check the action.
pub fn manual_only(a: &Asks) -> bool {
    a.ambiguous_tab || unchecked(a)
}

/// The unnumbered notice precedes the command approval. Leave permission changes in Terminal.
pub(crate) fn on_screen(agent: &str, screen: &str) -> Option<Asks> {
    // codex's numbered question keeps a box for its note, and knows its own foot
    if agent == "codex" && let Some(a) = codex::on_screen(screen) { return Some(a); }
    if agent == "codex" && mallee_driver::asks::ultra_box(screen) { return None; }
    let screen = &mallee_driver::asks::beside_box(agent, screen)?;
    if agent == "claude" && let Some((_, notice)) = screen.rsplit_once(AUTO_NOTICE) {
        let content = notice.split_whitespace().collect::<Vec<_>>().join(" ");
        if content.ends_with("enter to stay in auto mode · shift+tab to leave for accept edits mode and stop · esc to cancel")
            && let Some((reason, _)) = content.split_once(" You can stay in auto mode") {
            return Some(Asks {
                text: format!("{AUTO_NOTICE}\n{reason}\nChange modes in Terminal."),
                options: vec!["Stay in auto mode".into(), "Cancel".into()],
                notes: vec!["Review each action yourself.".into(), String::new()],
                keys: vec!["Enter".into(), "Escape".into()],
                selected: 1, ..Default::default()
            });
        }
    }
    let mut a = mallee_driver::asks::by(agent, screen)?;
    // asking leave, it is shown to the letter wherever it is drawn: with what a screen would hide. By its words alone
    // one of claude's own questions can look so, and that is compared with its transcript
    if mallee_driver::asks::approval(agent, &a) || agent != "claude" && crate::sub::permission(&a) {
        // With the top of the approval off screen the driver may keep only the last question.
        if agent == "claude" && a.drawn.is_empty() && !unchecked(&a) && has_notice(screen) {
            a.text = format!("{AUTO_NOTICE}\n{}", a.text);
        }
        for said in std::iter::once(&mut a.text).chain(&mut a.options).chain(&mut a.notes) { *said = visible(said); }
    }
    Some(a)
}

/// Before anything is typed on a screen with no draft on it: whether it may be asking, where on_screen says only
/// what surely is. A question drawn beside the message box counts. agy's lists do not: its chooser has its own keys.
pub(crate) fn may_ask(agent: &str, screen: &str) -> bool {
    on_screen(agent, screen).is_some() || (agent != "agy" && mallee_driver::asks::on(screen).is_some())
}

#[test]
fn a_message_sent_to_codex_at_ultra_is_no_question() {
    // its box filled, no rules round it: a message of two lines, one that is a list, and a draft in the box
    let at_work = |sent: &str, draft: &str| format!("{sent}\n\n• Working (3s • esc to interrupt)\n\n\n» {draft}\n\n  GPT-6.3-Astra ultra · ~/shop\n");
    for screen in [at_work("› Water the beds\n  and the roses", "Ask Codex to do anything"), at_work("› 1. Water\n  2. Weed", "Ask Codex to do anything"), at_work("› 1. Water\n  2. Weed", "Then sweep")] {
        assert!(mallee_driver::asks::by("codex", &screen).is_some(), "read alone it looks like one: {screen}");
        assert_eq!(on_screen("codex", &screen), None, "{screen}");
    }
    // a line of its reply that begins as that box does hides no question
    let asked = "» as said\n\n  Water which?\n\n› 1. Beds\n  2. Roses\n\n  tab to add notes | enter to submit answer | esc to interrupt\n";
    assert_eq!(on_screen("codex", asked).unwrap().options.len(), 2);
}

#[test]
fn a_numbered_list_said_to_agy_is_no_question() {
    let rule = "─".repeat(40);
    let list = "> 1. A first point long enough to wrap over the\n  end of its line\n  2. A second point\n";
    let draft = format!("  Done.\n{rule}\n{list}{rule}\n   auto · Gemini Neon · high\n");
    let sent = format!("{rule}\n{list}⣯  Running command... 10s\n{rule}\n>\n{rule}\nesc to cancel   auto · Gemini Neon · high\n");
    for screen in [draft, sent] { assert_eq!(on_screen("agy", &screen), None, "{screen}"); }
    let asked = format!("{rule}\n{list}Question\n{rule}\nQuestion 1/1: Which fruit do you like?\n\n> 1. apple\n  2. pear\n  3. Write-in...\n\n  ↑/↓ Navigate · enter Select · esc Skip\nesc to cancel   auto · Gemini Neon · high\n");
    assert_eq!(on_screen("agy", &asked).unwrap().options, ["apple", "pear", "Write-in..."]);
}

/// What a pane's screen asks; claude's own question as it asked it, where its transcript has it.
pub fn on_pane(pane: &str, agent: &str, screen: &str) -> Option<Asks> {
    let asks = parse(pane, agent, screen);
    seen_gone(pane, agent, screen, asks.as_ref());
    let mut a = asks?;
    // (its conversation first: a /clear between the two gives the old one, and the answer is refused)
    let conv = conversation(pane, agent);
    let id = identity(pane, agent, &a);
    if !id.as_ref().is_some_and(|(_, called)| *called) { a.conv = conv; }
    a.prompt = id.map(|(id, _)| id);
    Some(a)
}

fn parse(pane: &str, agent: &str, screen: &str) -> Option<Asks> {
    let mut a = on_screen(agent, screen)?;
    if auto_notice(&a) { return Some(a); }
    if agent == "claude" {
        // a line of its command can look like the bar over several questions, and none of these was asked
        if mallee_driver::asks::approval(agent, &a) { return Some(a); }
        a.tabs = mallee_driver::asks::tabs(screen);
        if a.options.first().is_some_and(|o| o == "Submit answers") {
            a.tab = a.tabs.len();
            return Some(a);
        }
        a.tab = a.tabs.iter().position(|(_, done)| !done).unwrap_or(0);
        mallee_driver::asks::as_asked(&mut a, &crate::readers::claude::open_questions(&crate::mux::tagged(pane, "session")));
    }
    Some(a)
}

#[test]
fn a_codex_question_in_an_approvals_words_can_be_answered() {
    let card = "  Question 1/1 (1 unanswered)\n  Do you want to keep the old API?\n\n  › 1. Yes (Recommended)  Nothing breaks.\n    2. No                 Less to keep.\n\n  tab to add notes | enter to submit answer | esc to interrupt\n";
    let a = on_screen("codex", card).unwrap();
    assert!(a.own == "Tab" && !mallee_driver::asks::unread("codex", &a), "{a:?}");
    // the same card asking leave for a tool: whether it shows all the tool is given, nobody has seen
    let card = "  Question 1/1 (1 unanswered)\n  Allow shop to run tool \"refund\"?\n\n  › 1. Allow                   Run the tool and continue.\n    2. Allow for this session  Run the tool and remember this choice for this session.\n    3. Cancel                  Cancel this tool call.\n\n  tab to add notes | enter to submit answer | esc to interrupt\n";
    // whole, and in a window so low that its list has scrolled
    for card in [card.to_string(), card.replace("    3. Cancel                  Cancel this tool call.\n", "")] {
        let tool = on_screen("codex", &card).unwrap();
        assert!(tool.own == "Tab" && mallee_driver::asks::unread("codex", &tool), "{tool:?}");
    }
}

#[test]
fn a_list_agy_wrote_is_never_offered_as_choices() {
    let rule = "─".repeat(40);
    let rest = format!("{rule}\n> Review it.\n\n  Sent 2 items:\n  1. Fix the id.\n  2. Order the sections.\n  Press enter to open them.\n{rule}\n>\n{rule}\n? for shortcuts          auto · Gemini Neon · high\n");
    assert!(mallee_driver::asks::on(&rest).is_some() && on_screen("agy", &rest).is_none());
    let asks = "Allow access to this file?\n\n> 1. Yes, allow access\n  2. No, deny access\n\n  ↑/↓ Navigate\nesc to cancel          auto · Gemini Neon · high\n";
    assert_eq!(on_screen("agy", asks).unwrap().options.len(), 2);
}

#[test]
fn auto_check_notice_only_offers_staying_or_cancelling() {
    let screen = format!("{AUTO_NOTICE}\nThe check isn't getting through.\nYou can stay in auto mode and approve each action.\n\
        enter to stay in auto mode · shift+tab to leave for accept edits mode and stop · esc to cancel");
    let a = on_screen("claude", &screen).unwrap();
    assert!(auto_notice(&a));
    assert!(manual_only(&a));
    assert!(manual_only(&Asks { text: format!("Bash command\n{AUTO_NOTICE}, so this one needs your approval"), ..Default::default() }));
    assert_eq!(a.options, ["Stay in auto mode", "Cancel"]);
    assert!(on_screen("codex", &screen).is_none());
    assert!(on_screen("claude", &format!("{screen}\n❯ ")).is_none());
}

#[cfg(test)]
mod wired_answers {
    use super::*;

    #[test]
    fn an_answer_to_a_thread_with_no_terminal_goes_over_its_protocol() {
        let (id, dir) = crate::wired::fresh().unwrap();
        let asked = serde_json::json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "ls"}}});
        std::fs::write(dir.join("out.jsonl"), format!("{asked}\n")).unwrap();
        std::fs::write(dir.join("in.jsonl"), "").unwrap();
        crate::wired::open(&id, &[("mallee_agent", "claude")]).unwrap();
        let q = mallee_driver::wire::at(&dir).pending(&dir).unwrap();
        let shown = Asks { prompt: Some(q.id), ..q.asks };
        reply(&id, "claude", &shown, &Reply::Choices(vec![2])).unwrap();
        assert!(std::fs::read_to_string(dir.join("in.jsonl")).unwrap().contains("control_response"));
        // once: it asks nothing any more
        assert!(reply(&id, "claude", &shown, &Reply::Choices(vec![1])).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
