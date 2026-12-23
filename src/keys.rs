//! Terminal remaps and scoped action keys in ~/.config/mallee/keys.toml.

use std::collections::HashMap;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const PREFIX: &str = "ctrl-q";
const WORKSPACE_PREFIX: &str = "ctrl-z";

fn file() -> std::path::PathBuf {
    crate::config_file("keys.toml")
}

fn source() -> Result<String, String> {
    match std::fs::read_to_string(file()) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("keys.toml · {e}")),
    }
}

/// "Edit keys…": the file, written with a guide first if there is none, opened in the text editor
/// (macOS's open -t, else xdg-open). What was done, said; saved, it is read again at once.
pub fn edit() -> String {
    let f = file();
    if !f.exists() {
        let guide = format!("# mallee's keys. Saved, they are read again at once.\n\
# [terminal]: the terminal mallee, a key = the key it stands for (\"none\" takes it away)\n\
\n\
# Run mallee keys to see the names and current bindings. Use \"none\" to disable.\n\
prefix = \"{PREFIX}\"\n\
workspace-prefix = \"{WORKSPACE_PREFIX}\"\n\n\
[terminal]\n# \"ctrl-y\" = \"ctrl-r\"\n\n\
[panes]\n# new-tab = \"t\"\n\n\
[workspace]\n# layout = \"i\"\n\n\
[sidebar]\n# close = \"x\"\n\n\
[worktrees]\n# new-worktree = \"c\"\n\n\
[layout]\n# save = [\"enter\", \"s\"]\n\n\
[questions]\n# up = [\"up\", \"k\"]\n# down = [\"down\", \"j\"]\n");
        if let Err(e) = f.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&f, guide)) {
            return format!("{}: {e}", f.display());
        }
    }
    let opener = if cfg!(target_os = "macos") { ("open", vec!["-t"]) } else { ("xdg-open", vec![]) };
    match std::process::Command::new(opener.0).args(&opener.1).arg(&f).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn() {
        Ok(_) => format!("{} opened: saved, it is read again at once", f.display()),
        Err(_) => format!("keys are in {}", f.display()),
    }
}

/// A key as the file writes it ("ctrl-shift-left", "alt-x", "f2", "esc"): None when it is not one.
pub fn parse(s: &str) -> Option<(KeyCode, KeyModifiers)> {
    if s == "-" { return Some((KeyCode::Char('-'), KeyModifiers::NONE)); }
    let mut mods = KeyModifiers::NONE;
    let mut parts: Vec<&str> = s.split('-').collect();
    // "ctrl--" is ctrl and the minus key
    let last = if s.ends_with("--") {
        parts.truncate(parts.len() - 2);
        "-"
    } else {
        parts.pop()?
    };
    for m in parts {
        mods |= match m {
            "ctrl" => KeyModifiers::CONTROL,
            "alt" | "opt" => KeyModifiers::ALT,
            "shift" => KeyModifiers::SHIFT,
            "cmd" | "super" => KeyModifiers::SUPER,
            _ => return None,
        };
    }
    let code = match last {
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "enter" | "return" => KeyCode::Enter,
        "escape" | "esc" => KeyCode::Esc,
        "tab" if mods.contains(KeyModifiers::SHIFT) => {
            mods -= KeyModifiers::SHIFT;
            KeyCode::BackTab
        }
        "tab" => KeyCode::Tab,
        "space" => KeyCode::Char(' '),
        "backspace" => KeyCode::Backspace,
        "delete" => KeyCode::Delete,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" => KeyCode::PageUp,
        "pagedown" => KeyCode::PageDown,
        f if f.len() > 1 && f.starts_with('f') && f[1..].parse::<u8>().is_ok() => KeyCode::F(f[1..].parse().ok()?),
        c if c.chars().count() == 1 => KeyCode::Char(c.chars().next()?),
        _ => return None,
    };
    Some((code, mods))
}

/// The key as a key's press says it, to look it up: a letter's own shift is in its case.
fn norm(code: KeyCode, mods: KeyModifiers) -> (KeyCode, KeyModifiers) {
    match code {
        KeyCode::Char(c) if c.is_ascii_alphabetic() && mods.contains(KeyModifiers::SHIFT) => (KeyCode::Char(c.to_ascii_uppercase()), mods - KeyModifiers::SHIFT),
        KeyCode::Char(c) if c.is_ascii_uppercase() => (code, mods - KeyModifiers::SHIFT),
        _ => (code, mods),
    }
}

