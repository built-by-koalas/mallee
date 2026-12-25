//! Named background commands. The name is local to a checkout. Use the captured
//! pane ID for every later operation so a waiter never follows a replacement.
use crate::{
    job::{FORMAT, Job, Run, Status},
    mux, tmux,
};
use clap::Parser;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Parser)]
#[command(name = "mallee")]
enum Jobs {
    /// Run a command in the background, scoped to this checkout
    Run {
        name: String,
        /// Run in a directory relative to the checkout (default is the current directory)
        #[arg(long)]
        cwd: Option<String>,
        /// Pass one named environment variable through to the job, repeatable
        #[arg(long = "env", value_name = "KEY")]
        keys: Vec<String>,
        /// Wait for a literal output string instead of exit
        #[arg(long)]
        ready: Option<String>,
        /// Wait for exit and return the command's status
        #[arg(long, conflicts_with = "ready")]
        wait: bool,
        #[arg(long, default_value_t = 300)]
        timeout: u64,
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Wait for completion or a literal output string
    Wait {
        name: String,
        #[arg(long)]
        ready: Option<String>,
        #[arg(long, default_value_t = 300)]
        timeout: u64,
    },
    /// Print output from this run only, up to tmux's scrollback limit
    Logs {
        name: String,
        #[arg(long)]
        lines: Option<usize>,
        /// Explicitly select the current task (also the default)
        #[arg(long)]
        since_task: bool,
    },
    /// List jobs, interrupt one, clear a finished one, or show its previous runs
    Jobs {
        /// Include other checkouts. History and clear require --run-id when using --all.
        #[arg(long)]
        all: bool,
        #[arg(long, global = true)]
        json: bool,
        /// Only act if the job still has this run ID, as reported by jobs --json
        #[arg(long, global = true)]
        run_id: Option<String>,
        #[command(subcommand)]
        action: Option<Action>,
    },
}

#[derive(clap::Subcommand)]
enum Action {
    Stop { name: String },
    Clear { name: String },
    History { name: String },
}

fn session(wt: &str, name: &str) -> String {
    let hash = Sha256::digest(wt);
    format!("mallee-job-{}-{name}", crate::hex(&hash[..10]))
}

// Never use arbitrary job output as a URL or ssh destination. The last one advertised is the current one:
// a URL, or an address on a line that says it listens, so `ECONNREFUSED 127.0.0.1:8080` is not one.
pub fn port_in(output: &str) -> Option<u16> {
    let says = |line: &str| {
        let line = line.to_lowercase();
        ["listen", "ready", "running", "serving", "started", "local:"].iter().any(|w| line.contains(w))
    };
    output
        .lines()
        .flat_map(|line| line.split_whitespace().filter(move |w| w.contains("://") || says(line)))
        .filter_map(|word| {
            let word = word.trim_matches(['(', ')', '<', '>', '"', '\'', ',']);
            let url = word.strip_prefix("http://").or_else(|| word.strip_prefix("https://")).unwrap_or(word);
            let (host, number) = url.split('/').next()?.rsplit_once(':')?;
            let port = number.parse::<u16>().ok().filter(|&p| p != 0)?;
            matches!(host, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]" | "[::]").then_some(port)
        })
        .next_back()
}

pub fn list() -> Result<Vec<Job>, String> {
    match tmux::run(&["list-panes", "-a", "-F", FORMAT, "-f", "#{@mallee_job}"]) {
        Ok(rows) => Ok(rows.lines().filter_map(Job::parse)
            .filter(|j| j.session == session(&j.run.wt, &j.run.name)).collect()),
        Err(e) if e.contains("no server running") || e.contains("No such file or directory") && e.contains("error connecting") => Ok(vec![]),
        Err(e) => Err(e),
    }
}

fn find(wt: &str, name: &str) -> Result<Job, String> {
    list()?
        .into_iter()
        .find(|j| j.run.wt == wt && j.run.name == name && j.session == session(wt, name))
        .ok_or_else(|| format!("no job named {name} in {wt}"))
}

pub(crate) fn current(wt: &str, name: &str, run_id: Option<&str>) -> Result<Job, String> {
    let job = find(wt, name)?;
    if run_id.is_some_and(|id| id != job.run.id) {
        return Err(format!("{name} was replaced. Check mallee jobs again"));
    }
    Ok(job)
}

/// Interrupt a checkout's job. A view of a particular run must pass its ID.
pub fn stop(wt: &str, name: &str, run_id: Option<&str>) -> Result<(), String> {
    let j = current(wt, name, run_id)?;
    if !j.status.live() {
        return Err(format!("{name} already ended"));
    }
    apply(&j, &format!("send-keys -t {} C-c", j.pane))
}

pub(crate) fn history(job: &Job) -> Result<Vec<Job>, String> {
    let snapshot = tmux::run(&["display-message", "-p", "-t", &job.pane, "#{@mallee_job}\t#{@mallee_history}"])?;
    let (tag, old) = snapshot.split_once('\t').ok_or("job no longer available")?;
    if serde_json::from_str::<Run>(tag).ok().as_ref() != Some(&job.run) {
        return Err(format!("{0} was replaced. Run mallee logs {0} to inspect the current run", job.run.name));
    }
    let mut rows: Vec<Job> = if old.trim().is_empty() {
        vec![]
    } else {
        serde_json::from_str(old).map_err(|e| e.to_string())?
    };
    rows.push(job.clone());
    Ok(rows)
}

/// A shell command started as a job at the checkout's root, for a button: its pane.
pub fn start(wt: &str, name: &str, command: &str) -> Result<String, String> {
    // still running: its output, not a second run
    let here = session(wt, name);
    if let Some(j) = list()?.into_iter().find(|j| j.session == here && j.run.wt == wt && j.status.live()) { return Ok(j.pane); }
    launch(wt, name, Some("."), &[], &["sh".into(), "-c".into(), command.into()]).map(|j| j.pane)
}

pub(crate) fn launch(wt: &str, name: &str, cwd: Option<&str>, keys: &[String], args: &[String]) -> Result<Job, String> {
    if args.first().is_none_or(|a| a.is_empty() || a.starts_with('-')) {
        return Err("name the program to run after --".into());
    }
    if !crate::job::valid_name(name) {
        return Err("use 1–64 letters, digits, - or _ for a job name".into());
    }
    let session = session(wt, name);
    let cwd = match cwd {
        Some(dir) => crate::job::directory(wt, dir)?,
        None => std::env::current_dir().map_err(|e| e.to_string())?.to_string_lossy().into_owned(),
    };
    let mut env = vec![crate::job::literal(&format!("PATH={}", std::env::var("PATH").unwrap_or_default()))];
    for key in keys {
        if !crate::job::valid_key(key) { return Err(format!("invalid environment key {key:?}")); }
        let value = std::env::var(key).map_err(|_| format!("missing environment variable {key}"))?;
        if key != "PATH" { env.push(crate::job::literal(&format!("{key}={value}"))); }
    }
    let here = mux::here();
    let agent = (!here.is_empty()).then(|| mux::all_panes().into_iter().find(|p| p.id == here)).flatten();
    let revision = std::process::Command::new("git")
        .args(["rev-parse", "HEAD", "--abbrev-ref", "HEAD"])
        .current_dir(&cwd)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    let mut lines = revision.lines();
    let head = lines.next().unwrap_or_default().to_owned();
    let branch = lines.next().filter(|b| *b != "HEAD").map(str::to_owned);
    let id = getrandom::u64().map_err(|e| e.to_string())?;
    let run = Run {
        id: format!("{id:016x}"),
        name: name.into(),
        wt: wt.into(),
        cwd: cwd.clone(),
        head,
        branch,
        owner: agent
            .as_ref()
            .map(|p| format!("{} {}", p.agent, p.id))
            .unwrap_or_else(|| std::env::var("USER").unwrap_or_else(|_| "local".into())),
        thread: agent.map(|p| p.agent_session).filter(|s| !s.is_empty()),
        program: std::path::Path::new(&args[0])
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        started: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),
    };
    let metadata = serde_json::to_string(&run).map_err(|e| e.to_string())?;
    let cwd = crate::job::literal(&cwd.replace('#', "##"));
    // A run's own process is not part of what a stop of the run ends.
    let args = match mux::factory_run().filter(|run| name != format!("factory-{run}")) {
        Some(run) => mux::of_factory(&run, args.to_vec()),
        None => args.to_vec(),
    };
    let words = args.iter().map(|a| tmux::quote(a)).collect::<Vec<_>>().join(" ");
    let line = match tmux::run(&["-V"])?.trim() {
        // Record the result before the PTY closes. Pass argv literally, even with a non-POSIX login shell.
        "tmux 3.2" | "tmux 3.2a" | "tmux 3.3" | "tmux 3.3a" | "tmux 3.4" => {
            format!(r#"exec /bin/sh -c '(exec "$@"); rc=$?; tmux set-option -p -t "$TMUX_PANE" @mallee_exit "$rc"; exit "$rc"' mallee-job {words}"#)
        }
        _ => format!("exec {words}"),
    };
    let old;
    let previous = list()?.into_iter().find(|j| j.session == session);
    let target = previous.as_ref().map(|j| j.pane.clone()).unwrap_or_else(|| format!("={session}:"));
    let in_use = || format!("{name} is in use. Run mallee logs {name} to inspect it");
    let mut cmd = if let Some(prev) = &previous {
        if prev.run.wt != wt || prev.run.name != name || prev.status.live() {
            return Err(in_use());
        }
        // Without -k tmux refuses a racing launch while its predecessor is still live.
        vec!["respawn-pane", "-t", &target, "-c", &cwd]
    } else {
        vec!["new-session", "-d", "-s", &session, "-c", &cwd, "-n", "job", "-x", "140", "-y", "40"]
    };
    for entry in &env { cmd.extend(["-e", entry]); }
    cmd.push(&line);
    if let Some(prev) = &previous {
        let past = history(prev)?;
        // Bound both the number of runs and the size of tmux's command on long paths.
        let mut records = &past[past.len().saturating_sub(20)..];
        old = loop {
            let json = serde_json::to_string(records).map_err(|e| e.to_string())?;
            if json.len() <= 12 * 1024 { break json; }
            records = &records[1..];
        };
        // tmux 3.2 keeps the previous run's scrollback on respawn.
        cmd.extend([";", "clear-history", "-t", &target, ";", "set-option", "-pu", "-t", &target, "@mallee_exit"]);
        cmd.extend([";", "set-option", "-p", "-t", &target, "@mallee_history", &old, ";", "set-option", "-pu", "-t", &target, "@mallee_ready"]);
    } else {
        cmd.extend([";", "set-option", "-p", "-t", &target, "remain-on-exit", "on", ";", "set-option", "-pq", "-t", &target, "remain-on-exit-format", ""]);
        // new-session keeps -e in the session, unlike respawn-pane. Forget overrides
        // after the child starts so a later run cannot inherit the previous recipe.
        for key in keys {
            if key != "PATH" { cmd.extend([";", "set-environment", "-u", "-t", &session, key]); }
        }
    }
    // One tmux command queue: even a command that exits immediately keeps its result.
    cmd.extend([";", "set-option", "-p", "-t", &target, "@mallee_job", &metadata, ";", "set-option", "-p", "-t", &target, "@mallee_run", &run.id]);
    let started = if keys.is_empty() || previous.is_some() {
        tmux::run(&cmd).map(|_| ())
    } else {
        // Starting the first tmux server normally copies the full client environment
        // to every future session. Pass recipe values via -e only, even on a cold start.
        let mut client = std::process::Command::new("tmux");
        client.arg("-u").current_dir("/"); // as mallee_mux::tmux::run: the server's for good
        if let Some(socket) = std::env::var_os("MALLEE_MUX_TMUX_SOCKET").filter(|s| !s.is_empty()) {
            client.arg("-S").arg(socket);
        }
        for key in keys.iter().filter(|k| k.as_str() != "PATH") { client.env_remove(key); }
        for key in mallee_mux::tmux::OWN_SCREEN { client.env_remove(key); }
        let result = client.args(&cmd).output().map_err(|e| format!("tmux: {e}"))?;
        if result.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&result.stderr).trim().into()) }
    };
    // Another caller can win between the initial snapshot and new-session or respawn-pane.
    let current = find(wt, name);
    if current.as_ref().is_ok_and(|j| j.run.id != run.id && j.status.live()) { return Err(in_use()); }
    started?;
    current.and_then(|j| if j.run.id == run.id { Ok(j) } else { Err("job was replaced".into()) })
}

