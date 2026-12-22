//! Popups: the bundled typing game and executable files in
//! `<repository>/.mallee/popups/` or `~/.config/mallee/popups/` (the repository's first where both have a
//! name): an agent builds one by writing it there. Inside tmux it floats over mallee; elsewhere it takes
//! mallee's screen until it exits.
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq)]
pub struct Popup {
    pub name: String,
    source: Source,
}

#[derive(Clone, Debug, PartialEq)]
enum Source {
    TypingGame,
    Project(PathBuf),
    Personal(PathBuf),
}

impl Popup {
    pub fn hint(&self) -> &'static str {
        match self.source {
            Source::TypingGame => "Typing game · built-in",
            Source::Project(_) => "Project popup",
            Source::Personal(_) => "Personal popup",
        }
    }

    fn command(&self) -> Command {
        match &self.source {
            Source::TypingGame => {
                let mut cmd = Command::new("python3");
                cmd.args(["-I", "-c", include_str!("../docs/popups/type")]);
                cmd
            }
            Source::Project(path) | Source::Personal(path) => Command::new(path),
        }
    }
}

pub(crate) fn executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// A checkout can override a personal popup, and either can override the built-in game.
pub fn list(root: &Path) -> Vec<Popup> {
    let mut all: Vec<Popup> = Vec::new();
    let project = root.join(".mallee/popups");
    for dir in [&project, &crate::config_file("popups")] {
        let mut here: Vec<Popup> = std::fs::read_dir(dir).into_iter().flatten().flatten()
            .map(|e| e.path())
            .filter(|p| executable(p))
            .filter_map(|path| {
                let name = path.file_stem()?.to_str()?;
                if name.starts_with('.') || name.chars().any(char::is_control) || all.iter().any(|a| a.name == name) { return None; }
                Some(Popup { name: name.into(), source: if dir == &project { Source::Project(path) } else { Source::Personal(path) } })
            })
            .collect();
        here.sort_by(|a, b| a.name.cmp(&b.name));
        here.dedup_by(|a, b| a.name == b.name);
        all.extend(here);
    }
    if !all.iter().any(|p| p.name == "type") {
        all.insert(0, Popup { name: "type".into(), source: Source::TypingGame });
    }
    all
}

pub fn complete(root: &Path, query: &str) -> Vec<crate::slash::Item> {
    let q = query.to_lowercase();
    let mut rows: Vec<_> = list(root).into_iter()
        .filter(|p| p.name.to_lowercase().contains(&q) || p.hint().to_lowercase().contains(&q))
        .map(|p| crate::slash::Item {
            insert: format!("/popup {}", p.name), hint: p.hint().into(), label: p.name,
            group: "Popups".into(), run: true, key: String::new(), agent: String::new(),
        }).collect();
    // A fully typed name must win over a shorter or partial match.
    rows.sort_by_key(|r| (r.label != query, !r.label.to_lowercase().starts_with(&q)));
    rows
}

/// The popup run at the checkout's root, told where it is and who works there (MALLEE_ROOT, MALLEE_AGENT).
/// In tmux: a floating window of tmux's, mallee drawing on under it (returned None: nothing to wait for);
/// else the command to take mallee's screen with.
pub fn open(p: &Popup, root: &Path, agent: &str) -> Result<Option<Command>, String> {
    let env = [("MALLEE_ROOT", root.to_string_lossy().into_owned()), ("MALLEE_AGENT", agent.to_string()), ("MALLEE_POPUP", p.name.clone())];
    let mut program = p.command();
    crate::mux::folder(&root.to_string_lossy())?;
    if std::env::var_os("TMUX").is_some() {
        let mut c = Command::new("tmux");
        c.args(["display-popup", "-E", "-w", "90%", "-h", "85%", "-T", &format!(" {} ", p.name), "-d"]).arg(root);
        for (k, v) in &env {
            c.arg("-e").arg(format!("{k}={v}"));
        }
        // Separate argv keeps popup filenames literal, even with spaces or shell punctuation.
        c.arg("env").arg(program.get_program()).args(program.get_args());
        c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        c.spawn().map_err(|e| format!("tmux display-popup: {e}"))?;
        return Ok(None);
    }
    program.current_dir(root).envs(env);
    Ok(Some(program))
}

/// The folder a new tab opens in, as tmux says it: the checkout the mallee in front shows, else where its shell is.
pub const TAB_FOLDER: &str = "#{?@mallee_checkout,#{@mallee_checkout},#{pane_current_path}}";

