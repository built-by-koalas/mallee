#[path = "../src/no_tmux.rs"]
mod no_tmux;
use base64::{Engine, engine::general_purpose::STANDARD};
use mallee::relay::{Membership, Prompt, Roster, client::DeviceSource};
use serde_json::{Value, json};
use sha2::Digest as _;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn relay(data: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mallee"));
    cmd.arg("relay")
        .current_dir(data)
        .env("XDG_DATA_HOME", data)
        // (these are a person's commands, whoever runs the tests)
        .env_remove("CLAUDECODE")
        .env_remove("MALLEE_AGENT")
        .env_remove("MALLEE_REVIEW_AGENT")
        .env_remove("OPENCODE")
        .env_remove("TMUX_PANE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, _) in std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("CODEX_")) {
        cmd.env_remove(name);
    }
    cmd
}

fn run(data: &Path, args: &[&str], input: &[u8]) -> std::process::Output {
    let mut child = relay(data).args(args).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    std::thread::scope(|s| {
        s.spawn(move || stdin.write_all(input).unwrap());
        child.wait_with_output().unwrap()
    })
}

/// For the recovery kit and for posting an unknown CODEX_ variable is codex's: only what codex's docs have a
/// person set is theirs.
#[test]
fn an_unknown_codex_variable_is_refused_and_a_persons_own_are_not() {
    let data = tempfile::tempdir().unwrap();
    let print = "ab".repeat(32);
    for args in [&["post", "lab/l"][..], &["roster", "init", &print, "--kit-pipe"]] {
        let said = |var: &str| {
            let out = relay(data.path()).args(args).env(var, data.path()).output().unwrap();
            String::from_utf8_lossy(&out.stderr).into_owned()
        };
        let new = said("CODEX_NEW_NAME");
        assert!(new.contains("an agent") && new.contains("CODEX_NEW_NAME") && new.contains("your own"), "{args:?}: {new}");
        for var in ["CODEX_HOME", "CODEX_SQLITE_HOME", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN", "CODEX_CA_CERTIFICATE", "CODEX_INSTALL_DIR", "CODEX_NON_INTERACTIVE"] {
            let why = said(var);
            assert!(!why.contains("an agent"), "{var} {args:?}: {why}");
        }
    }
}

#[test]
fn an_agent_neither_posts_nor_shares() {
    let data = tempfile::tempdir().unwrap();
    for args in [&["post", "lab/l"][..], &["queue", "lab/l", "x"], &["thread", "share", "lab", "l", "account", "bo"]] {
        for mark in ["CLAUDECODE", "MALLEE_REVIEW_AGENT"] {
            let out = relay(data.path()).args(args).env(mark, "1").output().unwrap();
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(!out.status.success() && said.contains("refused where an agent runs"), "{mark} {args:?}: {said}");
        }
        // a person's own setting is no agent's mark (the command fails later, for want of a sign-in)
        let out = relay(data.path()).args(args).env("CODEX_HOME", data.path()).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!said.contains("refused where an agent runs"), "{args:?}: {said}");
    }
}

/// SHARE.md condition 6: who reads a thread is the person's to change. Looking is anyone's.
#[test]
fn an_agent_does_not_change_who_reads_a_thread() {
    let data = tempfile::tempdir().unwrap();
    let print = "ab".repeat(32);
    let says = |args: &[&str]| {
        let out = relay(data.path()).args(args).env("CLAUDECODE", "1").output().unwrap();
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    for args in [
        &["membership", "init", "lab", "l"][..],
        &["membership", "invite", "lab", "l", "bo", &print],
        &["membership", "accept", "lab", "l", &print],
        &["membership", "rotate", "lab", "l"],
        &["membership", "confirm", "lab", "l"],
        &["org", "create", "lab"],
        &["org", "invite", "lab", "bo"],
        &["org", "accept", "lab"],
        &["org", "approve", "lab", "bo", &print],
        &["org", "role", "lab", "bo", "admin"],
        &["org", "remove", "lab", "bo"],
        &["group", "create", "lab", "g"],
        &["group", "add", "lab", "g", "bo"],
        &["thread", "create", "lab", "l"],
        &["roster", "init", &print],
        &["roster", "approve", &print],
        &["recover", "ada"],
    ] {
        assert!(says(args).contains("refused where an agent runs"), "{args:?}: {}", says(args));
    }
    for args in [&["membership", "list", "lab", "l"][..], &["org", "members", "lab"], &["thread", "list", "lab"], &["roster", "fingerprint"]] {
        assert!(!says(args).contains("refused where an agent runs"), "{args:?}: {}", says(args));
    }
}

const PASSWORD: &str = "disposable account test password";

fn raw(data: &Path, input: &str) -> Vec<Value> {
    let result = run(data, &["serve", "--stdio"], input.as_bytes());
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let text = String::from_utf8(result.stdout).unwrap();
    let mut lines = text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap());
    let hello = lines.next().unwrap();
    assert_eq!(hello["relay"], 9);
    assert_eq!(hello["origin"].as_str().unwrap().len(), 32);
    lines.collect()
}

