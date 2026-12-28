//! `mallee web`: mallee in the browser of this computer. Each window has a stream of its own, a `mallee connect --koala
//! --sessions` as a phone has over ssh, so that what holds for a phone's answers holds here: this only carries lines
//! between the two. `web/src/wire.ts` has all that the page and this say to each other.
//!
//! The page can say words to agents and allow commands. So: 127.0.0.1 alone, each request with the key of this start
//! from a page of this very address, and only the methods listed here.
use crate::{alone, local_http as http};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, RwLock, TryLockError, atomic::{AtomicBool, AtomicU64, Ordering::{Relaxed, SeqCst}}, mpsc};
use std::time::{Duration, Instant};

pub(crate) mod added;
pub mod terminal;
mod terminal_socket;
pub mod desk;
pub(crate) use added::BIG as FILE_LIMIT;
mod documents;
mod folders;
mod words;
use folders::Folders;
use words::Words;

/// The built page: `npm run build` in `web`.
const PAGE: &str = include_str!("../web/dist/index.html");
const FILES: &[(&str, &str, &[u8])] = &[
    ("/app.js", "text/javascript; charset=utf-8", include_bytes!("../web/dist/app.js")),
    ("/pty.js", "text/javascript; charset=utf-8", include_bytes!("../web/dist/pty.js")),
    // (loaded by app.js when the right side is first opened)
    ("/resizable.js", "text/javascript; charset=utf-8", include_bytes!("../web/dist/resizable.js")),
    // (what tooltips are made of, loaded with the first button that has one)
    ("/tooltip.js", "text/javascript; charset=utf-8", include_bytes!("../web/dist/tooltip.js")),
    ("/define-element.js", "text/javascript; charset=utf-8", include_bytes!("../web/dist/define-element.js")),
    ("/app.css", "text/css; charset=utf-8", include_bytes!("../web/dist/app.css")),
    // (IBM Plex, web/THIRD_PARTY_LICENSES.txt: the page asks no other server for letters)
    ("/sans-400.woff2", "font/woff2", include_bytes!("../web/dist/sans-400.woff2")),
    ("/sans-600.woff2", "font/woff2", include_bytes!("../web/dist/sans-600.woff2")),
    ("/sans-ext-400.woff2", "font/woff2", include_bytes!("../web/dist/sans-ext-400.woff2")),
    ("/sans-ext-600.woff2", "font/woff2", include_bytes!("../web/dist/sans-ext-600.woff2")),
    ("/mono-400.woff2", "font/woff2", include_bytes!("../web/dist/mono-400.woff2")),
    ("/mono-ext-400.woff2", "font/woff2", include_bytes!("../web/dist/mono-ext-400.woff2")),
    ("/agy.png", "image/png", include_bytes!("../web/dist/agy.png")),
    ("/claude.png", "image/png", include_bytes!("../web/dist/claude.png")),
    ("/codex.png", "image/png", include_bytes!("../web/dist/codex.png")),
    ("/grok.png", "image/png", include_bytes!("../web/dist/grok.png")),
    ("/koala-small-idle.png", "image/png", include_bytes!("../web/dist/koala-small-idle.png")),
    ("/koala-small-think.png", "image/png", include_bytes!("../web/dist/koala-small-think.png")),
    ("/mallee.png", "image/png", include_bytes!("../web/dist/mallee.png")),
    ("/opencode.png", "image/png", include_bytes!("../web/dist/opencode.png")),
    ("/pi.png", "image/png", include_bytes!("../web/dist/pi.png")),
];
const HEADERS: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; \
base-uri 'none'; form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types 'none'\r\n\
X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Resource-Policy: same-origin\r\n";

/// A browser keeps six connections to one address, and each window's stream holds one. The rest are for a No or a Stop
/// while a start or some words are still on their way.
const WINDOWS: usize = 3;
const BODY: usize = 1 << 20;
/// Whether files are taken for a message: not before the page has a place for them, and each agent was seen with one.
const ADDS: bool = true;
/// The agents that were seen to take a file in mallee, each by itself. To any other none goes, whatever the page asks.
const TAKES_FILES: &[&str] = &["claude"];
/// What no button of the page's uses yet: refused at the door. Each goes from here in the commit that brings its button.
const OFF: &[&str] = &[];
/// Everything on this computer, as the page names it: a place that is missing or empty must not mean it.
pub(crate) const EVERYWHERE: &str = "everywhere";
/// A line at least this often, by which the page knows that it is still connected.
const STILL: Duration = Duration::from_secs(5);
const CHECK_LAYOUT: Duration = Duration::from_millis(300);
/// How often it is looked whether an agent was installed, signed in or out.
const LOOK: Duration = Duration::from_secs(3);
const ANSWER: Duration = Duration::from_secs(30);
/// A worktree made and an agent started.
const START: Duration = Duration::from_secs(120);
/// How long an address is good for.
const CODE: Duration = Duration::from_secs(5 * 60);
/// How long a browser has to come to its address before the person is told it. One that isn't open yet takes some seconds.
const COMES: Duration = Duration::from_secs(20);
/// A stop waits for all that is on its way.
const OWN: Duration = Duration::from_secs(START.as_secs() + 60);
const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Server {
    key: String,
    /// `ADDS`
    adds: bool,
    /// `TAKES_FILES`
    takes: &'static [&'static str],
    /// `OFF`
    off: &'static [&'static str],
    /// 127.0.0.1 and its port, as the page's own requests name it
    host: String,
    streams: Mutex<HashMap<String, Arc<Stream>>>,
    /// the threads of windows that are gone, until their child is, which can still be sending words
    ending: Mutex<HashMap<String, String>>,
    words: Words,
    folders: Folders,
    /// what was done, by the key of each: tried again, it gets the answer there was
    // ponytail: kept until mallee web ends, with its words; let go of by age if a day of them grows large
    done: Mutex<HashMap<String, Done>>,
    /// what an address gives the key for, once
    codes: Mutex<Vec<Code>>,
    previews: Mutex<HashMap<String, documents::Preview>>,
    /// nothing is taken any more
    stopping: AtomicBool,
    /// held by each request that can do something, and by each window's stream until its child has ended
    acts: RwLock<()>,
    windows: RwLock<()>,
    searches: Mutex<()>,
    looks: Mutex<()>,
}

struct Code { code: String, until: Instant, thread: Option<String> }

/// What was asked under a key, and its answer: locked while it is on its way.
struct Done { what: String, answer: Arc<Mutex<Option<Value>>> }

/// A window's child, and what it was asked.
struct Stream {
    finder: crate::api::find::Finder,
    layout_seen: Mutex<Option<crate::tui::Layout>>,
    notices: crate::api::news::Client,
    /// None once the window is gone: the child then lets its thread go and ends
    stdin: Mutex<Option<ChildStdin>>,
    asked: Mutex<HashMap<u64, Asked>>,
    next: AtomicU64,
    /// this computer, as the child names it
    host: OnceLock<String>,
    /// the one it has open
    thread: Mutex<Option<String>>,
    /// who takes files (`TAKES_FILES`); none while `ADDS` is off
    takes: Option<&'static [&'static str]>,
    /// the open thread, its agent, and its pane, as the child said them last: not as the page says
    terminal: Mutex<terminal::Panel>,
    runs: Mutex<(Option<String>, String, Option<String>)>,
    /// what a thread asks, as the window was told it last, and which: read as one, for another can be opened between the two
    asks: Mutex<(Option<String>, Value)>,
    /// the agents' line, as the window was told it last
    agents: Mutex<Value>,
    /// the tab it is of, which keeps its name over a reload
    tab: String,
    /// since when it can't be seen. None: it can, as far as it said
    away: Mutex<Option<Instant>>,
    /// it was let go for another window: what it is told last
    out: OnceLock<Value>,
}

struct Asked {
    answer: mpsc::Sender<Value>,
    /// the line that comes in the stream where the thread changes, once that is done
    opened: Option<Value>,
    /// it can do something: its window isn't let go before it is done
    acts: bool,
    rest: Option<Rest>,
}

/// A person's words that an agent has to be started for: whether it was told them comes later. No thread: a new one's.
struct Rest { key: String, text: String, thread: Option<String>, draft_box: String }

/// A line of the child's: an answer, or an event.
#[derive(Deserialize)]
struct Line {
    id: Option<u64>,
    event: Option<String>,
    thread: Option<String>,
    was: Option<String>,
    target: Option<Value>,
    asks: Option<Value>,
    agent: Option<String>,
    pane: Option<String>,
    threads: Option<Vec<Named>>,
}

/// A thread, and the id it had before its agent named the conversation.
#[derive(Deserialize)]
struct Named { thread: String, was: Option<String> }

#[derive(Deserialize)]
struct Ask {
    stream: String,
    method: String,
    #[serde(default)]
    params: Value,
    #[serde(default)]
    key: Option<String>,
}

/// Mallee in the browser, opened.
pub enum Opened {
    Browser,
    /// no browser opens here: an address that is good once, for a few minutes
    Address(String),
    /// one was opened, and hasn't come to this address, which is still good: it can show an error, as a snap does, which
    /// can't read the file it was given
    Unused(String),
}

/// mallee web [<thread>] [--no-open] | mallee web stop. One server for a person, in a program of its own that goes on
/// without the terminal it was started from, until it is stopped.
pub fn run(args: &[String]) -> Result<(), String> {
    let flags = args.iter().filter(|a| *a == "--no-open").count();
    let names: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--no-open").collect();
    let thread = match names[..] {
        ["--serve"] if flags == 0 => return serve(),
        ["stop"] if flags == 0 => {
            eprintln!("Stopping Mallee web. Waiting for pending changes to finish…");
            println!("{}", if stop()? { "Mallee in the browser is stopped. Your agents go on." } else { "Mallee in the browser is not running." });
            return Ok(());
        }
        [] => None,
        [thread] if !thread.starts_with('-') => Some(thread),
        _ => return Err("mallee web [<thread>] [--no-open]  ·  mallee web stop".into()),
    };
    let ssh = ["SSH_CONNECTION", "SSH_TTY"].iter().any(|v| std::env::var_os(v).is_some_and(|v| !v.is_empty()));
    let away = flags > 0 || ssh;
    if !away { println!("Opening Mallee in the browser…"); }
    match open(thread, away)? {
        Opened::Unused(address) => println!("The browser hasn't come to it yet. If it shows nothing or an error, open this in it: {address}\nIt works once, for a few minutes. mallee web stop ends it."),
        Opened::Browser => println!("Mallee is open in the browser. If it shows nothing: mallee web --no-open\nmallee web stop ends it."),
        Opened::Address(address) => println!("Mallee: {address}\nOpen this in a browser on this computer. It works once, for {} minutes. mallee web stop ends it.", CODE.as_secs() / 60),
    }
    Ok(())
}

/// Opens mallee in the browser, on this thread. The server that runs is used, one of another version replaced.
/// `away`: the person sits at another computer, or wants the address alone.
pub fn open(thread: Option<&str>, away: bool) -> Result<Opened, String> { open_page(thread,away,false) }

pub fn open_page(thread: Option<&str>, away: bool, builder:bool) -> Result<Opened, String> {
    open_at(thread, away, builder, None)
}

pub fn open_design(checkout: &str, name: &str, away: bool) -> Result<Opened, String> {
    open_at(None, away, false, Some((checkout, name)))
}

fn open_at(thread: Option<&str>, away: bool, builder: bool, design: Option<(&str, &str)>) -> Result<Opened, String> {
    crate::mux::missing()?;
    let screen = cfg!(target_os = "macos") || ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|v| std::env::var_os(v).is_some_and(|v| !v.is_empty()));
    // (the server makes the browser's file, and takes it away again: this process can be ended before)
    let ask = json!({"ask": "open", "builder": builder, "design": design, "thread": thread, "file": !away && screen});
    let before = stops()?;
    // (one that hung meanwhile must not begin again what the person ended)
    let overtaken = || if stops()? == before { Ok(()) } else { Err("Mallee in the browser was stopped meanwhile.".to_owned()) };
    let told = {
        let _turn = turn()?;
        overtaken()?;
        let mut told = own(&ask, Duration::from_secs(10));
        // ponytail: its tabs have to be opened again. The old one can hand its socket and key on instead (SHARING.md)
        let numbers = |version: &str| version.split('.').map(|n| n.parse::<u32>().ok()).collect::<Option<Vec<_>>>();
        match told.as_ref().and_then(|t| Some(numbers(t["version"].as_str()?)?.cmp(&numbers(VERSION)?))) {
            Some(std::cmp::Ordering::Greater) => return Err("Mallee was updated: close and open it once.".into()),
            Some(std::cmp::Ordering::Less) => {
                own(&json!({"ask": "stop"}), OWN);
                told = None;
            }
            _ => {}
        }
        match told {
            Some(told) => told,
            None => {
                begin_server()?;
                own(&ask, Duration::from_secs(10)).ok_or("Mallee in the browser was started and does not answer.")?
            }
        }
    };
    overtaken()?;
    let address = told["address"].as_str().ok_or_else(|| told["error"].as_str().unwrap_or("Mallee in the browser gave no address."))?;
    let Some(file) = told["file"].as_str().filter(|file| http::browse(file.as_ref()).is_ok()) else { return Ok(Opened::Address(address.into())) };
    let late = Instant::now() + COMES;
    while Instant::now() < late {
        std::thread::sleep(Duration::from_millis(200));
        let waits = own(&json!({"ask": "waits", "code": address.rsplit('=').next()}), Duration::from_secs(5));
        overtaken()?;
        if waits.is_some_and(|w| w["waits"] == false) {
            let _ = std::fs::remove_file(file);
            return Ok(Opened::Browser);
        }
    }
    Ok(Opened::Unused(address.into()))
}

/// Ends mallee in the browser, once what is on its way is done. False: it wasn't running.
pub fn stop() -> Result<bool, String> {
    // before its turn: an open that waits or hangs then gives up
    std::fs::File::options().append(true).create(true).open(socket()?.with_file_name("stops")).and_then(|mut f| f.write_all(b".")).map_err(|e| e.to_string())?;
    let _turn = turn()?;
    // (one that is ending already may go without a word)
    let runs = UnixStream::connect(socket()?).is_ok();
    if runs && own(&json!({"ask": "stop"}), OWN).is_none() && UnixStream::connect(socket()?).is_ok() { return Err("Mallee in the browser does not end.".into()); }
    Ok(runs)
}

/// In a folder nobody else can look into, by which it is known to be this person's.
fn socket() -> Result<std::path::PathBuf, String> {
    http::private("web").map(|d| d.join("socket")).map_err(|e| format!("mallee's folder for the browser: {e}"))
}

/// How often it was stopped so far.
fn stops() -> Result<u64, String> { Ok(std::fs::metadata(socket()?.with_file_name("stops")).map_or(0, |m| m.len())) }

/// One at a time looks for the server, starts it or ends it.
fn turn() -> Result<std::fs::File, String> {
    let file = socket()?.with_file_name("turn");
    let file = std::fs::File::options().write(true).create(true).truncate(false).open(file).map_err(|e| e.to_string())?;
    let late = Instant::now() + Duration::from_secs(30);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::Error(e)) => return Err(e.to_string()),
            Err(_) if Instant::now() > late => return Err("Mallee in the browser is still being opened or stopped. Try again in a moment.".into()),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// What the server that runs says to this. None: none runs, or it went.
fn own(ask: &Value, wait: Duration) -> Option<Value> {
    let mut s = UnixStream::connect(socket().ok()?).ok()?;
    s.set_read_timeout(Some(wait)).ok()?;
    s.write_all(format!("{ask}\n").as_bytes()).ok()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

/// The tmux server this terminal is in, which one started without TMUX would not find by itself.
fn this_tmux(named: Option<String>, tmux: Option<String>) -> Option<String> {
    if named.is_some_and(|s| !s.is_empty()) { return None; }
    tmux?.rsplitn(3, ',').nth(2).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn begin_server() -> Result<(), String> {
    let exe = crate::executable().map_err(|e| e.to_string())?;
    let mut child = Command::new(exe);
    // it goes on for days: in no worktree's folder, and with no pane of this terminal's for its own
    if let Some(home) = std::env::var_os("HOME") { child.current_dir(home); }
    let var = |k| std::env::var(k).ok();
    if let Some(socket) = this_tmux(var("MALLEE_MUX_TMUX_SOCKET"), var("TMUX")) { child.env("MALLEE_MUX_TMUX_SOCKET", socket); }
    for k in ["TMUX", "TMUX_PANE", "MALLEE_UI_HOST"] { child.env_remove(k); }
    let mut child = child.args(["web", "--serve"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let mut said = String::new();
    let _ = BufReader::new(child.stdout.take().expect("piped")).read_line(&mut said);
    if said.trim() == READY {
        // (this one can go on for days, and is waited for when that ends)
        std::thread::spawn(move || child.wait());
        return Ok(());
    }
    let _ = child.wait();
    Err(if said.trim().is_empty() { "Mallee in the browser could not start.".into() } else { said.trim().into() })
}

const READY: &str = "ready";

/// The server itself. The first line it prints is `ready`, or why it can't be.
fn serve() -> Result<(), String> {
    // away from the terminal, whose end would be its own. (Refused to the first of a group, which a shell made: it has that)
    let _ = rustix::process::setsid();
    let ready = || {
        let socket = socket()?;
        if UnixStream::connect(&socket).is_ok() { return Err("Mallee in the browser is still ending, or does not answer. Try again in a moment.".to_owned()); }
        let _ = std::fs::remove_file(&socket);
        let own = UnixListener::bind(&socket).map_err(|e| format!("{}: {e}", socket.display()))?;
        let (listener, port) = http::listen(7447..7467)?;
        Ok((own, listener, Arc::new(Server::new(http::key()?, format!("127.0.0.1:{port}"), Words::new(crate::config_file("browser-words"), http::key()?)))))
    };
    let (own, listener, server) = match ready() {
        Ok(ready) => { println!("{READY}"); ready }
        Err(e) => { println!("{e}"); return Err(e); }
    };
    crate::switching::watch();
    server.words.added.parts();
    server.words.cleans();
    let asked = server.clone();
    std::thread::spawn(move || for s in own.incoming().flatten() {
        let server = asked.clone();
        std::thread::spawn(move || server.own(s));
    });
    http::answer(&listener, move |stream| server.handle(stream));
    Ok(())
}

fn parse_usage_by(value: Option<&Value>) -> Result<Vec<mallee_threads::usage::By>, String> {
    use mallee_threads::usage::By;
    let Some(raw) = value else { return Ok(vec![By::Agent]); };
    let arr = raw.as_array().ok_or("by must be a list of groupings.")?;
    if arr.is_empty() { return Ok(vec![By::Agent]); }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let by = match item.as_str() {
            Some("agent") => By::Agent,
            Some("project") => By::Project,
            Some("model") => By::Model,
            Some("day") => By::Day,
            Some("thread") => By::Thread,
            _ => return Err("Unknown grouping for usage.".into()),
        };
        if !out.contains(&by) { out.push(by); }
    }
    Ok(out)
}

fn factory_call(method: &str, p: &Value) -> Value {
    use crate::factory::{self, RunState, Screen};
    use std::path::Path;
    let mut rows = vec![];
    let mut seen = std::collections::HashSet::new();
    let apps = crate::apps::Registry::open().and_then(|mut r|r.waiting()).unwrap_or_default();
    let projects = alone::projects(&crate::config_file("projects")).into_iter().filter_map(|root|factory::runs(Path::new(&root)).ok().map(|runs|(root,runs)));
    for (root,runs) in projects.chain(apps.into_iter().map(|r|(r.root.clone(),vec![r]))) {
        for run in runs {
            if run.state.over() || !seen.insert(run.id.clone()) { continue; }
            let ask = run.ask.filter(|_| run.state == RunState::NeedsYou);
            if method == "factory_runs" {
                let steps: Vec<_> = run.setup.workflow.steps.iter().zip(&run.steps).map(|(s,r)|
                    json!({"title":s.title, "owner":s.owner, "passed":r.passed, "skipped":r.skipped.is_some(),
                        "current":run.at.as_ref()==Some(&s.id), "back":s.on_fail})).collect();
                let mut row = json!({"id":run.id, "project":root, "title":run.setup.workflow.title,
                    "goal":run.setup.input.goal, "steps":steps, "ask":ask});
                if crate::api::side::enabled() && let Some(origin) = run.origin_thread {
                    row["origin_thread"] = json!(origin);
                }
                rows.push(row);
            } else if let Some(q) = ask && p["project"] == root && p["question"] == json!(q.key) {
                let Ok(pick) = serde_json::from_value(p["pick"].clone()) else { return refused("Choose a listed option.", "changed") };
                let Some(reason) = p["reason"].as_str().filter(|r| r.len() <= 8192) else { return refused("Check the reason.", "changed") };
                return match factory::answer(Path::new(&root), &q.key, pick, reason, Screen::Browser) {
                    Ok(_) => json!({"result":true}),
                    Err(e) => refused(&e.to_string(), "changed"),
                };
            }
        }
    }
    if method == "factory_runs" { json!({"result":rows}) } else { refused("The question changed. Nothing was sent.", "changed") }
}

/// Read-only usage call: starts `usage::answer` once on a background thread if none runs, and
/// returns `usage::so_far(days, by)` as JSON immediately.
fn ask_usage(p: &Value) -> Result<Value, String> {
    use mallee_threads::usage;
    let days = match p.get("days") {
        Some(v) => v.as_u64().ok_or("days must be a number.")?.clamp(1, u64::from(usage::DAYS)) as u32,
        None => 30,
    };
    let by = parse_usage_by(p.get("by"))?;
    crate::used::report(days, by)
}

/// Every call the page can make, by its name in `wire.ts` (and `find/calls.ts`, a part of it). One that isn't here is refused.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Call { Stacks, StackDiff, Settings, Set, UndoSetting, Find, Suggest, Apply, Installing, Graph, GraphAnswer, GraphStart, GraphControl, Documents, Note, Design, CheckoutDiff, ResolveFinding, Findings, Remarks, Remark, Offers, OpenOffer, Editor, Story, Actions, Do, Panes, SavePanes, PaneAction, Looks, News, Popups, Popup, Inbox, Tasks, Task, Side, SideSet, Terminals, AgentReady, TerminalTab, Terminal, TerminalIo, Open, Home, Places, Read, Say, Begin, Kept, Draft, Queue, Unqueue, Interrupt, Start, Folders, Add, Visible, Stop, Plan, Review, Usage, Used, Limits, UsageDecisions, Apps, AppRead, AppAct, AppDraft, AppEdit, FactoryRuns, FactoryAnswer, UsageAsk, Answer, Switch, SwitchMarked, Fork, TakeBack, Keep,
    Commands, Names, Unadd, Older, Search, Rename, Mark, ThreadEnds, ThreadEnd, ThreadDelete, Mode, PlanStart, PlanComment,
    StopLook, StopWork, StopClose, Lift, BackLook, BackAnswer, Picture, File, CodexHooks, CodexHookApprove, StackAction, WorktreeName }

#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    /// looks only
    Reads,
    /// changes what mallee keeps or shows, and done twice it comes to the same
    Keeps,
    /// reaches an agent or starts a program: refused without a key of its own for the press, and done once for each
    Acts,
}

fn listed_project<'a>(params: &'a Value, projects: &[String]) -> Result<&'a str, String> {
    params["project"].as_str().filter(|root| projects.iter().any(|p| p == root)).ok_or_else(|| "Choose a listed project.".into())
}

