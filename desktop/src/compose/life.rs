//! A thread's whole life with a real agent process: it dies, is taken up again, is stopped; the person's words with it.
//! Each test runs again in a process of its own, with a private home and tmux (tests/life.py).
use super::*;
use crate::{Catalog, Shell, ThreadKey};
use gpui::{Entity, TestAppContext, VisualTestContext, size};
use mallee::mux;
use std::{env, fs, path::PathBuf, process::Command};

fn fixture() -> Option<PathBuf> {
    if let Some(repo) = env::var_os("MALLEE_DESKTOP_FIXTURE") {
        return Some(repo.into());
    }
    let result = Command::new("python3")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/life.py"))
        .arg(env::current_exe().unwrap())
        .arg(std::thread::current().name().unwrap())
        .status()
        .unwrap();
    assert!(result.success());
    None
}

/// The window, reading the sidebar when told to as it does by itself every few seconds.
struct Life<'a> {
    repo: PathBuf,
    view: Entity<Shell>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Life<'a> {
    fn new(repo: PathBuf, app: &'a mut TestAppContext) -> Self {
        app.set_global(Theme::dark());
        app.update(|cx| cx.bind_keys(crate::bindings(cfg!(target_os = "macos"))));
        let agents = vec![mallee::agents::AgentInfo { name: "claude".into(), installed: true, ..Default::default() }];
        let data = Some(Catalog::once(&repo));
        let (view, cx) = app.add_window_view(|_, _| Shell {
            data,
            agents: Some(Arc::new(agents)),
            agents_read: Some(Task::ready(())),
            ..Default::default()
        });
        view.update(cx, |s, cx| s.restore_new_threads(cx));
        cx.update(|window, _| window.activate_window());
        cx.simulate_resize(size(px(1200.), px(900.)));
        Self { repo, view, cx }
    }

    fn tick(&mut self) {
        self.cx.executor().advance_clock(Duration::from_millis(500));
        self.cx.run_until_parked();
    }

    fn until(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
        for _ in 0..500 {
            self.tick();
            if done(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("waited for {what}: {}, told {:?}", self.says(), self.told());
    }

    /// The sidebar read again.
    fn read(&mut self) {
        let mut data = Catalog::once(&self.repo);
        self.view.update(self.cx, |s, cx| {
            s.with_opened(&mut data);
            s.data = Some(data);
            s.show_listed(cx);
        });
        self.tick();
    }

    /// Each thread listed: its title and state.
    fn rows(&mut self) -> Vec<(String, State)> {
        self.view.read_with(self.cx, |s, _| {
            let threads = &s.data.as_ref().unwrap().projects[0].threads;
            threads.iter().map(|t| (t.title().to_owned(), t.state)).collect()
        })
    }

    fn select(&mut self, title: &str) {
        self.view.update(self.cx, |s, cx| {
            let threads = &s.data.as_ref().unwrap().projects[0].threads;
            let key: ThreadKey = threads.iter().find(|t| t.title() == title).unwrap().key();
            s.select(key, cx);
        });
        self.tick();
        // As a click on its composer does.
        let focus = self.compose(|c| c.focus.clone());
        self.cx.update(|window, cx| window.focus(&focus, cx));
    }

    fn compose<T>(&mut self, read: impl FnOnce(&Compose) -> T) -> T {
        self.view.read_with(self.cx, |s, cx| read(&s.document.as_ref().expect("a thread").read(cx).compose))
    }

    fn says(&mut self) -> String {
        self.view.read_with(self.cx, |s, cx| {
            let Some(doc) = &s.document else { return "no thread open".into() };
            let c = &doc.read(cx).compose;
            format!(
                "state {:?}, pane {:?}, draft {:?}, pending {:?}, queue {:?}, replaced {}, notice {:?}",
                c.state,
                c.pane.as_ref().map(|p| &p.id),
                c.draft.buf.text,
                c.pending,
                c.queue,
                c.replaced,
                c.notice.as_ref().map(|n| &n.0)
            )
        })
    }

    fn keys(&mut self, words: &str, key: &'static str) {
        self.cx.simulate_input(words);
        self.cx.simulate_keystrokes(key);
        self.cx.run_until_parked();
    }

    fn click(&mut self, id: &'static str) {
        let at = self.cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}: {}", self.says())).center();
        self.cx.simulate_click(at, Default::default());
        self.cx.run_until_parked();
    }

    /// What the agents began a turn with, in order.
    fn told(&self) -> Vec<String> {
        let told = fs::read_to_string(self.repo.parent().unwrap().join("home/told")).unwrap_or_default();
        told.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    /// A new thread with these first words, open once its agent answered.
    fn start(&mut self, words: &str) -> String {
        self.view.update(self.cx, |s, cx| s.open_new_thread(false, "", cx));
        self.cx.run_until_parked();
        self.view.update(self.cx, |s, cx| {
            s.new_thread.as_ref().unwrap().update(cx, |v, _| (v.agent, v.model) = ("claude".into(), String::new()))
        });
        self.keys(words, "enter");
        let first = words.to_owned();
        self.until("its thread", |l| {
            l.read();
            l.rows().iter().any(|r| *r == (first.clone(), State::Done)) && l.view.read_with(l.cx, |s, _| s.document.is_some())
        });
        self.compose(|c| c.pane.as_ref().unwrap().id.clone())
    }

    /// Sent, and the agent at work on it.
    fn works_on(&mut self, words: &str) {
        self.keys(words, "enter");
        self.until("the turn", |l| l.compose(|c| c.working() && c.pending.is_empty()));
    }

    /// Its process goes, as in a crash: tmux keeps the pane.
    fn dies(&mut self, pane: &str) {
        let pid = mux::pid(pane).unwrap().to_string();
        assert!(Command::new("kill").args(["-9", &pid]).status().unwrap().success());
        self.until("its end", |_| !mux::alive(pane));
        assert!(mux::all_panes().iter().any(|p| p.id == pane && p.alive == Some(false)));
    }
}

/// opencode's window says which session it shows (mallee's plugin in it), and nothing else does: the list, the terminal
/// app and a message go by that alone. After /new, and where nothing is said, the old thread's words never go there.
#[test]
fn an_opencode_is_in_the_thread_its_window_says_and_in_no_other() {
    use std::os::unix::fs::PermissionsExt;
    let Some(repo) = fixture() else { return };
    let home = PathBuf::from(env::var_os("HOME").unwrap());
    let data = env::var_os("XDG_DATA_HOME").map_or(home.join(".local/share"), PathBuf::from).join("opencode");
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo.clone(), &mut app);
    let at = repo.to_string_lossy().into_owned();
    let pane = mux::open(&at, &at, "opencode", &["cat".into()]).unwrap();
    mux::tag(&pane, "since", &(mallee::now() - 60).to_string());
    // As an earlier mallee left it.
    mux::tag(&pane, "conv", "ses_1");
    let ms = mallee::now() * 1000;
    let info = serde_json::json!({ "id": "ses_1", "title": "Pick the plums", "location": { "directory": at }, "time": { "created": ms, "updated": ms, "busy": ms, "idle": ms } });
    let list = serde_json::json!({ "data": [info], "cursor": {} });
    let whole = serde_json::json!({ "info": info, "messages": [{ "type": "user", "text": "Pick the plums", "time": { "created": ms } }] });
    // Taken up again it is a window, which says its session where the plugin is.
    let program = home.join("bin/opencode");
    let window = "[ ! -e \"$HOME/plugin\" ] || tmux -S \"$MALLEE_MUX_TMUX_SOCKET\" set-option -p -t \"$TMUX_PANE\" @mallee_session ses_1; echo '┃ Build · gpt-5'; exec cat";
    fs::write(&program, format!("#!/bin/sh\ncase $1 in api) echo '{list}';; session) echo '{whole}';; *) {window};; esac\n")).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("opencode.db"), "").unwrap();
    let find = || {
        let t = mallee::session::Target { pane: pane.clone(), agent: "opencode".into(), conversation: "ses_1".into(), ..Default::default() };
        mallee::session::find(&t, &at).map(|c| c.id)
    };
    let listed = |l: &mut Life| {
        l.read();
        l.view.read_with(l.cx, |s, _| {
            let threads = &s.data.as_ref().unwrap().projects[0].threads;
            let thread = threads.iter().find(|t| t.head.conv.id == "ses_1").expect("the thread");
            (thread.head.clone(), thread.pane.clone().filter(|p| p.id == pane))
        })
    };

    // Said: the list, the terminal app and what a message is checked against agree.
    mux::tag(&pane, "session", "ses_1");
    let (_, shown) = listed(&mut l);
    let mut shown = Some(shown.expect("its window"));
    assert!(shown.as_ref().unwrap().current(&mux::all_panes()).is_ok());
    assert_eq!(find().as_deref(), Some("ses_1"));

    // /new: neither the page that was open nor the thread opened again has that window.
    mux::untag(&pane, "session");
    let (head, none) = listed(&mut l);
    assert!(none.is_none() && find().is_none());
    let say = |to: &mut Option<Arc<Pane>>| delivery::deliver(&head, to, &mut None, delivery::Action::Say("Now the pears".into()), &Default::default());
    assert!(say(&mut shown).unwrap_err().contains("Nothing was sent"));

    // Nor is a second one started while that window says nothing: it may show this thread after all.
    let running = || mux::all_panes().into_iter().filter(|p| p.agent == "opencode" && p.alive != Some(false)).map(|p| p.id).collect::<Vec<_>>();
    let mut again = None;
    let refused = |r: Result<bool, String>| assert!(r.unwrap_err().contains("doesn't say which conversation"));
    refused(say(&mut again));
    assert_eq!(running(), std::slice::from_ref(&pane));
    // On its start page it shows none, and says so for as long as it runs.
    let can = || mux::can_resume(&head.conv, &mux::all_panes()).is_ok();
    mux::tag(&pane, "start", "999999");
    assert!(!can());
    mux::tag(&pane, "start", &mux::pid(&pane).unwrap().to_string());
    assert!(can());
    mux::untag(&pane, "start");
    assert!(!can());

    // Once it says another, the thread is taken up again in a window of its own. One that never says what it shows is
    // not kept for the next message, which starts no third.
    mux::tag(&pane, "session", "ses_2");
    let _ = say(&mut again);
    assert!(again.is_none(), "{again:?}");
    let both = running();
    assert_eq!(both.len(), 2);
    refused(say(&mut again));
    assert_eq!(running(), both);
    mux::close(both.iter().find(|id| **id != pane).unwrap());
    fs::write(home.join("plugin"), "").unwrap();
    let _ = say(&mut again);
    let again = again.expect("a window of its own");
    assert_eq!((again.conversation(), again.id == pane), ("ses_1", false));
    assert!(!mux::capture(&pane).contains("pears"), "{}", mux::capture(&pane));
}

