use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Hook {
    pub key: String,
    pub event_name: String,
    pub source_path: PathBuf,
    pub handler_type: String,
    pub command: Option<String>,
    pub matcher: Option<String>,
    pub timeout_sec: u64,
    pub status_message: Option<String>,
    pub additional_context_limit: Option<u64>,
    pub r#async: Option<bool>,
    pub enabled: bool,
    pub is_managed: bool,
    pub current_hash: String,
    pub trust_status: String,
}

impl Hook {
    fn can_approve(&self) -> bool {
        self.enabled
            && !self.is_managed
            && self.handler_type == "command"
            && self.command.as_ref().is_some_and(|s| !s.is_empty())
            && !self.current_hash.is_empty()
            && matches!(self.trust_status.as_str(), "untrusted" | "modified")
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HookApproval {
    pub key: String,
    pub current_hash: String,
}

#[derive(Deserialize)]
struct Inventory {
    data: Vec<Folder>,
}

#[derive(Deserialize)]
struct Folder {
    cwd: PathBuf,
    hooks: Vec<Hook>,
    errors: Vec<Value>,
}

fn inventory(cwd: &Path, result: Value) -> Result<Vec<Hook>, String> {
    let inventory: Inventory = serde_json::from_value(result)
        .map_err(|_| "Codex did not return a supported hook inventory.")?;
    let mut folders = inventory.data.into_iter().filter(|f| f.cwd == cwd);
    let folder = folders
        .next()
        .filter(|f| f.errors.is_empty())
        .ok_or("Codex could not read the hooks for this checkout.")?;
    if folders.next().is_some() {
        return Err("Codex returned more than one inventory for this checkout.".into());
    }
    Ok(folder.hooks)
}

fn selected<'a>(hooks: &'a [Hook], was: &HookApproval) -> Result<&'a Hook, String> {
    let mut matches = hooks.iter().filter(|h| h.key == was.key);
    let one = matches
        .next()
        .filter(|h| h.current_hash == was.current_hash && h.can_approve());
    one.filter(|_| matches.next().is_none())
        .ok_or_else(|| "That hook changed or can no longer be approved. Review it again.".into())
}

/// Run Codex's own inventory and hash-scoped trust update without starting a model turn.
pub fn review_hooks(cwd: &Path, approval: Option<HookApproval>) -> Result<Vec<Hook>, String> {
    let cwd = cwd.canonicalize().map_err(|e| e.to_string())?;
    let mut child = Command::new("codex")
        .arg("app-server")
        .current_dir(&cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start Codex hook review: {e}"))?;
    let result = (|| {
        let mut input = child
            .stdin
            .take()
            .ok_or("Codex did not open its request stream.")?;
        let output = child
            .stdout
            .take()
            .ok_or("Codex did not open its response stream.")?;
        let (send, receive) = mpsc::sync_channel(16);
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Ok(reply) = serde_json::from_str::<Value>(&line)
                    && reply.get("id").is_some()
                    && send.send(reply).is_err()
                {
                    break;
                }
            }
        });
        let mut next = 0;
        let mut write = |value: Value| writeln!(input, "{value}").map_err(|e| e.to_string());
        let mut rpc = |method: &str, params: Value| {
            if method == "initialized" {
                write(json!({"method":method}))?;
                return Ok(Value::Null);
            }
            next += 1;
            write(json!({"id":next,"method":method,"params":params}))?;
            let end = Instant::now() + Duration::from_secs(10);
            loop {
                let reply = receive
                    .recv_timeout(end.saturating_duration_since(Instant::now()))
                    .map_err(|e| format!("Codex did not answer {method}: {e}."))?;
                if reply["id"] != next {
                    continue;
                }
                return match reply.get("error") {
                    Some(error) => Err(format!(
                        "Codex: {}",
                        super::clean(
                            error["message"]
                                .as_str()
                                .unwrap_or("the request was refused"),
                            400
                        )
                    )),
                    None => Ok(reply["result"].clone()),
                };
            }
        };
        rpc(
            "initialize",
            json!({"clientInfo":{"name":"mallee","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}),
        )?;
        rpc("initialized", Value::Null)?;
        let list = |rpc: &mut dyn FnMut(&str, Value) -> Result<Value, String>| {
            inventory(&cwd, rpc("hooks/list", json!({"cwds":[cwd]}))?)
        };
        let Some(approval) = approval else {
            return list(&mut rpc);
        };
        let config = rpc("config/read", json!({"includeLayers":true}))?;
        let version = config["layers"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|l| l["name"]["type"] == "user")
            .and_then(|l| l["version"].as_str())
            .ok_or("Codex could not identify the current user configuration.")?;
        let hooks = list(&mut rpc)?;
        let hook = selected(&hooks, &approval)?;
        let value = json!({(hook.key.clone()):{"trusted_hash":hook.current_hash}});
        rpc(
            "config/batchWrite",
            json!({"edits":[{"keyPath":"hooks.state","mergeStrategy":"upsert","value":value}],
            "expectedVersion":version,"reloadUserConfig":true}),
        )?;
        let now = list(&mut rpc)?;
        if !now.iter().any(|h| {
            h.key == hook.key && h.current_hash == hook.current_hash && h.trust_status == "trusted"
        }) {
            return Err(
                "Codex could not confirm trust for that definition. Review the current hooks."
                    .into(),
            );
        }
        Ok(now)
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}

#[test]
fn approval_matches_one_current_unmanaged_command() {
    let hook = json!({"key":"user/one","eventName":"sessionStart","sourcePath":"/home/.codex/hooks.json",
        "handlerType":"command","command":"printf fixture","timeoutSec":5,"enabled":true,
        "isManaged":false,"currentHash":"sha256:one","trustStatus":"untrusted"});
    let was = HookApproval {
        key: "user/one".into(),
        current_hash: "sha256:one".into(),
    };
    let decode = |value| serde_json::from_value::<Hook>(value).unwrap();
    assert!(selected(&[decode(hook.clone())], &was).is_ok());
    for (field, value) in [
        ("currentHash", json!("sha256:changed")),
        ("isManaged", json!(true)),
        ("enabled", json!(false)),
        ("handlerType", json!("mcpTool")),
        ("command", Value::Null),
    ] {
        let mut changed = hook.clone();
        changed[field] = value;
        assert!(selected(&[decode(changed)], &was).is_err(), "{field}");
    }
    assert!(selected(&[decode(hook.clone()), decode(hook)], &was).is_err());
}
