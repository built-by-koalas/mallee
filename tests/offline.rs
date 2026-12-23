//! A thread on a machine that is offline: every way of sending to it says so and types nothing. ssh is
//! a stand-in whose machine is another home here, reached or not as the file `net` says.
use mallee::{asks, mux, remote::machine::can_send, session::{Msg, Session, Target}, sub};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

struct Tmux(PathBuf);
impl Drop for Tmux {
    fn drop(&mut self) {
        let _ = Command::new("tmux").arg("-S").arg(&self.0).arg("kill-server").output();
    }
}

fn script(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

// Writes down each line it is told; "ask" has it ask a question, on its screen or in its stream.
const CLAUDE: &str = r#"#!/bin/sh
case "$*" in
*stream-json*) while read -r l; do
    echo "$l" >> "$HOME/heard"
    case "$l" in *ask*) echo '{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}' ;;
    *) echo '{"type":"result","result":"ok"}' ;; esac
  done ;;
*) while :; do
    stty -echo; printf '\033[2J\033[H──────────\n❯ \n──────────\n? for shortcuts\n'
    read -r l || exit; echo "$l" >> "$HOME/heard"
    case "$l" in ask) one=Basic ;; "ask yes") one=Yes ;; *) continue ;; esac
    stty echo; printf '\033[2J\033[HWhich size?\n❯ 1. '$one'\n  2. All\nEnter to select · ↑/↓ to navigate · Esc to cancel\n'
    read -r l || exit; echo "picked $l" >> "$HOME/heard"
  done ;;
esac
"#;

fn until<T>(what: &str, f: impl Fn() -> Option<T>) -> T {
    let began = Instant::now();
    loop {
        if let Some(t) = f() { return t; }
        assert!(began.elapsed() < Duration::from_secs(15), "waited for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn nothing_is_sent_to_a_thread_on_a_machine_that_is_offline() { in_a_lab(sends); }

#[test]
fn the_terminal_app_stays_live_and_keeps_what_it_could_not_send() { in_a_lab(app); }

#[test]
fn a_turn_is_stopped_only_where_its_machine_is_reached() { in_a_lab(stops); }

#[test]
fn a_claude_with_a_clock_in_its_status_line_is_seen_to_have_stopped() { in_a_lab(clock); }

#[test]
fn a_claude_at_rest_that_still_counts_as_busy_gets_one_stop_key() { in_a_lab(rests); }

/// Run again as a process of its own, in a home, a tmux and a machine made for it.
fn in_a_lab(run: fn(&Path)) {
    if let Some(dir) = std::env::var_os("MALLEE_TEST_OFFLINE") { return run(Path::new(&dir)); }
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let (mac, lab, bin) = (dir.join("mac"), dir.join("lab"), dir.join("bin"));
    let main = mac.join("src/garden");
    for d in [&main, &lab.join(".local/bin"), &bin] { std::fs::create_dir_all(d).unwrap(); }
    for args in [&["init", "-q", "-b", "main"][..], &["-c", "user.name=Lab", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "first"]] {
        assert!(Command::new("git").arg("-C").arg(&main).args(args).status().unwrap().success());
    }
    script(&bin.join("ssh"), &format!(r#"#!/bin/sh
D="{0}"; way=login
while :; do case "$1" in -o) [ "$2" = ControlPath=none ] && way=apart; shift 2 ;; -t|-T) way=pane; shift ;; *) break ;; esac; done
net=$(cat "$D/net")
# another host, always there
[ "$1" = other ] && net=up
[ "$1" = fixture ] || [ "$1" = other ] || exit 9
shift
# the shared connection is the file "master"
case "$1 $2" in "-O check") [ -f "$D/master" ]; exit ;; "-O stop") rm -f "$D/master"; exit ;; esac
[ "$1" = -- ] && shift
[ $way = login ] && [ -f "$D/master" ] && way=shared
echo "$way $*" >> "$D/calls"
gone() {{ echo "ssh: connect to host fixture port 22: No route to host" >&2; exit 255; }}
case "$net $way" in
"offline shared") exec sleep 30 ;;
"sinking "*) sleep 3; gone ;;
offline*) gone ;;
login*) echo "fixture: Permission denied (publickey)." >&2; exit 255 ;;
fails*) echo "no such thing" >&2; exit 255 ;;
slow*) sleep 3 ;;
esac
[ $way = login ] && touch "$D/master"
case "$net $*" in
"leaving "*worktree*) echo offline > "$D/net"; gone ;;
"nested true") ;;
nested*) gone ;;
esac
export HOME="{1}" XDG_CONFIG_HOME="{1}/.config" SHELL=/bin/sh
cd "$HOME"
# (its stdin kept open for it as 3: where sh is dash, one run behind has /dev/null for 0 already, and ends at once.
# exec: Ubuntu's dash stays in front of the command it runs, and a kill of it would leave the stream standing)
case "$*" in *"mallee connect"*) exec 3<&0; sh -c "exec $*" <&3 & echo $! > "$D/stream"; wait; exit 255 ;; esac
exec sh -c "$*"
"#, dir.display(), lab.display()));
    std::fs::write(dir.join("net"), "up").unwrap();
    std::fs::write(lab.join(".profile"), "PATH=\"$HOME/.local/bin:$PATH\"\n").unwrap();
    symlink(env!("CARGO_BIN_EXE_mallee"), lab.join(".local/bin/mallee")).unwrap();
    for d in [lab.join(".local/bin"), bin.clone()] { script(&d.join("claude"), CLAUDE); }
    let _tmux = Tmux(dir.join("mux"));
    let out = Command::new(std::env::current_exe().unwrap()).args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
        .current_dir(&main).env("MALLEE_TEST_OFFLINE", &dir)
        .env("HOME", &mac).env("XDG_CONFIG_HOME", mac.join(".config")).env("XDG_CACHE_HOME", mac.join(".cache")).env("SHELL", "/bin/sh")
        .env("MALLEE_MUX_TMUX_SOCKET", dir.join("mux")).env("TMUX_TMPDIR", &dir).env_remove("TMUX").env_remove("TMUX_PANE")
        .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap())).output().unwrap();
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

