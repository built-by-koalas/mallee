//! The names of files that a message can have after its @, for the page. Names only: none of the files is opened, and
//! what was typed is only compared with them.
use crate::{alone, serve::Refusal, slash};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long a list is good for: typing on doesn't run git each time.
const FRESH: Duration = Duration::from_secs(5);
const WAIT: Duration = Duration::from_secs(5);
/// Of this many files at most.
const MOST: usize = 100_000;

struct Listed { folder: String, at: Instant, files: Vec<String>, open: Vec<(String, String)>, changed: HashSet<String> }

#[derive(Default)]
struct Now {
    last: Option<Arc<Listed>>,
    /// one list is made at a time, however long git takes
    // ponytail: a git that never ends leaves this window without names until it is opened again
    listing: bool,
    /// the last that was asked: whatever was asked before is of no more use
    asked: u64,
}

#[derive(Default)]
pub(crate) struct Names {
    now: Mutex<Now>,
    news: Condvar,
    #[cfg(test)]
    list_calls: std::sync::atomic::AtomicUsize,
}

impl Names {
    /// What fits `typed`, as the terminal finds it. It can take as long as `WAIT`.
    pub fn told(self: &Arc<Self>, folder: &str, typed: &str) -> Result<Value, Refusal> {
        let mine = {
            let mut now = self.now.lock().unwrap();
            now.asked += 1;
            now.asked
        };
        self.news.notify_all();
        let none = || Ok(json!({"names": []}));
        // (a walk through the whole home folder: a Mac asks the person for each part of it)
        if typed.chars().count() > 200 || typed.contains('\n') || holds_home(Path::new(folder)) { return none(); }
        let listed = self.listed(folder, mine)?;
        let names: Vec<Value> = slash::files(&format!("@{typed}"), &listed.files).into_iter().filter_map(|item| {
            let path = item.insert.strip_prefix('@')?;
            let file = path.strip_suffix(' ');
            let mut name = json!({"path": file.unwrap_or(path), "text": item.insert});
            if file.is_none() { name["folder"] = json!(true); }
            if file.is_some_and(|f| listed.changed.contains(f)) { name["changed"] = json!(true); }
            Some(name)
        }).collect();
        Ok(json!({"names": names}))
    }

    /// File paths matching `words` (lower-cased), in terminal Ctrl-K order (at most 20, exact match first), without kept-shut files.
    pub fn search(self: &Arc<Self>, folder: &str, words: &[String], exact: &str) -> Result<Vec<String>, Refusal> {
        if words.is_empty() || holds_home(Path::new(folder)) { return Ok(Vec::new()); }
        let listed = self.cached(folder)?;
        Ok(match_files(&listed.open, words, exact))
    }

    fn cached(self: &Arc<Self>, folder: &str) -> Result<Arc<Listed>, Refusal> {
        let late = Instant::now() + WAIT;
        let mut now = self.now.lock().unwrap();
        loop {
            if let Some(last) = now.last.as_ref().filter(|l| l.folder == folder && l.at.elapsed() < FRESH) { return Ok(last.clone()); }
            if !now.listing {
                now.listing = true;
                let (names, folder) = (self.clone(), folder.to_owned());
                std::thread::spawn(move || {
                    #[cfg(test)]
                    names.list_calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let listed = list(folder);
                    let mut now = names.now.lock().unwrap();
                    (now.last, now.listing) = (Some(Arc::new(listed)), false);
                    names.news.notify_all();
                });
            }
            let left = late.saturating_duration_since(Instant::now());
            if left.is_zero() { return Err(Refusal::NotSwitched("failed", "The files could not be listed in time.".into())); }
            now = self.news.wait_timeout(now, left).unwrap().0;
        }
    }