/// A key as macOS menus write it: ⌃R, ⌥H, ⇧tab, ↑, esc, F2.
pub fn label((code, mods): (KeyCode, KeyModifiers)) -> String {
    let mut s = String::new();
    for (m, sign) in [(KeyModifiers::CONTROL, "⌃"), (KeyModifiers::ALT, "⌥"), (KeyModifiers::SUPER, "⌘"), (KeyModifiers::SHIFT, "⇧")] {
        if mods.contains(m) {
            s.push_str(sign);
        }
    }
    s.push_str(&match code {
        KeyCode::Char(' ') => "space".into(),
        KeyCode::Char(c) if mods.is_empty() => c.to_string(),
        KeyCode::Char(c) => c.to_uppercase().to_string(),
        KeyCode::F(n) => format!("F{n}"),
        KeyCode::Up => "↑".into(),
        KeyCode::Down => "↓".into(),
        KeyCode::Left => "←".into(),
        KeyCode::Right => "→".into(),
        KeyCode::Enter => "⏎".into(),
        KeyCode::Esc => "esc".into(),
        KeyCode::Tab => "tab".into(),
        KeyCode::BackTab => "⇧tab".into(),
        KeyCode::Backspace => "⌫".into(),
        other => format!("{other:?}").to_lowercase(),
    });
    s
}

/// Your keys: each to the key it stands for, or None to take it away. What the file gets wrong, said.
type Binding = (KeyCode, KeyModifiers);

/// The first binding is also the internal action key used by menu clicks.
type Defaults = &'static [(&'static str, &'static str, &'static [KeyCode])];
use KeyCode::{Char, Down, Left, Right, Up};
const PANES: Defaults = &[
    ("sidebar", "Toggle sidebar", &[Char('b')]),
    ("enter-sidebar", "Enter sidebar", &[Char('e')]),
    ("focus-tree", "Focus worktree / show all", &[Char('f')]),
    ("commands", "Command palette with a draft", &[Char(':')]),
    ("worktrees", "Switch worktree", &[Char('w')]),
    ("new-tab", "New tab", &[Char('c')]),
    ("previous-tab", "Previous tab", &[Char('p')]),
    ("next-tab", "Next tab", &[Char('n')]),
    ("last-tab", "Last tab", &[Char('l')]),
    ("rename-tab", "Rename tab", &[Char(',')]),
    ("browse-files", "Browse files", &[Char('g')]),
    ("close-document", "Close thread tab", &[Char('X')]),
    ("all-documents", "All thread tabs", &[KeyCode::Enter]),
    ("new-shell", "New shell tab", &[Char('C')]),
    ("split-terminal", "Terminal beside the thread", &[Char('T')]),
    ("split-right", "Split right", &[Char('|'), Char('%')]),
    ("split-down", "Split down", &[Char('-'), Char('"')]),
    ("left", "Move left", &[Left, Char('h')]),
    ("right", "Move right", &[Right]),
    ("up", "Move up", &[Up, Char('k')]),
    ("down", "Move down", &[Down, Char('j')]),
    ("next-pane", "Next pane", &[Char('o')]),
    ("zoom", "Zoom pane", &[Char('z')]),
    ("numbers", "Pane numbers", &[Char('q')]),
    ("break-pane", "Move pane to tab", &[Char('!')]),
    ("terminal", "Agent terminal", &[Char('v')]),
    ("read", "Read thread", &[Char('[')]),
    ("shortcuts", "Keyboard shortcuts", &[Char('?')]),
];

/// A workspace action by its keys.toml name: the internal key the leader menu runs.
pub fn workspace_action(name: &str) -> Option<char> {
    WORKSPACE.iter().find(|(n, ..)| *n == name).and_then(|(.., keys)| match keys.first() { Some(Char(c)) => Some(*c), _ => None })
}

pub const SETTINGS: &str = "Settings · Layout and appearance";

const WORKSPACE: Defaults = &[
    ("projects", "Projects", &[Char('p')]),
    ("worktrees", "Switch worktree", &[Char('w')]),
    ("new-worktree", "New worktree", &[Char('n')]),
    ("stack", "Branch stack", &[Char('s')]),
    ("sidebar", "Toggle sidebar", &[Char('b')]),
    ("enter-sidebar", "Focus sidebar", &[Char('e')]),
    ("right-sidebar", "Toggle right sidebar", &[Char('i')]),
    ("focus-tree", "Focus worktree / show all", &[Char('f')]),
    ("jobs", "Jobs and servers", &[Char('j')]),
    ("review", "Review", &[Char('v')]),
    ("conversations", "Conversations", &[Char('l')]),
    ("recover", "Recover draft", &[Char('d')]),
    ("reconnect", "Reconnect", &[Char('r')]),
    ("agent", "Agent or model", &[Char('a'), Char('m')]),
    ("terminal", "Agent terminal", &[Char('o')]),
    ("queue", "Recover queue", &[Char('q')]),
    ("tools", "Tool calls", &[Char('t')]),
    ("thinking", "Thinking", &[Char('h')]),
    ("popups", "Popups", &[Char('u')]),
    ("browser", "Open in the browser", &[Char('k')]),
    ("mode", "Switch Chat / Canvas", &[Char('c')]),
    ("inbox", "Inbox", &[Char('x')]),
    ("agents", "Agents, board, memory", &[Char('g')]),
    ("shell", "Shell", &[Char('$')]),
    ("agent-commands", "Agent commands", &[Char('/')]),
    ("turn-stats", "Turn stats", &[Char('y')]),
    ("usage", "Usage", &[Char('%')]),
    ("stop-all", "Stop all agents", &[Char('!')]),
    ("commands", "Commands", &[Char(':')]),
    ("layout", SETTINGS, &[Char(',')]),
    ("shortcuts", "Keyboard shortcuts", &[Char('?')]),
];

