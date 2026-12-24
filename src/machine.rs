//! A project can live at a different path on each machine. mallee-machines keeps the SSH targets.
pub use mallee_machines::{Examined, Machine, Reach, ReachState};
use mallee_machines::{Error, Failure, Store};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

type Roots = BTreeMap<String, BTreeMap<String, String>>;

fn file() -> PathBuf {
    mallee_machines::run::mallee_home().with_file_name("mallee").join("machine-roots.json")
}

/// What a send says when some of its words may already be there: not to be sent again unseen.
pub const MAYBE_SENT: &str = "may already be";

/// A machine ssh could not reach when it was last asked. Its words (`to_string`) are for a person.
#[derive(Debug, Clone, PartialEq)]
pub struct Offline {
    pub machine: String,
    /// when it last answered (seconds since 1970), None when it never has
    pub last_seen: Option<u64>,
    /// when ssh last failed to reach it: how fresh this is
    pub checked: u64,
}

impl std::fmt::Display for Offline {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} is offline.", self.machine)?;
        let Some(seen) = self.last_seen else { return Ok(()) };
        let (n, unit) = match now().saturating_sub(seen) {
            s if s < 60 => return f.write_str(" Last seen just now."),
            s if s < 3600 => (s / 60, "minute"),
            s if s < 86400 => (s / 3600, "hour"),
            s => (s / 86400, "day"),
        };
        write!(f, " Last seen {n} {unit}{} ago.", if n == 1 { "" } else { "s" })
    }
}

impl From<Offline> for String {
    fn from(o: Offline) -> String { o.to_string() }
}

/// What ssh last found at a target, kept for every mallee here. By target and not by machine: a name can
/// be given to another host, and a pane opened before that is still on the old one. In milliseconds
/// since 1970, `lost` set while it is offline.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Found {
    seen: Option<u64>,
    lost: Option<u64>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn now() -> u64 { now_ms() / 1000 }

fn found_file(ssh: &str) -> PathBuf {
    crate::config_file("reach").join(crate::hex(ssh.as_bytes()))
}

fn found(ssh: &str) -> Found {
    let read = || {
        let file = std::fs::File::open(found_file(ssh)).ok()?;
        file.lock_shared().ok()?;
        serde_json::from_reader(file).ok()
    };
    read().unwrap_or_default()
}

/// Kept: whether ssh reached the target, `at` when. The later of two wins, whichever ends first.
fn note(ssh: &str, reached: bool, at: u64) {
    let write = || -> Result<(), Box<dyn std::error::Error>> {
        use std::io::{Seek, Write};
        std::fs::create_dir_all(crate::config_file("reach"))?;
        let mut file = std::fs::File::options().read(true).write(true).create(true).truncate(false).open(found_file(ssh))?;
        file.lock()?;
        let mut f: Found = serde_json::from_reader(&file).unwrap_or_default();
        if reached {
            f.seen = f.seen.max(Some(at));
            f.lost = f.lost.filter(|t| *t > at);
        } else if f.seen.max(f.lost).is_none_or(|t| t <= at) { f.lost = Some(at) }
        file.rewind()?;
        file.set_len(0)?;
        file.write_all(&serde_json::to_vec(&f)?)?;
        Ok(())
    };
    if let Err(e) = write() { crate::session::log(format!("keep how {ssh} was found: {e}")); }
}

/// It answers now (a line of its stream came).
pub(crate) fn answered(ssh: &str) { note(ssh, true, now_ms()); }

fn offline(machine: &str, ssh: &str) -> Option<Offline> {
    let f = found(ssh);
    f.lost.map(|t| Offline { machine: machine.into(), last_seen: f.seen.map(|s| s / 1000), checked: t / 1000 })
}

