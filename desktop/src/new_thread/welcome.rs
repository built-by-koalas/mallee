//! With no project at all (frame `onboarding`): open a folder, see which agents are here and signed in, or ask koala,
//! who needs no folder. Also Open folder itself, which works at any time.
use super::NewThread;
use crate::{OpenFolder, Project, Shell, Theme, icons::{agent_icon, koala_idle}, settings::signed};
use gpui::{App, Context, Div, FontWeight, PathPromptOptions, Role, Stateful, Window, div, prelude::*, px};
use mallee::{alone, config_file};
use std::path::Path;

pub(crate) fn open(_: &OpenFolder, cx: &mut App) {
    if let Some(window) = crate::shell_window(cx) {
        cx.defer(move |cx| drop(window.update(cx, |shell, _, cx| shell.open_folder(cx))));
    }
}

/// `dir`'s project (its repository's main checkout, else the folder), kept as mallee's last opened. The home
/// folder and / are no project: mallee never lists them.
pub(super) fn keep(dir: &Path, home: &Path) -> Result<String, String> {
    let dir = dir.to_str().ok_or("Mallee can't open a folder whose name isn't text.")?;
    let root = alone::project(Path::new(dir));
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
    if [home, Path::new("/")].iter().any(|p| real(p) == real(Path::new(&root))) {
        return Err("That is your home folder or the whole disk. Open one project's folder.".into());
    }
    let file = config_file("projects");
    alone::opened(&file, dir);
    if alone::projects(&file).contains(&root) { Ok(root) } else { Err(format!("Could not write {}.", file.display())) }
}

impl Shell {
    pub(crate) fn open_folder(&mut self, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open".into()) };
        let asked = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let root = match asked.await {
                Ok(Ok(Some(paths))) => {
                    let Some(dir) = paths.into_iter().next() else { return };
                    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
                    cx.background_spawn(async move { keep(&dir, &home) }).await
                }
                Ok(Err(e)) => Err(format!("The folder picker did not open: {e}")),
                Ok(Ok(None)) | Err(_) => return,
            };
            this.update(cx, |shell, cx| match root {
                Ok(root) => shell.show_project(root, cx),
                Err(why) => shell.say(why, cx),
            })
            .ok();
        })
        .detach();
    }

    /// What went wrong, where the person is looking: the thread or the page to start one, in place of any other.
    pub(crate) fn say(&mut self, why: String, cx: &mut Context<Self>) {
        (self.in_notes, self.machines, self.page) = (false, None, None);
        self.leave_designs(cx);
        if self.new_thread.is_none() {
            self.offer_new_thread(cx);
        }
        cx.notify();
        if let Some(page) = &self.new_thread {
            page.update(cx, |v, cx| {
                v.notice = Some(why);
                cx.notify();
            });
        } else if let Some(doc) = &self.document {
            doc.update(cx, |v, cx| v.notice(why, cx));
        }
    }

    /// Opens a project just kept, at once: the sidebar's next reading, some seconds later, has its threads.
    pub(crate) fn show_project(&mut self, root: String, cx: &mut Context<Self>) {
        self.opened = Some(root.clone());
        let Some(mut data) = self.data.take() else { return };
        self.with_opened(&mut data);
        self.project = data.projects.iter().position(|p| p.root == root).unwrap_or(0);
        self.data = Some(data);
        (self.project_folded, self.in_notes) = (false, false);
        (self.earlier, self.hidden_open, self.archived_open) = (false, false, false);
        (self.machines, self.page) = (None, None);
        self.leave_designs(cx);
        self.selected = None;
        // Words written before there was a folder go to its first thread.
        let words = self.new_thread.as_ref().filter(|p| p.read(cx).project.is_empty()).cloned();
        let words = words.map(|p| p.update(cx, |v, _| v.take_words())).unwrap_or_default();
        if words.trim().is_empty() {
            self.open_selected(cx);
        } else {
            self.show_selected(cx);
            self.open_new_thread(false, &words, cx);
        }
    }

    /// A reading that began before the project was kept lacks it: added until one has it.
    pub(crate) fn with_opened(&mut self, data: &mut crate::Catalog) {
        let Some(root) = self.opened.take() else { return };
        if !data.projects.iter().any(|p| p.root == root) {
            // Last, for threads name their project by its place in the list.
            data.projects.push(Project { root: root.clone(), threads: vec![] });
            self.opened = Some(root);
        }
    }
}

