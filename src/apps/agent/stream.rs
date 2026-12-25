//! Only assistant text reaches the preview. The provider's final message is authoritative.
use super::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::process::{ChildStdin, ChildStdout};
use std::sync::mpsc::SyncSender;

pub(super) enum Update {
    Text(String),
    Reset,
    Done(Result<String>),
}

pub(super) fn read(
    output: ChildStdout,
    mut input: Option<ChildStdin>,
    prompt: String,
    model: Option<String>,
    tx: &SyncSender<Update>,
) -> Result<String> {
    let codex = input.is_some();
    let mut send = |v: Value| {
        let stdin = input.as_mut().ok_or("Missing Codex input")?;
        writeln!(stdin, "{v}").map_err(err)
    };
    if codex {
        send(
            json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"mallee","version":crate::VERSION}}}),
        )?;
    }
    let mut message = None;
    let mut answer = None;
    let mut reader = BufReader::new(output);
    loop {
        let mut line = String::new();
        (&mut reader)
            .take(2_097_152)
            .read_line(&mut line)
            .map_err(err)?;
        if !line.ends_with('\n') {
            return Err("Incomplete agent response".into());
        }
        let v: Value = serde_json::from_str(&line).map_err(err)?;
        let delta = if !codex {
            match v["type"].as_str() {
                Some("result") => return claude_reply(serde_json::from_value(v).map_err(err)?),
                Some("stream_event") if v["event"]["delta"]["type"] == "text_delta" => {
                    v["event"]["delta"]["text"].as_str()
                }
                _ => None,
            }
        } else {
            let p = &v["params"];
            if v.get("error").is_some() || (v.get("id").is_some() && v.get("method").is_some()) {
                return Err("Codex rejected the turn or requested a tool".into());
            }
            match (v["id"].as_u64(), v["method"].as_str()) {
                (Some(1), _) => {
                    send(json!({"method":"initialized"}))?;
                    send(json!({"id":2,"method":"thread/start","params":{
                        "model":model,"ephemeral":true,"sandbox":"read-only","approvalPolicy":"never",
                        "config":{"web_search":"disabled","mcp_servers":{},"project_doc_max_bytes":0}
                    }}))?;
                }
                (Some(2), _) => {
                    let id = v["result"]["thread"]["id"]
                        .as_str()
                        .ok_or("Missing Codex thread")?;
                    send(
                        json!({"id":3,"method":"turn/start","params":{"threadId":id,"input":[{"type":"text","text":prompt}]}}),
                    )?;
                }
                (_, Some("item/started")) if p["item"]["type"] == "agentMessage" => {
                    answer = None;
                    message = p["item"]["id"].as_str().map(str::to_owned);
                    tx.send(Update::Reset).map_err(err)?;
                }
                (_, Some("item/completed")) if p["item"]["type"] == "agentMessage" => {
                    answer = p["item"]["text"].as_str().map(str::to_owned);
                }
                (_, Some("turn/completed")) => {
                    return answer
                        .filter(|_| p["turn"]["status"] == "completed")
                        .ok_or("Codex turn failed".into());
                }
                _ => {}
            }
            if v["method"] == "item/agentMessage/delta"
                && message.is_some()
                && p["itemId"].as_str() == message.as_deref()
            {
                p["delta"].as_str()
            } else {
                None
            }
        };
        if let Some(text) = delta {
            tx.send(Update::Text(text.to_owned())).map_err(err)?;
        }
    }
}

// Bound the display backlog when several words arrive in one packet.
pub(super) fn publish(
    file: &mut fs::File,
    rx: std::sync::mpsc::Receiver<Update>,
    mut current: impl FnMut() -> bool,
) -> Result<String> {
    use std::sync::mpsc::RecvTimeoutError;
    let start = Instant::now();
    let mut check = start;
    let mut frame = start;
    let mut buffer = String::new();
    let mut sent = 0;
    let mut answer = None;
    loop {
        if Instant::now() >= check {
            if start.elapsed() > Duration::from_secs(300) || !current() {
                return Err("Agent timed out or run changed".into());
            }
            check = Instant::now() + Duration::from_millis(300);
        }
        if Instant::now() >= frame {
            let pending = &buffer[sent..];
            if pending.is_empty() {
                if let Some(text) = answer {
                    return Ok(text);
                }
            } else {
                // Keep word boundaries when tokens split a word. Catch up on large bursts.
                let mut bytes = 0;
                for word in pending.split_inclusive(char::is_whitespace) {
                    if answer.is_none() && !word.ends_with(char::is_whitespace) && word.len() < 100
                    {
                        break;
                    }
                    bytes += word.len();
                    if bytes >= pending.len() / 32 && !word.trim().is_empty() {
                        break;
                    }
                }
                file.write_all(&pending.as_bytes()[..bytes]).map_err(err)?;
                sent += bytes;
            }
            frame = Instant::now() + Duration::from_millis(125);
        }
        let wait = frame.saturating_duration_since(Instant::now());
        if answer.is_some() {
            std::thread::sleep(wait);
            continue;
        }
        match rx.recv_timeout(wait) {
            Ok(Update::Reset) => {
                file.set_len(0).map_err(err)?;
                file.rewind().map_err(err)?;
                buffer.clear();
                sent = 0;
            }
            Ok(Update::Text(text)) => {
                if buffer.len() + text.len() > 65536
                    || text.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\t'))
                {
                    return Err("Invalid agent text".into());
                }
                buffer.push_str(&text);
            }
            Ok(Update::Done(result)) => answer = Some(result?),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("Lost agent output".into()),
        }
    }
}
