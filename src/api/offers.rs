//! Opening an offer is a separate action. Building the list never runs project scripts.
use super::{
    Backend, Result, ThreadKey,
    panes::{Page, Tab},
    story::{Body, Of, Part},
};
use crate::{alone, board, terminal};
use serde::{Deserialize, Serialize};
use std::{env, fs, path::Path};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PaneSide {
    Left,
    Right,
    Review,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Offer {
    pub group: String,
    pub icon: String,
    pub name: String,
    pub note: String,
    pub opens: Opens,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Opens {
    Tab { tab: Tab },
    Agent { provider: String },
    Run { argv: Vec<String> },
    Shell { command: String },
    Remote { machine: String, tool: RemoteTool, route: String },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteTool { Shell, Editor, Workspace }

impl RemoteTool {
    fn name(self) -> &'static str {
        match self { Self::Shell => "shell", Self::Editor => "editor", Self::Workspace => "workspace" }
    }
}

pub(crate) fn route(checkout: &str, name: &str) -> Result<(String, String)> {
    use crate::remote::machine;
    machine::validate_name(name)?;
    let host = machine::target(name)?;
    machine::validate_ssh(&host.ssh)?;
    let folder = machine::folder(checkout, name)?;
    Ok((super::stamp(&(checkout, name, host.ssh, &folder))?, folder))
}

pub(crate) fn editor() -> Option<Vec<String>> {
    for var in ["VISUAL", "EDITOR"] {
        if let Ok(value) = env::var(var)
            && !value.trim().is_empty()
        {
            if Path::new(&value).is_file() {
                return Some(vec![value]);
            }
            return Some(value.split_whitespace().map(String::from).collect());
        }
    }
    ["nvim", "vim", "vi"]
        .into_iter()
        .find(|name| crate::agents::found(name).unwrap_or(false))
        .map(|name| vec![name.into()])
}

fn scripts(dir: &Path) -> Vec<(&'static str, Vec<String>)> {
    let mut out = vec![];
    for (file, runner) in [
        ("package.json", "npm"),
        ("Makefile", "make"),
        ("justfile", "just"),
    ] {
        let path = dir.join(file);
        if !path.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        if file == "package.json" {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text)
                && let Some(map) = json["scripts"].as_object()
            {
                for (name, body) in map {
                    if body.is_string()
                        && !name.starts_with('-')
                        && !name.is_empty()
                        && !name.chars().any(char::is_control)
                    {
                        out.push((file, vec!["npm".into(), "run".into(), name.clone()]));
                    }
                }
            }
        } else {
            // Only literal targets. Evaluating variables or includes can run commands.
            for line in text.lines().filter(|s| !s.starts_with(char::is_whitespace)) {
                let Some((names, rest)) = line.split_once(':') else {
                    continue;
                };
                if rest.starts_with('=') {
                    continue;
                }
                for name in
                    names
                        .split_whitespace()
                        .take(if runner == "just" { 1 } else { usize::MAX })
                {
                    if !name.starts_with(['-', '.'])
                        && name
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"_./-".contains(&c))
                    {
                        out.push((file, vec![runner.into(), name.into()]));
                    }
                }
            }
        }
    }
    out
}

