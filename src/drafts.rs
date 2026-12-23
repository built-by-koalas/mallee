//! A terminal owns one draft at a time. The OS releases its lock even on a forced exit.
use crate::compose::{Attachment, Composer};
use std::{fs::{self, File}, io, os::unix::fs::MetadataExt, path::{Path, PathBuf}, sync::{Mutex, MutexGuard, PoisonError}};

pub struct Draft {
    scope: PathBuf,
    path: PathBuf,
    file: File,
}

/// A message that waits for the agent. Its id is the name of the draft it came from or becomes, sent or not: that
/// alone says they are the same message, never its words or when it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Queued {
    pub id: String,
    pub words: String,
    /// the agent a command was written for: it never goes to another by itself. "" for a message, which any can have
    pub to: String,
}

impl From<String> for Queued {
    fn from(words: String) -> Self {
        Self { id: new_id().expect("random numbers"), words, to: String::new() }
    }
}

fn new_id() -> io::Result<String> {
    getrandom::u64().map(|id| format!("{id:016x}")).map_err(|e| io::Error::other(e.to_string()))
}

/// A queue as its file holds it: a line for each file its messages were taken from, then their ids
/// (with ":" and the agent, for a command), and their words.
pub fn queue_file(took: &[String], queue: &[Queued]) -> Composer {
    let mut kept = Composer { images: queue.iter().map(|q| q.words.clone()).collect(), ..Default::default() };
    let ids: Vec<String> = queue.iter().map(|q| if q.to.is_empty() { q.id.clone() } else { format!("{}:{}", q.id, q.to) }).collect();
    kept.set(took.iter().map(|name| format!("{name}\n")).collect::<String>() + "=" + &ids.join(" "));
    kept
}

/// What `queue_file` made: the files it was taken from, and its messages.
pub fn queued(kept: Composer) -> (Vec<String>, Vec<Queued>) {
    let (ids, took): (Vec<&str>, Vec<&str>) = kept.text.lines().partition(|l| l.starts_with('='));
    let mut ids = ids.iter().flat_map(|l| l[1..].split(' ')).filter(|id| !id.is_empty());
    // one written before they had ids is given one
    let queue = kept.images.into_iter().map(|words| match ids.next() {
        Some(id) => {
            let (id, to) = id.split_once(':').unwrap_or((id, ""));
            Queued { id: id.into(), words, to: to.into() }
        }
        None => words.into(),
    }).collect();
    (took.into_iter().map(String::from).collect(), queue)
}

/// Whether a draft of this id is kept in a scope, sent or not.
pub fn has(scope: &Path, id: &str) -> bool {
    [id.to_string(), format!("{SENT}{id}")].iter().any(|name| scope.with_extension(name).exists())
}

/// A message known never to have gone: its draft, if there is one marked as sent, is yours again. Whether there was.
pub fn not_sent(scope: &Path, id: &str) -> io::Result<bool> {
    let name = format!("{SENT}{id}");
    // you may have gone to another thread since: an id is one message's, whatever its scope
    let Some(path) = fs::read_dir(scope.parent().expect("draft directory"))?.flatten().map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| *e == *name)) else { return Ok(false) };
    claim(&path.with_extension(""), &path)?.mark(Kept::Unsent)?;
    Ok(true)
}

const SENT: &str = "sent-";
const CLEARED: &str = "cleared";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Unsent,
    /// given to the agent, its turn not seen
    Sent,
    /// ⌃C's: the last one
    Cleared,
}

pub fn kind(path: &Path) -> Kept {
    match path.extension().and_then(|e| e.to_str()) {
        Some(CLEARED) => Kept::Cleared,
        Some(e) if e.starts_with(SENT) => Kept::Sent,
        _ => Kept::Unsent,
    }
}

// For tests: how many more steps this thread may take before it ends there, as at a kill.
#[cfg(debug_assertions)]
thread_local! { pub static STEPS_LEFT: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) } }

/// Between two things a kill can come between: words written down, renamed, let go of, or sent.
pub fn step() {
    #[cfg(debug_assertions)]
    STEPS_LEFT.with(|left| match left.get() {
        Some(0) => { left.set(None); panic!("killed here") }
        Some(n) => left.set(Some(n - 1)),
        None => {}
    });
}

