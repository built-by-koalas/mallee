//! A conversation is one document. Only the visible blocks are laid out.
use crate::tabs::Tab;
use crate::{
    compose::{Compose, delivery},
    icons::agent_icon,
    settings::{Prefs, prose},
    theme::Theme,
};
use gpui::{
    Animation, AnimationExt,
    Context, Div, FollowMode, FontWeight, HighlightStyle, ListAlignment, ListState, ObjectFit, Role, SharedString,
    Stateful, StyledImage, StyledText, Task, Window, div, img, list, prelude::*, px, rgb,
};
use mallee::{
    handoff,
    readers::{self, Conversation, Follower, Turn},
    transcript::{self, PatchLine, SubStanding},
};
use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Person,
    Prose,
    Tools,
    Edit,
    Command,
    Thought,
    Subs,
    Question,
    Image,
    Marker,
}

struct Block {
    kind: Kind,
    range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
enum SubState {
    Working(usize),
    Asks(Vec<Turn>),
    Replied(String),
    Failed(String),
    Stopped,
    Done,
}

#[derive(Clone, Debug, PartialEq)]
struct SubLine {
    name: String,
    agent: String,
    task: String,
    at: String,
    state: SubState,
}

#[derive(PartialEq)]
struct Child {
    name: String,
    agent: String,
    machine: String,
}

impl SubLine {
    fn byline(&self, child: Option<&Child>) -> String {
        let (agent, host) = self.agent.split_once('@').map_or((self.agent.as_str(), None), |(a, h)| (a, Some(h)));
        let machine = child.filter(|c| c.agent == agent).map(|c| c.machine.as_str()).or(host);
        machine.map_or_else(|| agent.to_owned(), |m| format!("{agent} on {m}"))
    }
}

fn sub_line(t: &Turn, agent: &str, own: &[Turn], running: bool) -> SubLine {
    let name = if !t.name.is_empty() {
        t.name.clone()
    } else if agent == "codex" && !t.to.is_empty() {
        t.to.replace('_', "-")
    } else {
        t.from.clone()
    };
    let end = own.iter().rposition(|t| matches!(t.kind.as_str(), "asked" | "question" | "said")).map_or(0, |i| i + 1);
    let last = own[..end].last().unwrap_or(t);
    let state = if t.status == "error" {
        SubState::Failed(readers::one_line(&t.output))
    } else if running {
        let start = own[..end].iter().rposition(|t| t.kind != "question").map_or(0, |i| i + 1);
        let pending = own[start..end].iter().filter(|q| q.answer.is_empty()).cloned().collect::<Vec<_>>();
        if pending.is_empty() {
            SubState::Working(own.iter().filter(|t| t.kind == "tool").count())
        } else {
            SubState::Asks(pending)
        }
    } else if transcript::sub_stopped(t, own) {
        SubState::Stopped
    } else {
        let words = transcript::sub_reply(t, own).trim();
        if words.is_empty() { SubState::Done } else { SubState::Replied(words.into()) }
    };
    SubLine { name, agent: agent.to_owned(), task: t.text.clone(), at: last.at.clone(), state }
}

/// A sub that has not run a tool yet is still working, not stuck at zero.
fn progress(steps: usize) -> String {
    match steps {
        0 => "working".into(),
        1 => "1 step".into(),
        n => format!("{n} steps"),
    }
}

fn sub_news(t: &Turn) -> Vec<SubLine> {
    transcript::sub_news(&t.text)
        .into_iter()
        .map(|news| {
            let mut task = String::new();
            let state = match news.standing() {
                SubStanding::Replied(words) => SubState::Replied(words),
                SubStanding::Asks { text, options } => {
                    SubState::Asks(vec![Turn { kind: "question".into(), at: t.at.clone(), text, options, ..Default::default() }])
                }
                SubStanding::Working => SubState::Working(0),
                SubStanding::Failed(why) => SubState::Failed(why),
                SubStanding::Other(how) => {
                    task = how;
                    SubState::Done
                }
            };
            SubLine { name: news.name.into(), agent: news.agent.into(), at: t.at.clone(), task, state }
        })
        .collect()
}

#[derive(Clone)]
struct Entry {
    turn: Turn,
    agent: &'static str,
    subs: Vec<SubLine>,
    images: Vec<(usize, PathBuf)>,
}

impl Entry {
    fn new(mut turn: Turn, agent: &'static str, cwd: &str) -> Self {
        let mut images = Vec::new();
        if turn.kind == "asked" && handoff::is_handoff(&turn.text) {
            turn.text = turn.text.split_once(handoff::SAID).map_or(String::new(), |(_, s)| s.into());
        }
        if matches!(turn.kind.as_str(), "asked" | "said") {
            let mut fence = String::new();
            for (i, line) in turn.text.lines().enumerate() {
                if transcript::fence_info(line, &mut fence).is_none()
                    && fence.is_empty()
                    && let Some(path) = transcript::reply_image_path(line)
                    && let path = Path::new(cwd).join(path)
                    && path.is_file()
                {
                    images.push((i, path));
                }
            }
        }
        let subs = if turn.kind == "sub" {
            let (own, running) = readers::sub_thread(&turn);
            vec![sub_line(&turn, agent, &own, running)]
        } else if turn.kind == "asked" && turn.text.starts_with("[mallee] ") {
            sub_news(&turn)
        } else {
            Vec::new()
        };
        Self { turn, agent, subs, images }
    }
}

fn kind(t: &Turn) -> Option<Kind> {
    Some(match t.kind.as_str() {
        "asked" if t.text.trim().is_empty() => return None,
        "asked" if t.text.starts_with("[Request interrupted") => Kind::Marker,
        "asked" => Kind::Person,
        "said" => Kind::Prose,
        "tool" | "did" if t.text.contains("mallee/handoffs/") => return None,
        "tool" | "did" if t.shell_command().is_some() => Kind::Command,
        _ if t.is_edit() => Kind::Edit,
        "tool" | "did" => Kind::Tools,
        "command" => Kind::Command,
        "thought" => Kind::Thought,
        "sub" => Kind::Subs,
        "question" => Kind::Question,
        "image" => Kind::Image,
        "answer" if t.question != 0 => return None, // already on the question
        "took" => return None,
        _ => Kind::Marker,
    })
}

// Notifications are snapshots. Keep each helper's latest outcome, including within a batch.
fn current_entries<'a>(entries: impl DoubleEndedIterator<Item = &'a Arc<Entry>>) -> Vec<Arc<Entry>> {
    let mut seen = HashSet::new();
    let mut current = Vec::with_capacity(entries.size_hint().0);
    for mut entry in entries.rev().cloned() {
        if entry.turn.kind == "switch" {
            seen.clear();
        } else if entry.turn.kind == "asked" && !entry.subs.is_empty() {
            for i in (0..entry.subs.len()).rev() {
                if !seen.insert(entry.subs[i].name.clone()) {
                    Arc::make_mut(&mut entry).subs.remove(i);
                }
            }
            if entry.subs.is_empty() {
                continue;
            }
        }
        current.push(entry);
    }
    current.reverse();
    current
}

fn blocks(entries: &[Arc<Entry>]) -> Vec<Block> {
    let mut result: Vec<Block> = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let kind = if !entry.subs.is_empty() {
            Kind::Subs
        } else if let Some(kind) = kind(&entry.turn) {
            kind
        } else {
            continue;
        };
        if matches!(kind, Kind::Tools | Kind::Subs)
            && let Some(last) = result.last_mut()
            && last.kind == kind
            && last.range.end == i
        {
            last.range.end += 1;
        } else {
            result.push(Block { kind, range: i..i + 1 });
        }
    }
    result
}

#[derive(Default)]
struct Document {
    entries: Vec<Arc<Entry>>,
    blocks: Vec<Block>,
    keep_through: Option<u64>,
}

// Match the terminal's first read. The follower owns the parser, including outstanding calls.
const PAGE: u64 = 4 << 20;
struct Feed {
    conv: Conversation,
    follower: Follower,
    unread: Option<u64>,
    previous: Option<Vec<Arc<Entry>>>,
    turns: BTreeMap<u64, Arc<Entry>>,
    watching: BTreeMap<u64, Option<readers::SubFile>>,
    plan_key: Option<(u64, String)>,
}

impl Feed {
    fn new(conv: Conversation, bytes: u64) -> Self {
        let (follower, unread) = Follower::from_end(conv.clone(), bytes);
        Self {
            conv,
            follower,
            unread,
            previous: None,
            turns: BTreeMap::new(),
            watching: BTreeMap::new(),
            plan_key: None,
        }
    }

    /// Reads the waiting plan off the main thread whenever its version or file changes.
    fn poll_plan(&mut self) -> Option<Option<crate::plan::Plan>> {
        let now = mallee::plan::waiting(self.conv.agent, &self.conv.file, self.turns.values().map(|e| &e.turn));
        let key = now.as_ref().map(|p| p.key());
        if key == self.plan_key {
            return None;
        }
        self.plan_key = key;
        Some(now.map(|of| crate::plan::Plan { text: of.text(), of }))
    }

