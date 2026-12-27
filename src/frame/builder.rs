//! The installed-app editor. The worker owns all reads, edits, simulation and decisions.
use super::*;
use crate::compose::Composer;
use mallee::api::graph::{Graph, GraphOf, Suggestion};
use mallee::apps::{Draft, Edit, Field, Installing, Manifest, Spot, StepKind};
use mallee::factory::app::{Action as Step, Task};
use ratatui::crossterm::event::KeyModifiers;
use ratatui::widgets::{Block, Clear};

pub(super) struct View {
    draft: Draft,
    manifest: Manifest,
    graph: Option<Graph>,
    apps: Vec<mallee::api::App>,
}

pub(super) fn read(backend: &mut Backend, panes: &Panes) -> Result<Option<View>, String> {
    if !panes.right_open {
        return Ok(None);
    }
    let Some(Tab::Page { page: page @ (Page::Apps | Page::App(_)) }) = current(&panes.right) else { return Ok(None) };
    let Reply::Draft(draft) = backend.execute(Command::Draft)? else { return Err("Draft unavailable.".into()) };
    let manifest = draft.editable()?;
    let mut apps = vec![];
    let mut graph = None;
    if *page == Page::Apps {
        if let Reply::Changes(c) = backend.execute(Command::Sync { cursor: Default::default() })? {
            apps = c.apps
        }
    } else if let Some(factory) = manifest.factories.first() {
        let g = backend.graph(GraphOf::Draft { app: manifest.id.clone(), factory: Some(factory.id.clone()) })?;
        if g.revision != draft.revision.to_string() {
            return Err("Refreshing the app…".into());
        }
        graph = Some(g);
    }
    Ok(Some(View { draft, manifest, graph, apps }))
}
impl View {
    fn tasks(&self) -> &[Task] {
        self.manifest.factories.first().map_or(&[], |f| f.steps.as_slice())
    }
    fn flow(&self) -> String {
        self.manifest.factories.first().map_or_else(|| "work".into(), |f| f.id.clone())
    }
    fn task(&self, id: &str) -> Option<&Task> {
        self.tasks().iter().find(|s| s.id == id)
    }
}
#[derive(Clone)]
enum Input {
    Folder,
    Describe,
    Task(String),
    Field(String, String, Field),
    Source,
}
impl Input {
    fn label(&self) -> &str {
        match self {
            Self::Folder => "Folder containing mallee.toml",
            Self::Describe => "Describe a change",
            Self::Task(_) => "What should it do?",
            Self::Source => "App text",
            Self::Field(_, _, field) => match field {
                Field::Name => "Name",
                Field::Text => "Instructions",
                Field::Back => "Go back to (step id)",
                Field::Owner => "Owner",
            },
        }
    }
}
enum Dialog {
    Add(Spot),
    Agent(String, String),
    Write(Input),
    Proposal(Suggestion),
    Install(Installing),
    Start(GraphOf, Box<Graph>),
    Sample(Vec<String>),
}
#[derive(Default)]
pub(super) struct Local {
    waiting: Option<mpsc::Receiver<Result<Reply, String>>>,
    open: bool,
    app: String,
    index: usize,
    selected: String,
    name: String,
    row: usize,
    revision: u64,
    dialog: Option<Dialog>,
    choice: usize,
    text: Composer,
    file: Option<tempfile::NamedTempFile>,
    before: Option<Vec<String>>,
    scroll: usize,
    note: String,
    task: Option<GraphOf>,
    installed: bool,
}
impl Local {
    pub(super) fn editing(&self) -> bool {
        self.waiting.is_some() || matches!(self.dialog, Some(Dialog::Write(_)))
    }
    pub(super) fn title(&self, app: &str) -> String {
        if self.app == app && !self.name.is_empty() { self.name.clone() } else { "Add a step".into() }
    }
    fn choose(&mut self, t: Option<&Task>) {
        self.selected = t.map(|s| s.id.clone()).unwrap_or_default();
        self.name = t.map(|s| s.title.clone()).unwrap_or_default();
        self.row = 0;
    }
    fn show(&mut self, d: Dialog, rev: u64) {
        self.dialog = Some(d);
        self.scroll = 0;
        self.choice = 0;
        self.revision = rev;
        self.note.clear();
    }
    fn write(&mut self, what: Input, value: &str, rev: u64) {
        self.text.set(value);
        self.show(Dialog::Write(what), rev);
    }
    fn editor(&mut self) -> Result<(), String> {
        let file = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
        std::fs::write(file.path(), &self.text.text).map_err(|e| e.to_string())?;
        self.file = Some(file);
        Ok(())
    }
}
impl App {
    pub(super) fn builder_click(&mut self, id: String) {
        if let Some(d) = self.frame.data.as_ref().and_then(|d| d.builder.as_ref().ok()?.as_ref()) {
            self.frame.builder.choose(d.task(&id));
            self.frame.right = true;
            self.builder_key(KeyCode::Enter.into());
        }
    }
    pub(crate) fn builder_paste(&mut self, text: &str) -> bool {
        if !self.uses_frame() || !matches!(self.frame.builder.dialog, Some(Dialog::Write(_))) {
            return false;
        }
        let Some(data) = &self.frame.data else { return false };
        if !data.panes.right_open
            || !matches!(current(&data.panes.right), Some(Tab::Page { page: Page::App(_) | Page::Apps }))
            || (!self.frame.right && !matches!(current(&data.panes.left), Some(Tab::Setup { .. })))
        {
            return false;
        }
        self.frame.builder.text.insert(text);
        self.session.dirty = true;
        true
    }
    fn build_request(&mut self, command: Command) {
        let l = &mut self.frame.builder;
        if l.waiting.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        l.waiting = Some(rx);
        l.note.clear();
        self.request_frame(Request::Execute(Box::new(command), tx));
    }
    pub(super) fn builder_tick(&mut self) {
        let l = &mut self.frame.builder;
        if self.editing.is_none()
            && self.foreground.is_none()
            && let Some(file) = l.file.take()
        {
            match std::fs::read_to_string(file.path()) {
                Ok(text) => l.text.set(text),
                Err(e) => l.note = e.to_string(),
            }
        }
        let Some(rx) = &l.waiting else { return };
        let reply = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("The connection closed. Check the draft.".into()),
        };
        l.waiting = None;
        self.session.dirty = true;
        match reply {
            Err(error) => {
                l.note = error;
                l.open = false;
                l.installed = false;
                l.before = None;
                l.task = None;
            }
            Ok(Reply::Draft(d)) => {
                l.dialog = None;
                l.note = d.notes.join(" ");
                if std::mem::take(&mut l.installed) {
                    l.note = "Installed. Nothing started.".into()
                }
                let Ok(m) = d.editable() else { return };
                let mut tasks = m.factories.iter().flat_map(|f| &f.steps);
                if let Some(before) = l.before.take() {
                    l.choose(tasks.find(|s| !before.contains(&s.id)));
                } else if !l.selected.is_empty() {
                    if let Some(step) = tasks.find(|s| s.id == l.selected) {
                        l.name = step.title.clone();
                    } else {
                        l.choose(None);
                    }
                }
                if std::mem::take(&mut l.open) {
                    l.app = m.id.clone();
                    l.choose(None);
                    self.request_frame(Request::Change(Action::Open { tab: Tab::Setup { app: m.id.clone() } }));
                    self.frame_choose(Target::Tool(Page::App(m.id)));
                }
            }
            Ok(Reply::Installing(i)) => l.show(Dialog::Install(i), l.revision),
            Ok(Reply::Suggestion(mut s)) => {
                if let Some(Ok(Some(view))) = self.frame.data.as_ref().map(|data| &data.builder) {
                    for step in s.rows.iter_mut().flatten().filter(|s| view.task(&s.id).is_none()) {
                        step.name.insert_str(0, "New · ");
                    }
                }
                l.show(Dialog::Proposal(s), l.revision);
            }
            Ok(Reply::Simulation(s)) => {
                let lines = s
                    .records
                    .iter()
                    .flat_map(|r| &r.runs)
                    .flat_map(|j| {
                        j.run
                            .steps
                            .iter()
                            .map(|s| format!("{}  {}", s.id, s.attempts.last().map_or("Waiting", |a| a.line.as_str())))
                    })
                    .collect();
                l.show(Dialog::Sample(lines), l.revision)
            }
            Ok(Reply::Graph(g)) => {
                if let Some(of) = l.task.take() {
                    l.show(Dialog::Start(of, g), l.revision)
                } else {
                    l.dialog = None;
                    self.frame_choose(Target::Open(Tab::Run { run: g.id }))
                }
            }
            _ => l.note = "Unexpected app reply.".into(),
        }
    }

    pub(super) fn builder_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        let Some(data) = self.frame.data.as_ref() else { return false };
        let Some(super::Tab::Page { page }) = current(&data.panes.right) else { return false };
        if !data.panes.right_open || !matches!(page, Page::App(_) | Page::Apps) {
            return false;
        }
        let left = !self.frame.right;
        if left && !matches!(current(&data.panes.left),Some(super::Tab::Setup{app}) if page==&Page::App(app.clone())) {
            return false;
        }
        let project = self.checkout().to_string_lossy().into_owned();
        let Ok(Some(d)) = &data.builder else { return false };
        let l = &mut self.frame.builder;
        if l.waiting.is_some() {
            return !matches!(key.code, Esc);
        }
        let revision = d.draft.revision;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let edit = |edit| Command::Edit { revision, edit };
        if let Some(dialog) = l.dialog.as_ref() {
            if key.code == Esc {
                l.dialog = None;
                l.note.clear();
                return true;
            }
            if matches!(dialog, Dialog::Install(_) | Dialog::Start(..) | Dialog::Sample(_)) {
                match key.code {
                    PageDown => {
                        l.scroll = l.scroll.saturating_add(4);
                        return true;
                    }
                    PageUp => {
                        l.scroll = l.scroll.saturating_sub(4);
                        return true;
                    }
                    Home => {
                        l.scroll = 0;
                        return true;
                    }
                    _ => {}
                }
            }
            let cmd = match dialog {
                Dialog::Write(what) => {
                    if key.code == Char('e') && ctrl {
                        match l.editor() {
                            Ok(()) => self.editing = Some((l.file.as_ref().unwrap().path().to_string_lossy().into_owned(), 1)),
                            Err(e) => l.note = e,
                        }
                        return true;
                    }
                    if key.code != Enter {
                        if ctrl && key.code == Char('u') {
                            l.text.clear()
                        } else if !ctrl {
                            l.text.field_key(key.code)
                        }
                        return true;
                    }
                    let text = l.text.text.clone();
                    match what {
                        Input::Folder => {
                            if text.trim().is_empty() {
                                l.note = "Enter the app folder.".into();
                                return true;
                            }
                            let (tx, rx) = mpsc::channel();
                            l.waiting = Some(rx);
                            l.open = true;
                            let revision = l.revision;
                            self.request_frame(Request::Import(text, revision, tx));
                            return true;
                        }
                        Input::Describe => Command::Suggest { revision: l.revision, words: text },
                        Input::Field(factory, step, field) => Command::Edit {
                            revision: l.revision,
                            edit: Edit::SetStep { factory: factory.clone(), step: step.clone(), field: *field, value: text },
                        },
                        Input::Source => Command::Edit { revision: l.revision, edit: Edit::Save { source: text } },
                        Input::Task(id) => {
                            let of = || GraphOf::Before {
                                app: id.clone(),
                                project: project.clone(),
                                words: text.clone(),
                                factory: None,
                                record: None,
                                branch: None,
                                choice: None,
                            };
                            l.task = Some(of());
                            Command::Graph { of: of() }
                        }
                    }
                }
                Dialog::Sample(_) => {
                    l.dialog = None;
                    return true;
                }
                Dialog::Proposal(s) => {
                    if key.code != Enter {
                        return true;
                    }
                    Command::Apply { id: s.id.clone() }
                }
                Dialog::Start(_, _) | Dialog::Install(_) | Dialog::Add(_) | Dialog::Agent(..) => {
                    let n = match dialog {
                        Dialog::Add(_) => 3,
                        Dialog::Agent(..) => 4,
                        _ => 2,
                    };
                    match key.code {
                        Left | Up | BackTab => {
                            l.choice = l.choice.saturating_sub(1);
                            return true;
                        }
                        Right | Down | Tab => {
                            l.choice = (l.choice + 1) % n;
                            return true;
                        }
                        Char(c @ '1'..='4') if n > 2 && (c as usize - '1' as usize) < n => l.choice = c as usize - '1' as usize,
                        Enter => (),
                        _ => return true,
                    }
                    if n == 2 && l.choice == 0 {
                        l.dialog = None;
                        return true;
                    }
                    match dialog {
                        Dialog::Install(_) => {
                            l.installed = true;
                            Command::Edit { revision: l.revision, edit: Edit::Install }
                        }
                        Dialog::Start(_, _) => {
                            let Some(Dialog::Start(of, g)) = l.dialog.take() else { unreachable!() };
                            if let Some(issue) = g.gaps.first() {
                                l.note = issue.clone();
                                return true;
                            }
                            let Ok(request) = getrandom::u64() else {
                                l.note = "Could not prepare the run.".into();
                                return true;
                            };
                            Command::GraphStart {
                                of,
                                revision: g.revision,
                                request: format!("tui-{request:x}"),
                                origin_thread: None,
                            }
                        }
                        Dialog::Agent(factory, step) => Command::Edit {
                            revision: l.revision,
                            edit: Edit::Assign {
                                factory: factory.clone(),
                                step: step.clone(),
                                agent: pages::builder::AGENTS[l.choice],
                            },
                        },
                        Dialog::Add(at) => {
                            l.before = Some(d.tasks().iter().map(|s| s.id.clone()).collect());
                            let kind = [StepKind::Agent, StepKind::Command, StepKind::Decision][l.choice];
                            Command::Edit {
                                revision: l.revision,
                                edit: Edit::AddStep { factory: d.flow(), kind, at: at.clone() },
                            }
                        }
                        _ => unreachable!(),
                    }
                }
            };
            self.build_request(cmd);
            return true;
        }
        if ctrl {
            return false;
        }
        if page == &Page::Apps {
            let n = d.apps.len() + d.draft.uninstalled.len();
            l.index = l.index.min(n);
            match key.code {
                Up | Char('k') => l.index = l.index.saturating_sub(1),
                Down | Char('j') => l.index = (l.index + 1).min(n),
                Char('f') => l.write(Input::Folder, "", revision),
                Char('r') if l.index < d.apps.len() => l.write(Input::Task(d.apps[l.index].manifest.id.clone()), "", revision),
                Enter | Char('n' | 'e') => {
                    l.open = true;
                    let op = if l.index == n || key.code == Char('n') {
                        Edit::Blank
                    } else {
                        Edit::Open { id: d.apps.get(l.index).map_or_else(|| d.draft.uninstalled[l.index-d.apps.len()].clone(), |a| a.manifest.id.clone()) }
                    };
                    self.build_request(edit(op));
                }
                Esc | Char('q') | Tab | BackTab => return false,
                _ => {}
            }
            return true;
        }
        let Page::App(id) = page else { return false };
        if *id != d.manifest.id {
            if key.code == Enter {
                l.open = true;
                self.build_request(edit(Edit::Open { id: id.clone() }));
                return true;
            }
            return !matches!(key.code, Esc | Char('q') | Tab | BackTab);
        }
        let tasks = d.tasks();
        let at = tasks.iter().position(|s| s.id == l.selected).unwrap_or(0);
        let task = tasks.get(at);
        let factory = d.flow();
        if left {
            if key.code == Esc {
                self.frame.right = true;
                return true;
            }
            let Some(s) = task else {
                self.frame.right = true;
                return true;
            };
            match key.code {
                Up => l.row = l.row.saturating_sub(1),
                Down => l.row = (l.row + 1).min(2),
                Char('g') if s.action.assignable() => l.show(Dialog::Agent(factory, s.id.clone()), revision),
                Enter | Char('n' | 't' | 'b') => {
                    let (field, v) = match (key.code, l.row) {
                        (Char('n'), _) | (Enter, 0) => (Field::Name, &s.title[..]),
                        (Char('b'), _) | (Enter, 2) => (Field::Back, s.back.as_deref().unwrap_or("")),
                        _ => (Field::Text, &s.text[..]),
                    };
                    l.write(Input::Field(factory, s.id.clone(), field), v, revision)
                }
                Tab | BackTab => return false,
                _ => (),
            }
            return true;
        }
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let command = match key.code {
            Char('J' | 'K') | Up | Down if alt || matches!(key.code, Char('J' | 'K')) => {
                let up = matches!(key.code, Up | Char('K'));
                let Some(other) = tasks.get(if up { at.wrapping_sub(1) } else { at + 1 }) else { return true };
                let Some(s) = task else { return true };
                let at = if up { Spot::Before(other.id.clone()) } else { Spot::After(other.id.clone()) };
                edit(Edit::MoveStep { factory, step: s.id.clone(), at })
            }
            Up | Down | Left | Right => {
                let target = if matches!(key.code, Left | Up) {
                    at.saturating_sub(1)
                } else {
                    (at + 1).min(tasks.len().saturating_sub(1))
                };
                l.choose(tasks.get(target));
                return true;
            }
            Enter if task.is_some() => {
                l.choose(task);
                self.frame_choose(Target::Open(super::Tab::Setup { app: id.clone() }));
                return true;
            }
            Char('a' | 'A') => {
                let spot = match task {
                    None => Spot::End,
                    Some(s) if key.code == Char('A') || shift => Spot::Beside(s.id.clone()),
                    Some(s) => Spot::After(s.id.clone()),
                };
                l.show(Dialog::Add(spot), revision);
                return true;
            }
            Delete | Char('d') if task.is_some() => edit(Edit::RemoveStep { factory, step: tasks[at].id.clone() }),
            Char('u') => edit(Edit::Undo),
            Char(':') => {
                l.write(Input::Describe, "", revision);
                return true;
            }
            Char('v') => {
                l.write(Input::Source, &d.draft.source, revision);
                return true;
            }
            Char('r') => {
                l.write(Input::Task(id.clone()), "", revision);
                return true;
            }
            Char('I') => {
                if let Some(problem) = d.draft.problems.iter().flatten().next() {
                    l.note = problem.words.clone();
                    return true;
                }
                l.revision = revision;
                Command::Installing { revision }
            }
            Char('T') => {
                l.revision = revision;
                Command::Simulate { revision, fields: Default::default(), fail: false }
            }
            Esc => {
                self.frame_choose(Target::Tool(Page::Apps));
                return true;
            }
            Char('q') | Tab | BackTab => return false,
            _ => return true,
        };
        self.build_request(command);
        true
    }
}

