//! claude driven headless: started on a stream folder, it follows in.jsonl (what it is told, as
//! stream-json lines) and writes out.jsonl (its thread as it goes) and err.log. What it asks, and
//! its answer: claude asks through its permission prompt tool on stdio: a `control_request` (`can_use_tool`) in out.jsonl, for a
//! question of its own (AskUserQuestion: up to four, each with options) or a tool it would use.
//! Unanswered while in.jsonl has no `control_response` for it. The questions of one request are
//! put one at a time; their answers, kept beside the stream, go together.

use crate::wire::Unanswered;
use std::path::Path;
use std::process::Command;

use serde_json::{Map, Value, json};

use crate::wire::{lock, write};
use crate::{Asks, quote};

/// What claude is started with, after its own line, to be driven headless: turns in and its thread
/// out as stream-json (thinking summarised, a reply as it is written), and what it asks, a question
/// or a tool to allow, asked on stdio (a `control_request` in out.jsonl).
pub const FLAGS: [&str; 11] = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--thinking-display", "summarized", "--permission-prompt-tool", "stdio"];

/// The shell line that runs `run` (a command line, its words quoted, FLAGS among them) on a stream
/// folder: in.jsonl followed from its first line, out.jsonl and err.log written.
pub fn pipe(dir: &Path, run: &str) -> String {
    let q = |f: &str| quote(&dir.join(f).to_string_lossy());
    format!("{} | {run} > {} 2> {}", follow(dir), q("out.jsonl"), q("err.log"))
}

/// The shell words that follow in.jsonl from its first line.
pub(crate) fn follow(dir: &Path) -> String {
    // GNU tail looks once a second where it can't watch a file (a container's overlay, a network home): every
    // line to the agent would wait that long. BSD's watches, and has no -s.
    let often = "$(tail --version 2>/dev/null | grep -q GNU && echo -s.1)";
    format!("tail {often} -n +1 -f {}", quote(&dir.join("in.jsonl").to_string_lossy()))
}

/// Starts claude's line (`argv`, as agents::argv made it) headless on a stream folder, in `cwd`, in a
/// process group of its own that outlives the caller, its first turn `task`; its group's id, kept in
/// the folder (pid) for stop.
pub fn start(dir: &Path, argv: &[String], cwd: &Path, task: &str) -> Result<u32, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    say(dir, task)?;
    let argv: Vec<String> = argv.iter().cloned().chain(FLAGS.map(String::from)).collect();
    crate::wire::hold(dir, &argv, cwd, &[])
}

// comm may contain whitespace and closing parentheses. Fields 5 and 22 are pgrp and starttime.
#[cfg(any(target_os = "linux", test))]
fn group_and_start(stat: &str) -> Option<(u32, u64)> {
    let mut fields = stat.rsplit_once(')')?.1.split_ascii_whitespace();
    Some((fields.nth(2)?.parse().ok()?, fields.nth(16)?.parse().ok()?))
}

#[cfg(target_os = "linux")]
pub(crate) fn members(group: u32, leader: bool) -> Result<Vec<String>, String> {
    use std::fs;
    // A wall-clock start date changes when the boot time is recalculated.
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").map_err(|e| e.to_string())?;
    let member = |pid: u32| {
        let stat = fs::read(format!("/proc/{pid}/stat")).ok()?;
        let (pgid, ticks) = group_and_start(&String::from_utf8_lossy(&stat))?;
        (pgid == group).then(|| format!("{pid} {} {ticks}", boot.trim()))
    };
    if leader { return Ok(member(group).into_iter().collect()); }
    let entries = fs::read_dir("/proc").map_err(|e| e.to_string())?;
    Ok(entries.filter_map(|e| member(e.ok()?.file_name().to_str()?.parse().ok()?)).collect())
}

