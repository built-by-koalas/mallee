//! The two programs as built: only the preview's window needs WebKitGTK, and without it only that program fails.
#![cfg(target_os = "linux")]

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    sync::{Arc, Mutex},
    thread::sleep,
    time::Duration,
};

const APP: &str = env!("CARGO_BIN_EXE_mallee-desktop");
const HELPER: &str = env!("CARGO_BIN_EXE_mallee-preview");
const WEBKIT: &[u8] = b"libwebkit2gtk-4.1.so.0";

/// A folder that goes with its test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("mallee-preview-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn names_webkit(program: &[u8]) -> bool {
    program.windows(WEBKIT.len()).any(|w| w == WEBKIT)
}

fn run(program: &str, url: &str) -> Output {
    Command::new(program).arg(url).output().unwrap()
}

#[test]
fn only_the_helper_links_webkit() {
    let libraries = Command::new("ldd").arg(APP).output().unwrap().stdout;
    let libraries = String::from_utf8(libraries).unwrap();
    assert!(libraries.contains("libc.so"), "{libraries}");
    assert!(!libraries.contains("webkit") && !libraries.contains("libgtk"), "{libraries}");
    assert!(names_webkit(&fs::read(HELPER).unwrap()));
}

#[test]
fn without_its_library_the_helper_ends_with_127() {
    let folder = Folder::new("unloadable");
    let copy = folder.0.join("mallee-preview");
    // The helper asking for a library no system has. A shell writes it: a file this process wrote can be busy to run
    // while another test forks.
    let patch = r#"sed 's/libwebkit2gtk-4\.1\.so\.0/libwebkit2gtk-4.1.so.9/g' "$1" > "$2" && chmod +x "$2""#;
    assert!(Command::new("sh").args(["-c", patch, "sh", HELPER]).arg(&copy).status().unwrap().success());
    let ended = run(copy.to_str().unwrap(), "http://localhost:5173/");
    let why = String::from_utf8_lossy(&ended.stderr);
    assert_eq!(ended.status.code(), Some(127), "{why}");
    assert!(why.contains("libwebkit2gtk-4.1.so.9"), "{why}");
}

#[test]
fn the_helper_takes_only_a_localhost_address() {
    for url in ["https://example.com/", "file:///etc/hosts", "http://localhost:5173@example.com/"] {
        assert_eq!(run(HELPER, url).status.code(), Some(2), "{url}");
    }
}

fn ends(helper: &mut Child) -> bool {
    (0..500).any(|_| {
        sleep(Duration::from_millis(10));
        helper.try_wait().unwrap().is_some()
    })
}

#[test]
fn a_stuck_helper_still_ends_when_the_app_does() {
    // An X server that takes the connection and never answers holds the main thread for good.
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let display = server.local_addr().unwrap().port().checked_sub(6000).expect("a port above X's first");
    let mut helper = Command::new(HELPER)
        .arg("http://localhost:5173/")
        .env("DISPLAY", format!("127.0.0.1:{display}"))
        .env("GDK_BACKEND", "x11")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let held = server.accept().unwrap();
    sleep(Duration::from_millis(100));
    assert!(helper.try_wait().unwrap().is_none(), "stuck");
    drop(helper.stdin.take());
    let ended = ends(&mut helper);
    let _ = helper.kill();
    assert!(ended);
    drop(held);
}

/// A server on a port of its own that answers by path and notes what it was asked.
fn serve(answer: impl Fn(&str) -> String + Send + Sync + 'static) -> (u16, Arc<Mutex<Vec<String>>>) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(vec![]));
    let (notes, answer) = (asked.clone(), Arc::new(answer));
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let (notes, answer) = (notes.clone(), answer.clone());
            // WebKit opens connections ahead of need, so one must not hold up the others.
            std::thread::spawn(move || {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
                let Some(what) = lines.next().and_then(|line| Some(line.rsplit_once(' ')?.0.to_owned())) else { return };
                lines.find(String::is_empty);
                notes.lock().unwrap().push(what.clone());
                let _ = stream.write_all(answer(what.split(' ').nth(1).unwrap()).as_bytes());
            });
        }
    });
    (port, asked)
}

