//! One checkout's review, with the active conversation's waiting comments.
use super::*;
use crate::compose::Composer;
use mallee::api::{
    ThreadKey,
    composer::{How, Say},
    remarks::{CheckoutDiff, Remark, RemarkAction},
    review::Finding,
};
use mallee::web::{Call, desk::Action as Desk};
use ratatui::crossterm::event::KeyModifiers as Mods;
use std::collections::{HashMap, HashSet};

const IMAGE_ROWS: usize = 8;

pub(super) fn preview(root: &str, path: &str, before: bool) -> Vec<Line<'static>> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let name = if before { "Before" } else { "After" };
    let mut lines = vec![Line::styled(format!("       {name}"), view::HOME_META)];
    match mallee::api::remarks::picture(root, path, before) {
        Ok(value) => {
            if let Some(bytes) = value["data"].as_str().and_then(|s| STANDARD.decode(s).ok())
                && let Ok(image) = image::load_from_memory(&bytes)
            {
                let image = image.thumbnail(44, 2 * IMAGE_ROWS as u32).to_rgba8();
                lines.extend(crate::review::blocks(&image, 44, IMAGE_ROWS));
            } else {
                lines.push(Line::raw(value["why"].as_str().unwrap_or("Picture unavailable").to_owned()));
            }
        }
        Err(e) => lines.push(Line::raw(e)),
    }
    lines
}

#[derive(Default)]
pub(super) struct PageData {
    pub(super) diff: Option<CheckoutDiff>,
    findings: Vec<Finding>,
    thread: Option<ThreadKey>,
    waiting: Vec<Remark>,
    error: String,
}

pub(super) fn read(backend: &mut Backend, checkout: &str, panes: &Panes, thread: Option<&ThreadKey>) -> PageData {
    let mut data = PageData { thread: thread.cloned(), ..Default::default() };
    if let Some(t) = thread {
        match backend.remarks(t, None) {
            Ok(items) => data.waiting = items,
            Err(error) => data.error = error,
        }
    }
    if panes.right_open
        && panes
            .right
            .panes
            .iter()
            .any(|p| matches!(p.tabs.get(p.current as usize), Some(Tab::Page { page: Page::Changes })))
    {
        match backend.execute(Command::CheckoutDiff { checkout: checkout.into() }) {
            Ok(Reply::CheckoutDiff(d)) => data.diff = Some(d),
            Err(error) => data.error = error,
            _ => unreachable!(),
        }
        match backend.execute(Command::Findings { checkout: checkout.into() }) {
            Ok(Reply::Findings(f)) => data.findings = f.into_iter().filter(|f| f.state == "open").collect(),
            Err(error) => data.error = error,
            _ => unreachable!(),
        }
    }
    data
}

