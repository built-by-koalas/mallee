//! The multiplexer a program is shown in, beyond its own terminal: a tab beside it (Herdr, zellij,
//! WezTerm, kitty), and Herdr's focus moved to the pane beside it. And a session kept in Herdr
//! (`Herdr`): a space named for it, a tab for each window, a core terminal for each pane.

use crate::session::{Kind, What};
use serde_json::{Value, json};

/// Runs a shell command in a new tab named `label`, gone to, in the multiplexer this runs in
/// (Herdr, zellij, WezTerm, kitty; tmux is not asked here): which one did it, or why it could not.
/// None when this runs in none it knows.
pub fn in_tab(cmd: &str, label: &str) -> Option<Result<&'static str, String>> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let run = |argv: &[&str]| -> Result<String, String> {
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};
        let mut command = crate::at::command(Command::new(argv[0]).args(&argv[1..]));
        command.stdin(Stdio::null());
        let out = if argv[0] == "kitten" {
            let mut child = command.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("kitten: {e}"))?;
            let start = Instant::now();
            while child.try_wait().map_err(|e| e.to_string())?.is_none() {
                if start.elapsed() >= Duration::from_secs(2) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("Kitty did not respond. Check its tabs before retrying.".into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            child.wait_with_output()
        } else {
            command.output()
        }.map_err(|e| format!("{}: {e}", argv[0]))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    };
    let (by, done) = if let Some(me) = var("HC_TERMINAL_ID") {
        // Herdr's window shows herdr-core's terminals: the tab goes in the space this terminal is in
        let argv = serde_json::json!(["sh", "-c", cmd]).to_string();
        let mut make = vec!["herdr-app", "do", "tab.new", "--name", label, "--argv", &argv];
        let ls = run(&["herdr-app", "ls"]).unwrap_or_default();
        let space = space_of(&ls, &me);
        // one open for it already (the attach ends its tab with it): gone to, not made again
        if let Some(tab) = space.as_deref().and_then(|sp| tab_named(&ls, sp, label)) {
            return Some(run(&["herdr-app", "do", "tab.select", "--id", &tab]).map(|_| "Herdr"));
        }
        if let Some(sp) = &space {
            make.extend(["--space", sp]);
        }
        ("Herdr", run(&make))
    } else if var("ZELLIJ").is_some() {
        // the new tab's shell is told the command, and ends with it
        ("zellij", run(&["zellij", "action", "new-tab", "--name", label]).and_then(|_| run(&["zellij", "action", "write-chars", &format!("{cmd}\n")])))
    } else if var("WEZTERM_PANE").is_some() {
        let done = run(&["wezterm", "cli", "spawn", "--", "sh", "-c", cmd]).map(|pane| {
            let pane = pane.trim();
            if !pane.is_empty() {
                let _ = run(&["wezterm", "cli", "set-tab-title", "--pane-id", pane, label]);
            }
            String::new()
        });
        ("WezTerm", done)
    } else if let (Some(_), Some(socket)) = (var("KITTY_WINDOW_ID"), var("KITTY_LISTEN_ON")) {
        // An inherited Kitty ID alone cannot tell us whether this terminal reaches Kitty.
        ("kitty", run(&["kitten", "@", "--to", &socket, "launch", "--type=tab", "--tab-title", label, "sh", "-c", cmd]))
    } else {
        return None;
    };
    Some(done.map(|_| by))
}

/// A tab of that name in a space, from `herdr-app ls`.
fn tab_named(ls: &str, space: &str, name: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(ls).ok()?;
    let sp = v["spaces"].as_array()?.iter().find(|sp| sp["id"] == space)?;
    sp["tabs"].as_array()?.iter().find(|t| t["name"] == name).and_then(|t| t["id"].as_str().map(String::from))
}

/// The space a terminal is in, from `herdr-app ls`.
fn space_of(ls: &str, terminal: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(ls).ok()?;
    v["spaces"].as_array()?.iter().find(|sp| sp["tabs"].as_array().into_iter().flatten().any(|t| t["terminals"].as_array().into_iter().flatten().any(|x| x["terminal"] == terminal))).and_then(|sp| sp["id"].as_str().map(String::from))
}