struct Pipe {
    child: std::process::Child,
    output: std::io::BufReader<std::process::ChildStdout>,
}

impl Pipe {
    fn open(dir: &Path) -> Self {
        let mut child = relay(dir).args(["serve", "--stdio"]).spawn().unwrap();
        let output = std::io::BufReader::new(child.stdout.take().unwrap());
        Self { child, output }
    }
    fn receive(&mut self) -> Value {
        use std::io::BufRead;
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn manage(&mut self, org: &str, command: Value) -> Value {
        self.request(&json!({"op":"manage","org":org,"command":command}).to_string())
    }
    fn request(&mut self, line: &str) -> Value {
        writeln!(self.child.stdin.as_mut().unwrap(), "{line}").unwrap();
        self.receive()
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        self.child.stdin.take();
        if std::thread::panicking() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

// The real client protocol, with synthetic sessions held in memory instead of touching the user's OS keychain.
struct Client {
    home: tempfile::TempDir,
    server: std::path::PathBuf,
    seed: [u8; 32],
    kit: String,
    session: mallee::relay::client::Session,
}

impl Client {
    fn login(dir: &Path, name: &str) -> Self {
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).unwrap();
        Self::login_as(dir, name, PASSWORD, seed).unwrap()
    }
    fn login_as(dir: &Path, name: &str, password: &str, seed: [u8; 32]) -> Result<Self, String> {
        let mut p = Pipe::open(dir);
        let key = ed25519_dalek::SigningKey::from_bytes(&seed);
        let session = mallee::relay::client::Session::login(
            DeviceSource::Memory(&key, &sha2::Sha256::digest(seed).into()),
            name,
            || Ok(password.to_owned().into()),
            &mut p.output,
            p.child.stdin.as_mut().unwrap(),
        )?;
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        std::fs::set_permissions(home.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        Ok(Self { home, server: dir.to_path_buf(), session, seed, kit: String::new() })
    }
    fn membership(&self, dir: &Path, op: Membership<'_>) -> Result<String, mallee::relay::client::SyncError> {
        let mut p = self.pipe(dir);
        self.session.membership(self.root(), op, &mut p.output, p.child.stdin.as_mut().unwrap(), &mut Vec::new())
    }
    fn membership_list(&self, dir: &Path, org: &str, thread: &str) -> Vec<Value> {
        let mut p = self.pipe(dir);
        let mut out = Vec::new();
        self.session
            .membership(
                self.root(),
                Membership::List { org, thread },
                &mut p.output,
                p.child.stdin.as_mut().unwrap(),
                &mut out,
            )
            .unwrap();
        String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }
    fn membership_init(&self, dir: &Path, org: &str, thread: &str) {
        self.membership(dir, Membership::Init { org, thread }).unwrap();
    }
    fn membership_add(&self, dir: &Path, org: &str, thread: &str, name: &str, target: &Client) {
        self.membership(dir, Membership::Invite { org, thread, account: name, fingerprint: &target.fingerprint() })
            .unwrap();
        target.membership(dir, Membership::Accept { org, thread, issuer_fingerprint: &self.fingerprint() }).unwrap();
        self.membership(dir, Membership::Rotate { org, thread }).unwrap();
    }
    fn fingerprint(&self) -> String {
        self.session.fingerprint().unwrap()
    }
    fn roster(
        &self,
        dir: &Path,
        op: Roster<'_>,
        code: &str,
        password: &str,
    ) -> Result<String, mallee::relay::client::SyncError> {
        let mut p = self.pipe(dir);
        let mut next = String::new();
        self.session.roster(op, &mut p.output, p.child.stdin.as_mut().unwrap(), &mut Vec::new(), |q| {
            Ok(match q {
                Prompt::Save(value) => {
                    next = value.into();
                    next.clone()
                }
                Prompt::Password | Prompt::ConfirmPassword | Prompt::NewPassword => password.to_owned(),
                Prompt::Code => code.to_owned(),
            }
            .into())
        })?;
        Ok(next)
    }
    fn init(&self, dir: &Path) -> String {
        self.roster(dir, Roster::Init(&self.fingerprint()), "", PASSWORD).unwrap()
    }
    fn enroll(&self, dir: &Path, other: &Client) {
        other.roster(dir, Roster::Request(&self.fingerprint()), "", PASSWORD).unwrap();
        self.roster(dir, Roster::Approve(&other.fingerprint()), "", PASSWORD).unwrap();
    }

    fn pipe(&self, dir: &Path) -> Pipe {
        let mut p = Pipe::open(dir);
        self.session.resume(&mut p.output, p.child.stdin.as_mut().unwrap()).unwrap();
        p
    }

    fn manage(&self, dir: &Path, org: &str, command: Value) -> Value {
        self.pipe(dir).manage(org, command)
    }
    fn changed(&self, dir: &Path, org: &str, command: Value) {
        assert_eq!(self.manage(dir, org, command.clone()), json!({"op":"changed"}), "{org} {command}");
    }
    /// Taken away, and the reply says bo reads all the same.
    fn kept(&self, dir: &Path, org: &str, command: Value) {
        let said = json!({"op":"changed","still":["bo can still read lab/l"]});
        assert_eq!(self.manage(dir, org, command.clone()), said, "{org} {command}");
    }
    fn credentials(&self) -> Value {
        serde_json::to_value(&self.session).unwrap()
    }
    fn root(&self) -> &Path {
        self.home.path()
    }
    fn queue(&self, id: &str, body: &[u8]) -> Result<(), String> {
        self.session.queue(self.root(), "lab/l", id, body)
    }
    fn seal(&self, log: &str, id: &str, plaintext: &[u8]) -> (u32, String) {
        let (epoch, raw) = self.session.seal_post(self.root(), log, id, plaintext).unwrap();
        (epoch, STANDARD.encode(raw))
    }
    fn append_json(&self, log: &str, id: &str, plaintext: &[u8]) -> String {
        let (epoch, body) = self.seal(log, id, plaintext);
        json!({"op":"append","log":log,"id":id,"body":body,"epoch":epoch}).to_string()
    }

    fn scripted(&self, log: &str, tail: &[u8]) -> (bool, Vec<Value>) {
        let (result, requests) = self.scripted_result(log, tail);
        (result.is_ok(), requests)
    }
    // Send a scripted suffix after a matching handshake and signed membership history.
    fn scripted_result(&self, log: &str, tail: &[u8]) -> (Result<(), mallee::relay::client::SyncError>, Vec<Value>) {
        let key = self.credentials();
        let hello = json!({"relay":9,"origin":key["origin"],"challenge":"0".repeat(64)});
        let user = json!({"op":"identity","user":key["user"]});
        let ready = json!({"op":"ready"});
        let mut input = format!("{hello}\n{user}\n{ready}\n").into_bytes();
        let (org, thread) = log.split_once('/').unwrap();
        let db = rusqlite::Connection::open(self.server.join("mallee/relay/relay.db")).unwrap();
        let mut stmt =
            db.prepare("SELECT entry FROM thread_membership_events WHERE org=?1 AND thread=?2 ORDER BY epoch").unwrap();
        let entries: Vec<String> =
            stmt.query_map([org, thread], |r| r.get(0)).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
        let m_count = entries.len() + 1;
        for raw in entries {
            let entry: Value = serde_json::from_str(&raw).unwrap();
            input.extend_from_slice(format!("{}\n", json!({"op":"membership","entry":entry})).as_bytes());
        }
        input.extend_from_slice(b"{\"op\":\"membership\",\"entry\":null}\n");
        input.extend_from_slice(tail);
        let mut out = vec![];
        let result = self.session.sync(self.root(), log, &mut &input[..], &mut out);
        let lines = String::from_utf8(out).unwrap();
        let mut requests = lines.lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
        assert_eq!(requests.next().unwrap()["op"], "whoami");
        assert_eq!(requests.next().unwrap()["op"], "prove");
        let mut rest: Vec<Value> = requests.collect();
        if rest.len() >= m_count && rest[..m_count].iter().all(|r| r["op"] == "membership") {
            rest.drain(..m_count);
        }
        (result, rest)
    }
}

struct Server {
    dir: tempfile::TempDir,
    ada: Client,
}

impl Server {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let ada = Self::signup(dir.path(), "ada");
        let mut pipe = ada.pipe(dir.path());
        assert_eq!(pipe.manage("lab", json!({"action":"create"}))["op"], "changed");
        for thread in ["l", "a", "b", "other"] {
            assert_eq!(pipe.manage("lab", json!({"action":"thread_create","thread":thread}))["op"], "changed");
            ada.membership_init(dir.path(), "lab", thread);
        }
        Self { dir, ada }
    }
    fn path(&self) -> &Path {
        self.dir.path()
    }
    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.path().join("mallee/relay/relay.db")).unwrap()
    }
    fn signup(dir: &Path, name: &str) -> Client {
        let result = run(dir, &["signup", name, "--password-stdin"], PASSWORD.as_bytes());
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        let mut client = Client::login(dir, name);
        client.kit = client.init(dir);
        client
    }
    fn register(&self, name: &str) -> Client {
        let client = Self::signup(self.path(), name);
        self.ada.changed(self.path(), "lab", json!({"action":"invite","account":name}));
        client.changed(self.path(), "lab", json!({"action":"accept"}));
        self.ada.changed(
            self.path(),
            "lab",
            json!({"action":"approve","account":name,"device":client.session.device().unwrap()}),
        );
        self.ada.changed(
            self.path(),
            "lab",
            json!({"action":"thread_share","thread":"l","kind":"account","target":name}),
        );
        self.ada.membership_add(self.path(), "lab", "l", name, &client);
        client.membership_list(self.path(), "lab", "l");
        client
    }
    fn snapshot(&self) -> Self {
        use std::os::unix::fs::DirBuilderExt;
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("mallee/relay");
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&store).unwrap();
        self.db().execute("VACUUM INTO ?1", [store.join("relay.db").to_str().unwrap()]).unwrap();
        let ada = Client::login_as(dir.path(), "ada", PASSWORD, self.ada.seed).unwrap();
        Self { ada, dir }
    }
    fn pipe(&self) -> Pipe {
        self.ada.pipe(self.path())
    }
    fn serve(&self, input: &str) -> Vec<Value> {
        use std::io::BufRead;
        let mut p = self.pipe();
        let mut stdin = p.child.stdin.take().unwrap();
        let rows = std::thread::scope(|scope| {
            scope.spawn(move || stdin.write_all(input.as_bytes()).unwrap());
            (&mut p.output).lines().map(|l| serde_json::from_str(&l.unwrap()).unwrap()).collect()
        });
        assert!(p.child.wait().unwrap().success());
        rows
    }
}

