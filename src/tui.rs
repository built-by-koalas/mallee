//! Personal terminal layout. The old width and composer files supply defaults until a field is
//! set in tui.toml.
use crate::config_file;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side { Left, Right }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bar { Top, Bottom, Hidden }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Background { Black, Transparent, Solid }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode { Canvas, Chat }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Detail { Folded, Expanded, Hidden }

impl Detail {
    pub fn toggled(self) -> Self {
        if self == Self::Expanded { Self::Folded } else { Self::Expanded }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Output { Text, Markdown, Diff }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum ToolRule { Detail(Detail), Output(Output) }

/// The two composers share a transcript, but each can present it differently.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Thread {
    pub tools: Detail,
    pub thoughts: Detail,
    pub output_lines: u16,
    pub turn_stats: bool,
    pub compact: bool,
    pub message_band: bool,
    pub markdown: bool,
    pub highlight: bool,
    pub images: bool,
    pub question_options: bool,
    pub subagent_steps: bool,
    pub commits: bool,
    pub compactions: bool,
    pub context_meter: bool,
    tool: BTreeMap<String, ToolRule>,
    event: BTreeMap<String, Output>,
}

impl Default for Thread {
    fn default() -> Self {
        Self {
            tools: Detail::Folded, thoughts: Detail::Folded, output_lines: 4,
            turn_stats: true, compact: false, message_band: true, markdown: true,
            highlight: true, images: true, question_options: true, subagent_steps: true,
            commits: true, compactions: true, context_meter: true, tool: BTreeMap::new(), event: BTreeMap::new(),
        }
    }
}

fn rule<T: Copy>(rules: &BTreeMap<String, T>, agent: &str, name: &str) -> Option<T> {
    if rules.is_empty() { return None; }
    rules.get(&format!("{agent}:{name}")).or_else(|| rules.get(name)).copied()
}

/// Extra records emitted by a transcript reader, outside the built-in conversation controls.
pub fn extra_event(kind: &str) -> bool {
    !kind.trim().is_empty() && !kind.contains(char::is_control) && !matches!(kind,
        "asked" | "said" | "tool" | "did" | "thought" | "image" | "commit" | "compacted" |
        "answer" | "question" | "switch" | "sub" | "took")
}

/// An agent's own plumbing, nothing done for you: claude finding the tools it may load.
fn plumbing(tool: &str) -> bool {
    tool == "ToolSearch"
}

fn changes_files(tool: &str) -> bool {
    matches!(tool.to_ascii_lowercase().as_str(), "edit" | "multiedit" | "write" | "notebookedit" | "apply_patch")
}

impl Thread {
    pub fn same_tools(&self, next: &Self) -> bool {
        self.tools == next.tools && self.tool == next.tool
    }

    pub fn tool_detail(&self, agent: &str, name: &str) -> (Detail, Option<Output>) {
        match rule(&self.tool, agent, name) {
            Some(ToolRule::Output(format)) => (Detail::Expanded, Some(format)),
            Some(ToolRule::Detail(detail)) => (detail, None),
            // what changed a file shows its diff, as claude shows it, unless a rule folds it
            None if self.tools == Detail::Folded && changes_files(name) => (Detail::Expanded, None),
            None if plumbing(name) => (Detail::Hidden, None),
            None => (self.tools, None),
        }
    }