    fn poll(&mut self, near_top: bool, open: impl Fn() -> bool) -> Option<Document> {
        if !open() {
            return None;
        }
        let (mut fresh, keep_through) = self.follower.changes_with_truncation();
        if let Some(last) = keep_through {
            self.turns.retain(|&n, _| n <= last);
            self.watching.retain(|&n, _| n <= last);
            if last == 0 {
                self.previous = None;
                self.unread = None;
            }
        }
        if near_top && let Some(end) = self.unread {
            let below = self.turns.keys().next().copied().unwrap_or(readers::FROM_END + 1);
            let (older, start) = self.follower.read_before(end, PAGE, below);
            self.unread = start;
            fresh.extend(older);
        }
        // A child can answer or make progress without another byte in the parent's transcript.
        let mut changed = keep_through.is_some() || !fresh.is_empty();
        self.watching.retain(|n, version| {
            if !open() {
                return false;
            }
            let entry = self.turns.get_mut(n).unwrap();
            let now = readers::SubFile::watch(&entry.turn);
            if now.is_some() && now == *version {
                return true;
            }
            *version = now;
            let (own, running) = readers::sub_thread(&entry.turn);
            let line = sub_line(&entry.turn, entry.agent, &own, running);
            if line != entry.subs[0] {
                Arc::make_mut(entry).subs[0] = line;
                changed = true;
            }
            running || version.is_some()
        });
        if !changed || !open() {
            return None;
        }
        if self.unread.is_none() && self.previous.is_none() && !fresh.is_empty() {
            fresh.sort_by_key(|t| t.n);
            let history = mallee::earlier(&fresh, self.conv.agent, &self.conv.cwd, 0);
            let mut agent = self.conv.agent;
            let mut previous = Vec::new();
            for (i, mut t) in history.into_iter().enumerate().rev() {
                if t.kind == "switch"
                    && let Some(from) = readers::AGENTS.iter().find(|&&a| a == t.from)
                {
                    agent = from;
                }
                if t.kind == "sub" && !open() {
                    return None;
                }
                // Each handoff starts its own turn numbers again.
                t.n = u64::MAX - i as u64;
                previous.push(Arc::new(Entry::new(t, agent, &self.conv.cwd)));
            }
            previous.reverse();
            self.previous = Some(previous);
        }
        for t in fresh {
            if t.kind == "sub" && !open() {
                return None;
            }
            // Take the stamp before the read so a concurrent child write is picked up next time.
            let version = if t.kind == "sub" { readers::SubFile::watch(&t) } else { None };
            let entry = Entry::new(t, self.conv.agent, &self.conv.cwd);
            let n = entry.turn.n;
            if entry.turn.kind == "sub"
                && !entry.turn.note.is_empty()
                && (version.is_some() || matches!(entry.subs[0].state, SubState::Working(_) | SubState::Asks(_)))
            {
                self.watching.insert(n, version);
            } else {
                self.watching.remove(&n);
            }
            self.turns.insert(n, Arc::new(entry));
        }
        let entries = current_entries(self.previous.iter().flatten().chain(self.turns.values()));
        Some(Document { blocks: blocks(&entries), entries, keep_through })
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Detail {
    Fold,
    Diff,
    Sub(usize),
    Reply(usize),
}

pub struct ThreadView {
    pub(crate) compose: Compose,
    pub(crate) plan: crate::plan::PlanState,
    id: String,
    pub(crate) file: PathBuf,
    pub(crate) list: ListState,
    doc: Document,
    pub(crate) cwd: PathBuf,
    toggled: HashSet<(u64, Detail)>,
    children: BTreeMap<String, Child>,
    pub(crate) mono: &'static str,
    pub(crate) initial: SharedString,
    pub(crate) loaded: bool,
    follow: Option<Task<()>>,
    /// Told as its window goes behind another.
    front: Option<gpui::Subscription>,
    _quit: gpui::Subscription,
}

/// The person's own letter, beside what they write.
pub(crate) fn initial() -> SharedString {
    std::env::var("USER").ok().and_then(|u| u.chars().next()).unwrap_or('Y').to_uppercase().to_string().into()
}

impl ThreadView {
    pub(crate) fn belongs_to(&self, thread: &crate::Thread) -> bool {
        let c = &self.compose;
        // The pane of an agent that ended has lost its folder: it is this one's by its id.
        if let (Some(old), Some(now)) = (&c.pane, &thread.pane)
            && now.alive == Some(false)
            && (&old.id, &old.agent, &old.machine) == (&now.id, &now.agent, &now.machine)
        {
            return self.file.as_os_str().is_empty() || thread.conversation().is_none_or(|conv| self.follows(conv));
        }
        // One on another machine is started again in the terminal it had.
        if let (Some(old), Some(now)) = (&c.pane, &thread.pane)
            && !now.machine.is_empty()
            && c.state == mallee::sub::State::Failed
        {
            return (&old.id, &old.agent, &old.machine, old.since) == (&now.id, &now.agent, &now.machine, now.since);
        }
        match (&c.pane, &thread.running_pane()) {
            (Some(old), Some(now)) if !old.same_recipient(now) => false,
            (Some(p), Some(_)) if self.file.as_os_str().is_empty() => {
                thread.conversation().is_none_or(|conv| p.agent == conv.agent && p.conversation() == conv.id)
            }
            (None, Some(p)) if !p.parent.is_empty() || !p.machine.is_empty() => false,
            _ => thread.conversation().is_some_and(|conv| self.follows(conv)),
        }
    }

    // Keep the editor and the destination of an in-flight delivery, without keeping the file reader.
    pub(crate) fn suspend(&mut self, cx: &mut Context<Self>) {
        self.keep(cx);
        self.follow = None;
        self.doc = Document::default();
        self.children.clear();
        self.toggled.clear();
    }

    pub(crate) fn reopen(&mut self, thread: &crate::Thread, cx: &mut Context<Self>) {
        if self.follow.is_none() || !self.follows(&thread.head.conv) {
            // The draft comes along, and with it the plan line it comments on.
            let (closed, picked, starting) = (self.plan.closed.take(), self.plan.picked.take(), self.plan.starting.take());
            let mut fresh = Self::new(thread.head.conv.clone(), cx);
            (fresh.plan.closed, fresh.plan.picked, fresh.plan.starting) = (closed, picked, starting);
            std::mem::swap(&mut fresh.compose, &mut self.compose);
            // The new one's own composer knows no quote: it must not write over what this one kept.
            self.compose.head.conv.id.clear();
            *self = fresh;
            self.compose.refocus();
        }
        self.bind(thread, cx);
    }

    pub(crate) fn follows(&self, conv: &Conversation) -> bool {
        // Grok can store several sessions in one prompt history.
        self.id == conv.id && self.file == conv.file
    }

    pub fn new(conv: Conversation, cx: &mut Context<Self>) -> Self {
        let list = ListState::new(1, ListAlignment::Top, px(240.));
        cx.observe_global::<Prefs>(|v, cx| {
            v.list.remeasure();
            cx.notify();
        })
        .detach();
        list.set_follow_mode(FollowMode::Tail);
        let mono = crate::theme::mono(cx);
        let initial = initial();
        let cwd = PathBuf::from(&conv.cwd);
        let id = conv.id.clone();
        let compose = Compose::new(mallee::head(conv.clone(), &[]), cx);
        let file = conv.file.clone();
        let task = cx.spawn(async move |this, cx| {
            // A proof at an absolute block number needs the start of the transcript.
            let at = if cfg!(all(debug_assertions, feature = "proof"))
                && std::env::var_os("MALLEE_DESKTOP_SHOT").is_some()
            {
                std::env::var("MALLEE_DESKTOP_AT").ok().and_then(|n| n.parse().ok())
            } else {
                None
            };
            let bytes = if at.is_some() { u64::MAX } else { PAGE };
            let mut feed = cx
                .background_spawn(async move { (!conv.file.as_os_str().is_empty()).then(|| Feed::new(conv, bytes)) })
                .await;
            let mut near_top = false;
            let mut minute = mallee::now() / 60;
            loop {
                let Ok(pane) = this.read_with(cx, |v, _| v.compose.pane.clone()) else {
                    break;
                };
                let owner = this.clone();
                let (next, doc, plan, live) = cx
                    .background_spawn(async move {
                        let doc = feed.as_mut().and_then(|feed| feed.poll(near_top, || owner.is_upgradable()));
                        let plan = feed.as_mut().and_then(Feed::poll_plan);
                        let live = pane.as_deref().map(|p| (delivery::observe(p), p.watch_machine().err().map(String::from)));
                        (feed, doc, plan, pane.zip(live))
                    })
                    .await;
                feed = next;
                let Ok(top) = this.update(cx, |view, cx| {
                    if let Some((pane, (live, offline))) = live
                        && view.compose.pane.as_ref().is_some_and(|p| Arc::ptr_eq(p, &pane))
                    {
                        if view.compose.offline != offline {
                            view.compose.offline = offline;
                            view.update_tail(false, cx);
                        }
                        view.refresh_live(live, cx);
                    }
                    let plan_changed = plan.is_some_and(|next| view.plan.set(next));
                    let now = mallee::now() / 60;
                    if !view.loaded || doc.is_some() || plan_changed || now != minute {
                        if let Some(last) = doc.as_ref().and_then(|d| d.keep_through) {
                            view.toggled.retain(|&(n, _)| n <= last);
                        }
                        minute = now;
                        if let Some(doc) = doc {
                            if let Some(last) = doc.entries.last() {
                                // Each new turn can retire one pending message. Ignore synthetic handoff numbers.
                                let after = view.doc.entries.last().map_or(0, |e| e.turn.n);
                                let turns = doc.entries.iter().rev().map(|e| &e.turn);
                                view.compose.received(turns.take_while(|t| t.n > after && t.n <= last.turn.n));
                            }
                            view.doc.replace(doc, &view.list);
                        }
                        if plan_changed {
                            let n = view.list.item_count();
                            view.list.remeasure_items(n.saturating_sub(1)..n);
                        }
                        if !view.loaded
                            && let Some(item_ix) = at
                        {
                            view.list.scroll_to(gpui::ListOffset { item_ix, ..Default::default() });
                        }
                        view.loaded = true;
                        cx.notify();
                    }
                    if view.compose.mark_unread() {
                        view.update_tail(false, cx);
                    }
                    view.find_line();
                    view.keep(cx);
                    view.list.logical_scroll_top().item_ix < 5
                }) else {
                    break;
                };
                near_top = top;
                cx.background_executor().timer(Duration::from_millis(400)).await;
            }
        });
        let plan = crate::plan::PlanState { picked: compose.line.clone(), ..Default::default() };
        Self {
            compose,
            plan,
            id,
            file,
            list,
            doc: Document::default(),
            cwd,
            toggled: HashSet::new(),
            children: BTreeMap::new(),
            mono,
            initial,
            loaded: false,
            follow: Some(task),
            front: None,
            _quit: cx.on_app_quit(|v, cx| {
                v.compose.leave();
                v.keep(cx);
                async {}
            }),
        }
    }
}

impl Document {
    fn replace(&mut self, doc: Document, list: &ListState) {
        let old = &*self;
        let same = |a: &Block, b: &Block| {
            a.kind == b.kind
                && a.range.len() == b.range.len()
                && old.entries[a.range.clone()]
                    .iter()
                    .zip(&doc.entries[b.range.clone()])
                    .all(|(a, b)| Arc::ptr_eq(a, b))
        };
        let first = old.blocks.iter().zip(&doc.blocks).take_while(|(a, b)| same(a, b)).count();
        let tail = old.blocks[first..]
            .iter()
            .rev()
            .zip(doc.blocks[first..].iter().rev())
            .take_while(|(a, b)| same(a, b))
            .count();
        let changed = first..old.blocks.len() - tail;
        let mut anchor = list.logical_scroll_top();
        let preserve = !list.is_following_tail() && changed.contains(&anchor.item_ix);
        list.splice(changed, doc.blocks.len() - first - tail);
        // A tool result above the viewport and a new turn below it can arrive together.
        if preserve {
            let n = old.entries[old.blocks[anchor.item_ix].range.start].turn.n;
            if let Some(i) = doc.blocks.iter().position(|b| doc.entries[b.range.clone()].iter().any(|e| e.turn.n == n))
            {
                anchor.item_ix = i;
                list.scroll_to(anchor);
            }
        }
        *self = doc;
    }
}

fn file_label<'a>(t: &'a Turn, cwd: &Path) -> &'a str {
    if t.file.is_empty() {
        let name = t.text.split_once(' ').map_or(t.text.as_str(), |(_, rest)| rest);
        return name.split_once(" +").map_or(name, |(file, _)| file);
    }
    Path::new(&t.file).strip_prefix(cwd).ok().and_then(Path::to_str).unwrap_or(&t.file)
}