/// Whether a machine can take a message now, else why not ("" and "local" are this computer). For a
/// thread, `Pane::can_send`, which knows the host its pane is on. Never waits: it is what ssh last
/// found, by any mallee here (`Offline::checked` says when), and a machine never asked is not offline.
/// Anything there that answers clears it. Asked of one found offline over 30s ago, it has it looked at
/// again in the background, so a screen that keeps asking sees it come back. A send does not trust it:
/// it asks ssh itself (`ask_now`).
pub fn can_send(machine: &str) -> Result<(), Offline> {
    if matches!(machine, "" | "local") { return Ok(()); }
    target(machine).map_or(Ok(()), |m| known(machine, &m.ssh))
}

pub(crate) fn known(machine: &str, ssh: &str) -> Result<(), Offline> {
    let Some(off) = offline(machine, ssh) else { return Ok(()) };
    look_again(ssh, off.checked, Duration::from_secs(30));
    Err(off)
}

/// Looks at a machine in the background when the last look (seconds since 1970) is `after` ago.
fn look_again(ssh: &str, last: u64, after: Duration) {
    static LOOKED: std::sync::Mutex<BTreeMap<String, std::time::Instant>> = std::sync::Mutex::new(BTreeMap::new());
    if now().saturating_sub(last) < after.as_secs() { return; }
    // one look at a time, and no sooner after one that came to nothing
    let mut looked = LOOKED.lock().unwrap_or_else(|e| e.into_inner());
    if looked.get(ssh).is_none_or(|t| t.elapsed() >= after) {
        looked.insert(ssh.into(), std::time::Instant::now());
        let ssh = ssh.to_string();
        std::thread::spawn(move || drop(probe(&ssh)));
    }
}

/// The same, asked of ssh now: for a send, off any screen's thread. A slow answer changes nothing.
pub(crate) fn ask_now(machine: &str, ssh: &str) -> Result<(), Offline> {
    if probe(ssh).is_ok() { return Ok(()); }
    offline(machine, ssh).map_or(Ok(()), Err)
}

/// How long the machine takes to answer, asked on the connection a run there just left open.
pub(crate) fn round_trip(ssh: &str) -> Option<u64> {
    let began = std::time::Instant::now();
    probe(ssh).ok().map(|()| began.elapsed().as_millis() as u64)
}

/// `true` run at a target, and what that says of it kept: on the connection mallee shares when there is
/// one, given 2s, for that outlives the machine's network and would only hang; else on a new one.
fn probe(ssh: &str) -> Result<(), Error> {
    let prefix = mallee_machines::Where::of(ssh).prefix();
    let Some((binary, rest)) = prefix.split_first() else { return Ok(()) };
    let run = |before: &[&str], after: &[&str], secs: u64| {
        let args: Vec<&str> = before.iter().copied().chain(rest.iter().map(String::as_str)).chain(after.iter().copied()).collect();
        let mut tool = mallee_machines::Tool::new(mallee_machines::Where::Here, binary);
        tool.within = Some(Duration::from_secs(secs));
        tool.capture(&args).map(|_| ())
    };
    let shared = run(&[], &["-O", "check"], 2).is_ok();
    if shared {
        if run(&[], &["--", "true"], 2).is_ok() { note(ssh, true, now_ms()); return Ok(()); }
        // what is still on it goes on, and the next command opens another
        let _ = run(&[], &["-O", "stop"], 2);
    }
    let began = now_ms();
    // over ssh's own limit for connecting (6s an address), so only a slow machine takes this long
    let ran = run(if shared { &["-o", "ControlPath=none"] } else { &[] }, &["--", "true"], 20);
    match &ran {
        Ok(()) => note(ssh, true, now_ms()),
        Err(Error::Failed(Failure { code: Some(code), stderr, .. })) => match mallee_machines::reached(*code, stderr) {
            Some(true) => note(ssh, true, now_ms()),
            Some(false) => note(ssh, false, began),
            None => {}
        },
        Err(_) => {}
    }
    ran
}

/// Why a run on a machine mallee knows failed, when that is because it is offline.
pub(crate) fn why_offline(m: &Machine, e: &Error) -> Option<String> {
    let lost = matches!(e, Error::TooLong(_) | Error::Failed(Failure { code: Some(255), .. }));
    offline(&m.name, &m.ssh).filter(|_| lost && target(&m.name).is_ok()).map(String::from)
}

