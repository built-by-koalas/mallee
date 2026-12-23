//! The small HTTP server on 127.0.0.1 that mallee's pages in the browser are read from: the notes, the designs, `mallee web`.
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, atomic::{AtomicUsize, Ordering::SeqCst}};
use std::time::{Duration, Instant};

/// All of a request before its body.
const HEAD: u64 = 32 * 1024;
/// Requests answered at once. More wait for nothing: they are turned away.
const AT_ONCE: usize = 64;
/// How long all of a request's head may take to come, then all of its body; and a reader to take any of what it is sent.
const SLOW: Duration = Duration::from_secs(20);

pub(crate) struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    headers: Vec<(String, String)>,
    pub len: usize,
    rest: BufReader<std::io::Take<Until>>,
}

/// Reads until then, however little comes at a time.
struct Until { stream: TcpStream, end: Instant }

impl Until {
    fn new(stream: &TcpStream, time: Duration) -> std::io::Result<Self> { Ok(Self { stream: stream.try_clone()?, end: Instant::now() + time }) }
}

impl Read for Until {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() { return Err(std::io::ErrorKind::TimedOut.into()); }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buf)
    }
}

impl Request {
    /// None, and it is answered already: what came is no request of a browser's to this computer. A name of another's
    /// that leads here (DNS rebinding) is told by its Host, and another site's page by its Origin.
    pub fn read(stream: &TcpStream) -> std::io::Result<Option<Self>> {
        stream.set_write_timeout(Some(SLOW))?;
        let mut rest = BufReader::new(Until::new(stream, SLOW)?.take(HEAD));
        let refuse = |status, why: &str| reply(stream, status, "", &serde_json::json!({"error": why})).map(|()| None);
        let mut line = String::new();
        rest.read_line(&mut line)?;
        let mut parts = line.split_whitespace();
        let (method, target) = (parts.next().unwrap_or("").to_owned(), parts.next().unwrap_or("").to_owned());
        let mut headers = vec![];
        loop {
            line.clear();
            if rest.read_line(&mut line)? == 0 { return refuse(431, "The request has no end."); }
            if line.trim().is_empty() { break; }
            let Some((name, value)) = line.split_once(':') else { return refuse(400, "Not a request.") };
            headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
        }
        let (path, query) = target.split_once('?').unwrap_or((&target, ""));
        let mut r = Self { method, path: path.to_owned(), query: query.to_owned(), headers, len: 0, rest };
        // one reading of how long it is, or none
        let len = match r.header("content-length") { "" => Some(0), n => n.parse().ok().filter(|_| n.bytes().all(|b| b.is_ascii_digit())) };
        let twice = |name: &str| r.headers.iter().filter(|(n, _)| n == name).count() > 1;
        if len.is_none() || !r.header("transfer-encoding").is_empty() || ["content-length", "host", "origin"].iter().any(|n| twice(n)) { return refuse(400, "Not a request."); }
        let host = r.header("host");
        // (another port is one's own way here, as through ssh -L)
        if !matches!(host.rsplit_once(':').map_or(host, |(name, _)| name), "127.0.0.1" | "localhost") { return refuse(403, "This address is only for this computer."); }
        let origin = r.header("origin");
        if !origin.is_empty() && origin.strip_prefix("http://") != Some(host) { return refuse(403, "Another page asked for this."); }
        r.len = len.unwrap_or(0);
        Ok(Some(r))
    }

    /// "" without it.
    pub fn header(&self, name: &str) -> &str { self.headers.iter().find(|(n, _)| n == name).map_or("", |(_, v)| v) }

    pub fn q(&self, name: &str) -> String {
        self.query.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| unescape(v))).unwrap_or_default()
    }

    /// Its body written there as it comes, in this time. Fails where it is cut off.
    pub fn body_into(&mut self, to: &mut impl Write, time: Duration) -> std::io::Result<()> {
        let rest = self.rest.get_mut();
        rest.set_limit(self.len as u64);
        rest.get_mut().end = Instant::now() + time;
        // (some of it can have come with the head: no more than its length is waited for)
        if std::io::copy(&mut (&mut self.rest).take(self.len as u64), to)? == self.len as u64 { Ok(()) } else { Err(std::io::ErrorKind::UnexpectedEof.into()) }
    }

    /// Its body, `len` long, which its caller has looked at.
    pub fn body(&mut self) -> std::io::Result<Vec<u8>> {
        let rest = self.rest.get_mut();
        rest.set_limit(self.len as u64);
        rest.get_mut().end = Instant::now() + SLOW;
        let mut body = vec![0; self.len];
        self.rest.read_exact(&mut body)?;
        Ok(body)
    }
}

