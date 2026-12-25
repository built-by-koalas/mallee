//! Shells, `mallee run` jobs and previews as tabs over the main pane, or one beside the thread; the
//! checkout's jobs in the status line and its popup. A shell is a tmux session of its own in the thread's
//! checkout, on the thread's machine. A job tab closed is only hidden: the job keeps running.
mod screen;
use std::path::Path;
use std::time::{Duration, Instant};

use mallee::web::terminal::{self, Shared};
use mallee::job::{Job, Status};
use mallee::places::host_label;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use sha2::{Digest, Sha256};

use crate::tabs::{Strip, Tab};
use crate::{App, Hit, tmux, view};

const DIM: Style = Style::new().fg(Color::Indexed(246));

/// What a click on a terminal, job or preview tab, or a row of the jobs popup, does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// the shown tab's terminal in front, to type in (a preview: its page in the browser)
    Attach,
    /// the keys back from the shell to the thread
    Leave,
    /// Ctrl-C to the shown job
    Stop,
    /// the shown tab put away: beside the thread, closed there; a job tab, hidden
    Hide,
    /// Ctrl-C to the popup's i-th job
    StopRow(usize),
    Open(u16),
    Copy(u16),
}

/// The last screen read from a tab's pane, read again at most a few times a second.
#[derive(Default)]
pub struct Screen {
    of: String,
    at: Option<Instant>,
    lines: Vec<String>,
    disconnected: bool,
}

impl Screen {
    fn refresh(&mut self, output: Result<String, String>, keep: bool) {
        self.at = Some(Instant::now());
        self.disconnected = keep && output.is_err();
        if self.disconnected { return; }
        self.lines = output.unwrap_or_else(|e| e).lines().map(String::from).collect();
        while self.lines.last().is_some_and(|l| l.trim().is_empty()) { self.lines.pop(); }
    }
}

/// The shell that has the keys, while it is on the screen.
pub struct Typing {
    pub(super) session: String,
    /// when a key last went to it: read at once for a while after
    pub(super) at: Instant,
    /// the room it was last given
    pub(super) size: (u16, u16),
    /// its cursor, as last drawn; None when it was not
    pub(super) cursor: Option<Position>,
}

/// A key as `tmux send-keys` is told it. None for one it has no name for.
fn tmux_key(key: KeyEvent) -> Option<Vec<String>> {
    let mods = key.modifiers;
    let held = |shift: bool| [(KeyModifiers::CONTROL, "C-"), (KeyModifiers::ALT, "M-"), (KeyModifiers::SHIFT, "S-")].into_iter()
        .filter(|(m, _)| mods.contains(*m) && (shift || *m != KeyModifiers::SHIFT)).map(|(_, s)| s).collect::<String>();
    let name = match key.code {
        KeyCode::Char(c) => {
            // tmux takes a ; at an argument's end for its own
            let c = match c { ';' => "\\;".to_string(), c => c.to_string() };
            if !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) { return Some(vec!["-l".into(), "--".into(), c]); }
            return Some(vec!["--".into(), format!("{}{}", held(false), if c == " " { "Space" } else { &c })]);
        }
        KeyCode::Enter => "Enter",
        KeyCode::Tab => "Tab",
        KeyCode::BackTab => return Some(vec!["BTab".into()]),
        KeyCode::Backspace => "BSpace",
        KeyCode::Delete => "DC",
        KeyCode::Insert => "IC",
        KeyCode::Esc => "Escape",
        KeyCode::Up => "Up",
        KeyCode::Down => "Down",
        KeyCode::Left => "Left",
        KeyCode::Right => "Right",
        KeyCode::Home => "Home",
        KeyCode::End => "End",
        KeyCode::PageUp => "PPage",
        KeyCode::PageDown => "NPage",
        KeyCode::F(n) => return Some(vec![format!("{}F{n}", held(true))]),
        _ => return None,
    };
    Some(vec![format!("{}{name}", held(true))])
}

/// On a shell tab's tmux session: the mark of the mallee it is of, then the session's own id. So one that a
/// session only inherits (`set -g`) is no mark of it.
const OWNER: &str = "@mallee_shell";

/// This mallee's mark: its process id and a word no other has by chance.
pub(super) fn mark() -> &'static str {
    static MARK: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MARK.get_or_init(|| format!("{}.{:x}", std::process::id(), getrandom::u64().unwrap_or_else(|_| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
    })))
}

fn marked(mark: &str) -> String { format!("#{{==:#{{{OWNER}}},{mark} #{{session_id}}}}") }

/// The session, by its name alone and with this mark of its own, runs.
fn has(session: &str, mark: &str) -> bool {
    // (both go into a command of tmux's, and can come from a file)
    let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
    if !session.starts_with("mallee-shell-") || !plain(session) || !plain(mark) { return false; }
    let to = format!("={session}:");
    // show-options without -A tells a session's own; the format, that it was made for this one
    let own = tmux::run(&["show-options", "-qv", "-t", &to, OWNER]).unwrap_or_default();
    own.trim().strip_prefix(mark).is_some_and(|id| id.starts_with(" $"))
        && tmux::run(&["display-message", "-p", "-t", &to, &marked(mark)]).is_ok_and(|s| s.trim() == "1")
}

/// This mallee's shell, by its name and its mark, and it runs.
pub(super) fn mine(session: &str) -> bool { has(session, mark()) }