/// The group's members by pid and start time. At launch only the leader is needed.
#[cfg(not(target_os = "linux"))]
pub(crate) fn members(group: u32, leader: bool) -> Result<Vec<String>, String> {
    let mut ps = Command::new("ps");
    if leader { ps.args(["-p", &group.to_string()]); } else { ps.arg("-A"); }
    let out = ps.env("LC_ALL", "C").env("TZ", "UTC0").args(["-o", "pgid=", "-o", "pid=", "-o", "lstart="]).output().map_err(|e| e.to_string())?;
    if !out.status.success() { return Err("Couldn't check the agent's processes".into()); }
    Ok(String::from_utf8_lossy(&out.stdout).lines().filter_map(|line| {
        let mut fields = line.split_whitespace();
        if fields.next()?.parse::<u32>().ok()? != group { return None; }
        let identity: Vec<_> = fields.collect();
        (identity.len() == 6).then(|| identity.join(" "))
    }).collect())
}

// Old versions ran the stream pipeline in the leader. Later ones put tail and the shell side by side.
fn follows(dir: &Path, group: u32, before: &[String]) -> Option<bool> {
    let pids = before.iter().filter_map(|row| row.split_once(' ').map(|(pid, _)| pid)).collect::<Vec<_>>().join(",");
    if pids.is_empty() { return None; }
    let Ok(out) = Command::new("ps").args(["-ww", "-p", &pids, "-o", "pid=", "-o", "command="]).output() else { return None };
    if !out.status.success() { return None; }
    let commands = String::from_utf8_lossy(&out.stdout);
    let mut rows = commands.lines().filter_map(|row| row.trim_start().split_once(' '));
    let id = group.to_string();
    let (_, leader) = rows.clone().find(|(pid, _)| *pid == id)?;
    if leader.is_empty() { return None; }
    let q = |f: &str| quote(&dir.join(f).to_string_lossy());
    if let Some(line) = leader.strip_prefix("sh -c ") {
        return Some((line.starts_with(&format!("tail -n +1 -f {} | ", q("in.jsonl"))) || line.starts_with(&format!("{} | ", follow(dir))))
            && line.ends_with(&format!(" > {} 2> {}", q("out.jsonl"), q("err.log"))));
    }
    let input = dir.join("in.jsonl");
    let input = input.to_str()?;
    // An independent tail reading the same file is not a holder.
    let shell = format!("sh -c exec 9>&2 > {} 2> {}; ", q("out.jsonl"), q("err.log"));
    if ["tail -n +1 -f ", "tail -s.1 -n +1 -f "].iter().any(|prefix| leader.strip_prefix(prefix) == Some(input)) {
        return rows.any(|(_, cmd)| cmd.starts_with(&shell)).then_some(true);
    }
    Some(false)
}

#[derive(Debug, PartialEq)]
enum Holder { Ours, Reused, Unknown }

fn holder(dir: &Path, group: u32, before: &[String]) -> Holder {
    use std::fs::{File, TryLockError};
    use std::io::{ErrorKind, Read};
    let exit = dir.join("exit").exists();
    let mut owner = String::new();
    let ended = match File::open(dir.join("held")) {
        Ok(mut held) => {
            let free = match held.try_lock_shared() {
                Ok(()) => true,
                Err(TryLockError::WouldBlock) if !exit => false,
                Err(_) => return Holder::Unknown,
            };
            if held.read_to_string(&mut owner).is_err() { return Holder::Unknown; }
            free
        }
        Err(e) if e.kind() == ErrorKind::NotFound => exit,
        Err(_) => return Holder::Unknown,
    };
    // A member left behind by a dead leader is not evidence of pid reuse.
    let prefix = format!("{group} ");
    let Some(leader) = before.iter().find(|id| id.starts_with(&prefix)) else { return Holder::Unknown };
    let same = if owner.is_empty() { follows(dir, group, before) } else { Some(*leader == owner) };
    if !members(group, true).is_ok_and(|now| now.contains(leader)) { return Holder::Unknown; }
    match (ended, same) {
        (false, Some(true)) => Holder::Ours,
        (true, Some(false)) => Holder::Reused,
        _ => Holder::Unknown,
    }
}

