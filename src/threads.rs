//! mallee thread: every agent's conversations in this repository, as one list of threads to find,
//! read and carry on. A thread is the conversation as its agent keeps it (readers/): mallee keeps no
//! copy. Its id is the start of the agent's own session id, which a thread keeps for good.

use crate::readers::{self, Conversation};
use crate::serve::Refusal;
use crate::types::Turn;
use mallee_threads::thread::search_limited;
pub use mallee_threads::thread::{all, find, id_of, may_have, of, read_ahead, search, session, word_at};

pub const HELP: &str = "\
mallee thread list [--agent a] [--json]        this repository's threads, every agent's, newest first
mallee thread search <words…> [--all] [--json]
                                              the turns that say them, in every thread of this repository;
                                              --all: of every project mallee was opened in, on every machine
mallee thread search <words…> --ask <question> [--model m]
                                              an agent answers from the 5 newest threads that say them
mallee thread show <id> [--last n] [--after n] [--follow] [--json]
                                              a thread whole, its last n turns, or those after turn n;
                                              --follow: then each turn new or changed as it is written
mallee thread of <pid> <agent> [--json]        the thread an agent running here (its process) has open
mallee thread resume <id> [--in <worktree>] [--model m] [--effort e]
                                              its agent goes on with it in a pane of its folder's, or of
                                              another worktree's (claude's and pi's copied there)
mallee thread why <file:line | commit>         the thread that made a line's commit, and what was asked
mallee thread place <agent> <file> <from> <to>  a conversation from another machine (on stdin), kept here for <to>
mallee thread fork <id> [--agent a] [mallee sub start's options] [task…]
                                              a new sub that carries on from the thread, which stays as it
                                              was: in the same agent, its own fork; in another, the thread
                                              given it as it went

A thread's id is the start of its agent's session id (any unique start of it works).
--in <folder> (any number): those folders' threads instead of this repository's worktrees'.
--under <root>: those of root, and of each folder named root.<name> or within it, removed ones too.
--json: JSON on stdout, what went wrong on stderr.";

/// mallee thread: mallee-threads' commands, and fork, which starts a sub of mallee's.
pub fn run(rest: &[String]) -> Result<(), String> {
    let (verb, args) = rest.split_first().map(|(c, a)| (c.as_str(), a)).unwrap_or_default();
    let has = |f: &str| args.iter().any(|a| a == f);
    match verb {
        "fork" => {}
        "resume" => return resume(args),
        "why" => return why(args),
        // a conversation from another machine (its transcript on stdin), placed here for <to> (mallee to mallee)
        "place" => {
            // (--check: only whether it may be, <to> "" while its folder isn't made)
            let (args, check) = args.split_last().filter(|(last, _)| *last == "--check").map_or((args, false), |(_, args)| (args, true));
            let [agent, file, from, to] = args else { return Err("mallee thread place <agent> <file> <from-folder> <to-folder> < transcript".into()) };
            let mut text = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).map_err(|e| e.to_string())?;
            if check { return mallee_threads::placeable(agent, file, from, Some(to.as_str()).filter(|to| !to.is_empty()), &text); }
            let path = mallee_threads::placed(agent, file, from, to, &text)?;
            println!("{}", path.display());
            return Ok(());
        }
        "search" if has("--all") || has("--ask") => return search_all(args),
        _ => return mallee_threads::cli::run("mallee thread", rest).map_err(|e| if e.starts_with("mallee thread list") { HELP.to_string() } else { e }),
    }
    // a sub of mallee's, started as mallee sub start --from: its sidebar, wait, worktree and machine
    let mut args = args.to_vec();
    let agent = args.iter().position(|a| a == "--agent").map(|i| {
        let v = args.get(i + 1).cloned();
        args.drain(i..(i + 2).min(args.len()));
        v
    });
    let press = take(&mut args, "--for-press");
    let id = args.first().cloned().ok_or("mallee thread fork <id> [--agent a] [task…]")?;
    let threads = all();
    let c = find(&threads, &id)?;
    let mut start = vec![agent.flatten().unwrap_or_else(|| c.agent.to_string()), "--new".into(), "--from".into(), c.id.clone()];
    start.extend(args.into_iter().skip(1));
    if let Some(key) = press {
        // (see `fork_for`. With a space behind them no words are taken for an option)
        let words: String = serde_json::from_reader(std::io::stdin()).map_err(|e| format!("mallee thread fork: {e}"))?;
        start.extend(["--for-press".into(), key, format!("{words} ")]);
    }
    crate::sub::run(&[vec!["start".to_string()], start].concat())
}

