//! A shell owns one tmux pane. Job tabs can read a run, but never accept keyboard input.
mod ansi;
mod pane;
mod wire;

use crate::{Theme, jobs::JobInfo};
use gpui::{
    Context, Div, EventEmitter, FocusHandle, KeyDownEvent, Keystroke, MouseButton, Pixels, Role, ScrollStrategy,
    UniformListScrollHandle, Window, canvas, div, font, prelude::*, px, uniform_list,
};
use mallee::job::Job;
pub(crate) use pane::Checkout;
use pane::{Screen, ShellPane};
use std::{path::Path, sync::mpsc, time::Duration};

const FONT: f32 = 12.5;
const LINE: f32 = 20.;

enum Input {
    Keys(Vec<u8>),
    Size(u16, u16),
    Visible(bool),
    Close,
}

pub(crate) enum Action {
    Stop,
    Split,
    Unsplit,
}

impl EventEmitter<Action> for TerminalView {}

pub(crate) struct TerminalView {
    pub checkout: Checkout,
    pub job: Option<JobInfo>,
    pub split: bool,
    focus: FocusHandle,
    focus_on_open: bool,
    visible: bool,
    input: mpsc::Sender<Input>,
    rows: Vec<ansi::Row>,
    scroll: UniformListScrollHandle,
    cursor: Option<(usize, usize)>,
    ended: bool,
    error: Option<String>,
    size: (u16, u16),
}

fn keys(key: &Keystroke) -> Option<Vec<u8>> {
    let m = key.modifiers;
    if m.platform || m.function && key.key.len() == 1 {
        return None;
    }
    let k = key.key.as_str();
    if m.control {
        let c = match k {
            "space" | "@" | "2" => 0,
            "[" | "3" => 27,
            "\\" | "4" => 28,
            "]" | "5" => 29,
            "^" | "6" => 30,
            "_" | "-" | "7" => 31,
            "?" | "8" => 127,
            _ if k.len() == 1 && k.as_bytes()[0].is_ascii_alphabetic() => k.as_bytes()[0] & 31,
            _ => return None,
        };
        return Some(vec![c]);
    }
    Some(
        match k {
            "enter" => "\r",
            "backspace" => "\x7f",
            "escape" => "\x1b",
            "tab" if m.shift => "\x1b[Z",
            "tab" => "\t",
            "space" => " ",
            "up" => "\x1b[A",
            "down" => "\x1b[B",
            "right" => "\x1b[C",
            "left" => "\x1b[D",
            "home" => "\x1b[H",
            "end" => "\x1b[F",
            "pageup" => "\x1b[5~",
            "pagedown" => "\x1b[6~",
            "delete" => "\x1b[3~",
            _ => key.key_char.as_deref().or_else(|| (k.chars().count() == 1).then_some(k))?,
        }
        .as_bytes()
        .to_vec(),
    )
}

