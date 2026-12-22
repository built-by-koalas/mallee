//! A walk through the factory for screenshots taken from outside.
use super::setup::Field;
use crate::{Shell, relay::Page};
use gpui::Context;
use mallee::factory::Origin;
use std::time::{Duration, Instant};

impl Shell {
    /// `MALLEE_DESKTOP_FACTORY`: steps parted by `;`, each `<step>:<with>`. `page`, `step:<id>`, `check:<name>=<command>`,
    /// `write:<name>` (opens a check's command), `agent:<name>`, `preview` and `save` are Factory's; `new:<words>`,
    /// `workflows` (the menu), `provided`, `workflow:<id>` and `start` New thread's; `run`, `at:<step>` (waits for that
    /// question), `ended`, `option:<n>`, `why:<reason>`, `send`, `log`, `review` and `stop` a run's; `inbox`;
    /// `wait:<ms>`. `shot:<name>` prints that line and holds still for the picture, `do:<name>` for something done outside.
    pub(crate) fn proof_factory(&mut self, cx: &mut Context<Self>) -> bool {
        let Ok(steps) = std::env::var("MALLEE_DESKTOP_FACTORY") else { return false };
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        cx.spawn(async move |_, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(Duration::from_millis(ms));
            wait(2500).await;
            let Some(shell) = cx.update(|cx| crate::shell_window(cx)) else { return };
            for step in steps.split(';').filter(|s| !s.is_empty()) {
                let (step, with) = step.split_once(':').unwrap_or((step, ""));
                let began = Instant::now();
                while matches!(step, "at" | "ended")
                    && !shell
                        .read_with(cx, |s, _| {
                            let mut runs = s.factory.runs.values().flatten();
                            runs.any(|r| if step == "ended" { r.state.over() } else { r.ask.as_ref().is_some_and(|a| a.key.step == with) })
                        })
                        .unwrap_or(true)
                {
                    if began.elapsed() > Duration::from_secs(120) {
                        println!("late {step}:{with}");
                        return;
                    }
                    wait(200).await;
                }
                shell
                    .update(cx, |s, window, cx| {
                        let setup = match &s.page {
                            Some(Page::Factory(v)) => Some(v.clone()),
                            _ => None,
                        };
                        let new = s.new_thread.clone();
                        match step {
                            "page" => s.open_factory(s.project, cx),
                            "step" => setup.expect("Factory").update(cx, |v, cx| v.proof_step(with, None, cx)),
                            "check" => {
                                let set = with.split_once('=').expect("name=command");
                                setup.expect("Factory").update(cx, |v, cx| v.proof_step("test", Some(set), cx));
                            }
                            "write" => setup.expect("Factory").update(cx, |v, cx| v.write_check(with, window, cx)),
                            "agent" => setup.expect("Factory").update(cx, |v, cx| v.choose(Field::Agent, with, cx)),
                            "preview" => setup.expect("Factory").update(cx, |v, cx| v.preview(cx)),
                            "save" => setup.expect("Factory").update(cx, |v, cx| v.proof_save(cx)),
                            "new" => s.open_new_thread(false, with, cx),
                            "workflow" => new.expect("New thread").update(cx, |v, cx| {
                                let from = if with == mallee::factory::REVIEW_ONLY { Origin::BuiltIn } else { Origin::Reviewed };
                                v.pick_workflow(Some((from, with.to_owned())), cx);
                            }),
                            "workflows" => new.expect("New thread").update(cx, |v, cx| v.proof_workflows(cx)),
                            "provided" => new.expect("New thread").update(cx, |v, cx| v.proof_provided(cx)),
                            "start" => new.expect("New thread").update(cx, |v, cx| v.send(cx)),
                            "run" => {
                                let run = s.factory.runs.values().flatten().next().map(super::key).expect("a run");
                                s.select(run, cx);
                            }
                            "option" => s.run_view(cx).expect("a run").update(cx, |v, cx| v.pick(with.parse::<usize>().expect("n") - 1, window, cx)),
                            "why" => s.run_view(cx).expect("a run").update(cx, |v, cx| v.proof_reason(with, cx)),
                            "send" => s.run_view(cx).expect("a run").update(cx, |v, cx| v.send(cx)),
                            "log" | "review" | "stop" => s.run_view(cx).expect("a run").update(cx, |v, cx| v.proof_press(step, cx)),
                            "inbox" => s.toggle_inbox(window, cx),
                            "shot" | "do" => println!("{step} {with}"),
                            "wait" | "at" | "ended" => {}
                            _ => panic!("no step {step}"),
                        }
                    })
                    .ok();
                wait(match step {
                    "wait" => with.parse().expect("ms"),
                    "shot" | "do" => 2500,
                    _ => 900,
                })
                .await;
            }
            println!("done");
        })
        .detach();
        true
    }
}