impl Call {
    fn of(name: &str) -> Option<Call> { serde_json::from_value(name.into()).ok() }

    /// (no `_` here: a new call must say it. In doubt it acts)
    fn does(self) -> Does {
        match self {
            Call::Stacks | Call::StackDiff | Call::Settings | Call::Find | Call::Installing | Call::Graph | Call::Documents | Call::CheckoutDiff | Call::Findings | Call::Remarks | Call::Offers | Call::Editor | Call::Story | Call::Actions | Call::Panes | Call::News | Call::Popups | Call::Inbox | Call::Tasks | Call::Side | Call::Terminals | Call::AgentReady | Call::Places | Call::Read | Call::Folders | Call::Plan | Call::Review | Call::Picture | Call::File | Call::Usage | Call::Used | Call::UsageDecisions | Call::Apps | Call::AppDraft | Call::AppRead | Call::FactoryRuns
            | Call::Commands | Call::Names | Call::Older | Call::Search | Call::ThreadEnds | Call::StopLook | Call::BackLook | Call::CodexHooks | Call::WorktreeName => Does::Reads,
            Call::Set | Call::UndoSetting | Call::Apply | Call::Note | Call::Design | Call::ResolveFinding | Call::Remark | Call::Do | Call::SavePanes | Call::PaneAction | Call::Looks | Call::SideSet | Call::TerminalIo | Call::Open | Call::Home | Call::Kept | Call::Draft | Call::Unqueue | Call::Add | Call::Visible | Call::Stop
            | Call::Unadd => Does::Keeps,
            Call::Popup | Call::Task | Call::Suggest | Call::GraphAnswer | Call::GraphStart | Call::GraphControl | Call::OpenOffer | Call::TerminalTab | Call::Terminal | Call::Say | Call::Begin | Call::Queue | Call::Interrupt | Call::Start | Call::Limits | Call::UsageAsk | Call::AppEdit | Call::AppAct | Call::FactoryAnswer | Call::Answer
            | Call::Switch | Call::Fork | Call::TakeBack | Call::Keep
            | Call::Rename | Call::Mark | Call::ThreadEnd | Call::ThreadDelete
            | Call::Mode | Call::PlanStart | Call::PlanComment
            | Call::SwitchMarked | Call::StopWork | Call::StopClose | Call::Lift | Call::BackAnswer | Call::CodexHookApprove | Call::StackAction => Does::Acts,
        }
    }
}

/// What is passed on of a request, with only the fields it has. None: not a method of the page's.
fn passed(method: &str, p: &Value) -> Option<Value> {
    let target = || match &p["target"] {
        Value::Null => Value::Null,
        t => json!({"pane": t["pane"], "pid": t["pid"], "agent": t["agent"], "conv": t["conv"], "machine": t["machine"]}),
    };
    Some(match method {
        // (`glance`: shown in the inbox, where a thread isn't read)
        "open" if p["glance"] == true => json!({"thread": p["thread"], "glance": true}),
        "open" | "read" | "review" | "plan" | "thread_ends" => json!({"thread": p["thread"]}),
        "picture" => json!({"thread": p["thread"], "path": p["path"], "before": p["before"] == true}),
        "file" => json!({"thread": p["thread"], "path": p["path"]}),
        "thread_end" | "thread_delete" => json!({"thread": p["thread"], "stamp": p["stamp"]}),
        "places" if p["models"] == true => json!({"models":true}),
        "home" | "places" => json!({}),
        "older" => json!({"of": p["of"], "next": p["next"]}),
        "search" => {
            let mut search = json!({"words": p["words"], "next": p["next"]});
            if let Some(t) = p.get("thread").filter(|v| !v.is_null()) { search["thread"] = t.clone(); }
            search
        }
        "rename" => json!({"thread": p["thread"], "name": p["name"]}),
        "mark" => {
            let mut mark = json!({"thread": p["thread"]});
            for k in crate::find::MARKS { if let Some(on) = p.get(k) { mark[k] = on.clone(); } }
            mark
        }
        "commands" => json!({"thread": p["thread"], "agent": p["agent"]}),
        "names" => json!({"thread": p["thread"], "typed": p["typed"]}),
        "say" => {
            let mut say = json!({"thread": p["thread"], "target": target(), "text": p["text"], "steer": p["steer"] == true});
            // (for a thread at rest: the model its agent is started with, and what the window showed as it was chosen)
            for k in ["from", "with"] { if let Some(c) = p.get(k).filter(|c| !c.is_null()) { say[k] = json!({"agent": c["agent"], "model": c["model"], "effort": c["effort"]}); } }
            for k in ["never_asks", "ends_programs"] { if p[k] == true { say[k] = json!(true); } }
            if p["startup"].is_string() { say["waited"] = json!(true); }
            for k in ["goes_on", "again"] { if let Some(v) = p.get(k) { say[k] = v.clone(); } }
            say
        }
        "interrupt" => json!({"thread": p["thread"], "target": target()}),
        "switch" => {
            let choice = |c: &Value| json!({"agent": c["agent"], "model": c["model"], "effort": c["effort"]});
            json!({"thread": p["thread"], "target": target(), "from": choice(&p["from"]), "to": choice(&p["to"]), "ends_programs": p["ends_programs"] == true})
        }
        "fork" => {
            let choice = |c: &Value| json!({"agent": c["agent"], "model": c["model"], "effort": c["effort"]});
            json!({"thread": p["thread"], "target": target(), "text": p["text"], "from": choice(&p["from"]),
                "to": p.get("to").filter(|to| !to.is_null()).map(choice), "never_asks": p["never_asks"] == true})
        }
        "take_back" => json!({"thread": p["thread"], "target": target(), "id": p["id"]}),
        "plan_start" => json!({"thread": p["thread"], "target": target(), "version": p["version"]}),
        // (one more than may be sent: too many are refused, not cut)
        "plan_comment" => json!({"thread": p["thread"], "target": target(), "version": p["version"],
            "comments": p["comments"].as_array().into_iter().flatten().take(crate::open::COMMENTS + 1).map(|c| json!({"n": c["n"], "line": c["line"], "words": c["words"]})).collect::<Vec<_>>()}),
        "mode" => json!({"thread": p["thread"], "target": target(), "from": p["from"], "to": p["to"], "never_asks": p["never_asks"] == true}),
        "keep" => json!({"thread": p["thread"], "id": p["id"], "pane": p["pane"],
            "sides": p["sides"].as_array().into_iter().flatten().take(3).map(|s| json!({"pane": s["pane"], "pid": s["pid"]})).collect::<Vec<_>>()}),
        "start" => {
            let mut start = json!({"machine": p["machine"], "project": p["project"], "worktree": p["worktree"], "branch": p["branch"],
                "agent": p["agent"], "model": p["model"], "effort": p["effort"], "text": p["text"]});
            for k in ["base", "existing", "task"] { if let Some(v) = p.get(k) { start[k] = v.clone(); } }
            start
        }
        // each field of the question, missing ones too: one the child would pass over because it isn't there is a difference
        "answer" => {
            let question: serde_json::Map<_, _> = QUESTION.iter().map(|&k| (k.to_owned(), p["question"][k].clone())).collect();
            let mut answer = json!({"thread": p["thread"], "target": target(), "question": question});
            for k in ["n", "text", "ticked"] { if let Some(v) = p.get(k) { answer[k] = v.clone(); } }
            answer
        }
        _ => return None,
    })
}

/// What a window's child found may be done about its agent's model.
#[derive(Deserialize)]
struct Switches { pane: String, pid: u32, conv: String, model: String, effort: String, was: (String, String),
    /// the one that waits, as the window was shown it
    waits: Option<String> }

impl Switches {
    /// Carried out here, whatever becomes of the window. `id` is the key of the press.
    fn goes(self, id: &str) -> Value {
        use crate::switching::{self, At, Switch};
        if crate::mux::pid(&self.pane) != Some(self.pid) { return refused("The agent is gone. Nothing was switched.", "gone"); }
        // what runs already: one that waits is put away by that
        if (&self.model, &self.effort) == (&self.was.0, &self.was.1) {
            return match (switching::read(&self.pane), self.waits) {
                (Err(e), _) => refused(&e, "failed"),
                (Ok(_), Some(id)) => switching::take_back(&self.pane, &id).map_or_else(|e| refused(&e, switching::code(&e)), |()| json!({"result": {"at": "now", "id": id}})),
                (Ok(Some(s)), None) if matches!(s.at, At::Waits | At::Going) => refused("Another switch was chosen since. Look again.", "changed"),
                (Ok(_), None) => json!({"result": {"at": "now", "id": id}}),
            };
        }
        let switch = Switch { id: id.into(), pid: self.pid, conv: self.conv, model: self.model, effort: self.effort, was: self.was, at: At::Waits, why: None, put_away: false, fresh: false, browser: true, agent: String::new() };
        match switching::choose(&self.pane, switch) {
            Ok(None) => json!({"result": {"at": "waits", "id": id}}),
            Ok(Some(job)) => {
                std::thread::spawn(move || job.run());
                json!({"result": {"at": "now", "id": id}})
            }
            Err(why) => not_switched(why),
        }
    }
}

fn not_switched(why: crate::session::NotSwitched) -> Value {
    let mut told = crate::serve::not_switched(why).reply(Value::Null);
    if let Some(t) = told.as_object_mut() { t.remove("id"); }
    told
}

/// All of a question but the agent's own cursor and ticks, which move while it is the same.
const QUESTION: [&str; 22] = ["request", "prompt", "kind", "text", "options", "notes", "multi", "tabs", "tab", "custom", "write_in",
    "asked_by", "machine", "cwd", "command", "whole", "once", "deny", "plan", "plan_version", "no_plan", "change"];

/// Whether this answers what the window was shown last, and may from there. The child then holds it to what is asked now.
fn answers(shown: &Value, p: &Value) -> Result<(), Value> {
    let asked = &p["question"];
    if !shown.is_object() || QUESTION.iter().any(|&k| asked[k] != shown[k]) { return Err(refused("The question changed or closed. Nothing was sent.", "changed")); }
    if !shown["request"].is_string() { return Err(refused("This can only be answered in its own terminal. Nothing was sent.", "unsupported")); }
    // what it lets run isn't known whole: a no is all it can be given
    let no = shown["deny"].is_u64() && p["n"] == json!([shown["deny"]]) && p.get("text").is_none();
    if may_be_a_plan(shown) && !no { return Err(refused("This approves a plan, or may do so. Answer it in its own terminal. Nothing was sent.", "unsupported")); }
    // but for an edit whose change was shown whole beside it, once that is let out: that one, this once
    let once = shown["once"].is_u64() && p["n"] == json!([shown["once"]]) && p.get("text").is_none();
    let edit = crate::serve::tall_yes(once, shown).is_some();
    if shown["kind"] != "question" && shown["whole"] != true && !no && !edit {
        return Err(refused("The whole request is shown only in its own terminal. Answer it there. Nothing was sent.", "unsupported"));
    }
    Ok(())
}

/// A plan gets its yes only by the version the window was shown, which the child compares with file and transcript once more.
/// Whatever else is one, or isn't known to be none, gets no yes in the browser. By the agent's tool, never by the words of its
/// choices. A mallee on another machine may be older and not say it.
fn may_be_a_plan(shown: &Value) -> bool {
    if shown["plan"] == true { return !shown["plan_version"].is_string(); }
    shown["no_plan"] == false || shown["kind"] == "question" && shown["no_plan"] != true
}

fn refused(error: &str, code: &str) -> Value {
    let mut reply=json!({"error":error,"code":code});
    if crate::api::side::enabled(){
        let (kind,undo)=crate::api::failure::describe(error);
        reply["kind"]=json!(kind);
        if let Some(text)=undo{reply["undo"]=json!(text);}
    }
    reply
}

const OPEN_AGAIN: &str = "Open it from Mallee again: its address is good once, for a few minutes.";
const STOPPED: &str = "Mallee in the browser was stopped. Your agents go on.";

/// A stop of all agents as the page is told it.
pub(crate) fn halt_said(h: &crate::halt::Halt) -> Value {
    if h.place == crate::halt::EVERYWHERE { json!({"place": EVERYWHERE, "at": h.at}) }
    else { json!({"place": h.place, "name": crate::halt::named(&h.place), "at": h.at}) }
}

fn lost() -> Value { refused("The connection was lost. Nothing was sent.", "stream") }

fn maybe() -> Value { refused("The connection was lost on the way. Look whether it was done before you do it again.", "maybe") }

/// Whether it is known that nothing was done: then the same can be tried again.
/// Why no file can go to this agent, in the person's words. None: it can.
fn no_files(takes: Option<&[&str]>, agent: &str) -> Option<String> {
    match takes {
        None => Some("Files can't be added in the browser yet.".into()),
        Some(takes) if takes.contains(&agent) => None,
        Some(_) if agent.is_empty() => Some("It isn't known which agent would get them.".into()),
        Some(_) => Some(format!("{agent} wasn't seen to take files in mallee yet.")),
    }
}

fn no_files_for(takes: Option<&[&str]>, agent: &str, pane: Option<&str>) -> Option<String> {
    if takes.is_some() && pane.is_some_and(crate::wired::takes_images) {
        return None;
    }
    no_files(takes, agent)
}

fn nothing_was_sent(told: &Value) -> bool {
    matches!(told["code"].as_str(), Some("gone" | "changed" | "occupied" | "busy" | "draft" | "own_screen" | "asks" | "failed" | "cut" | "rule" | "limit" | "not_offered" | "never_asks" | "another_turn" | "held" | "unsure" | "answered" | "not_started" | "unsupported" | "unsaved" | "went_on" | "command" | "stream"))
}

