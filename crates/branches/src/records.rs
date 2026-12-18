//! mallee's records of a repository's worktrees: `<git common dir>/mallee/worktrees.json`, an array of
//! `{path, name, …}` sorted by path, written whole under `worktrees.lock` (mallee's store package).
//! What this crate does not use (starred, seen, env) is kept as it was read.

use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::path::{Path, PathBuf};

/// A worktree mallee keeps: its path is who it is, its name how a person (and a hostname) calls it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Record {
    pub path: PathBuf,
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starred: bool,
    /// when it was last switched to, as mallee writes it (RFC 3339)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<String>,
    /// where its environment runs (mallee env), kept as mallee wrote it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<serde_json::Value>,
}

impl Record {
    pub fn new(path: PathBuf, name: &str) -> Record {
        Record { path, name: name.to_string(), starred: false, seen: None, env: None }
    }

    /// model.Record.Validate.
    fn validate(&self) -> Result<(), String> {
        if self.path.as_os_str().is_empty() {
            return Err("a record with no path is not a record: the path is the identity".into());
        }
        if !self.path.is_absolute() {
            return Err(format!("path {:?} is not absolute", self.path));
        }
        if self.name.is_empty() {
            return Err(format!("{} has no name", self.path.display()));
        }
        if self.name.contains(['/', ' ', '\t']) {
            return Err(format!("name {:?} must be one word: it becomes a hostname", self.name));
        }
        Ok(())
    }
}

/// model.CheckName: a name chosen for a worktree.
pub fn check_name(name: &str) -> Result<(), String> {
    if name.contains(['/', ' ', '\t']) {
        return Err(format!("name {name:?} must be one word: it becomes a hostname"));
    }
    if name.contains(['.', ':']) {
        return Err(format!("name {name:?} cannot hold . or : — it names a tmux session, and tmux rewrites both"));
    }
    Ok(())
}

/// The records in `dir` (`<common>/mallee`); none when there is no file.
pub fn load(dir: &Path) -> Result<Vec<Record>, String> {
    let path = dir.join("worktrees.json");
    let data = match crate::at::read(&path) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    // Go writes a nil slice as null
    let records: Option<Vec<Record>> = serde_json::from_slice(&data).map_err(|e| format!("read {}: {e}", path.display()))?;
    let records = records.unwrap_or_default();
    for (i, r) in records.iter().enumerate() {
        r.validate().map_err(|e| format!("{}: record {i}: {e}", path.display()))?;
    }
    Ok(records)
}

/// Changes the records under mallee's lock, and writes them as mallee does: checked, sorted by path,
/// indented by two, through a file renamed into place.
pub fn update(dir: &Path, change: impl FnOnce(&mut Vec<Record>) -> Result<(), String>) -> Result<(), String> {
    let lock = locked(&dir.join("worktrees.lock"))?;
    let mut records = load(dir)?;
    change(&mut records)?;
    let mut paths = std::collections::HashSet::new();
    let mut names = std::collections::HashMap::new();
    for r in &records {
        r.validate()?;
        if !paths.insert(&r.path) {
            return Err(format!("two records for {}", r.path.display()));
        }
        if let Some(held) = names.insert(&r.name, &r.path) {
            return Err(format!("{:?} names both {} and {}, and a name becomes a hostname", r.name, held.display(), r.path.display()));
        }
    }
    records.sort_by(|a, b| a.path.cmp(&b.path));
    write(&dir.join("worktrees.json"), &records)?;
    drop(lock);
    Ok(())
}

/// Puts a record, in place of the one with its path.
pub fn put(dir: &Path, record: Record) -> Result<(), String> {
    update(dir, |rs| {
        match rs.iter_mut().find(|r| r.path == record.path) {
            Some(r) => *r = record,
            None => rs.push(record),
        }
        Ok(())
    })
}

/// Forgets the record of a path.
pub fn remove(dir: &Path, path: &Path) -> Result<(), String> {
    update(dir, |rs| {
        rs.retain(|r| r.path != path);
        Ok(())
    })
}

/// An exclusive lock on a file (flock), held until dropped.
pub(crate) fn locked(path: &Path) -> Result<File, String> {
    if let Some(d) = path.parent() {
        fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let f = File::options().create(true).truncate(false).read(true).write(true).open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.lock().map_err(|e| format!("lock {}: {e}", path.display()))?;
    Ok(f)
}

/// Writes JSON as Go's MarshalIndent(v, "", "  ") and a newline, through a temporary file renamed
/// into place.
// ponytail: Go escapes < > & in strings as <…; serde does not, and both read either
pub(crate) fn write(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let dir = path.parent().ok_or("no folder")?;
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut data = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    data.push(b'\n');
    let temp = dir.join(format!(".{}-{}", path.file_name().unwrap_or_default().to_string_lossy(), std::process::id()));
    fs::write(&temp, data).map_err(|e| format!("{}: {e}", temp.display()))?;
    fs::rename(&temp, path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        format!("{}: {e}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_as_mallee_writes_them_and_what_is_not_ours_kept() {
        let dir = std::env::temp_dir().join(format!("mallee-branches-records-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let go = "[\n  {\n    \"path\": \"/w/app.b\",\n    \"name\": \"b\",\n    \"starred\": true,\n    \"seen\": \"2026-12-01T10:00:00.123456+01:00\",\n    \"env\": {\n      \"placement\": {\n        \"runtime\": \"box\",\n        \"staging\": \"/s\"\n      }\n    }\n  }\n]\n";
        fs::write(dir.join("worktrees.json"), go).unwrap();
        put(&dir, Record::new("/w/app.a".into(), "a")).unwrap();
        let written = fs::read_to_string(dir.join("worktrees.json")).unwrap();
        assert_eq!(written, format!("[\n  {{\n    \"path\": \"/w/app.a\",\n    \"name\": \"a\"\n  }},\n{}", &go[2..]));
        assert!(put(&dir, Record::new("/w/app.c".into(), "a")).unwrap_err().contains("names both"));
        remove(&dir, Path::new("/w/app.a")).unwrap();
        assert_eq!(fs::read_to_string(dir.join("worktrees.json")).unwrap(), go);
        fs::write(dir.join("worktrees.json"), "null").unwrap();
        assert_eq!(load(&dir).unwrap(), vec![]);
        let _ = fs::remove_dir_all(&dir);
    }
}