fn row(t: &Theme) -> Div {
    div().h(px(44.)).flex().items_center().gap(px(10.)).border_b_1().border_color(t.line).text_size(px(13.5))
}

fn hint(text: String, t: &Theme) -> Div {
    div().min_w_0().truncate().text_size(px(12.5)).text_color(t.t3).child(text)
}

impl NewThread {
    /// What was written, taken; nothing once it is being sent.
    fn take_words(&mut self) -> String {
        if self.starting.is_some() { String::new() } else { std::mem::take(&mut std::mem::take(&mut self.draft).buf.text) }
    }

    fn open_button(&self, t: &Theme) -> Stateful<Div> {
        div()
            .id("open-folder")
            .debug_selector(|| "open-folder".into())
            .role(Role::Button)
            .aria_label("Open Folder…")
            .focusable()
            .tab_stop(true)
            .h(px(32.))
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(7.))
            .bg(t.pri)
            .text_color(t.on_pri)
            .text_size(px(13.5))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .child(icon!("folder", t.on_pri).size(px(13.)))
            .child("Open Folder…")
            .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenFolder), cx))
    }

    /// The agents here, each with whether someone is signed in; then those that could be installed, in one line.
    fn agent_rows(&self, t: &Theme) -> Vec<Div> {
        let Some(agents) = &self.agents else {
            return vec![row(t).child(hint("Looking for agents…".into(), t))];
        };
        let (here, missing): (Vec<_>, Vec<_>) = agents.iter().partition(|a| a.installed);
        let mut rows: Vec<_> = here
            .iter()
            .map(|a| {
                // Signed in on any of its accounts is enough to start.
                let states = || self.accounts.iter().filter(|x| x.agent == a.name).map(signed);
                let state = if states().any(|s| s == Some("Signed in")) {
                    "Signed in".to_owned()
                } else if states().next().is_some() && states().all(|s| s == Some("Not signed in")) {
                    format!("Not signed in · run {} in a terminal", a.name)
                } else {
                    "Installed".to_owned()
                };
                let name = a.name.clone();
                row(t)
                    .debug_selector(move || format!("agent-{name}"))
                    .child(agent_icon(&a.name, 15., t))
                    .child(a.name.clone())
                    .child(hint(state, t))
            })
            .collect();
        if !missing.is_empty() {
            let names = missing.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
            let words = if here.is_empty() { "Install one to start" } else { "Not installed" };
            rows.push(row(t).debug_selector(|| "agents-missing".into()).child(hint(format!("{words}: {names}"), t)));
        }
        rows
    }

    pub(super) fn welcome(&self, window: &Window, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        div()
            .debug_selector(|| "welcome".into())
            .w_full()
            .max_w(px(720.))
            .min_w_0()
            .pt(px(86.))
            .pb(px(16.))
            .child(koala_idle(34., t, cx.reduce_motion()))
            .child(
                div()
                    .mt(px(16.))
                    .text_size(px(22.))
                    .line_height(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Open a folder to start, or ask koala"),
            )
            .child(div().mt(px(6.)).text_size(px(14.5)).line_height(px(21.)).text_color(t.t2).child(format!(
                "Run coding agents on {} or over SSH. No account required.",
                mallee::places::this_host()
            )))
            .child(
                div().mt(px(22.)).flex().items_center().gap(px(12.)).child(self.open_button(t)).child(
                    div().text_size(px(12.)).text_color(t.t3).child(window.keystroke_text_for(&OpenFolder, cx)),
                ),
            )
            .child(
                div().mt(px(28.)).max_w(px(560.)).border_t_1().border_color(t.line).children(self.agent_rows(t)),
            )
    }
}