pub fn list() -> Result<Vec<Machine>, String> {
    Store::mallee().all()
}

/// A machine forgotten here: its target, its folder for each project and when it was last seen. It is not
/// asked, and what is on it stays. Not while a sub started from here is on it: that would lose its machine.
pub fn remove(name: &str) -> Result<String, String> {
    let store = Store::mallee();
    let all = store.all()?;
    let Some(m) = all.iter().find(|m| m.name == name && name != mallee_machines::LOCAL) else {
        return Err(format!("{name} is not a machine mallee knows"));
    };
    if let Some(sub) = crate::mux::try_all_panes()?.iter().find(|p| p.machine == name) {
        return Err(format!("{}, a sub started from here, runs on {name}. Stop it first", sub.name));
    }
    let mut folders = roots()?;
    folders.retain(|_, on| { on.remove(name); !on.is_empty() });
    keep_roots(&folders)?;
    store.remove(name)?;
    // (another name for the same host still goes by it)
    if !all.iter().any(|o| o.name != name && o.ssh == m.ssh) { let _ = std::fs::remove_file(found_file(&m.ssh)); }
    Ok(format!("Removed {name}. What is on it stays as it is"))
}

/// Default machine name from an SSH target (`dev@lab` -> `lab`, `box` -> `box`).
pub fn default_name(ssh: &str) -> String {
    let host = ssh.trim().rsplit_once('@').map_or(ssh.trim(), |(_, h)| h);
    let host = host.trim_start_matches('[').split(']').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    host.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')).collect()
}

pub fn validate_name(name: &str) -> Result<(), String> {
    if name == "local" || !name.starts_with(|c: char| c.is_ascii_alphanumeric()) || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
        return Err("Choose a machine name using letters, digits, dots, - or _, a letter or digit first".into());
    }
    Ok(())
}

pub fn validate_ssh(ssh: &str) -> Result<(), String> {
    let host = ssh.rsplit_once('@').map_or(ssh, |(_, h)| h);
    // ssh takes no port here: it would look up a host of that name. (An IPv6 address has more colons.)
    if host.contains("]:") || host.matches(':').count() == 1 {
        return Err("Use an SSH alias or user@host. A port goes in ~/.ssh/config".into());
    }
    if host.is_empty() || ssh.starts_with('-') || host.starts_with('-') || !ssh.bytes().all(|b| b.is_ascii_alphanumeric() || b"@.-_:[]%".contains(&b)) {
        return Err("Use an SSH alias or user@host".into());
    }
    Ok(())
}

/// Result of testing an SSH target before saving it.
#[derive(Debug, Clone)]
pub struct Probe {
    pub name: String,
    pub ssh: String,
    pub examined: Examined,
    pub engine: Option<String>,
    pub has_mallee: bool,
    pub has_tmux: bool,
}

/// Probe an SSH target with latency, reach diagnostics, and tool detection.
pub fn examine(ssh: &str) -> Result<Probe, String> {
    let ssh = ssh.trim();
    validate_ssh(ssh)?;
    let name = default_name(ssh);
    validate_name(&name)?;
    let machine = Machine { name: name.clone(), ssh: ssh.to_string(), engine: None };
    let examined = mallee_machines::reach::examine(
        &machine,
        &["mallee", "tmux", "podman", "docker"],
        None,
        Some(Duration::from_secs(6)),
    );
    let engine = examined
        .tools
        .get("podman")
        .and_then(Clone::clone)
        .or_else(|| examined.tools.get("docker").and_then(Clone::clone));
    let has_mallee = examined.tools.get("mallee").is_some_and(Option::is_some);
    let has_tmux = examined.tools.get("tmux").is_some_and(Option::is_some);
    Ok(Probe { name, ssh: ssh.to_string(), examined, engine, has_mallee, has_tmux })
}

