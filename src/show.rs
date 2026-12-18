//! `mallee show`: an agent moves what the person sees in the review beside it: a finding,
//! a file at a line, a review, a stop of the reading path. The agent's terminal is named in a file
//! under ~/.cache/mallee/show, the mallee watching that terminal takes it up within a second.

use std::path::PathBuf;

/// What an agent asks the review to show.
#[derive(Debug, PartialEq, Clone)]
pub enum Show {
    /// a finding by its id (t3), or the nth open one (1 for the first)
    Finding(String),
    File(String, usize),
    /// a review by its slug (range_master..HEAD, worktree)
    Review(String),
    /// a stop of the reading path, from 1
    Stop(usize),
    /// the reading path's stops, as a list
    Path,
    /// a picture (a graph the agent drew), and what it is of
    Picture(String, String),
    /// a checklist the agent judged the change by (a file of lines `✓ question | why | where`), and its title
    Checklist(String, String),
}

/// A question a good review asks of a change, as the agent judged it.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// ✓ it holds, ! worth a look, ✗ it does not
    pub mark: char,
    pub what: String,
    pub why: String,
    /// where it says so: a finding (t1) or a file's line (src/a.rs:12), or nothing
    pub at: String,
}

/// A checklist's lines: `✓ Does what it says | finds across agents | src/main.rs:612`; pass, warn and
/// fail are taken for ✓ ! ✗, lines without one of them left out.
pub fn checks(text: &str) -> Vec<Check> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim().trim_start_matches(['-', '*']).trim();
            let (mark, rest) = match l.chars().next()? {
                c @ ('✓' | '!' | '✗') => (c, &l[c.len_utf8()..]),
                _ => {
                    let (w, rest) = l.split_once(' ')?;
                    (match w.to_lowercase().as_str() { "pass" | "ok" => '✓', "warn" => '!', "fail" => '✗', _ => return None }, rest)
                }
            };
            let mut parts = rest.split('|').map(|p| p.trim().to_string());
            Some(Check { mark, what: parts.next().unwrap_or_default(), why: parts.next().unwrap_or_default(), at: parts.next().unwrap_or_default() })
        })
        .filter(|c| !c.what.is_empty())
        .collect()
}

pub const USAGE: &str = "mallee show t3 | 1 | file src/a.rs:120 | review master..HEAD | stop 2 | path | graph calls.mmd [title] | picture a.png [title] | checklist checks.txt [title]  [--why \"<one line>\"]";

/// The words after `mallee show`: what to show, and why (said under it), or how to say it.
pub fn parse(args: &[String]) -> Result<(Show, String), String> {
    let mut words: Vec<&str> = vec![];
    let mut why = String::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--why" {
            why = it.next().cloned().unwrap_or_default();
        } else {
            words.push(a);
        }
    }
    let at = |w: Option<&&str>| w.map(|s| s.to_string()).ok_or(USAGE.to_string());
    let show = match words.first().copied() {
        Some("finding" | "comment") => Show::Finding(words.get(1).map_or("1".to_string(), |s| s.to_string())),
        Some("file") => file(&at(words.get(1))?),
        Some("review") => {
            let r = at(words.get(1))?;
            Show::Review(if r == "worktree" || r.starts_with("range_") || r.starts_with("pr_") { r } else { format!("range_{}", r.replace('~', "-")) })
        }
        Some("stop") => Show::Stop(at(words.get(1))?.parse().map_err(|_| USAGE.to_string())?),
        Some("path" | "tour") => Show::Path,
        Some("checklist") => Show::Checklist(at(words.get(1))?, words.get(2).map_or("checklist".to_string(), |s| s.to_string())),
        Some("picture" | "graph") => Show::Picture(at(words.get(1))?, words.get(2).map_or("graph".to_string(), |s| s.to_string())),
        Some(w) if w.strip_prefix('t').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) || w.parse::<usize>().is_ok() => Show::Finding(w.to_string()),
        Some(w) if w.contains('/') || w.contains('.') => file(w),
        _ => return Err(USAGE.into()),
    };
    Ok((show, why))
}

fn file(w: &str) -> Show {
    let mut parts = w.split(':');
    let path = parts.next().unwrap_or("").to_string();
    Show::File(path, parts.next().and_then(|n| n.parse().ok()).unwrap_or(1))
}