/// Close a job's terminal, whatever it is doing, if it still has this run.
pub(crate) fn close(j: &Job) -> Result<(), String> { apply(j, &format!("kill-pane -t {}", j.pane)) }

// tmux reuses a pane id on respawn. Compare the run and its liveness in
// the same command queue as the operation, before interrupting or clearing.
fn apply(j: &Job, command: &str) -> Result<(), String> {
    let dead = u8::from(!j.status.live());
    let test = format!("#{{&&:#{{==:#{{@mallee_run}},{}}},#{{==:#{{pane_dead}},{dead}}}}}", j.run.id);
    let out = tmux::run(&["if-shell", "-F", "-t", &j.pane, &test, command, "display-message -p changed"])?;
    if out.trim().is_empty() { Ok(()) } else { Err("job changed. Check mallee jobs again".into()) }
}

/// Capture the visible screen without copying a long-running server's entire history.
pub fn preview(j: &Job) -> Result<String, String> {
    output(j, "0")
}

pub(crate) fn output(j: &Job, start: &str) -> Result<String, String> {
    let out = tmux::run(&[
        "capture-pane",
        "-p",
        "-J",
        "-S",
        start,
        "-t",
        &j.pane,
        ";",
        "display-message",
        "-p",
        "-t",
        &j.pane,
        "#{version}\t#{pane_dead}\t#{@mallee_job}",
    ])?;
    let (text, info) = out.trim_end().rsplit_once('\n').ok_or("job no longer available")?;
    let (version, rest) = info.split_once('\t').ok_or("job no longer available")?;
    let (dead, tag) = rest.split_once('\t').ok_or("job no longer available")?;
    if serde_json::from_str::<Run>(tag).ok().as_ref() != Some(&j.run) {
        return Err("job was replaced".into());
    }
    // tmux 3.2 pads joined lines and has no remain-on-exit-format to suppress the final banner.
    if matches!(version, "3.2" | "3.2a") {
        let mut lines: Vec<_> = text.lines().map(str::trim_end).collect();
        if dead == "1" && lines.last().is_some_and(|s| s.starts_with("Pane is dead (") && s.ends_with(')')) {
            lines.pop();
        }
        return Ok(lines.join("\n").trim_end_matches('\n').to_owned());
    }
    Ok(text.trim_end_matches('\n').to_owned())
}

