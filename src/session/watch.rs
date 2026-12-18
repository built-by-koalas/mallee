//! Wake the existing follower on writes. Keep polling for sidecars, subagents and missed events.
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::time::Duration;

#[cfg(target_os = "macos")]
use rustix::event::kqueue::{Event, EventFilter, EventFlags, VnodeEvents, kevent, kqueue};
#[cfg(target_os = "linux")]
use rustix::fs::inotify;

pub(super) struct Watch {
    queue: OwnedFd,
    #[cfg(target_os = "macos")]
    _file: std::fs::File,
}

#[cfg(target_os = "macos")]
impl Watch {
    fn open(path: &Path) -> Option<Self> {
        use std::os::fd::AsRawFd;
        let file = std::fs::File::open(path).ok()?;
        let queue = kqueue().ok()?;
        rustix::io::fcntl_setfd(&queue, rustix::io::FdFlags::CLOEXEC).ok()?;
        let flags = VnodeEvents::WRITE | VnodeEvents::RENAME | VnodeEvents::DELETE | VnodeEvents::REVOKE;
        let filter = EventFilter::Vnode { vnode: file.as_raw_fd(), flags };
        let add = Event::new(filter, EventFlags::ADD | EventFlags::CLEAR, std::ptr::null_mut());
        // SAFETY: both here and in Watch, the queue drops before the registered file.
        unsafe { kevent(&queue, &[add], &mut [add; 0], Some(Duration::ZERO)) }.ok()?;
        Some(Self { queue, _file: file })
    }

    fn changed(&self, timeout: Duration) -> Option<bool> {
        let mut out = [MaybeUninit::<Event>::uninit()];
        // SAFETY: the only registered descriptor belongs to self for the lifetime of the queue.
        let (events, _) = unsafe { kevent(&self.queue, &[], &mut out, Some(timeout)) }.ok()?;
        match events.first() {
            None => Some(false),
            Some(event) if matches!(event.filter(), EventFilter::Vnode { flags, .. } if flags == VnodeEvents::WRITE) => Some(true),
            _ => None,
        }
    }
}

#[cfg(target_os = "linux")]
impl Watch {
    fn open(path: &Path) -> Option<Self> {
        let queue = inotify::init(inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK).ok()?;
        let flags = inotify::WatchFlags::MODIFY | inotify::WatchFlags::MOVE_SELF | inotify::WatchFlags::DELETE_SELF;
        inotify::add_watch(&queue, path, flags).ok()?;
        Some(Self { queue })
    }

    fn changed(&self, timeout: Duration) -> Option<bool> {
        use rustix::event::{PollFd, PollFlags, poll};
        if poll(&mut [PollFd::new(&self.queue, PollFlags::IN)], Some(&timeout.try_into().ok()?)).ok()? == 0 {
            return Some(false);
        }
        let mut buf = [MaybeUninit::uninit(); 512];
        let mut events = inotify::Reader::new(&self.queue, &mut buf);
        loop {
            if !events.next().ok()?.events().contains(inotify::ReadFlags::MODIFY) {
                return None;
            }
            if events.is_buffer_empty() {
                return Some(true);
            }
        }
    }
}

pub(super) fn writes(conv: &super::Conversation) -> Option<Watch> {
    if matches!(conv.agent, "claude" | "codex" | "agy" | "pi") && conv.file.is_file() {
        return Watch::open(&conv.file);
    }
    None
}

pub(super) fn wait(watch: &mut Option<Watch>) {
    const POLL: Duration = Duration::from_millis(300);
    match watch.as_ref().and_then(|w| w.changed(POLL)) {
        Some(true) => std::thread::sleep(Duration::from_millis(16)), // coalesce streamed writes
        Some(false) => {}
        None => {
            *watch = None;
            std::thread::sleep(POLL);
        }
    }
}

#[test]
fn a_write_wakes_the_reader_once() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    let mut file = std::fs::File::create(&path).unwrap();
    let watch = Watch::open(&path).unwrap();
    assert_eq!(watch.changed(Duration::ZERO), Some(false));
    file.write_all(b"next\n").unwrap();
    assert_eq!(watch.changed(Duration::from_secs(1)), Some(true));
    assert_eq!(watch.changed(Duration::ZERO), Some(false));
    std::fs::rename(path, dir.path().join("old.jsonl")).unwrap();
    assert_eq!(watch.changed(Duration::from_secs(1)), None);
}
