//! mallee's desktop app: a native gpui window around the same core the terminal app uses.
//! For now one window listing the conversations every agent had in this folder, newest first.
//! Run it from a repository: `cargo run --manifest-path <mallee>/desktop/Cargo.toml`.

use gpui::{
    App, Bounds, Context, SharedString, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
    uniform_list,
};
use mallee::readers::{Conversation, cli::ago, list_all};

struct Threads {
    rows: Vec<SharedString>,
}

/// One line of the list: agent, how long ago, what was asked.
fn row(c: &Conversation) -> SharedString {
    format!("{:<8} {:>4}  {}", c.agent, ago(c.active), c.asked).into()
}

impl Render for Threads {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.rows.is_empty();
        div()
            .size_full()
            .bg(rgb(0x000000))
            .text_color(rgb(0xd0d0d0))
            .font_family("Menlo")
            .text_sm()
            .p_2()
            .when(empty, |d| d.child("No conversations here yet."))
            .child(
                uniform_list(
                    "threads",
                    self.rows.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _window, _cx| {
                        range.map(|i| div().id(i).px_2().child(this.rows[i].clone())).collect()
                    }),
                )
                .h_full(),
            )
    }
}

fn main() {
    let cwd = std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default();
    let rows = list_all(std::slice::from_ref(&cwd)).iter().map(row).collect();
    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(900.), px(600.)), cx);
        cx.open_window(
            WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() },
            move |window, cx| {
                window.set_window_title(&format!("mallee · {cwd}"));
                cx.new(|_| Threads { rows })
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