fn sends(dir: &Path) {
    let net = |s: &str| std::fs::write(dir.join("net"), s).unwrap();
    let share = |on: bool| if on { std::fs::write(dir.join("master"), "").unwrap() } else { let _ = std::fs::remove_file(dir.join("master")); };
    let heard = |home: &str| std::fs::read_to_string(dir.join(home).join("heard")).unwrap_or_default();
    let calls = |way: &str| std::fs::read_to_string(dir.join("calls")).unwrap_or_default().lines().filter(|l| l.starts_with(way)).count();
    let mallee = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_mallee")).args(args).output().unwrap();
        if out.status.success() { Ok(String::from_utf8(out.stdout).unwrap()) } else { Err(String::from_utf8(out.stderr).unwrap()) }
    };
    let root = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let pane = |name: &str| mux::all_panes().into_iter().find(|p| p.name == name).unwrap();
    let words = "mini is offline. Last seen just now.";
    let refused = |r: Result<String, String>| { let e = r.unwrap_err(); assert!(e.contains(words), "{e}"); };
    let session = |id: String| {
        let target = Target { pane: id, agent: "claude".into(), ..Default::default() };
        let (tx, rx) = std::sync::mpsc::channel();
        Session::new(root.clone().into(), "claude".into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx)
    };
    // the session's own loop, until it says the send came back
    let returned = |s: &mut Session| until("the send to come back", {
        let s = std::cell::RefCell::new(s);
        move || {
            let mut s = s.borrow_mut();
            while let Ok(m) = s.rx.try_recv() { s.take(m); }
            s.note.contains("Kept, to send later.").then_some(())
        }
    });

    mallee(&["machine", "add", "mini", "fixture"]).unwrap();
    mallee(&["sub", "start", "claude", "--name", "typed", "--worktree", "typed", "--on", "mini", "begin"]).unwrap();
    mallee(&["sub", "start", "claude", "--name", "stream", "--headless", "--worktree", "stream", "--on", "mini", "begin"]).unwrap();
    mallee(&["sub", "start", "claude", "--name", "near", "--new", "begin"]).unwrap();
    // reached: told, typed and streamed, on the connection that is there
    let logins = calls("login") + calls("apart");
    mallee(&["sub", "ask", "typed", "one"]).unwrap();
    mallee(&["sub", "ask", "stream", "two"]).unwrap();
    until("both to hear it", || (heard("lab").contains("one\n") && heard("lab").contains("two")).then_some(()));
    assert_eq!(calls("login") + calls("apart"), logins, "a send to a machine that is there logs in again");
    // each asks something, for the answers below
    mallee(&["sub", "ask", "typed", "ask"]).unwrap();
    mallee(&["sub", "ask", "stream", "ask"]).unwrap();
    // as its hook does: the question is named, else `sub answer` leaves it to its terminal
    let (asking, was) = (pane("typed").id, pane("typed").state);
    for (k, v) in [("permission", "one"), ("state", "asks")] { mux::tag(&asking, k, v); }
    let asked = |name: &str| until("its question", || sub::observe(&pane(name)).1);
    let (typed, stream) = (asked("typed"), asked("stream"));
    // an answer names the question it is for, by the id printed with it
    let id = |name: &str| mallee(&["sub", "read", name]).unwrap().split_once("--ask ").unwrap().1.split(' ').next().unwrap().to_owned();
    let (typed_id, stream_id) = (id("typed"), id("stream"));

    net("offline");
    let before = (heard("lab"), std::fs::read_to_string(Path::new(&pane("stream").stream).join("in.jsonl")).unwrap());
    assert_eq!(can_send("mini"), Ok(()), "not known yet: only what was last found, without asking");
    // the connection it shares only hangs
    share(true);
    refused(mallee(&["sub", "ask", "typed", "lost"]));
    // the send found it, so every mallee here knows, without waiting on ssh
    assert_eq!(can_send("mini").unwrap_err().to_string(), words);
    assert_eq!(pane("typed").can_send().unwrap_err().to_string(), words);
    refused(mallee(&["sub", "ask", "stream", "lost"]));
    refused(mallee(&["sub", "answer", "typed", "--ask", &typed_id, "2"]));
    refused(mallee(&["sub", "answer", "stream", "--ask", &stream_id, "1"]));
    refused(mallee(&["sub", "interrupt", "stream"]));
    refused(mux::say(&pane("typed").id, "claude", "lost").map(|()| String::new()));
    refused(asks::reply(&pane("typed").id, "claude", &typed.asks, &asks::Reply::Choices(vec![2])).map(|()| String::new()));
    refused(sub::answer_to(&pane("stream"), &stream.asks, stream.request.as_deref(), asks::Reply::Choices(vec![1])));
    // as both apps send: the error comes back for the draft to be kept on
    let mut s = session(pane("typed").id);
    refused(s.target().stage_command("/model").map(|()| String::new()));
    refused(s.reply(&typed.asks, &asks::Reply::Choices(vec![2]), None).map(|()| String::new()));
    s.send("lost");
    refused(until("the send to fail", || s.rx.try_iter().find_map(|m| if let Msg::SendFailed(_, e) = m { Some(Err(e)) } else { None })));
    // through its own mallee: the same words, long before the 15s a line there is given
    for tell in [
        &(|| mallee::alone::ask("garden.typed@mini", &root, "tell", &["lost"])) as &dyn Fn() -> Result<String, String>,
        &|| mallee::alone::ask_new(&root, "mini", "more", &["--with", "claude", "--say", "lost"]),
        &|| mallee(&["sub", "start", "claude", "--name", "more", "--worktree", "more", "--on", "mini", "lost"]),
    ] {
        share(true);
        let began = Instant::now();
        refused(tell());
        assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
    }
    mallee(&["sub", "board", "add", "a job"]).unwrap();
    refused(mallee(&["sub", "board", "give", "1", "typed"]));
    assert!(!mallee(&["sub", "board"]).unwrap().contains("typed"), "not given to a sub that was not told");
    assert!(!mux::all_panes().iter().any(|p| p.name == "more"));
    // an answer that does not say leaves it as it was
    net("fails");
    refused(mallee(&["sub", "ask", "typed", "lost"]));
    // one here is told all the same, and ssh is not asked
    let asks = calls("");
    mallee(&["sub", "ask", "near", "here"]).unwrap();
    until("the one here", || heard("mac").contains("here\n").then_some(()));
    assert_eq!(calls(""), asks);
    // the name given to another host says nothing of the one this thread is on
    let machines = dir.join("mac/.config/mallee/runtimes.json");
    let kept = std::fs::read_to_string(&machines).unwrap();
    std::fs::write(&machines, kept.replace("fixture", "other")).unwrap();
    assert_eq!(can_send("mini"), Ok(()));
    assert!(pane("typed").can_send().is_err());
    std::fs::write(&machines, &kept).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!((heard("lab"), std::fs::read_to_string(Path::new(&pane("stream").stream).join("in.jsonl")).unwrap()), before, "nothing was typed");

    // back: the same send goes, and with it the word that it is offline
    net("up");
    mallee(&["sub", "answer", "typed", "--ask", &typed_id, "2"]).unwrap();
    until("the answer", || heard("lab").contains("picked 2").then_some(()));
    mux::tag(&asking, "state", &was);
    assert_eq!(can_send("mini"), Ok(()));
    // slow, a login refused, and a command failing there are not offline
    for (n, state) in ["slow", "login", "fails"].into_iter().enumerate() {
        net(state);
        share(state == "slow");
        mallee(&["sub", "ask", "typed", &format!("still {n}")]).unwrap();
        until(state, || heard("lab").contains(&format!("still {n}\n")).then_some(()));
        assert_eq!(can_send("mini"), Ok(()), "{state}");
    }
    // nor is what a command there says of another machine
    net("nested");
    assert!(!mallee::alone::ask("garden.typed@mini", &root, "tell", &["lost"]).unwrap_err().contains("offline"));
    assert_eq!(can_send("mini"), Ok(()));

    // what mallee holds to send stays held: the queue, first words, its subs' news, a sub's task
    net("offline");
    let mut queue = session(pane("typed").id);
    queue.queue = ["queued words", "after it"].map(|w| w.to_string().into()).into();
    queue.observe_turn(sub::State::Working);
    queue.see(Default::default());
    // its screen alone, maybe half drawn, sends nothing: what its hooks say on its pane here is read first, as the app does
    sends_queued(&mut queue);
    assert_eq!(waiting(&queue), ["queued words", "after it"]);
    let (state, title) = mux::state_and_title(&pane("typed").id).unwrap();
    queue.take(Msg::Pane(0, state, title));
    assert!(queue.rested, "at rest by its hooks too");
    sends_queued(&mut queue);
    assert_eq!(waiting(&queue), ["after it"], "tried");
    returned(&mut queue);
    assert!(queue.note.contains("mini is offline."), "{}", queue.note);
    assert_eq!(waiting(&queue), ["queued words", "after it"]);
    let mut first = session(pane("typed").id);
    (first.first, first.first_after) = (Some("first words".into()), Some(Instant::now()));
    first.see(Default::default());
    returned(&mut first);
    assert_eq!(first.first.as_deref(), Some("first words"));
    let mut news = session(pane("typed").id);
    mux::tag(&pane("near").id, "parent", &pane("typed").id);
    news.sub_news = vec![(pane("near").id, "1:replied".into(), "near came to this".into())];
    news.see(Default::default());
    returned(&mut news);
    assert_eq!(news.sub_news.len(), 1);
    // and is not tried over and over meanwhile
    let asks = calls("");
    for s in [&mut queue, &mut first, &mut news] { for _ in 0..5 { s.see(Default::default()); sends_queued(s); } }
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(calls(""), asks);
    let kept_since = Instant::now();

    net("up");
    mallee(&["sub", "ask", "typed", "there"]).unwrap();
    mux::tag(&pane("typed").id, "pending", "held task");
    net("offline");
    let _ = mallee(&["sub", "wait", "typed", "--timeout", "6"]);
    assert_eq!(mux::tagged(&pane("typed").id, "pending"), "held task");
    net("up");
    mallee(&["sub", "ask", "typed", "there again"]).unwrap();
    let _ = mallee(&["sub", "wait", "typed", "--timeout", "6"]);
    assert_eq!(mux::tagged(&pane("typed").id, "pending"), "");
    assert_eq!(heard("lab").matches("held task\n").count(), 1);
    // a mallee killed as it gave one may have typed it: said so, and not typed again
    let began = (mallee::session::now() - 60).to_string();
    mux::tag(&pane("typed").id, "pending", "half given");
    mux::tag(&pane("typed").id, "giving", &began);
    let said = mallee(&["sub", "wait", "typed", "--timeout", "6"]).unwrap();
    assert!(said.contains("may already be there"), "{said}");
    assert_eq!((mux::tagged(&pane("typed").id, "pending"), mux::tagged(&pane("typed").id, "giving")), (String::new(), String::new()));
    assert!(!heard("lab").contains("half given"));
    assert_eq!(mux::tagged(&pane("typed").id, "sent"), began, "a reply it gave meanwhile is one to it");
    // nor is it idle, to be given another: whoever waits for all its subs waits for it still
    let said = mallee(&["sub", "wait", "--timeout", "1"]).unwrap();
    assert!(said.contains("typed claude still"), "{said}");

    // gone between the look at the project there and the words for its mallee
    net("leaving");
    refused(mallee::alone::ask("garden.typed@mini", &root, "tell", &["lost"]));

    // a machine's stream finds it back, with nothing sent
    let (wake, woken) = std::sync::mpsc::channel();
    let at = root.clone();
    let (list, listed) = std::sync::mpsc::channel();
    std::thread::spawn(move || mallee::alone::follow_machines(&at, woken, move |all| list.send(all.len()).is_ok()));
    net("up");
    until("the stream to find it back", || { let _ = wake.send(()); can_send("mini").ok() });
    // a stream from before it went does not say it is there as it ends, nor when it was last seen
    let pid = until("the stream", || std::fs::read_to_string(dir.join("stream")).ok().filter(|p| !p.trim().is_empty()));
    net("offline");
    refused(mallee(&["sub", "ask", "typed", "lost"]));
    let lost = can_send("mini").unwrap_err();
    assert!(Command::new("kill").arg(pid.trim()).status().unwrap().success());
    let ended = Instant::now();
    while ended.elapsed() < Duration::from_secs(3) {
        assert_eq!(can_send("mini").map_err(|o| o.last_seen), Err(lost.last_seen));
        std::thread::sleep(Duration::from_millis(50));
    }

    // forgotten only once no sub from here is on it; its stream says it no more, and opens no more
    let e = mallee(&["machine", "remove", "mini"]).unwrap_err();
    assert!(e.contains("a sub started from here, runs on mini"), "{e}");
    assert!(mallee(&["machine", "list"]).unwrap().contains("mini"));
    std::fs::write(&machines, "[]").unwrap();
    let forgotten = || until("it to be forgotten", || { let _ = wake.send(()); listed.try_iter().last().filter(|n| *n == 0) });
    forgotten();
    // known again, it has one stream: the forgotten one is not there to open too
    let streams = || std::fs::read_to_string(dir.join("calls")).unwrap().lines().filter(|l| l.contains("mallee connect")).count();
    let before = streams();
    net("up");
    std::fs::write(&machines, &kept).unwrap();
    wake.send(()).unwrap();
    until("its stream", || can_send("mini").ok().filter(|_| streams() > before));
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(streams(), before + 1);
    net("offline");
    std::fs::write(&machines, "[]").unwrap();
    assert!(Command::new("kill").arg(std::fs::read_to_string(dir.join("stream")).unwrap().trim()).status().unwrap().success());
    forgotten();
    std::fs::write(&machines, &kept).unwrap();

    // no stream: asked about long after, it is looked at again behind the answer
    let file = std::fs::read_dir(dir.join("mac/.config/mallee/reach")).unwrap().next().unwrap().unwrap().path();
    net("slow");
    std::fs::write(&file, r#"{"seen":1000000,"lost":2000000}"#).unwrap();
    let began = Instant::now();
    assert_eq!(can_send("mini").unwrap_err().checked, 2000);
    assert!(began.elapsed() < Duration::from_secs(1), "does not wait on ssh");
    until("the look behind it", || can_send("mini").ok());

    // what was held goes, once
    net("up");
    std::thread::sleep(Duration::from_secs(31).saturating_sub(kept_since.elapsed()));
    for (s, words) in [(&mut queue, "queued words\n"), (&mut first, "first words\n"), (&mut news, "near came to this\n")] {
        s.see(Default::default());
        sends_queued(s);
        until(words, || heard("lab").contains(words).then_some(()));
    }
    assert_eq!(waiting(&queue), ["after it"]);
    assert_eq!(heard("lab").matches("queued words\n").count(), 1);
}

