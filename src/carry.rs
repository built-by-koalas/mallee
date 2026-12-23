//! A thread carried to another machine (or back here): its worktree's branch, commits and work not yet
//! committed (untracked files too) go to the same branch there, and its conversation is placed where the
//! agent there keeps it, so it is taken up there where it left off. What was here stays as it was: carried,
//! not taken away.

use std::io::Write;
use std::process::Stdio;

use mallee_threads::Conversation;

use crate::remote;

/// A worktree of the project, here or on a machine, as carrying needs it.
pub struct Spot {
    /// its place: a folder here, or `<machine>:<folder>`
    pub path: String,
    pub branch: String,
    /// the repository's main checkout
    pub main: bool,
}

/// What a command in a place printed, its bytes, with `input` on its stdin; why not, when it failed.
fn run(place: &str, program: &str, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let mut c = remote::command(place, program, args);
    c.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("{program}: {e}"))?;
    if let (Some(i), Some(mut s)) = (input, child.stdin.take()) {
        // written from its own thread: a big diff would fill the pipe while its output is not yet read
        let i = i.to_vec();
        std::thread::spawn(move || {
            let _ = s.write_all(&i);
        });
    }
    let out = child.wait_with_output().map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("{program} {}: {why}", args.first().copied().unwrap_or_default()));
    }
    Ok(out.stdout)
}

/// git's address of a folder on a machine (`fedora:/home/me/shop`), or the folder here.
fn git_url(place: &str) -> Result<String, String> {
    match remote::split(place) {
        (None, dir) => Ok(dir.to_string()),
        (Some(m), dir) => {
            let at = remote::machine::target(m)?.ssh;
            Ok(format!("{at}:{dir}"))
        }
    }
}

