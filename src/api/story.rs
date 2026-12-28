//! Stable conversation items shared by local and streaming clients.
use super::{Backend, Result, State, ThreadKey, artifacts, factory, readers, side};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Of {
    Thread(ThreadKey),
    Step {
        run: String,
        step: String,
        attempt: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub name: String,
    pub used_percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub at: i64,
    pub body: Body,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Body {
    You {
        text: String,
        about: Option<About>,
        comments: Vec<Comment>,
        pictures: Vec<Picture>,
    },
    Agent {
        by: String,
        parts: Vec<Part>,
        state: State,
        why: Option<String>,
    },
    Note {
        text: String,
    },
    App {
        name: String,
        text: String,
    },
    Run {
        run: String,
        #[serde(default)]
        title: String,
    },
    Design {
        name: String,
        version: i64,
    },
    Doc {
        name: String,
        version: i64,
    },
    Ask {
        id: String,
        text: String,
        options: Vec<String>,
        answer: String,
        asking: Option<Box<readers::Asking>>,
    },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum Part {
    Text(String),
    Thought(String),
    Did {
        what: String,
        target: String,
        added: u32,
        removed: u32,
        detail: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        todos: Option<Vec<readers::turn::Todo>>,
    },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comment {
    pub file: String,
    pub line: u32,
    pub was: String,
    pub text: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum About {
    Line {
        file: String,
        line: u32,
    },
    Design {
        name: String,
        version: i64,
        mark: String,
    },
    Note {
        name: String,
        line: u32,
    },
}

fn did(t: &readers::Turn, open: bool) -> Part {
    let (plus, minus) = t
        .truncated_patch_totals
        .as_deref()
        .copied()
        .unwrap_or_else(|| {
            let count = |mark| t.patch.lines().filter(|l| l.starts_with(mark)).count() as u64;
            (count('+'), count('-'))
        });
    let detail = [&t.note, &t.patch, &t.output]
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n");
    if t.is_edit() && t.status != "ok" {
        let what = match t.status.as_str() {
            "rejected" => "Rejected edit",
            "interrupted" | "stopped" => "Interrupted edit",
            "error" | "failed" => "Failed edit",
            "returned" => "Attempted edit",
            "" | "pending" if open => "Proposed edit",
            _ => "Edit",
        };
        return Part::Did {
            what: what.into(),
            target: t.file.clone(),
            added: 0,
            removed: 0,
            detail,
            todos: None,
        };
    }
    // The tool request precedes permission. Only its result says what happened.
    let what = match (t.text.strip_prefix("Ran "), t.status.as_str()) {
        (Some(command), "rejected") => format!("Not run: {command}"),
        (Some(command), "interrupted" | "stopped") => format!("Interrupted: {command}"),
        (Some(command), "error" | "failed") => format!("Failed: {command}"),
        (Some(command), "running") => format!("Running {command}"),
        (Some(command), "" | "pending") if open => format!("Proposed command: {command}"),
        (Some(command), "" | "pending") => format!("Command: {command}"),
        _ => t.text.clone(),
    };
    Part::Did {
        what,
        target: t.file.clone(),
        added: plus.min(u32::MAX as u64) as u32,
        removed: minus.min(u32::MAX as u64) as u32,
        detail,
        todos: if t.status == "ok" { t.todos.clone() } else { None },
    }
}

fn transcript(agent: &str, turns: Vec<readers::Turn>, state: State) -> Vec<Item> {
    let mut items: Vec<Item> = vec![];
    let next = turns.len();
    // A new request must not reopen earlier calls whose result was never recorded.
    let open = if matches!(state, State::Working | State::Asks) {
        turns.iter().rposition(|t| matches!(t.kind.as_str(), "asked" | "took")).map_or(0, |i| i + 1)
    } else {
        next
    };
    for (index, t) in turns.into_iter().enumerate() {
        // Turn ordinals survive text growth, unlike a hash of the current reply.
        let id = format!("turn:{index}");
        let at = readers::seconds(&t.at).unwrap_or_default();
        let body = match t.kind.as_str() {
            "asked" => {
                let mut text = t.text;
                let mut pictures = vec![];
                if let Some((words, files)) = crate::web::added::apart(&text) {
                    let found: Option<Vec<_>> = files
                        .iter()
                        .map(|file| {
                            crate::web::added::story_picture(
                                file["id"].as_str()?,
                                file["name"].as_str()?,
                            )
                        })
                        .collect();
                    if let Some(images) = found {
                        text = words;
                        pictures = images
                    }
                }
                let (words, about, comments) = super::composer::unpack(&text);
                Body::You {
                    text: words.into(),
                    about,
                    comments,
                    pictures,
                }
            }
            "question" => Body::Ask {
                id: t.n.to_string(),
                text: t.text,
                options: t.options,
                answer: t.answer,
                asking: t.asking,
            },
            "answer" => {
                let question = t.question.to_string();
                if let Some(answer) = items.iter_mut().rev().find_map(|i| match &mut i.body {
                    Body::Ask { id, answer, .. } if *id == question => Some(answer),
                    _ => None,
                }) {
                    *answer = t.text;
                    continue;
                }
                Body::Note { text: t.text }
            }
            "switch" | "command" | "commit" | "note" | "compacted" => Body::Note { text: t.text },
            "said" | "thought" | "tool" | "did" | "sub" | "took" => {
                let part = match t.kind.as_str() {
                    "said" => Some(Part::Text(t.text)),
                    "thought" => Some(Part::Thought(t.text)),
                    "took" => None,
                    _ => Some(did(&t, index >= open)),
                };
                let end = match t.status.as_str() {
                    "interrupted" | "stopped" => State::Stopped,
                    "failed" if t.kind == "said" => State::Failed,
                    _ => State::Done,
                };
                if let Some(Item {
                    body: Body::Agent { parts, state, .. },
                    ..
                }) = items.last_mut()
                {
                    parts.extend(part);
                    if end != State::Done {
                        *state = end
                    }
                    continue;
                }
                if part.is_none() {
                    continue;
                }
                Body::Agent {
                    by: agent.to_owned(),
                    parts: part.into_iter().collect(),
                    state: end,
                    why: None,
                }
            }
            _ => continue,
        };
        items.push(Item { id, at, body });
    }
    if let Some(last) = items.last_mut() {
        if let Body::Agent { state: s, .. } = &mut last.body {
            if state != State::Idle && state != State::Done {
                *s = state
            }
        } else if matches!(last.body, Body::You { .. }) && state == State::Working {
            let at = last.at;
            items.push(Item {
                id: format!("turn:{}", next),
                at,
                body: Body::Agent {
                    by: agent.to_owned(),
                    parts: vec![],
                    state,
                    why: None,
                },
            });
        }
    }
    items
}

impl factory::app::Job {
    pub(super) fn output(&self, step: &str, number: u32) -> Option<&str> {
        let index = self
            .attempt_outputs
            .get(&format!("{step}:{number}"))
            .or_else(|| {
                let s = self.run.steps.iter().find(|s| s.id == step)?;
                if s.passed && s.attempts.last()?.number == number {
                    self.outputs.get(step)
                } else {
                    None
                }
            })?;
        self.artifacts.get(*index).map(String::as_str)
    }

    fn step_story(&self, step: &str, number: u32) -> Result<Vec<Item>> {
        let task = self
            .factory
            .steps
            .iter()
            .find(|t| t.id == step)
            .ok_or("Unknown step")?;
        let a = self
            .run
            .steps
            .iter()
            .find(|s| s.id == step)
            .and_then(|s| s.attempts.iter().find(|a| a.number == number))
            .ok_or("Unknown attempt")?;
        let id = format!("{}:{step}:{number}", self.run.id);
        let mut items = vec![Item {
            id: format!("{id}:task"),
            at: a.started,
            body: Body::App {
                name: self.factory.title.clone(),
                text: task.text.clone(),
            },
        }];
        for (i, m) in self
            .instructions
            .iter()
            .enumerate()
            .filter(|(_, m)| m.target.step == step && m.target.attempt == number)
        {
            items.push(Item {
                id: format!("{id}:message:{i}"),
                at: a.started,
                body: Body::You {
                    text: m.text.clone(),
                    about: None,
                    comments: vec![],
                    pictures: vec![],
                },
            });
        }
        let state = super::graph::attempt(a, &self.run, super::graph::StepKind::Agent).state;
        let text = self
            .output(step, number)
            .map(str::to_owned)
            .or_else(|| {
                a.ended.is_none()
                    .then(|| self.live_at(step))
                    .flatten()
            })
            .unwrap_or_else(|| a.line.clone());
        items.push(Item {
            id: format!("{id}:reply"),
            at: a.ended.unwrap_or(a.started),
            body: Body::Agent {
                by: task.action.provider().unwrap_or(&task.owner).into(),
                parts: vec![Part::Text(text)],
                state,
                why: None,
            },
        });
        Ok(items)
    }
}

fn page(
    mut items: Vec<Item>,
    before: Option<&str>,
    limit: u16,
    usage: Option<Window>,
) -> Result<(Vec<Item>, bool, Option<Window>)> {
    if let Some(cursor) = before {
        let end = items
            .iter()
            .position(|i| i.id == cursor)
            .ok_or("Unknown story item")?;
        items.truncate(end);
    }
    let start = items.len().saturating_sub(limit as usize);
    Ok((items.split_off(start), start != 0, usage))
}

impl Backend {
    pub fn story(
        &mut self,
        of: &Of,
        before: Option<&str>,
        limit: u16,
    ) -> Result<(Vec<Item>, bool, Option<Window>)> {
        if !side::enabled() {
            return Err("Turn on New layout first.".into());
        }
        if limit == 0 {
            return Err("Choose a positive page size.".into());
        }
        let mut roots = vec![self.root.clone()];
        if self.all {
            roots.push(crate::config_file("agent"));
            roots.extend(
                crate::alone::projects(&crate::config_file("projects"))
                    .into_iter()
                    .map(std::path::PathBuf::from),
            )
        }
        let mut runs = vec![];
        for dir in &roots {
            if crate::notes::repo_dir_in(dir).is_some() {
                runs.extend(factory::runs(dir)?)
            }
        }
        for (_, s) in self.registry.installed()? {
            for job in s.records.into_iter().flat_map(|r| r.runs) {
                if let Of::Step { run, step, attempt } = of
                    && job.run.id == *run
                {
                    return page(job.step_story(step, *attempt)?, before, limit, None);
                }
                runs.push(job.run);
            }
        }
        let key = match of {
            Of::Thread(k) => {
                if !roots.iter().filter_map(|p| p.to_str()).any(|root| {
                    root == k.cwd
                        || crate::session::project_checkouts(root)
                            .iter()
                            .any(|(p, _)| p == &k.cwd)
                }) {
                    return Err("Unknown checkout".into());
                }
                k.clone()
            }
            Of::Step { run, step, attempt } => {
                let r = runs.iter().find(|r| &r.id == run).ok_or("Unknown run")?;
                let sub = r
                    .steps
                    .iter()
                    .find(|s| &s.id == step)
                    .and_then(|s| s.attempts.iter().find(|a| a.number == *attempt))
                    .and_then(|a| a.sub.as_ref())
                    .ok_or("Unknown agent attempt")?;
                ThreadKey {
                    agent: sub.choice.agent.clone(),
                    id: sub.conversation.clone().ok_or("No transcript yet")?,
                    cwd: r.worktree.clone().unwrap_or_else(|| r.root.clone()),
                }
            }
        };
        let c = readers::list(&key.agent, std::slice::from_ref(&key.cwd))
            .into_iter()
            .find(|c| c.agent == key.agent && c.id == key.id && c.cwd == key.cwd);
        let row = self.side(side::group())?.into_iter()
            .find(|r| r.thread.as_ref() == Some(&key) && r.kind == side::Kind::Thread);
        // A startup question can precede the agent's first transcript.
        let Some(c) = c else {
            if before.is_none() && row.is_some_and(|r| r.live_local(&key)) {
                return Ok((Vec::new(), false, None));
            }
            return Err("Unknown thread".into());
        };
        let state = row.and_then(|r| r.state).unwrap_or_default();
        let mut items = transcript(&key.agent, readers::read_checked(&c), state);
        if let Of::Step { run, .. } = of
            && let Some(r) = runs.iter().find(|r| &r.id == run)
            && let Some(item) = items
                .iter_mut()
                .find(|i| matches!(i.body, Body::You { .. }))
            && let Body::You { text, .. } = &item.body
        {
            item.body = Body::App {
                name: r.setup.workflow.title.clone(),
                text: text.clone(),
            };
        }
        for r in runs
            .iter()
            .filter(|r| r.origin_thread.as_ref() == Some(&key))
        {
            items.push(Item {
                id: format!("run:{}", r.id),
                at: r.started,
                body: Body::Run {
                    run: r.id.clone(),
                    title: r.setup.workflow.title.clone(),
                },
            });
        }
        let cwd = Path::new(&key.cwd);
        let dir = artifacts::Store::directory(cwd)?;
        {
            for link in artifacts::Store::existing(cwd)? {
                if !link.belongs_to(&key) {
                    continue;
                }
                let id = super::stamp(&link)?;
                let (at, body) = match link.revision {
                    artifacts::Revision::Design { slug, version } => {
                        let Some(d) = crate::design::Designs::open(&dir.join("mallee-designs"))?
                            .version(&slug, version)?
                        else {
                            continue;
                        };
                        (
                            d.at,
                            Body::Design {
                                name: slug,
                                version,
                            },
                        )
                    }
                    artifacts::Revision::Note { slug, version } => {
                        let Some(v) = crate::notes::Notes::open(&dir.join("mallee-notes"))?
                            .version(&slug, version)?
                        else {
                            continue;
                        };
                        (
                            v.4,
                            Body::Doc {
                                name: slug,
                                version,
                            },
                        )
                    }
                    artifacts::Revision::Picture { .. } => continue,
                };
                items.push(Item { id, at, body })
            }
        }
        items.sort_by_key(|i| i.at);
        let usage = readers::usage::cached_highest(c.agent, &c.account, &c.model).and_then(|l| {
            Some(Window {
                name: l.name,
                used_percent: l.used_percent?,
            })
        });
        page(items, before, limit, usage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn todos_reach_the_story_only_after_a_successful_tool_result() {
        let mut turn = readers::Turn {
            todos: readers::todos("todo", &json!({"todos":[{"content":"Cart","status":"completed"}]})),
            ..Default::default()
        };
        for status in ["", "running", "interrupted", "rejected", "error", "ok"] {
            turn.status = status.into();
            let data = serde_json::to_value(did(&turn, true)).unwrap();
            if status == "ok" {
                assert_eq!(data["data"]["todos"], json!([{"text":"Cart","status":"completed"}]));
            } else {
                assert!(data["data"].get("todos").is_none());
            }
        }
        turn.todos = Some(vec![]);
        assert_eq!(serde_json::to_value(did(&turn, false)).unwrap()["data"]["todos"], json!([]));
    }

    #[test]
    fn a_command_is_not_run_just_because_it_was_requested() {
        for (status, label) in [
            ("", "Proposed command: echo a"),
            ("running", "Running echo a"),
            ("rejected", "Not run: echo a"),
            ("interrupted", "Interrupted: echo a"),
            ("error", "Failed: echo a"),
            ("ok", "Ran echo a"),
        ] {
            let turn = readers::Turn {
                kind: "tool".into(),
                text: "Ran echo a".into(),
                note: "echo a\necho b".into(),
                status: status.into(),
                refused_by_user: status == "rejected",
                ..Default::default()
            };
            let Part::Did { what, detail, .. } = did(&turn, true) else {
                panic!()
            };
            assert_eq!(what, label);
            assert_eq!(detail, turn.note);
        }
    }

    #[test]
    fn only_an_open_turn_can_still_be_waiting_for_a_result() {
        let tool = |status: &str| readers::Turn {
            kind: "tool".into(),
            text: "Ran pwd".into(),
            status: status.into(),
            ..Default::default()
        };
        for (state, expected) in [
            (State::Asks, "Proposed command: pwd"),
            (State::Working, "Proposed command: pwd"),
            (State::Done, "Command: pwd"),
            (State::Idle, "Command: pwd"),
            (State::Stopped, "Command: pwd"),
        ] {
            let asked = readers::Turn { kind: "asked".into(), text: "Next".into(), ..Default::default() };
            let turns = vec![tool(""), asked, tool("returned"), tool("rejected"), tool("")];
            let items = transcript("codex", turns, state);
            let labels: Vec<_> = items.iter()
                .flat_map(|i| match &i.body {
                    Body::Agent { parts, .. } => parts.as_slice(),
                    _ => &[],
                })
                .map(|p| match p {
                    Part::Did { what, .. } => what.as_str(),
                    _ => panic!(),
                })
                .collect();
            assert_eq!(labels, ["Command: pwd", "Ran pwd", "Not run: pwd", expected]);
        }
    }

    #[test]
    fn only_confirmed_edits_count_as_changes() {
        for (status, label, count) in [
            ("rejected", "Rejected edit", 0),
            ("interrupted", "Interrupted edit", 0),
            ("error", "Failed edit", 0),
            ("", "Proposed edit", 0),
            ("returned", "Attempted edit", 0),
            ("ok", "Wrote a +1", 1),
        ] {
            let turn = readers::Turn {
                kind: "tool".into(),
                text: "Wrote a +1".into(),
                status: status.into(),
                patch: "+line".into(),
                ..Default::default()
            };
            let Part::Did { what, added, detail, .. } = did(&turn, true) else {
                panic!()
            };
            assert_eq!((what.as_str(), added, detail.as_str()), (label, count, "+line"));
        }
    }

    #[test]
    fn growing_transcripts_match_a_single_read() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        if std::env::var_os("MALLEE_STORY_FIXTURE").is_none() {
            let tool = dir.join("opencode");
            std::fs::write(&tool, "#!/bin/sh\n/bin/cat \"$HOME/messages\"\n").unwrap();
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .env_clear()
                .env("MALLEE_STORY_FIXTURE", "1")
                .env("HOME", dir)
                .env("PATH", dir)
                .env("XDG_DATA_HOME", dir)
                .env("TMUX_TMPDIR", dir)
                .env("MALLEE_MUX_TMUX_SOCKET", dir.join("s"))
                .current_dir(dir)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        for agent in ["claude", "codex", "pi", "agy", "grok", "opencode"] {
            let file = dir.join(agent);
            let c = readers::Conversation {
                file: file.clone(),
                agent,
                id: "sample".into(),
                cwd: dir.to_string_lossy().into_owned(),
                ..Default::default()
            };
            let write = |text: &str| {
                let mut lines = String::new();
                for (i, role, words) in [(0, "user", "go"), (1, "assistant", text)] {
                    let at = "2026-12-10T10:00:00Z";
                    let message = json!({"role":role,"content":[{"type":"text","text":words}]});
                    let entry = match agent {
                        "claude" => json!({"type":role,"timestamp":at,"message":message}),
                        "pi" => json!({"type":"message","timestamp":at,"message":message}),
                        "agy" => {
                            json!({"step_index":i,"type":if i==0{"USER_INPUT"}else{"PLANNER_RESPONSE"},"source":if i==0{"USER_EXPLICIT"}else{"MODEL"},"content":words})
                        }
                        "grok" => {
                            json!({"method":"session/update","timestamp":1796000000,"params":{"sessionId":"sample","update":{"sessionUpdate":if i==0{"user_message_chunk"}else{"agent_message_chunk"},"content":{"type":"text","text":words}}}})
                        }
                        "codex" => {
                            json!({"timestamp":at,"type":"response_item","payload":{"type":"message","role":role,"content":[{"type":if i==0{"input_text"}else{"output_text"},"text":words}]}})
                        }
                        "opencode" => {
                            std::fs::write("messages",json!({"info":{"id":"sample"},"messages":[{"type":"user","text":"go"},{"type":"assistant","content":[{"type":"text","text":text}]}]}).to_string()).unwrap();
                            return;
                        }
                        _ => unreachable!(),
                    };
                    lines.push_str(&format!("{entry}\n"));
                }
                std::fs::write(&file, lines).unwrap();
            };
            write("one");
            let first = transcript(agent, readers::read_checked(&c), State::Working);
            write("one two");
            let live = transcript(agent, readers::read_checked(&c), State::Done);
            let whole = transcript(agent, readers::read_end(&c, u64::MAX), State::Done);
            assert_eq!(whole, live, "{agent}");
            assert!(
                matches!(&live[..],[Item{body:Body::You{..},..},Item{body:Body::Agent{parts,..},..}] if parts==&[Part::Text("one two".into())]),
                "{agent}: {live:?}"
            );
            assert_eq!(first[1].id, live[1].id);
        }
    }
}