#[path = "relay/envelope.rs"]
mod envelope;

#[path = "relay/ops.rs"]
mod ops;

#[path = "relay/membership.rs"]
mod membership;

#[path = "relay/roster.rs"]
mod roster;

#[path = "relay/device.rs"]
mod device;

#[path = "relay/login.rs"]
mod login;

#[path = "relay/ui.rs"]
mod ui;

#[path = "relay/live.rs"]
mod live;

#[test]
fn an_empty_data_home_falls_back_to_the_private_home_store() {
    let dir = tempfile::tempdir().unwrap();
    let result =
        relay(dir.path()).env("XDG_DATA_HOME", "").env("HOME", dir.path()).args(["serve", "--stdio"]).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(dir.path().join(".local/share/mallee/relay/relay.db").is_file());
}

#[test]
fn refuse_a_shared_or_linked_store_before_creating_the_db() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("mallee/relay");
    let target = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(&store).unwrap();
    std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o755)).unwrap();
    let open = || relay(dir.path()).args(["serve", "--stdio"]).output().unwrap();
    assert!(!open().status.success());
    std::fs::remove_dir(&store).unwrap();
    symlink(target.path(), &store).unwrap();
    assert!(!open().status.success());
    assert!(!target.path().join("relay.db").exists());
}

#[test]
fn log_orders_binary_events_and_retries_by_id_across_restarts() {
    let dir = Server::new();
    let stored = |log, id, seq| json!({"op":"stored","log":log,"id":id,"seq":seq});
    let (_, b_az) = dir.ada.seal("lab/a", "z", &[0, 255, 10]);
    let (_, b_bz) = dir.ada.seal("lab/b", "z", b"");
    let (_, b_ab) = dir.ada.seal("lab/a", "b", &[0, 255, 10]);
    let (_, b_az_diff) = dir.ada.seal("lab/a", "z", &[0]);
    let (_, b_aa) = dir.ada.seal("lab/a", "a", &[0]);
    let first = format!(
        "{}\n{}\n{}\n",
        json!({"op":"append","log":"lab/a","id":"z","body":b_az,"epoch":1}),
        json!({"op":"append","log":"lab/b","id":"z","body":b_bz,"epoch":1}),
        json!({"op":"append","log":"lab/a","id":"b","body":b_ab,"epoch":1}),
    );
    assert_eq!(dir.serve(&first), [stored("lab/a", "z", 1), stored("lab/b", "z", 1), stored("lab/a", "b", 2)]);
    let cp1: String = dir
        .db()
        .query_row("SELECT digest FROM thread_events WHERE log='lab/a' AND seq=1", [], |r| r.get(0))
        .unwrap();
    let retry = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n",
        json!({"op":"append","log":"lab/a","id":"z","body":b_az,"epoch":1}),
        json!({"op":"append","log":"lab/a","id":"z","body":b_az_diff,"epoch":1}),
        json!({"op":"append","log":"lab/a","id":"a","body":b_aa,"epoch":1}),
        json!({"op":"read","log":"lab/a","after":1,"checkpoint":cp1}),
        json!({"op":"read","log":"lab/a","after":1,"checkpoint":"0".repeat(64)}),
        json!({"op":"read","log":"lab/b","after":1}),
        json!({"op":"read","log":"lab/b","after":2}),
    );
    assert_eq!(
        dir.serve(&retry),
        [
            stored("lab/a", "z", 1),
            json!({"op":"conflict"}),
            stored("lab/a", "a", 3),
            json!({"op":"event","log":"lab/a","seq":2,"id":"b","body":b_ab}),
            json!({"op":"event","log":"lab/a","seq":3,"id":"a","body":b_aa}),
            json!({"op":"end","log":"lab/a","seq":3}),
            json!({"op":"diverged"}),
            json!({"op":"end","log":"lab/b","seq":1}),
            json!({"op":"ahead"}),
        ]
    );
}

