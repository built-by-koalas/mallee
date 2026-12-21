//! mallee-mux: the terminal multiplexers coding agents run in, for Mallee and anything else that
//! runs them. One `Mux` says which; each operation on a pane is one match over them, so what calls
//! this never knows tmux from Herdr.
//!
//!   tmux   tmux's panes (%12), labelled by their user options (@key)
//!   hc     herdr-core's terminals (t5f) through its `hc` command: what Herdr's window shows
//!   kitty  kitty's windows (7), through its remote control; labelled by their user vars
//!   ghostty  Ghostty's terminals, through its AppleScript; no screen read, no labels
//!   rex    rex's blocks (block:…), through its `rex` command; no labels
//!   herdr  the multiplexer a program is shown in: a tab beside it, Herdr's focus moved
//!   session  a session's windows told apart: what each is for, what its agent says it does
//!
//! Beside panes, whole sessions (a worktree's: tmux's session, Herdr's space) and their windows
//! (tmux's windows, Herdr's tabs): said by the session's name and the window's
//! name or number.
//!
//! A new multiplexer is a module like tmux's, and an arm in each match below.

pub mod at;
pub mod ghostty;
pub mod hc;
pub mod herdr;
pub mod kitty;
pub mod rex;
pub mod session;
pub mod tmux;

use herdr::Herdr;
use session::What;
use std::collections::BTreeMap;

/// A multiplexer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mux {
    Tmux,
    /// herdr-core's terminals, through `hc`
    Hc,
    /// kitty's windows, through `kitten @`
    Kitty,
    /// Ghostty's terminals, through AppleScript (macOS)
    Ghostty,
    /// rex's blocks, through `rex`
    Rex,
}

/// A pane, as the multiplexer lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pane {
    /// what every operation takes: tmux's %12, hc's t5f, mallee's worktree:window
    pub id: String,
    /// where it was opened: tmux's session, mallee's worktree; "" in hc's (a terminal nests under the
    /// one it was started from)
    pub place: String,
    /// its window's number, 0 where there are none
    pub window: u64,
    pub pid: u32,
    /// Current directory and process liveness when included in the pane listing.
    pub cwd: String,
    pub alive: Option<bool>,
    /// its window's name, "" where there are none
    pub name: String,
    pub title: String,
    /// someone is looking at it now (as far as the multiplexer says)
    pub watched: bool,
    /// the labels asked for, "" for one it has not
    pub labels: BTreeMap<String, String>,
}

