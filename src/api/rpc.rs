//! JSON-RPC 2.0, one client per session. The transport owns the only writer.
use super::{stream::*, *};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    io::BufReader,
    sync::mpsc,
    time::{Duration, Instant},
};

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
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ThreadKey {
    pub agent: String,
    pub id: String,
    pub cwd: String,
}
struct Follow {
    key: ThreadKey,
    turns: Vec<readers::Turn>,
    due: Instant,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchStory {
    of: story::Of,
    limit: u16,
}
struct StoryFeed {
    watch: WatchStory,
    items: Vec<story::Item>,
    usage: Option<story::Window>,
    more: bool,
    due: Instant,
}

pub struct Session {
    backend: Backend,
    feed: Feed,
    state: Option<Subscription>,
    outputs: BTreeMap<String, u64>,
    thread: Option<Follow>,
    story: Option<StoryFeed>,
}

fn event(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","method":method,"params":params})
}
fn error(id: &Value, code: i32, message: &str) -> Value {
    let mut result=json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}});
    if code == -32000 {
        let (kind,undo)=super::failure::describe(message);
        result["error"]["kind"]=json!(kind);
        if let Some(text)=undo {result["error"]["undo"]=json!(text);}
    }
    result
}
impl Session {
    pub fn new(root: &std::path::Path, feed: Feed) -> Result<Self> {
        Ok(Self {
            backend: Backend::open(root)?,
            feed,
            state: None,
            outputs: BTreeMap::new(),
            thread: None,
            story: None,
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
                let mut subscription=self.feed.subscribe(sub.topics, sub.after);
                subscription.client=self.backend.notices.clone();
                self.state=Some(subscription);
            }
            "unsubscribe" => self.state = None,
            "watch_terminal" => {
                let Watch { connection } = serde_json::from_value(params).map_err(invalid)?;
                if !self.backend.panes.contains_key(&connection) {
                    return Err(rejected("Unknown connection".into()));
                }
                self.outputs.entry(connection).or_default();
            }
            "watch_story" => {
                let watch: WatchStory = serde_json::from_value(params).map_err(invalid)?;
                let (items, more, usage) = self
                    .backend
                    .story(&watch.of, None, watch.limit)
                    .map_err(rejected)?;
                let initial = json!({"of":watch.of,"items":items,"more":more,"usage":usage});
                self.story = Some(StoryFeed {
                    watch,
                    usage,
                    items,
                    more,
                    due: Instant::now() + Duration::from_millis(300),
                });
                return Ok(initial);
            }
            "unwatch_story" => self.story = None,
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
        if let Some(desk) = &mut self.backend.desk {
            for _ in 0..16 {
                match desk.next(0) {
                    Ok(Some(line)) => send(event("desk", line))?,
                    Ok(None) => break,
                    Err(message) => {
                        self.backend.desk = None;
                        send(event("desk", json!({"event":"over","error":message})))?;
                        break;
                    }
                }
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
        if self.story.as_ref().is_some_and(|f| f.due <= Instant::now()) {
            let mut f = self.story.take().unwrap();
            let of = &f.watch.of;
            match self.backend.story(of, None, f.watch.limit) {
                Ok((items, more, usage)) => {
                    if f.items != items || f.more != more || usage != f.usage {
                        let old: BTreeMap<_, _> = f.items.iter().map(|i| (&i.id, i)).collect();
                        let changed: Vec<_> = items
                            .iter()
                            .filter(|i| old.get(&i.id).copied() != Some(*i))
                            .collect();
                        let order: Vec<_> = items.iter().map(|i| &i.id).collect();
                        send(event(
                            "story",
                            json!({"of":of,"items":changed,"order":order,"more":more,"usage":usage}),
                        ))?;
                        f.items = items;
                        f.more = more;
                        f.usage = usage;
                    }
                    f.due = Instant::now() + Duration::from_millis(300);
                    self.story = Some(f);
                }
                Err(message) => send(event(
                    "story_unavailable",
                    json!({"of":of,"message":message}),
                ))?,
            }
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

// A launching client owns stdin and receives the secret over its private stdout pipe.
// The secret never appears in a URL, an argument or an HTTP access log.
pub fn websocket() -> Result<()> {
    use std::net::TcpListener;
    let root = std::env::current_dir().map_err(err)?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(err)?;
    let addr = listener.local_addr().map_err(err)?;
    let key = crate::local_http::key()?;
    let feed = Feed::open(&root)?;
    let mut stdout = std::io::stdout().lock();
    writeln!(
        stdout,
        "{}",
        json!({"url":format!("ws://{addr}/"),"token":key})
    )
    .map_err(err)?;
    stdout.flush().map_err(err)?;
    drop(stdout);
    let (done, closed) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        drop(done);
    });
    listener.set_nonblocking(true).map_err(err)?;
    let slots = std::sync::Arc::new(());
    loop {
        if closed
            .try_recv()
            .is_err_and(|e| e == mpsc::TryRecvError::Disconnected)
        {
            return Ok(());
        }
        match listener.accept() {
            Ok((socket, _)) => {
                if std::sync::Arc::strong_count(&slots) > 32 {
                    continue;
                }
                let slot = slots.clone();
                let key = key.clone();
                let root = root.clone();
                let feed = feed.clone();
                std::thread::Builder::new()
                    .spawn(move || {
                        let _slot = slot;
                        let _ = serve(socket, &root, feed, &key);
                    })
                    .map_err(err)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(15))
            }
            Err(e) => return Err(err(e)),
        }
    }
}
fn serve(socket: std::net::TcpStream, root: &std::path::Path, feed: Feed, key: &str) -> Result<()> {
    use tungstenite::{
        Message,
        handshake::server::{ErrorResponse, Request, Response},
        protocol::WebSocketConfig,
    };
    // macOS can inherit O_NONBLOCK from the listener. Authentication needs a bounded blocking read.
    socket.set_nonblocking(false).map_err(err)?;
    let host = socket.local_addr().map_err(err)?.to_string();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(err)?;
    socket
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(err)?;
    socket.set_nodelay(true).map_err(err)?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX as usize))
        .max_frame_size(Some(MAX as usize));
    let mut ws = tungstenite::accept_hdr_with_config(
        socket,
        |req: &Request, res: Response| {
            let origin = req.headers().get("origin");
            let local = origin.is_none_or(|h| {
                h.to_str()
                    .ok()
                    .and_then(|s| s.parse::<tungstenite::http::Uri>().ok())
                    .is_some_and(|uri| {
                        matches!(uri.scheme_str(), Some("http" | "https"))
                            && matches!(uri.host(), Some("127.0.0.1" | "localhost"))
                    })
            });
            if req.uri() != "/"
                || req.headers().get("host").is_none_or(|h| h != host.as_str())
                || !local
            {
                let mut response = ErrorResponse::new(None);
                *response.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
                return Err(response);
            }
            Ok(res)
        },
        Some(config),
    )
    .map_err(err)?;
    let Message::Text(token) = ws.read().map_err(err)? else {
        return Err("Authentication required".into());
    };
    if !crate::local_http::same(token.as_str(), key) {
        return Err("Authentication failed".into());
    }
    let mut client = Session::new(root, feed)?;
    ws.send(Message::text(
        event("ready", json!({"version":VERSION})).to_string(),
    ))
    .map_err(err)?;
    ws.get_mut()
        .set_read_timeout(Some(Duration::from_millis(12)))
        .map_err(err)?;
    loop {
        match ws.read() {
            Ok(Message::Text(line)) => {
                if let Some(reply) = client.request(line.as_bytes()) {
                    ws.send(Message::text(reply.to_string())).map_err(err)?
                }
            }
            Ok(Message::Close(_)) => {
                let _ = ws.flush();
                return Ok(());
            }
            Ok(Message::Ping(_) | Message::Pong(_)) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            _ => return Ok(()),
        }
        client.drain(|v| ws.send(Message::text(v.to_string())).map_err(err))?;
    }
}