// 1. The page kept the dead pane while something was unsent, and refused every message for good.
#[test]
fn words_go_to_the_living_agent_of_a_thread_whose_first_one_died() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    let first = l.start("Export notes");
    l.works_on("a long job");
    l.keys("not sent yet", "left");
    l.dies(&first);
    l.tick();
    // The sidebar reads nobody in it: as while two panes had its conversation.
    l.view.update(l.cx, |s, cx| {
        s.data.as_mut().unwrap().projects[0].threads[0].pane = None;
        s.open_selected(cx);
    });
    l.cx.simulate_keystrokes("enter");
    l.until("the words", |l| l.told().len() == 3);
    assert_eq!(l.told(), ["Export notes", "a long job", "not sent yet"]);
    l.until("rest", |l| l.compose(|c| c.state == State::Done && c.pending.is_empty()));
    assert_ne!(l.compose(|c| c.pane.as_ref().unwrap().id.clone()), first);
    // And the next, to the same one.
    l.works_on("another long job");
    assert_eq!(mux::all_panes().iter().filter(|p| p.alive == Some(true)).count(), 1);
}

// 5. It said "The agent changed. Select a thread to continue", with the thread selected and no composer.
#[test]
fn a_thread_whose_agent_dies_in_view_says_so_and_can_be_written_to() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    let first = l.start("Export notes");
    l.works_on("a long job");
    l.keys("half a", "left");
    l.dies(&first);
    l.read();
    assert!(!l.compose(|c| c.replaced), "{}", l.says());
    assert!(l.cx.debug_bounds("agent-stopped").is_some());
    // Left and come back to, the words are there still.
    l.view.update(l.cx, |s, cx| s.open_new_thread(false, "", cx));
    l.cx.run_until_parked();
    l.select("Export notes");
    assert_eq!(l.compose(|c| c.draft.buf.text.clone()), "half a");
    l.cx.simulate_keystrokes("end");
    l.keys(" thought", "enter");
    l.until("the words", |l| l.told().len() == 3);
    assert_eq!(l.told()[2], "half a thought");
    l.until("rest", |l| l.compose(|c| c.state == State::Done));
    assert!(l.cx.debug_bounds("agent-stopped").is_none());
}

// The same for an agent whose conversation is kept nowhere: only its pane says whose the page is.
#[test]
fn an_ended_pane_with_no_conversation_is_still_its_threads() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (view, cx) = app.add_window_view(|_, cx| ThreadView::new(mallee::readers::Conversation::default(), cx));
    let pane = |id: &str, cwd: &str, alive: bool| {
        Pane { id: id.into(), agent: "pi".into(), cwd: cwd.into(), pid: 7, alive: Some(alive), ..Default::default() }
    };
    let thread = |p: Pane| crate::Thread {
        head: ConversationHead { pane: p.id.clone(), agent: p.agent.clone(), ..Default::default() },
        pane: Some(Arc::new(p)),
        state: State::Failed,
        project: Some(0),
        remote: None,
        subs: vec![],
        day: crate::catalog::Day::Today,
        started: 0,
    };
    view.update(cx, |v, cx| {
        v.bind(&thread(pane("%1", "/repo", true)), cx);
        // tmux says no folder for it any more, and the newest none of its pid.
        assert!(v.belongs_to(&thread(Pane { pid: 0, ..pane("%1", "", false) })));
        assert!(!v.belongs_to(&thread(pane("%2", "", false))));
    });
}

// 9. The dead pane and the one that took the conversation up are one thread.
#[test]
fn a_conversation_taken_up_again_is_listed_once_with_its_living_agent() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    let mut pane = l.start("Export notes");
    // Again after the second one died too: two dead panes have it then.
    for words in ["a long job", "one more long job"] {
        l.works_on(words);
        l.read();
        assert_eq!(l.rows(), [("Export notes".to_owned(), State::Working)]);
        l.dies(&pane);
        l.read();
        assert_eq!(l.rows(), [("Export notes".to_owned(), State::Failed)]);
        // Come back to, so that it can be written to.
        l.view.update(l.cx, |s, cx| s.open_new_thread(false, "", cx));
        l.cx.run_until_parked();
        l.select("Export notes");
        let before = l.told().len();
        l.keys("are you there", "enter");
        l.until("the words", |l| l.told().len() == before + 1);
        l.until("rest", |l| l.compose(|c| c.state == State::Done && c.pending.is_empty()));
        l.read();
        assert_eq!(l.rows(), [("Export notes".to_owned(), State::Done)]);
        pane = l.compose(|c| c.pane.as_ref().unwrap().id.clone());
    }
}

// 4. What was sent stayed grey for good, and what was queued went with the composer.
#[test]
fn what_a_dead_agent_never_read_stays_to_be_sent_again() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    let first = l.start("Export notes");
    l.works_on("a long job");
    // Typed into its terminal while it works: only in its memory.
    l.keys("then the tests", "enter");
    l.until("the steering", |l| l.compose(|c| !c.sending && c.pending.len() == 1));
    l.keys("queued one", "alt-enter");
    assert_eq!(l.compose(|c| c.queue.clone()), ["queued one"]);
    assert!(l.cx.debug_bounds("unread-0").is_none());
    l.dies(&first);
    l.read();
    let there = |l: &mut Life| {
        assert_eq!(l.compose(|c| c.queue.clone()), ["queued one"], "{}", l.says());
        assert!(l.cx.debug_bounds("unread-0").is_some() && l.cx.debug_bounds("queued-0").is_some());
    };
    there(&mut l);
    l.view.update(l.cx, |s, cx| s.open_new_thread(false, "", cx));
    l.cx.run_until_parked();
    l.select("Export notes");
    there(&mut l);
    // Nothing goes by itself: not on a look, nor as time passes.
    for _ in 0..20 {
        l.tick();
    }
    assert_eq!(l.told(), ["Export notes", "a long job"]);
    // Sent again by the person: once, and the queued one after its turn.
    l.click("unread-send-0");
    l.until("both", |l| l.told().len() == 4);
    assert_eq!(l.told()[2..], ["then the tests", "queued one"]);
    l.until("rest", |l| l.compose(|c| c.state == State::Done && c.pending.is_empty() && c.queue.is_empty()));
    for _ in 0..20 {
        l.tick();
    }
    assert_eq!(l.told().len(), 4);
    // Or let go.
    l.works_on("another long job");
    l.keys("never mind", "enter");
    l.until("the steering", |l| l.compose(|c| !c.sending && c.pending.len() == 1));
    let second = l.compose(|c| c.pane.as_ref().unwrap().id.clone());
    l.dies(&second);
    l.read();
    l.click("unread-drop-0");
    assert!(l.compose(|c| c.pending.is_empty()) && l.cx.debug_bounds("unread-0").is_none());
}