fn prompt(f: &mut Frame, r: Rect, l: &Local) {
    let x = r.x + 2;
    let w = r.width - 4;
    let y = r.bottom() - 2;
    if let Some(Dialog::Write(input)) = &l.dialog {
        line(f, x, y - 2, w, &format!("{}    Ctrl+E editor · Enter save · Esc cancel", input.label()), view::home_key());
        l.text.draw_field(f, Rect::new(x, y - 1, w, 1));
    }
    if l.waiting.is_some() {
        line(f, x, y, w, "Working…", view::HOME_META)
    } else if !l.note.is_empty() {
        line(f, x, y, w, &l.note, Style::new().yellow())
    }
}

fn popup(f: &mut Frame, r: Rect, l: &Local) {
    let Some(dialog) = &l.dialog else { return };
    let mut rows = vec![];
    let mut choices = vec![];
    let title = match dialog {
        Dialog::Add(_) => {
            choices.extend(["1  Agent", "2  Command", "3  Your decision"]);
            "Add a step"
        }
        Dialog::Agent(..) => {
            choices.extend(["1  Claude", "2  Codex", "3  Pi", "4  External worker"]);
            "Agent"
        }
        Dialog::Install(summary) => {
            for (sign, items) in
                [("+", &summary.added), ("−", &summary.removed), ("Changed", &summary.changed), ("Moved", &summary.reordered)]
            {
                for item in items {
                    rows.push(format!("{sign} {item}"))
                }
            }
            for cmd in &summary.may_run {
                rows.push(format!("May run   {cmd}"))
            }
            if !summary.may_use.is_empty() {
                rows.push(format!("May use   {}", summary.may_use.join(", ")))
            }
            if !summary.new_permissions.is_empty() {
                let names = summary.new_permissions.iter().map(|p| format!("{p:?}").to_ascii_lowercase()).collect::<Vec<_>>();
                rows.push(format!("New permissions   {}", names.join(", ")))
            }
            rows.push("New runs use this version.".into());
            if summary.running > 0 {
                rows.push(format!("{} running · keep their own version", summary.running))
            }
            choices.extend(["Not now", "Install"]);
            "Install these changes?"
        }
        Dialog::Start(_, graph) => {
            rows.extend(graph.about.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}   {v}")));
            rows.extend(graph.gaps.iter().cloned());
            choices.extend(["Not now", "Start"]);
            "Review before starting"
        }
        Dialog::Sample(lines) => {
            rows.extend(lines.iter().cloned());
            choices.push("Back");
            "Try · simulation only. No agents or commands run."
        }
        _ => return,
    };
    let w = r.width.saturating_sub(4).min(68);
    if w < 8 || r.height < 14 {
        return;
    }
    let mut wrapped = Vec::new();
    for row in &rows {
        for mut part in row.lines() {
            while !part.is_empty() {
                let n = crate::compose::chars_at(part, w - 4).max(1);
                let end = part.char_indices().nth(n).map_or(part.len(), |(i, _)| i);
                wrapped.push(&part[..end]);
                part = &part[end..];
            }
        }
    }
    let rows = wrapped;
    let height = (rows.len() + choices.len() + 4).min(usize::from(r.height.saturating_sub(4))) as u16;
    let area = Rect::new(r.x + (r.width - w) / 2, r.y + (r.height - height) / 2, w, height);
    f.render_widget(Clear, area);
    f.render_widget(Block::bordered().border_style(RULE), area);
    let x = area.x + 2;
    line(f, x, area.y + 1, w - 4, title, view::HOME_TEXT.bold());
    let y = area.bottom() - 1 - choices.len() as u16;
    let visible = usize::from(y - area.y - 2);
    let last = rows.len().saturating_sub(visible);
    if last > 0 {
        line(f, x, area.y, w - 4, " PgUp / PgDn to scroll · Home to return ", view::HOME_META);
    }
    for (index, text) in rows.iter().skip(l.scroll.min(last)).take(visible).enumerate() {
        line(f, x, area.y + 2 + index as u16, w - 4, text, view::HOME_META)
    }
    for (i, c) in choices.iter().enumerate() {
        let current = l.choice == i;
        line(
            f,
            x,
            y + i as u16,
            w - 4,
            &format!("{} {c}", if current { "›" } else { " " }),
            if current { view::home_key().bold() } else { view::HOME_TEXT },
        );
    }
}
pub(super) fn settings(app: &App, f: &mut Frame, r: Rect, id: &str) {
    if r.width < 18 || r.height < 14 {
        return;
    }
    let l = &app.frame.builder;
    let x = r.x + 2;
    let y = r.y + 3;
    let w = r.width - 4;
    let Some(d) = app.frame.data.as_ref().and_then(|s| s.builder.as_ref().ok()?.as_ref()).filter(|d| d.manifest.id == id) else {
        line(f, x, y, w, "Open the app to edit it.", view::HOME_META);
        return;
    };
    if let Some(s) = d.task(&l.selected) {
        line(f, x, y, w, &s.title, view::HOME_TEXT.bold());
        let text = match s.action {
            Step::Command => "Command",
            Step::Require => "Required text",
            Step::Review => "Question",
            _ => "Instructions",
        };
        for (i, (key, name, v)) in [
            ("n", "Name", s.title.as_str()),
            ("t", text, s.text.as_str()),
            ("b", "Go back to", s.back.as_deref().unwrap_or("None")),
        ]
        .iter()
        .enumerate()
        {
            let style = if !app.frame.right && i == l.row { view::home_key() } else { view::HOME_TEXT };
            line(f, x, y + 2 + i as u16, w, &format!("{key}  {name:<14} {}", v.lines().next().unwrap_or("")), style);
        }
        if s.action.assignable() {
            line(
                f,
                x,
                y + 5,
                w,
                &format!("g  Agent          {}", s.action.provider().unwrap_or("External worker · requires a submitted result")),
                view::HOME_TEXT,
            )
        }
        if r.height >= 17 {
            line(f, x, y + 7, w, "Enter edit   Ctrl+E editor   Esc back", view::HOME_META)
        }
    } else {
        line(f, x, y, w, "Add a step", view::HOME_TEXT.bold());
        line(f, x, y + 2, w, "a  below the selected step", view::HOME_TEXT);
        line(f, x, y + 3, w, "A  beside it, to run at the same time", view::HOME_TEXT);
        line(f, x, y + 5, w, "Or press : and say what to change.", view::HOME_META);
    }
    if !app.frame.right {
        popup(f, r, l);
        prompt(f, r, l)
    }
}

