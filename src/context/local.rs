//! Conditional delivery: recheck access and content, let the caller retain the original text.
use mallee_branches::Repo;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

#[derive(Serialize)]
struct Hit<'a> { path: &'a str, line: usize, text: &'a str }

pub(super) fn run(repo: &Repo, op: &str, args: &[&str]) -> Result<(), String> {
    let (since, words) = match args {
        ["--since", stamp, rest @ ..] => (Some(*stamp), rest),
        _ => (None, args),
    };
    let (needle, paths) = match (op, words) {
        ("read", [_]) => (None, words),
        ("grep", [needle, paths @ ..]) if !needle.is_empty() && (1..=16).contains(&paths.len()) => (Some(*needle), paths),
        _ => return Err(super::HELP.into()),
    };
    let tree = repo.here(Path::new("."))?;
    let folder = tree.path.to_str().ok_or("Non-UTF-8 checkout path")?;
    let listed = crate::alone::checkout_files(&tree.path)?;
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&("local-v1", folder, &tree.head, op, words, rustix::process::geteuid().as_raw())).map_err(|e| e.to_string())?);
    let mut sources = Vec::new();
    let mut remaining = 4 << 20;
    for path in paths {
        if !listed.iter().any(|p| p == path) { return Err("No readable checkout file at that path".into()); }
        let (file, _, rel) = crate::phone_review::checked_file(folder, path)?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        let mut text = String::new();
        file.take(remaining + 1).read_to_string(&mut text).map_err(|e| e.to_string())?;
        remaining = remaining.checked_sub(text.len() as u64).ok_or("At most 4 MiB of text per request")?;
        if text.contains('\0') { return Err("Only text files can be read".into()); }
        hash.update(serde_json::to_vec(&(rel, meta.dev(), meta.ino(), meta.mode(), meta.uid(), meta.gid())).map_err(|e| e.to_string())?);
        hash.update(Sha256::digest(text.as_bytes()));
        sources.push(text);
    }
    let now = super::now();
    let stamp = |at: u64| format!("{at}.{}", crate::hex(&hash.clone().chain_update(at.to_be_bytes()).finalize()));
    let age = since.filter(|_| crate::efficiency::local_reads(&repo.common.join("mallee"))).and_then(|s| {
        let at = s.split_once('.')?.0.parse().ok()?;
        (stamp(at) == s).then(|| now.checked_sub(at)).flatten()
    });
    let mut result = serde_json::json!({"source":paths,"stamp":stamp(now),"unchanged":age.is_some(),"age_seconds":age.unwrap_or(0)});
    if age.is_none() {
        if let Some(needle) = needle {
            let mut hits = vec![];
            for (path, text) in paths.iter().zip(&sources) {
                for (i, line) in text.lines().enumerate().filter(|(_, l)| l.contains(needle)) {
                    if hits.len() == 10_000 { return Err("More than 10000 matches. Narrow the search.".into()); }
                    hits.push(Hit { path, line: i + 1, text: line });
                }
            }
            result["matches"] = serde_json::to_value(hits).map_err(|e| e.to_string())?;
        } else {
            result["text"] = sources.remove(0).into();
        }
    }
    println!("{result}");
    Ok(())
}