/// What a window of the browser found for a fork of its thread (`open::may_fork`): `lead` is the pane of the thread's agent.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Fork { pub lead: String, pub conv: String, pub folder: String, pub agent: String, pub model: String, pub effort: String, pub mode: String }

pub(crate) fn web_forks() -> std::path::PathBuf { crate::config_file("web-forks") }

/// A helper of the thread's agent that goes on with the thread, as ⌃F gives it one: which thread it is. `key` is the press: with it
/// again (`forked`) none is started a second time, by another `mallee web` neither. An error but `Maybe`: none runs with the words.
pub(crate) fn fork_for(key: &str, fork: &Fork, words: &str) -> Result<String, Refusal> {
    fork_with(&crate::executable().map_err(|e| e.to_string())?, &web_forks(), key, fork, words)
}

/// The pane of the one that was started for this press.
fn pressed(key: &str) -> Result<Option<crate::mux::Pane>, String> {
    Ok(crate::mux::try_all_panes()?.into_iter().find(|p| crate::mux::tagged(&p.id, "press") == key))
}

/// What came of this press, if it began anything: asked before the thread is looked at again, which can be at work by now.
pub(crate) fn forked(keys: &std::path::Path, key: &str) -> Option<Result<String, Refusal>> {
    let not_yet = "Nothing was started.";
    match crate::start::once(keys, key, || Err(not_yet.into()), |_| Err(not_yet.into())) {
        Ok(thread) => Some(Ok(thread)),
        Err(Refusal::Maybe(why)) => Some(pressed(key).ok().flatten().map(|p| crate::home::named(&p)).ok_or(Refusal::Maybe(why))),
        Err(_) => None,
    }
}

/// Pressed in two windows, a fork has two keys. These words of this thread are forked to the same agent and model by one at a time: the lock, and the helper that
/// is still coming up with them, which is the answer to a second press. Once it is up, the same again is a person's own wish.
fn on_its_way(keys: &std::path::Path, key: &str, fork: &Fork, words: &str) -> Result<(std::fs::File, Option<Result<String, Refusal>>), String> {
    use std::{hash::{DefaultHasher, Hash, Hasher}, io::{Read, Seek, Write}};
    let failed = |e: std::io::Error| format!("{}: {e}", keys.display());
    let mut which = DefaultHasher::new();
    // (to another agent or model it is another helper: a person compares them)
    (&fork.conv, words, &fork.agent, &fork.model, &fork.effort, &fork.mode).hash(&mut which);
    let mut file = std::fs::File::options().read(true).write(true).create(true).truncate(false).open(keys.join(format!("same-{:016x}", which.finish()))).map_err(failed)?;
    let waits = file.try_lock().is_err();
    if waits { file.lock().map_err(failed)?; }
    let mut first = String::new();
    file.read_to_string(&mut first).map_err(failed)?;
    if !first.is_empty() && first != key {
        let starts = |p: &crate::mux::Pane| crate::mux::starting(&p.id) || !crate::mux::tagged(&p.id, "pending").is_empty();
        // (it came up while this one waited: pressed before that)
        if (waits || pressed(&first)?.is_some_and(|p| p.alive != Some(false) && starts(&p))) && let Some(known) = forked(keys, &first) {
            return Ok((file, Some(known)));
        }
    }
    file.rewind().and_then(|()| file.set_len(0)).and_then(|()| file.write_all(key.as_bytes())).map_err(failed)?;
    Ok((file, None))
}