/// Actions that came after files that may already bind their keys: each yields.
const LATER: &[&str] = &["right-sidebar", "popups", "mode", "inbox", "agents", "shell", "agent-commands", "turn-stats", "usage", "commands", "browser", "stop-all"];

const SIDEBAR: Defaults = &[
    ("up", "Move up", &[Up, Char('k')]),
    ("down", "Move down", &[Down, Char('j')]),
    ("first", "First item", &[Char('g')]),
    ("last", "Last item", &[Char('G')]),
    ("open", "Open", &[KeyCode::Enter]),
    ("collapse", "Fold", &[Left, Char('h')]),
    ("expand", "Unfold or open", &[Right, Char('l')]),
    ("fold", "Toggle fold", &[Char(' ')]),
    ("fold-all", "Fold or unfold all worktrees", &[Char('z')]),
    ("previous-worktree", "Previous worktree", &[Char('[')]),
    ("next-worktree", "Next worktree", &[Char(']')]),
    ("focus-tree", "Focus worktree / show all", &[Char('f')]),
    ("projects", "Projects", &[Char('p')]),
    ("worktrees", "Show one worktree", &[Char('w')]),
    ("new-worktree", "New worktree", &[Char('n')]),
    ("archive", "Archive thread", &[Char('a')]),
    ("menu", "Thread menu", &[Char('.')]),
    ("options", "List options", &[Char('o')]),
    ("move-down", "Move down by hand", &[Char('J')]),
    ("move-up", "Move up by hand", &[Char('K')]),
    ("close", "Close sidebar", &[Char('q')]),
    ("back", "Return to draft", &[KeyCode::Esc, KeyCode::Tab]),
];

const WORKTREES: Defaults = &[
    ("up", "Previous row", &[Up, Char('k')]),
    ("down", "Next row", &[Down, Char('j')]),
    ("first", "First row", &[KeyCode::Home]),
    ("last", "Last row", &[KeyCode::End]),
    ("page-up", "Page up", &[KeyCode::PageUp]),
    ("page-down", "Page down", &[KeyCode::PageDown]),
    ("open", "Open project or worktree", &[KeyCode::Enter]),
    ("back", "Clear filter or go back", &[KeyCode::Esc]),
    ("close", "Close picker", &[Char('q')]),
    ("find", "Filter rows", &[Char('/')]),
    ("refresh", "Refresh list", &[Char('r')]),
    ("add", "Add folder", &[Char('a')]),
    ("forget", "Forget project", &[Char('f')]),
    ("prefix", "Set branch prefix", &[Char('p')]),
    ("new-worktree", "New worktree from selection", &[Char('n')]),
    ("remove", "Remove worktree", &[Char('d')]),
];

const QUESTIONS: Defaults = &[
    ("up", "Previous option", &[Up]),
    ("down", "Next option", &[Down]),
    ("previous", "Previous question", &[Left, KeyCode::BackTab]),
    ("next", "Next question", &[Right]),
    ("note", "Add Codex note or next question", &[KeyCode::Tab]),
    ("page-up", "Scroll question up", &[KeyCode::PageUp]),
    ("page-down", "Scroll question down", &[KeyCode::PageDown]),
    ("toggle", "Toggle option", &[Char(' ')]),
    ("reset", "Reset checkbox changes", &[KeyCode::Backspace]),
    ("submit", "Choose or send", &[KeyCode::Enter]),
    ("cancel", "Dismiss question", &[KeyCode::Esc]),
];

const LAYOUT: Defaults = &[
    ("find", "Search settings", &[Char('/')]),
    ("up", "Previous setting", &[Up, Char('k')]),
    ("down", "Next setting", &[Down, Char('j')]),
    ("left", "Previous value / move left", &[Left, Char('h')]),
    ("right", "Next value / move right", &[Right, Char('l')]),
    ("toggle", "Toggle value or button", &[Char(' ')]),
    ("next-page", "Next page", &[KeyCode::Tab]),
    ("previous-page", "Previous page", &[KeyCode::BackTab]),
    ("first", "First setting", &[KeyCode::Home]),
    ("last", "Last setting", &[KeyCode::End]),
    ("page-up", "Page up", &[KeyCode::PageUp]),
    ("page-down", "Page down", &[KeyCode::PageDown]),
    ("save", "Save layout", &[KeyCode::Enter]),
    ("undo", "Undo last saved layout", &[Char('u')]),
    ("cancel", "Cancel changes", &[KeyCode::Esc]),
];

