//! Pictures and files a person adds to a message in the browser. Their bytes come up once, lie in a folder of mallee's that
//! only this person can look into, and never go out again: a message names their path, and the agent reads them there.
use super::refused;
use crate::local_http as http;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// With one message.
pub(super) const MOST: usize = 10;
pub(crate) const BIG: u64 = 20 << 20;
/// How long all of one may take to come: through `ssh -L` it is slow.
pub(super) const SLOW: Duration = Duration::from_secs(180);
/// Of a browser's six connections three can be windows' streams, and one has to be free for a Stop.
const AT_ONCE: usize = 2;
/// All that is kept, and what stays free on the disk: agents and git lose work on a full one.
const ALL: u64 = 1 << 30;
const FREE: u64 = 2 << 30;
const PIXELS: u64 = 50_000_000;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How long one that was sent is kept: the agent can look again, and a conversation go on later.
const SENT: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const PART: &str = ".part-";

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Added {
    pub id: String,
    /// as the person sees it and the agent reads it
    pub name: String,
    pub size: u64,
    /// of a picture, by its first bytes
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

impl Added {
    /// Its name in the folder. One that only calls itself a picture gets no picture's ending: it would be given to the agent as one.
    fn file(&self) -> String {
        let ending = match self.kind.as_deref() {
            Some("image/png") => "png".into(),
            Some("image/jpeg") => "jpg".into(),
            Some("image/gif") => "gif".into(),
            Some("image/webp") => "webp".into(),
            _ => ending(&self.name).filter(|e| !["png", "jpg", "jpeg", "gif", "webp"].contains(&&**e)).unwrap_or_default(),
        };
        if ending.is_empty() { self.id.clone() } else { format!("{}.{ending}", self.id) }
    }
}

fn ending(name: &str) -> Option<String> {
    let ending = name.rsplit_once('.')?.1.to_ascii_lowercase();
    ((1..=8).contains(&ending.len()) && ending.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(ending)
}

/// The page's name for it, with nothing in it that could be more than a name where it stands in a message.
fn plain(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_alphanumeric() || " ._-()".contains(c) { c } else { '_' }).collect();
    let name = name.trim();
    if name.chars().all(|c| " ._-()".contains(c)) { return "file".into(); }
    if name.chars().count() <= 80 { return name.into(); }
    let end = ending(name).map(|e| format!(".{e}")).unwrap_or_default();
    name.chars().take(80 - end.len()).collect::<String>() + &end
}

fn is_id(id: &str) -> bool { id.len() == 12 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) }

pub(crate) fn story_picture(id: &str, name: &str) -> Option<crate::api::story::Picture> {
    let path = picture_path(&crate::config_file("web-files"), id)?;
    let (width, height) = image::image_dimensions(&path).ok()?;
    Some(crate::api::story::Picture { id: id.into(), name: name.into(), width, height, bytes: path.metadata().ok()?.len() })
}

fn picture_path(dir: &Path, id: &str) -> Option<PathBuf> {
    if !is_id(id) { return None; }
    ["png", "jpg", "gif", "webp"].iter().map(|e| dir.join(format!("{id}.{e}"))).find(|p| p.is_file())
}

pub(super) struct Files {
    pub dir: PathBuf,
    /// how many are on their way, and how long they are together
    going: Mutex<(usize, u64)>,
}

struct Going<'a>(&'a Files, u64);
impl Drop for Going<'_> {
    fn drop(&mut self) {
        let mut going = self.0.going.lock().unwrap();
        *going = (going.0 - 1, going.1 - self.1);
    }
}

impl Files {
    pub fn new(dir: PathBuf) -> Self { Self { dir, going: Mutex::default() } }

    fn path(&self, file: &Added) -> PathBuf { self.dir.join(file.file()) }

    pub fn has(&self, file: &Added) -> bool { is_id(&file.id) && self.path(file).is_file() }

    pub fn remove(&self, file: &Added) { if is_id(&file.id) { let _ = std::fs::remove_file(self.path(file)); } }

    /// A picture that was added, for the page to show small again. By its first bytes: nothing else goes out.
    pub fn shown(&self, id: &str) -> Option<(&'static str, Vec<u8>)> {
        let path = picture_path(&self.dir, id)?;
        let (kind, _) = picture(&path).ok()??;
        std::fs::read(path).ok().map(|bytes| (kind, bytes))
    }