/// tmux ends it only as it finds this mallee's mark on it: never a session of anyone else's.
fn end(session: &str) {
    if !mine(session) { return; }
    let _ = tmux::run(&["if-shell", "-F", "-t", &format!("={session}:"), &marked(mark()), &format!("kill-session -t '={session}'")]);
}

/// A shell of a mallee that has ended, by the mark written down beside its name: this one's from now on. Of two
/// that take it, one has it.
pub(super) fn take(shell: &crate::in_hand::Shell) -> bool {
    let (session, was) = (&shell.session, &shell.mark);
    if !has(session, was) || was.split('.').next().is_none_or(crate::mux::followed_elsewhere) { return false; }
    let to = format!("={session}:");
    let _ = tmux::run(&["if-shell", "-F", "-t", &to, &marked(was), &format!("set-option -F -t '{to}' {OWNER} '{} #{{session_id}}'", mark())]);
    mine(session)
}

/// The tmux server the shells run on, another after the computer starts again.
pub(super) fn server() -> String {
    tmux::run(&["display-message", "-p", "#{pid} #{start_time}"]).unwrap_or_default().trim().to_string()
}

/// A shell tab's tmux session: this mallee's, for this thread's tabs in this checkout. Each is ended
/// when its tab is closed, and those still open when mallee quits.
fn shell_session(checkout: &Path, strip: u64, n: u32) -> String {
    let hash = Sha256::digest(checkout.as_os_str().as_encoded_bytes());
    let hash: String = hash[..6].iter().map(|b| format!("{b:02x}")).collect();
    format!("mallee-shell-{hash}-{}-{strip}-{n}", std::process::id())
}

fn agent_of(job: &Job) -> Option<&str> {
    job.run.owner.split_once(' ').map(|(a, _)| a).filter(|a| crate::agents::AGENTS.contains(a))
}

fn state(status: &Status) -> Span<'static> {
    match status {
        Status::Exited(c) if *c != 0 => Span::raw(status.label()).red(),
        Status::Signal(_) => Span::raw(status.label()).red(),
        Status::Ready => Span::styled(status.label(), view::home_key()),
        _ => Span::styled(status.label(), DIM),
    }
}

/// The status line's words: each job and its state, then the ports it serves on this machine.
fn summary(jobs: &[(Option<&str>, &str, &Status)], ports: &[u16]) -> Vec<Span<'static>> {
    let mut out = vec![];
    for (i, (agent, name, status)) in jobs.iter().enumerate() {
        if i > 0 { out.push(Span::styled(" · ", DIM)); }
        if let Some(a) = agent { out.extend([view::agent_mark(a), Span::raw(" ")]); }
        out.extend([Span::styled(name.to_string(), view::HOME_TEXT), Span::raw(" "), state(status)]);
    }
    if !ports.is_empty() {
        let ports: Vec<_> = ports.iter().map(|p| format!(":{p}")).collect();
        out.push(Span::styled(format!("   {} → {}", ports.join(" "), host_label("")), DIM));
    }
    out
}

impl Strip {
    pub(super) fn shell_name(&self, n: u32) -> String {
        self.shared.get(&n).map_or_else(|| mallee::tab::shell_word(n), |tab| format!("shared {}", tab.n))
    }

    pub(super) fn shared_tab(&mut self, tab: Shared) -> Tab {
        let n = self.shared.iter().find(|(_, t)| t.id == tab.id).map(|(&n, _)| n)
            .unwrap_or_else(|| (1..).find(|i| !self.open.contains(&Tab::Terminal(*i))).unwrap());
        self.shared.insert(n, tab);
        self.open(Tab::Terminal(n));
        Tab::Terminal(n)
    }

    /// Every job of the checkout has a tab, unless it was closed; a job gone takes its tab with it.
    pub(super) fn keep_jobs(&mut self, ids: &[&str]) {
        let shown = self.open.get(self.active).cloned();
        let gone = |t: &Tab| matches!(t, Tab::Job(id) if !ids.contains(&id.as_str()));
        self.open.retain(|t| !gone(t));
        self.hidden.retain(|id| ids.contains(&id.as_str()));
        if self.split.as_ref().is_some_and(gone) { self.split = None; }
        for id in ids {
            let tab = Tab::Job(id.to_string());
            if !self.hidden.contains(*id) && !self.open.contains(&tab) { self.open.push(tab); }
        }
        self.active = shown.and_then(|t| self.open.iter().position(|o| *o == t)).unwrap_or(0);
    }
}

impl App {
    pub(super) fn checkout_jobs(&self) -> impl Iterator<Item = &Job> {
        let here = self.checkout();
        self.tabs.jobs.iter().filter(move |j| Path::new(&j.run.wt) == here)
    }

    pub(super) fn sync_job_tabs(&mut self) {
        if !self.tabs.has_thread() { return; }
        let ids: Vec<String> = self.checkout_jobs().map(|j| j.run.id.clone()).collect();
        let (active, open) = (self.tabs.strip.active, self.tabs.strip.open.clone());
        self.tabs.strip.keep_jobs(&ids.iter().map(String::as_str).collect::<Vec<_>>());
        if self.tabs.strip.active != active || self.tabs.strip.open != open { self.session.dirty = true; }
    }