impl Draft {
    pub fn delivered(self) -> io::Result<()> {
        step();
        fs::remove_file(&self.path)
    }

    /// When these words were last written down.
    pub fn written(&self) -> io::Result<std::time::SystemTime> {
        self.file.metadata()?.modified()
    }

    /// Told apart from every other, whatever scope it is moved to.
    pub fn name(&self) -> String {
        self.path.extension().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn scope(&self) -> &Path {
        &self.scope
    }

    /// The same words, as last written down, kept for another scope.
    pub fn move_to(&mut self, scope: &Path) -> io::Result<()> {
        let path = scope.with_extension(self.name());
        step();
        fs::rename(&self.path, &path)?;
        (self.scope, self.path) = (scope.into(), path);
        Ok(())
    }

    /// Whether a turn of this time came after these words were last written down, as they are when sent. None for
    /// one with no time. In whole seconds where its transcript has no finer.
    pub fn before(&self, turn: &str) -> Option<bool> {
        let sent = self.written().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
        Some(match turn.split_once('.') {
            Some((_, fine)) => {
                let ms: String = fine.chars().take_while(char::is_ascii_digit).chain("000".chars()).take(3).collect();
                crate::types::seconds(turn)? * 1000 + ms.parse::<i64>().ok()? >= sent
            }
            None => crate::types::seconds(turn)? >= sent / 1000,
        })
    }

    pub fn is_of(&self, scope: &Path) -> bool {
        self.scope == scope
    }

    /// What it is known by, sent or not.
    pub fn id(&self) -> String {
        let name = self.name();
        name.strip_prefix(SENT).unwrap_or(&name).to_string()
    }

    /// Its file named for what became of the words, so a mallee opened later knows.
    pub fn mark(&mut self, as_: Kept) -> io::Result<()> {
        let name = match as_ {
            Kept::Cleared => CLEARED.into(),
            Kept::Unsent | Kept::Sent => {
                let id = Some(self.id()).filter(|id| !id.is_empty() && id != CLEARED).map_or_else(new_id, Ok)?;
                format!("{}{id}", if as_ == Kept::Sent { SENT } else { "" })
            }
        };
        let path = self.scope.with_extension(name);
        step();
        fs::rename(&self.path, &path)?;
        self.path = path;
        Ok(())
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        // A child between fork and exec may still hold a copy of the locked file.
        let _ = self.file.unlock();
    }
}

/// The scopes named after this one, with an @.
pub fn under(scope: &Path) -> Vec<PathBuf> {
    let name = format!("{}@", scope.file_name().unwrap_or_default().to_string_lossy());
    let entries = fs::read_dir(scope.parent().expect("draft directory")).into_iter().flatten().flatten();
    let mut scopes: Vec<PathBuf> = entries.map(|e| e.path().with_extension("")).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&name))).collect();
    scopes.sort();
    scopes.dedup();
    scopes
}

/// What nobody holds in one scope, moved to another.
pub fn move_all(from: &Path, to: &Path) -> io::Result<()> {
    for path in available(from)? { claim(from, &path)?.move_to(to)?; }
    Ok(())
}

fn claim(scope: &Path, path: &Path) -> io::Result<Draft> {
    let file = File::open(path)?;
    file.try_lock().map_err(io::Error::from)?;
    // A writer may have atomically replaced this inode since we opened it.
    if file.metadata()?.ino() != fs::symlink_metadata(path)?.ino() {
        return Err(io::Error::other("Draft changed. Reopen recovery"));
    }
    Ok(Draft { scope: scope.into(), path: path.into(), file })
}

