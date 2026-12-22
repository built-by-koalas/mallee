//! A terminal owns one draft at a time. The OS releases its lock even on a forced exit.
use crate::compose::{Attachment, Composer};
use std::{fs::{self, File}, io, os::unix::fs::MetadataExt, path::{Path, PathBuf}, sync::{Mutex, MutexGuard, PoisonError}};

pub struct Draft {
    scope: PathBuf,
    path: PathBuf,
    file: File,
}

impl Draft {
    pub fn delivered(self) -> io::Result<()> {
        fs::remove_file(&self.path)
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        // A child between fork and exec may still hold a copy of the locked file.
        let _ = self.file.unlock();
    }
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
    let current = active.as_ref().filter(|d| d.scope == scope);
    if input.text.is_empty() && input.images.is_empty() {
        if let Some(d) = current {
            fs::remove_file(&d.path)?;
            *active = None;
        }
        return Ok(());
    }
    let parent = scope.parent().expect("draft directory");
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut file, &(&input.text, &input.images))?;
    // Lock before publishing so another terminal never sees an unowned checkpoint.
    file.as_file().try_lock().map_err(io::Error::from)?;
    let (path, lock) = if let Some(d) = current {
        (d.path.clone(), file.persist(&d.path)?)
    } else {
        let id = getrandom::u64().map_err(|e| io::Error::other(e.to_string()))?;
        let path = scope.with_extension(format!("{id:016x}"));
        let lock = file.persist_noclobber(&path)?;
        (path, lock)
    };
    *active = Some(Draft { scope: scope.into(), path, file: lock });
    Ok(())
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