    pub fn event_format(&self, agent: &str, kind: &str) -> Option<Output> {
        rule(&self.event, agent, kind)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Button {
    Worktrees, New, Terminal, Mode, Review, Servers, Popups, Inbox, Sidebar, Projects,
    Agents, Shell, Commands, Shortcuts, Layout,
}

impl Button {
    pub const ALL: &[Self] = &[
        Self::Worktrees, Self::New, Self::Terminal, Self::Mode, Self::Review, Self::Servers, Self::Popups,
        Self::Inbox, Self::Sidebar, Self::Projects, Self::Agents, Self::Shell,
        Self::Commands, Self::Shortcuts, Self::Layout,
    ];
}

/// A button of your own on the thread toolbar: one of send, action or run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Custom {
    pub label: String,
    /// typed and sent as the draft is: a message, or a /command (mallee's or the agent's)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub send: String,
    /// a workspace action as keys.toml names it (tools, thinking, sidebar, review, jobs…)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub action: String,
    /// a shell command, run as a mallee job in this checkout, its output opened
    #[serde(skip_serializing_if = "String::is_empty")]
    pub run: String,
}

impl Custom {
    /// The job's name: the label as letters, digits and dashes.
    pub fn job(&self) -> String {
        let name: String = self.label.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        name.trim_matches('-').chars().take(64).collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Notes { #[default] All, Focused }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Questions {
    pub confirm: bool,
    pub notes: Notes,
    pub rows: u16,
}

impl Questions {
    pub fn preview(self) -> bool { self.confirm || self.notes == Notes::Focused }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Layout {
    pub sidebar: Side,
    pub sidebar_open: bool,
    pub sidebar_width: u16,
    pub projects: bool,
    pub branches: bool,
    pub tabs: Bar,
    pub background: Background,
    pub toolbar: Bar,
    pub home_buttons: Vec<Button>,
    pub thread_buttons: Vec<Button>,
    pub hints: bool,
    pub mode: Mode,
    pub width: u16,
    pub centered: bool,
    pub accent: String,
    pub canvas: Thread,
    pub chat: Thread,
    pub questions: Questions,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<Custom>,
}

impl Layout {
    pub fn thread(&self) -> &Thread {
        match self.mode { Mode::Canvas => &self.canvas, Mode::Chat => &self.chat }
    }

    pub fn thread_mut(&mut self) -> &mut Thread {
        match self.mode { Mode::Canvas => &mut self.canvas, Mode::Chat => &mut self.chat }
    }

    pub fn switch(&mut self) {
        self.mode = match self.mode { Mode::Canvas => Mode::Chat, Mode::Chat => Mode::Canvas };
    }
}

impl Default for Layout {
    fn default() -> Self {
        use Button::{New, Popups, Review, Servers, Terminal, Worktrees};
        let width = fs::read_to_string(config_file("width")).ok()
            .and_then(|s| s.trim().parse().ok()).filter(|n| *n == 0 || *n >= 40).unwrap_or(100);
        Self {
            sidebar: Side::Left,
            sidebar_open: true,
            sidebar_width: 0,
            projects: false,
            branches: true,
            tabs: Bar::Top,
            background: Background::Black,
            toolbar: Bar::Top,
            home_buttons: vec![Worktrees, New, Review, Servers, Popups],
            thread_buttons: vec![Terminal, Button::Mode, Review, Servers, Popups],
            hints: true,
            mode: if fs::read_to_string(config_file("write")).is_ok_and(|s| s.trim() == "canvas") { Mode::Canvas } else { Mode::Chat },
            width,
            centered: true,
            canvas: Thread::default(),
            chat: Thread::default(),
            questions: Questions::default(),
            buttons: Vec::new(),
            accent: String::new(),
        }
    }
}

pub fn written() -> Option<std::time::SystemTime> {
    fs::metadata(config_file("tui.toml")).and_then(|m| m.modified()).ok()
}

pub fn source() -> Result<String, String> {
    match fs::read_to_string(config_file("tui.toml")) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("tui.toml · {e}")),
    }
}

pub fn parse(text: &str) -> Result<Layout, String> {
    let l: Layout = toml::from_str(text).map_err(|e| format!("tui.toml · {}", e.message()))?;
    if l.sidebar_width != 0 && !(24..=80).contains(&l.sidebar_width) {
        return Err("tui.toml · sidebar-width needs 24–80 columns or 0 for auto".into());
    }
    if l.width != 0 && l.width < 40 {
        return Err("tui.toml · width needs at least 40 columns or 0 for full width".into());
    }
    if l.questions.rows != 0 && !(6..=40).contains(&l.questions.rows) {
        return Err("tui.toml · questions.rows needs 6–40 rows or 0 for auto".into());
    }
    if !l.accent.is_empty() && mallee::look::rgb(&l.accent).is_none() {
        return Err("tui.toml · accent needs #rrggbb".into());
    }
    for thread in [&l.canvas, &l.chat] {
        if thread.output_lines > 8 { return Err("tui.toml · output-lines needs 0–8".into()); }
        if thread.tool.keys().any(|n| n.trim().is_empty() || n.contains(char::is_control)) {
            return Err("tui.toml · expected a tool name".into());
        }
        for name in thread.event.keys() {
            let kind = name.split_once(':').map_or(name.as_str(), |(_, k)| k);
            if name.starts_with(':') || name.contains(char::is_control) || !extra_event(kind) {
                return Err("tui.toml · expected an extra event kind such as claude:command".into());
            }
        }
    }
    if l.home_buttons.contains(&Button::Terminal) { return Err("tui.toml · terminal needs an open thread. Use shell on Home.".into()); }
    for list in [&l.home_buttons, &l.thread_buttons] {
        if list.iter().enumerate().any(|(i, b)| list[..i].contains(b)) {
            return Err("tui.toml · duplicate toolbar button".into());
        }
    }
    for b in &l.buttons {
        let name = if b.label.trim().is_empty() { "a button" } else { b.label.as_str() };
        if b.label.trim().is_empty() || b.label.contains(char::is_control) || b.label.chars().count() > 24 {
            return Err("tui.toml · each [[buttons]] needs a label of 1–24 characters".into());
        }
        if [&b.send, &b.action, &b.run].iter().filter(|v| !v.trim().is_empty()).count() != 1 {
            return Err(format!("tui.toml · {name} needs exactly one of send, action or run"));
        }
        if !b.action.is_empty() && crate::keys::workspace_action(&b.action).is_none() {
            return Err(format!("tui.toml · {name}: no workspace action {:?} (see mallee keys)", b.action));
        }
        if !b.run.is_empty() && b.job().is_empty() {
            return Err(format!("tui.toml · {name}: a run button needs letters or digits in its label"));
        }
    }
    Ok(l)
}

pub fn load() -> Result<Layout, String> { parse(&source()?) }

/// Patch values in place so edits from Layout and agents keep comments and inherited defaults.
fn patch(table: &mut dyn toml_edit::TableLike, old: &toml::Table, new: &toml::Table) -> Result<(), String> {
    for (name, value) in new {
        if old.get(name) == Some(value) { continue; }
        if let Some(fields) = value.as_table() {
            if !table.contains_key(name) { table.insert(name, toml_edit::table()); }
            let nested = table.get_mut(name).and_then(|i| i.as_table_like_mut()).ok_or_else(|| format!("Expected a table for {name}"))?;
            patch(nested, old[name].as_table().ok_or("Invalid layout")?, fields)?;
        } else {
            let mut next = value.to_string().parse::<toml_edit::Value>().map_err(|e| e.to_string())?;
            if let Some(prev) = table.get_mut(name).and_then(|i| i.as_value_mut()) {
                *next.decor_mut() = prev.decor().clone();
                if prev.is_array() && prev.clone().decorated("", "").to_string().contains('#') {
                    return Err(format!("Edit {name} in tui.toml to preserve its comments"));
                }
                *prev = next;
            } else {
                table.insert(name, toml_edit::Item::Value(next));
            }
        }
    }
    for name in old.keys().filter(|n| !new.contains_key(*n)) { table.remove(name); }
    Ok(())
}

fn edited(text: &str, before: &Layout, after: &Layout) -> Result<String, String> {
    let mut doc = text.parse::<toml_edit::DocumentMut>().map_err(|e| e.to_string())?;
    let old = toml::Table::try_from(before).map_err(|e| e.to_string())?;
    let new = toml::Table::try_from(after).map_err(|e| e.to_string())?;
    patch(doc.as_table_mut(), &old, &new)?;
    let out = doc.to_string();
    if &parse(&out)? != after { return Err("Could not preserve the layout. Reload and try again.".into()); }
    Ok(out)
}

/// The old TOML includes comments and absent settings whose defaults may change later.
#[derive(Serialize, Deserialize)]
struct Undo {
    previous: Option<String>,
    saved: String,
}

fn lock_layout(text: &str) -> Result<fs::File, String> {
    let file = config_file("tui.toml");
    let dir = file.parent().unwrap();
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let lock = fs::File::open(dir).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "Layout is being saved. Try again.".to_string())?;
    if file.is_symlink() { return Err("Edit the linked tui.toml directly".into()); }
    if source()? != text { return Err("tui.toml changed elsewhere. Cancel and reopen Layout.".into()); }
    Ok(lock)
}

pub(crate) fn replace(name: &str, data: &[u8]) -> Result<(), String> {
    let file = config_file(name);
    if file.is_symlink() { return Err(format!("Edit the linked {name} directly")); }
    let dir = file.parent().unwrap();
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    tmp.write_all(data).map_err(|e| e.to_string())?;
    tmp.persist(file).map_err(|e| e.error.to_string())?;
    Ok(())
}

pub fn save(text: &str, before: &Layout, after: &Layout) -> Result<(), String> {
    let saved = edited(text, before, after)?;
    if saved == text { return Ok(()); }
    let _lock = lock_layout(text)?;
    let previous = config_file("tui.toml").exists().then(|| text.to_owned());
    let undo = Undo { previous, saved };
    replace("tui.undo.json", &serde_json::to_vec(&undo).map_err(|e| e.to_string())?)?;
    replace("tui.toml", undo.saved.as_bytes())
}

fn previous(text: &str) -> Result<Option<String>, String> {
    let record = config_file("tui.undo.json");
    if record.is_symlink() { return Err("Cannot use a linked layout backup".into()); }
    let data = fs::read(record).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "No saved layout change to undo".to_string(),
        _ => e.to_string(),
    })?;
    let undo: Undo = serde_json::from_slice(&data).map_err(|e| format!("Layout backup · {e}"))?;
    if undo.saved != text { return Err("Layout changed since the last save. Undo skipped.".into()); }
    Ok(undo.previous)
}