#[derive(Default)]
struct Summary {
    text: String,
    emphasis: Vec<Range<usize>>,
    failed: usize,
}

impl Summary {
    fn name(&mut self, s: &str) {
        let start = self.text.len();
        self.text.push_str(s);
        self.emphasis.push(start..self.text.len());
    }

    fn styled(self, theme: &Theme) -> StyledText {
        let face =
            HighlightStyle { color: Some(theme.t2), font_weight: Some(FontWeight::MEDIUM), ..Default::default() };
        StyledText::new(self.text).with_highlights(self.emphasis.into_iter().map(|range| (range, face)))
    }
}

fn summary(steps: &[&Turn], cwd: &Path) -> Summary {
    let first = steps[0];
    let mut out = Summary::default();
    if first.kind == "thought" {
        out.text = if first.seconds > 0 { format!("Thought for {}s", first.seconds) } else { "Thought".into() };
        return out;
    }
    if unconfirmed(first) {
        out.text.push_str("Unconfirmed edit · ");
        out.name(file_label(first, cwd));
        return out;
    }
    let counts = transcript::tool_counts(steps);
    let counted = steps.iter().copied().filter(|t| !transcript::tool_skipped(t));
    out.failed = counts.failed;
    for (key, n) in &counts.kinds {
        let start = out.text.is_empty();
        if !start {
            out.text.push_str(", ");
        }
        match key.as_str() {
            "read" if *n <= 2 => {
                out.text.push_str(if start { "Read " } else { "read " });
                for (i, t) in counted.clone().filter(|t| t.text.starts_with("Read ")).enumerate() {
                    if i > 0 {
                        out.text.push_str(" and ");
                    }
                    out.name(file_label(t, cwd));
                }
            }
            "read" => out.text.push_str(&format!("{} {n} files", if start { "Read" } else { "read" })),
            "searched" => {
                let mut searches = counted.clone().filter_map(|t| t.text.strip_prefix("Searched for "));
                let pattern = searches.next();
                out.text.push_str(if start { "Searched" } else { "searched" });
                if let Some(term) = pattern.filter(|s| !s.is_empty() && searches.filter(|q| q == s).count() + 1 == *n) {
                    out.text.push_str(" for ");
                    out.name(term);
                    if *n == 2 {
                        out.text.push_str(" twice");
                    } else if *n > 2 {
                        out.text.push_str(&format!(" {n} times"));
                    }
                } else if *n > 1 {
                    out.text.push_str(&format!(" {n} times"));
                }
            }
            "edited" if steps.len() == 1 => {
                out.text.push_str(if first.text.starts_with("Wrote ") { "Wrote " } else { "Edited " });
                out.name(file_label(first, cwd));
            }
            "rejected" | "interrupted" => out.text.push_str(&format!("{n} {key}")),
            _ if steps.len() == 1 => out.text.push_str(transcript::tool_label(first)),
            key => {
                let mut label = match key {
                    "ran" => format!("ran {n} command{}", if *n == 1 { "" } else { "s" }),
                    "listed" => format!("listed {n} folder{}", if *n == 1 { "" } else { "s" }),
                    "fetched" => format!("fetched {n} page{}", if *n == 1 { "" } else { "s" }),
                    _ if *n > 1 => format!("{key} ×{n}"),
                    _ => key.to_owned(),
                };
                if start && let Some(initial) = label.get_mut(..1) {
                    initial.make_ascii_uppercase();
                }
                out.text.push_str(&label);
            }
        }
    }
    out
}

impl ThreadView {
    fn open(&self, key: (u64, Detail)) -> bool {
        self.toggled.contains(&key) != matches!(key.1, Detail::Sub(_))
    }

    fn disclosure(&self, i: usize, key: (u64, Detail), cx: &Context<Self>) -> Stateful<Div> {
        let theme = cx.global::<Theme>();
        let (hover, focus) = (theme.hov, theme.tint_s);
        div()
            .id(format!("turn-{}-{:?}", key.0, key.1))
            .role(Role::Button)
            .aria_expanded(self.open(key))
            .focusable()
            .tab_index(0)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .focus_visible(move |s| s.bg(focus))
            .on_click(cx.listener(move |view, _, _, cx| {
                if !view.toggled.remove(&key) {
                    view.toggled.insert(key);
                }
                view.list.pause_following_tail();
                view.list.remeasure_items(i..i + 1);
                cx.notify();
            }))
    }

