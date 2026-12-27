//! New-layout choices and messages. Delivery still goes through the session's
//! existing ownership checks, upload store, queue and durable send receipts.
use super::{
    Backend, Result, ThreadKey, side,
    story::{About, Comment},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkPlace {
    Own,
    Folder,
    Worktree(String),
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Place {
    pub place: WorkPlace,
    pub name: String,
    pub explanation: String,
    pub blocked: Option<String>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Choices {
    pub choices: Vec<Place>,
    pub last: Option<Selection>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Selection {
    pub place: WorkPlace,
    pub agent: String,
    pub model: String,
}

pub type StartChoices = (Choices, Vec<(String, String)>);

impl Backend {
    /// Resolve a machine-qualified project on the connected desk, without falling back to local choices.
    pub fn remote_choices(&mut self, project: &str) -> Result<StartChoices> {
        use crate::web::{Call, desk::Action};
        use super::{Command, Reply};
        let (machine, root) = project.strip_prefix('@').and_then(|p| p.split_once('/')).ok_or("Choose a machine.")?;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
        loop {
            let action = Action::Request { method: Call::Places, params: Default::default(), key: None };
            let Reply::Desk(answer) = self.execute(Command::Desk { action })? else { return Err("No project list.".into()) };
            let peer = answer["result"]["machines"].as_array().into_iter().flatten().skip(1).find(|m| m["name"] == machine);
            if let Some(m) = peer.filter(|m| m["state"] == "ok" && m["projects"].as_array().is_some_and(|ps| !ps.is_empty())) {
                let folder = m["projects"].as_array().into_iter().flatten().find(|p| p["id"] == root)
                    .ok_or_else(|| format!("{root} is not listed on {machine}."))?;
                let choices: Vec<_> = folder["worktrees"].as_array().into_iter().flatten().filter_map(|t| {
                    let name = t["name"].as_str()?;
                    Some(Place {
                        place: if name.is_empty() { WorkPlace::Folder } else { WorkPlace::Worktree(name.into()) },
                        name: if name.is_empty() { "In the folder itself".into() } else { name.into() },
                        explanation: format!("{machine} · {} · {root}", t["branch"].as_str().unwrap_or_default()),
                        blocked: None,
                    })
                }).collect();
                let mut agents = vec![];
                for a in m["agents"].as_array().into_iter().flatten().filter(|a| a["installed"] == true) {
                    let Some(name) = a["name"].as_str() else { continue };
                    agents.push((name.to_owned(), String::new()));
                    for model in a["models"].as_array().into_iter().flatten().filter_map(|v| v["id"].as_str()) {
                        agents.push((name.to_owned(), model.to_owned()));
                    }
                }
                if choices.is_empty() || agents.is_empty() { return Err(format!("No available checkout or agent on {machine}.")); }
                return Ok((Choices { choices, last: None }, agents));
            }
            if std::time::Instant::now() >= until || peer.is_some_and(|m| m["state"] == "offline" || m["state"] == "old") {
                return Err(format!("Cannot read projects on {machine}. Check the connection. Nothing was sent."));
            }
            self.execute(Command::Desk { action: Action::Next { wait_ms: 500 } })?;
        }
    }

    pub fn places(&self, project: &str) -> Result<Choices> {
        if !side::enabled() {
            return Err("Turn on New layout first.".into());
        }
        let dir = Path::new(project);
        if !dir.is_absolute()
            || !dir.is_dir()
            || (dir != self.root
                && (!self.all
                    || !crate::alone::projects(&crate::config_file("projects"))
                        .iter()
                        .any(|p| p == project)))
        {
            return Err("Choose a listed project.".into());
        }
        let git = crate::notes::repo_dir_in(dir).is_some();
        let mut choices = vec![
            Place {
                place: WorkPlace::Own,
                name: "In its own copy".into(),
                explanation: "Your files stay as they are until you take the changes over.".into(),
                blocked: (!git).then(|| "Its own copy needs git.".into()),
            },
            Place {
                place: WorkPlace::Folder,
                name: "In the folder itself".into(),
                explanation: format!("{project} · Changes apply here immediately."),
                blocked: None,
            },
        ];
        let mut names = std::collections::BTreeMap::new();
        for (path, branch) in crate::session::project_checkouts(project) {
            if path != project {
                let name = crate::home::checkout_name(project, &path);
                names.entry(name).or_insert_with(Vec::new).push((path, branch));
            } else {
                choices[1].explanation = format!("{branch} · {path} · Changes apply here immediately.");
            }
        }
        for (name, trees) in names {
            let (path, branch) = &trees[0];
            choices.push(Place {
                place: WorkPlace::Worktree(name.clone()),
                name: format!("In {name}"),
                explanation: format!("{branch} · {path} · Changes apply here immediately."),
                blocked: (trees.len() != 1 || name.is_empty())
                    .then(|| "Two worktrees have that name.".into()),
            });
        }
        let last = crate::kept::values("new-thread-choices")
            .into_iter()
            .find(|(id, _)| id == &crate::notes::hash(project.as_bytes()))
            .and_then(|(_, v)| serde_json::from_str::<Selection>(&v).ok())
            .filter(|s| {
                choices
                    .iter()
                    .any(|c| c.place == s.place && c.blocked.is_none())
            });
        Ok(Choices { choices, last })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Now,
    Steer,
    AfterTurn,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub pane: String,
    pub pid: u64,
    pub agent: String,
    pub conv: String,
    pub machine: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Say {
    pub key: String,
    pub thread: ThreadKey,
    pub text: String,
    pub about: Option<About>,
    #[serde(default)]
    pub comments: Vec<Comment>,
    #[serde(default)]
    pub remarks: Vec<String>,
    #[serde(default)]
    pub pictures: Vec<String>,
    pub how: How,
    pub step: Option<Step>,
    pub target: Option<Target>,
    pub from: Option<crate::factory::Choice>,
    pub model: Option<crate::factory::Choice>,
    #[serde(default)]
    pub never_asks: bool,
    #[serde(default)]
    pub ends_programs: bool,
    pub goes_on: Option<String>,
    pub again: Option<u64>,
    pub draft: Option<String>,
    pub over: Option<Vec<String>>,
    pub seen: Option<u64>,
    pub done: Option<Vec<String>>,
    pub n: Option<u64>,
}

const CONTEXT: &str = "Mallee context: ";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Context {
    about: Option<About>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    comments: Vec<Comment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    blocks: Vec<usize>,
}

/// The same context suffix for the embedded composer and remote clients.
pub fn pack(mut text: String, about: Option<About>, comments: Vec<Comment>) -> Result<String> {
    if about.is_some() || !comments.is_empty() {
        // Lengths keep multiline comments reversible without giving the agent a second copy in JSON.
        let mut blocks = Vec::new();
        for c in comments {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            let start = text.len();
            text.push_str(&format!("{}:{}\n> {}\n{}", c.file, c.line, c.was, c.text));
            blocks.push(text.len() - start);
        }
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(CONTEXT);
        text.push_str(
            &serde_json::to_string(&Context {
                about,
                comments: vec![],
                blocks,
            })
            .map_err(super::err)?,
        );
    }
    Ok(text)
}

pub fn unpack(text: &str) -> (&str, Option<About>, Vec<Comment>) {
    let (words, last) = text.rsplit_once("\n\n").unwrap_or(("", text));
    if let Some(ctx) = last
        .strip_prefix(CONTEXT)
        .and_then(|v| serde_json::from_str::<Context>(v).ok())
    {
        let mut words = words;
        let mut comments = ctx.comments;
        let legacy = comments.len();
        for len in ctx.blocks.into_iter().rev() {
            let Some((before, block)) = words
                .len()
                .checked_sub(len)
                .and_then(|i| words.split_at_checked(i))
            else {
                return (text, None, vec![]);
            };
            let Some(((file, line), (was, body))) = block
                .split_once("\n> ")
                .and_then(|(head, tail)| Some((head.rsplit_once(':')?, tail.split_once('\n')?)))
            else {
                return (text, None, vec![]);
            };
            let Ok(line) = line.parse() else {
                return (text, None, vec![]);
            };
            comments.push(Comment {
                file: file.into(),
                line,
                was: was.into(),
                text: body.into(),
            });
            words = before.strip_suffix("\n\n").unwrap_or(before);
        }
        comments[legacy..].reverse();
        return (words, ctx.about, comments);
    }
    (text, None, vec![])
}

impl Say {
    pub(crate) fn prepare(self) -> Result<(&'static str, Value)> {
        if !side::enabled() {
            return Err("Turn on New layout first.".into());
        }
        if self.text.trim().is_empty() && self.comments.is_empty() && self.pictures.is_empty() {
            return Err("Write a message or add a comment or picture.".into());
        }
        if self
            .comments
            .iter()
            .any(|c| c.file.trim().is_empty() || c.line == 0 || c.text.trim().is_empty())
        {
            return Err("Each comment needs a file, line and words.".into());
        }
        if self.how != How::Now && self.target.is_none() {
            return Err("Choose a running agent.".into());
        }
        if self
            .target
            .as_ref()
            .is_some_and(|t| t.agent != self.thread.agent || t.conv != self.thread.id)
        {
            return Err("The agent changed. Nothing was sent.".into());
        }
        let text = pack(self.text, self.about, self.comments)?;
        let mut params = json!({"thread":format!("{}:{}",self.thread.agent,self.thread.id),"text":text,"files":self.pictures,
            "target":self.target,"from":self.from,"with":self.model,"steer":self.how==How::Steer,
            "never_asks":self.never_asks,"ends_programs":self.ends_programs,"goes_on":self.goes_on,"again":self.again,
            "draft":self.draft,"over":self.over,"seen":self.seen,"done":self.done,"n":self.n});
        params.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        Ok((
            if self.how == How::AfterTurn {
                "queue"
            } else {
                "say"
            },
            params,
        ))
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Begin {
    pub key: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scoped: bool,
    pub project: String,
    pub place: WorkPlace,
    pub agent: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
    pub text: String,
    #[serde(default)]
    pub pictures: Vec<String>,
}

impl Begin {
    pub(crate) fn prepare(&self, host: &str) -> Result<Value> {
        if let Some(address) = self.project.strip_prefix('@') {
            let (machine, project) = address.split_once('/').ok_or("Choose a remote project.")?;
            if !side::enabled() || !self.scoped || machine == host || machine == "local" || machine.is_empty()
                || !Path::new(project).is_absolute() || project == "/" || !self.pictures.is_empty()
            {
                return Err("Choose a remote project and send text without attachments.".into());
            }
            // Only the owner can validate its registered projects, worktrees and installed agents.
            let tree = match &self.place {
                WorkPlace::Folder => "",
                WorkPlace::Worktree(name) if !name.is_empty() => name,
                _ => return Err("Choose an existing remote checkout.".into()),
            };
            return Ok(json!({"machine":machine,"project":project,"worktree":tree,"agent":self.agent,
                "model":self.model,"effort":self.effort,"text":self.text,"files":[]}));
        }
        let places = Backend::everywhere()?.places(&self.project)?;
        let selected = places
            .choices
            .into_iter()
            .find(|p| p.place == self.place)
            .ok_or("Choose a listed worktree.")?;
        if let Some(reason) = selected.blocked {
            return Err(reason);
        }
        let tree = match &self.place {
            WorkPlace::Own => None,
            WorkPlace::Folder => Some(""),
            WorkPlace::Worktree(name) => Some(name.as_str()),
        };
        Ok(
            json!({"machine":host,"project":self.project,"worktree":tree,"agent":self.agent,
            "model":self.model,"effort":self.effort,"text":self.text,"files":self.pictures}),
        )
    }

    pub(crate) fn remember(self) -> Result<()> {
        if self.project.starts_with('@') { return Ok(()); }
        let selection = Selection {
            place: self.place,
            agent: self.agent,
            model: self.model,
        };
        let value = serde_json::to_string(&selection).map_err(super::err)?;
        crate::kept::set_value(
            "new-thread-choices",
            &crate::notes::hash(self.project.as_bytes()),
            Some(&value),
        )
        .map(drop)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub app: String,
    pub record: String,
    pub target: crate::factory::app::Target,
}

impl Step {
    pub(crate) fn send(self, text: String) -> Result<Value> {
        use crate::{apps, factory::app::Control};
        let mut registry = apps::Registry::open()?;
        registry.act(
            &self.app,
            apps::Action::Agent {
                id: self.record,
                target: self.target,
                command: Control::Message { text },
            },
        )?;
        Ok(json!({"result":{"through":0}}))
    }
}

/// Resolve a slash command without starting a run. The card uses the same
/// app and project that a subsequent GraphOf::Before request will name.
#[derive(Debug, Serialize)]
pub struct StartCard {
    app: String,
    project: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    factory: Option<String>,
    title: String,
    words: String,
    steps: Vec<String>,
}

impl StartCard {
    pub fn of(&self) -> super::graph::GraphOf {
        super::graph::GraphOf::Before {
            app: self.app.clone(), project: self.project.clone(), words: self.words.clone(),
            factory: self.factory.clone(), record: None, branch: None, choice: None,
        }
    }
}

pub fn before(cwd: &str, text: &str) -> Result<Option<StartCard>> {
    let Some(slash) = text.trim_start().strip_prefix('/') else {
        return Ok(None);
    };
    let mut pieces = slash.splitn(2, char::is_whitespace);
    let id = pieces.next().unwrap_or_default();
    if id.is_empty() {
        return Ok(None);
    }
    let words = pieces.next().unwrap_or_default().trim();
    let mut cards = vec![];
    for app in crate::apps::Registry::open()?.list()? {
        for f in &app.factories {
            if f.id == id || app.id == id {
                cards.push(StartCard {
                    app: app.id.clone(), factory: Some(f.id.clone()), project: cwd.into(), title: f.title.clone(),
                    words: words.into(), steps: f.steps.iter().map(|s|s.title.clone()).collect(),
                });
            }
        }
    }
    if crate::notes::repo_dir_in(Path::new(cwd)).is_some() {
        for w in crate::factory::list(Path::new(cwd))?.workflows {
            if w.id == id {
                cards.push(StartCard {
                    app: w.id, factory: None, project: cwd.into(), title: w.title,
                    words: words.into(), steps: w.steps.into_iter().map(|s|s.title).collect(),
                });
            }
        }
    }
    match cards.len() {
        0 if id == "repair" => Err("Repair is not available in this project.".into()),
        0 => Ok(None),
        1 => Ok(cards.pop()),
        _ => Err("Choose the app in the list. More than one has that name.".into()),
    }
}

#[test]
fn comment_blocks_preserve_multiline_text_and_legacy_messages() {
    let comment = |line| Comment {
        file: "café:search.js".into(),
        line,
        was: "return '✓';".into(),
        text: "One\n\nTwo".into(),
    };
    let packed = pack("Read".into(), None, vec![comment(2), comment(3)]).unwrap();
    let (body, _, comments) = unpack(&packed);
    assert_eq!(body, "Read");
    assert_eq!(comments.len(), 2);
    assert_eq!(comments[0].line, 2);
    assert_eq!(comments[1].file, comment(3).file);
    assert_eq!(comments[1].text, comment(3).text);
    let old = "Read\n\nMallee context: {\"about\":null,\"comments\":[{\"file\":\"a\",\"line\":1,\"was\":\"x\",\"text\":\"why\"}]}";
    assert_eq!(unpack(old).2[0].text, "why");
    let broken = "✓\n\nMallee context: {\"blocks\":[1]}";
    assert_eq!(unpack(broken).0, broken);
}
