//! tmux: a pane is known by its id (%12), which tmux never changes, where a window's number moves
//! when another closes. A pane's labels are its user options (@name).

use std::process::{Command, Stdio};

/// What mallee hands a plugin it calls. A tmux server keeps the environment of the process that
/// starts it for every pane after, so no tmux started from here is handed these.
pub const PLUGIN_CALL: [&str; 6] = ["MALLEE_PLUGIN", "MALLEE_PLUGIN_PROTOCOL", "MALLEE_PLUGIN_DATA", "MALLEE_PLUGIN_CONFIG", "MALLEE_REPO", "MALLEE_WORKTREE"];

/// What says where one mallee's own screen is, or starts. A server started from it would tell every shell after,
/// and a mallee in one of those would take itself for that one.
pub const OWN_SCREEN: [&str; 2] = ["MALLEE_UI_HOST", "MALLEE_START"];

/// The tmux server's socket when one is named ($MALLEE_MUX_TMUX_SOCKET, tmux's -S): a server of its
/// own, as a test's; else tmux's own ($TMUX_TMPDIR's default).
fn named_socket() -> Option<String> {
    std::env::var("MALLEE_MUX_TMUX_SOCKET").ok().filter(|s| !s.is_empty())
}

/// tmux, on the socket named, without what mallee hands a plugin or says of its own screen; always
/// -u: with no UTF-8 locale (launchd's, ssh's, a bare env) tmux would read and write a screen's text as ASCII, `_` for
/// each character it cannot say.
fn tmux() -> Command {
    #[cfg(any(test, feature = "test-guard"))]
    guard();
    let mut c = Command::new("tmux");
    c.arg("-u");
    if let Some(s) = named_socket() {
        c.args(["-S", &s]);
    }
    for k in PLUGIN_CALL.iter().chain(&OWN_SCREEN) {
        c.env_remove(k);
    }
    c
}

/// Whether `id` is a protocol thread's: the one place that says so.
pub fn is_wired(id: &str) -> bool {
    // six of tempfile's, no more: a session of the person's may well be called `w-checkout`
    id.strip_prefix("w-").is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn has_wired_target(args: &[&str]) -> bool {
    let head = args.split(|a| *a == "--").next().unwrap_or(args);
    head.windows(2).any(|w| matches!(w[0], "-t" | "-s") && is_wired(w[1]))
        || head.iter().any(|a| a.split("#{pane_id},").skip(1).any(|r| r.split('}').next().is_some_and(is_wired)))
}

fn reject_wired(args: &[&str]) -> Result<(), String> {
    if has_wired_target(args) {
        debug_assert!(false, "tmux called with wired id: {args:?}");
        return Err(format!("tmux cannot target wired id: {args:?}"));
    }
    Ok(())
}

/// In a test build, a tmux with no socket of the test's own is a person's, and is never started: it panics. Its own is in
/// the folder for temporary files, and not in tmux's own folder there.
#[cfg(any(test, feature = "test-guard"))]
fn guard() {
    // (inside a tmux, and with no socket named, tmux goes to the one it is in)
    let inside = named_socket().is_none().then(|| std::env::var("TMUX").ok()).flatten().filter(|t| !t.is_empty());
    let at = inside.map_or_else(socket, |t| t.split(',').next().unwrap_or_default().to_string());
    assert!(private(std::path::Path::new(&at)), "a test reached for a person's tmux ({at}): give it a socket of its own (TMUX_TMPDIR or MALLEE_MUX_TMUX_SOCKET)");
}

/// Whether a socket there is a test's own.
#[cfg(any(test, feature = "test-guard"))]
pub fn private(socket: &std::path::Path) -> bool {
    let temp = std::env::temp_dir();
    let temps = [std::fs::canonicalize(&temp).unwrap_or_else(|_| temp.clone()), temp, "/tmp".into(), "/private/tmp".into()];
    let own = |under: &std::path::Path| under.components().next().is_some_and(|first| first.as_os_str().to_string_lossy().starts_with("tmux-"));
    temps.iter().any(|t| socket.starts_with(t)) && !["/tmp", "/private/tmp"].iter().any(|t| socket.strip_prefix(t).is_ok_and(own))
}

/// Runs tmux; its output, or what it said went wrong. Asked through one control client kept for the
/// whole process where it can be (here, a server running, no line break in what is asked): a program
/// started each ask is what most of a mallee's time in tmux was, a few a second at rest.
pub fn run(args: &[&str]) -> Result<String, String> {
    reject_wired(args)?;
    if let Some(said) = through_control(args) {
        return said;
    }
    spawned(args)
}

/// Runs tmux as a program of its own.
fn spawned(args: &[&str]) -> Result<String, String> {
    let mut asked = tmux();
    // It may start the server, which stays for good in the folder it began in: one never deleted. A session told
    // no folder takes the caller's.
    if args.first() == Some(&"new-session") && args.contains(&"-c") { asked.current_dir("/"); }
    let out = crate::at::command(asked.args(args)).stdin(Stdio::null()).output().map_err(|e| format!("tmux: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Runs a listing: what tmux printed; nothing when there is nothing to list (no server, no such
/// session); what went wrong otherwise, as a prefix (ssh) failing.
fn listed(args: &[&str]) -> Result<String, String> {
    match run(args) {
        Err(e) if ["no server running", "error connecting to", "can't find session"].iter().any(|n| e.contains(n)) => Ok(String::new()),
        said => said,
    }
}

/// tmux takes about 16 KB of command (grok's rules alone can be twice that): a longer one is run from a script of the
/// person's alone, which removes itself first. On another machine no file of this one is there, and tmux says it is too long.
fn fits(line: String) -> Result<String, String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if line.len() <= 12_000 || !crate::at::At::now().prefix.is_empty() { return Ok(line); }
    let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let file = std::env::temp_dir().join(format!("mallee-start-{}-{at}-{n}.sh", std::process::id()));
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file)
        .and_then(|mut f| writeln!(f, "rm -f -- \"$0\"\nexec {line}"))
        .map_err(|e| format!("the start command couldn't be written down: {e}"))?;
    Ok(format!("exec /bin/sh {}", crate::quote(&file.to_string_lossy())))
}

/// Starts a command in a new window `name` of `session`, in `cwd`, and says which pane it is in.
/// The session is made with it when there is none.
pub fn open(session: &str, cwd: &str, name: &str, argv: &[String]) -> Result<String, String> {
    // It goes to its folder by itself before it becomes the command: a server whose own folder was deleted since
    // it began opens every pane there, whatever -c says.
    // And before that it tells its pane to stay once it ends, to say why: told from here alone, one that ended at once
    // was gone with its pane before the word came. (Without $TMUX, which a shell's start file can unset, it would be said
    // to the person's own server, of another pane.)
    let enter = ["/bin/sh", "-c", r#"[ -n "$TMUX" ] && tmux set-option -p -t "$TMUX_PANE" remain-on-exit on 2>/dev/null; cd -- "$1" 2>/dev/null || { echo "The folder $1 is gone. Nothing was started."; exit 1; }; shift; exec "$@""#, "sh", cwd];
    let line = enter.into_iter().chain(argv.iter().map(String::as_str)).map(crate::quote).collect::<Vec<_>>().join(" ");
    let line = fits(line)?;
    let has = run(&["has-session", "-t", &format!("={session}")]).is_ok();
    let id = if has {
        run(&["new-window", "-d", "-t", &format!("={session}:"), "-c", cwd, "-n", name, "-P", "-F", "#{pane_id}", &line])?
    } else {
        run(&["new-session", "-d", "-s", session, "-c", cwd, "-n", name, "-x", "200", "-y", "50", "-P", "-F", "#{pane_id}", &line])?
    };
    let id = id.trim().to_string();
    // (and from here, for a pane whose shell finds no tmux)
    let _ = run(&["set-option", "-p", "-t", &id, "remain-on-exit", "on"]);
    Ok(id)
}

/// Starts a command in a new pane to the right of `pane`, in `cwd`: which pane.
pub fn split(pane: &str, cwd: &str, argv: &[String]) -> Result<String, String> {
    let line = fits(argv.iter().map(|w| crate::quote(w)).collect::<Vec<_>>().join(" "))?;
    Ok(run(&["split-window", "-d", "-h", "-t", pane, "-c", cwd, "-P", "-F", "#{pane_id}", &line])?.trim().to_string())
}

/// Its window shown and the pane chosen in it.
pub fn focus(pane: &str) -> Result<(), String> {
    run(&["select-window", "-t", pane])?;
    run(&["select-pane", "-t", pane]).map(|_| ())
}

/// The session hidden windows wait in: one per server, none of mallee's or mallee's.
const HIDDEN: &str = "_hidden";

/// The pane's window moved into the hidden session, its program running on; where it came from kept
/// on it (@mux_home), for `show`.
pub fn hide(pane: &str) -> Result<(), String> {
    let home = run(&["display-message", "-p", "-t", pane, "#{session_name}"])?.trim().to_string();
    if home == HIDDEN {
        return Ok(());
    }
    run(&["set-option", "-p", "-t", pane, "@mux_home", &home])?;
    move_to(pane, HIDDEN)
}

/// A hidden pane's window back, last in the session it was hidden from (made again if it went with it).
pub fn show(pane: &str) -> Result<(), String> {
    let home = labelled(pane, "mux_home");
    if home.is_empty() {
        return Err(format!("{pane} is not hidden"));
    }
    move_to(pane, &home)?;
    unlabel(pane, "mux_home");
    Ok(())
}

/// The pane's window moved last into `session`, which is made when there is none (a session's last
/// window moved out ends it).
fn move_to(pane: &str, session: &str) -> Result<(), String> {
    let to = format!("={session}:");
    if run(&["has-session", "-t", &format!("={session}")]).is_ok() {
        return run(&["move-window", "-d", "-s", pane, "-t", &to]).map(|_| ());
    }
    // a session is made with a window: its own goes once the pane's is in
    let holder = run(&["new-session", "-d", "-s", session, "-x", "200", "-y", "50", "-P", "-F", "#{window_id}"])?.trim().to_string();
    run(&["move-window", "-d", "-s", pane, "-t", &to, ";", "kill-window", "-t", &holder]).map(|_| ())
}

/// Two panes change places./// Two panes change places.
pub fn swap(a: &str, b: &str) -> Result<(), String> {
    run(&["swap-pane", "-d", "-s", a, "-t", b]).map(|_| ())
}

/// The folder a pane is in; once its program ended tmux 3.8 no longer says: the one it was opened in.
const CWD: &str = "#{?pane_current_path,#{pane_current_path},#{pane_start_path}}";

const FIELDS: [&str; 9] = ["#{pane_id}", "#{session_name}", "#{window_index}", "#{pane_pid}", "#{window_active}#{session_attached}", "#{pane_title}", "#{window_name}", CWD, "#{pane_dead}"];

/// Every pane of every session, with the labels `keys` read.
pub fn panes(keys: &[&str]) -> Result<Vec<crate::Pane>, String> {
    let fmt = FIELDS.iter().map(|f| f.to_string()).chain(keys.iter().map(|k| format!("#{{@{k}}}"))).collect::<Vec<_>>().join("\t");
    let said = listed(&["list-panes", "-a", "-F", &format!("$a{fmt}")])?;
    Ok(panes_in(&said.lines().map(as_kept).collect::<Vec<_>>().join("\n"), keys))
}

fn panes_in(out: &str, keys: &[&str]) -> Vec<crate::Pane> {
    out.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(FIELDS.len() + keys.len(), '\t').collect();
            (f.len() == FIELDS.len() + keys.len()).then(|| crate::Pane {
                id: f[0].into(),
                place: f[1].into(),
                window: f[2].parse().unwrap_or(0),
                pid: f[3].parse().unwrap_or(0),
                // a tmux client is on its window now
                watched: f[4] == "11",
                title: f[5].into(),
                name: f[6].into(),
                cwd: f[7].into(),
                alive: match f[8] { "0" => Some(true), "1" => Some(false), _ => None },
                labels: keys.iter().zip(&f[FIELDS.len()..]).map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            })
        })
        .collect()
}

/// The tmux server's socket, as a sandbox sees it ($TMUX_TMPDIR or /tmp, its links followed).
pub fn socket() -> String {
    if let Some(s) = named_socket() {
        return s;
    }
    let dir = std::env::var("TMUX_TMPDIR").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "/tmp".into());
    let dir = std::fs::canonicalize(&dir).map_or(dir, |d| d.to_string_lossy().into_owned());
    let uid = crate::at::command(Command::new("id").arg("-u")).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    format!("{dir}/tmux-{uid}/default")
}