#[test]
fn concurrent_writers_share_one_sequence_and_one_receipt() {
    let dir = Server::new();
    let shared = dir.ada.append_json("lab/l", "shared", b"");
    let barrier = std::sync::Barrier::new(2);
    let writer = |name| {
        let mut input = format!("{shared}\n");
        for i in 0..32 {
            input.push_str(&format!("{}\n", dir.ada.append_json("lab/l", &format!("{name}{i}"), b"")));
        }
        barrier.wait();
        let replies = dir.serve(&input);
        assert_eq!(replies[0]["seq"], 1);
        replies[1..].iter().map(|r| r["seq"].as_i64().unwrap()).collect::<Vec<_>>()
    };
    let mut seqs = std::thread::scope(|s| {
        let a = s.spawn(|| writer("a"));
        let mut seqs = writer("b");
        seqs.extend(a.join().unwrap());
        seqs
    });
    seqs.sort_unstable();
    assert_eq!(seqs, (2..=65).collect::<Vec<_>>());
}

#[test]
fn racing_different_bytes_for_one_id_commits_only_the_winner() {
    let dir = Server::new();
    let (_, body_a) = dir.ada.seal("lab/l", "one", b"a");
    let (_, body_b) = dir.ada.seal("lab/l", "one", b"b");
    let barrier = std::sync::Barrier::new(2);
    let send = |body: String| {
        let request = json!({"op":"append","log":"lab/l","id":"one","body":body,"epoch":1});
        barrier.wait();
        (body, dir.serve(&format!("{request}\n")).remove(0))
    };
    let replies = std::thread::scope(|s| {
        let a = s.spawn(|| send(body_a));
        let b = send(body_b);
        [a.join().unwrap(), b]
    });
    let rows = dir.serve("{\"op\":\"read\",\"log\":\"lab/l\",\"after\":0}\n");
    assert_eq!(rows[1], json!({"op":"end","log":"lab/l","seq":1}));
    assert!(replies.iter().any(|(body, _)| rows[0]["body"] == *body));
    for (body, reply) in replies {
        if rows[0]["body"] == body {
            assert_eq!(reply, json!({"op":"stored","log":"lab/l","id":"one","seq":1}));
        } else {
            assert_eq!(reply, json!({"op":"conflict"}));
        }
    }
}