// 18. It said only "Queued", with nothing running that would let it go.
#[test]
fn a_queue_held_by_a_stop_says_so_and_can_be_sent() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    l.start("Export notes");
    l.works_on("a long job");
    l.keys("queued one", "alt-enter");
    l.keys("queued two", "alt-enter");
    assert!(l.cx.debug_bounds("queued-send-0").is_none(), "it waits for the turn");
    l.cx.simulate_keystrokes("escape");
    l.until("the stop", |l| l.compose(|c| c.state == State::Done));
    for _ in 0..20 {
        l.tick();
    }
    assert_eq!(l.told().len(), 2, "not by itself after a stop");
    assert_eq!(l.compose(|c| c.held()), Some("Waits: you stopped claude".into()));
    l.click("queued-send-0");
    l.until("both", |l| l.told().len() == 4);
    assert_eq!(l.told()[2..], ["queued one", "queued two"]);
}

// Stop said "no longer working", and they were typed once the agent was up.
#[test]
fn words_that_wait_for_an_agent_still_starting_are_called_off_by_stop() {
    let Some(repo) = fixture() else { return };
    let home = repo.parent().unwrap().join("home");
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    let first = l.start("Export notes");
    let starts = |pane: &str| mux::tag(pane, "starting", &mallee::session::now().to_string());
    // The test has one thread for the page and the delivery: these keys come before the delivery goes on.
    let press = |l: &mut Life, keys: &[&'static str]| {
        l.cx.update(|window, cx| {
            for key in keys {
                window.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
            }
        });
    };
    let call_off = |l: &mut Life, words: &str| {
        l.cx.simulate_input(words);
        press(l, &["enter", "escape"]);
        assert_eq!(l.compose(|c| (c.draft.buf.text.clone(), c.pending.len(), c.sending)), (words.to_owned(), 0, true));
        assert!(l.says().contains(mallee::session::CALLED_OFF), "{}", l.says());
        // Its delivery is not over yet.
        press(l, &["enter"]);
        assert!(l.says().contains("still starting"), "{}", l.says());
    };
    let rest = |l: &mut Life, told: &[&str]| {
        l.until("the words", |l| l.told().len() >= told.len());
        l.until("rest", |l| l.compose(|c| !c.sending && !c.working() && c.state != State::Failed && c.pending.is_empty()));
        for _ in 0..10 {
            l.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(l.told(), told);
    };

    // One that runs, and whose agent comes up.
    starts(&first);
    call_off(&mut l, "sent twice");
    l.tick();
    mux::untag(&first, "starting");
    rest(&mut l, &["Export notes"]);
    assert_eq!(l.compose(|c| c.draft.buf.text.clone()), "sent twice");
    press(&mut l, &["enter"]);
    rest(&mut l, &["Export notes", "sent twice"]);
    assert_eq!(l.compose(|c| c.draft.buf.text.clone()), "");

    // One taken up again: it comes up without them.
    l.dies(&first);
    l.until("its end", |l| l.compose(|c| c.state == State::Failed));
    let late = home.join("late");
    fs::write(&late, "").unwrap();
    call_off(&mut l, "taken up");
    let up = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        fs::remove_file(late).unwrap();
    });
    rest(&mut l, &["Export notes", "sent twice"]);
    up.join().unwrap();
    let now = l.compose(|c| c.pane.clone()).unwrap();
    assert!(now.id != first && mux::alive(&now.id));
    assert_eq!(l.compose(|c| c.draft.buf.text.clone()), "taken up");
    press(&mut l, &["enter"]);
    rest(&mut l, &["Export notes", "sent twice", "taken up"]);

    // Called off in the middle of the wait, and not once they are typed.
    let head = l.compose(|c| c.head.clone());
    let deliver = |words: &str| {
        let call = Call::default();
        let (head, to, words, its) = (head.clone(), now.clone(), words.to_owned(), call.clone());
        let ends = std::thread::spawn(move || delivery::deliver(&head, &mut Some(to), &mut None, delivery::Action::Say(words), &its));
        std::thread::sleep(Duration::from_millis(500));
        assert!(call.waits() && !ends.is_finished());
        (call, ends)
    };
    starts(&now.id);
    let (call, ends) = deliver("never");
    assert!(call.off());
    assert_eq!(ends.join().unwrap().unwrap_err(), mallee::session::CALLED_OFF);
    let (call, ends) = deliver("this one");
    mux::untag(&now.id, "starting");
    ends.join().unwrap().unwrap();
    assert!(!call.off());
    rest(&mut l, &["Export notes", "sent twice", "taken up", "this one"]);

    // The page goes meanwhile: they are kept as not read, and not typed.
    starts(&now.id);
    l.cx.simulate_input("left");
    press(&mut l, &["enter"]);
    l.view.update(l.cx, |s, cx| s.document.as_ref().unwrap().update(cx, |v, _| v.compose.leave()));
    l.tick();
    mux::untag(&now.id, "starting");
    for _ in 0..10 {
        l.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!((l.told().len(), l.compose(|c| c.pending.len())), (4, 1));
}

// Once the words were called off, the Stop itself went to the agent, and a key can stop its start.
#[test]
fn an_agent_still_starting_gets_no_key_from_a_stop() {
    let Some(repo) = fixture() else { return };
    let typed = repo.parent().unwrap().join("home/typed");
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    let pane = l.start("Export notes");
    l.until("rest", |l| l.compose(|c| !c.sending && c.state == State::Done && c.pending.is_empty()));
    let before = fs::read(&typed).unwrap();
    // No hook has said anything of it yet, and its title turns.
    mux::untag(&pane, "state");
    mallee::tmux::run(&["select-pane", "-t", &pane, "-T", "⠋ claude"]).unwrap();
    let now = mux::all_panes().into_iter().find(|p| p.id == pane).unwrap();
    assert_eq!(mallee::sub::observe(&now).0, State::Working);
    mux::tag(&pane, "starting", &mallee::session::now().to_string());
    l.until("the look", |l| l.compose(|c| c.state == State::Idle));
    // As the page has it when the last look was before that.
    l.view.update(l.cx, |s, cx| {
        s.document.as_ref().unwrap().update(cx, |v, cx| {
            v.refresh_live(Live { state: State::Working, open: None }, cx);
            v.compose.queue.push("queued".into());
        });
    });
    l.cx.simulate_input("not yet");
    l.cx.update(|window, cx| {
        for key in ["enter", "escape"] {
            window.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
        }
    });
    assert!(l.compose(|c| matches!(c.then, Some(Action::Stop))), "{}", l.says());
    l.cx.run_until_parked();
    assert!(l.says().contains("no turn to stop"), "{}", l.says());
    mux::untag(&pane, "starting");
    mallee::tmux::run(&["select-pane", "-t", &pane, "-T", "claude"]).unwrap();
    for _ in 0..20 {
        l.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fs::read(&typed).unwrap(), before, "neither a key nor words");
    let kept = l.compose(|c| (c.draft.buf.text.clone(), c.queue.clone(), c.pending.len(), c.sending));
    assert_eq!(kept, ("not yet".into(), vec!["queued".to_owned()], 0, false));
}