/// Moves Herdr's focus to the pane beside this one, as nvim does at its edge: a label on this
/// terminal that Herdr's nav mod acts on (here or on another machine). False outside Herdr.
pub fn go(direction: &str) -> bool {
    let Ok(me) = std::env::var("HC_TERMINAL_ID") else { return false };
    // here: Herdr moves at once; the label (acted on when its mods next draw) is for one on another machine
    let quiet = || std::process::Stdio::null();
    if crate::at::command(std::process::Command::new("herdr-app").args(["do", "pane.go", "--direction", direction])).stdout(quiet()).stderr(quiet()).status().is_ok_and(|s| s.success()) {
        return true;
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    crate::at::command(std::process::Command::new("hc").args(["label", &me, &format!("nav={direction}.{stamp}")])).stdout(quiet()).stderr(quiet()).status().is_ok_and(|s| s.success())
}

/// Herdr's focus on the pane showing a terminal of hc's.
pub fn focus(terminal: &str) -> Result<(), String> {
    let out = crate::at::command(std::process::Command::new("herdr-app").args(["do", "pane.focus", "--terminal", terminal])).stdin(std::process::Stdio::null()).output().map_err(|e| format!("herdr-app: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

/// A terminal's tab taken away, its program running on (Herdr's park; a sub-agent shows under its parent).
pub fn park(terminal: &str) -> Result<(), String> {
    call("herdr-app", &["do", "terminal.park", "--terminal", terminal]).map(|_| ())
}

/// A terminal with no tab given one again.
pub fn keep(terminal: &str) -> Result<(), String> {
    call("herdr-app", &["do", "terminal.keep", "--terminal", terminal, "--place", "tab"]).map(|_| ())
}

#[cfg(test)]
thread_local! {
    /// What plays herdr-app and hc in a test: each call, by program and its words.
    pub(crate) static FAKE: std::cell::RefCell<Option<Box<dyn FnMut(&str, &[&str]) -> Result<String, String>>>> = const { std::cell::RefCell::new(None) };
}

/// Runs herdr-app or hc: its output, or what it said went wrong.
fn call(bin: &str, args: &[&str]) -> Result<String, String> {
    #[cfg(test)]
    if let Some(r) = FAKE.with(|f| f.borrow_mut().as_mut().map(|f| f(bin, args))) {
        return r;
    }
    let out = crate::at::command(std::process::Command::new(bin).args(args)).stdin(std::process::Stdio::null()).output().map_err(|e| format!("{bin}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let said = if out.stdout.is_empty() { &out.stderr } else { &out.stdout };
        Err(String::from_utf8_lossy(said).trim().to_string())
    }
}

/// A space of Herdr's: a session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub tabs: Vec<Tab>,
}

/// A tab of a space: a window, its terminals its panes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tab {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub terminals: Vec<String>,
}

// Without the Herdr app (a machine with only hc), a session is the core's terminals labelled with
// where they stand: mallee.space its space's name, mallee.tab its tab's. The app on a computer that
// reaches the machine sees the same terminals. A space's id is its name; a tab's, its space's and
// its own joined by a tab character.
const LAYOUT: &str = "mallee.layout";
const SPACE: &str = "mallee.space";
const TAB: &str = "mallee.tab";

/// Sessions kept in Herdr: through the app (`herdr-app do`) for what it arranges and hc for what a
/// terminal does; with no app (`core_only`), as hc's labelled terminals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Herdr {
    pub core_only: bool,
}

impl Herdr {
    /// Herdr here: the app when herdr-app is on PATH, else hc alone.
    pub fn here() -> Herdr {
        let app = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("herdr-app").is_file()));
        Herdr { core_only: !app }
    }

    fn core(self, args: &[&str]) -> Result<String, String> {
        call("hc", args)
    }

    /// A terminal as hc says it, None when there is none.
    fn info(self, t: &str) -> Option<Value> {
        serde_json::from_str(&self.core(&["get", t, "--json"]).ok()?).ok()
    }

    /// Runs a Herdr command with its arguments: what it made.
    fn order(self, command: &str, args: Value) -> Result<Value, String> {
        if self.core_only {
            return self.core_order(command, &args);
        }
        let out = call("herdr-app", &["do", command, &args.to_string()]);
        let made: Value = serde_json::from_str(out.as_deref().unwrap_or_else(|e| e)).unwrap_or(Value::Null);
        if let Some(e) = made["error"].as_str() {
            return Err(e.to_string());
        }
        out.map(|_| made).map_err(|e| format!("{command}: {e}"))
    }

    /// The spaces of this computer; none when Herdr cannot be asked (`try_spaces` says why).
    pub fn spaces(self) -> Vec<Space> {
        self.try_spaces().unwrap_or_default()
    }

    /// The spaces of this computer, or why they could not be listed.
    pub fn try_spaces(self) -> Result<Vec<Space>, String> {
        if self.core_only {
            return self.core_spaces();
        }
        let out = call("herdr-app", &["ls"])?;
        let doc: Value = serde_json::from_str(&out).map_err(|e| format!("herdr-app ls: {e}"))?;
        let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
        Ok(doc["spaces"]
            .as_array()
            .into_iter()
            .flatten()
            // ponytail: this computer's only; a machine's (mallee's On(machine)) when sessions go over ssh
            .filter(|sp| sp["machine"].as_str().unwrap_or_default().is_empty())
            .map(|sp| Space {
                id: s(&sp["id"]),
                name: s(&sp["name"]),
                tabs: sp["tabs"].as_array().into_iter().flatten().map(|t| Tab { id: s(&t["id"]), name: s(&t["name"]), active: t["active"] == true, terminals: t["terminals"].as_array().into_iter().flatten().map(|x| s(&x["terminal"])).collect() }).collect(),
            })
            .collect())
    }

    fn space(self, session: &str) -> Option<Space> {
        self.spaces().into_iter().find(|s| s.name == session)
    }

    /// A window by its name, or its number from 1 in tab order; the front one for "", the first for "^".
    fn tab(self, session: &str, window: &str) -> Option<(Space, Tab)> {
        let s = self.space(session)?;
        let t = match window {
            "" => s.tabs.iter().find(|t| t.active).or(s.tabs.first()),
            "^" => s.tabs.first(),
            w => s.tabs.iter().find(|t| t.name == w).or_else(|| w.parse::<usize>().ok().filter(|n| *n >= 1).and_then(|n| s.tabs.get(n - 1))),
        }?
        .clone();
        Some((s, t))
    }

    /// The terminal a window is said by: its first.
    pub fn window_pane(self, session: &str, window: &str) -> Option<String> {
        self.tab(session, window)?.1.terminals.first().cloned()
    }

    fn first(self, session: &str, window: &str) -> Result<String, String> {
        self.window_pane(session, window).ok_or_else(|| format!("{session} has no window {window:?}"))
    }

    pub fn exists(self, session: &str) -> bool {
        self.space(session).is_some()
    }

    pub fn ensure(self, session: &str, dir: &str) -> Result<(), String> {
        if self.exists(session) {
            return Ok(());
        }
        self.order("space.new", json!({"name": session, "folder": dir, "machine": "", "focus": false})).map(|_| ()).map_err(|e| format!("start session {session}: {e}"))
    }

    pub fn kill(self, session: &str) -> Result<(), String> {
        let Some(s) = self.space(session) else { return Ok(()) };
        self.order("space.close", json!({"id": s.id, "confirmed": true})).map(|_| ())
    }

    pub fn rename(self, session: &str, to: &str) -> Result<(), String> {
        let Some(s) = self.space(session) else { return Ok(()) };
        self.order("space.rename", json!({"id": s.id, "name": to})).map(|_| ())
    }

    /// The space in front in Herdr's window; with no app, this terminal put on the window's (⌃\ lets go).
    pub fn attach(self, session: &str, window: &str) -> Result<(), String> {
        if self.core_only {
            let t = self.first(session, window)?;
            return crate::at::command(std::process::Command::new("hc").args(["attach", &t])).status().map(|_| ()).map_err(|e| format!("hc: {e}"));
        }
        let s = self.space(session).ok_or_else(|| format!("{session} has no session"))?;
        self.order("space.select", json!({"id": s.id}))?;
        if window.is_empty() { Ok(()) } else { self.select_window(session, window) }
    }

    pub fn select_window(self, session: &str, window: &str) -> Result<(), String> {
        let (_, t) = self.tab(session, window).ok_or_else(|| format!("{session} has no window {window:?}"))?;
        self.order("tab.select", json!({"id": t.id})).map(|_| ())
    }

    pub fn windows(self, session: &str) -> Result<Vec<String>, String> {
        Ok(self.try_spaces()?.into_iter().find(|s| s.name == session).map(|s| s.tabs.into_iter().map(|t| t.name).collect()).unwrap_or_default())
    }

    /// The tab's own id, which it keeps wherever it stands.
    pub fn window_id(self, session: &str, window: &str) -> Option<String> {
        self.tab(session, window).map(|(_, t)| t.id)
    }

    /// A tab `window` started in the session's space, unless there is one, running argv (with
    /// `env`, NAME=value, before it), its terminal marked with what it is.
    pub fn start_window(self, session: &str, dir: &str, window: &str, env: Option<&str>, what: Option<&What>, argv: &[String]) -> Result<(), String> {
        if self.windows(session)?.iter().any(|w| w == window) {
            return Ok(());
        }
        let s = self.space(session).ok_or_else(|| format!("{session} has no session"))?;
        let argv: Vec<&str> = env.map(|e| vec!["env", e]).unwrap_or_default().into_iter().chain(argv.iter().map(String::as_str)).collect();
        let made = self.order("tab.new", json!({"space": s.id, "name": window, "folder": dir, "argv": argv, "focus": false})).map_err(|e| format!("start {window} in {session}: {e}"))?;
        if let (Some(t), Some(w)) = (made["terminal"].as_str(), what) {
            let _ = self.mark(t, w);
        }
        Ok(())
    }

    /// What a terminal runs ended, and argv started in a tab of the same name, marked as it was.
    pub fn restart_pane(self, session: &str, pane: &str, dir: &str, env: Option<&str>, argv: &[String]) -> Result<(), String> {
        let s = self.space(session).unwrap_or_default();
        let name = s.tabs.iter().find(|t| t.terminals.iter().any(|x| x == pane)).map(|t| t.name.clone()).ok_or_else(|| format!("{session}: the pane is gone"))?;
        let was = self.info(pane).unwrap_or(Value::Null);
        self.core(&["kill", pane]).map_err(|e| format!("start {} again in {session}: {e}", argv.join(" ")))?;
        let argv: Vec<&str> = env.map(|e| vec!["env", e]).unwrap_or_default().into_iter().chain(argv.iter().map(String::as_str)).collect();
        let made = self.order("tab.new", json!({"space": s.id, "name": name, "folder": dir, "argv": argv, "focus": false}))?;
        if let (Some(t), Some(kind)) = (made["terminal"].as_str(), was["labels"]["mallee.kind"].as_str().and_then(|k| k.parse::<Kind>().ok())) {
            let _ = self.mark(t, &What { kind, label: was["labels"]["mallee.label"].as_str().unwrap_or_default().into() });
        }
        Ok(())
    }

    pub fn kill_window(self, session: &str, window: &str) -> Result<(), String> {
        let Some((_, t)) = self.tab(session, window) else { return Ok(()) };
        self.order("tab.close", json!({"id": t.id, "confirmed": true})).map(|_| ())
    }

    pub fn replace_window(self, session: &str, window: &str, with: &str) -> Result<(), String> {
        self.select_window(session, with)?;
        self.kill_window(session, window)
    }

    /// Whether a window's command has ended: Herdr keeps a finished terminal's screen as it is.
    pub fn ended(self, session: &str, window: &str) -> bool {
        self.window_pane(session, window).and_then(|t| self.info(&t)).is_some_and(|i| i["state"] != "live")
    }

    pub fn name_first_window(self, session: &str, window: &str) -> Result<(), String> {
        let (_, t) = self.tab(session, "^").ok_or_else(|| format!("{session} has no window to name"))?;
        self.order("tab.rename", json!({"id": t.id, "name": window})).map(|_| ())
    }

    pub fn session_panes(self, session: &str) -> Result<Vec<crate::session::Pane>, String> {
        Ok(self.try_spaces()?.into_iter().find(|s| s.name == session).map(|s| self.panes_of(&s)).unwrap_or_default())
    }

    /// Every space's panes, by its name.
    pub fn all_session_panes(self) -> Result<std::collections::BTreeMap<String, Vec<crate::session::Pane>>, String> {
        Ok(self.try_spaces()?.iter().map(|s| (s.name.clone(), self.panes_of(s))).collect())
    }

    /// Whether Herdr is here: the app answering, or with no app, hc.
    pub fn available(self) -> bool {
        if self.core_only { self.core(&["ls", "--json"]).is_ok() } else { call("herdr-app", &["status"]).is_ok() }
    }

    /// A value kept on a window: a label on its first terminal (@mallee_context is mallee.opt.mallee_context).
    pub fn window_option(self, session: &str, window: &str, name: &str) -> Result<String, String> {
        let t = self.first(session, window)?;
        let v = self.info(&t).ok_or_else(|| format!("{session}: cannot read window {window}"))?;
        Ok(v["labels"][option_label(name)].as_str().unwrap_or_default().to_string())
    }

    /// A value kept on a window; "" takes it off.
    pub fn set_window_option(self, session: &str, window: &str, name: &str, value: &str) -> Result<(), String> {
        let t = self.first(session, window)?;
        self.core(&["label", &t, &format!("{}={value}", option_label(name))]).map(|_| ()).map_err(|e| format!("{name}: {e}"))
    }

    fn panes_of(self, s: &Space) -> Vec<crate::session::Pane> {
        let mut panes = vec![];
        for (i, t) in s.tabs.iter().enumerate() {
            for term in &t.terminals {
                let mut p = crate::session::Pane { index: i as u64 + 1, window: t.name.clone(), active: t.active, id: term.clone(), ..Default::default() };
                if let Some(v) = self.info(term) {
                    p.pid = v["foreground"]["pid"].as_u64().unwrap_or(0) as u32;
                    p.title = v["title"].as_str().unwrap_or_default().into();
                    p.command = v["foreground"]["argv"][0].as_str().map(|a| a.rsplit('/').next().unwrap_or(a).to_string()).unwrap_or_default();
                    p.activity = v["status_ms"].as_u64().filter(|ms| *ms > 0).map(|ms| std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms));
                    p.kind = v["labels"]["mallee.kind"].as_str().and_then(|k| k.parse().ok());
                    p.label = v["labels"]["mallee.label"].as_str().unwrap_or_default().into();
                }
                panes.push(p);
            }
        }
        panes
    }

    /// The screen and `back` lines above it; Herdr gives text, never its escapes.
    pub fn capture_back(self, pane: &str, back: u32) -> Result<String, String> {
        self.core(&["read", pane, "--lines", &back.to_string()]).map_err(|e| format!("read {pane}: {e}"))
    }

    /// Types text with no Enter after it, a key at a time: only characters hc has a key for.
    pub fn press(self, pane: &str, text: &str) -> Result<(), String> {
        let keys = text.chars().map(|c| match c {
            ' ' => Ok("space".to_string()),
            c if c.is_ascii_alphanumeric() => Ok(c.to_string()),
            c => Err(format!("press in {pane}: Herdr has no key for {c:?}")),
        });
        let keys = keys.collect::<Result<Vec<_>, _>>()?;
        let mut args = vec!["keys", pane];
        args.extend(keys.iter().map(String::as_str));
        self.core(&args).map(|_| ()).map_err(|e| format!("press in {pane}: {e}"))
    }

    /// Types text into a terminal of the session's, Enter after it when `enter`; one no longer the
    /// session's is refused.
    pub fn answer(self, session: &str, pane: &str, text: &str, enter: bool) -> Result<(), String> {
        let gone = || format!("{session}: the pane that signalled is gone");
        let s = self.space(session).ok_or_else(gone)?;
        if !s.tabs.iter().any(|t| t.terminals.iter().any(|x| x == pane)) {
            return Err(gone());
        }
        if enter {
            return self.core(&["send", pane, text]).map(|_| ());
        }
        let chars: Vec<String> = text.chars().map(String::from).collect();
        let mut args = vec!["keys", pane];
        args.extend(chars.iter().map(String::as_str));
        self.core(&args).map(|_| ())
    }

    /// What a terminal is, kept on it as the labels mallee.kind and mallee.label.
    pub fn mark(self, pane: &str, what: &What) -> Result<(), String> {
        let kind = format!("mallee.kind={}", what.kind.name());
        let label = format!("mallee.label={}", what.label);
        let mut args = vec!["label", pane, &kind];
        if !what.label.is_empty() {
            args.push(&label);
        }
        self.core(&args).map(|_| ()).map_err(|e| format!("mark pane {pane} {}: {e}", what.kind.name()))
    }

    /// The core's terminals mallee lays out, with these labels (k=v) too.
    fn core_terminals(self, labels: &[&str]) -> Vec<String> {
        self.try_core_terminals(labels).unwrap_or_default()
    }

    fn try_core_terminals(self, labels: &[&str]) -> Result<Vec<String>, String> {
        let layout = format!("{LAYOUT}=1");
        let mut args = vec!["ls", "--json", "--label", &layout];
        for l in labels {
            args.extend(["--label", l]);
        }
        let doc: Value = serde_json::from_str(&self.core(&args)?).map_err(|e| format!("hc ls: {e}"))?;
        Ok(doc["terminals"].as_array().into_iter().flatten().filter_map(|t| t["address"].as_str().map(String::from)).collect())
    }

    /// Every space mallee keeps in the core, its tabs in the order their first terminals started.
    fn core_spaces(self) -> Result<Vec<Space>, String> {
        let mut spaces: Vec<Space> = vec![];
        for t in self.try_core_terminals(&[])? {
            let Some(v) = self.info(&t).filter(|v| v["state"] == "live") else { continue };
            let (name, tab) = (v["labels"][SPACE].as_str().unwrap_or_default(), v["labels"][TAB].as_str().unwrap_or_default());
            let i = spaces.iter().position(|s| s.name == name).unwrap_or_else(|| {
                spaces.push(Space { id: name.into(), name: name.into(), tabs: vec![] });
                spaces.len() - 1
            });
            let s = &mut spaces[i];
            let j = s.tabs.iter().position(|tb| tb.name == tab).unwrap_or_else(|| {
                s.tabs.push(Tab { id: format!("{name}\t{tab}"), name: tab.into(), ..Default::default() });
                s.tabs.len() - 1
            });
            s.tabs[j].terminals.push(t);
        }
        Ok(spaces)
    }

    /// `order` without the app: the commands mallee gives, as hc does them.
    fn core_order(self, command: &str, args: &Value) -> Result<Value, String> {
        let s = |k: &str| args[k].as_str().unwrap_or_default().to_string();
        let (space, tab) = s("id").split_once('\t').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or_default();
        let each = |labels: &[&str], f: &dyn Fn(&str) -> Result<(), String>| self.core_terminals(labels).iter().try_for_each(|t| f(t)).map(|_| Value::Null);
        let end = |t: &str| {
            let _ = self.core(&["kill", t]);
            self.core(&["rm", t]).map(|_| ())
        };
        let relabel = |label: String| move |t: &str| self.core(&["label", t, &label]).map(|_| ());
        let (in_space, in_tab) = (format!("{SPACE}={}", s("id")), format!("{SPACE}={space}"));
        let of_tab = format!("{TAB}={tab}");
        match command {
            "space.new" => self.core_start(&s("name"), "1", &s("folder"), &[]),
            "tab.new" => {
                let argv: Vec<String> = args["argv"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(String::from)).collect();
                self.core_start(&s("space"), &s("name"), &s("folder"), &argv)
            }
            "space.close" => each(&[&in_space], &end),
            "tab.close" => each(&[&in_tab, &of_tab], &end),
            "space.rename" => each(&[&in_space], &relabel(format!("{SPACE}={}", s("name")))),
            "tab.rename" => each(&[&in_tab, &of_tab], &relabel(format!("{TAB}={}", s("name")))),
            // nothing is shown here: attach is hc attach
            "space.select" | "tab.select" => Ok(Value::Null),
            _ => Err(format!("{command}: not without the Herdr app")),
        }
    }

    fn core_start(self, space: &str, tab: &str, dir: &str, argv: &[String]) -> Result<Value, String> {
        let (l, sp, tb) = (format!("{LAYOUT}=1"), format!("{SPACE}={space}"), format!("{TAB}={tab}"));
        let mut args = vec!["run", "--bg", "--json", "--no-parent", "--outlive-parent", "--label", &l, "--label", &sp, "--label", &tb];
        if !dir.is_empty() {
            args.extend(["--cwd", dir]);
        }
        if !argv.is_empty() {
            args.push("--");
            args.extend(argv.iter().map(String::as_str));
        }
        let made: Value = serde_json::from_str(&self.core(&args)?).unwrap_or(Value::Null);
        Ok(json!({"terminal": made["address"]}))
    }
}

