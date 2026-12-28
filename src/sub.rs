//! mallee sub: one agent starts others and works with them, whatever harness each is. A sub is an
//! agent's pane in this worktree's mallee session, tagged with the pane of the agent that started it
//! (@mallee_parent, from $TMUX_PANE: an agent's shell runs in its pane), its task and when it was last
//! told something. `wait` says when its turn has ended, what it asks, and what it said, from its
//! hooks, its screen and its transcript, as mallee itself reads them.

pub mod back;
pub(crate) mod close;
pub(crate) mod names;
mod queue;
mod reuse;
mod routing;
mod recovery;

use crate::halt::Who;
use crate::session::NotSwitched;
use crate::transcript::{self, SubStanding};
use crate::{asks, mux, readers, tmux, types::Asks};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const HELP: &str = "mallee sub start <agent>[,<agent>…] [--name <name>] [--model m] [--effort e] [--fast|--no-fast] [--terminal] [--mode ask|edits|plan|auto] [--new] [--independent] [--no-brief] [--worktree <branch> [--on <machine>]] <task…>
    Prefer an idle helper on the same issue and revision. --new starts fresh.
    --independent isolates a review. --from THREAD forks or carries a chosen thread.
    --fresh-from THREAD uses only a short handoff from that thread.
    --low-risk GROUP records comparable fresh ask tasks for context evaluation.
    --route CLASS selects among project-approved subscriptions for a local --mode ask task.
    --coordinate keeps a matching active owner. --no-overlap dismisses suggestions.
    --fast and --no-fast start a fresh Codex server with its own speed setting.
    --mode ask uses a local protocol where supported. --terminal requests a fresh screen. For Codex it prints how to attach.
    With --mode, reuse only a helper whose screen confirms that mode.
    --new and --name start fresh. Compare starts each agent on the same task,
    e.g. claude,codex --name save gives save-claude and save-codex.
    Use different kinds with --name, or omit it to compare two models of one kind.
    Specify models as claude:opus,codex:gpt-6-luna.
    --worktree creates a separate branch and checkout. --on runs it on a
    machine Mallee reaches, reusing and keeping a checkout already there.
    Which model: mallee agents.

Names are exact across folders on this server. Use 1–16 lowercase letters,
digits and single internal hyphens, starting with a letter. IDs and koala
are reserved. Automatic clashes get -2, -3, etc. Explicit names must be free.
Every name below also accepts a pane ID such as s124. Get IDs with list --json.
On hc, t<hex> and st<hex> are terminal IDs too.

mallee sub list [--all] [--json] [--week]  tokens and speed, --week includes the weekly total in JSON
mallee sub limit [n|off]                   cap helper starts here (waiting approvals count)
mallee sub codex-updates [off|inherit]     startup checks for local Codex helper terminals
mallee sub rename <name> <new-name>        change a live name, keeping its ID and thread
mallee sub wait [<name>…] [--timeout s]    wait for short reports or a question (default 540 s)
mallee sub ask <name> <words…>             tell a sub more as its next turn
mallee sub answer <name> --ask <id> <n | words…>
                                          answer by option number or in your own words;
                                          the id comes with the question
mallee sub reply <name>                    answer a specific question using JSON on stdin
mallee sub trust <name>                   review Claude startup trust interactively in this checkout
mallee sub terminal <name>                open in its own terminal one that has none (its protocol)
mallee sub back <name>                    close that terminal and drive it over its protocol again
mallee sub recover <name> [--to agent:model --checked ID]  inspect a limit or authorize a fresh handoff
mallee sub interrupt <name>                stop the current turn and leave the sub running
mallee sub model <agent:model> <name…> | --all | --from <agent:model> [--fresh] [--now] [--and-new] [--json]
                                          keep the same agent’s thread, or use --fresh for a short handoff
                                          in a new thread. Busy helpers switch after the turn. --now interrupts.
                                          --and-new holds future helpers to the model (<agent>:any lifts it)
mallee sub board [add <task…> | give <n> <name> | take [n] | done <n> [result…]]
                                          share tasks with your subs in the sidebar
mallee sub pass <from> <to> [note…]        hand one sub's last reply to another
mallee sub read <name>                     what it last said and what it does now
mallee sub screen <name>                   its own screen as it is now
mallee sub stop <name>                     end a sub and release the name
mallee sub close <name> [--with-helpers]   end a helper at rest and keep it, worktree and all
mallee sub resume [<name>] [--with-helpers]
                                          take a closed one up again; without a name, list them";

pub fn run(args: &[String]) -> Result<(), String> {
    let (cmd, rest) = args.split_first().ok_or(HELP)?;
    if matches!(cmd.as_str(), "--help" | "-h" | "help") {
        println!("{HELP}");
        return Ok(());
    }
    if cmd == "codex-updates" {
        let file = crate::config_file("codex-updates");
        if !file.is_absolute() { return Err("Set an absolute HOME or XDG_CONFIG_HOME".into()); }
        match rest {
            [] => {}
            [choice] if matches!(choice.as_str(), "off" | "inherit") => crate::files::write(&file, choice)?,
            _ => return Err("mallee sub codex-updates [off|inherit]".into()),
        }
        let choice = crate::files::read(&file)?;
        println!("Local Codex helper update checks: {}", if choice == "off" { "off" } else { "inherit" });
        println!("For hooks, review each definition in Codex /hooks. Skipping once leaves it untrusted. Changed hooks need review again.");
        return Ok(());
    }
    let root = root()?;
    // a sandbox (agy's, codex's) can shut mallee's tmux out: say so, not "no sub here"
    if let Some(e) = mux::shut_out() {
        return Err(format!("mallee sub cannot reach mallee's tmux from here, a sandbox shuts it out ({}): run mallee sub outside your sandbox", e.trim()));
    }
    match cmd.as_str() {
        "start" => start(&root, rest, None).map(|said| print!("{said}")),
        "_dispatch" => queue::dispatch(&root),
        "limit" => queue::configure(&root, rest),
        "wait" => wait(&root, rest),
        "ask" => {
            let (id, words) = rest.split_first().ok_or(HELP)?;
            let p = sub(id)?;
            let kept = tell_unless_stopped(&p, &words.join(" "))?;
            println!("{}", kept.unwrap_or_else(|| format!("{} {} was told; mallee sub wait {} for its reply", p.name, p.agent, p.name)));
            Ok(())
        }
        "board" => board(&root, rest),
        "model" => models(&root, rest),
        "recover" => recovery::run(&root, rest),
        "rename" => {
            let [key, name] = rest else { return Err("mallee sub rename <name|id> <new-name>".into()) };
            println!("{}", rename(key, name)?);
            Ok(())
        }
        "pass" => {
            // one sub's work handed on: its last reply, as the other's next turn
            let [from, to, note @ ..] = rest else { return Err(HELP.into()) };
            let panes = mux::try_all_panes()?;
            let (a, b) = (names::resolve(&panes, from)?, names::resolve(&panes, to)?);
            let (said, _, _) = reply(&root, a, &mux::capture(&a.id));
            let note = note.join(" ");
            let lead = if note.is_empty() { "Here is what another agent came to; carry on from it.".to_string() } else { note };
            let kept = tell_unless_stopped(b, &format!("{lead}\n\nFrom {} ({}), its task \"{}\":\n{said}", a.name, a.agent, a.task))?;
            mux::tag(&b.id, "from", &id_of(&a.id));
            mux::tag(&b.id, "from_name", &a.name);
            println!("{}", kept.unwrap_or_else(|| format!("{} {} was given what {} {} came to; mallee sub wait {} for its reply", b.name, b.agent, a.name, a.agent, b.name)));
            Ok(())
        }
        "trust" => trust(rest),
        "answer" => answer(rest, None),
        "reply" => {
            let params: serde_json::Value = serde_json::from_reader(std::io::stdin().lock()).map_err(|e| e.to_string())?;
            if !params["question"].is_object() { return Err("Missing question".into()); }
            answer(rest, Some(&params))
        }
        // what esc does in the TUI: it stops what it is doing, and stays
        "terminal" | "back" => {
            let p = sub(rest.first().ok_or(HELP)?)?;
            let who = crate::halt::asked(&p.id)?;
            if cmd == "terminal" && p.agent == "codex" && crate::wired::is(&p.id) {
                let argv = codex_terminal(&p)?;
                let status = std::process::Command::new(&argv[0]).args(&argv[1..]).current_dir(p.folder()).status().map_err(|e| e.to_string())?;
                return if status.success() { Ok(()) } else { Err(format!("Codex terminal exited with {status}")) };
            }
            if cmd == "terminal" { to_terminal(&root, &p, who)?; } else { to_protocol(&root, &p, who)?; }
            println!("{} {}", called(&p), if cmd == "terminal" { "is in its own terminal now" } else { "is driven over its protocol again" });
            Ok(())
        }
        "interrupt" => {
            let p = sub(rest.first().ok_or(HELP)?)?;
            interrupt(&p)?;
            println!("{} {} stopped what it was doing", p.name, p.agent);
            Ok(())
        }
        "screen" => {
            // the agent's own screen as it is now, for the app's drawer
            let p = sub(rest.first().ok_or(HELP)?)?;
            print!("{}", mux::capture(&p.id));
            Ok(())
        }
        "read" => {
            let p = sub(rest.first().ok_or(HELP)?)?;
            let (phase, screen) = phase(&p);
            let now = match &phase {
                Phase::Asks(a, request) => format!("asks:\n{}\n", said_asks(&p.name, &p, a, request.as_deref())),
                phase => queue::shown(&p, phase),
            };
            println!("{} {} {now}\n{}", p.name, p.agent, reply(&root, &p, &screen).0);
            Ok(())
        }
        "list" => {
            // --all: every folder's subs, each said with its folder
            let all = rest.iter().any(|a| a == "--all");
            let panes = mux::try_all_panes()?;
            let mut mine = subs(&panes, &root, all);
            let parent = |p: &mux::Pane| panes.iter().find(|x| x.id == p.parent);
            place_sessions(&mut mine);
            let json = rest.iter().any(|a| a == "--json");
            let summary = !json || rest.iter().any(|a| a == "--week");
            let (usage, week) = helper_usage(&mine, &root, all, summary);
            if json {
                // the app's: which sub holds which thread (its agent's session), and what it does now
                let subs: Vec<_> = mine
                    .iter().zip(&usage)
                    .map(|(p, used)| {
                        let ph = phase(p).0;
                        // what it asks, to answer from the app: its options, the line under each, and whether several go together
                        let asks = match &ph {
                            Phase::Asks(a, request) => describe(a, &p.agent, request.as_deref()),
                            _ => serde_json::Value::Null,
                        };
                        serde_json::json!({
                            "id": id_of(&p.id), "name": p.name, "agent": p.agent, "session": p.agent_session,
                            "tokens": used.tokens, "week_tokens": used.since, "speed": used.speed,
                            "phase": queue::shown(p, &ph), "asks": asks, "task": p.task, "folder": folder_of(p),
                            "from": parent(p).map_or("", |x| &x.agent_session),
                            "parent": parent(p).filter(|x| !x.parent.is_empty()).map(|x| id_of(&x.id)),
                            "machine": p.machine, "branch": p.branch, "stream": tag(&p.id, "stream"),
                            "worktree": if p.worktree.is_empty() { mux::cwd(&p.id) } else { p.worktree.clone() }
                        })
                    })
                    .collect();
                if summary { println!("{}", serde_json::json!({"helpers": subs, "week": week})); }
                else { println!("{}", serde_json::Value::Array(subs)); }
                return Ok(());
            }
            if mine.is_empty() {
                println!("{}", if all { "no subs" } else { "no subs here (mallee sub list --all: every folder's)" });
            }
            for (p, used) in mine.into_iter().zip(usage) {
                use readers::usage::Speed;
                let speed = match used.speed { Some(Speed::Fast) => "fast", Some(Speed::Standard) => "standard", None => "unknown" };
                let tokens = used.tokens.map_or_else(|| "unknown".into(), |n| n.to_string());
                let model = model_now(&p);
                let kind = if model.is_empty() { p.agent.clone() } else { format!("{}:{model}", p.agent) };
                let task: String = p.task.chars().take(40).collect();
                let wt = &p.worktree;
                let machine = &p.machine;
                let at = match (wt.is_empty(), machine.is_empty()) {
                    (true, true) => String::new(),
                    (true, false) => format!("  @{machine}"),
                    (false, true) => format!("  (in {wt}, branch {})", git(wt, &["branch", "--show-current"])),
                    (false, false) => format!("  @{machine} (in {wt}, branch {})", p.branch),
                };
                let folder = if all { format!("  [{}]", folder_of(&p)) } else { String::new() };
                let under = parent(&p).filter(|q| !q.name.is_empty()).map_or(String::new(), |q| format!("  (under {})", q.name));
                println!("{:<16}  {kind:<12}  {:<9}  {tokens} tokens  {speed}  {task}{under}{at}{folder}", p.name, queue::shown(&p, &phase(&p).0));
            }
            let total = week.tokens.map_or_else(|| "unknown".into(), |n| n.to_string());
            println!("This week (since Monday {} 00:00 local, {}, including closed): {total} tokens · {} unknown", week.monday, week.scope, week.unknown);
            Ok(())
        }
        "close" => {
            let key = rest.first().ok_or(HELP)?;
            let helpers = rest.iter().any(|a| a == "--with-helpers");
            let panes = mux::try_all_panes()?;
            let p = names::resolve(&panes, key).or_else(|why| {
                // Only a person can close a top-level lead by its conversation id.
                if !helpers || key.is_empty() || crate::halt::by_agent() { return Err(why); }
                let mut leads = panes.iter().filter(|p| p.parent.is_empty() && p.managed && p.conversation() == key);
                let lead = leads.next().ok_or(why)?;
                if leads.next().is_some() { return Err("Several agents have that thread open.".into()); }
                Ok(lead)
            })?;
            let root = if mux::panes(&root).iter().any(|q| q.id == p.id) { root } else { folder_of(p) };
            println!("{}", close::close_with(&root, p, helpers)?);
            Ok(())
        }
        "resume" => {
            let asker = if crate::halt::by_agent() {
                let own = me();
                Some(mux::try_all_panes()?.iter().find(|p| p.id == own).map(|p| crate::koala::Target::of(p).conv).unwrap_or_default())
            } else { None };
            let key = rest.iter().find(|a| *a != "--with-helpers").map(String::as_str);
            close::resume(key, asker.as_deref(), rest.iter().any(|a| a == "--with-helpers")).map(|said| println!("{said}"))
        }
        "stop" => {
            let p = sub(rest.first().ok_or(HELP)?)?;
            // its worktree put away from its own repository, wherever it was started
            let root = if mux::panes(&root).iter().any(|q| q.id == p.id) { root } else { folder_of(&p) };
            println!("{}", end(&root, &p)?);
            Ok(())
        }
        _ => Err(HELP.into()),
    }
}

/// `mallee stop`: every agent mallee runs in this worktree ended, subs first (their worktrees as
/// mallee sub stop leaves them), then the agents they were started by. mallee's own session is
/// left: only its agents' panes close, not the windows of yours beside them. One in a shell of yours ends alone.
pub fn stop_all() -> Result<(), String> {
    let root = root()?;
    let (mut subs, mains): (Vec<_>, Vec<_>) = mux::panes(&root).into_iter().partition(|p| !p.parent.is_empty());
    // Cancel the queue before ending a working helper frees a slot.
    subs.sort_by_cached_key(|p| tag(&p.id, "queued").is_empty());
    let mut stay = vec![];
    for p in &subs {
        match end(&root, p) { Ok(said) => println!("{said}"), Err(e) => stay.push((p.parent.as_str(), e)) }
    }
    for p in &mains {
        // (its helper runs on, and would have nobody)
        if stay.iter().any(|(lead, _)| *lead == p.id) { stay.push(("", format!("{} not stopped: a helper of its still runs", p.agent))); continue; }
        let over = over(p);
        match end_agent(p) { Ok(()) => println!("{} {}", p.agent, if over { "has already ended. Your shell stays open." } else { "stopped" }), Err(e) => stay.push(("", format!("{} not stopped: {e}", p.agent))) }
    }
    if !stay.is_empty() { return Err(stay.into_iter().map(|(_, e)| e).collect::<Vec<_>>().join("\n")); }
    if subs.is_empty() && mains.is_empty() {
        println!("no agent of mallee's runs here");
    }
    Ok(())
}

/// The worktree mallee keeps its session for: the repository's top, else the folder.
pub fn root() -> Result<String, String> {
    let out = std::process::Command::new("git").args(["rev-parse", "--show-toplevel"]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    if out.starts_with('/') {
        return Ok(out);
    }
    std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).map_err(|e| e.to_string())
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The pane of the agent running this: the subs it starts are its own.
fn me() -> String {
    mux::here()
}

/// A sub's id, from its pane: %23 is s23.
pub fn id_of(pane: &str) -> String {
    format!("s{}", pane.trim_start_matches('%'))
}

use mux::tagged as tag;

/// A task as its tab shows it: its first line, cut short.
fn headline(task: &str) -> String {
    task.lines().next().unwrap_or("").chars().take(80).collect()
}

// Keep the matching key exactly as it was. The same helper can take two
// different tasks with that prefix, so give its row the current words here.
fn task_labels(task: &str) -> (String, String) {
    let head = headline(task);
    let line = task.lines().next().unwrap_or("");
    let title = if line.len() > head.len() { readers::one_line(line) } else { String::new() };
    (head, title)
}

fn retask(p: &mux::Pane, task: &str) {
    let (head, title) = task_labels(task);
    if !title.is_empty() || !p.task_title.is_empty() { mux::tag(&p.id, "task_title", &title); }
    mux::tag(&p.id, "task", &head);
}

/// Pin a legacy alias before replacing the task it was derived from.
fn pin(p: &mux::Pane) -> Result<(), String> {
    if tag(&p.id, "name").is_empty() {
        let _claim = names::lock()?;
        if tag(&p.id, "name").is_empty() { names::set(&p.id, &p.name)?; }
    }
    Ok(())
}

fn assign(p: &mux::Pane, task: &str) -> Result<(), String> {
    pin(p)?;
    mux::untag(&p.id, "task_head");
    retask(p, task);
    Ok(())
}

// The watcher discovers a sub by its parent. Publish that label last.
fn publish(pane: &str, name: &str, parent: &str) -> Result<(), String> {
    names::set(pane, name)?;
    mux::tag(pane, "parent", parent);
    if tag(pane, "parent") == parent { Ok(()) } else { Err(format!("could not attach {name} to its parent")) }
}

// A helper may hold tasks on several worktree boards. Keep their roots on its pane.
fn remember_board(pane: &str, root: &str) {
    let mut roots: Vec<String> = serde_json::from_str(&tag(pane, "boards")).unwrap_or_default();
    if !roots.iter().any(|r| r == root) {
        roots.push(root.into());
        mux::tag(pane, "boards", &serde_json::json!(roots).to_string());
    }
}

/// Whether an agent may be closed for another in its place: nothing said to it or written there is lost with it. Not at
/// work, asking, in another conversation than `conv`, with its own screen open, or with words in its own box, also where
/// that can't be read.
pub(crate) fn closable(p: &mux::Pane, conv: Option<&str>) -> Result<(), NotSwitched> {
    if p.alive == Some(false) { return Ok(()); }
    if p.own_shell() { return Err(NotSwitched::Unsupported(format!("Not switched: {} was started in your own terminal, which would close with it. End it there, or start a new thread.", p.agent))); }
    let screen = mux::capture(&p.id);
    // (at its limit it asks what to do about that: no turn is lost, and that is when it is left for another)
    let limit = limit_menu(p, &screen);
    still(p, conv, &screen, limit)
}

/// Whether a command that switches its model may be typed into it now: as `closable`, but it stays, in a person's own
/// terminal too, and no menu may be up.
pub(crate) fn takes_switch(pane: &str, conv: Option<&str>) -> Result<(), NotSwitched> {
    let panes = mux::try_all_panes().map_err(NotSwitched::Failed)?;
    let p = panes.iter().find(|p| p.id == pane && p.alive != Some(false)).ok_or_else(|| NotSwitched::Gone("Not switched: the agent is gone.".into()))?;
    if !p.stream.is_empty() { return Err(NotSwitched::Unsupported(format!("Not switched: this {} has no screen to type into.", p.agent))); }
    match still(p, conv, &mux::capture(pane), false) {
        // (what was sent this moment may stand in its box still, as an effort's model does: no longer than that counts)
        Err(NotSwitched::Draft(_)) if crate::acts::just_sent(pane) => {
            std::thread::sleep(Duration::from_millis(50));
            takes_switch(pane, conv)
        }
        said => said,
    }
}

/// Nothing goes on there, and nothing is written in its box.
fn still(p: &mux::Pane, conv: Option<&str>, screen: &str, limit: bool) -> Result<(), NotSwitched> {
    if !limit && state(p) == State::Waiting { return Err(NotSwitched::Asks(format!("Not switched: {} asks something. Answer that first.", p.agent))); }
    if limit { crate::acts::no_news(p, false) } else { crate::acts::at_rest(p) }.map_err(|e| NotSwitched::Busy(format!("Not switched: {e}")))?;
    let has = crate::koala::Target::of(p).conv;
    if conv.is_some_and(|c| !c.is_empty() && !has.is_empty() && has != c) { return Err(NotSwitched::Gone("Not switched: the agent is in another thread now.".into())); }
    if mux::under() == mallee_mux::Mux::Tmux { tmux::check_unattached(&p.id).map_err(|e| NotSwitched::OwnScreen(format!("Not switched: {e}")))?; }
    if !p.stream.is_empty() || limit { return Ok(()); }
    // (surely empty, as before anything is typed there; and where a hint has no colour it can be a draft, which would be lost)
    let look = if mux::under() == mallee_mux::Mux::Tmux { tmux::box_screen(&p.id, &p.agent) } else { Ok(screen.to_string()) };
    look.and_then(|s| tmux::check_box(&p.agent, &s, true)).map_err(|_| NotSwitched::Draft(format!("Not switched: words may stand in {}'s own box. Finish or clear them there first.", p.agent)))
}

/// claude at its limit asks what to do: its own menu as the question on its screen, right under the words of the limit.
/// Words on a screen alone never say so, a tool or claude itself can write them: no turn runs, by its hooks and its screen,
/// and no permission is open.
// ponytail: known by "limit to reset" in one of its answers. A menu in other words is taken for any question, and refused.
// Once the agents' own files say that a limit is reached (mallee_threads::usage), those decide.
fn limit_menu(p: &mux::Pane, screen: &str) -> bool {
    p.agent == "claude" && matches!(p.state.as_str(), "failed" | "asks") && crate::session::limit_said(&p.agent, screen).is_some()
        && !crate::acts::draws_work(p) && asks::permission(&p.id).is_none()
        && asks::on_screen(&p.agent, screen).is_some_and(|a| asks_of_limit(&p.agent, &a))
}

/// The question is claude's own about its limit, by its answers. Whether it may be closed for that `limit_menu` says.
pub(crate) fn asks_of_limit(agent: &str, a: &crate::types::Asks) -> bool {
    agent == "claude" && a.options.iter().any(|o| o.to_lowercase().contains("limit to reset"))
}

/// `closable` before anything is started, by the panes as they are now. One that is gone has nothing to lose.
pub(crate) fn closable_now(pane: &str, conv: Option<&str>) -> Result<(), NotSwitched> {
    mux::try_all_panes().map_err(NotSwitched::Failed)?.iter().find(|p| p.id == pane).map_or(Ok(()), |p| closable(p, conv))
}

/// The old one goes on after all: it has its lead, those it started, and the tasks that went to the new one.
pub(crate) fn not_replaced(old: &str, new: &str) -> Result<(), String> {
    both_listed(old, new);
    let _claim = names::lock()?;
    let panes = mux::listed(None, Some(new))?;
    let one = |pane: &str| panes.iter().find(|p| p.id == pane);
    if let (Some(from), Some(to)) = (one(new), one(old)) {
        let files: Vec<_> = serde_json::from_str::<Vec<String>>(&tag(old, "boards")).unwrap_or_else(|_| vec![mux::cwd(old)]).iter().map(|r| crate::board::file(r)).collect();
        // (under the old one's own name)
        crate::board::handoff(&files, &mux::Pane { name: to.name.clone(), ..from.clone() }, to)?;
    // (where no new one was noted: tmux takes no name for a pane that is there)
    } else if !new.is_empty() && mux::alive(new) {
        return Err("The two agents can't be looked at now. Nothing was closed.".into());
    }
    for pane in &panes {
        if !new.is_empty() && pane.parent == new { mux::tag(&pane.id, "parent", old); }
        if !new.is_empty() && pane.from == id_of(new) { mux::tag(&pane.id, "from", &id_of(old)); }
    }
    mux::untag(old, "replaced_by");
    Ok(())
}

/// Neither of the two is hidden as one that is about to go, or to come.
pub(crate) fn both_listed(old: &str, new: &str) {
    if tag(old, "parent") == mux::SWITCHING { mux::tag(old, "parent", &tag(old, "parent_was")); }
    if !new.is_empty() && tag(new, "parent") == mux::SWITCHING { mux::tag(new, "parent", &tag(old, "parent")); }
}

/// A TUI handoff changes the agent and its pane, but keeps its place in the tree.
/// `conv`: what `new` was started again on. The old one is looked at once more, for it was there to be spoken to while the
/// new one came up. A Stop pressed there from `since` on holds for the new one: handed over, that goes on with a person's
/// message, which an older Stop doesn't hold.
pub(crate) fn replace(root: &str, old: &str, new: &str, model: &str, conv: Option<&str>, since: u128) -> Result<(), String> {
    // (nothing is typed there from here on)
    let _input = mux::input(old)?;
    crate::switching::not_cut(old)?;
    let assigned = tag(old, "boards");
    let roots: Vec<String> = serde_json::from_str(&assigned).unwrap_or_else(|_| vec![root.into()]);
    let boards: Vec<_> = roots.iter().map(|r| crate::board::file(r)).collect();
    let _claim = names::lock()?;
    let panes = mux::listed(None, Some(new))?;
    let p = panes.iter().find(|p| p.id == old).ok_or("the original agent stopped during the switch")?;
    closable(p, conv).map_err(|e| e.to_string())?;
    crate::switching::passes_on(old, new)?;
    if !p.parent.is_empty() {
        let next = panes.iter().find(|p| p.id == new).ok_or("the new agent stopped during the switch")?;
        for key in ["from", "from_name", "forked", "base", "boards"] {
            let value = tag(old, key);
            if key == "boards" && value != assigned { return Err("the task board changed during the switch, try again".into()); }
            if !value.is_empty() { mux::tag(new, key, &value); }
        }
        for (k, v) in [("space", p.session.as_str()), ("worktree", &p.worktree), ("branch", &p.branch), ("task", &p.task), ("task_title", &p.task_title), ("model", model)] {
            if !v.is_empty() { mux::tag(new, k, v); }
        }
        mux::tag(new, "since", &now().to_string());
        // (started again it was told nothing: what the old one had reported is not news once more)
        // ponytail: an answer being typed to the lead in this very moment is marked on the old one only, and told once more
        if conv.is_some() {
            for key in ["sent", "reported"] { let had = tag(old, key); if !had.is_empty() { mux::tag(new, key, &had); } }
        } else { mux::tag(new, "sent", &now().to_string()); }
        // (for `both_listed`)
        mux::tag(old, "parent_was", &p.parent);
        // Only one pane should answer to the name, even while the two overlap.
        mux::tag(old, "parent", mux::SWITCHING);
        if tag(old, "parent") != mux::SWITCHING { return Err(format!("could not detach {}", p.name)); }
        if let Err(e) = publish(new, &p.name, &p.parent).and_then(|()| crate::board::handoff(&boards, p, next)) {
            mux::tag(new, "parent", mux::SWITCHING);
            mux::tag(old, "parent", &p.parent);
            return Err(e);
        }
    }
    let from = id_of(old);
    for pane in &panes {
        if pane.parent == old { mux::tag(&pane.id, "parent", new); }
        if pane.from == from { mux::tag(&pane.id, "from", &id_of(new)); }
    }
    // (handed over: it has a conversation of its own, and whoever has the old one in hand goes along by this)
    if conv.is_none() && tag(new, "handed").is_empty() { mux::tag(new, "handed", "1"); }
    // Before the look at the Stop mark: one pressed after that look finds the new one by these (`acts::hold`)
    // (one that says no conversation has the one it was looked at for: without it no window that has it open goes along)
    let has = Some(crate::koala::Target::of(p).conv).filter(|c| !c.is_empty()).unwrap_or_else(|| conv.unwrap_or_default().into());
    mux::tag(new, "replaced", &format!("{old} {} {has}", p.pid));
    mux::tag(old, "replaced_by", new);
    crate::acts::carry_hold(old, new, since);
    // (before the old one goes, or for a moment nobody has the conversation, and another agent could be started on it)
    if let Some(conv) = conv { mux::tag(new, "conv", conv); }
    // (its place is taken by now: not closed after all, it is no reason to close the new one)
    if let Err(e) = end_agent(p) {
        if tag(old, "parent") == mux::SWITCHING { mux::left_from_switch(old); }
        crate::session::log(format!("replaced, and still there: {e}"));
    }
    Ok(())
}

/// The subs of the agent running this (every sub, run from no agent's pane).
fn subs(panes: &[mux::Pane], root: &str, all: bool) -> Vec<mux::Pane> {
    let (space, me) = (tmux::session(root), me());
    panes.iter().filter(|p| !p.parent.is_empty() && (all || (p.session == space && (me.is_empty() || p.parent == me)))).cloned().collect()
}

#[derive(serde::Serialize)]
struct Week {
    monday: String,
    scope: &'static str,
    tokens: Option<u64>,
    unknown: usize,
}

fn monday(now: i64, offset: impl Fn(i64) -> i64) -> (String, i64) {
    let day = (now + offset(now)).div_euclid(86400);
    // Unix day zero was Thursday. Use the offset at Monday midnight, even across a clock change.
    let local = (day - (day + 3).rem_euclid(7)) * 86400;
    (readers::rfc3339(local)[..10].into(), local - offset(local - offset(local)))
}

fn helper_usage(mine: &[mux::Pane], root: &str, all: bool, summary: bool) -> (Vec<readers::usage::ThreadUsage>, Week) {
    use readers::usage::{ThreadUsage, thread_usage};
    let (monday, since) = monday(now(), readers::offset);
    let me = me();
    let scope = if all { "all helpers" } else if me.is_empty() { "project helpers" } else { "your helpers here" };
    let mut week = Week { monday, scope, tokens: None, unknown: 0 };
    let mut counted = std::collections::HashSet::new();
    let mut count = |agent: &str, id: &str, cwd: &str, local: bool| {
        let used = if local && !id.is_empty() {
            readers::find(Some(agent), &[cwd.to_owned()], id).map_or_else(ThreadUsage::default, |c| thread_usage(&c, since))
        } else { ThreadUsage::default() };
        if !local || id.is_empty() || counted.insert((agent.to_owned(), id.to_owned())) {
            if let Some(n) = used.since { *week.tokens.get_or_insert(0) += n; } else { week.unknown += 1; }
        }
        used
    };
    let rows = mine.iter().map(|p| count(&p.agent, p.conversation(), p.folder(), p.machine.is_empty())).collect();
    if summary {
        let lead = if all || me.is_empty() { String::new() } else { lead_of(&me) };
        for c in close::closed() {
            if c.name.is_empty() || !all && (c.root != root || !me.is_empty() && (lead.is_empty() || c.lead != lead)) { continue; }
            count(&c.agent, &c.conv, &c.cwd, true);
        }
    }
    (rows, week)
}

const MODEL_USE: &str = "mallee sub model <agent:model> <name…> | --all | --from <agent:model> [--fresh] [--now] [--and-new] [--json]";

fn kind_and_model(w: &str) -> Result<(&str, &str), String> {
    w.split_once(':').filter(|(a, m)| !a.is_empty() && !m.is_empty()).ok_or_else(|| MODEL_USE.into())
}

/// `mallee sub model`: many helpers put on one model, each by the switch it would get by itself (`switching`). A line each.
fn models(root: &str, rest: &[String]) -> Result<(), String> {
    let (to, who) = rest.split_first().ok_or(MODEL_USE)?;
    let (agent, model) = kind_and_model(to)?;
    let flag = |f: &str| who.iter().any(|w| w == f);
    let fresh = flag("--fresh");
    let (now, and_new, json) = (flag("--now"), flag("--and-new"), flag("--json"));
    let who: Vec<String> = who.iter().filter(|w| !["--fresh", "--now", "--and-new", "--json"].contains(&w.as_str())).cloned().collect();
    if !mux::AGENTS.contains(&agent) { return Err(format!("mallee sub: no agent {agent}")); }
    let me = me();
    let lead = crate::halt::by_agent();
    let owner = if and_new { lead_of(&me) } else { String::new() };
    if lead && (me.is_empty() || and_new && owner.is_empty()) { return Err("Cannot identify your helpers.".into()); }
    if model == "any" {
        if fresh || !and_new || !who.is_empty() { return Err(format!("mallee sub model {agent}:any --and-new lifts what --and-new held, and switches nothing")); }
        hold_new(root, &owner, agent, None)?;
        println!("new {agent} helpers take any model again");
        return Ok(());
    }
    // said before anything changes, or is held
    if and_new { check_sub_model(&crate::models::load()?, agent, model, "", None).map_err(|e| e.replace("sub start", "sub model"))?; }
    if let Some((why, _)) = crate::acts::at_limit(agent, "", model) { return Err(why); }
    let panes = mux::try_all_panes()?;
    // A helper started outside tmux has parent "-", never another agent's pane.
    let mine = || subs(&panes, root, false).into_iter().filter(|p| p.parent == if me.is_empty() { "-" } else { &me });
    let picked: Vec<Result<mux::Pane, (String, String)>> = match who.as_slice() {
        [all] if all == "--all" => mine().map(Ok).collect(),
        [from, of] if from == "--from" => {
            let (a, m) = kind_and_model(of)?;
            mine().filter(|p| p.agent == a && same_model(a, m, &model_now(p))).map(Ok).collect()
        }
        [_, ..] if !who.iter().any(|w| w.starts_with('-')) => {
            // an agent changes only its own helpers; a person any that is named
            who.iter().map(|name| match names::resolve(&panes, name) {
                Ok(p) if lead && p.parent != me => Err((name.clone(), not_yours(&panes, p))),
                Ok(p) => Ok(p.clone()),
                Err(e) => Err((name.clone(), format!("not changed: {e}"))),
            }).collect()
        }
        _ => return Err(MODEL_USE.into()),
    };
    // held first: one started meanwhile is on it already
    if and_new { hold_new(root, &owner, agent, Some(model))?; }
    if picked.is_empty() && !json { println!("no helper to change here (mallee sub list says which there are)"); }
    let mut all = vec![];
    for p in picked {
        let (name, id, said) = match p {
            Ok(p) => { let said = if now { switch_now(&p, agent, model, fresh) } else { switch_model(&p, agent, model, fresh).0 }; (p.name.clone(), id_of(&p.id), said) }
            Err((name, said)) => (name, String::new(), said),
        };
        if json { all.push(as_json(&name, &id, &said)); } else { println!("{name}: {said}"); }
    }
    if json { println!("{}", serde_json::Value::Array(all)); }
    else if and_new { println!("new {agent} helpers are held to {model}; mallee sub model {agent}:any --and-new lifts that"); }
    Ok(())
}

/// A line of `mallee sub model` for programs.
pub(crate) fn as_json(name: &str, id: &str, said: &str) -> serde_json::Value {
    let (result, why) = said.find([':', ',']).map_or((said, ""), |i| (&said[..i], said[i + 1..].trim_start()));
    serde_json::json!({"name": name, "id": id, "result": result, "why": why})
}

/// Ends what `interrupt` says of one whose screen still draws work.
const WORKS_ON: &str = "was told to stop and works on: check its screen or try again";

/// Told to one whose turn `--now` cut off.
const GO_ON: &str = "Your turn was cut off to switch your model. Go on with what you were doing.";

/// `--now`: one at work has its turn cut off, is switched, and told to go on. A question that is open gets no key.
pub(crate) fn switch_now(p: &mux::Pane, agent: &str, model: &str, fresh: bool) -> String {
    if crate::wired::is(&p.id) || observe(p).0 != State::Working { return switch_model(p, agent, model, fresh).0; }
    if fresh || p.agent != agent {
        if matches!(agent, "pi" | "grok") || !p.machine.is_empty() || !p.stream.is_empty() { return switch_model(p, agent, model, fresh).0; }
        if p.agent == "codex" && crate::session::background_jobs(&mux::capture(&p.id)) > 0 {
            return "not changed: switch individually to confirm ending background programs".into();
        }
        if p.conversation().is_empty() || crate::switching::thread(&p.agent, p.folder(), p.conversation()).is_none() {
            return "not changed: no readable thread to hand over".into();
        }
    }
    // (nothing is interrupted for a switch that can't be)
    let can = crate::halt::asked(&p.id).map(drop).and_then(|()| crate::models::may_switch(agent, model, "", (agent == p.agent).then_some(model_now(p).as_str())).map(drop).map_err(|e| e.to_string()))
        // (the key that stops it clears its box: words somebody typed and hasn't sent are left, and it works on)
        .and_then(|()| crate::tmux::box_screen(&p.id, &p.agent).and_then(|s| crate::tmux::check_box(&p.agent, &s, true)))
        .and_then(|()| interrupt(p));
    // (the key has gone: whatever its screen still draws, it is switched or waits for that, and is told to go on)
    if let Err(why) = can && !why.ends_with(WORKS_ON) { return format!("not changed: {why}"); }
    // (claude, stopped, tells its hooks nothing: at rest once its screen is)
    if p.agent == "claude" { crate::acts::rests_after_stop(p); }
    let mut tries = 0;
    let (said, pane) = loop {
        let (said, pane) = switch_model(p, agent, model, fresh);
        tries += 1;
        // (the key that stopped it counts as news for a moment)
        if said != "after this turn" || tries == 12 { break (said, pane); }
        std::thread::sleep(Duration::from_millis(500));
    };
    // (not switched, it goes on all the same: its turn was cut off for this)
    if fresh || p.agent != agent { return said; }
    let told = mux::try_all_panes().and_then(|all| all.iter().find(|q| q.id == pane).ok_or_else(|| "it is gone".to_string()).and_then(|q| tell(q, GO_ON)));
    match told {
        Ok(()) => format!("{said}, and was told to go on"),
        Err(why) => format!("{said}, and it was stopped but not told to go on: {why}"),
    }
}

/// Why an agent can't switch this one, and who can: the agent that started it, or the person.
fn not_yours(panes: &[mux::Pane], p: &mux::Pane) -> String {
    let lead = panes.iter().find(|q| q.id == p.parent && !q.agent.is_empty());
    let who = lead.map(|q| if q.name.is_empty() { q.agent.as_str() } else { q.name.as_str() });
    let ask = who.map_or(String::new(), |who| format!("ask {who}, which started it, or "));
    format!("not changed: it isn't a helper of yours; {ask}run this command yourself in a terminal")
}

/// Who holds new helpers: a lead by its conversation, which outlives its pane; "" is the person.
fn lead_of(me: &str) -> String {
    let Some(p) = mux::all_panes().into_iter().find(|p| p.id == me && !p.agent.is_empty()) else { return String::new() };
    Some(crate::koala::Target::of(&p).conv).filter(|c| !c.is_empty()).unwrap_or(p.id)
}

const HELD_MODEL: &str = "held_model";

pub(crate) fn hold_new(root: &str, lead: &str, agent: &str, model: Option<&str>) -> Result<(), String> {
    crate::kept::set_value(HELD_MODEL, &format!("{lead}|{agent}|{root}"), model).map(drop)
}

/// The model a new helper gets, under what `--and-new` holds: the person's before the lead's own.
pub(crate) fn held_model(root: &str, lead: &str, agent: &str, named: &str) -> Result<String, String> {
    let kept = crate::kept::values(HELD_MODEL);
    let of = |who: &str| { let key = format!("{who}|{agent}|{root}"); kept.iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone()) };
    let Some(held) = of("").or_else(|| of(lead)) else { return Ok(named.into()) };
    if named.is_empty() { return Ok(held); }
    if same_model(agent, &held, named) { return Ok(named.into()); }
    Err(format!("mallee sub start: new {agent} helpers here are held to {held} (mallee sub model … --and-new); {named} isn't started"))
}

