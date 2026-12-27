//! A blank tab owns its words until Begin returns the address of the new conversation.
use super::*;
use crate::compose::Composer;
use mallee::api::composer::{Begin, Choices, StartChoices, WorkPlace};
use mallee::web::desk::Action as Desk;
use ratatui::crossterm::event::KeyModifiers as Mods;

#[derive(Default)]
pub(super) struct Draft {
    input: Composer,
    project: String,
    places: Option<Choices>,
    place: usize,
    own: bool,
    agent: String,
    model: String,
    picker: Option<Models>,
    remote_agents: Vec<(String, String)>,
    message: String,
    key: Option<String>,
    pub(super) sending: bool,
    starting: Option<std::time::Instant>,
    address: Option<String>,
}

struct Models {
    all: Vec<(String, String)>,
    query: String,
    rows: Vec<(String, String)>,
    selected: usize,
}

impl Draft {
    pub(super) fn pick(&mut self, index: usize) {
        if let Some(menu) = self.picker.take()
            && let Some(pair) = menu.rows.get(index)
        {
            (self.agent, self.model) = pair.clone();
            self.key = None;
        }
    }
}

fn places(project: String) -> Result<StartChoices, String> {
    if project.starts_with('@') {
        let mut backend = Backend::everywhere()?;
        backend.execute(Command::Desk { action: Desk::Connect { remote: true } })?;
        return backend.remote_choices(&project);
    }
    let Reply::Places(places) = Backend::everywhere()?.execute(Command::Places { project })? else {
        return Err("Expected a choice of folders.".into());
    };
    Ok((places, vec![]))
}

fn send(mut message: Begin, images: Vec<String>) -> Result<String, String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::io::Read;
    let mut backend = Backend::everywhere()?;
    let remote = message.project.starts_with('@');
    if remote && !images.is_empty() { return Err("Remote threads take text only.".into()); }
    backend.execute(Command::Desk { action: Desk::Connect { remote } })?;
    for _ in 0..40 {
        if let Reply::Desk(event) = backend.execute(Command::Desk { action: Desk::Next { wait_ms: 250 } })?
            && event["event"] == "home"
        {
            if remote { backend.remote_choices(&message.project)?; }
            for (i, path) in images.iter().enumerate() {
                let tag = format!("[Image #{}]", i + 1);
                if !message.text.contains(&tag) {
                    continue;
                }
                let mut bytes = Vec::new();
                let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
                file.take((20 << 20) + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
                if bytes.len() > 20 << 20 {
                    return Err("That picture is over 20 MB.".into());
                }
                let name = std::path::Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned();
                let upload = Desk::Upload { thread: "new".into(), name, data: STANDARD.encode(bytes) };
                let Reply::Desk(reply) = backend.execute(Command::Desk { action: upload })? else {
                    return Err("No upload receipt.".into());
                };
                if !reply["result"]["type"].is_string() {
                    return Err(reply["error"].as_str().unwrap_or("That isn't a picture Mallee can send.").into());
                }
                message.pictures.push(reply["result"]["id"].as_str().ok_or("No picture id.")?.to_owned());
                message.text = message.text.replace(&tag, "");
            }
            let Reply::Desk(reply) = backend.execute(Command::Begin(message))? else {
                return Err("Could not confirm delivery.".into());
            };
            return reply["result"]["thread"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| reply["error"].as_str().unwrap_or("Could not confirm delivery.").to_owned());
        }
    }
    Err("Still waiting for the list of threads. Try again.".into())
}

pub(super) enum Destination {
    Local(mallee::api::ThreadKey),
    Remote(Result<std::process::Command, String>),
}

pub(super) enum Update {
    Places(String, Result<StartChoices, String>),
    Started(Result<String, String>),
}

fn fetch_places(id: String, project: String, out: mpsc::Sender<(String, Update)>) {
    std::thread::spawn(move || {
        let update = Update::Places(project.clone(), places(project));
        let _ = out.send((id, update));
    });
}

impl App {
    pub(crate) fn new_conversation(&mut self, dir: String, own: bool) {
        if !self.leave_page() {
            return;
        }
        self.open_draft(dir, own, None);
    }