    fn listed(self: &Arc<Self>, folder: &str, mine: u64) -> Result<Arc<Listed>, Refusal> {
        let late = Instant::now() + WAIT;
        let mut now = self.now.lock().unwrap();
        loop {
            if now.asked != mine { return Err(Refusal::NotSwitched("changed", "Something else was typed since.".into())); }
            if let Some(last) = now.last.as_ref().filter(|l| l.folder == folder && l.at.elapsed() < FRESH) { return Ok(last.clone()); }
            if !now.listing {
                now.listing = true;
                let (names, folder) = (self.clone(), folder.to_owned());
                std::thread::spawn(move || {
                    #[cfg(test)]
                    names.list_calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let listed = list(folder);
                    let mut now = names.now.lock().unwrap();
                    (now.last, now.listing) = (Some(Arc::new(listed)), false);
                    names.news.notify_all();
                });
            }
            let left = late.saturating_duration_since(Instant::now());
            if left.is_zero() { return Err(Refusal::NotSwitched("failed", "The files could not be listed in time.".into())); }
            now = self.news.wait_timeout(now, left).unwrap().0;
        }
    }
}

fn match_files(open: &[(String, String)], words: &[String], exact: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(20);
    for (path, low) in open {
        if words.iter().all(|w| low.contains(w)) {
            if path == exact { out.insert(0, path.clone()); }
            else { out.push(path.clone()); }
            if out.len() == 20 { break; }
        }
    }
    out
}

fn list(folder: String) -> Listed {
    let dir = Path::new(&folder);
    let mut files = alone::checkout_files(dir).unwrap_or_else(|_| alone::files_under(dir));
    files.retain(|f| !f.chars().any(misleads));
    files.truncate(MOST);
    let root = crate::phone_review::root_of(&folder);
    let open_files = if holds_home(&root) {
        Vec::new()
    } else if root.canonicalize().ok() == dir.canonicalize().ok() {
        files.clone()
    } else {
        let mut all = alone::checkout_files(&root).unwrap_or_else(|_| alone::files_under(&root));
        all.retain(|f| !f.chars().any(misleads));
        all.truncate(MOST);
        all
    };
    let open = open_files.iter().filter(|f| !crate::shut::shut(f)).map(|f| (f.clone(), f.to_lowercase())).collect();
    let changed = alone::checkout_changed(dir);
    Listed { at: Instant::now(), files, open, changed, folder }
}

/// Whether the person's home folder is this one, or in it. Not known: as if it were.
pub(crate) fn holds_home(folder: &Path) -> bool {
    let (Some(home), Ok(folder)) = (std::env::var_os("HOME"), folder.canonicalize()) else { return true };
    Path::new(&home).canonicalize().is_ok_and(|home| home.starts_with(folder))
}