    /// The status line's jobs, the fullest first: with their ports, without, then only the one that
    /// matters most (failed, else live). None without jobs.
    pub(super) fn jobs_status(&self) -> Vec<Vec<Span<'static>>> {
        let jobs: Vec<_> = self.checkout_jobs().map(|j| (agent_of(j), j.run.name.as_str(), &j.status)).collect();
        let ports: Vec<u16> = self.checkout_jobs().filter(|j| j.status.live())
            .filter_map(|j| self.tabs.ports.get(&j.run.id).copied()).collect();
        if jobs.is_empty() { return vec![]; }
        let first = jobs.iter().max_by_key(|(_, _, s)| match s {
            Status::Exited(0) => 0,
            Status::Running | Status::Ready => 1,
            Status::Exited(_) | Status::Signal(_) => 2,
        }).copied();
        vec![summary(&jobs, &ports), summary(&jobs, &[]), summary(first.as_slice(), &[])]
    }

    /// The machine the thread's agent runs on, None for this one, and the checkout's folder there.
    fn place(&self) -> (Option<String>, String) {
        let pane = self.session.pane();
        let tag = |k| if pane.is_empty() { String::new() } else { crate::mux::tagged(&pane, k) };
        let machine = Some(tag("machine")).filter(|m| !m.is_empty());
        let dir = Some(tag("worktree")).filter(|d| machine.is_some() && !d.is_empty())
            .unwrap_or_else(|| self.checkout().to_string_lossy().into_owned());
        (machine, dir)
    }

    pub(super) fn read_shared(&mut self) {
        self.tabs.available = if self.place().0.is_some() { None } else {
            match terminal::list(self.checkout()) {
                Ok(tabs) => Some(tabs),
                Err(e) => { self.session.note = e; None }
            }
        };
    }

    pub(super) fn open_shared(&mut self, tab: Option<Shared>) {
        if self.place().0.is_some() || self.mid_comment() || !self.leave_page() { return; }
        let tab = match tab.map_or_else(|| terminal::new_tab(self.checkout()), Ok) {
            Ok(tab) => tab,
            Err(e) => return self.session.note = e,
        };
        let tab = self.tabs.strip.shared_tab(tab);
        self.show_tab(tab);
        self.term_act(Act::Attach);
    }

    /// The tmux session of this thread's n-th terminal.
    pub(super) fn shell(&self, n: u32) -> String { self.shell_of(&self.tabs.strip, n) }

    pub(super) fn shell_of(&self, row: &Strip, n: u32) -> String {
        row.shells.get(&n).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| shell_session(self.checkout(), row.id, n))
    }

    /// The tab's shell running, started where the thread works if it is not: its session.
    pub(super) fn ensure_shell(&mut self, n: u32) -> Result<String, String> {
        let session = self.shell(n);
        if mine(&session) { return Ok(session); }
        let (machine, dir) = self.place();
        let mut args: Vec<String> = ["new-session", "-d", "-P", "-F", "#{session_id}", "-s", &session, "-x", "140", "-y", "40"].map(String::from).into();
        match &machine {
            None => {
                crate::mux::folder(&dir)?;
                args.extend(["-c".into(), dir.clone()]);
                // Only the attached client belongs to the thread. Closing it leaves the shared shell running.
                if let Some(tab) = self.tabs.strip.shared.get(&n) {
                    args.extend(["env", "-u", "TMUX", "-u", "TMUX_PANE", "tmux"].map(String::from));
                    args.extend(terminal::attach(self.checkout(), &tab.id)?);
                }
            }
            Some(_) if self.tabs.strip.shared.contains_key(&n) => return Err("Shared terminals are local".into()),
            Some(m) => {
                let mut ssh = mallee::remote::prefix(m).ok_or_else(|| format!("{m} is not a machine mallee knows"))?;
                ssh.insert(1, "-t".into());
                args.extend(ssh);
                args.push(format!("cd {} && exec \"$SHELL\" -l", mallee::remote::quote(&dir)));
            }
        }
        // Refused where the name is taken: only the session it made, by its id, is marked, and ended if it can't be.
        let id = tmux::run(&args.iter().map(String::as_str).collect::<Vec<_>>())?.trim().to_string();
        let to = format!("{id}:");
        // where it is, said once: its tab's header reads it with the screen
        let marks = ["set-option", "-t", &to, OWNER, &format!("{} {id}", mark()), ";", "set-option", "-t", &to, "@mallee_host", &machine.unwrap_or_default(),
            ";", "set-option", "-t", &to, "@mallee_dir", &dir].map(String::from);
        if let Err(e) = tmux::run(&marks.iter().map(String::as_str).collect::<Vec<_>>()) {
            if id.starts_with('$') { let _ = tmux::run(&["kill-session", "-t", &id]); }
            return Err(e);
        }
        self.tabs.server = server();
        self.tabs.strip.shells.remove(&n);
        self.tabs.shells.retain(|s| *s != session);
        self.tabs.shells.push(session.clone());
        Ok(session)
    }

    /// The tab's shell ended, and only its own.
    pub(super) fn close_shell(&mut self, n: u32) {
        let session = self.shell(n);
        end(&session);
        self.tabs.shells.retain(|s| *s != session);
        self.tabs.strip.shells.remove(&n);
        self.tabs.strip.shared.remove(&n);
    }

    /// As mallee quits: the shells it started, every thread's, and no one else's session.
    pub(super) fn close_shells(&mut self) {
        self.tabs.shells.retain(|s| mine(s));
        self.keep_in_hand();
        self.start_again();
        for session in std::mem::take(&mut self.tabs.shells) { end(&session); }
    }

    /// The tab beside the thread: the thread in front, a terminal or job tab put there.
    pub(super) fn split_tab(&self) -> Option<&Tab> {
        if self.tabs.strip.active != 0 || self.review.is_some() { return None; }
        self.tabs.strip.split.as_ref()
    }

    /// A terminal beside the thread, unless the right sidebar has that side.
    pub(super) fn split_terminal(&self) -> bool {
        self.split_tab().is_some() && self.right.is_none()
    }

    /// The tab shown, the one in front, else the one beside the thread.
    fn shown_tab(&self) -> Option<Tab> {
        if let Some(tab) = self.frame_job() { return Some(tab.clone()); }
        let row = &self.tabs.strip;
        match &row.open[row.active] {
            t @ (Tab::Terminal(_) | Tab::Job(_) | Tab::Preview(_)) => Some(t.clone()),
            _ => self.split_tab().cloned(),
        }
    }

    fn shown_job(&self) -> Option<&Job> {
        let Some(Tab::Job(id)) = self.shown_tab() else { return None };
        self.tabs.jobs.iter().find(|j| j.run.id == id)
    }

    /// C: a new shell tab. T: the shown terminal beside the thread, or back from beside it.
    pub(super) fn terminal_key(&mut self, c: char) {
        let row = &self.tabs.strip;
        let shell = || {
            let n = (1..).find(|i| !row.open.contains(&Tab::Terminal(*i))).unwrap();
            Tab::Terminal(n)
        };
        match c {
            'C' => { let tab = shell(); self.show_tab(tab); self.term_act(Act::Attach); }
            'T' => {
                let front = &row.open[row.active];
                let in_front = matches!(front, Tab::Terminal(_) | Tab::Job(_));
                if !in_front && self.split_terminal() { self.tabs.strip.split = None; return self.session.dirty = true; }
                // no room beside the thread: a tab instead, in front already or opened now
                let cols = ratatui::crossterm::terminal::size().map_or(self.cols, |(w, _)| w);
                let none = if self.right.is_some() { Some("The right sidebar is open · the terminal is a tab".to_string()) }
                    else { (cols < view::SPLIT_MIN).then(|| format!("Beside the thread needs {} columns · the terminal is a tab", view::SPLIT_MIN)) };
                let tab = if in_front { front.clone() }
                    else if let Some(t) = row.open.iter().rev().find(|t| matches!(t, Tab::Terminal(_) | Tab::Job(_))) { t.clone() }
                    else {
                        let tab = shell();
                        if let Tab::Terminal(n) = tab && let Err(e) = self.ensure_shell(n) { return self.session.note = e; }
                        self.tabs.strip.open(tab.clone());
                        tab
                    };
                let shell = matches!(tab, Tab::Terminal(_));
                if none.is_some() { self.show_tab(tab); } else {
                    self.tabs.strip.split = Some(tab);
                    self.show_tab(Tab::Thread);
                }
                self.session.note = none.clone().unwrap_or_default();
                // what is typed next is for the shell, not for the agent
                if shell {
                    self.term_act(Act::Attach);
                    if let (Some(command), Some(why)) = (&mut self.foreground, none) { command.args([";", "display-message", "-d", "4000", &why]); }
                }
            }
            _ => {}
        }
    }

    /// A key in a terminal, job or preview tab: ⏎ types in it (opens a preview), s stops a job.
    pub(super) fn terminal_input(&mut self, key: KeyEvent) -> bool {
        let row = &self.tabs.strip;
        if !matches!(row.open[row.active], Tab::Terminal(_) | Tab::Job(_) | Tab::Preview(_)) || !key.modifiers.is_empty() { return false; }
        match key.code {
            KeyCode::Enter => self.term_act(Act::Attach),
            KeyCode::Char('s') if self.shown_job().is_some() => self.term_act(Act::Stop),
            _ => return false,
        }
        true
    }

    /// In the new layout only the pane leader can take a key from a running program.
    pub(super) fn shell_key(&mut self, key: KeyEvent) -> bool {
        if self.tabs.typing.is_none() { return false; }
        if self.layout.new_layout {
            if !self.keys.starts_panes(key) && self.frame_terminal_key(key.code) { return true; }
            if self.keys.starts_panes(key) {
                self.prefix = !self.prefix;
                self.session.dirty = true;
                if self.prefix { return true; }
                // A repeated leader belongs to the program in this shell.
            } else if self.prefix {
                return false;
            }
        } else if key.code == KeyCode::F(12) || key.modifiers == KeyModifiers::CONTROL && matches!(key.code, KeyCode::Char('\\' | '4')) {
            self.term_act(Act::Leave);
            return true;
        }
        if let Some(name) = tmux_key(key) {
            self.to_shell(|target| tmux::run(&["send-keys", "-t", target].into_iter().chain(name.iter().map(String::as_str)).collect::<Vec<_>>()).map(|_| ()));
        }
        true
    }

    pub(super) fn shell_paste(&mut self, text: &str) -> bool {
        if self.tabs.typing.is_none() { return false; }
        // (by tmux's input: it can be a password, and every program here can read an argument)
        self.to_shell(|target| mallee_mux::tmux::paste(target, text));
        true
    }

    /// `send` is told the shell's own pane, the one in front of its session.
    fn to_shell(&mut self, send: impl FnOnce(&str) -> Result<(), String>) {
        let Some(typing) = &mut self.tabs.typing else { return };
        let target = format!("={}:", typing.session);
        if self.frame.screens.values().any(|s| s.disconnected && s.of == target) { return; }
        typing.at = Instant::now();
        if let Err(e) = send(&target) {
            self.tabs.typing = None;
            self.session.note = e;
        }
    }

    /// Whether what is typed in the shell is still being answered: its screen is read at once.
    pub(super) fn shell_busy(&self) -> bool {
        self.tabs.typing.as_ref().is_some_and(|t| t.at.elapsed() < Duration::from_secs(2))
    }

    pub(super) fn term_act(&mut self, act: Act) {
        let browse = |url: &str| {
            let open = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
            std::process::Command::new(open).arg(url).stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map(|_| ()).map_err(|e| e.to_string())
        };
        let done = match act {
            Act::Attach => match self.shown_tab() {
                Some(Tab::Terminal(n)) => self.ensure_shell(n).and_then(|session| {
                    let cols = ratatui::crossterm::terminal::size().map_or(self.cols, |(w, _)| w);
                    if cols >= view::SPLIT_MIN {
                        let (size, cursor) = self.tabs.typing.take().filter(|t| t.session == session).map_or(Default::default(), |t| (t.size, t.cursor));
                        self.tabs.typing = Some(Typing { session, at: Instant::now(), size, cursor });
                        return Ok(());
                    }
                    // the whole window's again, if it was given a side's room
                    let target = format!("={session}:");
                    tmux::run(&["set-option", "-wu", "-t", &target, "window-size", ";", "display-message", "-p", "-t", &target, "#{pane_id}"])
                        .map(|pane| self.show_terminal(pane.trim()))
                }),
                Some(Tab::Job(_)) => match self.shown_job().map(|j| j.pane.clone()) {
                    Some(pane) => { self.show_terminal(&pane); Ok(()) }
                    None => Err("That job was cleared".into()),
                },
                Some(Tab::Preview(url)) => browse(&url),
                _ => Ok(()),
            },
            Act::Leave => {
                self.tabs.typing = None;
                if self.tabs.strip.active != 0 { self.show_tab(Tab::Thread); }
                Ok(())
            }
            Act::Stop => self.shown_job().map_or(Ok(()), |j| mallee::jobs::stop(&j.run.wt, &j.run.name, Some(&j.run.id))),
            Act::StopRow(i) => match self.jobs.as_mut() {
                Some(menu) => {
                    menu.updated = None;
                    menu.rows.get(i).map_or(Ok(()), |j| mallee::jobs::stop(&j.run.wt, &j.run.name, Some(&j.run.id)))
                }
                None => Ok(()),
            },
            Act::Hide => {
                if self.tabs.strip.active == 0 { self.tabs.strip.split = None; }
                else { self.close_tab(self.tabs.strip.active); }
                Ok(())
            }
            Act::Open(port) => browse(&format!("http://localhost:{port}")),
            Act::Copy(port) => crate::compose::copy(&format!("localhost:{port}")).map(|_| self.session.note = format!("Copied localhost:{port}")),
        };
        if let Err(e) = done { self.session.note = e; }
        self.session.dirty = true;
    }

    /// The popup's i-th job: its tab shown again, in front.
    pub(super) fn open_job(&mut self, i: usize) {
        let Some(menu) = self.jobs.take() else { return };
        let Some(job) = menu.rows.get(i) else { return };
        self.tabs.strip.hidden.remove(&job.run.id);
        self.show_tab(Tab::Job(job.run.id.clone()));
    }

    fn read_screen(&mut self, of: &str, id: Option<&str>, read: impl FnOnce() -> Result<String, String>) -> &Screen {
        let every = if self.shell_busy() { 30 } else { 300 };
        let s = match id {
            Some(id) => self.frame.screens.entry(id.to_owned()).or_default(),
            None => &mut self.tabs.term,
        };
        if s.of != of || s.at.is_none_or(|t| t.elapsed() > Duration::from_millis(every)) {
            s.refresh(read(), id.is_some());
            s.of = of.into();
        }
        s
    }

    /// A terminal, job or preview tab: a header row (what it is, Stop, ×), then its live screen.
    pub(super) fn draw_terminal(&mut self, frame: &mut Frame, area: Rect, tab: &Tab) {
        if area.height < 3 || area.width < 12 { return; }
        let mut head = vec![];
        let mut stop = false;
        let mut hits = vec![];
        // has the keys: as wide and high as its room, its cursor drawn
        let framed = self.uses_frame() && matches!(tab, Tab::Terminal(_));
        let mut mouse = false;
        let mut disconnected = false;
        let mut typing = false;
        let mut cursor = None;
        let lines: Vec<String> = match tab {
            Tab::Terminal(n) => {
                let session = self.shell(*n);
                head.push(Span::styled(self.tabs.strip.shell_name(*n), view::HOME_TEXT));
                let target = format!("={session}:");
                if let Some(t) = self.tabs.typing.as_mut().filter(|t| t.session == session) {
                    typing = true;
                    let size = (area.width, area.height - 2);
                    if t.size != size && tmux::run(&["resize-window", "-t", &target, "-x", &size.0.to_string(), "-y", &size.1.to_string()]).is_ok() { t.size = size; }
                }
                // its machine, folder and cursor first, one line, then its screen
                let id = self.tabs.strip.shared.get(n).filter(|_| framed).map(|t| t.id.clone());
                let screen = self.read_screen(&target, id.as_deref(), || {
                    tmux::run(&["display-message", "-p", "-t", &target, "host:#{@mallee_host}\t#{@mallee_dir}\t#{cursor_x}\t#{cursor_y}\t#{mouse_any_flag}", ";", "capture-pane", if framed { "-ep" } else { "-p" }, "-t", &target])
                });
                disconnected = screen.disconnected;
                let mut lines = screen.lines.clone().into_iter();
                if disconnected && typing {
                    self.tabs.typing = None;
                    typing = false;
                }
                let place = lines.next().and_then(|h| {
                    let mut cols = h.strip_prefix("host:")?.split('\t');
                    let place = (cols.next()?.to_string(), cols.next()?.to_string());
                    cursor = cols.next().and_then(|x| x.parse::<u16>().ok()).zip(cols.next().and_then(|y| y.parse::<usize>().ok()));
                    mouse = cols.next() == Some("1");
                    Some(place)
                });
                if place.is_none() { typing = false; }
                match place {
                    Some((host, dir)) => {
                        if let Some(peer) = self.tabs.strip.shared.get(n).and_then(|s|s.machine.as_ref()) {
                            head.push(Span::styled(format!(" · {peer}"), DIM));
                        } else {
                            head.extend([format!(" · {}", view::home_path(Path::new(&dir))), format!(" · {}", host_label(&host))].map(|s| Span::styled(s, DIM)));
                        }
                        lines.collect()
                    }
                    None if self.tabs.strip.shared.contains_key(n) => vec!["Shared terminal disconnected · Enter to reconnect".into()],
                    None => vec![format!("The shell ended · {}", self.keys.hint("enter", "start it again"))],
                }
            }
            Tab::Job(id) => {
                let Some(job) = self.tabs.jobs.iter().find(|j| j.run.id == *id).cloned() else {
                    frame.render_widget(Line::styled("This job was cleared", view::HOME_META), area);
                    return;
                };
                if let Some(a) = agent_of(&job) { head.extend([view::agent_mark(a), Span::raw(" ")]); }
                head.extend([Span::styled(job.run.name.clone(), view::HOME_TEXT), Span::styled(" · job · ", DIM), state(&job.status)]);
                let lines = self.read_screen(&job.pane, None, || mallee::jobs::preview(&job)).lines.clone();
                stop = job.status.live();
                // the port it serves on now: the last it said, read again as its screen is
                if stop && let Some(p) = mallee::jobs::port_in(&lines.join("\n")) { self.tabs.ports.insert(id.clone(), p); }
                if let Some(p) = self.tabs.ports.get(id).filter(|_| stop) {
                    head.extend([format!(" · :{p}"), format!(" → {}", host_label(""))].map(|s| Span::styled(s, DIM)));
                }
                lines
            }
            Tab::Preview(url) => {
                head.extend([Span::styled("Preview", view::HOME_TEXT), Span::styled(format!(" · {url}"), DIM)]);
                vec![url.clone(), String::new(), self.keys.hint("enter", "open it in your browser")]
            }
            _ => return,
        };
        // the header's right: Stop for a live job, × to put it away
        let mut right = area.right();
        let mut button = |text: &str, act: Act| {
            let w = Span::raw(text).width() as u16;
            right = right.saturating_sub(w);
            frame.render_widget(Span::styled(text.to_string(), DIM), Rect::new(right, area.y, w, 1));
            hits.push((Rect::new(right, area.y, w, 1), Hit::Term(act)));
            right = right.saturating_sub(3);
        };
        button("×", Act::Hide);
        if stop { button("Stop", Act::Stop); }
        if typing { button(if self.layout.new_layout { "‹ Back" } else { "‹ Back  F12" }, Act::Leave); }
        let head_w = right.saturating_sub(area.x);
        // a piece that has no room is left out whole, from the end
        let mut used = 0;
        head.retain(|s| { used += s.width(); used <= head_w as usize });
        frame.render_widget(Line::from(head), Rect::new(area.x, area.y, head_w, 1));
        // the tab has no status line of its own: what a key here said goes under its header
        let notice = if disconnected {
            Line::styled("Not connected. Trying again…", DIM)
        } else {
            Line::styled(view::cut(&self.session.note, area.width as usize), Style::new().fg(Color::Yellow))
        };
        frame.render_widget(notice, Rect::new(area.x, area.y + 1, area.width, 1));
        // one blank row under the header, not a program's own besides
        let body = Rect::new(area.x, area.y + 2, area.width, area.height - 2);
        let blank = lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(0);
        let from = if typing { 0 } else { blank.max(lines.len().saturating_sub(body.height as usize)) };
        if typing && let Some(t) = &mut self.tabs.typing {
            t.cursor = cursor.map(|(x, y)| Position::new(body.x + x.min(body.width - 1), body.y + (y as u16).min(body.height - 1)));
        }
        let mut style = Style::default();
        if framed && typing {
            self.frame.input_area = Some((body, mouse));
        }
        for (i, l) in lines[from..].iter().take(body.height as usize).enumerate() {
            let row = Rect::new(body.x, body.y + i as u16, body.width, 1);
            if framed {
                frame.render_widget(screen::row(l, &mut style), row);
                self.rows.borrow_mut().push((row, false));
            } else {
                frame.render_widget(Span::raw(view::cut(l, body.width as usize)), row);
            }
        }
        hits.push((body, Hit::Term(Act::Attach)));
        self.hits.borrow_mut().extend(hits);
    }
}