/// Runs inside the private host's popup. Every entry opens a real tmux window.
pub fn tab_menu() -> Result<(), String> {
    use ratatui::crossterm::{event::{self, Event, KeyCode::*, MouseButton, MouseEventKind}, execute};
    use crate::view::{HOME_META, HOME_SELECTED, HOME_TEXT, home_key, home_path, middle, sidebar_field};
    use ratatui::{layout::Rect, text::{Line, Span}};
    use ratatui::widgets::{List, ListState, Paragraph};

    // the folder it was asked for: where that is gone, tmux opens the popup in the home folder, without a word
    let asked = Command::new("tmux").args(["display-message", "-p", TAB_FOLDER]).output().map_err(|e| e.to_string())?;
    let root = std::path::PathBuf::from(String::from_utf8_lossy(&asked.stdout).trim_end_matches('\n'));
    let window = || {
        let mut cmd = Command::new("tmux");
        cmd.args(["new-window", "-c"]).arg(&root);
        cmd
    };
    let mut rows = vec![];
    let path = std::env::var_os("PATH").unwrap_or_default();
    let exe = mallee::executable().map_err(|e| e.to_string())?;
    for &agent in crate::mux::AGENTS {
        if std::env::split_paths(&path).any(|d| executable(&d.join(agent))) {
            let mut cmd = window();
            cmd.arg(&exe).args([agent, "--new"]);
            rows.push((Some((b'1' + rows.len() as u8) as char), agent.to_string(), cmd));
        }
    }
    let mut shell = window();
    shell.args(["-n", "Terminal"]);
    rows.push((Some('t'), "Terminal".into(), shell));
    for tool in list(&root) {
        // Only installed tools also open as tabs. Keep the built-in game in the popup picker.
        let (Source::Project(path) | Source::Personal(path)) = tool.source else { continue };
        let mut cmd = window();
        cmd.args(["-n", &tool.name, "-e", &format!("MALLEE_ROOT={}", root.display()), "-e", &format!("MALLEE_POPUP={}", tool.name)])
            .arg("env").arg(path);
        rows.push((None, tool.name, cmd));
    }

    let checkout = home_path(&root);
    let mut selection = ListState::default().with_selected(Some(0));
    let mut note = " ↑↓ Pick  Enter Open  Esc Cancel".to_string();
    let result = ratatui::run(|terminal| -> std::io::Result<()> {
        execute!(std::io::stdout(), event::EnableMouseCapture)?;
        loop {
            let mut area = Rect::default();
            terminal.draw(|f| {
                let full = f.area();
                let heading = u16::from(full.height > 3);
                area = Rect::new(0, heading, full.width, full.height.saturating_sub(heading + 1));
                if heading > 0 {
                    let path = middle(&checkout, full.width.saturating_sub(2) as usize);
                    f.render_widget(Line::styled(format!(" {path}"), HOME_META), full.rows().next().unwrap_or_default());
                }
                let items = rows.iter().map(|(key, name, _)| {
                    let label = sidebar_field(name, area.width.saturating_sub(5) as usize);
                    let key = key.unwrap_or(' ').to_ascii_uppercase();
                    Line::from(vec![Span::styled(label, HOME_TEXT), Span::styled(format!(" {key}"), home_key())])
                });
                let list = List::new(items).highlight_symbol("› ").highlight_style(HOME_TEXT.bg(HOME_SELECTED).bold());
                f.render_stateful_widget(list, area, &mut selection);
                f.render_widget(Paragraph::new(note.as_str()).style(HOME_META), full.rows().next_back().unwrap_or_default());
            })?;
            let i = selection.selected().unwrap_or_default();
            let pick = match event::read()? {
                Event::Key(k) if k.kind != event::KeyEventKind::Release => match k.code {
                    Esc | Char('q') => break,
                    Char('c') if k.modifiers.contains(event::KeyModifiers::CONTROL) => break,
                    Up | Char('k') => { selection.select(Some((i + rows.len() - 1) % rows.len())); continue; }
                    Down | Char('j') => { selection.select(Some((i + 1) % rows.len())); continue; }
                    Enter => Some(i),
                    Char(c) => rows.iter().position(|(key, ..)| *key == Some(c.to_ascii_lowercase())),
                    _ => None,
                },
                Event::Mouse(m) if area.contains((m.column, m.row).into()) => {
                    let row = selection.offset() + usize::from(m.row - area.y);
                    if row >= rows.len() { continue; }
                    match m.kind {
                        MouseEventKind::Moved => { selection.select(Some(row)); continue; }
                        MouseEventKind::ScrollUp => { selection.select(Some(i.saturating_sub(1))); continue; }
                        MouseEventKind::ScrollDown => { selection.select(Some((i + 1).min(rows.len() - 1))); continue; }
                        MouseEventKind::Down(MouseButton::Left) => Some(row),
                        _ => None,
                    }
                }
                _ => None,
            };
            if let Some(i) = pick {
                selection.select(Some(i));
                // the folder is named above the list
                if !root.is_dir() { note = " Folder gone. Nothing started.".into(); continue; }
                match rows[i].2.output() {
                    Ok(o) if o.status.success() => break,
                    Ok(o) => note = String::from_utf8_lossy(&o.stderr).trim().to_string(),
                    Err(e) => note = e.to_string(),
                }
            }
        }
        Ok(())
    });
    let _ = execute!(std::io::stdout(), event::DisableMouseCapture);
    result.map_err(|e| e.to_string())
}