pub fn undo(text: &str) -> Result<Layout, String> {
    let _lock = lock_layout(text)?;
    let old = previous(text)?;
    let layout = parse(old.as_deref().unwrap_or_default())?;
    if let Some(old) = old {
        replace("tui.toml", old.as_bytes())?;
    } else {
        fs::remove_file(config_file("tui.toml")).map_err(|e| e.to_string())?;
    }
    // A leftover record cannot match the restored layout.
    let _ = fs::remove_file(config_file("tui.undo.json"));
    Ok(layout)
}

const HELP: &str = r#"mallee layout show                   Print the current TUI settings as TOML
mallee layout check                  Validate tui.toml without writing
mallee layout test                   Check settings and drive a disposable TUI with scripted agents
mallee layout set KEY VALUE …        Apply one or more pairs together
mallee layout undo                   Restore the last save unless the file has since changed

mallee layout set sidebar right toolbar bottom mode canvas
mallee layout set background solid
mallee layout set home-buttons '["worktrees","new","inbox","layout"]'
mallee layout set canvas.tools folded canvas.tool.claude:Edit expanded
mallee layout set canvas.tool.claude:PreviewMaps markdown
mallee layout set canvas.event.claude:command text
mallee layout set chat.thoughts hidden chat.output-lines 6
mallee layout set questions.confirm true questions.notes focused questions.rows 12
mallee layout set canvas.tool.claude:Edit inherit