/// Save a validated machine into mallee's runtimes store without re-probing.
pub fn save(name: &str, ssh: &str, engine: Option<String>) -> Result<String, String> {
    validate_name(name)?;
    validate_ssh(ssh)?;
    let store = Store::mallee();
    if store.all()?.iter().any(|other| other.name == name) {
        return Err(format!("{name} already exists. Choose another name or check the existing machine"));
    }
    store.add(Machine { name: name.into(), ssh: ssh.into(), engine })?;
    Ok(format!("Connected to {name}"))
}

fn roots() -> Result<Roots, String> {
    match std::fs::read(file()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Roots::new()),
        Err(e) => Err(e.to_string()),
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("Check {}: {e}", file().display())),
    }
}

pub fn folder(root: &str, name: &str) -> Result<String, String> { folder_known(root, name).map(|(dir, _)| dir) }

/// And whether that was said (`machine map`): else it is only where the project would be.
pub(crate) fn folder_known(root: &str, name: &str) -> Result<(String, bool), String> {
    let mappings = roots()?;
    let mapped = |path: &str| mappings.get(path).and_then(|r| r.get(name));
    if let Some(path) = mapped(root) { return Ok((path.clone(), true)); }
    // A linked checkout exists only here. The other machine has the main repository, which is also
    // what `machine map` records.
    let main = if Path::new(root).join(".git").is_file() {
        mallee_branches::Repo::open(Path::new(root)).ok().map(|r| r.root.to_string_lossy().into_owned())
    } else { None };
    let root = main.as_deref().unwrap_or(root);
    if let Some(path) = mapped(root) { return Ok((path.clone(), true)); }
    let home = std::env::var("HOME").unwrap_or_default();
    match root.strip_prefix(&home).filter(|s| !home.is_empty() && (s.is_empty() || s.starts_with('/'))) {
        Some(rel) => Ok((format!("~{rel}"), false)),
        None => Ok((root.to_string(), false)),
    }
}

pub fn target(name: &str) -> Result<Machine, String> {
    let m = Store::mallee().get(name)?;
    if m.ssh.is_empty() || m.ssh.starts_with('-') || m.ssh.contains(char::is_whitespace) {
        return Err(format!("Check the SSH target for {name}"));
    }
    Ok(m)
}

/// How long a line run on a machine is given.
pub(crate) const WITHIN: Duration = Duration::from_secs(15);

/// A line run on a machine, saying in `Err` whether the line itself started.
pub(crate) fn request_checked(m: &Machine, line: &str) -> Result<String, (Error, bool)> { request_within(m, line, WITHIN) }

pub(crate) fn request_within(m: &Machine, line: &str, within: Duration) -> Result<String, (Error, bool)> {
    probe(&m.ssh).map_err(|e| (e, false))?;
    let ran = mallee_machines::machines::run(&m.at(), &["sh", "-c", line], Some(within));
    // gone meanwhile, or what the line itself said: only ssh's own word is that it is offline
    if matches!(ran, Err(Error::TooLong(_) | Error::Failed(Failure { code: Some(255), .. }))) { let _ = probe(&m.ssh); }
    ran.map_err(|e| (e, true))
}

/// A line run on a machine. It is looked for first, so one gone is said at once and not after the 15s.
pub(crate) fn request(m: &Machine, line: &str) -> Result<String, Error> {
    request_checked(m, line).map_err(|(e, _)| e)
}

fn query(m: &Machine, line: &str) -> Result<String, String> {
    request(m, line).map_err(|e| why_offline(m, &e).unwrap_or_else(|| match e.exit_code() {
        127 => format!("Install mallee on {}", m.name),
        255 => format!("Check SSH for {}: {e}", m.name),
        _ => e.to_string(),
    }))
}

pub use mallee_machines::PATH;

pub fn add(name: &str, ssh: &str) -> Result<String, String> {
    validate_name(name)?;
    validate_ssh(ssh)?;
    let store = Store::mallee();
    if store.all()?.iter().any(|other| other.name == name) {
        return Err(format!("{name} already exists. Choose another name or check the existing machine"));
    }
    let m = Machine { name: name.into(), ssh: ssh.into(), engine: None };
    let engine = query(&m, &format!("{PATH}; command -v podman || command -v docker || true"))?;
    let engine = engine.lines().next().filter(|s| !s.is_empty()).map(str::to_owned);
    save(name, ssh, engine)
}