#[test]
fn only_complete_bounded_frames_can_append() {
    let dir = Server::new();
    let append =
        |body: &str| format!("{{\"op\":\"append\",\"log\":\"lab/l\",\"id\":\"e\",\"body\":\"{body}\",\"epoch\":1}}");
    let (_, full) = dir.ada.seal("lab/l", "e", &[255; 44 * 1024]);
    for input in [append("AA=="), " ".repeat(100_000) + "\n"] {
        let mut child = relay(dir.path()).args(["serve", "--stdio"]).spawn().unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        assert!(!child.wait_with_output().unwrap().status.success());
    }
    let too_big = STANDARD.encode([255; 65537]);
    let input = format!(
        "{}\n{}\n{}\n{{\"op\":\"read\",\"log\":\"lab/l\",\"after\":0}}\n",
        append("?!"),
        append(&too_big),
        append(&full)
    );
    assert_eq!(
        dir.serve(&input),
        [
            json!({"op":"invalid"}),
            json!({"op":"invalid"}),
            json!({"op":"stored","log":"lab/l","id":"e","seq":1}),
            json!({"op":"event","log":"lab/l","seq":1,"id":"e","body":full}),
            json!({"op":"end","log":"lab/l","seq":1}),
        ]
    );
}

#[test]
fn malformed_requests_do_not_change_the_log() {
    let dir = Server::new();
    let input = r#"{
["append","lab/l","array","AA==",1]
{"op":"append","log":"lab/l","id":"","body":"","epoch":1}
{"op":"append","log":"lab/l","id":"a","seq":2,"body":"","epoch":1}
{"op":"append","log":"lab/l","id":"a","id":"b","body":"","epoch":1}
{"op":"read","log":"lab/l","after":-1}
{"op":"read","log":"lab/l","after":0,"checkpoint":"0000000000000000000000000000000000000000000000000000000000000000"}
{"op":"read","log":"lab/l","after":0}
"#;
    for line in input.lines().take(7) {
        assert_eq!(dir.serve(&format!("{line}\n")), [json!({"op":"invalid"})]);
    }
    assert_eq!(dir.serve(&format!("{}\n", input.lines().last().unwrap())), [json!({"op":"end","log":"lab/l","seq":0})]);
}

fn queue(data: &Client, id: &str, body: &[u8]) {
    data.queue(id, body).unwrap()
}
fn read(data: &Client) -> Vec<Value> {
    let mut out = vec![];
    data.session.read(data.root(), "lab/l", &mut out).unwrap();
    String::from_utf8(out).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn try_sync(data: &Client, server: &Server) -> Result<(), mallee::relay::client::SyncError> {
    let mut p = Pipe::open(server.path());
    data.session.sync(data.root(), "lab/l", &mut p.output, p.child.stdin.as_mut().unwrap())
}
fn sync(data: &Client, server: &Server) {
    try_sync(data, server).unwrap();
}

#[test]
fn help_flags_do_not_open_a_database_or_read_the_pipe() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        &["read", "--help"][..],
        &["queue", "-h", "post"],
        &["sync", "--help", "--stdio"],
        &["queue", "lab/l", "--help"],
    ] {
        let help = run(dir.path(), args, b"");
        assert!(help.status.success() && help.stdout.starts_with(b"mallee relay serve"));
        assert!(!dir.path().join("mallee").exists());
    }
    for (log, id, error) in [("", "ok", "log ID"), ("lab/ok", "bad id", "event ID")] {
        let result = run(dir.path(), &["queue", log, id], b"");
        assert!(!result.status.success() && String::from_utf8_lossy(&result.stderr).contains(error));
    }
}