pub(crate) fn is_key(key: &str) -> bool { (8..=64).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') }

impl Server {
    fn new(key: String, host: String, words: Words) -> Self {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
        let folders = Folders { home: home.canonicalize().unwrap_or(home), projects: crate::config_file("projects"), known: Mutex::default() };
        Self { key, adds: ADDS, takes: TAKES_FILES, off: OFF, host, words, folders, streams: Mutex::default(), ending: Mutex::default(), done: Mutex::default(), codes: Mutex::default(), previews: Mutex::default(), stopping: AtomicBool::new(false), acts: RwLock::default(), windows: RwLock::default(), searches: Mutex::default(), looks: Mutex::default() }
    }

    /// What a mallee of this person's asks, over the socket only they can reach.
    fn own(&self, s: UnixStream) {
        let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
        let mut line = String::new();
        if BufReader::new((&s).take(4096)).read_line(&mut line).is_err() { return; }
        let ask: Value = serde_json::from_str(&line).unwrap_or_default();
        let say = |v: Value| { let _ = writeln!(&s, "{v}"); };
        match ask["ask"].as_str() {
            Some("open") if !self.stopping.load(SeqCst) => match self.address(ask["thread"].as_str()) {
                Ok(address) => {
                    let address = if let (Some(path), Some(name)) = (ask["design"][0].as_str(), ask["design"][1].as_str()) {
                        let encode = |s: &str| s.bytes().map(|b| format!("%{b:02X}")).collect::<String>();
                        address.replace("/#c=", &format!("/p/{}/design/{}#c=", encode(path), encode(name)))
                    } else if ask["builder"] == true { address.replace("/#c=", "/build#c=") } else { address };
                    let file = (ask["file"] == true).then(|| http::leads_to(&address).ok()).flatten().map(|f| f.to_string_lossy().into_owned());
                    say(json!({"version": VERSION, "address": address, "file": file}));
                }
                Err(e) => say(json!({"version": VERSION, "error": e})),
            },
            Some("waits") => say(json!({"waits": self.waits(ask["code"].as_str().unwrap_or(""))})),
            Some("stop") => {
                self.stop();
                say(json!({"stopped": true}));
                self.end();
            }
            // it ends: whoever asks begins another once it has
            Some("open") => loop { std::thread::sleep(Duration::from_secs(1)); },
            _ => {}
        }
    }

    /// Behind the #, so that it is in no request.
    fn address(&self, thread: Option<&str>) -> Result<String, String> {
        let (code, now) = (http::key()?, Instant::now());
        let mut codes = self.codes.lock().unwrap();
        codes.retain(|c| c.until > now);
        codes.push(Code { code: code.clone(), until: now + CODE, thread: thread.map(Into::into) });
        Ok(format!("http://{}/#c={code}", self.host))
    }

    /// Whether no browser came with this code yet.
    fn waits(&self, code: &str) -> bool { self.codes.lock().unwrap().iter().any(|c| http::same(&c.code, code)) }

    /// The key, for a code that is good. It is spent before the key is given.
    fn enter(&self, code: &str) -> Option<Value> {
        let spent = {
            let mut codes = self.codes.lock().unwrap();
            codes.retain(|c| c.until > Instant::now());
            let at = codes.iter().position(|c| http::same(&c.code, code))?;
            codes.remove(at)
        };
        let mut told = json!({"key": self.key});
        if let Some(thread) = spent.thread { told["thread"] = json!(thread); }
        Some(told)
    }

    /// Takes nothing more, lets what is on its way be done, then has each window's child end, and the window told.
    // A slow history read must not delay shutdown. Keep drafts and deliveries protected.
    fn protect_write(&self, method: &str) -> Option<std::sync::RwLockReadGuard<'_, ()>> {
        if self.stopping.load(SeqCst) || Call::of(method)?.does() == Does::Reads { return None; }
        self.acts.read().ok()
    }

    fn stop(&self) { self.stop_within(START + Duration::from_secs(5)); }

    /// `acts`: how long what is on its way has at most, for a child that hangs never takes what it is told.
    fn stop_within(&self, acts: Duration) {
        self.stopping.store(true, SeqCst);
        // what began before that has this; what comes after sees that it is too late
        let late = Instant::now() + acts;
        while matches!(self.acts.try_write(), Err(TryLockError::WouldBlock)) && Instant::now() < late { std::thread::sleep(Duration::from_millis(50)); }
        crate::switching::finish(late);
        for stream in self.streams.lock().unwrap().values() { stream.close(); }
        let late = Instant::now() + Duration::from_secs(35);
        while self.windows.try_write().is_err() && Instant::now() < late { std::thread::sleep(Duration::from_millis(50)); }
    }

    fn end(&self) -> ! {
        if let Ok(socket) = socket() { let _ = std::fs::remove_file(socket); }
        std::process::exit(0)
    }

    fn handle(&self, stream: TcpStream) -> std::io::Result<()> {
        let Some(mut r) = http::Request::read(&stream)? else { return Ok(()) };
        let say = |status: u16, v: Value| http::reply(&stream, status, HEADERS, &v);
        // a page of any other address, by whatever name, is not this one
        if r.header("host") != self.host { return say(403, refused(OPEN_AGAIN, "key")); }
        let api = r.path.starts_with("/api/");
        if !api {
            if r.method != "GET" { return say(405, json!({"error": "Only GET."})); }
            if (r.path.starts_with("/doc-editor") || r.path.starts_with("/lib/")) && crate::api::side::enabled() {
                // The sandboxed editor has an opaque origin. These public assets contain no user data.
                const STATIC: &str = "X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n";
                if let Some((_, kind, text)) = crate::notes_page::LIBS.iter().find(|(path, ..)| *path == r.path) {
                    return http::send(&stream, 200, kind, STATIC, text.as_bytes());
                }
                if r.path == "/doc-editor.js" {
                    return http::send(&stream, 200, "text/javascript", STATIC, include_bytes!("web/editor.js"));
                }
                if r.path == "/doc-editor" && r.header("sec-fetch-dest") == "iframe" {
                    return http::send(&stream, 200, "text/html; charset=utf-8", documents::EDITOR, include_bytes!("web/editor.html"));
                }
            }
            if let Some(file) = FILES.iter().find(|(path, ..)| *path == r.path) {
                return http::send(&stream, 200, file.1, &format!("{HEADERS}Cache-Control: no-store\r\n"), file.2);
            }
            // xterm generates its font and colour rules at runtime. Allow those styles for this page only.
            let nonce = http::key().map_err(std::io::Error::other)?;
            let headers = HEADERS.replace("style-src 'self'", &format!("style-src 'self' 'nonce-{nonce}'"));
            let headers = if crate::api::side::enabled() {
                headers.replace("frame-ancestors 'none'", "frame-ancestors 'none'; frame-src 'self'")
            } else { headers };
            let page = PAGE.replace("<script ", &format!("<script nonce=\"{nonce}\" "));
            return http::send(&stream, 200, "text/html; charset=utf-8", &format!("{headers}Cache-Control: no-store\r\n"), page.as_bytes());
        }
        // Browsers cannot set a custom header on an upgrade. Authenticate the first frame.
        if r.method == "GET" && r.path == "/api/terminals" {
            return self.terminal_socket(stream, &r);
        }
        if r.method == "GET" && let Some(ticket) = r.path.strip_prefix("/api/frame/") {
            if r.header("sec-fetch-dest") != "iframe" || r.header("sec-fetch-site") != "same-origin" {
                return say(403, refused("Open the design in Mallee.", "key"));
            }
            return match self.frame_html(ticket) {
                Ok(html) => http::send(&stream, 200, "text/html; charset=utf-8", documents::POLICY, html.as_bytes()),
                Err(e) => say(404, refused(&e, "gone")),
            };
        }
        let enters = r.path == "/api/enter";
        if !enters && !http::same(r.header("x-mallee-key"), &self.key) { return say(401, refused(OPEN_AGAIN, "key")); }
        match (r.method.as_str(), r.path.as_str()) {
            ("GET", "/api/stream") => self.stream(stream, r.header("x-mallee-tab"), r.header("x-mallee-opens") == "1"),
            ("POST", "/api/do" | "/api/enter") => {
                if r.header("origin") != format!("http://{}", self.host) { return say(403, json!({"error": "Another page asked for this."})); }
                if r.header("content-type").split(';').next() != Some("application/json") { return say(415, json!({"error": "Only JSON."})); }
                if r.len > BODY { return say(413, json!({"error": "This is too long to send."})); }
                let body = r.body()?;
                if enters {
                    let code = serde_json::from_slice::<Value>(&body).unwrap_or_default();
                    return match self.enter(code["code"].as_str().unwrap_or("")) {
                        Some(told) => say(200, told),
                        None => say(401, refused(OPEN_AGAIN, "key")),
                    };
                }
                match serde_json::from_slice::<Ask>(&body) {
                    Ok(ask) if ask.method == "stop" => {
                        let _ = say(200, json!({"result": true}));
                        self.stop();
                        self.end()
                    }
                    Ok(ask) => {
                        // (until its answer is out: a stop waits for this, and must not leave the page in doubt)
                        let _act = self.protect_write(&ask.method);
                        say(200, self.ask(&ask))
                    }
                    Err(e) => say(400, json!({"error": format!("Not a request: {e}")})),
                }
            }
            ("POST", "/api/file") => self.file(&stream, &mut r),
            ("GET", path) if path.starts_with("/api/file/") => match self.words.added.shown(&path["/api/file/".len()..]).filter(|_| self.takes_now().is_some_and(|takes| !takes.is_empty())) {
                Some((kind, bytes)) => http::send(&stream, 200, kind, &format!("{HEADERS}Cache-Control: no-store\r\n"), &bytes),
                None => say(404, refused("There is no such picture.", "gone")),
            },
            _ => say(404, json!({"error": "There is no such thing."})),
        }
    }

    /// Bytes for the box of a thread: the body is all of one file. A stop doesn't wait for them, so nothing of `acts` is held.
    fn file(&self, socket: &TcpStream, r: &mut http::Request) -> std::io::Result<()> {
        // (one that is refused before it was read isn't answered with 200: what still comes is then read away, see `send`)
        let no = |status: u16, why: Value| http::reply(socket, status, HEADERS, &why);
        if r.header("origin") != format!("http://{}", self.host) { return no(403, json!({"error": "Another page asked for this."})); }
        if self.takes_now().is_none_or(|takes| takes.is_empty()) { return no(404, refused("Files can't be added in the browser yet.", "unsupported")); }
        if r.header("content-type") != "application/octet-stream" { return no(415, json!({"error": "Only the bytes of a file."})); }
        if r.len == 0 { return no(400, refused("An empty file can't be added.", "unsupported")); }
        let len = r.len as u64;
        if len > added::BIG { return no(413, refused(&format!("Too big: at most {} MB.", added::BIG >> 20), "big")); }
        if self.stopping.load(SeqCst) { return no(409, refused(STOPPED, "stream")); }
        let (thread, name, window) = (http::unescape(r.header("x-mallee-thread")), http::unescape(r.header("x-mallee-name")), r.header("x-mallee-stream").to_owned());
        let told = self.receive_file(thread, name, window, len, |to| r.body_into(to, added::SLOW));
        match told {
            Ok(file) => http::reply(socket, 200, HEADERS, &json!({"result": file})),
            Err(why) => no(409, why),
        }
    }

    fn receive_file(&self, thread:String, name:String, window:String, len:u64, body:impl FnOnce(&mut std::fs::File)->std::io::Result<()>) -> Result<added::Added,Value> {
        // a thread that isn't there yet has only its box. Any other is the one this window has, and its agent can read what lies here
        if let Some(project) = thread.strip_prefix("new:").filter(|project| std::path::Path::new(project).is_absolute()) {
            if !self.streams.lock().unwrap().contains_key(&window) { return Err(lost()); }
            if let Err(why) = crate::api::Backend::everywhere().and_then(|backend| backend.places(project)) {
                return Err(refused(&why, "changed"));
            }
        } else if thread != "new" {
            let Some(stream) = self.streams.lock().unwrap().get(&window).cloned() else { return Err(lost()) };
            let its = stream.thread.lock().unwrap().clone();
            if !its.is_some_and(|its| self.same(&its, &thread)) { return Err(refused("That thread isn't open here any more.", "gone")); }
            let (agent, pane) = self.runs_pane(&stream, &thread);
            if let Some(why) = no_files_for(self.takes_now(), &agent, pane.as_deref()) { return Err(refused(&why, "unsupported")); }
            let told = stream.ask("here", json!({"thread": thread}), None, false);
            if told.get("error").is_some() { return Err(told); }
        }
        self.words.cleans();
        self.words.added.receive(&name, len, body).and_then(|file| {
            let may = |now: &str| if self.elsewhere(&thread, now, &window) { Err(refused("Another window has this thread now. The file wasn't kept.", "changed")) } else { Ok(()) };
            self.words.adds(&thread, &file, &may).map(|()| file)
        })
    }

    fn takes_now(&self) -> Option<&'static [&'static str]> { self.adds.then_some(self.takes) }

    /// The agent and pane of this thread, where it is the one the window has open.
    fn runs_pane(&self, stream: &Stream, thread: &str) -> (String, Option<String>) {
        let (open, agent, pane) = stream.runs.lock().unwrap().clone();
        if open.is_some_and(|open| self.same(&open, thread)) { (agent, pane) } else { (String::new(), None) }
    }

    /// Words with files go only to an agent that takes them: said here, whatever the page shows. A switch goes to the one
    /// it names, a start to the one it starts, the rest to the thread's, as the child said it. A fork takes none.
    fn takes_them(&self, method: &str, p: &Value, stream: &str) -> Result<(), Value> {
        let Some(stream) = self.streams.lock().unwrap().get(stream).cloned() else { return Err(lost()) };
        let thread = p["thread"].as_str().unwrap_or("");
        let named = |who: &Value| who["agent"].as_str().map(str::to_owned);
        // the first words of a fork: not proven yet that its agent takes a picture among them as a picture
        if method == "fork" { return Err(refused("Send the picture with your next message. Nothing was started.", "unsupported")); }
        let to: Vec<(String, Option<String>)> = match method {
            "start" => vec![(named(p).unwrap_or_default(), None)],
            _ => match named(&p["with"]).filter(|with| named(&p["from"]).as_ref() != Some(with)) {
                Some(with) => vec![(with, None)],
                // (and the one that was looked at, where it is another by now)
                None => [
                    Some(self.runs_pane(&stream, thread)),
                    named(&p["target"]).map(|a| (a, p["target"]["pane"].as_str().map(str::to_owned))),
                ].into_iter().flatten().collect(),
            },
        };
        match to.iter().find_map(|(agent, pane)| no_files_for(self.takes_now(), agent, pane.as_deref())) {
            Some(why) => Err(refused(&format!("{why} Nothing was {}.", if method == "start" { "started" } else { "sent" }), "unsupported")),
            None => Ok(()),
        }
    }

    fn ask(&self, ask: &Ask) -> Value {
        if self.stopping.load(SeqCst) { return refused(STOPPED, "stream"); }
        let off = self.off.contains(&&*ask.method);
        let Some(call) = Call::of(&ask.method).filter(|_| !off) else { return refused("Mallee in the browser can't do that yet.", "unsupported") };
        if call.does() != Does::Acts { return self.act(ask, ""); }
        let Some(key) = ask.key.as_deref().filter(|k| is_key(k)) else {
            return json!({"error": "Send a key of its own with each thing done."});
        };
        // Only messages carry draft bookkeeping. On an answer, `n` is the choice itself.
        let mut what = ask.params.clone();
        if matches!(call, Call::Say | Call::Queue | Call::Start) && let Some(what) = what.as_object_mut() {
            for k in ["draft", "over", "seen", "done", "n", "again"] { what.shift_remove(k); }
        }
        self.once(key, format!("{} {what}", ask.method), || self.act(ask, key))
    }

    /// Does what was asked under this key, once.
    fn once(&self, key: &str, what: String, act: impl FnOnce() -> Value) -> Value {
        let answer = {
            let mut done = self.done.lock().unwrap();
            let done = done.entry(key.into()).or_insert_with(|| Done { what: what.clone(), answer: Arc::default() });
            if done.what != what { return refused("That was asked for something else before. Nothing was sent.", "changed"); }
            done.answer.clone()
        };
        // (tried again while it is on its way, it waits here)
        let Ok(mut answer) = answer.lock() else { return maybe() };
        if let Some(told) = &*answer { return told.clone(); }
        let told = act();
        // a start and a fork are known by their key on disk too: asked again it goes on where it failed, and gives a thread that began
        if told.get("result").is_some() || !(what.starts_with("start ") || what.starts_with("fork ") || nothing_was_sent(&told)) { *answer = Some(told.clone()); }
        told
    }

    /// "Stop all agents" from the page: `halt` does it all. The page names a place it was given, and nothing else.
    // ponytail: the other machines aren't looked at for the question; they are stopped and lifted with the press. The page
    // then says nothing of them beforehand
    fn stops(&self, method: &str, p: &Value, who: crate::halt::Who) -> Result<Value, Value> {
        use crate::halt;
        let failed = |e: String| refused(&e, if e == halt::CHANGED || e == halt::ANOTHER { "changed" } else { "failed" });
        let word = |place: &str| if place == halt::EVERYWHERE { EVERYWHERE.to_owned() } else { place.to_owned() };
        // one look at a time
        let _turn = (method == "stop_look").then(|| self.looks.lock().unwrap_or_else(|e| e.into_inner()));
        let met = halt::look().map_err(failed)?;
        let waiting = |m: &halt::Met| {
            let left: Vec<(usize, bool, String)> = m.agents.iter().filter(|a| !a.2.is_empty()).map(|a| self.words.left(&self.words.now(&a.2))).collect();
            (left.iter().map(|l| l.0).sum::<usize>(), left.iter().filter(|l| l.1).count(), left.into_iter().map(|l| l.2).collect::<String>())
        };
        let stamp = |m: &halt::Met| format!("{}\n{}", m.stamp(), waiting(m).2);
        let stood = |s: &halt::Stood| {
            let (how, why) = match &s.how {
                halt::How::Rests => ("rests", ""),
                halt::How::Asks => ("asks", ""),
                halt::How::Step => ("step", ""),
                halt::How::Works(why) => ("works", why.as_str()),
            };
            let mut told = json!({"name": s.name, "agent": s.agent, "how": how});
            if !s.thread.is_empty() { told["thread"] = s.thread.clone().into(); }
            if !why.is_empty() { told["why"] = why.into(); }
            told
        };
        if method == "stop_look" {
            let projects: Vec<Value> = met.iter().map(|m| {
                let asks: Vec<Value> = m.asks.iter().map(stood).collect();
                let name = if m.place == halt::EVERYWHERE { String::new() } else { halt::named(&m.place) };
                let mut told = json!({"place": word(&m.place), "name": name, "agents": m.agents.len(), "works": m.works, "asks": asks,
                    "messages": waiting(m).0, "drafts": waiting(m).1, "tasks": m.tasks, "runs": m.runs, "stamp": stamp(m)});
                if m.stopped.is_some() { told["stopped"] = m.broken_off.into(); told["goes_on"] = m.goes_on.into(); }
                told
            }).collect();
            let mut told = json!({"places": projects});
            // the open thread's project
            if let Some(thread) = p["thread"].as_str().filter(|t| !t.is_empty()) {
                let thread = self.words.now(thread);
                let here = met.iter().filter(|m| m.place != halt::EVERYWHERE).find(|m| m.agents.iter().any(|a| !a.2.is_empty() && self.words.now(&a.2) == thread));
                if let Some(here) = here { told["here"] = word(&here.place).into(); }
            }
            return Ok(told);
        }
        // missing, empty or not known: nothing is done
        let m = p["place"].as_str().and_then(|w| met.iter().find(|m| word(&m.place) == w))
            .ok_or_else(|| refused("That place isn't known any more. Nothing was done.", "changed"))?;
        let root = halt::root_dir(&m.place);
        let undone = |no: &halt::Undone, name: &str| match no {
            halt::Undone::Not(why) => json!({"name": name, "why": why}),
            halt::Undone::Unsure(why) => json!({"name": name, "why": why, "unsure": true}),
        };
        match method {
            "stop_work" => {
                let halted = halt::begin(&m.place).map_err(failed)?;
                let (stopped, there) = std::thread::scope(|s| {
                    let there = s.spawn(|| halt::stop_elsewhere(root.as_deref()));
                    (halt::stop_work(&halted), there.join().unwrap_or_else(|_| Err("They didn't answer.".into())))
                });
                // (the stop is written: who works can't be said)
                let stopped = stopped.map_err(|_| maybe())?;
                let machines: Vec<Value> = there.unwrap_or_default().iter().map(|(name, did)| match did {
                    Err(no) => undone(no, name),
                    Ok(Err(why)) => json!({"name": name, "why": why, "unsure": true}),
                    Ok(Ok(theirs)) => json!({"name": name, "stood": theirs.iter().map(stood).collect::<Vec<_>>()}),
                }).collect();
                Ok(json!({"stood": stopped.iter().map(stood).collect::<Vec<_>>(), "machines": machines}))
            }
            "stop_close" => {
                if p["stamp"].as_str() != Some(stamp(m).as_str()) { return Err(failed(halt::CHANGED.into())); }
                let (closed, left) = halt::close_all(&m.place, &m.stamp()).map_err(failed)?;
                Ok(json!({"closed": closed, "left": left.iter().map(stood).collect::<Vec<_>>()}))
            }
            _ => {
                let at = p["at"].as_u64().filter(|at| m.stopped == Some(*at)).ok_or_else(|| failed(halt::ANOTHER.into()))?;
                let told = if p["go_on"] == true { halt::lift_and_go_on(&m.place, at, who) } else { halt::lift_shown(&m.place, at).map(|()| (0, vec![])) };
                let (told, missed) = told.map_err(failed)?;
                let unsure = missed.iter().filter(|why| crate::sub::maybe_sent(why)).count();
                let machines: Vec<Value> = halt::lift_elsewhere(root.as_deref()).unwrap_or_default().iter()
                    .filter_map(|(name, did)| did.as_ref().err().map(|no| undone(no, name))).collect();
                Ok(json!({"told": told, "untold": missed.len() - unsure, "unsure": unsure, "machines": machines}))
            }
        }
    }

    fn send_message(&self, ask: &Ask, key: &str, mut message: crate::api::composer::Say) -> Value {
        let p = &ask.params;
        if let Some(step) = message.step.take() {
            if message.how != crate::api::composer::How::Now || !message.pictures.is_empty()
                || message.model.is_some() || message.thread.id != step.target.thread {
                return refused("Choose this step and send words to its current agent.", "changed");
            }
            return match message.prepare().and_then(|(_,p)| step.send(p["text"].as_str().unwrap_or_default().into())) {
                Ok(reply) => reply, Err(e) => refused(&e, "changed"),
            };
        }
        if let Err(no) = self.words.pictures(&format!("{}:{}",message.thread.agent,message.thread.id), &message.pictures) {return no}
        let cwd = message.thread.cwd.clone();
        let (method,params) = match message.prepare(){
            Ok(pair)=>pair,
            Err(e)=>return refused(&e,"changed"),
        };
        let Some(stream) = self.streams.lock().unwrap().get(&ask.stream).cloned() else {return lost()};
        if !stream.terminal.lock().unwrap().folder(&params).is_ok_and(|path| path==std::path::Path::new(&cwd)) {
            return refused("The open thread changed. Nothing was sent.", "gone");
        }
        match crate::api::composer::before(&cwd, p["text"].as_str().unwrap_or_default()) {
            Ok(Some(card)) => return json!({"result":{"through":0,"before":card}}),
            Err(e) => return refused(&e, "changed"),
            Ok(None) => {}
        }
        let mut reply = self.act(&Ask{stream:ask.stream.clone(),method:method.into(),params,key:ask.key.clone()},key);
        if method == "queue" && reply["result"]["id"].is_string() { reply["result"]["through"] = json!(0); }
        reply
    }

    fn act(&self, ask: &Ask, key: &str) -> Value {
        let (method, p) = (ask.method.as_str(), &ask.params);
        let prepared;
        let mut begin = None;
        let mut draft_box = "new".to_owned();
        let (method,p) = if method == "begin" {
            let new = match serde_json::from_value::<crate::api::composer::Begin>(p.clone()) {
                Ok(new) if new.key == key => new,
                _ => return refused("Check the thread details and key.", "not_started"),
            };
            let Some(stream) = self.streams.lock().unwrap().get(&ask.stream).cloned() else {return lost()};
            let Some(host) = stream.host.get() else {return refused("Wait for the list of threads.", "not_started")};
            prepared = match new.prepare(host) {
                Ok(params) => params,
                Err(e) => return refused(&e, "not_started"),
            };
            if new.scoped { draft_box = format!("new:{}", new.project); }
            if let Err(no) = self.words.pictures(&draft_box, &new.pictures) { return no; }
            begin = Some(new);
            ("start", &prepared)
        } else { (method,p) };
        let thread = p["thread"].as_str().unwrap_or("");
        if method == "stack_action" {
            let project = self.local_project(&ask.stream, p, "Choose a local project with New layout on.");
            return match project.and_then(|root| crate::stack::action(root, p)) {
                Ok(message) => json!({"result": message}),
                Err(e) if e.starts_with("Stopped at ") && e.ends_with(" Nothing changed.") => refused(&e, "stack_conflict"),
                Err(e) if e.contains("has uncommitted changes — commit or stash them first") => refused(&e, "stack_dirty"),
                Err(e) => refused(&e, "changed"),
            };
        }
        if method == "worktree_name" {
            let preview = || -> Result<Value, String> {
                let root = self.local_project(&ask.stream, p, "Choose a local project with New layout on.")?;
                let text = p["text"].as_str().ok_or("Give the first message.")?;
                let repo = mallee_branches::Repo::open(Path::new(root))?;
                let known = crate::branch::Names::load(&repo)?;
                let branch = known.for_words(text);
                Ok(json!({"branch": known.worktree(&branch), "name": known.place.unwrap_or(branch)}))
            };
            return preview().map_or_else(|e| refused(&e, "changed"), |v| json!({"result": v}));
        }
        if method == "side_set" && p.get("forget_project").is_some() && !self.streams.lock().unwrap().contains_key(&ask.stream) {
            return lost();
        }
        if method == "stack_diff" {
            return match self.local_project(&ask.stream, p, "Choose a local project with New layout on.").and_then(|root| crate::stack::diff(root, p)) {
                Ok(diff) => json!({"result": diff}),
                Err(e) => refused(&e, "changed"),
            };
        }
        if method == "stacks" {
            return match self.local_project(&ask.stream, p, "Choose a local project with New layout on.").and_then(crate::stack::project_stacks) {
                Ok(stacks) => json!({"result": stacks}),
                Err(e) => refused(&e, "changed"),
            };
        }
        if matches!(method, "codex_hooks" | "codex_hook_approve") {
            return match self.codex_hooks(&ask.stream, method == "codex_hook_approve", p) {
                Ok(hooks) => json!({"result": hooks}),
                Err(e) => refused(&e, "changed"),
            };
        }
        if method=="say" && p["thread"].is_object() {
            let message = match serde_json::from_value::<crate::api::composer::Say>(p.clone()) {
                Ok(message) if message.key==key => message,
                _ => return refused("Use the same key for the press and message.", "changed"),
            };
            let send = |message| self.send_message(ask, key, message);
            return if message.remarks.is_empty() {send(message)} else {
                crate::api::Backend::everywhere().and_then(|mut b|b.send_remarks(message,send))
                    .unwrap_or_else(|e|refused(&e,"changed"))
            };
        }
        if matches!(method,"note"|"design") {
            return self.document(method,p).map_or_else(|e|refused(&e,"changed"), |v|json!({"result":v}));
        }
        if (method=="popup" || method=="limits" && p["ask"]==true) && !self.streams.lock().unwrap().contains_key(&ask.stream) { return lost(); }
        if (method=="places" && p.get("project").is_some()) || matches!(method,"settings"|"set"|"undo_setting"|"find"|"suggest"|"apply"|"installing"|"graph"|"graph_answer"|"graph_start"|"graph_control"|"documents"|"checkout_diff"|"resolve_finding"|"findings"|"remarks"|"remark"|"offers"|"open_offer"|"editor"|"story"|"actions"|"do"|"limits"|"used"|"news"|"looks"|"popups"|"popup"|"inbox"|"tasks"|"task"|"side"|"side_set"|"panes"|"save_panes"|"pane_action") {
            let mut request = p.clone();
            request["op"] = method.into();
            let run = || -> Result<Value,String> {
                let command = serde_json::from_value(request).map_err(|e|e.to_string())?;
                let mut backend=crate::api::Backend::everywhere()?;
                if matches!(method,"looks"|"news"){
                    backend.notices=self.streams.lock().unwrap().get(&ask.stream).ok_or("Window closed.")?.notices.clone();
                }
                let client=if matches!(method,"settings"|"set"|"undo_setting"|"find"){
                    Some(self.streams.lock().unwrap().get(&ask.stream).cloned().ok_or("Window closed.")?)
                }else{None};
                if let Some(stream)=&client{
                    backend.finder=stream.finder.clone();
                    backend.last_layout=stream.layout_seen.lock().unwrap().clone();
                }
                match backend.execute(command)? {
                    crate::api::Reply::Found{rows,pending} => Ok(json!({"rows":rows,"pending":pending})),
                    crate::api::Reply::Settings{pages,problem,can_undo} => {
                        if let Some(stream)=client{*stream.layout_seen.lock().unwrap()=backend.last_layout;}
                        Ok(json!({"pages":pages,"problem":problem,"can_undo":can_undo}))
                    }
                    crate::api::Reply::News(rows) => Ok(json!(rows)),
                    crate::api::Reply::Places(choices) => Ok(json!({"machines":[],"choices":choices.choices,"last":choices.last})),
                    crate::api::Reply::Suggestion(suggestion) => Ok(json!(suggestion)),
                    crate::api::Reply::Draft(draft) => Ok(json!(draft)),
                    crate::api::Reply::Installing(summary) => Ok(json!(summary)),
                    crate::api::Reply::Graph(graph) => Ok(json!(graph)),
                    crate::api::Reply::Documents(list) => Ok(json!(list)),
                    crate::api::Reply::CheckoutDiff(diff) => Ok(json!(diff)),
                    crate::api::Reply::Findings(list) => Ok(json!(list)),
                    crate::api::Reply::Remarks(list) => Ok(json!(list)),
                    crate::api::Reply::Offers(list) => Ok(json!(list)),
                    crate::api::Reply::Tab(tab) => Ok(json!(tab)),
                    crate::api::Reply::Editor(place) => Ok(json!(place)),
                    crate::api::Reply::Story{items,more,usage} => Ok(json!({"items":items,"more":more,"usage":usage})),
                    crate::api::Reply::Panes{panes,stale} => Ok(json!({"panes":panes,"stale":stale})),
                    crate::api::Reply::Actions(actions) => Ok(json!(actions)),
                    crate::api::Reply::Limits(agent) => Ok(agent),
                    crate::api::Reply::Used{input,output} => Ok(json!({"input":input,"output":output})),
                    crate::api::Reply::Popups(rows) => Ok(json!(rows)),
                    crate::api::Reply::Popup(open) => Ok(json!(open)),
                    crate::api::Reply::Inbox(rows) => Ok(json!(rows)),
                    crate::api::Reply::Tasks(rows) => Ok(json!(rows)),
                    crate::api::Reply::Side(mut rows) => {
                        self.words.moves(&mut rows, crate::kept::values("moves"));
                        Ok(json!(rows))
                    }
                    crate::api::Reply::Accepted => Ok(json!(true)),
                    _ => Err("Expected a layout reply".into()),
                }
            };
            return run().map_or_else(|e|refused(&e,"changed"), |v|json!({"result":v}));
        }
        // Input is ordered by the PTY's own sequence. Never cache keystrokes in the server's action log.
        if matches!(method, "terminals" | "agent_ready" | "terminal_tab" | "terminal" | "terminal_io") {
            let Some(stream) = self.streams.lock().unwrap().get(&ask.stream).cloned() else { return lost() };
            if method == "agent_ready" {
                if !stream.terminal.lock().unwrap().agent(thread, &p["target"]) { return refused("The thread changed.", "changed"); }
                return json!({"result": terminal::ready(&p["target"])});
            }
            let mut panel = stream.terminal.lock().unwrap();
            if matches!(method, "terminals" | "terminal_tab") {
                return match panel.tabs(p, key) {
                    Ok(tabs) => json!({"result": tabs}),
                    Err(e @ crate::terminal::CloseError::Busy(_)) => refused(&e.to_string(), "busy"),
                    Err(e) => refused(&e.to_string(), "changed"),
                };
            }
            return match panel.act(p, key) {
                Ok(()) => json!({"result": true}),
                Err(e) => refused(&e, "changed"),
            };
        }
        // before it is kept anywhere: it stays the page's draft. (One that waits came through here as it was queued)
        if matches!(method, "say" | "queue" | "start" | "fork") && crate::slash::of_mallee(p["text"].as_str().unwrap_or("")) {
            return refused("That is a command of the terminal app.", "command");
        }
        let files = p["files"].as_array().is_some_and(|files| !files.is_empty());
        if files && matches!(method, "say" | "queue" | "start" | "fork") && crate::slash::of_an_agent(p["text"].as_str().unwrap_or("")) {
            return refused("A command goes without files. Nothing was sent.", "command");
        }
        // (one that waited carries what was queued with it)
        let waited = p["queued"].as_str().is_some_and(|id| self.words.carries(thread, id));
        if (files || waited) && matches!(method, "say" | "queue" | "start" | "fork") && let Err(no) = self.takes_them(method, p, &ask.stream) {
            return no;
        }
        // an old tab's must not come over what the one that has the thread has written since
        let may = |now: &str| if self.elsewhere(thread, now, &ask.stream) { Err(refused("Another window has this thread now. Nothing was kept or sent.", "changed")) } else { Ok(()) };
        if let Some(told) = self.words.asked(method, p, key, &ask.stream, &may) {
            return told.map_or_else(|e| e, |told| json!({"result": told}));
        }
        if let Some(told) = self.folders.asked(method, p) {
            return told.map_or_else(|e| json!({"error": e}), |told| json!({"result": told}));
        }
        if method == "switch_marked" {
            let no = || refused("The marked thread changed. Mark it again.", "changed");
            let Ok(panes) = crate::mux::try_all_panes() else { return no() };
            let mut found = panes.iter().filter(|q| crate::home::named(q) == thread);
            let Some(q) = found.next() else { return no() };
            if found.next().is_some() || q.agent != p["from"]["agent"] || q.model != p["from"]["model"] || q.effort != p["from"]["effort"] {
                return no();
            }
            let said = crate::sub::switch_selected(q, p["agent"].as_str().unwrap_or(""), p["model"].as_str().unwrap_or(""));
            return json!({"result": {"said": said}});
        }
        if matches!(method, "stop_look" | "stop_work" | "stop_close" | "lift") {
            // (the time of the press: before any lock or look)
            let who = crate::halt::Who::now();
            return match self.stops(method, p, who) { Ok(told) => json!({"result": told}), Err(no) => no };
        }
        // the offer after a restart: the same one the terminal asks, answered once
        if method == "back_look" {
            // (left out where there is none)
            return json!({"result": crate::sub::back::offer().map_or_else(|| json!({}), |offer| json!({"offer": offer}))});
        }
        if method == "back_answer" {
            // (the time of the press: before any lock or look)
            let who = crate::halt::Who::now();
            let Some(yes) = p["yes"].as_bool() else { return refused("Nothing was started.", "unsupported") };
            return match crate::sub::back::answer(p["stamp"].as_str().unwrap_or(""), yes, who) {
                Ok(said) => json!({"result": {"said": said}}),
                Err(e) => refused(&e, "changed"),
            };
        }
        if matches!(method,"app_draft"|"app_edit") {
            use crate::apps::{Registry,Manifest,GUIDE};
            let result = Registry::open().and_then(|mut reg| {
                let edit=if method=="app_edit"{Some((p["revision"].as_u64().ok_or("Missing draft revision")?,serde_json::from_value(p["edit"].clone()).map_err(|e|e.to_string())?))}else{None};
                let d=reg.draft(edit)?;
                let preview=d.editable()?;
                let simulation = if let Some(fail) = p["failure"].as_bool() {
                    let fields = p.get("fields").map(|v| serde_json::from_value(v.clone())).transpose()
                        .map_err(|_|"Invalid sample fields")?.unwrap_or_default();
                    Some(d.simulate_with(fail, fields)?)
                } else { None };
                let mut reply = json!({"source":d.source,"revision":d.revision,"original":d.original,"guide":GUIDE,"preview":preview,"error":Manifest::parse(&d.source).err(),"simulation":simulation});
                if let Some(problems) = d.problems {
                    reply["notes"] = json!(d.notes);
                    reply["problems"] = json!(problems);
                    reply["undo_count"] = json!(d.undo_count);
                    reply["uninstalled"] = json!(d.uninstalled);
                }
                Ok(reply)
            });
            return match result {Ok(v)=>json!({"result":v}),Err(e)=>refused(&e,"changed")};
        }
        if matches!(method,"app_read"|"app_act") {
            let result = crate::apps::Registry::open().and_then(|mut reg| {
                let app=reg.list()?.into_iter().find(|m|p["app"]==m.id).ok_or("App unavailable")?;
                let act=if method=="app_act" {Some(serde_json::from_value(p["action"].clone()).map_err(|e|e.to_string())?)}else{None};
                reg.view(&app,act)
            });
            return match result {Ok(v)=>json!({"result":v}),Err(e)=>refused(&e,"changed")};
        }
        if method == "apps" {
            return match crate::apps::Registry::open().and_then(|r|r.list()) {
                Ok(apps) => json!({"result":apps}), Err(e) => refused(&e, "changed"),
            };
        }
        if matches!(method, "factory_runs" | "factory_answer") {
            return factory_call(method, p);
        }
        if method == "usage_decisions" {
            return json!({"result": crate::factory::decisions(None)});
        }
        if method == "usage" {
            return match ask_usage(p) {
                Ok(told) => json!({"result": told}),
                Err(e) => json!({"error": e}),
            };
        }
        if method == "usage_ask" {
            // (it starts programs with the person's own sign-in: only for their press, in a window that is open here)
            if !self.streams.lock().unwrap().contains_key(&ask.stream) { return lost(); }
            mallee_threads::usage::ask_all_aside();
            return json!({"result": true});
        }
        if method == "visible" {
            let stream = self.streams.lock().unwrap().get(&ask.stream).cloned();
            if let Some(stream) = stream {
                // its child looks around less while nobody sees it. (Kept before another can tell it: of two at once both keep
                // the same. Not under `away`'s own lock, which whoever makes room for a window waits for)
                let mut child = stream.stdin.lock().unwrap();
                if let Some(to) = child.as_mut() { let _ = to.write_all(format!("{}\n", json!({"id": 0, "method": "visible", "params": {"visible": p["visible"] != false}})).as_bytes()); }
                *stream.away.lock().unwrap() = (p["visible"] == false).then(Instant::now);
            }
            return json!({"result": true});
        }
        let Some(mut params) = passed(method, p) else { return refused("Mallee in the browser can't do that yet.", "unsupported") };
        let Some(stream) = self.streams.lock().unwrap().get(&ask.stream).cloned() else { return lost() };
        let host = stream.host.get().map_or("", String::as_str);
        let machine = if method == "start" { &params["machine"] } else { &params["target"]["machine"] };
        // Only the live thread on the named host can accept plain text, an answer, a model choice or a stop.
        // The owner checks the conversation, pane and process again before delivery.
        let handoff = method == "say" && !params["with"].is_null() && params["with"]["agent"] != params["from"]["agent"];
        let remote = thread.strip_prefix('@').and_then(|s| s.split_once('/')).is_some_and(|(name, _)|
            machine == name && (matches!(method, "answer" | "interrupt" | "switch") || method == "say" && !files && !waited && (params["with"].is_null() || handoff)));
        if (method == "switch" || handoff) && thread.starts_with('@') && (!remote || machine == host || !crate::api::side::enabled()) {
            return refused("Check the selected machine and thread before switching.", "gone");
        }
        let remote_start = begin.as_ref().is_some_and(|b| b.project.starts_with('@'));
        if !remote && !remote_start && (method == "start" || !params["target"].is_null()) && machine != host {
            let there = machine.as_str().filter(|name| !name.is_empty()).unwrap_or("the other machine");
            return refused(&format!("Use Mallee’s terminal on {there} for this action. Nothing was sent."), "unsupported");
        }
        let rest = |thread: Option<&str>| Some(Rest { key: key.into(), text: p["text"].as_str().unwrap_or("").into(), thread: thread.map(Into::into), draft_box: draft_box.clone() });
        match method {
            "open" => {
                if p["take"] == true { self.let_go(thread, &stream); }
                // a window that was closed or loaded again, this one's own past too, can still be sending words there
                let late = Instant::now() + ANSWER;
                let ends = || { let all: Vec<_> = self.ending.lock().unwrap().values().cloned().collect(); all.iter().any(|t| self.same(t, thread)) };
                while ends() && Instant::now() < late { std::thread::sleep(Duration::from_millis(20)); }
                stream.ask(method, params, Some(json!({"event": "opened", "thread": thread})), false)
            }
            "home" => stream.ask(method, params, Some(json!({"event": "opened"})), false),
            "thread_ends" => {
                let mut told = stream.ask(method, params, None, false);
                if told["result"].is_object() {
                    let (waiting, draft, mark) = self.words.left(&self.words.now(thread));
                    told["result"]["waiting"] = json!(waiting);
                    told["result"]["stamp"] = json!(format!("{}.{mark}", told["result"]["stamp"].as_str().unwrap_or("")));
                    if draft { told["result"]["draft"] = json!(true); }
                }
                told
            }
            // the words that wait here are no longer those that the look named: nobody would hear them
            "thread_end" | "thread_delete" => {
                let (stamp, mark) = p["stamp"].as_str().unwrap_or("").rsplit_once('.').unwrap_or_default();
                if mark != self.words.left(&self.words.now(thread)).2 { return refused(if method == "thread_end" { "Words were written for it since you looked. Nothing was ended." } else { "Words were written for it since you looked. Nothing was deleted." }, "changed"); }
                params["stamp"] = json!(stamp);
                stream.ask(method, params, None, true)
            }
            // one piece at a time, of all windows: each reads on several threads
            "search" => {
                let _turn = self.searches.lock().unwrap_or_else(|e| e.into_inner());
                stream.ask(method, params, None, false)
            }
            "start" => {
                if (params.get("base").is_some() || params.get("existing").is_some() || params.get("task").is_some())
                    && let Err(e) = self.local_project(&ask.stream, &params, "Choose a local project with New layout on.") {
                    return refused(&e, "not_started");
                }
                // A board task is not the contents of the New thread box.
                if params.get("task").is_some() {
                    if files || OFF.contains(&"tasks") || OFF.contains(&"task") {
                        return refused("Choose an open task without attachments.", "not_started");
                    }
                    params["key"] = json!(key);
                    return stream.ask_for(method, params, None, true, None);
                }
                // out of the box before it begins, and the new thread's before this is answered (`hear`)
                let text = p["text"].as_str().unwrap_or("");
                if text.trim().is_empty() && !files { return refused("There are no words. Nothing was started.", "not_started"); }
                match self.words.leaves(&draft_box, p, key, text, &ask.stream, &|_| Ok(())) {
                    Err(no) => return no,
                    // asked again, it goes on where it was and gives the thread that began: as long as that is known (`start::once`)
                    Ok(Some(unsure)) if !crate::config_file("phone-starts").join(key).exists() => return unsure,
                    Ok(_) => {}
                }
                params["text"] = match self.words.typed(&draft_box, key, text) {
                    Ok(typed) => json!(typed),
                    // its words are the new thread's by now: it is only told which one that is, and nothing is typed again
                    Err(_) if crate::start::began(&crate::config_file("phone-starts"), key) => json!(text),
                    Err(no) => return no,
                };
                params["key"] = json!(key);
                if begin.is_some() { params["begin"] = json!(true); }
                let mut told = stream.ask_for(method, params, None, true, rest(None));
                if told["result"]["thread"].is_string() && let Some(new) = begin && let Err(e) = new.remember() {
                    told["result"]["warning"] = json!(format!("Thread started. Could not save the last choice. {e}"));
                }
                // it says `maybe` where one can have begun
                if told.get("error").is_some() && told.get("code").is_none() { told["code"] = json!("not_started"); }
                let _ = self.words.heard(&draft_box, key, &told, true);
                told
            }
            // a message that waited, with nobody there who pressed anything: only to the agent that was looked at, at rest
            "say" if let Some(queued) = p.get("queued") => {
                let id = queued.as_str().unwrap_or("");
                if params["target"].is_null() || p["steer"] == true { return refused("A message that waits goes only to an agent that runs and rests. Nothing was sent.", "gone"); }
                params["text"] = match self.words.take(thread, id, &params["target"], key) {
                    Ok(text) => json!(text),
                    Err(no) => return no,
                };
                // by itself it doesn't go after a Stop. Nor, pressed or not, into a turn that began since
                params["waited"] = json!(p["pressed"] != true);
                let told = stream.ask(method, params, None, true);
                // (not written down, it stays held: never twice)
                let _ = self.words.settle(thread, id, &told);
                told
            }
            "say" => {
                let text = p["text"].as_str().unwrap_or("");
                if text.trim().is_empty() && !files { return refused("There are no words. Nothing was sent.", "unsupported"); }
                // kept before any of them is typed, with what came of it
                let there = |now: &str| if self.streams.lock().unwrap().contains_key(&ask.stream) { may(now) } else { Err(lost()) };
                match self.words.leaves(thread, p, key, text, &ask.stream, &there) {
                    Err(no) => return no,
                    Ok(Some(known)) => return known,
                    Ok(None) => {}
                }
                let typed = match self.words.typed(thread, key, text) { Ok(typed) => typed, Err(no) => return no };
                params["text"] = json!(typed);
                if handoff {
                    params["key"] = json!(key);
                    let told = self.hands_over(thread, p, key, &typed, &ask.stream, || {
                        if remote { stream.ask("handoff", params, None, true) } else { stream.ask(method, params, None, false) }
                    });
                    let _ = self.words.heard(thread, key, &told, false);
                    return told;
                }
                let rests = params["target"].is_null();
                let told = stream.ask_for(method, params, None, true, rests.then(|| rest(Some(thread))).flatten());
                // (not written down, nobody knows: never the other way round)
                let _ = self.words.heard(thread, key, &told, rests);
                told
            }
            "switch" if remote => {
                params["key"] = json!(key);
                // A peer must apply its own switch. Never execute a peer's pane descriptor locally.
                let told = stream.ask(method, params, None, true);
                if told["error"] == "no koala method switch_live" {
                    return refused("Update Mallee on the remote machine to switch models.", "unsupported");
                }
                let accepted = told["result"]["id"] == key && matches!(told["result"]["at"].as_str(), Some("now" | "waits"));
                if accepted || told["code"].is_string() && told["error"].is_string() { told } else { maybe() }
            }
            "switch" => {
                let told = stream.ask(method, params, None, false);
                let Ok(to) = serde_json::from_value::<Switches>(told["result"].clone()) else { return told };
                to.goes(key)
            }
            "fork" => {
                let began = match crate::threads::forked(&crate::threads::web_forks(), key) {
                    Some(began) => began,
                    None => {
                        let (typed, files) = match self.words.forks(thread, p, p["text"].as_str().unwrap_or("")) { Ok(all) => all, Err(no) => return no };
                        params["text"] = json!(typed);
                        let told = stream.ask(method, params, None, false);
                        let Ok(fork) = serde_json::from_value::<crate::threads::Fork>(told["result"].clone()) else { return told };
                        // done here whatever becomes of the window, and answered once the new one has the words or keeps them for it
                        let began = crate::threads::fork_for(key, &fork, &typed);
                        if began.is_ok() { let _ = self.words.went_with(thread, &files); }
                        began
                    }
                };
                match began {
                    Ok(thread) => json!({"result": {"thread": thread}}),
                    Err(crate::serve::Refusal::Message(why)) => refused(&why, "failed"),
                    Err(why) => json!({"error": why.reply(Value::Null)["error"], "code": "maybe"}),
                }
            }
            "answer" => {
                if let Err(why) = self.may_answer(&stream, thread, p) { return why; }
                stream.ask(method, params, None, true)
            }
            // (by the names they have for a phone)
            "plan_start" => stream.ask("plan-start", params, None, true),
            "plan_comment" => stream.ask("plan-comment", params, None, true),
            _ => stream.ask(method, params, None, matches!(method, "interrupt" | "take_back" | "keep" | "mode" | "rename" | "mark" | "thread_end" | "thread_delete")),
        }
    }

    fn local_project<'a>(&self, stream: &str, params: &'a Value, unavailable: &str) -> Result<&'a str, String> {
        let stream = self.streams.lock().unwrap().get(stream).cloned().ok_or("Open a browser window first.")?;
        let machine = params["machine"].as_str().filter(|name| !name.is_empty()).ok_or("Choose a local machine.")?;
        if !crate::api::side::enabled() || stream.host.get().map(String::as_str) != Some(machine) {
            return Err(unavailable.into());
        }
        listed_project(params, &crate::alone::projects(&crate::config_file("projects")))
    }

    fn codex_hooks(&self, stream: &str, approve: bool, params: &Value) -> Result<Vec<mallee_driver::wire::codex::Hook>, String> {
        use mallee_driver::wire::codex::{HookApproval, review_hooks};
        let project = self.local_project(stream, params, "Hook review is available for Codex on this computer with New layout on.")?;
        let checkout = match params["worktree"].as_str() {
            None | Some("") => project.to_owned(),
            Some(name) => {
                let mut found = crate::session::project_checkouts(project).into_iter().map(|(cwd, _)| cwd)
                    .filter(|cwd| crate::home::checkout_name(project, cwd) == name);
                let cwd = found.next().ok_or("Choose an existing worktree.")?;
                if found.next().is_some() { return Err("Two worktrees have that name.".into()); }
                cwd
            }
        };
        let approval = approve.then(|| serde_json::from_value::<HookApproval>(params["hook"].clone()).map_err(|_| "Choose a reviewed hook.")).transpose()?;
        review_hooks(Path::new(&checkout), approval)
    }

    /// A message that another agent is to go on with. Done here whatever becomes of the window, and answered once it is typed.
    fn hands_over(&self, thread: &str, p: &Value, key: &str, text: &str, stream: &str, look: impl FnOnce() -> Value) -> Value {
        // ponytail: they were written for the old one, and would stay behind unseen. They could go along
        if self.words.waits(&self.words.now(thread)) { return refused("Messages wait here. Send them or take them back first. Nothing was sent.", "busy"); }
        let pressed = crate::acts::now();
        let found = look();
        let (next, unsaid) = if let Some((machine, _)) = thread.strip_prefix('@').and_then(|t| t.split_once('/')) {
            if found["error"] == "no koala method handoff_live" {
                return refused("Update Mallee on the remote machine to switch agents. Nothing was sent.", "unsupported");
            }
            if found["code"].is_string() && found["error"].is_string() { return found; }
            let r = &found["result"];
            let Some(next) = r["thread"].as_str() else { return maybe() };
            let Some(agent) = p["with"]["agent"].as_str() else { return maybe() };
            let Some(local) = next.strip_prefix(&format!("@{machine}/")) else { return maybe() };
            // A live agent can have a pane ID until it records its first conversation.
            if r["id"] != key || !(local.starts_with(&format!("{agent}:")) || local.starts_with("pane:")) { return maybe(); }
            let Ok(unsaid) = serde_json::from_value(r["unsaid"].clone()) else { return maybe() };
            (next.to_owned(), unsaid)
        } else {
            let Ok(over) = serde_json::from_value::<crate::switching::Over>(found["result"]["over"].clone()) else {
                return if found.get("error").is_some() { found } else { refused("Mallee did not answer. Nothing was sent.", "failed") };
            };
            match crate::switching::hand_over(key, &over, text, pressed) {
                Err(why) => return not_switched(why),
                Ok(new) => (new.thread, new.unsaid),
            }
        };
        // If the new agent started but didn't take the message, keep it in its own thread.
        if let Some((words, why, sure)) = unsaid {
            if self.words.leaves(&next, &json!({}), key, &words, stream, &|_| Ok(())).is_err() { return maybe(); }
            if sure { let _ = self.words.failed(&next, key, &why, &Value::Null); }
        } else {
            // The echo will only appear in the new thread.
            let _ = self.words.sent_elsewhere(thread, &next, key);
        }
        json!({"result": {"through": p["seen"].as_u64().unwrap_or(0), "thread": next}})
    }

    /// An answer goes only to the thread this window has open: in the inbox one opens after the other.
    fn may_answer(&self, stream: &Stream, thread: &str, p: &Value) -> Result<(), Value> {
        let (open, shown) = stream.asks.lock().unwrap().clone();
        let host = stream.host.get().map_or("", String::as_str);
        if thread.starts_with('@') {
            let machine = thread.strip_prefix('@').and_then(|id| id.split_once('/')).map(|(m, _)| m);
            if machine.is_none_or(|m| m.is_empty() || m == host || shown["machine"] != m || p["target"]["machine"] != m)
                || open.as_deref() != Some(thread) || !crate::api::side::enabled() {
                return Err(refused("The remote question changed. Open it again.", "changed"));
            }
        }
        answers(if open.is_some_and(|open| self.same(&open, thread)) { &shown } else { &Value::Null }, p)
    }

    /// Whether both are names of one thread, now or before. Never asked with `streams` or `ending` held: whoever has the names
    /// asks for the streams (`elsewhere`).
    fn same(&self, one: &str, other: &str) -> bool { self.words.now(one) == self.words.now(other) }

    /// Every other window that has this thread open, by whichever name, lets it go, and is told by the name it knows.
    fn let_go(&self, thread: &str, mine: &Arc<Stream>) {
        let others: Vec<_> = self.streams.lock().unwrap().values().filter(|s| !Arc::ptr_eq(s, mine)).filter_map(|s| Some((s.clone(), s.thread.lock().unwrap().clone()?))).collect();
        for (other, its) in others.into_iter().filter(|(_, its)| self.same(its, thread)) { other.ask("home", json!({}), Some(json!({"event": "taken", "thread": its})), false); }
    }

    /// Whether another window has this thread open and this one hasn't. `now`: the name it has by now.
    fn elsewhere(&self, thread: &str, now: &str, stream: &str) -> bool {
        let streams = self.streams.lock().unwrap();
        let has = |s: &Stream| s.thread.lock().unwrap().as_deref().is_some_and(|t| t == thread || t == now);
        !streams.get(stream).is_some_and(|s| has(s)) && streams.values().any(|s| has(s))
    }

    /// Makes room for a window: the one of the same tab goes, which is its own past or that of a tab copied from it. And
    /// where `opens` says that a person opened this one and there are too many, the one that was out of sight for longest; but
    /// none that has something on its way, or a message that waits for it.
    fn room(&self, streams: &mut HashMap<String, Arc<Stream>>, tab: &str, opens: bool) {
        let same = streams.iter().find(|(_, s)| !tab.is_empty() && s.tab == tab).map(|(name, _)| name.clone());
        if let Some(name) = same { self.out(streams, &name); }
        if !opens || streams.len() < WINDOWS { return; }
        let busy = |s: &Stream| s.asked.lock().unwrap().values().any(|a| a.acts) || s.thread.lock().unwrap().as_deref().is_some_and(|t| self.words.waits(t));
        let longest = streams.iter().filter_map(|(name, s)| Some(((*s.away.lock().unwrap())?, name, s))).filter(|(.., s)| !busy(s)).min_by_key(|(since, ..)| *since).map(|(_, name, _)| name.clone());
        if let Some(name) = longest { self.out(streams, &name); }
    }

    fn out(&self, streams: &mut HashMap<String, Arc<Stream>>, name: &str) {
        let Some(stream) = self.leaves(streams, name) else { return };
        let _ = stream.out.set(json!({"event": "over", "code": "let_go", "error": "This window was let go: another was opened."}));
        stream.close();
    }

    /// No longer a window's; its thread is, until its child has ended.
    fn leaves(&self, streams: &mut HashMap<String, Arc<Stream>>, name: &str) -> Option<Arc<Stream>> {
        let stream = streams.remove(name)?;
        if let Some(thread) = stream.thread.lock().unwrap().clone() { self.ending.lock().unwrap().insert(name.into(), thread); }
        Some(stream)
    }

    /// A window's stream, for as long as the window reads it.
    fn stream(&self, socket: TcpStream, tab: &str, opens: bool) -> std::io::Result<()> {
        let name = http::key().map_err(std::io::Error::other)?;
        (&socket).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\n{HEADERS}Cache-Control: no-store\r\nConnection: close\r\n\r\n").as_bytes())?;
        let _window = self.windows.read();
        let started = {
            let mut streams = self.streams.lock().unwrap();
            if !self.stopping.load(SeqCst) { self.room(&mut streams, tab, opens); }
            // (seen here, or this window is among those that are told)
            if self.stopping.load(SeqCst) {
                Err(json!({"event": "over", "code": "stopped", "error": STOPPED}))
            } else if streams.len() >= WINDOWS {
                // (tried again by itself it would be refused for ever)
                Err(json!({"event": "over", "code": "windows", "error": format!("Mallee is open in {WINDOWS} windows already. Close one of them first.")}))
            } else {
                begin(tab, self.takes_now(), None).map(|(child, stream)| { streams.insert(name.clone(), stream.clone()); (child, stream) }).map_err(|e| json!({"event": "over", "error": format!("Mallee could not start: {e}")}))
            }
        };
        let (mut child, stream) = match started {
            Ok(started) => started,
            Err(over) => return (&socket).write_all(format!("{over}\n").as_bytes()),
        };
        let (out, err) = (child.stdout.take().expect("piped"), alone::last_words(child.stderr.take().expect("piped")));
        // a window that reads slowly holds its child up, and nothing piles up here
        let (send, lines) = mpsc::sync_channel::<String>(64);
        std::thread::scope(|s| {
            // the window's end is seen at once: the next one can open the thread it had
            s.spawn(|| {
                let _ = socket.set_read_timeout(None);
                let _ = (&socket).read(&mut [0]);
                self.gone(&name, &stream);
            });
            s.spawn(|| {
                hear(&stream, out, &name, &self.words, send);
                self.gone(&name, &stream);
            });
            let modified = || std::fs::metadata(crate::config_file("tui.toml")).ok()?.modified().ok();
            let mut stamp = modified();
            let shared = current_layout()["new_layout"] == true;
            let mut checked = Instant::now();
            let mut sent = checked;
            let mut looked = Instant::now();
            let mut seen = Default::default();
            let write = |line: &str| (&socket).write_all(format!("{line}\n").as_bytes()).is_ok();
            loop {
                let ok = match lines.recv_timeout(CHECK_LAYOUT) {
                    Ok(line) => { sent = Instant::now(); write(&line) }
                    Err(mpsc::RecvTimeoutError::Timeout) if sent.elapsed() < STILL => true,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        sent = Instant::now();
                        write(r#"{"event":"still"}"#)
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        if let Some(out) = stream.out.get() { write(&out.to_string()); }
                        ended(&mut child);
                        if stream.out.get().is_some() { break; }
                        if self.stopping.load(SeqCst) {
                            write(&json!({"event": "over", "code": "stopped", "error": STOPPED}).to_string());
                            break;
                        }
                        let said = err.read();
                        let why = said.lines().last().filter(|l| !l.trim().is_empty()).unwrap_or("Mallee stopped.");
                        write(&json!({"event": "over", "error": why}).to_string());
                        break;
                    }
                };
                if !ok { break; }
                if checked.elapsed() >= CHECK_LAYOUT {
                    checked = Instant::now();
                    let now = modified();
                    if now != stamp {
                        stamp = now;
                        let layout = current_layout();
                        if (shared || layout["new_layout"] == true) && !write(&json!({"event":"layout","layout":layout}).to_string()) { break; }
                    }
                }
                // one was installed since, signed in or out
                if looked.elapsed() < LOOK { continue; }
                looked = Instant::now();
                if stream.looks(&mut seen).is_some_and(|line| !write(&line)) { break; }
            }
            drop(lines);
            self.gone(&name, &stream);
            let _ = socket.shutdown(Shutdown::Both);
            ended(&mut child);
        });
        self.ending.lock().unwrap().remove(&name);
        Ok(())
    }

    fn gone(&self, name: &str, stream: &Stream) {
        self.leaves(&mut self.streams.lock().unwrap(), name);
        stream.stdin.lock().unwrap().take();
        stream.asked.lock().unwrap().clear();
        *stream.terminal.lock().unwrap() = Default::default();
    }
}