/// The thread `c`, of the worktree at `from`, carried to `to` (a machine, or None for here): the place it
/// is had in there, and the conversation as it is kept there.
pub fn carry(spots: &[Spot], name: &str, c: &Conversation, from: &str, to: Option<&str>) -> Result<(String, Conversation), String> {
    if !can(c.agent) { return Err(format!("{} cannot be continued on another machine", c.agent)); }
    let me = spots.iter().find(|w| w.path == from).ok_or("its worktree is not known")?;
    if remote::split(from).0 == to {
        return Err("it is there already".into());
    }
    let on = |w: &&Spot| remote::split(&w.path).0 == to;
    let root = spots.iter().filter(on).find(|w| w.main).map(|w| w.path.clone()).ok_or(format!("{} has no copy of {}", to.unwrap_or(crate::places::this_host()), name))?;
    // Discovery also includes inferred paths. Check both repositories before transferring any data.
    let base = run(from, "git", &["rev-list", "--first-parent", "--max-parents=0", "HEAD"], None)?;
    let base = std::str::from_utf8(&base).map_err(|e| e.to_string())?.trim();
    run(&root, "git", &["cat-file", "-e", &format!("{base}^{{commit}}")], None)
        .map_err(|_| "No shared history. Check the destination or fetch missing history")?;
    let branch = me.branch.clone();
    if branch.is_empty() {
        return Err("its worktree is on no branch".into());
    }
    if run(from, "git", &["branch", "--show-current"], None)?.trim_ascii() != branch.as_bytes() {
        return Err("Source branch changed. Refresh and try again".into());
    }
    let existing = spots.iter().filter(on).find(|w| w.branch == branch);
    if let Some(w) = existing {
        if run(&w.path, "git", &["branch", "--show-current"], None)?.trim_ascii() != branch.as_bytes() {
            return Err("Destination branch changed. Refresh and try again".into());
        }
        if !run(&w.path, "git", &["status", "--porcelain"], None)?.is_empty() {
            return Err(format!("Save or stash changes in {} before continuing there", w.path));
        }
    }
    // Read the conversation before touching any destination refs or files.
    let text = match remote::split(from).0 {
        Some(_) => run(from, "cat", &[&c.file.to_string_lossy()], None)?,
        None => std::fs::read(&c.file).map_err(|e| format!("{}: {e}", c.file.display()))?,
    };
    let text = String::from_utf8_lossy(&text);
    let file = c.file.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let src = remote::split(from).1;
    // said more over there since: refused before a commit or a file goes
    let dst = existing.map(|w| remote::split(&w.path).1);
    match to {
        Some(_) => run(&root, "mallee", &["thread", "place", c.agent, &file, src, dst.unwrap_or_default(), "--check"], Some(text.as_bytes())).map(drop),
        None => mallee_threads::placeable(c.agent, &file, src, dst, &text),
    }.map_err(|e| {
        let there = to.unwrap_or(crate::places::this_host());
        if e.contains(mallee_threads::WENT_ON) { format!("The thread went on over there: it has turns on {there} that this one lacks. Nothing was carried") }
        // its usage, for a word it doesn't know
        else if e.contains("mallee thread place <agent>") { format!("Mallee on {there} is older and would write over what was said there: update it. Nothing was carried") }
        else { e }
    })?;
    let head = run(from, "git", &["rev-parse", "HEAD"], None)?;
    let head = std::str::from_utf8(&head).map_err(|e| e.to_string())?.trim();
    let carried = format!("refs/mallee/carried/{head}");
    match to {
        Some(_) => run(from, "git", &["push", "--quiet", &git_url(&root)?, &format!("{head}:{carried}")], None)?,
        None => run(&root, "git", &["fetch", "--quiet", &git_url(from)?, &format!("{head}:{carried}")], None)?,
    };
    // the branch's worktree there brought up to them, or made on them
    let there = match existing {
        Some(w) => {
            run(&w.path, "git", &["merge-base", "--is-ancestor", "HEAD", &carried], None)
                .and_then(|_| run(&w.path, "git", &["merge", "--ff-only", "--no-overwrite-ignore", "--quiet", &carried], None)).map_err(|_| format!("{branch} on {} has moved on from it: carry it by hand", to.unwrap_or(crate::places::this_host())))?;
            w.path.clone()
        }
        None => {
            let dest = format!("refs/heads/{branch}");
            let previous = run(&root, "git", &["for-each-ref", "--format=%(objectname)", &dest], None)?;
            let previous = std::str::from_utf8(&previous).map_err(|e| e.to_string())?.trim();
            if !previous.is_empty() {
                run(&root, "git", &["merge-base", "--is-ancestor", previous, &carried], None)
                    .map_err(|_| format!("Branch {branch} has independent commits on the destination"))?;
            }
            run(&root, "git", &["update-ref", &dest, head, previous], None)?;
            let dir = remote::split(&root).1;
            let made = String::from_utf8_lossy(&run(&root, "mallee", &["worktree", "new", dir, &branch], None)?).trim().to_string();
            if !made.starts_with('/') || made.contains(char::is_control) {
                return Err("Unexpected worktree path from destination".into());
            }
            match to {
                Some(m) => remote::place(m, &made),
                None => made,
            }
        }
    };
    // the work not committed: what changed, as a patch, and the files git does not track yet
    let diff = run(from, "git", &["diff", "--binary", "HEAD"], None)?;
    if !diff.is_empty() {
        run(&there, "git", &["apply", "--binary", "-"], Some(&diff)).map_err(|e| format!("its changes did not apply there: {e}"))?;
    }
    if !run(from, "git", &["ls-files", "--others", "--exclude-standard"], None)?.is_empty() {
        // no AppleDouble files beside them (macOS's tar adds them for extended attributes)
        let untracked = run(from, "sh", &["-c", "git ls-files -z --others --exclude-standard | COPYFILE_DISABLE=1 tar --null -T - -cf -"], None)?;
        run(&there, "tar", &["-xkf", "-"], Some(&untracked))?;
    }
    // the conversation, placed where the agent there keeps it for that worktree
    let dst = remote::split(&there).1;
    let path = match to {
        Some(_) => String::from_utf8_lossy(&run(&there, "mallee", &["thread", "place", c.agent, &file, src, dst], Some(text.as_bytes()))?).trim().to_string(),
        None => mallee_threads::placed(c.agent, &file, src, dst, &text)?.to_string_lossy().into_owned(),
    };
    Ok((there.clone(), Conversation { cwd: there, file: path.into(), ..c.clone() }))
}

/// Agents whose native transcripts can be imported on the receiving machine.
pub fn can(agent: &str) -> bool {
    matches!(agent, "claude" | "pi" | "codex")
}