Background is black by default, transparent (use the terminal background) or solid (dark grey).
Questions in both modes accept confirm (true to preview before sending), notes
(all or focused) and rows (6–40 or 0 for auto). Focused notes require confirmation.
Use chat.* and canvas.* independently. For tools use folded, expanded or hidden.
An exact agent:Tool rule wins over Tool, then tools. Use inherit to remove a rule.
For one named tool, text, markdown or diff shows its recorded output, even when
output-lines is 0. Previews are limited to 8 lines. Use TOML or unquoted words.
Use event.agent:kind for extra records in mallee thread show <id> --last 20 --json.
Extra records stay hidden until you select text, markdown or diff.
Buttons can include worktrees, new, terminal, mode, review, servers, inbox, sidebar,
projects, agents, shell, nvim, commands, shortcuts and layout. Changes reload live.
Add your own thread buttons in tui.toml, each with a label and one of:
  [[buttons]]  label = "Compact"  send = "/compact"     # a message or any /command
  [[buttons]]  label = "Tools"    action = "tools"      # a workspace action from keys.toml
  [[buttons]]  label = "Tests"    run = "cargo test"    # a job in this checkout, output opened"#;

fn setting(layout: &Layout, args: &[String]) -> Result<Layout, String> {
    if args.is_empty() || !args.len().is_multiple_of(2) { return Err(HELP.into()); }
    let mut values = toml::Table::try_from(layout).map_err(|e| e.to_string())?;
    for pair in args.as_chunks::<2>().0 {
        let (path, value) = (&pair[0], &pair[1]);
        let mut parts = path.splitn(3, '.').peekable();
        let mut target = &mut values;
        while let Some(name) = parts.next() {
            if parts.peek().is_some() {
                target = target.get_mut(name).and_then(toml::Value::as_table_mut).ok_or_else(|| format!("Unknown layout section in {path}"))?;
            } else if target.get(name).is_some_and(toml::Value::is_table) {
                return Err(format!("Choose a setting within {path}"));
            } else if value == "inherit" && matches!(path.split('.').nth(1), Some("tool" | "event")) {
                target.remove(name);
            } else {
                let v = value.parse::<toml::Value>().unwrap_or_else(|_| toml::Value::String(value.clone()));
                target.insert(name.into(), v);
            }
        }
    }
    parse(&toml::to_string(&values).map_err(|e| e.to_string())?)
}

