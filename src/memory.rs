//! mallee memory: facts and decisions every agent here starts with. A repository's are kept in its
//! git folder (shared by its worktrees, nothing new in the repository); yours everywhere in
//! ~/.config/mallee. claude and codex read them through mallee's SessionStart hook, pi and opencode
//! through mallee's plugins (pi's system prompt, an instruction of opencode's session), grok as the
//! --rules mallee starts it with; agy, as mallee's sub, at the top of its first task.

use crate::files;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

type Stamp = Option<(SystemTime, u64, u64)>;

const REPO_TTL: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Cache {
    repo_files: HashMap<PathBuf, (Instant, Option<PathBuf>)>,
    facts: HashMap<PathBuf, (Stamp, Vec<Fact>)>,
}

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

#[cfg(test)]
thread_local! {
    static GIT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static READ_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub const HELP: &str = "\
mallee memory [list] [--json]                 what every agent here starts with: this repository's, then yours
mallee memory add \"<fact>\" [--from <thread>] [--global]   one more (--global: in every repository)
mallee memory rm <n> [--global]               takes one out
mallee memory suggest <thread>                facts a thread came to, proposed by claude (haiku); none is kept
                                             until you add it
mallee memory context                         as an agent is given it at its start";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Fact {
    pub n: u32,
    pub fact: String,
    /// the thread it came from, "" for none
    pub from: String,
}

/// This repository's file: in the git folder its worktrees share. None outside git.
pub fn repo_file() -> Option<PathBuf> {
    repo_file_in(Path::new("."))
}

/// The file of the repository `dir` is in. Asked of git once per directory per `REPO_TTL`.
pub fn repo_file_in(dir: &Path) -> Option<PathBuf> {
    let key = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir().map(|c| c.join(dir)).unwrap_or_else(|_| dir.to_path_buf())
    };
    if let Some((at, found)) = cache().lock().unwrap_or_else(|e| e.into_inner()).repo_files.get(&key)
        && at.elapsed() < REPO_TTL
    {
        return found.clone();
    }
    #[cfg(test)]
    GIT_CALLS.with(|c| c.set(c.get() + 1));
    let out = std::process::Command::new("git").current_dir(dir).args(["rev-parse", "--path-format=absolute", "--git-common-dir"]).output().ok()?;
    let git_dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let found = (out.status.success() && !git_dir.is_empty()).then(|| Path::new(&git_dir).join("mallee-memory.json"));
    cache().lock().unwrap_or_else(|e| e.into_inner()).repo_files.insert(key, (Instant::now(), found.clone()));
    found
}

pub fn global_file() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config/mallee/memory.json")
}

pub fn read(file: &Path) -> Vec<Fact> {
    kept(file).unwrap_or_default()
}

/// The facts to write back with one more or less: a file that can't be read is not taken for an empty one.
fn kept(file: &Path) -> Result<Vec<Fact>, String> {
    let text = files::read(file).map_err(|e| format!("mallee memory: {e}"))?;
    if text.trim().is_empty() {
        return Ok(vec![]);
    }
    serde_json::from_str(&text).map_err(|e| format!("mallee memory: {} is not as mallee writes it, and was left alone: {e}", file.display()))
}

fn stamp(file: &Path) -> Stamp {
    let m = std::fs::metadata(file).ok()?;
    Some((m.modified().ok()?, m.len(), m.ino()))
}

fn read_cached(file: &Path) -> Vec<Fact> {
    let now = stamp(file);
    if let Some((was, facts)) = cache().lock().unwrap_or_else(|e| e.into_inner()).facts.get(file)
        && *was == now
    {
        return facts.clone();
    }
    #[cfg(test)]
    READ_CALLS.with(|c| c.set(c.get() + 1));
    let facts = if now.is_some() { read(file) } else { Vec::new() };
    cache().lock().unwrap_or_else(|e| e.into_inner()).facts.insert(file.to_path_buf(), (now, facts.clone()));
    facts
}