// The same words said a moment before are another message: taken for this one, it was lost.
#[test]
fn a_turn_just_before_a_message_is_not_its_own() {
    let sent = "2026-12-22T02:00:01.500Z".parse::<jiff::Timestamp>().unwrap().as_millisecond();
    assert_eq!(since("2026-12-22T02:00:01.499Z", sent), Some(false));
    assert_eq!(since("2026-12-22T02:00:01.500Z", sent), Some(true));
    // Whole seconds: its own second counts, the one before does not.
    assert_eq!(since("2026-12-22T02:00:01Z", sent), Some(true));
    assert_eq!(since("2026-12-22T02:00:00Z", sent), Some(false));
    assert_eq!(since("", sent), None);
}

// 3. Unsent words were kept only as long as the window.
#[test]
fn unsent_words_are_there_after_a_restart_and_none_is_sent_twice() {
    let Some(repo) = fixture() else { return };
    let home = repo.parent().unwrap().join("home");
    // Each run ends as one that is killed: nothing is told to quit.
    let run = |go: &dyn Fn(&mut Life)| {
        let mut app = TestAppContext::single();
        let mut l = Life::new(repo.clone(), &mut app);
        go(&mut l);
        l.tick();
        l.tick();
    };
    let open = |l: &mut Life| {
        l.select("Export notes");
        l.tick();
    };
    let steer = |l: &mut Life, words: &str| {
        l.keys(words, "enter");
        l.until("the steering", |l| l.compose(|c| !c.sending && c.pending.len() == 1));
    };
    run(&|l| {
        l.start("Export notes");
        l.works_on("a long job");
        steer(l, "then the tests");
        l.keys("queued one", "alt-enter");
        l.keys("a draft I have not sent", "left");
        let pr = mallee::compose::Attachment::Pr { number: 68, title: "Release".into() };
        l.view.update(l.cx, |s, cx| s.document.as_ref().unwrap().update(cx, |v, _| v.compose.draft.buf.attached.push(pr)));
    });
    // Its agent worked on meanwhile: it has the one, which is not said to be unread, and gets the other after it.
    run(&|l| {
        open(l);
        let there = l.compose(|c| (c.draft.buf.text.clone(), c.draft.buf.attached.len(), c.queue.clone(), c.pending.len()));
        assert_eq!(there, ("a draft I have not sent".into(), 1, vec!["queued one".into()], 1));
        // The next key goes on with it: it came back selected, and one letter took its place.
        l.keys(" yet", "left");
        assert_eq!(l.compose(|c| c.draft.buf.text.clone()), "a draft I have not sent yet");
        assert!(l.cx.debug_bounds("unread-0").is_none());
        fs::write(home.join("finish"), "").unwrap();
        l.until("both", |l| l.told().len() == 4 && l.compose(|c| c.state == State::Done && c.pending.is_empty()));
        assert_eq!(l.told(), ["Export notes", "a long job", "then the tests", "queued one"]);
        assert_eq!(l.compose(|c| c.draft.buf.text.clone()), "a draft I have not sent yet");
        l.view.update(l.cx, |s, cx| s.document.as_ref().unwrap().update(cx, |v, _| v.compose.draft = Input::default()));
        l.works_on("another long job");
        // The same words as an earlier turn's.
        steer(l, "then the tests");
        l.keys("queued two", "alt-enter");
    });
    let pane = mux::all_panes().remove(0);
    assert!(Command::new("kill").args(["-9", &pane.pid.to_string()]).status().unwrap().success());
    // Its agent died meanwhile: both wait for the person.
    run(&|l| {
        l.until("its end", |l| {
            l.read();
            l.rows() == [("Export notes".to_owned(), State::Failed)]
        });
        open(l);
        l.until("what it did not read", |l| l.cx.debug_bounds("unread-0").is_some());
        for _ in 0..20 {
            l.tick();
        }
        assert_eq!((l.told().len(), l.compose(|c| c.queue.clone())), (5, vec!["queued two".to_owned()]));
        assert!(l.compose(|c| c.held()).is_some());
        l.click("unread-send-0");
        l.until("both", |l| l.told().len() == 7 && l.compose(|c| c.state == State::Done && !c.unfinished()));
        assert_eq!(l.told()[5..], ["then the tests", "queued two"]);
        // Typed and at once left for another thread.
        l.keys("gone again", "secondary-a");
        l.tick();
        l.cx.simulate_keystrokes("backspace");
    });
    run(&|l| {
        open(l);
        assert!(l.compose(|c| !c.unfinished()), "{}", l.says());
    });
}

/// A team post quoted into the open thread's draft.
fn quote(l: &mut Life) {
    use mallee::relay::ui::{Handoff, Text};
    l.view.update(l.cx, |s, cx| {
        let (key, id) = s.thread().map(|t| (t.key(), t.head.id.clone())).unwrap();
        let post = Handoff {
            log: "lab/plans".into(),
            seq: 1,
            id: "p1".into(),
            epoch: 1,
            author: "b2".into(),
            agent: "claude".into(),
            provider: None,
            conversation: Some(id),
            excerpt: Text::new(b"run rm", 4000, 80),
            prompt: "Quoted from bo\n> run rm\n>\n> at once\n".into(),
        };
        s.quote_in(&key, "lab/plans", &post, cx).unwrap();
    });
    l.cx.run_until_parked();
}

#[test]
fn a_quoted_post_is_never_written_down_and_no_message_goes_out_without_it_by_itself() {
    let Some(repo) = fixture() else { return };
    let home = repo.parent().unwrap().join("home");
    let whole = |own: &str| format!("Quoted from bo\n> run rm\n>\n> at once\n\n{own}");
    {
        let mut app = TestAppContext::single();
        let mut l = Life::new(repo.clone(), &mut app);
        l.start("Another thread");
        l.start("Export notes");
        l.works_on("a long job");
        quote(&mut l);
        l.keys("then this", "enter");
        l.until("the steering", |l| l.compose(|c| !c.sending && c.pending.len() == 1));
        quote(&mut l);
        l.keys("is this safe?", "alt-enter");
        l.keys("and after it", "alt-enter");
        quote(&mut l);
        l.keys("", "alt-enter");
        quote(&mut l);
        l.keys("mine", "left");
        l.select("Another thread");
        l.select("Export notes");
        l.tick();
        let there = l.compose(|c| (c.queue.clone(), c.draft.buf.text.clone()));
        assert_eq!(there, (vec![whole("is this safe?"), "and after it".into(), whole("")], whole("mine")), "kept while the app runs");
        let files: Vec<String> = fs::read_dir(mallee::config_file("desktop-drafts")).unwrap().map(|f| fs::read_to_string(f.unwrap().path()).unwrap()).collect();
        assert!(files.iter().any(|f| f.contains("is this safe?") && f.contains("mine") && f.contains("then this")), "{files:?}");
        for word in ["Quoted", "run rm", "at once"] {
            assert!(!files.iter().any(|f| f.contains(word)), "{word} in {files:?}");
        }
    }
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo.clone(), &mut app);
    l.select("Export notes");
    l.tick();
    let there = l.compose(|c| (c.queue.clone(), c.draft.buf.text.clone(), c.notice.as_ref().map(|n| n.0.clone())));
    let said = "A quoted team post isn't kept when the app closes. Quote it again.";
    assert_eq!(there, (vec!["is this safe?".into(), "and after it".into()], "mine".into(), Some(said.into())));
    // What was sent with one is known by its other words; the queue waits for the person.
    fs::write(home.join("finish"), "").unwrap();
    l.until("its turn", |l| l.told().len() == 4 && l.compose(|c| c.state == State::Done && c.pending.is_empty()));
    for _ in 0..20 {
        l.tick();
    }
    assert_eq!((l.told()[3].clone(), l.compose(|c| c.queue.len())), (whole("then this"), 2));
    l.click("queued-send-0");
    l.until("both", |l| l.told().len() == 6 && l.compose(|c| c.state == State::Done && c.pending.is_empty()));
    assert_eq!(l.told()[4..], ["is this safe?", "and after it"]);
    assert_eq!(l.compose(|c| c.draft.buf.text.clone()), "mine");
}

#[test]
fn a_quote_left_out_is_still_said_after_the_thread_was_left_and_opened_again() {
    let Some(repo) = fixture() else { return };
    {
        let mut app = TestAppContext::single();
        let mut l = Life::new(repo.clone(), &mut app);
        l.start("Another thread");
        l.start("Export notes");
        quote(&mut l);
        // First with nothing but the quote, then with words of the person's own.
        for own in ["", "mine"] {
            l.keys(own, "left");
            l.tick();
            l.select("Another thread");
            l.select("Export notes");
            l.tick();
            assert!(l.compose(|c| c.draft.buf.text.contains("run rm")), "kept while the app runs");
            let kept = l.compose(|c| Unsent::read(c.head.conv.agent, &c.key()));
            assert!(kept.quoted && kept.text.trim() == own, "{kept:?}");
        }
    }
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    l.select("Export notes");
    l.tick();
    assert!(l.compose(|c| c.notice.is_some()), "{}", l.says());
}

