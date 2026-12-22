//! Reaching a machine: whether it answers, how long it takes, what system and tools it has, and
//! how busy it is.

use crate::machines::{Machine, run};
use crate::run::{Error, Where, first_line};
use serde::Serialize;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// What asking a machine came to.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReachState {
    Ok,
    /// could not connect: it is off, its name does not resolve, it timed out
    Unreachable,
    /// connected and was refused, or wanted a key accepted or a password typed
    NeedsLogin,
    /// reached, and what was run there failed
    Failed,
}

/// Whether a machine could be asked; when not, what is wrong in a line and the step that puts
/// it right.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Reach {
    pub state: ReachState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// what works now and will not go on working
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Warning>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Warning {
    pub name: String,
    pub detail: String,
    pub fix: String,
}

/// How ssh exits when it is ssh that failed, and not the command it ran.
const SSH_FAILED: i32 = 255;

/// What ssh says, in lower case, when it reached the machine and was not let in.
const LOGIN_SIGNS: &[&str] = &[
    "permission denied", "host key verification failed", "too many authentication failures",
    "authenticity of host", "no supported authentication methods", "passphrase", "password",
    "agent refused operation", "keyring", "sign_and_send_pubkey", "remote host identification has changed",
];

/// What ssh says, in lower case, when it could not get to the machine at all.
const UNREACHED: &[&str] = &["ssh: connect to host", "ssh: could not resolve hostname", "stdio forwarding failed"];

/// Whether ssh got to the machine, by how a run there ended: None when that does not say (a
/// connection lost on the way, a handshake cut short). ssh's last word counts: it says of one address
/// that it cannot be reached and goes on to the next. A command there can print such a line too, so
/// ask with one that prints nothing (`true`).
pub fn reached(code: i32, stderr: &str) -> Option<bool> {
    if code != SSH_FAILED { return Some(true); }
    let said = stderr.to_lowercase();
    // behind a jump host, that its way through closed comes after why
    let last = said.lines().map(str::trim).rfind(|l| !l.is_empty() && !l.ends_with("closed by unknown port 65535")
        && *l != "kex_exchange_identification: connection closed by remote host")?;
    if UNREACHED.iter().any(|s| last.starts_with(s)) { Some(false) }
    else { LOGIN_SIGNS.iter().any(|s| last.contains(s)).then_some(true) }
}

impl Reach {
    fn ok() -> Reach {
        Reach { state: ReachState::Ok, detail: None, fix: None, warnings: vec![] }
    }

    fn not(state: ReachState, detail: String, fix: Option<String>) -> Reach {
        Reach { state, detail: Some(detail), fix, warnings: vec![] }
    }
}

/// What a failed run on a machine means, and the step that fixes it: one match over the
/// protocols, for each says in its own way that it could not get there.
pub fn diagnose(machine: &Machine, err: &Error) -> Reach {
    let name = &machine.name;
    let said = match err {
        Error::TooLong(_) => {
            let (over, fix) = match machine.at() {
                Where::Here => (String::new(), None),
                Where::Ssh { target } => (" over ssh".into(), Some(format!("turn {name} on, or check its address with ssh {target}"))),
            };
            return Reach::not(ReachState::Unreachable, format!("{name} did not answer in time{over}"), fix);
        }
        Error::Halted => return Reach::not(ReachState::Failed, format!("{name}: halted"), None),
        Error::Failed(f) => f,
    };
    let first = first_line(said.stderr.trim()).to_string();
    match &said.at {
        Where::Ssh { target } if said.code == Some(SSH_FAILED) => {
            let first = first.strip_prefix(&format!("{target}: ")).unwrap_or(&first);
            let low = said.stderr.to_lowercase();
            if LOGIN_SIGNS.iter().any(|s| low.contains(s)) {
                Reach::not(ReachState::NeedsLogin, format!("{name} would not let ssh in: {first}"),
                    Some(format!("ssh {target} once in a terminal, to sign in and accept its key")))
            } else {
                let first = first.strip_prefix("ssh: ").unwrap_or(first);
                Reach::not(ReachState::Unreachable, format!("{name} cannot be reached over ssh: {first}"),
                    Some(format!("turn {name} on, or check its address with ssh {target}")))
            }
        }
        _ => Reach::not(ReachState::Failed, format!("{name} said: {first}"), None),
    }
}

/// A machine asked once: how it stands, how long the answer took, its system (`uname -sr`) and
/// where each tool asked about is on its PATH (None: it has none).
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Examined {
    pub reach: Reach,
    #[serde(serialize_with = "millis", rename = "took_ms")]
    pub took: Duration,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    pub tools: BTreeMap<String, Option<String>>,
    /// what the script asked to run in the same round trip printed (its stderr left out)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ran: Option<String>,
}

fn millis<S: serde::Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_u128(d.as_millis())
}