#[test]
fn simultaneous_syncs_preserve_the_queue_and_body_limit() {
    let server = &Server::new();
    let data = &server.ada;
    let body = [255; 44 * 1024];
    assert!(data.queue("large", &[255; 44 * 1024 + 1]).is_err());
    queue(data, "large", &body);
    queue(data, "after", b"");
    let barrier = std::sync::Barrier::new(2);
    let flush = || {
        barrier.wait();
        sync(data, server);
    };
    std::thread::scope(|s| {
        s.spawn(flush);
        flush();
    });
    let rows = read(data);
    assert_eq!(rows[0]["body"], STANDARD.encode(body));
    assert_eq!(rows[1]["id"], "after");
    assert_eq!(rows[2], json!({"op":"end","log":"lab/l","seq":2}));
    let wire = server.serve("{\"op\":\"read\",\"log\":\"lab/l\",\"after\":0}\n");
    assert_eq!(wire.len(), 3);
    assert_eq!(wire[0]["id"], "large");
    assert_ne!(wire[0]["body"], STANDARD.encode(body));
}

#[test]
fn two_clients_converge_after_offline_posts_and_restart() {
    let server = &Server::new();
    let a = &server.ada;
    let b = &server.register("bo");
    assert_ne!(a.credentials()["user"]["account"], b.credentials()["user"]["account"]);
    queue(a, "first", b"a");
    sync(a, server);
    sync(b, server);
    let before = read(b);
    queue(b, "z", &[0, 255, 10]);
    queue(b, "b", b"b");
    queue(b, "z", &[0, 255, 10]);
    assert!(b.queue("z", b"different").is_err());
    assert!(b.session.sync(b.root(), "lab/l", &mut &b""[..], &mut vec![]).is_err());
    queue(a, "second", b"s");
    sync(a, server);
    assert_eq!(read(b), before);
    sync(b, server);
    sync(a, server);
    let a_id = a.credentials()["user"]["account"].as_str().unwrap().to_owned();
    let b_id = b.credentials()["user"]["account"].as_str().unwrap().to_owned();
    let a_dev = a.session.device().unwrap();
    let b_dev = b.session.device().unwrap();
    let expected = [
        json!({"op":"event","log":"lab/l","seq":1,"id":"first","epoch":2,"author":a_id,"device":a_dev,"body":"YQ=="}),
        json!({"op":"event","log":"lab/l","seq":2,"id":"second","epoch":2,"author":a_id,"device":a_dev,"body":"cw=="}),
        json!({"op":"event","log":"lab/l","seq":3,"id":"z","epoch":2,"author":b_id,"device":b_dev,"body":"AP8K"}),
        json!({"op":"event","log":"lab/l","seq":4,"id":"b","epoch":2,"author":b_id,"device":b_dev,"body":"Yg=="}),
        json!({"op":"end","log":"lab/l","seq":4}),
    ];
    assert_eq!(read(a), expected);
    assert_eq!(read(b), expected);
    queue(b, "z", &[0, 255, 10]);
    let (ok, requests) = b.scripted("lab/l", b"{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":4}\n");
    assert!(ok);
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request["after"], 4);
    assert_eq!(request["checkpoint"].as_str().unwrap().len(), 64);
}

#[test]
fn retry_a_lost_append_then_recover_a_lost_receipt_and_a_torn_replay() {
    let server = &Server::new();
    let data = &server.ada;
    queue(data, "a", b"a");
    queue(data, "b", b"b");
    let empty = b"{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":0}\n";
    let (ok, first) = data.scripted("lab/l", empty);
    assert!(!ok);
    let (ok, retry) = data.scripted("lab/l", empty);
    assert!(!ok);
    assert_eq!(first, retry);
    assert_eq!(retry[1]["op"], "append");
    assert_eq!(retry[1]["id"], "a");
    assert_eq!(retry[1]["epoch"], 1);
    let sealed_a = retry[1]["body"].as_str().unwrap().to_owned();
    assert_eq!(server.serve(&format!("{}\n", retry[1]))[0]["seq"], 1);
    let torn = format!(r#"{{"op":"event","log":"lab/l","id":"a","seq":1,"body":"{sealed_a}"}}"#);
    assert!(!data.scripted("lab/l", torn.as_bytes()).0);
    assert_eq!(read(data), [json!({"op":"end","log":"lab/l","seq":0})]);
    let cut = format!("{torn}\n{{\"op\":\"end\"");
    assert!(!data.scripted("lab/l", cut.as_bytes()).0);
    let (_, resumed) = data.scripted("lab/l", b"");
    assert_eq!(resumed[0]["after"], 1);
    sync(data, server);
    let rows = read(data);
    assert_eq!(rows[0]["id"], "a");
    assert_eq!(rows[0]["body"], "YQ==");
    assert_eq!(rows[1]["id"], "b");
    assert_eq!(rows[1]["body"], "Yg==");
    assert_eq!(rows[2], json!({"op":"end","log":"lab/l","seq":2}));
}