/// A word as a shell takes it: as it is where nothing in it is special, else in single quotes.
pub fn quote(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:@%+,".contains(c)) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

impl std::str::FromStr for Mux {
    type Err = String;
    fn from_str(s: &str) -> Result<Mux, String> {
        match s {
            "tmux" => Ok(Mux::Tmux),
            "hc" => Ok(Mux::Hc),
            "kitty" => Ok(Mux::Kitty),
            "ghostty" => Ok(Mux::Ghostty),
            "rex" => Ok(Mux::Rex),
            _ => Err(format!("no multiplexer {s}: tmux, hc, kitty, ghostty or rex")),
        }
    }
}

impl Mux {
    /// The multiplexer this runs in: tmux when in it; else Herdr's terminals, rex, kitty or Ghostty
    /// when in one of them (as each tells its programs); else tmux.
    pub fn here() -> Mux {
        Mux::from_env(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
    }

    /// here's choice, from which of the terminals' variables are set.
    fn from_env(set: impl Fn(&str) -> bool) -> Mux {
        // kitty only where it can be reached (KITTY_LISTEN_ON: remote control is on); Ghostty, which
        // cannot read a screen and asks macOS for leave to be driven, only when named (--mux ghostty)
        match () {
            _ if set("TMUX") => Mux::Tmux,
            _ if set("HC_TERMINAL_ID") => Mux::Hc,
            _ if set("REX_BLOCK") => Mux::Rex,
            _ if set("KITTY_WINDOW_ID") && set("KITTY_LISTEN_ON") => Mux::Kitty,
            _ => Mux::Tmux,
        }
    }

    /// What this multiplexer cannot do, said.
    fn cannot(self, what: &str) -> String {
        format!("{what}: not supported by {}", self.name())
    }

    pub fn name(self) -> &'static str {
        match self {
            Mux::Tmux => "tmux",
            Mux::Hc => "hc",
            Mux::Kitty => "kitty",
            Mux::Ghostty => "ghostty",
            Mux::Rex => "rex",
        }
    }

    /// The pane this runs in, "" in none: tmux's $TMUX_PANE, hc's $HC_TERMINAL_ID; mallee's windows
    /// are told nothing, so their own program says.
    pub fn this_pane(self) -> String {
        let var = |k| std::env::var(k).unwrap_or_default();
        match self {
            Mux::Tmux => var("TMUX_PANE"),
            Mux::Hc => var("HC_TERMINAL_ID"),
            Mux::Kitty => var("KITTY_WINDOW_ID"),
            Mux::Rex => var("REX_BLOCK"),
            // Ghostty tells a terminal no id of its own
            Mux::Ghostty => String::new(),
        }
    }

    /// Starts a command in a new pane, in `cwd`, labelled: which pane. `place` is tmux's session
    /// (made when there is none) and mallee's worktree ("" the one `cwd` is in); hc's terminal nests
    /// under the one it is started from. `name` names its window, where there are windows.
    pub fn open(self, place: &str, name: &str, cwd: &str, labels: &[(&str, &str)], argv: &[String]) -> Result<String, String> {
        let id = match self {
            Mux::Tmux => tmux::open(place, cwd, name, argv)?,
            Mux::Hc => return hc::open(cwd, &labels.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>(), argv),
            Mux::Kitty => return kitty::open(name, cwd, labels, argv),
            Mux::Ghostty | Mux::Rex if !labels.is_empty() => return Err(self.cannot("labels")),
            Mux::Ghostty => ghostty::open(cwd, argv)?,
            Mux::Rex => rex::open(place, name, cwd, argv)?,
        };
        for (k, v) in labels {
            self.label(&id, k, v);
        }
        Ok(id)
    }

    /// Starts a command in a new pane beside `pane` (to its right), in `cwd`: which pane.
    pub fn split(self, pane: &str, cwd: &str, argv: &[String]) -> Result<String, String> {
        match self {
            Mux::Tmux => tmux::split(pane, cwd, argv),
            Mux::Kitty => kitty::split(pane, cwd, argv),
            Mux::Ghostty => ghostty::split(pane, cwd, argv),
            Mux::Rex => rex::split(pane, cwd, argv),
            // ponytail: Herdr's pane.split and mallee's windows have no split said back yet; add when one is needed
            Mux::Hc => Err(self.cannot("split")),
        }
    }

    /// Shows the pane and puts the keyboard on it.
    pub fn focus(self, pane: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::focus(pane),
            Mux::Hc => herdr::focus(pane),
            Mux::Kitty => kitty::focus(pane),
            Mux::Ghostty => ghostty::focus(pane),
            Mux::Rex => rex::focus(pane),
        }
    }

    /// Takes the pane out of sight, its program running on: no tab of its own until `show`.
    pub fn hide(self, pane: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::hide(pane),
            Mux::Hc => herdr::park(pane),
            // ponytail: mallee's windows are found by their session's tabs, so one hidden is lost to mallee; add when mallee keeps hidden windows
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("hide")),
        }
    }

    /// A hidden pane given its tab again (tmux: in the session it was hidden from; Herdr: a new tab).
    pub fn show(self, pane: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::show(pane),
            Mux::Hc => herdr::keep(pane),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("show")),
        }
    }

    /// Two panes change places.
    pub fn swap(self, a: &str, b: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::swap(a, b),
            Mux::Rex => rex::swap(a, b),
            // ponytail: Herdr's pane.swap takes its panes, not terminals; add when one is needed
            Mux::Hc | Mux::Kitty | Mux::Ghostty => Err(self.cannot("swap")),
        }
    }

    /// Ends the pane and its program.
    pub fn close(self, pane: &str) {
        match self {
            Mux::Tmux => tmux::close(pane),
            Mux::Hc => hc::close(pane),
            Mux::Kitty => kitty::close(pane),
            Mux::Ghostty => ghostty::close(pane),
            Mux::Rex => rex::close(pane),
        }
    }

    /// What the pane shows, as text.
    pub fn capture(self, pane: &str) -> String {
        match self {
            Mux::Tmux => tmux::capture(pane),
            Mux::Hc => hc::capture(pane),
            Mux::Kitty => kitty::capture_back(pane, false, 0).unwrap_or_default(),
            Mux::Rex => rex::capture_back(pane, false, 0).unwrap_or_default(),
            // Ghostty reads no screen out: nothing, as for a pane that is gone
            Mux::Ghostty => String::new(),
        }
    }

    /// The first screen and each change until the pane is gone or a send fails.
    /// Use `watch_while` to stop reading even if the screen stays unchanged.
    // ponytail: read again and compared, on every multiplexer alike; a push stream (tmux's control
    // mode, Herdr's attach) when reading again falls short
    pub fn watch(self, pane: &str, every: std::time::Duration) -> std::sync::mpsc::Receiver<String> {
        self.watch_while(pane, every, || true)
    }

    /// Stops as soon as the pane is no longer wanted, even when it has no new screen to send.
    pub fn watch_while(self, pane: &str, every: std::time::Duration, wanted: impl Fn() -> bool + Send + 'static) -> std::sync::mpsc::Receiver<String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let pane = pane.to_string();
        std::thread::spawn(move || {
            // a program kept open to read through, where the multiplexer has one; else one started a read
            let (mut hc, mut tmux) = (None, None);
            match self {
                Mux::Hc => hc = hc::Connection::open(),
                // Here capture already uses the process's shared client, detached by let_go.
                Mux::Tmux if !at::At::now().is_here() => tmux = tmux::Control::open(),
                _ => {}
            }
            let mut seen = None;
            while wanted() {
                let kept = match (&mut hc, &mut tmux) {
                    (Some(c), _) => c.read(&pane),
                    (_, Some(c)) => c.capture(&pane),
                    _ => None,
                };
                let screen = kept.unwrap_or_else(|| self.capture(&pane));
                // a pane gone reads as nothing: asked only then
                if screen.is_empty() && !self.there(&pane) {
                    return;
                }
                if seen.as_ref() != Some(&screen) {
                    if tx.send(screen.clone()).is_err() {
                        return;
                    }
                    seen = Some(screen);
                }
                std::thread::sleep(every);
            }
        });
        rx
    }

    /// Presses keys, by tmux's names: Enter, Escape, C-c, Down.
    pub fn keys(self, pane: &str, keys: &[&str]) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::keys(pane, keys),
            Mux::Hc => hc::keys(pane, keys),
            Mux::Kitty => kitty::keys(pane, keys),
            Mux::Ghostty => ghostty::keys(pane, keys),
            Mux::Rex => rex::keys(pane, keys),
        }
    }

    /// Types a message into the pane's agent (claude, codex…: each takes it its own way) and sends it.
    pub fn say(self, pane: &str, agent: &str, text: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::say(pane, agent, text),
            Mux::Hc => hc::say(pane, agent, text),
            Mux::Kitty => kitty::say(pane, agent, text),
            Mux::Ghostty => ghostty::say(pane, agent, text),
            Mux::Rex => rex::say(pane, agent, text),
        }
    }

    /// Labels a pane: its `key` is `value`.
    pub fn label(self, pane: &str, key: &str, value: &str) {
        let _ = self.try_label(pane, key, value);
    }

    /// `label`, saying what went wrong: Ghostty and rex keep no labels.
    pub fn try_label(self, pane: &str, key: &str, value: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => {
                tmux::label(pane, key, value);
                Ok(())
            }
            Mux::Hc => {
                hc::label(pane, key, value);
                Ok(())
            }
            Mux::Kitty => kitty::label(pane, key, value),
            Mux::Ghostty | Mux::Rex => Err(self.cannot("labels")),
        }
    }

    /// A pane's label, "" when it has none.
    pub fn labelled(self, pane: &str, key: &str) -> String {
        match self {
            Mux::Tmux => tmux::labelled(pane, key),
            Mux::Hc => hc::labelled(pane, key),
            Mux::Kitty => kitty::labelled(pane, key),
            Mux::Ghostty | Mux::Rex => String::new(),
        }
    }

    /// Takes a pane's label off.
    pub fn unlabel(self, pane: &str, key: &str) {
        match self {
            Mux::Tmux => tmux::unlabel(pane, key),
            Mux::Hc | Mux::Kitty | Mux::Ghostty | Mux::Rex => self.label(pane, key, ""),
        }
    }

    /// `try_panes`, none when they could not be listed.
    pub fn panes(self, only: Option<(&str, &str)>, keys: &[&str]) -> Vec<Pane> {
        self.try_panes(only, keys).unwrap_or_default()
    }

    /// The panes it reaches, with the labels `keys` read: only those labelled `only` (key, value)
    /// when given; what went wrong when they could not be listed (its program, or the prefix
    /// before it, failing). Without `only`, hc gets every terminal one by one: give it there.
    pub fn try_panes(self, only: Option<(&str, &str)>, keys: &[&str]) -> Result<Vec<Pane>, String> {
        let mut keys = keys.to_vec();
        if let Some((k, _)) = only.filter(|(k, _)| !keys.contains(k)) {
            keys.push(k);
        }
        let all = match self {
            Mux::Tmux => tmux::panes(&keys),
            Mux::Hc => hc::panes(only, &keys),
            Mux::Kitty => kitty::panes(&keys),
            Mux::Ghostty => ghostty::panes(&keys),
            Mux::Rex => rex::panes(&keys),
        }?;
        Ok(all.into_iter().filter(|p| only.is_none_or(|(k, v)| p.labels.get(k).is_some_and(|l| l == v))).collect())
    }

    /// The pane's title, as its program set it; None when the pane is gone.
    pub fn title(self, pane: &str) -> Option<String> {
        match self {
            Mux::Tmux => tmux::title(pane),
            Mux::Hc => hc::get(pane).map(|v| v["title"].as_str().unwrap_or_default().to_string()),
            Mux::Kitty => kitty::title(pane),
            Mux::Ghostty => ghostty::title(pane),
            Mux::Rex => rex::title(pane),
        }
    }

    /// Whether the terminal says its program is at work: Herdr follows what runs in its terminals (a
    /// coding agent's turn); None where the multiplexer does not say (tmux, kitty…).
    pub fn working(self, pane: &str) -> Option<bool> {
        let t = match self {
            Mux::Hc => pane.to_string(),
            _ => return None,
        };
        let v = hc::get(&t)?;
        v["status"]["state"].as_str().map(|s| s == "working")
    }

    /// Whether the pane's program still runs.
    pub fn alive(self, pane: &str) -> bool {
        match self {
            Mux::Tmux => tmux::alive(pane),
            Mux::Hc => hc::alive(pane),
            // a window of mallee's goes when its program ends
            Mux::Kitty => kitty::alive(pane),
            Mux::Rex => rex::alive(pane),
            // ponytail: Ghostty says no process; there, as far as it says, is alive
            Mux::Ghostty => ghostty::there(pane),
        }
    }

    /// Whether the pane is still there (closed, it is gone; its program ended, it may stay).
    pub fn there(self, pane: &str) -> bool {
        match self {
            Mux::Tmux => tmux::there(pane),
            Mux::Hc => hc::there(pane),
            Mux::Kitty => kitty::there(pane),
            Mux::Ghostty => ghostty::there(pane),
            Mux::Rex => rex::there(pane),
        }
    }

    /// The process the pane runs (its shell, or the program it was opened with); None when it cannot say.
    pub fn pid(self, pane: &str) -> Option<u32> {
        let n = match self {
            Mux::Tmux => tmux::run(&["display", "-p", "-t", pane, "#{pane_pid}"]).ok()?.trim().parse().ok(),
            Mux::Hc => hc::get(pane)?["pid"].as_u64().map(|p| p as u32),
            Mux::Kitty => kitty::pid(pane),
            Mux::Rex => rex::pid(pane),
            // ponytail: Ghostty's scripting says no pid
            Mux::Ghostty => None,
        };
        n.filter(|p| *p > 0)
    }

    /// The folder the pane is in now, "" when it cannot say.
    pub fn cwd(self, pane: &str) -> String {
        match self {
            Mux::Tmux => tmux::cwd(pane),
            Mux::Hc => hc::cwd(pane),
            Mux::Kitty => kitty::cwd(pane),
            Mux::Ghostty => ghostty::cwd(pane),
            Mux::Rex => rex::cwd(pane),
        }
    }

    // A session, by its name (mallee's: mallee-<worktree>; mallee's windows: the worktree), and its windows.

    pub fn exists(self, session: &str) -> bool {
        match self {
            Mux::Tmux => tmux::exists(session),
            Mux::Hc => Herdr::here().exists(session),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => false,
        }
    }

    /// The session there, in `dir`; in tmux its first pane a login `shell` (by name), marked a shell's.
    pub fn ensure(self, session: &str, dir: &str, shell: Option<&str>) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::ensure(session, dir, shell),
            Mux::Hc => Herdr::here().ensure(session, dir),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("ensure")),
        }
    }

    /// The session gone, and in tmux the popups opened on it; none there is no error.
    pub fn kill(self, session: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::kill(session),
            Mux::Hc => Herdr::here().kill(session),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("kill")),
        }
    }

    pub fn rename(self, session: &str, to: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::rename(session, to),
            Mux::Hc => Herdr::here().rename(session, to),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("rename")),
        }
    }

    /// When the session was started; None when there is none, or the multiplexer keeps no age (Herdr).
    pub fn created(self, session: &str) -> Option<std::time::SystemTime> {
        match self {
            Mux::Tmux => tmux::created(session),
            Mux::Hc | Mux::Kitty | Mux::Ghostty | Mux::Rex => None,
        }
    }

    /// The session shown in this terminal (tmux: this process becomes its client) or in front
    /// (Herdr's window); with `window`, that window of it.
    pub fn attach(self, session: &str, window: &str) -> Result<(), String> {
        match self {
            Mux::Tmux if window.is_empty() => tmux::attach(session),
            Mux::Tmux => tmux::select_window(session, window).and_then(|_| tmux::attach(session)),
            Mux::Hc => Herdr::here().attach(session, window),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("attach")),
        }
    }

    /// Attached through a view of its own: the session's windows at its own size and its own front
    /// window (tmux); Herdr is one window of every screen, so it brings the session in front.
    pub fn attach_view(self, session: &str, view: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::attach_view(session, view),
            Mux::Hc => Herdr::here().attach(session, ""),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("attach a view")),
        }
    }

    /// The session's windows, but an editor's, shown here for a while (tmux); Herdr brings it in front.
    pub fn attach_popup(self, session: &str, dir: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::attach_popup(session, dir),
            Mux::Hc => Herdr::here().ensure(session, dir).and_then(|_| Herdr::here().attach(session, "")),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("attach a popup")),
        }
    }

    /// The session's front window `window`.
    pub fn select_window(self, session: &str, window: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::select_window(session, window),
            Mux::Hc => Herdr::here().select_window(session, window),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("select a window")),
        }
    }

    /// The session's windows, by name; none for no such session; what went wrong when they could
    /// not be listed.
    pub fn windows(self, session: &str) -> Result<Vec<String>, String> {
        match self {
            Mux::Tmux => tmux::windows(session),
            Mux::Hc => Herdr::here().windows(session),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Ok(vec![]),
        }
    }

    pub fn has_window(self, session: &str, window: &str) -> bool {
        self.windows(session).is_ok_and(|ws| ws.iter().any(|w| w == window))
    }

    /// The window's own id (tmux's @12, Herdr's tab), kept wherever it stands; None when there is none.
    pub fn window_id(self, session: &str, window: &str) -> Option<String> {
        match self {
            Mux::Tmux => tmux::window_id(session, window),
            Mux::Hc => Herdr::here().window_id(session, window),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => None,
        }
    }

    /// The pane a window is said by, for the pane operations; None when there is no such window.
    pub fn window_pane(self, session: &str, window: &str) -> Option<String> {
        match self {
            Mux::Tmux => tmux::window_pane(session, window),
            Mux::Hc => Herdr::here().window_pane(session, window),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => None,
        }
    }

    /// A window started in the session (made first when there is none), unless there is one of that
    /// name: in `dir`, running argv with `env` (NAME=value) in its environment, marked with `what`.
    pub fn start_window(self, session: &str, dir: &str, window: &str, env: Option<&str>, what: Option<&What>, argv: &[String]) -> Result<(), String> {
        self.ensure(session, dir, None)?;
        match self {
            Mux::Tmux => tmux::start_window(session, dir, window, env, what, argv),
            Mux::Hc => Herdr::here().start_window(session, dir, window, env, what, argv),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("start a window")),
        }
    }

    /// What a pane of the session runs ended, and argv started in its place, in `dir` with `env`.
    pub fn restart_pane(self, session: &str, pane: &str, dir: &str, env: Option<&str>, argv: &[String]) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::restart_pane(pane, dir, env, argv),
            Mux::Hc => Herdr::here().restart_pane(session, pane, dir, env, argv),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("restart a pane")),
        }
    }

    /// A window closed, if there is one.
    pub fn kill_window(self, session: &str, window: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::kill_window(session, window),
            Mux::Hc => Herdr::here().kill_window(session, window),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("close a window")),
        }
    }

    /// A window closed and `with` put in front in its place (in tmux, in each view of it too).
    pub fn replace_window(self, session: &str, window: &str, with: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::replace_window(session, window, with),
            Mux::Hc => Herdr::here().replace_window(session, window, with),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("replace a window")),
        }
    }

    /// A window kept, with what its command printed, once the command ends (Herdr always keeps it).
    pub fn keep_on_exit(self, session: &str, window: &str, keep: bool) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::keep_on_exit(session, window, keep),
            Mux::Hc => Ok(()),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("keep a window")),
        }
    }

    /// Whether the command of a window kept on exit has ended.
    pub fn ended(self, session: &str, window: &str) -> bool {
        match self {
            Mux::Tmux => tmux::ended(session, window),
            Mux::Hc => Herdr::here().ended(session, window),
            // a window of mallee's goes when its program ends
            Mux::Kitty | Mux::Ghostty | Mux::Rex => false,
        }
    }

    pub fn name_first_window(self, session: &str, window: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::name_first_window(session, window),
            Mux::Hc => Herdr::here().name_first_window(session, window),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("name a window")),
        }
    }

    /// The session's panes, with what runs in each, its kind and title.
    pub fn session_panes(self, session: &str) -> Result<Vec<session::Pane>, String> {
        match self {
            Mux::Tmux => tmux::session_panes(session),
            Mux::Hc => Herdr::here().session_panes(session),
            // ponytail: mallee window ls says names, numbers and pids only
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Ok(vec![]),
        }
    }

    /// Every session's panes, by its name.
    pub fn all_session_panes(self) -> Result<BTreeMap<String, Vec<session::Pane>>, String> {
        match self {
            Mux::Tmux => tmux::all_session_panes(),
            Mux::Hc => Herdr::here().all_session_panes(),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Ok(BTreeMap::new()),
        }
    }

    /// Whether the multiplexer is here to run (tmux installed; Herdr answering).
    pub fn available(self) -> bool {
        match self {
            Mux::Tmux => tmux::available(),
            Mux::Hc => Herdr::here().available(),
            Mux::Kitty => kitty::run(&["ls"]).is_ok(),
            Mux::Ghostty => cfg!(target_os = "macos") && std::path::Path::new("/Applications/Ghostty.app").exists(),
            Mux::Rex => rex::run(&["whoami", "--json"]).is_ok(),
        }
    }

    /// A value kept on a window (tmux's window option; Herdr's label mallee.opt.<name>), "" for none.
    pub fn window_option(self, session: &str, window: &str, name: &str) -> Result<String, String> {
        match self {
            Mux::Tmux => tmux::window_option(session, window, name),
            Mux::Hc => Herdr::here().window_option(session, window, name),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("window options")),
        }
    }

    /// A value kept on a window; "" takes it off.
    pub fn set_window_option(self, session: &str, window: &str, name: &str, value: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::set_window_option(session, window, name, value),
            Mux::Hc => Herdr::here().set_window_option(session, window, name, value),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("window options")),
        }
    }

    /// The session's windows told apart, `app` naming the app a pane runs (see `session::windows_with`).
    pub fn windows_of(self, session: &str, app: impl Fn(&str, &str) -> Option<(String, bool)>) -> Result<Vec<session::Window>, String> {
        Ok(session::windows_with(&self.session_panes(session)?, app))
    }

    /// What a pane shows, `back` lines above it too; with tmux's colour escapes when `escapes`
    /// (Herdr gives text only).
    pub fn capture_back(self, pane: &str, escapes: bool, back: u32) -> Result<String, String> {
        match self {
            Mux::Tmux => tmux::capture_back(pane, escapes, back),
            Mux::Hc => Herdr::here().capture_back(pane, back),
            Mux::Kitty => kitty::capture_back(pane, escapes, back),
            Mux::Rex => rex::capture_back(pane, escapes, back),
            Mux::Ghostty => Err(self.cannot("read a screen")),
        }
    }

    /// Types text with no Enter after it: a digit that picks an agent's answer from its menu.
    pub fn press(self, pane: &str, text: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::press(pane, text),
            Mux::Hc => Herdr::here().press(pane, text),
            Mux::Kitty => kitty::press(pane, text),
            Mux::Rex => rex::press(pane, text),
            Mux::Ghostty => ghostty::paste(pane, text),
        }
    }

    /// Pastes text, a line break in it no Enter, and presses nothing after.
    pub fn paste(self, pane: &str, text: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::paste(pane, text),
            // hc's send always presses Enter after its paste
            Mux::Kitty => kitty::paste(pane, text),
            Mux::Rex => rex::paste(pane, text),
            Mux::Ghostty => ghostty::paste(pane, text),
            Mux::Hc => Err(self.cannot("paste without Enter")),
        }
    }

    /// Types text into a pane of the session, Enter after when `enter`; a pane no longer the
    /// session's is refused (its id may have gone to something else).
    pub fn answer(self, session: &str, pane: &str, text: &str, enter: bool) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::answer(session, pane, text, enter),
            Mux::Hc => Herdr::here().answer(session, pane, text, enter),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("answer")),
        }
    }

    /// mallee's look on the session and its windows, `right` its status line's right (see
    /// `tmux::quiet_status`); Herdr's app draws its own.
    pub fn style(self, session: &str, right: &str) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::style(session, right),
            Mux::Hc => Ok(()),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => Err(self.cannot("style")),
        }
    }

    /// What a pane is, kept on it (tmux's @mallee_kind, @mallee_label; Herdr's mallee.kind, mallee.label).
    pub fn mark(self, pane: &str, what: &What) -> Result<(), String> {
        match self {
            Mux::Tmux => tmux::mark(pane, what),
            Mux::Hc => Herdr::here().mark(pane, what),
            Mux::Kitty => self.try_label(pane, "mallee_kind", what.kind.name()).and_then(|_| self.try_label(pane, "mallee_label", &what.label)),
            Mux::Ghostty | Mux::Rex => Err(self.cannot("mark")),
        }
    }

    /// The socket a sandboxed program in a pane needs, to reach the multiplexer; None where it is
    /// reached otherwise (mallee's, over its own command).
    pub fn socket(self) -> Option<String> {
        match self {
            Mux::Tmux => Some(tmux::socket()),
            Mux::Hc => Some(hc::socket()),
            Mux::Kitty => kitty::socket(),
            Mux::Rex => Some(rex::socket()),
            // Ghostty is reached by Apple events, no socket
            Mux::Ghostty => None,
        }
    }

    /// Why the multiplexer cannot be reached from here, when a sandbox shuts it out.
    pub fn shut_out(self) -> Option<String> {
        match self {
            Mux::Tmux => tmux::shut_out(),
            Mux::Hc => hc::shut_out(),
            Mux::Kitty | Mux::Ghostty | Mux::Rex => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_as_a_shell_takes_it() {
        assert_eq!(quote("a/b-c.d"), "a/b-c.d");
        assert_eq!(quote("it's x"), "'it'\\''s x'");
        assert_eq!(quote(""), "''");
    }

    #[test]
    fn named_and_back() {
        for m in [Mux::Tmux, Mux::Hc, Mux::Kitty, Mux::Ghostty, Mux::Rex] {
            assert_eq!(m.name().parse::<Mux>(), Ok(m));
        }
        assert!("zellij".parse::<Mux>().is_err());
    }
}

#[cfg(test)]
mod here_tests {
    use super::Mux;

    #[test]
    fn here_is_kitty_only_where_it_can_be_reached_and_never_ghostty_unasked() {
        let with = |vars: &[&str]| Mux::from_env(|k| vars.contains(&k));
        assert_eq!(with(&["KITTY_WINDOW_ID"]), Mux::Tmux);
        assert_eq!(with(&["KITTY_WINDOW_ID", "KITTY_LISTEN_ON"]), Mux::Kitty);
        assert_eq!(with(&["TMUX", "KITTY_WINDOW_ID", "KITTY_LISTEN_ON"]), Mux::Tmux);
        assert_eq!(with(&["GHOSTTY_RESOURCES_DIR"]), Mux::Tmux);
        assert_eq!(with(&["REX_BLOCK"]), Mux::Rex);
    }
}
