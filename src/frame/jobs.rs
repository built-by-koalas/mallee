//! The Jobs page owns the checkout's existing job and preview tabs. Only selection is window-local.
use super::*;
use crate::{tabs::Tab as Native, terminals::Act};

impl App {
    fn job_tabs(&self) -> Vec<(Native, String)> {
        let mut tabs = vec![];
        for job in self.checkout_jobs() {
            let id = &job.run.id;
            tabs.push((Native::Job(id.clone()), format!("$ {}", job.run.name)));
            if job.status.live()
                && let Some(port) = self.tabs.ports.get(id)
            {
                tabs.push((Native::Preview(format!("http://localhost:{port}")), format!("Preview :{port}")));
            }
        }
        tabs
    }

    pub(crate) fn show_frame_job(&mut self, tab: Native) {
        self.frame.job = Some(tab);
        self.frame_choose(Target::Tool(Page::Jobs));
    }

    pub(crate) fn frame_job(&self) -> Option<&Native> {
        if self.uses_frame()
            && self.frame.right
            && matches!(current(&self.frame.data.as_ref()?.panes.right), Some(Tab::Page { page: Page::Jobs }))
        {
            self.frame.job.as_ref()
        } else {
            None
        }
    }

    pub(super) fn job_key(&mut self, key: KeyEvent) -> bool {
        if !key.modifiers.is_empty() {
            return false;
        }
        match key.code {
            KeyCode::Left | KeyCode::Right => {
                let tabs = self.job_tabs();
                if let Some(i) = tabs.iter().position(|(t, _)| Some(t) == self.frame.job.as_ref()) {
                    let next = if key.code == KeyCode::Right { i + 1 } else { i + tabs.len() - 1 };
                    self.frame.job = Some(tabs[next % tabs.len()].0.clone());
                }
            }
            KeyCode::Enter if self.frame_job().is_some() => self.term_act(Act::Attach),
            KeyCode::Char('s') if matches!(self.frame_job(), Some(Native::Job(_))) => self.term_act(Act::Stop),
            _ => {}
        }
        self.session.dirty = true;
        true
    }
}

pub(super) fn draw(app: &mut App, f: &mut Frame, area: Rect, front: bool) {
    let Rect { x, y, width: w, height: h } = area;
    let tabs = app.job_tabs();
    if tabs.is_empty() {
        app.frame.job = None;
        line(f, x + 2, y + 3, w - 4, "No jobs in this checkout.", view::HOME_META);
        return;
    }
    let index = tabs.iter().position(|(t, _)| Some(t) == app.frame.job.as_ref()).unwrap_or(0);
    let tab = &tabs[index].0;
    app.frame.job = Some(tab.clone());
    let width = (w - 2).min(24).min((((w - 2) as usize / tabs.len()) as u16).max(16));
    let count = ((w - 2) / width) as usize;
    let start = (index + 1).saturating_sub(count);
    for (i, (t, name)) in tabs.iter().enumerate().skip(start).take(count) {
        let col = x + 1 + (i - start) as u16 * width;
        line(f, col, y + 2, width - 1, name, if i == index { view::home_key().underlined() } else { view::HOME_META });
        app.frame.targets.push((Rect::new(col, y + 2, width, 1), Target::Job(t.clone())));
    }
    let body = Rect::new(x, y + 4, w, h - 5);
    let page = Tab::Page { page: Page::Jobs };
    app.frame.targets.push((body, Target::Open(page.clone())));
    let active = front && app.frame.right;
    let attach = Target::JobAction(tab.clone(), Act::Attach);
    let hint = if let Native::Preview(url) = tab {
        line(f, x + 1, body.y, w - 2, url, view::home_key().underlined());
        if active {
            app.frame.targets.push((Rect::new(x + 1, body.y, (w - 2).min(url.len() as u16), 1), attach.clone()));
        }
        "Enter open in browser"
    } else {
        let start = app.hits.borrow().len();
        app.draw_terminal(f, body, tab);
        app.hits.borrow_mut().truncate(start);
        app.frame.targets.push((Rect::new(body.right() - 1, body.y, 1, 1), Target::Close(page)));
        if active
            && let Native::Job(id) = tab
            && app.tabs.jobs.iter().any(|j| j.run.id == *id && j.status.live())
        {
            app.frame
                .targets
                .push((Rect::new(body.right() - 8, body.y, 4, 1), Target::JobAction(tab.clone(), Act::Stop)));
            line(f, x + 25, y + h - 1, w.saturating_sub(25), "s stop", view::HOME_META);
        }
        "Enter attach"
    };
    line(f, x + 1, y + h - 1, 10, "← → tabs", view::HOME_META);
    line(f, x + 11, y + h - 1, w - 12, hint, view::HOME_META);
    if active {
        app.frame.targets.push((Rect::new(x + 11, y + h - 1, (w - 12).min(hint.len() as u16), 1), attach));
    }
}