fn write(file: &Path, facts: &[Fact]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(facts).map_err(|e| e.to_string())?;
    files::write(file, &text).map_err(|e| format!("mallee memory: {e}"))?;
    cache().lock().unwrap_or_else(|e| e.into_inner()).facts.remove(file);
    Ok(())
}

pub fn add(file: &Path, fact: &str, from: &str) -> Result<u32, String> {
    let _turn = files::turn(file)?;
    let mut facts = kept(file)?;
    let n = facts.iter().map(|f| f.n).max().unwrap_or(0) + 1;
    facts.push(Fact { n, fact: fact.to_string(), from: from.to_string() });
    write(file, &facts)?;
    Ok(n)
}

pub fn rm(file: &Path, n: u32) -> Result<Fact, String> {
    let _turn = files::turn(file)?;
    let mut facts = kept(file)?;
    let i = facts.iter().position(|f| f.n == n).ok_or(format!("mallee memory: no fact {n}"))?;
    let gone = facts.remove(i);
    write(file, &facts)?;
    Ok(gone)
}

/// What an agent is given at its start: every fact, yours then this repository's; "" for none.
pub fn context(repo: &[Fact], global: &[Fact]) -> String {
    if repo.is_empty() && global.is_empty() {
        return String::new();
    }
    let line = |f: &Fact| if f.from.is_empty() { format!("- {}\n", f.fact) } else { format!("- {} (thread {})\n", f.fact, f.from) };
    let mut out = String::from("Memory koala keeps: facts and decisions from earlier conversations, to hold to unless told otherwise. `mallee memory` shows them, `mallee thread show <thread>` where one came from, `mallee memory add \"<fact>\"` keeps one more when the person settles something that should outlast this conversation.\n");
    if !global.is_empty() {
        out += "\nEverywhere:\n";
        global.iter().for_each(|f| out += &line(f));
    }
    if !repo.is_empty() {
        out += "\nIn this repository:\n";
        repo.iter().for_each(|f| out += &line(f));
    }
    out
}

/// The facts here as /memory lists them, yours then this repository's: (global, fact).
pub fn listed() -> Vec<(bool, Fact)> {
    listed_in(Path::new("."))
}

/// The facts of the project `dir` is in, yours then the repository's: (global, fact).
pub fn listed_in(dir: &Path) -> Vec<(bool, Fact)> {
    let global = read_cached(&global_file()).into_iter().map(|f| (true, f));
    let repo = repo_file_in(dir).map(|f| read_cached(&f)).unwrap_or_default().into_iter().map(|f| (false, f));
    global.chain(repo).collect()
}

/// Said of a fact that isn't the one shown any more: nothing was taken out.
pub const CHANGED: &str = "The list has changed";

/// Takes out the exact fact shown on screen, refusing if the file no longer matches.
pub fn rm_fact(file: &Path, expected: &Fact) -> Result<Fact, String> {
    let _turn = files::turn(file)?;
    let mut facts = kept(file)?;
    let i = facts.iter().position(|f| f.n == expected.n).ok_or(CHANGED)?;
    if facts[i].fact != expected.fact || facts[i].from != expected.from {
        return Err(CHANGED.into());
    }
    let gone = facts.remove(i);
    write(file, &facts)?;
    Ok(gone)
}

/// Takes out the exact fact from yours or from the repository `dir` is in.
pub fn rm_fact_in(dir: &Path, global: bool, expected: &Fact) -> Result<Fact, String> {
    rm_fact(&if global { global_file() } else { repo_file_in(dir).ok_or("not in a git repository")? }, expected)
}

