//! The ACP client against tests/acp_stand.py, playing grok, opencode and agy, and every fault it plays.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mallee_driver::wire::{self, Event, Image, Kind, Start, State, Wire};

const PLAYS: [&str; 3] = ["grok", "opencode", "agy"];

struct Stage {
    root: PathBuf,
    n: std::cell::Cell<u32>,
}

impl Stage {
    fn new(name: &str) -> Stage {
        let root = std::env::temp_dir().join(format!("mallee-acp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let stand = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/acp_stand.py");
        for play in PLAYS {
            let at = root.join(play);
            std::fs::copy(&stand, &at).unwrap();
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Stage { root, n: Default::default() }
    }

    fn start(&self, play: &str, fault: &str, more: impl FnOnce(&mut Start)) -> (PathBuf, Result<u32, String>) {
        self.n.set(self.n.get() + 1);
        let dir = self.root.join(format!("stream{}", self.n.get()));
        let path = format!("{}:{}", self.root.display(), std::env::var("PATH").unwrap());
        let home = self.root.join("home").to_string_lossy().into_owned();
        let env = [
            ("PATH", path),
            ("ACP_STAND_FAULT", fault.into()),
            ("ACP_STAND_HOME", home),
            ("OPENCODE_CONFIG_CONTENT", String::new()),
            ("MALLEE_ACP_TRY", "grok".into()),
        ];
        let mut s = Start { dir: dir.clone(), cwd: self.root.clone(), agent: play.into(), env: env.map(|(k, v)| (k.to_string(), v)).into(), ..Default::default() };
        more(&mut s);
        let w = wire::of(play).unwrap();
        let started = w.start(&s);
        (dir, started)
    }

    /// Started and told `stand:<order>` (or words).
    fn told(&self, play: &str, words: &str) -> (PathBuf, &'static dyn Wire) {
        let (dir, started) = self.start(play, "", |s| s.task = words.into());
        started.unwrap_or_else(|e| panic!("{play} {words}: {e}"));
        (dir, wire::of(play).unwrap())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        for d in std::fs::read_dir(&self.root).into_iter().flatten().flatten() {
            let _ = mallee_driver::headless::stop(&d.path());
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn until<T>(what: &str, look: impl Fn() -> Option<T>) -> T {
    let began = Instant::now();
    loop {
        if let Some(t) = look() { return t; }
        assert!(began.elapsed() < Duration::from_secs(20), "{what} never came");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn rests(w: &dyn Wire, dir: &Path) {
    until("rest", || (w.state(dir) == Some(State::Resting)).then_some(()));
}

fn failed(w: &dyn Wire, dir: &Path) -> String {
    until("failure", || match w.state(dir) { Some(State::Failed(why)) => Some(why), _ => None })
}

/// Every answer in in.jsonl: (id, the line).
fn answers(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("in.jsonl")).unwrap().lines().filter(|l| l.contains("\"outcome\"")).map(String::from).collect()
}

#[test]
fn a_turn_on_each_with_words_plan_usage_and_picture() {
    let stage = Stage::new("turn");
    for play in PLAYS {
        let (dir, w) = stage.told(play, "stand:plan");
        rests(w, &dir);
        let (events, _) = w.events(&dir, 0);
        assert!(events.iter().any(|e| matches!(e, Event::Plan(p) if p.len() == 2)), "{play} {events:?}");
        assert!(events.iter().any(|e| matches!(e, Event::Usage { used: 12, size: 128000, .. })));
        assert_eq!(events.last(), Some(&Event::Ended { failed: None }));
        assert_eq!(w.last_said(&dir), format!("{play} stand-in"));
        assert!(w.can(&dir).images && w.can(&dir).resume);
        assert_eq!(w.can(&dir).fork, play != "grok");
        assert!(w.settings(&dir).iter().any(|s| s.kind == Kind::Model));
        w.tell(&dir, "look", &[Image { mime: "image/png".into(), data: "AA==".into() }]).unwrap();
        rests(w, &dir);
        assert_eq!(w.last_said(&dir), "look saw a picture");
    }
}

#[test]
fn model_effort_and_mode_are_set_where_offered() {
    let stage = Stage::new("set");
    let (dir, started) = stage.start("opencode", "", |s| s.model = "shop-zero".into());
    started.unwrap();
    assert_eq!(wire::of("opencode").unwrap().mode(&dir), Ok(String::new()), "a model change repeats the current mode");
    for play in ["opencode", "agy"] {
        let (dir, started) = stage.start(play, "", |s| (s.model, s.effort, s.mode) = ("shop-zero".into(), "high".into(), "plan".into()));
        started.unwrap();
        let w = wire::of(play).unwrap();
        let now: Vec<_> = w.settings(&dir).into_iter().map(|s| s.current).collect();
        assert_eq!(now, ["shop-zero", "high", "plan"], "{play}");
        assert!(w.set(&dir, "model", "no-such").is_err());
        let (_, gone) = stage.start(play, "", |s| s.model = "no-such".into());
        assert!(gone.unwrap_err().contains("offers no model"));
    }
}

#[test]
fn a_permission_is_answered_once_and_a_stopped_turn_cancels_it() {
    let stage = Stage::new("ask");
    for play in PLAYS {
        let (dir, w) = stage.told(play, "stand:ask");
        let r = until("the question", || w.pending(&dir));
        assert!(r.asks.text.starts_with("Allow it? Ran echo stand-1"), "{play}: {}", r.asks.text);
        // never for good where it can be refused once
        let (expected, reject): (&[&str], &str) = if play == "opencode" {
            (&["Allow once", "Always allow", "Reject"], "Reject")
        } else {
            (&["Allow once", "Allow always", "Reject once"], "Reject once")
        };
        assert_eq!(r.asks.options, expected, "{play}");
        assert_eq!(w.state(&dir), Some(State::Waiting));
        w.answer(&dir, &r.id, &r.asks, reject).unwrap();
        assert!(w.answer(&dir, &r.id, &r.asks, "Allow once").is_err());
        rests(w, &dir);
        assert_eq!(answers(&dir).len(), 1);
        // cancelled while the person presses
        let (dir, w) = stage.told(play, "stand:cancel-while-press");
        let r = until("the question", || w.pending(&dir));
        w.stop_turn(&dir).unwrap();
        assert!(w.answer(&dir, &r.id, &r.asks, "Allow once").is_err());
        rests(w, &dir);
        assert!(answers(&dir).iter().all(|a| a.contains("cancelled")) && answers(&dir).len() == 1);
    }
}

#[test]
fn two_permissions_and_one_sent_twice() {
    let stage = Stage::new("two");
    for play in PLAYS {
        let (dir, w) = stage.told(play, "stand:two-permissions");
        let first = until("the first", || w.pending(&dir));
        w.answer(&dir, &first.id, &first.asks, "Allow once").unwrap();
        let second = until("the second", || w.pending(&dir).filter(|p| p.id != first.id));
        assert!(second.asks.text.contains("echo stand-2"), "{play}: {}", second.asks.text);
        assert!(w.answer(&dir, &first.id, &first.asks, "Allow once").is_err());
        let reject = if play == "opencode" { "Reject" } else { "Reject once" };
        w.answer(&dir, &second.id, &second.asks, reject).unwrap();
        rests(w, &dir);
        let (dir, w) = stage.told(play, "stand:same-id-twice");
        let r = until("the question", || w.pending(&dir));
        w.answer(&dir, &r.id, &r.asks, "Allow once").unwrap();
        assert!(w.pending(&dir).is_none());
        until("the end", || (!matches!(w.state(&dir), Some(State::Working))).then_some(()));
        assert_eq!(answers(&dir).len(), 1);
    }
}

#[test]
fn an_agent_that_dies_or_is_cut_off_is_said() {
    let stage = Stage::new("dies");
    for play in PLAYS {
        for order in ["kill-turn", "kill-answer", "kill-permission"] {
            let (dir, w) = stage.told(play, &format!("stand:{order}"));
            assert!(failed(w, &dir).contains("ended"), "{play} {order}");
            assert!(w.pending(&dir).is_none(), "nothing is asked by the dead");
            assert!(w.tell(&dir, "x", &[]).is_err());
        }
        assert!(stage.start(play, "dies-on-start", |_| {}).1.unwrap_err().contains("ended"), "{play}");
    }
}

#[test]
fn what_it_refuses_at_the_start_or_in_a_turn_is_said() {
    let stage = Stage::new("refuses");
    for play in PLAYS {
        assert!(stage.start(play, "not-signed-in", |_| {}).1.unwrap_err().contains("not signed in"), "{play}");
        // (an old one that still speaks v1 can't be told from a new one)
        stage.start(play, "too-old", |_| {}).1.unwrap();
        for (order, word) in [("limit", "limit reached"), ("model-gone", "model gone")] {
            let (dir, w) = stage.told(play, &format!("stand:{order}"));
            assert_eq!(failed(w, &dir), word, "{play}");
            w.tell(&dir, "stand:tool", &[]).unwrap();
            if order == "limit" { rests(w, &dir); }
        }
        let (dir, started) = stage.start(play, "no-image", |_| {});
        started.unwrap();
        let picture = Image { mime: "image/png".into(), data: "AA==".into() };
        assert!(wire::of(play).unwrap().tell(&dir, "look", &[picture]).unwrap_err().why().contains("no pictures"));
    }
}

#[test]
fn bad_lines_are_passed_over() {
    let stage = Stage::new("lines");
    for play in PLAYS {
        for fault in ["huge-line", "bad-json", "control-chars"] {
            let (dir, started) = stage.start(play, fault, |s| s.task = "shop".into());
            started.unwrap_or_else(|e| panic!("{play} {fault}: {e}"));
            let w = wire::of(play).unwrap();
            rests(w, &dir);
            assert_eq!(w.last_said(&dir), "shop", "{play} {fault}");
            assert!(w.events(&dir, 0).0.iter().all(|e| !matches!(e, Event::Words(t) if t.len() > 4000 || t.contains('\u{1}'))));
        }
    }
}

#[test]
fn taken_up_again_after_it_is_gone_and_forked() {
    let stage = Stage::new("resume");
    for play in PLAYS {
        let (dir, w) = stage.told(play, "shop");
        rests(w, &dir);
        let id = w.session(&dir).unwrap();
        mallee_driver::headless::stop(&dir).unwrap();
        let (again, started) = stage.start(play, "", |s| (s.resume, s.task) = (Some(id.clone()), "more".into()));
        started.unwrap_or_else(|e| panic!("{play}: {e}"));
        rests(w, &again);
        assert_eq!((w.session(&again), w.last_said(&again).as_str()), (Some(id.clone()), "more"));
        let (forked, started) = stage.start(play, "", |s| (s.resume, s.fork) = (Some(id.clone()), true));
        if play == "grok" {
            assert!(started.unwrap_err().contains("can't fork"));
        } else {
            started.unwrap();
            assert_ne!(w.session(&forked), Some(id));
        }
    }
}