/// A folder on a machine as one shell word, only a leading ~ expanded.
fn word(path: &str) -> Result<String, String> {
    if path.contains(char::is_control) { return Err("Invalid checkout path".into()); }
    if path == "~" { Ok("\"$HOME\"".into()) }
    else if let Some(rel) = path.strip_prefix("~/") { Ok(format!("\"$HOME\"/{}", super::quote(rel))) }
    else if Path::new(path).is_absolute() { Ok(super::quote(path)) }
    else { Err("Use an absolute path or ~/folder on the machine".into()) }
}

pub(crate) fn cd(path: &str) -> Result<String, String> {
    let word = word(path)?;
    let gone = super::quote(&format!("This project is not in {path} there. Clone it to that folder, or say where it is with `mallee machine map`"));
    Ok(format!("cd {word} 2>/dev/null || {{ echo {gone} >&2; exit 2; }}; prefix=$(git rev-parse --show-prefix) && [ -z \"$prefix\" ] && git rev-parse --is-inside-work-tree | grep -qx true || {{ echo 'Choose the root of a Git checkout' >&2; exit 3; }}"))
}

pub fn in_repo(name: &str, path: &str, line: &str) -> Result<String, String> {
    let (m, cmd) = repo_command(name, path, line)?;
    query(&m, &cmd)
}

pub(crate) fn repo_command(name: &str, path: &str, line: &str) -> Result<(Machine, String), String> {
    Ok((target(name)?, format!("{PATH}; {}; {line}", cd(path)?)))
}

pub fn check(root: &str, name: &str, path: &str) -> Result<String, String> {
    let guard = project_guard(root)?;
    let result = in_repo(name, path, &format!("{guard}; command -v tmux >/dev/null || {{ echo 'Install tmux' >&2; exit 4; }}; mallee worktrees --json ."))?;
    let list: Vec<serde_json::Value> = serde_json::from_str(&result).map_err(|_| "Check the remote Mallee version")?;
    if list.is_empty() { return Err(format!("No worktrees at {path}")); }
    Ok(format!("{name} · {path} · {} worktrees", list.len()))
}

/// Check inferred paths as well as saved mappings. Share one history walk across a scan's hosts.
pub fn project_guard(root: &str) -> Result<String, String> {
    let history = std::process::Command::new("git").args(["rev-list", "--first-parent", "--max-parents=0", "HEAD"])
        .current_dir(root).output().map_err(|e| e.to_string())?;
    let base = std::str::from_utf8(&history.stdout).map_err(|e| e.to_string())?.trim();
    if !history.status.success() || base.is_empty() || !base.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Could not identify the project history".into());
    }
    Ok(format!("git cat-file -e '{base}^{{commit}}' 2>/dev/null || {{ echo 'No shared history. Check the repository or fetch missing history' >&2; exit 1; }}"))
}

pub fn verify(root: &str, name: &str, dir: &str) -> Result<(), String> {
    in_repo(name, dir, &project_guard(root)?).map(|_| ())
}

/// Commits here pushed over ssh into a repository on a machine, never through its origin.
pub(crate) fn push(root: &str, m: &Machine, dir: &str, from: &str, to: &str) -> Result<(), String> {
    // git's address of it: under the home there, as ssh takes a path with no leading /
    let url = format!("{}:{}", m.ssh, dir.strip_prefix("~/").unwrap_or(dir));
    let out = std::process::Command::new("git").args(["push", "--quiet", &url, &format!("{from}:{to}")]).current_dir(root).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().into()) }
}