/// What a command on another machine needs first: over ssh its PATH leaves out where tools are installed.
pub const PATH: &str = r#"export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH""#;

/// Prints the system, `@@tool <name> <path>` for each tool, lingering on Linux, and after
/// `@@ran` what the script $1 printed.
const EXAMINE: &str = r#"script=$1; shift
uname -sr
for t in "$@"; do echo "@@tool $t $(command -v "$t" 2>/dev/null)"; done
[ "$(uname -s)" != Linux ] || loginctl show-user "$(id -un)" -p Linger 2>/dev/null
[ -z "$script" ] || { echo @@ran; sh -c "$script" 2>/dev/null; }
exit 0"#;

/// Ask a machine once, given `within` to answer, whether it is up, which of `tools` it has, and
/// what `script` (sh) prints there, in the same round trip.
pub fn examine(machine: &Machine, tools: &[&str], script: Option<&str>, within: Option<Duration>) -> Examined {
    let started = Instant::now();
    let line = format!("{PATH}; {EXAMINE}");
    let mut argv = vec!["sh", "-c", &line, "sh", script.unwrap_or("")];
    argv.extend(tools);
    let out = run(&machine.at(), &argv, within);
    let took = started.elapsed();
    let mut found: BTreeMap<String, Option<String>> = tools.iter().map(|t| (t.to_string(), None)).collect();
    let out = match out {
        Ok(out) => out,
        Err(e) => return Examined { reach: diagnose(machine, &e), took, system: None, tools: found, ran: None },
    };
    let (out, ran) = match out.split_once("@@ran") {
        Some((before, after)) => (before, Some(after.trim().to_string())),
        None => (out.as_str(), None),
    };
    let mut system = vec![];
    for line in out.lines() {
        if let Some(rest) = line.strip_prefix("@@tool ") {
            let (tool, path) = rest.split_once(' ').unwrap_or((rest, ""));
            found.insert(tool.into(), Some(path.trim().to_string()).filter(|p| !p.is_empty()));
        } else if !line.is_empty() && !line.starts_with("Linger=") {
            system.push(line);
        }
    }
    let mut reach = Reach::ok();
    reach.warnings = linger_warning(linger_said(out));
    Examined { reach, took, system: Some(system.join(" · ")).filter(|s| !s.is_empty()), tools: found, ran }
}

/// The yes or no in what `loginctl show-user -p Linger` printed.
pub fn linger_said(out: &str) -> Option<&str> {
    out.lines().find_map(|l| l.trim().strip_prefix("Linger="))
}

/// The warning for a no: the machine's user services stop when its person logs out.
pub fn linger_warning(said: Option<&str>) -> Vec<Warning> {
    match said {
        Some("no") => vec![Warning {
            name: "linger".into(),
            detail: "user services stop at logout, and what runs under them".into(),
            fix: "loginctl enable-linger".into(),
        }],
        _ => vec![],
    }
}

/// How busy a machine is. Sizes in GB; the disk is the one a folder is on.
#[derive(Serialize, Debug, Clone, PartialEq, Default)]
pub struct Health {
    pub load: [f64; 3],
    pub cores: u32,
    pub mem_used: f64,
    pub mem_total: f64,
    pub disk_used: f64,
    pub disk_total: f64,
    /// the TCP ports listened on, by the folder of the process that listens
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub ports: BTreeMap<String, Vec<u16>>,
}

/// Measures the machine it runs on, the disk of the folder $1, with what every Linux and macOS
/// has; one fact a line, a missing tool's line left out.
const PROBE: &str = r#"PATH="$PATH:/usr/sbin:/sbin"
cd "$1" 2>/dev/null || cd
df -Pk . | awk 'NR==2{printf "disk %.2f %.2f\n", ($2-$4)/1048576, $2/1048576}'
echo "load $(uptime | sed 's/.*load averages*: //; s/,//g')"
echo "cores $(getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu)"
if [ -r /proc/meminfo ]; then
	awk '/^MemTotal:/{t=$2} /^MemAvailable:/{a=$2} END{printf "mem %.2f %.2f\n", (t-a)/1048576, t/1048576}' /proc/meminfo
else
	total=$(sysctl -n hw.memsize)
	vm_stat | awk -v total="$total" '/page size of/{page=$8} /^Pages (active|wired down|occupied by compressor):/{used+=$NF} END{printf "mem %.2f %.2f\n", used*page/1073741824, total/1073741824}'
fi
listen=$(lsof -nP -iTCP -sTCP:LISTEN -Fpn 2>/dev/null) || listen=""
printf '%s\n' "$listen" | awk '/^p/{p=substr($0,2)} /^n/{n=$0; sub(/.*:/,"",n); print "listen", p, n}'
pids=$(printf '%s\n' "$listen" | sed -n 's/^p//p' | paste -sd, -)
[ -z "$pids" ] || lsof -a -d cwd -Fpn -p "$pids" 2>/dev/null | awk '/^p/{p=substr($0,2)} /^n/{print "cwd", p, substr($0,2)}'
true"#;