/// The jobs popup's height for this many jobs and forwarded ports.
pub(super) fn popup_height(app: &App) -> u16 {
    let Some(menu) = &app.jobs else { return 0 };
    let ports = ports(app).len() as u16;
    2 + 2 * menu.rows.len().clamp(1, 6) as u16 + 2 + if ports > 0 { 2 + ports } else { 0 } + 2
}

fn ports(app: &App) -> Vec<(String, u16)> {
    let Some(menu) = &app.jobs else { return vec![] };
    menu.rows.iter().filter(|j| j.status.live())
        .filter_map(|j| app.tabs.ports.get(&j.run.id).map(|p| (j.run.name.clone(), *p))).collect()
}

/// "Jobs · mallee run": each job (name, state, machine, command; Open, Stop), then the ports they serve.
pub(super) fn jobs_popup(app: &App, frame: &mut Frame, rect: Rect) {
    let Some(menu) = &app.jobs else { return };
    let (x, w) = (rect.x + 2, rect.width.saturating_sub(4));
    let mut y = rect.y + 1;
    // the keys' row, above the border: nothing drawn on or past it when the popup is cut short
    let last = rect.bottom().saturating_sub(2);
    let mut hits = app.hits.borrow_mut();
    let put = |frame: &mut Frame, y: u16, line: Line| if y < last { frame.render_widget(line, Rect::new(x, y, w, 1)) };
    let buttons = |frame: &mut Frame, hits: &mut Vec<(Rect, Hit)>, y: u16, items: &[(&str, Hit)]| {
        if y >= last { return; }
        let mut at = x + w;
        for (text, hit) in items.iter().rev() {
            let n = Span::raw(*text).width() as u16;
            at = at.saturating_sub(n);
            frame.render_widget(Span::styled(text.to_string(), view::HOME_TEXT), Rect::new(at, y, n, 1));
            hits.push((Rect::new(at, y, n, 1), *hit));
            at = at.saturating_sub(2);
        }
    };
    if menu.rows.is_empty() {
        put(frame, y, Line::styled("No jobs here. Start one: mallee run web -- npm run dev", DIM));
        y += 2;
    }
    let ports = ports(app);
    // cut short, the jobs scroll: the line under them and the ports keep their rows
    let below = 2 + if ports.is_empty() { 0 } else { 2 + ports.len() as u16 };
    let count = menu.rows.len().min(6).min((last.saturating_sub(y + below) / 2).max(1) as usize);
    let start = (menu.selected + 1).saturating_sub(count);
    // the logo's column is kept for every row once one has a logo, so the names stand under each other
    let logos = menu.rows.iter().any(|j| agent_of(j).is_some());
    for (i, job) in menu.rows.iter().enumerate().skip(start).take(count) {
        let mut l = vec![crate::tabs::job_dot(&job.status), Span::raw(" ")];
        if logos {
            let mark = agent_of(job).map(view::agent_mark).unwrap_or_default();
            let pad = " ".repeat(3 - mark.width().min(2));
            l.extend([mark, Span::raw(pad)]);
        }
        let name = if i == menu.selected { view::home_key().bold() } else { view::HOME_TEXT };
        l.extend([Span::styled(job.run.name.clone(), name), Span::raw(" "), state(&job.status)]);
        let port = app.tabs.ports.get(&job.run.id).filter(|_| job.status.live()).map_or(String::new(), |p| format!(" :{p}"));
        l.push(Span::styled(format!(" · {}{port}", host_label("")), DIM));
        put(frame, y, Line::from(l));
        if y < last { hits.push((Rect::new(x, y, w, (last - y).min(2)), Hit::Job(i))); }
        let mut acts = vec![("Open", Hit::Job(i))];
        if job.status.live() { acts.push(("Stop", Hit::Term(Act::StopRow(i)))); }
        buttons(frame, &mut hits, y, &acts);
        put(frame, y + 1, Line::styled(format!("{}{}", " ".repeat(if logos { 5 } else { 2 }), job.run.program), DIM));
        y += 2;
    }
    put(frame, y + 1, Line::styled(view::cut("Closing a tab only hides the job. Stop sends Ctrl-C.", w as usize), DIM));
    y += 2;
    if !ports.is_empty() {
        y += 1;
        put(frame, y, Line::styled("Forwarded ports", view::HOME_META));
        if y < last { frame.render_widget(Line::styled(host_label(""), DIM).right_aligned(), Rect::new(x, y, w, 1)); }
        // ponytail: jobs run here, so each port is already this machine's; Stop forwarding comes with remote jobs.
        for (name, p) in ports {
            y += 1;
            put(frame, y, Line::from(vec![Span::raw(format!(":{p} → localhost:{p}")), Span::styled(format!("  {name}"), DIM)]));
            buttons(frame, &mut hits, y, &[("Open", Hit::Term(Act::Open(p))), ("Copy", Hit::Term(Act::Copy(p)))]);
        }
        y += 1;
    }
    let keys = format!("{} · {} · {} · {}", app.keys.hint("enter", "open"), app.keys.hint("s", "stop"), app.keys.shown("up / down"), app.keys.hint("esc", "close"));
    frame.render_widget(Line::styled(view::cut(&keys, w as usize), DIM), Rect::new(x, (y + 1).min(last), w, 1));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_pasted_into_a_shell_is_on_no_command_line() {
        use std::os::unix::fs::PermissionsExt;
        let Some(home) = std::env::var_os("MALLEE_PASTE_TEST").map(std::path::PathBuf::from) else {
            let home = tempfile::tempdir().unwrap();
            let tmux = home.path().join("tmux");
            // it keeps what every program can read of it, and what it is given
            std::fs::write(&tmux, "#!/bin/sh\necho \"$*\" >> \"$HOME/line\"\ncase \"$*\" in *load-buffer*) cat >> \"$HOME/input\";; esac\n").unwrap();
            std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o755)).unwrap();
            let mut run = std::process::Command::new(std::env::current_exe().unwrap());
            run.args(["--exact", std::thread::current().name().unwrap(), "--nocapture"]).current_dir(home.path());
            for var in ["MALLEE_PASTE_TEST", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "TMUX_TMPDIR"] { run.env(var, home.path()); }
            for var in ["TMUX", "TMUX_PANE", "MALLEE_MUX_TMUX_SOCKET"] { run.env_remove(var); }
            run.env("PATH", format!("{}:{}", home.path().display(), std::env::var("PATH").unwrap()));
            let out = run.output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
            return;
        };
        let mut app = crate::sizes::app("thread");
        app.tabs.typing = Some(Typing { session: "mallee-shell-one".into(), at: Instant::now(), size: (80, 24), cursor: None });
        assert!(app.shell_paste("kettle forty;"));
        assert!(app.tabs.typing.is_some(), "{}", app.session.note);
        let line = std::fs::read_to_string(home.join("line")).unwrap();
        assert!(line.contains("paste-buffer") && line.contains("-t =mallee-shell-one:") && !line.contains("kettle"), "{line}");
        assert_eq!(std::fs::read_to_string(home.join("input")).unwrap(), "kettle forty;");
        app.layout.new_layout = true;
        let q = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL);
        assert!(app.shell_key(q) && app.prefix);
        assert!(!app.shell_key(KeyCode::Char('h').into()));
        assert!(app.shell_key(q) && !app.prefix);
        for c in ['z', 'w'] {
            assert!(app.shell_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)));
        }
        let sent = std::fs::read_to_string(home.join("line")).unwrap();
        assert_eq!(sent.matches("-- C-q").count(), 1, "{sent}");
        assert!(sent.contains("-- C-z") && sent.contains("-- C-w"), "{sent}");
    }

    #[test]
    fn keys_are_told_to_tmux_by_its_names() {
        let told = |code, mods| tmux_key(KeyEvent::new(code, mods)).map(|k| k.join(" "));
        let none = KeyModifiers::NONE;
        for (code, mods, want) in [
            (KeyCode::Char('A'), KeyModifiers::SHIFT, "-l -- A"), (KeyCode::Char(';'), none, "-l -- \\;"), (KeyCode::Char('-'), none, "-l -- -"),
            (KeyCode::Char('c'), KeyModifiers::CONTROL, "-- C-c"), (KeyCode::Char(' '), KeyModifiers::CONTROL, "-- C-Space"),
            (KeyCode::Char('b'), KeyModifiers::ALT, "-- M-b"), (KeyCode::Left, KeyModifiers::ALT, "M-Left"),
            (KeyCode::BackTab, KeyModifiers::SHIFT, "BTab"), (KeyCode::Backspace, none, "BSpace"), (KeyCode::F(5), none, "F5"),
        ] {
            assert_eq!(told(code, mods).as_deref(), Some(want));
        }
    }

    #[test]
    fn status_line_names_each_job_then_its_ports() {
        let words = |jobs: &[(Option<&str>, &str, &Status)], ports: &[u16]| Line::from(summary(jobs, ports)).to_string();
        assert_eq!(words(&[(None, "save", &Status::Running), (None, "web", &Status::Ready)], &[5173]), "save running · web ready   :5173 → this computer");
        assert_eq!(words(&[(None, "save", &Status::Exited(0)), (None, "lint", &Status::Exited(1))], &[]), "save passed · lint exit 1");
        assert_eq!(words(&[], &[]), "");
        assert_eq!(state(&Status::Exited(1)), Span::raw("exit 1").red());
    }

    #[test]
    fn closed_job_tabs_stay_hidden_until_the_job_is_gone() {
        let mut row = Strip::default();
        row.open(Tab::Terminal(1));
        row.keep_jobs(&["save", "web"]);
        assert_eq!(row.open, [Tab::Thread, Tab::Terminal(1), Tab::Job("save".into()), Tab::Job("web".into())]);
        row.active = 3;
        row.close(3);
        assert!(row.hidden.contains("web"));
        row.keep_jobs(&["save", "web"]);
        assert_eq!(row.open, [Tab::Thread, Tab::Terminal(1), Tab::Job("save".into())]);
        assert_eq!(row.open[row.active], Tab::Job("save".into()));
        // shown again from the popup
        row.hidden.remove("web");
        row.keep_jobs(&["save", "web"]);
        assert_eq!(row.open.len(), 4);
        // a job cleared takes its tab, its hiding and its place beside the thread with it
        row.split = Some(Tab::Job("save".into()));
        row.close(3);
        row.keep_jobs(&["save"]);
        assert!(row.hidden.is_empty());
        row.keep_jobs(&[]);
        assert_eq!(row.open, [Tab::Thread, Tab::Terminal(1)]);
        assert_eq!((row.active, row.split.clone()), (0, None));
    }

    #[test]
    fn shells_are_named_by_checkout_thread_and_number() {
        let a = shell_session(Path::new("/work/a"), 7, 1);
        assert!(a.starts_with("mallee-shell-") && a.ends_with(&format!("-{}-7-1", std::process::id())));
        assert!(mallee::terminal_link::not_a_thread(&a));
        assert_eq!(a, shell_session(Path::new("/work/a"), 7, 1));
        assert_ne!(a, shell_session(Path::new("/work/b"), 7, 1));
        // another thread's first shell is not this one's
        assert_ne!(a, shell_session(Path::new("/work/a"), 8, 1));
        assert_ne!(a, shell_session(Path::new("/work/a"), 7, 2));
        assert_ne!(Strip::default().id, Strip::default().id);
    }
}
