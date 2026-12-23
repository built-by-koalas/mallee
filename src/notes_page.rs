//! `mallee notes open`: the notes in your browser, as a doc you read and edit with your agents. The repository's
//! (where it is run) and yours everywhere, side by side: a tree, search, the note drawn, edited in place and saved as
//! you type (from the version you opened: another writer's change is never written over), comments on words,
//! every version and a way back to it. It follows the notes live: an agent's write shows as it lands.
//!
//! Served on 127.0.0.1 only, and every call needs the key in the address it opens, so no other page can
//! read or write your notes. JSON over HTTP; GET /api/events streams a line each time the notes change.
//! `mallee design open` serves its canvas (/design) from this same server and stream.
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::local_http as http;
use crate::notes::Notes;

const PAGE: &str = include_str!("notes_page.html");
const SCRIPT: &str = include_str!("notes_page.js");
/// What the notes page may do, whatever a note says: its own scripts run and none in it, and nothing goes to or comes from
/// outside. (The editor sets styles of its own.)
const POLICY: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; \
base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n";
/// `mallee design open`: the canvas, on the same server and live stream.
const CANVAS: &str = include_str!("design_page.html");
/// The editor (Quill) and markdown both ways (marked in, turndown out), served from mallee itself: nothing from the network.
const LIBS: &[(&str, &str, &str)] = &[
    ("/lib/quill.js", "text/javascript", include_str!("notes_vendor/quill.js")),
    ("/lib/quill.bubble.css", "text/css", include_str!("notes_vendor/quill.bubble.css")),
    ("/lib/marked.js", "text/javascript", include_str!("notes_vendor/marked.umd.js")),
    ("/lib/turndown.js", "text/javascript", include_str!("notes_vendor/turndown.js")),
    ("/lib/turndown-gfm.js", "text/javascript", include_str!("notes_vendor/turndown-plugin-gfm.js")),
];

struct Places {
    repo: Option<PathBuf>,
    mine: PathBuf,
    /// the repository's designs folder
    designs: Option<PathBuf>,
    /// the project an app serves them for; none: the folder this is run in
    root: Option<PathBuf>,
    key: String,
}

impl Places {
    fn dir(&self, scope: &str) -> Result<&Path, String> {
        match scope {
            "mine" => Ok(&self.mine),
            _ => self.repo.as_deref().ok_or_else(|| "not in a git repository: only your notes".to_string()),
        }
    }
}

/// mallee notes open [name]: serves the page, opens it in the browser, runs until ⌃C.
pub fn run(mine: bool, slug: Option<String>, browser: bool) -> Result<(), String> {
    let open = slug.map(|s| format!("&scope={}&note={s}", if mine { "mine" } else { "repo" })).unwrap_or_default();
    serve("Mallee Notes", "/", &open, browser)
}

/// The notes server, opened at `page` (`/` the notes, `/design` the canvas) with `open` after its key.
pub(crate) fn serve(name: &str, page: &str, open: &str, browser: bool) -> Result<(), String> {
    let (listener, places, url) = listen(None, page)?;
    let url = format!("{url}{open}");
    println!("{name}: {url}\n(If the browser shows nothing, open this address. ⌃C to stop)");
    if browser && let Err(e) = http::open_browser(&url) { eprintln!("The browser could not be opened: {e}"); }
    answer(&listener, places);
    Ok(())
}

/// The canvas of the project at `root`, for an app to open: its address, the same each time, served from a thread
/// for as long as the app runs.
pub(crate) fn canvas(root: &Path) -> Result<String, String> {
    static SERVED: std::sync::Mutex<Vec<(PathBuf, String)>> = std::sync::Mutex::new(vec![]);
    let mut served = SERVED.lock().map_err(|e| e.to_string())?;
    if let Some((_, url)) = served.iter().find(|(r, _)| r == root) { return Ok(url.clone()); }
    let (listener, places, url) = listen(Some(root), "/design")?;
    std::thread::spawn(move || answer(&listener, places));
    served.push((root.to_path_buf(), url.clone()));
    Ok(url)
}