/// Facts a thread came to, as claude (haiku) proposes them; none is kept. Takes some seconds.
pub fn suggest(c: &crate::readers::Conversation) -> Result<Vec<String>, String> {
    let thread = crate::threads::carry(c);
    let ask = format!("{thread}\n\n---\nFrom this conversation, list the facts and decisions worth remembering in later conversations about this repository: things settled by the person, conventions, where things are, what did not work. At most 6, one per line, each one sentence, no numbering or bullets. Leave out what the code or git history already says plainly. If there are none, reply with nothing.");
    let model = crate::models::may_start("claude", "haiku", false)?.model;
    let out = std::process::Command::new("claude").args(["-p", "--no-session-persistence", "--tools", "", "--model", &model]).arg(ask).output().map_err(|e| format!("mallee memory suggest: claude: {e}"))?;
    let said = String::from_utf8_lossy(&out.stdout);
    Ok(said.lines().map(|l| l.trim().trim_start_matches(['-', '*', '•']).trim().to_string()).filter(|l| !l.is_empty()).collect())
}

/// Memory's facts here, as an agent is given them; "" for none.
pub fn facts_here() -> String {
    let mut repo = repo_file().map(|f| read(&f)).unwrap_or_default();
    let global = read(&global_file());
    let mut text = context(&repo, &global);
    repo.extend(global);
    text.push_str(&crate::context::memory_context(&repo));
    text
}

/// What every agent is told of past conversations, memory or none: where to look before redoing work.
pub const THREADS: &str = "Past conversations here, every agent's (claude, codex, agy, grok, opencode, pi), are mallee's threads: when the person refers to an earlier conversation or decision, look there first, rather than in any one agent's own files: `mallee thread search <words>` finds the turns that say them, `mallee thread show <id> --last 20` reads one. When the person settles something to remember (a decision, a convention, where a thing is), keep it with `mallee memory add \"<one sentence>\"`: every agent here starts with it, where your own memory reaches you alone. Never keep secrets there.\n";

const SERVERS: &str = "When asked to start a server that should stay up, check `mallee jobs` in its checkout first. Reuse a matching live server or start a named terminal with `mallee run web -- npm run dev` (adapt the name and foreground command). Avoid shell backgrounding and agent-owned background tasks. Check `mallee logs web` and probe readiness before reporting the name and URL. Leave it running unless asked to stop it (`mallee jobs stop web`).";

const LAYOUT: &str = "Only when asked to customize Mallee's terminal UI, inspect `mallee layout show` and `mallee layout --help`. Apply the requested settings with `mallee layout set KEY VALUE …`, then verify with `mallee layout show`. These are live user settings on this machine. Canvas and Chat have separate rules. For both modes, e.g. `mallee layout set questions.confirm true questions.notes focused questions.rows 8`. When asked to test the TUI, run `mallee layout test`. This validates the current settings and drives a private TUI with sample settings and scripted Claude and Codex screens. Report what it actually checked. To diagnose missing agent events run `mallee hooks status --json` (local files only). Leave activation and trust decisions to the user. For an unfamiliar tool, find its exact name in `mallee thread show <id> --last 20 --json` and set a per-tool rule, e.g. `mallee layout set canvas.tool.claude:Edit expanded`. For extra transcript records use their exact kind, e.g. `mallee layout set canvas.event.claude:command text` for Claude’s local commands and replies. For recorded output choose text, markdown or diff. Use inherit to remove one override, or `mallee layout undo` for the last saved layout change. Never change the transcript to change how it looks.";

/// What an agent mallee started is told of the tools it works with: other agents, tabs, checkouts.
const TOOLS: &str = "You run inside Mallee, a terminal workspace where the person works with several coding agents at once. Use mallee's commands for anything beyond your own work. Other agents: `mallee sub start <agent> [--name <name>] \"<task>\"` (claude, codex, pi, opencode, agy, grok; `--model m`; `--worktree <branch>` for a checkout of its own, `--on <machine>` to run it on another machine), not a subagent tool of your own, which reaches only your own models; then `mallee sub wait <name>` until it replies or asks, `mallee sub read|ask|answer|list|rename|stop`. Use the exact live name or its stable pane ID from `mallee sub list --json`. Give each sub the whole task: it does not see this conversation. Each sub runs in a tab of its own that the person sees. A command that keeps running goes in a named terminal tab: `mallee run <name> -- <command>`, read with `mallee logs <name>`, listed by `mallee jobs`. Checkouts: `mallee worktrees`, `mallee worktree new <branch>`; other machines: `mallee machine list`. `mallee --help` and `mallee sub --help` say the rest.";