/// The first free port of these on 127.0.0.1.
pub(crate) fn listen(mut ports: std::ops::Range<u16>) -> Result<(TcpListener, u16), String> {
    let from = ports.start;
    let listener = ports.find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok()).ok_or(format!("no free port from {from}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    Ok((listener, port))
}

/// Answers for as long as the program runs, each request on a thread of its own.
pub(crate) fn answer(listener: &TcpListener, handle: impl Fn(TcpStream) -> std::io::Result<()> + Send + Sync + 'static) {
    let (handle, now) = (Arc::new(handle), Arc::new(AtomicUsize::new(0)));
    for stream in listener.incoming().flatten() {
        if now.load(SeqCst) >= AT_ONCE { continue; }
        now.fetch_add(1, SeqCst);
        let (handle, one) = (handle.clone(), One(now.clone()));
        std::thread::spawn(move || {
            let _one = one;
            let _ = handle(stream);
        });
    }
}

struct One(Arc<AtomicUsize>);
impl Drop for One {
    fn drop(&mut self) { self.0.fetch_sub(1, SeqCst); }
}

/// A folder of mallee's own that only this person can look into.
pub(crate) fn private(name: &str) -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let dir = crate::config_file(name);
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

/// Opens `url`, which holds a key, by way of a file only this person can read: everybody on this computer sees a
/// program's arguments. A browser that can't read it (a snap) shows an error, so the address is told as well.
pub(crate) fn open_browser(url: &str) -> std::io::Result<()> { browse(&leads_to(url)?) }

/// That file. It is gone after a minute, if this process still runs then, or else as the next one is made.
pub(crate) fn leads_to(url: &str) -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::OpenOptionsExt;
    let dir = private("browser-open")?;
    // (named by a key, below: nothing else that lies there is ours)
    let ours = |f: &std::fs::DirEntry| f.file_name().to_str().and_then(|n| n.strip_suffix(".html")).is_some_and(|n| n.len() == 32 && n.bytes().all(|b| b.is_ascii_hexdigit()));
    let old = |f: &std::fs::DirEntry| f.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|t| t.as_secs() > 60);
    for f in std::fs::read_dir(&dir)?.flatten().filter(|f| ours(f) && old(f)) { let _ = std::fs::remove_file(f.path()); }
    let file = dir.join(format!("{}.html", key().map_err(std::io::Error::other)?));
    let to = url.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file)?
        .write_all(format!("<!doctype html><meta name=\"referrer\" content=\"no-referrer\"><meta http-equiv=\"refresh\" content=\"0;url={to}\"><title>Mallee</title>").as_bytes())?;
    let made = file.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(60));
        let _ = std::fs::remove_file(made);
    });
    Ok(file)
}

