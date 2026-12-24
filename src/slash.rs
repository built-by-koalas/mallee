//! The `/` menu: mallee's own commands, the agent's built-in ones, and the
//! skills each agent finds on disk, typed the way that agent calls them.

pub use crate::commands::{Skill, builtins, skills};

use crate::types::AgentInfo;

/// mallee's own commands, with the key that does the same; everything else
/// that starts with `/` goes to the agent.
pub const OWN: &[(&str, &str, bool, &str)] = &[
    ("harness", "another harness, or another model", true, "tab"),
    ("model", "this harness's models", true, "tab"),
    ("fork", "a new agent with this thread; this one keeps running", true, ""),
    ("subs", "see subagents and open their chats", true, "ctrl-s"),
    ("resume", "take up a thread here", true, "up"),
    ("clear", "start over: a new thread with this agent, as its own /clear or /new does", true, ""),
    ("memory", "what every agent here starts with; /memory <fact> keeps one", true, ""),
    ("recap", "where this thread stands", true, ""),
    ("review", "the review here: files, diff, findings; /review 123 opens pull request 123", true, "ctrl-r"),
    ("inbox", "agents needing attention first", true, "ctrl-l"),
    ("layout", "customize Canvas, Chat and the window", true, "ctrl-z ,"),
    ("mallee-hooks", "check agent hooks and automatic installation", true, ""),
    ("web", "this thread in the browser; /web stop closes it there, for every mallee window", true, "ctrl-z k"),
    ("links", "open a file or review mentioned in this thread", true, ""),
    ("koala", "back to koala, who runs your agents", true, ""),
    ("projects", "browse projects and open a folder", true, "ctrl-z p"),
    ("worktrees", "switch, create or remove a local checkout", true, "prefix w"),
    ("worktree", "create a worktree and open Mallee, an agent or a shell", true, "ctrl-z n"),
    ("stack", "this branch's stack: its layers, a new one, restack", true, ""),
    ("open", "a folder as a project: mallee opened in it (/open ~/src/shop)", false, ""),
    ("terminal", "a shell in this worktree, beside mallee", true, ""),
    ("left", "show or hide worktrees and threads", true, "prefix b"),
    ("right", "show or hide files, changes, review and project notes", true, "ctrl-z i"),
    ("popup", "Browse popups · /popup type opens the typing game", true, ""),
    ("files", "the repository's files, as nvim shows them: c attaches the lines in hand to your message", true, ""),
    ("fix", "the review's open findings, sent to the agent to fix", true, ""),
    ("effort", "switch this agent's effort", false, ""),
    ("own", "the agent's own screen", true, "ctrl-\\"),
    ("width", "how wide the thread reads: a number, or full", false, ""),
    ("canvas-mode", "switch between inline Canvas and Chat with a bottom composer", true, "ctrl-n"),
    ("help", "what mallee does", true, "f1"),
    ("quit", "leave mallee; the agent keeps running (/stop ends it too)", true, "ctrl-c ctrl-c"),
    ("stop", "end the agent and its subs, and leave mallee (mallee stop: every agent here)", true, ""),
];

/// Whether the first word is a command some agent has itself, as far as mallee knows them.
pub fn of_an_agent(text: &str) -> bool {
    let first = text.split_whitespace().next().and_then(|word| word.strip_prefix('/'));
    first.is_some_and(|name| crate::mux::AGENTS.iter().any(|agent| builtins(agent).iter().any(|own| own.0 == name) || native(agent).iter().any(|(_, names)| names.split(' ').any(|own| own == name))))
}

/// What main.rs's `place_command` does.
pub const PLACE_COMMANDS: [&str; 7] = ["places", "go", "dash", "remove", "all", "next", "auto"];

/// The other first words that main.rs takes itself. One that is added there belongs here or in the two above: the browser
/// sends none of them to an agent, whose own /exit would end it.
const ALSO: [&str; 9] = ["agent", "switch", "native", "split", "continue", "new", "exit", "q", "h"];

/// Whether the first word is a command the terminal does itself, also where an agent has one of that name.
pub fn of_mallee(text: &str) -> bool {
    text.split_whitespace().next().and_then(|word| word.strip_prefix('/'))
        .is_some_and(|name| OWN.iter().any(|own| own.0 == name) || PLACE_COMMANDS.contains(&name) || ALSO.contains(&name))
}