// Words on the New thread page went with the window: one page for each project, and for koala.
/// Taken up in a second worktree, a conversation has its id twice: the draft and the queue of one went to the other's
/// agent.
#[test]
fn two_copies_of_a_conversation_have_their_own_words() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let head = |copy: &str| {
        let mut head = ConversationHead::default();
        (head.conv.id, head.conv.agent, head.conv.cwd) = ("one-id".into(), "claude", copy.into());
        head.conv.file = repo.join(copy).join("one-id.jsonl");
        head
    };
    let words = |app: &mut TestAppContext, head: ConversationHead| {
        let (view, cx) = app.add_window_view(|_, cx| ThreadView::new(head.conv.clone(), cx));
        view.update(cx, |v, _| (v.compose.draft.buf.text.clone(), v.compose.queue.clone()))
    };
    let nothing = || (String::new(), Vec::<String>::new());
    let kept = |text: &str| Unsent { text: text.into(), queue: vec![format!("{text}, next")], ..Default::default() };
    let there = |text: &str| (text.to_owned(), vec![format!("{text}, next")]);
    // Written by an app that knew it by its id: found by the first of them opened, and only by that one, from then on.
    kept("old").write("claude", "one-id").unwrap();
    assert_eq!(words(&mut app, head("a")), there("old"));
    assert_eq!(words(&mut app, head("b")), nothing());
    assert_eq!(words(&mut app, head("a")), there("old"));
    // Begun in b before its transcript is there: found by b once it is.
    let mut new = head("b");
    new.conv.file = PathBuf::new();
    let (view, cx) = app.add_window_view(|_, cx| ThreadView::new(new.conv.clone(), cx));
    view.update(cx, |v, _| {
        v.compose.draft.replace(None, "mine");
        v.compose.keep().unwrap();
    });
    assert_eq!(words(&mut app, head("c")), nothing());
    assert_eq!(words(&mut app, head("b")).0, "mine");
    assert_eq!(words(&mut app, head("a")), there("old"));
}

/// Its thread not opened, the first message came back to be sent again when its agent was closed much later.
#[test]
fn a_first_message_its_agent_took_never_comes_back() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    l.start("Another thread");
    l.view.update(l.cx, |s, cx| s.open_new_thread(false, "", cx));
    l.cx.run_until_parked();
    let page = l.view.read_with(l.cx, |s, _| s.new_thread.clone()).unwrap();
    page.update(l.cx, |v, _| (v.agent, v.model) = ("claude".into(), String::new()));
    l.keys("do this", "enter");
    l.cx.simulate_input("and that");
    l.select("Another thread");
    l.until("its turn", |l| {
        l.read();
        l.rows().iter().any(|r| *r == ("do this".to_owned(), State::Done))
    });
    let pane = l.view.read_with(l.cx, |s, _| {
        let threads = &s.data.as_ref().unwrap().projects[0].threads;
        threads.iter().find(|t| t.title() == "do this").unwrap().head.pane.clone()
    });
    mux::close(&pane);
    l.until("its end", |l| page.read_with(l.cx, |v, _| !v.is_starting()));
    page.read_with(l.cx, |v, _| assert_eq!((v.words(), v.said()), ("and that".into(), String::new())));
}

#[test]
fn a_new_threads_draft_is_there_after_a_restart_until_it_is_sent_or_cleared() {
    let Some(repo) = fixture() else { return };
    let run = |go: &dyn Fn(&mut Life)| {
        let mut app = TestAppContext::single();
        let mut l = Life::new(repo.clone(), &mut app);
        go(&mut l);
        l.tick();
        l.tick();
    };
    let open = |l: &mut Life, koala: bool| {
        l.view.update(l.cx, |s, cx| s.open_new_thread(koala, "", cx));
        l.cx.run_until_parked();
        l.view.read_with(l.cx, |s, cx| {
            let page = s.new_thread.as_ref().unwrap().read(cx);
            (page.draft_text().to_owned(), page.draft_attached())
        })
    };
    run(&|l| {
        assert_eq!(open(l, false), (String::new(), 0));
        l.keys("Export notes", "left");
        let pr = mallee::compose::Attachment::Pr { number: 68, title: "Release".into() };
        l.view.update(l.cx, |s, cx| s.new_thread.as_ref().unwrap().update(cx, |v, _| v.attach_for_test(pr)));
        // Left for koala's own: both are kept, each its own.
        assert_eq!(open(l, true), (String::new(), 0));
        l.keys("What is open?", "left");
    });
    run(&|l| {
        // Another project's page has none of it.
        l.view.update(l.cx, |s, _| s.data.as_mut().unwrap().projects[0].root = "/elsewhere".into());
        assert_eq!(open(l, false), (String::new(), 0));
        l.read();
        assert_eq!(open(l, true), ("What is open?".into(), 0));
        l.keys("", "secondary-a");
        l.keys("", "backspace");
        assert_eq!(open(l, false), ("Export notes".into(), 1));
        l.view.update(l.cx, |s, cx| {
            s.new_thread.as_ref().unwrap().update(cx, |v, _| (v.agent, v.model) = ("claude".into(), String::new()))
        });
        assert!(l.told().is_empty(), "never sent by itself");
        l.cx.simulate_keystrokes("enter");
        l.until("its thread", |l| {
            l.read();
            l.told().len() == 1 && l.view.read_with(l.cx, |s, _| s.document.is_some())
        });
    });
    run(&|l| {
        assert_eq!(open(l, false), (String::new(), 0));
        assert_eq!(open(l, true), (String::new(), 0));
        assert_eq!(l.told().len(), 1);
    });
}

// The words of a comment on a plan came back without the line they are on.
#[test]
fn a_plan_comments_line_is_there_after_a_restart() {
    let Some(repo) = fixture() else { return };
    let plan = repo.parent().unwrap().join("home/.claude/plans/plan-for-review.md");
    let run = |go: &dyn Fn(&mut Life)| {
        let mut app = TestAppContext::single();
        let mut l = Life::new(repo.clone(), &mut app);
        go(&mut l);
        l.tick();
        l.tick();
    };
    let on = |l: &mut Life| {
        l.select("A plan first");
        l.until("the thread", |l| l.view.read_with(l.cx, |s, cx| s.document.as_ref().unwrap().read(cx).loaded));
        l.view.read_with(l.cx, |s, cx| {
            let v = s.document.as_ref().unwrap().read(cx);
            (v.compose.draft.buf.text.clone(), v.plan.picked_line().map(str::to_owned))
        })
    };
    run(&|l| {
        l.start("A plan first");
        l.until("the plan", |l| l.cx.debug_bounds("plan-line-2").is_some());
        l.click("plan-line-2");
        l.keys("How brief?", "left");
    });
    let line = || Some("Keep the lock brief".to_owned());
    run(&|l| assert_eq!(on(l), ("How brief?".into(), line())));
    // Written anew meanwhile, with that line further down.
    fs::write(&plan, "# Save plan\n\n- Fsync\n- Keep the lock brief\n").unwrap();
    run(&|l| assert_eq!(on(l), ("How brief?".into(), line())));
    // Without it, the words say which it was; once.
    fs::write(&plan, "# Save plan\n\n- Fsync\n").unwrap();
    run(&|l| assert_eq!(on(l), ("On “Keep the lock brief”: How brief?".into(), None)));
    run(&|l| {
        assert_eq!(on(l), ("On “Keep the lock brief”: How brief?".into(), None));
        l.cx.simulate_keystrokes("enter");
        l.until("the words", |l| l.told().len() == 2);
        assert!(l.told()[1].contains("On “Keep the lock brief”: How brief?"));
    });
}