fn page(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

fn redirect(to: &str) -> String {
    format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
}

/// Run it with `--ignored` where there is a display, as under Xvnc.
#[test]
#[ignore = "opens windows"]
fn the_page_itself_never_reaches_another_server_and_no_browser_opens_unasked() {
    let (other, reached) = serve(|path| match path {
        "/bounce" => redirect("http://localhost:1/"),
        _ => page("other"),
    });
    let away = format!("http://localhost:{other}");
    let (own, asked) = serve(move |path| {
        let act = match path {
            "/" => return page("home"),
            "/redirect" => return redirect(&format!("{away}/redirect")),
            "/bounce" => return redirect(&format!("{away}/bounce")),
            "/script" => format!("location = '{away}/script'"),
            "/post" => format!("const f = document.createElement('form'); f.method = 'post'; f.action = '{away}/post'; document.body.append(f); f.submit()"),
            "/link" => format!("const a = document.createElement('a'); a.href = '{away}/link'; document.body.append(a); a.click()"),
            "/window" => format!("window.open('{away}/window')"),
            "/frame" => format!("const f = document.createElement('iframe'); f.src = '{away}/frame'; document.body.append(f)"),
            _ => return page(""),
        };
        // The page asks once more after its move, so it is still there.
        page(&format!("<body><script>onload = () => {{ setTimeout(() => {{ {act} }}, 100); setTimeout(() => fetch('/stayed'), 800) }}</script>"))
    });
    // A browser that only notes what it was given.
    let folder = Folder::new("browser");
    let at = folder.0.display();
    let write = r#"mkdir -p "$1/applications" && printf '#!/bin/sh\necho "$@" >> %s/opened\n' "$1" > "$1/xdg-open" && chmod +x "$1/xdg-open"
        printf '[Desktop Entry]\nType=Application\nName=Fake\nExec=%s/xdg-open %%u\nMimeType=x-scheme-handler/http;\n' "$1" > "$1/applications/fake.desktop"
        printf '[Default Applications]\nx-scheme-handler/http=fake.desktop\n' > "$1/mimeapps.list""#;
    assert!(Command::new("sh").args(["-c", write, "sh"]).arg(&folder.0).status().unwrap().success());
    let opened = || fs::read_to_string(folder.0.join("opened")).unwrap_or_default();
    // A redirect of the address the person opened goes to the browser; nothing the page does by itself does.
    for (path, reaches, browser) in [
        ("/script", None, false),
        ("/post", None, false),
        ("/link", None, false),
        ("/window", None, false),
        ("/frame", Some("GET /frame"), false),
        ("/redirect", None, true),
        ("/bounce", None, true),
    ] {
        let mut helper = Command::new(HELPER)
            .arg(format!("http://localhost:{own}{path}"))
            .env("PATH", format!("{at}:/usr/bin:/bin"))
            .envs(["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"].map(|name| (name, &folder.0)))
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut up = [0; 3];
        helper.stdout.as_mut().unwrap().read_exact(&mut up).unwrap();
        let done = |_| {
            sleep(Duration::from_millis(20));
            if browser { !opened().is_empty() } else { asked.lock().unwrap().contains(&"GET /stayed".to_owned()) }
        };
        assert!((0..250).any(done), "{path}: the page left, or no browser opened: {asked:?} {reached:?}");
        drop(helper.stdin.take());
        assert!(ends(&mut helper), "{path}");
        assert_eq!(std::mem::take(&mut *reached.lock().unwrap()), Vec::from_iter(reaches.map(str::to_owned)), "{path}");
        let expected = if browser { format!("http://localhost:{other}{path}\n") } else { String::new() };
        assert_eq!(opened(), expected, "{path}");
        let _ = fs::remove_file(folder.0.join("opened"));
        asked.lock().unwrap().clear();
    }
}