/// Everything an agent is given here at its start: memory's facts, and where past conversations are.
pub fn here() -> String {
    let facts = facts_here();
    let said = if facts.is_empty() { THREADS.to_string() } else { format!("{facts}\n{THREADS}") };
    let notes = crate::notes::index_here();
    let said = if notes.is_empty() { said } else { format!("{said}\n{notes}") };
    let designs = crate::design::index_here();
    let said = if designs.is_empty() { said } else { format!("{said}\n{designs}") };
    // an agent mallee started: the person reads code in mallee's review beside it, which it can move
    if crate::mux::here().is_empty() { said } else { format!("{said}\n{TOOLS}\n{SERVERS}\n{LAYOUT}\nWhen asked to rename a worktree in Mallee, use `mallee worktree rename [<worktree>] <display-name>` (quote spaces, omit worktree for current). This changes only its label. Check `mallee worktrees --json` for names and paths.\n{SHOW}") }
}

/// What an agent mallee started is told of the review beside it.
pub const SHOW: &str = "Code review is built in: `mallee review open` for the working tree or `mallee review open -r base..HEAD` for a range, then `mallee review brief`; `mallee review help` lists every verb. The person reads code beside you in mallee's review. When you talk about a finding, a file or a stop of a change, show it there rather than only naming it: `mallee show t3` (a finding; 1 for the first open one), `mallee show file src/a.rs:120`, `mallee show review master..HEAD`, `mallee show stop 2` (a stop of the review's reading path, `mallee review path`), `mallee show path` (the path's stops); add `--why \"<one line>\"` to say why it matters. Show one thing at a time, as you come to it. Asked to walk the person through a change: give its review a reading path if it has none (`mallee review path propose` drafts one; `mallee review path set` writes yours from JSON on stdin: stops in the order the change works, each with why), then `mallee show stop 1` and say what that stop does and what to look at there; go on a stop at a time as they ask. Asked for a graph of a change (what calls what, how data moves, what depends on what): write it as a mermaid flowchart in a file of your own (outside the repository), the functions the change touched given `:::changed` with `classDef changed stroke:#d7a65f,color:#d7a65f`, and `mallee show graph <file.mmd> \"<what it is of>\"`. Asked to check a change as a careful reviewer would: judge it on what such a review asks (does it do what it says, is it the smallest change, does it reuse what is here, is it tested where it can break, edges and errors, names and comments, safety), file a finding with `mallee review add` for each that does not hold, write one line each in a file of your own, `✓ question | why | where` (! worth a look, ✗ does not hold; where is the finding, t1, or a file's line), and `mallee show checklist <file> \"<title>\"`.\n";

