//! Thread links point into the existing history stores. Only pictures have a new payload.
use crate::{
    design::Designs,
    notes::{self, Notes},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
type Result<T> = std::result::Result<T, String>;
fn err(e: impl ToString) -> String {
    e.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Revision {
    Design { slug: String, version: i64 },
    Note { slug: String, version: i64 },
    Picture { digest: String },
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub thread: String,
    pub run: Option<String>,
    pub step: Option<String>,
    pub revision: Revision,
}
impl Link {
    pub(crate) fn belongs_to(&self, thread: &crate::api::ThreadKey) -> bool {
        self.thread == thread.id || self.thread.strip_prefix(&thread.agent)
            .and_then(|rest| rest.strip_prefix(':')) == Some(thread.id.as_str())
    }
}
pub struct Store {
    dir: PathBuf,
    db: Connection,
}
impl Store {
    pub(crate) fn directory(cwd: &Path) -> Result<PathBuf> {
        Ok(match notes::repo_dir_in(cwd) {
            Some(dir) => dir.parent().ok_or("Invalid repository")?.to_owned(),
            None => crate::data_dir().join("workspaces").join(notes::hash(
                cwd.canonicalize()
                    .map_err(err)?
                    .as_os_str()
                    .as_encoded_bytes(),
            )),
        })
    }
    /// Sidebar, snapshot and story reads can race on a fresh project. Only
    /// the first writer should initialize the SQLite store and select WAL.
    pub(crate) fn existing(cwd: &Path) -> Result<Vec<Link>> {
        if !Self::directory(cwd)?.join("mallee-artifacts/links.db").try_exists().map_err(err)? {
            return Ok(vec![]);
        }
        Self::open(cwd)?.list()
    }
    pub fn open(cwd: &Path) -> Result<Self> {
        let dir = Self::directory(cwd)?;
        let db = notes::database(&dir.join("mallee-artifacts"), "links.db")?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS links(body TEXT PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS pictures(id TEXT PRIMARY KEY,data BLOB NOT NULL);",
        )
        .map_err(err)?;
        Ok(Self { dir, db })
    }
    pub fn list(&self) -> Result<Vec<Link>> {
        let mut q = self
            .db
            .prepare("SELECT body FROM links ORDER BY rowid")
            .map_err(err)?;
        q.query_map([], |r| r.get::<_, String>(0))
            .map_err(err)?
            .map(|s| serde_json::from_str(&s.map_err(err)?).map_err(err))
            .collect()
    }
    fn resolve(&self, rev: &Revision) -> Result<String> {
        match rev {
            Revision::Note { slug, version } => Notes::open(&self.dir.join("mallee-notes"))?
                .version(notes::checked(slug)?, *version)?
                .map(|v| v.2),
            Revision::Design { slug, version } => Designs::open(&self.dir.join("mallee-designs"))?
                .version(notes::checked(slug)?, *version)?
                .map(|v| v.html),
            Revision::Picture { digest } => self
                .db
                .query_row("SELECT data FROM pictures WHERE id=?1", [digest], |r| {
                    r.get::<_, Vec<u8>>(0)
                })
                .optional()
                .map_err(err)?
                .map(|v| STANDARD.encode(v)),
        }
        .ok_or_else(|| "Artifact version unavailable".into())
    }
    pub fn read(&self, link: &Link) -> Result<String> {
        let body = serde_json::to_string(link).map_err(err)?;
        if !self
            .db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM links WHERE body=?1)",
                [body],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?
        {
            return Err("Artifact not linked to this thread".into());
        }
        self.resolve(&link.revision)
    }
    pub fn link(&mut self, link: &Link, picture: Option<&str>) -> Result<()> {
        if link.step.is_some() && link.run.is_none()
            || [Some(&link.thread), link.run.as_ref(), link.step.as_ref()]
                .into_iter()
                .flatten()
                .any(|v| v.trim().is_empty() || v.len() > 512 || v.contains(char::is_control))
        {
            return Err("Invalid artifact owner".into());
        }
        let body = serde_json::to_string(link).map_err(err)?;
        let data = match (&link.revision, picture) {
            (Revision::Picture { digest }, Some(encoded)) => {
                if encoded.len() > 8 * 1024 * 1024 {
                    return Err("Picture too large".into());
                }
                let data = STANDARD.decode(encoded).map_err(err)?;
                if notes::hash(&data) != *digest
                    || !matches!(
                        image::guess_format(&data),
                        Ok(image::ImageFormat::Png
                            | image::ImageFormat::Jpeg
                            | image::ImageFormat::WebP)
                    )
                {
                    return Err("Invalid picture".into());
                }
                Some((digest, data))
            }
            (Revision::Picture { .. }, _) | (_, Some(_)) => {
                return Err("Expected picture data only for a picture".into());
            }
            _ => {
                self.resolve(&link.revision)?;
                None
            }
        };
        let tx = self.db.transaction().map_err(err)?;
        if let Some((id, data)) = data {
            tx.execute(
                "INSERT OR IGNORE INTO pictures VALUES(?1,?2)",
                params![id, data],
            )
            .map_err(err)?;
        }
        tx.execute("INSERT OR IGNORE INTO links VALUES(?1)", [body])
            .map_err(err)?;
        tx.commit().map_err(err)
    }
}
#[test]
fn revisions_stay_bound_to_their_owner() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .unwrap()
            .success()
    );
    let mut store = Store::open(root).unwrap();
    let mut notes = Notes::open(&store.dir.join("mallee-notes")).unwrap();
    for body in ["first", "second", "third"] {
        notes
            .write("plan", None, None, body.into(), None, "me", None)
            .unwrap();
    }
    let mut link = Link {
        thread: "one".into(),
        run: None,
        step: None,
        revision: Revision::Note {
            slug: "plan".into(),
            version: 1,
        },
    };
    store.link(&link, None).unwrap();
    let mut store = Store::open(root).unwrap();
    assert_eq!(store.read(&link).unwrap().trim(), "first");
    link.thread = "two".into();
    assert!(store.read(&link).is_err());
    link.revision = Revision::Design {
        slug: "absent".into(),
        version: 3,
    };
    assert!(store.link(&link, None).is_err());
    let data = include_bytes!("icons/claude.png");
    link.revision = Revision::Picture {
        digest: notes::hash(data),
    };
    let b64 = STANDARD.encode(data);
    store.link(&link, Some(&b64)).unwrap();
    assert_eq!(store.read(&link).unwrap(), b64);
    assert_eq!(store.list().unwrap().len(), 2);
}