/// How an agent starts over: its own word for a new conversation.
pub fn clear_word(agent: &str) -> &'static str {
    if builtins(agent).iter().any(|(n, _)| *n == "new") { "/new" } else { "/clear" }
}

/// The keys that stop each agent at work, as tmux send-keys names them.
pub fn stop_keys(agent: &str) -> &'static [&'static str] {
    match agent {
        // Escape only leaves INSERT when claude edits its prompt as vim does;
        // ⌃C stops it either way.
        "claude" => &["C-c"],
        "opencode" => &["Escape", "Escape"],
        "agy" | "grok" => &["C-c"],
        _ => &["Escape"],
    }
}

/// What to type into the agent to call a skill: claude and pi have commands
/// for them, others are told in words.
pub fn call_skill(agent: &str, name: &str, args: &str) -> String {
    let line = match agent {
        "claude" | "opencode" => format!("/{name} {args}"),
        "pi" => format!("/skill:{name} {args}"),
        _ => format!("Use the {name} skill. {args}"),
    };
    line.trim_end().to_string()
}

/// One row of the `/` menu: what the field holds once picked, and whether
/// Enter on it runs it rather than waiting for more.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub insert: String,
    pub label: String,
    pub hint: String,
    pub run: bool,
    /// the heading it is listed under: mallee, the agent's name, skills, models
    pub group: String,
    /// the agent a model row is of, for its dot
    pub agent: String,
    /// the key that does the same, shown at the row's right
    pub key: String,
}

fn matches(name: &str, q: &str) -> bool {
    name.to_lowercase().contains(&q.to_lowercase())
}

/// The rows for what the field holds, best first; none when it is not a command.
/// What mallee does from the card, offered as it is typed: /go <worktree>, /remove, /next, /auto.
/// `places` every worktree, as name or name@machine.
/// None when what is typed is none of them (or only the first word, which `first` lists).
pub fn places(input: &str, places: &[String]) -> Option<Vec<Item>> {
    let cmd = input.strip_prefix('/')?;
    let words: Vec<&str> = cmd.split(' ').collect();
    let row = |insert: String, label: &str, hint: &str, run: bool| Item { insert, label: label.into(), hint: hint.into(), run, group: "mallee".into(), agent: String::new(), key: String::new() };
    let q = words[words.len() - 1];
    Some(match words.as_slice() {
        [_] => return None,
        ["remove" | "next" | "auto", _] => places.iter().filter(|p| matches(p, q)).map(|p| row(format!("/{} {p}{}", words[0], if words[0] == "next" { " " } else { "" }), p, match words[0] { "next" => "then what to tell it once it stops", "auto" => "its questions answered yes without you, or no longer", _ => "the worktree, its session and its name" }, words[0] != "next")).collect(),
        ["go", _] => places.iter().filter(|p| matches(p, q)).map(|p| row(format!("/go {p}"), p, "its session", true)).collect(),
        _ => return None,
    })
}

/// mallee's commands by their first word, for the list / opens.
pub fn mallee_first(q: &str) -> Vec<Item> {
    [("go", "to a worktree's session", false), ("places", "every worktree on every machine", true), ("dash", "the dashboard: every agent, what needs you first", true), ("all", "say something to every other agent", false), ("next", "tell an agent something once it stops", false), ("remove", "a worktree, its session and its name", false), ("auto", "answer an agent's questions yes without you", false)]
        .iter()
        .filter(|(n, ..)| matches(n, q))
        .map(|(n, hint, run)| Item { insert: format!("/{n}{}", if *run { "" } else { " " }), label: format!("/{n}"), hint: hint.to_string(), run: *run, group: "mallee".into(), agent: String::new(), key: if *n == "places" { "ctrl-w".into() } else { String::new() } })
        .collect()
}