#[derive(Clone)]
pub struct Chords {
    defaults: Defaults,
    keys: HashMap<KeyCode, Vec<KeyCode>>,
}

fn suffix(k: KeyCode) -> String {
    match k {
        Char(' ') => "space".into(),
        Char(c) => c.to_string(),
        _ => label((k, KeyModifiers::NONE)),
    }
}

impl Chords {
    fn new(defaults: Defaults) -> Self {
        Self { defaults, keys: defaults.iter().map(|(_, _, codes)| (codes[0], codes.to_vec())).collect() }
    }

    fn configure(&mut self, table: &toml::Table, group: &str) -> Result<(), String> {
        let Some(section) = table.get(group) else { return Ok(()) };
        let section = section.as_table().ok_or("expected a table")?;
        let mut next = Self::new(self.defaults);
        for (name, key) in section {
            let Some((_, _, codes)) = self.defaults.iter().find(|(action, _, _)| action == name) else {
                return Err(format!("unknown action {name}"));
            };
            let values = key.as_array().map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(key));
            let mut chosen = vec![];
            if key.as_str() != Some("none") {
                for value in values {
                    let code = match value.as_str().and_then(parse) {
                        Some((KeyCode::F(1), _)) if matches!(group, "sidebar" | "questions") => return Err("F1 opens shortcuts".into()),
                        Some((Char('0'..='9'), _)) if group == "questions" => return Err("digits select options".into()),
                        Some((key, KeyModifiers::NONE)) if matches!(group, "sidebar" | "layout" | "worktrees" | "questions") => key,
                        Some((key @ (Left | Right | Up | Down | KeyCode::Enter), KeyModifiers::NONE)) => key,
                        Some((Char(c), KeyModifiers::NONE)) if c.is_ascii_graphic() && !c.is_ascii_digit() && c != ';' => Char(c),
                        _ => return Err(format!("{name} needs a letter, symbol, arrow name, enter or \"none\"")),
                    };
                    chosen.push(code);
                }
            }
            next.keys.insert(codes[0], chosen);
        }
        // These came after files that may already bind their keys: they yield.
        for (name, _, codes) in self.defaults.iter().filter(|(n, ..)| group == "sidebar" && matches!(*n, "collapse" | "expand" | "menu" | "options" | "move-down" | "move-up" | "fold-all" | "previous-worktree" | "next-worktree")) {
            if section.contains_key(*name) { continue; }
            let taken: Vec<KeyCode> = next.keys.iter().filter(|(a, _)| **a != codes[0]).flat_map(|(_, k)| k.clone()).collect();
            if let Some(keys) = next.keys.get_mut(&codes[0]) { keys.retain(|k| !taken.contains(k)); }
        }
        for (name, _, codes) in self.defaults.iter().filter(|(n, ..)| group == "workspace" && LATER.contains(n)) {
            if !section.contains_key(*name) && next.keys.iter().any(|(&action, keys)| action != codes[0] && keys.contains(&codes[0])) {
                next.keys.insert(codes[0], vec![]);
            }
        }
        let mut used = HashMap::new();
        for (name, _, codes) in self.defaults {
            for &code in &next.keys[&codes[0]] {
                if let Some(other) = used.insert(code, name) {
                    return Err(format!("{} is bound to both {other} and {name}", suffix(code)));
                }
            }
        }
        *self = next;
        Ok(())
    }

    pub fn action(&self, key: KeyCode) -> Option<KeyCode> {
        self.keys.iter().find_map(|(&action, keys)| keys.contains(&key).then_some(action))
    }

    pub fn shown(&self, action: char) -> String {
        self.captions(Char(action), None).next().unwrap_or_default()
    }

    // Prefix suffixes are read literally. Sidebar and Layout receive terminal remaps first.
    fn captions<'a>(&'a self, action: KeyCode, terminal: Option<&'a Keys>) -> impl Iterator<Item = String> + 'a {
        self.keys.get(&action).into_iter().flatten().filter_map(move |&key| match terminal {
            Some(keys) => keys.physical((key, KeyModifiers::NONE)).map(label),
            None => Some(suffix(key)),
        })
    }

    pub fn hint(&self, terminal: &Keys, action: KeyCode, label: &str) -> String {
        let key = self.captions(action, Some(terminal)).next().unwrap_or_default();
        let key = match key.as_str() { "esc" => "Esc", "tab" => "Tab", "⏎" => "Enter", _ => &key };
        if key.is_empty() { label.to_string() } else if label.is_empty() { key.into() } else { format!("{key} {label}") }
    }

    pub fn help(&self, terminal: Option<&Keys>) -> Vec<(&'static str, String)> {
        self.defaults.iter().map(|(_, title, codes)| {
            let keys = self.captions(codes[0], terminal).collect::<Vec<_>>().join(" / ");
            (*title, keys)
        }).collect()
    }

    pub fn bindings(&self) -> impl Iterator<Item = (KeyCode, KeyCode)> + '_ {
        self.keys.iter().flat_map(|(&action, keys)| keys.iter().map(move |&key| (key, action)))
    }
}