/// The label a window option is kept as: @mallee_context is mallee.opt.mallee_context.
fn option_label(name: &str) -> String {
    format!("mallee.opt.{}", name.trim_start_matches('@'))
}

/// Whether Herdr holds mallee's sessions on this computer: a space of the app's named mallee-<…>, or,
/// with only hc, terminals laid out as mallee's (an address with a machine in it is another's).
pub fn has_sessions() -> bool {
    let h = Herdr { core_only: false };
    h.spaces().iter().any(|s| s.name.starts_with("mallee-")) || h.core_terminals(&[]).iter().any(|t| !t.contains('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_space_it_is_in() {
        let ls = r#"{"spaces":[{"id":"sp1","tabs":[{"terminals":[{"terminal":"t1"}]}]},{"id":"sp2","tabs":[{"terminals":[]},{"terminals":[{"terminal":"t37"}]}]}]}"#;
        assert_eq!(space_of(ls, "t37").as_deref(), Some("sp2"));
        assert_eq!(space_of(ls, "t9"), None);
        let ls = r#"{"spaces":[{"id":"sp1","tabs":[{"id":"tb1","name":"claude"}]},{"id":"sp2","tabs":[{"id":"tb2","name":"1"},{"id":"tb3","name":"claude"}]}]}"#;
        assert_eq!(tab_named(ls, "sp2", "claude").as_deref(), Some("tb3"));
        assert_eq!(tab_named(ls, "sp2", "grok"), None);
    }

    /// Plays herdr-app and hc for the test's thread: what `answer` says to each call, the calls kept.
    fn fake(answer: impl FnMut(&str, &[&str]) -> Result<String, String> + 'static) -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
        let calls = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
        let kept = calls.clone();
        let mut answer = answer;
        FAKE.with(|f| *f.borrow_mut() = Some(Box::new(move |bin: &str, args: &[&str]| {
            kept.borrow_mut().push(format!("{bin} {}", args.join(" ")));
            answer(bin, args)
        })));
        calls
    }

    const LS: &str = r#"{"spaces":[{"id":"sp1","name":"mallee-bondi","machine":null,"tabs":[
     {"id":"tb1","name":"shell","active":true,"terminals":[{"terminal":"t1"}]},
     {"id":"tb2","name":"claude","active":false,"terminals":[{"terminal":"t2"}]}]},
     {"id":"box/sp2","name":"mallee-bondi","machine":"box","tabs":[]}]}"#;
    const GET: &str = r#"{"title":"✳ fixing","labels":{"mallee.kind":"agent","mallee.label":"claude"},"state":"live","status_ms":1000,"foreground":{"argv":["/usr/bin/claude"],"pid":42}}"#;

    fn app() -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
        fake(|bin, args| match (bin, args[0]) {
            ("herdr-app", "ls") => Ok(LS.into()),
            ("herdr-app", _) => Ok(r#"{"terminal":"t9"}"#.into()),
            (_, "get") => Ok(GET.into()),
            _ => Ok("screen text".into()),
        })
    }

    #[test]
    fn herdr_reads_the_session() {
        let calls = app();
        let h = Herdr { core_only: false };
        assert!(h.exists("mallee-bondi") && !h.exists("mallee-nobody"));
        assert_eq!(h.windows("mallee-bondi").unwrap(), ["shell", "claude"]);
        assert_eq!(h.window_id("mallee-bondi", "2").as_deref(), Some("tb2"));
        assert_eq!(h.window_pane("mallee-bondi", "").as_deref(), Some("t1"));
        assert_eq!(h.window_pane("mallee-bondi", "^").as_deref(), Some("t1"));
        let panes = h.session_panes("mallee-bondi").unwrap();
        assert_eq!((panes[1].index, panes[1].kind, panes[1].label.as_str(), panes[1].command.as_str(), panes[1].id.as_str(), panes[1].pid), (2, Some(Kind::Agent), "claude", "claude", "t2", 42));
        let w = crate::session::windows_with(&panes, |_, _| None);
        assert_eq!((w[1].agent.as_str(), w[1].working), ("fixing", false));
        assert_eq!(h.capture_back("t2", 30).as_deref(), Ok("screen text"));
        assert_eq!(calls.borrow().last().unwrap(), "hc read t2 --lines 30");
        assert!(!h.ended("mallee-bondi", "claude"));
    }

    #[test]
    fn herdr_starts_arranges_and_types() {
        let calls = app();
        let h = Herdr { core_only: false };
        let what = What { kind: Kind::Agent, label: "x".into() };
        h.start_window("mallee-bondi", "/w", "tests", Some("MALLEE_WORKTREE=bondi"), Some(&what), &["go".into(), "test".into()]).unwrap();
        h.start_window("mallee-bondi", "/w", "claude", None, None, &[]).unwrap(); // there already: nothing
        h.select_window("mallee-bondi", "claude").unwrap();
        h.rename("mallee-bondi", "mallee-perth").unwrap();
        h.name_first_window("mallee-bondi", "sh").unwrap();
        h.replace_window("mallee-bondi", "claude", "shell").unwrap();
        h.ensure("mallee-new", "/n").unwrap();
        h.kill("mallee-bondi").unwrap();
        h.press("t2", "2 a").unwrap();
        assert!(h.press("t2", "é").is_err(), "a character hc has no key for is refused, not dropped");
        h.answer("mallee-bondi", "t2", "yes", true).unwrap();
        h.answer("mallee-bondi", "t2", "1", false).unwrap();
        assert!(h.answer("mallee-bondi", "t7", "1", false).is_err(), "a terminal not the session's is refused");
        h.restart_pane("mallee-bondi", "t2", "/w", None, &["claude".into()]).unwrap();
        let said: Vec<String> = calls.borrow().iter().filter(|c| !c.ends_with(" ls") && !c.starts_with("hc get")).cloned().collect();
        assert_eq!(said, [
            r#"herdr-app do tab.new {"space":"sp1","name":"tests","folder":"/w","argv":["env","MALLEE_WORKTREE=bondi","go","test"],"focus":false}"#,
            "hc label t9 mallee.kind=agent mallee.label=x",
            r#"herdr-app do tab.select {"id":"tb2"}"#,
            r#"herdr-app do space.rename {"id":"sp1","name":"mallee-perth"}"#,
            r#"herdr-app do tab.rename {"id":"tb1","name":"sh"}"#,
            r#"herdr-app do tab.select {"id":"tb1"}"#,
            r#"herdr-app do tab.close {"id":"tb2","confirmed":true}"#,
            r#"herdr-app do space.new {"name":"mallee-new","folder":"/n","machine":"","focus":false}"#,
            r#"herdr-app do space.close {"id":"sp1","confirmed":true}"#,
            "hc keys t2 2 space a",
            "hc send t2 yes",
            "hc keys t2 1",
            "hc kill t2",
            r#"herdr-app do tab.new {"space":"sp1","name":"claude","folder":"/w","argv":["claude"],"focus":false}"#,
            "hc label t9 mallee.kind=agent mallee.label=claude",
        ]);
    }

    #[test]
    fn herdrs_error_is_said() {
        fake(|bin, args| match (bin, args[0]) {
            ("herdr-app", "ls") => Ok(LS.into()),
            _ => Err(r#"{"error":"no space sp1"}"#.into()),
        });
        assert_eq!(Herdr { core_only: false }.kill("mallee-bondi"), Err("no space sp1".into()));
        // a listing Herdr could not give is said, not an empty one
        fake(|_, _| Err("herdr-app: connection refused".into()));
        for h in [Herdr { core_only: false }, Herdr { core_only: true }] {
            assert_eq!(h.windows("mallee-bondi"), Err("herdr-app: connection refused".into()));
            assert!(h.session_panes("mallee-bondi").is_err() && h.all_session_panes().is_err());
        }
    }

    #[test]
    fn without_the_app_a_session_is_labelled_terminals() {
        // hc alone: terminal t<i+1> and its labels, None once removed
        let terms = std::rc::Rc::new(std::cell::RefCell::new(Vec::<Option<std::collections::BTreeMap<String, String>>>::new()));
        let t2 = terms.clone();
        let calls = fake(move |_, args| {
            let mut terms = t2.borrow_mut();
            let find = |t: &str| t[1..].parse::<usize>().unwrap() - 1;
            let want: Vec<(&str, &str)> = args.windows(2).filter(|w| w[0] == "--label").filter_map(|w| w[1].split_once('=')).collect();
            Ok(match args[0] {
                "run" => {
                    terms.push(Some(want.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()));
                    format!(r#"{{"address":"t{}"}}"#, terms.len())
                }
                "ls" => {
                    let ts: Vec<String> = terms.iter().enumerate().filter(|(_, l)| l.as_ref().is_some_and(|l| want.iter().all(|(k, v)| l.get(*k).map(String::as_str) == Some(v)))).map(|(i, _)| format!(r#"{{"address":"t{}"}}"#, i + 1)).collect();
                    format!(r#"{{"terminals":[{}]}}"#, ts.join(","))
                }
                "get" => json!({"state": "live", "labels": terms[find(args[1])]}).to_string(),
                "label" => {
                    let (k, v) = args[2].split_once('=').unwrap();
                    terms[find(args[1])].as_mut().unwrap().insert(k.into(), v.into());
                    "{}".into()
                }
                "rm" => {
                    terms[find(args[1])] = None;
                    "{}".into()
                }
                _ => "{}".into(),
            })
        });
        let h = Herdr { core_only: true };
        h.ensure("mallee-bondi", "/w").unwrap();
        h.start_window("mallee-bondi", "/w", "tests", Some("MALLEE_WORKTREE=bondi"), None, &["go".into(), "test".into()]).unwrap();
        assert_eq!(h.windows("mallee-bondi").unwrap(), ["1", "tests"]);
        assert!(calls.borrow().iter().any(|c| c.ends_with("--label mallee.tab=tests --cwd /w -- env MALLEE_WORKTREE=bondi go test")));
        h.rename("mallee-bondi", "mallee-perth").unwrap();
        assert!(!h.exists("mallee-bondi") && h.exists("mallee-perth"));
        h.kill_window("mallee-perth", "tests").unwrap();
        assert_eq!(h.windows("mallee-perth").unwrap(), ["1"]);
        h.kill("mallee-perth").unwrap();
        assert!(!h.exists("mallee-perth"));
    }
}