// Search shortcuts for the native pickers. /native also opens the live list,
// including account-specific commands, installed plugins and future additions.
pub fn native(agent: &str) -> &'static [(&'static str, &'static str)] {
    match agent {
        "claude" => &[
            ("conversation", "background branch btw cd clear compact context copy export focus fork goal import recap rename resume rewind subtask tasks teleport"),
            ("model & usage", "advisor autocompact effort fast model output-style rate-limit-options usage usage-credits"),
            ("tools", "add-dir artifacts autofix-pr chrome diff hooks ide list-agents mcp memory mobile plan plugin reload-plugins reload-skills skill-doctor skills ultrareview workflows"),
            ("permissions", "access auto-mode-setup permissions privacy-settings sandbox"),
            ("settings", "buddy color config keybindings notifications radio remote-control remote-env scroll-speed stickers terminal-setup theme tui voice"),
            ("account & setup", "bug changelog desktop exit feedback help install-github-app install-slack-app login logout passes powerup restart status upgrade web-setup"),
        ],
        "codex" => &[
            ("conversation", "archive cd clear compact copy delete export fork new pwd recap rename resume side title worktree"),
            ("model & usage", "fast model usage"),
            ("tools", "agents app daemon diff goal hooks ide import init mcp mention plan plugins presets ps rc review skills stop subagents"),
            ("permissions", "approve permissions"),
            ("settings", "config daybreak experimental keymap memories pets raw statusline theme tui vim voice"),
            ("account & setup", "exit feedback logout status warnings"),
        ],
        "agy" => &[
            ("conversation", "branch btw clear compact context copy fork goal new open projects rename resume rewind switch tasks title undo"),
            ("model & usage", "credits effort model quota thinking usage"),
            ("tools", "add-dir agents artifact boost browser diff grill-me hooks learn mcp permissions plan plugin remote-control schedule skills teamwork"),
            ("settings", "config keybindings record settings statusline theme voice"),
            ("account & setup", "changelog exit feedback help logout quit"),
        ],
        _ => &[],
    }
}

/// What `/plan` is where this agent runs.
#[derive(Debug, PartialEq)]
pub enum Plan {
    /// its own command, or a skill of that name
    Own,
    /// it has a plan mode and no command for it: the mode is taken
    Mode,
    None,
}

pub fn plan(agent: &str, skills: &[Skill]) -> Plan {
    let own = builtins(agent).iter().any(|b| b.0 == "plan")
        || native(agent).iter().any(|(_, names)| names.split_whitespace().any(|n| n == "plan"))
        || skills.iter().any(|s| s.name == "plan");
    if own { Plan::Own } else if crate::live::modes(agent).iter().any(|m| m.0 == "plan") { Plan::Mode } else { Plan::None }
}

/// A model row offered only because the word stands somewhere inside its name: Enter doesn't take it unasked.
/// It takes one whose own id, after its provider, has a word that begins so.
pub fn only_contains(input: &str, item: &Item) -> bool {
    let Some(word) = input.strip_prefix('/').filter(|w| !w.is_empty() && !w.contains(' ')) else { return false };
    if !(item.insert.starts_with("/model ") || item.insert.starts_with("/agent ")) || item.label.starts_with('/') { return false; }
    let (word, name) = (word.to_lowercase(), item.label.to_lowercase());
    // (a provider counts only where it was typed with its slash)
    if word.contains('/') { return !name.starts_with(&word); }
    let own = name.rsplit('/').next().unwrap_or_default();
    !std::iter::once(0).chain(own.match_indices(['-', '.', '_']).map(|(at, _)| at + 1)).any(|at| own[at..].starts_with(&word))
}