#[test]
fn a_restored_relay_cannot_splice_a_different_history_onto_the_copy() {
    let original = &Server::new();
    let restored = &original.snapshot();
    let data = &original.ada;
    queue(data, "first", b"x");
    queue(data, "same", b"s");
    sync(data, original);
    let before = read(data);
    queue(data, "pending", b"p");
    let divergent = format!(
        "{}\n{}\n{}\n",
        data.append_json("lab/l", "first", b"y"),
        data.append_json("lab/l", "same", b"s"),
        data.append_json("lab/l", "later", b"z"),
    );
    assert!(try_sync(data, restored).is_err());
    // Even the last ID and bytes match. An earlier event changed while the client was away.
    restored.serve(&divergent);
    assert!(try_sync(data, restored).is_err());
    assert_eq!(read(data), before);
    assert_eq!(
        restored.serve("{\"op\":\"read\",\"log\":\"lab/l\",\"after\":3}\n"),
        [json!({"op":"end","log":"lab/l","seq":3})]
    );
    assert!(try_sync(data, original).is_err());
}

#[test]
fn an_invalid_peer_cannot_advance_the_cursor_or_erase_the_queue() {
    let server = &Server::new();
    let data = &server.ada;
    queue(data, "mine", b"x");
    let (_, sealed_mine) = data.seal("lab/l", "mine", b"x");
    let (_, sealed_other) = data.seal("lab/l", "mine", b"other");
    for hello in [
        "{\"relay\":1}\n",
        "[1]\n",
        "{\"relay\":2}\n",
        "{\"relay\":3,\"origin\":\"00000000000000000000000000000000\"}\n",
        "{\"relay\":7,\"origin\":\"00000000000000000000000000000000\",\"challenge\":\"0000000000000000000000000000000000000000000000000000000000000000\"}\n",
    ] {
        let mut out = vec![];
        assert!(data.session.sync(data.root(), "lab/l", &mut hello.as_bytes(), &mut out).is_err() && out.is_empty());
    }
    for reply in [
        r#"{"op":"invalid"}"#.to_owned(),
        r#"{"op":"event","log":"lab/l","seq":1,"id":"","body":""}"#.to_owned(),
        r#"{"op":"event","log":"lab/l","seq":1,"id":"other","body":"?!"}"#.to_owned(),
        format!(r#"{{"op":"event","log":"lab/l","seq":2,"id":"mine","body":"{sealed_mine}"}}"#),
        format!(r#"{{"op":"event","log":"else","seq":1,"id":"mine","body":"{sealed_mine}"}}"#),
        format!(
            "{{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":0}}\n{{\"op\":\"stored\",\"log\":\"lab/l\",\"seq\":1,\"id\":\"mine\"}}\n{{\"op\":\"event\",\"log\":\"lab/l\",\"seq\":1,\"id\":\"mine\",\"body\":\"{sealed_other}\"}}\n{{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":1}}"
        ),
        r#"{"op":"end","log":"lab/l","seq":10}"#.to_owned(),
        r#"{"op":"end","log":"lab/l","seq":0}
{"op":"stored","log":"lab/l","seq":2,"id":"mine"}
{"op":"end","log":"lab/l","seq":0}"#.to_owned(),
        format!(
            "{{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":0}}\n{{\"op\":\"stored\",\"log\":\"lab/l\",\"seq\":2,\"id\":\"mine\"}}\n{{\"op\":\"event\",\"log\":\"lab/l\",\"seq\":1,\"id\":\"mine\",\"body\":\"{sealed_mine}\"}}\n{{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":1}}"
        ),
    ] {
        let input = format!("{reply}\n");
        assert!(!data.scripted("lab/l", input.as_bytes()).0);
        assert_eq!(read(data), [json!({"op":"end","log":"lab/l","seq":0})]);
    }
    for receipt in [
        r#"{"op":"invalid"}"#,
        r#"{"op":"stored","log":"lab/other","seq":1,"id":"mine"}"#,
        r#"{"op":"stored","log":"lab/l","seq":1,"id":"other"}"#,
        r#"{"op":"stored","log":"lab/l","seq":0,"id":"mine"}"#,
    ] {
        let input = format!("{{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":0}}\n{receipt}\n");
        let (ok, sent) = data.scripted("lab/l", input.as_bytes());
        assert!(!ok);
        assert_eq!(sent.len(), 2);
    }
    sync(data, server);
    assert_eq!(read(data)[0]["id"], "mine");
    let stale = format!(
        "{{\"op\":\"event\",\"log\":\"lab/l\",\"seq\":1,\"id\":\"mine\",\"body\":\"{sealed_mine}\"}}\n{{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":1}}\n"
    );
    assert!(!data.scripted("lab/l", stale.as_bytes()).0);
}