/// The repository's checkout on a machine, made when its folder is not there yet: from the commits
/// here, over ssh, so the machine needs no sign-in to the origin.
pub fn ensure(root: &str, m: &Machine, dir: &str) -> Result<(), String> {
    let to = word(dir)?;
    let line = format!("{PATH}; command -v mallee >/dev/null || exit 127; [ -e {to} ] && echo there || echo missing");
    if query(m, &line)?.trim() == "there" { return verify(root, &m.name, dir); }
    let repo = mallee_branches::Repo::open(Path::new(root))?;
    let base = repo.base();
    let (from, branch) = if base.is_empty() { ("HEAD", "main") } else { (base.as_str(), base.strip_prefix("origin/").unwrap_or(&base)) };
    let origin = std::process::Command::new("git").args(["remote", "get-url", "origin"]).current_dir(root).output().map_err(|e| e.to_string())?;
    let origin = without_login(String::from_utf8_lossy(&origin.stdout).trim());
    // Built beside its place and moved there whole: a broken connection leaves no half checkout to find.
    let stage = format!("{dir}.mallee-{}", std::process::id());
    let at = word(&stage)?;
    let remote = if origin.is_empty() { String::new() } else { format!(" && git -C {at} remote add origin {}", super::quote(&origin)) };
    let made = query(m, &format!("git init -q {at}{remote}"))
        .and_then(|_| push(root, m, &stage, &format!("{from}^{{commit}}"), &format!("refs/remotes/origin/{branch}")))
        .and_then(|_| {
            let b = super::quote(branch);
            let line = format!("git -C {at} checkout -q -b {b} refs/remotes/origin/{b} && [ ! -e {to} ] && mv {at} {to}");
            // a large tree takes longer to write than a question to answer
            mallee_machines::machines::run(&m.at(), &["sh", "-c", &line], Some(Duration::from_secs(300))).map_err(|e| e.to_string())
        });
    if let Err(e) = made {
        let _ = query(m, &format!("rm -rf {at}"));
        return Err(format!("{dir} could not be made on {}: {e}", m.name));
    }
    Ok(())
}

/// An http(s) address without the name and token it may carry: those stay on this machine.
fn without_login(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme @ ("http" | "https"), rest)) => {
            let host = rest.split('/').next().unwrap_or_default();
            format!("{scheme}://{}", &rest[host.rfind('@').map_or(0, |i| i + 1)..])
        }
        _ => url.into(),
    }
}

pub fn map(root: &str, name: &str, path: Option<&str>) -> Result<String, String> {
    let note = match path {
        Some(dir) => {
            check(root, name, dir)?
        }
        None => format!("Using the default path for {name}"),
    };
    let mut all = roots()?;
    if let Some(dir) = path {
        all.entry(root.into()).or_default().insert(name.into(), dir.into());
    } else if let Some(paths) = all.get_mut(root) {
        paths.remove(name);
        if paths.is_empty() { all.remove(root); }
    }
    keep_roots(&all)?;
    Ok(note)
}