pub fn complete(input: &str, agent: &str, current: &str, agents: &[AgentInfo], skills: &[Skill]) -> Vec<Item> {
    let Some(cmd) = input.strip_prefix('/') else { return vec![] };
    let words: Vec<&str> = cmd.split(' ').collect();
    let item = |insert: String, label: &str, hint: &str, run: bool| Item {
        insert,
        label: label.into(),
        hint: hint.into(),
        run,
        group: String::new(),
        agent: String::new(),
        key: String::new(),
    };
    let grouped = |group: &str, items: Vec<Item>| items.into_iter().map(|i| Item { group: group.into(), ..i }).collect::<Vec<_>>();
    let info = |name: &str| agents.iter().find(|a| a.name == name);
    // A model row, under its agent and who serves it, the one in use marked.
    let model_row = |a: &AgentInfo, id: &str, insert: String, hint: &str| {
        let group = match id.split_once('/') {
            Some((provider, _)) => format!("{} · {provider}", a.name),
            None => a.name.clone(),
        };
        let hint = if a.name == agent && id == current { "current" } else { hint };
        Item { group, agent: a.name.clone(), ..item(insert, id, hint, true) }
    };
    let models = |a: &AgentInfo, head: &str, q: &str| -> Vec<Item> {
        a.models.iter().filter(|m| matches(&m.id, q)).map(|m| model_row(a, &m.id, format!("{head}{} ", m.id), &m.label)).collect()
    };
    let efforts = |a: &AgentInfo, head: &str, q: &str| -> Vec<Item> {
        a.efforts.iter().filter(|e| matches(e, q)).map(|e| item(format!("{head}{e}"), e, "effort", true)).collect()
    };
    let picker = native(agent);
    let native_rows = |q: &str, explicit: bool| {
        let mut rows = Vec::new();
        let mut add = |name: &str, hint: &str| {
            if !matches(name, q) { return; }
            let label = format!("/{name}");
            let insert = if !explicit && name == "compact" { label.clone() } else { format!("/native {name}") };
            rows.push(Item { agent: agent.into(), ..item(insert, &label, hint, true) });
        };
        for &(name, hint) in builtins(agent) {
            add(name, hint);
        }
        for &(category, names) in picker {
            for name in names.split_whitespace() {
                if !builtins(agent).iter().any(|b| b.0 == name) { add(name, category); }
            }
        }
        grouped(&format!("{agent} · terminal"), rows)
    };
    let mut out = match words.as_slice() {
        [q] => {
            let mut out = grouped(
                "mallee",
                OWN.iter()
                    .filter(|(n, ..)| matches(n, q))
                    .map(|(n, hint, run, key)| Item { key: key.to_string(), ..item(format!("/{n}{}", if *run && *n != "popup" { "" } else { " " }), &format!("/{n}"), hint, *run) })
                    .collect(),
            );
            if !picker.is_empty() {
                if "native".starts_with(&q.to_lowercase()) {
                    out.insert(0, Item { group: "mallee".into(), ..item("/native".into(), "/native", &format!("Open all {agent} commands and plugins"), true) });
                }
                out.extend(native_rows(q, false));
            } else {
                out.extend(grouped(
                    &format!("{agent}'s own"),
                    builtins(agent).iter().filter(|(n, _)| matches(n, q) && !OWN.iter().any(|o| o.0 == *n) && *n != "new").map(|(n, hint)| item(format!("/{n}"), &format!("/{n}"), hint, true)).collect(),
                ));
            }
            if plan(agent, skills) == Plan::Mode && matches("plan", q) {
                out.extend(grouped(&format!("{agent}'s own"), vec![item("/plan".into(), "/plan", "reads and plans, changes nothing", true)]));
            }
            out.extend(grouped(
                "skills",
                skills.iter().filter(|s| matches(&s.name, q)).map(|s| item(format!("/{} ", s.name), &format!("/{}", s.name), &s.about, true)).collect(),
            ));
            // Two letters or more also find models, of this agent (switched in
            // place) and of every other (the conversation handed over).
            if q.chars().count() >= 2 {
                for a in agents.iter().filter(|a| a.installed) {
                    for m in a.models.iter().filter(|m| matches(&m.id, q)) {
                        let (insert, hint) = if a.name == agent {
                            (format!("/model {}", m.id), "in place")
                        } else {
                            (format!("/agent {} {}", a.name, m.id), "hands over")
                        };
                        out.push(model_row(a, &m.id, insert, hint));
                    }
                }
            }
            out
        }
        ["native", q] if !picker.is_empty() => native_rows(q, true),
        ["harness" | "agent" | "switch" | "fork", q] => agents
            .iter()
            .filter(|a| a.installed && (words[0] == "fork" || a.name != agent) && matches(&a.name, q))
            .map(|a| item(format!("/{} {} ", words[0], a.name), &a.name, &format!("{} models", a.models.len()), true))
            .collect(),
        ["agent" | "harness" | "switch" | "fork", name, q] => info(name).map(|a| models(a, &format!("/{} {name} ", words[0]), q)).unwrap_or_default(),
        ["agent" | "harness" | "switch" | "fork", name, model, q] => {
            info(name).map(|a| efforts(a, &format!("/{} {name} {model} ", words[0]), q)).unwrap_or_default()
        }
        ["model", q] => info(agent).map(|a| models(a, "/model ", q)).unwrap_or_default(),
        ["model", model, q] => info(agent).map(|a| efforts(a, &format!("/model {model} "), q)).unwrap_or_default(),
        ["effort", q] => info(agent).map(|a| efforts(a, "/effort ", q)).unwrap_or_default(),
        _ => vec![],
    };
    // Exact commands beat longer completions such as /worktrees for /worktree.
    let q = words.last().copied().unwrap_or("").to_lowercase();
    let mut order: Vec<String> = Vec::new();
    for i in &out {
        if !order.contains(&i.group) {
            order.push(i.group.clone());
        }
    }
    out.sort_by_key(|i| {
        let rank = order.iter().position(|g| *g == i.group).unwrap_or(0);
        let name = i.label.trim_start_matches('/').to_lowercase();
        (name != q, !name.starts_with(&q), rank)
    });
    out
}