/// How busy it is where `at` says, with the disk `dir` is on (its home's when there is none).
// ponytail: measured each time; Go keeps here's for 10s for mallee serve's many asks, add if polled
pub fn health(at: &Where, dir: &str, within: Option<Duration>) -> Result<Health, Error> {
    Ok(parse_health(&run(at, &["sh", "-c", PROBE, "sh", dir], within)?))
}

fn parse_health(out: &str) -> Health {
    let mut h = Health::default();
    let mut listening: BTreeMap<&str, Vec<u16>> = BTreeMap::new();
    let mut cwd: BTreeMap<&str, &str> = BTreeMap::new();
    for line in out.lines() {
        let (word, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        let f: Vec<&str> = rest.split_whitespace().collect();
        let n = |i: usize| f.get(i).and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0);
        match word {
            "load" => h.load = [n(0), n(1), n(2)],
            "cores" => h.cores = n(0) as u32,
            "mem" => (h.mem_used, h.mem_total) = (n(0), n(1)),
            "disk" => (h.disk_used, h.disk_total) = (n(0), n(1)),
            "listen" if f.len() == 2 => {
                if let Ok(port @ 1..) = f[1].parse::<u16>() {
                    listening.entry(f[0]).or_default().push(port);
                }
            }
            "cwd" => {
                if let Some((pid, dir)) = rest.split_once(' ') {
                    cwd.insert(pid, dir);
                }
            }
            _ => {}
        }
    }
    for (pid, ports) in listening {
        if let Some(dir) = cwd.get(pid) {
            let kept = h.ports.entry(dir.to_string()).or_default();
            for p in ports {
                if !kept.contains(&p) {
                    kept.push(p);
                }
            }
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::Failure;

    fn ssh_failed(stderr: &str, code: i32) -> Error {
        Error::Failed(Failure { at: Where::of("box"), args: vec![], stderr: stderr.into(), code: Some(code) })
    }

    #[test]
    fn diagnose_tells_login_from_off_from_failed() {
        let m = Machine { name: "box".into(), ssh: "box".into(), engine: None };
        let login = diagnose(&m, &ssh_failed("box: Permission denied (publickey).", 255));
        assert_eq!((login.state, login.detail.as_deref()), (ReachState::NeedsLogin, Some("box would not let ssh in: Permission denied (publickey).")));
        let off = diagnose(&m, &ssh_failed("ssh: connect to host box port 22: Operation timed out", 255));
        assert_eq!(off.state, ReachState::Unreachable);
        assert_eq!(off.detail.as_deref(), Some("box cannot be reached over ssh: connect to host box port 22: Operation timed out"));
        assert_eq!(off.fix.as_deref(), Some("turn box on, or check its address with ssh box"));
        let prefixed = diagnose(&m, &ssh_failed("box: ssh: connect to host box port 22: Connection refused", 255));
        assert_eq!(prefixed.detail.as_deref(), Some("box cannot be reached over ssh: connect to host box port 22: Connection refused"));
        assert_eq!(prefixed.detail.unwrap().matches("ssh:").count(), 1);
        assert_eq!(diagnose(&m, &ssh_failed("permission denied", 1)).state, ReachState::Failed);
        let late = diagnose(&m, &Error::TooLong(Duration::from_secs(1)));
        assert_eq!((late.state, late.detail.as_deref()), (ReachState::Unreachable, Some("box did not answer in time over ssh")));
        assert_eq!(late.fix, off.fix);
    }

    #[test]
    fn examine_here_finds_sh_and_not_a_made_up_tool() {
        let e = examine(&Machine::local(), &["sh", "no-such-tool-xyz"], Some("echo it ran"), None);
        assert_eq!(e.ran.as_deref(), Some("it ran"));
        assert_eq!(e.reach.state, ReachState::Ok);
        assert!(e.system.is_some());
        assert!(e.tools["sh"].as_deref().is_some_and(|p| p.ends_with("/sh")));
        assert_eq!(e.tools["no-such-tool-xyz"], None);
        assert_eq!(linger_warning(linger_said("Linger=no\n")).len(), 1);
    }

    #[test]
    fn health_parses_and_measures_here() {
        let h = parse_health("load 1.5 2 3\ncores 8\nmem 4 16\ndisk 10 100\nlisten 42 8080\nlisten 42 8080\ncwd 42 /src/a b\n");
        assert_eq!((h.load, h.cores, h.mem_total, h.disk_used), ([1.5, 2.0, 3.0], 8, 16.0, 10.0));
        assert_eq!(h.ports["/src/a b"], vec![8080]);
        let here = health(&Where::Here, ".", None).unwrap();
        assert!(here.cores > 0 && here.mem_total > 0.0 && here.disk_total > 0.0);
    }
}