    /// It goes with a message now: from here on its days count.
    pub fn sent(&self, file: &Added) { let _ = std::fs::File::open(self.path(file)).and_then(|f| f.set_modified(SystemTime::now())); }

    /// Room for one of this length, held until it is there.
    fn room(&self, len: u64) -> Result<Going<'_>, Value> {
        let failed = |e: std::io::Error| refused(&format!("The file could not be kept: {e}"), "failed");
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(&self.dir).and_then(|()| std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o700))).map_err(failed)?;
        let mut going = self.going.lock().unwrap();
        if going.0 >= AT_ONCE { return Err(refused("Two files are on their way already.", "busy")); }
        let kept: u64 = std::fs::read_dir(&self.dir).map_err(failed)?.flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum();
        if kept + going.1 + len > ALL { return Err(refused("Mallee keeps 1 GB of added files already.", "full")); }
        let disk = rustix::fs::statvfs(&self.dir).map_err(|e| failed(e.into()))?;
        if disk.f_bavail.saturating_mul(disk.f_frsize) < FREE + going.1 + len { return Err(refused("This computer's disk is almost full.", "full")); }
        *going = (going.0 + 1, going.1 + len);
        Ok(Going(self, len))
    }

    /// Takes one in. `body` writes all of it, or fails: then nothing of it stays.
    pub fn receive(&self, name: &str, len: u64, body: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>) -> Result<Added, Value> {
        let _going = self.room(len)?;
        let failed = |e: std::io::Error| refused(&format!("The file didn't arrive whole, and wasn't kept: {e}"), "failed");
        // (for this person alone, and gone with this function if it isn't kept)
        let mut part = tempfile::Builder::new().prefix(PART).tempfile_in(&self.dir).map_err(failed)?;
        body(part.as_file_mut()).map_err(failed)?;
        let mut file = Added { name: plain(name), size: len, ..Default::default() };
        if let Some((kind, format)) = picture(part.path()).map_err(failed)? {
            // (its head alone is read, never the picture)
            let size = std::fs::File::open(part.path()).ok().and_then(|f| image::ImageReader::with_format(BufReader::new(f), format).into_dimensions().ok());
            let Some((width, height)) = size else { return Err(refused("This picture can't be read.", "unsupported")) };
            if u64::from(width) * u64::from(height) > PIXELS { return Err(refused(&format!("This picture is too large: {width} × {height}."), "unsupported")); }
            (file.kind, file.width, file.height) = (Some(kind.into()), Some(width), Some(height));
        }
        file.id = http::key().map_err(|e| refused(&e, "failed"))?[..12].into();
        part.persist_noclobber(self.path(&file)).map_err(|e| failed(e.error))?;
        Ok(file)
    }

    /// The words with their files, as the agent gets them. A picture's path is taken out of it again and pasted by itself
    /// (`mallee_mux::tmux::paste_images`), from the browser too where the agent is claude or codex, and the agent writes a
    /// sign of its own for it: so the id stands beside the name, by which `apart` knows it.
    pub fn typed(&self, text: &str, files: &[Added]) -> String {
        if files.is_empty() { return text.into(); }
        let lines: Vec<String> = files.iter().map(|f| format!("{} ({}): {}", f.name, f.id, crate::compose::as_word(&self.path(f).to_string_lossy(), false))).collect();
        let lines = lines.join("\n");
        if text.trim().is_empty() { lines } else { format!("{}\n\n{lines}", text.trim_end()) }
    }

    /// Lets go of what no words name any more: a day after it came, and what was sent (`had`) after its 30. `lost`: some words
    /// couldn't be read once, so nobody knows what they named.
    pub fn clean(&self, named: &HashSet<String>, had: &HashSet<String>, lost: bool) {
        for file in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let id = name.split('.').next().unwrap_or("");
            if !is_id(id) || named.contains(id) { continue; }
            let old = file.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok());
            if old.is_some_and(|old| old > if lost || had.contains(id) { SENT } else { DAY }) { let _ = std::fs::remove_file(file.path()); }
        }
    }

    /// What was half there as mallee web ended. Before any other is taken.
    pub fn parts(&self) {
        for file in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if file.file_name().to_string_lossy().starts_with(PART) { let _ = std::fs::remove_file(file.path()); }
        }
    }
}

