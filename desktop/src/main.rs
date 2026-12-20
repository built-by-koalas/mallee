//! mallee's desktop app: a native gpui window around the same core the terminal app uses.
//! For now one window listing the conversations every agent had in this folder, newest first.
//! Run it from a repository: `cargo run --manifest-path <mallee>/desktop/Cargo.toml`.

use gpui::{
    App, Bounds, Context, QuitMode, SharedString, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
    uniform_list,
};
use mallee::readers::{Conversation, cli::ago, list_all};

pub mod catalog;
pub mod theme;

struct Threads {
    /// None until the conversations are read
    rows: Option<Vec<SharedString>>,
}

/// One line of the list: agent, how long ago, what was asked.
fn row(c: &Conversation) -> SharedString {
    format!("{:<8} {:>4}  {}", c.agent, ago(c.active), c.asked).into()
}

impl Render for Threads {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows.as_deref().unwrap_or_default();
        let note = match &self.rows {
            None => Some("Reading conversations…"),
            Some(r) if r.is_empty() => Some("No conversations here yet."),
            Some(_) => None,
        };
        div()
            .size_full()
            .bg(rgb(0x000000))
            .text_color(rgb(0xd0d0d0))
            .font_family("Menlo")
            .text_sm()
            .p_2()
            .children(note)
            .child(
                uniform_list(
                    "threads",
                    rows.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _window, _cx| {
                        let rows = this.rows.as_deref().unwrap_or_default();
                        range.map(|i| div().id(i).px_2().truncate().child(rows[i].clone())).collect()
                    }),
                )
                .h_full(),
            )
    }
}

fn main() {
    let cwd = std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default();
    gpui_platform::application().with_quit_mode(QuitMode::LastWindowClosed).run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(900.), px(600.)), cx);
        cx.open_window(
            WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() },
            move |window, cx| {
                window.set_window_title(&format!("mallee · {cwd}"));
                cx.new(|cx| {
                    // read off the main thread: opencode's are read through its CLI, which can take seconds
                    let read = cx.background_executor().spawn(async move { list_all(&[cwd]).iter().map(row).collect::<Vec<_>>() });
                    cx.spawn(async move |this, cx| {
                        let rows = read.await;
                        this.update(cx, |t: &mut Threads, cx| {
                            t.rows = Some(rows);
                            cx.notify();
                        })
                        .ok();
                    })
                    .detach();
                    Threads { rows: None }
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_names_agent_and_ask() {
        let c = Conversation { agent: "claude", asked: "fix the build".into(), active: 0, ..Default::default() };
        let r = row(&c);
        assert!(r.starts_with("claude "), "{r}");
        assert!(r.ends_with("  fix the build"), "{r}");
    }
}