    pub(super) fn open_draft(&mut self, dir: String, own: bool, provider: Option<String>) {
        let Ok(key) = getrandom::u64() else {
            self.session.note = "Could not create a new tab.".into();
            return;
        };
        let id = format!("{key:016x}");
        self.frame.right = false;
        self.frame.cursor = None;
        self.tabs.typing = None;
        self.frame.opening = Some(id.clone());
        self.frame.drafts.insert(id.clone(), Draft { own, project: dir.clone(), ..Default::default() });
        self.request_frame(Request::Change(Action::Open { tab: Tab::Begin { id, project: Some(dir), provider } }));
    }

    pub(super) fn begin_tick(&mut self) {
        let Some(worker) = &self.frame.worker else {
            return;
        };
        let Some(data) = &self.frame.data else { return };
        let drafts = &mut self.frame.drafts;
        let Some(Tab::Begin { id, project, provider }) = current(&data.panes.left) else {
            return;
        };
        if self.frame.opening.as_ref() == Some(id) {
            self.frame.opening = None;
        }
        let d = drafts.entry(id.clone()).or_default();
        if d.agent.is_empty() {
            let root = project.as_deref().unwrap_or(&worker.checkout);
            d.project = if root.starts_with('@') { root.to_owned() } else { data
                .rows
                .iter()
                .find(|r| r.thread.as_ref().is_some_and(|t| t.cwd == root))
                .map(|r| r.project.clone())
                .unwrap_or_else(|| root.to_owned()) };
            d.agent = provider.clone().unwrap_or_else(|| self.session.agent.clone());
            fetch_places(id.clone(), d.project.clone(), worker.notify.clone());
        }
        while let Ok((tab, result)) = worker.started.try_recv() {
            let Some(d) = drafts.get_mut(&tab) else {
                continue;
            };
            self.session.dirty = true;
            match result {
                Update::Places(project, result) if project == d.project => match result {
                    Ok((choices, agents)) => {
                        if let Some(first) = agents.first() {
                            if !agents.iter().any(|(agent, _)| *agent == d.agent) { d.agent = first.0.clone(); }
                            d.remote_agents = agents;
                        }
                        if let Some(last) = &choices.last
                            && provider.is_none()
                            && d.picker.is_none()
                        {
                            d.agent = last.agent.clone();
                            d.model = last.model.clone();
                        }
                        let preferred =
                            if d.own { &WorkPlace::Own } else { choices.last.as_ref().map_or(&WorkPlace::Folder, |l| &l.place) };
                        d.place = choices
                            .choices
                            .iter()
                            .position(|p| p.place == *preferred && p.blocked.is_none())
                            .or_else(|| choices.choices.iter().position(|p| p.blocked.is_none()))
                            .unwrap_or(0);
                        d.places = Some(choices);
                        d.message.clear();
                    }
                    Err(e) if d.project.starts_with('@') => d.message = format!("Enter to retry · {e}"),
                    Err(e) => d.message = e,
                },
                Update::Places(..) => {}
                Update::Started(Err(e)) => {
                    d.sending = false;
                    d.message = e;
                }
                Update::Started(Ok(address)) => {
                    d.address = Some(address);
                    if d.starting.is_none() { d.message = "Opening the thread…".into(); }
                    let _ = worker.send.send(Request::Refresh);
                }
            }
        }
        let Some(d) = drafts.get_mut(id) else { return };
        if d.sending && d.starting.is_some_and(|at| at.elapsed() >= Duration::from_millis(300)) {
            d.starting = None;
            d.message = if d.address.is_some() { "Opening the thread…".into() } else { format!("Starting {}…",d.agent) };
            self.session.dirty = true;
        }
        let Some(address) = &d.address else { return };
        let close = || Action::Close { tab: Tab::Begin { id: id.clone(), project: None, provider: None } };
        let (action, destination) = if d.project.starts_with('@') {
            let tree = match d.places.as_ref().and_then(|p| p.choices.get(d.place)).map(|p| &p.place) {
                Some(WorkPlace::Folder) => "",
                Some(WorkPlace::Worktree(name)) => name.as_str(),
                _ => return,
            };
            (close(), Destination::Remote(mallee::alone::open_started(&d.project, tree, &d.agent, address)))
        } else {
            let Some(t) = data.rows.iter().find(|r| r.address.as_ref() == Some(address)).and_then(|r| r.thread.clone()) else { return };
            let action = if t.cwd == worker.checkout {
                Action::Began { id: id.clone(), thread: t.clone() }
            } else { close() };
            (action, Destination::Local(t))
        };
        let _ = worker.send.send(Request::Change(action));
        d.address = None;
        self.frame.begun = Some((id.clone(), destination));
    }