/// Whether it is a picture an agent can be given, by its first bytes.
fn picture(file: &Path) -> std::io::Result<Option<(&'static str, image::ImageFormat)>> {
    let mut start = vec![];
    std::fs::File::open(file)?.take(32).read_to_end(&mut start)?;
    use image::ImageFormat::*;
    Ok(match image::guess_format(&start) {
        Ok(Png) => Some(("image/png", Png)),
        Ok(Jpeg) => Some(("image/jpeg", Jpeg)),
        Ok(Gif) => Some(("image/gif", Gif)),
        Ok(WebP) => Some(("image/webp", WebP)),
        _ => None,
    })
}

/// A line of `typed`, as it stands in a turn: its path can be gone, or be the agent's own sign.
fn of_line(line: &str) -> Option<Value> {
    line.match_indices("):").find_map(|(at, _)| {
        let id = line.get(at.checked_sub(12)?..at).filter(|id| is_id(id))?;
        let mut name = line[..at - 12].strip_suffix(" (")?.trim_start();
        // (with no words, claude's signs for the pictures stand on the first file's line)
        while let Some((_, after)) = name.strip_prefix("[Image #").and_then(|r| r.split_once(']')) { name = after.trim_start(); }
        let rest = line[at + 2..].trim().trim_matches('\'');
        let ours = rest.is_empty() || rest.starts_with("[Image") || Path::new(rest).file_name().is_some_and(|f| f.to_string_lossy().split('.').next() == Some(id));
        (ours && !name.is_empty()).then(|| json!({"id": id, "name": name}))
    })
}