fn run(
    checkout: &Checkout,
    job: Option<&Job>,
    recv: mpsc::Receiver<Input>,
    send: &async_channel::Sender<Result<Screen, String>>,
) -> Result<(), String> {
    let mut shell = if job.is_none() { Some(ShellPane::open(checkout)?) } else { None };
    let interval = Duration::from_millis(match job {
        None => 40,
        Some(_) if checkout.machine.is_some() => 1000,
        _ => 250,
    });
    let mut visible = true;
    let mut previous = String::new();
    loop {
        if visible {
            let screen = match (&mut shell, job) {
                (Some(sh), _) => sh.read()?,
                (_, Some(job)) => Some(pane::job_screen(checkout, job)?),
                _ => unreachable!(),
            };
            if let Some(screen) = screen
                && (shell.is_some() || screen.ended || screen.text != previous)
            {
                let ended = screen.ended;
                if job.is_some() {
                    previous.clone_from(&screen.text);
                }
                if send.send_blocking(Ok(screen)).is_err() || ended {
                    break;
                }
            }
        }
        let msg = if visible {
            match recv.recv_timeout(interval) {
                Ok(msg) => msg,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else if let Ok(msg) = recv.recv() {
            msg
        } else {
            break;
        };
        let mut keys = Vec::new();
        for msg in std::iter::once(msg).chain(recv.try_iter()) {
            match msg {
                Input::Close => return Ok(()),
                Input::Visible(shown) => visible = shown,
                Input::Keys(bytes) => keys.extend(bytes),
                Input::Size(cols, rows) => {
                    if let Some(sh) = &shell {
                        sh.resize(cols, rows)?;
                    }
                }
            }
        }
        if let Some(sh) = &shell {
            sh.send(&keys)?;
        }
    }
    Ok(())
}

impl TerminalView {
    pub fn new(checkout: Checkout, job: Option<JobInfo>, cx: &mut Context<Self>) -> Self {
        let (input, recv) = mpsc::channel();
        let (send, frames) = async_channel::bounded(2);
        let (finish, done) = async_channel::bounded::<()>(1);
        let here = checkout.clone();
        let run_job = job.as_ref().map(|j| j.job.clone());
        std::thread::spawn(move || {
            if let Err(e) = run(&here, run_job.as_ref(), recv, &send) {
                let _ = send.send_blocking(Err(e));
            }
            drop(finish);
        });
        cx.on_app_quit(move |view, _| {
            let _ = view.input.send(Input::Close);
            let done = done.clone();
            async move {
                let _ = done.recv().await;
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(result) = frames.recv().await {
                if this
                    .update(cx, |view, cx| {
                        match result {
                            Ok(screen) => {
                                let follow = view.scroll.is_scrolled_to_end() != Some(false);
                                view.rows = ansi::rows(&screen.text);
                                view.cursor = screen.cursor;
                                view.ended = screen.ended;
                                if follow {
                                    view.tail();
                                }
                            }
                            Err(error) => view.error = Some(error),
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            checkout,
            job,
            split: false,
            focus: cx.focus_handle(),
            focus_on_open: true,
            visible: true,
            input,
            rows: vec![],
            scroll: UniformListScrollHandle::default(),
            cursor: None,
            ended: false,
            error: None,
            size: (0, 0),
        }
    }

    pub fn show(&mut self, visible: bool, focus: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            self.focus_on_open = visible && focus;
            let _ = self.input.send(Input::Visible(visible));
            cx.notify();
        }
    }

    fn tail(&self) {
        if let Some(i) = self.count().checked_sub(1) {
            self.scroll.scroll_to_item(i, ScrollStrategy::Bottom);
        }
    }

    /// A live shell types what is pressed. A job's log, an ended shell and an error only show text.
    fn takes_input(&self) -> bool {
        self.job.is_none() && !self.ended && self.error.is_none()
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.takes_input() || !self.visible || !self.focus.is_focused(window) {
            return;
        }
        let stroke = &event.keystroke;
        let m = stroke.modifiers;
        // Off macOS, ctrl-shift-c and ctrl-shift-v are copy and paste, never ^C and ^V. There is no selection to copy yet.
        if !cfg!(target_os = "macos") && m.control && m.shift && matches!(stroke.key.as_str(), "c" | "v") {
            cx.stop_propagation();
            if stroke.key == "v"
                && let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
            {
                self.write(text.into_bytes());
            }
            return;
        }
        if let Some(bytes) = keys(stroke) {
            cx.stop_propagation();
            self.write(bytes);
        }
    }

    fn write(&self, bytes: Vec<u8>) {
        self.tail();
        let _ = self.input.send(Input::Keys(bytes));
    }

    fn count(&self) -> usize {
        self.rows.len() + usize::from(self.job.is_some()) + usize::from(self.error.is_some() || self.ended)
    }

    fn header(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let host = self.checkout.host();
        let cwd = &self.checkout.cwd;
        let home = std::env::var("HOME").unwrap_or_default();
        let folder = if self.checkout.machine.is_none()
            && !home.is_empty()
            && let Ok(p) = Path::new(cwd).strip_prefix(home)
        {
            format!("~/{}", p.display())
        } else {
            cwd.clone()
        };
        let shell = if self.checkout.machine.is_some() {
            "ssh".into()
        } else {
            Path::new(&pane::login_shell()).file_name().unwrap_or_default().to_string_lossy().into_owned()
        };
        let job = self.job.as_ref();
        let label = job.map_or_else(|| format!("shell  ·  {shell}"), |j| format!("{}  ·  job", j.job.run.name));
        let address = job.and_then(|j| j.port).map_or(folder, |port| format!(":{port}"));
        let hover = t.hov;
        div()
            .h(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .border_b_1()
            .border_color(t.line)
            .text_size(px(12.))
            .text_color(t.t3)
            .child(icon!("term", t.t3).size(px(12.)))
            .child(div().flex_none().child(label))
            .when_some(job, |bar, j| {
                bar.child("·").child(
                    div().flex_none().text_color(if j.failed() { t.delt } else { t.t3 }).child(j.job.status.label()),
                )
            })
            .child(div().flex_1().min_w_0().truncate().child(format!("·  {host}  ·  {address}")))
            .when(job.is_some_and(|j| j.job.status.live()) && !self.ended && self.error.is_none(), |bar| {
                bar.child(
                    div()
                        .id("job-stop")
                        .debug_selector(|| "job-stop".into())
                        .role(Role::Button)
                        .aria_label("Stop job")
                        .px(px(5.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Action::Stop)))
                        .child("Stop"),
                )
            })
            .child(
                div()
                    .id("terminal-split")
                    .debug_selector(|| "terminal-split".into())
                    .role(Role::Button)
                    .aria_label(if self.split { "Close split" } else { "Split terminal" })
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .px(px(4.))
                    .h(px(22.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(
                        cx.listener(|this, _, _, cx| cx.emit(if this.split { Action::Unsplit } else { Action::Split })),
                    )
                    .when(self.split, |b| b.child(icon!("x", t.t3).size(px(12.))))
                    .when(!self.split, |b| b.child(icon!("split", t.t3).size(px(12.))).child("Split")),
            )
    }

    fn line(&self, i: usize, cell: Pixels, t: &Theme) -> Div {
        let row = div().relative().h(px(LINE)).whitespace_nowrap();
        if let Some(j) = &self.job
            && i == 0
        {
            let run = &j.job.run;
            return row.text_color(t.t3).child(format!("$ mallee run {} -- {} …", run.name, run.program));
        }
        let i = i - usize::from(self.job.is_some());
        if let Some(content) = self.rows.get(i) {
            return row.child(content.styled(t)).when_some(self.cursor.filter(|&(_, y)| y == i), |row, (x, _)| {
                row.child(div().absolute().left(cell * x as f32).top(px(2.5)).w(cell).h(px(15.)).bg(t.t1.opacity(0.8)))
            });
        }
        if let Some(message) = &self.error {
            return row.text_color(t.delt).child(message.clone());
        }
        if let Some(j) = &self.job {
            return row.text_color(j.color(t)).child(format!(
                "{} {} {}",
                j.symbol(),
                j.job.run.name,
                j.job.status.label()
            ));
        }
        row.text_color(t.t3).child("Shell exited")
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.focus_on_open) {
            window.focus(&self.focus, cx);
        }
        let family = crate::theme::mono(cx);
        let fonts = cx.text_system();
        let cell = fonts.advance(fonts.resolve_font(&font(family)), px(FONT), 'M').map(|a| a.width).unwrap_or(px(7.5));
        let view = cx.weak_entity();
        let list = uniform_list(
            "terminal-lines",
            self.count(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let t = cx.global::<Theme>();
                range.map(|i| this.line(i, cell, t)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let size = self.size;
        let t = cx.global::<Theme>();
        div()
            .id("terminal")
            .debug_selector(|| "terminal".into())
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(t.code)
            .when(self.takes_input(), |d| d.key_context("Terminal"))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_action(cx.listener(
                |this, _: &crate::Next, _, cx| {
                    if this.job.is_none() { this.write(vec![9]) } else { cx.propagate() }
                },
            ))
            .on_action(cx.listener(
                |this, _: &crate::Previous, _, cx| {
                    if this.job.is_none() { this.write(b"\x1b[Z".to_vec()) } else { cx.propagate() }
                },
            ))
            .child(self.header(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .py(px(10.))
                    .px(px(16.))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)))
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .overflow_hidden()
                            .font_family(family)
                            .text_size(px(FONT))
                            .line_height(px(LINE))
                            .text_color(t.t1)
                            .child(list)
                            .when(self.job.is_none(), |body| {
                                body.child(
                                    canvas(
                                        |_, _, _| (),
                                        move |bounds, _, _, cx| {
                                            let cols = (bounds.size.width / cell).floor().clamp(2., 1000.) as u16;
                                            let rows = (bounds.size.height / px(LINE)).floor().clamp(1., 500.) as u16;
                                            if (cols, rows) != size {
                                                view.update(cx, |this, _| {
                                                    this.size = (cols, rows);
                                                    let _ = this.input.send(Input::Size(cols, rows));
                                                })
                                                .ok();
                                            }
                                        },
                                    )
                                    .absolute()
                                    .size_full(),
                                )
                            }),
                    ),
            )
    }
}

#[cfg(test)]
mod tests;