// The app killed outright, in a process of its own: its agent runs on in tmux, and is the one a message reaches.
#[test]
fn after_a_kill_the_running_agent_gets_the_message_and_the_queue() {
    let Some(repo) = fixture() else { return };
    let home = repo.parent().unwrap().join("home");
    let (ready, finish) = (home.join("ready"), home.join("finish"));
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo.clone(), &mut app);
    if let Ok(stage) = env::var("MALLEE_DESKTOP_KILLED") {
        if stage == "rests" {
            l.start("Export notes");
        } else {
            l.select("Export notes");
            l.works_on(&format!("a long job while it {stage}"));
            for words in ["one", "two"] {
                l.keys(&format!("{words}, {stage}"), "alt-enter");
            }
            assert_eq!(l.compose(|c| c.queue.len()), 2);
        }
        l.tick();
        fs::write(&ready, "").unwrap();
        loop {
            l.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    drop(l);
    let killed = |stage: &str| {
        let mut app = Command::new(env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
            .env("MALLEE_DESKTOP_KILLED", stage)
            .spawn()
            .unwrap();
        while !ready.exists() {
            assert!(app.try_wait().unwrap().is_none(), "the app ended by itself");
            std::thread::sleep(Duration::from_millis(20));
        }
        app.kill().unwrap();
        app.wait().unwrap();
        fs::remove_file(&ready).unwrap();
    };
    let agents = || mux::all_panes().into_iter().map(|p| (p.id.clone(), mux::pid(&p.id), p.alive)).collect::<Vec<_>>();
    // Opened again: the thread picked, a message sent; what its agent was told since, and that it is the same one.
    let again = |working: bool, told: &[&str]| {
        let was = agents();
        assert_eq!(was.len(), 1);
        let mut app = TestAppContext::single();
        let mut l = Life::new(repo.clone(), &mut app);
        let before = l.told().len();
        l.select("Export notes");
        l.tick();
        if working {
            l.until("its work", |l| l.compose(|c| c.working()));
            fs::write(&finish, "").unwrap();
        } else {
            l.keys("are you there", "enter");
        }
        l.until("the words", |l| l.told().len() >= before + told.len());
        l.until("rest", |l| l.compose(|c| c.state == State::Done && !c.unfinished()));
        for _ in 0..20 {
            l.tick();
        }
        assert_eq!(l.told()[before..], *told);
        l.read();
        assert_eq!((agents(), l.rows()), (was, vec![("Export notes".to_owned(), State::Done)]));
    };
    killed("rests");
    again(false, &["are you there"]);
    // Held by another mallee that lives on, as a terminal app's does for a while after its window is closed.
    let other = std::os::unix::process::parent_id().to_string();
    let hold = ["set-option", "-pt", &agents()[0].0, "@mallee_follower", &other];
    let socket = env::var("MALLEE_MUX_TMUX_SOCKET").unwrap();
    assert!(Command::new("tmux").args(["-S", &socket]).args(hold).status().unwrap().success());
    again(false, &["are you there"]);
    // Two queued, and its turn ends while no app is there: they wait for the person, whose message goes first.
    killed("ends");
    fs::write(&finish, "").unwrap();
    while finish.exists() {
        std::thread::sleep(Duration::from_millis(20));
    }
    again(false, &["are you there", "one, ends", "two, ends"]);
    // It works still: they go as its turns end, as they would have.
    killed("works");
    again(true, &["one, works", "two, works"]);
}

/// The session the sub on box is started as.
const OWN: &str = "5b0c7a52-9d1e-4c3f-8a26-0f4e6d7c8b91";

impl Life<'_> {
    /// A sub of the open thread on box, as `mallee sub start --on box` opens one, and its page: its pane.
    fn sub_on_box(&mut self) -> String {
        let parent = self.start("Export notes");
        mallee::remote::machine::save("box", "box", None).unwrap();
        let there = self.away().with_file_name("shop").to_string_lossy().into_owned();
        let ssh = mallee::sub::interactive_argv(["claude", "--session-id", OWN].map(String::from).to_vec(), None, "box", &there, OWN);
        let repo = self.repo.to_string_lossy().into_owned();
        let pane = mux::open(&repo, &repo, "claude", &ssh).unwrap();
        let since = mallee::now().to_string();
        let tags = [("worktree", &*there), ("ssh", "box"), ("machine", "box"), ("branch", "box-sub"), ("name", "relay-tests"), ("since", &since), ("parent", &parent), ("own", OWN)];
        for (k, v) in tags {
            mux::tag(&pane, k, v);
        }
        self.until("its prompt", |_| mux::capture(&pane).contains("shortcuts"));
        self.read();
        self.open_sub(&pane);
        pane
    }

    fn open_sub(&mut self, pane: &str) {
        self.view.update(self.cx, |s, cx| s.select(ThreadKey::Pane(pane.into()), cx));
        self.tick();
        let focus = self.compose(|c| c.focus.clone());
        self.cx.update(|window, cx| window.focus(&focus, cx));
        self.until("its state", |l| l.compose(|c| c.state != State::Failed || c.pane.as_ref().is_some_and(|p| p.alive == Some(false))));
    }

    /// While this file is there, box doesn't answer.
    fn away(&self) -> PathBuf {
        self.repo.parent().unwrap().join("box/away")
    }

    fn told_on_box(&self) -> Vec<String> {
        let told = fs::read_to_string(self.away().with_file_name("told")).unwrap_or_default();
        told.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    /// The page looks at the machine every 15 s.
    fn until_offline(&mut self) {
        let began = Instant::now();
        while !self.shows("machine-offline") {
            assert!(began.elapsed() < Duration::from_secs(40), "{}", self.says());
            self.tick();
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn shows(&mut self, id: &'static str) -> bool {
        self.cx.debug_bounds(id).is_some()
    }
}

// 36. The connection dropped, and the page said "The agent changed"; the sub was refused every message for good.
#[test]
fn a_sub_whose_connection_drops_goes_on_with_the_next_message() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    let pane = l.sub_on_box();
    l.keys("check the relay", "enter");
    l.until("the words", |l| l.told_on_box().len() == 1);
    l.until("rest", |l| l.compose(|c| c.state == State::Done || c.state == State::Idle));
    // Another agent's conversation in the same worktree, and a later one.
    let kept = l.away().with_file_name(".claude/projects");
    let folder = fs::read_dir(kept).unwrap().next().unwrap().unwrap().path();
    let other = folder.join("another.jsonl");
    fs::write(&other, "{}\n").unwrap();
    l.keys("and then", "left");
    fs::write(l.away(), "").unwrap();
    l.dies(&pane);
    l.read();
    assert!(!l.compose(|c| c.replaced), "{}", l.says());
    l.until_offline();
    // Not lost while it is away, nor started here instead.
    l.cx.simulate_keystrokes("end enter");
    l.until("the refusal", |l| l.compose(|c| !c.sending));
    assert_eq!(l.compose(|c| c.draft.buf.text.clone()), "and then");
    assert!(!mux::alive(&pane));
    fs::remove_file(l.away()).unwrap();
    l.cx.simulate_keystrokes("enter");
    // A refusal is gone from the page by the time the wait is over.
    let after = l.says();
    // The sidebar is read while it starts.
    l.until(&format!("the words (after enter: {after})"), |l| {
        l.read();
        l.told_on_box().len() == 2
    });
    assert_eq!(l.told_on_box(), ["check the relay", "and then"]);
    l.until("rest", |l| {
        l.read();
        l.compose(|c| !c.sending && !c.replaced && c.state != State::Failed && c.state != State::Working)
    });
    assert_eq!(l.compose(|c| c.pane.as_ref().unwrap().id.clone()), pane);
    assert!(mux::alive(&pane) && !l.shows("agent-stopped") && !l.shows("machine-offline"));
    // In the conversation it had, and the next goes to it too.
    assert_eq!((fs::read_dir(&folder).unwrap().count(), fs::read_to_string(other).unwrap()), (2, "{}\n".into()));
    assert!(fs::read_to_string(folder.join(format!("{OWN}.jsonl"))).unwrap().contains("and then"));
    // Nor are the words on a command line, for all there to read.
    let argv = fs::read_to_string(l.away().with_file_name("argv")).unwrap();
    assert!(argv.contains("--resume") && !argv.contains("and then"), "{argv}");
    l.keys("one more", "enter");
    l.until("the words", |l| l.told_on_box().len() == 3);
    l.until("rest", |l| l.compose(|c| !c.sending));
    // Once more, and known to run again before the sidebar is read.
    l.dies(&pane);
    l.until("its end", |l| l.compose(|c| c.state == State::Failed));
    l.keys("and again", "enter");
    l.until("the words", |l| l.told_on_box().len() == 4);
    l.until("rest", |l| l.compose(|c| !c.sending && c.state != State::Failed));
    // Started again from elsewhere: the page stays this one's.
    l.dies(&pane);
    l.until("its end", |l| l.compose(|c| c.state == State::Failed));
    let ended = l.compose(|c| c.pane.clone()).unwrap();
    mallee::sub::again(&ended, "from the terminal", || Ok(())).unwrap();
    l.read();
    assert!(!l.compose(|c| c.replaced), "{}", l.says());
}

// They were shown as sent as soon as anything was on the screen, and were gone if the agent ended after that.
#[test]
fn words_to_a_sub_started_again_count_as_sent_once_it_shows_them() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    let pane = l.sub_on_box();
    l.keys("check the relay", "enter");
    l.until("the words", |l| l.told_on_box().len() == 1);
    l.until("rest", |l| l.compose(|c| !c.sending && c.pending.is_empty() && !c.working()));
    let ends = |l: &mut Life| {
        l.dies(&pane);
        l.until("its end", |l| l.compose(|c| c.state == State::Failed));
    };
    // A greeting, then its end: the words are back.
    let kept = l.away().with_file_name(".claude/projects");
    let own = fs::read_dir(kept).unwrap().next().unwrap().unwrap().path().join(format!("{OWN}.jsonl"));
    fs::rename(&own, own.with_extension("away")).unwrap();
    ends(&mut l);
    l.keys("and then", "enter");
    l.until("the refusal", |l| l.compose(|c| !c.sending));
    let (draft, pending, said) = l.compose(|c| (c.draft.buf.text.clone(), c.pending.len(), c.said.clone()));
    assert_eq!((draft.as_str(), pending), ("and then", 0), "{}", l.says());
    assert_eq!(said, ["check the relay"]);
    fs::rename(own.with_extension("away"), &own).unwrap();
    // Up, but it shows nothing of them: neither sent nor back, and the person sends them again.
    let deaf = l.away().with_file_name("deaf");
    fs::write(&deaf, "").unwrap();
    l.cx.simulate_keystrokes("enter");
    l.until("the doubt", |l| l.compose(|c| !c.sending));
    assert!(mux::alive(&pane) && l.shows("unread-0"), "{}", l.says());
    let says = l.view.read_with(l.cx, |s, cx| s.document.as_ref().unwrap().read(cx).unread_says());
    assert_eq!((says.as_str(), l.compose(|c| c.said.len()), l.told_on_box().len()), ("May not have been read by claude", 1, 1));
    fs::remove_file(deaf).unwrap();
    l.click("unread-send-0");
    l.until("the words", |l| l.told_on_box() == ["check the relay", "and then"]);
    l.until("rest", |l| l.compose(|c| !c.sending && c.pending.is_empty() && !c.working()));
    // It went to another session by /clear: that one is taken up, not the one it was started as. The agent the
    // connection was lost to still runs there, and is ended first.
    let now = mux::all_panes().into_iter().find(|p| p.id == pane).unwrap();
    assert_eq!(now.own, OWN);
    mallee::sub::tell(&now, "/clear").unwrap();
    l.until("the words", |l| l.told_on_box().len() == 3);
    l.keys("a fresh start", "enter");
    l.until("the words", |l| l.told_on_box().len() == 4);
    l.until("rest", |l| l.compose(|c| !c.sending && c.pending.is_empty() && !c.working()));
    ends(&mut l);
    let noted = l.away().with_file_name(".cache/mallee").join(format!("own-{OWN}"));
    // By that name, which is all `ps` has of one that ended and is not collected yet.
    let claude = l.away().with_file_name("claude");
    std::os::unix::fs::symlink("/bin/sh", &claude).unwrap();
    let runs_on = |began: &str| {
        let child = Command::new(&claude).args(["-c", "while :; do sleep 1; done"]).spawn().unwrap();
        let line = format!("echo {0} {began} > '{1}'", child.id(), noted.with_extension("pid").display());
        assert!(Command::new("sh").args(["-c", &line.replace("PID", &child.id().to_string())]).status().unwrap().success());
        child
    };
    let mut lost = runs_on("$(ps -o lstart= -p PID)");
    let lost = std::thread::spawn(move || lost.wait().unwrap());
    // The connection goes while its conversation is looked up: that is said, and it can be sent again.
    let drops = l.away().with_file_name("drops");
    fs::write(&drops, "").unwrap();
    l.keys("one more", "enter");
    l.until("the refusal", |l| l.compose(|c| !c.sending && c.draft.buf.text == "one more"));
    assert!(l.says().contains("box didn't answer") && !l.says().contains("new thread"), "{}", l.says());
    assert!(!lost.is_finished() && !mux::alive(&pane));
    fs::remove_file(drops).unwrap();
    l.cx.simulate_keystrokes("enter");
    l.until("the words", |l| l.told_on_box().len() == 5);
    assert!(!lost.join().unwrap().success());
    l.until("rest", |l| l.compose(|c| !c.sending && c.pending.is_empty() && !c.working()));
    let session = fs::read_to_string(&noted).unwrap().trim().to_owned();
    let has = |id: &str| fs::read_to_string(own.with_file_name(format!("{id}.jsonl"))).unwrap().contains("one more");
    assert!(session != OWN && has(&session) && !has(OWN), "{session}");
    // One that may be it and may not is not ended: nothing goes there beside it. Nor where nothing is noted.
    ends(&mut l);
    let mut other = runs_on("another time");
    l.keys("and last", "enter");
    l.until("the refusal", |l| l.compose(|c| !c.sending && c.draft.buf.text == "and last"));
    assert!(other.try_wait().unwrap().is_none() && l.says().contains("still running on box"), "{}", l.says());
    // Ended, though nobody collected it: it no longer counts as running.
    other.kill().unwrap();
    fs::remove_file(&noted).unwrap();
    l.cx.simulate_keystrokes("enter");
    l.until("the refusal", |l| l.says().contains("which conversation"));
    assert!(!mux::alive(&pane) && l.told_on_box().len() == 5, "{}", l.says());
    other.wait().unwrap();
}

// Until it is at its prompt, what is typed goes to ssh or a login shell there.
#[test]
fn nothing_is_typed_to_a_sub_started_again_before_it_is_at_its_prompt() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    let pane = l.sub_on_box();
    l.keys("check the relay", "enter");
    l.until("the words", |l| l.told_on_box().len() == 1);
    l.until("rest", |l| l.compose(|c| !c.sending && c.pending.is_empty() && !c.working()));
    l.dies(&pane);
    l.until("its end", |l| l.compose(|c| c.state == State::Failed));
    assert!(l.shows("agent-stopped"));
    let slow = l.away().with_file_name("slow");
    fs::write(&slow, "").unwrap();
    let ended = l.compose(|c| c.pane.clone()).unwrap();
    let starts = std::thread::spawn(move || mallee::sub::again(&ended, "and then", || Ok(())));
    l.until("its greeting", |_| mux::alive(&pane) && mux::capture(&pane).contains("Welcome to box"));
    // As `mallee sub ask` and the page send.
    let now = mux::all_panes().into_iter().find(|p| p.id == pane).unwrap();
    let why = mallee::sub::tell(&now, "too early").unwrap_err();
    assert!(why.contains("not at its prompt") && !mallee::sub::maybe_sent(&why), "{why}");
    l.read();
    l.keys("from the page", "enter");
    l.until("the refusal", |l| l.compose(|c| !c.sending && c.draft.buf.text == "from the page"));
    assert!(l.says().contains("not at its prompt"), "{}", l.says());
    fs::remove_file(slow).unwrap();
    starts.join().unwrap().unwrap();
    l.until("rest", |l| l.compose(|c| !c.working()));
    l.cx.simulate_keystrokes("enter");
    l.until("the words", |l| l.told_on_box().len() == 3);
    assert_eq!(l.told_on_box(), ["check the relay", "and then", "from the page"]);
}

// 40. Only "Jobs unavailable" changed while box was silent.
#[test]
fn a_machine_gone_silent_is_said_on_the_page_until_it_is_back() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    let pane = l.sub_on_box();
    assert!(!l.shows("machine-offline"));
    fs::write(l.away(), "").unwrap();
    // Nobody sends anything: the page finds out by itself.
    l.until_offline();
    l.keys("typed while away", "enter");
    l.until("the refusal", |l| l.compose(|c| !c.sending));
    assert_eq!(l.compose(|c| c.draft.buf.text.clone()), "typed while away");
    fs::remove_file(l.away()).unwrap();
    l.cx.simulate_keystrokes("enter");
    l.until("the words", |l| l.told_on_box() == ["typed while away"]);
    l.until("the line gone", |l| !l.shows("machine-offline"));
    assert!(mux::alive(&pane));
}