fn begin(tab: &str, takes: Option<&'static [&'static str]>, root: Option<&std::path::Path>) -> Result<(Child, Arc<Stream>), String> {
    let exe = crate::executable().map_err(|e| e.to_string())?;
    // in a group of its own: ⌃C at the terminal, or closing it, ends `mallee web`, and the child by its stdin, once words
    // on their way are said. In the terminal's group they could stay half typed
    let mut command = Command::new(exe);
    if let Some(root) = root { command.current_dir(root); }
    let mut child = command.args(["connect", "--koala", "--sessions", "--web"]).process_group(0)
        // (`mallee web` can be started over ssh itself: its child is this computer's browser's all the same)
        .env_remove("SSH_CONNECTION").env_remove("SSH_ORIGINAL_COMMAND")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let stream = Stream { finder: Default::default(), layout_seen: Default::default(), notices: Default::default(), stdin: Mutex::new(child.stdin.take()), asked: Mutex::default(), next: AtomicU64::new(1), host: OnceLock::new(), thread: Mutex::default(), asks: Mutex::default(), agents: Mutex::default(), takes, terminal: Mutex::default(), runs: Mutex::default(), tab: tab.into(), away: Mutex::default(), out: OnceLock::new() };
    Ok((child, Arc::new(stream)))
}