#[derive(Clone)]
pub struct Keys {
    map: HashMap<Binding, Option<Binding>>,
    prefix: Option<Binding>,
    workspace_prefix: Option<Binding>,
    pub panes: Chords,
    pub workspace: Chords,
    pub sidebar: Chords,
    pub worktrees: Chords,
    pub layout: Chords,
    pub questions: Chords,
}

impl Default for Keys {
    fn default() -> Self {
        Self { map: HashMap::new(), prefix: parse(PREFIX), workspace_prefix: parse(WORKSPACE_PREFIX),
            panes: Chords::new(PANES), workspace: Chords::new(WORKSPACE),
            sidebar: Chords::new(SIDEBAR), worktrees: Chords::new(WORKTREES), layout: Chords::new(LAYOUT),
            questions: Chords::new(QUESTIONS) }
    }
}

impl Keys {
    /// When the file was last written (None: there is none), to read it again once it changes.
    pub fn written() -> Option<std::time::SystemTime> {
        std::fs::metadata(file()).and_then(|m| m.modified()).ok()
    }

    pub fn read() -> (Keys, Vec<String>) {
        match source() {
            Ok(text) => {
                let (keys, errors) = Self::from(&text);
                (if errors.is_empty() { keys } else { Self::default() }, errors)
            }
            Err(e) => (Self::default(), vec![e]),
        }
    }

    pub fn from(text: &str) -> (Keys, Vec<String>) {
        let (mut keys, mut wrong) = (Keys::default(), vec![]);
        let table: toml::Table = match text.parse() {
            Ok(t) => t,
            Err(e) => return (keys, vec![format!("keys.toml: {}", e.message())]),
        };
        for (name, prefix) in [("prefix", &mut keys.prefix), ("workspace-prefix", &mut keys.workspace_prefix)] {
            let Some(value) = table.get(name) else { continue };
            match value.as_str() {
                Some("none") => *prefix = None,
                Some(k) if let Some((code, mods)) = parse(k) => *prefix = Some(norm(code, mods)),
                _ => wrong.push(format!("keys.toml: {name} needs a key or \"none\"")),
            }
        }
        if keys.prefix.is_some() && keys.prefix == keys.workspace_prefix {
            // A pre-existing pane prefix on Ctrl+Z already took precedence over the workspace.
            if table.contains_key("workspace-prefix") {
                wrong.push("keys.toml: choose different keys for prefix and workspace-prefix".into());
            }
            keys.workspace_prefix = None;
        }
        for (group, chords) in [("panes", &mut keys.panes), ("workspace", &mut keys.workspace),
                                ("sidebar", &mut keys.sidebar), ("worktrees", &mut keys.worktrees), ("layout", &mut keys.layout),
                                ("questions", &mut keys.questions)] {
            if let Err(e) = chords.configure(&table, group) {
                wrong.push(format!("keys.toml [{group}] {e}"));
            }
        }
        let Some(t) = table.get("terminal") else { return (keys, wrong) };
        let Some(t) = t.as_table() else {
            wrong.push("keys.toml [terminal] expected a table".into());
            return (keys, wrong);
        };
        for (key, to) in t {
            let Some(from) = parse(key) else {
                wrong.push(format!("keys.toml: [terminal] \"{key}\" is not a key"));
                continue;
            };
            let to = match to.as_str() {
                Some("none") => None,
                Some(k) => match parse(k) {
                    Some(k) => Some(k),
                    None => {
                        wrong.push(format!("keys.toml: [terminal] \"{key}\" = \"{k}\": not a key"));
                        continue;
                    }
                },
                None => {
                    wrong.push(format!("keys.toml: [terminal] \"{key}\" names a key, in quotes"));
                    continue;
                }
            };
            let from = norm(from.0, from.1);
            if keys.map.insert(from, to.map(|(c, m)| norm(c, m))).is_some() {
                wrong.push(format!("keys.toml [terminal] {} is bound twice", label(from)));
            }
        }
        (keys, wrong)
    }

    /// A key of mallee's as you press it now, for showing (⌃K's list): your key that stands for it where
    /// you have one, nothing where you took it away, else itself. Words that are no key (/stack) as they are.
    pub fn shown(&self, mallees: &str) -> String {
        if let Some((first, last)) = mallees.split_once(' ') && first == last {
            let key = self.shown(first);
            return if key.is_empty() { key } else { format!("{key} {key}") };
        }
        if mallees.contains(" / ") {
            return mallees.split(" / ").map(|key| self.shown(key)).filter(|k| !k.is_empty()).collect::<Vec<_>>().join(" / ");
        }
        if let Some((leader @ ("prefix" | "ctrl-z"), suffix)) = mallees.split_once(' ') {
            let (key, scope) = match self.pane_prefix().filter(|_| leader == "prefix") {
                Some(k) => (label(k), &self.panes),
                None => (self.shown("ctrl-z"), &self.workspace),
            };
            let suffix = suffix.chars().next().map(|c| scope.shown(c)).unwrap_or_default();
            return if key.is_empty() || suffix.is_empty() { String::new() } else { format!("{key} {suffix}") };
        }
        if mallees == WORKSPACE_PREFIX {
            return self.workspace_prefix.and_then(|key| self.physical(key)).map(label).unwrap_or_default();
        }
        let Some(k) = parse(mallees).map(|(c, m)| norm(c, m)) else { return mallees.to_string() };
        if Some(k) == self.prefix || Some(k) == self.workspace_prefix { return String::new(); }
        self.physical(k).map(label).unwrap_or_default()
    }