/// One helper switched, and what came of it.
/// The model it is on: the one noted for its pane, or a later reply's where claude's transcript says another, as the list of
/// threads has it (`catalog`). Switched by hand in its own window, nothing is noted.
pub(crate) fn model_now(p: &mux::Pane) -> String {
    let conv = crate::koala::Target::of(p).conv;
    if p.agent == "claude" && !conv.is_empty()
        && let Some(mut c) = readers::find(Some("claude"), &[p.folder().to_string(), mux::cwd(&p.id)], &conv) {
        readers::claude::refresh(&mut c);
        if !c.model.is_empty() && !p.marks_after(c.model_at) && !same_model("claude", &p.model, &c.model) { return c.model; }
    }
    p.model.clone()
}

/// Of one started again for a switch: "changed" only once its screen shows the model.
fn started_says(agent: &str, model: &str, pane: &str) -> String {
    let known = crate::agents::known();
    let others: Vec<String> = known.iter().find(|a| a.name == agent).map_or_else(Vec::new, |a| a.models.iter().map(|m| m.id.clone()).collect());
    let shows_model = |model: &str, s: &str| shows_model(model, &others, s);
    let screen = crate::session::settled(|| mux::capture(pane), |s| shows_model(model, s) || crate::session::detail_of(agent, s).sign_in);
    if crate::session::detail_of(agent, &screen).sign_in { format!("not changed: {agent} needs a sign-in: open its terminal") }
    else if shows_model(model, &screen) { "changed".into() }
    else { format!("started again with {model}, which its screen doesn't show yet: look in its terminal") }
}

/// Whether the foot of a screen names this model: `opencode-go/glm-5.4` is drawn GLM-5.4, `gemini-4-neon-high` Gemini 4 Neon.
/// Not where it names a longer one of the agent's `others`, as gpt-5.4-mini for gpt-5.4.
fn shows_model(model: &str, others: &[String], screen: &str) -> bool {
    let plain = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
    let drawn = |id: &str| { let name = id.rsplit('/').next().unwrap_or(id); plain(crate::agents::split_agy_effort(name).map_or(name, |(base, _)| base)) };
    let name = drawn(model);
    let longer: Vec<String> = others.iter().map(|o| drawn(o)).filter(|o| o.len() > name.len() && o.contains(&name)).collect();
    screen.lines().rev().filter(|l| !l.trim().is_empty()).take(6).map(plain).any(|l| l.contains(&name) && !longer.iter().any(|o| l.contains(o)))
}

/// Sidebar selections can outlive the pane, or a new conversation in it.
pub fn switch_selected(shown: &mux::Pane, agent: &str, model: &str) -> String {
    let panes = match mux::try_all_panes() { Ok(all) => all, Err(e) => return format!("not changed: {e}") };
    let Some(p) = panes.iter().find(|p| p.id == shown.id && p.pid == shown.pid && p.agent == shown.agent
        && p.conversation() == shown.conversation() && p.model == shown.model && p.effort == shown.effort) else {
        return "not changed: the thread changed".into();
    };
    if !p.managed || !p.machine.is_empty() || !p.factory.is_empty() || p.alive == Some(false) {
        return "not changed: select a live local agent outside a factory".into();
    }
    if !mux::AGENTS.contains(&agent) || model.is_empty() || !crate::switching::plain(model) {
        return "not changed: choose an agent and model".into();
    }
    if let Some((why, _)) = crate::acts::at_limit(agent, "", model) { return format!("not changed: {why}"); }
    if p.agent == agent && same_model(agent, model, &model_now(p)) { return "already on this model".into(); }
    switch_model(p, agent, model, false).0
}

/// With the pane that has the helper after it.
pub(crate) fn switch_model(p: &mux::Pane, agent: &str, model: &str, fresh: bool) -> (String, String) {
    use crate::switching::{self, At, Switch};
    let here = |said: &str| (said.to_string(), p.id.clone());
    let not = |why: String| here(&format!("not changed: {}", why.strip_prefix("Not switched: ").unwrap_or(&why)));
    if !fresh && p.agent == agent && crate::wired::is(&p.id) {
        use crate::wired::SetError::*;
        if let Err(why) = crate::halt::asked(&p.id) { return not(why); }
        if let Err(why) = crate::models::may_switch(agent, model, "", Some(&p.model)) { return not(why.to_string()); }
        return match crate::wired::set_model(&p.id, model, "") {
            Ok(()) => here("switched, from its next turn"),
            Err(Unchanged(why)) => not(why),
            Err(ModelOnly { why, .. }) => here(&format!("partly changed: {why}")),
        };
    }
    let other = fresh || p.agent != agent;
    if other && matches!(agent, "pi" | "grok") { return not(format!("confirm {agent}’s permission settings in the individual switch panel")); }
    if other && p.conversation().is_empty() { return not("there is no conversation to hand over".into()); }
    // (all agents are stopped: an agent's command switches none, a person's may)
    if let Err(why) = crate::halt::asked(&p.id) { return not(why); }
    let id = match session_id() { Ok(id) => id, Err(e) => return not(e) };
    let switch = Switch { id, pid: p.pid, conv: crate::koala::Target::of(p).conv, model: model.into(), effort: String::new(),
        was: (model_now(p), p.effort.clone()), at: At::Waits, why: None, put_away: false, fresh, browser: other, agent: if other { agent.into() } else { String::new() } };
    let job = match switching::choose(&p.id, switch) {
        Ok(Some(job)) => job,
        Ok(None) => return here("after this turn"),
        Err(why) => return not(why.to_string()),
    };
    match job.run_said() {
        Err(why) => not(why),
        Ok(Some(new)) => (started_says(agent, model, &new), new),
        Ok(None) if matches!(switching::read(&p.id), Ok(Some(s)) if s.at == At::Waits) => here("after this turn"),
        // typed, and it asks something that isn't claude's one question: that is the person's
        Ok(None) if asks::may_ask(agent, &mux::capture(&p.id)) => not("it asks something now; look in its terminal".into()),
        Ok(None) => here("changed"),
    }
}

/// IDs and names work from any checkout, including koala's own folder.
/// Bind a management request to a helper in this checkout, never a global name or factory worker.
pub(crate) fn managed_id(key: &str) -> Result<String, String> {
    let mine = subs(&mux::try_all_panes()?, &root()?, false);
    let helper = names::resolve(&mine, key)?;
    if of_a_run(helper)? { return Err("Use the factory run to manage this worker.".into()); }
    Ok(id_of(&helper.id))
}

fn sub(key: &str) -> Result<mux::Pane, String> {
    names::resolve(&mux::try_all_panes()?, key).cloned()
}

/// Whether the one just opened still runs a moment later; else it is closed, and the old one stays.
fn stands(new: &str, old: &mux::Pane) -> Result<(), String> {
    std::thread::sleep(Duration::from_millis(1500));
    if mux::alive(new) { return Ok(()); }
    let why = mux::last_said(new);
    mux::close(new);
    Err(format!("{} didn't come up: {why}. {} stays as it was.", old.agent, called(old)))
}

/// Says on the new pane that it took the old one's place with this conversation: a screen showing the old one moves
/// over to it (switching::follows).
fn takes_over(old: &str, new: &str, id: &str) {
    mux::tag(new, "conv", id);
    mux::tag(new, "replaced", &format!("{old} {} {id}", mux::pid(old).unwrap_or_default()));
}

/// The mode to take a thread on a screen up in, over its protocol: the person's last, by what its screen says. grok's
/// and opencode's say it whenever they can be read, so where they say nothing nobody can tell; claude's and codex's say
/// none in their asking one. Never a looser mode than it is in.
fn mode_to_keep(agent: &str, said: Option<&str>, started: &str) -> Result<String, String> {
    let lost = || Err("the mode it is in can't be told for sure, so it stays in its terminal".to_string());
    let Some(said) = said else {
        return if matches!(agent, "claude" | "codex") && matches!(started, "" | "ask") { Ok(started.into()) } else { lost() };
    };
    // opencode says Build whether it asks or not: under ask or no mode, that is the one it was started in
    if (agent, said) == ("opencode", "build") { return Ok(if started == "ask" { "ask".into() } else { String::new() }); }
    match mallee_driver::commands::may(agent, said, started) {
        "" => lost(),
        may => Ok(may.into()),
    }
}

/// What goes along as a thread moves between its protocol and a terminal of its own.
const MOVES: [&str; 15] = ["task", "task_title", "since", "model", "effort", "mode", "worktree", "base", "ssh", "machine", "branch", "forked", "sent", "boards", "replied"];

fn moved(from: &str) -> Vec<(&'static str, String)> {
    MOVES.iter().map(|k| (*k, mux::tagged(from, k))).filter(|(_, v)| !v.is_empty()).collect()
}

/// "Open in its own terminal": one driven over its protocol ends there and is taken up by the agent's own program in a
/// terminal, with its name and its place. Never two that write to one session. Its pane.
pub fn to_terminal(root: &str, p: &mux::Pane, who: Who) -> Result<String, String> {
    if p.agent == "codex" { return Err(format!("Attach from your shell with mallee sub terminal {}", called(p))); }
    if !crate::wired::is(&p.id) { return Err(format!("{} has a terminal of its own already", called(p))); }
    p.current(&mux::all_panes())?;
    let (state, question) = observe(p);
    if state == State::Working || question.is_some() { return Err(format!("{} is at work. Stop it or wait, then open its terminal.", called(p))); }
    let dir = std::path::Path::new(&p.stream);
    // words sent meanwhile wait, and go to the new one (mux::moved_to)
    let _input = mux::input(&p.id)?;
    let took = mux::taking(&p.id, p.pid);
    let wire = mallee_driver::wire::at(dir);
    let id = wire.session(dir).ok_or_else(|| format!("{} has no session yet to open", called(p)))?;
    let mut argv = wire.terminal(dir, &p.agent, &id)?;
    argv.splice(0..0, ["env".to_string(), "MALLEE_REVIEW_AGENT=1".into(), format!("MALLEE_REVIEW_AUTHOR={}", p.agent)]);
    let (labels, cwd) = (moved(&p.id), p.folder().to_string());
    // the new one stands before the old one is stopped (at rest, it writes nothing): failing, the old one stays
    let pane = mux::open_with_parent(root, &cwd, &p.agent, &argv, Some((&p.parent, &p.name)), "", who)?;
    stands(&pane, p)?;
    // words that came meanwhile went to the old one: it is not closed with them
    let (state, question) = observe(p);
    if state == State::Working || question.is_some() {
        mux::close(&pane);
        return Err(format!("{} got to work meanwhile. Stop it or wait, then open its terminal.", called(p)));
    }
    for (k, v) in &labels { mux::tag(&pane, k, v); }
    takes_over(&p.id, &pane, &id);
    mux::tag(&pane, "took", &took);
    mux::close(&p.id);
    crate::wired::forget(&p.id);
    Ok(pane)
}

/// The way back: its terminal is closed, and its session taken up again over its protocol.
pub fn to_protocol(root: &str, p: &mux::Pane, who: Who) -> Result<String, String> {
    if crate::wired::is(&p.id) { return Err(format!("{} has no terminal to close", called(p))); }
    if mallee_driver::wire::of(&p.agent).is_none() || !p.machine.is_empty() { return Err(format!("mallee drives {} by its screen", called(p))); }
    p.current(&mux::all_panes())?;
    closable(p, None).map_err(|e| e.to_string())?;
    let _input = mux::input(&p.id)?;
    let took = mux::taking(&p.id, p.pid);
    if let Some(server) = mux::server_of(&p.id) {
        let _server = mux::input(&server)?;
        let dir = crate::wired::dir(&server);
        let wire = mallee_driver::wire::at(&dir);
        if !mallee_driver::wire::alive(&dir) || wire.session(&dir).as_deref() != Some(p.conversation())
            || !matches!(wire.state(&dir), Some(mallee_driver::wire::State::Resting))
        {
            return Err("The Codex session is unavailable or busy. Its terminal stays open.".into());
        }
        closable(p, None).map_err(|e| e.to_string())?;
        for (k, v) in moved(&p.id) { mux::tag(&server, &k, &v); }
        mux::tag(&server, "name", &p.name);
        mux::tag(&server, "took", &took);
        takes_over(&p.id, &server, p.conversation());
        // Closing a still-linked client would stop the server too.
        crate::wired::unlabel(&server, "mallee_client")?;
        mux::close(&p.id);
        return Ok(server);
    }
    let mut id = p.conversation().to_string();
    // opencode's window says its conversation at its first turn: until then, the one it was opened on
    if id.is_empty() && p.agent == "opencode" { id = mux::tagged(&p.id, "replaced").split(' ').nth(2).unwrap_or_default().to_string(); }
    if id.is_empty() { return Err(format!("{} has no conversation yet to take up", called(p))); }
    let mode = mode_to_keep(&p.agent, mux::mode_there(&p.id, &p.agent).as_deref(), &mux::tagged(&p.id, "mode"))?;
    let labels = moved(&p.id);
    let of = |k: &str| labels.iter().find(|l| l.0 == k).map_or_else(String::new, |l| l.1.clone());
    let argv = crate::agents::argv(&p.agent, &of("model"), &of("effort"), &[]);
    let start = mallee_driver::wire::Start { cwd: p.folder().into(), agent: p.agent.clone(), model: of("model"), effort: of("effort"), argv, mode, resume: Some(id.clone()), ..Default::default() };
    let old_pid = mux::pid(&p.id).unwrap_or_default();
    // as above: its protocol takes the session up first, and its terminal closes only then
    let pane = mux::open_wired(root, &p.parent, &p.name, start, who)?;
    stands(&pane, p)?;
    if let Err(e) = closable(p, None) {
        mux::close(&pane);
        return Err(e.to_string());
    }
    for (k, v) in &labels { mux::tag(&pane, k, v); }
    mux::tag(&pane, "conv", &id);
    // said before the old one goes: a screen on it follows, instead of finding it ended
    mux::tag(&pane, "replaced", &format!("{} {old_pid} {id}", p.id));
    mux::tag(&pane, "took", &took);
    mux::close(&p.id);
    Ok(pane)
}

/// The mode a thread goes on in: what was set last; asked for by an agent, never looser than ask (or plan).
fn resumed_in(who: Who, set: String) -> String {
    if matches!(who, Who::Itself) && set != "plan" { "ask".into() } else { set }
}

/// A thread that was driven over its protocol goes on over it: the same session, and the model (`chosen`: another one) and
/// mode it had. Never in a terminal of its own by itself: where it can't, that is said, and the next time it goes there.
pub(crate) fn go_on_wired(old: &str, chosen: Option<(String, String)>, who: Who) -> Result<String, String> {
    // one at a time, from the look at its record till the new one stands: never two agents on one session
    let going = std::fs::File::create(crate::wired::dir(old).join("going")).map_err(|e| format!("It can't be taken up: {e}"))?;
    going.try_lock().map_err(|_| "It is being taken up already.")?;
    let labels = crate::wired::past(old).ok_or("it runs already, or is no thread that had a protocol")?;
    let of = |k: &str| labels.get(&format!("mallee_{k}")).cloned().unwrap_or_default();
    let detached = of("parent") == mux::SWITCHING;
    if detached && (crate::wired::there(old) || of("replaced_by").is_empty() || of("parent_was").is_empty()) {
        return Err(crate::switching::GOING.into());
    }
    // Its task belongs in the history. Its name, checkout and place under a lead belong to the successor.
    let task = of("task");
    let (agent, cwd, dir) = (of("agent"), of("cwd"), crate::wired::dir(old));
    let taken = (|| {
        let wire = mallee_driver::wire::at(&dir);
        if !wire.can(&dir).resume { return Err(format!("{agent} can't take a conversation up again over its protocol.")); }
        let id = wire.session(&dir).ok_or_else(|| format!("{agent} never said which session this was."))?;
        let mode = resumed_in(who, wire.mode(&dir)?);
        let (model, effort) = chosen.unwrap_or_else(|| (of("model"), of("effort")));
        let argv = crate::agents::argv(&agent, &model, &effort, &[]);
        let mut env = if agent == "claude" { vec![("CLAUDE_CODE_ENTRYPOINT".into(), "mallee".into())] } else { Vec::new() };
        env.extend(Some(of("koala_project")).filter(|p| !detached && !p.is_empty()).map(|p| ("MALLEE_KOALA_PROJECT".to_string(), p)));
        let remote = if agent == "codex" && !of("machine").is_empty() {
            let host = crate::remote::machine::target(&of("machine"))?;
            if host.ssh != of("ssh") || of("worktree").is_empty() { return Err("The remote workspace changed.".into()); }
            Some((host.ssh, of("worktree")))
        } else { None };
        let start = mallee_driver::wire::Start { cwd: cwd.as_str().into(), agent: agent.clone(), model, effort, argv, mode: mode.clone(), remote, resume: Some(id.clone()),
            rules: wired_rules(&agent, &crate::memory::facts_here()), env, ..Default::default() };
        let of = |k: &str| if detached && !matches!(k, "model" | "effort" | "machine" | "ssh") { String::new() } else { of(k) };
        let name = Some(of("name")).filter(|n| !n.is_empty() && mux::try_all_panes().is_ok_and(|p| names::available(&p, n).is_ok())).unwrap_or_default();
        let pane = mux::open_wired(&cwd, &of("parent"), &name, start, who)?;
        // A helper's working directory may be a sibling checkout. Its manager still owns the session.
        if !of("parent").is_empty() && !of("space").is_empty() { mux::tag(&pane, "space", &of("space")); }
        crate::wired::carry(old, &crate::wired::dir(&pane), task);
        for k in MOVES { if !of(k).is_empty() { mux::tag(&pane, k, &of(k)); } }
        mux::tag(&pane, "conv", &id);
        // (the label from before may say a looser one)
        mux::tag(&pane, "mode", &mode);
        Ok(pane)
    })();
    taken.map_err(|why: String| {
        if agent == "codex" { return format!("Codex could not resume over app-server: {why}. Nothing was sent."); }
        crate::wired::refused(old);
        let why = why.trim_end_matches('.');
        format!("{agent} can't go on over its protocol: {why}. Nothing was sent. Send or run it again and it leaves the protocol, to go on in a terminal of its own.")
    })
}

/// A live sub renamed, if the name is free. What was done, said.
pub fn rename(key: &str, name: &str) -> Result<String, String> {
    names::check(name)?;
    let _claim = names::lock()?;
    let panes = mux::try_all_panes()?;
    let p = names::resolve(&panes, key)?;
    if p.name != name {
        names::available(&panes, name)?;
        names::set(&p.id, name)?;
    }
    Ok(format!("{} is now {name}", p.name))
}

/// The folder a sub was started from: the repository its folder is of (the main checkout of a
/// worktree), or its pane's folder outside git.
pub fn folder_of(p: &mux::Pane) -> String {
    let dir = mux::cwd(&p.id);
    let common = git(&dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"]);
    match std::path::Path::new(&common).parent() {
        Some(top) if !common.is_empty() => top.to_string_lossy().into_owned(),
        _ => dir,
    }
}

/// The thread of each sub whose agent's hooks do not say its session. agy's process says it, and opencode's
/// window, or it has none yet; another's is one of its agent's threads in its folder, begun since it started, that begins with its task and no other
/// sub holds (not by time alone: one waiting to be trusted begins its thread late). Found again
/// each time, not kept.
pub fn place_sessions(subs: &mut [mux::Pane]) {
    let mut folders: Vec<_> = subs.iter().filter(|p| p.agent_session.is_empty() && p.agent != "agy" && !mux::says_itself(&p.agent)).map(|p| p.folder().to_owned()).collect();
    folders.sort();
    folders.dedup();
    let threads = if folders.is_empty() { vec![] } else { readers::list_all(&folders) };
    place_sessions_with(subs, &threads);
}

/// Match against an existing timeline without starting another provider scan per sub.
pub fn place_sessions_with(subs: &mut [mux::Pane], threads: &[readers::Conversation]) {
    for p in subs.iter_mut().filter(|p| p.agent == "agy" && p.agent_session.is_empty()) {
        p.agent_session = crate::session::said_session(p.pid, "agy").unwrap_or_default();
    }
    let mut taken: Vec<String> = subs.iter().map(|p| p.agent_session.clone()).filter(|s| !s.is_empty()).collect();
    // opencode's has no file: when it was begun is its reader's to say
    let born = |c: &readers::Conversation| u64::try_from(readers::thread::begun(c)).unwrap_or(0);
    let mut order: Vec<_> = subs.iter_mut().filter(|p| p.agent_session.is_empty() && p.agent != "agy" && !mux::says_itself(&p.agent)).collect();
    order.sort_by_key(|p| std::cmp::Reverse(p.since));
    for p in order {
        if p.task.is_empty() { continue; }
        let after = p.since.unwrap_or_default().saturating_sub(5);
        let matches = threads.iter().filter(|c| c.agent == p.agent && std::path::Path::new(&c.cwd) == std::path::Path::new(p.folder())
            && !taken.contains(&c.id) && !c.asked.is_empty() && (c.asked.starts_with(&p.task) || p.task.starts_with(&c.asked)));
        if let Some((_, c)) = matches.map(|c| (born(c), c)).filter(|(at, _)| *at >= after).min_by_key(|(at, _)| *at) {
            taken.push(c.id.clone());
            p.agent_session = c.id.clone();
        }
    }
}

/// `mallee sub board …`: the tasks an agent and its subs share (see board.rs).
fn board(root: &str, rest: &[String]) -> Result<(), String> {
    use crate::board;
    let f = board::file(root);
    let num = |w: Option<&String>| w.and_then(|w| w.trim_start_matches('#').parse::<u32>().ok());
    let (cmd, words) = match rest.split_first() {
        None => return Ok(println!("{}", board::said(&board::read(&f), &mux::try_all_panes()?))),
        Some((c, w)) => (c.as_str(), w),
    };
    // A handoff can rewrite the same board while a task is being assigned or completed.
    let claim = names::lock()?;
    let finish = |n: u32| format!("when it is done: mallee sub board done {n} \"<what it came to, in one line>\"");
    match cmd {
        "add" => {
            let what = words.join(" ");
            if what.trim().is_empty() {
                return Err("mallee sub board add <task>".into());
            }
            let n = board::add(&f, what.trim())?;
            println!("task {n} is on the board; mallee sub board give {n} <name> hands it to a sub");
        }
        "give" | "give-once" => {
            let (n, id) = (num(words.first()).ok_or(HELP)?, words.get(1).ok_or(HELP)?);
            // a sub that cannot be told is not given it (asked with no one waiting on the names)
            drop(claim);
            mux::reach(&names::resolve(&mux::try_all_panes()?, id)?.id)?;
            let claim = names::lock()?;
            let panes = mux::try_all_panes()?;
            let p = names::resolve(&panes, id)?;
            crate::acts::may_ask(p)?;
            let was = board::checked(&f)?.into_iter().find(|t| t.n == n);
            if cmd == "give-once" && was.as_ref().is_some_and(|t| !t.by.is_empty()) {
                return Err(format!("Task {n} is already assigned. Check task_list before sending again."));
            }
            let t = board::take(&f, Some(n), &id_of(&p.id), &panes)?;
            remember_board(&p.id, root);
            drop(claim);
            let words = format!("Your task, number {n} on the board mallee keeps for us: {}\n\nWhen it is done, run: mallee sub board done {n} \"<what it came to, in one line>\"", t.what);
            let told = if !crate::halt::by_agent() && crate::halt::of(&p.id).is_some() { tell_unless_stopped } else { tell_or_hold };
            let kept = assign(p, &t.what).and_then(|()| told(p, &words)).map_err(|e| {
                if maybe_sent(&e) { return e; }
                // neither sent nor kept: anybody can have it
                match names::lock().and_then(|_claim| was.map_or(Ok(()), |was| board::put_back(&f, was, &t))) {
                    Ok(()) => e,
                    Err(why) => format!("{e} {why}"),
                }
            })?;
            println!("{}", kept.unwrap_or_else(|| format!("{} {} has task {n} and was told; mallee sub wait {}", p.name, p.agent, p.name)));
        }
        "take" => {
            let me = me();
            let by = if me.is_empty() { "you".to_string() } else { id_of(&me) };
            let t = board::take(&f, num(words.first()), &by, &mux::try_all_panes()?)?;
            if !me.is_empty() { remember_board(&me, root); }
            println!("task {}: {}\n{}", t.n, t.what, finish(t.n));
        }
        "done" => {
            let n = num(words.first()).ok_or(HELP)?;
            let t = board::done(&f, n, words[1..].join(" ").trim())?;
            println!("task {n} is done: {}", t.what);
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}

/// Compare members can start in the same process and second. Each needs its own input.
fn stream_dir() -> Result<std::path::PathBuf, String> {
    let dir = crate::wired::streams();
    std::fs::create_dir_all(&dir).and_then(|()| tempfile::Builder::new().prefix("sub-").tempdir_in(&dir))
        .map(tempfile::TempDir::keep).map_err(|e| format!("mallee sub: {}: {e}", dir.display()))
}

/// Stops the turn of one driven over its protocol.
pub(crate) fn wire_stop(stream: &str,pane:&str) -> Result<(), String> {
    let dir = std::path::Path::new(stream);
    mallee_driver::wire::at(dir).stop_turn(dir).inspect(|_| { if crate::api::side::enabled() { crate::kept::record_stop(pane,true); } })
}

/// What one driven over its protocol asks, the first still open.
pub(crate) fn wire_pending(stream: &str) -> Option<mallee_driver::wire::Request> {
    let dir = std::path::Path::new(stream);
    mallee_driver::wire::at(dir).pending(dir)
}

pub fn interrupt(p: &mux::Pane) -> Result<(), String> {
    p.current(&mux::all_panes())?;
    mux::reach(&p.id)?;
    match p.stream.as_str() {
        s if !s.is_empty() => wire_stop(s,&p.id),
        _ => {
            let input = mux::queued_input(&p.id)?;
            mux::may_key(&p.id, &p.agent)?;
            // ⌃C on one at rest is on its way to ending it; the others' key also ends a question, or a turn only just begun
            let works = if crate::slash::stop_keys(&p.agent) == ["C-c"] { observe(p).0 == State::Working }
                else { crate::acts::works(p) || observe(p).0 == State::Waiting || crate::acts::just_sent(&p.id) };
            if !works { return Err(format!("{} is not working", p.name)); }
            crate::acts::stopping(&p.id, || mux::stop(&p.id, &p.agent))?;
            drop(input);
            let since = std::time::Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(300));
                if !crate::acts::draws_work(p) { return Ok(()); }
                if since.elapsed() >= crate::session::STOP_TIMEOUT { return Err(format!("{} {WORKS_ON}", p.name)); }
            }
        }
    }
}

/// Stops the turn of the agent named, with the key its kind takes, wherever it is shown. Waits for
/// what is being typed and for its rest: never on a screen's thread.
pub fn stop_turn(p: &mux::Pane) -> Result<(), String> {
    crate::acts::hold(&p.id);
    let input = mux::queued_input(&p.id)?;
    let panes = mux::all_panes();
    let live = p.current(&panes)?;
    if !live.stream.is_empty() {
        if observe(live).0 != State::Working { return Err("The turn has ended".into()); }
        return interrupt(live);
    }
    crate::acts::stop(&live.id, &live.agent)?;
    drop(input);
    if live.agent == "claude" { crate::acts::rests_after_stop(live); }
    Ok(())
}

/// opencode's page after a no to one of its own subagents' requests, where nothing is refused until it is sent; or a
/// request whose choices are off the screen.
pub(crate) fn wants_reason(agent: &str, screen: &str) -> bool {
    agent == "opencode" && screen.lines().any(|l| l.trim_start().starts_with('┃') && (l.contains("Reject permission") || l.contains("△ Permission required")))
}

/// The subs an agent started, and those they started: no other agent's.
pub fn under<'a>(panes: &'a [mux::Pane], agent: &str) -> Vec<&'a mux::Pane> {
    // (a pane named its own parent is no sub of itself)
    let mut found: Vec<&mux::Pane> = panes.iter().filter(|p| p.parent == agent && p.id != agent).collect();
    let mut i = 0;
    while i < found.len() {
        // (a pane named its own parent would go round for ever)
        let next: Vec<_> = panes.iter().filter(|p| p.parent == found[i].id && p.id != agent && !found.iter().any(|f| f.id == p.id)).collect();
        found.extend(next);
        i += 1;
    }
    found
}