fn waiting(s: &Session) -> Vec<&str> { s.queue.iter().map(|q| q.words.as_str()).collect() }

/// As the screen does, which writes it down first (main.rs).
fn sends_queued(s: &mut Session) {
    if s.rested && !s.tries_later() && !s.queue.is_empty() {
        s.rested = false;
        let next = s.queue.remove(0);
        s.send_queued(next);
    }
}

/// Its stop key is ⌃C, which ends the stand-in agent: one still running had no key pressed.
fn stops(dir: &Path) {
    let net = |s: &str| std::fs::write(dir.join("net"), s).unwrap();
    for args in [&["machine", "add", "mini", "fixture"][..], &["sub", "start", "claude", "--name", "typed", "--worktree", "typed", "--on", "mini", "begin"]] {
        let out = Command::new(env!("CARGO_BIN_EXE_mallee")).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
    }
    let id = mux::all_panes().into_iter().find(|p| p.name == "typed").unwrap().id;
    mux::tag(&id, "state", "busy");
    let typed = mux::all_panes().into_iter().find(|p| p.id == id).unwrap();
    assert_eq!(sub::observe(&typed).0, sub::State::Working);

    net("offline");
    assert_eq!(sub::stop_turn(&typed).unwrap_err(), "mini is offline. Last seen just now.");
    std::thread::sleep(Duration::from_millis(500));
    assert!(mux::alive(&id), "a key was pressed");

    // back: the same stop presses it
    net("up");
    sub::stop_turn(&typed).unwrap();
    until("the key", || (!mux::alive(&id)).then_some(()));
}

