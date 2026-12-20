//! A conversation is one document. Only the visible blocks are laid out.
use crate::theme::Theme;
use gpui::{
    Context, Div, FollowMode, FontWeight, HighlightStyle, ListAlignment, ListState, ObjectFit, Role, SharedString,
    Stateful, StyledImage, StyledText, Task, Window, div, font, img, list, prelude::*, px, rgb,
};
use mallee::{
    handoff,
    readers::{self, Conversation, Follower, Turn},
    transcript::{self, PatchLine},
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

struct Entry {
    turn: Turn,
    images: Vec<(usize, PathBuf)>,
}

impl Entry {
    fn new(mut turn: Turn) -> Self {
        let mut images = Vec::new();
        if turn.kind == "asked" && handoff::is_handoff(&turn.text) {
            turn.text = turn.text.split_once(handoff::SAID).map_or(String::new(), |(_, s)| s.into());
        }
        if matches!(turn.kind.as_str(), "asked" | "said") {
            let mut fence = String::new();
            for (i, line) in turn.text.lines().enumerate() {
                if transcript::fence_info(line, &mut fence).is_none()
                    && fence.is_empty()
                    && let Some(path) = transcript::reply_image(line)
                {
                    images.push((i, path.into()));
                }
            }
        }
        Self { turn, images }
    }
}

fn kind(t: &Turn) -> Option<Kind> {
    Some(match t.kind.as_str() {
        "asked" if t.text.trim().is_empty() => return None,
        "asked" if t.text.starts_with("[Request interrupted") => Kind::Marker,
        "asked" => Kind::Person,
        "said" => Kind::Prose,
        "tool" | "did" if t.text.contains("mallee/handoffs/") => return None,
        "tool" | "did" if t.text.starts_with("Ran ") => Kind::Command,
        "tool" | "did"
            if !t.patch.is_empty()
                || !t.wrote.is_empty()
                || t.text.starts_with("Edited ")
                || t.text.starts_with("Wrote ") =>
        {
            Kind::Edit
        }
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

fn blocks(entries: &[Arc<Entry>]) -> Vec<Block> {
    let mut result: Vec<Block> = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let Some(kind) = kind(&entry.turn) else { continue };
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
}

// Match the terminal's first read. The follower owns the parser, including outstanding calls.
const PAGE: u64 = 4 << 20;
struct Feed {
    conv: Conversation,
    follower: Follower,
    unread: Option<u64>,
    previous: Option<Vec<Arc<Entry>>>,
    turns: BTreeMap<u64, Arc<Entry>>,
}

impl Feed {
    fn new(conv: Conversation) -> Self {
        let (follower, unread) = Follower::from_end(conv.clone(), PAGE);
        Self { conv, follower, unread, previous: None, turns: BTreeMap::new() }
    }

    fn poll(&mut self, near_top: bool) -> Option<Document> {
        let mut fresh = self.follower.changes();
        if near_top && let Some(end) = self.unread {
            let below = self.turns.keys().next().copied().unwrap_or(readers::FROM_END + 1);
            let (older, start) = readers::read_before(&self.conv, end, PAGE, below);
            self.unread = start;
            fresh.extend(older);
        }
        if fresh.is_empty() {
            return None;
        }
        if self.unread.is_none() && self.previous.is_none() {
            fresh.sort_by_key(|t| t.n);
            let history = mallee::earlier(&fresh, self.conv.agent, &self.conv.cwd, 0);
            self.previous = Some(
                history
                    .into_iter()
                    .enumerate()
                    .map(|(i, mut t)| {
                        // Each handoff starts its own turn numbers again.
                        t.n = u64::MAX - i as u64;
                        Arc::new(Entry::new(t))
                    })
                    .collect(),
            );
        }
        for t in fresh {
            self.turns.insert(t.n, Arc::new(Entry::new(t)));
        }
        let entries = self.previous.iter().flatten().chain(self.turns.values()).cloned().collect::<Vec<_>>();
        Some(Document { blocks: blocks(&entries), entries })
    }
}

pub struct ThreadView {
    pub(crate) list: ListState,
    doc: Document,
    cwd: PathBuf,
    agent: &'static str,
    expanded: HashSet<(u64, usize)>,
    mono: &'static str,
    initial: SharedString,
    loaded: bool,
    _follow: Task<()>,
}

impl ThreadView {
    pub fn new(conv: Conversation, cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(240.));
        list.set_follow_mode(FollowMode::Tail);
        let fonts = cx.text_system();
        let mono = if fonts.get_font_for_id(fonts.resolve_font(&font("SF Mono"))).is_some_and(|f| f.family == "SF Mono")
        {
            "SF Mono"
        } else {
            "Menlo"
        };
        let initial =
            std::env::var("USER").ok().and_then(|u| u.chars().next()).unwrap_or('Y').to_uppercase().to_string().into();
        let cwd = PathBuf::from(&conv.cwd);
        let agent = conv.agent;
        let task = cx.spawn(async move |this, cx| {
            let mut feed = cx.background_spawn(async move { Feed::new(conv) }).await;
            let mut near_top = false;
            let mut minute = mallee::now() / 60;
            loop {
                let (next, doc) = cx
                    .background_spawn(async move {
                        let doc = feed.poll(near_top);
                        (feed, doc)
                    })
                    .await;
                feed = next;
                let Ok(top) = this.update(cx, |view, cx| {
                    let now = mallee::now() / 60;
                    if !view.loaded || doc.is_some() || now != minute {
                        minute = now;
                        view.loaded = true;
                        if let Some(doc) = doc {
                            view.replace(doc);
                        }
                        cx.notify();
                    }
                    view.list.logical_scroll_top().item_ix < 5
                }) else {
                    break;
                };
                near_top = top;
                cx.background_executor().timer(Duration::from_millis(400)).await;
            }
        });
        Self {
            list,
            doc: Document::default(),
            cwd,
            agent,
            expanded: HashSet::new(),
            mono,
            initial,
            loaded: false,
            _follow: task,
        }
    }

    fn replace(&mut self, doc: Document) {
        let old = &self.doc;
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
        self.list.splice(first..old.blocks.len() - tail, doc.blocks.len() - first - tail);
        self.doc = doc;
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
    let counts = transcript::tool_counts(steps);
    out.failed = counts.failed;
    for (key, n) in &counts.kinds {
        let start = out.text.is_empty();
        if !start {
            out.text.push_str(", ");
        }
        match key.as_str() {
            "read" if *n <= 2 => {
                out.text.push_str(if start { "Read " } else { "read " });
                for (i, t) in steps.iter().filter(|t| t.text.starts_with("Read ")).take(*n).enumerate() {
                    if i > 0 {
                        out.text.push_str(" and ");
                    }
                    out.name(file_label(t, cwd));
                }
            }
            "read" => out.text.push_str(&format!("{} {n} files", if start { "Read" } else { "read" })),
            "searched" => {
                let mut searches = steps.iter().filter_map(|t| t.text.strip_prefix("Searched for "));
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
            _ if steps.len() == 1 => out.text.push_str(&first.text),
            key => {
                let mut label = match key {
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
    fn disclosure(&self, i: usize, key: (u64, usize), cx: &Context<Self>) -> Stateful<Div> {
        let theme = cx.global::<Theme>();
        let (hover, focus) = (theme.hov, theme.tint_s);
        div()
            .id(format!("turn-{}-{}", key.0, key.1))
            .role(Role::Button)
            .aria_expanded(self.expanded.contains(&key))
            .focusable()
            .tab_index(0)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .focus_visible(move |s| s.bg(focus))
            .on_click(cx.listener(move |view, _, _, cx| {
                if !view.expanded.remove(&key) {
                    view.expanded.insert(key);
                }
                view.list.pause_following_tail();
                view.list.remeasure_items(i..i + 1);
                cx.notify();
            }))
    }

    fn fold(&self, i: usize, theme: &Theme, cx: &Context<Self>) -> Div {
        let block = &self.doc.blocks[i];
        let turns = self.doc.entries[block.range.clone()].iter().map(|e| &e.turn).collect::<Vec<_>>();
        let t = turns[0];
        let open = self.expanded.contains(&(t.n, 0));
        let title = summary(&turns, &self.cwd);
        let failed = title.failed;
        let mut body = div().text_size(px(14.)).line_height(px(20.)).text_color(theme.t3).pb(px(14.)).child(
            self.disclosure(i, (t.n, 0), cx)
                .aria_label(title.text.clone())
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(4.))
                .child(div().min_w_0().truncate().child(title.styled(theme)))
                .when(failed > 0, |d| {
                    d.child(div().flex_none().text_color(theme.fail).child(format!("· {failed} failed")))
                })
                .child(if open { "⌄" } else { "›" }),
        );
        if open {
            let mut detail = div().mt(px(8.)).pl(px(16.)).border_l_1().border_color(theme.line2);
            if block.kind == Kind::Thought {
                detail = detail.child(self.prose(&self.doc.entries[block.range.start], theme));
            } else {
                for turn in turns {
                    let failed = matches!(turn.status.as_str(), "error" | "rejected" | "interrupted");
                    let label = if failed { format!("{} · {}", turn.text, turn.status) } else { turn.text.clone() };
                    detail = detail
                        .child(div().py(px(2.)).text_color(if failed { theme.fail } else { theme.t2 }).child(label));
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

fn code(line: &str, lang: &str, theme: &Theme) -> StyledText {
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

fn diff_rows(t: &Turn) -> Vec<PatchLine<'_>> {
    if matches!(t.status.as_str(), "error" | "rejected" | "interrupted") {
        return Vec::new();
    }
    if t.patch.is_empty() {
        return t.wrote.iter().map(|body| PatchLine::Line { number: None, sign: "+", body }).collect();
    }
    let mut rows = transcript::patch_lines(&t.patch);
    if rows.iter().filter(|r| matches!(r, PatchLine::File(_))).count() == 1 {
        rows.retain(|r| !matches!(r, PatchLine::File(_)));
    }
    rows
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
    fn card(&self, head: Div, body: Div, theme: &Theme) -> Div {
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
        let counts = transcript::tool_counts(&[t]);
        let (mut add, mut del) = (counts.add, counts.del);
        if add == 0 && del == 0 {
            for row in &rows {
                match row {
                    PatchLine::Line { sign: "+", .. } => add += 1,
                    PatchLine::Line { sign: "-", .. } => del += 1,
                    _ => {}
                }
            }
        }
        let head = header(Kind::Edit, file, theme)
            .when(t.patch.is_empty(), |d| d.child("additions only"))
            .child(div().text_color(theme.addt).child(format!("+{add}")))
            .child(div().text_color(theme.delt).child(format!("−{del}")));
        let key = (t.n, 1);
        let open = self.expanded.contains(&key);
        let mut body = div();
        let mut lang = file.rsplit('.').next().unwrap_or("");
        let mut wide = false;
        for row in rows.iter().take(if open { rows.len() } else { 24 }) {
            let row = match row {
                PatchLine::File(path) => {
                    lang = path.rsplit('.').next().unwrap_or("");
                    div().px(px(12.)).text_color(theme.t2).child(path.to_string())
                }
                PatchLine::Gap => div().pl(px(38.)).text_color(theme.t3).child("⋮"),
                PatchLine::Line { number, sign, body } => {
                    let (bg, fg) = match *sign {
                        "-" => (Some(theme.del), theme.delt),
                        "+" => (Some(theme.add), theme.addt),
                        _ => (None, theme.t3),
                    };
                    let long = body.len() > 76 || body.contains('\t');
                    wide |= long;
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
                        .child(div().w(px(14.)).flex_none().text_color(fg).child(sign.to_string()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .when(long && !open, |d| d.truncate())
                                .child(code(body, lang, theme)),
                        )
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

    fn terminal(&self, i: usize, t: &Turn, theme: &Theme, cx: &Context<Self>) -> Div {
        let (cmd, output) = if t.kind == "command" {
            (t.text.as_str(), t.note.as_str())
        } else {
            let short = t.text.strip_prefix("Ran ").unwrap_or(&t.text);
            (if t.note.is_empty() { short } else { &t.note }, t.output.as_str())
        };
        let mut head = header(Kind::Command, cmd.lines().next().unwrap_or(""), theme);
        if matches!(t.status.as_str(), "error" | "interrupted" | "rejected") {
            head = head.child(div().text_color(theme.fail).child(t.status.clone()));
        } else if t.status.is_empty() && t.kind == "tool" && i + 1 == self.doc.blocks.len() {
            head = head.child("running");
        }
        let key = (t.n, 0);
        let open = self.expanded.contains(&key);
        let lines = output.lines().count();
        let shown = if open { lines } else { lines.min(8) };
        let total = t.lines.max(lines as u64);
        let mut body =
            div().px(px(12.)).child(div().flex().child(div().text_color(theme.t3).flex_none().child("$ ")).child(
                div().flex_1().min_w_0().child(if open { cmd } else { cmd.lines().next().unwrap_or("") }.to_owned()),
            ));
        for line in output.lines().take(shown) {
            let mut text = div().min_h(px(20.));
            if line.ends_with("... ok") || line.starts_with("PASS ") {
                text = text.text_color(theme.addt);
            }
            body = body.child(text.child(line.replace('\t', "    ")));
        }
        if (shown as u64) < total {
            body = body.child(div().text_color(theme.t3).child(format!("… {shown} of {total}")));
        }
        if lines > 8 || cmd.lines().count() > 1 {
            body = body.child(self.disclosure(i, key, cx).text_color(theme.t2).child(if open {
                "Show less"
            } else {
                "Show all"
            }));
        }
        self.card(head, body, theme)
    }
}

fn rich(text: &str, theme: &Theme, mono: &'static str) -> StyledText {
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
    !t.answer.is_empty()
        && (t.answer == option || (!t.options.contains(&t.answer) && t.answer.split(", ").any(|part| part == option)))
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
    fn question(&self, t: &Turn, agent: &str, pending: bool, theme: &Theme) -> Div {
        let answered = !t.answer.is_empty();
        let (mark, color, status) = if answered {
            ("✓", theme.tint_t, "answered".to_owned())
        } else if pending {
            let age = readers::seconds(&t.at).map(readers::cli::ago).unwrap_or_default();
            let status = match age.as_str() {
                "now" | "" => "waiting".into(),
                a if a.ends_with('m') => format!("waiting {} min", a.trim_end_matches('m')),
                a => format!("waiting {a}"),
            };
            ("◆", theme.wait, status)
        } else {
            ("○", theme.t3, "no answer recorded".to_owned())
        };
        let verb = if !answered && pending { "asks" } else { "asked" };
        let mut body = div()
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
                    .child(format!("{agent} {verb}"))
                    .child(div().text_color(theme.t3).child(format!("· {status}"))),
            )
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(px(24.))
                    .mb(px(10.))
                    .child(rich(&t.text, theme, self.mono)),
            );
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

    fn prose(&self, entry: &Entry, theme: &Theme) -> Div {
        let mut body = div().w_full();
        let mut fence = String::new();
        let mut lang = "";
        let mut images = entry.images.iter().peekable();
        for (i, line) in entry.turn.text.lines().enumerate() {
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

    fn row(&self, i: usize, theme: &Theme, cx: &Context<Self>) -> Div {
        let block = &self.doc.blocks[i];
        let entry = &self.doc.entries[block.range.start];
        let t = &entry.turn;
        let content = match block.kind {
            Kind::Person => div()
                .relative()
                .mt(px(6.))
                .pb(px(24.))
                .child(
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
                .child(self.prose(entry, theme)),
            Kind::Prose => self.prose(entry, theme).pb(px(16.)),
            Kind::Tools | Kind::Thought => self.fold(i, theme, cx),
            Kind::Edit => self
                .fold(i, theme, cx)
                .pb_0()
                .child(div().pt(px(14.)).text_color(theme.t1).child(self.diff(i, t, theme, cx))),
            Kind::Command => self.terminal(i, t, theme, cx),
            Kind::Question => {
                let pending = self.doc.entries[block.range.end..]
                    .iter()
                    .all(|e| matches!(e.turn.kind.as_str(), "question" | "answer" | "took"));
                self.question(t, self.agent, pending, theme)
            }
            Kind::Image => picture(t.text.clone().into(), theme).mb(px(14.)),
            _ => div().pb(px(14.)).text_size(px(14.)).line_height(px(20.)).text_color(theme.t3).child(marker(t)),
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(px(52.))
            .child(div().w_full().max_w(px(720.)).min_w_0().child(content))
    }
}

impl Render for ThreadView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let page = div()
            .size_full()
            .bg(theme.bg)
            .font_family(".SystemUIFont")
            .text_color(theme.t1)
            .text_size(px(16.))
            .line_height(px(23.));
        if self.doc.blocks.is_empty() {
            return page.flex().justify_center().pt(px(36.)).text_color(theme.t3).child(if self.loaded {
                "No turns yet."
            } else {
                "Reading thread…"
            });
        }
        page.child(
            list(self.list.clone(), cx.processor(move |this, i, _, cx| this.row(i, &theme, cx).into_any()))
                .size_full()
                .pt(px(30.))
                .pb(px(20.)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(n: u64, kind: &str, text: &str) -> Turn {
        Turn { n, kind: kind.into(), text: text.into(), ..Default::default() }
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
        .map(|t| Arc::new(Entry::new(t)));
        let rows = blocks(&turns);
        assert_eq!(rows[1].range, 1..3);
        assert_eq!(
            rows.iter().map(|b| b.kind).collect::<Vec<_>>(),
            [Kind::Person, Kind::Tools, Kind::Edit, Kind::Command, Kind::Thought, Kind::Prose]
        );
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
    fn edits_show_hunk_offsets_and_only_recorded_changes() {
        use PatchLine::{File, Gap, Line};
        let mut edit = Turn {
            patch: "@@ -12,2 +12,3 @@\n-old\n+new\n+next\n rest\n@@ -33 +34 @@\n-last\n+end".into(),
            wrote: vec!["new".into()],
            ..turn(7, "tool", "Edited src/lib.rs +3 −2")
        };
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
        assert_eq!(diff_rows(&edit), [Line { number: None, sign: "+", body: "new" }]);
        edit.status = "rejected".into();
        assert!(diff_rows(&edit).is_empty());
    }

    #[test]
    fn answers_belong_to_their_question_and_can_be_multiple_or_free_text() {
        let mut q = Turn { options: vec!["Edit".into(), "Review".into()], ..turn(1, "question", "Next?") };
        assert!(!chosen(&q, "Edit"));
        q.answer = "Edit, Review".into();
        assert!(chosen(&q, "Edit") && chosen(&q, "Review"));
        q.options.push("Edit, Review".into());
        assert!(chosen(&q, "Edit, Review") && !chosen(&q, "Edit"));
        q.answer = "Wait".into();
        assert!(!q.options.iter().any(|o| chosen(&q, o)));
        let mut reply = turn(2, "answer", "Wait");
        assert_eq!(kind(&reply), Some(Kind::Marker));
        reply.question = 1;
        assert_eq!(kind(&reply), None);
    }
}