/// A port of this machine's for a project's notes and designs, and the address of `page` there, with its key.
fn listen(root: Option<&Path>, page: &str) -> Result<(TcpListener, Places, String), String> {
    let at = root.unwrap_or(Path::new("."));
    let places = Places {
        repo: crate::notes::repo_dir_in(at),
        mine: crate::notes::global_dir(),
        designs: crate::design::repo_dir_in(at),
        root: root.map(Path::to_path_buf),
        key: http::key()?,
    };
    let (listener, port) = http::listen(7427..7447)?;
    let url = format!("http://127.0.0.1:{port}{page}?k={}", places.key);
    Ok((listener, places, url))
}

fn answer(listener: &TcpListener, places: Places) {
    http::answer(listener, move |stream| handle(stream, &places));
}

fn handle(stream: TcpStream, places: &Places) -> std::io::Result<()> {
    let Some(mut r) = http::Request::read(&stream)? else { return Ok(()) };
    let (method, path, len) = (r.method.clone(), r.path.clone(), r.len);
    let path = path.as_str();
    let pages = [("/", "text/html", POLICY, PAGE), ("/notes.js", "text/javascript", "", SCRIPT), ("/design", "text/html", "", CANVAS)];
    if let Some((_, kind, policy, page)) = pages.iter().find(|(p, ..)| *p == path).filter(|_| method == "GET") {
        // the page itself holds nothing: it reads the notes with the key its address carries
        return http::send(&stream, 200, &format!("{kind}; charset=utf-8"), &format!("Cache-Control: no-store\r\n{policy}"), page.as_bytes());
    }
    if let Some((_, kind, text)) = LIBS.iter().find(|(p, _, _)| *p == path).filter(|_| method == "GET") {
        return http::send(&stream, 200, &format!("{kind}; charset=utf-8"), "Cache-Control: max-age=86400\r\n", text.as_bytes());
    }
    // the key as a header (fetch) or in the address (EventSource cannot send headers)
    if !http::same(r.header("x-mallee-key"), &places.key) && !(path == "/api/events" && http::same(&r.q("k"), &places.key)) {
        return reply(&stream, 401, &json!({"error": "open the address mallee notes open printed"}));
    }
    if path == "/api/events" {
        // the designs only for the canvas, which asks: the notes page has no use for their files read every second
        return events(stream, places, r.query.split('&').any(|kv| kv == "designs"));
    }
    if len > 4 * 1024 * 1024 {
        return reply(&stream, 413, &json!({"error": "too large"}));
    }
    let body = r.body()?;
    let q = |k: &str| r.q(k);
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let s = |k: &str| body[k].as_str().unwrap_or("").to_string();
    if path.starts_with("/api/design") {
        return match design(&method, path, &q, &body, places) {
            Ok(v) => reply(&stream, 200, &v),
            Err(e) if e.contains(" now, not ") => reply(&stream, 409, &json!({"error": e})),
            Err(e) => reply(&stream, 400, &json!({"error": e})),
        };
    }
    let scope = if method == "GET" { q("scope") } else { s("scope") };
    let result = places.dir(&scope).and_then(Notes::open).and_then(|mut notes| match (method.as_str(), path) {
        ("GET", "/api/places") => Ok(json!({"repo": places.repo.as_ref().map(|d| d.parent().and_then(Path::parent).map(|p| p.display().to_string()).unwrap_or_default())})),
        ("GET", "/api/notes") => {
            let words: Vec<String> = q("q").split_whitespace().map(str::to_string).collect();
            let all = if words.is_empty() { notes.list()? } else { notes.search(&words)? };
            let unseen: Vec<String> = notes.unseen()?.into_iter().map(|n| n.slug).collect();
            Ok(json!(all.into_iter().map(|n| json!({"slug": n.slug, "title": n.title, "summary": n.summary, "version": n.version, "by": n.by, "at": n.at, "new": unseen.contains(&n.slug)})).collect::<Vec<_>>()))
        }
        ("GET", "/api/note") => {
            let slug = q("slug");
            let n = notes.read(&slug)?.ok_or_else(|| format!("no note {slug}"))?;
            // a card's preview peeks; opening it is reading it
            if q("peek").is_empty() { notes.seen(&slug, n.version)?; }
            Ok(json!({"note": n, "comments": notes.comments(Some(&slug))?, "history": notes.history(&slug)?.into_iter().map(|(v, by, at, title)| json!({"version": v, "by": by, "at": at, "title": title})).collect::<Vec<_>>()}))
        }
        ("GET", "/api/version") => {
            let (title, summary, body, by, at) = notes.version(&q("slug"), q("v").parse().unwrap_or(0))?.ok_or("no such version")?;
            Ok(json!({"title": title, "summary": summary, "body": body, "by": by, "at": at}))
        }
        ("POST", "/api/write") => {
            let base = body["base"].as_i64();
            let n = notes.write(&s("slug"), Some(s("title")), body["summary"].as_str().map(str::to_string), s("body"), None, "you", base)?;
            notes.seen(&n.slug, n.version)?;
            Ok(json!(n))
        }
        ("POST", "/api/comment") => {
            let occurrence = body.get("occurrence").map_or(Ok(0), u32::deserialize).map_err(|e| e.to_string())?;
            notes.comment_at(&s("slug"), &s("quote"), occurrence, &s("text"), "you").map(|id| json!({"id": id}))
        }
        ("POST", "/api/resolve") => notes.resolve(body["id"].as_i64().unwrap_or(0)).map(|_| json!({})),
        ("POST", "/api/revert") => notes.revert(&s("slug"), body["version"].as_i64().unwrap_or(0), "you", body["base"].as_i64()).map(|n| json!(n)),
        _ => Err("no such thing".into()),
    });
    match result {
        Ok(v) => reply(&stream, 200, &v),
        // a write from an older version: 409, so the page offers to take the newer in
        Err(e) if e.contains(" now, not ") => reply(&stream, 409, &json!({"error": e})),
        Err(e) => reply(&stream, 400, &json!({"error": e})),
    }
}

