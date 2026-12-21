//! Live updates, one-shot sync, presence and reviewed posts for a screen.
//!
//! A screen lists [`Session::threads`], opens one with [`watch_thread`] and drains [`LiveSubscription::rx`] on its
//! own tick. It publishes with [`Session::review`], then [`Session::publish_reviewed`] once the person approves.
//!
//! Every post, name and reason here is verified and sanitized by the parent module first. The relay process gets
//! its own process group and no access to this terminal, so it cannot write over a screen.
use super::super::client::{Backoff, DENIED, PRESENCE_TTL, Session, SyncError, disconnected, retryable, unreachable};
use super::super::remote::{self, Input, Output};
use super::super::{Here, membership::ThreadHistory};
use super::{LOCKED, Post, QUARANTINED, Reader, ThreadRow, one_line, parts, sql};
use crate::relay::keychain::{self, Forget};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Longest that [`LiveSubscription::stop`] waits for its thread, which may be inside a local SQLite call.
const JOIN: Duration = Duration::from_millis(250);

/// A pinned relay from `remotes.json`. It never carries a credential or the remote command.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct RemoteInfo {
    /// The name to pass as `remote`.
    pub name: String,
    /// The SSH destination.
    pub target: String,
    /// The relay identity checked before any credential is sent.
    pub origin: String,
}

/// Every pinned relay, by name. Contacts nothing. Fails if the file is linked, exposed or invalid.
pub fn remotes(root: &Path) -> Result<Vec<RemoteInfo>, String> {
    let list = remote::load(root)?;
    Ok(list.into_iter().map(|(name, r)| RemoteInfo { name, target: r.target, origin: r.origin }).collect())
}

/// Another device in the thread's signed membership that the relay says is here. The relay's word is not signed,
/// so show it as a hint only.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct PresencePeer {
    /// Account ID, as in [`Post::author`].
    pub account: String,
    /// The device's public signing key.
    pub device: String,
    /// Unix time at which this entry lapses.
    pub expires: i64,
}

/// What happened to a reviewed post that was encrypted and queued.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum PublishOutcome {
    /// The relay committed the post and this device verified it at `seq`.
    Sent { id: String, seq: i64, row: ThreadRow },
    /// The connection was lost. The encrypted draft waits for the next [`Session::sync_thread`].
    /// Do not publish the text again: the relay may already hold it, and the next sync settles that.
    QueuedOffline { id: String, row: ThreadRow, reason: String },
}

/// One message from a [`LiveSubscription`]. `row` is always the thread's current sidebar row.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(tag = "update", rename_all = "snake_case")]
pub enum LiveUpdate {
    /// First, once: the local copy, before any network. Replace the whole view with it.
    Snapshot { reader: Reader, row: ThreadRow },
    /// Caught up with the relay at `seq`. Posts missed while away follow. Sent again after each reconnect.
    Connected { log: String, seq: i64, epoch: u32 },
    /// The next post, verified and stored. Each arrives once, in log order. Append it.
    Post { log: String, post: Post, row: ThreadRow },
    /// Something other than a new post changed, such as the epoch, a draft count or quarantine.
    StateChanged { log: String, row: ThreadRow },
    /// The other devices here, read once per connection. Poll [`Session::presence_peers`] to refresh it.
    Presence { log: String, peers: Vec<PresencePeer> },
    /// The connection was lost, or the membership changed and its new key is needed. Retrying on its own.
    Disconnected { log: String, retry_in_secs: u64, reason: String },
    /// Last, once: nothing follows. `fatal` is false only after [`LiveSubscription::stop`]. After a fatal stop,
    /// show `reason` and do not resubscribe until the person has acted on it.
    Stopped { log: String, reason: String, fatal: bool },
}

/// How to reach a relay: the local one, a pinned remote, or a test's own command.
#[doc(hidden)]
pub struct Route {
    command: Box<dyn Fn() -> Result<Command, String> + Send>,
    pinned: Option<String>,
}

impl Route {
    fn find(root: &Path, name: Option<&str>) -> Result<Self, String> {
        let found = name.map(|name| remote::find(root, name)).transpose()?;
        let pinned = found.as_ref().map(|r| r.origin.clone());
        Ok(Self { command: Box::new(move || remote::command(found.as_ref())), pinned })
    }