/// Whether someone signed in to this agent here. None: not known, as where a Mac's keychain has it, or a key may do as well.
fn signed_in(agent: &str) -> Option<bool> {
    use crate::accounts::{LoggedIn, builtin, home_of, logged_in};
    let kind = builtin().into_iter().find(|k| k.agent == agent)?;
    let dir = home_of(&kind, "")?;
    match logged_in(&kind, Some(&dir)) {
        LoggedIn::Yes => Some(true),
        LoggedIn::No if !may_have_a_key(agent, &dir, std::env::vars_os().map(|(name, _)| name)) => Some(false),
        LoggedIn::No | LoggedIn::Unknown => None,
    }
}

/// Where claude is set up for everybody on a computer, on Linux and on a Mac.
const MANAGED: [&str; 2] = ["/etc/claude-code", "/Library/Application Support/ClaudeCode"];

/// Whether an agent nobody signed in to may work all the same, by a key or a cloud's account. Of claude alone it can be ruled
/// out: pi takes a key from dozens of variables and from files, and what the others take isn't known here.
/// Only whether there is one: no key is looked at. `names`: of the variables that are set.
fn may_have_a_key(agent: &str, dir: &std::path::Path, mut names: impl Iterator<Item = std::ffi::OsString>) -> bool {
    if agent != "claude" { return true; }
    // (its model's or address' variable too: whoever set that has a way in)
    let gives = |name: &str| ["ANTHROPIC_", "CLAUDE_CODE_USE_", "CLAUDE_CODE_OAUTH_", "CLAUDE_CODE_API_KEY"].iter().any(|start| name.starts_with(start));
    if names.any(|name| gives(&name.to_string_lossy())) { return true; }
    // it keeps a key in .claude.json, beside its folder or in it, which it writes as it first runs: not read, so once it ran
    // nobody knows. Nor what is managed for this computer
    let there = |file: std::path::PathBuf| !matches!(file.try_exists(), Ok(false));
    if [dir.join(".claude.json"), dir.with_file_name(".claude.json")].into_iter().chain(MANAGED.map(Into::into)).any(there) { return true; }
    // (the file mallee keeps its hooks in)
    match std::fs::read(dir.join("settings.json")) {
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        Ok(all) => serde_json::from_slice::<Value>(&all).map_or(true, |all| all.get("apiKeyHelper").is_some()
            || all["env"].as_object().into_iter().flatten().any(|(name, _)| gives(name))),
    }
}

/// Lays over agents of this computer, wherever they are told, whether someone signed in to each.
fn signed(agents: &mut Value) {
    for a in agents.as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
        match a.get("name").and_then(Value::as_str).and_then(signed_in) {
            Some(yes) => { a.insert("signed_in".into(), json!(yes)); }
            None => { a.remove("signed_in"); }
        }
    }
}

/// Of each agent, whether its program is there, and signed in.
type There = Vec<(bool, Option<bool>)>;

/// As this line says it.
fn told(line: &Value) -> There {
    line["agents"].as_array().into_iter().flatten().map(|a| (a["installed"] == true, a["signed_in"].as_bool())).collect()
}

/// As it is now.
fn here(line: &Value) -> There {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<_> = std::env::split_paths(&path).collect();
    line["agents"].as_array().into_iter().flatten().map(|a| a["name"].as_str().unwrap_or("")).map(|a| (dirs.iter().any(|d| d.join(a).is_file()), signed_in(a))).collect()
}

/// Waits for a child whose stdin is closed. Never ended by force: words can be on their way to an agent.
fn ended(child: &mut Child) {
    let late = Instant::now() + Duration::from_secs(30);
    while Instant::now() < late {
        if !matches!(child.try_wait(), Ok(None)) { return; }
        std::thread::sleep(Duration::from_millis(50));
    }
    crate::session::log(format!("A closed window's process ({}) does not end. The thread it had can't be opened in the browser until it does.", child.id()));
    let _ = child.wait();
}

/// A turn that a person's files went with: they are told beside its words. None: it is told as it came.
fn with_files(line: &str) -> Option<String> {
    if !line.contains("):") { return None; }
    let mut told: Value = serde_json::from_str(line).ok()?;
    let turn = &mut told["turn"];
    if !matches!(turn["kind"].as_str(), Some("asked" | "command")) { return None; }
    let (text, files) = added::apart(turn["text"].as_str()?)?;
    (turn["text"], turn["added"]) = (json!(text), json!(files));
    Some(told.to_string())
}

pub(crate) fn current_layout() -> Value {
    let file = |name: &str| std::fs::read_to_string(crate::config_file(name)).unwrap_or_default();
    layout_told(&crate::tui::display_source().unwrap_or_default(), &file("write"))
}

/// Of tui.toml, only what the page follows too: which layout, and in each what is folded or hidden. Only these words go
/// out, never what the file says. `write` is the file that held the layout before tui.toml did (the library has no `tui`).
fn layout_told(source: &str, write: &str) -> Value {
    let file: toml::Table = source.parse().unwrap_or_default();
    let mode = match file.get("mode").and_then(|v| v.as_str()) {
        Some("canvas") => "canvas",
        Some("chat") => "chat",
        _ if write.trim() == "chat" => "chat",
        _ => "canvas",
    };
    let look = |layout: &str| {
        let t = file.get(layout).and_then(|v| v.as_table());
        let detail = |key: &str| match t.and_then(|t| t.get(key)).and_then(|v| v.as_str()) {
            Some("expanded") => "expanded",
            Some("hidden") => "hidden",
            _ => "folded",
        };
        json!({"tools": detail("tools"), "thoughts": detail("thoughts"), "turn_stats": t.and_then(|t| t.get("turn-stats")).and_then(|v| v.as_bool()).unwrap_or(true)})
    };
    let mut layout = json!({"mode": mode, "canvas": look("canvas"), "chat": look("chat")});
    if file.get("new-layout").and_then(toml::Value::as_bool) == Some(true) {
        layout["new_layout"] = true.into();
        layout["notices"] = json!(crate::api::news::Notices::from_layout(&file).unwrap_or_default());
        layout["vim_keys"] = file.get("vim-keys").and_then(toml::Value::as_bool).unwrap_or(false).into();
    }
    layout
}

/// All the child says, until it ends or nobody takes it.
fn hear(stream: &Stream, out: impl Read, name: &str, words: &Words, send: mpsc::SyncSender<String>) {
    hear_with(stream, out, name, words, send, false, true)
}

fn hear_with(stream: &Stream, out: impl Read, name: &str, words: &Words, send: mpsc::SyncSender<String>, headless: bool, remote: bool) {
    let send = Arc::new(send);
    // An API caller waiting for a reply cannot drain its own queue. Disconnect on overflow.
    let offer = |line| if headless { send.try_send(line).is_ok() } else { send.send(line).is_ok() };
    let mut out = BufReader::new(out);
    let mut line = String::new();
    let mut first = true;
    // the last words each thread's agent was started for, by the thread: one at a time, as the child takes no more
    let mut rests: HashMap<String, String> = HashMap::new();
    // the last name a state gave up, and for which
    let mut gave_up = None;
    loop {
        line.clear();
        if !matches!(out.read_line(&mut line), Ok(1..)) || !line.ends_with('\n') { return; }
        if std::mem::take(&mut first) {
            let mut hello: Value = serde_json::from_str(&line).unwrap_or_default();
            // mallee was updated under this server: what that child says, this one may not know how to check
            if hello["version"].as_str().is_some_and(|v| v != VERSION) {
                let _ = stream.out.set(json!({"event": "over", "code": "stopped", "error": "Mallee was updated. Close it in the terminal and open it once, then open it here again."}));
                return;
            }
            let host = hello["host"].take();
            let _ = stream.host.set(host.as_str().unwrap_or("").to_owned());
            let mut hello = json!({"event": "hello", "stream": name, "host": host, "version": VERSION, "os": if cfg!(target_os = "macos") { "mac" } else { "linux" }});
            hello["layout"] = current_layout();
            hello["checked_start"] = json!(!OFF.contains(&"start") && hello["layout"]["new_layout"] == true);
            hello["task_start"] = json!(hello["checked_start"] == true && !OFF.contains(&"tasks") && !OFF.contains(&"task"));
            hello["stack_diff"] = json!(!OFF.contains(&"stack_diff") && !OFF.contains(&"stacks"));
            hello["stacks"] = json!(!OFF.contains(&"stacks"));
            hello["stack_action"] = json!(!OFF.contains(&"stack_action") && !OFF.contains(&"stacks"));
            hello["worktree_name"] = json!(!OFF.contains(&"worktree_name"));
            hello["forget_project"] = json!(!OFF.contains(&"side_set"));
            // A standalone client must explicitly request configured machines.
            let local = !remote || hello["layout"]["new_layout"] != true;
            if !offer(hello.to_string()) || !stream.tell(&json!({"id": 0, "method": "watch", "params": {"local": local, "changes": true, "marks": true}})) { return; }
            continue;
        }
        let Ok(head) = serde_json::from_str::<Line>(&line) else { continue };
        // (before the window hears of the new name and asks for what is kept under it)
        let moved = |was: &str, now: &str| { let _ = words.moved(was, now); };
        for t in head.threads.iter().flatten() { match &t.was { Some(was) => moved(was, &t.thread), None => words.listed(&t.thread) } }
        if head.event.as_deref() == Some("state") {
            if let (Some(now), Some(was)) = (&head.thread, &head.was) {
                // a window says so for as long as it shows the thread, also when its agent has ended and the next one in that
                // shell goes by the old name: heard once, it counts only while the agent is in that very pane
                let there = head.target.as_ref().is_some_and(|t| *was == format!("pane:{}:{}", t["pid"], t["pane"].as_str().unwrap_or("")));
                let pair = Some((was.clone(), now.clone()));
                if there || gave_up != pair { moved(was, now); }
                gave_up = pair;
            }
            *stream.thread.lock().unwrap() = head.thread.clone();
            *stream.asks.lock().unwrap() = (head.thread.clone(), head.asks.unwrap_or_default());
            *stream.runs.lock().unwrap() = (head.thread.clone(), head.agent.clone().unwrap_or_default(), head.pane.clone());
        }
        let told = match (head.event.as_deref(), head.id) {
            (Some("agents"), _) => {
                let mut line: Value = serde_json::from_str(&line).unwrap_or_default();
                signed(&mut line["agents"]);
                // (by each, for a thread that isn't there yet: whether files can go to it, or why not)
                for a in line["agents"].as_array_mut().into_iter().flatten() {
                    let why = no_files(stream.takes, a["name"].as_str().unwrap_or(""));
                    if let Some(a) = a.as_object_mut() { a.insert("adds".into(), why.map_or(json!(true), |why| json!(why))); }
                }
                let told = line.to_string();
                *stream.agents.lock().unwrap() = line;
                told
            }
            // (written down before the window hears of it)
            (Some("send_failed"), _) => {
                let mut told: Value = serde_json::from_str(&line).unwrap_or_default();
                if let Some(thread) = &head.thread && let Some(key) = rests.remove(thread) {
                    if told["typed"] != true { let _ = words.failed(thread, &key, told["error"].as_str().unwrap_or(""), &told["startup"]); }
                    told["key"] = json!(key);
                }
                told.to_string()
            }
            (Some("turn"), _) => with_files(&line).unwrap_or_else(|| line.trim_end().to_owned()),
            // (whether files can go to this agent, or why not: the page shows its button by this)
            (Some("state"), _) => {
                let mut told: Value = serde_json::from_str(&line).unwrap_or_default();
                let mut panel = stream.terminal.lock().unwrap();
                panel.state(&told, stream.host.get(), Arc::downgrade(&send));
                told["agent_terminal"] = json!(panel.agent(told["thread"].as_str().unwrap_or(""), &told["target"]));
                told["adds"] = no_files_for(stream.takes, head.agent.as_deref().unwrap_or(""), head.pane.as_deref()).map_or(json!(true), |why| json!(why));
                told.to_string()
            }
            (Some("home" | "reset" | "note"), _) => line.trim_end().to_owned(),
            (None, Some(id)) => {
                let Some(asked) = stream.asked.lock().unwrap().remove(&id) else { continue };
                let mut answer: Value = serde_json::from_str(&line).unwrap_or_default();
                let done = answer.get("error").is_none();
                if let Some(a) = answer.as_object_mut() { a.remove("id"); }
                // (`places`: the first machine is this one, and of another nothing is known here)
                if let Some(agents) = answer.pointer_mut("/result/machines/0/agents") { signed(agents); }
                if let Some(rest) = asked.rest.filter(|_| done) {
                    let new = rest.thread.is_none();
                    if let Some(thread) = rest.thread.or_else(|| answer["result"]["thread"].as_str().map(Into::into)) {
                        if new { let _ = words.began(&rest.draft_box, &thread, &rest.key, &rest.text); }
                        rests.insert(thread, rest.key);
                    }
                }
                // (whose the thread is has to be known as soon as it is answered: its state comes after that)
                if let Some(opened) = asked.opened.as_ref().filter(|_| done) {
                    *stream.thread.lock().unwrap() = opened["thread"].as_str().filter(|_| opened["event"] == "opened").map(|t| words.now(t));
                }
                let _ = asked.answer.send(answer);
                // here, before anything of the thread
                let Some(opened) = asked.opened.filter(|_| done) else { continue };
                opened.to_string()
            }
            _ => continue,
        };
        if !offer(told) { return; }
    }
}

