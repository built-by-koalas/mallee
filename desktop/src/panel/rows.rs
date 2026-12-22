use super::{Entry, Panel, Section, model::{self, Group}};
use crate::Theme;
use gpui::{Context, Div, FontWeight, Role, Stateful, div, prelude::*, px};
use mallee::alone::Change;
use std::path::Path;

fn mark(kind: Change, mono: &'static str, t: &Theme) -> Div {
    let (letter, color) = match kind {
        Change::Added => ("A", t.addt),
        Change::Deleted => ("D", t.delt),
        Change::Modified => ("M", t.wait),
    };
    div().w(px(12.)).flex_none().text_center().font_family(mono).font_weight(FontWeight::SEMIBOLD)
        .text_size(px(11.)).text_color(color).child(letter)
}

fn name(path: &Path, with_folder: bool, t: &Theme) -> Div {
    let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let folder = path.parent().filter(|p| with_folder && !p.as_os_str().is_empty());
    div().flex().items_center().min_w_0().flex_1().overflow_hidden().gap(px(4.))
        .child(div().min_w_0().truncate().child(file))
        .when_some(folder, |r, p| r.child(div().min_w_0().truncate().text_size(px(12.)).text_color(t.t3)
            .child(p.to_string_lossy().into_owned())))
}

impl Panel {
    pub(super) fn summary(&self, t: &Theme) -> Option<Div> {
        let row = div().flex_none().flex().gap(px(4.)).px(px(12.)).pt(px(4.)).pb(px(6.)).text_size(px(12.)).text_color(t.t3);
        match self.section {
            Section::Review if self.stops > 0 => {
                let at = match &self.walk {
                    Some((step, _)) if *step < self.stops => format!("{} of {}", step + 1, self.stops),
                    _ => format!("{} stops", self.stops),
                };
                Some(row.child(format!("Reading path · {at} · {} open", self.open)))
            }
            Section::Review if !self.entries.is_empty() => {
                let count = self.entries.iter().filter(|e| matches!(e, Entry::Finding { .. })).count();
                Some(row.child(format!("{count} {} · {} open", if count == 1 { "finding" } else { "findings" }, self.open)))
            }
            _ => None,
        }
    }