const HELP: &str = "mallee popup [list]               the typing game and popups in .mallee/popups or ~/.config/mallee/popups
mallee popup new <name> [--mine]  writes a popup to start from, executable, and says where: the repository's, or with
                                 --mine yours everywhere; ⌃K opens it by name (Popup · <name>), a [[buttons]] entry too
mallee popup open <name>          opens it over mallee, as ⌃K does (inside tmux it floats; elsewhere it takes the terminal)

A popup is any executable file (a script, a TUI: lazygit, a game, a dashboard) run at the checkout's root with
MALLEE_ROOT, MALLEE_AGENT and MALLEE_POPUP set; it closes when it exits.";

/// A popup to start from: it says where it runs and waits for a key, for an agent to make it something.
const STARTER: &str = "#!/bin/sh
# A mallee popup: ⌃K opens it (Popup · NAME), over mallee, at the checkout's root. It closes when it exits.
# MALLEE_ROOT is the checkout, MALLEE_AGENT the agent working there, MALLEE_POPUP this popup's name.
# Make it anything: a script, a TUI (exec lazygit), a dashboard that loops until q.
echo \"$MALLEE_POPUP in $MALLEE_ROOT ($MALLEE_AGENT)\"
printf 'any key closes it '
stty -echo -icanon 2>/dev/null; dd bs=1 count=1 >/dev/null 2>&1; stty echo icanon 2>/dev/null
";

/// mallee popup …: list them, write one to start from, open one.
pub fn run(args: &[String]) -> Result<(), String> {
    let root = PathBuf::from(mallee::sub::root()?);
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] | ["list"] => {
            for p in list(&root) {
                match p.source {
                    Source::TypingGame => println!("type  Typing game · built-in (Python 3)"),
                    Source::Project(path) | Source::Personal(path) => println!("{}  {}", p.name, path.display()),
                }
            }
            Ok(())
        }
        ["new", name, rest @ ..] if !name.starts_with('-') && !name.contains('/') => {
            let dir = if rest.contains(&"--mine") { crate::config_file("popups") } else { root.join(".mallee/popups") };
            let path = dir.join(name);
            if path.exists() { return Err(format!("{} is there already", path.display())); }
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            std::fs::write(&path, STARTER.replace("NAME", name)).map_err(|e| e.to_string())?;
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
            println!("{}\nedit it to make it yours; ⌃K opens it as Popup · {name}", path.display());
            Ok(())
        }
        ["open", name] => {
            let p = list(&root).into_iter().find(|p| p.name == *name).ok_or_else(|| format!("no popup {name}: mallee popup lists them"))?;
            if let Some(mut c) = open(&p, &root, &std::env::var("MALLEE_AGENT").unwrap_or_default())? {
                c.status().map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        _ => Err(HELP.into()),
    }
}

#[test]
fn a_repositorys_popup_comes_before_yours_of_the_same_name_and_only_executables_count() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let repo = root.join(".mallee/popups");
    std::fs::create_dir_all(&repo).unwrap();
    for (name, mode) in [("type.sh", 0o755), ("notes.txt", 0o644), ("board", 0o755), ("a-board", 0o755)] {
        std::fs::write(repo.join(name), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(repo.join(name), std::fs::Permissions::from_mode(mode)).unwrap();
    }
    let all = list(root);
    assert!(!all.iter().any(|p| p.name == "notes"));
    assert_eq!(all.iter().filter(|p| p.name == "type").count(), 1);
    assert_eq!(complete(root, "type")[0].hint, "Project popup");
    let rows = complete(root, "board");
    assert_eq!(rows[0].insert, "/popup board");
    assert!(rows.iter().any(|r| r.label == "a-board"));
}