/// By a program of its own: that one is in the thread's folder and under its agent, and goes on if this one ends.
pub(crate) fn fork_with(mallee: &std::path::Path, keys: &std::path::Path, key: &str, fork: &Fork, words: &str) -> Result<String, Refusal> {
    use std::{io::Write, process::{Command, Stdio}};
    let maybe = || Refusal::Maybe("It may have been forked. Look for it in the list before you do it again.".into());
    let folder = || if std::path::Path::new(&fork.folder).is_dir() { Ok(fork.folder.clone()) } else { Err("Its folder is gone. Nothing was started.".into()) };
    if let Some(known) = forked(keys, key) { return known; }
    let (_one, first) = on_its_way(keys, key, fork, words)?;
    crate::start::once(keys, key, folder, |folder| {
        // (kept under this key too: asked again, it is the same one)
        if let Some(first) = first { return first; }
        let mut run = Command::new(mallee);
        run.args(["thread", "fork", &fork.conv, "--agent", &fork.agent, "--for-press", key]);
        for (option, value) in [("--model", &fork.model), ("--effort", &fork.effort), ("--mode", &fork.mode)] {
            if !value.is_empty() { run.args([option, value]); }
        }
        let mut run = run.env("TMUX_PANE", &fork.lead).current_dir(folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().map_err(|e| format!("mallee: {e}"))?;
        // not on its command line, which any program can read; and as JSON, for half of it is nothing then
        if let Some(mut to) = run.stdin.take() { let _ = to.write_all(serde_json::json!(words).to_string().as_bytes()); }
        let Ok(out) = run.wait_with_output() else { return Err(maybe()) };
        let killed = out.status.code().is_none();
        match pressed(key).map_err(|_| maybe())? {
            // (its words are kept with its pane before it is marked)
            Some(new) if out.status.success() || killed => Ok(crate::home::named(&new)),
            // killed between the two: one can be there, with the words, and no mark says so
            None if killed => Err(maybe()),
            new => {
                // it never took the words: a second try would leave this one idle
                if let Some(new) = new { crate::mux::close(&new.id); }
                let why = String::from_utf8_lossy(&out.stderr).trim().trim_start_matches("mallee: ").to_owned();
                Err(if why.is_empty() { "The new agent ended as it started.".into() } else { why.into() })
            }
        }
    })
}

/// `flag`'s value in `args`, taken out of them with it.
fn take(args: &mut Vec<String>, flag: &str) -> Option<String> {
    let i = args.iter().position(|a| a == flag)?;
    let v = args.get(i + 1).cloned();
    args.drain(i..(i + 2).min(args.len()));
    v
}

/// This repository's threads, of its worktrees removed too (as mallee names them, <root>.<name>).
fn mine() -> Vec<Conversation> {
    let here = mallee_threads::thread::folders();
    readers::list_all(&mallee_threads::thread::under(&here[0], &here))
}

/// mallee thread resume: the thread's agent goes on with it in a new pane, in its folder or worktree
/// `--in`, with a model and effort, else on those the person chose for it last; nothing new where a pane has it open already.
/// ponytail: on this account only; other accounts (--account) when someone needs one.
pub(crate) fn resume(args: &[String]) -> Result<(), String> {
    const USE: &str = "mallee thread resume <id> [--in <worktree>] [--model m] [--effort e]";
    let mut args = args.to_vec();
    let (model, effort, wt) = (take(&mut args, "--model").unwrap_or_default(), take(&mut args, "--effort").unwrap_or_default(), take(&mut args, "--in"));
    let id = args.first().ok_or(USE)?;
    let threads = mine();
    let c = find(&threads, id)?;
    let mut panes = crate::mux::all_panes();
    crate::session::link_terminals(&mut panes, &threads);
    if let Some(p) = panes.into_iter().find(|p| p.agent == c.agent && (p.agent_session == c.id || p.agent_session.is_empty() && p.conv == c.id) && crate::mux::alive(&p.id)) {
        println!("{:.80} ({} · {}) is open already in {}", c.asked, c.agent, id_of(c), if p.name.is_empty() { &p.id } else { &p.name });
        return Ok(());
    }
    if wt.is_none() && let Some(old) = crate::wired::last_of(c.agent, &c.id) {
        let chosen = (!model.is_empty() || !effort.is_empty()).then(|| (model.clone(), effort.clone()));
        let pane = crate::sub::go_on_wired(&old, chosen, crate::halt::Who::of_command())?;
        println!("{:.80} ({} · {}) goes on in {pane}", c.asked, c.agent, id_of(c));
        return Ok(());
    }
    let to = match wt {
        Some(wt) => {
            let here = std::env::current_dir().map_err(|e| e.to_string())?;
            mallee_branches::Repo::open(&here)?.resolve(&wt)?.path.to_string_lossy().into_owned()
        }
        None if std::path::Path::new(&c.cwd).is_dir() => c.cwd.clone(),
        None => return Err(format!("{} was had in {}, which is gone: {USE}", id_of(c), c.cwd)),
    };
    let c = readers::copied(c, &to)?;
    let kept = if model.is_empty() && effort.is_empty() { crate::switching::again_on(&c) } else { None };
    if let Some((_, Err(why))) = &kept { eprintln!("{why}"); }
    let on_kept = matches!(&kept, Some((_, Ok(_))));
    let (model, effort) = match kept {
        Some((_, Ok(to))) => to,
        _ => (crate::models::may_start_effort(c.agent, &model, &effort, false)?.model, effort),
    };
    let turn = crate::mux::resuming(&c, |_| false)?;
    let who = crate::halt::Who::of_command();
    let pane = if c.agent == "codex" {
        crate::mux::open_wired(&to, "", "", mallee_driver::wire::Start {
            cwd: (&to).into(), agent: c.agent.into(), model, effort, resume: Some(c.id.clone()), ..Default::default()
        }, who)
    } else {
        let argv = crate::agents::argv(c.agent, &model, &effort, &readers::resume(&c));
        crate::mux::open(&to, &to, c.agent, &argv, who)
    }?;
    crate::mux::starts_up(&pane);
    crate::mux::tag(&pane, "conv", &c.id);
    drop(turn);
    println!("{:.80} ({} · {}) goes on in {pane}, in {to}", c.asked, c.agent, id_of(&c));
    // a mallee that opens it meanwhile types nothing before it is up
    let mut up = crate::session::ready(&pane, c.agent);
    if matches!(&up, Err(e) if e == crate::session::UNKNOWN) {
        println!("It {}: answer it in its terminal. Nothing was sent to it.", crate::session::UNKNOWN.trim_start_matches("it "));
        up = Ok(());
    }
    if up.is_err() && on_kept { crate::switching::unchosen(&c.id); }
    crate::mux::untag(&pane, "starting");
    up
}

/// git in this folder: what it printed, trimmed.
fn git(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("git").args(args).output().map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// mallee thread why <file:line | commit>: the threads that made the commit (git blame's, for a line),
/// as their agents said it was made, with what had been asked last.
fn why(args: &[String]) -> Result<(), String> {
    let what = args.first().ok_or("mallee thread why <file:line | commit>")?;
    let hash = match what.rsplit_once(':').filter(|(_, l)| l.parse::<u32>().is_ok()) {
        Some((file, line)) => git(&["blame", "--porcelain", "-L", &format!("{line},{line}"), "--", file])?.split_whitespace().next().unwrap_or_default().to_string(),
        None => git(&["rev-parse", "--verify", &format!("{what}^{{commit}}")])?,
    };
    if hash.chars().all(|c| c == '0') {
        return Err(format!("{what} is not committed yet"));
    }
    let threads = mine();
    let made = |c| mallee_threads::thread::committed(c, &hash).map(|(t, asked)| (c, t, asked));
    let found: Vec<_> = std::thread::scope(|s| {
        let each = threads.len().div_ceil(8).max(1);
        let all: Vec<_> = threads.chunks(each).map(|cs| s.spawn(move || cs.iter().filter_map(made).collect::<Vec<_>>())).collect();
        all.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    let short = &hash[..7.min(hash.len())];
    if found.is_empty() {
        // no agent said it made it (git commit -q says nothing): those that name it
        let named = search_limited(&threads, &[short.to_string()], 1);
        if named.is_empty() {
            return Err(format!("no thread here made {short}"));
        }
        for (c, m) in named {
            println!("{} {} {}  names {short}", id_of(c), c.agent, m[0].at.get(..16).unwrap_or(&m[0].at));
            println!("    {}", readers::one_line(&mallee_threads::cli::said(&m[0])).chars().take(110).collect::<String>());
            println!("    mallee thread show {0} · mallee thread resume {0}", id_of(c));
        }
        return Ok(());
    }
    for (c, t, asked) in found {
        println!("{} {} {}  committed {} {}", id_of(c), c.agent, t.at.get(..16).unwrap_or(&t.at), t.hash, t.subject);
        println!("    asked: {}", readers::one_line(&asked).chars().take(110).collect::<String>());
        println!("    mallee thread show {0} · mallee thread resume {0}", id_of(c));
    }
    Ok(())
}

/// The projects mallee was opened in (its own list, the window's too).
pub(crate) fn every_folder() -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    struct Repo {
        path: String,
    }
    let repos: Vec<Repo> = crate::alone::projects(&crate::session::config_file("projects")).into_iter().map(|path| Repo { path }).collect();
    // each repository's side by side: each reads its agents' folders
    Ok(std::thread::scope(|s| {
        let each = repos.len().div_ceil(8).max(1);
        let asked: Vec<_> = repos.chunks(each).map(|rs| s.spawn(|| {
            rs.iter().flat_map(|r| mallee_threads::thread::under(&r.path, &[])).collect::<Vec<_>>()
        })).collect();
        asked.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    }))
}

/// The machines mallee reaches over ssh, as mallee-machines' list names them (mallee's, read with no mallee
/// needed), with how.
pub fn machines() -> Vec<(String, String)> {
    let all = mallee_machines::machines::Store::mallee().all().unwrap_or_default();
    all.into_iter().filter(|m| m.name != "local" && !m.ssh.is_empty()).map(|m| (m.name, m.ssh)).collect()
}

/// What `mallee thread search <words> --all --here --json` says on a machine, each found with its
/// name; nothing where it does not answer within 10 s.
fn searched_on(name: &str, ssh: &str, words: &[String]) -> Vec<serde_json::Value> {
    // Drain the pipe as ssh runs. Waiting for exit first stalls on results larger than the pipe.
    let mut tool = mallee_machines::Tool::new(mallee_machines::Where::Here, "ssh");
    tool.within = Some(std::time::Duration::from_secs(10));
    let command = format!("mallee thread search --all --here --json {}", mallee_machines::run::shell_join(words));
    let Ok(out) = tool.capture(&[
        "-o", "BatchMode=yes", "-o", "ConnectTimeout=3", "-o", "ControlMaster=auto", "-o", "ControlPath=/tmp/mallee-ssh-%C", "-o", "ControlPersist=60",
        ssh, &command,
    ]) else { return Vec::new() };
    let mut found: Vec<serde_json::Value> = serde_json::from_str(&out).unwrap_or_default();
    for f in &mut found {
        f["machine"] = serde_json::json!(name);
    }
    found
}

/// Every thread, of every repository and machine (`here`: this machine's alone), that says `words`:
/// each as `thread list --json` gives it, with its `matches` and the `machine` it is on; newest first.
pub fn found_everywhere(words: &[String], here: bool) -> Result<Vec<serde_json::Value>, String> {
    found_limited(words, here, usize::MAX)
}

pub fn found_limited(words: &[String], here: bool, per_thread: usize) -> Result<Vec<serde_json::Value>, String> {
    found_in(words, here, per_thread, every_folder)
}

pub(crate) fn found_in(words: &[String], here: bool, per_thread: usize, folders: impl FnOnce() -> Result<Vec<String>, String>) -> Result<Vec<serde_json::Value>, String> {
    let away: Vec<_> = if here { Vec::new() } else { machines() };
    std::thread::scope(|s| {
        let asked: Vec<_> = away.iter().map(|(n, ssh)| s.spawn(move || searched_on(n, ssh, words))).collect();
        let threads = readers::list_all(&folders()?);
        let mut found: Vec<_> = search_limited(&threads, words, per_thread)
            .into_iter()
            .map(|(c, m)| {
                let mut h = mallee_threads::cli::head_json(c);
                h["matches"] = serde_json::Value::Array(m.iter().map(mallee_threads::cli::turn_json).collect());
                h
            })
            .collect();
        for mut remote in asked.into_iter().flat_map(|h| h.join().unwrap_or_default()) {
            if let Some(matches) = remote.get_mut("matches").and_then(|v| v.as_array_mut()) {
                matches.truncate(per_thread);
            }
            found.push(remote);
        }
        found.sort_by_key(|f| std::cmp::Reverse(f["active"].as_i64().unwrap_or(0)));
        Ok(found)
    })
}

/// mallee thread search … --all, or --ask: of every repository and machine, or answered by an agent.
fn search_all(args: &[String]) -> Result<(), String> {
    let mut words = args.to_vec();
    let (ask, model) = (take(&mut words, "--ask"), take(&mut words, "--model"));
    let flags = ["--all", "--here", "--json"].map(|f| words.iter().any(|w| w == f));
    words.retain(|w| !matches!(w.as_str(), "--all" | "--here" | "--json"));
    let [all, here, as_json] = flags;
    if words.is_empty() {
        return Err(HELP.to_string());
    }
    if all && !as_json && std::io::IsTerminal::is_terminal(&std::io::stderr()) {
        eprintln!("Searching across projects, including Koala’s agent folder…");
    }
    let found = if all && ask.is_some() {
        // Answers use only sources on this machine.
        found_limited(&words, true, 1)?
    } else if all && as_json {
        found_everywhere(&words, here)?
    } else if all {
        found_limited(&words, here, 3)?
    } else {
        // --ask alone: this repository's threads
        let threads = mine();
        search_limited(&threads, &words, 1).into_iter().map(|(c, _)| mallee_threads::cli::head_json(c)).collect()
    };
    if let Some(q) = ask {
        let said = asked(&words, &q, &found, model.as_deref().unwrap_or("sonnet"))?;
        println!("{said}");
        return Ok(());
    }
    if as_json {
        use std::io::Write;
        let mut out = std::io::BufWriter::new(std::io::stdout().lock());
        serde_json::to_writer_pretty(&mut out, &found).map_err(|e| e.to_string())?;
        return writeln!(out).and_then(|_| out.flush()).map_err(|e| e.to_string());
    }
    if found.is_empty() {
        println!("no thread says that");
    }
    for f in &found {
        let s = |k: &str| f[k].as_str().unwrap_or("").to_string();
        let on = if f["machine"].is_string() { format!("@{}", s("machine")) } else { String::new() };
        println!("{} {}{on} {}  {}  {}", s("id"), s("agent"), mallee_threads::cli::ago(f["active"].as_i64().unwrap_or(0)), s("cwd"), readers::one_line(&s("asked")).chars().take(60).collect::<String>());
        let matches: Vec<Turn> = serde_json::from_value(f["matches"].clone()).unwrap_or_default();
        for t in matches.iter().take(3) {
            println!("    {}", readers::one_line(&mallee_threads::cli::said(t)).chars().take(110).collect::<String>());
        }
    }
    Ok(())
}

/// An agent's answer to `question` from the 5 newest threads that say `words` (this machine's), each
/// written out, with which it came from. ponytail: claude -p answers; another agent's one-shot when
/// one is wanted.
fn asked(words: &[String], question: &str, found: &[serde_json::Value], model: &str) -> Result<String, String> {
    let mut sources = String::new();
    let mut n = 0;
    for f in found.iter().filter(|f| !f["machine"].is_string()) {
        let Some(cwd) = f["cwd"].as_str() else { continue };
        let threads = readers::list_all(&[cwd.to_string()]);
        let Ok(c) = find(&threads, f["session"].as_str().unwrap_or("")) else { continue };
        n += 1;
        let text: String = carry(c).chars().take(30_000).collect();
        sources += &format!("\n=== source {n}: thread {} ({}, {}) ===\n{text}\n", id_of(c), c.agent, c.cwd);
        if n == 5 {
            break;
        }
    }
    if n == 0 {
        return Err(format!("no thread says {}", words.join(" ")));
    }
    let ask = format!("{sources}\n---\nThese are past conversations with coding agents that mention \"{}\". From them alone, answer: {question}\nSay which source each part of the answer comes from, as [source n] with its thread id. If they do not say, say so.", words.join(" "));
    let model = crate::models::may_start("claude", model, false)?.model;
    let said = crate::recap::claude_says(&ask, &model, &[], std::time::Duration::from_secs(300)).map_err(|e| format!("claude did not answer: {e}"))?;
    if said.is_empty() { Err("claude did not answer".into()) } else { Ok(said) }
}

/// How the agent that had a thread starts a copy of it in `cwd`, where it can: claude's in its own
/// folder only (it keeps them by folder), codex and pi anywhere. None: carry it over as words.
pub fn fork_argv(c: &Conversation, agent: &str, cwd: &str) -> Option<Vec<String>> {
    if agent != c.agent {
        return None;
    }
    match agent {
        "claude" if c.cwd == cwd => Some(vec!["claude".into(), "--resume".into(), c.id.clone(), "--fork-session".into()]),
        "codex" => Some(vec!["codex".into(), "fork".into(), c.id.clone()]),
        "pi" => Some(vec!["pi".into(), "--fork".into(), c.file.to_string_lossy().into_owned()]),
        _ => None,
    }
}

pub(crate) fn carry(c: &Conversation) -> String {
    carried(c, &readers::Follower::new(c.clone()).changes())
}

/// A thread as words another agent takes in: what was asked and said, tools one line each, thinking
/// left out. ponytail: its last turns that fit in ~12k characters, the first ask always; a summary
/// of the rest by an agent if long threads lose too much.
pub fn carried(c: &Conversation, turns: &[Turn]) -> String {
    const ROOM: usize = 12_000;
    use std::borrow::Cow;
    let lines: Vec<_> = turns.iter().filter_map(|t| {
        let words = t.text.trim();
        if words.is_empty() { return None }
        match t.kind.as_str() {
            "asked" => Some(("PERSON: ", Cow::Borrowed(words))),
            "said" => Some(("AGENT: ", Cow::Borrowed(words))),
            "tool" => Some(("  (tool) ", Cow::Owned(readers::one_line(words)))),
            "question" => Some(("AGENT ASKED: ", Cow::Borrowed(words))),
            _ => None,
        }
    }).collect();
    let mut cut = lines.len();
    let mut used = 0;
    for (prefix, text) in lines.iter().rev() {
        used += prefix.len() + text.len();
        if used > ROOM { break }
        cut -= 1;
    }
    let mut out = format!("This is a conversation {} had (thread {}, in {}). You carry it on: it is yours now; the files it changed are as it left them.\n\n", c.agent, id_of(c), c.cwd);
    if cut > 0 {
        out += &format!("{}{}\n[… {cut} earlier lines left out: mallee thread show {} has them all]\n", lines[0].0, lines[0].1, id_of(c));
    }
    for (prefix, text) in &lines[cut..] {
        out += prefix;
        out += text;
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    fn a_conversation_goes_to_claude_by_its_input_and_never_on_its_command_line() {
        use std::os::unix::fs::PermissionsExt;
        let Some(home) = std::env::var_os("MALLEE_TOLD_TEST").map(std::path::PathBuf::from) else {
            let home = tempfile::tempdir().unwrap();
            let bin = home.path().join("bin");
            std::fs::create_dir(&bin).unwrap();
            // it keeps what every program can read of it, and what it is given
            let claude = "#!/bin/sh\n[ \"$1\" = -p ] || exit 1\nps -ww -o args= -p $$ >> \"$HOME/line\"\ncat >> \"$HOME/input\"\necho 'The shop opens at nine.'\n";
            std::fs::write(bin.join("claude"), claude).unwrap();
            std::fs::set_permissions(bin.join("claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
            let mut run = std::process::Command::new(std::env::current_exe().unwrap());
            run.args(["--exact", std::thread::current().name().unwrap(), "--nocapture"]).current_dir(home.path());
            for var in ["MALLEE_TOLD_TEST", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "CODEX_HOME"] { run.env(var, home.path()); }
            for var in ["CLAUDE_CONFIG_DIR", "TMUX", "TMUX_PANE"] { run.env_remove(var); }
            run.env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()));
            let out = run.output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
            return;
        };
        let (id, words) = ("01a291a1-72c3-47f2-afca-e0f880ee42d8", "The kettle in the shop costs forty");
        let dir = home.join(".claude/projects/-shop");
        std::fs::create_dir_all(&dir).unwrap();
        let line = serde_json::json!({"type": "user", "uuid": "u1", "sessionId": id, "cwd": "/shop", "timestamp": "2026-12-01T10:00:00.000Z", "message": {"role": "user", "content": words}});
        std::fs::write(dir.join(format!("{id}.jsonl")), format!("{line}\n")).unwrap();
        let c = readers::list_all(&["/shop".to_string()]).into_iter().find(|c| c.id == id).unwrap();
        // /memory and `mallee memory suggest`, then `mallee thread search --ask`
        let ways: [&dyn Fn() -> String; 2] = [
            &|| crate::memory::suggest(&c).unwrap().join("\n"),
            &|| asked(&["kettle".into()], "What does it cost?", &[serde_json::json!({"cwd": "/shop", "session": id})], "haiku").unwrap(),
        ];
        for way in ways {
            assert_eq!(way(), "The shop opens at nine.");
            let kept = |name: &str| { let file = home.join(name); let text = std::fs::read_to_string(&file).unwrap(); std::fs::remove_file(file).unwrap(); text };
            let (line, input) = (kept("line"), kept("input"));
            assert!(line.contains("--no-session-persistence") && !line.contains("kettle"), "{line}");
            assert!(input.contains(words), "{input}");
        }
    }

    #[test]
    fn a_fork_is_the_agents_own_where_it_can() {
        let c = Conversation { agent: "claude", id: "abc".into(), cwd: "/w".into(), ..Default::default() };
        assert_eq!(fork_argv(&c, "claude", "/w").unwrap()[3], "--fork-session");
        assert!(fork_argv(&c, "claude", "/elsewhere").is_none(), "claude keeps them by folder");
        assert!(fork_argv(&c, "codex", "/w").is_none(), "another agent: carried as words");
        let t = |kind: &str, text: &str| Turn { kind: kind.into(), text: text.into(), ..Default::default() };
        let turns = [t("asked", "fix the retry"), t("thought", "hmm"), t("tool", "Edit lib.rs"), t("said", "Done.")];
        let words = carried(&c, &turns);
        assert!(words.contains("PERSON: fix the retry") && words.contains("(tool) Edit lib.rs") && words.ends_with("AGENT: Done.\n"));
        assert!(!words.contains("hmm"), "thinking left out");
        let long: Vec<Turn> = (0..2000).map(|i| t("said", &format!("reply number {i}"))).collect();
        let words = carried(&c, &long);
        assert!(words.len() < 13_000 && words.contains("reply number 0\n[…") && words.contains("reply number 1999"));
    }


}