/// What a person wrote, and what they added, of the words an agent has. None: nothing was added.
pub(crate) fn apart(text: &str) -> Option<(String, Vec<Value>)> {
    let (mut said, mut files) = (Vec::new(), Vec::new());
    for line in text.lines() {
        let Some(file) = of_line(line) else { said.push(line); continue };
        while said.last().is_some_and(|l| l.trim().is_empty()) { said.pop(); }
        files.push(file);
    }
    if files.is_empty() { return None; }
    let said = said.join("\n");
    let mut said = said.trim();
    // (the signs for its pictures come first, as they were pasted first)
    while let Some((n, rest)) = said.strip_prefix("[Image #").and_then(|s| s.split_once(']')) {
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) { break; }
        said = rest.trim_start();
    }
    Some((said.into(), files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    fn png() -> Vec<u8> {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(4, 3).write_to(&mut png, image::ImageFormat::Png).unwrap();
        png.into_inner()
    }

    fn put(files: &Files, name: &str, bytes: &[u8]) -> Result<Added, Value> { files.receive(name, bytes.len() as u64, |f| f.write_all(bytes)) }

    fn names(files: &Files) -> Vec<String> { std::fs::read_dir(&files.dir).unwrap().flatten().map(|f| f.file_name().into_string().unwrap()).collect() }

    #[test]
    fn claudes_sign_is_no_part_of_a_files_name() {
        let (said, files) = super::apart("[Image #2] [Image #3] shot.png (0123456789ab):").unwrap();
        assert_eq!((said.as_str(), &files[0]["name"]), ("", &serde_json::json!("shot.png")));
    }

    #[test]
    fn what_a_file_is_and_what_it_is_called_is_not_up_to_the_page() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::new(dir.path().join("web-files"));
        let mug = put(&files, "mug.txt", &png()).unwrap();
        assert_eq!((mug.kind.as_deref(), mug.width, mug.height, mug.file()), (Some("image/png"), Some(4), Some(3), format!("{}.png", mug.id)));
        assert_eq!(files.dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(files.path(&mug).metadata().unwrap().permissions().mode() & 0o777, 0o600);
        // words that call themselves a picture, a drawing that can hold a script, a program
        for (name, ending) in [("words.png", ""), ("shelf.SVG", ".svg"), ("run.sh", ".sh"), ("texts.csv", ".csv"), ("no-ending", ""), ("odd.a/b", ""), (".env", ".env")] {
            let file = put(&files, name, b"<svg onload='x'/>").unwrap();
            assert_eq!((file.kind.as_ref(), file.file()), (None, format!("{}{ending}", file.id)), "{name}");
        }
        for (name, shown) in [("a\nb.txt", "a_b.txt"), ("../../x'\"`$(y).md", ".._.._x____(y).md"), ("/clear", "_clear"), ("\u{202e}gpj.exe", "_gpj.exe"), ("..", "file"), ("", "file"), ("Größe 2.pdf", "Größe 2.pdf")] {
            assert_eq!(plain(name), shown);
        }
        let long = plain(&format!("{}.pdf", "a".repeat(300)));
        assert!(long.chars().count() == 80 && long.ends_with("a.pdf"));
        // the start of a picture and no more
        let before = names(&files).len();
        assert_eq!(put(&files, "half.png", &png()[..20]).unwrap_err()["code"], "unsupported");
        assert_eq!(files.receive("cut.pdf", 9, |f| { f.write_all(b"half")?; Err(std::io::ErrorKind::UnexpectedEof.into()) }).unwrap_err()["code"], "failed");
        assert_eq!(names(&files).len(), before, "nothing of them stays");
        assert!(!files.has(&Added { id: "../../etc/pa".into(), ..Default::default() }));
    }

    #[test]
    fn two_come_at_once_and_a_third_waits_for_its_turn() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::new(dir.path().join("web-files"));
        let (one, _two) = (files.room(5).unwrap(), files.room(5).unwrap());
        assert_eq!(files.room(5).err().unwrap()["code"], "busy");
        drop(one);
        assert_eq!(files.room(ALL).err().unwrap()["code"], "full");
        assert!(files.room(5).is_ok());
    }

    #[test]
    fn a_turn_says_its_files_whatever_the_agent_made_of_their_paths() {
        let files = Files::new("/a home/web-files".into());
        let mug = Added { id: "3f0c9a41b27e".into(), name: "mug (2).png".into(), kind: Some("image/png".into()), ..Default::default() };
        let texts = Added { id: "0123456789ab".into(), name: "texts.csv".into(), ..Default::default() };
        let told = vec![json!({"id": "3f0c9a41b27e", "name": "mug (2).png"}), json!({"id": "0123456789ab", "name": "texts.csv"})];
        let typed = files.typed("Like this:\n\none (two): three\n", &[mug.clone(), texts.clone()]);
        assert_eq!(typed, "Like this:\n\none (two): three\n\nmug (2).png (3f0c9a41b27e): '/a home/web-files/3f0c9a41b27e.png'\ntexts.csv (0123456789ab): '/a home/web-files/0123456789ab.csv'");
        assert_eq!(apart(&typed), Some(("Like this:\n\none (two): three".into(), told.clone())));
        // the picture went first and by itself
        assert_eq!(apart("[Image #1] [Image #2]Like this\n\nmug (2).png (3f0c9a41b27e):\ntexts.csv (0123456789ab): /b/0123456789ab.csv"), Some(("Like this".into(), told.clone())));
        assert_eq!(apart(&files.typed("", &[mug.clone()])), Some((String::new(), told[..1].to_vec())));
        // two messages in one turn
        assert_eq!(apart(&format!("{}\n\nAnd this", files.typed("Like this", &[mug]))), Some(("Like this\n\nAnd this".into(), told[..1].to_vec())));
        for words in ["Like this", "see (0123456789ab): the commit", "[Image #1] Like this", "(0123456789ab):", "é (é23456789ab):"] { assert_eq!(apart(words), None, "{words}"); }
        assert_eq!(files.typed("Like this\n", &[]), "Like this\n");
    }

    #[test]
    fn what_no_words_name_goes_after_its_time_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::new(dir.path().join("web-files"));
        let [waits, sent, over, fresh] = ["waits", "sent", "over", "fresh"].map(|name| put(&files, name, b"x").unwrap());
        let ages = |file: &Added, days: u32| std::fs::File::open(files.path(file)).unwrap().set_modified(SystemTime::now() - DAY * days - Duration::from_secs(60)).unwrap();
        for file in [&waits, &sent, &over] { ages(file, 1); }
        std::fs::write(files.dir.join("not-ours"), "").unwrap();
        ages(&waits, 90);
        let set = |file: &Added| HashSet::from([file.id.clone()]);
        files.clean(&set(&waits), &set(&sent), true);
        assert!(files.has(&over), "nobody knows whether words named it");
        files.clean(&set(&waits), &set(&sent), false);
        assert_eq!([&waits, &sent, &over, &fresh].map(|f| files.has(f)), [true, true, false, true]);
        ages(&sent, 30);
        files.clean(&set(&waits), &set(&sent), false);
        assert!(!files.has(&sent) && files.has(&waits) && files.dir.join("not-ours").exists());
        // sent again its days begin anew
        ages(&fresh, 30);
        files.sent(&fresh);
        files.clean(&HashSet::new(), &set(&fresh), false);
        assert!(files.has(&fresh));
        std::fs::write(files.dir.join(".part-x"), "").unwrap();
        files.parts();
        assert!(!files.dir.join(".part-x").exists() && files.has(&fresh));
    }
}
