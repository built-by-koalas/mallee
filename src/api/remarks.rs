//! Private comments waiting for one thread's next message.
pub use crate::phone_review::picture;
use super::{Backend, Result, ThreadKey, err, review::Finding, story::Comment};
use crate::{alone, files, notes, phone_review, readers};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum RemarkAction {
    Add {
        key: String,
        file: String,
        line: u32,
        text: String,
    },
    Edit {
        id: String,
        text: String,
    },
    Fix {
        finding: String,
    },
    Remove {
        id: String,
    },
    Clear,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Remark {
    pub id: String,
    pub file: String,
    pub line: u32,
    pub was: String,
    pub text: String,
    pub finding: Option<String>,
    pub outdated: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Waiting {
    items: Vec<Remark>,
    adds: BTreeMap<String, String>,
    sent: BTreeMap<String, (String, serde_json::Value)>,
}

pub(super) fn findings(root: &Path) -> Result<Vec<Finding>> {
    if notes::repo_dir_in(root).is_none() {
        return Ok(vec![]);
    }
    let state = mallee_review::Reviews::at(root)
        .checkout_state()
        .map_err(err)?;
    Ok(state
        .iter()
        .flat_map(|s| &s.threads)
        .map(Finding::from)
        .collect())
}

fn lines(root: &Path, path: &str) -> Result<Vec<mallee_review::Row>> {
    let (mut file, len, _) = phone_review::open_checked(root, path)?;
    alone::read_opened_file(&mut file, len, path)
}

fn at(rows: &[mallee_review::Row], line: u32) -> Option<&str> {
    let row = rows.get(line.checked_sub(1)? as usize)?;
    (row.new == Some(u64::from(line))).then_some(row.text.as_str())
}

fn words(text: String) -> Result<String> {
    if text.trim().is_empty() {
        return Err("Write a comment first.".into());
    }
    Ok(text)
}

impl Waiting {
    fn change(&mut self, root: &Path, action: RemarkAction) -> Result<()> {
        match action {
            RemarkAction::Add {
                key,
                file,
                line,
                text,
            } => {
                if key.trim().is_empty() {
                    return Err("Give this comment a key.".into());
                }
                let id =
                    notes::hash(&serde_json::to_vec(&(&key, &file, line, &text)).map_err(err)?);
                if let Some(previous) = self.adds.get(&key) {
                    return if *previous == id {
                        Ok(())
                    } else {
                        Err("That key belongs to another comment.".into())
                    };
                }
                let was = at(&lines(root, &file)?, line)
                    .ok_or("Choose a line first.")?
                    .to_owned();
                self.items.push(Remark {
                    id: id.clone(),
                    file,
                    line,
                    was,
                    text: words(text)?,
                    finding: None,
                    outdated: false,
                });
                self.adds.insert(key, id);
            }
            RemarkAction::Edit { id, text } => {
                let item = self
                    .items
                    .iter_mut()
                    .find(|r| r.id == id)
                    .ok_or("That comment is no longer waiting.")?;
                item.text = words(text)?;
            }
            RemarkAction::Fix { finding } => {
                if self
                    .items
                    .iter()
                    .any(|r| r.finding.as_ref() == Some(&finding))
                {
                    return Ok(());
                }
                let f = findings(root)?
                    .into_iter()
                    .find(|f| f.id == finding && f.state == "open")
                    .ok_or("That finding is no longer open.")?;
                let line = u32::try_from(f.line).map_err(err)?;
                if line == 0 {
                    return Err("Choose a line first.".into());
                }
                let was = match f.outdated {
                    Some(was) => was,
                    None => at(&lines(root, &f.file)?, line)
                        .ok_or("Choose a line first.")?
                        .to_owned(),
                };
                self.items.push(Remark {
                    id: crate::local_http::key().map_err(err)?,
                    file: f.file,
                    line,
                    was,
                    text: f.first,
                    finding: Some(finding),
                    outdated: false,
                });
            }
            RemarkAction::Remove { id } => self.items.retain(|r| r.id != id),
            RemarkAction::Clear => self.items.clear(),
        }
        self.items
            .sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        Ok(())
    }

    fn read(&self, root: &Path) -> Vec<Remark> {
        let mut items = self.items.clone();
        for group in items.chunk_by_mut(|a, b| a.file == b.file) {
            let rows = lines(root, &group[0].file).unwrap_or_default();
            for item in group {
                item.outdated = at(&rows, item.line) != Some(item.was.as_str());
            }
        }
        items
    }
}

impl Backend {
    fn waiting<T>(
        &mut self,
        thread: &ThreadKey,
        work: impl FnOnce(&Path, &mut Waiting) -> Result<(T, bool)>,
    ) -> Result<T> {
        let root = self.checkout_dir(&thread.cwd)?;
        if !crate::wired::running_thread(thread) && !readers::list(&thread.agent, std::slice::from_ref(&thread.cwd))
            .iter()
            .any(|c| c.id == thread.id && c.agent == thread.agent && c.cwd == thread.cwd)
            && !(super::side::enabled() && self.side(super::side::group())?.iter().any(|r| r.live_local(thread)))
        {
            return Err("Unknown thread".into());
        }
        let id = notes::hash(&serde_json::to_vec(thread).map_err(err)?);
        let file = crate::local_http::private("remarks")
            .map_err(err)?
            .join(id)
            .join("waiting.json");
        let _turn = files::turn(&file)?;
        let text = files::read(&file)?;
        let mut waiting = if text.is_empty() {
            Waiting::default()
        } else {
            serde_json::from_str(&text).map_err(err)?
        };
        let (value, save) = work(&root, &mut waiting)?;
        if save {
            files::write(&file, &serde_json::to_string(&waiting).map_err(err)?)?;
        }
        Ok(value)
    }

    pub fn remarks(&mut self, thread: &ThreadKey, action: Option<RemarkAction>) -> Result<Vec<Remark>> {
        self.waiting(thread, |root, waiting| {
            let save = action.is_some();
            if let Some(action) = action {
                waiting.change(root, action)?;
            }
            Ok((waiting.read(root), save))
        })
    }

    // Serialize selection and acceptance per thread so another client cannot send the same ids.
    pub(crate) fn send_remarks(
        &mut self,
        mut message: super::composer::Say,
        send: impl FnOnce(super::composer::Say) -> serde_json::Value,
    ) -> Result<serde_json::Value> {
        let thread = message.thread.clone();
        let key = message.key.clone();
        let digest = notes::hash(&serde_json::to_vec(&message).map_err(err)?);
        let ids = std::mem::take(&mut message.remarks);
        self.waiting(&thread, |_, waiting| {
            if let Some((saved, reply)) = waiting.sent.get(&key) {
                if saved != &digest {
                    return Err("This key was used for another message.".into());
                }
                return Ok((reply.clone(), false));
            }
            let selected: Vec<_> = waiting
                .items
                .iter()
                .filter(|r| ids.contains(&r.id))
                .map(|r| Comment {
                    file: r.file.clone(),
                    line: r.line,
                    was: r.was.clone(),
                    text: r.text.clone(),
                })
                .collect();
            if ids.len() != selected.len() {
                return Err("The waiting comments changed. Check them before sending.".into());
            }
            message.comments.extend(selected);
            let value = send(message);
            let accepted = value.get("result").is_some() && value["result"].get("before").is_none();
            if accepted {
                waiting.sent.insert(key, (digest, value.clone()));
                waiting.items.retain(|r| !ids.contains(&r.id));
            }
            Ok((value, accepted))
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CheckoutDiff {
    pub git: bool,
    pub files: Vec<DiffFile>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DiffFile {
    pub file: String,
    pub change: Option<String>,
    pub from: Option<String>,
    pub blob: Option<String>,
    pub was: Option<String>,
    pub size: Option<u64>,
    pub old_size: Option<u64>,
    pub added: u64,
    pub removed: u64,
    pub rows: Vec<mallee_review::Row>,
    pub folds: Vec<(usize, usize)>,
    pub folded: bool,
    pub cut: bool,
}
