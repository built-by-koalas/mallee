//! System notifications: an agent asked, or its turn ended, while no window of mallee's is in front. Which changes
//! are worth one is `mallee::notify`'s to say; a click opens the thread.
use crate::{Catalog, Shell, Thread, ThreadKey, factory::is_run, sidebar::Marks};
use gpui::{App, Context, SystemNotification, Window};
use mallee::{
    notify::{self, News},
    sub::State,
};
use std::{collections::HashMap, path::Path};

/// A notification, tagged with its thread's pane, and what a click opens: the list it is in and the thread.
type Post = (SystemNotification, Option<String>, ThreadKey);

/// What changed since each pane was last listed.
fn since(was: &HashMap<String, State>, new: &Catalog, marks: &Marks) -> Vec<Post> {
    fn walk(t: &Thread, list: Option<&str>, sub: bool, muted: bool, was: &HashMap<String, State>, marks: &Marks, posts: &mut Vec<Post>) {
        // Muting a thread mutes what it started.
        let muted = muted || marks.muted(t);
        let pane = &t.head.pane;
        let run = is_run(t);
        // A run waiting on an agent of its own: that agent's question is the news.
        let asks_below = run && t.subs.iter().any(|s| s.state == State::Waiting);
        if !pane.is_empty()
            && !asks_below
            && let Some(news) = notify::news(was.get(pane).copied(), t.state, sub, muted)
        {
            let agent = if run { "koala" } else if t.head.agent.is_empty() { "The agent" } else { &t.head.agent };
            let body = match news {
                News::Asks => format!("{agent} is waiting on you"),
                News::Finished => format!("{agent} finished"),
                News::Failed => format!("{agent} failed"),
            };
            let title = marks.name(t).to_owned().into();
            let post = SystemNotification { tag: pane.clone().into(), title, body: body.into(), actions: vec![] };
            posts.push((post, list.map(str::to_owned), t.key()));
        }
        for s in &t.subs {
            walk(s, list, true, muted, was, marks, posts);
        }
    }
    let mut posts = vec![];
    walk(&new.koala, None, false, false, was, marks, &mut posts);
    for p in &new.projects {
        for t in &p.threads {
            walk(t, Some(&p.root), false, false, was, marks, &mut posts);
        }
    }
    posts
}

/// Whether `program` runs from inside an app (`X.app/Contents/MacOS/`), as macOS wants of one that notifies: gpui
/// posts nothing from any other.
pub(crate) fn in_app(program: &Path) -> bool {
    let mut up = program.ancestors().skip(1);
    let mut named = |name: &str| up.next().is_some_and(|dir| dir.ends_with(name));
    named("MacOS") && named("Contents") && up.next().and_then(Path::extension).is_some_and(|e| e == "app")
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
                shell.open_told(response.tag.as_ref(), window, cx);
            })
            .ok();
    });
}

impl Shell {
    /// The thread a notification was of, with nothing over it.
    pub(crate) fn open_told(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.inbox.is_some() {
            self.toggle_inbox(window, cx);
        }
        if self.palette.is_some() {
            self.toggle_palette(window, cx);
        }
        self.leave_menus(window, cx);
        let back = self.close_worktrees(window, cx);
        self.focus_back(back, window, cx);
        // Its pane may have closed since, or have a transcript now.
        let told = self.told.get(tag).cloned();
        let now = told.zip(self.data.as_ref()).and_then(|((list, key), data)| {
            let mut all = std::iter::once(&data.koala).chain(data.projects.iter().flat_map(|p| &p.threads));
            Some((list, all.find_map(|t| t.find(&key))?.key()))
        });
        if let Some((list, key)) = now {
            self.go_thread(list, key, cx);
            self.activate_tab(0, cx);
        }
    }

    /// `data` is about to take the place of the reading before it. The first says nothing: it is all old. A reading can
    /// miss a thread whose transcript is slow to list, so each pane's state is kept until it is listed again.
    /// ponytail: readings are about 10 s apart, so a turn shorter than that can go unsaid; have the hooks say it if missed.
    pub(crate) fn notify_since(&mut self, data: &Catalog, cx: &Context<Self>) {
        let posts = since(&self.states, data, &self.marks);
        data.each(&mut |t| {
            if !t.head.pane.is_empty() {
                self.states.insert(t.head.pane.clone(), t.state);
            }
        });
        if self.data.is_none() || posts.is_empty() || cx.active_window().is_some() || !notify::on() {
            return;
        }
        for (post, list, key) in posts {
            self.told.insert(post.tag.to_string(), (list, key));
            cx.show_system_notification(post);
        }
    }
}

#[cfg(test)]
mod tests;