    /// A link that opens `file` in a tab. `at` is the turn and the link's place in it, so each link has its own id.
    fn file_link(&self, i: usize, at: (u64, usize), name: &str, file: &str, diff: bool, cx: &Context<Self>) -> Stateful<Div> {
        let path = crate::tabs::normalize(&self.cwd.join(file));
        let (id, action, tab) = if diff { ("edit-diff", "Open diff", Tab::Diff(path)) } else { ("edit-file", "Open file", Tab::File(path)) };
        let focus = cx.global::<Theme>().tint_s;
        div().id(format!("{id}-{i}-{}-{}-{name}", at.0, at.1)).debug_selector(|| id.into())
            .role(Role::Link).aria_label(format!("{action} {name}")).focusable().tab_stop(true)
            .cursor_pointer().hover(|s| s.underline()).focus_visible(move |s| s.bg(focus))
            .min_w_0().truncate()
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(tab.clone());
            }))
    }

    fn fold(&self, i: usize, theme: &Theme, cx: &Context<Self>) -> Div {
        let block = &self.doc.blocks[i];
        let turns = self.doc.entries[block.range.clone()].iter().map(|e| &e.turn).collect::<Vec<_>>();
        let t = turns[0];
        let open = self.open((t.n, Detail::Fold));
        let title = summary(&turns, &self.cwd);
        let failed = title.failed;
        let mut body = div().text_size(px(14.)).line_height(px(20.)).text_color(theme.t3).pb(px(14.)).child(
            self.disclosure(i, (t.n, Detail::Fold), cx)
                .aria_label(title.text.clone())
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(4.))
                .child(if block.kind == Kind::Edit && !t.file.is_empty() && let [range] = title.emphasis.as_slice() {
                    let name = &title.text[range.clone()];
                    div().flex().min_w_0().gap(px(4.))
                        .child(title.text[..range.start].trim_end().to_owned())
                        .child(self.file_link(i, (t.n, 0), name, &t.file, false, cx).child(name.to_owned())
                            .text_color(theme.t2).font_weight(FontWeight::MEDIUM))
                } else {
                    div().min_w_0().truncate().child(title.styled(theme))
                })
                .when(failed > 0, |d| {
                    d.child(div().flex_none().text_color(theme.fail).child(format!("· {failed} failed")))
                })
                .child(if open { "⌄" } else { "›" }),
        );
        if open {
            let mut detail = div().mt(px(8.)).pl(px(16.)).border_l_1().border_color(theme.line2);
            if block.kind == Kind::Thought {
                detail = detail.child(self.prose(&t.text, &[], theme));
            } else {
                for turn in turns {
                    let failed = matches!(turn.status.as_str(), "error" | "rejected" | "interrupted");
                    let label = if unconfirmed(turn) {
                        format!("Proposed change to {}", file_label(turn, &self.cwd))
                    } else if failed {
                        format!("{} · {}", transcript::tool_label(turn), turn.status)
                    } else if !turn.patch.is_empty() {
                        let (add, del) = diff_totals(turn);
                        format!("{} +{add} −{del}", file_label(turn, &self.cwd))
                    } else {
                        transcript::tool_label(turn).to_owned()
                    };
                    detail = detail
                        .child(div().py(px(2.)).text_color(if failed { theme.fail } else { theme.t2 }).child(label));
                    for (k, file) in turn.files.iter().enumerate() {
                        detail = detail.child(self.file_link(i, (turn.n, k + 1), file, file, false, cx).child(file.clone()));
                    }
                    if !turn.output.is_empty() {
                        detail = detail.child(
                            div().font_family(self.mono).text_size(px(13.)).pb(px(6.)).child(turn.output.clone()),
                        );
                    }
                }
            }
            body = body.child(detail);
        }
        body
    }
}

/// A numbered line. A diff line has a sign column; a plain file's line (`None`) does not.
pub(crate) fn code_row(number: Option<u64>, sign: Option<&str>, text: Div, theme: &Theme) -> Div {
    let (bg, fg) = match sign.unwrap_or_default() {
        "-" => (Some(theme.del), theme.delt),
        "+" => (Some(theme.add), theme.addt),
        _ => (None, theme.t3),
    };
    div()
        .px(px(12.))
        .flex()
        .min_h(px(20.))
        .when_some(bg, |d, color| d.bg(color))
        .child(
            div()
                .min_w(px(34.))
                .mr(px(14.))
                .text_right()
                .text_color(theme.t3)
                .child(number.map(|n| n.to_string()).unwrap_or_default()),
        )
        .when_some(sign, |d, sign| d.child(div().w(px(14.)).flex_none().text_color(fg).child(sign.to_string())))
        .child(text)
}

pub(crate) fn code(line: &str, lang: &str, theme: &Theme) -> StyledText {
    let line = line.replace('\t', "    ");
    let mut styles = Vec::new();
    let mut end = 0;
    let dark = theme.bg.l < 0.5;
    transcript::code(&line, lang, |s, token| {
        use transcript::Token;
        let start = end;
        end += s.len();
        let color = match token {
            Token::Keyword => rgb(if dark { 0xc678dd } else { 0xa626a4 }).into(),
            Token::String => rgb(if dark { 0x98c379 } else { 0x19702e }).into(),
            Token::Call => rgb(if dark { 0x61afef } else { 0x315ac2 }).into(),
            Token::Comment => theme.t3,
            _ => return,
        };
        styles.push((start..end, HighlightStyle { color: Some(color), ..Default::default() }));
    });
    StyledText::new(line).with_highlights(styles)
}

fn unconfirmed(t: &Turn) -> bool {
    kind(t) == Some(Kind::Edit) && !matches!(t.status.as_str(), "ok" | "error" | "rejected" | "interrupted")
}

fn diff_rows(t: &Turn) -> Vec<PatchLine<'_>> {
    if t.status != "ok" {
        return Vec::new();
    }
    if t.patch.is_empty() {
        return t.wrote.iter().map(|body| PatchLine::Line { number: None, sign: "+", body }).collect();
    }
    let mut rows = transcript::patch_lines(&t.patch);
    // Only a single-file card already names the file. Other markers can be beyond the preview.
    if !t.file.is_empty() && t.files.is_empty() {
        rows.retain(|r| !matches!(r, PatchLine::File(_)));
    }
    rows
}

fn diff_totals(t: &Turn) -> (u64, u64) {
    if let Some(totals) = &t.truncated_patch_totals {
        return **totals;
    }
    if !t.patch.is_empty() {
        return t.patch.lines().fold((0, 0), |(add, del), line| {
            (add + u64::from(line.starts_with('+')), del + u64::from(line.starts_with('-')))
        });
    }
    let counts = transcript::tool_counts(&[t]);
    if counts.add == 0 && counts.del == 0 { (t.wrote.len() as u64, 0) } else { (counts.add, counts.del) }
}

fn running(t: &Turn, after: &[Arc<Entry>]) -> bool {
    t.status == "running"
        || (t.kind == "tool"
            && t.status.is_empty()
            && after.iter().all(|e| matches!(e.turn.kind.as_str(), "tool" | "sub" | "thought")))
}

fn terminal_preview(output: &str, recorded: u64) -> (Vec<&str>, u64) {
    let lines = output.lines().count();
    (output.lines().skip(lines.saturating_sub(8)).collect(), recorded.max(lines as u64))
}

fn header(kind: Kind, title: &str, theme: &Theme) -> Div {
    let outline = div().border_1().rounded(px(2.)).border_color(theme.t3);
    let icon = if kind == Kind::Command {
        outline.w(px(12.)).h(px(10.)).text_size(px(8.)).line_height(px(7.)).text_center().child("›_")
    } else {
        outline
            .w(px(9.))
            .h(px(11.))
            .relative()
            .child(div().absolute().right_0().top_0().size(px(3.)).border_l_1().border_b_1().border_color(theme.t3))
    };
    div()
        .h(px(30.))
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .border_b(px(0.5))
        .border_color(theme.line)
        .text_size(px(12.))
        .text_color(theme.t2)
        .child(icon)
        .child(div().flex_1().min_w_0().truncate().child(title.to_owned()))
}

impl ThreadView {
    fn card(&self, head: impl IntoElement, body: Div, theme: &Theme) -> Div {
        div()
            .rounded(px(8.))
            .border(px(0.5))
            .border_color(theme.line2)
            .overflow_hidden()
            .bg(theme.code)
            .mb(px(14.))
            .child(head)
            .child(body.py(px(8.)).font_family(self.mono).text_size(px(13.)).line_height(px(20.)))
    }

    fn diff(&self, i: usize, t: &Turn, theme: &Theme, cx: &Context<Self>) -> Div {
        let rows = diff_rows(t);
        if rows.is_empty() {
            return div();
        }
        let file = file_label(t, &self.cwd);
        let (add, del) = diff_totals(t);
        let head = header(Kind::Edit, file, theme)
            .when(t.patch.is_empty(), |d| d.child("additions only"))
            .when(t.truncated_patch_totals.is_some(), |d| d.child("truncated"))
            .child(div().text_color(theme.addt).child(format!("+{add}")))
            .child(div().text_color(theme.delt).child(format!("−{del}")));
        let head = if t.file.is_empty() {
            head.into_any_element()
        } else {
            self.file_link(i, (t.n, 0), file, &t.file, true, cx).child(head).into_any_element()
        };
        let key = (t.n, Detail::Diff);
        let open = self.open(key);
        let mut body = div();
        let mut lang = file.rsplit('.').next().unwrap_or("");
        let mut wide = false;
        for (k, row) in rows.iter().take(if open { rows.len() } else { 24 }).enumerate() {
            let row = match row {
                PatchLine::File(path) => {
                    lang = path.rsplit('.').next().unwrap_or("");
                    div().px(px(12.)).text_color(theme.t2).child(self.file_link(i, (t.n, k + 1), path, path, true, cx).child(path.to_string()))
                }
                PatchLine::Gap => div().pl(px(38.)).text_color(theme.t3).child("⋮"),
                PatchLine::Line { number, sign, body } => {
                    let long = body.len() > 76 || body.contains('\t');
                    wide |= long;
                    let text = div().flex_1().min_w_0().when(long && !open, |d| d.truncate()).child(code(body, lang, theme));
                    code_row(*number, Some(sign), text, theme)
                }
            };
            body = body.child(row);
        }
        if rows.len() > 24 || wide {
            let label = if open {
                "Show less".into()
            } else if rows.len() > 24 {
                format!("… 24 of {} · Show all", rows.len())
            } else {
                "Show all".into()
            };
            body = body.child(self.disclosure(i, key, cx).px(px(12.)).text_color(theme.t3).child(label));
        }
        self.card(head, body, theme)
    }