pub fn available(scope: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(scope.parent().expect("draft directory")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        result => result?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        // Older versions used the checkout and conversation hash without a suffix.
        if path.file_stem() != scope.file_name() || !entry.file_type()?.is_file() { continue; }
        match claim(scope, &path) {
            Ok(_) => files.push((entry.metadata()?.modified()?, path)),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::NotFound) => {}
            Err(e) => return Err(e),
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    Ok(files.into_iter().map(|(_, path)| path).collect())
}

pub fn read(scope: &Path, path: &Path) -> io::Result<(Draft, Composer)> {
    if path.file_stem() != scope.file_name() { return Err(io::Error::other("Conversation changed")); }
    let draft = claim(scope, path)?;
    let (text, images): (String, Vec<String>) = serde_json::from_reader(&draft.file)?;
    let mut input = Composer::default();
    input.set(text);
    input.images = images;
    Ok((draft, input))
}

pub fn checkpoint(active: &mut Option<Draft>, scope: &Path, input: &Composer) -> io::Result<()> {
    if input.text.trim_start().starts_with('/') { return Ok(()); }
    if input.text.is_empty() && input.images.is_empty() {
        if let Some(d) = active {
            step();
            fs::remove_file(&d.path)?;
            *active = None;
        }
        return Ok(());
    }
    let path = match active.as_ref().filter(|d| d.scope == scope) {
        Some(d) => d.path.clone(),
        None => scope.with_extension(new_id()?),
    };
    let new = write(scope, path, input)?;
    // begun before the conversation had an id: left under the old name too, it was offered again once sent
    if let Some(old) = active.replace(new) && old.scope != scope {
        step();
        fs::remove_file(&old.path)?;
    }
    Ok(())
}

/// A message that waited, written down as sent (about to be) or as yours again.
pub fn unqueued(scope: &Path, q: &Queued, sent: bool) -> io::Result<(Draft, Composer)> {
    let mut input = Composer::default();
    input.set(q.words.clone());
    let path = scope.with_extension(format!("{}{}", if sent { SENT } else { "" }, q.id));
    Ok((write(scope, path, &input)?, input))
}

fn write(scope: &Path, path: PathBuf, input: &Composer) -> io::Result<Draft> {
    let parent = scope.parent().expect("draft directory");
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut file, &(&input.text, &input.images))?;
    // Lock before publishing so another terminal never sees an unowned checkpoint.
    file.as_file().try_lock().map_err(io::Error::from)?;
    step();
    let file = file.persist(&path)?;
    Ok(Draft { scope: scope.into(), path, file })
}

/// What a thread of the desktop holds that its agent does not have, kept until it is sent or cleared.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Unsent {
    pub text: String,
    /// The plan line the text comments on: the plan's version and file, which line, and its words.
    pub line: Option<((u64, String), usize, String)>,
    pub attached: Vec<Attachment>,
    pub queue: Vec<String>,
    /// Sent, and when (ms), with no turn seen for it yet.
    pub pending: Vec<(String, i64)>,
    /// What a thread on another machine was sent: its transcript is there, so only this has it here.
    pub said: Vec<String>,
    /// A quoted team post was left out: none is ever written here.
    pub quoted: bool,
    /// The words, in the queue and among those sent, that one was left out of.
    pub short: Vec<String>,
    /// Its agent, on another machine, was ended (`forget`): what it was sent is written here no more.
    // ponytail: a file of just this mark stays for each; swept with old drafts, should they ever be
    pub ended: bool,
}

impl Unsent {
    fn file(agent: &str, conversation: &str) -> PathBuf {
        use sha2::{Digest, Sha256};
        let name = Sha256::digest(format!("{agent}\0{conversation}").as_bytes());
        crate::config_file("desktop-drafts").join(crate::hex(&name))
    }

    /// What was kept by the first of these `old` names there is, from now on by `conversation`'s: moved, so that no
    /// other thread finds it too. Nothing where that has its own.
    pub fn adopt(agent: &str, old: &[&str], conversation: &str) {
        let file = Self::file(agent, conversation);
        if !file.exists() {
            let _ = old.iter().any(|old| fs::rename(Self::file(agent, old), &file).is_ok());
        }
    }

    pub fn read(agent: &str, conversation: &str) -> Self {
        kept(&Self::file(agent, conversation))
    }

    pub fn write(&self, agent: &str, conversation: &str) -> io::Result<()> {
        keep(&Self::file(agent, conversation), self)
    }

    /// What a thread on another machine is kept by, with no agent: its terminal here.
    pub fn elsewhere(p: &crate::mux::Pane) -> String {
        format!("{} on {} since {}", p.id, p.machine, p.since.unwrap_or(0))
    }