    /// Resolve the whole chord first. Its second key is literal and case-sensitive.
    pub fn shortcut(&self, action: &str) -> String {
        if action.starts_with("prefix ") && self.pane_prefix().is_none() { return String::new(); }
        self.shown(action).split_whitespace().map(|key| {
            if key.len() == 1 && key.as_bytes()[0].is_ascii_uppercase() {
                return format!("Shift+{key}");
            }
            if key.len() == 1 { return key.to_ascii_uppercase(); }
            key.replace('⌃', "Ctrl+").replace('⌥', "Alt+").replace('⇧', "Shift+").replace('⌘', "Cmd+")
                .replace('⏎', "Enter").replace("tab", "Tab")
        }).collect::<Vec<_>>().join(" then ")
    }

    fn aliases(&self, key: Binding) -> impl Iterator<Item = Binding> + '_ {
        self.map.iter().filter_map(move |(&from, &to)| (to == Some(key)).then_some(from))
    }

    fn physical(&self, key: Binding) -> Option<Binding> {
        self.aliases(key).min_by_key(|&from| label(from)).or_else(|| (!self.map.contains_key(&key)).then_some(key))
    }

    pub fn pane_prefixes(&self) -> impl Iterator<Item = Binding> + '_ {
        self.prefix.into_iter().flat_map(|key| self.aliases(key).chain((!self.map.contains_key(&key)).then_some(key)))
    }

    pub fn pane_prefix(&self) -> Option<Binding> {
        self.prefix.and_then(|key| self.physical(key))
    }

    pub fn starts_panes(&self, key: KeyEvent) -> bool {
        self.prefix == Some(norm(key.code, key.modifiers))
    }

    pub fn starts_workspace(&self, key: KeyEvent) -> bool {
        self.workspace_prefix == Some(norm(key.code, key.modifiers))
    }

    /// A disabled shortcut leaves a clickable label.
    pub fn hint(&self, binding: &str, title: &str) -> String {
        let key = self.shown(binding);
        let key = if binding.contains(' ') { key.to_uppercase() } else {
            match key.as_str() { "tab" => "Tab".into(), "esc" => "Esc".into(), "⏎" => "Enter".into(), _ => key }
        };
        if key.is_empty() { title.into() } else { format!("{key} {title}") }
    }

    pub fn button(&self, title: &str, binding: &str) -> String {
        let key = self.shown(binding);
        match key.as_str() {
            "" => title.into(),
            "⏎" => format!("{title} ↵"),
            _ => format!("{title} {key}"),
        }
    }

    /// The key pressed, as mallee takes it: the one it stands for, or None when taken away.
    pub fn map(&self, mut key: KeyEvent) -> Option<KeyEvent> {
        match self.map.get(&norm(key.code, key.modifiers)) {
            None => Some(key),
            Some(None) => None,
            Some(Some((code, mods))) => {
                (key.code, key.modifiers) = (*code, *mods);
                Some(key)
            }
        }
    }
}

