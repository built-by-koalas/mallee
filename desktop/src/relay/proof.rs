//! Drives the relay's pages in a proof build, for screenshots and for two apps taking turns. Made-up accounts only.
use super::Shell;
use gpui::{Bounds, Context, IntoElement, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Styled, canvas};
use mallee::relay::ui::Zeroizing;
use std::{collections::BTreeMap, sync::{LazyLock, Mutex}, time::Duration};

static SPOTS: Mutex<BTreeMap<String, Bounds<Pixels>>> = Mutex::new(BTreeMap::new());
/// The made-up account's kit as last shown, to type back.
pub(super) static KIT: LazyLock<Mutex<Zeroizing<String>>> = LazyLock::new(Mutex::default);

/// Remembers where `id` was drawn, laid over it.
pub(super) fn spot(id: &str) -> impl IntoElement + use<> {
    let id = id.to_owned();
    canvas(move |bounds, _, _| { SPOTS.lock().unwrap().insert(id, bounds); }, |_, _, _, _| {}).absolute().inset_0()
}

impl Shell {
    /// `MALLEE_DESKTOP_RELAY`: steps parted by `;`, then `ready` is printed and the window stays up to be photographed
    /// from outside. `account`, `org:<name>`, `share`, `team:<org/thread>`, `click:<button or field>`, `key:<keys>`, `type:<words>`, `secret` (a
    /// made-up password), `kit` (types the shown kit back), `own:<file>` (writes this device's fingerprint),
    /// `read:<file>` (types what a file holds), `touch:<file>`, `await:<file>`, `settle`, `scroll:<pixels>`, `wait:<ms>`.
    pub(crate) fn proof_relay(&mut self, cx: &mut Context<Self>) -> bool {
        let Ok(steps) = std::env::var("MALLEE_DESKTOP_RELAY") else { return false };
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        cx.spawn(async move |_, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(Duration::from_millis(ms));
            wait(2500).await;
            let Some(shell) = cx.update(|cx| crate::shell_window(cx)) else { return };
            let window = gpui::AnyWindowHandle::from(shell);
            for step in steps.split(';').filter(|s| !s.is_empty()) {
                let (step, with) = step.split_once(':').unwrap_or((step, ""));
                eprintln!("proof: {step}{}", if step == "read" { "" } else { with });
                let mut typed = Zeroizing::new(String::new());
                match step {
                    "account" => drop(shell.update(cx, |s, _, cx| s.open_account(cx))),
                    "share" => drop(shell.update(cx, |s, _, cx| s.share(cx))),
                    "team" => drop(shell.update(cx, |s, _, cx| s.open_team(with.to_owned(), cx))),
                    "org" => drop(shell.update(cx, |s, _, cx| s.open_org(with.to_owned(), cx))),
                    "click" => {
                        SPOTS.lock().unwrap().clear();
                        let mut at = None;
                        for _ in 0..200 {
                            // The app's own next frame: one drawn by hand would never reach the screen.
                            window.update(cx, |_, w, _| w.refresh()).ok();
                            wait(50).await;
                            // `invite-devon` finds `invite-devon-<key>` too.
                            at = {
                                let spots = SPOTS.lock().unwrap();
                                let long = || spots.iter().find(|(id, _)| id.strip_prefix(with).is_some_and(|rest| rest.starts_with('-')));
                                spots.get(with).or_else(|| Some(long()?.1)).copied()
                            };
                            if at.is_some() {
                                break;
                            }
                            wait(100).await;
                        }
                        let position = at.unwrap_or_else(|| panic!("no {with}")).center();
                        let (button, modifiers) = (MouseButton::Left, Default::default());
                        let down = MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false };
                        let up = MouseUpEvent { button, position, modifiers, click_count: 1 };
                        window
                            .update(cx, |_, w, cx| {
                                w.dispatch_event(PlatformInput::MouseDown(down), cx);
                                w.dispatch_event(PlatformInput::MouseUp(up), cx);
                            })
                            .ok();
                    }
                    "key" => {
                        let stroke = gpui::Keystroke::parse_with_os(with, cx.update(|cx| cx.platform_info().os));
                        window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke.expect("key"), cx)).ok();
                    }
                    "type" => with.clone_into(&mut typed),
                    "secret" => "a made up password".clone_into(&mut typed),
                    "kit" => {
                        while KIT.lock().unwrap().is_empty() {
                            wait(100).await;
                        }
                        std::mem::swap(&mut typed, &mut KIT.lock().unwrap());
                        wait(500).await;
                    }
                    // Until the page's step is over, or with `in` until signed in.
                    "settle" => {
                        while !shell
                            .read_with(cx, |s, cx| {
                                let me = s.relay.as_ref().is_some_and(|r| r.read(cx).me.is_some());
                                s.page.as_ref().is_none_or(|p| p.settled(cx)) && (with != "in" || me)
                            })
                            .unwrap_or(true)
                        {
                            wait(100).await;
                        }
                    }
                    "read" => std::fs::read_to_string(with).expect("read").trim().clone_into(&mut typed),
                    "own" => {
                        let own = shell.read_with(cx, |s, cx| s.relay.as_ref()?.read(cx).me.as_ref()?.info.fingerprint.clone());
                        std::fs::write(with, own.ok().flatten().expect("own fingerprint")).expect("write");
                    }
                    "touch" => std::fs::write(with, "").expect("touch"),
                    "await" => {
                        while !std::path::Path::new(with).exists() {
                            wait(200).await;
                        }
                    }
                    "scroll" => {
                        let delta = gpui::point(gpui::px(0.), gpui::px(-with.parse::<f32>().expect("pixels")));
                        let event = gpui::ScrollEvent {
                            position: gpui::point(gpui::px(840.), gpui::px(500.)),
                            delta: gpui::ScrollDelta::Pixels(delta),
                            ..Default::default()
                        };
                        window.update(cx, |_, w, cx| w.dispatch_event(PlatformInput::Scroll(event), cx)).ok();
                    }
                    "poke" => {
                        window.update(cx, |_, w, _| w.refresh()).ok();
                    }
                    "wait" => wait(with.parse().expect("ms")).await,
                    _ => panic!("no step {step}"),
                }
                for c in typed.chars() {
                    let stroke = gpui::Keystroke {
                        key: if c == ' ' { "space".into() } else { c.to_string() },
                        key_char: Some(c.to_string()),
                        modifiers: Default::default(),
                    };
                    window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke, cx)).ok();
                }
                wait(150).await;
            }
            println!("ready");
        })
        .detach();
        true
    }
}