    /// Held while such a thread's file is read and written: its window and whoever ends it can be two programs.
    fn alone() -> io::Result<File> {
        let dir = crate::config_file("desktop-drafts");
        fs::create_dir_all(&dir)?;
        let dir = File::open(dir)?;
        dir.lock()?;
        Ok(dir)
    }

    /// `write`, by the window of a thread on another machine. Where `forget` marked it ended, what it was sent is not
    /// written back: true. A file that is gone or can't be read says no such thing.
    pub fn write_over(&mut self, agent: &str, conversation: &str) -> io::Result<bool> {
        let _alone = Self::alone()?;
        let ended = Self::read(agent, conversation).ended;
        if ended { self.said.clear(); }
        Self { ended, ..self.clone() }.write(agent, conversation).map(|()| ended)
    }

    /// The words a thread on another machine was sent leave the disk. Those it has not, or may not have, stay.
    pub fn forget(p: &crate::mux::Pane) -> io::Result<()> {
        let _alone = Self::alone()?;
        let mut there = Self::read("", &Self::elsewhere(p));
        if there == Self::default() { return Ok(()); }
        there.said.clear();
        there.ended = true;
        there.write("", &Self::elsewhere(p))
    }
}

/// What is written on a New thread page, of `koala`'s or a project, and the checkout it is for.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct NewThread {
    pub koala: bool,
    pub project: String,
    pub cwd: String,
    /// The branch of a worktree to make for it, or that a run is to make.
    pub tree: Option<String>,
    /// The factory workflow it starts, by where it is from and its id.
    pub workflow: Option<(crate::factory::Origin, String)>,
    pub text: String,
    pub attached: Vec<Attachment>,
}

/// Where the desktop's New thread pages are kept, all of them.
pub fn new_threads() -> PathBuf {
    crate::config_file("desktop-drafts").join("new-threads")
}

/// The files of `keep` that could not be read: damaged, or written by a newer mallee.
struct Unread {
    /// Those that could not be moved aside: nothing is written over them.
    stuck: Vec<PathBuf>,
    /// Where each is now, until the person is told.
    untold: Vec<PathBuf>,
}

/// Held while one is read, moved or written, so that no reader moves aside what was just written.
static UNREAD: Mutex<Unread> = Mutex::new(Unread { stuck: Vec::new(), untold: Vec::new() });

fn unread() -> MutexGuard<'static, Unread> {
    UNREAD.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Unread {
    fn set_aside(&mut self, file: &Path) -> io::Result<()> {
        match move_aside(file) {
            Ok(to) => self.untold.push(to),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                if !self.stuck.iter().any(|f| f == file) {
                    self.stuck.push(file.into());
                    self.untold.push(file.into());
                }
                return Err(e);
            }
        }
        self.stuck.retain(|f| f != file);
        Ok(())
    }
}

/// To a name beside it that no file has.
fn move_aside(file: &Path) -> io::Result<PathBuf> {
    let mut n = 1;
    loop {
        let mut to = file.as_os_str().to_owned();
        to.push(format!(".unread-{n}"));
        let to = PathBuf::from(to);
        // The name is taken first: a rename goes over what is there.
        match File::create_new(&to) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
            Ok(_) => {
                return match fs::rename(file, &to) {
                    Ok(()) => Ok(to),
                    Err(e) => {
                        let _ = fs::remove_file(&to);
                        Err(e)
                    }
                };
            }
        }
    }
}

/// Where the files under `dir` are that could not be read, each told once.
pub fn untold(dir: &Path) -> Vec<PathBuf> {
    unread().untold.extract_if(.., |file| file.starts_with(dir)).collect()
}

/// What `keep` wrote there, or the default. A file that can't be read is moved aside, for what is kept next goes there.
pub fn kept<T: serde::de::DeserializeOwned + Default>(file: &Path) -> T {
    let mut unread = unread();
    let was = match fs::read(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return T::default(),
        was => was.ok().and_then(|was| serde_json::from_slice(&was).ok()),
    };
    was.unwrap_or_else(|| {
        // One that can't be moved is not written over either.
        let _ = unread.set_aside(file);
        T::default()
    })
}