pub fn run(args: &[String]) -> Result<(), String> {
    let path = config_file("tui.toml");
    if matches!(args.first().map(String::as_str), Some("--help" | "-h" | "help")) {
        println!("{HELP}\n\n{}", path.display());
        return Ok(());
    }
    let text = source()?;
    let layout = parse(&text)?;
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] | ["show"] => println!("# {}\n{}", path.display(), toml::to_string_pretty(&layout).map_err(|e| e.to_string())?),
        ["check"] => println!("Valid layout · {}", path.display()),
        ["undo"] => { undo(&text)?; println!("Previous layout restored · {}", path.display()); }
        ["test"] => {
            crate::keys::run(&["check".into()])?;
            println!("Valid layout · {}\nTesting your settings and sample settings in private sessions with scripted agents…", path.display());
            // A stop sent to the command's PID must reach the owner of the disposable sessions.
            use std::os::unix::process::CommandExt;
            let err = std::process::Command::new("python3")
                .args(["-I", "-u", "-c", include_str!("../tests/tui_terminal.py")])
                .arg(mallee::executable().map_err(|e| e.to_string())?)
                .arg(if layout.questions.preview() { "preview" } else { "direct" })
                .stdin(std::process::Stdio::null())
                .exec();
            return Err(format!("Cannot run the layout test. It needs Python 3 and tmux. {err}"));
        }
        ["set", ..] => {
            let after = setting(&layout, &args[1..])?;
            save(&text, &layout, &after)?;
            println!("{} · {}", if after == layout { "Unchanged" } else { "Saved" }, path.display());
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page { Window, Canvas, Chat, HomeBar, ThreadBar, Questions }

pub const PAGES: &[(Page, &str)] = &[
    (Page::Window, "Window"), (Page::Canvas, "Canvas"), (Page::Chat, "Chat"),
    (Page::HomeBar, "Home bar"), (Page::ThreadBar, "Thread bar"),
    (Page::Questions, "Questions"),
];

pub struct Row {
    pub label: String,
    pub value: String,
    pub button: Option<Button>,
    path: String,
    choices: &'static [&'static str],
}

const TOGGLE: &[&str] = &["false", "true"];
const DETAIL: &[&str] = &["folded", "expanded", "hidden"];
type Field = (&'static str, &'static str, &'static [&'static str]);
const WINDOW: &[Field] = &[
    ("sidebar", "Sidebar side", &["left", "right"]),
    ("sidebar-open", "Show sidebar on launch", TOGGLE),
    ("sidebar-width", "Sidebar width", &["0", "24", "28", "32", "36", "40", "44", "48", "56", "64", "72", "80"]),
    ("projects", "Projects", TOGGLE),
    ("branches", "Branch labels", TOGGLE),
    ("tabs", "Standalone tabs", &["top", "bottom", "hidden"]),
    ("toolbar", "Toolbar", &["top", "bottom", "hidden"]),
    ("hints", "Home hints", TOGGLE),
    ("mode", "Composer", &["canvas", "chat"]),
    ("width", "Thread width", &["0", "40", "60", "80", "90", "100", "120", "140", "160", "200"]),
    ("centered", "Center thread", TOGGLE),
    ("accent", "Accent", &["", "#68b3ae", "#f09871", "#d4b168", "#84c395", "#88aff8", "#bc99ef"]),
    ("background", "Background", &["black", "transparent", "solid"]),
];
const QUESTIONS: &[Field] = &[
    ("confirm", "Confirm before sending", TOGGLE),
    ("notes", "Option details", &["all", "focused"]),
    ("rows", "Maximum rows", &["0", "6", "8", "10", "12", "16", "20", "24", "32", "40"]),
];