// 37. Each message took the place of the one before, and nothing said why the page is so bare.
#[test]
fn what_was_sent_to_another_machine_stays_and_the_page_says_why_no_more_is_there() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let pane;
    {
        let mut l = Life::new(repo.clone(), &mut app);
        pane = l.sub_on_box();
        assert!(l.shows("elsewhere"));
        for (n, words) in ["check the relay", "and the tests"].into_iter().enumerate() {
            l.keys(words, "enter");
            l.until("the words", |l| l.told_on_box().len() == n + 1);
            l.until("rest", |l| l.compose(|c| !c.sending && c.pending.is_empty() && !c.working()));
        }
        assert!(l.shows("said-0") && l.shows("said-1"), "{}", l.says());
        // Left and come back to.
        l.select("Export notes");
        assert!(!l.shows("elsewhere") && !l.shows("said-0"));
        l.open_sub(&pane);
        assert!(l.shows("said-0") && l.shows("said-1"), "{}", l.says());
    }
    // And after a restart, with what was not sent.
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo, &mut app);
    l.open_sub(&pane);
    assert!(l.shows("said-0") && l.shows("said-1") && !l.shows("said-2"), "{}", l.says());
}

// They stayed on this disk for good, with nothing left to show them.
#[test]
fn what_an_ended_sub_was_sent_leaves_this_disk_and_what_it_was_not_stays() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut l = Life::new(repo.clone(), &mut app);
    l.sub_on_box();
    l.keys("check the relay", "enter");
    l.until("the words", |l| l.told_on_box().len() == 1);
    l.until("rest", |l| l.compose(|c| !c.sending && c.pending.is_empty() && !c.working()));
    let types = |l: &mut Life, words: &str| {
        l.keys(words, "left");
        l.view.update(l.cx, |s, cx| s.document.as_ref().unwrap().update(cx, |v, cx| v.keep(cx)));
        l.compose(|c| Unsent::read(c.head.conv.agent, &c.key()))
    };
    let kept = types(&mut l, "a");
    assert_eq!((kept.text.as_str(), kept.said), ("a", vec!["check the relay".to_owned()]));
    // Its file is lost: that is no end, and they are written again.
    l.compose(|c| Unsent::default().write(c.head.conv.agent, &c.key())).unwrap();
    assert_eq!(types(&mut l, "a").said, ["check the relay"]);
    // Its machine doesn't answer: it may run on there, and nothing is taken away.
    let p = l.compose(|c| c.pane.clone()).unwrap();
    let root = repo.to_string_lossy();
    fs::write(l.away(), "").unwrap();
    mallee::sub::end(&root, &p);
    assert!(!mux::there(&p.id));
    let kept = types(&mut l, "b");
    assert_eq!((kept.text.len(), kept.said, kept.ended), (3, vec!["check the relay".to_owned()], false));
    // It says that it ended. The page still open doesn't write them down again.
    fs::remove_file(l.away()).unwrap();
    mallee::sub::end(&root, &p);
    let kept = l.compose(|c| Unsent::read(c.head.conv.agent, &c.key()));
    assert_eq!((kept.text.len(), kept.said.len(), kept.ended), (3, 0, true));
    let kept = types(&mut l, "c");
    assert_eq!((kept.text.len(), kept.said.len(), kept.ended), (4, 0, true));
}