pub fn run(rest: &[String]) -> Result<(), String> {
    let global = rest.iter().any(|a| a == "--global");
    let as_json = rest.iter().any(|a| a == "--json");
    let mut args: Vec<String> = rest.iter().filter(|a| !["--global", "--json"].contains(&a.as_str())).cloned().collect();
    let from = args.iter().position(|a| a == "--from").map(|i| {
        let v = args.get(i + 1).cloned().unwrap_or_default();
        args.drain(i..(i + 2).min(args.len()));
        v
    });
    let file = if global { Ok(global_file()) } else { repo_file().ok_or("mallee memory: not in a git repository (--global keeps it everywhere)") };
    let cmd = if args.is_empty() { "list".to_string() } else { args.remove(0) };
    match cmd.as_str() {
        "list" => {
            let (repo, glob) = (repo_file().map(|f| read(&f)).unwrap_or_default(), read(&global_file()));
            if as_json {
                println!("{}", serde_json::json!({"repository": repo, "global": glob}));
                return Ok(());
            }
            if repo.is_empty() && glob.is_empty() {
                println!("nothing in memory yet: mallee memory add \"<fact>\"");
            }
            for (title, facts) in [("everywhere (--global)", &glob), ("this repository", &repo)] {
                if !facts.is_empty() {
                    println!("{title}:");
                    for f in facts {
                        let from = if f.from.is_empty() { String::new() } else { format!("  (thread {})", f.from) };
                        println!("  {:<3} {}{from}", f.n, f.fact);
                    }
                }
            }
        }
        "add" => {
            let fact = args.join(" ");
            if fact.trim().is_empty() {
                return Err("mallee memory add \"<fact>\"".into());
            }
            let from = match from.filter(|f| !f.is_empty()) {
                Some(id) => crate::threads::id_of(crate::threads::find(&crate::threads::all(), &id)?),
                None => String::new(),
            };
            let n = add(&file?, fact.trim(), &from)?;
            println!("fact {n} kept{}; every agent started here from now has it", if global { " everywhere" } else { "" });
        }
        "rm" => {
            let n = args.first().and_then(|n| n.parse::<u32>().ok()).ok_or("mallee memory rm <n>")?;
            println!("fact {n} taken out: {}", rm(&file?, n)?.fact);
        }
        "context" => print!("{}", here()),
        "suggest" => {
            let id = args.first().ok_or("mallee memory suggest <thread>")?;
            let threads = crate::threads::all();
            let c = crate::threads::find(&threads, id)?;
            let facts = suggest(c)?;
            if facts.is_empty() {
                println!("nothing in thread {} seems worth keeping", crate::threads::id_of(c));
            }
            for f in facts {
                println!("mallee memory add {} --from {}", crate::tmux::quote(&f), crate::threads::id_of(c));
            }
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facts_are_kept_and_given() {
        let f = std::env::temp_dir().join(format!("mallee-memory-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&f);
        assert_eq!((add(&f, "tests go beside each reader", "224c0651").unwrap(), add(&f, "never push", "").unwrap()), (1, 2));
        rm(&f, 1).unwrap();
        assert_eq!(add(&f, "use undefined, not null", "").unwrap(), 3, "numbers are not reused");
        let given = context(&read(&f), &[Fact { n: 1, fact: "Rust 2024".into(), from: String::new() }]);
        assert!(given.contains("Everywhere:\n- Rust 2024\n") && given.contains("- never push\n") && !given.contains("beside each reader"));
        assert_eq!(context(&[], &[]), "", "none: an agent is given nothing");
        std::fs::remove_file(&f).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_left_alone_and_facts_added_at_once_are_all_kept() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("memory.json");
        for broken in ["[{\"n\": 1, \"fact\": \"never push\"},]", "\u{feff}[]"] {
            std::fs::write(&f, broken).unwrap();
            assert!(add(&f, "one more", "").unwrap_err().contains("left alone") && rm(&f, 1).is_err());
            assert_eq!(std::fs::read_to_string(&f).unwrap(), broken);
        }
        std::fs::remove_file(&f).unwrap();
        std::thread::scope(|s| (0..8).for_each(|_| drop(s.spawn(|| (0..5).for_each(|_| { add(&f, "a fact", "").unwrap(); })))));
        assert_eq!(read(&f).iter().map(|x| x.n).collect::<Vec<_>>(), (1..=40).collect::<Vec<_>>());
    }

    #[test]
    fn listed_in_reads_open_project_and_caches_git_and_facts() {
        let dir = tempfile::tempdir().unwrap();
        let status = std::process::Command::new("git").arg("init").arg("-q").current_dir(dir.path()).status().unwrap();
        assert!(status.success());

        GIT_CALLS.with(|c| c.set(0));
        READ_CALLS.with(|c| c.set(0));

        let file = repo_file_in(dir.path()).unwrap();
        add(&file, "Tea is priced per pot", "").unwrap();
        assert_eq!(GIT_CALLS.with(|c| c.get()), 1);

        let first = listed_in(dir.path());
        assert!(first.iter().any(|(global, f)| !global && f.fact == "Tea is priced per pot"));
        assert_eq!(GIT_CALLS.with(|c| c.get()), 1, "git asked once per project");
        let reads_after_first = READ_CALLS.with(|c| c.get());

        let second = listed_in(dir.path());
        assert_eq!(second, first);
        assert_eq!(GIT_CALLS.with(|c| c.get()), 1, "git stays cached");
        assert_eq!(READ_CALLS.with(|c| c.get()), reads_after_first, "unchanged file is not re-read");

        add(&file, "Coffee is priced per cup", "").unwrap();
        let third = listed_in(dir.path());
        assert!(third.iter().any(|(global, f)| !global && f.fact == "Coffee is priced per cup"));
        assert_eq!(GIT_CALLS.with(|c| c.get()), 1, "git still cached after write");
        assert!(READ_CALLS.with(|c| c.get()) > reads_after_first, "changed file is re-read");

        let f1 = third.iter().find(|(global, f)| !global && f.fact == "Tea is priced per pot").unwrap().1.clone();
        rm_fact_in(dir.path(), false, &f1).unwrap();
        let fourth = listed_in(dir.path());
        assert!(!fourth.iter().any(|(global, f)| !global && f.fact == "Tea is priced per pot"));
        assert!(fourth.iter().any(|(global, f)| !global && f.fact == "Coffee is priced per cup"));
    }

    #[test]
    fn repo_file_cache_refreshes_after_ttl() {
        let dir = tempfile::tempdir().unwrap();
        assert!(listed_in(dir.path()).iter().all(|(global, _)| *global));
        let status = std::process::Command::new("git").arg("init").arg("-q").current_dir(dir.path()).status().unwrap();
        assert!(status.success());
        assert!(repo_file_in(dir.path()).is_none(), "cached None holds until ttl expires");

        if let Some((at, _)) = cache().lock().unwrap_or_else(|e| e.into_inner()).repo_files.get_mut(dir.path()) {
            *at = Instant::now() - REPO_TTL;
        }
        let file = repo_file_in(dir.path()).expect("refreshed answer finds git repo");
        add(&file, "Found after init", "").unwrap();
        assert!(listed_in(dir.path()).iter().any(|(global, f)| !global && f.fact == "Found after init"));
    }

    #[test]
    fn rm_fact_refuses_when_the_list_changed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("memory.json");
        let n1 = add(&file, "first fact", "").unwrap();
        let n2 = add(&file, "last fact", "").unwrap();
        let shown1 = Fact { n: n1, fact: "first fact".into(), from: String::new() };
        let shown2 = Fact { n: n2, fact: "last fact".into(), from: String::new() };

        // the last fact removed and a new one added reusing the same number
        rm(&file, n2).unwrap();
        let n_reused = add(&file, "replacement fact", "").unwrap();
        assert_eq!(n_reused, n2);
        assert_eq!(rm_fact(&file, &shown2).unwrap_err(), "The list has changed");
        assert_eq!(read(&file).iter().map(|f| f.fact.as_str()).collect::<Vec<_>>(), vec!["first fact", "replacement fact"]);

        // a fact removed by another between drawing and Delete
        rm(&file, n1).unwrap();
        assert_eq!(rm_fact(&file, &shown1).unwrap_err(), "The list has changed");
        assert_eq!(read(&file).iter().map(|f| f.fact.as_str()).collect::<Vec<_>>(), vec!["replacement fact"]);
    }
}