fn wait(mut j: Job, ready: Option<&str>, timeout: u64) -> Result<i32, String> {
    let start = Instant::now();
    loop {
        let row = tmux::run(&["display-message", "-p", "-t", &j.pane, FORMAT])?;
        j = Job::parse(row.trim_end())
            .filter(|now| now.run == j.run && now.pane == j.pane)
            .ok_or("job was cleared or replaced")?;
        if !j.status.live() {
            if ready.is_some() {
                return Err(format!("{} ended before it was ready ({})", j.run.name, j.status.label()));
            }
            println!("{} {}", j.run.name, j.status.label());
            return Ok(if let Status::Exited(code) = j.status { code } else { 1 });
        }
        if let Some(needle) = ready
            && output(&j, "-")?.contains(needle)
        {
            apply(&j, &format!("set-option -p -t {} @mallee_ready 1", j.pane))?;
            println!("{} ready", j.run.name);
            return Ok(0);
        }
        if start.elapsed() >= Duration::from_secs(timeout) {
            return Err(format!(
                "{} still running after {timeout}s. Run mallee logs {} to inspect it",
                j.run.name, j.run.name
            ));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub fn run(args: &[String]) -> Result<i32, String> {
    let cmd = Jobs::parse_from(std::iter::once("mallee").chain(args.iter().map(String::as_str)));
    let wt = crate::sub::root()?;
    match cmd {
        Jobs::Run {
            name,
            cwd,
            keys,
            ready,
            wait: block,
            timeout,
            command,
        } => {
            if ready.as_deref() == Some("") {
                return Err("--ready needs text".into());
            }
            let j = launch(&wt, &name, cwd.as_deref(), &keys, &command)?;
            if block || ready.is_some() {
                return wait(j, ready.as_deref(), timeout);
            }
            println!("{name} started in {wt} · mallee logs {name} · mallee wait {name}");
        }
        Jobs::Wait { name, ready, timeout } => {
            if ready.as_deref() == Some("") {
                return Err("--ready needs text".into());
            }
            return wait(find(&wt, &name)?, ready.as_deref(), timeout);
        }
        Jobs::Logs { name, lines, .. } => {
            let out = output(&find(&wt, &name)?, "-")?;
            let skip = out.lines().count().saturating_sub(lines.unwrap_or(usize::MAX));
            for line in out.lines().skip(skip) {
                println!("{line}");
            }
        }
        Jobs::Jobs { all, json, run_id, action } => {
            if run_id.is_some() && action.is_none() { return Err("--run-id needs stop, clear or history".into()); }
            if all && matches!(action, Some(Action::Stop { .. })) {
                return Err("Stop a job from its own checkout without --all".into());
            }
            let target = |name: &str| {
                // The working directory can be gone. Keep output until the owner clears
                // that exact run, even when the same name exists in a surviving checkout.
                if all {
                    let id = run_id.as_ref().ok_or("Use --run-id from mallee jobs --all --json to select a single run")?;
                    return list()?.into_iter().find(|j| j.run.name == name && &j.run.id == id)
                        .ok_or_else(|| format!("No matching run of {name}. Check mallee jobs --all --json"));
                }
                current(&wt, name, run_id.as_deref())
            };
            let jobs = match action {
                None => list()?.into_iter().filter(|j| all || j.run.wt == wt).collect(),
                Some(Action::History { name }) => history(&target(&name)?)?,
                Some(Action::Stop { name }) => {
                    stop(&wt, &name, run_id.as_deref())?;
                    println!("sent Ctrl-C to {name}");
                    return Ok(0);
                }
                Some(Action::Clear { name }) => {
                    let j = target(&name)?;
                    if j.status.live() {
                        return Err(format!("{name} is running. Use mallee jobs stop {name} first"));
                    }
                    close(&j)?;
                    return Ok(0);
                }
            };
            if json {
                println!("{}", serde_json::to_string(&jobs).map_err(|e| e.to_string())?);
            } else {
                for j in jobs {
                    println!(
                        "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                        j.run.name,
                        j.status.label(),
                        j.run.owner,
                        j.run.program,
                        j.run.started,
                        j.run.wt,
                        j.run.branch.as_deref().unwrap_or("-"),
                        j.run.head.get(..10).unwrap_or("-"),
                        j.run.thread.as_deref().unwrap_or("-")
                    );
                }
            }
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_come_only_from_local_addresses() {
        assert_eq!(port_in("Local: http://localhost:5173/"), Some(5173));
        assert_eq!(port_in("ready on [::1]:8080"), Some(8080));
        // python3 -m http.server
        assert_eq!(port_in("Serving HTTP on 0.0.0.0 port 8123 (http://0.0.0.0:8123/) ..."), Some(8123));
        assert_eq!(port_in("Local: http://localhost:5173/\nrestarted\nLocal: http://localhost:5174/"), Some(5174));
        assert_eq!(port_in("Local: http://localhost:5173/\nError: connect ECONNREFUSED 127.0.0.1:8080\npostgres at localhost:5432"), Some(5173));
        assert_eq!(
            port_in(
                "http://other:8000/localhost:9999 127.0.0.1:0 localhost:65536 evil.localhost:88 localhost:4555@host"
            ),
            None
        );
    }
}