    /// Reach the relay through `command`, which speaks the protocol on its stdin and stdout.
    pub fn custom(command: impl Fn() -> Command + Send + 'static) -> Self {
        Self { command: Box::new(move || Ok(command())), pinned: None }
    }
}

#[derive(Default)]
struct State {
    stopped: bool,
    child: Option<Child>,
}

/// Owns the relay process, so another thread can end it even while its greeting is awaited.
#[derive(Default)]
struct Relay {
    state: Mutex<State>,
    wake: Condvar,
}

/// Kill the process group and reap its leader. ssh or a shell may have started helpers that hold the pipes.
fn end(child: Option<Child>) {
    if let Some(mut child) = child {
        // The leader is not reaped yet, so its ID cannot name another group.
        let _ = rustix::process::kill_process_group(rustix::process::Pid::from_child(&child), rustix::process::Signal::KILL);
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Relay {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stopped(&self) -> bool {
        self.lock().stopped
    }

    fn stop(&self) {
        let mut state = self.lock();
        state.stopped = true;
        let child = state.child.take();
        drop(state);
        self.wake.notify_all();
        end(child);
    }

    /// Wait out a retry delay. True if `stop` cut it short.
    fn pause(&self, delay: Duration) -> bool {
        let state = self.lock();
        let (state, _) =
            self.wake.wait_timeout_while(state, delay, |s| !s.stopped).unwrap_or_else(PoisonError::into_inner);
        state.stopped
    }

    /// Run `op` on a fresh connection. The process is gone when this returns.
    fn exchange<T>(
        &self,
        route: &Route,
        op: impl FnOnce(&mut Input, &mut Output) -> Result<T, SyncError>,
    ) -> Result<T, SyncError> {
        let mut command = (route.command)()?;
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|e| e.to_string())?;
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        self.lock().child = Some(child);
        // `stop` either took the child just stored, or set this first.
        let result = if self.stopped() {
            Err("stopped".into())
        } else {
            remote::greet(stdin, stdout, route.pinned.as_deref())
                .map_err(SyncError::Other)
                .and_then(|(mut input, mut out)| op(&mut input, &mut out))
        };
        let child = self.lock().child.take();
        end(child);
        result
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        end(self.lock().child.take());
    }
}

impl Session {
    /// The signed-in session for `root` (normally [`crate::data_dir`]) from the OS keychain, which may prompt.
    /// Load one for the screen and another for each [`watch_thread`].
    pub fn load(root: &Path) -> Result<Self, String> {
        keychain::load_with_device(root)
    }

    /// Announce this device in `log` for 60 seconds and list the other devices here. Call it again within that
    /// time to stay listed; a live subscription never announces. The thread needs a verified local copy.
    /// Blocks on the network, so call it off the UI thread.
    pub fn presence_peers(&self, root: &Path, log: &str, remote: Option<&str>) -> Result<Vec<PresencePeer>, String> {
        self.presence_peers_over(root, log, &Route::find(root, remote)?)
    }

    #[doc(hidden)]
    pub fn presence_peers_over(&self, root: &Path, log: &str, route: &Route) -> Result<Vec<PresencePeer>, String> {
        let (_, history, _) = self.verified_history(root, log)?;
        self.once(root, route, |input, out| {
            self.resume(input, out)?;
            Ok(self.peers(&history, self.here(log, PRESENCE_TTL, input, out)?))
        })
    }

    /// Publish `body` if `review_code` (from [`Session::review`]) still matches these exact bytes and the signed
    /// audience. The post is encrypted and queued, then one sync sends this thread's drafts in order.
    ///
    /// Only a lost connection gives [`PublishOutcome::QueuedOffline`]. A stale code, a quarantined thread or an
    /// unknown remote is refused with nothing queued. If the relay refuses, or the audience changes on the way,
    /// this fails and says that the draft is kept. Such a draft shows in [`Session::drafts`].
    /// Blocks on the network, so call it off the UI thread.
    pub fn publish_reviewed(
        &self,
        root: &Path,
        log: &str,
        body: &[u8],
        review_code: &str,
        remote: Option<&str>,
    ) -> Result<PublishOutcome, String> {
        self.publish_reviewed_over(root, log, body, review_code, &Route::find(root, remote)?)
    }

    #[doc(hidden)]
    pub fn publish_reviewed_over(
        &self,
        root: &Path,
        log: &str,
        body: &[u8],
        review_code: &str,
        route: &Route,
    ) -> Result<PublishOutcome, String> {
        parts(log)?;
        let id = self.post_reviewed(root, log, review_code, body)?;
        let synced = self.once(root, route, |input, out| self.sync(root, log, input, out));
        let kept = |e: String| format!("{e}. Draft {id:?} is kept on this device and was not confirmed as sent");
        let row = self.thread_row(root, log).map_err(kept)?;
        let db = self.client(root, log).map_err(kept)?;
        let seq: Option<i64> = db
            .query_row("SELECT seq FROM thread_events WHERE log=?1 AND id=?2", params![log, id], |r| r.get(0))
            .optional()
            .map_err(sql)?;
        // Once it is in the verified log it was sent, whatever happened to a later draft.
        if let Some(seq) = seq {
            return Ok(PublishOutcome::Sent { id, seq, row });
        }
        let reason = match synced {
            Err(e) if disconnected(&e) => e,
            Err(e) => return Err(kept(e)),
            Ok(()) => return Err(kept("the relay did not commit the post".into())),
        };
        // The connection may have dropped just after it delivered a new epoch or a quarantine.
        let epoch: Option<u32> = db
            .query_row("SELECT epoch FROM thread_outbox WHERE log=?1 AND id=?2", params![log, id], |r| r.get(0))
            .optional()
            .map_err(sql)?;
        if row.quarantined {
            return Err(kept(format!("thread {log} {QUARANTINED}")));
        }
        if let Some(problem) = row.problem {
            return Err(kept(problem));
        }
        if epoch != Some(row.epoch) {
            return Err(kept("the thread audience changed. Review the held draft before sending it".into()));
        }
        Ok(PublishOutcome::QueuedOffline { id, row, reason })
    }

    /// Catch up once, send this thread's ready drafts and return its new row. It fails if a draft is held for a
    /// changed audience. Blocks on the network, so call it off the UI thread.
    pub fn sync_thread(&self, root: &Path, log: &str, remote: Option<&str>) -> Result<ThreadRow, String> {
        self.sync_thread_over(root, log, &Route::find(root, remote)?)
    }

    #[doc(hidden)]
    pub fn sync_thread_over(&self, root: &Path, log: &str, route: &Route) -> Result<ThreadRow, String> {
        parts(log)?;
        self.once(root, route, |input, out| self.sync(root, log, input, out))?;
        self.thread_row(root, log)
    }

    fn once<T>(
        &self,
        root: &Path,
        route: &Route,
        op: impl FnOnce(&mut Input, &mut Output) -> Result<T, SyncError>,
    ) -> Result<T, String> {
        Relay::default().exchange(route, op).map_err(|e| self.explain(root, e))
    }

    /// The error to show. A refused session is also forgotten, if it came from the keychain.
    fn explain(&self, root: &Path, error: SyncError) -> String {
        match error {
            SyncError::Other(e) => one_line(&e),
            SyncError::Refused if self.root.is_some() => {
                keychain::forget(root, Some(self), Forget::Session).err().unwrap_or_else(|| DENIED.into())
            }
            SyncError::Refused => DENIED.into(),
        }
    }

    fn thread_row(&self, root: &Path, log: &str) -> Result<ThreadRow, String> {
        if let Some(db) = self.local_store(root)? {
            return self.row(&db, Some(&self.device_record()?), log.into());
        }
        Ok(ThreadRow {
            log: log.into(),
            seq: 0,
            unread: 0,
            epoch: 0,
            drafts: 0,
            held: 0,
            frozen: false,
            quarantined: false,
            locked: false,
            verified: false,
            problem: Some("no local copy yet".into()),
        })
    }

    /// Keep only other devices of the signed membership, so the relay cannot put a name or a stranger on screen.
    fn peers(&self, history: &ThreadHistory, here: Vec<Here>) -> Vec<PresencePeer> {
        let me = self.device().unwrap_or_default();
        here.into_iter()
            .map(|Here { account, device, expires }| PresencePeer { account, device, expires })
            .filter(|p| p.device != me && history.members.contains_key(&(p.account.clone(), p.device.clone())))
            .collect()
    }
}

/// A thread followed on a background thread. Dropping it stops it.
pub struct LiveSubscription {
    rx: mpsc::Receiver<LiveUpdate>,
    relay: Arc<Relay>,
    worker: Option<JoinHandle<()>>,
}

impl LiveSubscription {
    /// The updates, starting with [`LiveUpdate::Snapshot`]. Drain it with `try_recv` on a UI tick.
    /// It disconnects after [`LiveUpdate::Stopped`].
    pub fn rx(&self) -> &mpsc::Receiver<LiveUpdate> {
        &self.rx
    }

    /// End the relay process, reap it and join the thread. Safe to call twice. Updates already queued stay
    /// readable. If the thread is inside a local database call it is left to finish that alone, so this returns
    /// within about a quarter of a second.
    pub fn stop(&mut self) {
        self.relay.stop();
        let Some(worker) = self.worker.take() else { return };
        let started = Instant::now();
        while !worker.is_finished() {
            if started.elapsed() >= JOIN {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let _ = worker.join();
    }
}

impl Drop for LiveSubscription {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Follow `log` on the local relay or a pinned `remote`, reconnecting with backoff for up to 15 minutes.
///
/// It only receives. Drafts stay queued until [`Session::sync_thread`], so call that on
/// [`LiveUpdate::Connected`] when the row counts drafts that are not held. Marking posts read also stays with the
/// caller, through [`Session::mark_read`].
///
/// A refusal, revoked session, quarantine, rollback or invalid post ends it with a fatal
/// [`LiveUpdate::Stopped`]. A membership change made without a post shows up with the next post or reconnect.
/// This returns at once; bad names, an unknown remote and a missing key are reported here.
pub fn watch_thread(
    root: PathBuf,
    session: Session,
    log: String,
    remote: Option<String>,
) -> Result<LiveSubscription, String> {
    let route = Route::find(&root, remote.as_deref())?;
    watch_thread_over(root, session, log, route)
}

#[doc(hidden)]
pub fn watch_thread_over(
    root: PathBuf,
    session: Session,
    log: String,
    route: Route,
) -> Result<LiveSubscription, String> {
    parts(&log)?;
    if session.wrap.is_none() {
        return Err(LOCKED.into());
    }
    // ponytail: unbounded, so a screen that stops draining holds at most one thread's log. Bound it if that grows.
    let (tx, rx) = mpsc::channel();
    let relay = Arc::new(Relay::default());
    let worker = Worker { root, session, log, route, relay: relay.clone(), tx };
    let worker = std::thread::Builder::new()
        .name("relay-live".into())
        .spawn(move || worker.run(Backoff::new()))
        .map_err(|e| e.to_string())?;
    Ok(LiveSubscription { rx, relay, worker: Some(worker) })
}

/// What the screen has been told so far.
struct Shown {
    seq: i64,
    row: ThreadRow,
}

struct Worker {
    root: PathBuf,
    session: Session,
    log: String,
    route: Route,
    relay: Arc<Relay>,
    tx: mpsc::Sender<LiveUpdate>,
}

impl Worker {
    fn send(&self, update: LiveUpdate) {
        // The receiver is gone only when the subscription is, and that also stops this thread.
        let _ = self.tx.send(update);
    }

    fn run(self, backoff: Backoff) {
        let error = self.follow(backoff);
        let fatal = !self.relay.stopped();
        let reason = if fatal { one_line(&error) } else { "stopped".into() };
        self.send(LiveUpdate::Stopped { log: self.log.clone(), reason, fatal });
    }

    /// Follow the thread until an error that a new connection cannot fix, or a stop.
    fn follow(&self, mut backoff: Backoff) -> String {
        let (reader, row) = match self
            .session
            .reader(&self.root, &self.log)
            .and_then(|reader| Ok((reader, self.session.thread_row(&self.root, &self.log)?)))
        {
            Ok(local) => local,
            Err(e) => return e,
        };
        let mut shown = Shown { seq: reader.seq, row: row.clone() };
        self.send(LiveUpdate::Snapshot { reader, row });
        if shown.row.quarantined {
            return self.quarantined();
        }
        loop {
            let mut caught_up = false;
            let result =
                self.relay.exchange(&self.route, |input, out| self.connection(input, out, &mut shown, &mut caught_up));
            if self.relay.stopped() {
                return String::new();
            }
            let error = match result {
                Ok(()) => return "the relay stream ended".into(),
                Err(e) => self.session.explain(&self.root, e),
            };
            if !retryable(&error) {
                // A rollback quarantines the local copy. Show that before the stop.
                if let Ok(row) = self.session.thread_row(&self.root, &self.log)
                    && row != shown.row
                {
                    self.send(LiveUpdate::StateChanged { log: self.log.clone(), row });
                }
                return error;
            }
            if caught_up {
                backoff.reset();
            }
            let Some(delay) = backoff.next(Instant::now()) else { return unreachable(&error) };
            self.send(LiveUpdate::Disconnected {
                log: self.log.clone(),
                retry_in_secs: delay.as_secs(),
                reason: error,
            });
            if self.relay.pause(delay) {
                return String::new();
            }
        }
    }

    fn connection(
        &self,
        input: &mut Input,
        out: &mut Output,
        shown: &mut Shown,
        caught_up: &mut bool,
    ) -> Result<(), SyncError> {
        let (root, log, session) = (&self.root, &self.log, &self.session);
        let (_, history, _) = session.pull(root, log, input, out)?;
        // A lifetime of 0 asks who is here without announcing this device.
        let mut peers = Some(session.peers(&history, session.here(log, 0, input, out)?));
        session.stream(root, log, input, out, |seq| {
            *caught_up = true;
            if let Some(peers) = peers.take() {
                self.send(LiveUpdate::Connected { log: log.clone(), seq, epoch: history.epoch() });
                self.send(LiveUpdate::Presence { log: log.clone(), peers });
            }
            self.changes(shown)
        })
    }

    /// Send what the local copy gained since `shown`.
    fn changes(&self, shown: &mut Shown) -> Result<(), String> {
        let row = self.session.thread_row(&self.root, &self.log)?;
        if row.quarantined {
            return Err(self.quarantined());
        }
        if let Some(problem) = &row.problem {
            return Err(problem.clone());
        }
        let posts = if row.seq > shown.seq {
            self.session.reader_after(&self.root, &self.log, shown.seq)?.posts
        } else {
            Vec::new()
        };
        if let Some(bad) = posts.iter().find(|p| p.rejected.is_some()) {
            return Err(format!("post #{} failed verification in the local copy", bad.seq));
        }
        // A post carries its own row, so only other changes need an update beside it.
        let expected = ThreadRow { seq: row.seq, unread: row.unread, ..shown.row.clone() };
        if row != if posts.is_empty() { shown.row.clone() } else { expected } {
            self.send(LiveUpdate::StateChanged { log: self.log.clone(), row: row.clone() });
        }
        for post in posts {
            shown.seq = post.seq;
            self.send(LiveUpdate::Post { log: self.log.clone(), post, row: row.clone() });
        }
        shown.row = row;
        Ok(())
    }

    fn quarantined(&self) -> String {
        format!("thread {} {QUARANTINED}", self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relay_out_of_reach_past_the_horizon_is_a_fatal_stop() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        std::fs::set_permissions(home.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let session = Session {
            origin: "0".repeat(32),
            user: crate::relay::auth::Identity { account: "1".repeat(32), name: "ada".into(), expires: i64::MAX },
            token: "2".repeat(64),
            key: Some(ed25519_dalek::SigningKey::from_bytes(&[7; 32])),
            new_key: false,
            root: None,
            wrap: Some(zeroize::Zeroizing::new([9; 32])),
        };
        let (tx, rx) = mpsc::channel();
        let worker = Worker {
            root: home.path().to_owned(),
            session,
            log: "lab/l".into(),
            route: Route::custom(|| Command::new("/usr/bin/true")),
            relay: Arc::default(),
            tx,
        };
        let mut backoff = Backoff::new();
        backoff.since = Instant::now().checked_sub(Backoff::HORIZON);
        assert!(backoff.since.is_some());
        worker.run(backoff);
        let updates: Vec<_> = rx.iter().collect();
        assert!(matches!(&updates[0], LiveUpdate::Snapshot { row, .. } if row.seq == 0), "{updates:?}");
        assert!(
            matches!(&updates[1..], [LiveUpdate::Stopped { reason, fatal: true, .. }] if reason.contains("15 minutes")),
            "{updates:?}"
        );
    }
}