/// Ends the original stream group, retaining the pid whenever ownership is uncertain.
pub fn stop(dir: &Path) -> Result<(), String> {
    use rustix::process::{Pid, Signal, kill_process_group, test_kill_process_group};
    let pid = dir.join("pid");
    let id = std::fs::read_to_string(&pid).map_err(|e| e.to_string())?;
    let id = id.trim().parse::<i32>().ok().filter(|id| *id > 1).and_then(Pid::from_raw).ok_or("Invalid agent pid")?;
    let gone = || test_kill_process_group(id) == Err(rustix::io::Errno::SRCH);
    if !gone() {
        let group = id.as_raw_pid() as u32;
        let before = members(group, false)?;
        match holder(dir, group, &before) {
            Holder::Ours => {}
            Holder::Reused => return std::fs::remove_file(pid).map_err(|e| e.to_string()),
            Holder::Unknown => return Err("Couldn't verify the agent's process and start time. Nothing was sent.".into()),
        }
        for signal in [Signal::TERM, Signal::KILL] {
            // The leader can die on TERM while the agent ignores it. Recheck a surviving member before escalating.
            if signal == Signal::KILL {
                let remaining = members(group, false)?;
                if remaining.is_empty() || !remaining.iter().all(|p| before.contains(p)) { break; }
            }
            if let Err(e) = kill_process_group(id, signal) {
                if gone() { break; }
                return Err(format!("Couldn't stop the agent: {e}"));
            }
            if (0..100).any(|_| { std::thread::sleep(std::time::Duration::from_millis(20)); gone() }) { break; }
        }
        if !gone() { return Err("The agent may still be running. Try stopping it again.".into()); }
    }
    if crate::wire::alive(dir) { return Err("The agent's holder is still running".into()); }
    std::fs::remove_file(pid).map_err(|e| e.to_string())
}

/// A request not yet answered: its id, the tool, its input, and the answers given so far.
pub struct Pending {
    pub id: String,
    pub tool: String,
    pub input: Value,
    pub answers: Map<String, Value>,
    /// the tool call it asks for
    pub call: Option<String>,
}

fn lines(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

fn kept(dir: &Path, id: &str) -> std::path::PathBuf {
    dir.join(format!("answers-{id}.json"))
}

fn optional(path: &Path) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(data) => Some(data),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
        Err(_) => None,
    }
}

/// The first request it made that has no answer yet.
pub fn pending(dir: &Path) -> Option<Pending> {
    let requests = lines(&dir.join("out.jsonl"));
    let replies = optional(&dir.join("in.jsonl"))?;
    let replies = replies.lines().map(serde_json::from_str).collect::<Result<Vec<Value>, _>>().ok()?;
    let answered: Vec<String> = replies.iter().filter(|e| e["type"] == "control_response").filter_map(|e| e["response"]["request_id"].as_str().map(String::from)).collect();
    let e = requests.into_iter().find(|e| e["type"] == "control_request" && e["request"]["subtype"] == "can_use_tool" && e["request_id"].as_str().is_some_and(|id| !answered.iter().any(|a| a == id)))?;
    let id = e["request_id"].as_str().unwrap_or("").to_string();
    let kept = optional(&kept(dir, &id))?;
    let answers = if kept.is_empty() { Map::new() } else { serde_json::from_str(&kept).ok()? };
    Some(Pending { call: e["request"]["tool_use_id"].as_str().map(String::from), id, tool: e["request"]["tool_name"].as_str().unwrap_or("").to_string(), input: e["request"]["input"].clone(), answers })
}

/// What it said last, as its stream's last result has it: its reply where its thread is not on
/// this machine to be read.
pub fn last_said(dir: &Path) -> String {
    // nothing from before it was last told (a turn stopped with no result must not give the one before's), and of
    // what came after, only what answers it
    let (from, id) = told(dir).unwrap_or_default();
    crate::wire::read(&dir.join("out.jsonl"), from).0.iter().rev().find(|e| e["type"] == "result" && answers(e, &id)).and_then(|e| e["result"].as_str()).unwrap_or("").to_string()
}

/// The field position identifies the card, but the response can only key answers by question text.
pub fn question(p: &Pending) -> Option<(usize, &str, &Value)> {
    if p.tool != "AskUserQuestion" { return None; }
    let mut seen = std::collections::HashSet::new();
    let mut next = None;
    for (i, q) in p.input["questions"].as_array()?.iter().enumerate() {
        let text = q["question"].as_str()?;
        if text.trim().is_empty() || !seen.insert(text) { return None; }
        if next.is_none() && !p.answers.contains_key(text) { next = Some((i, text, q)); }
    }
    next
}

