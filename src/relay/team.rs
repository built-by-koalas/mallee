//! Keep the relay's person-only checks, local device and pinned remote handling.
use super::{keychain, not_for_an_agent, org, remote, share};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Threads,
    Remotes,
    Show,
    Review {
        body: String,
    },
    Post {
        body: String,
        code: String,
    },
    Drafts,
    Drop {
        id: String,
    },
    Handoff {
        seq: i64,
        agent: String,
        provider: Option<String>,
    },
    Sync,
    Presence,
    Membership,
    Confirm {
        epoch: u32,
        head: String,
    },
    Admit {
        codes: Vec<String>,
    },
}

impl Action {
    pub(crate) fn execute(self, log: Option<String>) -> Result<Value, String> {
        let root = crate::data_dir();
        if matches!(self, Self::Remotes) {
            return Ok(json!(remote::load(&root)?.into_keys().collect::<Vec<_>>()));
        }
        if matches!(self, Self::Threads) {
            return Ok(json!(keychain::load_with_device(&root)?.threads(&root)?));
        }
        let log = log
            .filter(|s| org::valid_log(s))
            .ok_or("Expected team/thread")?;
        let (team, thread) = log.split_once('/').ok_or("Expected team/thread")?;
        let verb = match self {
            Self::Show => "show",
            Self::Review { .. } => "review",
            Self::Post { .. } => "post",
            Self::Handoff { .. } => "handoff",
            Self::Drafts => "drafts",
            Self::Drop { .. } => "drop",
            _ => {
                // These relay operations manage their own transport and write JSON lines or a receipt to stdout.
                let mut cmd =
                    std::process::Command::new(crate::executable().map_err(|e| e.to_string())?);
                cmd.arg("relay");
                let lines = matches!(self, Self::Presence | Self::Membership);
                match self {
                    Self::Sync => {
                        cmd.args(["sync", &log]);
                    }
                    Self::Presence => {
                        cmd.args(["presence", &log]);
                    }
                    Self::Membership => {
                        cmd.args(["membership", "list", team, thread]);
                    }
                    Self::Confirm { epoch, head } if !head.is_empty() && !head.starts_with('-') => {
                        cmd.args([
                            "membership",
                            "confirm",
                            team,
                            thread,
                            &epoch.to_string(),
                            &head,
                        ]);
                    }
                    Self::Admit { codes }
                        if !codes.is_empty()
                            && codes.iter().all(|s| !s.is_empty() && !s.starts_with('-')) =>
                    {
                        cmd.args(["membership", "rotate", team, thread, "--admit"])
                            .args(codes);
                    }
                    _ => return Err("Missing membership confirmation".into()),
                }
                if remote::load(&root)?.contains_key(team) {
                    cmd.args(["--remote", team]);
                }
                let out = cmd.output().map_err(|e| e.to_string())?;
                if !out.status.success() {
                    return Err(String::from_utf8_lossy(&out.stderr).trim().into());
                }
                let text = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
                if lines {
                    return text
                        .lines()
                        .map(serde_json::from_str)
                        .collect::<Result<Vec<Value>, _>>()
                        .map(Value::Array)
                        .map_err(|e| e.to_string());
                }
                return Ok(Value::String(text.trim().into()));
            }
        };
        not_for_an_agent(&root, &[verb, &log])?;
        let s = keychain::load_with_device(&root)?;
        Ok(match self {
            Self::Show => {
                let reader = s.reader(&root, &log)?;
                s.mark_read(&root, &reader)?;
                json!(reader)
            }
            Self::Review { body } => json!(s.review(&root, &log, body.as_bytes())?),
            Self::Post { body, code } => {
                share::by_hand(&s.client(&root, &log)?, &log, body.as_bytes())?;
                json!(s.post_reviewed(&root, &log, &code, body.as_bytes())?)
            }
            Self::Drafts => json!(s.drafts(&root, &log)?),
            Self::Drop { id } => {
                s.drop_held(&root, &log, &id)?;
                Value::Null
            }
            Self::Handoff {
                seq,
                agent,
                provider,
            } => json!(s.handoff(&root, &log, seq, &agent, provider.as_deref(), None)?),
            _ => unreachable!(),
        })
    }
}
