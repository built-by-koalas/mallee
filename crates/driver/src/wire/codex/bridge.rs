//! codex's Unix socket speaks WebSocket; the holder speaks JSON lines. This turns one into the other:
//! it starts `codex app-server --listen unix://…` in a folder only the person can enter, sends each
//! line it reads as a text frame and writes each frame as a line. The person's own `codex --remote`
//! reaches the same server.

use std::io::{self, BufRead, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The longest message taken (the server says 16 MiB before it fragments).
const MOST: u64 = 32 << 20;

/// The socket in `run`, which must not be there yet (another's folder under /tmp is never used).
/// Its server is ended and the folder removed when this process group is.
pub fn serve(run: &Path, input: impl BufRead + Send + 'static, output: impl Write) -> Result<(), String> {
    let sock = run.join("s");
    const LINE: &str = r#"mkdir -m 700 "$1" || exit 1; trap 'kill "$c" 2>/dev/null; rm -rf "$1"' EXIT; trap exit TERM INT HUP; codex app-server --listen "unix://$1/s" >&2 & c=$!; wait"#;
    let mut server = Command::new("sh").args(["-c", LINE, "sh"]).arg(run).stdin(Stdio::null()).stdout(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let mut tries = 0;
    let stream = loop {
        // nothing is connected to but in a folder of this person's own that no other can enter
        let found = if ours(run) { UnixStream::connect(&sock) } else { Err(io::Error::other("its folder is not this person's alone")) };
        match found {
            Ok(s) => break s,
            Err(_) if tries < 600 && server.try_wait().ok().flatten().is_none() => {}
            Err(e) => return Err(format!("codex app-server did not start: {e}")),
        }
        tries += 1;
        std::thread::sleep(Duration::from_millis(50));
    };
    let done = pump(stream, input, output);
    let _ = Command::new("kill").arg(server.id().to_string()).status();
    let _ = server.wait();
    done.map_err(|e| e.to_string())
}

/// A real folder of `owner`'s that nobody else can enter or read.
pub(super) fn private(run: &Path, owner: u32) -> bool {
    std::fs::symlink_metadata(run).is_ok_and(|m| m.is_dir() && m.uid() == owner && m.mode() & 0o077 == 0)
}

/// `private`, to the one running this: what it makes in the folder is owned by the folder's owner.
fn ours(run: &Path) -> bool {
    let probe = run.join("own");
    std::fs::File::create(&probe).and_then(|f| f.metadata()).is_ok_and(|m| private(run, m.uid()))
}

/// The handshake, then lines to frames and frames to lines, until the server closes.
pub(super) fn pump(stream: UnixStream, input: impl BufRead + Send + 'static, mut output: impl Write) -> io::Result<()> {
    let out = Arc::new(Mutex::new(stream.try_clone()?));
    let mut from = io::BufReader::new(stream);
    // a local socket in a folder of our own: the server's accept word proves nothing more
    out.lock().unwrap().write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: bWFsbGVlLXdpcmUtY29kZXg=\r\nSec-WebSocket-Version: 13\r\n\r\n")?;
    let mut line = String::new();
    from.read_line(&mut line)?;
    if !line.contains(" 101 ") {
        return Err(io::Error::other(format!("no WebSocket: {}", line.trim())));
    }
    while line != "\r\n" {
        line.clear();
        if from.read_line(&mut line)? == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
    }
    let to = out.clone();
    std::thread::spawn(move || {
        for l in input.lines() {
            let Ok(l) = l else { break };
            if send(&mut *to.lock().unwrap(), 1, l.as_bytes()).is_err() { break; }
        }
    });
    let mut message = Vec::new();
    loop {
        let (fin, kind, data) = frame(&mut from)?;
        match kind {
            8 => return Ok(()),
            9 => send(&mut *out.lock().unwrap(), 10, &data)?,
            0..=2 => {
                message.extend(data);
                if message.len() as u64 > MOST { return Err(io::Error::other("a message too long")); }
                if fin {
                    // a newline between JSON's words is only space
                    for b in &mut message { if *b == b'\n' || *b == b'\r' { *b = b' '; } }
                    message.push(b'\n');
                    output.write_all(&message)?;
                    output.flush()?;
                    message.clear();
                }
            }
            _ => {}
        }
    }
}

fn frame(from: &mut impl Read) -> io::Result<(bool, u8, Vec<u8>)> {
    let mut head = [0; 2];
    from.read_exact(&mut head)?;
    let len = match head[1] & 127 {
        126 => { let mut b = [0; 2]; from.read_exact(&mut b)?; u16::from_be_bytes(b) as u64 }
        127 => { let mut b = [0; 8]; from.read_exact(&mut b)?; u64::from_be_bytes(b) }
        n => n as u64,
    };
    if len > MOST { return Err(io::Error::other("a frame too long")); }
    let mut data = vec![0; len as usize];
    from.read_exact(&mut data)?;
    Ok((head[0] & 128 != 0, head[0] & 15, data))
}

/// A client's frame must be masked; a mask of zeros leaves the bytes as they are.
fn send(to: &mut impl Write, kind: u8, data: &[u8]) -> io::Result<()> {
    let mut f = vec![128 | kind];
    match data.len() {
        n if n < 126 => f.push(128 | n as u8),
        n if n <= u16::MAX as usize => { f.push(128 | 126); f.extend((n as u16).to_be_bytes()); }
        n => { f.push(128 | 127); f.extend((n as u64).to_be_bytes()); }
    }
    f.extend([0; 4]);
    f.extend(data);
    to.write_all(&f)
}
