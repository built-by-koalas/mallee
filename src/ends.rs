//! For the page of `mallee web` alone: what runs in a thread, looked at before a person ends or deletes it, and the delete. The
//! press carries the look's stamp: with anything else there by then nothing is done, and the page looks again.
// Ending waits until an agent in a person's own shell can be ended without that shell.
use crate::{
    Msg,
    find::{conv, failed, helper, no},
    home::{Home, News, Thread},
    kept, mux,
    serve::Refusal,
    session::Session,
    sub,
};
use serde_json::{Value, json};

/// Who runs in a thread, as its panes are now: its agent, and all that it started and those started.
struct Look { agent: Option<mux::Pane>, helpers: Vec<mux::Pane>,
    /// whether nobody has its conversation open, or may have
    free: Result<(), String> }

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
        Self { agent: panes.iter().filter(own).find(|p| runs(p)).cloned(), helpers, free: kept::free(&t.head.conv, panes) }
    }

    /// Of who runs there: the same at the press. (Whether it was written to is `kept::written`'s, looked at as it is moved.)
    fn stamp(&self, t: &Thread) -> String {
        use sha2::{Digest, Sha256};
        let who = |p: &mux::Pane| json!([p.id, p.pid, crate::koala::Target::of(p).conv, sub::state(p) == sub::State::Working]);
        let all = json!([t.row.thread, conv(t), t.head.conv.file, self.agent.as_ref().map(who), self.helpers.iter().map(who).collect::<Vec<_>>()]);
        Sha256::digest(all.to_string()).iter().take(16).map(|b| format!("{b:02x}")).collect()
    }

    /// Why it can't be deleted now.
    fn delete(&self, t: &Thread) -> Result<(), String> {
        if helper(t) { return Err("A helper's thread belongs to the one that started it.".into()); }
        if conv(t).is_empty() { return Err("Nothing was said there yet.".into()); }
        if self.agent.is_some() { return Err(format!("{} is running in it. Stop it in the terminal first.", t.row.agent)); }
        if let [one, ..] = &self.helpers[..] { return Err(format!("{} still runs under it. Stop it in the terminal first.", if one.name.is_empty() { &one.agent } else { &one.name })); }
        kept::deletable(&t.head.conv)?;
        self.free.clone()
    }

    fn told(&self, t: &Thread) -> Value {
        let works = |p: &mux::Pane| sub::state(p) == sub::State::Working;
        // (asked only where it may be deleted: opencode takes a moment for it)
        let written = self.delete(t).and_then(|()| kept::written(&t.head.conv));
        let mut told = json!({
            "helpers": self.helpers.iter().map(|p| json!({"name": p.name, "agent": p.agent, "works": works(p)})).collect::<Vec<_>>(),
            "end": "It can't be ended from here yet. Stop it in the terminal.", "delete": written.as_ref().map_or_else(|why| json!(why), |_| json!(true)),
            "stamp": format!("{}.{}", self.stamp(t), written.as_deref().unwrap_or("")),
        });
        if let Some(p) = &self.agent {
            told["agent"] = json!({"name": p.agent, "does": match sub::state(p) { sub::State::Working => "works", sub::State::Waiting => "asks", _ => "rests" }});
        }
        told
    }
}

/// A path as a person reads it.
fn from_home(path: &std::path::Path) -> String {
    std::env::var_os("HOME").and_then(|home| Some(format!("~/{}", path.strip_prefix(home).ok()?.display()))).unwrap_or_else(|| path.display().to_string())
}

impl Home {
    /// `thread_ends` or `thread_delete`. Done beside, and answered then: panes are looked at, and opencode can take its time.
    pub(crate) fn ends(&mut self, s: &Session, method: &str, p: &Value, id: &Value) -> Result<(), Refusal> {
        if !self.web { return Err(no("Use Mallee in a terminal for it.")); }
        let t = self.mine(p)?.clone();
        let stamp = (method == "thread_delete").then(|| p["stamp"].as_str().unwrap_or("").to_owned());
        let (tx, id) = (s.tx.clone(), id.clone());
        self.phone.work.go(move || {
            let done = || -> Result<Value, Refusal> {
                // (not read is never taken for nobody there)
                let look = Look::at(&t, &mux::try_all_panes().map_err(failed)?);
                let Some(stamp) = stamp else { return Ok(look.told(&t)) };
                let (who, seen) = stamp.split_once('.').unwrap_or_default();
                if who != look.stamp(&t) { return Err(Refusal::NotSwitched("changed", "Something else runs there by now. Look again. Nothing was deleted.".into())); }
                look.delete(&t).map_err(failed)?;
                // (whether its agent runs, and whether it was written to, is asked once more there, where none can be started meanwhile)
                match kept::delete(&t.head.conv, Some(seen)) {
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
    }
}