    fn terminal(&self, i: usize, t: &Turn, theme: &Theme) -> Div {
        let (cmd, output) = match t.shell_command() {
            Some(cmd) => (cmd, t.output.as_str()),
            None => (t.text.as_str(), t.note.as_str()),
        };
        let first = cmd.trim_start().lines().next().unwrap_or("");
        let title = if !first.is_empty() {
            first
        } else if !t.name.is_empty() {
            &t.name
        } else {
            "Terminal"
        };
        let mut head = header(Kind::Command, title, theme);
        if matches!(t.status.as_str(), "error" | "interrupted" | "rejected") {
            head = head.child(div().text_color(theme.fail).child(t.status.clone()));
        } else if running(t, &self.doc.entries[self.doc.blocks[i].range.end..]) {
            head = head.child("running");
        }
        let (lines, total) = terminal_preview(output, t.lines);
        let shown = lines.len() as u64;
        let mut body = div().px(px(12.));
        let long = first.chars().nth(160).is_some();
        if !first.is_empty() {
            body = body.child(
                div().flex().child(div().text_color(theme.t3).flex_none().child("$ ")).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(long, |d| d.overflow_hidden().text_ellipsis().line_clamp(2))
                        .child(first.to_owned()),
                ),
            );
        } else if output.is_empty() {
            body = body.child(div().text_color(theme.t3).child("Command text unavailable"));
        }
        for line in lines {
            let mut text = div().min_h(px(20.));
            if line.ends_with("... ok") || line.starts_with("PASS ") {
                text = text.text_color(theme.addt);
            }
            body = body.child(text.child(line.replace('\t', "    ")));
        }
        if shown < total {
            body = body.child(div().text_color(theme.t3).child(format!("… {shown} of {total}")));
        }
        self.card(head, body, theme)
    }
}

pub(crate) fn rich(text: &str, theme: &Theme, mono: &'static str) -> StyledText {
    marked(text, &[], theme, mono)
}

/// A line of Markdown, with `marks` (ranges of its words as shown) highlighted.
pub(crate) fn marked(text: &str, marks: &[Range<usize>], theme: &Theme, mono: &'static str) -> StyledText {
    let mut words = String::new();
    let mut styles = Vec::new();
    let mut fonts = Vec::new();
    transcript::inline(text, |part, kind, bold| {
        use transcript::Inline;
        if part.is_empty() {
            return;
        }
        let range = words.len()..words.len() + part.len();
        words.push_str(part);
        if kind == Inline::Code {
            fonts.push((range.clone(), mono.into()));
        }
        if bold || kind != Inline::Text {
            styles.push((
                range,
                HighlightStyle {
                    font_weight: bold.then_some(FontWeight::SEMIBOLD),
                    background_color: (kind == Inline::Code).then_some(theme.code),
                    color: (kind == Inline::Link).then_some(theme.tint_t),
                    ..Default::default()
                },
            ));
        }
    });
    let mark = HighlightStyle {
        background_color: Some(theme.tint_s),
        underline: Some(gpui::UnderlineStyle { thickness: px(1.), color: Some(theme.tint), wavy: false }),
        ..Default::default()
    };
    let marks = marks.iter().map(|range| (range.clone(), mark));
    let styles: Vec<_> = gpui::combine_highlights(styles, marks).collect();
    StyledText::new(words).with_highlights(styles).with_font_family_overrides(fonts)
}

fn picture(path: PathBuf, theme: &Theme) -> Div {
    let label = path.display().to_string();
    div().w_full().py(px(4.)).text_color(theme.t3).text_size(px(13.)).child(
        img(path)
            .w_full()
            .h(px(260.))
            .object_fit(ObjectFit::Contain)
            .with_fallback(move || div().child(format!("Image unavailable · {label}")).into_any()),
    )
}

fn chosen(t: &Turn, option: &str) -> bool {
    if t.answer.is_empty() || t.options.contains(&t.answer) {
        return !t.answer.is_empty() && t.answer == option;
    }
    let mut parts = t.answer.split(',').map(str::trim);
    t.answer.contains(',')
        && parts.clone().all(|part| t.options.iter().any(|label| label == part))
        && parts.any(|part| part == option)
}

/// How long ago, as the frames write it ("6 min", "2h"); nothing under a minute.
pub(crate) fn elapsed(at: Option<i64>) -> Option<String> {
    match readers::cli::ago(at?).as_str() {
        "now" => None,
        a if a.ends_with('m') => Some(format!("{} min", a.trim_end_matches('m'))),
        a => Some(a.to_owned()),
    }
}

fn marker(t: &Turn) -> String {
    match t.kind.as_str() {
        "commit" => format!("Committed {} {}", t.hash, if t.subject.is_empty() { &t.text } else { &t.subject }),
        "compacted" => {
            if let Some(u) = &t.usage {
                format!("Compacted · {} → {} tokens", t.text, u.input)
            } else {
                "Compacted".into()
            }
        }
        "switch" => format!("{} → {}", t.from, t.to),
        "answer" => format!("Answered · {}", t.text),
        "asked" => "Stopped".into(),
        _ => t.text.clone(),
    }
}

impl ThreadView {
    pub(crate) fn set_children(&mut self, subs: &[crate::Thread], marks: &crate::sidebar::Marks, cx: &mut Context<Self>) {
        let children = subs
            .iter()
            .filter(|s| !s.head.pane.is_empty())
            .map(|s| {
                let machine = s.remote.as_ref().map_or(mallee::places::this_host(), |r| &r.machine);
                (s.head.pane.clone(), Child { name: marks.name(s).into(), agent: s.head.agent.clone(), machine: machine.into() })
            })
            .collect();
        if self.children != children {
            self.children = children;
            cx.notify();
        }
    }