/// The canvas's calls: the designs, one with its frames and open comments, and your comments on it.
fn design(method: &str, path: &str, q: &dyn Fn(&str) -> String, body: &Value, places: &Places) -> Result<Value, String> {
    let s = |k: &str| body[k].as_str().unwrap_or("").to_string();
    let text = || Some(s("text")).filter(|t| !t.trim().is_empty()).ok_or("say something");
    let mut designs = crate::design::Designs::open(places.designs.as_deref().ok_or("not in a git repository: designs are kept in one")?)?;
    // an element clicked on the canvas, on the version drawn: its design, frame, the way to it child by child,
    // and that version. The way is read the same in the .mled as written, step by step, as the browser parsed
    // it (a browser adds a <tbody> the text may not have).
    let clicked = |designs: &crate::design::Designs| -> Result<(String, String, Vec<usize>, i64), String> {
        let (slug, frame, base) = (s("slug"), s("frame"), body["base"].as_i64().unwrap_or(0));
        let path: Vec<usize> = body["path"].as_array().and_then(|a| a.iter().map(|i| i.as_u64().map(|i| i as usize)).collect()).ok_or("no such element")?;
        let tags: Vec<Option<String>> = body["tags"].as_array().map(|a| a.iter().map(|t| t.as_str().map(str::to_ascii_lowercase)).collect()).unwrap_or_default();
        let d = designs.read(&slug)?.ok_or_else(|| format!("no design {slug}"))?;
        if d.version == base { crate::design::same_way(&d.html, &frame, &path, &tags)?; }
        Ok((slug, frame, path, base))
    };
    match (method, path) {
        ("GET", "/api/designs") => Ok(json!(designs.list()?.into_iter().map(|d| json!({"slug": d.slug, "version": d.version, "by": d.by, "at": d.at})).collect::<Vec<_>>())),
        ("GET", "/api/design") => {
            let slug = q("slug");
            let d = designs.read(&slug)?.ok_or_else(|| format!("no design {slug}"))?;
            Ok(json!({"frames": crate::design::frames(&d.html)?, "comments": designs.comments(Some(&slug))?, "design": d}))
        }
        ("GET", "/api/design/editing") => {
            let slug = q("slug");
            let d = designs.read(&slug)?.ok_or_else(|| format!("no design {slug}"))?;
            Ok(json!(match &places.root {
                Some(root) => crate::design::editing_in(root, &slug, &d.html),
                None => crate::design::editing(&slug, &d.html, &mallee_threads::thread::folders()),
            }))
        }
        ("POST", "/api/design/comment") => {
            let (slug, frame, path, base) = clicked(&designs)?;
            designs.comment(&slug, &frame, &path, &text()?, "you", base).map(|id| json!({"id": id}))
        }
        ("POST", "/api/design/text") => {
            let (slug, frame, path, base) = clicked(&designs)?;
            designs.set_text(&slug, &frame, &path, &s("seen"), &text()?, "you", base).map(|d| json!({"version": d.version}))
        }
        ("POST", "/api/design/frame") => {
            let n = |k: &str| body[k].as_i64().unwrap_or(0);
            let size = |k: &str| u32::try_from(n(k)).map_err(|_| "a frame is at least 1 × 1".to_string());
            let f = crate::design::Frame { name: s("name"), width: size("width")?, height: size("height")?, x: n("x"), y: n("y") };
            designs.add_frame(&s("slug"), &f, "you", n("base")).map(|d| json!({"version": d.version}))
        }
        ("POST", "/api/design/reply") => designs.reply(&s("slug"), body["id"].as_i64().unwrap_or(0), &text()?, "you").map(|id| json!({"id": id})),
        ("POST", "/api/design/resolve") => designs.resolve(body["id"].as_i64().unwrap_or(0)).map(|_| json!({})),
        _ => Err("no such thing".into()),
    }
}