const THREAD: &[Field] = &[
    ("tools", "Tool calls", DETAIL),
    ("output-lines", "Output preview lines", &["0", "1", "2", "3", "4", "5", "6", "7", "8"]),
    ("thoughts", "Thinking", DETAIL),
    ("turn-stats", "Time, tokens and cost", TOGGLE),
    ("compact", "Compact spacing", TOGGLE),
    ("message-band", "Message background", TOGGLE),
    ("markdown", "Format replies", TOGGLE),
    ("highlight", "Highlight code", TOGGLE),
    ("images", "Inline images", TOGGLE),
    ("question-options", "Past question choices", TOGGLE),
    ("subagent-steps", "Subagent steps", TOGGLE),
    ("commits", "Commit markers", TOGGLE),
    ("compactions", "Compaction markers", TOGGLE),
    ("context-meter", "Context meter", TOGGLE),
];

pub struct Editor {
    pub saved: Layout,
    pub can_undo: bool,
    pub was_left: bool,
    pub page: Page,
    pub example: usize,
    pub selected: usize,
    pub rows: Vec<Row>,
    pub search: Option<crate::compose::Composer>,
    pub results: Vec<(Page, usize)>,
    pub error: Option<String>,
    text: String,
    tools: BTreeSet<String>,
    events: BTreeSet<String>,
}

impl Editor {
    pub fn open(was_left: bool, mut tools: BTreeSet<String>, mut events: BTreeSet<String>) -> Result<Self, String> {
        let text = source()?;
        let saved = parse(&text)?;
        // Keep the row under the cursor even when a saved rule is reset to inherit.
        tools.extend(saved.canvas.tool.keys().chain(saved.chat.tool.keys()).cloned());
        events.extend(saved.canvas.event.keys().chain(saved.chat.event.keys()).cloned());
        let can_undo = previous(&text).is_ok();
        let mut editor = Self { saved, can_undo, text, was_left, tools, events, page: Page::Window, selected: 0, example: 0, rows: vec![], search: None, results: vec![], error: None };
        editor.refresh(&editor.saved.clone())?;
        Ok(editor)
    }

    pub fn save(&self, layout: &Layout) -> Result<(), String> {
        save(&self.text, &self.saved, layout)
    }

    pub fn undo(&self) -> Result<Layout, String> { undo(&self.text) }

    pub fn refresh(&mut self, layout: &Layout) -> Result<(), String> {
        self.error = None;
        self.rows = self.rows_for(layout, self.page)?;
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
        Ok(())
    }

    pub fn find(&mut self, layout: &Layout, label: impl Fn(&Row) -> String) -> Result<(), String> {
        self.error = None;
        self.selected = 0;
        self.rows.clear();
        self.results.clear();
        let query = self.search.get_or_insert_with(Default::default).text.to_lowercase();
        for &(page, section) in PAGES {
            for (i, mut row) in self.rows_for(layout, page)?.into_iter().enumerate() {
                let name = format!("{section} · {}", label(&row));
                let text = format!("{name} {}", row.path).to_lowercase();
                if query.split_whitespace().all(|word| text.contains(word)) {
                    row.label = name;
                    row.button = None;
                    self.rows.push(row);
                    self.results.push((page, i));
                }
            }
        }
        Ok(())
    }

    fn rows_for(&self, layout: &Layout, page: Page) -> Result<Vec<Row>, String> {
        let mut rows = Vec::new();
        let section = match page {
            Page::HomeBar | Page::ThreadBar => {
                let buttons = if page == Page::HomeBar { &layout.home_buttons } else { &layout.thread_buttons };
                for b in buttons.iter().chain(Button::ALL.iter().filter(|b| !buttons.contains(b))) {
                    if page == Page::HomeBar && *b == Button::Terminal { continue; }
                    let value = buttons.iter().position(|x| b == x).map(|i| (i + 1).to_string()).unwrap_or_else(|| "off".into());
                    rows.push(Row { label: String::new(), value, button: Some(*b), path: String::new(), choices: &[] });
                }
                return Ok(rows);
            }
            Page::Window => "",
            Page::Chat => "chat",
            Page::Canvas => "canvas",
            Page::Questions => "questions",
        };
        let values = toml::Table::try_from(layout).map_err(|e| e.to_string())?;
        let fields = match page { Page::Window => WINDOW, Page::Questions => QUESTIONS, _ => THREAD };
        for &(field, label, choices) in fields {
            let (path, v) = if section.is_empty() { (field.to_string(), &values[field]) }
                else { (format!("{section}.{field}"), &values[section][field]) };
            let value = if path == "questions.confirm" && layout.questions.notes == Notes::Focused {
                "required".into()
            } else { v.as_str().map(String::from).unwrap_or_else(|| v.to_string()) };
            rows.push(Row { label: label.into(), value, path, choices, button: None });
        }
        if matches!(page, Page::Canvas | Page::Chat) {
            let rules = values[section]["tool"].as_table().ok_or("Missing tool rules")?;
            for name in &self.tools {
                let value = rules.get(name).and_then(toml::Value::as_str).unwrap_or("inherit");
                rows.push(Row { label: name.clone(), path: format!("{section}.tool.{name}"), value: value.into(),
                    choices: &["inherit", "folded", "expanded", "hidden", "text", "markdown", "diff"], button: None });
            }
            let events = values[section]["event"].as_table().ok_or("Missing event rules")?;
            for name in &self.events {
                let value = events.get(name).and_then(toml::Value::as_str).unwrap_or("inherit");
                rows.push(Row { label: format!("Event · {name}"), path: format!("{section}.event.{name}"), value: value.into(),
                    choices: &["inherit", "text", "markdown", "diff"], button: None });
            }
        }
        Ok(rows)
    }

