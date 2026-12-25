//! One snapshot per opening. Typing never starts a program.
use super::*;
use crate::compose::Composer;
use ratatui::crossterm::event::KeyModifiers;

pub(super) struct List {
    pub(super) right: bool,
    loading: mpsc::Receiver<Result<Vec<Offer>, String>>,
    all: Vec<Offer>,
    rows: Vec<Offer>,
    input: Composer,
    index: usize,
    error: Option<String>,
}

impl List {
    fn filter(&mut self) {
        if !self.all.is_empty() {
            self.rows = mallee::api::offers::filter(self.all.clone(), self.input.text.clone());
            self.index = 0;
        }
    }
}

impl App {
    pub(super) fn list_tabs(&mut self, right: bool) {
        let (tx, loading) = mpsc::channel();
        self.frame.right = right;
        self.frame.picker = Some(List {
            right,
            loading,
            all: vec![],
            rows: vec![],
            input: Composer::default(),
            index: 0,
            error: None,
        });
        self.request_frame(Request::List(if right { OfferSide::Right } else { OfferSide::Left }, tx));
    }

    pub(super) fn poll_tabs(&mut self) {
        let Some(list) = &mut self.frame.picker else {
            return;
        };
        let Ok(reply) = list.loading.try_recv() else {
            return;
        };
        self.session.dirty = true;
        match reply {
            Err(e) => list.error = Some(e),
            Ok(mut rows) => {
                for (icon, name, page) in [
                    ("▸", "Another project", Page::Worktrees),
                    ("⌂", "Another machine", Page::Machines),
                    ("↗", "A thread you have", Page::Agents),
                    ("⌸", "Inbox", Page::Inbox),
                    ("≡", "Notes", Page::Notes),
                    ("▦", "Apps", Page::Apps),
                    ("⧉", "Designs", Page::Designs),
                    ("$", "Jobs, servers", Page::Jobs),
                    ("◷", "Usage", Page::Usage),
                ] {
                    rows.push(Offer {
                        group: "Elsewhere".into(),
                        name: name.into(),
                        icon: icon.into(),
                        note: String::new(),
                        opens: Opens::Tab { tab: Tab::Page { page } },
                    });
                }
                list.all = rows;
                list.filter();
            }
        }
    }

    pub(crate) fn picker_paste(&mut self, words: &str) -> bool {
        if !self.uses_frame() {
            return false;
        }
        let Some(p) = &mut self.frame.picker else {
            return false;
        };
        p.input.insert(words);
        p.filter();
        self.session.dirty = true;
        true
    }

    pub(super) fn picker_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        if self.keys.starts_panes(key) || self.keys.starts_workspace(key) {
            return false;
        }
        if !(key.modifiers - KeyModifiers::SHIFT).is_empty() {
            return true;
        }
        let Some(p) = &mut self.frame.picker else {
            return false;
        };
        self.session.dirty = true;
        match key.code {
            Esc => {
                let right = p.right;
                self.frame.picker = None;
                if right {
                    self.frame.right = false;
                    self.request_frame(Request::Change(Action::Right { open: false }));
                }
            }
            Up => p.index = p.index.saturating_sub(1),
            Down => p.index = (p.index + 1).min(p.rows.len().saturating_sub(1)),
            Enter => {
                let index = p.index;
                self.pick_tab(index)
            }
            Char(c @ '1'..='9') if p.input.text.is_empty() => self.pick_tab(c as usize - '1' as usize),
            edit => {
                p.input.field_key(edit);
                p.filter();
            }
        }
        true
    }

    pub(super) fn pick_tab(&mut self, i: usize) {
        let Some(p) = &self.frame.picker else { return };
        let Some(row) = p.rows.get(i) else { return };
        let opens = row.opens.clone();
        if !self.leave_page() {
            return;
        }
        self.frame.picker = None;
        self.frame.right = false;
        match opens {
            Opens::Tab { tab: Tab::Page { page } } => match page {
                Page::Worktrees => self.leader_key('p'),
                Page::Machines => self.open_places(),
                Page::Agents => self.leader_key('l'),
                Page::Changes => self.leader_key('v'),
                Page::Tasks => self.open_subs(),
                Page::Files => {
                    self.toggle_right();
                    self.select_right(crate::right::Section::Files);
                }
                Page::Docs => self.frame_choose(Target::Tool(Page::Notes)),
                other => self.frame_choose(Target::Tool(other)),
            },
            Opens::Tab { tab } => self.frame_choose(Target::Open(tab)),
            other => {
                self.frame.pending_shell = true;
                self.request_frame(Request::Launch(other));
            }
        }
    }
}

pub(super) fn draw(window: &mut Window, f: &mut Frame, area: Rect) {
    let Some(p) = &window.picker else { return };
    let Rect {
        x,
        y,
        width: w,
        height: h,
    } = area;
    if h < 7 || w < 10 {
        return;
    }
    let field = Rect::new(x + 4, y + 3, w - 6, 1);
    if p.input.text.is_empty() {
        line(f, x + 1, y + 3, 2, "❯", view::home_key());
        let hint = if p.right {
            "Open something, or run a command"
        } else {
            "Start an agent, or run anything, like nvim"
        };
        line(f, field.x, field.y, field.width, hint, view::HOME_META);
        f.set_cursor_position((field.x, field.y));
    } else {
        p.input.draw_field(f, Rect::new(x + 2, field.y, w - 4, 1));
    }
    let mut at = y + 5;
    if p.all.is_empty() {
        line(f, x + 2, at, w - 4, p.error.as_deref().unwrap_or("Loading…"), view::HOME_META);
    }
    let mut group = "";
    let start = (p.index + 1).saturating_sub((h.saturating_sub(7) / 2).max(1) as usize);
    for (i, row) in p.rows.iter().enumerate().skip(start) {
        if row.group != group {
            if at + 1 >= area.bottom() - 1 {
                break;
            }
            group = &row.group;
            line(f, x + 2, at, w - 4, group, view::HOME_META);
            at += 1;
        }
        if at >= area.bottom() - 1 {
            break;
        }
        let number = if p.input.text.is_empty() && i < 9 {
            (i + 1).to_string()
        } else {
            " ".into()
        };
        let sign = if matches!(row.opens, Opens::Agent { .. }) {
            mallee::icons::of(&row.icon).mark
        } else {
            &row.icon
        };
        let name = format!("{number} {sign}  {}", row.name);
        let note = view::cut(&row.note, (w / 2) as usize);
        let end = area.right() - 2 - Span::raw(&note).width() as u16;
        line(
            f,
            x + 1,
            at,
            end - x - 2,
            &name,
            if p.index == i {
                view::home_key().bold()
            } else {
                view::HOME_TEXT
            },
        );
        line(f, end, at, area.right() - end, &note, view::HOME_META);
        window.targets.push((Rect::new(x, at, w, 1), Target::Pick(i)));
        at += 1;
    }
    line(
        f,
        x + 1,
        area.bottom() - 1,
        w - 2,
        if p.right {
            "↑↓ choose  Enter open  Esc back to the agent"
        } else {
            "↑↓ choose  Enter open  Esc close"
        },
        view::HOME_META,
    );
}