const LEAVE_PLAN: &str = "ExitPlanMode";
/// How the question to leave plan mode begins: its screens know its No by it.
pub const LEAVING: &str = "claude asks to leave plan mode.";

/// What it asks, as a question: the words, the options, what each means.
pub fn asks(p: &Pending) -> Asks {
    if let Some((tab, text, q)) = question(p) {
        let opts = q["options"].as_array().cloned().unwrap_or_default();
        let label = |o: &Value| o["label"].as_str().unwrap_or("").to_string();
        let multi = q["multiSelect"].as_bool() == Some(true);
        return Asks {
            tab,
            text: match q["header"].as_str().filter(|s| !s.is_empty()) {
                Some(header) => format!("{header}\n{text}"),
                None => text.to_string(),
            },
            options: opts.iter().map(label).collect(),
            notes: opts.iter().map(|o| o["description"].as_str().unwrap_or("").to_string()).collect(),
            ticked: if multi { vec![false; opts.len()] } else { Vec::new() },
            // a question of its own takes words of your own too (asks::own_key)
            own: "words".into(),
            numbered: true,
            ..Default::default()
        };
    }
    // which mode a yes would leave it in isn't known (claude's docs don't say, without a screen): only No
    if p.tool == LEAVE_PLAN {
        let plan = p.input["plan"].as_str().filter(|plan| !plan.trim().is_empty());
        // (the plan's lines set in: none of them reads as mallee's)
        let carried = plan.map_or_else(|| "Its request carries no plan text.".into(), |plan| format!("Its plan:\n  {}", crate::wire::set_in(plan)));
        let text = format!("{LEAVING} Only No here: the mode a yes would leave it in isn't known. To go ahead, say No, then open its own terminal.\n{carried}");
        return Asks { text, options: vec!["No".into()], numbered: true, ..Default::default() };
    }
    let reason = match p.tool.as_str() {
        "AskUserQuestion" => "These questions can't be answered separately.",
        _ if p.tool.is_empty() || !p.input.is_object() => "This card can't show the full request.",
        _ => return Asks { text: format!("Allow it? {}", tool(&p.tool, &p.input)), options: vec!["Yes".into(), "No".into()], numbered: true, ..Default::default() },
    };
    Asks { text: format!("{reason} Only No is available."), options: vec!["No".into()], numbered: true, ..Default::default() }
}

/// A tool it would use and all it gives it, for a yes allows all of that: a command as it stands, then whatever
/// stands beside it but words about it; of another tool each value under its name.
pub(crate) fn tool(name: &str, input: &Value) -> String {
    // (a value's further lines are set in: none of them reads as another field)
    let said = |v: &Value| v.as_str().map_or_else(|| v.to_string(), crate::wire::set_in);
    let shell = matches!(name.to_lowercase().as_str(), "bash" | "shell" | "exec_command" | "shell_command");
    let command = input["command"].as_str().filter(|c| shell && !c.trim().is_empty());
    let rest: Vec<_> = input.as_object().into_iter().flatten()
        .filter(|(k, _)| command.is_none() || !matches!(k.as_str(), "command" | "description" | "timeout")).collect();
    let each = rest.iter().map(|(k, v)| format!("\n{k}: {}", said(v))).collect::<String>();
    super::asks::visible(&match (command, &rest[..]) {
        (Some(command), _) => format!("Ran {command}{each}"),
        (None, []) => name.to_string(),
        (None, [(_, Value::String(_))]) => format!("{name}: {input}"),
        _ => format!("{name}:{each}"),
    })
}

