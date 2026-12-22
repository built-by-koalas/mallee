//! Drawing of the question card in the thread, pure: no keys, no clicks, no sending.
//! `rows()` lays out the card inside `width` columns and returns each line with its click spans.
#![allow(dead_code)] // wired in after review

use std::ops::Range;

use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};

use crate::view;

/// What a click on a row, or on its end, is for. `Pick` is 1-based, matching `Hit::Answer`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Pick(u64),
    Send,
}

pub struct Choice<'a> {
    pub label: &'a str,
    pub about: &'a str,
    pub exact: Option<&'a str>,
    pub ticked: Option<bool>,
}

pub struct Ask<'a> {
    /// The first row, ready made.
    pub who: Line<'static>,
    /// The request.
    pub text: &'a str,
    /// On its band.
    pub command: Option<&'a str>,
    pub choices: &'a [Choice<'a>],
    /// What the PERSON chose; None: nobody chose yet.
    pub picked: Option<usize>,
    /// "send", "open"; None: nothing can be sent now.
    pub send: Option<&'a str>,
    /// The card has the keys.
    pub keys: bool,
    /// One last row, ready made.
    pub foot: Option<Line<'static>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub line: Line<'static>,
    pub hits: Vec<(Range<u16>, Part)>,
}

const BAR_W: usize = 2;
const AMBER: Color = Color::Yellow;
const BAND: Color = Color::Indexed(236);

fn str_w(s: &str) -> usize {
    Span::raw(s).width()
}

fn char_w(c: char) -> usize {
    let mut buf = [0u8; 4];
    str_w(c.encode_utf8(&mut buf))
}

fn clip_str(s: &str, max_w: usize) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for ch in s.chars() {
        let cw = char_w(ch);
        if used + cw > max_w {
            break;
        }
        out.push(ch);
        used += cw;
    }
    out
}