/// Labels a pane: its @<key> is `value`.
pub fn label(pane: &str, key: &str, value: &str) {
    let _ = run(&["set-option", "-p", "-t", pane, &format!("@{key}"), value]);
}

/// `label` for a person's words, however long: by stdin, as a command line can be read by any program here, and looked
/// at after, for tmux says nothing of one it didn't take.
pub fn label_words(pane: &str, key: &str, words: &str) -> Result<(), String> {
    use std::io::Write;
    reject_wired(&["-t", pane])?;
    let line = format!("set-option -p -t {pane} @{key} \"{}\"\n", in_quotes(words));
    let mut set = crate::at::command(tmux().args(["source-file", "-"])).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("tmux: {e}"))?;
    let wrote = set.stdin.take().map(|mut i| i.write_all(line.as_bytes())).transpose();
    let ended = set.wait();
    wrote.and(ended.map(|_| ())).map_err(|e| format!("tmux: {e}"))?;
    if labelled(pane, key) == words.trim_end_matches('\n') { Ok(()) } else { Err(format!("tmux did not keep words on {pane}")) }
}

/// Words as they stand between double quotes in tmux's own files: on one line, for it drops what a line there begins with.
fn in_quotes(words: &str) -> String {
    let mut said = String::with_capacity(words.len());
    for c in words.chars() {
        match c {
            '\n' => said.push_str("\\n"),
            '\r' => said.push_str("\\r"),
            '\\' | '"' | '$' | '~' => said.extend(['\\', c]),
            c => said.push(c),
        }
    }
    said
}

/// A pane's @<key>, "" when it has none.
pub fn labelled(pane: &str, key: &str) -> String {
    try_labelled(pane, key).unwrap_or_default()
}

/// `labelled`, where tmux not answering is no empty label.
pub fn try_labelled(pane: &str, key: &str) -> Result<String, String> {
    let said = run(&["display", "-p", "-t", pane, &format!("$a#{{@{key}}}")])?;
    Ok(as_kept(said.trim_end_matches('\n')))
}

/// A value as it was kept, printed after "$a": tmux 3.4 puts a \ before each $ that a name could follow, and that shows
/// on this one too.
fn as_kept(said: &str) -> String {
    let Some(said) = said.strip_prefix("\\$a") else { return said.strip_prefix("$a").unwrap_or_default().into() };
    let mut parts = said.split('$');
    let mut kept = parts.next().unwrap_or_default().to_string();
    for part in parts {
        if part.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '{') { kept.pop(); }
        kept.push('$');
        kept.push_str(part);
    }
    kept
}

/// Takes a pane's @<key> off.
pub fn unlabel(pane: &str, key: &str) {
    let _ = run(&["set-option", "-p", "-u", "-t", pane, &format!("@{key}")]);
}

/// What the pane shows: its screen, as text.
pub fn capture(pane: &str) -> String {
    crate::one_pane(run(&["capture-pane", "-p", "-J", "-t", pane]).unwrap_or_default())
}

/// Presses keys by tmux's names: Enter, Escape, C-c, Down.
pub fn keys(pane: &str, keys: &[&str]) -> Result<(), String> {
    let mut args = vec!["send-keys", "-t", pane];
    args.extend(keys);
    run(&args).map(|_| ())
}

/// Types one message into the pane's agent and presses Enter.
pub fn say(pane: &str, agent: &str, text: &str) -> Result<(), String> {
    say_checked(pane, agent, text, "1", |_| Ok(()))
}

/// Recheck the destination after each paste has settled, before any more input: the last time with the words its
/// editor has to have. `quiet` is a tmux format that says the agent hasn't asked anything: tmux looks and presses Enter in
/// one step, for a question that comes up after the last check would take that Enter as its answer.
// ponytail: a question drawn before any hook said so can still come between; tmux can't read the screen in that step
pub fn say_checked(pane: &str, agent: &str, text: &str, quiet: &str, check: impl Fn(Option<&str>) -> Result<(), String>) -> Result<(), String> {
    let mut pasted = false;
    let partial = |why: String| format!("Text may already be in Terminal. Check it before retrying. {why}");
    let after = |pasted: bool, why: String| if pasted { partial(why) } else { why };
    // for the sender to know: the words are there and didn't go
    let unsent = |why: String| partial(format!("{NOT_ENTERED} {}", why.trim_end_matches("Nothing was sent.").trim_end()));
    check(None)?;
    let (text, images) = paste_images(text, |_| true,
        |path, one| paste(pane, path).map_err(|e| after(one, e)),
        || check(None).map_err(unsent))?;
    pasted |= images > 0;
    if !text.is_empty() {
        let typed = if by_keys(agent, &text) { press(pane, &text) } else { paste(pane, &text) };
        typed.map_err(|e| after(pasted, e))?;
        pasted = true;
    }
    // Both Claude and Codex can treat an immediate Enter as part of the paste.
    if pasted {
        std::thread::sleep(std::time::Duration::from_millis(if matches!(agent, "claude" | "codex") { 400 } else { 80 }));
        check(Some(&text).filter(|t| !t.is_empty()).map(|t| t.as_str())).map_err(unsent)?;
    }
    match enter_if(pane, quiet) {
        Ok(true) => Ok(()),
        Ok(false) => Err(unsent("The agent asks something now.".into())),
        Err(e) => Err(partial(e)),
    }
}

/// In what is said of words that were typed and surely not sent.
pub const NOT_ENTERED: &str = "Mallee didn't press Enter.";

/// Presses Enter where `quiet` holds, looked at and done in one step: whether it was pressed. Failed, nobody knows.
pub fn enter_if(pane: &str, quiet: &str) -> Result<bool, String> {
    let enter = format!("send-keys -t {pane} Enter ; display-message -p -t {pane} pressed");
    run(&["if-shell", "-F", "-t", pane, quiet, &enter]).map(|said| said.trim() == "pressed")
}

/// Whether words are typed key by key: a command, for the menu that opens as it is typed. All else is pasted from stdin,
/// for a command line, which any program here can read, would have it.
fn by_keys(agent: &str, text: &str) -> bool {
    !matches!(agent, "claude" | "codex") && text.starts_with(['/', '!']) && !text.contains('\n') && !text.ends_with(';') && text.len() <= 4096
}

