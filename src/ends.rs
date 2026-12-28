//! For the page of `mallee web` alone: what runs in a thread, looked at before a person ends or deletes it, and the two. The
//! press carries the look's stamp: with anything else there by then nothing is done, and the page looks again.
use crate::{
    Msg,
    find::{conv, failed, helper, no},
    home::{Home, News, Thread},
    kept, mux,
    serve::Refusal,
    session::Session,
    sub, tmux,
};
use serde_json::{Value, json};

/// Who runs in a thread, as its panes are now: its agent, and all that it started and those started.
struct Look { agent: Option<mux::Pane>, helpers: Vec<mux::Pane>,
    /// whether nobody has its conversation open, or may have
    free: Result<(), String>,
    /// two agents have it
    two: bool,
    /// words may stand in the agent's own box, or its box can't be read
    own_box: bool,
    /// one of them is being switched, or that was cut off: who follows a helper is in no list yet, and would run on alone
    switched: Option<String> }

fn runs(p: &mux::Pane) -> bool { p.alive.unwrap_or_else(|| mux::alive(&p.id)) }

impl Look {
    fn at(t: &Thread, panes: &[mux::Pane]) -> Self {
        let id = conv(t);
        // (one that ended leaves its pane, and its helpers under it)
        let own = |p: &&mux::Pane| t.pane.as_ref().is_some_and(|was| was.id == p.id && was.pid == p.pid) || !id.is_empty() && p.agent == t.row.agent && crate::koala::Target::of(p).conv == id;
        let mut helpers: Vec<mux::Pane> = vec![];
        for p in panes.iter().filter(own).flat_map(|p| sub::under(panes, &p.id)).filter(|p| runs(p)) {
            if helpers.iter().all(|h| h.id != p.id) { helpers.push(p.clone()); }
        }
        let mut agents = panes.iter().filter(own).filter(|p| runs(p));
        let agent = agents.next().cloned();
        Self { two: agents.next().is_some() || agent.as_ref().is_some_and(mux::Pane::left_over), own_box: false, switched: None, agent, helpers, free: kept::free(&t.head.conv, panes) }
    }

    /// As things are now, the agent's own box too. (Panes that can't be read are never taken for nobody there)
    fn now(t: &Thread) -> Result<Self, String> {
        let look = Self::at(t, &mux::try_all_panes()?);
        let own_box = look.agent.as_ref().is_some_and(|p| !crate::wired::is(&p.id)
            && tmux::box_screen(&p.id, &p.agent).and_then(|screen| tmux::check_box(&p.agent, &screen, true)).is_err());
        // (a helper by its name, for in this thread there is nothing to choose)
        let of = |p: &mux::Pane| crate::switching::may_type(&p.id, None).err();
        let switched = look.agent.as_ref().and_then(of).or_else(|| look.helpers.iter().find_map(|p| of(p).map(|why| format!("{}: {why}", sub::called(p)))));
        Ok(Self { own_box, switched, ..look })
    }

    /// Of who runs there: the same at the press. (Whether it was written to is `kept::written`'s, looked at as it is moved.)
    fn stamp(&self, t: &Thread) -> String {
        use sha2::{Digest, Sha256};
        let who = |p: &mux::Pane| json!([p.id, p.pid, crate::koala::Target::of(p).conv]);
        let all = json!([t.row.thread, conv(t), t.head.conv.file, self.own_box, self.agent.as_ref().map(who), self.helpers.iter().map(who).collect::<Vec<_>>()]);
        let busy = |p: &mux::Pane| if matches!(sub::state(p), sub::State::Working | sub::State::Waiting) { 'w' } else { 'r' };
        let hash: String = Sha256::digest(all.to_string()).iter().take(16).map(|b| format!("{b:02x}")).collect();
        format!("{hash}-{}", self.agent.iter().chain(&self.helpers).map(busy).collect::<String>())
    }

    /// Whether this is what was shown. One that worked then may rest by now: nobody loses anything by that. Never the other way.
    fn is(&self, t: &Thread, shown: &str) -> bool { same(shown, &self.stamp(t)) }