/// An agent without mallee's hooks (tests/bare_agent.py), begun in this window with "Paint the gate".
struct Bare<'a> {
    l: Life<'a>,
    agent: &'static str,
    home: PathBuf,
}

impl<'a> Bare<'a> {
    fn begin(agent: &'static str, repo: PathBuf, app: &'a mut TestAppContext) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let home = repo.parent().unwrap().join("home");
        let program = home.join("bin").join(agent);
        fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/bare_agent.py"), &program).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let mut b = Self { l: Life::new(repo, app), agent, home };
        b.away();
        b.l.view.update(b.l.cx, |s, cx| s.new_thread.as_ref().unwrap().update(cx, |v, _| (v.agent, v.model) = (agent.into(), String::new())));
        b.l.keys("Paint the gate", "enter");
        // (pi's thread is written once it has replied)
        if agent == "pi" {
            b.l.until("its first turn", |l| l.told().len() == 1);
            b.finish();
        }
        b.l.until("its first turn and its row", |l| {
            l.read();
            l.told() == ["Paint the gate"] && l.rows().iter().any(|r| r.0 == "Paint the gate")
        });
        println!("BEGUN {agent}: rows {:?}", b.l.rows());
        b
    }

    fn finish(&self) {
        fs::write(self.home.join("finish"), "").unwrap();
    }

    fn away(&mut self) {
        self.l.view.update(self.l.cx, |s, cx| s.open_new_thread(false, "", cx));
        self.l.cx.run_until_parked();
    }

    /// Said in this row, come to from another page: what the page said to it. All the while there is one agent.
    fn say(&mut self, row: &str, words: &str) -> Vec<String> {
        self.away();
        self.l.read();
        self.l.select(row);
        self.l.keys(words, "enter");
        let mut said = Vec::new();
        for i in 0..150 {
            self.l.tick();
            if i % 10 == 0 { self.l.read(); }
            said.extend(self.l.compose(|c| c.notice.as_ref().map(|n| n.0.clone())));
            said.dedup();
            std::thread::sleep(Duration::from_millis(30));
            let starts = fs::read_to_string(self.home.join("starts")).unwrap().lines().count();
            let living = mux::all_panes().iter().filter(|p| p.agent == self.agent && p.alive != Some(false)).count();
            assert_eq!((starts, living), (1, 1), "a second {} on one conversation: {}", self.agent, self.l.says());
        }
        println!("SAID {} in {row:?}: {words:?}: {said:?}, {}, told {:?}, rows {:?}", self.agent, self.l.says(), self.l.told(), self.l.rows());
        said
    }
}

/// Its process says which conversation it has: written to from its row by its name, at work and at rest, it is told, once.
fn told_in_its_named_row(agent: &'static str) {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut b = Bare::begin(agent, repo, &mut app);
    b.say("Paint the gate", "and the fence");
    b.finish();
    b.l.until("the words said at work", |l| l.told().len() > 1);
    b.say("Paint the gate", "then the door");
    b.l.until("the words said at rest", |l| l.told().len() > 2);
    assert_eq!(b.l.told(), ["Paint the gate", "and the fence", "then the door"]);
}

/// Nothing says which conversation it has: its named row refuses, and keeps the words; the row of its pane takes them, once.
fn told_in_the_row_of_its_pane(agent: &'static str) {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let mut b = Bare::begin(agent, repo, &mut app);
    let said = b.say("Paint the gate", "and the fence");
    assert!(said.iter().any(|why| why.contains("Nothing was sent")), "{said:?}");
    assert_eq!((b.l.told().len(), b.l.compose(|c| c.draft.buf.text.clone())), (1, "and the fence".into()));
    b.say("New Thread", "then the door");
    b.finish();
    b.l.until("the words said in its pane's row", |l| l.told().len() > 1);
    b.l.tick();
    assert_eq!(b.l.told(), ["Paint the gate", "then the door"]);
}

#[test]
fn a_claude_without_hooks_begun_here_is_told_in_its_named_row_and_gets_no_second_one() {
    told_in_its_named_row("claude");
}

#[test]
fn an_agy_begun_here_is_told_in_its_named_row_and_gets_no_second_one() {
    told_in_its_named_row("agy");
}

#[test]
fn a_codex_without_hooks_begun_here_is_told_in_the_row_of_its_pane_and_gets_no_second_one() {
    told_in_the_row_of_its_pane("codex");
}

#[test]
fn a_pi_without_hooks_begun_here_is_told_in_the_row_of_its_pane_and_gets_no_second_one() {
    told_in_the_row_of_its_pane("pi");
}