    pub(super) fn scroll_models(&mut self, down: bool) -> bool {
        let Some(menu) = self.beginning().and_then(|id| self.frame.drafts.get_mut(&id)?.picker.as_mut()) else { return false };
        menu.selected = menu.selected.saturating_add_signed(if down { 3 } else { -3 }).min(menu.rows.len().saturating_sub(1));
        self.session.dirty = true;
        true
    }

    fn beginning(&self) -> Option<String> {
        if !self.uses_frame() || self.frame.right || self.frame.cursor.is_some() {
            return None;
        }
        if let Some(id) = &self.frame.opening {
            return Some(id.clone());
        }
        match current(&self.frame.data.as_ref()?.panes.left)? {
            Tab::Begin { id, .. } => Some(id.clone()),
            _ => None,
        }
    }
    pub(crate) fn begin_paste(&mut self, text: &str) -> bool {
        let Some(id) = self.beginning() else {
            return false;
        };
        if let Some(d) = self.frame.drafts.get_mut(&id)
            && !d.sending
        {
            if let Some(path) = crate::dropped_image(text) {
                d.input.attach(path)
            } else {
                d.input.paste(text)
            }
            d.key = None;
            self.session.dirty = true;
        }
        true
    }
    pub(super) fn begin_key(&mut self, k: KeyEvent) -> bool {
        use KeyCode::*;
        let Some(id) = self.beginning() else {
            return false;
        };
        if self.keys.starts_workspace(k) || self.keys.starts_panes(k) {
            return false;
        }
        let Some(d) = self.frame.drafts.get_mut(&id) else {
            return true;
        };
        self.session.dirty = true;
        if d.sending {
            return true;
        }
        let Some(worker) = &self.frame.worker else {
            return true;
        };
        let ctrl = k.modifiers.contains(Mods::CONTROL);
        self.session.dirty = true;
        if let Some(menu) = &mut d.picker {
            match k.code {
                Up => menu.selected = menu.selected.saturating_sub(1),
                Down | Tab if !menu.rows.is_empty() => menu.selected = (menu.selected + 1) % menu.rows.len(),
                Home => menu.selected = 0,
                End => menu.selected = menu.rows.len().saturating_sub(1),
                PageUp => menu.selected = menu.selected.saturating_sub(10),
                PageDown => menu.selected = (menu.selected + 10).min(menu.rows.len().saturating_sub(1)),
                Char(_) | Backspace if (k.modifiers - Mods::SHIFT).is_empty() => {
                    if let Char(c) = k.code { menu.query.push(c) } else { menu.query.pop(); }
                    let lower = menu.query.to_lowercase();
                    menu.rows = menu.all.iter().filter(|(agent, model)| {
                        let name = format!("{agent} {model}").to_lowercase();
                        lower.split_whitespace().all(|word| name.contains(word))
                    }).cloned().collect();
                    menu.selected = 0;
                }
                Enter if menu.rows.is_empty() => {},
                Enter => {
                    let i = menu.selected;
                    d.pick(i)
                }
                Esc => d.picker = None,
                _ => {}
            }
            return true;
        }
        match k.code {
            Char('v') if ctrl => {
                if let Some(path) = crate::nav::paste_image() {
                    d.input.attach(path)
                } else {
                    d.message = "No image on the clipboard.".into()
                }
            }
            Char('n') if ctrl => {
                self.frame_mode();
                return true;
            }
            Char('c' | 'd') if ctrl && d.input.text.is_empty() => return false,
            Char('c' | 'd') if ctrl => {
                d.message = "Clear the draft or send it before quitting.".into();
                return true;
            }
            Enter if d.places.is_none() && !d.message.is_empty() && d.project.starts_with('@') => {
                d.message.clear();
                fetch_places(id, d.project.clone(), worker.notify.clone());
                return true;
            }
            Enter if k.modifiers.is_empty() => {
                if d.input.text.trim().is_empty() {
                    return true;
                }
                let Some(place) = d.places.as_ref().and_then(|c| c.choices.get(d.place)) else {
                    if d.message.is_empty() { d.message = "Not sent. Loading agent and checkout… Press Enter again when ready.".into(); }
                    return true;
                };
                if let Some(why) = &place.blocked {
                    d.message = why.clone();
                    return true;
                }
                if d.key.is_none() {
                    let Ok(n) = getrandom::u64() else {
                        d.message = "Could not identify this message.".into();
                        return true;
                    };
                    d.key = Some(format!("{n:016x}"));
                }
                let message = Begin {
                    scoped: d.project.starts_with('@'),
                    key: d.key.clone().unwrap_or_default(),
                    project: d.project.clone(),
                    place: place.place.clone(),
                    agent: d.agent.clone(),
                    model: d.model.clone(),
                    effort: String::new(),
                    text: d.input.text.clone(),
                    pictures: vec![],
                };
                d.sending = true;
                d.starting = Some(std::time::Instant::now());
                d.message.clear();
                let images = d.input.images.clone();
                let out = worker.notify.clone();
                std::thread::spawn(move || {
                    let _ = out.send((id, Update::Started(send(message, images))));
                });
                return true;
            }
            Up if d.project.starts_with('@') => return true,
            Up => {
                let mut projects = Vec::new();
                for r in &self.frame.data.as_ref().unwrap().rows {
                    if !r.project.is_empty() && !projects.contains(&r.project) {
                        projects.push(r.project.clone())
                    }
                }
                if !projects.is_empty() {
                    let next = projects.iter().position(|p| *p == d.project).map_or(0, |i| (i + 1) % projects.len());
                    d.project = projects[next].clone();
                    d.places = None;
                    fetch_places(id, d.project.clone(), worker.notify.clone());
                }
            }
            Down => {
                if let Some(c) = &d.places
                    && !c.choices.is_empty()
                {
                    let n = c.choices.len();
                    d.place = (1..=n).map(|i| (d.place + i) % n).find(|&i| c.choices[i].blocked.is_none()).unwrap_or(d.place);
                    d.message = c.choices[d.place].blocked.clone().unwrap_or_default();
                    if c.choices.iter().filter(|p| p.blocked.is_none()).count() == 1
                        && let Some(reason) = c.choices.iter().find_map(|p| p.blocked.as_ref())
                    {
                        d.message = reason.clone()
                    }
                }
            }
            Tab | Char('p') if k.code == Tab || ctrl => {
                if d.places.is_none() {
                    return true;
                }
                let mut list = d.remote_agents.clone();
                for a in self.session.agents.iter().filter(|a| a.installed && !d.project.starts_with('@')) {
                    for model in self.session.models_of(&a.name) {
                        list.push((a.name.clone(), model));
                    }
                }
                if !list.is_empty() {
                    let selected = list.iter().position(|(a, m)| *a == d.agent && *m == d.model).unwrap_or(0);
                    d.picker = Some(Models { all: list.clone(), query: String::new(), rows: list, selected });
                    return true;
                }
            }
            Esc if d.input.text.is_empty() => {
                self.frame_choose(Target::Close(super::Tab::Begin { id, project: None, provider: None }));
                return true;
            }
            Enter | Char('j') if ctrl || k.modifiers.contains(Mods::SHIFT) && k.code == Enter => d.input.insert("\n"),
            Char('u') if ctrl => d.input.clear(),
            Left | Right | Home | End => {
                d.input.field_key(k.code);
                return true;
            }
            code @ (Char(_) | Backspace | Delete) if !ctrl && !k.modifiers.contains(Mods::ALT) => d.input.field_key(code),
            _ => return true,
        }
        d.key = None;
        true
    }
}