/// The file being named at the end, after an @ that starts a word: where the @ is, and what is typed of it.
pub fn naming(input: &str) -> Option<(usize, &str)> {
    let start = input.rmatch_indices('@').map(|(i, _)| i)
        .find(|&i| i == 0 || input[..i].ends_with(char::is_whitespace))?;
    let q = &input[start + 1..];
    (!q.contains('\n') && !q.ends_with(char::is_whitespace)).then_some((start, q))
}

/// What the last word, when it starts with @, can go on with: the next
/// folder or file under the folder typed so far, so the path opens a folder
/// at a time; a folder ends in / and taking it goes into it. When nothing in
/// that folder matches, any file whose path holds what is typed.
pub fn files(input: &str, all: &[String]) -> Vec<Item> {
    let Some((start, q)) = naming(input) else { return vec![] };
    let (dir, part) = q.rsplit_once('/').map_or(("", q), |(d, p)| (d, p));
    let dir = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let item = |path: String, label: String, file: bool| Item {
        insert: format!("{}@{path}{}", &input[..start], if file { " " } else { "" }),
        label,
        hint: dir.clone(),
        run: false,
        group: "files".into(),
        agent: String::new(),
        key: String::new(),
    };
    let mut next: Vec<(String, bool)> = Vec::new();
    for f in all.iter().filter(|f| f.starts_with(&dir)) {
        let rest = &f[dir.len()..];
        let entry = match rest.split_once('/') {
            Some((d, _)) => (format!("{d}/"), false),
            None => (rest.to_string(), true),
        };
        if entry.0.to_lowercase().starts_with(&part.to_lowercase()) && !next.contains(&entry) {
            next.push(entry);
        }
    }
    if next.is_empty() && !part.is_empty() && !q.contains(char::is_whitespace) {
        let mut hits: Vec<&String> = all.iter().filter(|f| matches(f, q)).collect();
        hits.sort_by_key(|f| f.len());
        return hits.into_iter().take(40).map(|f| item(f.clone(), f.clone(), true)).collect();
    }
    // folders first, then files, each by name
    next.sort_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)));
    next.into_iter().take(60).map(|(e, file)| item(format!("{dir}{e}"), e, file)).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_skill_that_is_a_link_is_read_and_one_without_an_end_holds_nothing_up() {
        let dir = tempfile::tempdir().unwrap();
        let (skills, commands, mine) = (dir.path().join(".claude/skills"), dir.path().join(".claude/commands"), dir.path().join("mine/water-beds"));
        for d in [&skills, &commands, &mine] { std::fs::create_dir_all(d).unwrap(); }
        std::fs::write(mine.join("SKILL.md"), format!("---\ndescription: Waters\n---\n{}", "long ".repeat(50_000))).unwrap();
        std::os::unix::fs::symlink(&mine, skills.join("water-beds")).unwrap();
        std::os::unix::fs::symlink("/dev/zero", commands.join("no-end.md")).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(commands.join("a-pipe.md")).status().unwrap().success());
        let (tx, rx) = std::sync::mpsc::channel();
        let root = dir.path().to_owned();
        std::thread::spawn(move || tx.send(super::skills("claude", &root)));
        let found = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("it hangs");
        let about = |name: &str| found.iter().find(|s| s.name == name).unwrap().about.clone();
        assert_eq!((about("water-beds"), about("no-end"), about("a-pipe")), ("Waters".into(), String::new(), String::new()));
    }

    #[test]
    fn every_command_the_terminal_takes_itself_is_known_as_mallees() {
        let (_, submit) = include_str!("main.rs").split_once("text.strip_prefix('/').filter(|_| command)").unwrap();
        let (submit, _) = submit.split_once("// Anything else is the agent's own command.").unwrap();
        // the first word of each `["quit" | "q" | "exit", ..]` there
        let taken: Vec<&str> = submit.split("[\"").skip(1).flat_map(|arm| arm.split([',', ']']).next().unwrap().split('"').step_by(2)).collect();
        assert!(taken.len() > 40 && ["exit", "new", "web", "continue"].iter().all(|name| taken.contains(name)), "{taken:?}");
        // (/width full)
        for name in taken.into_iter().filter(|name| *name != "full") { assert!(of_mallee(&format!("/{name}")), "{name}: in OWN, or in ALSO"); }
        for name in mallee_first("").iter().map(|item| item.label.clone()) { assert!(of_mallee(&name), "{name}"); }
    }

    #[test]
    fn a_mention_continues_through_spaces_and_unicode() {
        let all = ["docs/release notes/研究.md".to_string()];
        let dir = &files("see @docs/re", &all)[0].insert;
        let leaf = &files(dir, &all)[0].insert;
        assert_eq!(leaf, "see @docs/release notes/研究.md ");
        assert!(files(leaf, &all).is_empty());
        assert!(files("example@docs", &all).is_empty());
        assert!(files("see @docs now", &all).is_empty());
    }

    #[test]
    fn clear_is_each_agents_own_word() {
        assert_eq!((clear_word("claude"), clear_word("codex"), clear_word("pi"), clear_word("opencode"), clear_word("grok")), ("/clear", "/new", "/new", "/new", "/clear"));
    }

    use super::*;
    use crate::commands::description;
    use mallee_driver::Model;

    #[test]
    fn folds_descriptions() {
        assert_eq!(description("---\nname: x\ndescription: Does a thing.\n---\nbody"), "Does a thing.");
        assert_eq!(description("---\nname: x\ndescription: >-\n  Two\n  lines.\nother: y\n---\n"), "Two lines.");
        assert_eq!(description("no front matter"), "");
    }

    #[test]
    fn skills_are_called_as_each_agent_calls_them() {
        assert_eq!(call_skill("claude", "craft", "fix it"), "/craft fix it");
        assert_eq!(call_skill("pi", "craft", ""), "/skill:craft");
        assert_eq!(call_skill("codex", "craft", "fix it"), "Use the craft skill. fix it");
    }

    #[test]
    fn place_commands_are_offered_as_they_are_typed() {
        let labels = |input: &str| places(input, &["bondi".into(), "kununurra@fedora".into()]).map(|i| i.into_iter().map(|i| i.label).collect::<Vec<_>>());
        assert_eq!(labels("/go kun").unwrap(), ["kununurra@fedora"]);
        assert_eq!(labels("/remove bon").unwrap(), ["bondi"]);
        assert_eq!(labels("/model so"), None);
    }

    #[test]
    fn native_menus_keep_both_meanings_and_exact_matches() {
        for (agent, command) in [("claude", "permissions"), ("codex", "keymap"), ("agy", "artifact")] {
            let menu = |text: &str| complete(text, agent, "", &[], &[]);
            assert_eq!(menu(&format!("/{command}"))[0].insert, format!("/native {command}"));
            assert_eq!(menu("/model")[0].insert.trim(), "/model");
            assert_eq!(menu("/native model")[0].insert, "/native model");
            assert!(menu("/native model arg").is_empty());
            let all = menu("/native ");
            assert_eq!(all.iter().map(|r| &r.insert).collect::<std::collections::HashSet<_>>().len(), all.len());
        }
    }

    #[test]
    fn slash_plan_is_the_mode_never_a_model_with_plan_in_its_name() {
        let agents = vec![AgentInfo { name: "opencode".into(), installed: true, models: vec![Model { id: "google-ai-plan/gemini".into(), label: "".into(), ..Default::default() }], ..Default::default() }];
        let first = complete("/plan", "opencode", "", &agents, &[]).into_iter().next().unwrap();
        assert_eq!((first.label.as_str(), first.insert.as_str()), ("/plan", "/plan"));
    }

    #[test]
    fn enter_takes_a_model_by_any_word_of_its_own_id_never_by_its_provider() {
        let row = |id: &str| Item { insert: format!("/model {id} "), label: id.into(), hint: String::new(), run: true, group: String::new(), agent: "a".into(), key: String::new() };
        let taken = |typed: &str, id: &str| !only_contains(typed, &row(id));
        for (typed, id) in [("/opus", "claude-opus-5-6"), ("/opus-5", "claude-opus-5-6"), ("/neon", "google-ai-plan/gemini-4-neon"), ("/gemini", "google-ai-plan/gemini-4-neon"), ("/mini", "openai/o4_mini"), ("/6", "openai/gpt-5.6"), ("/google-ai-plan/gem", "google-ai-plan/gemini-4-neon")] {
            assert!(taken(typed, id), "{typed} {id}");
        }
        for (typed, id) in [("/plan", "google-ai-plan/gemini-4-neon"), ("/google", "google-ai-plan/gemini-4-neon"), ("/ai", "google-ai-plan/gemini-4-neon"), ("/pus", "claude-opus-5-6"), ("/open", "openrouter/meta/llama")] {
            assert!(!taken(typed, id), "{typed} {id}");
        }
        // a mode's own name stands before a model that has it as a word
        let agents = vec![AgentInfo { name: "opencode".into(), installed: true, models: vec![Model { id: "x/plan-mini".into(), label: "".into(), ..Default::default() }], ..Default::default() }];
        assert_eq!(complete("/plan", "opencode", "", &agents, &[])[0].insert, "/plan");
    }

    #[test]
    fn completes_commands_agents_models_and_efforts() {
        let agents = vec![
            AgentInfo { name: "claude".into(), installed: true, models: vec![Model { id: "opus".into(), label: "Opus".into(), ..Default::default() }], efforts: vec!["high".into()], ..Default::default() },
            AgentInfo { name: "pi".into(), installed: true, models: vec![Model { id: "anthropic/claude-sonnet-5".into(), label: "".into(), ..Default::default() }], ..Default::default() },
        ];
        let skills = vec![Skill { name: "craft".into(), about: "discipline".into() }];
        let labels = |input: &str| complete(input, "claude", "opus", &agents, &skills).into_iter().map(|i| i.label).collect::<Vec<_>>();
        assert_eq!(labels("/cra"), vec!["/craft"]);
        assert_eq!(labels("/worktree")[0], "/worktree");
        assert_eq!(labels("/worktrees")[0], "/worktrees");
        assert!(labels("/co").starts_with(&["/compact".to_string()]) || labels("/co").contains(&"/compact".to_string()));
        assert_eq!(labels("/agent "), vec!["pi"]); // not the one it is with
        assert_eq!(labels("/fork "), vec!["claude", "pi"]); // a fork may be the same agent
        assert_eq!(labels("/fork claude opus "), vec!["high"]);
        assert_eq!(labels("/agent pi son"), vec!["anthropic/claude-sonnet-5"]);
        assert_eq!(labels("/model o"), vec!["opus"]);
        assert_eq!(labels("/model opus "), vec!["high"]);
        assert_eq!(labels("/effort h"), vec!["high"]);
        assert!(labels("hello").is_empty());
        // models of every agent, by what they do to the conversation
        let rows = complete("/son", "claude", "opus", &agents, &skills);
        let pi = rows.iter().find(|i| i.agent == "pi").unwrap();
        assert_eq!(pi.insert, "/agent pi anthropic/claude-sonnet-5");
        assert_eq!(pi.group, "pi · anthropic");
        // the model in use is marked
        assert_eq!(complete("/model ", "claude", "opus", &agents, &skills)[0].hint, "current");
        // @ completes files, the one named so first
        let all: Vec<String> = ["docs/retries.md", "internal/check/retry.go", "go.mod"].map(String::from).to_vec();
        // the path opens a folder at a time
        let f = files("look at @", &all);
        assert_eq!(f.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), vec!["docs/", "internal/", "go.mod"]);
        let f = files("look at @internal/", &all);
        assert_eq!(f[0].insert, "look at @internal/check/");
        let f = files("look at @internal/check/re", &all);
        assert_eq!(f[0].insert, "look at @internal/check/retry.go ");
        // nothing there: any path that holds it
        let f = files("look at @retry", &all);
        assert_eq!(f[0].insert, "look at @internal/check/retry.go ");
        assert!(files("no at here", &all).is_empty());
    }
}
