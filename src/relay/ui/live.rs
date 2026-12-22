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
use rusqlite::params;
use serde::Serialize;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Longest that [`LiveStop::stop`] waits for its thread, which may be inside a local SQLite call.
const JOIN: Duration = Duration::from_millis(250);
const STOPPED: &str = "stopped";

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

const KEPT: &str = "is kept on this device and was not confirmed as sent";

/// `error` came from publishing a post that is now queued as a draft. Never publish its text again: the draft may
/// still go out. After any other error nothing was queued.
pub fn draft_kept(error: &str) -> bool {
    error.ends_with(KEPT)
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
    /// First, once: the local copy, before any network. Replace the whole view with it. A copy that cannot be read,
    /// for example one from a newer version, gives a fatal `Stopped` instead.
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
    pub(super) fn find(root: &Path, name: Option<&str>) -> Result<Self, String> {
        let found = name.map(|name| remote::find(root, name)).transpose()?;
        let pinned = found.as_ref().map(|r| r.origin.clone());
        Ok(Self { command: Box::new(move || remote::command(found.as_ref())), pinned })
    }

    /// An SSH destination not pinned yet, to read its greeting.
    pub(super) fn unpinned(target: String) -> Self {
        Self { command: Box::new(move || remote::unpinned(&target)), pinned: None }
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
pub(super) struct Relay {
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
    pub(super) fn exchange<T>(
        &self,
        route: &Route,
        op: impl FnOnce(&mut Input, &mut Output) -> Result<T, SyncError>,
    ) -> Result<T, SyncError> {
        if self.stopped() {
            return Err(STOPPED.into());
        }
        let mut command = (route.command)()?;
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|e| e.to_string())?;
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        // One lock, so `stop` either finds this child or is seen here.
        let mut state = self.lock();
        if state.stopped {
            drop(state);
            end(Some(child));
            return Err(STOPPED.into());
        }
        debug_assert!(state.child.is_none(), "one call at a time");
        state.child = Some(child);
        drop(state);
        let result = remote::greet(stdin, stdout, route.pinned.as_deref())
            .map_err(SyncError::Other)
            .and_then(|(mut input, mut out)| op(&mut input, &mut out));
        let child = self.lock().child.take();
        end(child);
        result
    }
}

/// The relay calls one piece of work makes, so that another thread can end them.
#[derive(Default)]
pub struct Calls(Relay);

thread_local! {
    static CALLS: RefCell<Arc<Calls>> = RefCell::default();
}

impl Calls {
    /// Every [`Session`] call `work` makes on this thread belongs to these. Signing out is not one of them.
    pub fn within<T>(self: &Arc<Self>, work: impl FnOnce() -> T) -> T {
        let before = CALLS.replace(self.clone());
        let done = work();
        CALLS.set(before);
        done
    }

    fn current() -> Arc<Self> {
        CALLS.with_borrow(Clone::clone)
    }

    /// Kill the running call's process and refuse the next ones.
    pub fn end(&self) {
        self.0.stop();
    }

    /// Whether the calls this thread's work makes were ended.
    #[doc(hidden)]
    pub fn ended() -> bool {
        Self::current().0.stopped()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        end(self.lock().child.take());
    }
}

impl Session {
    /// The signed-in session for `root` (normally [`crate::data_dir`]) from the OS keychain, which may prompt.
    /// Load it once and share it with every [`watch_thread`] in an `Arc`.
    pub fn load(root: &Path) -> Result<Self, String> {
        keychain::load_with_device(root)
    }

    /// Announce this device in `log` for 90 seconds and list the other devices here. Call it again within that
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
            Ok(self.peers(&history, self.here(log, Some(PRESENCE_TTL), input, out)?))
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
        let kept = |e: String| format!("{e}. Draft {id:?} {KEPT}");
        // One snapshot: another sync may commit this draft at any moment, moving it from the queue to the log.
        let look = || -> Result<_, String> {
            let db = self.client(root, log)?;
            let tx = db.unchecked_transaction().map_err(sql)?;
            let row = self.row(&tx, Some(&self.device_record()?), log.into())?;
            let (seq, epoch): (Option<i64>, Option<u32>) = tx
                .query_row(
                    "SELECT (SELECT seq FROM thread_events WHERE log=?1 AND id=?2),
                            (SELECT epoch FROM thread_outbox WHERE log=?1 AND id=?2)",
                    params![log, id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(sql)?;
            Ok((row, seq, epoch))
        };
        let (row, seq, epoch) = look().map_err(kept)?;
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

    pub(super) fn once<T>(
        &self,
        root: &Path,
        route: &Route,
        op: impl FnOnce(&mut Input, &mut Output) -> Result<T, SyncError>,
    ) -> Result<T, String> {
        Calls::current().0.exchange(route, op).map_err(|e| self.explain(root, e))
    }

    /// The error to show. A refused session is also forgotten, if it came from the keychain.
    fn explain(&self, root: &Path, error: SyncError) -> String {
        match error {
            SyncError::Other(e) => one_line(&e),
            SyncError::Refused if self.root.is_some() => {
                keychain::forget(root, Some(self), Forget::Session).err().map_or_else(|| DENIED.into(), |e| one_line(&e))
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

    /// The thread's posts after `after` and its row, from one snapshot, so a quarantine or a commit made between two
    /// reads cannot show in only one of them.
    #[doc(hidden)]
    pub fn view_after(&self, root: &Path, log: &str, after: i64) -> Result<(Reader, ThreadRow), String> {
        parts(log)?;
        if self.local_store(root)?.is_none() {
            return Ok((Reader::empty(log), self.thread_row(root, log)?));
        }
        let db = self.client(root, log)?;
        let tx = db.unchecked_transaction().map_err(sql)?;
        Ok((self.read_posts(&tx, log, after)?, self.row(&tx, Some(&self.device_record()?), log.into())?))
    }

    /// Keep each other device of the signed membership once, so the relay cannot put a name, a stranger or an
    /// endless list on screen.
    fn peers(&self, history: &ThreadHistory, here: Vec<Here>) -> Vec<PresencePeer> {
        let me = self.device().unwrap_or_default();
        let mut latest = BTreeMap::new();
        for Here { account, device, expires } in here {
            let key = (account, device);
            if key.1 != me && history.members.contains_key(&key) {
                let last = latest.entry(key).or_insert(expires);
                *last = expires.max(*last);
            }
        }
        latest.into_iter().map(|((account, device), expires)| PresencePeer { account, device, expires }).collect()
    }
}

/// A thread followed on a background thread. Dropping it stops it.
pub struct LiveSubscription {
    rx: mpsc::Receiver<LiveUpdate>,
    stop: LiveStop,
}

impl LiveSubscription {
    /// The updates, starting with [`LiveUpdate::Snapshot`]. Drain it with `try_recv` on a UI tick.
    /// If the local copy cannot be read, for example after a schema change, a fatal [`LiveUpdate::Stopped`] comes
    /// first and there is no snapshot. It disconnects after [`LiveUpdate::Stopped`].
    pub fn rx(&self) -> &mpsc::Receiver<LiveUpdate> {
        &self.rx
    }

    /// Split it, so a background task can block on the updates while the view keeps the handle that ends them.
    /// Dropping the [`LiveStop`] stops the subscription; dropping the receiver does not.
    pub fn into_parts(self) -> (mpsc::Receiver<LiveUpdate>, LiveStop) {
        (self.rx, self.stop)
    }

    /// The same as [`LiveStop::stop`]. Updates already queued stay readable.
    pub fn stop(&mut self) {
        self.stop.stop();
    }
}

/// Ends a subscription, also when dropped.
pub struct LiveStop {
    relay: Arc<Relay>,
    worker: Option<JoinHandle<()>>,
}

impl LiveStop {
    /// End the relay process, reap it and join the thread. Safe to call twice. If the thread is inside a local
    /// database call it is left to finish that alone, so this returns within about a quarter of a second.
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

impl Drop for LiveStop {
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
    session: Arc<Session>,
    log: String,
    remote: Option<String>,
) -> Result<LiveSubscription, String> {
    let route = Route::find(&root, remote.as_deref())?;
    watch_thread_over(root, session, log, route)
}

#[doc(hidden)]
pub fn watch_thread_over(
    root: PathBuf,
    session: Arc<Session>,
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
    Ok(LiveSubscription { rx, stop: LiveStop { relay, worker: Some(worker) } })
}

/// What the screen has been told so far.
struct Shown {
    seq: i64,
    row: ThreadRow,
}

struct Worker {
    root: PathBuf,
    session: Arc<Session>,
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
        let reason = if fatal { one_line(&error) } else { STOPPED.into() };
        self.send(LiveUpdate::Stopped { log: self.log.clone(), reason, fatal });
    }

    /// Follow the thread until an error that a new connection cannot fix, or a stop.
    fn follow(&self, mut backoff: Backoff) -> String {
        let (reader, row) = match self.session.view_after(&self.root, &self.log, 0) {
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
        // This only asks. Announcing, and leaving, stay with `presence_peers` and the CLI.
        let mut peers = Some(session.peers(&history, session.here(log, None, input, out)?));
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
        let (Reader { quarantined, posts, .. }, row) = self.session.view_after(&self.root, &self.log, shown.seq)?;
        if quarantined || row.quarantined {
            return Err(self.quarantined());
        }
        if let Some(problem) = &row.problem {
            return Err(problem.clone());
        }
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

    fn session() -> Session {
        Session {
            origin: "0".repeat(32),
            user: crate::relay::auth::Identity { account: "1".repeat(32), name: "ada".into(), expires: i64::MAX },
            token: "2".repeat(64),
            key: Some(ed25519_dalek::SigningKey::from_bytes(&[7; 32])),
            new_key: false,
            root: None,
            wrap: Some(zeroize::Zeroizing::new([9; 32])),
        }
    }

    #[test]
    fn a_stop_before_or_during_a_spawn_starts_nothing_and_leaves_nothing() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let relay = Arc::new(Relay::default());
        let made = Arc::new(AtomicUsize::new(0));
        // The stop lands after the first check, before the process exists.
        let (stopping, count) = (relay.clone(), made.clone());
        let route = Route::custom(move || {
            count.fetch_add(1, Ordering::SeqCst);
            stopping.stop();
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", "exec sleep 600"]);
            cmd
        });
        let started = Instant::now();
        for _ in 0..2 {
            let result = relay.exchange(&route, |_, _| -> Result<(), SyncError> { panic!("must not connect") });
            assert!(matches!(result, Err(SyncError::Other(e)) if e == STOPPED));
            assert!(relay.lock().child.is_none());
        }
        assert_eq!(made.load(Ordering::SeqCst), 1, "a stopped relay must not build another command");
        // Below the silence limit, so it was killed and not waited out.
        assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    }

    #[test]
    fn a_keychain_error_is_shown_on_one_clean_line() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        // An exposed root is refused by path before the keychain is touched.
        let root = home.path().join("a\u{1b}[2J\nb");
        std::fs::create_dir(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o777)).unwrap();
        let session = Session { root: Some(root.clone()), ..session() };
        let shown = session.explain(&root, SyncError::Refused);
        assert!(shown.contains("writable only by that user"), "{shown}");
        assert!(!shown.chars().any(char::is_control), "{shown:?}");
    }

    #[test]
    fn a_relay_out_of_reach_past_the_horizon_is_a_fatal_stop() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        std::fs::set_permissions(home.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let (tx, rx) = mpsc::channel();
        let worker = Worker {
            root: home.path().to_owned(),
            session: Arc::new(session()),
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