/// A line each time either set of notes, or a design, changes (a write here, an agent's, a file edited by hand).
// ponytail: each open page looks every second (a file walk and a query); a watcher if many pages stay open
fn events(mut s: TcpStream, places: &Places, designs: bool) -> std::io::Result<()> {
    write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: keep-alive\r\n\r\n")?;
    let mut last = String::new();
    loop {
        let mut now = String::new();
        for dir in places.repo.iter().chain([&places.mine]) {
            if !dir.join("notes.db").exists() { continue; }
            if let Ok(notes) = Notes::open(dir) {
                for n in notes.list().unwrap_or_default() { now.push_str(&format!("{}:{};", n.slug, n.version)); }
                now.push_str(&format!("c{}|", notes.comments(None).map(|c| c.len()).unwrap_or(0)));
            }
        }
        // opening the designs takes in a .mled an agent edited by hand
        if let Some(designs) = places.designs.as_deref().filter(|d| designs && d.join("designs.db").exists()).and_then(|d| crate::design::Designs::open(d).ok()) {
            for d in designs.list().unwrap_or_default() { now.push_str(&format!("d{}:{};", d.slug, d.version)); }
            // how many, and the last: one resolved and another said within a second still changes it
            let open = designs.comments(None).unwrap_or_default();
            now.push_str(&format!("dc{}:{}|", open.len(), open.iter().map(|c| c.id).max().unwrap_or(0)));
        }
        if now != last {
            write!(s, "data: {}\n\n", json!({"stamp": now}))?;
            last = now;
        } else {
            s.write_all(b": still here\n\n")?;
        }
        s.flush()?;
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

fn reply(s: &TcpStream, status: u16, v: &Value) -> std::io::Result<()> { http::reply(s, status, "", v) }