pub(super) fn draw(app: &mut App, f: &mut Frame, area: Rect, id: &str, front: bool) {
    let Some(d) = app.frame.drafts.get(id) else {
        return;
    };
    let x = area.x + 2;
    let w = area.width.saturating_sub(7);
    let name = std::path::Path::new(&d.project).file_name().unwrap_or_default().to_string_lossy();
    let name = d.project.strip_prefix('@').and_then(|p| p.split_once('/')).map_or_else(|| name.to_string(), |(host, _)| format!("{name} on {host}"));
    let place = d.places.as_ref().and_then(|c| c.choices.get(d.place));
    let (rows, (r, c)) = match d.input.paste_label() {
        Some(label) => {
            let c = label.len();
            (vec![label], (0, c))
        }
        None => d.input.layout(w as usize),
    };
    let n = rows.len().min((area.height as usize * 2 / 5).max(1));
    let skip = (r + 1).saturating_sub(n);
    let y = area.y + 3;
    line(f, x, y, 3, "❯", view::home_key());
    if d.input.text.is_empty() {
        line(f, x + 3, y, w, &format!("What should we do in {name}?"), view::HOME_META)
    } else {
        for (i, row) in rows.iter().skip(skip).take(n).enumerate() {
            line(f, x + 3, y + i as u16, w, row, view::HOME_TEXT.bold())
        }
    }
    if front && !app.frame.right && app.frame.cursor.is_none() && !d.sending && d.picker.is_none() {
        f.set_cursor_position((x + 3 + (c as u16).min(w.saturating_sub(1)), y + (r - skip) as u16));
    }
    let under = y + n as u16 + 1;
    if d.places.is_none() {
        line(f, x + 3, under, w, if d.message.is_empty() { "Loading agent and checkout…" } else { &d.message }, view::HOME_META);
        return;
    }
    let model = if d.model.is_empty() { String::new() } else { format!(" · {}", d.model) };
    if let Some(menu) = &d.picker {
        let height = area.bottom().saturating_sub(under + 1) as usize;
        let start = (menu.selected + 1).saturating_sub(height);
        for (i, (agent, model)) in menu.rows.iter().enumerate().skip(start).take(height) {
            let py = under + (i - start) as u16;
            let check = if *agent == d.agent && *model == d.model { "  ✓" } else { "" };
            let model = if model.is_empty() { "default" } else { model };
            let style = if i == menu.selected { view::home_key().bold() } else { view::HOME_TEXT };
            line(f, x + 3, py, w, &format!("{} {agent} · {model}{check}", mallee::icons::of(agent).mark), style);
            if front {
                app.frame.targets.push((Rect::new(x + 3, py, w, 1), Target::Model(id.to_owned(), i)));
            }
        }
        line(f, x, area.bottom() - 1, w + 3, &format!("Filter: {} · {} matches · PgUp/PgDn  Enter select  Esc back", menu.query, menu.rows.len()), view::HOME_META);
        return;
    }
    let mut at = x + 3;
    for (label, key) in [
        (format!("{} {}{model}", mallee::icons::of(&d.agent).mark, d.agent), KeyCode::Tab),
        (if d.project.starts_with('@') { name } else { format!("{name} ▾") }, KeyCode::Up),
        (format!("{} ▾", place.map_or("Loading…", |p| p.name.as_str())), KeyCode::Down),
    ] {
        let width = (Span::raw(&label).width() as u16).min(area.right().saturating_sub(at + 1));
        if width == 0 {
            break;
        }
        line(f, at, under, width, &label, view::HOME_TEXT);
        if front {
            app.frame.targets.push((Rect::new(at, under, width, 1), Target::BeginKey(key)));
        }
        at += width + 2;
    }
    if front {
        app.frame.targets.push((Rect::new(x, area.bottom() - 1, 11, 1), Target::BeginKey(KeyCode::Enter)));
    }
    let note = if !d.message.is_empty() { &d.message } else { place.map_or("", |p| p.explanation.as_str()) };
    line(f, x + 3, under + 1, w, note, view::HOME_META);
    let keys = if d.project.starts_with('@') { "Enter start  ↓ checkout  Tab agent/model" }
        else { "Enter start  ↑ project  ↓ where it works  ⌃P model  ⌃Z menu" };
    line(f, x, area.bottom() - 1, w + 3, keys, view::HOME_META);
}