impl Stream {
    /// `opened`: the line for the stream once it is done. `acts`: not known to have come to nothing, it may have been done.
    fn ask(&self, method: &str, params: Value, opened: Option<Value>, acts: bool) -> Value { self.ask_for(method, params, opened, acts, None) }

    fn ask_for(&self, method: &str, params: Value, opened: Option<Value>, acts: bool, rest: Option<Rest>) -> Value {
        let (answer, answers) = mpsc::channel();
        let id = self.next.fetch_add(1, Relaxed);
        self.asked.lock().unwrap().insert(id, Asked { answer, opened, acts, rest });
        if !self.tell(&json!({"id": id, "method": method, "params": params})) {
            self.asked.lock().unwrap().remove(&id);
            return lost();
        }
        // (its answer can still come, and a thread open by then says so in the stream)
        answers.recv_timeout(if matches!(method, "start" | "handoff") { START } else { ANSWER }).unwrap_or_else(|e| match e {
            _ if acts => maybe(),
            mpsc::RecvTimeoutError::Timeout => json!({"error": "Mallee did not answer. Try again."}),
            mpsc::RecvTimeoutError::Disconnected => lost(),
        })
    }

    /// The agents' line anew, where what the window was told isn't so any more: one was installed since, signed in or out.
    /// The child is asked to look again for one that came or went. `seen`: what was told and what was so at the look before.
    /// The same difference is followed up once, as the child may go on seeing it otherwise.
    fn looks(&self, seen: &mut (There, There)) -> Option<String> {
        let mut agents = self.agents.lock().unwrap();
        let now = (told(&agents), here(&agents));
        if now == *seen { return None; }
        *seen = now;
        let (told, here) = &*seen;
        if told == here { return None; }
        signed(&mut agents["agents"]);
        let line = agents.to_string();
        // (not held while the child is told: it may be waiting for its own lines to be read)
        drop(agents);
        if told.iter().zip(here).any(|(told, here)| told.0 != here.0) { self.tell(&json!({"id": 0, "method": "look"})); }
        Some(line)
    }

    /// Its child is to end. Not waited for: one that hangs while it is told something would hold up every window.
    fn close(self: &Arc<Self>) {
        let stream = self.clone();
        std::thread::spawn(move || stream.stdin.lock().unwrap().take());
    }

    fn tell(&self, request: &Value) -> bool {
        self.stdin.lock().unwrap().as_mut().is_some_and(|to| to.write_all(format!("{request}\n").as_bytes()).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(dir: &std::path::Path) -> Server {
        Server::new("the key".into(), "127.0.0.1:7447".into(), Words::new(dir.join("words"), "today".into()))
    }

    #[test]
    fn stacks_only_in_a_listed_project() {
        let roots = ["shop".to_string()];
        for project in ["bakery", "shop/nested", "shop/../bakery"] {
            assert!(listed_project(&json!({"project": project}), &roots).is_err());
        }
        assert_eq!(listed_project(&json!({"project": "shop"}), &roots).unwrap(), "shop");
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let stream = Stream { finder: Default::default(), layout_seen: Default::default(), notices: Default::default(), stdin: Mutex::default(), asked: Mutex::default(), next: AtomicU64::new(1), host: "here".to_owned().into(), thread: Mutex::default(), asks: Mutex::default(), agents: Mutex::default(), takes: None, terminal: Mutex::default(), runs: Mutex::default(), tab: String::new(), away: Mutex::default(), out: OnceLock::new() };
        server.streams.lock().unwrap().insert("one".into(), Arc::new(stream));
        let params = json!({"machine": "there", "project": "shop"});
        assert_eq!(server.codex_hooks("one", false, &params).unwrap_err(), "Hook review is available for Codex on this computer with New layout on.");
        for method in ["stacks", "stack_diff", "worktree_name"] {
            let denied = server.ask(&Ask { stream: "one".into(), key: None, method: method.into(), params: params.clone() });
            assert_eq!(denied["error"], "Choose a local project with New layout on.");
        }
        let denied = server.ask(&Ask { stream: "one".into(), key: Some("one-press".into()), method: "stack_action".into(), params: json!({"machine":"there","project":"shop"}) });
        assert_eq!(denied["error"], "Choose a local project with New layout on.");
    }

    #[test]
    fn an_address_is_good_once_and_not_for_long() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let code = |thread: Option<&str>| {
            let address = server.address(thread).unwrap();
            assert!(address.len() <= 60, "{address}");
            address.strip_prefix("http://127.0.0.1:7447/#c=").unwrap().to_owned()
        };
        let (one, two, late) = (code(Some("claude:c1")), code(None), code(None));
        server.codes.lock().unwrap().iter_mut().find(|c| c.code == late).unwrap().until = Instant::now();
        assert!(server.enter("").is_none() && server.enter(&one[1..]).is_none() && server.enter(&late).is_none());
        assert!(server.waits(&one) && server.waits(&two) && !server.waits(&late) && !server.waits(""));
        // two at once: the key goes to one of them
        let got = std::thread::scope(|s| { let all = [0; 8].map(|_| s.spawn(|| server.enter(&one))); all.map(|t| t.join().unwrap()) });
        assert_eq!(got.into_iter().flatten().collect::<Vec<_>>(), [json!({"key": "the key", "thread": "claude:c1"})]);
        assert!(!server.waits(&one) && server.waits(&two));
        assert_eq!(server.enter(&two), Some(json!({"key": "the key"})));
        assert!(server.enter(&two).is_none());
    }

    #[test]
    fn there_is_room_for_a_window_a_person_opens() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let mut streams = HashMap::new();
        let window = |tab: &str, away: Option<u64>| Arc::new(Stream { finder: Default::default(), layout_seen: Default::default(), notices: Default::default(), stdin: Mutex::default(), asked: Mutex::default(), next: AtomicU64::new(1), host: OnceLock::new(), thread: Mutex::new(Some(format!("claude:{tab}"))),
            asks: Mutex::default(), agents: Mutex::default(), takes: None, terminal: Mutex::default(), runs: Mutex::default(), tab: tab.into(), away: Mutex::new(away.map(|s| Instant::now().checked_sub(Duration::from_secs(s)).unwrap())), out: OnceLock::new() });
        let (seen, busy, old) = (window("seen", None), window("busy", Some(20)), window("old", Some(10)));
        busy.asked.lock().unwrap().insert(1, Asked { answer: mpsc::channel().0, opened: None, acts: true, rest: None });
        for s in [&seen, &busy, &old] { streams.insert(s.tab.clone(), s.clone()); }
        server.room(&mut streams, "new", false);
        assert_eq!(streams.len(), 3, "one that comes back by itself takes nobody's place");
        server.room(&mut streams, "new", true);
        assert_eq!((streams.len(), &old.out.get().unwrap()["code"], server.ending.lock().unwrap().get("old").map(String::as_str)), (2, &json!("let_go"), Some("claude:old")));
        server.room(&mut streams, "new", true);
        assert_eq!(streams.len(), 2, "there is room");
        // its own past, whatever it does
        server.room(&mut streams, "busy", false);
        assert!(busy.out.get().is_some() && seen.out.get().is_none() && streams.len() == 1);
        for tab in ["one", "two"] {
            streams.insert(tab.into(), window(tab, Some(5)));
        }
        streams["one"].asked.lock().unwrap().insert(1, Asked { answer: mpsc::channel().0, opened: None, acts: true, rest: None });
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude", "conv": "two", "machine": "here"});
        server.words.asked("queue", &json!({"thread": "claude:two", "text": "Then the search", "target": target}), "first-one", "", &|_| Ok(())).unwrap().unwrap();
        server.room(&mut streams, "new", true);
        assert_eq!(streams.len(), 3, "one is seen, one has something on its way, and in one a message waits");
        // another window has it open, and this one hasn't
        *server.streams.lock().unwrap() = streams;
        let elsewhere = |thread: &str, stream: &str| server.elsewhere(thread, thread, stream);
        assert!(elsewhere("claude:one", "two") && !elsewhere("claude:one", "one") && !elsewhere("claude:c1", "two") && elsewhere("claude:one", "gone"));
        assert!(server.elsewhere("pane:7:%1", "claude:one", "two") && !server.elsewhere("pane:7:%1", "claude:one", "one"), "by the name it had");
        // words from a window that hasn't it, or is gone, are neither kept nor sent
        for (stream, code) in [("two", "changed"), ("gone", "stream")] {
            let say = |method: &str| server.act(&Ask { stream: stream.into(), method: method.into(), params: json!({"thread": "claude:one", "target": {"machine": ""}, "text": "Old", "draft": "Old"}), key: None }, "press-old");
            assert_eq!((say("say")["code"].as_str(), say("draft")["code"].as_str()), (Some(code), Some("changed")));
        }
        let kept = server.act(&Ask { stream: "one".into(), method: "kept".into(), params: json!({"thread": "claude:one"}), key: None }, "");
        assert_eq!(kept, json!({"result": {"draft": "", "queue": [], "sent": []}}));
    }