#[test]
fn a_receipt_does_not_skip_an_intervening_event_or_drain_another_log() {
    let server = &Server::new();
    let data = &server.ada;
    queue(data, "mine", b"x");
    data.session.queue(data.root(), "lab/other", "mine", &b"y"[..]).unwrap();
    let (_, first_sent) = data.scripted("lab/l", b"{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":0}\n");
    let mine_body = first_sent[1]["body"].as_str().unwrap().to_owned();
    let (_, peer_body) = data.seal("lab/l", "peer", &[0]);
    let input = format!(
        "{{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":0}}\n{{\"op\":\"stored\",\"log\":\"lab/l\",\"seq\":2,\"id\":\"mine\"}}\n{{\"op\":\"event\",\"log\":\"lab/l\",\"seq\":1,\"id\":\"peer\",\"body\":\"{peer_body}\"}}\n{{\"op\":\"event\",\"log\":\"lab/l\",\"seq\":2,\"id\":\"mine\",\"body\":\"{mine_body}\"}}\n{{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":2}}\n"
    );
    let (ok, sent) = data.scripted("lab/l", input.as_bytes());
    assert!(ok);
    assert_eq!(sent.last().unwrap(), &json!({"op":"read","log":"lab/l","after":0}));
    let rows = read(data);
    assert_eq!(rows[0]["id"], "peer");
    assert_eq!(rows[0]["body"], "AA==");
    assert_eq!(rows[1]["id"], "mine");
    assert_eq!(rows[1]["body"], "eA==");
    assert_eq!(rows[2], json!({"op":"end","log":"lab/l","seq":2}));
    let (_, sent) = data.scripted("lab/other", b"{\"op\":\"end\",\"log\":\"lab/other\",\"seq\":0}\n");
    assert_eq!(sent.last().unwrap()["op"], "append");
    assert_eq!(sent.last().unwrap()["log"], "lab/other");
    assert_eq!(sent.last().unwrap()["id"], "mine");
}

#[path = "relay/store.rs"]
mod store;

#[path = "relay/outbox.rs"]
mod outbox;

#[path = "relay/org.rs"]
mod org;

#[test]
fn the_kit_pipe_is_for_roster_init_alone() {
    let dir = tempfile::tempdir().unwrap();
    for args in [&["whoami", "--kit-pipe"][..], &["roster", "backup", "--kit-pipe"], &["roster", "list", "--kit-pipe"]] {
        let result = run(dir.path(), args, b"");
        assert!(!result.status.success() && result.stdout.is_empty(), "{args:?}");
        assert!(!dir.path().join("mallee").exists(), "{args:?}");
    }
}

#[test]
fn an_agents_shell_cannot_take_a_kit_through_a_pipe() {
    let dir = tempfile::tempdir().unwrap();
    let print = "ab".repeat(32);
    let said = std::process::Command::new(env!("CARGO_BIN_EXE_mallee"))
        .args(["relay", "roster", "init", &print, "--kit-pipe"])
        .env("XDG_DATA_HOME", dir.path())
        .env("CLAUDECODE", "1")
        .stdin(std::process::Stdio::piped())
        .output()
        .unwrap();
    let why = String::from_utf8_lossy(&said.stderr);
    assert!(!said.status.success() && why.contains("an agent"), "{why}");
}

/// `roster init --kit-pipe` with no agent's mark but `set`: what it says on stderr.
fn kit_pipe_says(set: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_mallee"));
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy().into_owned();
        if name.starts_with("CODEX_") || ["CLAUDECODE", "OPENCODE", "MALLEE_AGENT", "MALLEE_REVIEW_AGENT", "TMUX_PANE"].contains(&name.as_str()) {
            command.env_remove(name);
        }
    }
    let said = command
        .args(["relay", "roster", "init", &"ab".repeat(32), "--kit-pipe"])
        .env("XDG_DATA_HOME", dir.path())
        .env(set, dir.path())
        .stdin(std::process::Stdio::piped())
        .output()
        .unwrap();
    String::from_utf8_lossy(&said.stderr).into_owned()
}

#[test]
fn only_what_codex_gives_its_shells_makes_them_codexs() {
    let person = kit_pipe_says("CODEX_HOME");
    assert!(!person.contains("an agent"), "{person}");
    let codex = kit_pipe_says("CODEX_THREAD_ID");
    assert!(codex.contains("an agent") && codex.contains("CODEX_THREAD_ID") && codex.contains("your own"), "{codex}");
}

#[test]
fn an_agent_neither_makes_a_thread_nor_changes_who_reads_it() {
    let data = tempfile::tempdir().unwrap();
    let print = "ab".repeat(32);
    for args in [
        &["thread", "create", "lab", "l"][..],
        &["membership", "init", "lab", "l"],
        &["membership", "invite", "lab", "l", "bo", &print],
        &["membership", "accept", "lab", "l", &print],
        &["membership", "rotate", "lab", "l", "--admit", &print],
        &["membership", "confirm", "lab", "l"],
    ] {
        let out = relay(data.path()).args(args).env("CLAUDECODE", "1").output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && said.contains("refused where an agent runs"), "{args:?}: {said}");
    }
}
