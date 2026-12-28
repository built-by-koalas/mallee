//! One same-origin socket per window. Only the existing, authenticated window can attach.
use super::{Server, Stream, http};
use crate::terminal::Attachment;
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    io::{self, Write},
    net::TcpStream,
    time::Duration,
};
use tungstenite::{
    Message, WebSocket,
    handshake::derive_accept_key,
    protocol::{Role, WebSocketConfig},
};

#[derive(Deserialize)]
struct Window {
    key: String,
    stream: String,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    WatchTerminal {
        checkout: String,
        tab: String,
        cols: u16,
        rows: u16,
    },
    WatchAgent {
        thread: String,
        target: serde_json::Value,
        cols: u16,
        rows: u16,
    },
    UnwatchTerminal,
    Write {
        seq: u64,
        data: String,
    },
    Resize {
        seq: u64,
        cols: u16,
        rows: u16,
    },
}

#[derive(Deserialize)]
struct Request {
    id: String,
    #[serde(flatten)]
    action: Action,
}

struct View {
    pane: Attachment,
    agent: Option<serde_json::Value>,
}

impl View {
    fn current(&mut self, stream: &Stream) -> bool {
        let Some(target) = &mut self.agent else { return true };
        let open = stream.thread.lock().unwrap().clone();
        open.is_some_and(|thread| stream.terminal.lock().unwrap().follows(&thread, target))
    }
}

fn act(stream: &Stream, panes: &mut HashMap<String, View>, id: &str, action: Action) -> Result<(), String> {
    if matches!(action, Action::WatchTerminal { .. } | Action::WatchAgent { .. })
        && (panes.len() >= 8 || panes.contains_key(id)) {
        return Err("Detach a terminal before attaching another.".into());
    }
    match action {
        Action::WatchTerminal {
            checkout,
            tab,
            cols,
            rows,
        } => {
            let dir = crate::api::Backend::everywhere()?.checkout_dir(&checkout)?;
            panes.insert(id.into(), View { pane: Attachment::open(&dir, &tab, cols, rows)?, agent: None });
        }
        Action::WatchAgent { thread, target, cols, rows } => {
            if stream.thread.lock().unwrap().as_ref() != Some(&thread)
                || !stream.terminal.lock().unwrap().agent(&thread, &target) {
                return Err("The thread changed. Open its terminal again.".into());
            }
            let pane = super::terminal::attach_agent(target.clone(), cols, rows)?;
            panes.insert(id.into(), View { pane, agent: Some(target) });
        }
        Action::UnwatchTerminal => {
            panes.remove(id);
        }
        Action::Write { seq, data } => {
            let view = panes.get_mut(id).ok_or("Terminal detached.")?;
            if !view.current(stream) { return Err("The agent changed. Open its terminal again.".into()); }
            view.pane.write(seq, &data)?;
        }
        Action::Resize { seq, cols, rows } => panes
            .get_mut(id)
            .ok_or("Terminal detached.")?
            .pane.resize(seq, cols, rows)?,
    }
    Ok(())
}

impl Server {
    pub(super) fn terminal_socket(
        &self,
        mut socket: TcpStream,
        request: &http::Request,
    ) -> io::Result<()> {
        let key = request.header("sec-websocket-key");
        if request.header("origin") != format!("http://{}", self.host)
            || !request.header("upgrade").eq_ignore_ascii_case("websocket")
            || !request
                .header("connection")
                .split(',')
                .any(|s| s.trim().eq_ignore_ascii_case("upgrade"))
            || request.header("sec-websocket-version") != "13"
            || key.is_empty()
            || !crate::api::side::enabled()
        {
            return http::reply(
                &socket,
                403,
                super::HEADERS,
                &json!({"error":"Open New layout first."}),
            );
        }
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(
            socket,
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
            derive_accept_key(key.as_bytes())
        )?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(100_000))
            .max_frame_size(Some(100_000));
        let mut ws = WebSocket::from_raw_socket(socket, Role::Server, Some(config));
        let Ok(Message::Text(line)) = ws.read() else {
            return Ok(());
        };
        let Ok(window) = serde_json::from_str::<Window>(&line) else {
            return Ok(());
        };
        if !http::same(&window.key, &self.key) {
            return Ok(());
        }
        let Some(stream) = self.streams.lock().unwrap().get(&window.stream).cloned() else {
            return Ok(());
        };
        let mut panes = HashMap::new();
        ws.get_mut()
            .set_read_timeout(Some(Duration::from_millis(12)))?;
        ws.send(Message::text(r#"{"ready":true}"#))
            .map_err(io::Error::other)?;
        while stream.out.get().is_none() && stream.stdin.lock().unwrap().is_some() {
            match ws.read() {
                Ok(Message::Text(line)) => {
                    let Ok(Request { id, action }) = serde_json::from_str(&line) else {
                        break;
                    };
                    if !super::is_key(&id) {
                        break;
                    }
                    let watch = matches!(action, Action::WatchTerminal { .. } | Action::WatchAgent { .. });
                    let result = act(&stream, &mut panes, &id, action);
                    if let Err(error) = result {
                        panes.remove(&id);
                        ws.send(Message::text(json!({"id":id,"error":error}).to_string()))
                            .map_err(io::Error::other)?;
                    } else if watch {
                        ws.send(Message::text(json!({"id":id,"attached":true}).to_string()))
                            .map_err(io::Error::other)?;
                    }
                }
                Ok(Message::Ping(_) | Message::Pong(_)) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                _ => break,
            }
            let mut ended = vec![];
            for (id, view) in &mut panes {
                // Bound each turn so one busy log cannot starve a neighbour or input.
                for _ in 0..4 {
                    let (data, closed) = view.pane.read(0).map_err(io::Error::other)?;
                    if data.is_empty() && !closed {
                        break;
                    }
                    if !view.current(&stream) {
                        ws.send(Message::text(json!({"id":id,"closed":true}).to_string())).map_err(io::Error::other)?;
                        ended.push(id.clone());
                        break;
                    }
                    ws.send(Message::text(
                        json!({"id":id,"data":data,"closed":closed}).to_string(),
                    ))
                    .map_err(io::Error::other)?;
                    if closed {
                        ended.push(id.clone());
                        break;
                    }
                }
            }
            for id in ended {
                panes.remove(&id);
            }
        }
        let _ = ws.close(None);
        Ok(())
    }
}