/// A sign that can't be seen or typed, turns the direction of writing, or stands for bytes that are none.
pub(crate) fn misleads(c: char) -> bool {
    c.is_control() || matches!(c, '\u{fffd}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(told: &Value) -> Vec<&str> { told["names"].as_array().unwrap().iter().map(|n| n["path"].as_str().unwrap()).collect() }

    #[test]
    fn names_are_those_git_lists_in_the_folder_and_what_is_typed_is_only_compared() {
        let dir = tempfile::tempdir().unwrap();
        let shop = dir.path().join("shop");
        std::fs::create_dir_all(shop.join("src/old")).unwrap();
        for (f, text) in [("../card.txt", ""), ("src/cart.ts", "1"), ("src/my card.css", "1"), ("src/old/cart.ts", "1"), (".env", "KEY=1"), ("dist.js", ""), (".gitignore", "dist.js\n"), ("src/car\u{202e}t.ts", "")] {
            std::fs::write(shop.join(f), text).unwrap();
        }
        std::os::unix::fs::symlink(dir.path(), shop.join("cards")).unwrap();
        let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&shop).args(["-c", "user.name=a", "-c", "user.email=a@example.com"]).args(args).output().unwrap().status.success(), "{args:?}");
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["commit", "-qm", "One"]);
        std::fs::write(shop.join("src/cart.ts"), "2").unwrap();
        let names = Arc::new(Names::default());
        let told = |typed: &str| names.told(shop.to_str().unwrap(), typed).unwrap_or_else(|_| panic!("{typed}"));
        // (a link by its name, and nothing of what it leads to)
        assert_eq!(paths(&told("car")), ["cards"]);
        assert_eq!(told("src/car")["names"], json!([{"path": "src/cart.ts", "text": "@src/cart.ts ", "changed": true}]));
        assert_eq!(told("my")["names"], json!([{"path": "src/my card.css", "text": "@src/my card.css "}]));
        assert_eq!(told("src/o")["names"], json!([{"path": "src/old/", "text": "@src/old/", "folder": true}]));
        assert_eq!(paths(&told(".env")), [".env"]);
        for typed in ["../", "../card", "cards/", "dist", ".git/", "a\nb", &"a".repeat(201)] { assert!(paths(&told(typed)).is_empty(), "{typed}"); }
        // a folder inside it: nothing above
        let old = names.told(shop.join("src/old").to_str().unwrap(), "").unwrap_or_else(|_| panic!());
        assert_eq!(paths(&old), ["cart.ts"]);
    }

    #[test]
    fn the_newest_wins_and_one_that_hangs_is_given_up() {
        let names = Arc::new(Names::default());
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_str().unwrap().to_owned();
        // as if git hung
        names.now.lock().unwrap().listing = true;
        let first = { let (names, folder) = (names.clone(), folder.clone()); std::thread::spawn(move || names.told(&folder, "a").unwrap_err().reply(Value::Null)) };
        let late = Instant::now() + Duration::from_secs(10);
        while names.now.lock().unwrap().asked == 0 && Instant::now() < late { std::thread::sleep(Duration::from_millis(5)); }
        assert_eq!(names.told(&folder, "ab").unwrap_err().reply(Value::Null)["code"], "failed");
        assert_eq!(first.join().unwrap()["code"], "changed");
    }

    #[test]
    fn the_home_folder_and_what_is_around_it_are_not_walked_through() {
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
        assert!(holds_home(&home) && holds_home(Path::new("/")) && holds_home(Path::new("/no/such")));
        assert!(!holds_home(tempfile::tempdir().unwrap().path()));
    }

    #[test]
    fn search_with_50000_files_reads_nothing_per_key_and_keeps_shut_files_out() {
        let open: Vec<(String, String)> = (0..50_000)
            .map(|i| format!("src/mod_{:02}/file_{i:05}.rs", i % 50))
            .chain(["src/exact.rs".into()])
            .map(|p| (p.clone(), p.to_lowercase()))
            .collect();
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_str().unwrap();
        let names = Arc::new(Names::default());
        names.now.lock().unwrap().last = Some(Arc::new(Listed {
            folder: folder.into(),
            at: Instant::now(),
            files: open.iter().map(|(p, _)| p.clone()).collect(),
            open,
            changed: HashSet::new(),
        }));
        let before = names.list_calls.load(std::sync::atomic::Ordering::Relaxed);
        let began = Instant::now();
        for (q, want_first) in [
            (vec!["file_49999".into()], "src/mod_49/file_49999.rs"),
            (vec!["exact".into()], "src/exact.rs"),
            (vec!["mod_07".into(), "file_00".into()], "src/mod_07/file_00007.rs"),
        ] {
            let hits = names.search(folder, &q, "").unwrap();
            assert!(!hits.is_empty() && hits[0] == want_first, "{q:?}: {hits:?}");
        }
        assert!(names.search(folder, &["no_such_xyz_123".into()], "").unwrap().is_empty());
        assert_eq!(names.list_calls.load(std::sync::atomic::Ordering::Relaxed), before, "must not re-list per key");
        assert!(began.elapsed() < Duration::from_secs(1));
        assert!(!crate::shut::shut("src/exact.rs") && crate::shut::shut(".env"));
    }
}
