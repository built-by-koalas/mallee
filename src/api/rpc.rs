//! JSON-RPC 2.0, one client per session. The transport owns the only writer.
use super::{stream::*, *};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    io::BufReader,
    sync::mpsc,
    time::{Duration, Instant},
};

const MAX: u64 = 12 * 1024 * 1024;

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Subscribe {
    topics: BTreeSet<Topic>,
    after: Option<Position>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Watch {
    connection: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ThreadKey {
    agent: String,
    id: String,
    cwd: String,
}
struct Follow {
    key: ThreadKey,
    turns: Vec<readers::Turn>,
    due: Instant,
}

pub struct Session {
    backend: Backend,
    feed: Feed,
    state: Option<Subscription>,
    outputs: BTreeMap<String, u64>,
    thread: Option<Follow>,
}

fn event(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","method":method,"params":params})
}
fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
impl Session {
    pub fn new(root: &std::path::Path, feed: Feed) -> Result<Self> {
        Ok(Self {
            backend: Backend::open(root)?,
            feed,
            state: None,
            outputs: BTreeMap::new(),
            thread: None,
        })
    }
    fn turns(&mut self, key: &ThreadKey) -> Result<Vec<readers::Turn>> {
        let Reply::Turns(turns) = self.backend.execute(Command::Thread {
            agent: key.agent.clone(),
            id: key.id.clone(),
            cwd: key.cwd.clone(),
        })?
        else {
            unreachable!()
        };
        Ok(turns)
    }
    fn dispatch(
        &mut self,
        method: &str,
        params: Value,
    ) -> std::result::Result<Value, (i32, String)> {
        let invalid = |e: serde_json::Error| (-32602, e.to_string());
        let rejected = |e: String| (-32000, e);
        match method {
            "subscribe" => {
                let sub: Subscribe = serde_json::from_value(params).map_err(invalid)?;
                self.state = Some(self.feed.subscribe(sub.topics, sub.after));
            }
            "unsubscribe" => self.state = None,
            "watch_terminal" => {
                let Watch { connection } = serde_json::from_value(params).map_err(invalid)?;
                if !self.backend.panes.contains_key(&connection) {
                    return Err(rejected("Unknown connection".into()));
                }
                self.outputs.entry(connection).or_default();
            }
            "watch_thread" => {
                let key: ThreadKey = serde_json::from_value(params).map_err(invalid)?;
                let turns = self.turns(&key).map_err(rejected)?;
                let initial = json!({"thread":key,"turns":turns});
                self.thread = Some(Follow {
                    key,
                    turns,
                    due: Instant::now() + Duration::from_millis(300),
                });
                return Ok(initial);
            }
            "unwatch_thread" => self.thread = None,
            "call" => {
                let cmd: Command = serde_json::from_value(params).map_err(invalid)?;
                if let Command::Terminal {
                    action: Terminal::Read { connection, .. },
                } = &cmd
                    && self.outputs.contains_key(connection)
                {
                    return Err(rejected("Output is already streaming".into()));
                }
                let reply = self.backend.execute(cmd).map_err(rejected)?;
                self.outputs
                    .retain(|key, _| self.backend.panes.contains_key(key));
                return serde_json::to_value(reply).map_err(|e| (-32603, e.to_string()));
            }
            _ => return Err((-32601, "Unknown method".into())),
        }
        Ok(json!({}))
    }
    pub fn request(&mut self, line: &[u8]) -> Option<Value> {
        let Ok(mut v) = serde_json::from_slice::<Value>(line) else {
            return Some(error(&Value::Null, -32700, "Parse error"));
        };
        let id = &v["id"];
        if v["jsonrpc"] != "2.0"
            || !v["method"].is_string()
            || !(id.is_null() || id.is_string() || id.is_number())
        {
            return Some(error(&Value::Null, -32600, "Invalid request"));
        }
        let params = if v.get("params").is_some() {
            v["params"].take()
        } else {
            json!({})
        };
        let result = self.dispatch(v["method"].as_str().unwrap(), params);
        let id = v.get("id")?;
        Some(match result {
            Ok(r) => json!({"jsonrpc":"2.0","id":id,"result":r}),
            Err((code, msg)) => error(id, code, &msg),
        })
    }
    pub fn drain(&mut self, mut send: impl FnMut(Value) -> Result<()>) -> Result<()> {
        if let Some(state) = &mut self.state {
            for _ in 0..8 {
                let Some(batch) = state.recv(Duration::ZERO) else {
                    break;
                };
                let updates = batch.updates.iter().map(|u| u.as_ref()).collect::<Vec<_>>();
                send(event(
                    "changes",
                    json!({"position":batch.position,"reset":batch.reset,"updates":updates}),
                ))?;
            }
        }
        let mut closed = vec![];
        for (connection, seq) in &mut self.outputs {
            for _ in 0..8 {
                let (data, end) = self.backend.panes[connection].read(0)?;
                if !end && data.is_empty() {
                    break;
                }
                send(event(
                    "output",
                    json!({"connection":connection,"seq":seq,"data":data,"closed":end}),
                ))?;
                *seq += 1;
                if end {
                    closed.push(connection.clone());
                    break;
                }
            }
        }
        for key in closed {
            self.outputs.remove(&key);
            self.backend.panes.remove(&key);
        }
        if self
            .thread
            .as_ref()
            .is_some_and(|f| f.due <= Instant::now())
        {
            let mut f = self.thread.take().unwrap();
            match self.turns(&f.key) {
                Ok(turns) => {
                    if turns != f.turns {
                        let from = turns
                            .iter()
                            .zip(&f.turns)
                            .take_while(|(a, b)| a == b)
                            .count();
                        send(event(
                            "turns",
                            json!({"thread":f.key,"from":from,"turns":&turns[from..]}),
                        ))?;
                        f.turns = turns;
                    }
                    f.due = Instant::now() + Duration::from_millis(300);
                    self.thread = Some(f);
                }
                Err(e) => send(event(
                    "thread_unavailable",
                    json!({"thread":f.key,"message":e}),
                ))?,
            }
        }
        Ok(())
    }
}
pub fn stdio() -> Result<()> {
    let root = std::env::current_dir().map_err(err)?;
    let mut client = Session::new(&root, Feed::open(&root)?)?;
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        use std::io::Read;
        let mut input = BufReader::new(std::io::stdin());
        loop {
            let mut bytes = vec![];
            match input.by_ref().take(MAX + 1).read_until(b'\n', &mut bytes) {
                Ok(0) | Err(_) => break,
                Ok(n) if n as u64 > MAX => {
                    let _ = tx.send(Err("Oversize request"));
                    break;
                }
                _ => {
                    if tx.send(Ok(bytes)).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let mut out = std::io::stdout().lock();
    let mut send = |v: Value| writeln!(out, "{v}").and_then(|_| out.flush()).map_err(err);
    loop {
        match rx.recv_timeout(Duration::from_millis(12)) {
            Ok(line) => {
                if let Some(reply) = client.request(&line?) {
                    send(reply)?
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        client.drain(&mut send)?;
    }
}