// (true of one that ended by itself too, where that can't be told)
const OWN_SHELL: &str = "Mallee can't end it from here: it was started in your own shell. Look there.";

/// What ends with an agent in a shell of the person's; none, it has ended by itself. Refused where that isn't sure.
fn its(p: &mux::Pane) -> Result<Vec<crate::terminal_link::Process>, String> {
    // (processes are looked at on this computer: the same number is something else here)
    if mux::under() != mallee_mux::Mux::Tmux || !mallee_mux::at::At::now().is_here() || !p.machine.is_empty() { return Err(OWN_SHELL.into()); }
    if p.pid == 0 || mux::pid(&p.id) != Some(p.pid) { return Err(OWN_SHELL.into()); }
    let adopted = mux::try_tagged(&p.id, "adopted")?;
    let taken = p.terminal.as_ref().map(|sh| sh.group).filter(|g| *g != 0).or_else(|| adopted.strip_prefix("group:")?.parse().ok());
    crate::terminal_link::its_now(p.pid, &p.agent, taken).ok_or_else(|| OWN_SHELL.into())
}

/// Whether it is known to have ended by itself, in a shell of the person's.
fn over(p: &mux::Pane) -> bool { p.own_shell() && its(p).is_ok_and(|its| its.is_empty()) }

/// Whether `end_agent` would know what to end. Nothing is touched.
pub fn may_end(p: &mux::Pane) -> Result<(), String> {
    if !p.own_shell() || !mux::there(&p.id) { Ok(()) } else { its(p).map(|_| ()) }
}

/// The one way an agent ends, whoever asks. A pane that mallee opened is closed, by the mark it got then. Any other is the
/// person's: the agent ends alone, with what it started, and the shell stays, no thread's any more. Where that can't be done
/// it says so, and nothing is closed.
// ponytail: up to 3 s on the caller's time, the screen's too, for one that doesn't end at once
pub fn end_agent(p: &mux::Pane) -> Result<(), String> {
    back::forget(p.conversation());
    if closed(p)? { return Ok(()); }
    // (nothing is typed there while it ends, and then never again: `mux::left`)
    let _input = mux::input(&p.id)?;
    end_own(p)
}

/// `end_agent`, for one that holds the lock on what is typed there.
fn end_held(p: &mux::Pane) -> Result<(), String> {
    back::forget(p.conversation());
    if closed(p)? { Ok(()) } else { end_own(p) }
}

/// Ended with its pane, which mallee opened, or gone already; false: it runs in a shell of the person's.
fn closed(p: &mux::Pane) -> Result<bool, String> {
    if mux::try_tagged(&p.id, "started")? == "1" { mux::try_close(&p.id)?; return Ok(true); }
    if !mux::there(&p.id) { return Ok(true); }
    if p.alive == Some(false) { mux::left(&p.id); return Ok(true); }
    Ok(false)
}

fn end_own(p: &mux::Pane) -> Result<(), String> {
    let its = its(p)?;
    if !its.is_empty() {
        crate::acts::hold(&p.id);
        if !crate::terminal_link::end(&its) { return Err(format!("{} still runs: it didn't end when asked to. End it in your own shell. What waits for it stays held until you write to it.", p.agent)); }
        crate::terminal_link::leaves_screen(&p.id);
    }
    mux::left(&p.id);
    Ok(())
}

/// What came of asking to stop an agent with the subs the person was shown.
pub enum Stopped {
    /// it ended, and those subs with it
    All,
    /// others are under it now: nothing was ended
    Changed(Vec<mux::Pane>),
    /// one was asked to end and may run on, and why; those before it have ended
    Part(String),
}

/// By its name, else as its agent.
pub(crate) fn called(p: &mux::Pane) -> &str { if p.name.is_empty() { &p.agent } else { &p.name } }

/// Ends the agent named and the subs under it, the lowest first, where they are still those `known`;
/// every checkout stays, whatever is in it.
pub fn stop_agent(p: &mux::Pane, known: &[mux::Pane]) -> Result<Stopped, String> { stop_each(p, known, end_agent) }

/// `stop_agent`, for one that holds the lock on what is typed to each of them.
pub(crate) fn stop_held(p: &mux::Pane, known: &[mux::Pane]) -> Result<Stopped, String> { stop_each(p, known, end_held) }

/// An error: nothing was ended.
fn stop_each(p: &mux::Pane, known: &[mux::Pane], end: fn(&mux::Pane) -> Result<(), String>) -> Result<Stopped, String> {
    let panes = mux::try_all_panes()?;
    let live = p.current(&panes)?;
    let subs = under(&panes, &live.id);
    if !same_panes(&subs, known) { return Ok(Stopped::Changed(subs.into_iter().cloned().collect())); }
    for p in subs.iter().copied().chain([live]) { may_end(p).map_err(|e| if p.id == live.id { e } else { format!("{}: {e}", called(p)) })?; }
    for s in subs.iter().rev() {
        mux::person_ends(s);
        if let Err(e) = end(s) { return Ok(Stopped::Part(format!("{}: {e}", called(s)))); }
    }
    mux::person_ends(live);
    if let Err(e) = end(live) { return Ok(Stopped::Part(e)); }
    Ok(Stopped::All)
}

/// The same agents, in whatever order: a pane's id can be another's later, not with its process.
fn same_panes(now: &[&mux::Pane], known: &[mux::Pane]) -> bool {
    now.len() == known.len() && now.iter().all(|p| known.iter().any(|k| (&k.id, k.pid) == (&p.id, p.pid)))
}

/// Says words to a sub as its next turn, and when.
pub fn tell(p: &mux::Pane, words: &str) -> Result<(), String> { tell_by(p, words, Who::Itself) }

pub(crate) fn tell_by(p: &mux::Pane, words: &str, who: Who) -> Result<(), String> {
    tell_with_input(p, words, who, None)
}

pub(crate) fn tell_with_input(p: &mux::Pane, words: &str, who: Who, input: Option<std::fs::File>) -> Result<(), String> {
    let may = |p: &mux::Pane| {
        if matches!(who, Who::Itself) { crate::halt::may_begin(&p.id)?; }
        crate::acts::may_ask(p)
    };
    crate::models::check_slash_model(&p.agent, words)?;
    let panes = mux::all_panes();
    let current = p.current(&panes)?;
    match p.stream.as_str() {
        s if !s.is_empty() => {
            mux::reach(&p.id)?;
            may(p)?;
            mux::say_stream(p, words, who)?;
        }
        _ if input.is_some() => {
            may(current)?;
            mux::say_to_locked(p, words, None, who)?;
        }
        _ => mux::say_if(&p.id, &p.agent, Some(p), words, who, may)?,
    }
    mux::tag(&p.id, "sent", &now().to_string());
    Ok(())
}

/// Keeps a sub's task with its pane until it is told (`give_held`).
fn keep(pane: &str, task: &str) -> Result<(), String> {
    let kept = if !crate::wired::is(pane) && mux::under() == mux::Mux::Tmux {
        tmux::label_words(pane, "mallee_pending", task)
    } else {
        mux::tag(pane, "pending", task);
        if tag(pane, "pending") == task { Ok(()) } else { Err("its terminal did not take it".into()) }
    };
    kept.map_err(|e| format!("Its task could not be kept for it: {e}. Give it again."))
}

/// Gives a sub the task kept for it: at its start, or once its question is answered. Kept until it is told, so a
/// machine offline or an agent not up yet keeps it; by one mallee at a time, so it is told once. That it is being given
/// is noted first: a mallee killed at it may have typed it, and then nobody types it again unseen. Typed and surely not
/// sent (`typed`: a question came before the Enter), it is kept too, and only that Enter is given, never the words again.
pub(crate) fn give_held(p: &mux::Pane, task: &str) -> Result<(), String> {
    let Some(_giving) = mux::pane_lock(&p.id, "held")? else { return Ok(()) };
    if tag(&p.id, "pending") != task { return Ok(()); }
    if crate::halt::of(&p.id).is_some() { return Err(format!("{} {} has its task then.", crate::halt::HELD, p.name)); }
    if !queue::admit(p)? { return Ok(()); }
    // one still coming up shows no question either: a claude or pi has to show its prompt
    let up = !p.stream.is_empty() || !matches!(p.agent.as_str(), "claude" | "pi") || prompts(&p.agent, &mux::capture(&p.id));
    // when that began: its reply is looked for from there
    let (left, began) = (tag(&p.id, "giving"), now().to_string());
    let told = if !left.is_empty() {
        Err(format!("Mallee ended while it gave {} its task. It {} there.", p.name, crate::remote::machine::MAYBE_SENT))
    } else if !up {
        Err(format!("{} isn't at its prompt yet. Nothing was sent.", p.agent))
    } else {
        let message;
        let task = if p.machine.is_empty() && tag(&p.id, "brief") == "1" {
            message = crate::context::prepared(p.folder(), &p.agent, task);
            message.as_str()
        } else { task };
        mux::tag(&p.id, "giving", &began);
        let goes = if tag(&p.id, "giving").is_empty() { Err("Its terminal doesn't answer. Nothing was sent.".into()) }
            else if tag(&p.id, "typed").is_empty() { tell(p, task) }
            else {
                mux::send_typed(p, task, Who::Itself).and_then(|sent| if sent { mux::tag(&p.id, "sent", &now().to_string()); Ok(()) }
                    else { Err(format!("Its task was typed, and can't be seen in its box now. It {} there.", crate::remote::machine::MAYBE_SENT)) })
            };
        goes.and_then(|()| left_its_box(p, task))
    };
    if told.as_ref().is_err_and(|e| e.contains(mallee_mux::tmux::NOT_ENTERED)) {
        mux::tag(&p.id, "typed", "1");
        // (not written: it stays as after a kill, for untyped it would be typed again)
        if !tag(&p.id, "typed").is_empty() { mux::untag(&p.id, "giving"); }
        return Err(format!("Its task stands in its box, not sent yet. {} is given it once it can be.", p.name));
    }
    let unsure = told.as_ref().is_err_and(|e| maybe_sent(e));
    // followed as one that was told, for it may be at work on it
    if unsure { mux::tag(&p.id, "sent", if left.is_empty() { &began } else { &left }); }
    if unsure || told.is_ok() { for k in ["pending", "typed", "queued", "brief"] { mux::untag(&p.id, k); } }
    mux::untag(&p.id, "giving");
    told.map_err(|e| if maybe_sent(&e) { e } else { format!("{e} {} is given it once it can be.", p.name) })
}