/// `mallee show …`, run by an agent mallee started: its ask left for its mallee.
pub fn run(args: &[String]) -> Result<(), String> {
    let (show, _) = parse(args)?;
    let mut args = args.to_vec();
    // a graph: drawn here (mermaid, dark), the picture of it shown
    if let (Show::Picture(src, _), Some("graph")) = (&show, args.first().map(String::as_str)) {
        let png = graph(src)?;
        args[0] = "picture".into();
        args[1] = png;
    }
    // a checklist: read where mallee will look for it, whatever folder its agent is in
    if let Show::Checklist(file, _) = &show {
        let whole = std::fs::canonicalize(file).map_err(|e| format!("mallee show checklist {file}: {e}"))?;
        if checks(&std::fs::read_to_string(&whole).unwrap_or_default()).is_empty() {
            return Err("mallee show checklist: no lines like `✓ Does what it says | why | src/a.rs:12` (✓ ! ✗)".into());
        }
        args[1] = whole.to_string_lossy().into_owned();
    }
    let pane = crate::mux::here();
    if pane.is_empty() {
        return Err("mallee show: run it from an agent mallee started; the person's mallee shows it beside you".into());
    }
    let f = crate::terminal_link::show_file(&pane).ok_or("mallee show: cannot find this terminal's server")?;
    std::fs::create_dir_all(f.parent().unwrap_or(&f)).map_err(|e| e.to_string())?;
    std::fs::write(&f, args.join("\n")).map_err(|e| format!("mallee show: {e}"))?;
    println!("shown beside you in a second (mallee's review)");
    Ok(())
}

/// A mermaid graph drawn as a picture mallee can show (mmdc, dark): where the picture is.
fn graph(src: &str) -> Result<String, String> {
    let dir = PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache/mallee/graphs");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = std::path::Path::new(src).file_stem().map_or("graph".into(), |s| s.to_string_lossy().into_owned());
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let png = dir.join(format!("{stem}-{secs}.png"));
    let out = std::process::Command::new("mmdc")
        .args(["-i", src, "-o"])
        .arg(&png)
        .args(["-t", "dark", "-b", "#1e1e1e", "-s", "2"])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("mallee show graph: mmdc (mermaid's command line, npm i -g @mermaid-js/mermaid-cli): {e}"))?;
    if !out.status.success() {
        return Err(format!("mallee show graph: mmdc could not draw {src}: {}", String::from_utf8_lossy(&out.stderr).lines().find(|l| !l.trim().is_empty()).unwrap_or("")));
    }
    Ok(png.to_string_lossy().into_owned())
}

/// What the agent in `pane` asked to be shown, taken (so it is shown once).
pub fn take(pane: &str) -> Option<(Show, String)> {
    let f = crate::terminal_link::show_file(pane)?;
    let said = std::fs::read_to_string(&f).ok()?;
    let _ = std::fs::remove_file(&f);
    let args: Vec<String> = said.lines().map(String::from).collect();
    parse(&args).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(s: &[&str]) -> Show {
        parse(&s.iter().map(|x| x.to_string()).collect::<Vec<_>>()).unwrap().0
    }

    #[test]
    fn what_an_agent_asks_to_show() {
        assert_eq!(p(&["t3"]), Show::Finding("t3".into()));
        assert_eq!(p(&["1"]), Show::Finding("1".into()));
        assert_eq!(p(&["finding"]), Show::Finding("1".into()));
        assert_eq!(p(&["file", "src/view.rs:120"]), Show::File("src/view.rs".into(), 120));
        assert_eq!(p(&["src/view.rs"]), Show::File("src/view.rs".into(), 1));
        assert_eq!(p(&["review", "master..HEAD"]), Show::Review("range_master..HEAD".into()));
        assert_eq!(p(&["review", "HEAD~3..HEAD"]), Show::Review("range_HEAD-3..HEAD".into()));
        assert_eq!(p(&["stop", "2"]), Show::Stop(2));
        assert_eq!(p(&["path"]), Show::Path);
        assert_eq!(p(&["graph", "calls.mmd", "the picker's calls"]), Show::Picture("calls.mmd".into(), "the picker's calls".into()));
        let args: Vec<String> = ["t1", "--why", "it has no test"].iter().map(|s| s.to_string()).collect();
        assert_eq!(parse(&args).unwrap().1, "it has no test");
        assert!(parse(&["nonsense".to_string()]).is_err());
        assert_eq!(p(&["checklist", "c.txt", "senior review"]), Show::Checklist("c.txt".into(), "senior review".into()));
    }

    #[test]
    fn a_checklist_is_read_from_its_lines() {
        let c = checks("# checks\n✓ Does what it says | finds across agents | src/main.rs:612\n- ! Tested where it can break | ⏎ has none | t1\nfail Safe\nnot a check\n");
        assert_eq!(c.len(), 3);
        assert_eq!((c[0].mark, c[0].what.as_str(), c[0].at.as_str()), ('✓', "Does what it says", "src/main.rs:612"));
        assert_eq!((c[1].mark, c[1].why.as_str(), c[1].at.as_str()), ('!', "⏎ has none", "t1"));
        assert_eq!((c[2].mark, c[2].what.as_str(), c[2].at.as_str()), ('✗', "Safe", ""));
    }
}