    #[test]
    fn only_an_acknowledged_handoff_leaves_the_previous_thread() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let (old, new) = ("@shop/pane:7:%1", "@shop/codex:c2");
        let p = json!({"with": {"agent": "codex", "model": "two", "effort": "low"}, "seen": 4});
        let kept = |thread: &str| server.words.asked("kept", &json!({"thread": thread}), "", "", &|_| Ok(())).unwrap().unwrap();
        let send = |key: &str, next: &str, unsaid: Value| {
            assert_eq!(server.words.leaves(old, &p, key, "Check the cart", "", &|_| Ok(())), Ok(None));
            let told = server.hands_over(old, &p, key, "Check the cart", "", || json!({"result": {"id": key, "thread": next, "unsaid": unsaid}}));
            assert_eq!(told["result"]["thread"], next);
            server.words.heard(old, key, &told, false).unwrap();
        };
        send("same-pane", old, Value::Null);
        send("uncertain", new, json!(["Check the cart", "No answer", false]));
        send("not-taken", new, json!(["Check the cart", "Refused", true]));
        server.words.asked("draft", &json!({"thread": old, "text": "Keep this draft"}), "", "", &|_| Ok(())).unwrap().unwrap();
        server.words.adds(old, &added::Added { id: "abcdef123456".into(), name: "cart.txt".into(), ..Default::default() }, &|_| Ok(())).unwrap();
        let here = kept(old);
        assert_eq!(here["sent"].as_array().unwrap().len(), 3);
        send("taken-now", new, Value::Null);
        assert_eq!(kept(old), here);
        let there = kept(new);
        assert_eq!(there["sent"].as_array().unwrap().len(), 2);
        assert_eq!(there["sent"][0]["key"], "uncertain");
        assert_eq!(there["sent"][1]["failed"], "Refused");
        assert_eq!(server.words.leaves(old, &p, "taken-now", "Check the cart", "", &|_| Ok(())), Ok(Some(maybe())));
    }

    #[test]
    fn words_an_agent_is_started_for_are_kept_with_what_came_of_them() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let mut child = Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let stream = Stream { finder: Default::default(), layout_seen: Default::default(), notices: Default::default(), stdin: Mutex::new(child.stdin.take()), asked: Mutex::default(), next: AtomicU64::new(1), host: OnceLock::new(), thread: Mutex::default(), asks: Mutex::default(), agents: Mutex::default(), takes: None, terminal: Mutex::default(), runs: Mutex::default(), tab: String::new(), away: Mutex::default(), out: OnceLock::new() };
        let rests = |id: u64, key: &str, thread: Option<&str>| { stream.asked.lock().unwrap().insert(id, Asked { answer: mpsc::channel().0, opened: None, acts: true, rest: Some(Rest { key: key.into(), text: "Plan the shop".into(), thread: thread.map(Into::into), draft_box: "new".into() }) }); };
        let all = |thread: &str, key: &str| server.words.leaves(thread, &json!({}), key, "Plan the shop", "", &|_| Ok(())).unwrap();
        all("new", "start-one");
        rests(1, "start-one", None);
        for (id, key, thread) in [(2, "typed-one", "claude:c2"), (3, "at-rest-one", "claude:c3")] { all(thread, key); rests(id, key, Some(thread)); }
        let lines = [json!({"host": "here"}), json!({"id": 1, "result": {"thread": "pane:7:%1"}}), json!({"id": 2, "result": {"through": 4}}), json!({"id": 3, "result": {"through": 4}}),
            json!({"event": "send_failed", "thread": "pane:7:%1", "error": "It asks something first.", "disconnected": false, "typed": false}),
            json!({"event": "send_failed", "thread": "claude:c2", "error": "The prompt changed after paste.", "disconnected": false, "typed": true}),
            json!({"event": "send_failed", "thread": "claude:c4", "error": "Another's.", "disconnected": false})];
        // another window has taken its thread
        *stream.thread.lock().unwrap() = Some("claude:c5".into());
        stream.asked.lock().unwrap().insert(4, Asked { answer: mpsc::channel().0, opened: Some(json!({"event": "taken", "thread": "claude:c5"})), acts: false, rest: None });
        stream.asked.lock().unwrap().insert(5, Asked { answer: mpsc::channel().0, opened: Some(json!({"event": "opened", "thread": "claude:c6"})), acts: false, rest: None });
        let (send, told) = mpsc::sync_channel(20);
        hear(&stream, format!("{}\n{}\n", json!({"host": "here"}), json!({"id": 4, "result": true})).as_bytes(), "a", &server.words, send.clone());
        assert_eq!(*stream.thread.lock().unwrap(), None);
        hear(&stream, format!("{}\n{}\n", json!({"host": "here"}), json!({"id": 5, "result": true})).as_bytes(), "a", &server.words, send.clone());
        assert_eq!(stream.thread.lock().unwrap().as_deref(), Some("claude:c6"));
        hear(&stream, lines.map(|l| format!("{l}\n")).concat().as_bytes(), "a", &server.words, send);
        let keys: Vec<_> = told.iter().map(|l| serde_json::from_str::<Value>(&l).unwrap()).filter(|l| l["event"] == "send_failed").map(|l| l["key"].clone()).collect();
        assert_eq!(keys, [json!("start-one"), json!("typed-one"), Value::Null]);
        let sent = |thread: &str| server.act(&Ask { stream: String::new(), method: "kept".into(), params: json!({"thread": thread}), key: None }, "")["result"]["sent"].clone();
        assert_eq!(sent("pane:7:%1"), json!([{"key": "start-one", "text": "Plan the shop", "seen": 0, "failed": "It asks something first."}]));
        for (thread, key) in [("claude:c2", "typed-one"), ("claude:c3", "at-rest-one")] { assert_eq!(sent(thread), json!([{"key": key, "text": "Plan the shop", "seen": 0}]), "nobody knows"); }
        drop(stream);
        child.wait().unwrap();
    }

    #[test]
    fn whether_somebody_signed_in_is_told_wherever_the_agents_are() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let mut child = Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let stream = Stream { finder: Default::default(), layout_seen: Default::default(), notices: Default::default(), stdin: Mutex::new(child.stdin.take()), asked: Mutex::default(), next: AtomicU64::new(1), host: OnceLock::new(), thread: Mutex::default(), asks: Mutex::default(), agents: Mutex::default(), takes: None, terminal: Mutex::default(), runs: Mutex::default(), tab: String::new(), away: Mutex::default(), out: OnceLock::new() };
        let (answer, answers) = mpsc::channel();
        stream.asked.lock().unwrap().insert(4, Asked { answer, opened: None, acts: false, rest: None });
        let (send, told) = mpsc::sync_channel(20);
        // (what is so on this computer doesn't matter: the "?" can only have gone where it was laid over)
        let agents = json!([{"name": "claude", "installed": true, "signed_in": "?"}, {"name": "grok", "installed": true, "signed_in": "?"}]);
        let lines = [json!({"host": "here"}), json!({"event": "agents", "agents": agents}),
            json!({"id": 4, "result": {"machines": [{"name": "here", "agents": agents}, {"name": "box", "agents": agents}]}})];
        hear(&stream, lines.map(|l| format!("{l}\n")).concat().as_bytes(), "a", &server.words, send);
        let mut mine = json!([{"name": "claude", "installed": true}, {"name": "grok", "installed": true}]);
        if let Some(yes) = signed_in("claude") { mine[0]["signed_in"] = json!(yes); }
        let line = told.iter().map(|l| serde_json::from_str::<Value>(&l).unwrap()).find(|l| l["event"] == "agents").unwrap();
        // (in the list each says too whether files can go to it)
        let mut listed = mine.clone();
        for a in listed.as_array_mut().unwrap() { a["adds"] = json!("Files can't be added in the browser yet."); }
        assert_eq!(line["agents"], listed);
        let places = answers.recv().unwrap();
        assert_eq!(places["result"]["machines"][0]["agents"], mine);
        assert_eq!(places["result"]["machines"][1]["agents"], agents, "of another computer it isn't known");
        drop(stream);
        child.wait().unwrap();
    }

    #[test]
    fn nobody_is_called_not_signed_in_where_a_key_may_do() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".claude");
        std::fs::create_dir(&dir).unwrap();
        let may = |agent: &str, names: &[&str]| may_have_a_key(agent, &dir, names.iter().map(Into::into));
        // (a computer that is managed says nothing either way)
        if MANAGED.iter().any(|at| std::path::Path::new(at).exists()) { return assert!(may("claude", &[])); }
        assert!(!may("claude", &["HOME", "PATH", "OPENAI_API_KEY", "CLAUDE_CONFIG_DIR"]), "nothing gives it one");
        for name in ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK"] { assert!(may("claude", &["HOME", name]), "{name}"); }
        // of these it is never sure
        for agent in ["pi", "codex", "opencode", "agy", "grok"] { assert!(may(agent, &[]), "{agent}"); }
        let settings = dir.join("settings.json");
        for (said, gives) in [(r#"{"hooks": {}, "env": {"EDITOR": "vi"}}"#, false), (r#"{"apiKeyHelper": "key.sh"}"#, true), (r#"{"env": {"ANTHROPIC_API_KEY": "made-up"}}"#, true), ("{", true)] {
            std::fs::write(&settings, said).unwrap();
            assert_eq!(may("claude", &[]), gives, "{said}");
        }
        std::fs::remove_file(&settings).unwrap();
        for file in [home.path().join(".claude.json"), dir.join(".claude.json")] {
            std::fs::write(&file, "{}").unwrap();
            assert!(may("claude", &[]), "it ran before");
            std::fs::remove_file(&file).unwrap();
        }
        assert!(!may("claude", &[]));
    }

    #[test]
    fn an_agent_installed_as_the_page_opens_is_noticed() {
        let mut child = Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let stream = Stream { finder: Default::default(), layout_seen: Default::default(), notices: Default::default(), stdin: Mutex::new(child.stdin.take()), asked: Mutex::default(), next: AtomicU64::new(1), host: OnceLock::new(), thread: Mutex::default(), asks: Mutex::default(), agents: Mutex::default(), takes: None, terminal: Mutex::default(), runs: Mutex::default(), tab: String::new(), away: Mutex::default(), out: OnceLock::new() };
        let mut seen = Default::default();
        assert!(stream.looks(&mut seen).is_none(), "no agents told yet");
        // (sh is on every PATH: the child looked just before it was)
        let says = |sh: bool| *stream.agents.lock().unwrap() = json!({"event": "agents", "agents": [{"name": "sh", "installed": sh}, {"name": "no-such-agent", "installed": false}]});
        says(false);
        assert!(stream.looks(&mut seen).is_some());
        assert!(stream.looks(&mut seen).is_none(), "asked once");
        says(true);
        assert!(stream.looks(&mut seen).is_none());
        // a list that was begun before comes late, and says the old again
        says(false);
        assert!(stream.looks(&mut seen).is_some());
        drop(stream);
        let mut asked = String::new();
        child.stdout.take().unwrap().read_to_string(&mut asked).unwrap();
        assert_eq!(asked.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()["method"].clone()).collect::<Vec<_>>(), ["look", "look"]);
        child.wait().unwrap();
    }

    #[test]
    fn a_window_that_still_shows_an_ended_thread_leaves_the_next_one_in_its_shell_alone() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let mut child = Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let stream = Stream { finder: Default::default(), layout_seen: Default::default(), notices: Default::default(), stdin: Mutex::new(child.stdin.take()), asked: Mutex::default(), next: AtomicU64::new(1), host: OnceLock::new(), thread: Mutex::default(), asks: Mutex::default(), agents: Mutex::default(), takes: None, terminal: Mutex::default(), runs: Mutex::default(), tab: String::new(), away: Mutex::default(), out: OnceLock::new() };
        let own = |method: &str, thread: &str, more: Value| {
            let mut p = json!({"thread": thread});
            p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            server.words.asked(method, &p, "wait-one", "", &|_| Ok(())).unwrap().unwrap()
        };
        let draft = |thread: &str| own("kept", thread, json!({}))["draft"].clone();
        let target = |conv: &str| json!({"pane": "%1", "pid": 7, "agent": "claude", "conv": conv, "machine": "here"});
        let state = |target: Value| json!({"event": "state", "thread": "claude:c1", "was": "pane:7:%1", "target": target});
        // each line is heard before the next is given
        let (mut to, from) = std::io::pipe().map(|(from, to)| (to, from)).unwrap();
        let (send, told) = mpsc::sync_channel(20);
        std::thread::scope(|s| {
            s.spawn(|| hear(&stream, from, "a", &server.words, send));
            let mut says = |line: Value| { writeln!(to, "{line}").unwrap(); told.recv_timeout(Duration::from_secs(5)).unwrap(); };
            own("draft", "pane:7:%1", json!({"text": "Of the first"}));
            says(json!({"host": "here"}));
            says(state(target("c1")));
            assert_eq!(draft("claude:c1"), "Of the first");
            own("queue", "claude:c1", json!({"text": "Then the tests", "target": target("c1")}));
            // it ends, and long after that another agent is started in its shell
            server.words.names.lock().unwrap().get_mut("pane:7:%1").unwrap().1 -= Duration::from_secs(5);
            server.words.listed("pane:7:%1");
            own("draft", "pane:7:%1", json!({"text": "Of the second"}));
            says(state(Value::Null));
            assert!(server.words.names.lock().unwrap().is_empty());
            assert_eq!((draft("pane:7:%1"), draft("claude:c1")), (json!("Of the second"), json!("Of the first")));
            // while the first one is there it moves as before; and even then what waited for it goes to no other
            says(state(target("c1")));
            assert_eq!(server.words.now("pane:7:%1"), "claude:c1");
            assert!(server.words.take("pane:7:%1", "wait-one", &target(""), "send-it-one").is_err());
            drop(to);
        });
        drop(stream);
        child.wait().unwrap();
    }

    #[test]
    fn a_window_lets_a_thread_go_by_any_name_it_has() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let mut child = Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let window = |thread: &str, stdin: Option<ChildStdin>| Arc::new(Stream { finder: Default::default(), layout_seen: Default::default(), notices: Default::default(), stdin: Mutex::new(stdin), asked: Mutex::default(), next: AtomicU64::new(1), host: OnceLock::new(), thread: Mutex::new(Some(thread.into())), asks: Mutex::default(), agents: Mutex::default(), takes: None, terminal: Mutex::default(), runs: Mutex::default(), tab: String::new(), away: Mutex::default(), out: OnceLock::new() });
        let (mine, other, third) = (window("claude:c2", None), window("claude:c1", child.stdin.take()), window("claude:c3", None));
        for (name, s) in [("mine", &mine), ("other", &other), ("third", &third)] { server.streams.lock().unwrap().insert(name.into(), s.clone()); }
        server.words.moved("pane:7:%1", "claude:c1").unwrap();
        // an answer goes by either name to the one it has open, and to no other
        let asks = json!({"request": "r1", "kind": "question", "text": "Which mugs?", "no_plan": true});
        *mine.asks.lock().unwrap() = (Some("claude:c1".into()), asks.clone());
        let code = |thread: &str| server.may_answer(&mine, thread, &json!({"question": asks, "n": [1]})).err().map(|no| no["code"].clone());
        assert_eq!([code("claude:c1"), code("pane:7:%1"), code("claude:c3")], [None, None, Some(json!("changed"))]);
        // asked for by the one name while the other window goes by the other, both ways
        for (asked, its) in [("pane:7:%1", "claude:c1"), ("claude:c1", "pane:7:%1"), ("claude:c1", "claude:c1")] {
            *other.thread.lock().unwrap() = Some(its.into());
            std::thread::scope(|s| {
                let lets = s.spawn(|| server.let_go(asked, &mine));
                let until = Instant::now() + Duration::from_secs(5);
                let told = loop {
                    if let Some((_, told)) = other.asked.lock().unwrap().drain().next() { break told; }
                    assert!(!lets.is_finished() && Instant::now() < until, "{asked} is open as {its}");
                    std::thread::sleep(Duration::from_millis(5));
                };
                assert_eq!(told.opened, Some(json!({"event": "taken", "thread": its})));
                told.answer.send(json!({"result": true})).unwrap();
            });
        }
        drop((server, other));
        child.wait().unwrap();
    }

    #[test]
    fn a_window_and_its_child_agree_whether_it_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let (server, heard) = (server(dir.path()), dir.path().join("heard"));
        // in the child's place, one that writes down what it is told
        let mut child = Command::new("cat").stdin(std::process::Stdio::piped()).stdout(std::fs::File::create(&heard).unwrap()).spawn().unwrap();
        let window = Arc::new(Stream { finder: Default::default(), layout_seen: Default::default(), notices: Default::default(), stdin: Mutex::new(child.stdin.take()), asked: Mutex::default(), next: AtomicU64::new(1), host: OnceLock::new(), thread: Mutex::default(),
            asks: Mutex::default(), agents: Mutex::default(), takes: None, terminal: Mutex::default(), runs: Mutex::default(), tab: "one".into(), away: Mutex::default(), out: OnceLock::new() });
        server.streams.lock().unwrap().insert("one".into(), window.clone());
        // hidden and seen at the same moment, over and over
        let seen: Vec<bool> = (0..100).map(|_| {
            std::thread::scope(|s| for visible in [false, true] {
                let server = &server;
                s.spawn(move || assert_eq!(server.act(&Ask { stream: "one".into(), method: "visible".into(), params: json!({"visible": visible}), key: None }, "")["result"], true));
            });
            window.away.lock().unwrap().is_none()
        }).collect();
        drop(window.stdin.lock().unwrap().take());
        child.wait().unwrap();
        let told: Vec<bool> = std::fs::read_to_string(&heard).unwrap().lines().map(|l| serde_json::from_str::<Value>(l).unwrap()["params"]["visible"] == true).collect();
        // (the second of each two is what the child goes by)
        assert_eq!(told.chunks(2).map(|two| two[1]).collect::<Vec<_>>(), seen);
    }

    #[test]
    fn a_child_that_hangs_holds_up_neither_the_next_window_nor_a_stop() {
        let dir = tempfile::tempdir().unwrap();
        for stops in [false, true] {
            let server = server(dir.path());
            let mut child = Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
            let window = Arc::new(Stream { finder: Default::default(), layout_seen: Default::default(), notices: Default::default(), stdin: Mutex::new(child.stdin.take()), asked: Mutex::default(), next: AtomicU64::new(1), host: OnceLock::new(), thread: Mutex::default(),
                asks: Mutex::default(), agents: Mutex::default(), takes: None, terminal: Mutex::default(), runs: Mutex::default(), tab: "one".into(), away: Mutex::default(), out: OnceLock::new() });
            server.streams.lock().unwrap().insert("one".into(), window.clone());
            // it is being told something a page asked, and doesn't take it
            let (act, told) = (server.acts.read().unwrap(), window.stdin.lock().unwrap());
            let (done, comes) = mpsc::channel();
            let in_time = std::thread::scope(|s| {
                let server = &server;
                s.spawn(move || {
                    if stops { server.stop_within(Duration::from_millis(200)); } else { server.room(&mut server.streams.lock().unwrap(), "one", true); }
                    let _ = done.send(());
                });
                let in_time = comes.recv_timeout(Duration::from_secs(5)).is_ok();
                drop((told, act));
                in_time
            });
            assert!(in_time, "stops: {stops}");
            // and once it takes it, it ends
            child.wait().unwrap();
        }
    }

    #[test]
    fn a_stop_waits_for_what_is_on_its_way_and_takes_nothing_more() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let ask = || server.ask(&Ask { stream: "x".into(), method: "home".into(), params: json!({}), key: None });
        for method in ["side", "story", "search"] { assert!(server.protect_write(method).is_none()); }
        assert!(server.protect_write("draft").is_some());
        let on_its_way = server.protect_write("say").unwrap();
        std::thread::scope(|s| {
            let stop = s.spawn(|| server.stop());
            while !server.stopping.load(SeqCst) { std::thread::yield_now(); }
            std::thread::sleep(Duration::from_millis(100));
            assert!(!stop.is_finished());
            drop(on_its_way);
        });
        assert_eq!(ask()["error"], STOPPED);
    }

    #[test]
    fn a_message_the_page_repeats_is_the_same_one_whatever_its_age() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let say = |text: &str, again: Value| server.ask(&Ask { stream: "gone".into(), method: "say".into(), params: json!({"thread": "claude:c1", "text": text, "again": again}), key: Some("press-one".into()) })["code"].clone();
        // (no such stream: each comes to nothing, but only another message is refused for its key)
        assert_eq!([say("Fix the cart", Value::Null), say("Fix the cart", json!(500)), say("Then the search", json!(500))], ["stream", "stream", "changed"]);
    }

    #[test]
    fn the_server_looks_at_the_tmux_it_was_opened_from() {
        let at = |named: Option<&str>, tmux: Option<&str>| this_tmux(named.map(Into::into), tmux.map(Into::into));
        assert_eq!(at(None, Some("/tmp/tmux-501/shop,7,0")).as_deref(), Some("/tmp/tmux-501/shop"));
        assert_eq!(at(Some(""), Some("/tmp/a,b/shop,7,0")).as_deref(), Some("/tmp/a,b/shop"));
        assert_eq!((at(Some("/tmp/own"), Some("/tmp/tmux-501/shop,7,0")), at(None, None)), (None, None));
    }

    #[test]
    fn what_is_done_is_done_once_and_what_came_to_nothing_can_be_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let times = std::sync::atomic::AtomicUsize::new(0);
        let once = |key: &str, what: &str, told: Value| server.once(key, what.into(), || { times.fetch_add(1, Relaxed); told });
        let through = json!({"result": {"through": 3}});
        assert_eq!(once("one-press", "say hello", through.clone()), through);
        assert_eq!(once("one-press", "say hello", json!({"error": "a second time"})), through);
        assert_eq!(once("one-press", "say goodbye", through.clone())["code"], "changed");
        assert_eq!(times.load(Relaxed), 1);
        // A retry appends "again". Removing bookkeeping must preserve the order of the remaining fields.
        let mut press = Ask { stream: "gone".into(), method: "say".into(), key: Some("retry-say".into()),
            params: json!({"thread":"codex:one","text":"hello","draft":"","seen":1,"target":{},"from":{},"with":{"agent":"claude"}}) };
        let first = server.ask(&press);
        assert_eq!(first, lost());
        press.params["again"] = json!(500);
        assert_eq!(server.ask(&press), first);
        press.params["text"] = json!("different");
        assert_eq!(server.ask(&press)["code"], "changed");
        // nobody knows, or it can be half typed: the same is never tried again
        for told in [maybe(), json!({"error": "The prompt changed after paste."})] {
            let key = format!("key-{}", times.load(Relaxed));
            assert_eq!(once(&key, "say hello", told.clone()), told);
            assert_eq!(once(&key, "say hello", through.clone()), told);
        }
        assert_eq!(times.load(Relaxed), 3);
        assert_eq!(once("three-press", "say hello", lost()), lost());
        assert_eq!(once("three-press", "say hello", through.clone()), through);
        assert_eq!(once("four-press", "start {}", maybe()), maybe());
        assert_eq!(once("four-press", "start {}", through.clone()), through, "its own key on disk says whether it began");

        // two at once: the second waits for the first, and does nothing
        std::thread::scope(|s| {
            let slow = || server.once("five-press", "say hello".into(), || { times.fetch_add(1, Relaxed); std::thread::sleep(Duration::from_millis(200)); through.clone() });
            let before = times.load(Relaxed);
            let (a, b) = (s.spawn(slow), s.spawn(slow));
            assert_eq!((a.join().unwrap(), b.join().unwrap()), (through.clone(), through.clone()));
            assert_eq!(times.load(Relaxed), before + 1);
        });
    }

    #[test]
    fn an_answer_is_to_what_was_shown_and_a_yes_only_to_all_of_it() {
        let shown = json!({"request": "r1", "prompt": "r1", "kind": "permission", "text": "Bash command", "options": ["Yes", "No"], "notes": [], "selected": 1,
            "multi": false, "ticked": [], "tabs": [], "tab": 0, "custom": false, "write_in": null, "asked_by": {"name": "", "agent": "claude"},
            "machine": "here", "cwd": "~/shop", "command": "npm test", "whole": true, "once": 1, "deny": 2});
        // as the page has it: nothing for null, and the agent's cursor may have moved
        let mut seen = shown.clone();
        seen.as_object_mut().unwrap().remove("write_in");
        seen["selected"] = json!(2);
        let code = |shown: &Value, seen: &Value, n: u64| answers(shown, &json!({"question": seen, "n": [n]})).err().map(|e| e["code"].as_str().unwrap().to_owned());
        assert_eq!((code(&shown, &seen, 1), code(&shown, &seen, 2)), (None, None));
        for (key, other) in [("request", json!("r2")), ("command", json!("rm -rf build")), ("command", Value::Null), ("cwd", json!("/")), ("kind", json!("question")),
            ("whole", json!(false)), ("options", json!(["No", "Yes"])), ("deny", json!(1))] {
            let mut seen = seen.clone();
            seen[key] = other;
            assert_eq!(code(&shown, &seen, 1).as_deref(), Some("changed"), "{key}");
        }
        assert_eq!(code(&Value::Null, &seen, 2).as_deref(), Some("changed"), "it is closed");

        let part = |change: &[(&str, Value)]| { let mut q = shown.clone(); for (k, v) in change { q[*k] = v.clone(); } q };
        let cut = part(&[("whole", json!(false))]);
        assert_eq!((code(&cut, &cut, 1).as_deref(), code(&cut, &cut, 2)), (Some("unsupported"), None), "only a no");
        // an edit taller than its window: the change shown whole beside it, this once, and no other
        let tall = part(&[("whole", json!(false)), ("command", Value::Null), ("options", json!(["Yes", "Yes, allow all edits during this session", "No"])), ("deny", json!(3)),
            ("change", json!({"id": "c1", "tool": "Edit", "path": "/srv/shop/cart.ts", "old": "a", "new": "b", "all": false}))]);
        assert_eq!((code(&tall, &tall, 1).as_deref(), code(&tall, &tall, 2).as_deref(), code(&tall, &tall, 3)), (None, Some("unsupported"), None));
        for (key, other) in [("id", json!("c2")), ("new", json!("c")), ("all", json!(true))] {
            let mut seen = tall.clone();
            seen["change"][key] = other;
            assert_eq!(code(&tall, &seen, 1).as_deref(), Some("changed"), "{key}");
        }
        let mut blind = tall.clone();
        blind.as_object_mut().unwrap().remove("change");
        assert_eq!(code(&tall, &blind, 1).as_deref(), Some("changed"), "shown without its change");
        assert!(answers(&tall, &json!({"question": tall, "n": [1], "text": "yes"})).is_err());
        let words = answers(&cut, &json!({"question": cut, "n": [2], "text": "yes"}));
        assert!(words.is_err() && answers(&cut, &json!({"question": cut, "text": "yes"})).is_err());
        let unsure = part(&[("whole", json!(false)), ("deny", Value::Null)]);
        assert!(code(&unsure, &unsure, 2).is_some());
        let drawn = part(&[("request", Value::Null)]);
        assert_eq!(code(&drawn, &drawn, 2).as_deref(), Some("unsupported"));
        let question = part(&[("kind", json!("question")), ("whole", Value::Null), ("deny", Value::Null), ("no_plan", json!(true))]);
        assert_eq!(code(&question, &question, 1), None);
        // nothing says that it is none
        for unsure in [Value::Null, json!(false)] {
            let q = part(&[("kind", json!("question")), ("whole", Value::Null), ("deny", Value::Null), ("no_plan", unsure)]);
            assert_eq!(code(&q, &q, 1).as_deref(), Some("unsupported"));
        }
        let tool = part(&[("no_plan", json!(false))]);
        assert_eq!((code(&tool, &tool, 1).as_deref(), code(&tool, &tool, 2)), (Some("unsupported"), None), "a stream's plan takes a no");
        let plan = part(&[("kind", json!("question")), ("plan", json!(true)), ("plan_version", json!("v1")), ("deny", Value::Null)]);
        assert_eq!(code(&plan, &plan, 1), None, "the version it was shown");
        let (mut other, mut unknown) = (plan.clone(), plan.clone());
        other["plan_version"] = json!("v2");
        assert_eq!(code(&other, &plan, 1).as_deref(), Some("changed"));
        unknown["plan_version"] = Value::Null;
        assert_eq!((code(&unknown, &unknown, 1).as_deref(), code(&unknown, &unknown, 2).as_deref()), (Some("unsupported"), Some("unsupported")));

        let sent = passed("answer", &json!({"thread": "claude:c1", "question": {"request": "r1", "more": 1}, "n": [1], "prompt": true})).unwrap();
        assert_eq!((sent["question"].as_object().unwrap().len(), &sent["n"], sent.get("text"), sent.get("prompt")), (QUESTION.len(), &json!([1]), None, None));
        assert!(sent["question"].get("command").is_some_and(Value::is_null), "said to be missing");
    }

    #[test]
    fn a_file_comes_up_only_from_the_page_itself_and_goes_out_nowhere() {
        let dir = tempfile::tempdir().unwrap();
        let off = Server { adds: false, takes: &[], ..server(dir.path()) };
        // (on, and no agent seen with a file yet: nothing is taken)
        let none = Server { adds: true, takes: &[], ..server(dir.path()) };
        let server = Server { adds: true, takes: &["claude"], ..server(dir.path()) };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        // what is sent, and how it is answered
        let sends = |server: &Server, request: String| {
            let mut page = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (socket, _) = listener.accept().unwrap();
            std::thread::scope(|s| {
                s.spawn(|| { let _ = server.handle(socket); });
                page.write_all(request.as_bytes()).unwrap();
                page.shutdown(Shutdown::Write).unwrap();
                let mut told = String::new();
                let _ = page.read_to_string(&mut told);
                let (head, body) = told.split_once("\r\n\r\n").unwrap();
                (head.split(' ').nth(1).unwrap().parse::<u16>().unwrap(), serde_json::from_str::<Value>(body).unwrap_or_default(), body.to_owned())
            })
        };
        let good = [("Host", "127.0.0.1:7447"), ("Origin", "http://127.0.0.1:7447"), ("X-Mallee-Key", "the key"), ("Content-Type", "application/octet-stream"),
            ("X-Mallee-Thread", "new"), ("X-Mallee-Name", "texts%0A%2F.csv"), ("Content-Length", "9")];
        let to = |server: &Server, name: &str, value: Option<&str>| {
            let heads: String = good.iter().filter_map(|(n, v)| Some(format!("{n}: {}\r\n", if *n == name { value? } else { *v }))).collect();
            sends(server, format!("POST /api/file HTTP/1.1\r\n{heads}\r\nkettle, 1"))
        };
        let with = |name: &str, value: Option<&str>| to(&server, name, value);
        let lies = || std::fs::read_dir(dir.path().join("web-files")).map_or(0, |all| all.count());
        // as it is given out: none is taken, and nothing is left of it
        let (status, told, _) = to(&off, "", None);
        assert_eq!((status, &told["code"], lies()), (404, &json!("unsupported"), 0), "{told}");
        assert_eq!((to(&none, "", None).0, lies()), (404, 0));
        for (name, value, status) in [("X-Mallee-Key", Some("no key"), 401), ("X-Mallee-Key", None, 401), ("Origin", Some("http://127.0.0.1:9999"), 403), ("Origin", None, 403), ("Host", Some("evil.example"), 403),
            ("Content-Type", Some("text/plain"), 415), ("Content-Length", None, 400), ("Content-Length", Some("0"), 400), ("Content-Length", Some("20971521"), 413), ("X-Mallee-Thread", Some("claude%3Ac1"), 409),
            // (it ends before all of it came)
            ("Content-Length", Some("10"), 409)] {
            assert_eq!(with(name, value).0, status, "{name} {value:?}");
            assert_eq!(lies(), 0, "{name} {value:?}");
        }
        let (status, told, _) = with("", None);
        let id = told["result"]["id"].as_str().unwrap().to_owned();
        assert_eq!((status, &told["result"]), (200, &json!({"id": id, "name": "texts__.csv", "size": 9})));
        let file = dir.path().join("web-files").join(format!("{id}.csv"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "kettle, 1");
        for path in [format!("/api/file/{id}"), "/api/file".into(), format!("/web-files/{id}.csv"), format!("/{id}.csv")] {
            assert!(!sends(&server, format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:7447\r\nX-Mallee-Key: the key\r\n\r\n")).2.contains("kettle"), "{path}");
        }
        // of what lies there a picture alone is given back, by its first bytes, with the key, where files are on
        std::fs::write(dir.path().join("web-files/0123456789ab.gif"), "GIF89a, a kettle").unwrap();
        std::fs::write(dir.path().join("web-files/ab0123456789.png"), "kettle, no picture").unwrap();
        let get = |server: &Server, id: &str, key: &str| sends(server, format!("GET /api/file/{id} HTTP/1.1\r\nHost: 127.0.0.1:7447\r\n{key}\r\n"));
        const KEY: &str = "X-Mallee-Key: the key\r\n";
        let (status, _, bytes) = get(&server, "0123456789ab", KEY);
        assert_eq!((status, bytes.as_str()), (200, "GIF89a, a kettle"));
        assert_eq!(get(&server, "0123456789ab", "").0, 401);
        assert_eq!(get(&off, "0123456789ab", KEY).0, 404);
        for id in ["ab0123456789", "0123456789ac", "../web-files/0123456789ab", "0123456789ab.gif"] { assert_eq!(get(&server, id, KEY).0, 404, "{id}"); }
        // a command of an agent's own goes without
        for (text, code) in [("/compact", "command"), (" /model opus", "command"), ("/copy-check", "stream")] {
            let told = server.act(&Ask { stream: "one".into(), method: "say".into(), params: json!({"thread": "claude:c1", "target": {"machine": ""}, "text": text, "files": [id]}), key: None }, "press-one");
            assert_eq!(told["code"], code, "{text}");
        }
    }

    #[test]
    fn words_with_files_go_only_to_an_agent_that_takes_them() {
        let dir = tempfile::tempdir().unwrap();
        let server = Server { adds: true, takes: &["claude"], ..server(dir.path()) };
        let mut child = Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = child.stdout.take().unwrap();
        let stream = Arc::new(Stream { finder: Default::default(), layout_seen: Default::default(), notices: Default::default(), stdin: Mutex::new(child.stdin.take()), asked: Mutex::default(), next: AtomicU64::new(1), host: OnceLock::new(), thread: Mutex::default(), asks: Mutex::default(), agents: Mutex::default(), takes: server.takes_now(), terminal: Mutex::default(), runs: Mutex::default(), tab: String::new(), away: Mutex::default(), out: OnceLock::new() });
        server.streams.lock().unwrap().insert("one".into(), stream.clone());
        let state = |agent: &str| {
            let (send, told) = mpsc::sync_channel(8);
            hear(&stream, format!("{}\n{}\n", json!({"host": "here"}), json!({"event": "state", "thread": "claude:c1", "agent": agent})).as_bytes(), "one", &server.words, send);
            told.iter().map(|l| serde_json::from_str::<Value>(&l).unwrap()).find(|l| l["event"] == "state").unwrap()["adds"].clone()
        };
        let act = |method: &str, params: Value| {
            let mut all = json!({"thread": "claude:c1", "text": "Look", "files": ["0123456789ab"]});
            for (k, v) in params.as_object().unwrap() { all[k] = v.clone(); }
            server.act(&Ask { stream: "one".into(), method: method.into(), params: all, key: None }, "press-one")
        };
        let no = |agent: &str| refused(&format!("{agent} wasn't seen to take files in mallee yet. Nothing was sent."), "unsupported");

        assert_eq!(state("codex"), "codex wasn't seen to take files in mallee yet.");
        for method in ["say", "queue"] { assert_eq!(act(method, json!({})), no("codex"), "{method}"); }
        assert_eq!(state("claude"), true);
        // the list of agents says it of each, for a thread that isn't there yet
        let (send, told) = mpsc::sync_channel(8);
        hear(&stream, format!("{}\n{}\n", json!({"host": "here"}), json!({"event": "agents", "agents": [{"name": "claude"}, {"name": "codex"}]})).as_bytes(), "one", &server.words, send);
        let agents = told.iter().map(|l| serde_json::from_str::<Value>(&l).unwrap()).find(|l| l["event"] == "agents").unwrap();
        assert_eq!((&agents["agents"][0]["adds"], &agents["agents"][1]["adds"]), (&json!(true), &json!("codex wasn't seen to take files in mallee yet.")));
        // (past the table: here it ends at a file that isn't there, or in the queue's own words)
        assert_ne!(act("queue", json!({}))["code"], "unsupported");
        assert_eq!(act("say", json!({"with": {"agent": "codex"}, "from": {"agent": "claude"}})), no("codex"));
        // a start goes by the agent it names, whatever the window has open; a fork takes none
        assert!(server.takes_them("start", &json!({"agent": "claude"}), "one").is_ok());
        assert_eq!(act("start", json!({"agent": "codex"})), refused("codex wasn't seen to take files in mallee yet. Nothing was started.", "unsupported"));
        assert_eq!(act("start", json!({}))["code"], "unsupported");
        assert_eq!(act("fork", json!({"agent": "claude"})), refused("Send the picture with your next message. Nothing was started.", "unsupported"));
        assert_eq!(act("say", json!({"target": {"agent": "codex"}})), no("codex"));
        // another thread than the window's: nobody knows whose
        assert_eq!(act("say", json!({"thread": "claude:c2"}))["code"], "unsupported");
        // without files nothing is asked of the table
        assert_eq!(state("codex"), "codex wasn't seen to take files in mallee yet.");
        assert_ne!(act("queue", json!({"files": []}))["code"], "unsupported");
        drop(out);
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn default_server_keeps_pane_codex_off_and_allows_image_capable_wired_threads() {
        let dir = tempfile::tempdir().unwrap();
        // Fake agents must never appear in a running Mallee, even if this test is interrupted.
        if std::env::var_os("MALLEE_TEST_WEB_STREAMS").is_none() {
            let status = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env("MALLEE_TEST_WEB_STREAMS", "1")
                .env("XDG_CACHE_HOME", dir.path())
                .status().unwrap();
            assert!(status.success());
            return;
        }
        let server = server(dir.path());
        assert_eq!(server.takes, &["claude"]);
        let mut child = Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = child.stdout.take().unwrap();
        let stream = Arc::new(Stream { finder: Default::default(), layout_seen: Default::default(), notices: Default::default(), stdin: Mutex::new(child.stdin.take()), asked: Mutex::default(), next: AtomicU64::new(1), host: OnceLock::new(), thread: Mutex::default(), asks: Mutex::default(), agents: Mutex::default(), takes: server.takes_now(), terminal: Mutex::default(), runs: Mutex::default(), tab: String::new(), away: Mutex::default(), out: OnceLock::new() });
        server.streams.lock().unwrap().insert("one".into(), stream.clone());

        let (wid_codex, dir_codex) = crate::wired::fresh().unwrap();
        std::fs::write(dir_codex.join("wire"), "codex").unwrap();
        crate::wired::open(&wid_codex, &[("mallee_agent", "codex"), ("mallee_stream", &dir_codex.to_string_lossy())]).unwrap();

        let (wid_yes, dir_yes) = crate::wired::fresh().unwrap();
        std::fs::write(dir_yes.join("wire"), "acp").unwrap();
        std::fs::write(dir_yes.join("hello"), r#"{"agentCapabilities":{"promptCapabilities":{"image":true}}}"#).unwrap();
        crate::wired::open(&wid_yes, &[("mallee_agent", "grok"), ("mallee_stream", &dir_yes.to_string_lossy())]).unwrap();

        let (wid_no, dir_no) = crate::wired::fresh().unwrap();
        std::fs::write(dir_no.join("wire"), "acp").unwrap();
        std::fs::write(dir_no.join("hello"), r#"{"agentCapabilities":{"promptCapabilities":{"image":false}}}"#).unwrap();
        crate::wired::open(&wid_no, &[("mallee_agent", "grok"), ("mallee_stream", &dir_no.to_string_lossy())]).unwrap();

        let state = |thread: &str, agent: &str, pane: Option<&str>| {
            let (send, told) = mpsc::sync_channel(8);
            let mut ev = json!({"event": "state", "thread": thread, "agent": agent});
            if let Some(p) = pane { ev["pane"] = json!(p); }
            hear(&stream, format!("{}\n{ev}\n", json!({"host": "here"})).as_bytes(), "one", &server.words, send);
            told.iter().map(|l| serde_json::from_str::<Value>(&l).unwrap()).find(|l| l["event"] == "state").unwrap()["adds"].clone()
        };
        let takes = |thread: &str, agent: &str, pane: &str| server.takes_them("say", &json!({
            "thread": thread, "text": "Look", "files": ["0123456789ab"], "target": {"agent": agent, "pane": pane},
        }), "one");

        assert_eq!(state("claude:c1", "claude", Some("%1")), true);
        assert_eq!(state("codex:x1", "codex", None), "codex wasn't seen to take files in mallee yet.");
        assert_eq!(state("codex:x1", "codex", Some("%12")), "codex wasn't seen to take files in mallee yet.");
        assert_eq!(takes("codex:x1", "codex", "%12").unwrap_err()["code"], "unsupported");
        assert_eq!(state("codex:x1", "codex", Some(&wid_codex)), true);
        assert!(takes("codex:x1", "codex", &wid_codex).is_ok(), "{:?}", takes("codex:x1", "codex", &wid_codex));
        assert_eq!(state("grok:g1", "grok", Some(&wid_yes)), true);
        assert!(takes("grok:g1", "grok", &wid_yes).is_ok(), "{:?}", takes("grok:g1", "grok", &wid_yes));
        assert_eq!(state("grok:g1", "grok", Some(&wid_no)), "grok wasn't seen to take files in mallee yet.");
        assert_eq!(takes("grok:g1", "grok", &wid_no).unwrap_err()["code"], "unsupported");

        for id in [&wid_codex, &wid_yes, &wid_no] { crate::wired::close(id); }
        for d in [dir_codex, dir_yes, dir_no] { let _ = std::fs::remove_dir_all(d); }
        drop(out);
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn a_turn_is_told_with_its_files_beside_its_words() {
        let line = |kind: &str, text: &str| json!({"event": "turn", "turn": {"n": 4, "kind": kind, "text": text}}).to_string();
        let words = "[Image #1] Like this\n\nmug.png (3f0c9a41b27e):";
        let told: Value = serde_json::from_str(&with_files(&line("asked", words)).unwrap()).unwrap();
        assert_eq!(told["turn"], json!({"n": 4, "kind": "asked", "text": "Like this", "added": [{"id": "3f0c9a41b27e", "name": "mug.png"}]}));
        for other in [line("said", words), line("asked", "Like this (one): two"), line("asked", "Like this")] { assert_eq!(with_files(&other), None); }
    }

    #[test]
    fn mallees_own_commands_go_to_no_agent_and_stay_in_the_draft() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let act = |method: &str, text: &str, key: &str| server.act(&Ask { stream: "one".into(), method: method.into(),
            params: json!({"thread": "claude:c1", "target": {"pane": "%1", "pid": 7, "agent": "claude", "conv": "c1", "machine": ""}, "text": text, "draft": ""}), key: None }, key);
        let kept = || server.words.asked("kept", &json!({"thread": "claude:c1"}), "", "", &|_| Ok(())).unwrap().unwrap();
        server.words.asked("draft", &json!({"thread": "claude:c1", "text": "/inbox now"}), "", "", &|_| Ok(())).unwrap().unwrap();
        let before = kept();
        assert_eq!(before["draft"], "/inbox now");
        // (claude has a /clear, a /model and an /exit of its own)
        for text in ["/inbox", "/inbox now", " \n/inbox\nnow", "/clear", "/model opus", "/review 123", "/exit", "/new", "/all Stop now"] {
            for method in ["say", "queue", "start"] {
                let told = act(method, text, "press-one");
                assert_eq!(told, refused("That is a command of the terminal app.", "command"), "{method} {text:?}");
                assert!(nothing_was_sent(&told));
            }
        }
        assert_eq!(kept(), before);
        // all else goes its way: here that ends at a window that is gone, or in the queue
        for (i, text) in ["/compact", "/inboxes", "/tmp/x", "/", "/ inbox", "inbox", "Look at /inbox"].into_iter().enumerate() {
            for method in ["say", "start"] { assert_eq!(act(method, text, "press-two"), lost(), "{method} {text:?}"); }
            let key = format!("press-queue-{i}");
            assert_eq!(act("queue", text, &key), json!({"result": {"id": key}}), "{text:?}");
        }
    }

    #[test]
    fn a_request_is_passed_on_with_its_own_fields_alone() {
        let all = json!({"thread": "claude:c1", "text": "Hello", "steer": "yes", "prompt": true, "hand": true, "conv": "c2",
            "target": {"pane": "%1", "pid": 7, "agent": "claude", "conv": "c1", "machine": "box", "more": 1}});
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude", "conv": "c1", "machine": "box"});
        assert_eq!(passed("say", &all).unwrap(), json!({"thread": "claude:c1", "target": target, "text": "Hello", "steer": false}));
        assert_eq!(passed("say", &json!({"goes_on": "t3"})).unwrap()["goes_on"], "t3");
        let with = json!({"agent": "claude", "model": "opus", "effort": ""});
        let yes = passed("say", &json!({"never_asks": true, "ends_programs": 1})).unwrap();
        assert_eq!((&yes["never_asks"], yes.get("ends_programs")), (&json!(true), None));
        assert_eq!(passed("say", &json!({"with": {"agent": "claude", "model": "opus", "effort": "", "argv": 1}})).unwrap()["with"], with);
        assert_eq!(passed("say", &json!({"again": 5})).unwrap()["again"], 5);
        assert_eq!(passed("interrupt", &all).unwrap(), json!({"thread": "claude:c1", "target": target}));
        assert_eq!(passed("open", &all).unwrap(), json!({"thread": "claude:c1"}));
        assert_eq!(passed("open", &json!({"thread": "claude:c1", "glance": true, "more": 1})).unwrap(), json!({"thread": "claude:c1", "glance": true}));
        let to = json!({"agent": "claude", "model": "opus", "effort": "high"});
        assert_eq!(passed("switch", &json!({"to": {"agent": "claude", "model": "opus", "effort": "high", "argv": ["-x"]}, "mode": "auto"})).unwrap(),
            json!({"thread": null, "target": null, "from": {"agent": null, "model": null, "effort": null}, "to": to, "ends_programs": false}));
        assert_eq!(passed("names", &json!({"thread": "claude:c1", "typed": "car", "folder": "/"})).unwrap(), json!({"thread": "claude:c1", "typed": "car"}));
        let seen = json!({"branch":"main","tip":"1".repeat(40)});
        let start = passed("start", &json!({"task":3, "worktree":"", "project":"shop", "text":"check"})).unwrap();
        assert_eq!(start["task"], 3);
        assert!(start["branch"].is_null());
        for field in ["base", "existing"] {
            let mut p = all.clone();
            p[field] = seen.clone();
            let start = passed("start", &p).unwrap();
            assert_eq!(start[field], seen);
            assert!(start.get("thread").is_none());
        }
        assert_eq!(passed("commands", &json!({"thread": "claude:c1", "agent": "pi", "folder": "/"})).unwrap(), json!({"thread": "claude:c1", "agent": "pi"}));
        assert_eq!(passed("take_back", &json!({"id": "s1", "at": 1})).unwrap(), json!({"thread": null, "target": null, "id": "s1"}));
        assert_eq!(passed("fork", &json!({"text": "Go", "from": to, "mode": "auto", "folder": "/x", "never_asks": 1})).unwrap(),
            json!({"thread": null, "target": null, "text": "Go", "from": to, "to": null, "never_asks": false}));
        assert_eq!(passed("mode", &json!({"from": "manual", "to": "auto", "never_asks": 1, "argv": 1})).unwrap(), json!({"thread": null, "target": null, "from": "manual", "to": "auto", "never_asks": false}));
        let sides = json!([{"pane": "%1", "pid": 7}, {"pane": "%2", "pid": 8}]);
        assert_eq!(passed("keep", &json!({"thread": "claude:c1", "id": "s1", "pane": "%1", "sides": [{"pane": "%1", "pid": 7, "model": "opus"}, {"pane": "%2", "pid": 8}]})).unwrap(),
            json!({"thread": "claude:c1", "id": "s1", "pane": "%1", "sides": sides}));
        assert_eq!(passed("mark", &json!({"thread": "claude:c1", "pinned": true, "sections": "x", "id": "c2"})).unwrap(), json!({"thread": "claude:c1", "pinned": true}));
        assert_eq!(passed("thread_delete", &json!({"thread": "claude:c1", "stamp": "a1", "file": "/x"})).unwrap(), json!({"thread": "claude:c1", "stamp": "a1"}));
        assert_eq!(passed("rename", &json!({"thread": "claude:c1", "name": "Till", "pane": "%1"})).unwrap(), json!({"thread": "claude:c1", "name": "Till"}));
        assert_eq!(passed("search", &json!({"words": "kettle", "folders": ["/x"]})).unwrap(), json!({"words": "kettle", "next": null}));
        assert_eq!(passed("search", &json!({"words": "kettle", "thread": "claude:c1", "folders": ["/x"]})).unwrap(), json!({"words": "kettle", "next": null, "thread": "claude:c1"}));
        assert_eq!(passed("file", &json!({"thread": "claude:c1", "path": "src/lib.rs", "extra": 1})).unwrap(), json!({"thread": "claude:c1", "path": "src/lib.rs"}));
        assert_eq!(passed("older", &json!({"of": "hidden", "next": "5 claude:c1"})).unwrap(), json!({"of": "hidden", "next": "5 claude:c1"}));
        assert_eq!(passed("plan_start", &json!({"version": "v1", "text": "x"})).unwrap(), json!({"thread": null, "target": null, "version": "v1"}));
        let comment = json!({"line": "2. Water", "words": "Twice", "n": 2});
        assert_eq!(passed("plan_comment", &json!({"version": "v1", "comments": [{"line": "2. Water", "words": "Twice", "n": 2, "file": "/x"}]})).unwrap(),
            json!({"thread": null, "target": null, "version": "v1", "comments": [comment]}));
        for method in ["fix", "plan-start", "plan-comment", "select", "new", "quit", "watch", "inbox-answer", ""] { assert!(passed(method, &all).is_none(), "{method}"); }
    }

    #[test]
    fn every_call_that_acts_wants_a_key_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let of = |file: &'static str, begins: &str| file.split_once(begins).unwrap().1.split_once("\n}").unwrap().0;
        let calls = [of(include_str!("../web/src/wire.ts"), "export interface Calls extends FindCalls, StopCalls, BackCalls {"), of(include_str!("../web/src/find/calls.ts"), "export interface FindCalls {"), of(include_str!("../web/src/stop/calls.ts"), "export interface StopCalls {"), of(include_str!("../web/src/back/calls.ts"), "export interface BackCalls {")];
        let names = calls.iter().flat_map(|c| c.lines()).filter_map(|l| l.strip_prefix("  ")?.split_once(':')).map(|l| l.0.trim_matches('"')).filter(|n| n.bytes().all(|b| b.is_ascii_lowercase() || b"_-".contains(&b)));
        let all: Vec<(&str, Does)> = names.map(|n| (n, Call::of(n).unwrap_or_else(|| panic!("the page has {n}, and Call hasn't")).does())).collect();
        let those = |does: Does| all.iter().filter(|c| c.1 == does).map(|c| c.0).collect::<Vec<_>>();
        let acts = those(Does::Acts);
        assert_eq!(acts, ["stack_action", "codex_hook_approve", "graph_answer", "graph_control", "graph_start", "open_offer", "popup", "task", "terminal_tab", "terminal", "say", "begin", "queue", "interrupt", "switch_marked", "switch", "fork", "take_back", "keep", "mode", "start", "plan_start", "plan_comment", "suggest", "app_edit", "app_act", "factory_answer", "limits", "usage_ask", "answer", "rename", "mark", "thread_end", "thread_delete", "stop_work", "stop_close", "lift", "back_answer"]);
        assert_eq!(those(Does::Reads), ["stacks", "stack_diff", "worktree_name", "codex_hooks", "settings", "find", "graph", "documents", "checkout_diff", "findings", "remarks", "offers", "editor", "story", "actions", "panes", "news", "popups", "inbox", "tasks", "side", "terminals", "agent_ready", "places", "read", "folders", "plan", "commands", "names", "review", "picture", "file", "apps", "installing", "app_draft", "app_read", "factory_runs", "usage_decisions", "usage", "used", "older", "search", "thread_ends", "stop_look", "back_look"]);
        assert_eq!(those(Does::Keeps), ["set", "undo_setting", "note", "design", "resolve_finding", "remark", "do", "pane_action", "save_panes", "looks", "side_set", "terminal_io", "open", "home", "kept", "draft", "unqueue", "add", "visible", "stop", "unadd", "apply"]);
        // off, a call is refused whatever comes with it; and one the page has can't be off
        assert!(OFF.iter().all(|off| !all.iter().any(|(n, _)| n == off)));
        let server = Server { off: &["plan_start"], ..server };
        let told = server.ask(&Ask { stream: "closed".into(), key: Some("one-press".into()), method: "plan_start".into(), params: json!({"thread": "claude:c1"}) });
        assert_eq!(told["code"], "unsupported");
        for method in ["stacks", "stack_diff"] {
            let denied = server.ask(&Ask { stream: "closed".into(), key: None, method: method.into(), params: json!({"project": dir.path(), "machine": "local"}) });
            assert_eq!(denied["error"], "Open a browser window first.");
        }
        let open = |params: Value| server.ask(&Ask { stream: "closed".into(), key: None, method: "open".into(), params })["code"].clone();
        assert_eq!([open(json!({"thread": "claude:c1", "glance": true})), open(json!({"thread": "claude:c1"}))], ["stream", "stream"]);
        // on, they want a key as the others do
        let server = Server { off: &[], ..server };
        let ask = |name: &str| server.ask(&Ask { stream: "closed".into(), key: None, method: name.into(), params: json!({}) });
        for name in acts { assert_eq!(ask(name)["error"], "Send a key of its own with each thing done.", "{name}"); }
        assert_eq!(ask("nobody_thought_of_it")["code"], "unsupported");
    }

    #[test]
    fn agents_are_asked_for_their_limits_only_by_a_press_in_an_open_window() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let ask = |key: Option<&str>| server.ask(&Ask { stream: "closed".into(), key: key.map(Into::into), method: "usage_ask".into(), params: json!({}) });
        assert_eq!(ask(None)["error"], "Send a key of its own with each thing done.");
        assert_eq!(ask(Some("one-press")), lost());
        assert!(!mallee_threads::usage::asking(), "nobody was asked");
    }

    #[test]
    fn usage_call_requires_key_and_returns_so_far_json() {
        let dir = tempfile::tempdir().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = Arc::new(Server::new(
            "secret-usage-key".into(),
            format!("127.0.0.1:{}", addr.port()),
            Words::new(dir.path().join("words"), "today".into()),
        ));
        let handle = server.clone();
        let t = std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() { let _ = handle.handle(stream); }
        });
        let mut client = TcpStream::connect(addr).unwrap();
        let body = r#"{"stream":"","method":"usage","params":{"days":7,"by":["agent"]}}"#;
        let req = format!(
            "POST /api/do HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nOrigin: http://127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            addr.port(), addr.port(), body.len()
        );
        client.write_all(req.as_bytes()).unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        t.join().unwrap();
        assert!(reply.starts_with("HTTP/1.1 401 "), "{reply}");
        assert!(parse_usage_by(Some(&json!(["agent", "thread"]))).is_ok());
        assert!(parse_usage_by(Some(&json!(["bad"]))).is_err());
        assert!(parse_usage_by(None).unwrap() == vec![mallee_threads::usage::By::Agent]);
    }
}

#[cfg(test)]
mod told_tests {
    use super::layout_told;
    use serde_json::json;

    #[test]
    fn the_page_is_told_the_layout_in_fixed_words_and_nothing_else() {
        let plain = json!({"tools": "folded", "thoughts": "folded", "turn_stats": true});
        // nobody chose: Canvas, also where what there is can't be read
        assert_eq!(layout_told("", ""), json!({"mode": "canvas", "canvas": plain, "chat": plain}));
        assert_eq!(layout_told("new-layout = true", "")["new_layout"], true);
        assert_eq!(layout_told("new-layout=true\n[notices]\nfailed=false","")["notices"],
            json!({"asks":true,"failed":false,"done":true,"out":false}));
        assert_eq!(layout_told("not toml [", "?")["mode"], "canvas");
        // a choice stays, wherever it was written
        assert_eq!(layout_told("", "chat\n")["mode"], "chat");
        assert_eq!(layout_told("mode = \"chat\"", "canvas")["mode"], "chat");
        let told = layout_told("mode = \"canvas\"\nsecret = \"x\"\n[canvas]\ntools = \"<script>\"\nthoughts = \"hidden\"\nturn-stats = false\n", "");
        assert_eq!(told, json!({"mode": "canvas", "canvas": {"tools": "folded", "thoughts": "hidden", "turn_stats": false}, "chat": plain}));
    }
}