/// A claude stopped at its question that doesn't say so: a clock under its message box is no sign of work, one above it is.
fn clock(dir: &Path) {
    script(&dir.join("asks"), r#"#!/bin/sh
printf '\033[2J\033[HWhich size?\n❯ 1. Basic\n  2. All\nEnter to select · ↑/↓ to navigate · Esc to cancel\n'
stty raw -echo; dd bs=1 count=1 >/dev/null 2>&1
rule=────────────────────────────────────────
printf '\033[2J'
while :; do
    now=$(date +%T); above=; under=
    [ "$1" = above ] && above=$now || under=$now
    printf '\033[H❯ make it %s\r\n\r\n%s\r\n❯ \r\n%s\r\n  shop %s\r\n' "$above" "$rule" "$rule" "$under"
    sleep .5
done
"#);
    for at in ["under", "above"] {
        let run = format!("'{}' {at}", dir.join("asks").display());
        let id = mallee::tmux::run(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", at, &run]).unwrap().trim().to_owned();
        for (k, v) in [("agent", "claude"), ("state", "asks")] { mux::tag(&id, k, v); }
        let pane = || mux::all_panes().into_iter().find(|p| p.id == id).unwrap();
        let shown = until("its question", || sub::observe(&pane()).1);
        let stopped = sub::stop_asking(&pane(), &shown);
        assert_eq!((stopped.is_ok(), pane().state.as_str()), if at == "under" { (true, "done") } else { (false, "asks") }, "{at}: {stopped:?}");
    }
}

/// Stopped before it answered, claude tells its hooks nothing: "busy" stays until the first Stop has seen to it.
fn rests(dir: &Path) {
    script(&dir.join("quiet"), r#"#!/bin/sh
stty raw -echo
rule=────────────────────────────────────────
printf '\033[2J\033[H%s\r\n❯ \r\n%s\r\n  ? for shortcuts\r\n' "$rule" "$rule"
while dd bs=1 count=1 2>/dev/null >> "$1"; do :; done
"#);
    let keys = dir.join("keys");
    let run = format!("'{}' '{}'", dir.join("quiet").display(), keys.display());
    let id = mallee::tmux::run(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", "quiet", &run]).unwrap().trim().to_owned();
    for (k, v) in [("agent", "claude"), ("state", "busy")] { mux::tag(&id, k, v); }
    until("its box", || mux::capture(&id).contains("? for shortcuts").then_some(()));
    let pane = || mux::all_panes().into_iter().find(|p| p.id == id).unwrap();
    let typed = || std::fs::read(&keys).unwrap_or_default();
    let shown = pane();
    let first = std::thread::spawn(move || sub::stop_turn(&shown));
    until("the key", || (!typed().is_empty()).then_some(()));
    let began = Instant::now();
    let again = sub::stop_turn(&pane()).unwrap_err();
    assert!(again.contains("pressed there a moment ago"), "{again}");
    first.join().unwrap().unwrap();
    assert_eq!(pane().state, "done");
    // past the time in which the first one is news
    std::thread::sleep(Duration::from_millis(3500).saturating_sub(began.elapsed()));
    assert_eq!(sub::stop_turn(&pane()).unwrap_err(), "The turn has ended");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(typed(), b"\x03");
}

/// The real app in a terminal of the test's own tmux.
fn app(dir: &Path) {
    let net = |s: &str| std::fs::write(dir.join("net"), s).unwrap();
    let heard = || std::fs::read_to_string(dir.join("lab/heard")).unwrap_or_default();
    let calls = || std::fs::read_to_string(dir.join("calls")).unwrap_or_default().lines().count();
    let tmux = |args: &[&str]| {
        let out = Command::new("tmux").arg("-S").arg(dir.join("mux")).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let screen = || tmux(&["capture-pane", "-p", "-t", "=app:"]);
    let shows = |what: &str, secs: u64| {
        let began = Instant::now();
        while !screen().contains(what) {
            assert!(began.elapsed() < Duration::from_secs(secs), "no {what:?} on\n{}", screen());
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let types = |s: &str| { tmux(&["send-keys", "-t", "=app:", "-l", s]); };
    let enter = || { std::thread::sleep(Duration::from_millis(300)); tmux(&["send-keys", "-t", "=app:", "Enter"]); };
    let clear = |s: &str| for _ in s.chars() { tmux(&["send-keys", "-t", "=app:", "BSpace"]); };
    // letters typed one by one until it says so, each shown in less than the 3s ssh takes
    let live_until = |what: &str| {
        let mut typed = String::new();
        while !screen().contains(what) {
            assert!(typed.len() < 60, "no {what:?} on\n{}", screen());
            typed.push('x');
            types("x");
            shows(&typed, 2);
            std::thread::sleep(Duration::from_millis(200));
        }
        clear(&typed);
    };
    let mallee = |at: &Path, args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_mallee")).args(args).current_dir(at).output().unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
    };
    // a sub on the machine, the first agent of a checkout here
    let (main, side) = (dir.join("mac/src/garden"), dir.join("mac/src/garden.side"));
    assert!(Command::new("git").args(["worktree", "add", "-q", "-b", "side"]).arg(&side).status().unwrap().success());
    mallee(&main, &["machine", "add", "mini", "fixture"]);
    mallee(&side, &["sub", "start", "claude", "--name", "typed", "--worktree", "typed", "--on", "mini", "begin"]);
    tmux(&["new-session", "-d", "-s", "app", "-x", "150", "-y", "45", "-c", main.to_str().unwrap(), env!("CARGO_BIN_EXE_mallee")]);
    shows("garden", 15);

    // its stream open and heard first: a machine whose word comes while a send asks for it is there, and is
    // told; one whose stream never opened is tried again and again
    shows("1 of 1 responding", 15);
    // its hooks are on its machine, so it says no conversation here: told all the same, once
    let typed = mux::all_panes().into_iter().find(|p| p.name == "typed").unwrap();
    assert!(typed.conversation().is_empty(), "{typed:?}");
    types("/next garden.side first words");
    enter();
    shows("told garden.side", 40);
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(heard().matches("first words\n").count(), 1, "{}", heard());
    // told once it rests: ssh takes 3s to find the machine gone, and what is typed shows all the while
    net("sinking");
    let _ = std::fs::remove_file(dir.join("master"));
    types("/next garden.side later words");
    enter();
    live_until("Kept, to send later.");
    shows("mini is offline.", 1);
    // and it is not asked over and over
    let asked = calls();
    std::thread::sleep(Duration::from_secs(6));
    assert_eq!(calls(), asked);
    assert!(!heard().contains("later words"));
    net("up");
    // told to all is not what waits for one, in the same words: that goes too, once
    types("/all later words");
    enter();
    let began = Instant::now();
    while heard().matches("later words\n").count() < 2 {
        assert!(began.elapsed() < Duration::from_secs(40), "not told twice: {}\n{}", heard(), screen());
        std::thread::sleep(Duration::from_millis(200));
    }

    // what is being sent cannot be taken back and sent again; what waits behind it can, and that sends nothing twice
    let count = |words: &str| heard().matches(&format!("{words}\n")).count();
    let slow = || { net("slow"); let _ = std::fs::remove_file(dir.join("master")); };
    let alt_up = || { tmux(&["send-keys", "-t", "=app:", "M-Up"]); };
    let next = |words: &str| { types(&format!("/next garden.side {words}")); enter(); shows("❯", 2); };
    let told = |words: &str, n: usize| {
        let began = Instant::now();
        while count(words) < n {
            assert!(began.elapsed() < Duration::from_secs(40), "{words}: {}\n{}", heard(), screen());
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    slow();
    next("held words");
    alt_up();
    shows("garden.side is being told now", 2);
    assert!(!screen().contains("/next garden.side"));
    told("held words", 1);
    shows("told garden.side", 5);
    slow();
    next("one");
    next("two");
    alt_up();
    shows("/next garden.side two", 2);
    clear("/next garden.side two");
    told("one", 1);
    std::thread::sleep(Duration::from_secs(8));
    assert_eq!((count("held words"), count("one"), count("two")), (1, 1, 0));

    // an answer that comes back late leaves the question you have moved to, and the next digit answers no other
    let other = dir.join("mac/src/garden.other");
    assert!(Command::new("git").args(["worktree", "add", "-q", "-b", "other"]).arg(&other).status().unwrap().success());
    net("up");
    mallee(&other, &["sub", "start", "claude", "--name", "near", "begin"]);
    mallee(&other, &["sub", "ask", "near", "ask yes"]);
    mallee(&side, &["sub", "ask", "typed", "ask"]);
    let key = |k: &str| { tmux(&["send-keys", "-t", "=app:", k]); std::thread::sleep(Duration::from_millis(400)); };
    // as its hook does: the question is named, else the Inbox leaves it to its thread
    let names = |id: &str| for (k, v) in [("permission", "one"), ("state", "asks")] { mux::tag(id, k, v); };
    names(&mux::all_panes().into_iter().find(|p| p.name == "near").unwrap().id);
    types("/dash");
    enter();
    // the one on the machine has no hooks here: its screen alone says that it asks, and it is listed for that
    shows("2 items", 15);
    let began = Instant::now();
    while !screen().contains("1  Yes") {
        assert!(began.elapsed() < Duration::from_secs(15), "no Yes\n{}", screen());
        key("C-l");
    }
    names(&typed.id);
    // (read again, named, before it is turned to: one that changes in hand takes no key)
    std::thread::sleep(Duration::from_secs(4));
    key("C-l");
    shows("1  Basic", 5);
    slow();
    key("1");
    shows("Send “Basic” to claude on mini", 2);
    key("Enter");
    shows("Sending to claude", 2);
    key("C-l");
    shows("1  Yes", 2);
    assert!(!screen().contains("1  Basic"), "still on the answered one\n{}", screen());
    shows("Sent to claude on mini", 15);
    key("1");
    std::thread::sleep(Duration::from_secs(2));
    assert!(heard().contains("picked"), "{}", heard());
    let near = std::fs::read_to_string(dir.join("mac/heard")).unwrap();
    assert!(!near.contains("picked") && screen().contains("1  Yes") && !screen().contains("1  Basic"), "{near}\n{}", screen());
    // (its hook says that it went on)
    mux::tag(&typed.id, "state", &typed.state);
    key("Escape");

    // an answer it gives by itself does not hold the screen either
    mallee(&side, &["sub", "ask", "typed", "ask yes"]);
    net("sinking");
    let _ = std::fs::remove_file(dir.join("master"));
    types("/auto garden.side");
    enter();
    live_until("Answer unconfirmed · mini is offline.");
}