/// Written whole or not at all, for this person alone. The default value removes the file.
pub fn keep<T: serde::Serialize + Default + PartialEq>(file: &Path, value: &T) -> io::Result<()> {
    let mut unread = unread();
    if unread.stuck.iter().any(|f| f == file) { unread.set_aside(file)?; }
    if *value == T::default() {
        return fs::remove_file(file).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) });
    }
    let dir = file.parent().expect("draft directory");
    fs::create_dir_all(dir)?;
    let mut next = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut next, value)?;
    next.persist(file)?;
    Ok(())
}

/// The file name of a note's unsaved edit, by its notes folder and its name (empty for a new note).
pub fn note_file(notes: &Path, slug: &str) -> String {
    use sha2::{Digest, Sha256};
    crate::hex(&Sha256::digest(format!("note\0{}\0{slug}", notes.display()).as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_file_that_cannot_be_read_is_moved_aside_and_told_once() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("words");
        let (first, second) = (dir.path().join("words.unread-1"), dir.path().join("words.unread-2"));
        for (damaged, aside) in [("[\"first", &first), ("[7]", &second)] {
            fs::write(&file, damaged)?;
            assert!(kept::<Vec<String>>(&file).is_empty());
            keep(&file, &vec!["new".to_string()])?;
            assert_eq!(kept::<Vec<String>>(&file), ["new"]);
            assert_eq!(fs::read_to_string(aside)?, damaged);
            assert_eq!(untold(dir.path()), [aside.clone()]);
            assert!(untold(dir.path()).is_empty());
        }
        assert_eq!(fs::read_to_string(&first)?, "[\"first", "the earlier one is still there");
        // One of an older mallee, without a field, and one of a newer, with another, are read.
        fs::write(&file, r#"{"text":"old","later":1}"#)?;
        assert_eq!(kept::<Unsent>(&file).text, "old");
        assert!(kept::<Unsent>(&dir.path().join("none")) == Unsent::default() && untold(dir.path()).is_empty());
        Ok(())
    }

    #[test]
    fn a_kept_file_that_cannot_be_moved_aside_is_not_written_over() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        // A folder can be neither read as a file nor renamed over one.
        let file = dir.path().join("words");
        fs::create_dir(&file)?;
        for _ in 0..2 { assert!(kept::<Vec<String>>(&file).is_empty()); }
        assert_eq!(untold(dir.path()), [file.clone()]);
        assert!(keep(&file, &vec!["new".to_string()]).is_err() && keep(&file, &Vec::<String>::new()).is_err());
        assert!(file.is_dir() && untold(dir.path()).is_empty());
        assert_eq!(fs::read_dir(dir.path())?.count(), 1, "no name is left taken");
        // Once it is gone, words are kept again.
        fs::remove_dir(&file)?;
        keep(&file, &vec!["new".to_string()])?;
        assert_eq!(kept::<Vec<String>>(&file), ["new"]);
        Ok(())
    }

    #[test]
    fn delivery_only_removes_the_confirmed_draft() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let scope = dir.path().join("checkout");
        let (mut outgoing, mut next) = (None, None);
        let mut input = Composer::default();
        input.set("sent");
        checkpoint(&mut outgoing, &scope, &input)?;
        input.set("unconfirmed");
        checkpoint(&mut next, &scope, &input)?;
        outgoing.unwrap().delivered()?;
        assert!(available(&scope)?.is_empty());
        drop(next);
        let paths = available(&scope)?;
        assert_eq!(paths.len(), 1);
        assert_eq!(read(&scope, &paths[0])?.1.text, "unconfirmed");
        Ok(())
    }

    #[test]
    fn a_draft_goes_with_the_words_when_the_conversation_is_found() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (unknown, found) = (dir.path().join("unknown"), dir.path().join("found"));
        let mut draft = None;
        let mut input = Composer::default();
        input.set("water the beans");
        checkpoint(&mut draft, &unknown, &input)?;
        checkpoint(&mut draft, &found, &input)?;
        draft.unwrap().delivered()?;
        assert!(available(&unknown)?.is_empty() && available(&found)?.is_empty());
        Ok(())
    }

    #[test]
    fn the_same_words_said_before_are_another_message() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut draft = None;
        let mut input = Composer::default();
        input.set("go on");
        checkpoint(&mut draft, &dir.path().join("checkout"), &input)?;
        let draft = draft.unwrap();
        let modified = |at: &str| draft.file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(crate::types::seconds(at).unwrap() as u64 * 1000 + 500));
        modified("2026-12-22T07:42:34Z")?;
        for (turn, after) in [("2026-12-22T07:42:34.501Z", true), ("2026-12-22T07:42:34.4Z", false), ("2026-12-22T07:42:33Z", false), ("2026-12-22T07:42:34Z", true)] {
            assert_eq!(draft.before(turn), Some(after), "{turn}");
        }
        assert_eq!(draft.before(""), None);
        Ok(())
    }

    #[test]
    fn a_queue_file_gives_its_messages_back_by_their_ids() {
        let mut queue: Vec<Queued> = ["go on", "go on", "= two\nlines", "/clear"].map(|w| w.to_string().into()).into();
        queue[3].to = "claude".into();
        assert_ne!(queue[0].id, queue[1].id);
        for took in [vec![], vec!["0123456789abcdef".to_string(), "b".into()]] {
            assert_eq!(queued(queue_file(&took, &queue)), (took, queue.clone()));
        }
        let old = Composer { images: vec!["one".into()], ..Default::default() };
        assert_eq!(queued(old).1[0].words, "one");
    }

    #[test]
    fn a_draft_keeps_its_id_sent_or_not() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let scope = dir.path().join("checkout");
        let (mut draft, _) = unqueued(&scope, &"one".to_string().into(), true)?;
        let id = draft.id();
        for (as_, name) in [(Kept::Unsent, id.clone()), (Kept::Sent, format!("{SENT}{id}"))] {
            draft.mark(as_)?;
            assert_eq!((draft.id(), draft.name()), (id.clone(), name));
            assert!(has(&scope, &id) && !has(&scope, "another"));
        }
        draft.mark(Kept::Cleared)?;
        draft.mark(Kept::Unsent)?;
        assert!(draft.id() != id && draft.id().len() == 16);
        Ok(())
    }

    #[test]
    fn a_draft_says_what_became_of_it() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let scope = dir.path().join("checkout");
        let mut input = Composer::default();
        for (words, as_) in [("first", Kept::Cleared), ("second", Kept::Cleared), ("sent", Kept::Sent)] {
            let mut draft = None;
            input.set(words);
            checkpoint(&mut draft, &scope, &input)?;
            draft.as_mut().unwrap().mark(as_)?;
            assert!(available(&scope)?.iter().all(|p| kind(p) != as_ || as_ == Kept::Cleared), "still held here");
        }
        let kept: Vec<_> = available(&scope)?.iter().map(|p| (kind(p), read(&scope, p).unwrap().1.text)).collect();
        assert!(kept.len() == 2 && kept.contains(&(Kept::Cleared, "second".into())) && kept.contains(&(Kept::Sent, "sent".into())), "{kept:?}");
        Ok(())
    }

    #[test]
    fn recovery_keeps_legacy_and_concurrent_drafts_separate() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let scope = dir.path().join("checkout");
        fs::write(&scope, r#"["old version",["image.png"]]"#)?;
        let (legacy, old) = read(&scope, &scope)?;
        assert_eq!(old.images, ["image.png"]);
        let mut alpha = None;
        let mut beta = None;
        let mut input = Composer::default();
        input.set("alpha");
        checkpoint(&mut alpha, &scope, &input)?;
        input.set("beta");
        checkpoint(&mut beta, &scope, &input)?;
        assert!(available(&scope)?.is_empty());
        checkpoint(&mut beta, &scope, &Composer::default())?;
        let inherited = alpha.as_ref().unwrap().file.try_clone()?;
        drop(alpha);
        let paths = available(&scope)?;
        assert_eq!(paths.len(), 1);
        drop(inherited);
        let (held, saved) = read(&scope, &paths[0])?;
        assert_eq!(saved.text, "alpha");
        assert!(read(&scope, &paths[0]).is_err());
        drop((legacy, held));
        assert_eq!(available(&scope)?.len(), 2);
        Ok(())
    }
}
