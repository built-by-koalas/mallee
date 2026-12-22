//! System notifications: an agent asked, or its turn ended, while no window of mallee's is in front. Which changes
//! are worth one is `mallee::notify`'s to say; a click opens the thread.
use crate::{Catalog, Shell, Thread, sidebar::Marks};
use gpui::{App, Context, SystemNotification};
use mallee::{
    notify::{self, News},
    sub::State,
};
use std::collections::HashMap;

/// What changed between two readings of the sidebar, as notifications tagged with the thread's pane.
fn since(old: &Catalog, new: &Catalog, marks: &Marks) -> Vec<SystemNotification> {
    fn walk(t: &Thread, sub: bool, muted: bool, was: &HashMap<String, State>, marks: &Marks, posts: &mut Vec<SystemNotification>) {
        // Muting a thread mutes what it started.
        let muted = muted || marks.muted(t);
        let pane = &t.head.pane;
        if !pane.is_empty()
            && let Some(news) = notify::news(was.get(pane).copied(), t.state, sub, muted)
        {
            let agent = if t.head.agent.is_empty() { "The agent" } else { &t.head.agent };
            let body = match news {
                News::Asks => format!("{agent} is waiting on you"),
                News::Finished => format!("{agent} finished"),
                News::Failed => format!("{agent} failed"),
            };
            let title = marks.name(t).to_owned().into();
            posts.push(SystemNotification { tag: pane.clone().into(), title, body: body.into(), actions: vec![] });
        }
        for s in &t.subs {
            walk(s, true, muted, was, marks, posts);
        }
    }
    let mut was = HashMap::new();
    old.each(&mut |t| {
        was.insert(t.head.pane.clone(), t.state);
    });
    let mut posts = vec![];
    walk(&new.koala, false, false, &was, marks, &mut posts);
    for t in new.projects.iter().flat_map(|p| &p.threads) {
        walk(t, false, false, &was, marks, &mut posts);
    }
    posts
}

/// Before any window: who notifies, and a click opening the thread.
pub(crate) fn start(cx: &mut App) {
    cx.set_app_identity("mallee-desktop", "Mallee");
    cx.on_system_notification_response(|response, cx| {
        let Some(window) = cx.windows().iter().find_map(|w| w.downcast::<Shell>()) else { return };
        cx.activate(true);
        window
            .update(cx, |shell, window, cx| {
                window.activate_window();
                if shell.inbox.is_some() {
                    shell.toggle_inbox(window, cx);
                }
                if shell.palette.is_some() {
                    shell.toggle_palette(window, cx);
                }
                // By its pane now: it may have a transcript since.
                let mut key = None;
                if let Some(data) = &shell.data {
                    data.each(&mut |t| {
                        if t.head.pane == response.tag.as_ref() {
                            key = Some(t.key());
                        }
                    });
                }
                if let Some(key) = key {
                    shell.go_thread(None, key, cx);
                    shell.activate_tab(0, cx);
                }
            })
            .ok();
    });
}

impl Shell {
    /// `data` is about to take the place of the reading before it. The first says nothing: it is all old.
    /// ponytail: readings are about 10 s apart, so a turn shorter than that can go unsaid; have the hooks say it if missed.
    pub(crate) fn notify_since(&self, data: &Catalog, cx: &Context<Self>) {
        let Some(old) = self.data.as_ref().filter(|_| cx.active_window().is_none()) else { return };
        let posts = since(old, data, &self.marks);
        if !posts.is_empty() && notify::on() {
            posts.into_iter().for_each(|post| cx.show_system_notification(post));
        }
    }
}

#[cfg(test)]
mod tests;