/// Has the browser open it. In a group of its own: a Ctrl-C meant for this process must not end a browser that began here.
pub(crate) fn browse(file: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let mut opener = Command::new(opener).arg(file).process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
        .inspect_err(|_| { let _ = std::fs::remove_file(file); })?;
    // one that finds no browser says so at once; one that is still there after this may be the browser itself
    for _ in 0..20 {
        match opener.try_wait()? {
            Some(how) if !how.success() => {
                let _ = std::fs::remove_file(file);
                return Err(std::io::Error::other(format!("no browser was opened ({how})")));
            }
            Some(_) => break,
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    std::thread::spawn(move || opener.wait());
    Ok(())
}

/// `more`: headers of its own, each with its line end.
pub(crate) fn send(mut s: &TcpStream, status: u16, kind: &str, more: &str, body: &[u8]) -> std::io::Result<()> {
    // in one piece: `write!` on the socket itself sends each part of it by itself
    let mut all = format!("HTTP/1.1 {status} {}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{more}Connection: close\r\n\r\n", if status == 200 { "OK" } else { "Error" }, body.len()).into_bytes();
    all.extend_from_slice(body);
    s.write_all(&all)?;
    if status != 200 {
        // closed with some of the request unread, the connection is reset, and this answer can go with it
        s.shutdown(Shutdown::Write)?;
        let _ = std::io::copy(&mut Until::new(s, Duration::from_secs(2))?.take(8 << 20), &mut std::io::sink());
    }
    Ok(())
}

pub(crate) fn reply(s: &TcpStream, status: u16, more: &str, v: &Value) -> std::io::Result<()> {
    send(s, status, "application/json", &format!("{more}Cache-Control: no-store\r\n"), v.to_string().as_bytes())
}

/// A key nobody can guess.
pub(crate) fn key() -> Result<String, String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    Ok(crate::hex(&b))
}

/// Takes as long wherever they differ.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub(crate) fn unescape(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(x) => {
                        out.push(x);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a server that answers 200 to all it takes says to these bytes: its status, or 0.
    fn status(sent: &[u8]) -> u16 {
        let (listener, port) = listen(0..1).unwrap();
        std::thread::spawn(move || answer(&listener, |s| match Request::read(&s)? { Some(_) => reply(&s, 200, "", &Value::Null), None => Ok(()) }));
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let _ = s.write_all(sent);
        let mut said = String::new();
        let _ = s.read_to_string(&mut said);
        said.split(' ').nth(1).and_then(|n| n.parse().ok()).unwrap_or(0)
    }

    #[test]
    fn only_a_page_of_this_address_is_answered() {
        let get = |headers: &str| status(format!("GET / HTTP/1.1\r\n{headers}\r\n").as_bytes());
        assert_eq!(get("Host: 127.0.0.1:7427\r\n"), 200);
        assert_eq!(get("Host: localhost:8000\r\nOrigin: http://localhost:8000\r\n"), 200, "through ssh -L");
        for refused in ["", "Host: shop.example:7427\r\n", "Host: 127.0.0.1.shop.example\r\n", "Host: 127.0.0.1:7427\r\nOrigin: http://127.0.0.1:3000\r\n",
            "Host: 127.0.0.1:7427\r\nOrigin: null\r\n", "Host: 127.0.0.1:7427\r\nOrigin: https://127.0.0.1:7427\r\n"] {
            assert_eq!(get(refused), 403, "{refused:?}");
        }
        for refused in ["Host: 127.0.0.1:1\r\nHost: shop.example\r\n", "Host: 127.0.0.1:1\r\nTransfer-Encoding: chunked\r\n",
            "Host: 127.0.0.1:1\r\nContent-Length: 1\r\nContent-Length: 2\r\n", "Host: 127.0.0.1:1\r\nContent-Length: +1\r\n"] {
            assert_eq!(get(refused), 400, "{refused:?}");
        }
        // much of it is never read, and the answer comes all the same
        assert_eq!(status(format!("GET / HTTP/1.1\r\nX: {}", "a".repeat(20 * HEAD as usize)).as_bytes()), 431);
    }

    #[test]
    fn an_answer_goes_in_one_piece() {
        let (listener, port) = listen(0..1).unwrap();
        let mut reader = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (stream, _) = listener.accept().unwrap();
        let first = std::thread::spawn(move || {
            let mut b = [0; 4096];
            let n = reader.read(&mut b).unwrap();
            String::from_utf8_lossy(&b[..n]).into_owned()
        });
        // (it waits in its read by then, and gets what the first write brings)
        std::thread::sleep(Duration::from_millis(100));
        reply(&stream, 200, "X-Shop: open\r\n", &serde_json::json!({"till": 40})).unwrap();
        let first = first.join().unwrap();
        assert!(first.starts_with("HTTP/1.1 200 OK\r\n") && first.ends_with("\r\n\r\n{\"till\":40}"), "{first:?}");
    }

    #[test]
    fn a_request_that_drips_in_has_one_time_for_all_of_it() {
        let (listener, port) = listen(0..1).unwrap();
        let mut drips = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (stream, _) = listener.accept().unwrap();
        std::thread::spawn(move || while drips.write_all(b"a").is_ok() { std::thread::sleep(Duration::from_millis(20)); });
        let began = Instant::now();
        let read = Until::new(&stream, Duration::from_millis(300)).unwrap().read_to_end(&mut vec![]);
        assert!(read.is_err() && began.elapsed() < Duration::from_secs(5), "{read:?} after {:?}", began.elapsed());
    }
}