    /// Why it can't be ended now.
    fn end(&self) -> Result<&mux::Pane, String> {
        let p = self.agent.as_ref().ok_or("Nothing runs in it.")?;
        if self.two { return Err("Two agents have this thread. Choose first which one stays.".into()); }
        if let Some(why) = &self.switched { return Err(why.clone()); }
        for one in self.helpers.iter().chain([p]) { sub::may_end(one)?; }
        Ok(p)
    }

    /// Why it can't be deleted now.
    fn delete(&self, t: &Thread) -> Result<(), String> {
        if helper(t) { return Err("A helper's thread belongs to the one that started it.".into()); }
        if conv(t).is_empty() { return Err("Nothing was said there yet.".into()); }
        if self.agent.is_some() { return Err(format!("{} is running in it. End it first.", t.row.agent)); }
        if let [one, ..] = &self.helpers[..] { return Err(format!("{} still runs under it. End it first.", sub::called(one))); }
        kept::deletable(&t.head.conv)?;
        self.free.clone()
    }

    fn told(&self, t: &Thread) -> Value {
        let works = |p: &mux::Pane| sub::state(p) == sub::State::Working;
        // (asked only where it may be deleted: opencode takes a moment for it)
        let written = self.delete(t).and_then(|()| kept::written(&t.head.conv));
        let mut told = json!({
            "helpers": self.helpers.iter().map(|p| json!({"name": p.name, "agent": p.agent, "works": works(p)})).collect::<Vec<_>>(),
            "end": self.end().map_or_else(|why| json!(why), |_| json!(true)), "delete": written.as_ref().map_or_else(|why| json!(why), |_| json!(true)),
            "stamp": format!("{}.{}", self.stamp(t), written.as_deref().unwrap_or("")),
        });
        if self.own_box { told["own_box"] = json!(true); }
        if let Some(p) = &self.agent {
            told["agent"] = json!({"name": p.agent, "does": match sub::state(p) { sub::State::Working => "works", sub::State::Waiting => "asks", _ => "rests" }});
        }
        told
    }
}

/// `Look::is`, of two stamps.
fn same(shown: &str, now: &str) -> bool {
    let (Some((a, was)), Some((b, is))) = (shown.split_once('-'), now.split_once('-')) else { return false };
    a == b && was.len() == is.len() && was.bytes().zip(is.bytes()).all(|(was, is)| was == is || was == b'w')
}

const CHANGED: &str = "Something else runs there by now. Look again.";

fn changed(why: &str) -> Refusal { Refusal::NotSwitched("changed", format!("{CHANGED} {why}")) }