    pub fn adjust(&mut self, layout: &Layout, direction: i32) -> Result<Layout, String> {
        let row = self.rows.get(self.selected).ok_or("Pick a setting")?;
        if row.path == "questions.confirm" && layout.questions.notes == Notes::Focused {
            return Err("Set Option details to all for one-click answers".into());
        }
        let next = if let Some(button) = row.button {
            let mut next = layout.clone();
            let buttons = if self.page == Page::HomeBar { &mut next.home_buttons } else { &mut next.thread_buttons };
            if let Some(i) = buttons.iter().position(|b| *b == button) {
                if direction == 0 { buttons.remove(i); }
                else {
                    self.selected = i.saturating_add_signed(direction as isize).min(buttons.len() - 1);
                    buttons.swap(i, self.selected);
                }
            } else if direction == 0 {
                self.selected = buttons.len();
                buttons.push(button);
            }
            next
        } else {
            let n = row.choices.len();
            let i = row.choices.iter().position(|v| *v == row.value).unwrap_or(if direction < 0 { 0 } else { n - 1 });
            let value = row.choices[if direction < 0 { (i + n - 1) % n } else { (i + 1) % n }];
            setting(layout, &[row.path.clone(), value.into()])?
        };
        self.refresh(&next)?;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(layout: &Layout, args: &[&str]) -> Result<Layout, String> {
        setting(layout, &args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn edits_show_their_diff_unless_a_rule_folds_them() {
        let l = parse("[chat.tool]\n'claude:Write' = 'folded'").unwrap();
        assert_eq!(l.chat.tool_detail("claude", "Edit").0, Detail::Expanded);
        assert_eq!(l.chat.tool_detail("claude", "Write").0, Detail::Folded);
        assert_eq!(l.chat.tool_detail("claude", "Bash").0, Detail::Folded);
        assert_eq!(l.chat.tool_detail("claude", "ToolSearch").0, Detail::Hidden);
        assert_eq!(parse("[chat]\ntools = 'hidden'").unwrap().chat.tool_detail("codex", "apply_patch").0, Detail::Hidden);
    }

    #[test]
    fn background_is_shared_by_canvas_and_chat() {
        let start = parse("").unwrap();
        assert_eq!(start.background, Background::Black);
        let mut changed = set(&start, &["background", "solid"]).unwrap();
        changed.switch();
        assert_eq!(changed.background, Background::Solid);
        assert_eq!(parse(&edited("", &start, &changed).unwrap()).unwrap(), changed);
        assert!(set(&start, &["background", "opaque"]).is_err());
    }

    #[test]
    fn question_settings_are_explicit_and_independent_of_mode() {
        let start = parse("").unwrap();
        let mut changed = set(&start, &["questions.confirm", "true", "questions.rows", "12", "questions.notes", "focused"]).unwrap();
        changed.switch();
        assert_eq!(changed.questions, Questions { confirm: true, notes: Notes::Focused, rows: 12 });
        assert_eq!(parse(&edited("", &start, &changed).unwrap()).unwrap(), changed);
        assert!(set(&start, &["questions.rows", "2"]).is_err());
        assert!(set(&start, &["questions.notes", "hidden"]).is_err());
    }

    #[test]
    fn sparse_edits_keep_comments_and_unrelated_settings() {
        let text = "# custom\nwidth = 92 # wide\n[canvas]\n# keep\nimages = false\n";
        let before = parse(text).unwrap();
        let after = set(&before, &["width", "100", "canvas.images", "true", "chat.tools", "hidden"]).unwrap();
        let output = edited(text, &before, &after).unwrap();
        assert!(output.starts_with("# custom\nwidth = 100 # wide\n[canvas]\n# keep\nimages = true"), "{output}");
        assert!(!output.contains("sidebar") && !output.contains("output-lines"));
        assert_eq!(parse(&output).unwrap(), after);
        let text = "home-buttons = [\n 'review', # keep\n]\n";
        let before = parse(text).unwrap();
        assert!(edited(text, &before, &set(&before, &["home-buttons", "[]"]).unwrap()).is_err());
    }

    #[test]
    fn exact_tool_names_including_dots_can_be_overridden_and_inherited() {
        let first = parse("[canvas.tool]\n'notes.add' = 'expanded'\n").unwrap();
        let specific = set(&first, &["canvas.tool.claude:notes.add", "hidden"]).unwrap();
        assert_eq!(specific.canvas.tool_detail("claude", "notes.add"), (Detail::Hidden, None));
        assert_eq!(specific.canvas.tool_detail("codex", "notes.add"), (Detail::Expanded, None));
        assert_eq!(specific.chat.tool_detail("claude", "notes.add"), (Detail::Folded, None));
        let preview = set(&specific, &["chat.tool.codex:notes.add", "markdown"]).unwrap();
        assert_eq!(preview.chat.tool_detail("codex", "notes.add"), (Detail::Expanded, Some(Output::Markdown)));
        assert!(set(&specific, &["chat.tool.codex:notes.add", "unknown"]).is_err());
        assert!(set(&specific, &["chat.thoughts", "markdown"]).is_err());
        let back = set(&specific, &["canvas.tool.claude:notes.add", "inherit"]).unwrap();
        assert_eq!(back, first);
    }

    #[test]
    fn extra_events_are_opt_in_and_independent_by_agent_and_view() {
        let before = parse("").unwrap();
        let key = "canvas.event.claude:project.recap";
        let shown = set(&before, &[key, "markdown"]).unwrap();
        assert_eq!(shown.canvas.event_format("claude", "project.recap"), Some(Output::Markdown));
        assert_eq!(shown.canvas.event_format("codex", "project.recap"), None);
        assert_eq!(shown.chat.event_format("claude", "project.recap"), None);
        let saved = edited("", &before, &shown).unwrap();
        assert_eq!(parse(&saved).unwrap(), shown);
        assert_eq!(set(&shown, &[key, "inherit"]).unwrap(), before);
    }

    #[test]
    fn custom_buttons_need_a_label_and_exactly_one_thing_to_do() {
        let ok = parse("[[buttons]]\nlabel = 'Tests'\nrun = 'cargo test'\n[[buttons]]\nlabel = 'Tools'\naction = 'tools'\n").unwrap();
        assert_eq!(ok.buttons[0].job(), "tests");
        for bad in ["[[buttons]]\nlabel = 'x'", "[[buttons]]\nlabel = 'x'\nsend = 'a'\nrun = 'b'",
                    "[[buttons]]\nlabel = ''\nsend = 'a'", "[[buttons]]\nlabel = 'x'\naction = 'nope'",
                    "[[buttons]]\nlabel = '!!'\nrun = 'ls'", "[[buttons]]\nlabel = 'x'\nsend = 'a'\nwhat = 1"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn mistakes_reject_the_entire_change() {
        let before = parse("sidebar = 'left'").unwrap();
        for (k, v) in [("toolbar", "lower"), ("home-buttons", "['new', 'new']"), ("home-buttons", "['terminal']"),
                       ("mode", "a"), ("chat.tools", "bad"), ("chat.output-lines", "9"), ("chat.tool", "inherit"),
                       ("chat.event.claude:question", "text"), ("canvas.event.asked", "diff"), ("chat.event.claude:", "text"),
                       ("canvas.event.command", "execute"), ("chat.event", "inherit"),
                       ("canvas.nonexistent", "true"), ("sidebar-width", "1"), ("width", "39"), ("accent", "#1")] {
            assert!(set(&before, &["sidebar", "right", k, v]).is_err(), "{k}");
        }
        assert_eq!(before.sidebar, Side::Left);
    }
}