impl Backend {
    pub fn offers(
        &mut self,
        checkout: &str,
        thread: Option<ThreadKey>,
        side: PaneSide,
        words: String,
    ) -> Result<Vec<Offer>> {
        let dir = self.checkout_dir(checkout)?;
        if thread.as_ref().is_some_and(|t| t.cwd != checkout) {
            return Err("Choose a thread in this checkout.".into());
        }
        let folder = dir.file_name().unwrap_or_default().to_string_lossy();
        let mut list = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut add = |group: &str, icon: &str, name: &str, note: &str, opens: Opens| {
            if matches!(&opens, Opens::Tab{tab} if !seen.insert(tab.clone())) {
                return;
            }
            list.push(Offer {
                group: group.into(),
                icon: icon.into(),
                name: name.into(),
                note: note.into(),
                opens,
            });
        };
        if side == PaneSide::Review {
            // Read HEAD into a scratch buffer. Keep the editable file current and use native ]c / [c.
            const DIFF: &str = r#"let s = systemlist(['git','show','HEAD:./'.expand('%:.')]) | if v:shell_error | let s = [] | endif | diffthis | leftabove vnew | setlocal buftype=nofile bufhidden=wipe noswapfile | call setline(1,s) | setlocal nomodifiable | diffthis | wincmd p | diffupdate | autocmd VimResized <buffer> wincmd ="#;
            let mut files: Vec<_> = alone::checkout_changed(&dir).into_iter().collect();
            files.sort();
            for file in files {
                let path = dir.join(&file);
                if !path.is_file() || !path.canonicalize().is_ok_and(|p| p.starts_with(&dir)) {
                    continue;
                }
                let argv = vec!["nvim".into(), "-c".into(), DIFF.into(), "--".into(), file.clone()];
                add("Changes", "±", &file, "Review in nvim", Opens::Run { argv });
            }
            return Ok(list);
        }
        let left = side == PaneSide::Left;
        if left {
            for &name in crate::agents::AGENTS {
                add(
                    "Agents",
                    name,
                    name,
                    &format!("Another agent, in {folder}"),
                    Opens::Agent {
                        provider: name.into(),
                    },
                );
            }
        }
        let editor = editor();
        let page = |page| Opens::Tab {
            tab: Tab::Page { page },
        };
        add(
            "Open",
            "$",
            "Terminal",
            &format!("A shell in {folder}"),
            Opens::Run { argv: vec![] },
        );
        if left {
            if let Some(argv) = editor.clone() {
                add("Open", "$", &argv.join(" "), &folder, Opens::Run { argv });
            }
        } else {
            let git = crate::notes::repo_dir_in(&dir).is_some();
            let mut files = if git {
                alone::checkout_changed(&dir)
                    .into_iter()
                    .collect::<Vec<_>>()
            } else {
                vec![]
            };
            files.sort();
            if git {
                let count = files.len();
                let open = super::remarks::findings(&dir)?.into_iter().filter(|f| f.state == "open").count();
                let mut note = format!("{count} file{}", if count == 1 { "" } else { "s" });
                if open > 0 { note.push_str(&format!(", {open} finding{}", if open == 1 { "" } else { "s" })); }
                add(
                    "Open",
                    "±",
                    "Changes",
                    &note,
                    page(Page::Changes),
                );
            }
            let todo = board::read(&board::file(dir.to_str().ok_or("Invalid checkout")?))
                .iter()
                .filter(|t| !t.done)
                .count();
            add(
                "Open",
                "○",
                "Tasks",
                &format!("{todo} to do"),
                page(Page::Tasks),
            );
            add("Open", "≡", "Docs", "Notes and designs", page(Page::Docs));
            add("Open", "▸", "Files", &folder, page(Page::Files));
            if let Some(t) = thread {
                let (items, _, _) = self.story(&Of::Thread(t), None, u16::MAX)?;
                let mut edited = std::collections::HashSet::new();
                for item in items {
                    match item.body {
                        Body::Run { run, title } => add(
                            "From this thread",
                            "▦",
                            &title,
                            "The run, as a graph",
                            Opens::Tab {
                                tab: Tab::Run { run },
                            },
                        ),
                        Body::Design { name, .. } => add(
                            "From this thread",
                            "⧉",
                            &name,
                            "Design",
                            Opens::Tab {
                                tab: Tab::Design { name: name.clone() },
                            },
                        ),
                        Body::Doc { name, .. } => add(
                            "From this thread",
                            "≡",
                            &name,
                            "Note",
                            Opens::Tab {
                                tab: Tab::Note { name: name.clone() },
                            },
                        ),
                        Body::Agent { parts, .. } => {
                            for part in parts {
                                if let Part::Did {
                                    target,
                                    added,
                                    removed,
                                    what,
                                    ..
                                } = part
                                    && (added > 0
                                        || removed > 0
                                        || what.starts_with("Edit")
                                        || what.starts_with("Write"))
                                {
                                    let path = Path::new(&target);
                                    edited
                                        .insert(path.strip_prefix(&dir).unwrap_or(path).to_owned());
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(editor) = editor {
                    for name in files
                        .into_iter()
                        .filter(|f| edited.contains(Path::new(f)) && dir.join(f).is_file())
                    {
                        let mut argv = editor.clone();
                        argv.extend(["--".into(), name.clone()]);
                        add(
                            "From this thread",
                            "$",
                            &name,
                            &format!("Open in {}", editor[0]),
                            Opens::Run { argv },
                        );
                    }
                }
            }
        }
        if !left && crate::notes::repo_dir_in(&dir).is_some() {
            for host in crate::remote::machine::list().unwrap_or_default() {
                let Ok((route, folder)) = route(checkout, &host.name) else { continue };
                for (label, tool) in [("Terminal", RemoteTool::Shell), ("Editor", RemoteTool::Editor), ("Mallee", RemoteTool::Workspace)] {
                    add("Machines", "$", &format!("{label} on {}",host.name), &folder,
                        Opens::Remote { machine: host.name.clone(), tool, route: route.clone() });
                }
            }
        }
        for (file, argv) in scripts(&dir) {
            add(
                if left { "Open" } else { "From this thread" },
                "$",
                &argv.join(" "),
                &format!("From {file}"),
                Opens::Run { argv },
            );
        }
        Ok(filter(list, words))
    }

    pub fn open_offer(&self, checkout: &str, opens: Opens) -> Result<Tab> {
        let dir = self.checkout_dir(checkout)?;
        let program = match opens {
            Opens::Tab { tab } => return Ok(tab),
            Opens::Agent { provider } => {
                if !crate::agents::AGENTS.contains(&provider.as_str()) {
                    return Err("Choose a known agent.".into());
                }
                return Ok(Tab::Begin {
                    id: crate::local_http::key()?,
                    project: Some(checkout.into()),
                    provider: Some(provider),
                });
            }
            Opens::Remote { machine, tool, route: seen } => {
                use crate::remote::machine as hosts;
                let (expected, folder) = route(checkout, &machine)?;
                if seen != expected { return Err("The machine or folder changed. Choose it again.".into()); }
                let guard = hosts::project_guard(checkout)?;
                let id = crate::local_http::key()?;
                let (host, command) = hosts::repo_command(&machine, &folder,
                    &format!("{guard}; exec mallee api --peer-tab {} {id}",tool.name()))?;
                if super::stamp(&(checkout, &machine, &host.ssh, &folder))? != seen {
                    return Err("The machine changed. Choose it again.".into());
                }
                let mut argv = host.at().prefix();
                argv.splice(1..1, ["-tt".into(), "-e".into(), "none".into()]);
                argv.push(command);
                terminal::remote(&dir, &id, &argv, &format!("{}:{}",machine,tool.name()), &seen)?;
                return Ok(Tab::Terminal { tab: id });
            }
            Opens::Run { argv } => argv,
            Opens::Shell { command } => {
                if command.trim().is_empty() {
                    return Err("Type a command.".into());
                }
                let shell = env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
                vec![
                    "/bin/sh".into(),
                    "-c".into(),
                    r#""$1" -ic "$2"; exec "$1" -i"#.into(),
                    "mallee".into(),
                    shell,
                    command,
                ]
            }
        };
        Ok(Tab::Terminal {
            tab: terminal::launch(&dir, &program)?.id,
        })
    }
}

/// Filter a snapshot while typing. An unmatched command stays inert until OpenOffer.
pub fn filter(mut list: Vec<Offer>, words: String) -> Vec<Offer> {
    let query = words.trim().to_lowercase();
    list.retain(|o| o.name.to_lowercase().contains(&query));
    if list.is_empty() && !query.is_empty() {
        list.push(Offer {
            group: "Open".into(),
            icon: "$".into(),
            name: words.clone(),
            note: "Run it in a terminal".into(),
            opens: Opens::Shell { command: words },
        });
    }
    list
}