#[derive(Clone, Copy, PartialEq)]
enum Entry {
    Question,
    File(usize),
    Code(usize, usize),
    Picture(usize, bool, usize),
    Fold(usize, usize, usize),
    Comment(usize),
    Finding(usize),
    Actions(usize),
    Before(usize),
    Notice(usize),
}
impl PageData {
    pub(super) fn title(&self) -> String {
        let Some(d) = &self.diff else {
            return "± Changes".into();
        };
        let count = d.files.len();
        let mut name = format!("± Changes · {count} file{}", if count == 1 { "" } else { "s" });
        let n = self.findings.len();
        if n > 0 {
            name.push_str(&format!(", {n} finding{}", if n == 1 { "" } else { "s" }));
        }
        name
    }
    fn entries(&self, expanded: &HashSet<(String, usize)>, question: bool) -> Vec<Entry> {
        let mut out = vec![];
        let Some(d) = &self.diff else { return out };
        if question {
            out.push(Entry::Question)
        }
        let mut under: std::collections::BTreeMap<(&str, u64), Vec<Entry>> = Default::default();
        for (i, f) in self.findings.iter().enumerate() {
            under.entry((&f.file, f.line)).or_default().push(Entry::Finding(i));
        }
        for (i, c) in self.waiting.iter().enumerate() {
            let lines = under.entry((&c.file, u64::from(c.line))).or_default();
            if c.outdated {
                lines.push(Entry::Before(i))
            }
            lines.push(Entry::Comment(i));
        }
        let append = |out: &mut Vec<Entry>, notes: Vec<Entry>| {
            for item in notes {
                out.push(item);
                if !matches!(item, Entry::Before(_)) {
                    out.push(Entry::Actions(out.len() - 1));
                }
            }
        };
        for (i, f) in d.files.iter().enumerate() {
            out.push(Entry::File(i));
            if f.was.is_some() || f.blob.is_some() {
                for before in [true, false] {
                    if (if before { &f.was } else { &f.blob }).is_some() {
                        out.extend((0..=IMAGE_ROWS).map(|n| Entry::Picture(i, before, n)));
                    }
                }
                continue;
            }
            if f.folded && !expanded.contains(&(f.file.clone(), usize::MAX)) {
                out.push(Entry::Fold(i, usize::MAX, (f.added + f.removed) as usize));
                continue;
            }
            let mut folds = f.folds.iter().peekable();
            let mut n = 0;
            while n < f.rows.len() {
                if let Some(&&(a, b)) = folds.peek()
                    && a == n
                {
                    folds.next();
                    if !expanded.contains(&(f.file.clone(), a))
                        && !f.rows[a..b]
                            .iter()
                            .any(|r| r.new.is_some_and(|line| under.contains_key(&(f.file.as_str(), line))))
                    {
                        out.push(Entry::Fold(i, a, b - a));
                        n = b;
                        continue;
                    }
                }
                out.push(Entry::Code(i, n));
                if let Some(line) = f.rows[n].new
                    && let Some(notes) = under.remove(&(f.file.as_str(), line))
                {
                    append(&mut out, notes);
                }
                n += 1;
            }
            if f.cut {
                out.push(Entry::Notice(i))
            }
        }
        for notes in under.into_values() {
            append(&mut out, notes)
        }
        out
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Anchor {
    thread: ThreadKey,
    file: String,
    line: u32,
    id: Option<String>,
}
struct Sending {
    build: bool,
    thread: ThreadKey,
    input: Composer,
    done: mpsc::Receiver<Result<(), String>>,
}
#[derive(Default)]
pub(super) struct Local {
    pub(super) cursor: usize,
    top: usize,
    lines: Vec<Entry>,
    drafts: HashMap<Anchor, Composer>,
    writing: Option<Anchor>,
    pub(super) answering: bool,
    jump: Option<(String, u64)>,
    expanded: HashSet<(String, usize)>,
    saving: Option<mpsc::Receiver<Result<Reply, String>>>,
    sending: Option<Sending>,
    error: String,
    prefix: Option<char>,
    images: HashMap<(String, bool), Vec<Line<'static>>>,
    loading: Option<((String, bool), mpsc::Receiver<Vec<Line<'static>>>)>,
}

impl Local {
    pub(super) fn step(&mut self, n: isize) {
        self.cursor = self.cursor.saturating_add_signed(n).min(self.lines.len().saturating_sub(1))
    }
    fn selected(&self) -> Option<Entry> {
        match *self.lines.get(self.cursor)? {
            Entry::Actions(at) => self.lines.get(at).copied(),
            other => Some(other),
        }
    }
}

impl App {
    pub(crate) fn show_comment(&mut self, file: &str, line: u64) {
        self.frame.changes.jump = Some((file.to_owned(), line));
        self.frame_choose(Target::Tool(Page::Changes));
    }

    pub(super) fn changes_open(&self) -> bool {
        self.frame.data.as_ref().is_some_and(|d| {
            d.panes.right_open && matches!(current(&d.panes.right), Some(Tab::Page { page: Page::Changes }))
        })
    }
    pub(super) fn waiting_comments(&self) -> usize {
        let Some(d) = self.frame.data.as_ref() else {
            return 0;
        };
        if self.frame.observed_thread != d.changes.thread {
            return 0;
        }
        d.changes.waiting.len()
    }
    pub(super) fn changes_tick(&mut self) {
        let Some(snapshot) = &self.frame.data else {
            return;
        };
        let local = &mut self.frame.changes;
        if let Some((_, rx)) = &local.loading
            && let Ok(lines) = rx.try_recv()
        {
            let (key, _) = local.loading.take().unwrap();
            if local.images.len() >= 32 {
                local.images.clear();
            }
            local.images.insert(key, lines);
            self.session.dirty = true;
        }
        if local.writing.as_ref().is_some_and(|a| Some(&a.thread) != snapshot.changes.thread.as_ref()) {
            local.writing = None;
        }
        if let Some(result) = local.saving.as_ref().and_then(|rx| rx.try_recv().ok()) {
            local.saving = None;
            match result {
                Ok(_) => {
                    if let Some(a) = local.writing.take() {
                        local.drafts.remove(&a);
                    }
                    local.error.clear();
                }
                Err(e) => local.error = e,
            }
            self.session.dirty = true;
        }
        if let Some(sent) = local.sending.as_ref()
            && let Ok(result) = sent.done.try_recv()
        {
            let sent = local.sending.take().unwrap();
            self.session.note = match result {
                Err(e) => e,
                Ok(()) => {
                    if !sent.build && self.frame.observed_thread.as_ref() == Some(&sent.thread) && self.input == sent.input {
                        self.input.clear();
                        self.edited();
                    }
                    if sent.build {"Build request sent".into()} else {"Comments sent".into()}
                }
            };
            self.request_frame(Request::Refresh);
            self.session.dirty = true;
        }
    }
    pub(crate) fn changes_paste(&mut self, words: &str) -> bool {
        if !self.uses_frame() || !self.frame.right || !self.changes_open() {
            return false;
        }
        let local = &mut self.frame.changes;
        if let Some(a) = &local.writing
            && local.saving.is_none()
        {
            local.drafts.entry(a.clone()).or_default().paste(words);
            self.session.dirty = true;
        }
        true
    }
    fn change_comment(&mut self, command: Command) {
        let (tx, rx) = mpsc::channel();
        self.frame.changes.saving = Some(rx);
        self.request_frame(Request::Execute(Box::new(command), tx));
    }
    pub(super) fn changes_key(&mut self, k: KeyEvent) -> bool {
        use KeyCode::*;
        if self.keys.starts_panes(k) || self.keys.starts_workspace(k) || self.tabs.typing.is_some() {
            return false;
        }
        if k.code == Char('r') && k.modifiers == Mods::CONTROL {
            self.frame_choose(Target::Tool(Page::Changes));
            return true;
        }
        if !self.frame.right || !self.changes_open() {
            return false;
        }
        self.session.dirty = true;
        let Some(data) = self.frame.data.as_ref() else {
            return false;
        };
        let d = &data.changes;
        let local = &mut self.frame.changes;
        if local.saving.is_some() {
            return true;
        }
        if let Some(a) = local.writing.clone() {
            let input = local.drafts.entry(a.clone()).or_default();
            match k.code {
                Esc => local.writing = None,
                Enter if k.modifiers.contains(Mods::SHIFT) => input.insert("\n"),
                Enter => {
                    if input.text.trim().is_empty() {
                        return true;
                    }
                    let text = input.text.clone();
                    let action = match a.id {
                        Some(id) => RemarkAction::Edit { id, text },
                        None => {
                            let Ok(key) = getrandom::u64() else {
                                local.error = "Could not create a comment key.".into();
                                return true;
                            };
                            RemarkAction::Add { key: format!("{key:016x}"), file: a.file, line: a.line, text }
                        }
                    };
                    self.change_comment(Command::Remark { thread: a.thread, action });
                }
                code if (k.modifiers - Mods::SHIFT).is_empty() => input.field_key(code),
                _ => {}
            }
            return true;
        }
        if !(k.modifiers - Mods::SHIFT).is_empty() {
            return false;
        }
        let Some(diff) = &d.diff else {
            return !matches!(k.code, Esc | Char('q'));
        };
        let selected = local.selected();
        let prefix = local.prefix.take();
        local.error.clear();
        let thread = d.thread.clone();
        match k.code {
            Esc | Char('q') => return false,
            Enter if !diff.git => self.frame_choose(Target::Tool(Page::Files)),
            Char('F') => {
                self.fix_findings(&[]);
            }
            Char('R' | 't' | 's' | 'W' | 'z' | '/') | Tab | Left | Right => {
                let mut review = crate::review::Review::open(self.checkout().to_path_buf());
                if k.code == Char('R') {
                    review.pick_reviewer(&self.session.agents);
                }
                self.show_review(review, true);
                if k.code != Char('R') {
                    self.key(k);
                }
            }
            Down | Char('j') => local.step(1),
            Up | Char('k') => local.step(-1),
            PageDown => local.step(12),
            PageUp => local.step(-12),
            Home | Char('g') => local.cursor = 0,
            End | Char('G') => local.cursor = local.lines.len().saturating_sub(1),
            Char(c @ ('[' | ']')) => local.prefix = Some(c),
            Char(c @ ('J' | 'K' | 'n' | 'N' | 'f' | 'h' | 'c'))
                if prefix.is_some() || matches!(c, 'J' | 'K' | 'n' | 'N') =>
            {
                let forward = prefix.map_or(matches!(c, 'J' | 'n'), |p| p == ']');
                let hit = |i: usize| match local.lines[i] {
                    Entry::File(_) => matches!(c, 'J' | 'K' | 'f'),
                    Entry::Finding(_) => matches!(c, 'n' | 'N'),
                    Entry::Code(f, r) if matches!(c, 'c' | 'h') => {
                        let rows = &diff.files[f].rows;
                        matches!(rows[r].kind.as_str(), "add" | "del") && (r == 0 || rows[r - 1].kind == "context")
                    }
                    _ => false,
                };
                if let Some(i) = if forward {
                    (local.cursor + 1..local.lines.len()).find(|&i| hit(i))
                } else {
                    (0..local.cursor).rev().find(|&i| hit(i))
                } {
                    local.cursor = i
                }
            }
            Char('c') => {
                let Some(thread) = thread else {
                    local.error = "Choose a conversation first.".into();
                    return true;
                };
                let anchor = match selected {
                    Some(Entry::Code(i, n)) if diff.files[i].rows[n].new.is_some() => {
                        let f = &diff.files[i];
                        Anchor { thread, file: f.file.clone(), line: f.rows[n].new.unwrap() as u32, id: None }
                    }
                    Some(Entry::Comment(i)) => {
                        let c = &d.waiting[i];
                        let a = Anchor { thread, file: c.file.clone(), line: c.line, id: Some(c.id.clone()) };
                        local.drafts.entry(a.clone()).or_insert_with(|| {
                            let mut text = Composer::default();
                            text.set(c.text.clone());
                            text
                        });
                        a
                    }
                    _ => {
                        local.error = "Choose a line first.".into();
                        return true;
                    }
                };
                local.drafts.entry(anchor.clone()).or_default();
                local.writing = Some(anchor);
            }
            Char('x') => {
                let Some(thread) = thread else { return true };
                let action = match selected {
                    Some(Entry::Comment(i)) => RemarkAction::Remove { id: d.waiting[i].id.clone() },
                    Some(Entry::Finding(i)) => RemarkAction::Fix { finding: d.findings[i].id.clone() },
                    _ => return true,
                };
                self.change_comment(Command::Remark { thread, action });
            }
            Char('r') if let Some(Entry::Finding(i)) = selected => {
                self.change_comment(Command::ResolveFinding {
                    checkout: self.checkout().to_string_lossy().into(),
                    id: d.findings[i].id.clone(),
                });
            }
            Enter | Char('l') => match selected {
                Some(Entry::Question) => {
                    local.answering = true;
                    self.frame.right = false;
                    self.update_decision();
                }
                Some(Entry::Fold(i, a, _)) => {
                    local.expanded.insert((diff.files[i].file.clone(), a));
                    local.lines = d.entries(&local.expanded, data.question.is_some());
                }
                Some(Entry::File(i)) => self.edit_change(diff.files[i].file.clone()),
                Some(Entry::Code(..) | Entry::Comment(_)) => {
                    return self.changes_key(KeyEvent::from(Char('c')));
                }
                _ => {}
            },
            _ => return true,
        }
        true
    }
}

impl Local {
    pub(super) fn update(&mut self, old: Option<&Snapshot>, data: &Snapshot) {
        let cursor = old.and_then(|old| {
            let Entry::Code(i, n) = self.selected()? else { return None };
            let file = old.changes.diff.as_ref()?.files.get(i)?;
            Some((file.file.clone(), file.rows.get(n)?.new?))
        });
        let explicit = self.jump.is_some();
        let mut destination = None;
        if let Some(diff) = &data.changes.diff
            && let Some((file, line)) = self.jump.take().or(cursor)
        {
            if let Some((i, f)) = diff.files.iter().enumerate().find(|(_, f)| f.file == file)
                && let Some(n) = f.rows.iter().position(|r| r.new == Some(line))
            {
                self.expanded.insert((file.clone(), usize::MAX));
                for &(a, b) in &f.folds {
                    if (a..b).contains(&n) {
                        self.expanded.insert((file.clone(), a));
                    }
                }
                destination = Some(Entry::Code(i, n));
            } else if explicit {
                self.error = "That line is no longer in the changes.".into();
            }
        }
        if let Some(anchor) = &self.writing
            && let Some(diff) = &data.changes.diff
            && let Some((i, f)) = diff.files.iter().enumerate().find(|(_, f)| f.file == anchor.file)
            && let Some(n) = f.rows.iter().position(|r| r.new == Some(anchor.line.into()))
        {
            destination = Some(Entry::Code(i, n));
        }
        self.lines = data.changes.entries(&self.expanded, data.question.is_some());
        if let Some(row) = destination
            && let Some(i) = self.lines.iter().position(|&entry| entry == row)
        {
            self.cursor = i;
        }
        self.step(0);
    }
}

fn deliver(mut message: Say) -> Result<(), String> {
    let mut backend = Backend::open(std::path::Path::new(&message.thread.cwd))?;
    let address = format!("{}:{}", message.thread.agent, message.thread.id);
    let request = |method| Desk::Request {
        method,
        params: serde_json::Map::from_iter([("thread".into(), serde_json::Value::String(address.clone()))]),
        key: None,
    };
    backend.execute(Command::Desk { action: Desk::Connect { remote: false } })?;
    let mut opened = false;
    let deadline = std::time::Instant::now() + Duration::from_secs(12);
    while std::time::Instant::now() < deadline {
        let Reply::Desk(event) = backend.execute(Command::Desk { action: Desk::Next { wait_ms: 250 } })? else {
            unreachable!()
        };
        if !opened
            && event["event"] == "home"
            && event["threads"].as_array().is_some_and(|ts| ts.iter().any(|t| t["thread"] == address))
        {
            let Reply::Desk(reply) = backend.execute(Command::Desk { action: request(Call::Open) })? else {
                unreachable!()
            };
            if let Some(error) = reply["error"].as_str() {
                return Err(error.to_owned());
            }
            opened = true;
        } else if opened && event["event"] == "state" && event["thread"] == address {
            let Reply::Desk(read) = backend.execute(Command::Desk { action: request(Call::Read) })? else {
                unreachable!()
            };
            if let Some(error) = read["error"].as_str() {
                return Err(error.into());
            }
            message.target = serde_json::from_value(event["target"].clone()).map_err(|e| e.to_string())?;
            if event["busy"] == true {
                message.how = How::Steer;
            }
            let Reply::Desk(reply) = backend.execute(Command::Say(message))? else { unreachable!() };
            if let Some(error) = reply["error"].as_str() {
                return Err(error.into());
            }
            if reply.get("result").is_none() || !reply["result"]["before"].is_null() {
                return Err("Comments were not sent.".into());
            }
            return Ok(());
        }
    }
    Err("Could not open this conversation. Comments are still waiting.".into())
}

impl App {
    pub(crate) fn send_comments(&mut self) -> bool {
        self.send_with_context(None)
    }
    pub(super) fn send_document(&mut self, about:mallee::api::story::About) {
        if !self.send_with_context(Some(about)){
            self.session.note="Open a thread to build this design.".into();
        }
    }
    fn send_with_context(&mut self, design:Option<mallee::api::story::About>) -> bool {
        let build=design.is_some();
        if !self.uses_frame() {
            return false;
        }
        if self.frame.changes.sending.is_some() {
            self.session.note = "Waiting for delivery".into();
            return true;
        }
        if self.frame.changes.saving.is_some() {
            self.session.note = "Wait for your comment to save.".into();
            return true;
        }
        if !build && self.waiting_comments() == 0 {
            return false;
        }
        let Some(data) = self.frame.data.as_ref() else {
            return false;
        };
        let Some(thread) = data.changes.thread.clone() else {
            return false;
        };
        if !self
            .session
            .conv
            .as_ref()
            .is_some_and(|c| c.id == thread.id && c.agent == thread.agent && c.cwd == thread.cwd)
        {
            self.session.note = "The open conversation changed. Nothing sent.".into();
            return true;
        }
        let Ok(key) = getrandom::u64() else {
            self.session.note = "Could not create a message key.".into();
            return true;
        };
        if self.outgoing.is_some() && self.session.pending.is_some() && !self.session.waits_in_vain() {
            self.session.note = "Waiting for delivery".into();
            return true;
        }
        if !self.input.text.trim().is_empty() {
            let scope = self.draft_path();
            if let Err(e) = crate::drafts::checkpoint(&mut self.draft, &scope, &self.input) {
                self.session.note = format!("Cannot send · draft not saved: {e}");
                return true;
            }
        }
        let input = self.input.clone();
        let message = Say {
            thread: thread.clone(),
            key: format!("{key:016x}"),
            text: if build {"Build it".into()} else {input.clone().sent()},
            about: design.or_else(||self.focus_about()).or_else(||self.document_about()),
            comments: vec![],
            remarks: if build {vec![]} else {data.changes.waiting.iter().map(|r| r.id.clone()).collect()},
            pictures: vec![],
            how: How::Now,
            step: None,
            target: None,
            from: None,
            model: None,
            never_asks: false,
            ends_programs: false,
            goes_on: None,
            again: None,
            draft: None,
            over: None,
            seen: None,
            done: None,
            n: None,
        };
        let (tx, done) = mpsc::channel();
        self.frame.changes.sending = Some(Sending { build, thread, input, done });
        self.session.note = if build {"Sending build request…".into()}else{"Sending comments…".into()};
        std::thread::spawn(move || {
            let _ = tx.send(deliver(message));
        });
        true
    }
}

pub(super) fn draw(app: &mut App, f: &mut Frame, area: Rect, front: bool) {
    let Some(data) = app.frame.data.as_ref() else {
        return;
    };
    let d = &data.changes;
    let Rect { x, y, width: w, height: h } = area;
    if w < 12 || h < 8 {
        return;
    }
    let (x, y, w, h) = (x + 1, y + 2, w - 2, h - 2);
    let local = &mut app.frame.changes;
    let error = if local.error.is_empty() { &d.error } else { &local.error };
    if !error.is_empty() {
        line(f, x, y + h - 1, w, error, Style::new().red())
    }
    let Some(diff) = &d.diff else {
        line(f, x + 1, y + 1, w - 2, "Reading changes…", view::HOME_META);
        return;
    };
    if local.writing.is_none() && (!diff.git || diff.files.is_empty()) {
        let (title, hint) = if diff.git {
            ("No changes yet", "Files show up here once an agent edits them.")
        } else {
            ("Changes need git", "Without it, Mallee can’t tell what was there before.")
        };
        line(f, x + 1, y + 1, w - 2, title, view::HOME_TEXT.bold());
        line(f, x + 1, y + 2, w - 2, hint, view::HOME_META);
        if !diff.git {
            line(f, x + 1, y + 3, w - 2, "Open Files", view::home_key());
            app.frame.targets.push((Rect::new(x + 1, y + 3, 10, 1), Target::Tool(Page::Files)));
        }
        return;
    }
    let height = h.saturating_sub(if local.writing.is_some() { 5 } else { 1 }) as usize;
    local.top = local.top.min(local.cursor).max((local.cursor + 1).saturating_sub(height));
    for (i, item) in local.lines.iter().copied().enumerate().skip(local.top).take(height) {
        let y = y + (i - local.top) as u16;
        let on = front && app.frame.right && local.cursor == i;
        let area = Rect::new(x, y, w, 1);
        let mut action = KeyCode::Enter;
        let mut render = match item {
            Entry::Question => Line::styled(
                format!(" ◆ {}    Enter answer", data.question.as_ref().unwrap().ask.question),
                Style::new().yellow(),
            ),
            Entry::File(i) => {
                let file = &diff.files[i];
                let counts = format!("+{} −{}", file.added, file.removed);
                let label = match (&file.from, file.change.as_deref()) {
                    (Some(from), _) => format!("{} ← {from}", file.file),
                    (_, Some(kind @ ("new" | "deleted"))) => format!("{} · {kind}", file.file),
                    _ => file.file.clone(),
                };
                let path = view::cut(&label, (w as usize).saturating_sub(counts.len() + 3));
                let spaces = (w as usize).saturating_sub(Span::raw(&path).width() + counts.len() + 1);
                let (folder, name) = path
                    .split_at(path.find(" ← ").map_or(path.as_str(), |i| &path[..i]).rfind('/').map_or(0, |i| i + 1));
                Line::from(vec![
                    Span::styled(format!(" {folder}"), view::HOME_META),
                    Span::styled(name.to_owned(), view::HOME_TEXT.bold()),
                    Span::raw(" ".repeat(spaces)),
                    Span::styled(format!("+{} ", file.added), Style::new().green()),
                    Span::styled(format!("−{}", file.removed), Style::new().red()),
                ])
            }
            Entry::Picture(fi, before, n) => {
                let file = &diff.files[fi];
                let id = if before { &file.was } else { &file.blob };
                let key = (id.clone().unwrap_or_default(), before);
                if let Some(lines) = local.images.get(&key) {
                    lines.get(n).cloned().unwrap_or_default()
                } else {
                    if local.loading.is_none()
                        && let Some(worker) = &app.frame.worker
                    {
                        let path = if before { file.from.as_ref().unwrap_or(&file.file) } else { &file.file };
                        let (tx, rx) = mpsc::channel();
                        if worker.send.send(Request::Preview(path.clone(), before, tx)).is_ok() {
                            local.loading = Some((key, rx));
                        }
                    }
                    if n == 0 { Line::styled("       Reading picture…", view::HOME_META) } else { Line::default() }
                }
            }
            Entry::Code(fi, n) => {
                let file = &diff.files[fi];
                if file.size.is_some() || file.old_size.is_some() {
                    let size = file.size.unwrap_or_default();
                    let was = file.old_size.map(|s| format!(", was {} KB", s.div_ceil(1024))).unwrap_or_default();
                    Line::styled(format!("       Not text. {} KB{was}.", size.div_ceil(1024)), view::HOME_META)
                } else {
                    crate::review::change_line(&file.rows[n], w as usize, &file.file)
                }
            }
            Entry::Fold(_, a, count) => Line::styled(
                if a == usize::MAX {
                    format!("       {count} lines. Show")
                } else {
                    format!("       {count} unchanged lines")
                },
                view::home_key(),
            ),
            Entry::Notice(_) => Line::styled("       Some lines couldn’t be shown.", view::HOME_META),
            Entry::Before(i) => {
                Line::styled(format!("       │ The line has changed since. {}", d.waiting[i].was), view::HOME_META)
            }
            Entry::Comment(i) => Line::from(vec![
                Span::styled("       │ ❯ ", view::home_key()),
                Span::raw(d.waiting[i].text.replace('\n', " ")),
            ]),
            Entry::Finding(i) => {
                action = KeyCode::Char('x');
                let finding = &d.findings[i];
                Line::from(vec![
                    Span::styled(format!("       │ {} ", mallee::icons::of(&finding.by).mark), view::home_key()),
                    Span::raw(finding.first.replace('\n', " ")),
                ])
            }
            Entry::Actions(at) => {
                let (text, first, second) = if matches!(local.lines[at], Entry::Comment(_)) {
                    ("In your next message  c edit  x remove", 'c', 'x')
                } else {
                    ("x have it fixed  r resolve", 'x', 'r')
                };
                let offset = text.rfind("  ").unwrap_or(0) as u16 + 13;
                if local.writing.is_none() {
                    app.frame.targets.push((
                        Rect::new(x + offset, y, w.saturating_sub(offset), 1),
                        Target::Change(at, KeyCode::Char(second)),
                    ));
                }
                action = KeyCode::Char(first);
                Line::styled(format!("       │   {text}"), view::HOME_META)
            }
        };
        if on {
            render = render.style(Style::new().bg(view::HOME_SELECTED))
        }
        view::put(f, x, y, w, render);
        if local.writing.is_some() {
            continue;
        }
        if matches!(item, Entry::Actions(_)) {
            app.frame.targets.insert(app.frame.targets.len() - 1, (area, Target::Change(i, action)));
        } else {
            app.frame.targets.push((area, Target::Change(i, action)));
        }
    }
    if let Some(a) = &local.writing {
        line(f, x, y + h - 5, w, &"─".repeat(w as usize), RULE);
        let name = a.file.rsplit('/').next().unwrap_or(&a.file);
        line(f, x + 1, y + h - 4, w - 2, &format!("On {name}, line {}", a.line), view::HOME_TEXT.bold());
        if let Some(input) = local.drafts.get(a) {
            input.draw_field(f, Rect::new(x + 1, y + h - 3, w - 2, 1));
        }
        let label = if a.id.is_some() { "Enter save comment" } else { "Enter add to your message" };
        let hint = format!("{label}  Esc put aside");
        line(f, x + 1, y + h - 1, w - 2, &hint, view::HOME_META);
        app.frame
            .targets
            .push((Rect::new(x + 1, y + h - 1, label.len() as u16, 1), Target::Change(local.cursor, KeyCode::Enter)));
        app.frame.targets.push((
            Rect::new(x + 3 + label.len() as u16, y + h - 1, 13, 1),
            Target::Change(local.cursor, KeyCode::Esc),
        ));
    }
}