    pub(super) fn row(&self, i: usize, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let entry = &self.entries[self.visible[i]];
        let mono = self.mono;
        // The Review tab's steps are the stops, then the findings as listed here.
        let finding = |step: usize| self.entries.iter().filter(|e| matches!(e, Entry::Finding { .. })).nth(step.checked_sub(self.stops)?);
        let active = self.selected.as_ref() == Some(entry) || self.walk.as_ref().is_some_and(|w| finding(w.0) == Some(entry));
        let (hover, focus) = (t.hov, t.tint_s);
        let mut row = div().id(("panel-row", i)).debug_selector(move || format!("panel-row-{i}"))
            .flex().items_center().w_full().h(px(26.)).px(px(12.)).gap(px(7.)).whitespace_nowrap().overflow_hidden()
            .aria_label(entry.description()).when(active, |d| d.bg(t.sel));
        if !entry.still() {
            let target = entry.clone();
            row = row.role(Role::Button).focusable().tab_stop(true).focus_visible(move |s| s.bg(focus))
                .cursor_pointer().hover(move |s| s.bg(hover)).on_click(cx.listener(move |panel, _, _, cx| {
                    if panel.visible.get(i).is_some_and(|&index| panel.entries[index] == target) {
                        panel.open(target.clone(), cx);
                    }
                }));
        }
        let file = icon!("file", t.t3).size(px(13.));
        match entry {
            Entry::File(path, _) | Entry::Folder(path, _) => {
                let depth = if self.searching { 0 } else { path.components().count().saturating_sub(1) };
                let row = row.pl(px(24. + 14. * depth.min(14) as f32));
                match entry {
                    Entry::Folder(_, changed) => {
                        let open = self.expanded.contains(path);
                        row.aria_expanded(open)
                            .child(div().ml(px(-13.)).mr(px(-4.)).flex().child(
                                if open { icon!("down", t.t3) } else { icon!("chev", t.t3) }.size(px(10.))))
                            .child(icon!("folder", t.t3).size(px(13.))).child(name(path, false, t))
                            .when(*changed, |r| r.child(div().size(px(5.)).mr(px(3.)).rounded_full().bg(t.wait).opacity(0.8)))
                    }
                    Entry::File(_, kind) => row.child(file).child(name(path, self.searching, t)).when_some(*kind, |r, k| r.child(mark(k, mono, t))),
                    _ => unreachable!(),
                }
            }
            Entry::Count(group) => {
                // As the frame's one count line; with edits above it, each group says which it is.
                let label = match group {
                    Group::Uncommitted => Some("Uncommitted ·"),
                    Group::Branch if self.entries.first() != Some(entry) => Some("Committed ·"),
                    Group::Branch => None,
                };
                let (files, added, deleted) = model::summary(&self.entries, *group).unwrap_or_default();
                row.gap(px(4.)).text_size(px(12.)).text_color(t.t3)
                    .when(i > 0, |r| r.border_t_1().border_color(t.line))
                    .children(label).child(files)
                    .when_some(added, |r, n| r.child(div().text_color(t.addt).child(n)))
                    .when_some(deleted, |r, n| r.child(div().text_color(t.delt).child(n)))
            }
            Entry::Changed(change, _) => row.child(file).child(name(&change.path, true, t))
                .when(change.added > 0, |r| r.child(div().text_color(t.addt).text_size(px(12.)).child(format!("+{}", change.added))))
                .when(change.deleted > 0, |r| r.child(div().text_color(t.delt).text_size(px(12.)).child(format!("−{}", change.deleted))))
                .child(mark(change.kind, mono, t)),
            Entry::Finding { title, file, line, state, severity, outdated, .. } => {
                let (glyph, color) = match state.as_str() {
                    "open" => ("!", t.wait),
                    "addressed" => ("•", t.t2),
                    _ => ("✓", t.t3),
                };
                let place = if file.is_empty() { "Review".into() } else if *line == 0 { file.clone() } else { format!("{file}:{line}") };
                // As the frame: the severity in amber and capitalised, then its state.
                let severity = crate::review::severity(severity);
                row.h(px(51.)).items_start().pt(px(7.)).gap(px(8.))
                    .child(div().w(px(12.)).text_color(color).child(glyph))
                    .child(div().flex_1().min_w_0().child(div().truncate().child(title.clone()))
                        .child(div().flex().gap(px(4.)).mt(px(1.)).text_size(px(12.)).text_color(t.t3)
                            .child(div().min_w_0().truncate().when(!file.is_empty(), |d| d.font_family(mono)).child(place))
                            .when(!severity.is_empty(), |d| {
                                d.child(div().flex_none().text_color(t.wait).font_weight(gpui::FontWeight::MEDIUM).child(format!("· {severity}")))
                            })
                            .child(div().flex_none().child(format!("· {state}")))
                            .when(*outdated, |d| d.child(div().flex_none().child("· outdated")))))
            }
            Entry::Stop { n, why, file, line, read } => {
                let (current, seen) = match &self.walk {
                    Some((step, seen)) => (step == n, seen.contains(n) || *read),
                    None => (false, *read),
                };
                let mark = if seen && !current { "✓".to_owned() } else { (n + 1).to_string() };
                row.h(px(51.)).items_start().pt(px(7.)).gap(px(6.)).when(current, |d| d.bg(t.sel))
                    .child(div().min_w(px(14.)).text_color(t.t3).child(mark))
                    .child(div().flex_1().min_w_0()
                        .child(div().truncate().when(current, |d| d.font_weight(FontWeight::MEDIUM)).child(crate::review::title(why).0.to_owned()))
                        .child(div().mt(px(2.)).truncate().text_size(px(12.)).line_height(px(17.)).text_color(t.t2).child(format!("{file}:{line}"))))
            }
            Entry::Heading { text, by } => row.h(px(51.)).items_end().pb(px(6.)).gap(px(5.)).border_t_1().border_color(t.line)
                .text_size(px(12.)).text_color(t.t3).child(text.clone())
                .when(!by.is_empty(), |r| r.child("·").child(crate::icons::agent_icon(by, 14., t)).child(by.clone())),
            Entry::Gate { name, state, note } => {
                let (glyph, color) = match state.as_str() {
                    "pass" => ("✓", t.addt),
                    "warn" => ("!", t.wait),
                    "fail" => ("✕", t.fail),
                    _ => ("·", t.t3),
                };
                row.h(px(51.)).items_start().pt(px(7.)).gap(px(8.))
                    .child(div().w(px(12.)).text_color(color).child(glyph))
                    .child(div().flex_1().min_w_0().child(div().truncate().child(name.clone()))
                        .child(div().mt(px(1.)).truncate().text_size(px(12.)).text_color(t.t3).child(note.clone())))
            }
            Entry::Note { slug, title } => row.child(icon!("note", t.t3).size(px(13.)))
                .child(div().flex_1().min_w_0().truncate().child(if title.is_empty() { slug } else { title }.clone()))
                .when(!title.is_empty() && title != slug, |r| r.child(div().min_w_0().truncate().text_size(px(12.)).text_color(t.t3).child(slug.clone()))),
        }
    }
}