fn keep_roots(all: &Roots) -> Result<(), String> {
    let file = file();
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, serde_json::to_vec_pretty(all).map_err(|e| e.to_string())?)
        .and_then(|_| std::fs::rename(tmp, file)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remote_paths_are_literal_after_expanding_only_home() {
        assert!(cd("~/Code/Jo's $app").unwrap().starts_with("cd \"$HOME\"/'Code/Jo'\\''s $app' 2>/dev/null || {"));
        assert!(cd("/one two").unwrap().starts_with("cd '/one two' 2>/dev/null || {"));
        assert!(cd("other").is_err());
        // a folder that is not there is said in words, not the shell's
        let gone = std::process::Command::new("sh").args(["-c", &cd("/no such/Jo's shop").unwrap()]).output().unwrap();
        let said = String::from_utf8_lossy(&gone.stderr);
        assert!(gone.status.code() == Some(2) && said.starts_with("This project is not in /no such/Jo's shop there. Clone it") && said.lines().count() == 1, "{said}");
        assert_eq!(without_login("https://me:secret@example.com/a@b.git"), "https://example.com/a@b.git");
        assert_eq!(without_login("git@example.com:a/b.git"), "git@example.com:a/b.git");
        assert!(add("local", "somewhere").is_err());
        assert!(add("lab", "-V").is_err());
    }

    #[test]
    fn offline_is_only_sshs_last_word_and_the_latest_look_at_that_host() {
        use mallee_machines::reached;
        let gone = "ssh: connect to host mini port 22: No route to host";
        for (code, said, is) in [
            (255, format!("{gone}\r\n"), Some(false)),
            (255, "ssh: Could not resolve hostname mini: nodename nor servname provided".into(), Some(false)),
            (255, format!("{gone}\nkex_exchange_identification: Connection closed by remote host\nConnection closed by UNKNOWN port 65535"), Some(false)),
            // one address of two, and the other let nobody in
            (255, format!("{gone}\nme@mini: Permission denied (publickey)."), Some(true)),
            (255, format!("{gone}\nkex_exchange_identification: read: Connection reset by peer"), None),
            (255, "Connection timed out during banner exchange".into(), None),
            (255, "it failed".into(), None),
            (1, gone.into(), Some(true)),
        ] { assert_eq!(reached(code, &said), is, "{said}"); }
        if std::env::var_os("MALLEE_TEST_REACH").is_some() {
            let up = |ssh: &str| known("mini", ssh).is_ok();
            assert!(up("old"), "never asked");
            note("old", false, 5_000);
            assert!(!up("old") && up("new"), "the name on another host says nothing of it");
            // a look begun before the last one, ending after it
            note("old", true, 9_000);
            note("old", false, 8_000);
            assert!(up("old"));
            note("old", false, 10_000);
            note("old", true, 9_500);
            assert_eq!(known("mini", "old").unwrap_err(), Offline { machine: "mini".into(), last_seen: Some(9), checked: 10 });
            // many at once lose nothing
            std::thread::scope(|s| for n in 0..32 { s.spawn(move || note("busy", n % 2 == 0, 1_000 + n)); });
            let f = found("busy");
            assert_eq!((f.seen, f.lost), (Some(1_030), Some(1_031)));
            assert_eq!((can_send("other"), can_send(""), can_send("local")), (Ok(()), Ok(()), Ok(())));
            return;
        }
        let said = |ago: u64| Offline { machine: "mini".into(), last_seen: Some(now() - ago), checked: now() }.to_string();
        assert_eq!(said(2 * 86400 + 60), "mini is offline. Last seen 2 days ago.");
        assert_eq!(said(3700), "mini is offline. Last seen 1 hour ago.");
        assert_eq!(said(5), "mini is offline. Last seen just now.");
        let dir = tempfile::tempdir().unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", std::thread::current().name().unwrap()])
            .env("MALLEE_TEST_REACH", "1").env("XDG_CONFIG_HOME", dir.path()).env("HOME", dir.path()).output().unwrap();
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn default_name_strips_user_and_port_and_validation_guards_names() {
        assert_eq!(default_name("dev@lab"), "lab");
        assert_eq!(default_name("fedora"), "fedora");
        assert_eq!(default_name("dev@[10.0.0.5]"), "10.0.0.5");
        assert!(validate_name("local").is_err());
        assert!(validate_name("lab-1").is_ok());
        for name in ["-box", ".", "..", ".box", ""] { assert!(validate_name(name).is_err(), "{name}"); }
        for ssh in ["-oProxyCommand=x", "dev@-box", "dev@", "me@box.local:2222", "dev@[10.0.0.5]:22"] { assert!(validate_ssh(ssh).is_err(), "{ssh}"); }
        for ssh in ["dev@lab", "lab", "dev@[::1]", "dev@fe80::1%en0"] { assert!(validate_ssh(ssh).is_ok(), "{ssh}"); }
    }

    #[test]
    fn probe_save_list_seen_and_remove_work_with_a_fake_ssh_and_private_config() {
        use std::os::unix::fs::PermissionsExt;
        if std::env::var_os("MALLEE_TEST_MACHINE_ISOLATED").is_some() {
            let p = examine("dev@lab").unwrap();
            assert_eq!(p.name, "lab");
            assert_eq!(p.examined.reach.state, ReachState::Ok);
            assert!(p.has_mallee && p.has_tmux);
            let home = std::env::var("HOME").unwrap();
            assert_eq!(p.engine, Some(format!("{home}/there/.local/bin/podman")));
            assert_eq!(save(&p.name, &p.ssh, p.engine.clone()).unwrap(), "Connected to lab");
            assert!(save(&p.name, &p.ssh, None).is_err());
            assert_eq!(list().unwrap().len(), 1);
            // Each is said as it answers, timed only for who shows it, and only where mallee answered there.
            // The project asked about is one made here: a copy of the source need not be a git repository. Outside HOME, so
            // that it lies at the same path on the made-up machine.
            let shop = tempfile::tempdir().unwrap();
            let project = shop.path().to_str().unwrap().to_owned();
            for args in [&["init", "-q"][..], &["-c", "user.name=shop", "-c", "user.email=shop@example.invalid", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "start"]] {
                assert!(std::process::Command::new("git").args(args).current_dir(&project).status().unwrap().success());
            }
            let calls = || std::fs::read_to_string(format!("{home}/calls")).unwrap().lines().count();
            let ask = |timed| {
                let (before, mut said) = (calls(), vec![]);
                crate::alone::each_machine(&project, timed, |i, m| said.push((i, m)));
                assert_eq!((said.len(), said[0].0, said[0].1.name.as_str(), said[0].1.answers), (1, 0, "lab", Some(true)));
                (calls() - before, said[0].1.latency_ms.is_some())
            };
            let (untimed, timed) = (ask(false), ask(true));
            assert!(!untimed.1 && timed.1 && timed.0 > untimed.0, "{untimed:?} {timed:?}");
            std::fs::write(format!("{home}/there/.local/bin/mallee"), "#!/bin/sh\nexit 2\n").unwrap();
            assert_eq!(ask(true), untimed, "timed though mallee did not answer there");

            // Forgotten: its target, its folders and when it was seen, with nothing asked of it.
            save("other", "dev@other", None).unwrap();
            let folders = [("/a", vec![("lab", "~/a"), ("other", "~/b")]), ("/c", vec![("lab", "~/c")])];
            let folders: Roots = folders.into_iter().map(|(root, on)| (root.into(), on.into_iter().map(|(m, d)| (m.into(), d.into())).collect())).collect();
            keep_roots(&folders).unwrap();
            assert!(found("dev@lab").seen.is_some());
            let asked = calls();
            remove("lab").unwrap();
            assert_eq!(calls(), asked);
            assert_eq!(list().unwrap().iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["other"]);
            assert_eq!(serde_json::to_string(&roots().unwrap()).unwrap(), r#"{"/a":{"other":"~/b"}}"#);
            assert!(!found_file("dev@lab").exists());
            assert!(remove("lab").is_err() && remove("local").is_err());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let ssh = bin.join("ssh");
        std::fs::write(
            &ssh,
            // runs what it is asked, with the bare PATH ssh has there
            "#!/bin/sh\necho x >>\"$HOME/calls\"\nwhile [ $# -gt 0 ]; do case \"$1\" in -o) shift 2;; -*) shift;; *) break;; esac; done\nshift; [ \"$1\" = -O ] && exit 1; [ \"$1\" = -- ] && shift\nHOME=$HOME/there PATH=/usr/bin:/bin; export HOME PATH; cd; exec sh -c \"$*\"\n",
        )
        .unwrap();
        let there = dir.path().join("there/.local/bin");
        std::fs::create_dir_all(&there).unwrap();
        for tool in ["mallee", "tmux", "podman"] {
            std::fs::write(there.join(tool), "#!/bin/sh\necho '[]'\n").unwrap();
            std::fs::set_permissions(there.join(tool), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env("MALLEE_TEST_MACHINE_ISOLATED", "1")
            .env("XDG_CONFIG_HOME", dir.path().join("config"))
            .env("HOME", dir.path())
            .env("TMUX_TMPDIR", dir.path())
            .env_remove("TMUX")
            .env_remove("MALLEE_MUX_TMUX_SOCKET")
            .env("PATH", path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
}