/// Readable and valid input to the same parser, including all inherited actions.
fn effective(text: &str) -> Result<String, String> {
    let (keys, wrong) = Keys::from(text);
    if !wrong.is_empty() { return Err(wrong.join(" · ")); }
    let source = text.parse::<toml::Table>().map_err(|e| e.to_string())?;
    let mut out = toml::Table::new();
    out.insert("prefix".into(), source.get("prefix").cloned().unwrap_or_else(|| PREFIX.into()));
    let workspace = if keys.workspace_prefix.is_some() { WORKSPACE_PREFIX } else { "none" };
    out.insert("workspace-prefix".into(), source.get("workspace-prefix").cloned().unwrap_or_else(|| workspace.into()));
    out.insert("terminal".into(), source.get("terminal").cloned().unwrap_or_else(|| toml::Table::new().into()));
    for (name, scope) in [("panes", keys.panes), ("workspace", keys.workspace), ("sidebar", keys.sidebar), ("worktrees", keys.worktrees),
                          ("layout", keys.layout), ("questions", keys.questions)] {
        let mut section = toml::Table::new();
        for (action, _, defaults) in scope.defaults {
            let names = scope.keys[&defaults[0]].iter().map(|c| toml::Value::String(match c {
                Char(' ') => "space".into(),
                Char(c) => c.to_string(),
                KeyCode::BackTab => "shift-tab".into(),
                KeyCode::F(n) => format!("f{n}"),
                _ => format!("{c:?}").to_lowercase(),
            })).collect::<Vec<_>>();
            let value = match names.as_slice() { [] => "none".into(), [one] => one.clone(), _ => toml::Value::Array(names) };
            section.insert((*action).into(), value);
        }
        out.insert(name.into(), section.into());
    }
    toml::to_string(&out).map_err(|e| e.to_string())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let usage = "mallee keys [show | check] · print terminal bindings or check keys.toml";
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] | ["show"] => println!("# {}\n{}", file().display(), effective(&source()?)?),
        ["check"] => { effective(&source()?)?; println!("Valid shortcuts · {}", file().display()); }
        ["help" | "--help" | "-h"] => println!("{usage}\n{}", file().display()),
        _ => return Err(usage.into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_shortcuts_round_trip_and_leave_typing_alone() {
        let text = "[sidebar]\nclose='x'\n[layout]\nsave=['s', 'enter', 'f4']\n[workspace]\nlayout='i'\n[panes]\nzoom='none'";
        let show = effective(text).unwrap();
        assert_eq!(show, effective(&show).unwrap());
        let (k, errors) = Keys::from(&show);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(k.sidebar.action(Char('x')), Some(Char('q')));
        assert_eq!(k.layout.action(Char('s')), Some(KeyCode::Enter));
        assert_eq!(k.shown("ctrl-z ,"), "⌃Z i");
        assert_eq!(k.map(Char('s').into()).unwrap().code, Char('s'));
        assert!(effective("[layout]\nsave='k'").is_err());
        assert!(effective("[questions]\ndown='2'").is_err());
        assert!(effective("[questions]\ntoggle='f1'").is_err());
        assert!(effective("[questions]\ndown='j'\nup='k'\nsubmit='f4'").is_ok());
        assert!(effective("[sidebar]\nopen='f1'").is_err());
        assert!(effective("[terminal]\nesc='none'\nescape='ctrl-a'").is_err());
    }

    #[test]
    fn prefix_works_even_without_a_terminal_section() {
        assert_eq!(Keys::from("").0.prefix, parse("ctrl-q"));
        assert_eq!(Keys::from("prefix = 'ctrl-g'").0.prefix, parse("ctrl-g"));
        assert!(Keys::from("prefix = 'none'").0.prefix.is_none());
        assert!(!Keys::from("prefix = true").1.is_empty());
        let (keys, wrong) = Keys::from("prefix = 'ctrl-z'\nworkspace-prefix = 'ctrl-y'");
        assert!(wrong.is_empty());
        assert_eq!(keys.shown("ctrl-z ,"), "⌃Y ,");
        assert_eq!(keys.shown("prefix c"), "⌃Z c");
        assert_eq!(keys.shown("ctrl-y"), "");
        assert!(effective("prefix = 'ctrl-y'\nworkspace-prefix = 'ctrl-y'").is_err());
        let legacy = effective("prefix = 'ctrl-z'").unwrap();
        assert_eq!(effective(&legacy).unwrap(), legacy);
        assert_eq!(Keys::from(&legacy).0.shown("ctrl-z ,"), "");
    }

    #[test]
    fn pane_and_workspace_actions_rebind_independently() {
        let (k, errors) = Keys::from("prefix='ctrl-b'\n[panes]\nsidebar='s'\nsplit-right=['x','|']\nzoom='none'\n[workspace]\nsidebar='u'");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(k.shown("prefix b"), "⌃B s");
        assert_eq!(k.shown("ctrl-z b"), "⌃Z u");
        assert_eq!(k.panes.action(Char('b')), None);
        assert_eq!(k.panes.action(Char('x')), Some(Char('|')));
        assert_eq!(k.panes.action(Char('|')), Some(Char('|')));
        assert_eq!(k.panes.action(Char('z')), None);
        assert_eq!(k.shown("prefix z"), "");
        assert_eq!(k.map(KeyEvent::from(Char('s'))).unwrap().code, Char('s'));
        for bad in ["sidebar='c'", "sidebar='4'", "other='t'", "new-tab=7"] {
            let (k, errors) = Keys::from(&format!("[panes]\n{bad}"));
            assert!(!errors.is_empty());
            assert_eq!(k.shown("prefix b"), "⌃Q b");
        }
    }

    #[test]
    fn fold_keys_yield_to_an_existing_sidebar_binding() {
        let text = "[sidebar]\nopen = [\"enter\", \"l\"]\nup = ['k', 'left']";
        let (keys, errors) = Keys::from(text);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(keys.sidebar.action(Char('l')), Some(KeyCode::Enter));
        assert_eq!(keys.sidebar.action(Right), Some(Right));
        assert_eq!(keys.sidebar.action(Left), Some(KeyCode::Up));
        assert_eq!(keys.sidebar.action(Char('h')), Some(Left));
        assert!(effective(text).is_ok());
        assert_eq!(Keys::default().sidebar.action(Char('l')), Some(Right));
    }

    #[test]
    fn right_sidebar_yields_to_an_existing_workspace_binding() {
        assert_eq!(Keys::default().shown("ctrl-z i"), "⌃Z i");
        let text = "[workspace]\nlayout='i'";
        let (keys, errors) = Keys::from(text);
        assert!(errors.is_empty());
        assert_eq!(keys.shown("ctrl-z i"), "");
        assert_eq!(keys.workspace.action(Char('i')), Some(Char(',')));
        assert_eq!(Keys::from(&effective(text).unwrap()).0.shown("ctrl-z i"), "");
        assert_eq!(Keys::from("[workspace]\nright-sidebar='g'").0.shown("ctrl-z i"), "⌃Z g");
        assert!(effective("[workspace]\nlayout='i'\nright-sidebar='i'").is_err());
    }

    #[test]
    fn sidebar_menu_keys_yield_to_an_existing_sidebar_binding() {
        let (keys, errors) = Keys::from("[sidebar]\nopen = ['o', '.']\ndown = 'J'\nup = 'K'");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(['o', '.', 'J', 'K'].map(|c| keys.sidebar.action(Char(c))), [Some(KeyCode::Enter), Some(KeyCode::Enter), Some(Down), Some(Up)]);
    }

    #[test]
    fn home_hints_follow_both_halves_of_a_chord() {
        let (k, errors) = Keys::from("prefix='ctrl-b'\n[workspace]\nprojects='i'\nnew-worktree='N'\n[panes]\nnew-tab='t'\n[terminal]\nctrl-y='ctrl-z'\nctrl-r='none'");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(k.shortcut("ctrl-z p"), "Ctrl+Y then I");
        assert_eq!(k.shortcut("ctrl-z n"), "Ctrl+Y then Shift+N");
        assert_eq!(k.shortcut("prefix c"), "Ctrl+B then T");
        assert_eq!(k.shortcut("ctrl-r"), "");
        assert_eq!(Keys::from("prefix='none'").0.shortcut("prefix c"), "");
        assert_eq!(Keys::from("[workspace]\nprojects='none'").0.shortcut("ctrl-z p"), "");
    }

    #[test]
    fn a_key_is_shown_as_you_press_it_now() {
        let (k, wrong) = Keys::from("[terminal]\n\"ctrl-y\" = \"ctrl-r\"\n\"ctrl-o\" = \"none\"\n");
        assert!(wrong.is_empty());
        assert_eq!(k.shown("ctrl-r"), "⌃Y", "yours, standing for mallee's");
        assert_eq!(k.shown("ctrl-o"), "", "taken away");
        assert_eq!(k.shown("shift-tab"), "⇧tab");
        assert_eq!(k.shown("/stack"), "/stack");
        assert_eq!(k.shown("prefix b"), "⌃Q b");
        assert_eq!(Keys::from("prefix = 'none'").0.shown("prefix w"), "⌃Z w");
        let (k, _) = Keys::from("[terminal]\nf3='ctrl-q'\nctrl-q='none'\nf4='enter'\nenter='none'\nf5='esc'");
        assert_eq!(k.shown("prefix w"), "F3 w");
        assert_eq!(k.button("Send", "enter"), "Send F4");
        assert_eq!(k.layout.hint(&k, KeyCode::Esc, "Cancel"), "F5 Cancel");
        assert_eq!(k.sidebar.hint(&k, KeyCode::Enter, "Open"), "F4 Open");
    }

    #[test]
    fn a_key_stands_for_another_or_is_taken_away() {
        let (keys, wrong) = Keys::from("[app]\n\"cmd-k\" = \"Palette\"\n[terminal]\n\"ctrl-j\" = \"down\"\n\"ctrl-n\" = \"none\"\n\"J\" = \"pagedown\"\n\"hyper-q\" = \"up\"\n");
        assert_eq!(wrong.len(), 1, "{wrong:?}");
        let k = |c, m| KeyEvent::new(c, m);
        assert_eq!(keys.map(k(KeyCode::Char('j'), KeyModifiers::CONTROL)).map(|e| e.code), Some(KeyCode::Down));
        assert_eq!(keys.map(k(KeyCode::Char('n'), KeyModifiers::CONTROL)), None);
        // shift-j as terminals send it: J, with or without shift
        assert_eq!(keys.map(k(KeyCode::Char('J'), KeyModifiers::SHIFT)).map(|e| e.code), Some(KeyCode::PageDown));
        assert_eq!(keys.map(k(KeyCode::Char('x'), KeyModifiers::NONE)).map(|e| e.code), Some(KeyCode::Char('x')));
        assert_eq!(parse("shift-tab"), Some((KeyCode::BackTab, KeyModifiers::NONE)));
        assert_eq!(parse("ctrl--"), Some((KeyCode::Char('-'), KeyModifiers::CONTROL)));
    }
}