/// Enter can leave words in the box they were typed in: after a \ it is a line break, after an @name it picks a file.
fn left_its_box(p: &mux::Pane, words: &str) -> Result<(), String> {
    let stands = || match p.agent.as_str() {
        "claude" | "codex" => tmux::check_draft(&p.id, &p.agent).is_err(),
        "pi" => tmux::pasted("pi", &tmux::screen(&p.id, "pi"), words) == Some(true),
        _ => false,
    };
    if !p.stream.is_empty() || mux::under() != mux::Mux::Tmux { return Ok(()); }
    let began = Instant::now();
    while stands() {
        if began.elapsed() > Duration::from_secs(5) { return Err(format!("{} doesn't show that it took its task. It {} there.", p.agent, crate::remote::machine::MAYBE_SENT)); }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// What is said of an agent that ends with a task still kept for it.
fn not_given(pane: &str) -> &'static str { if tag(pane, "pending").is_empty() { "" } else { ". Its task was not given." } }

/// Whether a send that failed may have left words there all the same.
pub fn maybe_sent(e: &str) -> bool {
    e.contains(crate::remote::machine::MAYBE_SENT)
}

/// `tell`, and while all agents are stopped what another agent says is kept until that is lifted. A person's own goes.
pub(crate) fn tell_unless_stopped(p: &mux::Pane, words: &str) -> Result<Option<String>, String> {
    let Ok(who) = crate::halt::asked(&p.id) else { return tell_or_hold(p, words) };
    tell_by(p, words, who)?;
    who.went(&p.id);
    Ok(None)
}

/// Told now, or held for when its machine is back. After the task before it, never while that one is being given: that one is
/// settled whole (`give_held`), and what was joined to it meanwhile would go with it, though its lead was told it is kept.
/// What to say of one that is kept: no failure, or its lead would give it again.
pub(crate) fn tell_or_hold(p: &mux::Pane, task: &str) -> Result<Option<String>, String> {
    // (not held: nobody looks for the end of its limit)
    crate::acts::may_ask(p)?;
    // one that doesn't come up loses all that is kept for it, mostly with its pane (`start`): nothing is joined there before that is known
    mux::wait_started(&p.id, || false)?;
    let unsettled = || format!("Not sent and not kept: it isn't clear yet whether {0} has the task before this one. Look there (mallee sub read {0}), then give this one again.", p.name);
    let began = Instant::now();
    // (who gives one looks at its box for some 5 seconds before its Enter, and as long after it)
    let _giving = loop {
        if let Some(lock) = mux::pane_lock(&p.id, "held")? { break lock; }
        if began.elapsed() > Duration::from_secs(20) { return Err(unsettled()); }
        std::thread::sleep(Duration::from_millis(100));
    };
    // read anew: its hook can have named its conversation while it was waited for. One that ended is given nothing any more,
    // though its pane can stand there still
    let there = || mux::try_all_panes()?.into_iter().find(|now| (&now.id, now.pid, &now.agent) == (&p.id, p.pid, &p.agent) && now.alive.unwrap_or_else(|| mux::alive(&now.id)))
        .ok_or_else(|| format!("Not sent and not kept: {} isn't running any more.", p.name));
    let p = &there()?;
    // (tmux not answering is no empty label: the task before it would be written over)
    let held = mux::try_tagged(&p.id, "pending")?;
    if !held.is_empty() {
        // it stands in its box, or a mallee was killed at it: joined to that, neither would be known there again
        if ["typed", "giving"].iter().any(|k| !tag(&p.id, k).is_empty()) { return Err(unsettled()); }
        keep(&p.id, &format!("{held}\n\n{task}"))?;
        return Ok(Some(format!("Kept, not sent yet: {} gets the task before this one first, then this one. Don't give it again.", p.name)));
    }
    tell(p, task).map(|()| None).or_else(|e| {
        if maybe_sent(&e) { return Err(e); }
        there()?;
        // left by a mallee killed once that task was settled: not of this one
        mux::untag(&p.id, "giving");
        match keep(&p.id, task) {
            Ok(()) => Ok(Some(format!("Kept, not sent yet: {} is given it once it can be. Don't give it again.", p.name))),
            Err(lost) => Err(format!("{e} {lost}")),
        }
    })
}

pub(crate) fn codex_terminal(p: &mux::Pane) -> Result<Vec<String>, String> {
    let dir = std::path::Path::new(&p.stream);
    let wire = mallee_driver::wire::at(dir);
    let id = p.conversation();
    if id.is_empty() { return Err("Codex has no thread to attach to yet".into()); }
    if wire.name() != "codex" || wire.session(dir).as_deref() != Some(id) {
        return Err("The Codex thread changed. Open it again.".into());
    }
    let mut argv = wire.terminal(dir, &p.agent, id)?;
    codex_updates(&mut argv);
    Ok(argv)
}

fn codex_updates(argv: &mut Vec<String>) {
    if argv.first().is_some_and(|a| a == "codex") && crate::files::read(&crate::config_file("codex-updates")).as_deref() == Ok("off") {
        argv.splice(1..1, ["-c".into(), "check_for_update_on_startup=false".into()]);
    }
}

/// `own`: what the session of a claude, codex or pi on another machine is noted by there, "" for none: `last_session`
/// reads it. Claude is started as that one; pi says its own there, by an extension given to it alone; codex in its title.
pub fn interactive_argv(mut argv: Vec<String>, task: Option<&str>, on: &str, cwd: &str, own: &str) -> Vec<String> {
    let agent = argv[0].clone();
    if on.is_empty() { codex_updates(&mut argv); }
    if !own.is_empty() && agent == "claude" {
        // at its start, after /clear or /resume, and with each message
        let note = format!(r#"s=$(tr -d '\n' | sed -n 's/.*"session_id" *: *"\([^"]*\)".*/\1/p'); echo "$s" > "$HOME/.cache/mallee/own-{own}""#);
        let on = serde_json::json!([{ "hooks": [{ "type": "command", "command": note }] }]);
        argv.extend(["--settings".into(), serde_json::json!({ "hooks": { "SessionStart": on, "UserPromptSubmit": on } }).to_string()]);
    }
    // ssh joins its trailing arguments as shell text. The task belongs inside the agent's argv.
    if let Some(task) = task {
        argv.extend(["--".into(), task.into()]);
    }
    if on.is_empty() { return argv; }
    if !own.is_empty() {
        // at its start and with each turn; after /new, /resume or /fork, which a pi before 0.65 says by names of their own.
        // Where it can't be written none is noted: an old one would be another conversation
        let says = format!(r#"import {{ rmSync, writeFileSync }} from "node:fs";
const own = process.env.HOME + "/.cache/mallee/own-{own}";
const note = (_, ctx) => {{ try {{ writeFileSync(own, ctx.sessionManager.getSessionId()); }} catch {{ try {{ rmSync(own, {{ force: true }}); }} catch {{}} }} }};
export default (pi) => {{ for (const event of ["session_start", "session_switch", "session_fork", "session_branch", "agent_start"]) pi.on(event, note); }};
"#);
        let run = if agent == "pi" { format!(r#"printf %s {} > "$f.ts"; pi="$1"; shift; exec "$pi" -e "$f.ts" "$@""#, tmux::quote(&says)) } else { r#"exec "$@""#.into() };
        let line = format!(r#"{}; mkdir -p "${{f%/*}}"; echo "$$ $(born $$)" > "$f.pid"; {run}"#, noted(own));
        argv.splice(0..0, ["sh".into(), "-c".into(), line, "sh".into()]);
    }
    // Keep the interactive PATH without oh-my-zsh's update question taking the first paste.
    let line = format!("cd {} && exec {}", tmux::quote(cwd), mallee_machines::run::shell_join(&argv));
    vec!["ssh".into(), "-t".into(), on.into(), "--".into(), format!(r#"exec env DISABLE_AUTO_UPDATE=true "$SHELL" -lic {}"#, tmux::quote(&line))]
}

/// An id for a session of claude's, and what another agent's is noted by: a random uuid.
pub(crate) fn session_id() -> Result<String, String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    (b[6], b[8]) = (b[6] & 0x0f | 0x40, b[8] & 0x3f | 0x80);
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

/// Whether it is an id as `session_id` makes them and claude, codex and pi name their sessions: it goes into a command and a file's name.
fn is_session(id: &str) -> bool {
    id.len() == 36 && id.char_indices().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == '-' } else { c.is_ascii_hexdigit() })
}

/// Where an agent on another machine has its session noted (codex's is in its title), and in `.pid` its process and when that began.
fn noted(own: &str) -> String {
    format!(r#"born() {{ echo $(ps -o lstart= -p "$1"); }}; f="$HOME/.cache/mallee/own-{own}""#)
}

/// How a codex's session begins, as its title says it: codex cuts it to 29 letters and "...".
fn titled(title: &str) -> Option<&str> {
    title.split([' ', '|']).filter_map(|w| w.strip_suffix("...")).find(|id| id.len() == 29 && is_session(&format!("{id}0000000")))
}

/// In the shell of a sub's machine: the process noted for it as `p`, when that began as `at`, and `runs` for whether it does.
fn process(p: &mux::Pane) -> String {
    // another program can have its number by now, and "pi" is in many a name
    let named = if p.agent == "pi" { r"[!Z]*[\ /]pi|[!Z]*[\ /]pi[\ /]*|[!Z]*[\ /]pi-coding-agent*".into() } else { format!("[!Z]*{}*", p.agent) };
    format!(r#"{}; runs() {{ case "$(ps -o stat= -o args= -p "$p")" in {named}) ;; *) false ;; esac; }}
read -r p at < "$f.pid" && [ -n "$at" ] || {{ echo "mallee-own none"; exit; }}"#, noted(&p.own))
}

/// What a line run on a sub's machine says of it; None where that didn't answer.
fn said_there(p: &mux::Pane, line: &str) -> Option<String> {
    use crate::remote::machine as hosts;
    let m = hosts::Machine { name: p.machine.clone(), ssh: p.ssh.clone(), ..Default::default() };
    hosts::request(&m, line).ok()?.lines().find_map(|l| l.strip_prefix("mallee-own ")).map(String::from)
}

/// Says the session a sub was in last on its machine, its agent there ended where it still runs: only once a session is
/// found, and looked for again after its end. As noted, or for codex the one that begins as `codex` says. That is no
/// subagent's, and the only one of that name, or it is none.
fn last_line(p: &mux::Pane, codex: &str) -> String {
    let session = if p.agent == "codex" {
        format!(r#"c=$(find "${{CODEX_HOME:-$HOME/.codex}}/sessions/" -type f -name 'rollout-*-{codex}*.jsonl'); s=
if [ -f "$c" ] && ! head -n 1 "$c" | grep -q '"parent_thread_id":"'; then s=${{c%.jsonl}}; s={codex}${{s##*{codex}}}; fi"#)
    } else {
        r#"s=$(cat "$f")"#.into()
    };
    format!(r#"{}
look() {{ {session}
}}
look; [ -n "$s" ] || {{ echo "mallee-own none"; exit; }}
if [ "$(born "$p")" = "$at" ]; then kill "$p"; n=0; while runs && [ $n -lt 50 ]; do sleep .1; n=$((n + 1)); done; fi
if runs; then echo "mallee-own running"; else look; echo "mallee-own ${{s:-none}}"; fi"#, process(p))
}

/// Says that machine's time and the last line of this session that names a model: a reply's, or codex's word of its next
/// turn. A helper of the agent's own (in the same file, or in one of its own) and what claude writes itself are none.
fn model_line(p: &mux::Pane, session: &str) -> String {
    let (dir, name, says) = match p.agent.as_str() {
        "codex" => ("${CODEX_HOME:-$HOME/.codex}/sessions/", format!("rollout-*-{session}.jsonl"), r#"grep '"type":"turn_context"'"#),
        "pi" => ("${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}/sessions/", format!("*{session}.jsonl"), r#"grep '"role":"assistant"'"#),
        _ => ("${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects/", format!("{session}.jsonl"), r#"grep '"type":"assistant"' | grep -v -e '"isSidechain":true' -e '"model":"<'"#),
    };
    format!(r#"c=$(find "{dir}" -type f -name '{name}' 2>/dev/null | head -n 1); [ -f "$c" ] && l=$(cat "$c" | {says} | tail -n 1) && printf 'mallee-own %s %s\n' "$(date +%s)" "$l""#)
}

/// The model of a reply made after the mark, where that is another one.
fn later_model(p: &mux::Pane, ask: impl FnOnce() -> Option<String>) -> Option<String> {
    // (before it is asked: a slow answer makes a reply older than it is, never newer, and the person's own choice stands)
    let now = crate::session::now();
    replied_on(&p.agent, &ask()?, now).filter(|(model, at)| *at > p.marked_at() && !same_model(&p.agent, &p.model, model)).map(|(model, _)| model)
}

/// The model that line names, and when, by this computer's clock. (`now`; the other's can be off)
fn replied_on(agent: &str, said: &str, now: i64) -> Option<(String, i64)> {
    let (there, line) = said.split_once(' ')?;
    let e: serde_json::Value = serde_json::from_str(line).ok()?;
    let at = crate::types::seconds(e["timestamp"].as_str()?)? + now - there.parse::<i64>().ok()?;
    let model = match agent {
        "codex" => e["payload"]["model"].as_str()?.to_string(),
        // (as the reader has it: provider/model)
        "pi" => match (e["message"]["provider"].as_str().unwrap_or(""), e["message"]["model"].as_str()?) {
            (by, model) if !by.is_empty() && !model.contains('/') => format!("{by}/{model}"),
            (_, model) => model.to_string(),
        },
        _ => e["message"]["model"].as_str()?.to_string(),
    };
    (!model.is_empty()).then_some((model, at))
}

/// Whether a reply on `said` is one of the model marked: claude's short names stand for a family, with its window ("opus[1m]").
pub(crate) fn same_model(agent: &str, marked: &str, said: &str) -> bool {
    let bare = |m: &str| m.split('[').next().unwrap_or(m).rsplit('/').next().unwrap_or(m).to_string();
    let (marked, said) = (bare(marked), bare(said));
    marked == said || agent == "claude" && crate::models::claude_families(&marked).iter().any(|family| said.contains(family))
}

/// The session a sub's agent was in last on its machine, its process there ended if it runs on without its
/// connection: two would write to one session. One that ended and is not yet collected (Z) is still listed, by name.
fn last_session(p: &mux::Pane) -> Result<String, String> {
    let unsaid = || format!("{} doesn't say which thread {} had there. Nothing was sent. Start a new thread with these words.", p.machine, p.agent);
    let codex = if p.agent == "codex" { titled(&p.title).ok_or_else(unsaid)? } else { "" };
    match said_there(p, &last_line(p, codex)).as_deref() {
        Some("running") => Err(format!("{} is still running on {}. Nothing was sent.", p.agent, p.machine)),
        Some(id) if is_session(id) => Ok(id.into()),
        // not a word of it: the connection went meanwhile
        None => Err(format!("{} didn't answer. Nothing was sent. {} may still be running there. Send it again once {} answers.", p.machine, p.agent, p.machine)),
        Some(_) => Err(unsaid()),
    }
}

/// What claude's own line under its message box says, from its sign on: the box stands between two rules drawn from the
/// screen's edge. The same words anywhere else are the conversation's, or a draft's.
fn mode_line(screen: &str) -> Option<&str> {
    let lines: Vec<&str> = screen.lines().collect();
    let rule = |l: &&str| l.starts_with("────");
    let foot = lines.iter().rposition(rule)?;
    let top = lines[..foot].iter().rposition(rule)?;
    if !lines[top + 1..foot].first()?.starts_with(['❯', '!']) { return None; }
    let mut signed = lines[foot + 1..].iter().filter_map(|l| {
        let l = l.trim_start();
        let l = ["-- INSERT -- ", "-- NORMAL -- "].iter().find_map(|vim| l.strip_prefix(vim)).unwrap_or(l);
        ["⏵⏵ ", "⏸ "].iter().find_map(|sign| l.strip_prefix(sign))
    });
    let line = signed.next()?;
    signed.next().is_none().then_some(line)
}

const CLAUDE_MODES: [(&str, &str); 4] = [("plan mode on", "plan"), ("manual mode on", "ask"), ("accept edits on", "edits"), ("auto mode on", "auto")];

/// Only a mode named on screen. A start flag may be stale, and a missing mode can be a clipped or wrapped line.
fn shown_mode(agent: &str, screen: &str) -> Option<&'static str> {
    match agent {
        "claude" => {
            let line = mode_line(screen)?;
            CLAUDE_MODES.iter().find(|(says, _)| line.starts_with(says)).map(|(_, mode)| *mode)
        }
        "grok" if prompts_there(agent, screen) && crate::live::mode(agent, screen).as_deref() == Some("always-approve") => Some("auto"),
        _ => None,
    }
}

/// Keep the same lock as a mode change until the task goes.
pub(crate) fn mode_input(p: &mux::Pane, mode: &str) -> Option<std::fs::File> {
    if !p.stream.is_empty() || !matches!(p.agent.as_str(), "claude" | "grok") { return None; }
    let input = mux::input(&p.id).ok()?;
    if mux::under() == mux::Mux::Tmux { tmux::check_unattached(&p.id).ok()?; }
    (shown_mode(&p.agent, &mux::capture(&p.id)) == Some(mode)).then_some(input)
}

/// The mode a claude is started again in: the one its last screen shows, for the person may have changed it there, and
/// never one that asks less than it was started with. One that asks where the screen doesn't say.
fn mode_again(started: &str, screen: &str) -> &'static str {
    let Some(shown) = mode_line(screen).and_then(|l| CLAUDE_MODES.iter().position(|(says, _)| l.starts_with(says))) else { return "ask" };
    CLAUDE_MODES[CLAUDE_MODES.iter().position(|(_, mode)| *mode == started).unwrap_or(shown).min(shown)].1
}

/// Whether `again` can start it once it ended: a sub on another machine, its agent gone with the connection to it, and
/// its session noted there. The last one in its folder may be another agent's.
// ponytail: claude, codex and pi, which say their session from there without mallee's hooks; the others don't.
pub fn can_go_on(p: &mux::Pane) -> bool {
    !p.parent.is_empty() && !p.ssh.is_empty() && !p.worktree.is_empty() && p.stream.is_empty() && is_session(&p.own) && p.agent != "codex"
}

/// Starts a sub whose connection to its machine was lost again: there, in its worktree and its terminal here, on the
/// session it was in last; then says these words to it. Its name, parent and tasks stay. An error that is
/// `maybe_sent` leaves it open whether it has them; after any other it has not. `goes` is asked once it is up, before
/// anything is typed: with an Err they stay unsaid.
pub fn again(p: &mux::Pane, words: &str, goes: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    if p.agent == "codex" { return Err("Legacy Codex terminals cannot reconnect. Nothing was sent. Start a new Codex thread.".into()); }
    let _starting = mux::pane_lock(&p.id, "again")?.ok_or("It is being started already. Nothing was sent.")?;
    let now_there = |alive| Ok::<_, String>(mux::try_all_panes()?.into_iter().find(|now| now.id == p.id && now.since == p.since && (now.alive != Some(false)) == alive));
    let p = &now_there(false)?.filter(can_go_on).ok_or("The agent changed. Nothing was sent.")?;
    mux::reach(&p.id)?;
    let resume = match p.agent.as_str() { "codex" => "resume", "pi" => "--session", _ => "--resume" };
    let session = last_session(p)?;
    // (what was seen last is true: a reply made there after the mark. Its effort was the other model's)
    let other = later_model(p, || said_there(p, &model_line(p, &session)));
    let (model, effort) = other.as_deref().map_or((p.model.as_str(), p.effort.as_str()), |model| (model, ""));
    let then = [p.agent.clone(), resume.into(), session];
    let dir = mux::cwd(&p.id);
    let mode = mode_again(&tag(&p.id, "mode"), &mux::capture(&p.id));
    if p.agent == "opencode" && matches!(mode, "ask" | "plan") {
        if !p.ssh.is_empty() {
            return Err("opencode in ask or plan mode is not supported on another machine".into());
        }
        crate::agents::opencode_ask_allowed(std::path::Path::new(&dir), &[])?;
    }
    let argv = crate::agents::with_mode(&p.agent, mode, crate::agents::argv(&p.agent, model, effort, &then))?;
    let mut argv = interactive_argv(argv, None, &p.ssh, &p.worktree, &p.own);
    argv.splice(0..0, ["env".to_string(), "MALLEE_REVIEW_AGENT=1".into(), format!("MALLEE_REVIEW_AUTHOR={}", p.agent)]);
    mux::under().restart_pane(&p.session, &p.id, &dir, None, &argv)?;
    up(p)?;
    if let Some(model) = &other {
        crate::switching::names(&p.id, model, "", None);
        mux::untag(&p.id, "effort");
    }
    let p = &now_there(true)?.ok_or("The agent changed. Nothing was sent.")?;
    let shown = |screen: &str| shows(screen, words);
    // (its title can be the lost one's still, a spinner in it)
    let (before, busy) = (shown(&mux::capture(&p.id)), observe(p).0 == State::Working);
    goes()?;
    tell(p, words)?;
    // Typed is not taken: only its turn, or the words gone from its prompt and into the thread, say so.
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(5) {
        let works = !busy && now_there(true).ok().flatten().is_some_and(|p| observe(&p).0 == State::Working);
        // (pi's box is read by its rules: one that can't be told may hold them still)
        let gone = || if p.agent == "pi" { tmux::pasted("pi", &tmux::screen(&p.id, "pi"), words) == Some(false) } else { tmux::check_draft(&p.id, &p.agent).is_ok() };
        if works || shown(&mux::capture(&p.id)) > before && gone() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("{} doesn't show that it took your message. It {} there.", p.agent, crate::remote::machine::MAYBE_SENT))
}

/// Whether an agent's screen is its own prompt. Its message box is enough: in vim mode claude's line under it can say no
/// mode and no hint.
fn prompts(agent: &str, screen: &str) -> bool {
    crate::session::takes_words(agent, screen) || mallee_driver::asks::beside_box(agent, screen).is_none()
}

/// `prompts`, where a login shell's greeting can stand first: pi marks its box with nothing, and two rules can be the
/// greeting's. How full its context is ("12.5%/200k") stands under pi's alone.
// ponytail: a pi whose foot an extension draws is never at its prompt there; it is written to in Terminal
// ponytail: an agy, grok or opencode whose box is drawn another way is never at its prompt there either
fn prompts_there(agent: &str, screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().collect();
    // the last box on the screen, its first line and what stands from its foot on
    let boxed = |top: &str, foot: &str| {
        let foot = lines.iter().rposition(|l| l.trim_start().starts_with(foot))?;
        let top = lines[..foot].iter().rposition(|l| l.trim_start().starts_with(top))?;
        Some((lines[top + 1], &lines[foot..]))
    };
    match agent {
        "agy" => return boxed("────", "────").is_some_and(|(first, under)| first.starts_with('>')
            && (crate::live::mode(agent, screen).is_some() || under.iter().any(|l| l.contains("? for shortcuts") || l.contains("esc to cancel")))),
        // (a shell's own prompt can have such a frame too: grok's has its model in it)
        "grok" => return boxed("╭", "╰").is_some_and(|(first, under)| first.trim_start_matches([' ', '│']).starts_with('❯') && under[0].contains("Grok ")),
        "opencode" => return !crate::session::no_models(agent, screen) && mallee_driver::asks::beside_box(agent, screen).is_none(),
        _ => {}
    }
    let context = |w: &str| w.split_once('/').is_some_and(|(used, of)| {
        (used == "?" || used.strip_suffix('%').is_some_and(|n| n.parse::<f32>().is_ok())) && of.starts_with(|c: char| c.is_ascii_digit())
    });
    let foot = || screen.lines().rev().take_while(|l| !l.starts_with("────")).any(|l| l.split_whitespace().any(context));
    prompts(agent, screen) && (agent != "pi" || foot())
}

/// Before anything is typed for a message to an agent on another machine: that it shows its own prompt, or a claude, codex
/// or pi that it is at work (the others show their box then too), whoever sends it. Until then what is typed goes to
/// ssh, a login shell or a greeting. Not to be asked once words are typed: they take its hint away.
pub(crate) fn at_prompt(p: &mux::Pane) -> Result<(), String> {
    if p.machine.is_empty() { return Ok(()); }
    let screen = mux::capture(&p.id);
    // (a spinner is any program's)
    let works = matches!(p.agent.as_str(), "claude" | "codex" | "pi") && crate::detail_of(&p.agent, &screen).working;
    if prompts_there(&p.agent, &screen) || works { return Ok(()); }
    Err(format!("{} is not at its prompt on {}. Nothing was sent. Check Terminal.", p.agent, p.machine))
}

/// Waits until an agent started there, or started again, shows its own prompt: a greeting on the way there is not one.
fn up(p: &mux::Pane) -> Result<(), String> {
    let (mut seen, mut same, began) = (String::new(), 0, Instant::now());
    while began.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(100));
        let screen = mux::capture(&p.id);
        if !mux::alive(&p.id) {
            return Err(format!("{} could not be started on {}. Nothing was sent. {}", p.agent, p.machine, mux::last_said(&p.id)));
        }
        same = if screen == seen { same + 1 } else { 0 };
        seen = screen;
        if same < 2 { continue; }
        if asking(&p.id, &p.agent, &seen).is_some() || crate::live::sign_in(&seen) {
            return Err(format!("{} asks something before it goes on. Nothing was sent.", p.agent));
        }
        if prompts_there(&p.agent, &seen) { return Ok(()); }
    }
    Err(format!("{} is not up yet on {}. Nothing was sent.", p.agent, p.machine))
}

/// How often a screen shows how these words begin, however it wraps them: never for a few letters, which any line has.
fn shows(screen: &str, words: &str) -> usize {
    let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let begins: String = bare(words).chars().take(40).collect();
    if begins.chars().count() < 8 { 0 } else { bare(screen).matches(&begins).count() }
}

/// Shared model/rule check for both single `sub start` and comparisons.
fn check_sub_model(
    rules: &[crate::models::Rule],
    agent: &str,
    model: &str,
    effort: &str,
    from_thread: Option<&crate::readers::Conversation>,
) -> Result<(String, Option<crate::models::Started>), String> {
    if model.is_empty()
        && let Some(c) = from_thread.filter(|c| c.agent == agent && !c.model.is_empty())
    {
        let effective = crate::models::agy_with_effort(agent, &c.model, effort);
        crate::models::allow_own_model(rules, agent, &effective).map_err(|e| format!("mallee sub start: {e}"))?;
        return Ok((effective, None));
    }
    let list = if crate::models::needs_model_list(rules, agent, model) {
        crate::agents::models_for(agent)
    } else {
        Vec::new()
    };
    let started = crate::models::may_start_agent_in(rules, agent, model, effort, &list)
        .map_err(|e| format!("mallee sub start: {e}"))?;
    Ok((started.model.clone(), Some(started)))
}

/// Starts a sub (or several, side by side), and says how it went: its lines, for the caller to print.
fn wired_rules(agent: &str, memory: &str) -> String {
    if crate::hooks::has_memory_hook(agent) { String::new() } else { memory.to_string() }
}

#[cfg(test)]
fn wired_rules_in(agent: &str, memory: &str, home: &std::path::Path) -> String {
    if crate::hooks::has_memory_hook_in_home(agent, home) { String::new() } else { memory.to_string() }
}

pub(crate) fn factory_room(root: &str, panes: &[mux::Pane]) -> Result<bool, String> {
    queue::room(&tmux::session(root), panes, u128::MAX)
}

fn can_wire_task(agent: &str, mode: &str, from: &str) -> bool {
    // ACP carries either handoff in the first prompt, without native fork arguments.
    (from.is_empty() || matches!(agent, "agy" | "grok" | "opencode"))
        && (agent == "claude" || matches!(mode, "" | "ask"))
}

pub(crate) fn start(root: &str, rest: &[String], group: Option<names::Preparing>) -> Result<String, String> {
    start_inner(root, rest, group, None)
}

/// Scheduled work never counts as a person lifting Stop All.
pub fn start_routine(root: &str, rest: &[String]) -> Result<String, String> {
    let mut pane = String::new();
    let said = start_inner(root, rest, None, Some(&mut pane))?;
    if pane.is_empty() { return Err("Unable to identify the routine helper. Check sub list before retrying".into()); }
    print!("{said}");
    Ok(pane)
}

pub fn routine_busy(root: &str, id: &str) -> Result<bool, String> {
    let panes = mux::listed(Some(&tmux::session(root)), None)?;
    let Some(p) = panes.iter().find(|p| p.id == id) else { return Ok(false) };
    Ok(!mux::try_tagged(id, "queued")?.is_empty() || !mux::try_tagged(id, "pending")?.is_empty()
        || matches!(state(p), State::Working | State::Waiting))
}

fn start_inner(root: &str, rest: &[String], group: Option<names::Preparing>, routine: Option<&mut String>) -> Result<String, String> {
    use std::fmt::Write;
    let mut out = String::new();
    mux::missing()?;
    let (agent, rest) = rest.split_first().ok_or(HELP)?;
    // (a factory run starts its own, and waits before its next step itself)
    let by_agent = routine.is_some() || (crate::halt::by_agent() && mux::factory_run().is_none());
    if by_agent && crate::halt::over(root).is_some() { return Err(crate::halt::REFUSED.into()); }
    let who = if by_agent { Who::Itself } else { Who::now() };
    // several agents, one task (claude,codex,agy): each its own sub; agent:model names one's model
    if agent.contains(',') || agent.contains(':') {
        let names: Vec<&str> = agent.split(',').filter(|a| !a.is_empty()).collect();
        if names.len() > 1 && rest.iter().any(|a| ["--model", "-m", "--worktree", "-w"].contains(&a.as_str())) {
            return Err("mallee sub start: with several agents, name each one's model as agent:model; --worktree takes one (one branch each would be several worktrees: start them one by one)".into());
        }
        if names.len() > 1 && rest.iter().any(|a| matches!(a.as_str(), "--fast" | "--no-fast"))
            && names.iter().any(|n| n.split(':').next() != Some("codex")) {
            return Err("mallee sub start: --fast and --no-fast require Codex for every helper".into());
        }
        // Check every member's model and rule side by side before starting any pane in a comparison.
        if names.len() > 1 {
            let rules = crate::models::load().map_err(|e| format!("mallee sub start: {e}"))?;
            for n in &names {
                let (a, m) = n.split_once(':').unwrap_or((n, ""));
                if !mux::AGENTS.contains(&a) { return Err(format!("mallee sub: no agent {a}")); }
                held_model(root, &lead_of(&me()), a, m)?;
            }
            let cmp_effort = rest
                .iter()
                .position(|a| a == "--effort" || a == "-e")
                .and_then(|i| rest.get(i + 1))
                .map(String::as_str)
                .unwrap_or("");
            let cmp_from = rest
                .iter()
                .position(|a| a == "--from")
                .and_then(|i| rest.get(i + 1))
                .map(String::as_str)
                .unwrap_or("");
            let cmp_thread = (!cmp_from.is_empty() && names.iter().any(|n| !n.contains(':')))
                .then(|| -> Result<crate::readers::Conversation, String> {
                    let threads = crate::threads::all();
                    Ok(crate::threads::find(&threads, cmp_from)?.clone())
                })
                .transpose()?;
            let checks: Vec<Result<(), String>> = std::thread::scope(|sc| {
                let handles: Vec<_> = names
                    .iter()
                    .map(|n| {
                        let rules = &rules;
                        let cmp_thread = cmp_thread.as_ref();
                        sc.spawn(move || {
                            let (a, m) = n.split_once(':').unwrap_or((n, ""));
                            check_sub_model(rules, a, m, cmp_effort, cmp_thread).map(|_| ())
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("mallee sub start: model check panicked".into()))).collect()
            });
            for res in checks {
                res?;
            }
        }
        // Refuse a conflicting set before starting any member. Hold the claim until
        // every pane has its name, not while waiting for agents to answer.
        let group = if names.len() > 1 {
            let mut required = Vec::new();
            if let Some(i) = rest.iter().position(|a| a == "--name") {
                let base = rest.get(i + 1).ok_or("--name <name>")?;
                names::check(base)?;
                let mut kinds = std::collections::HashSet::new();
                for a in &names {
                    let kind = a.split_once(':').map_or(*a, |(k, _)| k);
                    if !mux::AGENTS.contains(&kind) { return Err(format!("mallee sub: no agent {kind}")); }
                    if !kinds.insert(kind) { return Err(format!("--name would name two {kind} subs alike. Omit --name or start them separately.")); }
                    required.push(names::suffix(base, kind));
                }
            }
            Some(names::Compare::new(names.len(), required))
        } else { None };
        // started side by side (each waits on its own agent coming up), told in the order named
        let each: Vec<(String, Result<String, String>)> = std::thread::scope(|sc| {
            let asked: Vec<_> = names
                .iter()
                .map(|n| {
                    let (a, m) = n.split_once(':').unwrap_or((n, ""));
                    let mut args = vec![a.to_string()];
                    if !m.is_empty() {
                        args.extend(["--model".to_string(), m.to_string()]);
                    }
                    args.extend(rest.iter().cloned());
                    let claim = group.as_ref().map(names::Compare::member);
                    (a.to_string(), sc.spawn(move || start(root, &args, claim)))
                })
                .collect();
            drop(group);
            asked.into_iter().map(|(a, h)| (a, h.join().unwrap_or_else(|_| Err("its start panicked".into())))).collect()
        });
        let mut failed = Vec::new();
        for (a, r) in each {
            match r {
                Ok(said) => out.push_str(&said),
                Err(e) => failed.push(format!("{a}: {e}")),
            }
        }
        if names.len() > 1 {
            let _ = writeln!(out, "mallee sub wait waits for all their replies");
        }
        return if failed.is_empty() { Ok(out) } else { Err(format!("{out}{}", failed.join("\n"))) };
    }
    if !mux::AGENTS.contains(&agent.as_str()) {
        return Err(format!("mallee sub: no agent {agent} (one of {})", mux::AGENTS.join(", ")));
    }
    let (mut model, mut effort, mut words, mut new, mut branch, mut machine, mut from) = (String::new(), String::new(), Vec::new(), false, String::new(), String::new(), String::new());
    let mut share = true;
    let mut independent = false;
    let mut summary = false;
    let mut cohort = None;
    let mut route = None;
    let mut coordinate = false;
    let mut dismiss = false;
    let mut terminal = false;
    let mut fast = None;
    let mut mode = String::new();
    let mut headless = false;
    let (mut explicit, mut press) = (None, String::new());
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--model" | "-m" => model = it.next().cloned().unwrap_or_default(),
            "--effort" | "-e" => effort = it.next().cloned().unwrap_or_default(),
            "--mode" => mode = it.next().cloned().unwrap_or_default(),
            "--fast" | "--no-fast" => {
                if agent != "codex" { return Err(format!("mallee sub start: {agent} does not support --fast or --no-fast")); }
                if fast.is_some() { return Err("mallee sub start: choose --fast or --no-fast once".into()); }
                fast = Some(a == "--fast");
                new = true;
            }
            "--terminal" => { terminal = true; new = true; }
            "--low-risk" => {
                let label = it.next().ok_or("--low-risk requires a group")?;
                names::check(label)?;
                cohort = Some(label.as_str());
                new = true;
            }
            "--route" => route = Some(it.next().ok_or("--route requires a task class")?),
            "--coordinate" => coordinate = true,
            "--no-overlap" => dismiss = true,
            "--no-brief" => share = false,
            "--independent" => { independent = true; new = true; }
            "--new" => new = true,
            "--name" => {
                if explicit.is_some() { return Err("mallee sub start: give one --name".into()); }
                let name = it.next().ok_or("--name <name>")?;
                names::check(name)?;
                explicit = Some(name.as_str());
                new = true;
            }
            // its thread streamed to mallee as it goes (claude over stream-json), no screen of its own
            "--headless" => {
                headless = true;
                new = true;
            }
            "--on" => machine = it.next().cloned().unwrap_or_default(),
            // the press in the browser that this one is for: by it that one finds it again
            "--for-press" => press = it.next().cloned().unwrap_or_default(),
            // carries on a thread (mallee thread fork)
            "--from" | "--fresh-from" => {
                if !from.is_empty() { return Err("Choose one thread to carry on".into()); }
                summary = a == "--fresh-from";
                from = it.next().filter(|s| !s.trim().is_empty()).ok_or("Choose a thread to carry on")?.clone();
                new = true;
            }
            "--worktree" | "-w" => {
                branch = it.next().cloned().unwrap_or_default();
                new = true;
            }
            _ => words.push(a.as_str()),
        }
    }
    if independent && !from.is_empty() { return Err("An independent helper cannot inherit a thread".into()); }
    share &= machine.is_empty() && from.is_empty() && mode != "plan";
    let mut task = words.join(" ");
    let resume = task.trim().is_empty() && !from.is_empty();
    if resume {
        task = "Carry on from where this thread left off: first say, in two lines, where it stands and what is next.".into();
    }
    if task.trim().is_empty() {
        return Err("mallee sub start: say its task".into());
    }
    let project = mallee_branches::common_dir(std::path::Path::new(root)).map(|p| p.join("mallee"));
    let lead = lead_of(&me());
    model = held_model(root, &lead, agent, &model)?;
    let rules = crate::models::load().map_err(|e| format!("mallee sub start: {e}"))?;
    let chosen;
    let agent = if let Some(class) = route {
        let flexible = model.is_empty() && effort.is_empty() && fast.is_none() && mode == "ask"
            && !terminal && !headless && machine.is_empty() && from.is_empty() && group.is_none()
            && mux::factory_run().is_none() && !coordinate;
        let selection = project.as_deref().filter(|_| flexible).and_then(|dir| {
            routing::choose(dir, class, agent, independent, |a, m| {
                held_model(root, &lead, a, m).is_ok() && crate::models::allow_with(&rules, a, m).is_ok()
            })
        });
        if let Some((provider, approved, reason)) = selection {
            chosen = provider;
            model = approved;
            let _ = writeln!(out, "Route {class} · {chosen} {model} · {reason}");
            &chosen
        } else {
            let _ = writeln!(out, "Kept {agent} · {}", if flexible { "no eligible route with fresh limits" } else { "pinned selection or launch settings" });
            agent
        }
    } else { agent };
    if agent == "pi" && mode == "ask" {
        return Err(format!("mallee sub start: {}. Nothing was started.", crate::agents::asks(agent, &mode)));
    }
    if mode == "plan" && agent != "codex" && (headless || !machine.is_empty()) {
        return Err("mallee sub start: --mode plan is for a sub with its own screen, here: a plan is approved there, and its file read here".into());
    }
    if headless && agent != "claude" {
        return Err("mallee sub start --headless: claude, for now".into());
    }
    if !machine.is_empty() && branch.is_empty() {
        return Err("mallee sub start --on <machine> needs --worktree <branch>: a sub there works in a worktree of its own".into());
    }
    if terminal && headless { return Err("Choose either --terminal or --headless".into()); }
    let wired = agent == "codex" || (!terminal && !headless && machine.is_empty() && fast.is_none()
        && can_wire_task(agent, &mode, &from)
        && mallee_driver::wire::of(agent).is_some() && crate::wired::on(agent, &mode));
    if agent == "codex" && terminal && !machine.is_empty() {
        return Err("Remote Codex uses app-server over SSH. Omit --terminal to start it.".into());
    }
    if wired && agent != "claude" && mode.is_empty() { mode = "ask".into(); }
    let headless = headless || wired;
    crate::trace("sub args");
    let named = model.clone();
    let from_thread = (!from.is_empty() && model.is_empty())
        .then(|| -> Result<crate::readers::Conversation, String> {
            let threads = crate::threads::all();
            Ok(crate::threads::find(&threads, &from)?.clone())
        })
        .transpose()?;
    let (resolved, started) = check_sub_model(&rules, agent, &model, &effort, from_thread.as_ref())?;
    model = resolved;
    if let Some(started) = started && !model.is_empty() {
        if !started.checked {
            let _ = writeln!(out, "{agent}: {model} (not checked)");
        } else if model != named {
            let _ = writeln!(out, "{agent}: {named} is {model}");
        }
        if let Some(rule) = started.rule {
            let _ = writeln!(out, "{agent} {model}: {rule}");
        }
    }
    // a sub of yours of that agent (and model, where one is named) at rest, its last reply told: it takes the task
    let compare = group.is_some();
    let mut skipped = false;
    let session = tmux::session(root);
    let reuse = crate::efficiency::reuse(project.as_deref());
    let revision = if machine.is_empty() && branch.is_empty() && reuse && !independent && !compare {
        Some(git(root, &["rev-parse", "--verify", "HEAD"])).filter(|s| !s.is_empty())
    } else { None };
    if coordinate && (new || compare || dismiss || mode == "plan" || mux::factory_run().is_some()) {
        return Err("--coordinate requires a single ordinary start without a fresh thread or comparison".into());
    }
    if coordinate && !crate::efficiency::overlap(project.as_deref(), true) {
        return Err("Coordination is disabled. Nothing was started.".into());
    }
    if !new && !compare && !dismiss && mode != "plan" && mux::factory_run().is_none()
        && (coordinate || crate::efficiency::overlap(project.as_deref(), false)) {
        for p in subs(&mux::try_all_panes()?, root, false) {
            if !p.machine.is_empty() || !p.worktree.is_empty() || !p.factory.is_empty()
                || !reuse::overlap(&p.task, &task) || tag(&p.id, "isolated") == "1"
                || !tag(&p.id, "pending").is_empty() || observe(&p).0 != State::Working { continue; }
            let name = id_of(&p.id);
            if coordinate && p.agent == *agent && p.model == model && p.effort == effort
                && tag(&p.id, "mode") == mode && wired == crate::wired::is(&p.id)
                && reuse::rank(&p.task, &task, &tag(&p.id, "task_head"), revision.as_deref()) == Some(reuse::Rank::SameTask) {
                let _ = writeln!(out, "{name} already owns this task. No duplicate started. mallee sub wait {name}");
                return Ok(out);
            }
            let _ = writeln!(out, "Possible overlap with {name}. Consider keeping {name} on the common investigation. Work proceeds independently. --no-overlap dismisses this hint.");
            if !coordinate { break; }
        }
    }
    if !new && !compare && mode != "plan" && queue::limit(&session).is_none() {
        let mut candidates = Vec::new();
        if reuse {
            for (p, lock) in free(root, agent, &model)? {
                if !p.machine.is_empty() || !p.worktree.is_empty() || !p.factory.is_empty()
                    || !effort.is_empty() && p.effort != effort || tag(&p.id, "isolated") == "1" { continue; }
                if let Some(rank) = reuse::rank(&p.task, &task, &tag(&p.id, "task_head"), revision.as_deref()) {
                    candidates.push((rank, p, lock));
                }
            }
        }
        candidates.sort_by_key(|(rank, _, _)| *rank);
        let mut candidates = candidates.into_iter();
        while let Some((rank, p, _taken)) = candidates.next() {
            if wired != crate::wired::is(&p.id) { continue; }
            let input = if mode.is_empty() { None } else {
                let Some(input) = mode_input(&p, &mode) else { skipped = true; continue };
                Some(input)
            };
            drop(candidates);
            // once told, nothing may fail: tried again, it would be told twice
            pin(&p)?;
            let by = crate::halt::asked(&p.id)?;
            let mut message = task.clone();
            if share && p.machine.is_empty() { message = crate::context::prepared(p.folder(), agent, &task); }
            tell_with_input(&p, &message, by, input)?;
            by.went(&p.id);
            mux::tag(&p.id, "task_head", revision.as_deref().unwrap_or_default());
            retask(&p, &task);
            let _ = writeln!(out, "Reuse {} · {}", p.name, rank.reason());
            let _ = writeln!(out, "{} {} was idle and took the task (its thread goes on; --new starts another); mallee sub wait {} for its reply", p.name, agent, p.name);
            return Ok(out);
        }
        let reason = if reuse { "no eligible matching helper" } else { "reuse disabled" };
        let _ = writeln!(out, "New thread · {reason}");
    }
    // Check before creating a checkout, then check again under the lock after git and SSH.
    if !compare && let Some(name) = explicit && !branch.is_empty() {
        names::available(&mux::try_all_panes()?, name)?;
    }
    crate::trace("sub none idle");
    let mut cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_else(|_| root.to_string());
    let (mut base, mut on) = (String::new(), String::new());
    if !branch.is_empty() {
        let repo = mallee_branches::Repo::open(std::path::Path::new(root))?;
        let before = crate::branch::Names::load(&repo)?;
        if !machine.is_empty() {
            // on another machine, only there: nothing is checked out here. A worktree on that machine
            // already is worked in as it is (and kept when the sub stops)
            let full = before.worktree(&branch);
            if let Ok((ssh, w)) = on_machine(root, &branch, &full, &machine) {
                if !w.branch.is_empty() { branch = w.branch; }
                (cwd, on) = (w.path, ssh);
            } else {
                let commit = start_of(&repo, &full)?;
                (on, cwd, _) = crate::alone::take_to(root, &commit, &full, &machine).map_err(|e| format!("mallee sub start: {e}"))?;
                if !before.exists(&full) { base = commit; }
                branch = full;
            }
        } else {
            cwd = worktree(&repo, &branch, None, None)?;
            branch = git(&cwd, &["branch", "--show-current"]);
            if branch.is_empty() { return Err(format!("No branch checked out in {cwd}")); }
            // Only a branch created for this sub may be removed when it stops.
            if !before.exists(&branch) { base = git(&cwd, &["rev-parse", "HEAD"]); }
        }
    }
    // a thread carried on: the agent's own fork of it where it has one (and the thread is here), else
    // the thread said to it with the task
    let (mut then, mut forked) = (Vec::new(), String::new());
    let (mut shown, mut title) = task_labels(&task);
    // Keep the person's words before a brief, history or startup rules can be added.
    let opening = (wired && !resume && task != shown).then(|| task.clone());
    if !from.is_empty() {
        let fetched;
        let c = match from_thread.as_ref() {
            Some(c) => c,
            None => {
                fetched = crate::threads::all();
                crate::threads::find(&fetched, &from)?
            }
        };
        if resume && !c.asked.is_empty() { (shown, title) = task_labels(&c.asked); }
        forked = c.id.clone();
        let how = if summary {
            let turns = readers::Follower::new(c.clone()).changes();
            let brief = crate::handoff::brief(&turns).ok_or("No readable task to hand over. Nothing was sent.")?;
            task = format!("{brief}{}{task}", crate::handoff::SAID);
            "short handoff"
        } else if let Some(fork) = crate::threads::fork_argv(c, agent, &cwd).filter(|_| machine.is_empty()) {
            then = fork;
            "its own fork"
        } else {
            task = carried_on(&crate::threads::carry(c), &task);
            "given as words"
        };
        let _ = writeln!(out, "carrying on {} ({} · {}), {how}", headline(&c.asked), c.agent, crate::threads::id_of(c));
    }
    // memory: claude and codex take it in through mallee's hook, pi and opencode its plugins, grok as
    // --rules; agy, or one on another machine (where this repository's memory is not), has it at the
    // top of its first task
    crate::trace("sub memory");
    let memory = crate::memory::facts_here();
    if !wired && !memory.is_empty() && (agent == "agy" || (!machine.is_empty() && agent != "grok")) {
        task = format!("{memory}\n{task}");
    }
    if agent == "opencode" && matches!(mode.as_str(), "ask" | "plan") {
        if !on.is_empty() {
            return Err("mallee sub: opencode in ask or plan mode is not supported on another machine".into());
        }
        crate::agents::opencode_ask_allowed(std::path::Path::new(&cwd), &[]).map_err(|e| format!("mallee sub: {e}"))?;
    }
    let mut argv = crate::agents::with_mode(agent, &mode, crate::agents::argv(agent, &model, &effort, &then)).map_err(|e| format!("mallee sub: {e}"))?;
    // Interactive Codex takes this override at launch. Its /fast command saves a user default.
    if let Some(fast) = fast {
        argv.extend(["-c".into(), if fast { "service_tier=priority" } else { "service_tier=default" }.into()]);
    }
    // On another machine its hooks don't reach this one: its session is noted there.
    let own = if matches!(agent.as_str(), "claude" | "codex" | "pi") && !machine.is_empty() && !headless { session_id()? } else { String::new() };
    if !own.is_empty() && agent == "claude" { argv.extend(["--session-id".into(), own.clone()]); }
    if mode == "plan" {
        if agent == "opencode" { argv = crate::agents::opencode_as(argv, &model, "plan"); }
        if matches!(agent.as_str(), "opencode" | "pi") {
            task = crate::plan::ask(agent, &task).ok_or_else(|| format!("mallee sub: {agent} is asked for a plan in words: its task cannot start with /, and mallee must be able to make its plans folder"))?;
        }
    }
    // What claude or pi makes of an image's path typed into its box isn't known: such a task is an argument, whole, and
    // nothing is typed. Its cost: any program there can read it in the process list for as long as the agent runs.
    let given = !headless && matches!(agent.as_str(), "claude" | "pi") && tmux::names_image(&task, machine.is_empty());
    if !headless && !given {
        // as it can be typed, and read back from where it is kept
        task = task.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| matches!(c, '\n' | '\t') || !c.is_control()).collect::<String>().trim().to_owned();
        // it would be run as a command there
        if task.starts_with('!') { task = format!("Your task: {task}"); }
    }
    // Release the claim before any readiness wait or cleanup (which may need SSH).
    let (pane, name, stream) = names::with_claim(group, || {
        let panes = mux::try_all_panes()?;
        let name = names::choose(&panes, explicit, &shown, &branch, agent, compare)?;
        let queued = !queue::room(&session, &panes, u128::MAX)?;
        if queued && mux::factory_run().is_some() {
            return Err("The last helper slot was taken. Nothing was started. Recheck the run before retrying.".into());
        }
        if queued && given {
            return Err("Helper limit reached. This start takes its task at launch and cannot queue. Nothing was started.".into());
        }
        if share && headless && !queued {
            if let (Some(label), Some(dir)) = (cohort, project.as_deref())
                && !independent && !compare && mode == "ask" && !model.is_empty() && mux::factory_run().is_none()
            {
                let group = crate::context::trials::Group { label, agent, model: &model, effort: &effort, wired };
                let (message, note) = crate::context::trials::prepare(dir, &cwd, &task, group)?;
                if let Some(note) = note { let _ = writeln!(out, "{note}"); }
                task = message;
            } else { task = crate::context::prepared(&cwd, agent, &task); }
        }
        // headless: what it is told goes in as lines of in.jsonl (followed), what it does comes out as
        // lines of out.jsonl, read by mallee as they are written; its pane only holds it
        let stream = if headless && !wired { Some(stream_dir()?) } else { None };
        if let Some(dir) = &stream {
            if queued { std::fs::File::create(dir.join("in.jsonl")).map_err(|e| e.to_string())?; }
            else { crate::headless::say(dir, &task)?; }
            // (what Wire::mode reads)
            std::fs::write(dir.join("mode"), &mode).map_err(|e| format!("mallee sub: {e}"))?;
            // marked mallee's (entrypoint): mallee shows a headless run another program made (sdk-cli) as no thread
            let mut run = format!(
                "CLAUDE_CODE_ENTRYPOINT=mallee MALLEE_REVIEW_AGENT=1 MALLEE_REVIEW_AUTHOR={agent} {} {}",
                argv.iter().map(|w| tmux::quote(w)).collect::<Vec<_>>().join(" "),
                crate::headless::FLAGS.join(" "),
            );
            // on another machine: there, in its worktree, in a login shell (its PATH; not an interactive
            // one, whose greetings would be in the stream)
            if !on.is_empty() {
                run = format!("ssh -T {} -- {}", tmux::quote(&on), tmux::quote(&format!("cd {} && exec $SHELL -lc {}", tmux::quote(&cwd), tmux::quote(&run))));
            }
            // tail -f can keep the pane alive after the agent has exited.
            let exit = tmux::quote(&dir.join("exit").to_string_lossy());
            let run = format!("{{ {run}; rc=$?; echo $rc > {exit}; exit $rc; }}");
            let line = format!("echo 'mallee: {agent} headless; its thread is in mallee'; {}", crate::headless::pipe(dir, &run));
            argv = vec!["sh".into(), "-c".into(), line];
        } else if !wired {
            argv = interactive_argv(argv, given.then_some(task.as_str()), &on, &cwd, &own);
            // a sub is an agent: the review takes what it says as the agent's, and keeps a person's verbs from it
            argv.splice(0..0, ["env".to_string(), "MALLEE_REVIEW_AGENT=1".into(), format!("MALLEE_REVIEW_AUTHOR={agent}")]);
        }
        let local = if machine.is_empty() { cwd.clone() } else { root.to_string() };
        crate::trace("sub opening");
        // A sub started from a shell still has a parent marker.
        let parent = Some(me()).filter(|m| !m.is_empty()).unwrap_or_else(|| "-".into());
        let pane = if wired {
            let start = mallee_driver::wire::Start {
                cwd: local.into(), agent: agent.into(), model: model.clone(), effort: effort.clone(), mode: mode.clone(), task: if queued { String::new() } else { task.clone() }, argv: argv.clone(),
                rules: wired_rules(agent, &memory),
                fast,
                remote: (!on.is_empty()).then(|| (on.clone(), cwd.clone())),
                resume: (agent == "codex" && !then.is_empty()).then(|| forked.clone()),
                fork: agent == "codex" && !then.is_empty(),
                env: if agent == "claude" { vec![("CLAUDE_CODE_ENTRYPOINT".into(), "mallee".into())] } else { Vec::new() },
                ..Default::default()
            };
            mux::open_wired(root, &parent, &name, start, who).map_err(|e| {
                format!("{agent} protocol: {e}. Check the session before retrying.")
            })?
        } else {
            mux::open_with_parent(root, &local, agent, &argv, Some((&parent, &name)), "", who)?
        };
        let stream = if wired { Some(crate::wired::dir(&pane)) } else { stream };
        if !queued && let (Some(text), Some(dir)) = (opening, &stream) {
            crate::wired::remember_opening(dir, text);
        }
        // whoever tells it something meanwhile waits for `ready` below
        if given {
            mux::tag(&pane, "sent", &now().to_string());
        } else if !headless || queued {
            mux::starts_up(&pane);
            if queued {
                let ticket = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos().to_string();
                mux::tag(&pane, "queued", &ticket);
                if tag(&pane, "queued") != ticket {
                    mux::close(&pane);
                    return Err("Could not queue the helper. Nothing was sent.".into());
                }
            }
            // From here on it has its task, whatever becomes of this mallee. Not on its command line, which any program can read
            // ACP agents without a system prompt take these rules with the first task.
            if wired && !matches!(agent.as_str(), "claude" | "codex" | "grok") {
                let rules = wired_rules(agent, &memory);
                if !rules.is_empty() { task = format!("{rules}\n{task}"); }
            }
            if share { mux::tag(&pane, "brief", "1"); }
            if let Err(e) = keep(&pane, &task) {
                // one that ended at once can have taken its pane with it: that is why, then
                crate::check_started(&pane, agent)?;
                mux::close(&pane);
                return Err(e);
            }
        }
        // (as of the press: a stop since then holds its task)
        if let Who::Person(at) = who { crate::halt::let_go(&pane, at); }
        crate::trace("sub opened");
        // its pane is still here, in mallee's session; its folder, and so its conversation, is the worktree's
        // (one on another machine has its hooks and its transcript there: its screen says how it does)
        if !branch.is_empty() {
            for (k, v) in [("worktree", &cwd), ("base", &base), ("ssh", &on), ("machine", &machine), ("branch", &branch)] {
                mux::tag(&pane, k, v);
            }
        }
        if independent || compare { mux::tag(&pane, "isolated", "1"); }
        if let Some(head) = &revision { mux::tag(&pane, "task_head", head); }
        if !title.is_empty() { mux::tag(&pane, "task_title", &title); }
        for (k, v) in [("task", shown), ("since", now().to_string()), ("model", model.clone()), ("effort", effort.clone()), ("mode", mode.clone()), ("own", own.clone()), ("forked", forked), ("press", press)] {
            mux::tag(&pane, k, &v);
        }
        if let Some(dir) = &stream {
            mux::tag(&pane, "stream", &dir.to_string_lossy());
        }
        if tag(&pane, "name") != name || tag(&pane, "parent") != parent {
            crate::check_started(&pane, agent)?;
            mux::close(&pane);
            return Err(format!("could not attach {name} to its parent"));
        }
        Ok((pane, name, stream))
    }).map_err(|e| {
        if base.is_empty() { e } else { format!("{e}{}", put_away(root, &cwd, &base, &on, &machine, &branch)) }
    })?;
    if !tag(&pane, "queued").is_empty() && let Err(e) = queue::wake(root) {
        let _ = writeln!(out, "Could not start the queue watcher ({e}). Use mallee sub wait {name} to deliver its task.");
    }
    if let Some(id) = routine { id.clone_from(&pane); }
    crate::trace("sub tagged");
    let notice = if skipped { format!("No idle {agent} confirmed {mode} mode. Started fresh.\n") } else { String::new() };
    out.push_str(&notice);
    if headless || given {
        // A busy agent need never show an idle prompt. Allow time for ssh to connect first.
        let began = Instant::now();
        while !machine.is_empty() && !headless && began.elapsed() < Duration::from_secs(6) && mux::capture(&pane).trim().is_empty() {
            crate::check_started(&pane, agent)?;
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_millis(1500));
        if wired && !mux::alive(&pane) {
            let why = std::fs::read_to_string(crate::wired::dir(&pane).join("err.log")).unwrap_or_default();
            mux::close(&pane);
            return Err(format!("{agent} ended as it started: {}", why.lines().rev().find(|l| !l.trim().is_empty()).map_or_else(|| "it said nothing".into(), |l| mallee_driver::wire::clean(l, 300))));
        }
        crate::check_started(&pane, agent)?;
        if let Some(dir) = &stream && let Ok(code) = std::fs::read_to_string(dir.join("exit")) {
            mux::close(&pane);
            return Err(format!("{agent} ended as it started: status {}, see {}", code.trim(), dir.join("err.log").display()));
        }
        if terminal && agent == "codex" {
            let _ = writeln!(out, "Attach to this server with mallee sub terminal {name}");
        }
        if !tag(&pane, "queued").is_empty() {
            mux::untag(&pane, "starting");
            let _ = writeln!(out, "{name} {agent} queued; mallee sub wait {name} for its reply");
            return Ok(out);
        }
        let at = if headless && !wired && !branch.is_empty() { format!(" in {cwd} (branch {branch})") } else { String::new() };
        let how = if headless && !wired { ", headless" } else { "" };
        let _ = writeln!(out, "{name} {agent} started on its task{how}{at}; mallee sub wait {name} for its reply");
        return Ok(out);
    }
    if let Err(e) = crate::ready(&pane, agent) {
        // alive, its box not there yet: its task stays kept, and whoever watches gives it once the box is there
        if e == crate::session::NOT_UP || e == crate::session::UNKNOWN {
            mux::untag(&pane, "starting");
            let at = if e == crate::session::UNKNOWN { format!(" {name} {}: answer it in its terminal.", e.trim_start_matches("it ")) } else { String::new() };
            let _ = writeln!(out, "{name} has started but not its task: the task is kept, and goes when {name} is ready.{at} mallee sub wait {name} for its reply");
            return Ok(out);
        }
        // said to whoever gave it, who gives it to another
        mux::untag(&pane, "pending");
        mux::untag(&pane, "starting");
        return Err(format!("Not sent and not kept: {e}"));
    }
    crate::trace("sub ready");
    let p = mux::panes(root).into_iter().find(|p| p.id == pane).ok_or("its pane is gone")?;
    // on another machine a login shell's greeting can hold still first (whatever this finds is looked at below)
    if !machine.is_empty() { let _ = up(&p); }
    // it asks before it takes anything (a folder to trust): the task waits for the answer. A question
    // can come a moment after a screen that looked settled (codex's), so it is looked for a while,
    // and again once the task is typed: the question may have taken it, or be about it, so it is not given again
    let asks_now = |wait_ms: u64| -> Result<Option<Asks>, String> {
        let began = Instant::now();
        loop {
            crate::check_started(&pane, agent)?;
            let question = asking(&pane, agent, &mux::capture(&pane));
            if question.is_some() || began.elapsed() >= Duration::from_millis(wait_ms) {
                return Ok(question);
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    };
    let held = |a: Asks| {
        format!("{notice}{} {} started, and asks before it takes the task:\n{}\n", p.name, agent, said_asks(&p.name, &p, &a, None))
    };
    // ready() returns on a question already on screen: only codex's comes after its prompt
    let late = if agent == "codex" { 1 } else { 0 };
    let first = asks_now(2000 * late)?;
    // from here another mallee can give it its task too
    mux::untag(&pane, "starting");
    if let Some(a) = first {
        return Ok(held(a));
    }
    if !tag(&pane, "queued").is_empty() {
        let _ = writeln!(out, "{name} {agent} queued; mallee sub wait {name} for its reply");
        return Ok(out);
    }
    crate::trace("sub listed");
    // refused for a moment (its hook just named its conversation): tried again, its pane read anew
    let began = Instant::now();
    let given = loop {
        let now_there = mux::panes(root).into_iter().find(|p| p.id == pane);
        let kept = tag(&pane, "pending");
        if kept.is_empty() { break Ok(()); }
        match give_held(now_there.as_ref().unwrap_or(&p), &kept) {
            Err(e) if !maybe_sent(&e) && began.elapsed() < Duration::from_secs(10) => {
                if let Some(a) = asks_now(500)? { return Ok(held(a)); }
                std::thread::sleep(Duration::from_millis(500));
            }
            given => break given,
        }
    };
    // started, and no failure: told so, its parent would start another on the same task
    if let Err(e) = given {
        if maybe_sent(&e) {
            // its parent reads it here
            mux::tag(&pane, "reported", &format!("{}:unsure", tag(&pane, "sent")));
            let _ = writeln!(out, "{} {} started, and may have its task already: {e} Look there before you give it again: mallee sub read {}", p.name, agent, p.name);
            return Ok(out);
        }
        let _ = writeln!(out, "{} {} started, and does not have its task yet: {e} mallee sub wait {} for its reply", p.name, agent, p.name);
        return Ok(out);
    }
    crate::trace("sub told");
    if let Some(a) = asks_now(1500 * late)? {
        return Ok(format!("{notice}{} {} started, and may have its task already, look there before you give it again: mallee sub read {}\nIt asks:\n{}\n", p.name, agent, p.name, said_asks(&p.name, &p, &a, None)));
    }
    let there = if machine.is_empty() { String::new() } else { format!(" on {machine}") };
    let at = if branch.is_empty() { String::new() } else { format!(" in {cwd}{there} (branch {branch}; mallee sub stop takes it away if the sub leaves nothing in it)") };
    let _ = writeln!(out, "{} {} started on its task{at}; mallee sub wait {} for its reply", p.name, agent, p.name);
    Ok(out)
}

/// Ends a sub: its pane closed, and its worktree, where it has one, taken away when it left nothing
/// there (else kept, and said how to take its work). What became of it, said; or that it runs on, and why.
pub fn end(root: &str, p: &mux::Pane) -> Result<String, String> {
    // its tags go with its pane: read first
    let (wt, base, on, machine) = (tag(&p.id, "worktree"), tag(&p.id, "base"), tag(&p.id, "ssh"), tag(&p.id, "machine"));
    let expected = tag(&p.id, "branch");
    let ungiven = not_given(&p.id);
    end_agent(p).map_err(|e| format!("Not stopped: {} {e}", if p.name.is_empty() { &p.agent } else { &p.name }))?;
    Ok(format!("{} {} stopped{}{ungiven}", p.name, p.agent, put_away(root, &wt, &base, &on, &machine, &expected)))
}

/// What git says in a folder, trimmed; "" when it fails.
fn git(dir: &str, args: &[&str]) -> String {
    std::process::Command::new("git").arg("-C").arg(dir).args(args).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

/// A shell line run in a sub's worktree: here, or over ssh on its machine (`on`, its ssh target),
/// in a login shell there so mallee and git are on its PATH. What it printed, trimmed; "" when it fails.
fn sh(on: &str, line: &str) -> String {
    let out = if on.is_empty() {
        std::process::Command::new("sh").args(["-c", line]).output()
    } else {
        std::process::Command::new("ssh").args([on, "--", &format!("exec $SHELL -lic {}", tmux::quote(line))]).output()
    };
    out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

/// A stopped sub's worktree: taken away with its branch when the sub left nothing in it (no change,
/// no commit since it began), else kept, and how to take its work said. `on`: its machine's ssh
/// target, `machine` its name, both "" for one here.
fn put_away(root: &str, wt: &str, base: &str, on: &str, machine: &str, expected: &str) -> String {
    if wt.is_empty() {
        return String::new();
    }
    let q = tmux::quote(wt);
    let branch = sh(on, &format!("git -C {q} branch --show-current"));
    let changed = !sh(on, &format!("git -C {q} status --porcelain")).is_empty();
    let commits = sh(on, &format!("git -C {q} rev-list --count {base}..HEAD")).parse::<u64>().unwrap_or(1);
    let at = if machine.is_empty() { wt.to_string() } else { format!("{wt} on {machine}") };
    if changed || commits > 0 || base.is_empty() || branch.is_empty() {
        let take = if machine.is_empty() { format!("git merge {branch} takes it") } else { "bring it back here (m in /worktrees)".to_string() };
        return format!("; its worktree {at} stays, its work in it ({commits} commits on {branch}{}): {take}", if changed { ", changes not committed" } else { "" });
    }
    // on a machine, it stays for that machine's mallee to take away
    if !on.is_empty() {
        return format!("; its worktree {at} had nothing in it: mallee worktree remove there takes it away");
    }
    let remove = || -> Result<(), String> {
        let preview = crate::removal::preview(root, wt)?;
        if branch != expected || preview.branch.as_deref() != Some(expected) || preview.head != base {
            return Err("branch or commit changed".into());
        }
        crate::removal::remove(root, wt, Some(&preview.stamp), false)?;
        Ok(())
    };
    if let Err(e) = remove() { return format!("; its worktree {at} stays ({e})"); }
    if !std::process::Command::new("git").current_dir(root)
        .args(["update-ref","-d",&format!("refs/heads/{branch}"),base]).output().is_ok_and(|out| out.status.success()) {
        return format!("; removed its empty worktree. Check branch {branch} before reusing it");
    }
    format!("; its worktree had nothing in it, and is gone with branch {branch}")
}

/// A worktree already on a machine, as that machine's mallee says it: the machine's ssh target, the
/// worktree's path and name there. Only that machine is asked.
fn on_machine(root: &str, branch: &str, full: &str, machine: &str) -> Result<(String, crate::places::Worktree), String> {
    use crate::remote::machine as hosts;
    let list = format!("{}; mallee worktrees --json .", hosts::project_guard(root)?);
    let said = hosts::in_repo(machine, &hosts::folder(root, machine)?, &list)?;
    let all: Vec<crate::places::Worktree> = serde_json::from_str(&said).map_err(|e| e.to_string())?;
    let w = all.iter().find(|w| w.branch == branch || w.name == branch)
        .or_else(|| all.iter().find(|w| w.branch == full))
        .ok_or(format!("no worktree {branch} on {machine}"))?;
    Ok((hosts::target(machine)?.ssh, w.clone()))
}

/// Where a branch begins, by Repo::create's rule: itself, origin's of its name, the config's base,
/// else the main checkout's commit.
fn start_of(repo: &mallee_branches::Repo, branch: &str) -> Result<String, String> {
    let root = repo.root.to_string_lossy();
    [format!("refs/heads/{branch}"), format!("refs/remotes/origin/{branch}"), repo.config.base.clone().unwrap_or_default(), "HEAD".into()]
        .iter().filter(|r| !r.is_empty())
        .map(|r| git(&root, &["rev-parse", "--verify", "--quiet", &format!("{r}^{{commit}}")]))
        .find(|c| !c.is_empty()).ok_or(format!("no commit to start {branch} from"))
}

/// A worktree of its own for a thread the phone starts: on `branch`, or one named after its first words.
pub(crate) fn new_worktree(root: &str, branch: Option<&str>, words: &str) -> Result<String, String> {
    make_tree(root, branch, words, None, None)
}

#[derive(Default)]
pub(crate) struct StartedTree {
    pub tree: Option<mallee_branches::Fresh>,
    pub setup: Option<String>,
    // Bridge the repository turn to the agent's own checkout lock at launch.
    checkout: Option<std::fs::File>,
}

pub(crate) fn make_tree(root: &str, branch: Option<&str>, words: &str, fresh: Option<&mut StartedTree>, guard: Option<&crate::start::Guard>) -> Result<String, String> {
    let (repo, checked) = match guard {
        Some(g) => {
            let (repo, turn) = crate::stack::locked(root)?;
            let source = g.check(root, &repo)?;
            (repo, Some((source, turn)))
        }
        None => (mallee_branches::Repo::open(std::path::Path::new(root))?, None),
    };
    let known = crate::branch::Names::load(&repo)?;
    let branch = match branch {
        Some(branch) => branch.to_owned(),
        None => {
            // Attachment paths are part of the delivered text, never the branch name.
            let text = crate::web::added::apart(words).map(|(text, _)| text);
            known.for_words(text.as_deref().unwrap_or(words))
        }
    };
    let full = known.worktree(&branch);
    if let Some(w) = repo.worktrees()?.into_iter().find(|w| w.branch.as_deref() == Some(&full)) {
        return Err(format!("{full} is already checked out as {}. Choose that worktree.", w.name));
    }
    worktree(&repo, &branch, fresh, checked).map_err(|e| e.trim_start_matches("mallee sub start: ").to_owned())
}

/// A worktree of its own for a sub, on a new branch: made, recorded and readied (its setup run). Its path.
fn worktree(repo: &mallee_branches::Repo, branch: &str, mut fresh: Option<&mut StartedTree>, checked: Option<(mallee_branches::AtTip<'_>, std::fs::File)>) -> Result<String, String> {
    // (one at a time from the folder's name to the folder: two at once would take the same)
    let (at, turn) = match checked {
        Some((at, turn)) => (Some(at), turn),
        None => (None, crate::files::turn(&repo.common.join("mallee/places/turn"))?),
    };
    let place = crate::branch::next_place(repo)?.unwrap_or_else(|| crate::alone::worktree_name(branch));
    let created = match (at, fresh.as_deref_mut()) {
        (Some(at), Some(new)) => repo.checked(branch, at, &place, &mut new.tree),
        (Some(_), None) => return Err("A checked start needs its own worktree.".into()),
        (None, Some(new)) => repo.fresh(branch, &place, &mut new.tree),
        (None, None) => repo.create(branch, None, Some(&place)),
    };
    let path = created.map(|r| r.path.to_string_lossy().into_owned()).map_err(|e| format!("mallee sub start: no worktree for {branch}: {e}"))?;
    if at.is_some() && let Some(new) = fresh.as_deref_mut() {
        new.checkout = crate::stack::opening(&path)?;
    }
    drop(turn);
    // the repository's setup, run in a pane of the worktree's session
    if !repo.config.setup.is_empty() {
        let pane = mux::under().open(&tmux::session(&path), "setup", &path, &[], &repo.config.setup).map_err(|e| format!("mallee sub start: {path} made, but its setup did not start: {e}"))?;
        if let Some(new) = fresh { new.setup = Some(pane); }
    }
    Ok(path)
}

/// A sub with nothing on: at rest, no task waiting, and what its last turn came to already told. Not one whose task may
/// still stand in its box.
fn idle(p: &mux::Pane) -> bool {
    let (sent, reported) = (tag(&p.id, "sent"), tag(&p.id, "reported"));
    !mux::starting(&p.id) && matches!(phase(p).0, Phase::Resting) && !recovery::held(p) && tag(&p.id, "pending").is_empty() && (sent.is_empty() || reported.starts_with(&format!("{sent}:")) && !reported.ends_with(":unsure"))
}

/// Idle helpers of this agent and, if named, model. Hold each until it is told or skipped so two starts cannot both take it.
pub(crate) fn free(root: &str, agent: &str, model: &str) -> Result<impl Iterator<Item = (mux::Pane, std::fs::File)>, String> {
    Ok(subs(&mux::try_all_panes()?, root, false).into_iter().filter(move |p| p.agent == agent && (model.is_empty() || tag(&p.id, "model") == model))
        .filter_map(|p| mux::pane_lock(&p.id, "held").ok().flatten().filter(|_| idle(&p) && crate::acts::may_ask(&p).is_ok()).map(|lock| (p, lock))))
}

/// At rest, or ended: nothing under way, nothing asked, no sign-in waited for, no task waiting to be told. Its
/// hooks and its screen both have to say so, as either can be first. No key is pressed to find out.
pub(crate) fn at_rest(p: &mux::Pane) -> bool {
    let p = mux::Pane { state: tag(&p.id, "state"), ..p.clone() };
    matches!(observe(&p).0, State::Idle | State::Done | State::Failed) && tag(&p.id, "pending").is_empty()
}

fn describe(a: &Asks, agent: &str, request: Option<&str>) -> serde_json::Value {
    let mut q = asks::describe(a, agent);
    if let Some(id) = request {
        q["request"] = id.into();
        q["custom"] = (a.options != ["No"]).into();
    }
    q
}

fn answer_stream(dir: &std::path::Path, request: &str, a: &Asks, reply: asks::Reply) -> Result<String, String> {
    use mallee_driver::wire::{Answer, Unanswered};
    let mut pick = None;
    let words = match reply {
        asks::Reply::Choices(ns) => {
            asks::changes(a, &ns)?;
            if let [n] = ns[..] { pick = Some(n as usize - 1); }
            ns.iter().map(|n| a.options[*n as usize - 1].as_str()).collect::<Vec<_>>().join(", ")
        }
        asks::Reply::Words(text) => text.trim().to_owned(),
        asks::Reply::Note(..) => return Err("This question does not take notes".into()),
    };
    let answer = pick.map_or(Answer::Words(&words), Answer::Choice);
    // the call it asks a yes for, and whether this is one
    let asked = wire_pending(&dir.to_string_lossy()).filter(|q| q.id == request && q.permission)
        .and_then(|q| Some((crate::wired::turn_of(dir), q.grants.iter().any(|&i| q.asks.options.get(i) == Some(&words)), q.call?)));
    let told = mallee_driver::wire::at(dir).answer_as(dir, request, a, answer).map_err(|e| match e {
        Unanswered::Gone | Unanswered::Changed => CHANGED.to_string(),
        refused => refused.to_string(),
    })?;
    if let Some((turn, yes, call)) = asked { crate::wired::note_command(dir, &(turn, call, Some(yes))); }
    Ok(told)
}

/// An answer a screen gives to a thread with no terminal: to the request it was shown for (`prompt`), once.
pub(crate) fn answer_wired(pane: &str, shown: &Asks, reply: asks::Reply) -> Result<(), String> {
    let request = shown.prompt.clone().ok_or(CHANGED)?;
    let shown = Asks { prompt: None, conv: String::new(), ..shown.clone() };
    answer_stream(&crate::wired::dir(pane), &request, &shown, reply)?;
    asks::confirmed(pane, Some(&request), Who::of_command());
    mux::tag(pane, "sent", &now().to_string());
    Ok(())
}

fn trust(rest: &[String]) -> Result<(), String> {
    use std::io::IsTerminal;
    let [name] = rest else { return Err("Usage: mallee sub trust <name>".into()) };
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() || by_an_agent() || crate::halt::by_agent() {
        return Err("Review trust yourself in an interactive Mallee terminal.".into());
    }
    let p = sub(&managed_id(name)?)?;
    let q = observe(&p).1.ok_or(CHANGED)?;
    let eligible = || p.agent == "claude" && p.machine.is_empty() && p.stream.is_empty()
        && !tag(&p.id, "pending").is_empty() && tag(&p.id, "sent").is_empty()
        && mux::cwd(&p.id) == p.folder() && asks::claude_folder(&q.asks, p.folder());
    if !q.verified() || !eligible() { return Err("No verified Claude startup trust prompt here.".into()); }
    println!("Mallee · Claude · {}\n\n{}\n\n1  {}\n2  {}\n\nType 1 or 2 and press Enter. Enter alone cancels.", p.name, q.asks.drawn, q.asks.options[0], q.asks.options[1]);
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
    let n = match line.trim() { "1" => 1, "2" => 2, _ => return Err("Cancelled. Nothing was sent.".into()) };
    if !eligible() { return Err(CHANGED.into()); }
    crate::tmux::check_unattached(&p.id)?;
    let current = still_asks(&p, &q, vec![])?;
    println!("{}", answer_to(&p, &current.asks, None, asks::Reply::Choices(vec![n]))?);
    Ok(())
}

pub(crate) fn answer(rest: &[String], params: Option<&serde_json::Value>) -> Result<(), String> {
    let (id, words) = rest.split_first().ok_or(HELP)?;
    let p = sub(id)?;
    crate::halt::asked(&p.id)?;
    let Phase::Asks(a, request) = phase(&p).0 else {
        return Err(format!("{} asks nothing now", p.name));
    };
    let refused = |why: &str| format!("{why} Nothing was sent. {} asks now:\n{}", p.name, said_asks(id, &p, &a, request.as_deref()));
    let now = asks::shown_id(&p.id, &p.agent, &a, request.as_deref()).ok_or_else(|| refused("Cannot verify this question. Answer it in Terminal."))?;
    let reply = match params {
        Some(params) => asks::Reply::read(params, &describe(&a, &p.agent, request.as_deref()))?,
        None => {
            // it may have been answered since, and ask another: only the one that was read is answered
            let [flag, seen, words @ ..] = words else { return Err(refused("Say which question you answer.")) };
            if flag != "--ask" { return Err(refused("Say which question you answer.")); }
            if *seen != now { return Err(refused("The question changed. If you read this again and again, answer it in its own terminal.")); }
            asks::Reply::cli(&words.join(" "), &a)?
        }
    };
    by_command(&p, &a, request.as_deref(), &reply)?;
    println!("{}", answer_to(&p, &a, request.as_deref(), reply)?);
    Ok(())
}

/// Commands leave manual decisions, factory questions and plan approvals to the person.
/// A plan's no goes, where it is sure to be one. The person's own screens don't come by here.
/// ponytail: it stops mistakes and shortcuts, not an agent that sets out to get around it (docs/commands.md, Factory).
pub(crate) fn by_command(p: &mux::Pane, a: &Asks, request: Option<&str>, reply: &asks::Reply) -> Result<(), String> {
    if p.agent == "claude" && matches!(a.text.as_str(), "Trust this folder?" | "Trust this repository?") {
        return Err("Review startup trust yourself with mallee sub trust. Nothing was sent.".into());
    }
    if asks::manual_only(a) { return Err("Only the person can answer this in the agent's terminal. Nothing was sent.".into()); }
    if of_a_run(p)? { return Err("An agent of a factory run asks this. Only the person can answer it, in mallee: open the Inbox. Nothing was sent.".into()); }
    if !asks_for_plan(p, a, request) { return Ok(()); }
    let no = match reply {
        asks::Reply::Choices(ns) => !ns.is_empty() && ns.iter().all(|&n| (n as usize).checked_sub(1).and_then(|i| a.options.get(i)).is_some_and(|o| says_no(o) || o.starts_with("Tell Claude what to change"))),
        // where it takes words of one's own, they are what to change
        // (a bare yes is one even where no choice says it)
        asks::Reply::Words(w) if request.is_some() => !w.trim().eq_ignore_ascii_case("yes") && !a.options.iter().any(|o| o.eq_ignore_ascii_case(w.trim()) && !says_no(o)),
        asks::Reply::Words(_) => asks::own_key(a, &p.agent).is_some(),
        asks::Reply::Note(..) => false,
    };
    if no { Ok(()) } else { Err("Only the person can say yes to a plan, in mallee: open the Inbox. A command can send it back. Nothing was sent.".into()) }
}

/// Whether it works for a factory run, by its mark, the run's own record, or whoever started it: an agent can take a mark
/// off its pane. One sign is enough.
fn of_a_run(p: &mux::Pane) -> Result<bool, String> {
    let panes = mux::all_panes();
    let mut at = Some(p);
    for _ in 0..8 {
        let Some(p) = at else { break };
        if !p.factory.is_empty() { return Ok(true); }
        for dir in [&p.worktree, &p.cwd].into_iter().filter(|d| !d.is_empty()) {
            let named = crate::factory::has_agent(std::path::Path::new(dir), &p.id)
                .map_err(|e| format!("A factory run here can't be read, so it isn't known whether this agent works for it: {e}. Answer it in mallee. Nothing was sent."))?;
            if named { return Ok(true); }
        }
        at = panes.iter().find(|q| !p.parent.is_empty() && q.id == p.parent);
    }
    Ok(false)
}

/// Whether an agent runs this process, or a factory run: what it sends is a command's, whichever way it takes.
pub(crate) fn by_an_agent() -> bool {
    let pane = me();
    // (in a terminal of tmux's whose list can't be read: an agent, for a person must not be guessed)
    mux::factory_run().is_some() || !pane.is_empty() && mux::try_all_panes().map_or(true, |all| all.iter().any(|p| p.id == pane && !p.agent.is_empty()))
}

fn asks_for_plan(p: &mux::Pane, a: &Asks, request: Option<&str>) -> bool {
    match request {
        // (one that is no longer asked is refused as it is answered)
        Some(id) => wire_pending(&p.stream).is_some_and(|now| now.id == id && now.plan),
        None => crate::plan::wants_yes(&p.agent, a),
    }
}

/// Deliver to the sub that asked, including a task it was holding for approval.
pub fn answer_to(p: &mux::Pane, a: &Asks, request: Option<&str>, reply: asks::Reply) -> Result<String, String> {
    answer_as(p, a, request, reply, None)
}

// Claude can name its first conversation between the trust answer and the held task.
fn first_session(before: &mux::Pane, after: &mux::Pane) -> bool {
    before.agent == "claude" && before.pid != 0 && before.conversation().is_empty()
        && !after.conversation().is_empty() && before.same_process(after)
}

#[test]
fn trust_only_follows_the_same_process_to_its_first_session() {
    let p = mux::Pane { pid: 123, agent: "claude".into(), ..Default::default() };
    let named = mux::Pane { agent_session: "new".into(), ..p.clone() };
    assert!(first_session(&p, &named));
    assert!(!p.same_recipient(&named));
    assert!(!first_session(&p, &mux::Pane { pid: 124, ..named.clone() }));
    assert!(!first_session(&p, &mux::Pane { worktree: "another".into(), ..named.clone() }));
    assert!(!first_session(&named, &mux::Pane { agent_session: "other".into(), ..named.clone() }));
}

fn answer_as(p: &mux::Pane, a: &Asks, request: Option<&str>, reply: asks::Reply, asked: asks::Asked) -> Result<String, String> {
    p.current(&mux::all_panes())?;
    if let Some(request) = request {
        if p.stream.is_empty() { return Err("The agent changed streams.".into()); }
        let who = Who::of_command();
        mux::reach(&p.id)?;
        let dir = std::path::PathBuf::from(&p.stream);
        let before = mux::tagged(&p.id, "moved_on");
        let mine = asks::answers(&p.id, a, request);
        let said = answer_stream(&dir, request, a, reply).map_err(|e| {
            asks::refused(&p.id, &mine, &before);
            // said as it is, for who tells "nothing went" by it
            if e == CHANGED { e } else { format!("mallee sub answer {}: {e}", p.name) }
        })?;
        asks::confirmed(&p.id, Some(request), who);
        who.went(&p.id);
        mux::tag(&p.id, "sent", &now().to_string());
        return Ok(format!("{} {} answered: {said}; mallee sub wait {}", p.name, p.agent, p.name));
    }
    if !p.stream.is_empty() { return Err("Check the agent’s current request.".into()); }
    asks::reply_for(&p.id, &p.agent, a, &reply, asked)?;
    if p.agent == "claude" && matches!(a.text.as_str(), "Trust this repository?" | "Trust this folder?")
        && reply == asks::Reply::Choices(vec![1]) && asks::claude_folder(a, p.folder()) {
        return Ok("Trust declined. No task sent.".into());
    }
    // a task held back while it asked goes in now, once it is ready for it
    let pending = tag(&p.id, "pending");
    if !pending.is_empty() {
        std::thread::sleep(Duration::from_secs(1));
        crate::ready(&p.id, &p.agent)?;
        if let Some(a) = asking(&p.id, &p.agent, &mux::capture(&p.id)) {
            return Ok(format!("{} {} asks again:\n{}", p.name, p.agent, said_asks(&p.name, p, &a, None)));
        }
        let panes = mux::try_all_panes()?;
        let p = panes.iter().find(|next| first_session(p, next) && asks::claude_folder(a, p.folder())
            && tag(&p.id, "sent").is_empty()).unwrap_or(p);
        give_held(p, &pending).map_err(|e| after_answer(asks::taken(&p.id), ANSWER_WENT, "Its task was not sent yet.", e))?;
        return Ok(format!("{} {} answered{}; mallee sub wait {}", p.name, p.agent, if tag(&p.id, "pending").is_empty() { ", and given its task" } else { "" }, p.name));
    }
    // (whether it has its task is as unsure as before)
    let unsure = tag(&p.id, "reported") == format!("{}:unsure", tag(&p.id, "sent"));
    let sent = now().to_string();
    mux::tag(&p.id, "sent", &sent);
    if unsure { mux::tag(&p.id, "reported", &format!("{sent}:unsure")); }
    Ok(format!("{} {} answered; mallee sub wait {}", p.name, p.agent, p.name))
}

pub const CHANGED: &str = "The question changed or closed. Nothing was sent.";

/// Said only where the answer was seen taken (`asks::taken`).
pub const ANSWER_WENT: &str = "Your answer went.";

/// Why what was to follow an answer didn't go. "Nothing was sent" would be read as being of the answer: it says what was
/// `left` instead, and that the answer `went` where it was seen `taken`. What may be there all the same isn't called unsent.
pub(crate) fn after_answer(taken: bool, went: &str, left: &str, e: String) -> String {
    const NOTHING: &str = "Nothing was sent.";
    if maybe_sent(&e) { return e; }
    if !taken { return e.replace(NOTHING, left); }
    if e.contains(NOTHING) { format!("{went} {left} {}", e.replace(&format!(" {NOTHING}"), "")) } else { format!("{went} {e}") }
}

/// What `p` asks now, when it is still the question that was shown, with the ticks shown on it; else
/// why not. A question that changed or closed since it was read is never answered.
pub fn still_asks(p: &mux::Pane, shown: &Question, ticks: Vec<bool>) -> Result<Question, String> {
    let mut now = observe(p).1;
    // a box caught half drawn is looked at again; a stream's request is not drawn
    for _ in 0..5 {
        if !p.stream.is_empty() || now.as_ref().is_some_and(|q| shown.same(q)) { break; }
        std::thread::sleep(Duration::from_millis(100));
        now = observe(p).1;
    }
    let mut q = now.filter(|q| shown.same(q)).ok_or(CHANGED)?;
    if q.request.is_none() {
        q.asks.ticked = ticks;
    }
    Ok(q)
}

/// Answers the question shown for `p` (an inbox's or a thread's), read again first: a sub's or a
/// stream's request as `mallee sub answer` does, an agent's own screen by its keys. `p` may be an old
/// reading: an agent that ended keeps its question on its screen, so the pane is looked up again too.
pub fn answer_shown(p: &mux::Pane, shown: &Question, ticks: Vec<bool>, reply: asks::Reply) -> Result<(), String> {
    answer_for(p, shown, ticks, reply, None)
}

pub(crate) fn answer_for(p: &mux::Pane, shown: &Question, ticks: Vec<bool>, reply: asks::Reply, asked: asks::Asked) -> Result<(), String> {
    let panes = mux::all_panes();
    let p = p.current(&panes)?;
    let q = still_asks(p, shown, ticks)?;
    if !p.parent.is_empty() || q.request.is_some() {
        return answer_as(p, &q.asks, q.request.as_deref(), reply, asked).map(|_| ());
    }
    asks::reply_for(&p.id, &p.agent, &q.asks, &reply, asked)
}

/// Where a sub is in its turn.
#[derive(Debug)]
enum Phase {
    Working(String),
    Resting,
    Asks(Asks, Option<String>),
    Ended(String),
    /// its turn was refused, its limit reached: said whole, with its own words or until when
    Limit(String),
}

pub(crate) const LIMIT: &str = "limit reached";
pub(crate) const AT_LIMIT: &str = "at its limit";

fn said_phase(p: &Phase) -> String {
    match p {
        Phase::Working(d) if !d.is_empty() => format!("working: {d}"),
        Phase::Working(_) => "working".into(),
        Phase::Resting => "at rest".into(),
        Phase::Asks(a, _) => format!("asks: {}", a.text),
        Phase::Ended(why) => format!("ended: {why}"),
        Phase::Limit(says) => says.clone(),
    }
}

/// A question its screen asks, with options to take.
fn asking(pane: &str, agent: &str, screen: &str) -> Option<Asks> {
    asks::on_pane(pane, agent, screen).filter(|a| !a.options.is_empty())
}

fn said_asks(target: &str, p: &mux::Pane, a: &Asks, request: Option<&str>) -> String {
    let opts: Vec<String> = a.options.iter().enumerate().map(|(i, o)| format!("  {} {o}", i + 1)).collect();
    let how = if asks::terminal_write_in(a, &p.agent) { "<number> (write your own answer in Terminal)" }
        else if a.ticked.is_empty() { "<number | words of your own>" } else { "<numbers…> (several taken together: each is ticked, then sent)" };
    // who answers: a question about its task, the agent that gave it, where what the person asked
    // settles it; a permission, only the person
    if !p.factory.is_empty() { return format!("{}\n{}\nanswer it: only the person can, in mallee's Inbox: it works for a factory run", a.text, opts.join("\n")); }
    if asks::manual_only(a) { return format!("{}\n{}\nanswer it (only the person can): in the agent's terminal", a.text, opts.join("\n")); }
    if p.agent == "claude" && asks::claude_folder(a, p.folder()) {
        return format!("{}\n{}\nReview in this checkout with mallee sub trust {target}", a.drawn, opts.join("\n"));
    }
    let plan = asks_for_plan(p, a, request);
    let who = if request.is_some() && plan && a.options.len() == 1 { "a plan: no yes can be said from mallee. You can send it back" }
        else if request.is_some() && a.options == ["No"] { "send it back" }
        else if plan { "a plan: only the person can say yes, in mallee's Inbox. You can send it back" }
        else if permission(a) { "a permission: leave it to the person, unless they said to allow it" }
        else { "about its task: answer it yourself where what the person asked settles it, else ask them" };
    let to = asks::shown_id(&p.id, &p.agent, a, request).map_or_else(|| "in its own terminal, for another in the same words can't be told from it".into(),
        |id| format!("mallee sub answer {target} --ask {id} {how}"));
    let hint = if p.agent == "codex" && a.options.iter().any(|o| o == "Review hooks") {
        "\nReview individual hooks in Codex. It remembers trusted definitions in this Codex home. Skipping once leaves them untrusted."
    } else { "" };
    format!("{}\n{}\nanswer it ({who}): {to}{hint}", a.text, opts.join("\n"))
}

/// Whether a question asks leave to do something (run a command, trust a folder, edit a file) rather
/// than something about the task. ponytail: read from its words and options; an agent's own words for
/// leave that say none of these are taken as a question about the task.
pub(crate) fn permission(a: &Asks) -> bool {
    let t = a.text.to_lowercase();
    let asks_leave = ["trust", "proceed", "allow", "permission", "approve", "run this", "make this edit", "do you want to"].iter().any(|w| t.contains(w))
        // grok's step in its own words, and never its plan ("grok asks: …")
        || t.starts_with("grok asks to");
    let leave_options = a.options.iter().any(|o| {
        let o = o.to_lowercase();
        o.starts_with("allow") || o.starts_with("always") || o.contains("don't ask again") || o.starts_with("reject") || o.contains("trust")
    });
    asks_leave || leave_options
}

/// Whether choosing `n` may let the agent do what it asks leave for: any choice that isn't plainly a no, of any question,
/// as what isn't sure is taken as if. It waits until all of the question was shown.
pub fn grants(a: &Asks, n: u64) -> bool {
    let Some(option) = (n as usize).checked_sub(1).and_then(|i| a.options.get(i)) else { return false };
    !says_no(option)
}

/// Whether an option is plainly a no: "No, and say what to do", "Reject", never "No sandbox" or "Don't ask again".
fn says_no(option: &str) -> bool {
    let option = option.trim().to_lowercase();
    let (word, rest) = option.split_at(option.find(|c: char| !c.is_alphanumeric()).unwrap_or(option.len()));
    // the word itself, not the start of a longer one ("No-verify push")
    rest.chars().next().is_none_or(|c| matches!(c, ' ' | ',' | '(' | '[')) && match word {
        "no" => matches!(rest.trim_start().chars().next(), None | Some(',' | '(' | '[')),
        "reject" | "deny" | "decline" | "cancel" | "abort" => true,
        _ => false,
    }
}

/// Whether it may be an approval, whose own lines are told from the rows we make of them: any question of several lines that isn't surely
/// one about the task (with boxes to tick, several together, or a field for words of your own) is taken as one.
pub fn leave(a: &Asks) -> bool {
    let yes = |o: &String| {
        let word = o.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty()).unwrap_or("").to_lowercase();
        matches!(word.as_str(), "yes" | "allow" | "approve" | "always" | "accept" | "proceed" | "trust")
    };
    let task = !a.ticked.is_empty() || !a.tabs.is_empty() || asks::own_key(a, "codex").is_some();
    permission(a) || a.options.iter().any(yes) || !task && a.text.trim().contains('\n')
}

/// A question's words as they are drawn, never stored or compared: what hides in them is spelled out, a tab takes room.
pub fn drawn(text: &str) -> String {
    mallee_driver::asks::visible(text).replace('\t', "    ")
}

/// The same on one row: where a line ends is seen, for what follows it can be a command of its own.
pub fn on_one_row(text: &str) -> String {
    // what still asks has not run
    let text = text.strip_prefix("Allow it? Ran ").map_or_else(|| text.to_string(), |command| format!("Run this command? {command}"));
    drawn(&text).lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ⏎ ")
}

/// Status in increasing order of urgency when a parent represents several agents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum State { #[default] Idle, Done, Working, Failed, Waiting }

impl State {
    pub(crate) fn hook(value: &str) -> Self {
        Self::word(value).unwrap_or(Self::Idle)
    }

    /// A hook's, a tab's or a conversation's word for its state; `None` when it names none.
    pub fn word(value: &str) -> Option<Self> {
        match value {
            "asks" | "ask" => Some(Self::Waiting),
            "busy" | "working" | "run" => Some(Self::Working),
            "done" => Some(Self::Done),
            "failed" | "ended" => Some(Self::Failed),
            "rest" | "idle" | "stopped" => Some(Self::Idle),
            _ => None,
        }
    }
}

pub(crate) fn background_question(p: &mux::Pane, screen: &str) -> bool {
    p.agent == "codex" && screen.lines().rev().take(12).any(|l| l.contains("⇧← to answer"))
}

fn screen_state(p: &mux::Pane, hook: &str, screen: &str, d: &crate::Detail) -> State {
    if mallee_threads::usage::menu_stands(&p.agent, screen) { return State::Failed; }
    if d.asks.is_some() || d.sign_in || background_question(p, screen) { return State::Waiting; }
    let spinner = p.title.trim_start().starts_with(|c: char| ('\u{2800}'..='\u{28ff}').contains(&c));
    let state = match State::hook(hook) {
        State::Working | State::Idle if p.agent == "codex" && crate::session::at_limit("codex", screen).is_some() => State::Failed,
        State::Idle if d.working || spinner => State::Working,
        State::Waiting | State::Working if crate::session::stopped_short(&p.agent, screen) => State::Idle,
        State::Waiting if crate::session::asks_but_works(&p.agent, screen) => State::Working,
        state => state,
    };
    if state == State::Working && crate::acts::limited(p).is_some() { State::Failed } else { state }
}

/// Observe a pane without opening a background question or sending any input.
pub fn state(p: &mux::Pane) -> State {
    inspect(p, false).0
}

/// A question read without pressing keys. An identical permission can be asked twice.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub asks: Asks,
    pub request: Option<String>,
    pub custom: bool,
}

impl Question {
    pub fn verified(&self) -> bool {
        self.request.as_ref().or(self.asks.prompt.as_ref()).is_some_and(|id| !id.is_empty())
    }

    pub fn same(&self, other: &Self) -> bool {
        self.verified() && self.request == other.request && asks::same(&self.asks, &other.asks)
    }

    /// Which question it is, in a word a click can carry: another for any other `same` tells apart.
    pub fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let (a, mut h) = (&self.asks, std::hash::DefaultHasher::new());
        (&self.request, &a.prompt, &a.text, &a.options, &a.notes, a.tab).hash(&mut h);
        h.finish()
    }
}

/// How a sub stands now, as its place in the thread says it.
#[derive(Clone, Debug, PartialEq)]
pub enum Now {
    Working(String),
    Asks(String),
    Replied(String),
    Failed(String),
    /// at rest, or no longer running
    Quiet(&'static str),
}

impl Now {
    pub fn state(&self) -> State {
        match self {
            Self::Working(_) => State::Working,
            Self::Asks(_) => State::Waiting,
            Self::Replied(_) => State::Done,
            Self::Failed(_) => State::Failed,
            Self::Quiet(_) => State::Idle,
        }
    }
}

/// One sub of a thread: which turn started it, what was last said of it, and it as it runs.
#[derive(Clone, Debug, Default)]
pub struct Sub {
    /// the turn it is shown after; the number of turns for one no turn here says was started
    pub at: usize,
    pub name: String,
    pub agent: String,
    /// names it for as long as the thread is open, whatever is said of it later
    pub key: String,
    /// a turn here started it
    pub anchored: bool,
    /// started beside others on the same task, to compare them
    pub compared: bool,
    pub news: Option<SubStanding>,
    pub live: Option<(mux::Pane, Option<Tab>)>,
    /// its pane, as mallee's last news of it names it
    id: String,
    /// when it can have started, in seconds, where the turns say
    began: (Option<i64>, Option<i64>),
}

/// The subs the turns tell of, in the order they were started, with those running now.
pub fn found(turns: &[&crate::types::Turn], live: &[(mux::Pane, Option<Tab>)]) -> Vec<Sub> {
    let mut subs: Vec<Sub> = Vec::new();
    // another agent took the thread over: what it starts is its own
    let mut base = 0;
    for (at, t) in turns.iter().enumerate() {
        match t.kind.as_str() {
            "switch" => base = subs.len(),
            "tool" | "did" => {
                let started = transcript::sub_starts(&t.output);
                let compared = started.len() > 1 && t.shell_command().is_some_and(transcript::sub_compare);
                let began = crate::types::seconds(&t.at);
                subs.extend(started.into_iter().map(|(name, agent)| Sub {
                    at, name: name.into(), agent: agent.into(), key: format!("{name}|{}", t.n), anchored: true, compared, began: (began, None), ..Default::default()
                }));
            }
            "asked" => {
                // what it started, it had started by the time it was told something again
                if let Some(now) = crate::types::seconds(&t.at) {
                    for s in &mut subs[base..] { s.began.1.get_or_insert(now); }
                }
                if !t.text.starts_with("[mallee] ") { continue; }
                for news in transcript::sub_news(&t.text) {
                    let i = subs[base..].iter().rposition(|s| s.name == news.name).map_or(subs.len(), |i| base + i);
                    if i == subs.len() {
                        subs.push(Sub { name: news.name.into(), agent: news.agent.into(), key: format!("{}|", news.name), ..Default::default() });
                    }
                    let s = &mut subs[i];
                    if !s.anchored { s.at = at; }
                    (s.news, s.id) = (Some(news.standing()), news.id.into());
                }
            }
            _ => {}
        }
    }
    for (pane, tab) in live {
        let running = Some((pane.clone(), tab.clone()));
        match subs[base..].iter_mut().rfind(|s| s.is(pane)) {
            Some(s) => s.live = running,
            None => subs.push(Sub { at: turns.len(), ..Sub::running(pane, tab.clone()) }),
        }
    }
    subs
}

impl Sub {
    /// One known only by its running.
    pub fn running(pane: &mux::Pane, tab: Option<Tab>) -> Self {
        Self { name: pane.name.clone(), agent: pane.agent.clone(), key: format!("{}|", pane.name), live: Some((pane.clone(), tab)), ..Default::default() }
    }

    /// Whether a pane is this sub's, and not a later one of the same name: by its pane where mallee told
    /// of it, else by when it started.
    fn is(&self, pane: &mux::Pane) -> bool {
        if self.name != pane.name { return false; }
        if !self.id.is_empty() { return self.id == id_of(&pane.id); }
        let Some(since) = pane.since.map(|s| s as i64) else { return true };
        self.began.0.is_none_or(|t| since >= t - 5) && self.began.1.is_none_or(|t| since <= t + 5)
    }

    pub fn pane(&self) -> Option<&mux::Pane> {
        self.live.as_ref().map(|(p, _)| p)
    }

    /// `offline`: a machine known not to answer.
    pub fn now(&self, offline: impl Fn(&str) -> bool) -> Now {
        let told = || match &self.news {
            Some(SubStanding::Replied(words)) => Some(Now::Replied(words.clone())),
            Some(SubStanding::Failed(why)) => Some(Now::Failed(why.clone())),
            _ => None,
        };
        let Some((pane, tab)) = &self.live else { return told().unwrap_or(Now::Quiet("not running")) };
        let now = match tab.as_ref().map(|t| (t.state, t)) {
            Some(("queued", _)) => Now::Quiet("queued"),
            Some(("working", t)) => Now::Working(t.doing.to_lowercase()),
            Some(("asks", t)) => Now::Asks(t.said.clone()),
            Some(("ended", t)) if t.limit().is_some() => Now::Failed(t.said.clone()),
            Some(("ended", _)) => told().filter(|n| matches!(n, Now::Failed(_))).unwrap_or(Now::Failed(String::new())),
            Some(("done", t)) if !t.said.trim().is_empty() => Now::Replied(t.said.trim().into()),
            Some(_) => told().unwrap_or(Now::Quiet("at rest")),
            // a sub's own sub: its hooks alone say how it does
            None if pane.alive == Some(false) => Now::Failed(String::new()),
            None => match State::word(&pane.state) {
                Some(State::Working) => Now::Working(String::new()),
                Some(State::Waiting) => Now::Asks(String::new()),
                Some(State::Failed) => Now::Failed(String::new()),
                _ => told().unwrap_or(Now::Quiet("at rest")),
            },
        };
        if !matches!(now, Now::Replied(_)) && offline(&pane.machine) { Now::Failed(format!("{} is offline", pane.machine)) } else { now }
    }
}

fn stream_question(stream: &str) -> Option<Question> {
    let q = wire_pending(stream)?;
    Some(Question { asks: q.asks, request: Some(q.id), custom: q.custom })
}

/// Read the selected agent's actual screen even when its last hook still says busy.
/// Unlike `phase`, observing a hidden Codex question must never open it.
pub fn observe(p: &mux::Pane) -> (State, Option<Question>) {
    inspect(p, true)
}

fn inspect(p: &mux::Pane, question: bool) -> (State, Option<Question>) {
    // (one that the person ended didn't fail: its pane can be there a moment longer)
    if !p.alive.unwrap_or_else(|| mux::alive(&p.id)) { return (if mux::person_ended(p) { State::Idle } else { State::Failed }, None); }
    if !p.stream.is_empty() {
        let q = stream_question(&p.stream);
        return (if q.is_some() { State::Waiting } else { State::hook(&p.state) }, q);
    }
    let hook = State::hook(&p.state);
    // the word that it asks can be old, and that claude or codex works
    let old = hook == State::Waiting || (hook == State::Working && matches!(p.agent.as_str(), "claude" | "codex"));
    if !question && hook != State::Idle && !old { return (hook, None); }
    let screen = mux::capture(&p.id);
    if question && let Some(a) = asking(&p.id, &p.agent, &screen) {
        let custom = asks::own_key(&a, &p.agent).is_some();
        return (State::Waiting, Some(Question { asks: a, request: None, custom }));
    }
    (screen_state(p, &p.state, &screen, &crate::detail_of(&p.agent, &screen)), None)
}

/// Where a sub is now, and its screen: its hooks say first (busy, asks, done), else its screen.
fn phase(p: &mux::Pane) -> (Phase, String) {
    if !mux::alive(&p.id) {
        if mux::person_ended(p) { return (Phase::Ended("the person stopped it. Don't start it again unless they ask for it".into()), String::new()); }
        let screen = mux::capture(&p.id);
        let said = mux::last_said(&p.id);
        // (one over its protocol, stopped before it said anything of this turn: not the turn before's words)
        let why = if said.trim().is_empty() && crate::wired::is(&p.id) { "it stopped before it replied".into() } else { said };
        return (Phase::Ended(why), screen);
    }
    // headless: what it asks is a request in its stream, not on a screen
    let stream = tag(&p.id, "stream");
    if !stream.is_empty() {
        if let Some(q) = stream_question(&stream) {
            return (Phase::Asks(q.asks, q.request), String::new());
        }
        if let Some(why) = crate::wired::failure(&p.id).filter(|_| crate::wired::is(&p.id)) { return (Phase::Ended(why), String::new()); }
        let busy = State::hook(&tag(&p.id, "state")) == State::Working;
        return (if busy { Phase::Working(String::new()) } else { Phase::Resting }, String::new());
    }
    let mut screen = mux::capture(&p.id);
    // codex asks in the background until ⇧← opens its question
    if background_question(p, &screen) && let Ok(Some(_input)) = mux::pane_lock(&p.id, "input") {
        // (another can have opened it meanwhile)
        if background_question(p, &mux::capture(&p.id)) {
            let _ = mux::keys(&p.id, &["S-Left"]);
            std::thread::sleep(Duration::from_millis(300));
        }
        screen = mux::capture(&p.id);
    }
    if let Some(a) = asking(&p.id, &p.agent, &screen) {
        return (Phase::Asks(a, None), screen);
    }
    let d = crate::detail_of(&p.agent, &screen);
    let state = screen_state(p, &tag(&p.id, "state"), &screen, &d);
    if state == State::Failed && let Some(says) = crate::session::at_limit(&p.agent, &screen).map(|why| format!("{LIMIT}: {why}")).or_else(|| crate::acts::limited(p)) { return (Phase::Limit(says), screen); }
    let working = state == State::Working;
    (if working { Phase::Working(d.doing) } else { Phase::Resting }, screen)
}

/// What was said since the last thing asked, and which turn that is: its conversation, and where its
/// last words are in it. None while nothing is said.
fn last_said(c: &readers::Conversation, turns: &[readers::Turn]) -> Option<(String, String, Vec<String>)> {
    let from = turns.iter().rposition(|t| t.kind == "asked").map_or(0, |i| i + 1);
    let said: Vec<(usize, &str)> = turns.iter().enumerate().skip(from).filter(|(_, t)| t.kind == "said").map(|(i, t)| (i, t.text.trim())).filter(|(_, t)| !t.is_empty()).collect();
    let (last, _) = said.last()?;
    // Use only git commit results in this task. Other helpers may share its checkout.
    let mut commits = Vec::new();
    if from > 0 {
        for t in &turns[from..] {
            if t.kind == "commit" && !t.hash.is_empty() && !commits.contains(&t.hash) {
                commits.push(t.hash.clone());
            }
        }
    }
    Some((said.iter().map(|(_, t)| *t).collect::<Vec<_>>().join("\n\n"), format!("{}@{last}", c.id), commits))
}

/// What a sub said in its last turn, from its transcript, and which turn; else the last its screen
/// shows, of no turn.
fn reply(root: &str, p: &mux::Pane, screen: &str) -> (String, String, Vec<String>) {
    let since = tag(&p.id, "since").parse().unwrap_or(0);
    let t = crate::Target { epoch: 0, pane: p.id.clone(), conversation: p.conv.clone(), agent: p.agent.clone(), since, ..Default::default() };
    if let Some(c) = crate::find(&t, root) {
        if c.id != p.conv {
            mux::tag(&p.id, "conv", &c.id);
        }
        if let Some(said) = last_said(&c, &readers::read(&c)) {
            return said;
        }
    }
    // a headless one whose thread is on another machine: its stream, here, has it
    let stream = tag(&p.id, "stream");
    let dir = std::path::Path::new(&stream);
    let said = if stream.is_empty() { String::new() } else { mallee_driver::wire::at(dir).last_said(dir) };
    if !said.trim().is_empty() {
        return (said, String::new(), Vec::new());
    }
    (crate::detail_of(&p.agent, screen).said, String::new(), Vec::new())
}

/// The last thing it said, without what it said on the way there. None when its conversation is not found.
pub(crate) fn final_words(root: &str, p: &mux::Pane) -> Option<String> {
    let t = crate::Target { epoch: 0, pane: p.id.clone(), conversation: p.conv.clone(), agent: p.agent.clone(), since: tag(&p.id, "since").parse().unwrap_or(0), ..Default::default() };
    readers::read(&crate::find(&t, root)?).into_iter().rfind(|t| t.kind == "said").map(|t| t.text)
}

/// Its reply to what it was told at `since` (seconds), from its conversation: None while what it was
/// told is not in it yet, or nothing is said after it.
fn answered(root: &str, p: &mux::Pane, since: i64) -> Option<(String, String, Vec<String>)> {
    let t = crate::Target { epoch: 0, pane: p.id.clone(), conversation: p.conv.clone(), agent: p.agent.clone(), since: tag(&p.id, "since").parse().unwrap_or(0), ..Default::default() };
    let c = crate::find(&t, root)?;
    let turns = readers::read(&c);
    let asked = turns.iter().rposition(|t| t.kind == "asked")?;
    // a moment's grace: the time it was told is mallee's clock, the turn's the agent's
    (readers::seconds(&turns[asked].at)? >= since - 2).then_some(())?;
    last_said(&c, &turns)
}

/// Whether `turn` is what was told last (`reported`), under something said to it before `sent`: words
/// already told, whose sub has not answered what it was told since.
fn told_before(reported: &str, sent: &str, turn: &str) -> bool {
    !turn.is_empty() && reported.split_once(":replied:").is_some_and(|(at, was)| was == turn && at != sent)
}

fn wait(root: &str, rest: &[String]) -> Result<(), String> {
    let mut timeout = 540u64;
    let mut ids = Vec::new();
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        if a == "--timeout" {
            timeout = it.next().and_then(|t| t.parse().ok()).ok_or("--timeout <seconds>")?;
        } else {
            ids.push(a.clone());
        }
    }
    // none named: each of yours with something still to come (one idle, its reply told, is not waited for)
    let mut left: Vec<mux::Pane> = if ids.is_empty() {
        subs(&mux::try_all_panes()?, root, false).into_iter().filter(|p| !idle(p)).collect()
    } else {
        let panes = mux::try_all_panes()?;
        let mut seen = std::collections::HashSet::new();
        let mut left = Vec::new();
        for key in ids {
            let p = names::resolve(&panes, &key)?;
            if seen.insert(&p.id) { left.push(p.clone()); }
        }
        left
    };
    if left.is_empty() {
        println!("no subs to wait for");
        return Ok(());
    }
    let mut watches: Vec<Watch> = left.iter().map(|_| Watch::default()).collect();
    let began = Instant::now();
    // a question told before, still unanswered: said again at the end, and the others waited for meanwhile
    let mut known: Vec<String> = Vec::new();
    while !left.is_empty() {
        // A question can return early. Refresh every sibling's hint first.
        for p in &mut left {
            let name = tag(&p.id, "name");
            if !name.is_empty() { p.name = name; }
        }
        let mut i = 0;
        while i < left.len() {
            if let Some((key, out)) = watches[i].step(root, &left[i], &left[i].name) {
                if key.contains(":asks:") && tag(&left[i].id, "reported") == key {
                    known.push(format!("{} {} still asks, as told before: {}", left[i].name, left[i].agent, out.lines().nth(1).unwrap_or("")));
                    left.remove(i);
                    watches.remove(i);
                    continue;
                }
                println!("{out}\n");
                mux::tag(&left[i].id, "reported", &key);
                left.remove(i);
                watches.remove(i);
                // a question holds its sub up until it is answered: back now, the others still at it
                if key.contains(":asks:") {
                    for p in &left {
                        println!("{} {} still {}: mallee sub wait {} after you answer", p.name, p.agent, queue::shown(p, &phase(p).0), p.name);
                    }
                    left.clear();
                    break;
                }
            } else {
                i += 1;
            }
        }
        if left.is_empty() {
            break;
        }
        if began.elapsed() >= Duration::from_secs(timeout) {
            for p in &left {
                println!("{} {} still {}; mallee sub wait {} again, or end your turn: mallee tells you when it is done", p.name, p.agent, queue::shown(p, &phase(p).0), p.name);
            }
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    for k in known {
        println!("{k}");
    }
    Ok(())
}

/// Only shorten what goes to the manager. The tab, sub read and sub pass use the full reply.
fn report(said: &str, commits: &[String], target: &str) -> String {
    let mut out = if said.len() <= 1000 && said.lines().count() <= 6 {
        said.to_owned()
    } else {
        let lines: Vec<_> = said.lines().map(str::trim).filter(|s| !s.is_empty()).collect();
        let tail = lines.len().saturating_sub(4);
        let mut kept = Vec::new();
        let mut warnings = 0;
        for (i, line) in lines.iter().enumerate() {
            if i > 0 && i < tail {
                let lower = line.to_ascii_lowercase();
                if !["fail", "error", "block", "unable", "cannot", "could not", "denied", "not run"].iter().any(|w| lower.contains(w)) {
                    continue;
                }
                warnings += 1;
                if warnings > 2 { continue; }
            }
            kept.push(readers::one_line(line));
        }
        if warnings > 2 { kept.push(format!("{} more possible problems in the full reply", warnings - 2)); }
        kept.push(format!("Full reply: mallee sub read {target}"));
        kept.join("\n")
    };
    if !commits.is_empty() { out.push_str("\nCommits: "); out.push_str(&commits.join(" ")); }
    out
}

/// One sub followed through its turn: whether it was seen at work since it was last told something,
/// since when it rests, and since when its screen has not moved.
#[derive(Default)]
pub struct Watch {
    /// where it is now, for its tab: working, resting, done, asks, ended; and what it does
    pub state: &'static str,
    pub doing: String,
    /// its last words: its reply once it is done (read once a turn), else what its screen shows it saying
    pub said: String,
    /// the turn those words are of (its conversation, and where in it), "" off its screen
    turn: String,
    commits: Vec<String>,
    question: Option<Question>,
    /// its file said at the look before that it is at its limit
    limited: bool,
    /// a question seen once: told only when the next look still shows it (words being typed into
    /// agy's prompt look like a cursor on options for a moment)
    asked: String,
    worked: bool,
    resting: Option<Instant>,
    screen: String,
    moved: Option<Instant>,
    sent: String,
}

impl Watch {
    /// Looks at a sub once: what it came to (replied, asks, ended) and its key (the same outcome
    /// has the same key, so it is told once), or None while its turn goes on.
    pub(crate) fn step(&mut self, root: &str, p: &mux::Pane, target: &str) -> Option<(String, String)> {
        let (phase, screen) = phase(p);
        let sent = tag(&p.id, "sent");
        if sent != self.sent {
            // told something since: a new turn
            *self = Watch { sent: sent.clone(), ..Watch::default() };
        }
        let told = now() - sent.parse::<i64>().unwrap_or(0);
        if screen != self.screen || self.moved.is_none() {
            self.screen = screen.clone();
            self.moved = Some(Instant::now());
        }
        let detail = crate::detail_of(&p.agent, &screen);
        // a hook that says busy over a screen still for 30 s has missed the turn's end (codex refusing its model)
        let stuck = self.moved.is_some_and(|t| t.elapsed() > Duration::from_secs(30)) && !detail.working;
        let phase = if matches!(phase, Phase::Working(_)) && stuck { Phase::Resting } else { phase };
        let (name, agent) = (&p.name, &p.agent);
        self.doing.clear();
        self.question = None;
        if !matches!(phase, Phase::Asks(..)) {
            self.asked.clear();
        }
        let now_limited = matches!(phase, Phase::Limit(_)) && crate::acts::limited(p).is_some();
        let twice = std::mem::replace(&mut self.limited, now_limited) && now_limited;
        match &phase {
            Phase::Working(doing) => {
                (self.worked, self.resting, self.state, self.doing) = (true, None, "working", doing.clone());
                self.said = detail.said;
                None
            }
            Phase::Resting => {
                let rest = *self.resting.get_or_insert_with(Instant::now);
                // a task held while it asked (a folder to trust), its question since answered wherever it was:
                // it is given its task once it rests
                let pending = tag(&p.id, "pending");
                if !pending.is_empty() {
                    self.state = if tag(&p.id, "queued").is_empty() { "resting" } else { "queued" };
                    if rest.elapsed() >= Duration::from_secs(2) && p.can_send().is_ok() && !mux::starting(&p.id)
                        && let Err(e) = give_held(p, &pending) && maybe_sent(&e) {
                        return Some((format!("{}:unsure", tag(&p.id, "sent")), format!("{name} {agent} replied:\n(Mallee, not {name}: {e} Look there before you give it again: mallee sub read {target})")));
                    }
                    return None;
                }
                // done: seen at work and resting since, or told long enough ago that its turn has been and gone,
                // or, resting a moment, its conversation has its reply to what it was told
                let answered = || answered(root, p, sent.parse().unwrap_or(0));
                // (one that may not have its task is not done by the clock alone)
                let unsure = tag(&p.id, "reported") == format!("{sent}:unsure");
                // (claude's stream says its turn's end itself, hooks or not: nothing is waited for)
                let done = p.agent == "claude" && !unsure && crate::wired::rests(&p.id)
                    || rest.elapsed() >= Duration::from_secs(3) && (self.worked || told >= 15 && !unsure)
                    // (claude's hooks say its turn's end: no moment to wait; one read from its screen can pause between steps)
                    || (p.agent == "claude" || rest.elapsed() >= Duration::from_secs(1)) && answered().is_some_and(|w| {
                        (self.said, self.turn, self.commits) = w;
                        true
                    });
                // its reply read once it is done, and again while none is found (its transcript can come after its screen settles)
                if done && (self.state != "done" || self.said.trim().is_empty()) {
                    (self.said, self.turn, self.commits) = reply(root, p, &screen);
                }
                // the turn told already, before it was told more: looked for again, not told as new
                let old = done && told_before(&tag(&p.id, "reported"), &sent, &self.turn);
                if old { self.said.clear(); self.commits.clear(); }
                self.state = if done { "done" } else if self.state == "working" { "working" } else { "resting" };
                if done && self.said.trim().is_empty() && rest.elapsed() < Duration::from_secs(15) {
                    return None;
                }
                // no words found (its transcript not read yet, its screen bare): say where to look, not nothing
                let words = if self.said.trim().is_empty() { format!("(no words of its reply found: mallee sub read {target} shows its screen)") } else { report(&self.said, &self.commits, target) };
                done.then(|| (format!("{sent}:{}replied:{}", if old { "nothing new:" } else { "" }, self.turn), format!("{name} {agent} replied:\n{words}")))
            }
            Phase::Asks(a, request) => {
                // drawn at another width it is the same question
                let text = asks::squeezed(&a.text);
                let opts = format!("{text}|{}", a.options.join("|"));
                // (a request of a stream is whole as it comes: no screen to see twice)
                if self.asked != opts {
                    self.asked = opts;
                    if request.is_none() { return None; }
                }
                (self.state, self.said) = ("asks", a.text.clone());
                let custom = asks::own_key(a, &p.agent).is_some();
                self.question = Some(Question { asks: a.clone(), request: request.clone(), custom });
                let id = request.as_deref().or(a.prompt.as_deref()).unwrap_or(&text);
                Some((format!("{sent}:asks:{id}"), format!("{name} {agent} asks:\n{}", said_asks(target, p, a, request.as_deref()))))
            }
            Phase::Ended(why) => {
                self.state = "ended";
                Some(("ended".into(), format!("{name} {agent} ended: {why}{}", not_given(&p.id))))
            }
            // (told something this moment, the screen can still show the turn before's, and so can its file. One that
            // draws on, as if at work, is never still: two looks then)
            Phase::Limit(_) if self.moved.is_none_or(|t| t.elapsed() < Duration::from_secs(2)) && !twice => None,
            Phase::Limit(says) => {
                // on its pane, as claude's hook says it: every queue asks there. (without hooks nothing would take it off again)
                if tag(&p.id, "state") == "busy" { mux::tag(&p.id, "state", "failed"); }
                if !sent.is_empty() && p.factory.is_empty() { mux::tag(&p.id, "limit_hold", &sent); }
                (self.state, self.said) = ("ended", says.clone());
                let hint = if p.factory.is_empty() { recovery::waiting(p) } else { String::new() };
                Some((format!("{sent}:limit"), format!("{name} {agent} ended: {says}{hint}")))
            }
        }
    }
}

/// A tab: the main agent (first), or one of its subs and where it is.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Tab {
    pub pane: String,
    pub pid: u32,
    pub agent: String,
    pub name: String,
    /// Direct children, shown under this sub. Only their parent receives their reports.
    pub children: Vec<String>,
    pub task: String,
    /// "" for the main agent; else queued, working, resting, done, asks, ended
    pub state: &'static str,
    pub doing: String,
    pub said: String,
    /// what it asks now, as `answer_shown` takes it back
    pub question: Option<Question>,
    /// its model, where one was named
    pub model: String,
    /// where it works when not in your folder: @machine, or the branch of its worktree
    pub place: String,
    /// the sub whose work it was handed last (mallee sub pass), "" for none
    pub from: String,
    /// the main agent's: its conversation's thread; a sub's: the thread it was forked from; "" for none
    pub thread: String,
}

impl Tab {
    /// That it ended at its limit, and until when: in words.
    pub fn limit(&self) -> Option<&str> { (self.state == "ended" && (self.said.starts_with(LIMIT) || self.said.starts_with(AT_LIMIT) || self.said == crate::acts::OVER)).then_some(&self.said) }
}

/// Follows the subs of the agent mallee shows (its pane from `shown()`; the main agent's, while a sub
/// of it is shown), hands on what each comes to that nothing has reported yet (`on(sub's pane, key,
/// words)`), and the tabs: the main agent, then its subs (`tabs(…)`, none while it has no subs).
pub fn watch(root: String, shown: impl Fn() -> String, on: impl Fn(String, String, String), tabs: impl Fn(Vec<Tab>, Vec<crate::board::Task>)) {
    let mut watches: std::collections::HashMap<String, Watch> = Default::default();
    let board = crate::board::file(&root);
    loop {
        let cur = shown();
        let main = match tag(&cur, "parent") {
            // (a sub that ended took its label along: it is no main agent of its own subs for that)
            p if p.is_empty() => if !cur.is_empty() && mux::alive(&cur) { cur.clone() } else { String::new() },
            p => p,
        };
        // every session's: a sub started in another repository (the koala agent's are) is this one's too
        let mut tasks = crate::board::read(&board);
        let panes = if main.is_empty() && tasks.is_empty() { vec![] } else { mux::all_panes() };
        // the sub in front ended since it was asked whose it is: the others alone would be told, and no way back from it
        if !main.is_empty() && main != cur && !panes.iter().any(|p| p.id == cur) {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        }
        let here = crate::tmux::session(&root);
        let subs: Vec<&mux::Pane> = panes.iter().filter(|p| !main.is_empty() && p.parent == main).collect();
        watches.retain(|id, _| subs.iter().any(|p| p.id == *id));
        let mut list = Vec::new();
        for p in &subs {
            let w = watches.entry(p.id.clone()).or_default();
            // Delayed command hints must follow this pane even if its name is reused.
            let id = id_of(&p.id);
            // (one of two after a switch that was cut off was told nothing: its last words are the old one's. Asked of the switch:
            // the label alone can outlast it)
            if let Some((key, words)) = w.step(&root, p, &id)
                && tag(&p.id, "reported") != key && crate::switching::made_for(&p.id).is_ok_and(|of| of.is_none())
            {
                on(p.id.clone(), key, format!("[{id}] {words}"));
            }
            let place = match (&p.machine, &p.branch) {
                (m, _) if !m.is_empty() => format!("@{m}"),
                (_, b) if p.session != here => folder_of(p).rsplit('/').next().unwrap_or("").to_string() + if b.is_empty() { "" } else { ":" } + b,
                (_, b) => b.clone(),
            };
            let from = p.from.clone();
            let from = if from.is_empty() { from } else if let Some(q) = panes.iter().find(|q| id_of(&q.id) == from) {
                q.name.clone()
            } else {
                let last = tag(&p.id, "from_name");
                if last.is_empty() { from } else { last }
            };
            list.push(Tab {
                pane: p.id.clone(), pid: p.pid, agent: p.agent.clone(), name: p.name.clone(), task: p.task.clone(),
                children: panes.iter().filter(|q| q.parent == p.id).map(|q| q.name.clone()).collect(),
                state: w.state, doing: w.doing.clone(), said: w.said.clone(), question: w.question.clone(), model: tag(&p.id, "model"),
                place, from, thread: tag(&p.id, "forked"),
            });
        }
        if !list.is_empty() {
            let parent = panes.iter().find(|p| p.id == main);
            let agent = parent.map(|p| p.agent.clone()).unwrap_or_default();
            let name = parent.map_or("shell", mux::Pane::actor).to_string();
            let model = tag(&main, "model");
            let thread = parent.map(|p| if p.agent_session.is_empty() { &p.conv } else { &p.agent_session }).cloned().unwrap_or_default();
            list.insert(0, Tab {
                pane: main, pid: parent.map_or(0, |p| p.pid), name, agent, task: String::new(), children: Vec::new(), state: "",
                doing: String::new(), said: String::new(), question: None, model, place: String::new(), from: String::new(), thread,
            });
        }
        // A task can belong to a sibling or grandchild outside the visible tabs.
        for t in &mut tasks { t.name = t.who(&panes); }
        tabs(list, tasks);
        std::thread::sleep(Duration::from_secs(2));
    }
}


/// A queued question can be answered, withdrawn or replaced while the lead works.
pub(crate) fn question_update(pane: &str, key: &str) -> Option<&'static str> {
    let (_, id) = key.split_once(":asks:")?;
    let stream = tag(pane, "stream");
    let current = if stream.is_empty() {
        asking(pane, &tag(pane, "agent"), &mux::capture(pane)).map(|a| a.prompt.unwrap_or_else(|| asks::squeezed(&a.text)))
    } else {
        stream_question(&stream).and_then(|q| q.request)
    };
    if current.as_deref() == Some(id) { return None; }
    Some(match tag(pane, "answered_by").split_once(' ') {
        Some(("manager", at)) if !id.is_empty() && at == id => "the manager answered its question",
        Some(("person", at)) if !id.is_empty() && at == id => "the person answered its question",
        _ => "the question is no longer visible",
    })
}

pub fn reported(pane: &str) -> String {
    tag(pane, "reported")
}

/// A task with the thread it goes on from before it. A picture that was named in that thread has only its name here: by its path
/// the whole thread would go on the agent's command line (`given`), or the old picture with the task.
fn carried_on(thread: &str, task: &str) -> String {
    let told: String = thread.split_inclusive(char::is_whitespace).map(|w| if tmux::names_image(w, false) { w.rsplit('/').next().unwrap_or(w) } else { w }).collect();
    format!("{told}\n\nYour task now: {task}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_task_words_keep_the_short_match_key_and_one_display_line() {
        let key = format!("{}\tcal", "é".repeat(76));
        assert_eq!(task_labels(&key), (key.clone(), String::new()));
        let (head, title) = task_labels(&format!("{key}culate the receipt\nDo not show this line"));
        assert_eq!(head, key);
        assert_eq!(title, format!("{} calculate the receipt", "é".repeat(76)));
        assert_eq!(task_labels(&"梨".repeat(201)).1, format!("{}…", "梨".repeat(200)));
    }

    #[test]
    fn reusing_a_helper_replaces_the_title_even_with_the_same_task_prefix() {
        let (id, dir) = crate::wired::fresh().unwrap();
        crate::wired::open(&id, &[]).unwrap();
        let key = "Pear ".repeat(16);
        let mut p = mux::Pane { id, ..Default::default() };
        for ending in ["total", "discount", ""] {
            let task = format!("{key}{ending}");
            retask(&p, &task);
            assert_eq!(tag(&p.id, "task"), key);
            p.task_title = tag(&p.id, "task_title");
            assert_eq!(p.task_title, if ending.is_empty() { String::new() } else { task });
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn short_report_keeps_blockers_and_bounds_a_long_line() {
        let said = format!("Partial result\nworking\nBlocked on approval\nTests failed\n{}\n\nA\nB\nC\nD", "ø".repeat(900));
        let brief = super::report(&said, &["123abcd".into()], "s42");
        assert_eq!(brief, "Partial result\nBlocked on approval\nTests failed\nA\nB\nC\nD\nFull reply: mallee sub read s42\nCommits: 123abcd");
        assert!(super::report(&"ø".repeat(900), &[], "s42").chars().count() < 250);
        assert_eq!(super::report("Done", &[], "one"), "Done");
    }

    #[test]
    fn only_commits_in_the_latest_helper_task_are_reported() {
        use crate::readers::{Conversation, Turn};
        let c = Conversation::default();
        let ask = Turn { kind: "asked".into(), ..Default::default() };
        let commit = |hash: &str| Turn { kind: "commit".into(), hash: hash.into(), ..Default::default() };
        let said = Turn { kind: "said".into(), text: "Saw unrelated abc1234 in git log".into(), ..Default::default() };
        let turns = [ask.clone(), commit("1111111"), ask, commit("2222222"), commit("2222222"), said];
        assert_eq!(super::last_said(&c, &turns).unwrap().2, ["2222222"]);
        assert!(super::last_said(&c, &turns[3..]).unwrap().2.is_empty());
    }

    #[test]
    fn helper_week_begins_at_local_monday_even_when_clocks_change() {
        let utc = |s| crate::readers::seconds(s).unwrap();
        let offset = |t| if t < utc("2026-03-08T07:00:00Z") { -5 * 3600 } else { -4 * 3600 };
        assert_eq!(super::monday(utc("2026-03-09T03:59:59Z"), offset), ("2026-03-02".into(), utc("2026-03-02T05:00:00Z")));
        assert_eq!(super::monday(utc("2026-03-09T04:00:00Z"), offset), ("2026-03-09".into(), utc("2026-03-09T04:00:00Z")));
    }

    #[test]
    fn one_with_no_terminal_asks_at_the_first_look() {
        let (id, dir) = crate::wired::fresh().unwrap();
        let asked = serde_json::json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "ls"}}});
        std::fs::write(dir.join("out.jsonl"), format!("{asked}\n")).unwrap();
        std::fs::write(dir.join("in.jsonl"), "").unwrap();
        let held = std::fs::File::create(dir.join("held")).unwrap();
        held.lock().unwrap();
        crate::wired::open(&id, &[("mallee_agent", "claude"), ("mallee_name", "till"), ("mallee_stream", &dir.to_string_lossy())]).unwrap();
        let p = crate::mux::Pane { id: id.clone(), agent: "claude".into(), name: "till".into(), ..Default::default() };
        let mut watch = super::Watch::default();
        let (key, _) = watch.step("/shop", &p, "till").unwrap();
        assert_eq!(watch.state, "asks");
        assert_eq!(super::question_update(&id, &key), None);
        let mut stale = watch.question.unwrap().asks;
        stale.prompt = Some("wrong-request".into());
        assert!(super::answer_wired(&id, &stale, crate::asks::Reply::Choices(vec![1])).is_err());
        assert!(crate::mux::tagged(&id, "answered_by").is_empty());
        std::fs::write(dir.join("out.jsonl"), "").unwrap();
        assert_eq!(super::question_update(&id, &key), Some("the question is no longer visible"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_thread_goes_back_to_its_protocol_in_the_mode_it_is_in() {
        let keep = |agent, said, started| super::mode_to_keep(agent, said, started).ok();
        let is = |m: &str| Some(m.to_string());
        // opencode says Build whether it asks or not: the mode it was started in. Its Plan stays
        assert_eq!([keep("opencode", Some("build"), "ask"), keep("opencode", Some("build"), ""), keep("opencode", Some("plan"), "ask")], [is("ask"), is(""), is("plan")]);
        assert_eq!([keep("grok", Some("default"), "auto"), keep("grok", Some("plan"), ""), keep("grok", Some("auto-review"), "ask"), keep("claude", Some("manual"), "auto")], [is("ask"), is("plan"), is("auto"), is("ask")]);
        // grok's and opencode's screens say their mode when they can be read: nothing said, the person's switch could be lost
        assert_eq!([keep("grok", None, "ask"), keep("grok", None, ""), keep("opencode", None, "ask"), keep("claude", None, "auto"), keep("grok", Some("always-approve"), "")], [None, None, None, None, None]);
        assert_eq!(keep("claude", None, "ask"), is("ask"));
    }

    use super::*;

    #[test]
    fn a_picture_named_in_an_earlier_thread_puts_none_of_it_on_a_command_line() {
        let thread = "PERSON: like /shop/mug band.png and\n/shop/pictures/mug.PNG\nAGENT: Done: src/mug.rs, /shop/texts.csv\n";
        let words = carried_on(thread, "Paint the shelf");
        assert!(!tmux::names_image(&words, false), "{words}");
        assert_eq!(words, "PERSON: like /shop/mug band.png and\nmug.PNG\nAGENT: Done: src/mug.rs, /shop/texts.csv\n\n\nYour task now: Paint the shelf");
        assert!(tmux::names_image(&carried_on(thread, "Paint it like /shop/shelf.png"), false), "one that the task names still counts");
    }

    #[test]
    fn a_task_left_behind_by_its_answer_says_that_the_answer_went() {
        let says = |taken, e: &str| after_answer(taken, ANSWER_WENT, "Its task was not sent yet.", e.into());
        let up = "claude isn't at its prompt yet. Nothing was sent. docs is given it once it can be.";
        assert_eq!(says(true, up), "Your answer went. Its task was not sent yet. claude isn't at its prompt yet. docs is given it once it can be.");
        assert_eq!(says(false, up), "claude isn't at its prompt yet. Its task was not sent yet. docs is given it once it can be.", "nobody saw it taken");
        assert_eq!(says(true, "Its task stands in its box, not sent yet."), "Your answer went. Its task stands in its box, not sent yet.");
        let maybe = format!("docs doesn't show that it took its task. It {} there.", crate::remote::machine::MAYBE_SENT);
        assert_eq!(says(true, &maybe), maybe);
    }

    #[test]
    fn a_passive_status_rejects_stale_hooks_and_observes_background_questions() {
        let mut pane = mux::Pane { alive: Some(false), state: "busy".into(), agent: "codex".into(), ..Default::default() };
        assert_eq!(state(&pane), State::Failed);
        pane.alive = Some(true);
        assert_eq!(state(&pane), State::Working);
        pane.state.clear();
        assert_eq!(screen_state(&pane, "", "⇧← to answer", &Default::default()), State::Waiting);
        // allowed at its box, it works, and no hook says so
        let works = "• Working (12s • esc to interrupt)\n───\n›";
        assert_eq!(screen_state(&pane, "asks", works, &Default::default()), State::Working);
        assert_eq!(screen_state(&pane, "asks", "›", &Default::default()), State::Waiting);
        // stopped, and no hook says so
        let stopped = "› run\n■ Conversation interrupted - tell the model what to do differently.\n›";
        for hook in ["asks", "busy"] { assert_eq!(screen_state(&pane, hook, stopped, &Default::default()), State::Idle); }
        pane.title = "⠇ running".into();
        assert_eq!(screen_state(&pane, "", "", &Default::default()), State::Working);
    }

    #[test]
    fn opencodes_page_for_a_reason_is_not_a_stopped_turn() {
        let page = "  ┃  △ Reject permission\n  ┃\n  ┃  Tell OpenCode what to do differently\n";
        assert!(wants_reason("opencode", page) && !wants_reason("codex", page) && !wants_reason("opencode", "Reject permission"));
    }

    #[test]
    fn only_a_no_can_be_said_to_an_approval_unread() {
        let grants = |text: &str, options: &[&str]| {
            let a = Asks { text: text.into(), options: options.iter().map(|o| o.to_string()).collect(), ..Default::default() };
            (1..=options.len() as u64).map(|n| grants(&a, n)).collect::<Vec<_>>()
        };
        assert_eq!(grants("Do you want to proceed?", &["Yes", "Yes, and don't ask again", "No, and tell Claude what to do"]), [true, true, false]);
        assert_eq!(grants("Would you like to run it?\n\n$ ls", &["Yes, just this once", "No, continue without running it"]), [true, false]);
        assert_eq!(grants("Allow rm -rf out?", &["Allow once", "Always allow", "Reject"]), [true, true, false]);
        assert_eq!(grants("Can I proceed?", &["Trust and continue", "Back to menu"]), [true, true], "only what is plainly a no");
        assert_eq!(grants("Allow it?", &["No sandbox", "No-verify push", "Don't ask again", "No (esc)", "Cancel"]), [true, true, true, false, false]);
        assert_eq!(grants("Which suite?", &["Unit", "None"]), [true, true], "whatever it asks");
        assert!(!super::grants(&Asks::default(), 1));
    }

    #[test]
    fn only_an_agents_own_subs_are_under_it() {
        let pane = |id: &str, parent: &str| mux::Pane { id: id.into(), parent: parent.into(), ..Default::default() };
        let panes = [pane("%1", ""), pane("%2", "%1"), pane("%3", "%2"), pane("%4", ""), pane("%5", "%4"), pane("%6", "%1"), pane("%7", "%7")];
        let ids = |of| under(&panes, of).iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids("%1"), ["%2", "%6", "%3"]);
        assert_eq!(ids("%4"), ["%5"]);
        assert!(ids("%3").is_empty());
        assert!(ids("%7").is_empty());
        // what was shown is what is stopped: a sub come or gone since, or another in its pane, is a change
        let known: Vec<_> = under(&panes, "%1").into_iter().cloned().collect();
        let now = under(&panes, "%1");
        assert!(same_panes(&now, &known));
        assert!(!same_panes(&now[1..], &known) && !same_panes(&now, &known[1..]));
        let mut other = known.clone();
        other[0].pid = 9;
        assert!(!same_panes(&now, &other));
    }

    #[test]
    fn only_a_shown_permission_mode_allows_reuse() {
        let claude = |line: &str| format!("⏺ manual mode on\n────\n❯ \n────\n  {line}");
        assert_eq!(shown_mode("claude", &claude("? for shortcuts")), None);
        assert_eq!(shown_mode("claude", &claude("⏸ manual mode on")), Some("ask"));
        assert_eq!(shown_mode("claude", &claude("⏵⏵ accept edits on")), Some("edits"));
        assert_eq!(shown_mode("claude", &claude("⏵⏵ auto mode on")), Some("auto"));
        assert_eq!(shown_mode("claude", &claude("⏸ manual mode on\n  ⏵⏵ auto mode on")), None);
        let grok = |line: &str| format!("╭────╮\n│ ❯  │\n╰── Grok 1{line} ─╯\nShift+Tab:mode");
        assert_eq!(shown_mode("grok", &grok("")), None);
        assert_eq!(shown_mode("grok", &grok(" · always-approve")), Some("auto"));
        for line in [" · ask", " · auto-review"] { assert_eq!(shown_mode("grok", &grok(line)), None); }
        for footer in ["? for shortcuts    auto · model", "? for shortcuts    auto ·\n     model · low", "? for shortcuts    model · low"] {
            assert_eq!(shown_mode("agy", &format!("────\n> \n────\n{footer}")), None, "{footer}");
        }
        for (agent, text) in [("agy", "model · low"), ("pi", "model • high"), ("opencode", "┃  Build · model"), ("codex", "› \nmodel")] {
            assert_eq!(shown_mode(agent, text), None, "{agent}");
        }
    }

    #[test]
    fn a_sub_started_again_asks_no_less_than_it_did() {
        let shows = |line: &str| format!("⏺ auto mode on is what I'd pick\n\n\n\n\n────\n❯ \n────\n  {line}\nPane is dead (status 255)");
        for (started, line, mode) in [
            ("auto", "⏵⏵ auto mode on (shift+tab to cycle)", "auto"), ("auto", "⏸ manual mode on", "ask"), ("auto", "? for shortcuts", "ask"),
            ("ask", "⏵⏵ auto mode on", "ask"), ("edits", "⏸ plan mode on", "plan"), ("", "⏵⏵ accept edits on", "edits"), ("", "", "ask"),
        ] {
            assert_eq!(mode_again(started, &shows(line)), mode, "{started} {line}");
        }
        // the same words said, in a table's end or in a draft, are not its line
        let rule = "─".repeat(40);
        for screen in [format!("{rule}\n❯ leave auto mode on for now?\n{rule}\n  ? for shortcuts\nPane is dead (status 255)"), format!("{rule}\n❯ \n{rule}\n  ? for shortcuts\n  auto mode on"), format!("⏺ It says\n{rule}\n  ⏵⏵ auto mode on"),
            format!("⏺ A table\n{rule}\n  a\n{rule}\n  ⏵⏵ auto mode on"), format!("{rule}\n❯ why is\n  ⏵⏵ auto mode on\n{rule}\n"), "  ⏵⏵ auto mode on (shift+tab to cycle)".into()] {
            assert_eq!((mode_again("auto", &screen), mode_again("", &screen)), ("ask", "ask"), "{screen}");
        }
        assert_eq!(mode_again("auto", &shows("-- INSERT -- ⏵⏵ auto mode on (shift+tab to cycle)")), "auto");
        assert_eq!((super::shows("❯ go on and ok", "ok"), super::shows("❯ check the\n  relay", "check the relay")), (0, 1));
    }

    #[test]
    fn a_message_box_alone_is_a_prompt_and_a_greeting_is_not() {
        let rule = "─".repeat(40);
        assert!(prompts("claude", &format!("❯ say ok\n● ok\n✻ Churned for 1s · done 1:32 AM\n{rule}\n❯ \n{rule}\n  -- INSERT --\n")));
        assert!(prompts("claude", &format!("{rule}\n❯ \n{rule}\n")) && prompts("claude", "❯ \n  ? for shortcuts"));
        for screen in ["", "Welcome to box\n$ ", "Press Enter to continue", "me@box's password: ", &format!("{rule}\nWelcome to box\n{rule}\n$ ")] {
            assert!(!prompts("claude", screen), "{screen}");
        }
    }

    #[test]
    fn a_greeting_between_two_rules_is_not_pis_prompt() {
        let rule = "─".repeat(40);
        let pi = |box_: &str, foot: &str| format!("Welcome to box\n{rule}\n{box_}\n{rule}\n{foot}\n");
        for foot in ["~/src/shop (main)\n↑12k ↓3k $0.120 45.2%/200k (auto)      gpt-6 • high", "~/shop\n?/1.0M (auto)   llama", "~/shop\n0.0%/128k   no-model\nplan: on"] {
            assert!(prompts_there("pi", &pi("", foot)) && prompts_there("pi", &pi("a draft", foot)), "{foot}");
        }
        for foot in ["", "$ ", "Last login: 12/22 on ttys001", "Disk: 40% of /home", "Fork this session into current directory? [y/N] "] {
            assert!(!prompts_there("pi", &pi("Be kind to this machine", foot)), "{foot}");
        }
        assert!(!prompts_there("pi", "0.0%/128k   no-model\n"));
        let opencode = |model: &str| format!("  ┃\n  ┃\n  ┃  Build · {model}\n  ╹▀▀▀▀▀▀▀▀\n  ~/shop:main\n");
        assert!(prompts_there("opencode", &opencode("Kimi")) && !prompts_there("opencode", &opencode("No provider selected")), "its models are not there yet");
        assert!(!prompts_there("codex", "Be kind to this machine\n\n» "), "a shell's own sign, as codex's is at effort \"ultra\"");
        assert!(prompts_there("codex", &pi("› Ask Codex to do anything", "gpt-6 · ~/shop")) && !prompts_there("codex", &pi("Be kind to this machine", "$ ")));
    }

    #[test]
    fn a_codex_on_another_machine_stays_ended_until_that_was_tried() {
        let p = |agent: &str| mux::Pane { id: "%0".into(), agent: agent.into(), parent: "%1".into(), ssh: "box".into(), machine: "box".into(), worktree: "/w".into(), own: session_id().unwrap(), ..Default::default() };
        assert!(can_go_on(&p("claude")) && can_go_on(&p("pi")) && !can_go_on(&p("codex")));
        let why = again(&p("codex"), "go on", || panic!("typed")).unwrap_err();
        assert!(why.contains("cannot reconnect") && why.contains("Nothing was sent") && !maybe_sent(&why), "{why}");
        let argv = interactive_argv(vec!["codex".into()], None, "box", "/w", &session_id().unwrap());
        assert!(!argv.concat().contains("terminal_title"));
    }

    #[test]
    fn only_a_sessions_own_id_goes_into_a_command() {
        let p = |own: &str| mux::Pane { parent: "%1".into(), ssh: "box".into(), worktree: "/w".into(), own: own.into(), ..Default::default() };
        let id = session_id().unwrap();
        assert!(is_session(&id) && can_go_on(&p(&id)));
        for own in ["", "x\"; touch /tmp/a; \"", &id[1..], &id.replace('-', "a"), &"-".repeat(36), &format!("{}$(a)", &id[..32]), &id.replacen('-', "é", 1)] {
            assert!(!can_go_on(&p(own)), "{own}");
        }
    }

    #[test]
    fn a_codex_or_pi_on_another_machine_says_its_own_session() {
        let id = "01a291a1-72c3-77f2-afca-e0f880ee42d8";
        assert_eq!(titled("⠇ 01a291a1-72c3-77f2-afca-e0f88... | Fix it | shop"), Some(&id[..29]));
        assert_eq!(titled("[ ! ] Action Required | 01a291a1-72c3-77f2-afca-e0f88..."), Some(&id[..29]));
        for title in ["", "shop", "a long name that was cut to its...", "01a291a1-72c3-77f2-afca-$(a);..."] { assert_eq!(titled(title), None, "{title}"); }

        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let sh = |line: &str| {
            let out = std::process::Command::new("sh").args(["-c", line]).env("HOME", home).env("SHELL", "/bin/sh").env_remove("CODEX_HOME").output().unwrap();
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        let own = session_id().unwrap();
        let notes = home.join(".cache/mallee");
        // pi is given the extension that notes its session, before its other words
        let pi = home.join("pi");
        std::fs::write(&pi, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
        std::process::Command::new("chmod").arg("+x").arg(&pi).status().unwrap();
        // (a login shell sets its own PATH first)
        std::fs::write(home.join(".profile"), "PATH=\"$HOME:$PATH\"\n").unwrap();
        let bare = interactive_argv(vec!["pi".into(), "--model".into(), "a b".into()], Some("say hi"), "host", home.to_str().unwrap(), &own);
        let said = sh(&bare[4]);
        let ts = notes.join(format!("own-{own}.ts"));
        assert_eq!(said, format!("-e\n{}\n--model\na b\n--\nsay hi", ts.display()));
        let text = std::fs::read_to_string(ts).unwrap();
        for word in [format!("own-{own}\"").as_str(), "session_start", "session_switch", "session_fork", "agent_start", "getSessionId()"] { assert!(text.contains(word), "{word}: {text}"); }

        // its process is long gone, and is no other's by now
        std::fs::write(notes.join(format!("own-{own}.pid")), "999999 long ago\n").unwrap();
        let p = |agent: &str| mux::Pane { agent: agent.into(), own: own.clone(), ..Default::default() };
        assert_eq!(sh(&last_line(&p("pi"), "")), "mallee-own none");
        std::fs::write(notes.join(format!("own-{own}")), id).unwrap();
        assert_eq!(sh(&last_line(&p("pi"), "")), format!("mallee-own {id}"));

        // codex: the one session that begins so; not a subagent's, and none where two do
        let day = home.join(".codex/sessions/2026/12/19");
        std::fs::create_dir_all(&day).unwrap();
        let rollout = |id: &str, parent: &str| std::fs::write(day.join(format!("rollout-2026-12-19T23-06-46-{id}.jsonl")), format!("{{\"type\":\"session_meta\",\"payload\":{{{parent}\"id\":\"{id}\"}}}}\n")).unwrap();
        let last = || sh(&last_line(&p("codex"), &id[..29]));
        rollout("01a28f8b-e30e-76a2-a7b9-4fc9a2e9cfd2", "");
        assert_eq!(last(), "mallee-own none", "never the last one there");
        rollout(id, "\"parent_thread_id\":\"01a28f8b-e30e-76a2-a7b9-4fc9a2e9cfd2\",");
        assert_eq!(last(), "mallee-own none");
        rollout(id, "");
        assert_eq!(last(), format!("mallee-own {id}"));
        rollout(&format!("{}0000000", &id[..29]), "");
        assert_eq!(last(), "mallee-own none");
    }

    /// A helper is started again on what was seen last: on its mark, till a later main reply names another model.
    #[test]
    fn a_helper_is_started_again_on_the_model_seen_last() {
        let id = "01a291a1-72c3-77f2-afca-e0f880ee42d8";
        let tmp = tempfile::tempdir().unwrap();
        let on = |agent: &str, folder: &str, name: &str, lines: &[&str]| {
            let dir = tmp.path().join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(name), lines.join("\n") + "\n").unwrap();
            let p = mux::Pane { agent: agent.into(), ..Default::default() };
            let out = std::process::Command::new("sh").args(["-c", &model_line(&p, id)]).env("HOME", tmp.path())
                .env_remove("CODEX_HOME").env_remove("CLAUDE_CONFIG_DIR").env_remove("PI_CODING_AGENT_DIR").output().unwrap();
            let said = String::from_utf8(out.stdout).unwrap();
            let now = said.trim().strip_prefix("mallee-own ").unwrap().split(' ').next().unwrap().parse().unwrap();
            replied_on(agent, said.trim().strip_prefix("mallee-own ").unwrap(), now)
        };
        // typed by the person, or refused with no question: its reply says it. A side task's line after that doesn't count,
        // nor what claude writes itself
        let claude = on("claude", ".claude/projects/-shop", &format!("{id}.jsonl"), &[
            r#"{"type":"assistant","timestamp":"1970-01-01T00:01:00.000Z","message":{"model":"claude-opus-5-6"}}"#,
            r#"{"type":"assistant","timestamp":"1970-01-01T00:02:00.000Z","message":{"model":"claude-sonnet-5-6"}}"#,
            r#"{"type":"assistant","isSidechain":true,"timestamp":"1970-01-01T00:03:00.000Z","message":{"model":"claude-haiku-5-5"}}"#,
            r#"{"type":"assistant","timestamp":"1970-01-01T00:04:00.000Z","message":{"model":"<synthetic>"}}"#,
        ]);
        assert_eq!(claude, Some(("claude-sonnet-5-6".into(), 120)));
        let codex = on("codex", ".codex/sessions/2026/12/19", &format!("rollout-2026-12-19T23-06-46-{id}.jsonl"), &[
            r#"{"timestamp":"1970-01-01T00:01:00.000Z","type":"turn_context","payload":{"model":"gpt-6-luna"}}"#,
        ]);
        assert_eq!(codex, Some(("gpt-6-luna".into(), 60)));
        let pi = on("pi", ".pi/agent/sessions/--shop--", &format!("2026-12-19_{id}.jsonl"), &[
            r#"{"type":"message","timestamp":"1970-01-01T00:01:00.000Z","message":{"role":"assistant","provider":"local","model":"fast"}}"#,
        ]);
        assert_eq!(pi, Some(("local/fast".into(), 60)));
        // the other computer's clock is an hour fast
        assert_eq!(replied_on("codex", r#"3660 {"timestamp":"1970-01-01T01:00:50.000Z","payload":{"model":"x"}}"#, 60), Some(("x".into(), 50)));
        // an answer that takes long makes no reply newer than the mark
        let now = crate::session::now();
        let p = mux::Pane { agent: "codex".into(), model: "gpt-6-luna".into(), model_at: now - 10, ..Default::default() };
        let asked = |ago: i64| later_model(&p, || {
            let there = crate::session::now();
            std::thread::sleep(Duration::from_secs(3));
            Some(format!(r#"{there} {{"timestamp":"{}","payload":{{"model":"gpt-6-astra"}}}}"#, crate::readers::rfc3339(now - ago)))
        });
        assert_eq!((asked(11), asked(1)), (None, Some("gpt-6-astra".into())));
        // the family that was chosen, with its window, stays as it was chosen
        assert!(same_model("claude", "opus[1m]", "claude-opus-5-6") && same_model("claude", "opusplan", "claude-sonnet-5-6") && same_model("pi", "fast", "local/fast"));
        assert!(!same_model("claude", "opus", "claude-sonnet-5-6") && !same_model("codex", "gpt-6", "gpt-6-luna"));
    }

    #[test]
    fn a_hookless_sub_uses_an_unclaimed_thread_in_its_checkout() {
        let mut subs = [
            mux::Pane { agent_session: "claimed".into(), ..Default::default() },
            mux::Pane { agent: "pi".into(), cwd: "/app".into(), worktree: "/app.fix/".into(), task: "Check".into(), ..Default::default() },
        ];
        let thread = |id: &str, cwd: &str| readers::Conversation {
            id: id.into(), agent: "pi", cwd: cwd.into(), asked: "Check this".into(), ..Default::default()
        };
        place_sessions_with(&mut subs, &[thread("wrong", "/app"), thread("claimed", "/app.fix"), thread("right", "/app.fix")]);
        assert_eq!(subs[1].agent_session, "right");
        // opencode's window says it has none, after /new: not the one it left, by its task
        let mut left = [mux::Pane { agent: "opencode".into(), ..subs[1].clone() }];
        left[0].agent_session.clear();
        place_sessions_with(&mut left, &[readers::Conversation { agent: "opencode", ..thread("left", "/app.fix") }]);
        assert_eq!(left[0].agent_session, "");
    }

    #[test]
    fn remote_task_is_one_literal_agent_argument() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path().join("agent's worktree");
        std::fs::create_dir(&cwd).unwrap();
        let task = "keep `printf tick` $(printf dollar) 'single' \"double\"; : < /dev/null > /dev/null\n:";
        let agent = ["sh", "-c", r#"printf '%s\0' "$@" > received"#, "agent", "--model", "a b"];
        let ssh = interactive_argv(agent.map(String::from).into(), Some(task), "host", cwd.to_str().unwrap(), "");
        // ssh joins all words after the host and -- into one command for the remote shell.
        let out = std::process::Command::new("sh").args(["-c", &ssh[4..].join(" ")])
            .env("SHELL", "/bin/sh").env("HOME", tmp.path()).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(std::fs::read_to_string(cwd.join("received")).unwrap(), format!("--model\0a b\0--\0{task}\0"));
    }

    #[test]
    fn indistinguishable_questions_are_read_only_without_a_prompt_token() {
        let q = Question { asks: Asks::default(), request: None, custom: false };
        assert!(!q.verified() && !q.same(&q));
        let mut copy = q.clone();
        copy.asks.prompt = Some("one".into());
        assert!(copy.same(&copy) && !q.same(&copy));
        let mut next = copy.clone();
        next.asks.prompt = Some("two".into());
        assert!(!copy.same(&next));
    }

    fn stream_card(dir: &std::path::Path, tool: &str, input: serde_json::Value) -> Question {
        let request = serde_json::json!({"type":"control_request", "request_id":"r1", "request":{
            "subtype":"can_use_tool", "tool_name":tool, "input":input}});
        std::fs::write(dir.join("out.jsonl"), request.to_string()).unwrap();
        stream_question(dir.to_str().unwrap()).unwrap()
    }

    fn stream_reply(dir: &std::path::Path) -> serde_json::Value {
        let sent: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("in.jsonl")).unwrap()).unwrap();
        assert_eq!(sent["response"]["request_id"], "r1");
        sent["response"]["response"].clone()
    }

    fn only_no(tool: &str, input: serde_json::Value) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let q = stream_card(dir, tool, input);
        assert!(answer_stream(dir, "r1", &q.asks, asks::Reply::Words("Yes".into())).is_err());
        answer_stream(dir, "r1", &q.asks, asks::Reply::Choices(vec![1])).unwrap();
        assert_eq!(stream_reply(dir)["behavior"], "deny");
        assert_eq!(q.asks.options, ["No"]);
        assert!(!q.custom);
        assert_eq!(describe(&q.asks, "claude", q.request.as_deref())["custom"], false);
        assert!(crate::headless::pending(dir).is_none());
    }

    #[test]
    fn stream_card_needs_separate_answers() {
        only_no("AskUserQuestion", serde_json::json!({"questions":[
            {"header":"First", "question":"Which?", "options":[{"label":"Red"},{"label":"Blue"}]},
            {"header":"Second", "question":"Which?", "options":[{"label":"One"},{"label":"Two"}]}
        ]}));
    }

    #[test]
    fn stream_card_names_one_field() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let field = |header, question| serde_json::json!({"header":header, "question":question, "options":[{"label":"Red"},{"label":"Blue"}]});
        let first = stream_card(dir, "AskUserQuestion", serde_json::json!({"questions":[field("First", "Choose AB"), field("Second", "Choose A\nB")]}));
        let id = |q: &Question| asks::shown_id("pane", "claude", &q.asks, q.request.as_deref()).unwrap();
        answer_stream(dir, "r1", &first.asks, asks::Reply::Choices(vec![1])).unwrap();
        let next = stream_question(dir.to_str().unwrap()).unwrap();
        assert_eq!((first.asks.tab, next.asks.tab), (0, 1));
        assert_ne!(id(&first), id(&next));
        assert_ne!(id(&first), id(&Question { asks: Asks { tab: 1, ..first.asks.clone() }, ..first.clone() }));
        assert!(!first.same(&next));
        assert!(answer_stream(dir, "r1", &first.asks, asks::Reply::Choices(vec![1])).is_err());
        answer_stream(dir, "r1", &next.asks, asks::Reply::Choices(vec![2])).unwrap();
        assert_eq!(stream_reply(dir)["updatedInput"]["answers"], serde_json::json!({"Choose AB":"Red","Choose A\nB":"Blue"}));
    }

    #[test]
    fn stream_card_names_the_input() {
        let dir = tempfile::tempdir().unwrap();
        let card = |input| stream_card(dir.path(), "publish", input).asks;
        let include = card(serde_json::json!({"include":"docs"}));
        let exclude = card(serde_json::json!({"exclude":"docs"}));
        assert_ne!(include.text, exclude.text);
        assert!(include.text.contains("include") && exclude.text.contains("exclude") && exclude.text.contains("docs"));
        assert!(answer_stream(dir.path(), "r1", &include, asks::Reply::Choices(vec![1])).is_err());
        answer_stream(dir.path(), "r1", &exclude, asks::Reply::Choices(vec![1])).unwrap();
        assert_eq!(stream_reply(dir.path())["updatedInput"], serde_json::json!({"exclude":"docs"}));
    }

    #[test]
    fn stream_card_needs_a_reviewed_plan() {
        only_no("ExitPlanMode", serde_json::json!({}));
        only_no("ExitPlanMode", serde_json::json!({"plan":"Dig"}));
    }

    #[test]
    fn stream_answer_keeps_typed_words_distinct_from_an_escaped_label() {
        use mallee_driver::wire;
        use serde_json::json;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("wire"), "codex").unwrap();
        wire::write(&mut wire::lock(dir).unwrap(), &json!({"id":"open-1","method":"thread/start"})).unwrap();
        let held = std::fs::File::create(dir.join("held")).unwrap();
        held.lock().unwrap();
        let mut out = std::fs::File::create(dir.join("out.jsonl")).unwrap();
        wire::write(&mut out, &json!({"id":"open-1","result":{"thread":{"id":"t"}}})).unwrap();
        let field = |id: &str| json!({"id":id,"question":"Which?","isOther":true,"options":[{"label":"A\nB"}]});
        wire::write(&mut out, &json!({"id":9,"method":"item/tool/requestUserInput",
            "params":{"threadId":"t","questions":[field("a"),field("b")]}})).unwrap();
        let answer = |reply| {
            let q = wire::at(dir).pending(dir).unwrap();
            assert_eq!(q.asks.options, [r"A\nB"]);
            answer_stream(dir, &q.id, &q.asks, reply).unwrap();
        };
        answer(asks::Reply::Words(r"A\nB".into()));
        answer(asks::Reply::Choices(vec![1]));
        let got = wire::read(&dir.join("in.jsonl"), 0).0;
        assert_eq!(got[1]["result"]["answers"], json!({"a":{"answers":[r"A\nB"]},"b":{"answers":["A\nB"]}}));
    }

    #[test]
    fn fallback_history_records_the_selected_permission() {
        for (choice, option, yes) in [(2, "second", true), (3, "no", false)] {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path();
            let held = std::fs::File::create(dir.join("held")).unwrap();
            held.lock().unwrap();
            std::fs::write(dir.join("wire"), "acp").unwrap();
            std::fs::write(dir.join("session"), "s").unwrap();
            std::fs::write(dir.join("in.jsonl"), "{\"id\":1,\"method\":\"session/prompt\",\"params\":{\"sessionId\":\"s\"}}\n").unwrap();
            let ask = serde_json::json!({"method":"session/request_permission","id":9,"params":{
                "sessionId":"s","toolCall":{"toolCallId":"t","kind":"execute","title":"run","rawInput":{"command":"pwd"}},
                "options":[{"optionId":"first","kind":"allow_once","name":"Yes"},
                           {"optionId":"second","kind":"allow_once","name":"Allow once with log"},
                           {"optionId":"no","kind":"reject_once","name":"No"}]}});
            std::fs::write(dir.join("out.jsonl"), format!("{ask}\n")).unwrap();
            let q = wire_pending(&dir.to_string_lossy()).unwrap();
            answer_stream(dir, &q.id, &q.asks, asks::Reply::Choices(vec![choice])).unwrap();
            let sent = std::fs::read_to_string(dir.join("in.jsonl")).unwrap();
            let reply: serde_json::Value = serde_json::from_str(sent.lines().last().unwrap()).unwrap();
            assert_eq!(reply["result"]["outcome"]["optionId"], option);
            assert_eq!(crate::wired::notes(dir), [(0, "t".into(), Some(yes))]);
        }
    }

    #[test]
    fn stream_answer_keeps_written_numbers_separate_from_choices() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let ask = serde_json::json!({"type":"control_request", "request_id":"r1", "request":{
            "subtype":"can_use_tool", "tool_name":"AskUserQuestion", "input":{"questions":[
                {"question":"Which?", "multiSelect":true, "options":[{"label":"Here"},{"label":"There"}]},
                {"question":"How many?", "options":[{"label":"One"},{"label":"Two"}]}
            ]}}});
        std::fs::write(dir.join("out.jsonl"), ask.to_string()).unwrap();
        let pane = mux::Pane { alive: Some(true), state: "busy".into(), stream: dir.to_string_lossy().into_owned(), ..Default::default() };
        assert_eq!(state(&pane), State::Waiting);
        let next = || observe(&pane).1.unwrap();
        let original = next();
        assert!(original.custom && original.same(&next()));
        assert_eq!(original.request.as_deref(), Some("r1"));
        let first = original.asks.clone();
        assert!(answer_stream(dir, "old", &first, asks::Reply::Choices(vec![1])).is_err());
        answer_stream(dir, "r1", &first, asks::Reply::Choices(vec![1, 2])).unwrap();
        assert!(answer_stream(dir, "r1", &first, asks::Reply::Choices(vec![2])).is_err());
        assert!(!original.same(&next()));
        answer_stream(dir, "r1", &next().asks, asks::Reply::Words("2 more".into())).unwrap();
        let got: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("in.jsonl")).unwrap()).unwrap();
        assert_eq!(got["response"]["response"]["updatedInput"]["answers"], serde_json::json!({"Which?":"Here, There", "How many?":"2 more"}));
        assert!(crate::headless::pending(dir).is_none());
        assert_eq!(state(&pane), State::Working);
    }

    #[test]
    fn only_the_question_still_shown_is_answered() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let request = |id: &str| serde_json::json!({"type":"control_request", "request_id":id, "request":{
            "subtype":"can_use_tool", "tool_name":"AskUserQuestion", "input":{"questions":[
                {"question":"Which platform first?", "options":[{"label":"iOS"},{"label":"Android"}]}
            ]}}}).to_string();
        std::fs::write(dir.join("out.jsonl"), request("r1")).unwrap();
        let mut pane = mux::Pane { alive: Some(true), stream: dir.to_string_lossy().into_owned(), ..Default::default() };
        let shown = observe(&pane).1.unwrap();
        assert_eq!(still_asks(&pane, &shown, vec![true]).unwrap().request.as_deref(), Some("r1"));
        // asked again under another request: the one shown is gone
        std::fs::write(dir.join("out.jsonl"), request("r2")).unwrap();
        let changed = still_asks(&pane, &shown, vec![]).unwrap_err();
        assert!(changed.contains("changed or closed"), "{changed}");
        // no pane of that id runs now, whatever the reading in hand says
        let gone = answer_shown(&pane, &shown, vec![], asks::Reply::Choices(vec![1])).unwrap_err();
        assert!(gone.contains("is offline"), "{gone}");
        assert!(!dir.join("in.jsonl").exists());
        pane.alive = Some(false);
        let now = observe(&{ let mut live = pane.clone(); live.alive = Some(true); live }).1.unwrap();
        assert!(still_asks(&pane, &now, vec![]).is_err());
    }

    #[test]
    fn a_command_gives_no_yes_to_a_plan_and_answers_no_agent_of_a_run() {
        use asks::Reply::{Choices, Note, Words};
        let pane = |agent: &str| mux::Pane { id: "no such pane".into(), agent: agent.into(), ..Default::default() };
        let ask = |text: &str, options: &[&str], own: &str| Asks { text: text.into(), options: options.iter().map(|o| o.to_string()).collect(), own: own.into(), ..Default::default() };
        let goes = |p: &mux::Pane, a: &Asks, reply: asks::Reply| by_command(p, a, None, &reply).is_ok();
        let claude = ask("Would you like to proceed?", &["Yes, and use auto mode", "Yes, manually approve edits", "Tell Claude what to change"], "");
        assert!([1, 2, 4].iter().all(|&n| !goes(&pane("claude"), &claude, Choices(vec![n]))) && !goes(&pane("claude"), &claude, Note(2, "x".into())));
        assert!(goes(&pane("claude"), &claude, Choices(vec![3])) && goes(&pane("claude"), &claude, Words("smaller steps".into())));
        // in options nobody knows: whatever isn't plainly a no is refused
        let other = ask("Would you like to proceed?", &["Go", "No, keep planning"], "");
        assert!(!goes(&pane("claude"), &other, Choices(vec![1])) && goes(&pane("claude"), &other, Choices(vec![2])) && !goes(&pane("claude"), &other, Words("go on".into())));
        let codex = ask("Implement this plan?", &["Yes, implement this plan", "No, stay in Plan mode"], "");
        assert!(!goes(&pane("codex"), &codex, Choices(vec![1])) && goes(&pane("codex"), &codex, Choices(vec![2])) && !goes(&pane("codex"), &codex, Words("yes".into())));
        let grok = ask(mallee_driver::asks::GROK_PLAN, &["Approve and build", "Quit the plan"], "s");
        assert!(!goes(&pane("grok"), &grok, Choices(vec![1])) && goes(&pane("grok"), &grok, Words("why?".into())));
        // a question about its task is answered as before, but not for an agent of a run
        let task = ask("Which suite?", &["Unit", "All"], "");
        assert!(goes(&pane("claude"), &task, Choices(vec![1])));
        let run = mux::Pane { factory: "0a1b2c3d".into(), ..pane("claude") };
        assert!(!goes(&run, &task, Choices(vec![1])) && said_asks("tests", &run, &task, None).contains("only the person can"));

        // one driven headless, whose plan is asked for as a tool: its yes is a word too
        let tmp = tempfile::tempdir().unwrap();
        let request = |tool: &str| std::fs::write(tmp.path().join("out.jsonl"), serde_json::json!({"type": "control_request", "request_id": "r1", "request":
            {"subtype": "can_use_tool", "tool_name": tool, "input": {"plan": "Dig"}}}).to_string()).unwrap();
        let p = mux::Pane { stream: tmp.path().to_string_lossy().into_owned(), ..pane("claude") };
        let goes = |reply: asks::Reply| by_command(&p, &crate::headless::asks(&crate::headless::pending(tmp.path()).unwrap()), Some("r1"), &reply).is_ok();
        request("ExitPlanMode");
        // there is no yes at all: its one choice is the No
        assert!(!goes(Words("Yes".into())) && !goes(Words(" yes ".into())) && !goes(Choices(vec![2])));
        assert!(goes(Choices(vec![1])) && goes(Words("smaller steps".into())));
        // no yes is offered anywhere, so none is sent anywhere for one (its pending request is read from its folder)
        std::fs::write(tmp.path().join("in.jsonl"), "").unwrap();
        std::fs::write(tmp.path().join("wire"), "claude").unwrap();
        let leave = crate::headless::asks(&crate::headless::pending(tmp.path()).unwrap());
        assert!(said_asks("tests", &p, &leave, Some("r1")).contains("no yes can be said from mallee"));
        request("Bash");
        assert!(goes(Choices(vec![1])), "a lead still answers for its helper's command");
    }

    #[test]
    fn a_manual_notice_and_its_approval_are_the_persons_to_answer() {
        let p = mux::Pane { agent: "claude".into(), name: "tests".into(), ..Default::default() };
        let notice = "Auto mode can't check actions in this session";
        let question = " Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel";
        let short = format!(" {notice}, so this one needs your approval\n{question}");
        let approval = format!("────────────\n Bash command\n\n   echo done\n\n{short}");
        for screen in [
            short.replace("this session", "this\n session"),
            short,
            approval.replace("this session", "this\n session"),
            approval,
            format!("{notice}\nThe check isn't getting through.\nYou can stay in auto mode and approve each action.\nenter to stay in auto mode · shift+tab to leave for accept edits mode and stop · esc to cancel"),
        ] {
            let a = asks::on_screen(&p.agent, &screen).unwrap();
            assert!(asks::manual_only(&a), "{a:?}");
            for n in [1, 2] {
                assert!(by_command(&p, &a, None, &asks::Reply::Choices(vec![n])).is_err(), "{a:?}");
            }
            let said = said_asks(&p.name, &p, &a, Some("r1"));
            assert!(said.contains("only the person") && !said.contains("sub answer"), "{said}");
        }
        let plain = asks::on_screen(&p.agent, question).unwrap();
        assert!(!asks::manual_only(&plain));
    }

    #[test]
    fn a_permission_is_told_from_a_question_about_the_task() {
        let ask = |text: &str, options: &[&str]| Asks { text: text.into(), options: options.iter().map(|o| o.to_string()).collect(), ..Default::default() };
        assert!(permission(&ask("Do you want to proceed?", &["Yes", "Yes, and don't ask again", "No"])));
        assert!(permission(&ask("Is this a project you created or one you trust?", &["No, exit", "Yes, I trust this folder"])));
        assert!(permission(&ask("Allow $ ls -la?", &["Allow once", "Always allow", "Reject"])));
        assert!(permission(&ask("grok asks to: Tidy up\nrm -rf build", &["Yes, proceed", "No, reject"])));
        assert!(!permission(&ask(mallee_driver::asks::GROK_PLAN, &["Approve and build", "Quit the plan"])));
        assert!(!permission(&ask("Put the tests in tests.rs, or beside each reader?", &["tests.rs", "beside", "Type something."])));
        assert!(!permission(&ask("Which fruits do you like?", &["Apple", "Banana"])));
    }

    #[test]
    fn a_subs_id_is_its_pane() {
        let p = mux::Pane { id: "%23".into(), name: "test-plan".into(), agent: "codex".into(), parent: "%4".into(), ..Default::default() };
        assert_eq!(id_of(&p.id), "s23");
        assert_eq!(said_phase(&Phase::Working("Running cargo test".into())), "working: Running cargo test");
        let a = Asks { text: "Where should the tests go?".into(), options: vec!["one file".into(), "beside each".into()], ..Default::default() };
        let id = asks::shown_id(&p.id, &p.agent, &a, Some("r1")).unwrap();
        assert_eq!(said_asks(&p.name, &p, &a, Some("r1")), format!("Where should the tests go?\n  1 one file\n  2 beside each\nanswer it (about its task: answer it yourself where what the person asked settles it, else ask them): mallee sub answer test-plan --ask {id} <number | words of your own>"));
        assert!(said_asks(&id_of(&p.id), &p, &a, Some("r1")).contains("mallee sub answer s23 --ask "));
    }

    #[test]
    fn a_subs_worktree_with_nothing_in_it_is_taken_away_with_its_branch() {
        let top = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("mallee-put-away-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let root = top.join("shop");
        std::fs::create_dir_all(&root).unwrap();
        let root_s = root.to_string_lossy().into_owned();
        git(&root_s, &["init", "-q", "-b", "main"]);
        git(&root_s, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "one"]);
        // made as worktree() makes one, its names kept in a mallee config folder of the test's own
        let repo = mallee_branches::Repo::at(&root, top.join("mallee")).unwrap();
        let (empty, kept) = (repo.create("idle", None, None).unwrap().path, repo.create("busy", None, None).unwrap().path);
        let (empty, kept) = (empty.to_string_lossy().into_owned(), kept.to_string_lossy().into_owned());
        let base = git(&root_s, &["rev-parse", "HEAD"]);
        std::fs::write(top.join("shop.manly/wip"), "x").unwrap();
        assert!(put_away(&root_s, &empty, &base, "", "", "another").contains("stays"));
        assert_eq!(put_away(&root_s, &empty, &base, "", "", "idle"), "; its worktree had nothing in it, and is gone with branch idle");
        assert!(!std::path::Path::new(&empty).exists() && git(&root_s, &["branch", "--list", "idle"]).is_empty());
        assert!(put_away(&root_s, &kept, &base, "", "", "busy").contains("stays, its work in it (0 commits on busy, changes not committed)"));
        assert_eq!(repo.worktrees().unwrap().iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["shop", "manly"]);
        let _ = std::fs::remove_dir_all(&top);
    }

    fn turn(kind: &str, text: &str, output: &str) -> crate::types::Turn {
        crate::types::Turn { kind: kind.into(), text: text.into(), output: output.into(), ..Default::default() }
    }

    fn running(name: &str, state: &'static str, said: &str) -> (mux::Pane, Option<Tab>) {
        let pane = mux::Pane { id: format!("%{name}"), name: name.into(), agent: "codex".into(), machine: "box".into(), alive: Some(true), ..Default::default() };
        let tab = Tab { pane: pane.id.clone(), pid: 0, agent: "codex".into(), name: name.into(), children: vec![], task: String::new(), state, doing: "Running tests".into(),
            said: said.into(), question: None, model: String::new(), place: String::new(), from: String::new(), thread: String::new() };
        (pane, Some(tab))
    }

    #[test]
    fn a_sub_has_one_place_where_it_was_started_and_changes_there() {
        let started = turn("tool", "Ran mallee sub start codex tests", "tests codex started on its task; mallee sub wait tests for its reply");
        let turns = [
            started.clone(),
            turn("said", "One is on it.", ""),
            turn("asked", "[mallee] x\n[s1] tests codex asks:\nWhich?\n[s2] docs agy replied:\nOld words.", ""),
            turn("asked", "[mallee] x\n[s1] tests codex replied:\nAll pass.\n[s2] docs agy replied:\nNew words.", ""),
        ];
        let turns: Vec<&crate::types::Turn> = turns.iter().collect();
        let subs = found(&turns, &[]);
        assert_eq!(subs.iter().map(|s| (s.name.as_str(), s.at)).collect::<Vec<_>>(), [("tests", 0), ("docs", 3)], "one with no start in the thread is where it last said something");
        assert_eq!(subs[0].now(|_| false), Now::Replied("All pass.".into()));
        // as it runs now it says so in the same place; one never told of comes last
        let (mut tests, tab) = running("tests", "working", "");
        tests.id = "%1".into();
        let subs = found(&turns, &[(tests, tab), running("fuzz", "resting", "")]);
        assert_eq!(subs.iter().map(|s| (s.name.as_str(), s.at)).collect::<Vec<_>>(), [("tests", 0), ("docs", 3), ("fuzz", 4)]);
        assert_eq!(subs[0].now(|_| false), Now::Working("running tests".into()));
        // a later sub of the same name is another; after a handoff the names begin again
        let switch = turn("switch", "", "");
        let again = [&started, &started, &switch, turns[3]];
        assert_eq!(found(&again, &[]).iter().map(|s| (s.at, s.news.is_some())).collect::<Vec<_>>(), [(0, false), (1, false), (3, true), (3, true)]);
    }

    #[test]
    fn live_state_is_the_same_panes_not_the_same_names() {
        let start = crate::types::Turn { at: "2026-01-01T00:00:00Z".into(), ..turn("tool", "", "tests codex started on its task") };
        let t0 = crate::types::seconds(&start.at).unwrap() as u64;
        let pane = |id: &str, since| { let (mut p, t) = running("tests", "working", ""); p.id = id.into(); p.since = Some(since); (p, t) };
        let live = |turns: &[&crate::types::Turn], p| found(turns, &[p]).iter().map(|s| s.live.is_some()).collect::<Vec<_>>();
        let next = crate::types::Turn { at: "2026-01-01T00:10:00Z".into(), ..turn("asked", "go on", "") };
        assert_eq!(live(&[&start, &next], pane("%2", t0 + 30)), [true]);
        assert_eq!(live(&[&start, &next], pane("%9", t0 + 3600)), [false, true], "a later one of its name is another");
        assert_eq!(live(&[&start, &next], pane("%1", t0 - 3600)), [false, true]);
        let news = turn("asked", "[mallee] x\n[s2] tests codex replied:\nDone.", "");
        assert_eq!(live(&[&start, &news], pane("%2", t0 + 3600)), [true]);
        assert_eq!(live(&[&start, &news], pane("%9", t0 + 30)), [false, true]);
    }

    #[test]
    fn what_a_sub_is_known_by_stays_while_it_says_more() {
        let news = |n: u64, words: &str| crate::types::Turn { n, ..turn("asked", &format!("[mallee] x\n[s2] docs agy replied:\n{words}"), "") };
        let (one, said, two) = (news(1, "First."), turn("said", "ok", ""), news(3, "Second."));
        let before = found(&[&one], &[]);
        let after = found(&[&one, &said, &two], &[]);
        assert_eq!((before[0].at, after[0].at), (0, 2));
        assert_eq!(before[0].key, after[0].key);
    }

    #[test]
    fn changed_is_said_only_of_a_screen_that_names_the_model() {
        let foot = "  ┃  Build · Gemini 4 Neon OpenCode\n  ctrl+p commands\n";
        let others = ["openai/gpt-5.4".to_string(), "openai/gpt-5.4-mini".to_string()];
        let shows = |model, screen| super::shows_model(model, &others, screen);
        assert!(shows("google/gemini-4-neon-high", foot));
        assert!(!shows("opencode-go/glm-5.4", foot));
        assert!(shows("opencode-go/glm-5.4", "  ┃  Build · GLM-5.4 OpenCode Go\n"));
        assert!(!shows("openai/gpt-5.4", "  ┃  Build · GPT-5.4 Mini OpenAI\n"));
        assert!(shows("openai/gpt-5.4", "  ┃  Build · GPT-5.4 OpenAI\n"));
    }

    #[test]
    fn a_grandchilds_refusal_says_who_can_switch_it() {
        let pane = |id: &str, parent: &str, name: &str| crate::mux::Pane { id: id.into(), parent: parent.into(), name: name.into(), agent: "claude".into(), ..Default::default() };
        let panes = [pane("%1", "", ""), pane("%2", "%1", "till"), pane("%3", "%2", "plum")];
        assert_eq!(super::not_yours(&panes, &panes[2]), "not changed: it isn't a helper of yours; ask till, which started it, or run this command yourself in a terminal");
    }

    /// Leaving the protocol is never silent: the first try says it would, and why; only the next one goes to a terminal.
    #[test]
    fn a_thread_that_cant_go_on_over_its_protocol_says_why_before_it_leaves_it() {
        let (id, dir) = crate::wired::fresh().unwrap();
        std::fs::write(dir.join("wire"), "acp").unwrap();
        crate::wired::open(&id, &[("mallee_agent", "grok"), ("mallee_cwd", "/shop")]).unwrap();
        crate::wired::close(&id);
        let why = super::go_on_wired(&id, None, crate::halt::Who::of_command()).unwrap_err();
        assert_eq!(why, "grok can't go on over its protocol: grok can't take a conversation up again over its protocol. Nothing was sent. Send or run it again and it leaves the protocol, to go on in a terminal of its own.");
        assert!(crate::wired::past(&id).is_none(), "the next try is the terminal's");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The person's own resume keeps the mode they set; one an agent asks for never brings a looser one than ask or plan.
    #[test]
    fn an_agents_resume_asks_or_plans() {
        use crate::halt::Who;
        let kept = |who, set: &str| super::resumed_in(who, set.into());
        assert_eq!([kept(Who::Itself, "auto"), kept(Who::Itself, "edits"), kept(Who::Itself, ""), kept(Who::Itself, "plan")], ["ask", "ask", "ask", "plan"]);
        assert_eq!([kept(Who::now(), "auto"), kept(Who::now(), "plan")], ["auto", "plan"]);
    }

    #[test]
    fn a_switching_protocol_pane_is_never_taken_up_or_marked_for_terminal_fallback() {
        let (id, dir) = crate::wired::fresh().unwrap();
        std::fs::write(dir.join("wire"), "acp").unwrap();
        crate::wired::open(&id, &[("mallee_agent", "grok"), ("mallee_parent", crate::mux::SWITCHING),
            ("mallee_parent_was", "-"), ("mallee_replaced_by", "%43")]).unwrap();
        let blocked = || {
            assert_eq!(super::go_on_wired(&id, None, crate::halt::Who::now()).unwrap_err(), crate::switching::GOING);
            assert!(crate::wired::past(&id).is_some());
            assert!(!dir.join("in.jsonl").exists());
        };
        blocked();
        crate::mux::untag(&id, "replaced_by");
        crate::wired::close(&id);
        blocked();
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Two that ask at once (words in the thread, `sub resume`): one starts it, never two on one session.
    #[test]
    fn one_at_a_time_takes_a_thread_up() {
        let (id, dir) = crate::wired::fresh().unwrap();
        std::fs::write(dir.join("wire"), "acp").unwrap();
        crate::wired::open(&id, &[("mallee_agent", "grok"), ("mallee_cwd", "/shop")]).unwrap();
        crate::wired::close(&id);
        let going = std::fs::File::create(dir.join("going")).unwrap();
        going.lock().unwrap();
        assert_eq!(super::go_on_wired(&id, None, crate::halt::Who::of_command()).unwrap_err(), "It is being taken up already.");
        assert!(crate::wired::past(&id).is_some(), "and nothing is marked against it");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn acp_handoffs_can_use_the_ask_protocol() {
        for agent in ["agy", "grok", "opencode"] {
            assert!(can_wire_task(agent, "ask", "thread"));
            assert!(can_wire_task(agent, "", "thread"));
            assert!(!can_wire_task(agent, "plan", "thread"));
            assert!(!can_wire_task(agent, "edits", "thread"));
        }
        assert!(!can_wire_task("claude", "ask", "thread"));
        assert!(can_wire_task("claude", "ask", ""));
    }

    #[test]
    fn wired_start_keeps_memory_for_codex_and_hookless_agents() {
        let mem = "Memory koala keeps:\n- keep rules";
        let tmp = tempfile::tempdir().unwrap();
        for agent in ["codex", "claude", "grok", "opencode", "agy"] {
            assert_eq!(wired_rules_in(agent, mem, tmp.path()), mem, "{agent} without hooks");
        }
        // With claude hook installed, claude takes memory via SessionStart hook instead of duplicating --append-system-prompt,
        // while codex still gets developerInstructions via Start.rules.
        let claude_dir = tmp.path().join(".claude");
        std::fs::create_dir_all(&claude_dir).unwrap();
        std::fs::write(claude_dir.join("settings.json"), r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"mallee memory context #mallee"}]}]}}"#).unwrap();
        assert_eq!(wired_rules_in("claude", mem, tmp.path()), "");
        assert_eq!(wired_rules_in("codex", mem, tmp.path()), mem);
    }
}

#[cfg(test)]
#[test]
fn nothing_has_run_while_it_still_asks() {
    assert_eq!(on_one_row("Allow it? Ran echo hello"), "Run this command? echo hello");
}