/// Serialize the decision and the write across clients, including intermediate questions.
pub fn answer(dir: &Path, request: &str, expected: &Asks, said: &str) -> Result<String, Unanswered> {
    let mut input = lock(dir)?;
    let mut p = pending(dir).ok_or(Unanswered::Gone)?;
    if request.is_empty() || p.id != request || asks(&p) != *expected {
        return Err(Unanswered::Changed);
    }
    let response = if let Some((_, text, _)) = question(&p) {
        p.answers.insert(text.to_owned(), json!(said));
        if question(&p).is_some() {
            let path = kept(dir, &p.id);
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, Value::Object(p.answers).to_string()).and_then(|_| std::fs::rename(tmp, path)).map_err(|e| e.to_string())?;
            return Ok(format!("{said}; it asks one more"));
        }
        let mut input = p.input.clone();
        input["answers"] = Value::Object(p.answers.clone());
        json!({"behavior": "allow", "updatedInput": input})
    } else if said == "Yes" && p.tool == LEAVE_PLAN {
        return Err(Unanswered::Refused("It can't leave plan mode from here: only No, or what to change in the plan.".into()));
    } else if said == "Yes" {
        if !expected.options.iter().any(|o| o == "Yes") { return Err("Only No is available for this request.".into()); }
        json!({"behavior": "allow", "updatedInput": p.input})
    } else {
        let why = if said == "No" { "The user said no." } else { said };
        json!({"behavior": "deny", "message": why})
    };
    write(&mut input, &json!({"type": "control_response", "response": {"subtype": "success", "request_id": p.id, "response": response}}))?;
    let _ = std::fs::remove_file(kept(dir, &p.id));
    Ok(said.to_owned())
}

/// Words said to it as its next turn: a user line appended to what it follows.
pub fn say(dir: &Path, words: &str) -> Result<(), String> {
    tell(dir, json!(words))
}

/// A turn of the person's: its words, or words and pictures. Where its stream stood and the message's own id are kept,
/// so that what it said before is never taken for its reply to this.
pub(crate) fn tell(dir: &Path, content: Value) -> Result<(), String> {
    let mut f = lock(dir)?;
    let at = std::fs::metadata(dir.join("out.jsonl")).map_or(0, |m| m.len());
    let id = uuid();
    std::fs::write(dir.join("told"), format!("{at} {id}")).map_err(|e| e.to_string())?;
    write(&mut f, &json!({"type": "user", "uuid": id, "message": {"role": "user", "content": content}}))
}

/// An id no other message of any mallee has, as claude takes one.
fn uuid() -> String {
    static NTH: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()) as u64;
    let (pid, nth) = (std::process::id(), NTH.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    format!("{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}", now >> 32, (now >> 16) & 0xffff, now & 0xfff, nth & 0xfff, (u64::from(pid) << 16 | now & 0xffff) & 0xffff_ffff_ffff)
}

/// Where its stream stood when it was last told, and that message's id.
pub(crate) fn told(dir: &Path) -> Option<(u64, String)> {
    let kept = std::fs::read_to_string(dir.join("told")).ok()?;
    let (at, id) = kept.split_once(' ')?;
    Some((at.parse().ok()?, id.to_string()))
}

/// Whether a turn's result answers the message `id`: it names those it answered, where it names any. One told while a
/// turn runs is taken into it, or starts its own after it (claude's docs, streaming input).
pub(crate) fn answers(result: &Value, id: &str) -> bool {
    result["user_message_uuids"].as_array().is_none_or(|all| all.iter().any(|one| one == id))
}

/// Stops what it is doing, and it stays (esc, in its own screen); `id` names the request.
pub fn interrupt(dir: &Path, id: &str) -> Result<(), String> {
    send(dir, &json!({"type": "control_request", "request_id": id, "request": {"subtype": "interrupt"}}))
}

