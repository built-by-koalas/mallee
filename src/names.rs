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

struct Listed { folder: String, at: Instant, files: Vec<String>, changed: HashSet<String> }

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
pub(crate) struct Names { now: Mutex<Now>, news: Condvar }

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

fn list(folder: String) -> Listed {
    let root = Path::new(&folder);
    let mut files = alone::checkout_files(root).unwrap_or_else(|_| alone::files_under(root));
    files.retain(|f| !f.chars().any(misleads));
    files.truncate(MOST);
    let changed = alone::checkout_changed(root);
    Listed { at: Instant::now(), files, changed, folder }
}

/// Whether the person's home folder is this one, or in it. Not known: as if it were.
fn holds_home(folder: &Path) -> bool {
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
}