/// The images that `text` names go in first, each pasted by itself, so that the agent takes it as a picture and doesn't
/// read its path as words. For every way of sending; `takes` says of which paths. `paste` is told whether one is in already; `then` is asked after
/// each has settled. Gives the words without them, and how many went.
pub fn paste_images(text: &str, takes: impl Fn(&str) -> bool, paste: impl Fn(&str, bool) -> Result<(), String>, then: impl Fn() -> Result<(), String>) -> Result<(String, usize), String> {
    let (images, text) = images_of(text, takes);
    for (i, path) in images.iter().enumerate() {
        paste(path, i > 0)?;
        std::thread::sleep(std::time::Duration::from_millis(300));
        then()?;
    }
    Ok((text, images.len()))
}

/// Whether a word is an image's path, there or not.
fn image_path(w: &str) -> bool {
    const KINDS: [&str; 5] = [".png", ".jpg", ".jpeg", ".gif", ".webp"];
    w.starts_with('/') && KINDS.iter().any(|k| w.to_lowercase().ends_with(k))
}

fn image_spans(line: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let boundary = i == 0 || line[..i].chars().next_back().is_some_and(char::is_whitespace);
        if boundary && matches!(bytes[i], b'\'' | b'"') && bytes.get(i + 1) == Some(&b'/') {
            let quote = bytes[i] as char;
            if let Some(rel) = line[i + 1..].find(quote) {
                let end = i + 1 + rel + 1;
                let path = line[i + 1..i + 1 + rel].to_string();
                if image_path(&path) {
                    out.push((i, end, path));
                }
                i = end;
                continue;
            }
        } else if boundary && bytes[i] == b'/' {
            let mut j = i;
            let mut path = String::new();
            while j < bytes.len() {
                if bytes[j] == b'\\' && bytes.get(j + 1) == Some(&b' ') {
                    path.push(' ');
                    j += 2;
                    continue;
                }
                let ch = line[j..].chars().next().unwrap();
                if ch.is_whitespace() {
                    break;
                }
                path.push(ch);
                j += ch.len_utf8();
            }
            if image_path(&path) {
                out.push((i, j, path));
            }
            i = j;
            continue;
        }
        i += line[i..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

/// Every image path named in `text`, unquoted and unescaped (supporting quoted/escaped paths with spaces).
pub fn image_paths(text: &str) -> Vec<String> {
    text.lines().flat_map(image_spans).map(|(_, _, p)| p).collect()
}

fn is_image(w: &str) -> bool { image_path(w) && std::path::Path::new(w).is_file() }

/// Whether words name an image `images` would take out of them; for an agent that isn't `here`, whose files can't be
/// seen, whether they name any.
pub fn names_image(text: &str, here: bool) -> bool {
    image_paths(text).into_iter().any(|p| if here { is_image(&p) } else { image_path(&p) })
}

/// The images in what you wrote (a path to an image file, as ⌃V or a drop puts
/// in), and the words without them.
fn images(text: &str) -> (Vec<String>, String) { images_of(text, |_| true) }

fn images_of(text: &str, takes: impl Fn(&str) -> bool) -> (Vec<String>, String) {
    let mut found = Vec::new();
    let mut lines = Vec::new();
    for line in text.lines() {
        let keep: Vec<_> = image_spans(line).into_iter().filter(|(_, _, p)| is_image(p) && takes(p)).collect();
        if keep.is_empty() {
            lines.push(line.to_string());
            continue;
        }
        let mut out = String::new();
        let mut cursor = 0;
        for (start, end, path) in keep {
            found.push(path);
            if start > cursor {
                out.push_str(&line[cursor..start]);
            }
            if (out.is_empty() || out.ends_with(' ')) && line[end..].starts_with(' ') {
                cursor = end + 1;
            } else {
                cursor = end;
            }
        }
        if cursor < line.len() {
            out.push_str(&line[cursor..]);
        }
        lines.push(out.trim_end().to_string());
    }
    if found.is_empty() {
        return (found, text.to_string());
    }
    (found, lines.join("\n").trim().to_string())
}

/// Ends the pane and its program.
pub fn close(pane: &str) {
    let _ = run(&["kill-pane", "-t", pane]);
}

/// Whether the pane's program still runs. Not where an agent was ended and the shell it ran in stays: nothing goes there.
pub fn alive(pane: &str) -> bool {
    run(&["display", "-p", "-t", pane, "#{pane_dead}#{@mallee_ended}"]).is_ok_and(|o| o.trim() == "0")
}

/// Whether the pane is still there (closed, it is gone; its program ended, it stays).
pub fn there(pane: &str) -> bool {
    run(&["display", "-p", "-t", pane, "#{pane_id}"]).is_ok_and(|o| o.trim() == pane)
}

/// The pane's title, as its program set it; None when the pane is gone.
pub fn title(pane: &str) -> Option<String> {
    run(&["display", "-p", "-t", pane, "#{pane_title}"]).ok().map(|o| o.trim_end_matches('\n').to_string())
}

/// The folder the pane is in now, "" when it cannot say.
pub fn cwd(pane: &str) -> String {
    run(&["display", "-p", "-t", pane, CWD]).map(|o| o.trim().to_string()).unwrap_or_default()
}

/// Why tmux cannot be reached from here, when a sandbox shuts it out.
pub fn shut_out() -> Option<String> {
    run(&["list-sessions"]).err().filter(|e| e.contains("Operation not permitted") || e.contains("Permission denied"))
}

// A session is a worktree's (mallee's are named mallee-<worktree>), a window one of its tabs. A session
// is said by its exact name (=name), so mallee-a is never taken for mallee-ab.

/// tmux's target of a session's window, its current one when `window` is "".
pub fn target(session: &str, window: &str) -> String {
    format!("={session}:{window}")
}

pub fn exists(session: &str) -> bool {
    run(&["has-session", "-t", &format!("={session}")]).is_ok()
}

/// The session there, in `dir`, its first pane a login `shell` (by name, found on PATH) and marked
/// a shell's; the session's default shell that one.
pub fn ensure(session: &str, dir: &str, shell: Option<&str>) -> Result<(), String> {
    let shell = match shell {
        Some(sh) => {
            let path = crate::at::command(Command::new("sh").args(["-c", &format!("command -v {}", crate::quote(sh))])).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
            if !path.starts_with('/') {
                return Err(format!("shell {sh} is not on PATH here"));
            }
            Some(path)
        }
        None => None,
    };
    if !exists(session) {
        up();
        let (w, h) = ("200", "50");
        let mut args = vec!["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", session, "-c", dir, "-x", w, "-y", h];
        let login = shell.as_ref().map(|sh| format!("{} -l", crate::quote(sh)));
        args.extend(login.as_deref());
        let pane = run(&args).map_err(|e| format!("start session {session}: {e}"))?;
        mark(pane.trim(), &crate::session::What { kind: crate::session::Kind::Shell, label: String::new() })?;
    }
    if let Some(sh) = &shell {
        run(&["set-option", "-t", &target(session, ""), "default-shell", sh]).map_err(|e| format!("set shell for {session}: {e}"))?;
    }
    Ok(())
}

/// The session, and the popups opened on it, gone.
pub fn kill(session: &str) -> Result<(), String> {
    if !exists(session) {
        return Ok(());
    }
    let group = run(&["display-message", "-p", "-t", &target(session, ""), "#{session_group}"])?.trim().to_string();
    for line in run(&["list-sessions", "-F", "#{session_name}|#{session_group}|#{@mallee_popup_of}"])?.lines() {
        let f: Vec<&str> = line.splitn(3, '|').collect();
        let [name, member_of, owner] = f[..] else { continue };
        // a popup of the session's, or one of its group (as views once were)
        if name.starts_with("mallee-popup-") && (owner == session || !group.is_empty() && member_of == group)
            && let Err(e) = run(&["kill-session", "-t", &format!("={name}")])
                && exists(name) {
                    return Err(format!("close popup for {session}: {e}"));
                }
    }
    run(&["kill-session", "-t", &format!("={session}")]).map(|_| ()).map_err(|e| format!("kill session {session}: {e}"))
}

pub fn rename(session: &str, to: &str) -> Result<(), String> {
    if session == to || !exists(session) {
        return Ok(());
    }
    run(&["rename-session", "-t", &format!("={session}"), to]).map(|_| ()).map_err(|e| format!("rename session {session}: {e}"))
}

/// When the session was started; None when there is none.
pub fn created(session: &str) -> Option<std::time::SystemTime> {
    let secs: u64 = run(&["display-message", "-p", "-t", &target(session, ""), "#{session_created}"]).ok()?.trim().parse().ok()?;
    Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
}

fn no_terminal(session: &str) -> Result<(), String> {
    use std::io::IsTerminal;
    if std::io::stdout().is_terminal() { Ok(()) } else { Err(format!("there is no terminal here to attach {session} to: `tmux attach -t {session}` from one")) }
}

/// The tty of the client showing a pane, None when none does.
fn client_of_pane(pane: &str) -> Option<String> {
    if pane.is_empty() {
        return None;
    }
    run(&["list-clients", "-F", "#{client_tty} #{pane_id}"]).ok()?.lines().find_map(|l| l.split_once(' ').filter(|(_, id)| *id == pane).map(|(tty, _)| tty.to_string()))
}

/// Whether this runs in tmux's pane itself (its tty is this one's), not only under $TMUX.
fn inside_tmux() -> bool {
    use std::os::unix::fs::MetadataExt;
    let (Ok(_), Ok(pane)) = (std::env::var("TMUX"), std::env::var("TMUX_PANE")) else { return false };
    let Ok(tty) = run(&["display-message", "-p", "-t", &pane, "#{pane_tty}"]) else { return false };
    match (std::fs::metadata(tty.trim()), std::fs::metadata("/dev/stdout")) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

/// This process becomes tmux showing the session: switched to in the client this runs in,
/// attached otherwise. Returns only when it could not.
pub fn attach(session: &str) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    // switching a client needs no terminal of this process's own (mallee runs this piped)
    let t = format!("={session}");
    let var = |k| std::env::var(k).unwrap_or_default();
    let mut c = tmux();
    if let Some(tty) = client_of_pane(&var("MALLEE_TMUX_PANE")) {
        c.args(["switch-client", "-c", &tty, "-t", &t]);
    } else if !var("TMUX").is_empty() && var("TMUX_PANE").is_empty() {
        c.args(["switch-client", "-t", &t]);
    } else if inside_tmux() {
        c.args(["switch-client", "-t", &t]);
        c.args(client_of_pane(&var("TMUX_PANE")).map(|tty| ["-c".to_string(), tty]).into_iter().flatten());
    } else {
        no_terminal(session)?;
        c.args(["attach-session", "-t", &t]).env_remove("TMUX").env_remove("TMUX_PANE");
    }
    Err(format!("tmux: {}", crate::at::command(&c).exec()))
}

/// Attached through a session of the session's own group, `<session>-<view>`: the same windows,
/// but its own size and its own front window, so a small screen beside a large one shrinks nothing and
/// changes no one's window. The view goes when this lets go.
pub fn attach_view(session: &str, view: &str) -> Result<(), String> {
    no_terminal(session)?;
    let own = format!("{session}-{view}");
    if !exists(&own) {
        run(&["new-session", "-d", "-s", &own, "-t", &format!("={session}")]).map_err(|e| format!("open a {view} view of {session}: {e}"))?;
    }
    let done = crate::at::command(tmux().args(["-u", "attach-session", "-t", &format!("={own}")]).env_remove("TMUX").env_remove("TMUX_PANE")).status();
    let _ = run(&["kill-session", "-t", &format!("={own}")]);
    done.map(|_| ()).map_err(|e| format!("tmux: {e}"))
}

/// Shown its window `window`, else no such window.
pub fn select_window(session: &str, window: &str) -> Result<(), String> {
    run(&["select-window", "-t", &target(session, window)]).map(|_| ()).map_err(|e| format!("no window {window} in {session}: {e}"))
}

/// The session's windows shown in a session of their own, opened in this terminal: every window
/// but an editor's (and the one this runs in), a shell made when none is left; a window made in it
/// goes to the session too. The popup goes when it is let go.
pub fn attach_popup(session: &str, dir: &str) -> Result<(), String> {
    no_terminal(session)?;
    let t = format!("={session}");
    let socket = run(&["display-message", "-p", "-t", &format!("{t}:"), "#{socket_path}"])?.trim().to_string();
    let mut parent = String::new();
    if let Ok(me) = std::env::var("TMUX_PANE") {
        parent = run(&["display-message", "-p", "-t", &me, "#{window_id}"]).map(|o| o.trim().to_string()).unwrap_or_default();
        if !parent.is_empty() {
            let _ = run(&["set-option", "-w", "-t", &format!("{t}:{parent}"), "@mallee_editor", "1"]);
        }
    }
    let mut windows: Vec<(String, bool)> = vec![];
    for line in run(&["list-panes", "-s", "-t", &t, "-F", "#{window_id}|#{pane_current_command}|#{@mallee_editor}"])?.lines() {
        let f: Vec<&str> = line.splitn(3, '|').collect();
        let [window, command, ..] = f[..] else { continue };
        let blocked = f.get(2) == Some(&"1") || window == parent || command == "nvim" || command == "vim";
        match windows.iter_mut().find(|(w, _)| w == window) {
            Some((_, b)) => *b |= blocked,
            None => windows.push((window.to_string(), blocked)),
        }
    }
    let selected = match windows.iter().find(|(_, b)| !b) {
        Some((w, _)) => w.clone(),
        None => {
            let w = run(&["new-window", "-d", "-P", "-F", "#{window_id}", "-t", &format!("{t}:"), "-n", "shell", "-c", dir])?.trim().to_string();
            mark(&w, &crate::session::What { kind: crate::session::Kind::Shell, label: String::new() })?;
            windows.push((w.clone(), false));
            w
        }
    };
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let view = format!("mallee-popup-{}-{stamp}", std::process::id());
    let vt = format!("={view}");
    let holder = run(&["new-session", "-d", "-P", "-F", "#{window_id}", "-s", &view, "-n", "mallee-popup-holder", "-c", dir])?.trim().to_string();
    let shown = (|| {
        for (w, _) in windows.iter().filter(|(_, b)| !b) {
            run(&["link-window", "-a", "-s", &format!("{t}:{w}"), "-t", &format!("{vt}:")])?;
        }
        let hook = format!("run-shell \"tmux -u link-window -ad -s '#{{window_id}}' -t '{t}:'\"");
        let kill = format!("kill-session -t {vt}");
        for args in [
            vec!["select-window", "-t", &format!("{vt}:{selected}")],
            vec!["kill-window", "-t", &format!("{vt}:{holder}")],
            vec!["set-option", "-t", &format!("{vt}:"), "@mallee_popup_of", session],
            vec!["set-option", "-t", &format!("{vt}:"), "detach-on-destroy", "on"],
            vec!["set-hook", "-t", &format!("{vt}:"), "after-new-window", &hook],
            vec!["set-hook", "-t", &format!("{vt}:"), "client-detached", &kill],
        ] {
            run(&args)?;
        }
        crate::at::command(tmux().args(["-S", &socket, "attach-session", "-t", &vt]).env("TMUX", "").env("TMUX_PANE", "")).status().map(|_| ()).map_err(|e| format!("tmux: {e}"))
    })();
    let _ = run(&["kill-session", "-t", &vt]);
    shown
}

/// The session's windows, by name.
pub fn windows(session: &str) -> Result<Vec<String>, String> {
    listed(&["list-windows", "-t", &format!("={session}"), "-F", "#{window_name}"]).map(|o| o.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
}

/// tmux's own name for a window (@12), which it keeps wherever it stands: by its name, its number,
/// or the front one for ""; None when there is none. (display-message falls back to the front
/// window for one that is not there, so the windows are listed instead.)
pub fn window_id(session: &str, window: &str) -> Option<String> {
    let out = run(&["list-windows", "-t", &format!("={session}"), "-F", "#{window_index}\t#{window_name}\t#{window_active}\t#{window_id}"]).ok()?;
    out.lines().find_map(|l| {
        let [index, name, active, id] = l.splitn(4, '\t').collect::<Vec<_>>()[..] else { return None };
        let this = if window.is_empty() { active == "1" } else { name == window || index == window };
        this.then(|| id.to_string())
    })
    // "^": the first window, as tmux says it
    .or_else(|| if window == "^" { out.lines().next()?.rsplit('\t').next().map(String::from) } else { None })
}

/// The pane a window is said by (its active one); None when there is no such window.
pub fn window_pane(session: &str, window: &str) -> Option<String> {
    let id = window_id(session, window)?;
    run(&["display-message", "-p", "-t", &id, "#{pane_id}"]).ok().map(|o| o.trim().to_string()).filter(|o| !o.is_empty())
}

/// What tmux calls a pane, and a window it names after its active pane: its label; else "shell",
/// or the command it runs, and its folder. A format, so tmux shows it as the pane goes.
pub const TITLE: &str = "#{?@mallee_label,#{@mallee_label},#{?#{m/r:^-?(zsh|bash|sh|fish|dash)$,#{pane_current_command}},shell,#{pane_current_command}} · #{b:pane_current_path}}";

fn window_style() -> [(&'static str, String); 9] {
    [
        ("window-status-style", "fg=default,bg=default".into()),
        ("window-status-current-style", "fg=default,bg=default".into()),
        ("window-status-format", " #[fg=colour8]#I:#W#F#[default] ".into()),
        ("window-status-current-format", " #[fg=default,bold]#I:#W#F#[default] ".into()),
        ("window-status-separator", " ".into()),
        ("pane-border-style", "fg=colour8,bg=default".into()),
        ("pane-active-border-style", "fg=default,bg=default".into()),
        ("pane-border-format", format!(" {TITLE} ")),
        ("automatic-rename-format", TITLE.into()),
    ]
}

/// tmux's commands that set a target's options (a window's or a session's), joined by `;`.
fn setting(args: &mut Vec<String>, target: &str, window: bool, options: &[(&str, String)]) {
    for (k, v) in options {
        if !args.is_empty() {
            args.push(";".into());
        }
        args.push("set-option".into());
        if window {
            args.push("-w".into());
        }
        args.extend(["-t".into(), target.into(), k.to_string(), v.clone()]);
    }
}

/// What a pane is, kept on it as its options @mallee_kind and @mallee_label.
pub fn mark(pane: &str, what: &crate::session::What) -> Result<(), String> {
    let mut args = vec!["set-option", "-p", "-t", pane, "@mallee_kind", what.kind.name()];
    if !what.label.is_empty() {
        args.extend([";", "set-option", "-p", "-t", pane, "@mallee_label", &what.label]);
    }
    run(&args).map(|_| ()).map_err(|e| format!("mark pane {pane} {}: {e}", what.kind.name()))
}

/// A window `window` of the session started, unless there is one, in `dir`, running argv (with
/// `env`, NAME=value, in its environment): marked with what it is, and in mallee's look.
pub fn start_window(session: &str, dir: &str, window: &str, env: Option<&str>, what: Option<&crate::session::What>, argv: &[String]) -> Result<(), String> {
    if windows(session)?.iter().any(|w| w == window) {
        return Ok(());
    }
    let t = format!("={session}");
    let mut args = vec!["new-window", "-d", "-P", "-F", "#{pane_id}", "-t", &t, "-n", window, "-c", dir];
    if let Some(e) = env {
        args.extend(["-e", e]);
    }
    args.push("--");
    args.extend(argv.iter().map(String::as_str));
    let pane = run(&args).map_err(|e| format!("start {window} in {session}: {e}"))?.trim().to_string();
    // a command that ends at once takes its pane with it: marked and styled as one ask, or not at all
    let mut set: Vec<String> = vec![];
    if let Some(w) = what {
        set.extend(["set-option", "-p", "-t", &pane, "@mallee_kind", w.kind.name()].map(String::from));
        if !w.label.is_empty() {
            set.extend([";", "set-option", "-p", "-t", &pane, "@mallee_label", &w.label].map(String::from));
        }
    }
    setting(&mut set, &target(session, window), true, &window_style());
    let _ = run(&set.iter().map(String::as_str).collect::<Vec<_>>());
    Ok(())
}

/// What a pane runs ended and argv started in its place, in `dir` (with `env` in its
/// environment): the pane, its window and their marks stay.
pub fn restart_pane(pane: &str, dir: &str, env: Option<&str>, argv: &[String]) -> Result<(), String> {
    let mut args = vec!["respawn-pane", "-k", "-t", pane, "-c", dir];
    if let Some(e) = env {
        args.extend(["-e", e]);
    }
    args.push("--");
    // a long one (grok's rules) goes as one line of a shell's, run from a file: see `fits`
    let line = argv.iter().map(|w| crate::quote(w)).collect::<Vec<_>>().join(" ");
    let short = fits(line.clone())?;
    if short == line { args.extend(argv.iter().map(String::as_str)); } else { args.push(&short); }
    run(&args).map(|_| ()).map_err(|e| format!("start {} again: {e}", argv.first().map_or("", String::as_str)))
}

/// A window closed, if there is one: by name or number.
pub fn kill_window(session: &str, window: &str) -> Result<(), String> {
    let Some(id) = window_id(session, window) else { return Ok(()) };
    run(&["kill-window", "-t", &id]).map(|_| ()).map_err(|e| format!("stop {window} in {session}: {e}"))
}

/// A window closed and `with` put in front in its place, in the session and in each view of it
/// that had the closed one in front: one command to tmux, so no session shows a window of tmux's
/// choosing between the two.
pub fn replace_window(session: &str, window: &str, with: &str) -> Result<(), String> {
    let closed = window_id(session, window).ok_or_else(|| format!("{session} has no window {window}"))?;
    let group = run(&["display-message", "-p", "-t", &target(session, ""), "#{session_group}"]).map(|o| o.trim().to_string()).unwrap_or_default();
    let mut args: Vec<String> = vec![];
    for line in run(&["list-sessions", "-F", "#{session_name}|#{session_group}|#{window_id}"]).unwrap_or_default().lines() {
        let f: Vec<&str> = line.splitn(3, '|').collect();
        if let [name, member_of, front] = f[..]
            && front == closed && (name == session || !group.is_empty() && member_of == group) {
                args.extend(["select-window".into(), "-t".into(), format!("={name}:{with}"), ";".into()]);
            }
    }
    args.extend(["kill-window".into(), "-t".into(), closed]);
    run(&args.iter().map(String::as_str).collect::<Vec<_>>()).map(|_| ()).map_err(|e| format!("stop {window} in {session}: {e}"))
}

/// A window kept, with what its command printed, once the command ends; not kept, it is as tmux's
/// own options say again.
pub fn keep_on_exit(session: &str, window: &str, keep: bool) -> Result<(), String> {
    let t = target(session, window);
    let args = if keep { vec!["set-option", "-w", "-t", &t, "remain-on-exit", "on"] } else { vec!["set-option", "-w", "-u", "-t", &t, "remain-on-exit"] };
    run(&args).map(|_| ()).map_err(|e| format!("keep {window} of {session}: {e}"))
}

/// Whether the command of a window kept on exit has ended.
pub fn ended(session: &str, window: &str) -> bool {
    window_id(session, window).is_some_and(|id| run(&["display-message", "-p", "-t", &id, "#{pane_dead}"]).is_ok_and(|o| o.trim() == "1"))
}

pub fn name_first_window(session: &str, window: &str) -> Result<(), String> {
    run(&["rename-window", "-t", &format!("={session}:^"), window]).map(|_| ()).map_err(|e| format!("name {session}'s first window: {e}"))
}

const PANE: &str = "#{window_index}\t#{window_name}\t#{pane_pid}\t#{pane_current_command}\t#{window_activity}\t#{window_active}\t#{pane_id}\t#{@mallee_kind}\t#{@mallee_label}\t#{pane_title}";

/// A pane of a session from its line of PANE's fields, split by tabs (a title last: it may have tabs too).
fn session_pane(l: &str) -> Option<crate::session::Pane> {
    let f: Vec<&str> = l.splitn(10, '\t').collect();
    let [index, window, pid, command, activity, active, id, kind, label, title] = f[..] else { return None };
    Some(crate::session::Pane {
        index: index.parse().ok()?,
        window: window.into(),
        // none once the command ended (tmux 3.8)
        pid: pid.parse().unwrap_or(0),
        command: command.into(),
        activity: activity.parse().ok().map(|s| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s)),
        active: active == "1",
        id: id.into(),
        kind: kind.parse().ok(),
        label: label.into(),
        title: title.into(),
    })
}

/// The session's panes.
pub fn session_panes(session: &str) -> Result<Vec<crate::session::Pane>, String> {
    Ok(listed(&["list-panes", "-s", "-t", &format!("={session}"), "-F", PANE])?.lines().filter_map(session_pane).collect())
}

/// Every session's panes, by session.
pub fn all_session_panes() -> Result<std::collections::BTreeMap<String, Vec<crate::session::Pane>>, String> {
    let mut all: std::collections::BTreeMap<String, Vec<crate::session::Pane>> = Default::default();
    for l in listed(&["list-panes", "-a", "-F", &format!("#{{session_name}}\t{PANE}")])?.lines() {
        if let Some((s, p)) = l.split_once('\t').and_then(|(s, rest)| Some((s, session_pane(rest)?))) {
            all.entry(s.to_string()).or_default().push(p);
        }
    }
    Ok(all)
}

/// A value kept on a window (a tmux window option, as @mallee_context), "" when there is none.
pub fn window_option(session: &str, window: &str, name: &str) -> Result<String, String> {
    run(&["show-options", "-w", "-q", "-v", "-t", &target(session, window), name]).map(|o| o.trim().to_string())
}

/// A value kept on a window; "" takes it off.
pub fn set_window_option(session: &str, window: &str, name: &str, value: &str) -> Result<(), String> {
    let t = target(session, window);
    let args = if value.is_empty() { vec!["set-option", "-w", "-u", "-t", &t, name] } else { vec!["set-option", "-w", "-t", &t, name, value] };
    run(&args).map(|_| ()).map_err(|e| format!("{name}: {e}"))
}

/// Whether tmux is here to run.
pub fn available() -> bool {
    crate::at::command(Command::new("tmux").args(["-u", "-V"])).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// What a pane shows, with tmux's escapes for its colours when `escapes`, and `back` lines of
/// what scrolled off above it.
pub fn capture_back(pane: &str, escapes: bool, back: u32) -> Result<String, String> {
    let mut args = vec!["capture-pane", "-p", "-t", pane];
    if escapes {
        args.push("-e");
    }
    let from = format!("-{back}");
    if back > 0 {
        args.extend(["-S", &from]);
    }
    run(&args).map_err(|e| format!("read {pane}: {e}"))
}

/// Types text as keys, a piece at a time (tmux refuses a command line over about 16 KB), each
/// piece whole characters; no Enter.
pub fn press(pane: &str, text: &str) -> Result<(), String> {
    const PIECE: usize = 4096;
    let mut rest = text;
    while !rest.is_empty() {
        let mut cut = rest.len().min(PIECE);
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        run(&["send-keys", "-t", pane, "-l", "--", &rest[..cut]]).map_err(|e| format!("press in {pane}: {e}"))?;
        rest = &rest[cut..];
    }
    Ok(())
}

/// Pastes text into the pane, a line break in it no Enter, and presses nothing after: through a
/// buffer loaded from stdin, as tmux refuses a long command line.
pub fn paste(pane: &str, text: &str) -> Result<(), String> {
    use std::io::Write;
    reject_wired(&["-t", pane])?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let buffer = format!("mallee-send-{}-{stamp}", std::process::id());
    let mut load = crate::at::command(tmux().args(["load-buffer", "-b", &buffer, "-"])).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("tmux: {e}"))?;
    load.stdin.take().map(|mut i| i.write_all(text.as_bytes())).transpose().map_err(|e| format!("paste to {pane}: {e}"))?;
    let out = load.wait_with_output().map_err(|e| format!("tmux: {e}"))?;
    if !out.status.success() {
        return Err(format!("paste to {pane}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    run(&["paste-buffer", "-p", "-d", "-b", &buffer, "-t", pane]).map(|_| ()).map_err(|e| format!("paste to {pane}: {e}"))
}

/// Starts this Mac's tmux server through launchd when none runs, before a session is started in
/// it: macOS ends what an app started when the app quits, so a server started under mallee.app would
/// take every session with it. One launchd started is no app's; the job is removed once the server
/// is up, so launchd does not start it again. Elsewhere, nothing.
fn up() {
    // launchd is this Mac's; elsewhere tmux starts its server itself
    if !crate::at::At::now().is_here() {
        return;
    }
    if !cfg!(target_os = "macos") || run(&["list-sessions"]).is_ok() {
        return;
    }
    let Some(path) = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join("tmux")).find(|t| t.is_file())) else { return };
    // its environment the caller's, as a server started here would have had (launchd's is bare), less what `tmux` leaves out
    let env: Vec<String> = std::env::vars().filter(|(k, _)| !PLUGIN_CALL.iter().chain(&OWN_SCREEN).any(|own| own == k)).map(|(k, v)| format!("{k}={v}")).collect();
    let label = format!("dev.mallee.tmux.{}", std::process::id());
    let socket: Vec<String> = named_socket().map(|s| vec!["-S".into(), s]).unwrap_or_default();
    let ok = Command::new("/bin/launchctl").args(["submit", "-l", &label, "--", "/usr/bin/env", "-i"]).args(&env).arg(&path).args(&socket).args(["-u", "new-session", "-d", "-s", "_mallee-up", "sleep 10"]).status().is_ok_and(|s| s.success());
    if !ok {
        return;
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < until && !exists("_mallee-up") {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let _ = Command::new("/bin/launchctl").args(["remove", &label]).status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_socket_of_a_tests_own_is_in_a_temporary_folder_and_not_tmuxs_own() {
        let temp = std::env::temp_dir().join("t1");
        for own in [temp.join("mux"), temp.join("tmux-1000/default"), "/tmp/x/tmux-1000/default".into()] { assert!(private(&own), "{own:?}"); }
        for persons in ["/tmp/tmux-1000/default", "/private/tmp/tmux-501/mallee", "/home/a/.mallee/sock", "default"] { assert!(!private(persons.as_ref()), "{persons}"); }
    }

    // tmux 3.8: neither a pid nor a folder of a pane whose program ended
    #[test]
    fn a_pane_whose_program_ended_is_still_listed() {
        let panes = panes_in("%4\tmallee-shop\t2\t\t10\tsearch\tclaude\t\t1\tclaude\n%5\tmallee-shop\t3\t77\t10\t\tcodex\t/shop\t0\tcodex\n", &["mallee_agent"]);
        assert_eq!(panes.iter().map(|p| (&*p.id, p.pid, p.alive, &*p.cwd, &*p.labels["mallee_agent"])).collect::<Vec<_>>(),
            [("%4", 0, Some(false), "", "claude"), ("%5", 77, Some(true), "/shop", "codex")]);
        let ended = session_pane("2\ttests\t\tcargo\t1700000000\t0\t%4\t\t\tits title").unwrap();
        assert_eq!((ended.pid, &*ended.window, &*ended.command, &*ended.id, &*ended.title), (0, "tests", "cargo", "%4", "its title"));
    }

    #[test]
    fn a_value_reads_as_it_was_kept_whichever_tmux_prints_it() {
        for (kept, by_3_4) in [
            ("", ""), ("$HOME", r"\$HOME"), (r"a \$HOME \\$b", r"a \\$HOME \\\$b"), ("$$x ${y} $_ $1 $ é$é $", r"$\$x \${y} \$_ $1 $ é$é $"),
        ] {
            assert_eq!(as_kept(&format!("$a{kept}")), kept);
            assert_eq!(as_kept(&format!(r"\$a{by_3_4}")), kept);
        }
        assert_eq!(as_kept(""), "", "its pane is gone");
    }

    #[test]
    fn paste_settles_before_a_guarded_enter() {
        use std::{sync::mpsc::RecvTimeoutError, time::Instant};

        let timeout = std::time::Duration::from_secs(2);
        let dir = std::env::temp_dir().join(format!("mallee-mux-say-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let sock = dir.join("sock");
        let previous = std::env::var_os("MALLEE_MUX_TMUX_SOCKET");
        // SAFETY: only this test names a socket; the others start no tmux
        unsafe { std::env::set_var("MALLEE_MUX_TMUX_SOCKET", &sock) };
        assert_eq!(named_socket().as_deref().unwrap(), sock.to_str().unwrap());
        run(&["new-session", "-d", "-s", "t", "-x", "80", "-y", "10", "cat"]).unwrap();
        let pane = run(&["display", "-p", "-t", "t", "#{pane_id}"]).unwrap().trim().to_string();
        // a label takes words as they are, and more of them than a command line does
        for words in ["it's \"$HOME\" \\n ~/x #{pane_id} #S; %1\n\n   # set in\n\ttab é ❯ \\".to_string(), "~ long".repeat(8000)] {
            label_words(&pane, "mallee_words", &words).unwrap();
            assert_eq!(labelled(&pane, "mallee_words"), words);
        }
        label(&pane, "mallee_task", "say $HOME and ${x}");
        // (mallee's own watch session can be listed before it)
        let listed = panes(&["mallee_task"]).unwrap().into_iter().find(|p| p.id == pane).unwrap();
        assert_eq!(listed.labels["mallee_task"], "say $HOME and ${x}");
        // Leaving a quiet pane stops the reader without needing one last change to its screen.
        let current = std::sync::Arc::new(());
        let reading = std::sync::Arc::downgrade(&current);
        let quiet = crate::Mux::Tmux.watch_while(&pane, std::time::Duration::from_millis(50), move || reading.strong_count() > 0);
        quiet.recv_timeout(timeout).unwrap();
        drop(current);
        assert_eq!(quiet.recv_timeout(timeout), Err(RecvTimeoutError::Disconnected));
        let screens = crate::Mux::Tmux.watch(&pane, std::time::Duration::from_millis(50));
        // past tmux's command line (which said "command too long"); the tty cuts what cat reads of it
        let long = format!("{}end;", "x".repeat(20_000));
        for (agent, text) in [("pi", "hello; there"), ("pi", "ends;"), ("codex", "two\nlines"), ("pi", long.as_str())] {
            say(&pane, agent, text).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        let screen = run(&["capture-pane", "-p", "-J", "-S", "-", "-t", &pane]).unwrap();
        // hidden, it leaves its session and runs on; shown, it is back there
        let session_of = |p: &str| run(&["display", "-p", "-t", p, "#{session_name}"]).unwrap().trim().to_string();
        hide(&pane).unwrap();
        assert_eq!(session_of(&pane), HIDDEN);
        say(&pane, "pi", "while hidden").unwrap();
        show(&pane).unwrap();
        assert_eq!(session_of(&pane), "t");
        assert!(run(&["has-session", "-t", "=_hidden"]).is_err(), "the hidden session goes with its last window");
        // Claude can be accepting input before the Vim footer has appeared.
        let editor = run(&["new-window", "-dP", "-F", "#{pane_id}", "-t", "t:",
            r"stty raw -echo; printf '\033[?2004hready\r\n'; exec cat -vu"]).unwrap();
        let editor = editor.trim();
        let wait_for = |needle: &str| {
            for _ in 0..100 {
                let screen = capture(editor);
                if screen.contains(needle) { return screen; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            capture(editor)
        };
        assert!(wait_for("ready").contains("ready"));
        let error = say_checked(editor, "claude", "unconfirmed", "1", |_| {
            if capture(editor).contains("unconfirmed") { return Err("new question".into()); }
            Ok(())
        }).unwrap_err();
        assert!(error.contains("didn't press Enter") && error.contains("new question"), "{error}");
        // it asks right after the last look
        let error = say_checked(editor, "claude", "too late", "#{!=:#{@mallee_state},asks}", |typed| {
            if typed.is_some() { label(editor, "mallee_state", "asks"); }
            Ok(())
        }).unwrap_err();
        assert!(error.starts_with("Text may already be in Terminal."), "{error}");
        assert!(!capture(editor).contains("^M"));
        // its pane goes once the picture is pasted: the words after it fail, and the picture was there
        let shut = run(&["new-window", "-dP", "-F", "#{pane_id}", "-t", "t:", "cat"]).unwrap();
        let (shut, picture, looks) = (shut.trim(), dir.join("a.png"), std::cell::Cell::new(0));
        std::fs::write(&picture, "x").unwrap();
        let error = say_checked(shut, "claude", &format!("{} see this", picture.display()), "1", |_| {
            looks.set(looks.get() + 1);
            if looks.get() == 2 { close(shut); }
            Ok(())
        }).unwrap_err();
        std::fs::remove_file(&picture).unwrap();
        assert!(looks.get() == 2 && error.starts_with("Text may already be in Terminal."), "{} {error}", looks.get());
        say(editor, "claude", "--message;").unwrap();
        let received = wait_for("^M");
        assert_eq!(named_socket().as_deref().unwrap(), sock.to_str().unwrap());
        run(&["kill-server"]).unwrap();
        // Screens queued before shutdown arrive before the watcher disconnects.
        let until = Instant::now() + timeout;
        let mut streamed = Vec::new();
        loop {
            match screens.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(screen) => streamed.push(screen),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => panic!("the stream did not end with its pane"),
            }
        }
        unsafe {
            match previous {
                Some(s) => std::env::set_var("MALLEE_MUX_TMUX_SOCKET", s),
                None => std::env::remove_var("MALLEE_MUX_TMUX_SOCKET"),
            }
        }
        let _ = std::fs::remove_dir(dir);
        assert!(streamed.len() > 1 && streamed.iter().any(|s| s.contains("hello; there")), "{streamed:?}");
        assert_eq!(received.trim(), "ready\n^[[200~unconfirmed^[[201~^[[200~too late^[[201~^[[200~--message;^[[201~^M");
        // cat echoes each line as typed and again as it reads it at Enter (a pasted line break too)
        assert_eq!((screen.matches("hello; there").count(), screen.matches("ends;").count(), screen.matches("lines").count()), (2, 2, 2), "{screen}");
    }

    #[test]
    fn a_word_is_quoted_for_tmuxs_parser() {
        assert_eq!(super::quoted("%12"), "%12");
        assert_eq!(super::quoted("-t"), "-t");
        assert_eq!(super::quoted("#{pane_title}"), "'#{pane_title}'");
        assert_eq!(super::quoted("it's a; b"), "'it'\\''s a; b'");
        assert_eq!(super::quoted(""), "''");
    }

    #[test]
    fn a_persons_words_are_on_no_command_line() {
        for agent in ["pi", "agy", "grok", "opencode"] {
            assert!(!by_keys(agent, "my key is 1234") && by_keys(agent, "/model") && !by_keys(agent, "/plan one\ntwo"), "{agent}");
        }
        assert!(!by_keys("claude", "/model"));
    }

    #[test]
    fn each_image_is_pasted_by_itself_and_looked_after() {
        let at = |name: &str| std::env::temp_dir().join(format!("mallee-mux-each-{}-{name}", std::process::id()));
        let (one, two) = (at("a.png"), at("b.jpg"));
        for p in [&one, &two] { std::fs::write(p, "x").unwrap(); }
        let (one, two) = (one.to_string_lossy().into_owned(), two.to_string_lossy().into_owned());
        let done = std::cell::RefCell::new(Vec::new());
        let paste = |path: &str, in_already: bool| { done.borrow_mut().push(format!("{path} {in_already}")); Ok(()) };
        let told = paste_images(&format!("Look {one} {two}"), |_| true, paste, || { done.borrow_mut().push("looked".into()); Ok(()) });
        assert_eq!(told, Ok(("Look".into(), 2)));
        assert_eq!(*done.borrow(), [format!("{one} false"), "looked".into(), format!("{two} true"), "looked".into()]);
        // what is seen after one stops the next
        done.borrow_mut().clear();
        assert_eq!(paste_images(&format!("{one} {two}"), |_| true, paste, || Err("It asks.".into())), Err("It asks.".into()));
        assert_eq!(done.borrow().len(), 1);
        for p in [one, two] { let _ = std::fs::remove_file(p); }
    }

    #[test]
    fn images_go_before_the_words() {
        let img = std::env::temp_dir().join(format!("mallee-mux-test-{}.png", std::process::id()));
        std::fs::write(&img, "x").unwrap();
        let p = img.to_string_lossy().to_string();
        let (i, w) = images(&format!("what is {p} this?\nsee /no/such.png"));
        assert_eq!(i, [p.clone()]);
        assert_eq!(w, "what is this?\nsee /no/such.png");
        assert_eq!(images("plain words"), (vec![], "plain words".into()));
        // one that isn't there is words here, and may be there for an agent elsewhere
        assert!(names_image(&format!("see {p}"), true) && !names_image("see /no/such.png", true));
        std::fs::remove_file(&img).unwrap();
        assert!(names_image("see /no/such.png", false) && !names_image("see such.png", false));
    }

    #[test]
    #[should_panic(expected = "wired")]
    fn wired_id_is_rejected_at_the_door() {
        let _ = run(&["display", "-p", "-t", "w-3fAc9x", "#{pane_id}"]);
    }

    #[test]
    #[should_panic(expected = "wired")]
    fn wired_id_is_rejected_in_label_words() {
        let _ = label_words("w-3fAc9x", "mallee_test", "hello");
    }

    #[test]
    #[should_panic(expected = "wired")]
    fn wired_id_is_rejected_in_paste() {
        let _ = paste("w-3fAc9x", "hello");
    }

    #[test]
    fn literal_text_and_label_values_containing_wired_ids_are_not_rejected() {
        assert!(!has_wired_target(&["send-keys", "-t", "%1", "-l", "--", "w-3fAc9x"]));
        assert!(!has_wired_target(&["set-option", "-p", "-t", "%1", "@mallee_x", "w-3fAc9x"]));
        assert!(has_wired_target(&["list-panes", "-a", "-f", "#{==:#{pane_id},w-3fAc9x}"]));
    }

    #[test]
    fn images_with_spaces_and_quotes_are_extracted() {
        let top = std::env::temp_dir().join(format!("mallee-mux-spaces-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let dir = top.join("my shots");
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, c, d) = (dir.join("a.png"), dir.join("b.jpg"), top.join("c.png"), dir.join("d.webp"));
        for p in [&a, &b, &c, &d] { std::fs::write(p, "x").unwrap(); }
        let (sa, sb, sc, sd) = (a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned(), c.to_string_lossy().into_owned(), d.to_string_lossy().into_owned());
        let esc = sd.replace(' ', "\\ ");
        let msg = format!("'{sc}' look at '{sa}' and \"{sb}\" and {esc}\nit's '{sa}'");
        let (got, rest) = images(&msg);
        assert_eq!(got, [sc.clone(), sa.clone(), sb.clone(), sd.clone(), sa.clone()]);
        assert_eq!(rest, "look at and and\nit's");
        assert!(names_image(&format!("'{sa}'"), true));
        assert!(names_image("'/no/such dir/shot.png'", false));
        let pasted = std::cell::RefCell::new(Vec::new());
        let (left, count) = paste_images(&format!("file (0123456789ab): '{sa}'"), |p| p == sa, |p, _| { pasted.borrow_mut().push(p.to_owned()); Ok(()) }, || Ok(())).unwrap();
        assert_eq!((left, count, pasted.into_inner()), ("file (0123456789ab):".into(), 1, vec![sa]));
        let _ = std::fs::remove_dir_all(&top);
    }
}

/// The client kept for `run`: opened on the first ask that finds a server running, opened again when
/// it was lost (the server gone and back).
static ASKED: std::sync::Mutex<Option<Control>> = std::sync::Mutex::new(None);

/// The kept control client let go of, detached as a client asks (see Control's drop): a program that kept one
/// calls this before it ends, as a client lost at its exit can crash the server of tmux 3.4 to 3.7b.
pub fn let_go() {
    // not waited for: one being asked right now, of a server that may never answer, detaches as this mallee ends
    if let Ok(mut kept) = ASKED.try_lock() { drop(kept.take()); }
}

/// Whether the kept client is let go of, and none opened again until `keep(true)`: for a program that something
/// else may end at any moment from here.
pub fn keep(may: bool) -> bool {
    NONE_KEPT.store(!may, std::sync::atomic::Ordering::SeqCst);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while !may {
        if let Ok(mut kept) = ASKED.try_lock() { drop(kept.take()); break; }
        if std::time::Instant::now() > until { return false; }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    true
}
static NONE_KEPT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `args` asked through the kept control client: None where it cannot be (another machine, a line
/// break, no server yet: a control client would start one), so the caller starts tmux instead.
fn through_control(args: &[&str]) -> Option<Result<String, String>> {
    // only what a mallee asks again and again, each naming what it is of (a client is attached to a
    // session of its own, so one naming nothing would be of that); a ; alone chains commands, each
    // answered in a block of its own: asked as a program
    let named = args.iter().any(|a| matches!(*a, "-t" | "-a" | "-g"));
    let again = matches!(args.first(), Some(&("display" | "display-message" | "capture-pane" | "list-panes" | "show-options" | "show" | "set-option" | "has-session")));
    if !again || !named || !crate::at::At::now().is_here() || args.iter().any(|a| a.contains(['\n', '\r']) || *a == ";") {
        return None;
    }
    // a program asking once or twice (mallee-mux's command) has no use for a client: kept from the 4th ask
    static ASKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    if ASKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 3 {
        return None;
    }
    let mut kept = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if kept.is_none() {
        if NONE_KEPT.load(std::sync::atomic::Ordering::SeqCst) { return None; }
        // no server: said as tmux would, without starting it to say so
        let socket = socket();
        if std::os::unix::net::UnixStream::connect(&socket).is_err_and(|e| matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused)) {
            return Some(Err(format!("no server running on {socket}")));
        }
        // a server already running (a client would start one), its sessions there to attach to
        spawned(&["has-session"]).ok()?;
        *kept = Some(Control::open()?);
    }
    let line = args.iter().map(|a| quoted(a)).collect::<Vec<_>>().join(" ");
    match kept.as_mut()?.ask(&line) {
        Some(said) => Some(said),
        // lost (the server gone): asked as a program, and a client opened again next time
        None => {
            *kept = None;
            None
        }
    }
}

/// A word as tmux's command parser takes it whole: single-quoted (no #{…}, ; or space read), a ' in
/// it closed, escaped and opened again.
fn quoted(a: &str) -> String {
    if !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || "_-%@./:=,+".contains(c)) && !a.starts_with('-') || a.starts_with('-') && a.len() <= 3 && a[1..].chars().all(|c| c.is_ascii_alphabetic()) {
        return a.to_string();
    }
    format!("'{}'", a.replace('\'', "'\\''"))
}

/// The session a control client attaches to, so that no one's session reads as watched while a pane is.
pub const WATCH: &str = "mallee-watch";
/// On that session: its own id. So one of a person's with that name is not taken for it, nor one that only inherits
/// the mark (`set -g`).
const WATCH_MARK: &str = "@mallee_watch";

/// The id of mallee's own watch session, by its mark: none where there is none, or the name is someone else's.
fn watch() -> Option<String> {
    let to = format!("={WATCH}:");
    // started, not asked through the kept client: it is opened while that is held. (show-options tells a session's own)
    let said = spawned(&["show-options", "-qv", "-t", &to, WATCH_MARK, ";", "display-message", "-p", "-t", &to, "#{session_id}"]).ok()?;
    let (mark, id) = said.trim().split_once('\n')?;
    (mark == id && id.starts_with('$')).then(|| id.to_string())
}

/// Runs a control client so that it leaves tmux however its mallee ends: an exit, a panic, a signal, kill -9. The
/// end of mallee's pipe becomes a detach, or the end of the watch session (found by its mark in the same step) with its
/// last client, and what tmux says after it is read to its end. The space ends a line mallee was cut off in; an empty
/// line would itself detach.
/// The shell that waits holds neither of mallee's pipes, so mallee sees the end when tmux drops the client itself.
const DETACHES: &str = r##"exec 3<&0; { cat <&3; echo ' '; echo 'if -F "#{&&:#{==:#{session_attached},1},#{==:#{@mallee_watch},#{session_id}}}" kill-session detach-client'; } | "$@" 3<&- | { exec 3<&-; trap "" PIPE; cat; cat >/dev/null; } & exec </dev/null >/dev/null 3<&-; wait"##;

/// `client` run by DETACHES, both where programs run now: a connection that drops ends its input there too.
fn leaving(client: &Command) -> Command {
    let mut run = Command::new("/bin/sh");
    run.args(["-c", DETACHES, "sh"]).arg(client.get_program()).args(client.get_args());
    for (k, v) in client.get_envs() {
        match v { Some(v) => run.env(k, v), None => run.env_remove(k) };
    }
    crate::at::command(&run)
}

/// One tmux control client kept open (`tmux -C`): panes captured again and again without starting tmux
/// each time. It attaches to a session of its own (an idle `cat`), sizing nothing (not read-only: tmux takes it for the client of commands that name none, and a read-only one refuses them).
pub struct Control {
    child: Option<std::process::Child>,
    /// None once it is let go of
    out: Option<std::io::BufReader<std::process::ChildStdout>>,
}

impl Control {
    pub fn open() -> Option<Control> {
        use std::io::BufRead;
        let to = watch().or_else(|| {
            // refused where the name is taken, and then nothing is marked. (Another mallee may have made it just now)
            let _ = spawned(&["new-session", "-d", "-s", WATCH, "-x", "20", "-y", "5", "cat", ";",
                "set-option", "-F", "-t", &format!("={WATCH}:"), WATCH_MARK, "#{session_id}"]);
            watch()
        })?;
        let mut run = leaving(tmux().args(["-C", "attach", "-t", &to, "-f", "no-output,ignore-size"]));
        // a group of its own: a Ctrl-C at mallee's terminal ends mallee, not the client under it
        std::os::unix::process::CommandExt::process_group(&mut run, 0);
        let mut child = run.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let out = child.stdout.take().map(std::io::BufReader::new);
        // from here its drop reaps it
        let mut c = Control { child: Some(child), out };
        // attach answers first, with nothing
        let mut line = String::new();
        while !line.starts_with("%end") && !line.starts_with("%error") {
            line.clear();
            if c.out.as_mut()?.read_line(&mut line).ok()? == 0 {
                return None;
            }
        }
        // never by itself once its last client is gone, whatever the person's own setting: tmux (3.4 to 3.7b) then ends the
        // session under the client leaving it, and the next command or loss crashes the server and all it runs
        c.ask("set-option destroy-unattached off")?.ok()?;
        Some(c)
    }

    /// The pane's screen, as `capture` says it; None when the client is gone, or the pane.
    pub fn capture(&mut self, pane: &str) -> Option<String> {
        self.ask(&format!("capture-pane -p -J -t {pane}"))?.ok().map(crate::one_pane)
    }

    /// A command line asked: what it printed, or what tmux said went wrong; None when the client is gone.
    pub fn ask(&mut self, line: &str) -> Option<Result<String, String>> {
        use std::io::Write;
        // in one write: a mallee ended between two would leave half a line
        self.child.as_mut()?.stdin.as_mut()?.write_all(format!("{line}\n").as_bytes()).ok()?;
        control_answer(self.out.as_mut()?)
    }
}

/// One answer read off a control client: what is between a %begin and the %end (or %error) with its numbers.
/// A screen captured can hold a line starting %end; ended there, every answer after would be the one before.
/// A block whose flags are not 1 is no answer (a hook's command, as window-layout-changed runs): skipped,
/// or every answer after would be the one before it too.
fn control_answer(out: &mut impl std::io::BufRead) -> Option<Result<String, String>> {
    let mut said: Option<(String, String)> = None;
    loop {
        let mut got = String::new();
        if out.read_line(&mut got).ok()? == 0 {
            return None;
        }
        let tail = |w: &str| got.strip_prefix(w).map(|r| r.trim_end().to_string());
        match &mut said {
            None => {
                // a notification between answers
                if let Some(n) = tail("%begin ") {
                    said = Some((n, String::new()));
                }
            }
            Some((n, s)) if tail("%end ").as_ref() == Some(n) || tail("%error ").as_ref() == Some(n) => {
                if n.ends_with(" 1") {
                    let s = std::mem::take(s);
                    return Some(if got.starts_with("%end") { Ok(s) } else { Err(s.trim().to_string()) });
                }
                said = None;
            }
            Some((_, s)) => s.push_str(&got),
        }
    }
}

#[test]
fn a_line_cut_off_does_not_swallow_the_detach() {
    use std::io::Write;
    let dir = std::env::temp_dir().join(format!("mallee-mux-leaving-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // as ssh does: what follows is one line for the shell there
    let ssh = dir.join("ssh");
    std::fs::write(&ssh, "#!/bin/sh\nexec sh -c \"$1\"\n").unwrap();
    std::fs::set_permissions(&ssh, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let there = crate::at::At::on(vec![ssh.to_string_lossy().into_owned()]);
    // cat in tmux's place shows what tmux is told
    for mut run in [leaving(&Command::new("cat")), there.command(&leaving(&Command::new("cat")))] {
        let mut child = run.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(b"list-panes -a\nlist-pan").unwrap();
        let told = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
        let lines: Vec<&str> = told.lines().collect();
        assert!(matches!(lines[..], ["list-panes -a", "list-pan ", end] if end.ends_with("kill-session detach-client")), "{told:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_client_tmux_drops_is_seen_to_end() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut child = leaving(Command::new("echo").arg("%exit")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || tx.send(std::io::read_to_string(out)));
    // while mallee still holds its input
    let said = rx.recv_timeout(std::time::Duration::from_secs(5));
    drop(child.stdin.take());
    let _ = child.wait();
    assert_eq!(said.expect("no end of what it says").unwrap(), "%exit\n");
}

#[test]
fn a_client_let_go_of_with_much_left_to_say_ends_at_once() {
    let mut full = Command::new("sh");
    full.args(["-c", "head -c 1000000 /dev/zero; cat >/dev/null"]);
    let mut child = leaving(&full).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let out = child.stdout.take().map(std::io::BufReader::new);
    // its output is full
    std::thread::sleep(std::time::Duration::from_millis(200));
    let id = child.id().to_string();
    drop(Control { child: Some(child), out });
    let left = Command::new("ps").args(["-o", "stat=", "-p", &id]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&left.stdout).trim(), "", "reaped, not left as a zombie");
}

#[test]
fn a_slow_client_is_reaped_after_control_is_dropped() {
    let mut child = Command::new("sh").args(["-c", "sleep 1"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let id = child.id().to_string();
    let out = child.stdout.take().map(std::io::BufReader::new);
    drop(Control { child: Some(child), out });
    std::thread::sleep(std::time::Duration::from_secs(2));
    let left = Command::new("ps").args(["-o", "stat=", "-p", &id]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&left.stdout).trim(), "", "late child must be reaped");
}

#[test]
fn an_answer_ends_at_its_own_end() {
    let mut out = std::io::Cursor::new("%sessions-changed\n%begin 9 41 1\nshell$ x\n%end 1 2 1\nmore\n%end 9 41 1\n%begin 9 42 1\nno such pane\n%error 9 42 1\n");
    assert_eq!(control_answer(&mut out), Some(Ok("shell$ x\n%end 1 2 1\nmore\n".into())));
    assert_eq!(control_answer(&mut out), Some(Err("no such pane".into())));
    assert_eq!(control_answer(&mut out), None);
    let mut out = std::io::Cursor::new("%begin 9 43 0\n%end 9 43 0\n%begin 9 44 1\n%2\n%end 9 44 1\n");
    assert_eq!(control_answer(&mut out), Some(Ok("%2\n".into())));
}

impl Drop for Control {
    fn drop(&mut self) {
        // the end of its input detaches it (DETACHES), now or once a busy server gets to it: waited for a
        // moment, so that it is reaped, and never longer. What it still says has nobody to read it.
        let Some(mut child) = self.child.take() else { return };
        drop(child.stdin.take());
        drop(self.out.take());
        for _ in 0..50 {
            if !matches!(child.try_wait(), Ok(None)) { return; }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        std::thread::spawn(move || { let _ = child.wait(); });
    }
}

#[cfg(test)]
mod door {
    use super::*;

    // (a debug build stops right there; no tmux is run either way)
    #[test]
    #[cfg_attr(debug_assertions, should_panic(expected = "wired id"))]
    fn a_thread_with_no_terminal_never_reaches_tmux() {
        assert!(!is_wired("%12") && !is_wired("w-") && !is_wired("w-checkout"));
        assert!(run(&["send-keys", "-t", "w-3fAc9x", "Enter"]).is_err());
    }
}