/// Ends the thread's agent and all that it started, as the terminal's Stop does. Every checkout stays. How many ended.
fn end(t: &Thread, shown: &str) -> Result<usize, Refusal> {
    const NOTHING: &str = "Nothing was ended.";
    let look = Look::now(t).map_err(failed)?;
    // (asked again under a key that this mallee doesn't know any more: it ended then)
    if look.agent.is_none() { return Err(Refusal::NotSwitched("changed", "Nothing runs in it.".into())); }
    if !look.is(t, shown) { return Err(changed(NOTHING)); }
    let p = look.end().map_err(failed)?;
    let all: Vec<&mux::Pane> = look.helpers.iter().chain([p]).collect();
    // from here on nothing is typed to any of them, and none is switched
    let mut held = vec![];
    for one in &all {
        for lock in ["switch", "input"] {
            held.push(mux::pane_lock(&one.id, lock).map_err(failed)?.ok_or_else(|| Refusal::Busy(format!("{} is just being told something, or switched. {NOTHING}", sub::called(one))))?);
        }
        if mux::starting(&one.id) { return Err(Refusal::Busy(format!("{} is just starting. {NOTHING}", sub::called(one)))); }
    }
    let panes = mux::try_all_panes().map_err(failed)?;
    if !Look::now(t).map_err(failed)?.is(t, shown) { return Err(changed(NOTHING)); }
    // (those that ended keep their panes under it, and go with it)
    let under: Vec<mux::Pane> = sub::under(&panes, &p.id).into_iter().cloned().collect();
    if look.helpers.iter().any(|h| under.iter().all(|u| u.id != h.id)) { return Err(failed(format!("Something runs under one that has ended. Stop it in the terminal. {NOTHING}"))); }
    match sub::stop_held(p, &under).map_err(failed)? {
        sub::Stopped::Changed(_) => return Err(changed(NOTHING)),
        sub::Stopped::Part(why) => return Err(Refusal::Maybe(why)),
        sub::Stopped::All => {}
    }
    // (a pane that isn't closed says nothing of it)
    let began = std::time::Instant::now();
    loop {
        let gone = |one: &&mux::Pane, now: &[mux::Pane]| !now.iter().any(|q| q.id == one.id && q.pid == one.pid && !q.agent.is_empty() && runs(q));
        if mux::try_all_panes().is_ok_and(|now| all.iter().all(|one| gone(one, &now))) { return Ok(all.len()); }
        if began.elapsed() > std::time::Duration::from_secs(3) { return Err(Refusal::Maybe(format!("{} may still run. Look again.", p.agent))); }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// A path as a person reads it.
fn from_home(path: &std::path::Path) -> String {
    std::env::var_os("HOME").and_then(|home| Some(format!("~/{}", path.strip_prefix(home).ok()?.display()))).unwrap_or_else(|| path.display().to_string())
}

impl Home {
    /// `thread_ends`, `thread_end` or `thread_delete`. Done beside, and answered then: panes are looked at, and opencode can take its time.
    pub(crate) fn ends(&mut self, s: &Session, method: &str, p: &Value, id: &Value) -> Result<(), Refusal> {
        if !self.web { return Err(no("Use Mallee in a terminal for it.")); }
        let t = self.mine(p)?.clone();
        let (ends, stamp) = (method == "thread_end", (method != "thread_ends").then(|| p["stamp"].as_str().unwrap_or("").to_owned()));
        let (tx, id) = (s.tx.clone(), id.clone());
        self.phone.work.go(move || {
            let done = || -> Result<Value, Refusal> {
                let Some(stamp) = stamp else { return Ok(Look::now(&t).map_err(failed)?.told(&t)) };
                let (who, seen) = stamp.split_once('.').unwrap_or_default();
                if ends { return Ok(json!({"ended": end(&t, who)?})); }
                let look = Look::now(&t).map_err(failed)?;
                if !look.is(&t, who) { return Err(changed("Nothing was deleted.")); }
                look.delete(&t).map_err(failed)?;
                // (whether its agent runs, and whether it was written to, is asked once more there, where none can be started meanwhile)
                match kept::delete(&t.head.conv, seen) {
                    Ok(at) => Ok(json!({"kept": from_home(&at)})),
                    Err(e) if e == kept::UNSURE => Err(Refusal::Maybe(e)),
                    Err(e) if e == kept::CHANGED => Err(Refusal::NotSwitched("changed", e)),
                    Err(e) => Err(failed(e)),
                }
            };
            let _ = tx.send(Msg::Home(News::Answered(done().map_or_else(|no| no.reply(id.clone()), |told| json!({"id": id, "result": told})))));
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread() -> Thread {
        let mut t = Thread::default();
        (t.row.thread, t.row.agent) = ("claude:c1".into(), "claude".into());
        (t.head.conv.id, t.head.conv.agent, t.head.conv.file) = ("c1".into(), "claude", "/x/c1.jsonl".into());
        t.head.conv.cwd = "/src/shop".into();
        t
    }

    fn pane(id: &str, pid: u32, conv: &str, parent: &str) -> mux::Pane {
        mux::Pane { id: id.into(), pid, agent: "claude".into(), agent_session: conv.into(), parent: parent.into(), alive: Some(true), state: "done".into(), ..Default::default() }
    }

    #[test]
    fn a_running_protocol_thread_has_no_terminal_box_to_check() {
        if std::env::var_os("MALLEE_TEST_WIRED_END").is_none() {
            let home = tempfile::tempdir().unwrap();
            let mut run = std::process::Command::new(std::env::current_exe().unwrap());
            run.args(["--exact", std::thread::current().name().unwrap(), "--nocapture"]);
            for var in ["HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "TMUX_TMPDIR"] { run.env(var, home.path()); }
            for var in ["TMUX", "TMUX_PANE", "MALLEE_MUX"] { run.env_remove(var); }
            run.env("MALLEE_TEST_WIRED_END", "1").env("MALLEE_MUX_TMUX_SOCKET", home.path().join("mux"));
            let out = run.output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
            return;
        }
        let (id, dir) = crate::wired::fresh().unwrap();
        let held = std::fs::File::create(dir.join("held")).unwrap();
        held.lock().unwrap();
        crate::wired::open(&id, &[("mallee_agent", "claude"), ("mallee_started", "1"), ("mallee_stream", &dir.to_string_lossy())]).unwrap();
        let mut t = thread();
        t.pane = Some(pane(&id, 0, "c1", ""));
        let told = Look::now(&t).unwrap().told(&t);
        assert_eq!(told["delete"], "claude is running in it. End it first.");
        assert_eq!(told["end"], true);
        assert!(told.get("own_box").is_none());
    }

    #[test]
    fn a_thread_is_deleted_only_where_nothing_runs() {
        let t = thread();
        assert!(Look::at(&t, &[pane("%7", 7, "other", "")]).delete(&t).is_ok());
        let silent = mux::Pane { cwd: "/src/shop".into(), session: "work".into(), ..pane("%99999991", 99_999_991, "", "") };
        assert!(Look::at(&t, &[silent]).delete(&t).unwrap_err().contains("doesn't say which thread it shows"));
        assert!(Look::at(&t, &[pane("%1", 1, "c1", "")]).delete(&t).unwrap_err().contains("is running in it"));
        // ended, with a helper of a helper that still runs
        let mut gone = pane("%1", 1, "c1", "");
        gone.alive = Some(false);
        let mut under = pane("%2", 2, "", "%1");
        under.alive = Some(false);
        let look = Look::at(&t, &[gone, under, pane("%3", 3, "", "%2")]);
        assert!(look.agent.is_none() && look.helpers.len() == 1 && look.delete(&t).is_err());
        let mut one = thread();
        one.head.conv.file = "/x/all.db".into();
        assert!(Look::at(&one, &[]).delete(&one).unwrap_err().contains("archive this one instead"));
        let mut helps = thread();
        helps.row.parent = Some("claude:c0".into());
        assert!(Look::at(&helps, &[]).delete(&helps).is_err());
    }

    #[test]
    fn a_stamp_is_another_for_another_process_or_helper() {
        let t = thread();
        let stamp = |t: &Thread, panes: &[mux::Pane]| Look::at(t, panes).stamp(t);
        let was = stamp(&t, &[pane("%1", 1, "c1", "")]);
        assert_eq!(was, stamp(&t, &[pane("%1", 1, "c1", ""), pane("%9", 9, "c9", "")]), "another's agent is no matter");
        for (t, panes) in [(&t, vec![]), (&t, vec![pane("%1", 2, "c1", "")]), (&t, vec![pane("%1", 1, "c1", ""), pane("%2", 2, "", "%1")])] {
            assert_ne!(was, stamp(t, &panes));
        }
        // what worked may rest by now, what rested may not work
        for (shown, now, is) in [("a-rw", "a-rr", true), ("a-rr", "a-rw", false), ("a-w", "a-w", true), ("a-w", "b-w", false), ("a-w", "a-ww", false), ("", "", false)] { assert_eq!(same(shown, now), is, "{shown} {now}"); }
    }

    #[test]
    fn only_the_one_agent_of_a_thread_is_ended() {
        let t = thread();
        assert_eq!(Look::at(&t, &[]).end().unwrap_err(), "Nothing runs in it.");
        let mallees = |id: &str, pid: u32| mux::Pane { managed: true, ..pane(id, pid, "c1", "") };
        assert!(Look::at(&t, &[mallees("%1", 1)]).end().is_ok_and(|p| p.id == "%1"));
        assert!(Look::at(&t, &[mallees("%1", 1), mallees("%2", 2)]).end().unwrap_err().contains("which one stays"));
    }
}