fn clip_line(line: Line<'static>, max_w: usize) -> Line<'static> {
    let mut spans = Vec::new();
    let mut used = 0usize;
    for span in line.spans {
        if used >= max_w {
            break;
        }
        let room = max_w - used;
        let w = span.width();
        if w <= room {
            used += w;
            spans.push(span);
        } else {
            let cut = clip_str(span.content.as_ref(), room);
            used += str_w(&cut);
            if !cut.is_empty() {
                spans.push(Span::styled(cut, span.style));
            }
            break;
        }
    }
    Line::from(spans).style(line.style)
}

/// Wrap text across `first_w` then `next_w` columns without dropping or altering any character.
/// Prefers breaking after spaces or slashes; falls back to hard-breaking on wide boundaries.
fn wrap_exact(text: &str, first_w: usize, next_w: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut first = true;
    for para in text.split('\n') {
        if para.is_empty() {
            out.push(String::new());
            first = false;
            continue;
        }
        let mut chars = para.char_indices().peekable();
        let mut start = 0usize;
        while start < para.len() {
            let limit = if first { first_w } else { next_w }.max(1);
            let mut used = 0usize;
            let mut end = start;
            let mut last_break: Option<usize> = None;
            let mut overflowed = false;
            while let Some(&(idx, ch)) = chars.peek() {
                if idx < start {
                    chars.next();
                    continue;
                }
                let cw = char_w(ch);
                if used + cw > limit && end > start {
                    overflowed = true;
                    break;
                }
                used += cw;
                end = idx + ch.len_utf8();
                chars.next();
                if matches!(ch, ' ' | '/') && end < para.len() {
                    last_break = Some(end);
                }
                if used > limit {
                    overflowed = true;
                    break;
                }
            }
            if !overflowed || end >= para.len() {
                out.push(para[start..para.len()].to_string());
                start = para.len();
            } else {
                let split = last_break.unwrap_or(end);
                out.push(para[start..split].to_string());
                start = split;
                chars = para[start..].char_indices().map(|(o, c)| (start + o, c)).peekable();
            }
            first = false;
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// Word-wrap text into `first_w` then `next_w` columns, trimming only the breaking space between wrapped lines.
fn wrap_words_two(text: &str, first_w: usize, next_w: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut first = true;
    for para in text.split('\n') {
        let mut line = String::new();
        let mut used = 0usize;
        for word in para.split_whitespace() {
            let limit = if first { first_w } else { next_w }.max(1);
            let ww = str_w(word);
            if line.is_empty() {
                if ww <= limit {
                    line.push_str(word);
                    used = ww;
                } else {
                    let parts = wrap_exact(word, limit, next_w.max(1));
                    let last_idx = parts.len().saturating_sub(1);
                    for (k, p) in parts.into_iter().enumerate() {
                        if k < last_idx {
                            out.push(p);
                            first = false;
                        } else {
                            used = str_w(&p);
                            line = p;
                        }
                    }
                }
            } else if used + 1 + ww <= limit {
                line.push(' ');
                line.push_str(word);
                used += 1 + ww;
            } else {
                out.push(std::mem::take(&mut line));
                first = false;
                used = 0;
                let next_limit = next_w.max(1);
                if ww <= next_limit {
                    line.push_str(word);
                    used = ww;
                } else {
                    let parts = wrap_exact(word, next_limit, next_limit);
                    let last_idx = parts.len().saturating_sub(1);
                    for (k, p) in parts.into_iter().enumerate() {
                        if k < last_idx {
                            out.push(p);
                        } else {
                            used = str_w(&p);
                            line = p;
                        }
                    }
                }
            }
        }
        out.push(line);
        first = false;
    }
    out
}

fn wrap_words(text: &str, width: usize) -> Vec<String> {
    wrap_words_two(text, width, width)
}

fn bar_row(bar: &Span<'static>, content: Line<'static>, max_w: usize, hits: Vec<(Range<u16>, Part)>) -> Row {
    let mut spans = Vec::with_capacity(content.spans.len() + 1);
    spans.push(bar.clone());
    let clipped = clip_line(content, max_w);
    let style = clipped.style;
    spans.extend(clipped.spans);
    Row { line: Line::from(spans).style(style), hits }
}

fn padded(s: &str, target_w: usize) -> String {
    let w = str_w(s);
    if w >= target_w {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(target_w - w))
    }
}

pub fn rows(ask: &Ask, width: usize) -> Vec<Row> {
    let mut out = Vec::new();
    let bar = if ask.keys {
        Span::styled("▌ ", Style::new().fg(AMBER))
    } else {
        Span::styled("│ ", view::branch())
    };
    let max_inner = width.saturating_sub(BAR_W);
    // Text at most 88 columns, else width less 6 (never wider than width - bar).
    let text_w = width.saturating_sub(6).min(88).min(max_inner);
    if width < BAR_W {
        return out;
    }

    // 1. Who asks (ready-made dim line).
    out.push(bar_row(&bar, ask.who.clone(), text_w, Vec::new()));

    // 2. Request text (bold, wrapped, never shortened).
    if !ask.text.is_empty() {
        for part in wrap_exact(ask.text, text_w, text_w) {
            out.push(bar_row(&bar, Line::styled(part, view::HOME_TEXT.bold()), text_w, Vec::new()));
        }
    }

    // 3. Command on its band (wrapped after space or slash, never shortened).
    if let Some(cmd) = ask.command {
        let indent = usize::from(text_w > 6) * 2;
        let first_w = text_w.saturating_sub(2).max(1);
        let next_w = text_w.saturating_sub(indent).max(1);
        for (k, part) in wrap_exact(cmd, first_w, next_w).into_iter().enumerate() {
            let lead = if k == 0 { "$ " } else if indent > 0 { "  " } else { "" };
            let content = Line::from(vec![
                Span::styled(lead, view::HOME_META),
                Span::styled(part, view::HOME_TEXT),
            ]);
            let banded = view::filled(clip_line(content, text_w), text_w, BAND);
            out.push(bar_row(&bar, banded, text_w, Vec::new()));
        }
    }

    // 4. One empty row between request/command and choices.
    if !ask.choices.is_empty() {
        out.push(Row { line: Line::from(bar.clone()), hits: Vec::new() });
    }

    // 5. Choices (no rows between).
    let any_ticks = ask.choices.iter().any(|c| c.ticked.is_some());
    let any_about = ask.choices.iter().any(|c| !c.about.is_empty());
    let num_w = ask.choices.len().max(1).to_string().len();
    let tick_w = if any_ticks { 4 } else { 0 };
    let prefix_w = 2 + num_w + 1 + tick_w;
    let wide = text_w >= 80;
    let desc_gap = 2usize;
    let max_label_w = ask.choices.iter().map(|c| str_w(c.label)).max().unwrap_or(0);
    let label_col_w = if any_about && wide {
        let cap = text_w.saturating_sub(prefix_w + desc_gap + 16);
        if cap == 0 { 0 } else { max_label_w.min(cap) }
    } else {
        0
    };
    let wide_desc = any_about && wide && label_col_w > 0 && text_w > prefix_w + label_col_w + desc_gap + 15;
    // Reserve room for `⏎ send` on every choice's first row regardless of `picked` or `keys`, so height never shifts.
    let reserve_str = (!any_ticks).then(|| format!("⏎ {}", ask.send.unwrap_or("send")));
    let reserve_w = reserve_str.as_deref().map_or(0, str_w);
    let reserve_gap = if reserve_str.is_some() && text_w >= prefix_w + 1 + 2 + reserve_w { 2 } else { 1 };
    let reserve_fits = reserve_str.is_some() && text_w >= prefix_w + 1 + reserve_gap + reserve_w;
    let send_reserve = if reserve_fits { reserve_gap + reserve_w } else { 0 };
    let mut detail_h = 0usize;
    let mut picked_detail: Option<Vec<String>> = None;

    for (i, choice) in ask.choices.iter().enumerate() {
        let n = (i + 1) as u64;
        let is_picked = ask.picked == Some(i);
        let lit = ask.keys && is_picked;
        let send_str = if !any_ticks && lit && reserve_fits {
            ask.send.map(|s| format!("⏎ {s}"))
        } else {
            None
        };
        let send_w = send_str.as_deref().map_or(0, str_w);
        let send_fits = send_str.is_some();
        let mut choice_detail: Option<Vec<String>> = choice.exact.map(|exact| wrap_exact(exact, text_w, text_w));

        let ind = if lit {
            Span::styled("❯ ", Style::new().fg(AMBER))
        } else {
            Span::raw("  ")
        };
        let num_style = if lit {
            Style::new().fg(AMBER).bold()
        } else if !ask.keys && is_picked {
            view::HOME_TEXT.bold()
        } else {
            view::HOME_META
        };
        let num = Span::styled(format!("{n:>num_w$} "), num_style);
        let tick = any_ticks.then(|| match choice.ticked {
            Some(true) => Span::styled("[x] ", Style::new().fg(AMBER).bold()),
            Some(false) => Span::styled("[ ] ", view::HOME_META),
            None => Span::raw("    "),
        });
        let label_style = if lit { view::HOME_TEXT.bold() } else { view::HOME_TEXT };
        let cont_prefix = " ".repeat(prefix_w);

        let push_choice_row = |out: &mut Vec<Row>, content: Line<'static>, send_span: Option<usize>| {
            let mut line = clip_line(content, text_w);
            if lit {
                line = view::filled(line, text_w, BAND);
            }
            let row = bar_row(&bar, line, text_w, Vec::new());
            let row_w = row.line.width() as u16;
            let hits = if let Some(sw) = send_span {
                let send_end = (BAR_W + text_w) as u16;
                let send_start = send_end.saturating_sub(sw as u16);
                let mut h = Vec::with_capacity(2);
                if send_start > 0 {
                    h.push((0..send_start, Part::Pick(n)));
                }
                if send_end > send_start {
                    h.push((send_start..send_end, Part::Send));
                }
                h
            } else {
                vec![(0..row_w, Part::Pick(n))]
            };
            out.push(Row { line: row.line, hits });
        };

        if wide_desc && !choice.about.is_empty() {
            let desc_x = prefix_w + label_col_w + desc_gap;
            let desc_w = text_w.saturating_sub(desc_x);
            let label_lines = wrap_exact(choice.label, label_col_w.max(1), label_col_w.max(1));
            let first_desc_w = text_w.saturating_sub(desc_x + send_reserve);
            let desc_lines = if reserve_fits && first_desc_w < 8 {
                let mut lines = vec![String::new()];
                lines.extend(wrap_words(choice.about, desc_w));
                lines
            } else if reserve_fits {
                wrap_words_two(choice.about, first_desc_w, desc_w)
            } else {
                wrap_words(choice.about, desc_w)
            };
            let rows_n = label_lines.len().max(desc_lines.len()).max(1);
            for k in 0..rows_n {
                let lbl = label_lines.get(k).map(String::as_str).unwrap_or("");
                let desc = desc_lines.get(k).map(String::as_str).unwrap_or("");
                let mut spans = Vec::new();
                if k == 0 {
                    spans.push(ind.clone());
                    spans.push(num.clone());
                    if let Some(t) = &tick {
                        spans.push(t.clone());
                    }
                } else {
                    spans.push(Span::raw(cont_prefix.clone()));
                }
                spans.push(Span::styled(padded(lbl, label_col_w), label_style));
                spans.push(Span::raw(" ".repeat(desc_gap)));
                spans.push(Span::styled(desc.to_string(), view::HOME_META));
                let send_span = if k == 0 && send_fits {
                    let st = send_str.as_deref().unwrap();
                    let cur = desc_x + str_w(desc);
                    let pad = text_w.saturating_sub(cur + send_w);
                    spans.push(Span::raw(" ".repeat(pad)));
                    spans.push(Span::styled(st.to_string(), Style::new().fg(AMBER)));
                    Some(send_w)
                } else {
                    None
                };
                push_choice_row(&mut out, Line::from(spans), send_span);
            }
        } else if !choice.about.is_empty() {
            let lbl_w = str_w(choice.label);
            let inline_room = text_w.saturating_sub(prefix_w + lbl_w + desc_gap + send_reserve);
            if inline_room >= 8 && !choice.label.contains('\n') {
                let shown_about = view::cut(choice.about, inline_room);
                if choice_detail.is_none() && str_w(choice.about) > inline_room {
                    choice_detail = Some(wrap_words(choice.about, text_w));
                }
                let mut spans = vec![ind.clone(), num.clone()];
                if let Some(t) = &tick {
                    spans.push(t.clone());
                }
                spans.push(Span::styled(choice.label.to_string(), label_style));
                spans.push(Span::raw(" ".repeat(desc_gap)));
                spans.push(Span::styled(shown_about.clone(), view::HOME_META));
                let send_span = if send_fits {
                    let st = send_str.as_deref().unwrap();
                    let cur = prefix_w + lbl_w + desc_gap + str_w(&shown_about);
                    let pad = text_w.saturating_sub(cur + send_w);
                    spans.push(Span::raw(" ".repeat(pad)));
                    spans.push(Span::styled(st.to_string(), Style::new().fg(AMBER)));
                    Some(send_w)
                } else {
                    None
                };
                push_choice_row(&mut out, Line::from(spans), send_span);
            } else {
                if choice_detail.is_none() {
                    choice_detail = Some(wrap_words(choice.about, text_w));
                }
                let first_w = text_w.saturating_sub(prefix_w + send_reserve).max(1);
                let next_w = text_w.saturating_sub(prefix_w).max(1);
                let label_lines = wrap_exact(choice.label, first_w, next_w);
                for (k, lbl) in label_lines.into_iter().enumerate() {
                    let mut spans = Vec::new();
                    if k == 0 {
                        spans.push(ind.clone());
                        spans.push(num.clone());
                        if let Some(t) = &tick {
                            spans.push(t.clone());
                        }
                    } else {
                        spans.push(Span::raw(cont_prefix.clone()));
                    }
                    let lw = str_w(&lbl);
                    spans.push(Span::styled(lbl, label_style));
                    let send_span = if k == 0 && send_fits {
                        let st = send_str.as_deref().unwrap();
                        let pad = text_w.saturating_sub(prefix_w + lw + send_w);
                        spans.push(Span::raw(" ".repeat(pad)));
                        spans.push(Span::styled(st.to_string(), Style::new().fg(AMBER)));
                        Some(send_w)
                    } else {
                        None
                    };
                    push_choice_row(&mut out, Line::from(spans), send_span);
                }
            }
        } else {
            let first_w = text_w.saturating_sub(prefix_w + send_reserve).max(1);
            let next_w = text_w.saturating_sub(prefix_w).max(1);
            let label_lines = wrap_exact(choice.label, first_w, next_w);
            for (k, lbl) in label_lines.into_iter().enumerate() {
                let mut spans = Vec::new();
                if k == 0 {
                    spans.push(ind.clone());
                    spans.push(num.clone());
                    if let Some(t) = &tick {
                        spans.push(t.clone());
                    }
                } else {
                    spans.push(Span::raw(cont_prefix.clone()));
                }
                let lw = str_w(&lbl);
                spans.push(Span::styled(lbl, label_style));
                let send_span = if k == 0 && send_fits {
                    let st = send_str.as_deref().unwrap();
                    let pad = text_w.saturating_sub(prefix_w + lw + send_w);
                    spans.push(Span::raw(" ".repeat(pad)));
                    spans.push(Span::styled(st.to_string(), Style::new().fg(AMBER)));
                    Some(send_w)
                } else {
                    None
                };
                push_choice_row(&mut out, Line::from(spans), send_span);
            }
        }
        if let Some(lines) = &choice_detail {
            detail_h = detail_h.max(lines.len());
        }
        if is_picked {
            picked_detail = choice_detail;
        }
    }

    // 6. Ticks summary send row under the choices (always reserves its row when ticks are used).
    let ticked_count = ask.choices.iter().filter(|c| c.ticked == Some(true)).count();
    if any_ticks {
        if ask.keys && ask.picked.is_some() && ask.send.is_some() && ticked_count > 0 {
            let label = clip_str(&format!("⏎ Send {ticked_count} picked"), text_w.saturating_sub(2));
            let lw = str_w(&label);
            let content = Line::from(vec![
                Span::raw("  "),
                Span::styled(label, Style::new().fg(AMBER)),
            ]);
            let start = (BAR_W + 2) as u16;
            let end = (BAR_W + 2 + lw) as u16;
            let hits = if end > start { vec![(start..end, Part::Send)] } else { Vec::new() };
            out.push(bar_row(&bar, content, text_w, hits));
        } else {
            out.push(Row { line: Line::from(bar.clone()), hits: Vec::new() });
        }
    }

    // 7. Fixed-height detail area under the list for the longest `exact` or cut description.
    if detail_h > 0 {
        out.push(Row { line: Line::from(bar.clone()), hits: Vec::new() });
        for k in 0..detail_h {
            if let Some(line) = picked_detail.as_ref().and_then(|v| v.get(k)) {
                out.push(bar_row(&bar, Line::styled(line.clone(), view::HOME_META), text_w, Vec::new()));
            } else {
                out.push(Row { line: Line::from(bar.clone()), hits: Vec::new() });
            }
        }
    }

    // 8. Optional ready-made footer row.
    if let Some(foot) = &ask.foot {
        out.push(bar_row(&bar, foot.clone(), text_w, Vec::new()));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(row: &Row) -> String {
        row.line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    fn choice<'a>(label: &'a str, about: &'a str) -> Choice<'a> {
        Choice { label, about, exact: None, ticked: None }
    }

    fn base_ask<'a>(choices: &'a [Choice<'a>]) -> Ask<'a> {
        Ask {
            who: Line::styled("claude asks · this computer · 1m", view::HOME_META),
            text: "How should the shop charge for shipping?",
            command: None,
            choices,
            picked: Some(0),
            send: Some("send"),
            keys: true,
            foot: None,
        }
    }

    #[test]
    fn no_row_exceeds_width_across_sizes_and_choice_counts_including_wide_chars() {
        let two = [choice("Yes 日本", ""), choice("No 🚀", "")];
        let four = [
            choice("By weight", "one price list, the parcel is weighed at checkout; needs a weight on all 340 products"),
            choice("One price", "the same for every parcel; simple, but dear for a single cup"),
            choice("Free from 50 €", "below that one price; most shops of this size do it"),
            choice("Own words…", ""),
        ];
        let nine: Vec<_> = (1..=9).map(|i| Choice {
            label: match i { 1 => "Name", 5 => "Best sold", 9 => "Own words…", _ => "Option" },
            about: if i == 5 { "needs the sales of the last 30 days" } else { "shop sorting rule" },
            exact: None,
            ticked: None,
        }).collect();
        for width in [40usize, 74, 88, 120, 208] {
            for choices in [&two[..], &four[..], &nine[..]] {
                let ask = base_ask(choices);
                let built = rows(&ask, width);
                assert!(!built.is_empty());
                for row in &built {
                    assert!(row.line.width() <= width, "w={width} got {} for {:?}", row.line.width(), text_of(row));
                }
            }
        }
    }

    #[test]
    fn description_sits_beside_when_wide_and_under_when_narrow_and_cut() {
        let choices = [
            choice("By weight", "one price list, the parcel is weighed at checkout; needs a weight on all 340 products"),
            choice("One price", "the same for every parcel"),
        ];
        let ask = base_ask(&choices);
        let wide_rows = rows(&ask, 120);
        let wide_joined: String = wide_rows.iter().map(text_of).collect::<Vec<_>>().join("\n");
        assert!(wide_joined.contains("340 products"));
        // Wrapped in column rather than repeated in a trailing block.
        assert_eq!(wide_joined.matches("one price list").count(), 1);

        let narrow_rows = rows(&ask, 74);
        let narrow_texts: Vec<_> = narrow_rows.iter().map(text_of).collect();
        assert!(narrow_texts.iter().any(|l| l.contains('…')), "{narrow_texts:?}");
        assert!(narrow_texts.iter().any(|l| l.contains("340 products")), "{narrow_texts:?}");
    }

    #[test]
    fn three_row_command_and_exact_are_whole_and_in_order() {
        let cmd = "sed -n '130,320p' /home/shop/project/cache/logs/2026-12-22/step-output-part-one/very-long-file-name.txt";
        let exact = "In agy's words: Yes, and always allow in this conversation for commands that start with 'sed -n 130,320p'";
        let choices = [
            Choice { label: "Yes", about: "", exact: None, ticked: None },
            Choice { label: "Yes, always", about: "", exact: Some(exact), ticked: None },
        ];
        let ask = Ask {
            command: Some(cmd),
            picked: Some(1),
            ..base_ask(&choices)
        };
        let built = rows(&ask, 50);
        let cmd_rows: Vec<_> = built
            .iter()
            .filter(|r| r.hits.is_empty() && r.line.spans.iter().any(|sp| sp.style.bg == Some(BAND)))
            .collect();
        assert!(cmd_rows.len() >= 3, "got {} command rows", cmd_rows.len());
        let cmd_parts: String = cmd_rows
            .iter()
            .filter_map(|r| r.line.spans.get(2).map(|sp| sp.content.as_ref()))
            .collect();
        assert_eq!(cmd_parts, cmd);
        let joined: String = built.iter().filter(|r| r.hits.is_empty()).map(|r| text_of(r).strip_prefix("▌ ").unwrap_or("").to_string()).collect();
        assert!(joined.contains(exact), "{joined}");
    }

    #[test]
    fn picked_none_and_unfocused_have_no_arrow_no_band_and_no_send() {
        let choices = [choice("Yes", ""), choice("No", "")];
        let none = Ask { picked: None, ..base_ask(&choices) };
        let built = rows(&none, 88);
        for row in &built {
            let s = text_of(row);
            assert!(!s.contains('❯'), "{s}");
            assert!(!s.contains("send"), "{s}");
            assert!(!row.line.spans.iter().any(|sp| sp.style.bg == Some(BAND)), "{s}");
            assert!(!row.hits.iter().any(|(_, p)| *p == Part::Send), "{s}");
        }

        let unfocused = Ask { keys: false, picked: Some(1), ..base_ask(&choices) };
        let ubuilt = rows(&unfocused, 88);
        for row in &ubuilt {
            let s = text_of(row);
            assert!(!s.contains('❯'), "{s}");
            assert!(!s.contains("send"), "{s}");
            assert!(row.line.spans.first().unwrap().content.starts_with('│'), "{s}");
            assert!(!row.line.spans.iter().any(|sp| sp.style.bg == Some(BAND)), "{s}");
        }
        let no_row = ubuilt.iter().find(|r| text_of(r).contains("No")).unwrap();
        assert!(no_row.line.spans.iter().any(|sp| sp.content.trim() == "2" && sp.style.add_modifier.contains(ratatui::style::Modifier::BOLD)));
    }

    #[test]
    fn send_hit_covers_only_send_words_and_every_other_cell_picks_choice() {
        let choices = [choice("Yes", ""), choice("No", "")];
        let ask = base_ask(&choices);
        let built = rows(&ask, 88);
        let picked_row = built.iter().find(|r| text_of(r).contains("❯")).unwrap();
        let text = text_of(picked_row);
        let send_range = picked_row.hits.iter().find_map(|(r, p)| (*p == Part::Send).then_some(r.clone())).expect("send hit");
        let pick_range = picked_row.hits.iter().find_map(|(r, p)| (*p == Part::Pick(1)).then_some(r.clone())).expect("pick hit");
        let col_slice = |r: Range<u16>| {
            let mut col = 0u16;
            text.chars()
                .filter(|&ch| {
                    let cw = char_w(ch) as u16;
                    let inside = col >= r.start && col + cw <= r.end;
                    col += cw;
                    inside
                })
                .collect::<String>()
        };
        assert_eq!(col_slice(send_range.clone()), "⏎ send");
        assert_eq!(pick_range.start, 0);
        assert_eq!(pick_range.end, send_range.start);
    }

    #[test]
    fn ticks_show_boxes_and_send_count_row_under_choices() {
        let choices = [
            Choice { label: "Search page", about: "", exact: None, ticked: Some(true) },
            Choice { label: "Cart", about: "", exact: None, ticked: Some(false) },
            Choice { label: "Checkout", about: "the longest, about 40 tests", exact: None, ticked: Some(true) },
            Choice { label: "Receipts", about: "", exact: None, ticked: Some(false) },
        ];
        let ask = Ask { picked: Some(2), ..base_ask(&choices) };
        let built = rows(&ask, 88);
        let all: Vec<_> = built.iter().map(text_of).collect();
        assert!(all.iter().any(|s| s.contains("[x] Search page")), "{all:?}");
        assert!(all.iter().any(|s| s.contains("[ ] Cart")), "{all:?}");
        // No inline send on the picked row when ticks are used.
        let picked_row = built.iter().find(|r| text_of(r).contains("❯")).unwrap();
        assert!(!picked_row.hits.iter().any(|(_, p)| *p == Part::Send));
        // Summary row below choices has Send hit covering "⏎ Send 2 picked".
        let send_row = built.iter().find(|r| text_of(r).contains("⏎ Send 2 picked")).unwrap();
        assert_eq!(send_row.hits.len(), 1);
        assert_eq!(send_row.hits[0].1, Part::Send);
    }

    #[test]
    fn height_and_choice_rows_never_depend_on_picked_or_keys() {
        let plain = [choice("Yes", ""), choice("No", "")];
        let with_about = [
            choice("By weight", "one price list, the parcel is weighed at checkout; needs a weight on all 340 products"),
            choice("One price", "same for every parcel"),
            choice("Own words…", ""),
        ];
        let with_exact = [
            Choice { label: "Yes", about: "", exact: None, ticked: None },
            Choice {
                label: "Yes, always",
                about: "",
                exact: Some("In agy's words: Yes, and always allow in this conversation for commands that start with 'sed -n 130,320p' in /home/shop/cache"),
                ticked: None,
            },
            Choice { label: "No", about: "", exact: None, ticked: None },
        ];
        let with_ticks = [
            Choice { label: "Search page", about: "", exact: None, ticked: Some(true) },
            Choice { label: "Cart", about: "cart totals and rounding across shops", exact: None, ticked: Some(false) },
            Choice { label: "Checkout", about: "the longest, about 40 tests covering shipping and discounts", exact: None, ticked: Some(true) },
        ];
        let starts = |built: &[Row], count: usize| -> Vec<usize> {
            (0..count)
                .map(|i| {
                    let target = Part::Pick((i + 1) as u64);
                    built.iter().position(|r| r.hits.iter().any(|(_, p)| *p == target)).expect("choice row")
                })
                .collect()
        };
        for width in [40usize, 74, 88, 120, 208] {
            for choices in [&plain[..], &with_about[..], &with_exact[..], &with_ticks[..]] {
                let base = rows(&Ask { picked: None, keys: true, ..base_ask(choices) }, width);
                let want = (base.len(), starts(&base, choices.len()));
                let no_send = rows(&Ask { picked: None, keys: true, send: None, ..base_ask(choices) }, width);
                assert_eq!((no_send.len(), starts(&no_send, choices.len())), want, "w={width} send=None");
                for keys in [false, true] {
                    let none = rows(&Ask { picked: None, keys, ..base_ask(choices) }, width);
                    assert_eq!((none.len(), starts(&none, choices.len())), want, "w={width} picked=None keys={keys}");
                    for i in 0..choices.len() {
                        let built = rows(&Ask { picked: Some(i), keys, ..base_ask(choices) }, width);
                        assert_eq!((built.len(), starts(&built, choices.len())), want, "w={width} picked={i} keys={keys}");
                        for row in &built {
                            assert!(row.line.width() <= width, "w={width} got {}", row.line.width());
                        }
                    }
                }
            }
        }
    }
}
