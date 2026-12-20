//! A conversation is one document. Only the visible blocks are laid out.
use crate::theme::Theme;
use gpui::{
    Context, Div, FollowMode, FontWeight, HighlightStyle, ListAlignment, ListState, ObjectFit, SharedString,
    StyledImage, StyledText, Task, Window, div, font, img, list, prelude::*, px, rgb,
};
use mallee::{
    handoff,
    readers::{self, Conversation, Follower, Turn},
    transcript,
};
use std::{collections::BTreeMap, ops::Range, path::PathBuf, sync::Arc, time::Duration};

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
        let task = cx.spawn(async move |this, cx| {
            let mut feed = cx.background_spawn(async move { Feed::new(conv) }).await;
            let mut near_top = false;
            loop {
                let (next, doc) = cx
                    .background_spawn(async move {
                        let doc = feed.poll(near_top);
                        (feed, doc)
                    })
                    .await;
                feed = next;
                let Ok(top) = this.update(cx, |view, cx| {
                    if !view.loaded || doc.is_some() {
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
        Self { list, doc: Document::default(), mono, initial, loaded: false, _follow: task }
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
    fn prose(&self, entry: &Entry, theme: &Theme) -> Div {
        let mut body = div().w_full();
        let mut fence = String::new();
        let mut images = entry.images.iter().peekable();
        for (i, line) in entry.turn.text.lines().enumerate() {
            if let Some((_, path)) = images.next_if(|(index, _)| *index == i) {
                body = body.child(picture(path.clone(), theme));
                continue;
            }
            if transcript::fence_info(line, &mut fence).is_some() {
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
                        .child(line.replace('\t', "    ")),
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

    fn row(&self, i: usize, theme: &Theme) -> Div {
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
            list(self.list.clone(), cx.processor(move |this, i, _, _| this.row(i, &theme).into_any()))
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
}
