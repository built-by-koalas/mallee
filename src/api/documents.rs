//! Revision-checked documents share the workspace history used by artifact links.
use crate::{artifacts::Store, design, notes};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Note {
    List,
    Unseen,
    Search {
        words: Vec<String>,
    },
    Read {
        slug: String,
        #[serde(default)]
        peek: bool,
    },
    Version {
        slug: String,
        version: i64,
    },
    Write {
        slug: String,
        base: i64,
        title: Option<String>,
        summary: Option<String>,
        body: String,
        links: Option<Vec<String>>,
    },
    Revert {
        slug: String,
        version: i64,
        base: i64,
    },
    Comment {
        slug: String,
        quote: String,
        #[serde(default)]
        occurrence: u32,
        text: String,
    },
    Comments {
        slug: Option<String>,
    },
    Resolve {
        id: i64,
    },
}

impl Note {
    pub(super) fn execute(self, root: &Path, mine: bool) -> Result<Value, String> {
        let dir = if mine {
            notes::global_dir()
        } else {
            Store::directory(root)?.join("mallee-notes")
        };
        let mut n = notes::Notes::open(&dir)?;
        Ok(match self {
            Self::List => json!(n.list()?),
            Self::Unseen => json!(n.unseen()?),
            Self::Search { words } => json!(n.search(&words)?),
            Self::Read { slug, peek } => {
                let note = n.read(&slug)?.ok_or("Unknown note")?;
                if !peek {
                    n.seen(&slug, note.version)?;
                }
                json!({"note":note,"history":n.history(&slug)?,"comments":n.comments(Some(&slug))?})
            }
            Self::Version { slug, version } => {
                let (title, summary, body, by, at) =
                    n.version(&slug, version)?.ok_or("Unknown note version")?;
                json!({"title":title,"summary":summary,"body":body,"by":by,"at":at,"version":version})
            }
            Self::Write {
                slug,
                base,
                title,
                summary,
                body,
                links,
            } => {
                if base != 0 && n.read(&slug)?.is_none() {
                    return Err("Unknown note".into());
                }
                json!(n.write(&slug, title, summary, body, links, "you", Some(base))?)
            }
            Self::Revert {
                slug,
                version,
                base,
            } => json!(n.revert(&slug, version, "you", Some(base))?),
            Self::Comment {
                slug,
                quote,
                occurrence,
                text,
            } => json!({"id":n.comment_at(&slug,&quote,occurrence,&text,"you")?}),
            Self::Comments { slug } => json!(n.comments(slug.as_deref())?),
            Self::Resolve { id } => {
                n.resolve(id)?;
                Value::Null
            }
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Design {
    List,
    Search {
        words: Vec<String>,
    },
    Read {
        slug: String,
    },
    Editing {
        slug: String,
    },
    Version {
        slug: String,
        version: i64,
    },
    Write {
        slug: String,
        base: i64,
        html: String,
    },
    Frame {
        slug: String,
        base: i64,
        name: String,
        width: u32,
        height: u32,
        x: i64,
        y: i64,
    },
    Comment {
        slug: String,
        base: i64,
        frame: String,
        path: Vec<usize>,
        tags: Vec<Option<String>>,
        text: String,
    },
    Text {
        slug: String,
        base: i64,
        frame: String,
        path: Vec<usize>,
        tags: Vec<Option<String>>,
        seen: String,
        text: String,
    },
    Reply {
        slug: String,
        id: i64,
        text: String,
    },
    Comments {
        slug: Option<String>,
    },
    Resolve {
        id: i64,
    },
}

impl Design {
    pub(super) fn execute(self, root: &Path) -> Result<Value, String> {
        let mut d = design::Designs::open(&Store::directory(root)?.join("mallee-designs"))?;
        match &self {
            Self::Comment {
                slug,
                frame,
                path,
                tags,
                ..
            }
            | Self::Text {
                slug,
                frame,
                path,
                tags,
                ..
            } => {
                let current = d.read(slug)?.ok_or("Unknown design")?;
                design::same_way(&current.html, frame, path, tags)?;
            }
            _ => {}
        }
        Ok(match self {
            Self::List => json!(d.list()?),
            Self::Search { words } => json!(d.search(&words)?),
            Self::Read { slug } => {
                let doc = d.read(&slug)?.ok_or("Unknown design")?;
                json!({"design":doc,"frames":design::frames(&doc.html)?,"comments":d.comments(Some(&slug))?,"history":d.history(&slug)?})
            }
            Self::Editing { slug } => json!(design::editing(
                &slug,
                &d.read(&slug)?.ok_or("Unknown design")?.html,
                &mallee_threads::thread::folders()
            )),
            Self::Version { slug, version } => {
                json!(d.version(&slug, version)?.ok_or("Unknown design version")?)
            }
            Self::Write { slug, base, html } => {
                if base != 0 && d.read(&slug)?.is_none() {
                    return Err("Unknown design".into());
                }
                json!(d.write(&slug, html, "you", Some(base))?)
            }
            Self::Frame {
                slug,
                base,
                name,
                width,
                height,
                x,
                y,
            } => json!(d.add_frame(
                &slug,
                &design::Frame {
                    name,
                    width,
                    height,
                    x,
                    y
                },
                "you",
                base
            )?),
            Self::Comment {
                slug,
                frame,
                path,
                text,
                base,
                ..
            } => json!({"id":d.comment(&slug,&frame,&path,&text,"you",base)?}),
            Self::Text {
                slug,
                frame,
                path,
                seen,
                text,
                base,
                ..
            } => json!(d.set_text(&slug, &frame, &path, &seen, &text, "you", base)?),
            Self::Reply { slug, id, text } => json!({"id":d.reply(&slug,id,&text,"you")?}),
            Self::Comments { slug } => json!(d.comments(slug.as_deref())?),
            Self::Resolve { id } => {
                d.resolve(id)?;
                Value::Null
            }
        })
    }
}
