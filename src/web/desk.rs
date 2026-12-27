//! A local client of the existing session dispatcher. No HTTP listener or browser.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Connect { #[serde(default)] remote: bool },
    Request {
        method: Call,
        #[serde(default)]
        params: serde_json::Map<String, Value>,
        key: Option<String>,
    },
    Picture {
        id: String,
    },
    Upload {
        thread: String,
        name: String,
        data: String,
    },
    Next {
        #[serde(default)]
        wait_ms: u64,
    },
    Close,
}

pub(crate) struct Desk {
    server: Arc<Server>,
    stream: Arc<Stream>,
    name: String,
    events: mpsc::Receiver<String>,
}
impl Drop for Desk {
    fn drop(&mut self) {
        self.server.gone(&self.name, &self.stream);
    }
}

impl Desk {
    fn open(root: &std::path::Path, remote: bool) -> Result<Self, String> {
        // Share retry keys and thread ownership across connections to this host.
        static SERVER: OnceLock<Result<Arc<Server>, String>> = OnceLock::new();
        let server = SERVER
            .get_or_init(|| {
                Ok(Arc::new(Server::new(
                    http::key()?,
                    String::new(),
                    Words::new(crate::config_file("browser-words"), http::key()?),
                )))
            })
            .clone()?;
        let name = http::key()?;
        let (mut child, stream) = begin(&name, server.takes_now(), Some(root))?;
        let out = child.stdout.take().unwrap();
        let _errors = alone::last_words(child.stderr.take().unwrap());
        let (send, events) = mpsc::sync_channel(256);
        server
            .streams
            .lock()
            .unwrap()
            .insert(name.clone(), stream.clone());
        let desk = Self {
            server: server.clone(),
            stream: stream.clone(),
            name: name.clone(),
            events,
        };
        std::thread::spawn(move || {
            hear_with(&stream, out, &name, &server.words, send, true, remote);
            server.gone(&name, &stream);
            ended(&mut child);
            server.ending.lock().unwrap().remove(&name);
        });
        Ok(desk)
    }
    pub(crate) fn next(&self, wait_ms: u64) -> Result<Option<Value>, String> {
        match self.events.recv_timeout(Duration::from_millis(wait_ms)) {
            Ok(line) => serde_json::from_str(&line)
                .map(Some)
                .map_err(|e| e.to_string()),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(_) => Err("Session ended. Connect again.".into()),
        }
    }
}

pub(crate) fn execute(
    root: &std::path::Path,
    slot: &mut Option<Desk>,
    action: Action,
) -> Result<Value, String> {
    if let Action::Connect { remote } = action {
        if slot.is_some() {
            return Err("Session already open".into());
        }
        let d = Desk::open(root, remote)?;
        let hello = d.next(10000)?.ok_or("Session startup timed out")?;
        if hello["event"] != "hello" {
            return Err("Session did not start".into());
        }
        *slot = Some(d);
        return Ok(hello);
    }
    // The web stop button owns its HTTP host. A desk owns only its own session.
    if matches!(
        action,
        Action::Request {
            method: Call::Stop,
            ..
        }
    ) {
        slot.take();
        return Ok(json!({"result":true}));
    }
    if matches!(action, Action::Close) {
        slot.take();
        return Ok(Value::Null);
    }
    let d = slot.as_ref().ok_or("Connect a desk session first")?;
    match action {
        Action::Next { wait_ms } => Ok(d.next(wait_ms.min(1000))?.unwrap_or_default()),
        Action::Request {
            method,
            params,
            key,
        } => {
            let method = serde_json::to_value(method)
                .map_err(|e| e.to_string())?
                .as_str()
                .unwrap()
                .to_owned();
            Ok(d.server.ask(&Ask {
                stream: d.name.clone(),
                method,
                params: Value::Object(params),
                key,
            }))
        }
        Action::Picture { id } => {
            let (mime, bytes) = d
                .server
                .words
                .added
                .shown(&id)
                .filter(|_| d.server.takes_now().is_some_and(|takes| !takes.is_empty()))
                .ok_or("No such picture")?;
            Ok(json!({"mime":mime,"data":STANDARD.encode(bytes)}))
        }
        Action::Upload { thread, name, data } => {
            if d.server.takes_now().is_none_or(|takes| takes.is_empty()) {
                return Err("Attachments unavailable".into());
            }
            let bytes = STANDARD
                .decode(data)
                .map_err(|_| "Invalid base64 attachment")?;
            if bytes.is_empty() || bytes.len() as u64 > added::BIG {
                return Err("Invalid attachment size".into());
            }
            Ok(
                match d
                    .server
                    .receive_file(thread, name, d.name.clone(), bytes.len() as u64, |f| {
                        f.write_all(&bytes)
                    }) {
                    Ok(file) => json!({"result":file}),
                    Err(why) => why,
                },
            )
        }
        _ => unreachable!(),
    }
}