pub(super) fn draw(app: &mut App, f: &mut Frame, r: Rect, page: &Page) {
    if r.width < 18 || r.height < 14 {
        return;
    }
    let Some(data) = &app.frame.data else { return };
    let x = r.x + 2;
    let y = r.y + 3;
    let w = r.width - 4;
    let d = match &data.builder {
        Ok(Some(d)) => d,
        Ok(None) => return,
        Err(e) => {
            line(f, x, y, w, e, Style::new().yellow());
            return;
        }
    };
    let l = &app.frame.builder;
    let bottom = r.bottom() - 2;
    let mut hint = if w < 80 {
        "↑↓ step  a add  A beside  JK move  d del  u undo  : ask  T try  I install"
    } else {
        "↑↓ step  a add below  A beside  J K move  d remove  u undo  : describe  I install"
    };
    if *page == Page::Apps {
        line(f, x, y, w, if d.apps.is_empty() && d.draft.uninstalled.is_empty() { "No apps yet" } else { "Apps" }, view::HOME_TEXT.bold());
        let len = d.apps.len() + d.draft.uninstalled.len();
        if len == 0 {
            line(f, x, y + 1, w, "An app is a set of steps your agents follow.", view::HOME_META)
        }
        let room = usize::from(r.height - 10);
        let start = (l.index.min(len) + 1).saturating_sub(room);
        for i in start..=(start + room - 1).min(len) {
            let text = if let Some(item) = d.apps.get(i) {
                let m = &item.manifest;
                let count = m.factories.iter().map(|f| f.steps.len()).sum::<usize>();
                let live = item.state.records.iter().flat_map(|r| &r.runs).filter(|j| !j.run.state.over()).count();
                let status = if live > 0 { format!("{live} unfinished · all runs") } else { format!("{count} steps") };
                format!("▦  {}   {}   {status}", m.name, m.factories.first().map_or("", |f| &f.title))
            } else {
                if i < len { format!("✎  {}   Draft · Enter edit", d.draft.uninstalled[i-d.apps.len()]) } else { "+  New app".into() }
            };
            let active = l.index.min(len) == i;
            line(
                f,
                x,
                y + 2 + (i - start) as u16,
                w,
                &format!("{} {text}", if active { "›" } else { " " }),
                if active { view::home_key() } else { view::HOME_TEXT },
            )
        }
        hint = "↑↓ app  Enter edit  n New app  f Add from a folder  r Run  Esc back";
    } else if let Page::App(id) = page {
        if *id != d.manifest.id {
            line(f, x, y, w, &format!("Enter to open {id} for editing"), view::HOME_TEXT);
            prompt(f, r, l);
            return;
        }
        let count = d.draft.undo_count.unwrap_or(0);
        let state = if d.draft.source == d.draft.original {
            "Same as installed".into()
        } else if count == 0 {
            "Not installed".into()
        } else {
            format!("{count} change{}, not installed", if count == 1 { "" } else { "s" })
        };
        line(f, x, y, w, &format!("{}   Run  Edit   {state}", d.manifest.name), view::HOME_TEXT.bold());
        let (rows, back) = if let Some(Dialog::Proposal(s)) = &l.dialog {
            line(f, x, bottom - 2, w, &s.words, view::home_key());
            hint = "Enter Apply   Esc Discard";
            (&s.rows, &s.back)
        } else if let Some(g) = &d.graph {
            (&g.rows, &g.back)
        } else {
            (&Vec::new(), &Vec::new())
        };
        let all = || rows.iter().flatten();
        if let Some(chosen) = all().find(|s| s.id == l.selected).or_else(|| all().next()) {
            let two = app.frame.right_x.is_some_and(|v| v > app.frame.side_width);
            runs::diagram(f, r, bottom - 3, two, rows, back, chosen, &mut app.frame.targets, |id| Target::Build(id.into()));
        } else {
            line(f, x, y + 2, w, "a  Add a step     :  Describe a change", view::HOME_META)
        }
        if let Some(p) = d.draft.problems.iter().flatten().next() {
            line(f, x, bottom - 1, w, &p.words, Style::new().yellow())
        }
    }
    if app.frame.right {
        if !matches!(l.dialog, Some(Dialog::Write(_))) {
            line(f, x, bottom, w, hint, view::HOME_META)
        }
        popup(f, r, l);
        prompt(f, r, l);
    }
}
