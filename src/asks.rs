//! What an agent's screen asks, and the keys that answer it, are mallee-driver's, pressed on the pane
//! through mallee-mux; mallee adds claude's own question as its transcript has it, found by the session
//! its hooks label the pane with.

pub use mallee_driver::asks::{on, own_key};
mod codex;
pub use codex::takes_note;
use mallee_driver::Asks;
use serde_json::{Value, json};
use std::time::Duration;

/// The same question and one-based option numbers serve threads and subs.
pub fn describe(a: &Asks, agent: &str) -> Value {
    let tabs: Vec<_> = a.tabs.iter().filter(|_| !a.ambiguous_tab).map(|(name, done)| json!({"name": name, "done": done})).collect();
    let own = own_key(a, agent);
    json!({"prompt": a.prompt, "text": a.text, "options": a.options, "notes": a.notes, "selected": a.selected,
        "multi": !a.ticked.is_empty(), "ticked": a.ticked, "tabs": tabs, "tab": a.tab,
        "custom": own.is_some(), "write_in": own.and_then(|k| k.parse::<usize>().ok())})
}

#[derive(Debug, PartialEq)]
pub enum Reply {
    Choices(Vec<u64>),
    Words(String),
    Note(u64, String),
}

impl Reply {
    pub fn read(params: &Value, current: &Value) -> Result<Self, String> {
        if let Some(asked) = params.get("question") {
            // A moving cursor or different ticks don't change the question itself.
            if ["request", "prompt", "text", "options", "notes", "multi", "tab", "tabs"].iter().any(|&k| asked[k] != current[k]) {
                return Err("The question changed. Check the new choices before answering.".into());
            }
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
    a.prompt == b.prompt && same_content(a, b)
}

fn same_content(a: &Asks, b: &Asks) -> bool {
    a.text == b.text && a.options == b.options && a.notes == b.notes
        && a.numbered == b.numbered && a.keys == b.keys && a.own == b.own && a.across == b.across
        && a.tab == b.tab && a.ambiguous_tab == b.ambiguous_tab && a.ticked.is_empty() == b.ticked.is_empty()
        && a.tabs.iter().map(|t| &t.0).eq(b.tabs.iter().map(|t| &t.0))
}

pub fn quick_choice(a: &Asks, agent: &str, n: u64) -> bool {
    (1..=9).contains(&a.options.len()) && (1..=a.options.len() as u64).contains(&n)
        && a.ticked.is_empty() && a.tabs.is_empty() && own_key(a, agent) != Some(n.to_string())
}

// A permission hook identifies the same prompt through cosmetic redraws. Otherwise use
// the pane's output counter, which changes even if identical prompts arrive between polls.
pub(crate) fn permission(pane: &str) -> Option<String> {
    use crate::mux;
    if mux::tagged(pane, "state") == "asks" {
        let request = mux::tagged(pane, "permission");
        if !request.is_empty() { return Some(request); }
    }
    None
}

fn appearance(pane: &str) -> Option<String> {
    if let Some(nonce) = permission(pane) { return Some(nonce); }
    if crate::mux::under() != mallee_mux::Mux::Tmux { return None; }
    let stamp = crate::tmux::run(&["display", "-p", "-t", pane, "#{pid}:#{pane_pid}:#{pane_output_generation}"]).ok()?;
    let stamp = stamp.trim_end();
    let (_, generation) = stamp.rsplit_once(':')?;
    generation.parse::<u64>().ok().map(|_| stamp.to_owned())
}

/// Never offer a remote choice if the question changed during capture or has no stable identity.
pub(crate) fn pane_prompt(pane: &str, agent: &str, a: &Asks) -> Option<String> {
    if a.ambiguous_tab { return None; }
    identity(pane, agent, a)
}

/// The person can still answer an ambiguous tab locally, where the screen is in front of them.
fn identity(pane: &str, agent: &str, a: &Asks) -> Option<String> {
    let nonce = appearance(pane)?;
    parse(pane, agent, &crate::mux::capture(pane)).filter(|now| same_content(a, now))?;
    (appearance(pane)? == nonce).then(|| prompt_id(a, agent, &nonce))
}

fn prompt_id(a: &Asks, agent: &str, nonce: &str) -> String {
    use sha2::{Digest, Sha256};
    let prompt = json!([nonce, agent, a.text, a.options, a.notes, a.numbered, a.keys, a.own, a.across,
        a.tab, a.ticked.is_empty(), a.tabs]);
    crate::hex(&Sha256::digest(prompt.to_string()))
}

pub(crate) fn current(pane: &str, agent: &str, expected: &Asks) -> Result<Asks, String> {
    if expected.prompt.is_none() { return Err("Cannot verify this question. Answer it in Terminal.".into()); }
    on_pane(pane, agent, &crate::mux::capture(pane))
        .filter(|a| same(a, expected))
        .ok_or_else(|| "The question changed. Check the agent’s screen.".to_string())
}

/// Re-read the pane just before sending. Never type a stale choice into the agent's next prompt.
pub fn reply(pane: &str, agent: &str, expected: &Asks, reply: &Reply) -> Result<(), String> {
    // The next tab can appear while the last answer still waits for its redraw.
    let before = permission(pane);
    let _input = crate::mux::queued_input(pane)?;
    if permission(pane) != before { return Err("The question changed. Review it again.".into()); }
    reply_locked(pane, agent, expected, reply, None)
}

pub(crate) fn reply_locked(pane: &str, agent: &str, expected: &Asks, reply: &Reply, request: Option<&str>) -> Result<(), String> {
    let stable = permission(pane);
    if request.is_some() && stable.is_none() && (!expected.ticked.is_empty() || !matches!(reply, Reply::Choices(_))) {
        return Err("Finish this question in Terminal. Its identity changes on redraw.".into());
    }
    // A number may already have submitted this question. An identical one can appear before Enter.
    let check = || {
        if stable.is_some() && permission(pane) != stable
            || request.is_some_and(|id| appearance(pane).is_none_or(|nonce| prompt_id(expected, agent, &nonce) != id)) {
            return Err("The question changed. Review it again.".to_string());
        }
        Ok(())
    };
    let press = |keys: &[&str]| { check()?; crate::mux::keys(pane, keys) };
    let current = || current(pane, agent, expected);
    let mut a = current()?;
    if agent == "codex" && takes_note(expected) { return codex::reply(pane, expected, reply, check); }
    let (ns, custom) = match reply {
        Reply::Note(..) => return Err("This question does not take notes".into()),
        Reply::Words(text) if a.ticked.is_empty() => {
            let key = own_key(&a, agent).ok_or("This question only takes one of the listed options")?;
            if agent != "claude" && request.is_none() {
                press(&[&key])?;
                std::thread::sleep(Duration::from_millis(400));
                return crate::mux::say_locked(pane, agent, text);
            }
            let n = key.parse::<u64>().map_err(|_| "Open this write-in field in Terminal.")?;
            if a.selected != n || agent != "claude" { press(&[&key])?; }
            // A disappearing menu is not proof that its write-in field is focused.
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(100));
                if current().is_ok_and(|q| q.selected == n) {
                    if request.is_none() { return crate::mux::under().say(pane, agent, text); }
                    check()?;
                    crate::mux::under().paste(pane, text)?;
                    std::thread::sleep(Duration::from_millis(400));
                    return press(&["Enter"]);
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
            press(&[&a.keys[n as usize - 1]])?;
            // Claude can ignore Enter while mounting the notice. Never retry into the approval.
            for _ in 0..10 {
                std::thread::sleep(Duration::from_millis(80));
                if current().is_err() { return Ok(()); }
            }
            return Err("Claude is still waiting. Review the notice and try again.".into());
        }
        if a.numbered && crate::tmux::line_input(pane)? {
            return press(&[&n.to_string(), "Enter"]);
        }
        // A digit may submit one question before a second, identical one appears.
        let mux = crate::mux::under();
        let guard_redraw = a.numbered && request.is_none() && stable.is_none();
        let before = guard_redraw.then(|| appearance(pane)).flatten();
        return mallee_driver::asks::answer(n, || mux.capture(pane), |keys| {
            let live = current()?;
            if keys == ["Enter"] && guard_redraw && (before.is_none() || appearance(pane) != before) {
                return Err("The question redrew. Check the current choice in Terminal.".into());
            }
            // Horizontal and hotkey-only pickers have no cursor in the captured text.
            if keys == ["Enter"] && live.selected != n && !live.across && live.keys.is_empty() && agent != "opencode" {
                return Err("The menu moved. Check the selected option.".into());
            }
            press(keys)
        });
    }
    // A tick is a toggle. Wait for the redraw, never send it twice on a slow pane.
    for n in keys {
        check()?;
        toggle(pane, agent, &a, n)?;
        let i = n as usize - 1;
        a.ticked[i] = !a.ticked[i];
        if !(0..15).any(|_| {
            std::thread::sleep(Duration::from_millis(70));
            current().is_ok_and(|q| q.ticked == a.ticked)
        }) {
            return Err("The agent didn’t confirm the selection. Review the choices.".into());
        }
    }
    if !changes(&current()?, &ns)?.is_empty() {
        return Err("The agent didn’t accept all selections. Check the choices and retry.".into());
    }
    if let Some((n, text)) = custom {
        let mux = crate::mux::under();
        mallee_driver::asks::focus_write_in(n, || mux.capture(pane), press)?;
        check()?;
        mux.paste(pane, text)?;
        std::thread::sleep(Duration::from_millis(300));
        let typed = on_pane(pane, agent, &mux.capture(pane)).is_some_and(|q| q.text == a.text
            && q.options.get(n as usize - 1).is_some_and(|s| s.trim() == text.trim())
            && changes(&q, &ns).is_ok_and(|k| k.is_empty()));
        if !typed { return Err("Check the write-in answer in Terminal before submitting".into()); }
        press(&["Enter"])?;
        std::thread::sleep(Duration::from_millis(300));
    }
    mallee_driver::asks::submit(|| crate::mux::capture(pane), press)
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

/// One click from the CLI toggles a checkbox rather than submitting the whole checklist.
pub fn answer(pane: &str, agent: &str, n: u64) -> Result<(), String> {
    let a = on_pane(pane, agent, &crate::mux::capture(pane)).ok_or("The agent is no longer asking")?;
    pick(pane, agent, &a, n)
}

pub(crate) fn pick(pane: &str, agent: &str, a: &Asks, n: u64) -> Result<(), String> {
    if !a.ticked.is_empty() {
        let _input = crate::mux::input(pane)?;
        return toggle(pane, agent, a, n);
    }
    reply(pane, agent, a, &Reply::Choices(vec![n]))
}

fn toggle(pane: &str, agent: &str, a: &Asks, n: u64) -> Result<(), String> {
    if n == 0 || n > a.ticked.len() as u64 { return Err("Missing checkbox".into()); }
    if current(pane, agent, a)?.ticked != a.ticked { return Err("The selection changed. Review the choices.".into()); }
    let keys = mallee_driver::asks::keys(a, n);
    crate::mux::keys(pane, &[&keys[0]])
}

/// Sends what is ticked in a multi-select on the pane.
pub fn submit(pane: &str) -> Result<(), String> {
    let _input = crate::mux::input(pane)?;
    let mux = crate::mux::under();
    mallee_driver::asks::submit(|| mux.capture(pane), |k| mux.keys(pane, k))
}

const AUTO_NOTICE: &str = "Auto mode can't check actions in this session";

pub fn auto_notice(a: &Asks) -> bool {
    a.text.starts_with(AUTO_NOTICE) && a.keys == ["Enter", "Escape"] && a.options.len() == 2
}

/// The approval that follows the notice also explicitly requires the person to check the action.
pub fn manual_only(a: &Asks) -> bool {
    a.ambiguous_tab || a.text.contains(AUTO_NOTICE)
}

/// The unnumbered notice precedes the command approval. Leave permission changes in Terminal.
pub(crate) fn on_screen(agent: &str, screen: &str) -> Option<Asks> {
    if agent == "codex" && let Some(a) = codex::on_screen(screen) { return Some(a); }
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
    on(screen)
}

/// What a pane's screen asks; claude's own question as it asked it, where its transcript has it.
pub fn on_pane(pane: &str, agent: &str, screen: &str) -> Option<Asks> {
    let mut a = parse(pane, agent, screen)?;
    a.prompt = identity(pane, agent, &a);
    Some(a)
}

fn parse(pane: &str, agent: &str, screen: &str) -> Option<Asks> {
    let mut a = on_screen(agent, screen)?;
    if auto_notice(&a) { return Some(a); }
    if agent == "claude" {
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