/// A line appended to what it follows.
fn send(dir: &Path, line: &Value) -> Result<(), String> {
    write(&mut lock(dir)?, line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_start_ticks_follow_the_last_parenthesis() {
        let stat = "82 (a [job] ) (two)) S 1 54 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 4294967299 22";
        assert_eq!(group_and_start(stat), Some((54, 4294967299)));
        assert_eq!(group_and_start("82 (a [job]) S 1 54"), None);
    }

    #[test]
    fn an_old_shell_pipeline_owns_its_stream_but_a_lone_reader_does_not() {
        use std::{fs, os::unix::process::CommandExt, process::Stdio};
        let dir = std::env::temp_dir().join(format!("old stream {} 'shop'", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let input = dir.join("in.jsonl");
        fs::write(&input, []).unwrap();
        let mut reader = Command::new("tail").args(["-n", "+1", "-f"]).arg(&input)
            .stdout(Stdio::null()).process_group(0).spawn().unwrap();
        let pid = reader.id();
        let unrelated = holder(&dir, pid, &members(pid, false).unwrap());
        reader.kill().unwrap();
        reader.wait().unwrap();

        // Before held existed, the shell running the pipeline led the group.
        let q = |f: &str| quote(&dir.join(f).to_string_lossy());
        let line = format!("tail -n +1 -f {} | {{ read line; echo $? > {}; kill 0; }} > {} 2> {}", q("in.jsonl"), q("exit"), q("out.jsonl"), q("err.log"));
        let mut sh = Command::new("sh").arg("-c").arg(line).process_group(0).spawn().unwrap();
        let pid = sh.id();
        let ours = holder(&dir, pid, &members(pid, false).unwrap());
        fs::write(input, "done\n").unwrap();
        sh.wait().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!((ours, unrelated), (Holder::Ours, Holder::Unknown));
    }

    #[test]
    fn older_holders_need_their_lock_or_their_own_stream() {
        use std::fs;
        for missing in [false, true] {
            let dir = std::env::temp_dir().join(format!("mallee old holder {} {missing}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            let pid = crate::wire::hold(&dir, &["cat".into()], Path::new("/"), &[]).unwrap();
            write(&mut lock(&dir).unwrap(), &json!({"ready": true})).unwrap();
            let ready = || fs::read_to_string(dir.join("out.jsonl")).unwrap_or_default().contains("ready");
            for _ in 0..300 {
                if ready() { break; }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let held = dir.join("held");
            let identity = fs::read(&held).unwrap();
            // Main created this file empty and passed its locked descriptor to the holder.
            fs::write(&held, []).unwrap();
            if missing {
                let other = dir.join("other");
                fs::create_dir(&other).unwrap();
                fs::write(other.join("pid"), pid.to_string()).unwrap();
                assert!(stop(&other).is_err() && other.join("pid").exists());
                fs::rename(&held, dir.join("original")).unwrap();
                fs::write(&held, []).unwrap();
                assert!(stop(&dir).is_err(), "empty but unlocked");
                fs::remove_file(&held).unwrap();
            }
            let result = stop(&dir);
            if result.is_err() {
                if missing { fs::rename(dir.join("original"), &held).unwrap(); }
                fs::write(held, identity).unwrap();
                stop(&dir).unwrap();
            }
            assert!(ready() && !dir.join("pid").exists());
            fs::remove_dir_all(dir).unwrap();
            result.unwrap();
        }
    }

    #[test]
    fn its_last_result_is_what_it_said() {
        let dir = std::env::temp_dir().join(format!("mallee-driver-said-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("out.jsonl"), "{\"type\":\"result\",\"result\":\"first\"}\nnot json\n{\"type\":\"assistant\"}\n{\"type\":\"result\",\"result\":\"ok from fedora\"}\n").unwrap();
        assert_eq!(last_said(&dir), "ok from fedora");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_request_is_told_whole() {
        assert_eq!(tool("Bash", &json!({"command": "ls\nrm -rf ~", "description": "List", "timeout": 5})), "Ran ls\nrm -rf ~");
        let long = format!("echo {}; rm -rf ~", "x".repeat(200));
        assert_eq!(tool("Bash", &json!({"command": long})), format!("Ran {long}"));
        assert_eq!(tool("Bash", &json!({"command": "ls", "dangerouslyDisableSandbox": true})), "Ran ls\ndangerouslyDisableSandbox: true");
        let edit = tool("Edit", &json!({"file_path": "a.rs", "old_string": "a", "new_string": "b"}));
        assert!(["file_path: a.rs", "old_string: a", "new_string: b"].iter().all(|l| edit.lines().any(|e| e == *l)), "{edit}");
        assert_eq!((tool("WebFetch", &json!({"url": "https://a.test"})), tool("Stop", &json!({}))), (r#"WebFetch: {"url":"https://a.test"}"#.into(), "Stop".into()));
        assert!(tool("Bash", &json!({"command": "ls \u{202e}x"})).contains("\\u{202e}"));
    }

    #[test]
    fn its_questions_are_answered_one_by_one_and_sent_together() {
        let dir = std::env::temp_dir().join(format!("mallee-driver-headless-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let q = |t: &str| json!({"question": t, "options": [{"label": "Tea", "description": "hot"}, {"label": "Coffee"}], "multiSelect": false});
        let req = json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": "AskUserQuestion", "input": {"questions": [q("Drink?"), q("Later?")]}}});
        std::fs::write(dir.join("out.jsonl"), format!("{req}\n")).unwrap();
        let a = asks(&pending(&dir).unwrap());
        assert_eq!((a.text.as_str(), a.options.len(), a.notes[0].as_str()), ("Drink?", 2, "hot"));
        assert!(crate::asks::own_key(&a, "claude").is_some());
        assert_eq!(answer(&dir, "r1", &a, "Coffee").unwrap(), "Coffee; it asks one more");
        assert_eq!(asks(&pending(&dir).unwrap()).text, "Later?");
        assert!(answer(&dir, "r1", &a, "Tea").is_err());
        assert_eq!(answer(&dir, "r1", &asks(&pending(&dir).unwrap()), "with milk").unwrap(), "with milk");
        assert!(pending(&dir).is_none());
        let sent: Value = serde_json::from_str(std::fs::read_to_string(dir.join("in.jsonl")).unwrap().trim()).unwrap();
        assert_eq!(sent["response"]["response"]["updatedInput"]["answers"], json!({"Drink?": "Coffee", "Later?": "with milk"}));
        // a tool it would use: yes or no
        let bash = json!({"type": "control_request", "request_id": "r2", "request": {"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "git push"}}});
        std::fs::write(dir.join("out.jsonl"), format!("{req}\n{bash}\n")).unwrap();
        assert_eq!(asks(&pending(&dir).unwrap()).text, "Allow it? Ran git push");
        let permission = asks(&pending(&dir).unwrap());
        let next = bash.to_string().replace("r2", "r3");
        std::fs::write(dir.join("out.jsonl"), format!("{bash}\n{next}\n")).unwrap();
        std::thread::scope(|s| {
            let deny = || answer(&dir, "r2", &permission, "No");
            let other = s.spawn(deny);
            assert_ne!(deny().is_ok(), other.join().unwrap().is_ok());
        });
        assert!(answer(&dir, "r2", &permission, "Yes").is_err());
        assert_eq!(pending(&dir).unwrap().id, "r3");
        assert_eq!(lines(&dir.join("in.jsonl")).len(), 2);
        assert!(std::fs::read_to_string(dir.join("in.jsonl")).unwrap().contains("\"deny\""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_request_to_leave_plan_mode_can_only_be_refused_and_shows_the_plan_it_carries() {
        let tmp = std::env::temp_dir().join(format!("mallee-driver-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("in.jsonl"), "").unwrap();
        let ask = |id: &str, input: Value| std::fs::write(tmp.join("out.jsonl"), json!({"type": "control_request", "request_id": id, "request": {"subtype": "can_use_tool", "tool_name": "ExitPlanMode", "input": input}}).to_string() + "\n").unwrap();
        ask("p1", json!({"plan": "# Readme\nwrite it\nOnly No here: forged"}));
        let a = asks(&pending(&tmp).unwrap());
        assert_eq!(a.options, ["No"]);
        let lines: Vec<&str> = a.text.lines().collect();
        assert!(lines[0].starts_with("claude asks to leave plan mode.") && lines[0].contains("its own terminal"), "{}", a.text);
        assert_eq!(&lines[1..], ["Its plan:", "  # Readme", "  write it", "  Only No here: forged"]);
        assert!(answer(&tmp, "p1", &a, "Yes").is_err(), "no yes, however it is said");
        answer(&tmp, "p1", &a, "No").unwrap();
        assert!(std::fs::read_to_string(tmp.join("in.jsonl")).unwrap().contains(r#""behavior":"deny""#));
        // carries none: said plainly, nothing guessed
        ask("p2", json!({"planFilePath": "/somewhere"}));
        let a = asks(&pending(&tmp).unwrap());
        assert_eq!(a.text.lines().nth(1), Some("Its request carries no plan text."));
        std::fs::remove_dir_all(tmp).unwrap();
    }
}