    /// A sub's work name, else its live pane's, else its agent: never a pane id.
    fn sub_name<'a>(&'a self, entry: &Entry, sub: &'a SubLine) -> (&'a str, Option<&'a Child>) {
        let agent = sub.agent.split_once('@').map_or(sub.agent.as_str(), |(a, _)| a);
        let child = if entry.turn.kind == "asked" {
            self.children.get(&mallee::mux::pane_of(&sub.name))
        } else {
            None
        };
        let name = crate::catalog::work_name(&sub.name)
            .or_else(|| child.filter(|c| c.agent == agent).map(|c| c.name.as_str()))
            .unwrap_or(agent);
        (name, child)
    }

    fn subs(&self, i: usize, theme: &Theme, cx: &Context<Self>) -> Div {
        let block = &self.doc.blocks[i];
        let entries = &self.doc.entries[block.range.clone()];
        let mut rows = div().mb(px(16.)).text_size(px(14.));
        let mut details = div();
        for entry in entries {
            for (j, sub) in entry.subs.iter().enumerate() {
                let key = (entry.turn.n, Detail::Sub(j));
                let agent = sub.agent.split_once('@').map_or(sub.agent.as_str(), |(a, _)| a);
                let (name, child) = self.sub_name(entry, sub);
                let (mark, color, label) = match &sub.state {
                    SubState::Working(steps) => ("●", theme.tint, progress(*steps)),
                    SubState::Replied(_) => ("✓", theme.t3, "replied".into()),
                    SubState::Asks(_) => ("◆", theme.wait, "asks".into()),
                    SubState::Failed(_) => ("✕", theme.fail, "ended".into()),
                    SubState::Stopped => ("○", theme.t3, "stopped".into()),
                    SubState::Done => ("✓", theme.t3, "done".into()),
                };
                let mut task = div().flex_1().min_w_0().truncate().text_color(theme.t2);
                if !sub.task.is_empty() {
                    task = task.child(format!("— {}", sub.task));
                }
                if let SubState::Failed(why) = &sub.state && !why.is_empty() {
                    task = task.child(format!(" — {why}"));
                }
                let mut line = div()
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .whitespace_nowrap()
                    .child(agent_icon(agent, 18., theme))
                    .child(div().max_w(px(150.)).truncate().child(name.to_owned()))
                    .child(div().text_color(theme.t3).min_w_0().truncate().child(sub.byline(child)))
                    .child(task);
                let glyph = div().w(px(12.)).text_center().text_color(color).text_size(px(11.));
                let mut status = div().flex().flex_none().items_center().gap(px(5.)).text_size(px(13.));
                if matches!(sub.state, SubState::Working(_)) && !cx.reduce_motion() {
                    const SPIN: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
                    status = status.child(glyph.text_size(px(15.)).with_animation(
                        format!("spin-{}-{j}", entry.turn.n),
                        Animation::new(Duration::from_millis(900)).repeat_synced().with_steps(SPIN.len()),
                        |d, phase| d.child(SPIN[(phase * SPIN.len() as f32) as usize % SPIN.len()]),
                    ));
                } else {
                    status = status.child(glyph.child(mark));
                }
                if matches!(sub.state, SubState::Replied(_) | SubState::Asks(_)) {
                    line = line.child(
                        self.disclosure(i, key, cx)
                            .aria_label(format!("{name} {label}"))
                            .flex_none()
                            .child(status.text_color(theme.tint_t).child(label)),
                    );
                } else {
                    if matches!(sub.state, SubState::Failed(_)) {
                        line = line.child(div().text_size(px(13.)).text_color(theme.tint_t).child("Retry on…"));
                    }
                    line = line.child(status.text_color(theme.t3).child(label));
                }
                rows = rows.child(line);
                if !self.open(key) {
                    continue;
                }
                match &sub.state {
                    SubState::Asks(questions) => {
                        for q in questions.iter().filter(|q| !self.compose.shows_question(Some(&sub.name), &q.text)) {
                            // The sub line says it still asks; the parent's state says nothing about it.
                            details = details.child(self.question(q, name, Some(true), theme));
                        }
                    }
                    SubState::Replied(words) if !words.is_empty() => {
                        let key = (entry.turn.n, Detail::Reply(j));
                        let open = self.open(key);
                        let age = readers::seconds(&sub.at).map(readers::cli::ago).map_or(String::new(), |age| {
                            if age == "now" { " · just now".into() } else { format!(" · {age} ago") }
                        });
                        let same_role = entries
                            .iter()
                            .flat_map(|e| e.subs.iter().map(move |s| (e, s)))
                            .filter(|(e, s)| self.sub_name(e, s).0 == name)
                            .nth(1)
                            .is_some();
                        let title = if same_role && !sub.task.is_empty() {
                            format!("✓  {name} replied · {}{age}", sub.task)
                        } else {
                            format!("✓  {name} replied{age}")
                        };
                        let long = words.lines().nth(3).is_some() || words.chars().nth(180).is_some();
                        let content = if long && !open {
                            let sample = words.split_whitespace().take(120).collect::<Vec<_>>().join(" ");
                            div()
                                .overflow_hidden()
                                .text_ellipsis()
                                .line_clamp(3)
                                .max_h(px(66.))
                                .child(rich(&sample, theme, self.mono))
                        } else {
                            self.prose(words, &[], theme)
                        };
                        let mut quote = div()
                            .border_l_2()
                            .border_color(theme.line2)
                            .pl(px(16.))
                            .py(px(2.))
                            .mb(px(16.))
                            .text_size(px(15.))
                            .line_height(px(22.))
                            .child(div().mb(px(4.)).text_size(px(13.)).text_color(theme.t3).truncate().child(title))
                            .child(content);
                        if long {
                            quote = quote.child(
                                self.disclosure(i, key, cx)
                                    .text_color(theme.t3)
                                    .mt(px(4.))
                                    .text_size(px(13.))
                                    .child(if open { "Show less" } else { "Show all" }),
                            );
                        }
                        details = details.child(quote);
                    }
                    _ => {}
                }
            }
        }
        div().child(rows).child(details)
    }

    /// When the live question or turn began: the transcript's time, else when this view first saw it.
    pub(crate) fn live_since(&self) -> Option<i64> {
        let c = &self.compose;
        let recorded = self.doc.entries.iter().rev().find(|e| {
            if c.asking() {
                e.turn.kind == "question" && e.turn.answer.is_empty() && c.shows_question(None, &e.turn.text)
            } else {
                e.turn.kind == "asked"
            }
        });
        recorded.and_then(|e| readers::seconds(&e.turn.at)).or(c.since)
    }

    pub(crate) fn question_heading(
        &self,
        text: impl IntoElement,
        label: String,
        mark: &'static str,
        color: gpui::Hsla,
        status: &str,
        theme: &Theme,
    ) -> Div {
        div()
            .mt(px(6.))
            .mb(px(16.))
            .border_t(px(0.5))
            .border_color(theme.line)
            .pt(px(14.))
            .pb(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .mb(px(6.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(color)
                    .child(mark)
                    .child(label)
                    .child(div().text_color(theme.t3).child(format!("· {status}"))),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .mb(px(10.))
                    .child(text),
            )
    }

    /// `waiting`: None once later turns follow the question, else whether its owner still waits on it.
    fn question(&self, t: &Turn, agent: &str, waiting: Option<bool>, theme: &Theme) -> Div {
        let answered = !t.answer.is_empty();
        let pending = waiting.is_some();
        let waiting = waiting == Some(true);
        let (mark, color, status) = if answered {
            ("✓", theme.tint_t, "answered".to_owned())
        } else if waiting {
            ("◆", theme.wait, elapsed(readers::seconds(&t.at)).map_or("waiting".into(), |a| format!("waiting {a}")))
        } else if pending {
            let offline = self.compose.pane.is_none() || self.compose.state == mallee::sub::State::Failed;
            ("○", theme.t3, if offline { "agent offline" } else { "no longer asking" }.to_owned())
        } else {
            ("○", theme.t3, "no answer recorded".to_owned())
        };
        let verb = if !answered && waiting { "asks" } else { "asked" };
        let mut body = self.question_heading(rich(&t.text, theme, self.mono), format!("{agent} {verb}"), mark, color, &status, theme);
        let mut matched = false;
        for (i, option) in t.options.iter().enumerate() {
            let selected = chosen(t, option);
            matched |= selected;
            body = body.child(
                div()
                    .min_h(px(38.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .text_size(px(15.))
                    .when(selected, |d| d.bg(theme.tint_s).border_1().border_color(theme.tint))
                    .child(
                        div()
                            .min_w(px(10.))
                            .text_color(if selected { theme.tint_t } else { theme.t3 })
                            .text_size(px(12.))
                            .child((i + 1).to_string()),
                    )
                    .child(div().flex_1().min_w_0().child(rich(option, theme, self.mono)))
                    .when(selected, |d| d.child(div().text_color(theme.tint_t).child("✓"))),
            );
        }
        if answered && !matched {
            body = body.child(div().pt(px(8.)).text_color(theme.tint_t).child(format!("✓  {}", t.answer)));
        }
        body
    }

    pub(crate) fn prose(&self, text: &str, images: &[(usize, PathBuf)], theme: &Theme) -> Div {
        let mut body = div().w_full();
        let mut fence = String::new();
        let mut lang = "";
        let mut images = images.iter().peekable();
        for (i, line) in text.lines().enumerate() {
            if let Some((_, path)) = images.next_if(|(index, _)| *index == i) {
                body = body.child(picture(path.clone(), theme));
                continue;
            }
            if let Some(info) = transcript::fence_info(line, &mut fence) {
                lang = info;
                continue;
            }
            if !fence.is_empty() {
                body = body.child(
                    div()
                        .font_family(self.mono)
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .bg(theme.code)
                        .px(px(12.))
                        .min_h(px(20.))
                        .child(code(line, lang, theme)),
                );
                continue;
            }
            let t = line.trim_start();
            let row = if t.is_empty() {
                div().h(px(12.))
            } else if let Some(heading) =
                t.strip_prefix("### ").or_else(|| t.strip_prefix("## ")).or_else(|| t.strip_prefix("# "))
            {
                div().font_weight(FontWeight::SEMIBOLD).child(rich(heading, theme, self.mono))
            } else if let Some((mark, item)) = ["- ", "* ", "• "]
                .iter()
                .find_map(|m| t.strip_prefix(m).map(|item| ("•", item)))
                .or_else(|| transcript::numbered(t))
            {
                div()
                    .flex()
                    .pl(px(((line.len() - t.len()).min(16) * 7) as f32))
                    .gap(px(8.))
                    .child(div().min_w(px(14.)).text_color(theme.t3).child(mark.to_owned()))
                    .child(div().flex_1().min_w_0().child(rich(item, theme, self.mono)))
            } else if let Some(quoted) = t.strip_prefix("> ") {
                div().border_l_2().border_color(theme.line2).pl(px(16.)).child(rich(quoted, theme, self.mono))
            } else {
                div().child(rich(line, theme, self.mono))
            };
            body = body.child(row);
        }
        body
    }

    pub(crate) fn person(&self) -> Div {
        div().relative().mt(px(6.)).child(
            div()
                .absolute()
                .left(px(-40.))
                .top_0()
                .size(px(22.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(0x5e6ad2))
                .text_color(rgb(0xffffff))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(10.))
                .line_height(px(12.))
                .child(self.initial.clone()),
        )
    }

    fn row(&self, i: usize, theme: &Theme, cx: &Context<Self>) -> Div {
        let content = if i == self.doc.blocks.len() { self.footer(theme, cx) } else { self.block(i, theme, cx) };
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(px(52.))
            .child(div().w_full().max_w(px(720.)).min_w_0().child(content))
    }

    fn block(&self, i: usize, theme: &Theme, cx: &Context<Self>) -> Div {
        let block = &self.doc.blocks[i];
        let entry = &self.doc.entries[block.range.start];
        let t = &entry.turn;
        match block.kind {
            Kind::Person => self.person().pb(px(24.)).child(self.plan_person_body(&t.text, &entry.images, theme)),
            Kind::Prose => self.prose(&t.text, &entry.images, theme).pb(px(16.)),
            Kind::Tools | Kind::Thought => self.fold(i, theme, cx),
            Kind::Edit => self
                .fold(i, theme, cx)
                .pb_0()
                .child(div().pt(px(14.)).text_color(theme.t1).child(self.diff(i, t, theme, cx))),
            Kind::Command => self.terminal(i, t, theme),
            Kind::Subs => self.subs(i, theme, cx),
            Kind::Question => {
                let pending = self.doc.entries[block.range.end..]
                    .iter()
                    .all(|e| matches!(e.turn.kind.as_str(), "question" | "answer" | "took"));
                if pending && t.answer.is_empty() && self.compose.shows_question(None, &t.text) {
                    div()
                } else {
                    let c = &self.compose;
                    let waiting = c.state == mallee::sub::State::Waiting && !c.asking();
                    self.question(t, entry.agent, pending.then_some(waiting), theme)
                }
            }
            Kind::Image => picture(self.cwd.join(&t.text), theme).mb(px(14.)),
            Kind::Marker => {
                div().pb(px(14.)).text_size(px(14.)).line_height(px(20.)).text_color(theme.t3).child(marker(t))
            }
        }
    }
}

impl Render for ThreadView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.front.is_none() {
            self.front = Some(cx.observe_window_activation(window, |v, window, cx| v.compose.stage.sight.window(window, cx)));
        }
        let theme = cx.global::<Theme>().clone();
        let page = div()
            .size_full()
            .bg(theme.bg)
            .font_family(".SystemUIFont")
            .text_color(theme.t1)
            .text_size(prose(16., cx))
            .line_height(prose(23., cx));
        if !self.loaded {
            return page.flex().justify_center().pt(px(36.)).text_color(theme.t3).child("Reading thread…");
        }
        let theme_ref = cx.global::<Theme>();
        let (chip, notice) = (self.plan_reopen_chip(theme_ref, cx), self.floating_notice(theme_ref));
        // Over a question they would hide what is to be read: there they have a row of their own.
        let (row, over) = if self.compose.asking() && (chip.is_some() || notice.is_some()) {
            let placed = [chip, notice].into_iter().flatten().map(|d| d.relative().top_0().right_0());
            (Some(div().flex().flex_none().justify_end().gap(px(12.)).px(px(16.)).pt(px(14.)).children(placed)), [None, None])
        } else {
            (None, [chip, notice])
        };
        let doc_pane = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .children(row)
            .child(
                list(self.list.clone(), cx.processor(move |this, i, _, cx| this.row(i, &theme, cx).into_any()))
                    .size_full()
                    .min_h_0()
                    .pt(px(30.))
                    .pb(px(23.)),
            )
            .children(over.into_iter().flatten());
        let plan_pane = self.plan.shown().map(|p| self.plan_panel(p, theme_ref, cx));
        self.bind_input(page.flex().min_w_0(), window, cx)
            .child(doc_pane)
            .children(plan_pane)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(n: u64, kind: &str, text: &str) -> Turn {
        Turn { n, kind: kind.into(), text: text.into(), ..Default::default() }
    }

    #[test]
    fn a_result_above_and_a_new_turn_below_keep_the_reader_in_place() {
        let list = ListState::new(1, ListAlignment::Top, px(240.));
        list.set_follow_mode(FollowMode::Tail);
        let mut doc = Document::default();
        let mut entries =
            vec![turn(1, "tool", "Ran cargo test"), turn(2, "said", "Next"), turn(3, "said", "Reading here")]
                .into_iter()
                .map(|t| Arc::new(Entry::new(t, "claude", "")))
                .collect::<Vec<_>>();
        doc.replace(Document { blocks: blocks(&entries), entries: entries.clone(), keep_through: None }, &list);
        assert!(list.is_following_tail());
        list.scroll_to(gpui::ListOffset { item_ix: 2, offset_in_item: px(12.) });
        Arc::make_mut(&mut entries[0]).turn.status = "ok".into();
        entries.push(Arc::new(Entry::new(turn(4, "said", "Passed."), "claude", "")));
        doc.replace(Document { blocks: blocks(&entries), entries, keep_through: None }, &list);
        assert_eq!(list.logical_scroll_top().item_ix, 2);
        assert_eq!(list.logical_scroll_top().offset_in_item, px(12.));
        assert!(!list.is_following_tail());
    }

    #[test]
    fn truncation_replaces_the_document_and_drops_old_folds() {
        let file = std::env::temp_dir().join(format!("mallee-doc-reset-{}.jsonl", std::process::id()));
        let line = r#"{"type":"user","message":{"content":"hello"}}"#;
        std::fs::write(&file, format!("{line}\n{line}\n{line}\n")).unwrap();
        let conv = Conversation { agent: "claude", file: file.clone(), ..Default::default() };
        let mut cx = gpui::TestAppContext::single();
        cx.set_global(Theme::dark());
        let (view, cx) = cx.add_window_view(|_, cx| ThreadView::new(conv, cx));
        cx.run_until_parked();
        view.update(cx, |v, _| {
            assert_eq!(v.doc.entries.len(), 3);
            v.toggled.insert((1, Detail::Fold));
        });
        std::fs::write(&file, format!("{line}\n")).unwrap();
        cx.executor().advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            assert_eq!(v.doc.entries.len(), 1);
            assert!(v.toggled.is_empty());
        });
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_withdrawn_pi_reply_needs_no_replacement_turn() {
        let file = std::env::temp_dir().join(format!("mallee-doc-pi-{}.jsonl", std::process::id()));
        let live = file.with_extension("jsonl.live");
        let ask = r#"{"type":"message","message":{"role":"user","content":"hello"}}"#;
        let reply = r#"{"type":"message","message":{"role":"assistant","content":"writing"}}"#;
        std::fs::write(&file, format!("{ask}\n")).unwrap();
        std::fs::write(&live, format!("{{\"size\":{}}}\n{reply}\n", ask.len() + 1)).unwrap();
        let mut feed = Feed::new(Conversation { agent: "pi", file: file.clone(), ..Default::default() }, PAGE);
        assert_eq!(feed.poll(false, || true).unwrap().entries.len(), 2);
        std::fs::remove_file(live).unwrap();
        let doc = feed.poll(false, || true).unwrap();
        assert_eq!(doc.entries.len(), 1);
        assert_eq!(doc.entries[0].turn.text, "hello");
        assert!(feed.poll(false, || true).is_none());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn relative_images_use_the_conversations_checkout() {
        let root = std::env::temp_dir().join(format!("mallee-doc-images-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let image = root.join("preview.png");
        std::fs::write(&image, []).unwrap();
        let t = turn(1, "said", "![Result](preview.png)\n```\npreview.png\n```");
        let entry = Entry::new(t.clone(), "claude", root.to_str().unwrap());
        assert_eq!(entry.images, [(0, image)]);
        let other = root.join("other");
        assert!(Entry::new(t, "claude", other.to_str().unwrap()).images.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tools_fold_until_an_edit_command_or_message() {
        let turns = [
            turn(1, "asked", "Check the save."),
            turn(2, "tool", "Read a.rs"),
            turn(3, "did", "Searched for save_note"),
            turn(4, "tool", "Edited a.rs +1 −1"),
            turn(5, "tool", "Ran cargo test"),
            turn(6, "thought", "Check the result"),
            turn(7, "said", "Passed."),
            turn(8, "took", "12000"),
        ]
        .map(|t| Arc::new(Entry::new(t, "claude", "")));
        let rows = blocks(&turns);
        assert_eq!(rows[1].range, 1..3);
        assert_eq!(
            rows.iter().map(|b| b.kind).collect::<Vec<_>>(),
            [Kind::Person, Kind::Tools, Kind::Edit, Kind::Command, Kind::Thought, Kind::Prose]
        );
    }

    #[test]
    fn terminal_previews_keep_the_end_and_the_recorded_total() {
        let (lines, total) = terminal_preview("0\n1\n2\n3\n4\n5\n6\n7\n8\n9\n", 0);
        assert_eq!(lines, ["2", "3", "4", "5", "6", "7", "8", "9"]);
        assert_eq!(total, 10);
        assert_eq!(terminal_preview("last", 32), (vec!["last"], 32));
        assert_eq!(terminal_preview("", 0), (vec![], 0));
    }

    #[test]
    fn concurrent_commands_stay_live_until_a_result_or_the_next_reply() {
        let mut first = turn(1, "tool", "Ran cargo test");
        let second = Arc::new(Entry::new(turn(2, "tool", "Ran cargo clippy"), "claude", ""));
        assert!(running(&first, std::slice::from_ref(&second)));
        assert!(!running(&first, &[second, Arc::new(Entry::new(turn(3, "said", "Done."), "claude", ""))]));
        first.status = "ok".into();
        assert!(!running(&first, &[]));
    }

    #[test]
    fn folds_distinguish_repeated_searches_and_emphasize_names() {
        let read = turn(1, "tool", "Read a.rs");
        let q = turn(2, "tool", "Searched for save_note");
        let cwd = Path::new("/project");
        let s = summary(&[&read, &read, &read, &read, &q, &q], cwd);
        assert_eq!(s.text, "Read 4 files, searched for save_note twice");
        assert_eq!(&s.text[s.emphasis[0].clone()], "save_note");
        let b = Turn { file: "/project/src/b.rs".into(), ..turn(3, "tool", "Read b.rs") };
        assert_eq!(summary(&[&read, &b], cwd).text, "Read a.rs and src/b.rs");
        assert_eq!(summary(&[&q, &turn(3, "tool", "Searched for other")], cwd).text, "Searched 2 times");
    }

    #[test]
    fn fold_names_match_counted_steps_and_exec_is_a_command() {
        let cwd = Path::new("/project");
        let secret = Turn { status: "rejected".into(), ..turn(1, "tool", "Read secret.rs") };
        let public = turn(2, "tool", "Read public.rs");
        let stopped = Turn { status: "interrupted".into(), ..turn(3, "tool", "Searched for old") };
        let search = turn(4, "tool", "Searched for new");
        assert_eq!(summary(&[&secret, &public], cwd).text, "1 rejected, read public.rs");
        assert_eq!(summary(&[&stopped, &search], cwd).text, "1 interrupted, searched for new");
        let exec = Turn { name: "exec".into(), ..turn(5, "tool", "Used exec") };
        assert_eq!(summary(&[&exec; 8], cwd).text, "Ran 8 commands");
        assert_eq!(summary(&[&exec], cwd).text, "Ran a command");
        assert_eq!(summary(&[&public, &exec], cwd).text, "Read public.rs, ran 1 command");
    }

    #[test]
    fn edits_show_hunk_offsets_and_only_recorded_changes() {
        use PatchLine::{File, Gap, Line};
        let mut edit = Turn {
            patch: "@@ -12,2 +12,3 @@\n-old\n+new\n+next\n rest\n@@ -33 +34 @@\n-last\n+end".into(),
            wrote: vec!["new".into()],
            ..turn(7, "tool", "Edited src/lib.rs +1 −1")
        };
        assert!(diff_rows(&edit).is_empty());
        assert_eq!(summary(&[&edit], Path::new("/repo")).text, "Unconfirmed edit · src/lib.rs");
        edit.status = "ok".into();
        assert_eq!(diff_totals(&edit), (3, 2));
        edit.truncated_patch_totals = Some(Box::new((501, 442)));
        assert_eq!(diff_totals(&edit), (501, 442));
        edit.truncated_patch_totals = None;
        let rows = diff_rows(&edit);
        assert_eq!(rows[0], Line { number: Some(12), sign: "-", body: "old" });
        assert_eq!(rows[3], Line { number: Some(14), sign: " ", body: "rest" });
        assert_eq!(rows[4], Gap);
        assert_eq!(rows[5], Line { number: Some(33), sign: "-", body: "last" });
        assert_eq!(rows[6], Line { number: Some(34), sign: "+", body: "end" });
        edit.patch = "*** a.rs\n@@\n+fn a() {}\n*** b.rs\n@@\n-b".into();
        assert_eq!(
            diff_rows(&edit),
            [
                File("a.rs"),
                Line { number: None, sign: "+", body: "fn a() {}" },
                File("b.rs"),
                Line { number: None, sign: "-", body: "b" }
            ]
        );
        edit.patch.clear();
        assert_eq!(diff_totals(&edit), (1, 1));
        assert_eq!(diff_rows(&edit), [Line { number: None, sign: "+", body: "new" }]);
        edit.status = "rejected".into();
        assert!(diff_rows(&edit).is_empty());
    }

    #[test]
    fn a_clipped_multifile_diff_keeps_its_only_visible_filename() {
        let mut edit = Turn {
            status: "ok".into(),
            files: vec!["a.rs".into(), "b.rs".into()],
            patch: "*** a.rs\n@@\n+first".into(),
            truncated_patch_totals: Some(Box::new((425, 0))),
            ..turn(1, "tool", "Edited 2 files +425 −0")
        };
        assert_eq!(diff_rows(&edit)[0], PatchLine::File("a.rs"));
        edit.file = "a.rs".into();
        edit.files.clear();
        assert_eq!(diff_rows(&edit).len(), 1);
        assert!(matches!(diff_rows(&edit)[0], PatchLine::Line { .. }));
    }

    #[test]
    fn answers_belong_to_their_question_and_can_be_multiple_or_free_text() {
        let mut q = Turn { options: vec!["Edit".into(), "Review".into()], ..turn(1, "question", "Next?") };
        assert!(!chosen(&q, "Edit"));
        q.answer = "Edit, Review".into();
        assert!(chosen(&q, "Edit") && chosen(&q, "Review"));
        q.answer = "Edit, but wait".into();
        assert!(!q.options.iter().any(|o| chosen(&q, o)));
        q.answer = "Edit, Review".into();
        q.options.push("Edit, Review".into());
        assert!(chosen(&q, "Edit, Review") && !chosen(&q, "Edit"));
        q.answer = "Wait".into();
        assert!(!q.options.iter().any(|o| chosen(&q, o)));
        let mut reply = turn(2, "answer", "Wait");
        assert_eq!(kind(&reply), Some(Kind::Marker));
        reply.question = 1;
        assert_eq!(kind(&reply), None);
    }

    #[test]
    fn a_quiet_child_can_reply_without_another_parent_write() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("mallee-doc-sub-{}", std::process::id()));
        let file = root.join("parent.jsonl");
        let dir = root.join("parent/subagents");
        std::fs::create_dir_all(&dir).unwrap();
        let call = r#"{"type":"tool_use","id":"quiet-child","name":"Agent","input":{"description":"Check"}}"#;
        let message = |part: &str| format!("{{\"type\":\"assistant\",\"message\":{{\"content\":[{part}]}}}}\n");
        std::fs::write(&file, message(call)).unwrap();
        std::fs::write(dir.join("agent.meta.json"), r#"{"toolUseId":"quiet-child"}"#).unwrap();
        let mut feed = Feed::new(Conversation { agent: "claude", file, ..Default::default() }, PAGE);
        let state = |feed: &mut Feed| feed.poll(false, || true).unwrap().entries[0].subs[0].state.clone();
        assert_eq!(state(&mut feed), SubState::Done);
        assert!(feed.poll(false, || true).is_none());
        let mut child = std::fs::File::create(dir.join("agent.jsonl")).unwrap();
        let read = r#"{"type":"tool_use","id":"r","name":"Read","input":{"file_path":"a.rs"}}"#;
        child.write_all(message(read).as_bytes()).unwrap();
        assert_eq!(state(&mut feed), SubState::Working(1));
        child.set_modified(std::time::SystemTime::now() - Duration::from_secs(121)).unwrap();
        assert_eq!(state(&mut feed), SubState::Done);
        let reply = r#"{"type":"tool_use","name":"SubagentHandback","input":{"message":"Passed."}}"#;
        child.write_all(message(reply).as_bytes()).unwrap();
        assert_eq!(state(&mut feed), SubState::Replied("Passed.".into()));
        assert!(feed.poll(false, || true).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn children_keep_their_work_and_own_reply() {
        let mut t = Turn {
            from: "agent".into(),
            to: "relay_tests".into(),
            note: "codex:child".into(),
            output: "spawned".into(),
            ..turn(1, "sub", "relay tests")
        };
        let mut own = vec![turn(1, "tool", "Ran cargo test")];
        let row = sub_line(&t, "codex", &own, true);
        assert_eq!(row.name, "relay-tests");
        assert_eq!(row.task, "relay tests");
        assert_eq!(row.state, SubState::Working(1));
        own.push(Turn { options: vec!["All".into(), "Unit".into()], ..turn(2, "question", "Which suite?") });
        own.push(Turn { options: vec!["CI".into(), "Local".into()], ..turn(3, "question", "Where?") });
        assert_eq!(sub_line(&t, "codex", &own, true).state, SubState::Asks(own[1..].to_vec()));
        own[2].answer = "Local".into();
        assert_eq!(sub_line(&t, "codex", &own, true).state, SubState::Asks(vec![own[1].clone()]));
        own.push(turn(4, "said", "Passed."));
        assert_eq!(sub_line(&t, "codex", &own, true).state, SubState::Working(1));
        assert_eq!(sub_line(&t, "codex", &own, false).state, SubState::Replied("Passed.".into()));
        t.status = "interrupted".into();
        assert_eq!(sub_line(&t, "codex", &own, false).state, SubState::Stopped);
        t.status = "error".into();
        assert!(matches!(sub_line(&t, "codex", &own, false).state, SubState::Failed(_)));
    }

    #[test]
    fn later_child_news_replaces_only_that_helpers_question() {
        let news = |n, body| {
            let text = format!("[mallee] what your subs came to, while you were at rest:\n\n{body}");
            Arc::new(Entry::new(turn(n, "asked", &text), "claude", ""))
        };
        let entries = [
            news(1, "s23 codex asks:\nWhat?\n  1 All\ns24 agy asks:\nWhat else?"),
            news(2, "s23 codex: the person answered its question in its chat; it goes on"),
            news(3, "s23 codex replied:\nDone."),
        ];
        let answered = current_entries(entries[..2].iter());
        assert_eq!(answered[0].subs.len(), 1);
        assert_eq!(answered[0].subs[0].name, "s24");
        assert_eq!(answered[1].subs[0].state, SubState::Working(0));
        assert_eq!(progress(0), "working");
        assert_eq!(progress(1), "1 step");
        assert_eq!(progress(3), "3 steps");
        let replied = current_entries(entries.iter());
        assert_eq!(replied.len(), 2);
        let sub = &replied[1].subs[0];
        assert_eq!(sub.state, SubState::Replied("Done.".into()));
        let child = Child { name: "relay-tests".into(), agent: "codex".into(), machine: "box".into() };
        assert_eq!(sub.byline(None), "codex");
        assert_eq!(sub.byline(Some(&child)), "codex on box");
        assert_eq!(replied[0].subs[0].byline(Some(&child)), "agy");
    }

    #[test]
    fn several_helpers_form_one_block_with_individual_outcomes() {
        let t = turn(
            1,
            "asked",
            "[mallee] what your subs came to, while you were at rest:\n\ns312 grok replied:\nNo bugs.\n\ns313 agy asks:\nWhich suite?\n  1 Unit\n  2 All\nanswer it (about its task): mallee sub answer s313\n\ns314 codex ended: lost connection",
        );
        let entries = [t, turn(2, "sub", "Read docs")].map(|t| Arc::new(Entry::new(t, "claude", "")));
        let rows = blocks(&entries);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, Kind::Subs);
        assert_eq!(rows[0].range, 0..2);
        let news = &entries[0].subs;
        assert_eq!(news[0].state, SubState::Replied("No bugs.".into()));
        assert!(matches!(&news[1].state,SubState::Asks(q) if q[0].text=="Which suite?" && q[0].options==["Unit","All"]));
        assert_eq!(news[2].state, SubState::Failed("lost connection".into()));
    }
}
