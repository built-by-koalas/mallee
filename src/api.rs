//! Local client API. One connection per working directory, no rendering or socket listener.
//! A cursor describes the last snapshot a caller actually applied, not a server-side subscription.
use crate::{apps, artifacts, board, factory, readers, session, terminal};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{BufRead, Write},
    path::PathBuf,
};
type Result<T> = std::result::Result<T, String>;
fn err(e: impl ToString) -> String {
    e.to_string()
}
pub mod actions;
pub mod failure;
pub mod find;
pub mod machines;
pub mod composer;
pub mod documents;
pub mod graph;
pub mod panes;
pub mod offers;
pub mod review;
pub mod remarks;
pub mod rpc;
pub mod side;
pub mod inbox;
pub mod news;
pub use rpc::ThreadKey;
pub use side::State;
pub mod story;
pub mod stream;
pub mod workspace;
pub const VERSION: u32 = 1;
// A 20 MiB attachment needs 26.7 MiB as base64 plus its envelope.
const MAX: u64 = 28 * 1024 * 1024;
const METHODS: &[&str] = &[
    "hello",
    "places",
    "say",
    "begin",
    "offers",
    "open_offer",
    "editor",
    "story",
    "documents",
    "graph",
    "graph_answer",
    "graph_start",
    "graph_control",
    "installing",
    "suggest",
    "apply",
    "actions",
    "do",
    "panes",
    "save_panes",
    "pane_action",
    "usage",
    "used",
    "limits",
    "looks",
    "find",
    "settings", "set", "undo_setting",
    "news",
    "popups",
    "popup",
    "inbox",
    "tasks",
    "task",
    "side",
    "side_set",
    "desk",
    "workspace",
    "review",
    "team",
    "note",
    "design",
    "sync",
    "files",
    "thread",
    "draft",
    "edit",
    "simulate",
    "preview",
    "act",
    "decide",
    "artifact",
    "link",
    "terminal",
    "agent",
    "repository",
    "message",
];
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub id: u64,
    pub command: Command,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Find { words: String, place: actions::Where, limit: usize },
    Settings { words: Option<String> },
    Set { id: String, value: String },
    UndoSetting,
    Graph { of: graph::GraphOf },
    GraphControl { run: String, revision: String, action: graph::GraphAction },
    GraphStart { of: graph::GraphOf, revision: String, request: String, origin_thread: Option<ThreadKey> },
    GraphAnswer {
        run: String, key: String, seen: String, pick: factory::Pick,
        #[serde(default)] reason: String,
    },
    Documents { checkout: String, thread: Option<ThreadKey> },
    CheckoutDiff { checkout: String },
    ResolveFinding { checkout: String, id: String },
    Findings { checkout: String },
    Remarks { thread: ThreadKey },
    Remark { thread: ThreadKey, action: remarks::RemarkAction },
    Offers {
        checkout: String,
        thread: Option<ThreadKey>,
        side: offers::PaneSide,
        words: String,
    },
    OpenOffer { checkout: String, opens: offers::Opens },
    Editor { tab: String, checkout: Option<String> },
    Places {
        project: String,
    },
    Say(composer::Say),
    Begin(composer::Begin),
    Story {
        of: story::Of,
        before: Option<String>,
        limit: u16,
    },
    Actions {
        at: actions::Where,
    },
    Do {
        id: String,
        at: actions::Where,
        target: Option<String>,
    },
    Panes {
        checkout: String,
    },
    PaneAction {
        checkout: String,
        action: panes::Action,
    },
    SavePanes {
        checkout: String,
        expect: u64,
        panes: panes::Panes,
    },
    Hello,
    Usage { days:u32, by:Vec<mallee_threads::usage::By> },
    Limits { agent:String, ask:bool },
    Used { thread:ThreadKey },
    Looks { thread:Option<String> },
    News,
    Popups { checkout:String },
    Popup { checkout:String, name:String, agent:String, trust:Option<String> },
    Inbox,
    Tasks { checkout: String },
    Task { checkout: String, action: inbox::Edit },
    Side {
        group: Option<side::Group>,
    },
    SideSet {
        group: Option<side::Group>,
        fold: Option<(String, bool)>,
        forget_missing: Option<String>,
        forget_project: Option<String>,
    },
    Team {
        log: Option<String>,
        action: crate::relay::team::Action,
    },
    Review {
        slug: Option<String>,
        action: review::Action,
    },
    Workspace {
        action: workspace::Action,
    },
    Note {
        #[serde(default)]
        mine: bool,
        action: documents::Note,
    },
    Design {
        action: documents::Design,
    },
    Desk {
        action: crate::web::desk::Action,
    },
    Files,
    Repository {
        action: Repository,
    },
    Message {
        target: PaneTarget,
        text: String,
    },
    Sync {
        #[serde(default)]
        cursor: Cursor,
    },
    Thread {
        agent: String,
        id: String,
        cwd: String,
    },
    Draft,
    Installing { revision: u64 },
    Suggest { revision: u64, words: String },
    Apply { id: String },
    Edit {
        revision: u64,
        edit: apps::Edit,
    },
    Simulate {
        revision: u64,
        #[serde(default)]
        fields: BTreeMap<String, String>,
        #[serde(default)]
        fail: bool,
    },
    Preview {
        app: String,
        record: String,
        factory: String,
    },
    Act {
        app: String,
        action: apps::Action,
    },
    Decide {
        app: Option<String>,
        key: factory::AskKey,
        pick: factory::Pick,
        #[serde(default)]
        reason: String,
    },
    Artifact {
        link: artifacts::Link,
    },
    Link {
        link: artifacts::Link,
        picture: Option<String>,
    },
    Agent {
        provider: String,
        model: Option<String>,
        resume: Option<String>,
    },
    Terminal {
        action: Terminal,
    },
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Repository {
    List,
    Preview {
        workflow: String,
        origin: factory::Origin,
        #[serde(default)]
        input: factory::Input,
    },
    Start {
        preview: Box<factory::Preview>,
        origin_thread: Option<ThreadKey>,
    },
    Stop {
        run: String,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PaneTarget {
    pub pane: String,
    pub pid: u32,
    pub provider: String,
    pub thread: String,
    pub cwd: String,
}
fn recipients(root: &str) -> Vec<(PaneTarget, crate::mux::Pane)> {
    let mut panes: Vec<_> = crate::mux::panes(root)
        .into_iter()
        .filter(|p| {
            p.in_directory(root)
                && p.factory.is_empty()
                && p.managed
                && !p.conversation().is_empty()
                && p.alive != Some(false)
        })
        .map(|p| {
            (
                PaneTarget {
                    pane: p.id.clone(),
                    pid: p.pid,
                    provider: p.agent.clone(),
                    thread: p.conversation().to_owned(),
                    cwd: p.folder().to_owned(),
                },
                p,
            )
        })
        .collect();
    panes.sort_by(|a, b| a.0.pane.cmp(&b.0.pane));
    panes
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Terminal {
    Screen {
        tab: String,
    },
    Create,
    Launch {
        argv: Vec<String>,
    },
    Attach {
        tab: String,
        cols: u16,
        rows: u16,
    },
    Read {
        connection: String,
        #[serde(default)]
        wait_ms: u64,
    },
    Write {
        connection: String,
        seq: u64,
        data: String,
    },
    Resize {
        connection: String,
        seq: u64,
        cols: u16,
        rows: u16,
    },
    Detach {
        connection: String,
    },
    Interrupt {
        tab: String,
    },
    Close {
        tab: String,
        sure: bool,
    },
    Restart {
        tab: String,
    },
    Terminate {
        tab: String,
    },
}
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cursor {
    #[serde(default)]
    pub apps: BTreeMap<String, String>,
    pub workspace: Option<String>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct App {
    pub manifest: apps::Manifest,
    pub state: apps::Snapshot,
    pub streams: BTreeMap<String, String>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Workspace {
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub machines: Vec<machines::Machine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_revision: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub side_revisions: BTreeMap<String, String>,
    pub root: String,
    pub projects: Vec<String>,
    pub checkouts: Vec<(String, String)>,
    pub threads: Vec<Thread>,
    pub recipients: Vec<PaneTarget>,
    pub tasks: Vec<board::Task>,
    #[serde(default)]
    pub jobs: Option<Vec<crate::job::Job>>,
    #[serde(default)]
    pub documents: String,
    pub runs: Vec<factory::Run>,
    pub links: Vec<artifacts::Link>,
    pub terminals: Vec<terminal::Shared>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Thread {
    #[serde(default)]
    pub state: State,
    pub asks: Option<String>,
    pub parent: Option<String>,
    #[serde(default)]
    pub project: String,
    pub agent: String,
    pub id: String,
    pub cwd: String,
    pub model: String,
    pub running: bool,
    pub title: String,
    pub latest: String,
    pub active: String,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Changes {
    pub cursor: Cursor,
    pub workspace: Option<Workspace>,
    pub apps: Vec<App>,
    pub removed: Vec<String>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum Reply {
    Found { rows: Vec<find::Row>, pending: bool },
    Settings { pages: Vec<crate::tui::settings::SettingsPage>, problem: Option<String>, can_undo: bool },
    Graph(Box<graph::Graph>),
    Documents(Vec<documents::Summary>),
    CheckoutDiff(remarks::CheckoutDiff),
    Findings(Vec<review::Finding>),
    Remarks(Vec<remarks::Remark>),
    Offers(Vec<offers::Offer>),
    Tab(panes::Tab),
    Editor(Option<terminal::Editor>),
    Places(composer::Choices),
    Story {
        items: Vec<story::Item>,
        more: bool,
        usage: Option<story::Window>,
    },
    Actions(Vec<actions::Action>),
    Panes { panes: panes::Panes, stale: bool },
    Usage(serde_json::Value),
    Limits(serde_json::Value),
    Used { input:Option<u64>, output:Option<u64> },
    News(Vec<news::News>),
    Popups(Vec<crate::popup::Entry>),
    Popup(crate::popup::Open),
    Inbox(Vec<inbox::Waiting>),
    Tasks(Vec<inbox::Task>),
    Side(Vec<side::Row>),
    Hello { methods: Vec<String>, version: u32 },
    Desk(serde_json::Value),
    Team(serde_json::Value),
    Review(serde_json::Value),
    Workspace(serde_json::Value),
    Document(serde_json::Value),
    Changes(Box<Changes>),
    Files(Vec<String>),
    Turns(Vec<readers::Turn>),
    Screen(String),
    Workflows(factory::Listing),
    Setup(Box<factory::Preview>),
    Run(Box<factory::Run>),
    Draft(apps::Draft),
    Installing(apps::Installing),
    Suggestion(graph::Suggestion),
    Simulation(apps::Snapshot),
    Preview { stamp: String },
    State(apps::Snapshot),
    Decision(Box<factory::Run>),
    Artifact(String),
    Linked,
    Terminal(terminal::Shared),
    Attached { connection: String },
    Output { data: String, closed: bool },
    Accepted,
    Terminals(Vec<terminal::Shared>),
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Response {
    pub version: u32,
    pub id: Option<u64>,
    #[serde(flatten)]
    pub outcome: Outcome,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Result(Reply),
    Error {
        code: String,
        message: String,
        #[serde(default,skip_serializing_if="Option::is_none")]
        kind: Option<failure::Kind>,
        #[serde(default,skip_serializing_if="Option::is_none")]
        undo: Option<String>,
    },
}
pub struct Backend {
    pub(crate) finder: find::Finder,
    pub(crate) last_layout: Option<crate::tui::Layout>,
    pub(crate) notices: news::Client,
    all: bool,
    polling_window: bool,
    background: Option<side::Background>,
    root: PathBuf,
    registry: apps::Registry,
    panes: BTreeMap<String, terminal::Attachment>,
    desk: Option<crate::web::desk::Desk>,
}
pub(crate) fn stamp(value: &impl Serialize) -> Result<String> {
    Ok(crate::notes::hash(&serde_json::to_vec(value).map_err(err)?))
}
impl Backend {
    pub fn open(root: &std::path::Path) -> Result<Self> {
        let root = root.canonicalize().map_err(err)?;
        if !root.is_dir() {
            return Err("Expected a workspace directory".into());
        }
        Ok(Self {
            finder: Default::default(),
            last_layout: None,
            all: false,
            polling_window: false,
            background: None,
            notices: news::Client::default(),
            root,
            registry: apps::Registry::open()?,
            panes: BTreeMap::new(),
            desk: None,
        })
    }
    fn sync(&mut self, old: Cursor) -> Result<Changes> {
        let panes = recipients(self.root.to_str().ok_or("Invalid workspace path")?);
        self.snapshot(old, panes.into_iter().map(|(t, _)| t).collect())
    }
    fn snapshot(&mut self, old: Cursor, recipients: Vec<PaneTarget>) -> Result<Changes> {
        let mut cursor = Cursor::default();
        let mut apps = vec![];
        for (manifest, state) in self.registry.installed()? {
            let streams = state
                .records
                .iter()
                .flat_map(|r| &r.runs)
                .filter_map(|j| Some((j.run.id.clone(), j.live()?)))
                .collect();
            let app = App {
                manifest,
                state,
                streams,
            };
            let key = app.manifest.id.clone();
            let digest = stamp(&app)?;
            if old.apps.get(&key) != Some(&digest) {
                apps.push(app)
            }
            cursor.apps.insert(key, digest);
        }
        let removed = old
            .apps
            .into_keys()
            .filter(|k| !cursor.apps.contains_key(k))
            .collect();
        let root = self
            .root
            .to_str()
            .ok_or("Invalid workspace path")?
            .to_owned();
        let checkouts = session::project_checkouts(&root);
        let mut machines=vec![];
        let (threads, side_revisions) = if side::enabled() {
            let mut catalog = self.catalog(side::group())?;
            if let Some(bg)=&mut self.background {
                bg.news=bg.tracker.changes(catalog.signals)?;
            }
            if !self.all {
                catalog.threads.retain(|t| t.project == root);
            }
            machines=catalog.machines;
            (catalog.threads, catalog.revisions)
        } else {
            let mut heads = session::project_heads(&root);
            heads.sort_by(|a, b| (&a.cwd, &a.agent, &a.id).cmp(&(&b.cwd, &b.agent, &b.id)));
            let threads = heads
                .into_iter()
                .map(|h| Thread {
                    project: root.clone(),
                    asks: None,
                    parent: None,
                    state: State::Idle,
                    agent: h.agent,
                    id: h.id,
                    cwd: h.cwd,
                    model: h.model,
                    running: h.running,
                    title: h.asked,
                    latest: h.said,
                    active: h.active,
                })
                .collect();
            (threads, BTreeMap::new())
        };
        let mut projects = crate::alone::projects(&crate::config_file("projects"));
        if !projects.contains(&root) {
            projects.push(root.clone())
        }
        let runs = if crate::notes::repo_dir_in(&self.root).is_some() {
            factory::runs(&self.root)?
        } else {
            vec![]
        };
        let dir = artifacts::Store::directory(&self.root)?;
        let action_revision = if side::enabled() {
            Some(stamp(&(
                crate::keys::source()?,
                self.panes(&root, None)?.0.revision,
                crate::notes::repo_dir_in(&self.root).is_some(),
            ))?)
        } else {
            None
        };
        if side::enabled() {
            machines.insert(0,machines::Machine{name:"local".into(),answers:true,since:None,projects:projects.clone(),
                threads:threads.iter().map(|t|ThreadKey{cwd:t.cwd.clone(),agent:t.agent.clone(),id:t.id.clone()}).collect()});
        }
        let workspace = Workspace {
            machines,
            settings_revision: crate::tui::source().ok().map(|text| crate::notes::hash(text.as_bytes())),
            action_revision,
            side_revisions,
            jobs: workspace::jobs_in(&root).ok(),
            documents: stamp(&(
                crate::notes::stamp(&dir.join("mallee-notes"), None),
                crate::notes::stamp(&crate::notes::global_dir(), None),
                crate::notes_view::document_stamp(
                    &dir.join("mallee-designs"),
                    None,
                    "designs.db",
                    ".mled",
                ),
            ))?,
            recipients,
            tasks: board::read(&board::file(&root)),
            projects,
            root,
            checkouts,
            threads,
            runs,
            links: artifacts::Store::existing(&self.root)?,
            terminals: terminal::list(&self.root)?,
        };
        cursor.workspace = Some(stamp(&workspace)?);
        let workspace = (old.workspace != cursor.workspace).then_some(workspace);
        Ok(Changes {
            cursor,
            apps,
            removed,
            workspace,
        })
    }
    pub fn close_terminal(&mut self, tab: &str, sure: bool) -> std::result::Result<(), terminal::CloseError> {
        terminal::close(&self.root, tab, sure)?;
        self.panes.retain(|_, connection| connection.tab != tab);
        Ok(())
    }

    pub fn execute(&mut self, command: Command) -> Result<Reply> {
        Ok(match command {
            Command::Find {words,place,limit} => self.find(words,place,limit)?,
            Command::Settings { words } => self.settings(words)?,
            Command::Set { id, value } => {
                crate::tui::settings::set(id,value).map_err(failure::setting_error)?;
                self.settings(None)?
            }
            Command::UndoSetting => {
                crate::tui::settings::restore().map_err(failure::setting_error)?;
                self.settings(None)?
            }
            Command::GraphControl { run, revision, action } =>
                Reply::Graph(Box::new(self.graph_control(run,revision,action)?)),
            Command::GraphStart { of, revision, request, origin_thread } =>
                Reply::Graph(Box::new(self.graph_start(of,revision,request,origin_thread)?)),
            Command::GraphAnswer { run, key, seen, pick, reason } => {
                let screen=if self.all {factory::Screen::Browser}else{factory::Screen::Api};
                Reply::Graph(Box::new(self.graph_answer(run,key,seen,pick,reason,screen)?))
            }
            Command::Graph { of } => Reply::Graph(Box::new(self.graph(of)?)),
            Command::Documents { checkout, thread } => {
                if thread.as_ref().is_some_and(|t| t.cwd != checkout) {
                    return Err("Choose a conversation in this checkout.".into());
                }
                Reply::Documents(documents::list(&self.checkout_dir(&checkout)?, thread.as_ref())?)
            }
            Command::CheckoutDiff { checkout } => Reply::CheckoutDiff(crate::phone_review::checkout_diff(&self.checkout_dir(&checkout)?)?),
            Command::ResolveFinding { checkout, id } => {
                let root = self.checkout_dir(&checkout)?;
                let state = mallee_review::Reviews::at(&root).checkout_state().map_err(err)?
                    .filter(|s| s.threads.iter().any(|t| t.id == id && t.state == "open"))
                    .ok_or("That finding is no longer open.")?;
                review::Action::Resolve { id }.execute(&root, Some(state.slug)).map_err(err)?;
                Reply::Findings(remarks::findings(&root)?)
            }
            Command::Findings { checkout } => Reply::Findings(remarks::findings(&self.checkout_dir(&checkout)?)?),
            Command::Remarks { thread } => Reply::Remarks(self.remarks(&thread, None)?),
            Command::Remark { thread, action } => Reply::Remarks(self.remarks(&thread, Some(action))?),
            Command::Places { project } => Reply::Places(self.places(&project)?),
            cmd @ (Command::Say(_) | Command::Begin(_)) => {
                let (method, key) = match &cmd {
                    Command::Say(m) => (crate::web::Call::Say, m.key.clone()),
                    Command::Begin(m) => (crate::web::Call::Begin, m.key.clone()),
                    _ => unreachable!(),
                };
                let serde_json::Value::Object(mut params) =
                    serde_json::to_value(cmd).map_err(err)?
                else {
                    unreachable!()
                };
                params.remove("op");
                Reply::Desk(crate::web::desk::execute(
                    &self.root,
                    &mut self.desk,
                    crate::web::desk::Action::Request {
                        method,
                        params,
                        key: Some(key),
                    },
                )?)
            }
            Command::Offers { checkout, thread, side, words } => Reply::Offers(self.offers(&checkout, thread, side, words)?),
            Command::OpenOffer { checkout, opens } => Reply::Tab(self.open_offer(&checkout, opens)?),
            Command::Editor { tab, checkout } => {
                let root = self.checkout_dir(checkout.as_deref().unwrap_or(self.root.to_str().ok_or("Invalid path")?))?;
                Reply::Editor(terminal::editor(&root, &tab)?)
            }
            Command::Story { of, before, limit } => {
                let (items, more, usage) = self.story(&of, before.as_deref(), limit)?;
                Reply::Story { items, more, usage }
            }
            Command::Actions { at } => Reply::Actions(self.actions(&at)?),
            Command::Do { id, at, target } => self.perform(&at, &id, target.as_deref())?,
            Command::Panes { checkout } => {
                let (panes, stale) = self.panes(&checkout, None)?;
                Reply::Panes { panes, stale }
            }
            Command::PaneAction { checkout, action } => Reply::Panes {
                panes: self.pane_action(&checkout, action)?,
                stale: false,
            },
            Command::SavePanes {
                checkout,
                expect,
                panes,
            } => {
                let (panes, stale) = self.panes(&checkout, Some((expect, panes)))?;
                Reply::Panes { panes, stale }
            }
            Command::Usage { days, by } => {
                if !side::enabled() {return Err("Turn on New layout first.".into())}
                Reply::Usage(crate::used::report(days,by)?)
            }
            Command::Limits { agent,ask } => {
                if !side::enabled() {return Err("Turn on New layout first.".into())}
                Reply::Limits(crate::used::limits(&agent,ask)?)
            }
            Command::Used { thread } => {
                self.checkout_dir(&thread.cwd)?;
                let conv = readers::list(&thread.agent,std::slice::from_ref(&thread.cwd)).into_iter()
                    .find(|c|c.agent==thread.agent && c.id==thread.id && c.cwd==thread.cwd).ok_or("Unknown thread")?;
                let counts=mallee_threads::usage::thread_usage(&conv,0);
                Reply::Used {input:counts.input,output:counts.output}
            }
            Command::Tasks { checkout } => Reply::Tasks(self.tasks(&checkout)?),
            Command::Task { checkout, action } => {
                action.apply(&self.checkout_dir(&checkout)?)?;
                Reply::Accepted
            }
            Command::Looks { thread } => {
                if !side::enabled(){return Err("Turn on New layout first.".into())}
                self.notices.looks(thread)?;
                Reply::Accepted
            }
            Command::News => {
                if !side::enabled(){return Err("Turn on New layout first.".into())}
                let signals=self.catalog(side::Group::Project)?.signals;
                Reply::News(self.notices.poll(signals)?)
            }
            Command::Popups { checkout } => Reply::Popups(crate::popup::entries(&self.checkout_dir(&checkout)?)?),
            Command::Popup { checkout, name, agent, trust } => Reply::Popup(crate::popup::open(
                &self.checkout_dir(&checkout)?, &name, &agent, trust.as_deref()
            )?),
            Command::Inbox => Reply::Inbox(self.inbox()?),
            Command::Side { group } => Reply::Side(self.side(group.unwrap_or_else(side::group))?),
            Command::SideSet { group, fold, forget_missing, forget_project } => {
                match (group, fold, forget_missing, forget_project) {
                    (group, fold, None, None) => side::set(group, fold)?,
                    (None, None, Some(path), None) => side::forget_missing(&path)?,
                    (None, None, None, Some(path)) => side::forget_project(&path, false)?,
                    _ => return Err("Forget one project at a time.".into()),
                }
                Reply::Accepted
            }
            Command::Desk { action } => Reply::Desk(crate::web::desk::execute(
                &self.root,
                &mut self.desk,
                action,
            )?),
            Command::Note { mine, action } => Reply::Document(action.execute(&self.root, mine)?),
            Command::Design { action } => Reply::Document(action.execute(&self.root)?),
            Command::Team { log, action } => Reply::Team(action.execute(log)?),
            Command::Review { slug, action } => {
                Reply::Review(action.execute(&self.root, slug).map_err(err)?)
            }
            Command::Workspace { action: workspace::Action::Tasks } if side::enabled() => {
                let checkout = self.root.to_string_lossy().into_owned();
                Reply::Workspace(serde_json::json!(self.tasks(&checkout)?))
            }
            Command::Workspace { action: workspace::Action::Inbox } if side::enabled() => Reply::Workspace(serde_json::json!(self.inbox()?)),
            Command::Workspace { action } => Reply::Workspace(action.execute(&self.root)?),
            Command::Hello => Reply::Hello {
                methods: METHODS
                    .iter()
                    .filter(|s| {
                        !matches!(
                            **s,
                            "find" | "places"
                                | "say"
                                | "begin"
                                | "story"
                                | "usage" | "used" | "limits"
                                | "looks" | "news" | "popups" | "popup"
                                | "inbox" | "tasks" | "task"
                                | "side"
                                | "side_set"
                                | "panes"
                                | "save_panes"
                                | "pane_action"
                                | "actions"
                                | "do"
                        ) || side::enabled()
                    })
                    .map(|s| s.to_string())
                    .collect(),
                version: VERSION,
            },
            Command::Message { target, text } => {
                if text.trim().is_empty()
                    || text.len() > 65536
                    || text.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\t'))
                {
                    return Err("Expected a plain text message".into());
                }
                let (_, pane) = recipients(self.root.to_str().ok_or("Invalid root")?)
                    .into_iter()
                    .find(|(p, _)| p == &target)
                    .ok_or("Agent target changed")?;
                crate::sub::tell(&pane, &text)?;
                Reply::Accepted
            }
            Command::Repository { action } => match action {
                Repository::List => Reply::Workflows(factory::list(&self.root)?),
                Repository::Preview {
                    workflow,
                    origin,
                    input,
                } => {
                    let w = factory::list(&self.root)?
                        .workflows
                        .into_iter()
                        .find(|w| w.id == workflow && w.origin == origin)
                        .ok_or("Unknown workflow")?;
                    Reply::Setup(Box::new(factory::preview(&self.root, &w, &input)?))
                }
                Repository::Start {
                    preview,
                    origin_thread,
                } => Reply::Run(Box::new(factory::start_from(
                    &self.root,
                    &preview,
                    origin_thread,
                )?)),
                Repository::Stop { run } => Reply::Run(Box::new(factory::stop(&self.root, &run)?)),
            },
            Command::Files => Reply::Files(if crate::notes::repo_dir_in(&self.root).is_some() {
                crate::alone::checkout_files(&self.root)?
            } else {
                crate::alone::files_under(&self.root)
            }),
            Command::Sync { cursor } => Reply::Changes(Box::new(self.sync(cursor)?)),
            Command::Thread { agent, id, cwd } => {
                if !session::project_checkouts(self.root.to_str().ok_or("Invalid root")?)
                    .iter()
                    .any(|(p, _)| p == &cwd)
                {
                    return Err("Unknown checkout".into());
                }
                let c = readers::list(&agent, std::slice::from_ref(&cwd))
                    .into_iter()
                    .find(|c| c.id == id && c.agent == agent && c.cwd == cwd)
                    .ok_or("Unknown thread")?;
                Reply::Turns(readers::read(&c))
            }
            Command::Suggest { revision, words } => Reply::Suggestion(self.suggest(revision, words)?),
            Command::Apply { id } => Reply::Draft(self.apply_suggestion(&id)?),
            Command::Installing { revision } => Reply::Installing(self.registry.installing(revision)?),
            Command::Draft => Reply::Draft(self.registry.draft(None)?),
            Command::Edit { revision, edit } => {
                Reply::Draft(self.registry.draft(Some((revision, edit)))?)
            }
            Command::Simulate {
                revision,
                fields,
                fail,
            } => {
                let d = self.registry.draft(None)?;
                if d.revision != revision {
                    return Err("Draft changed".into());
                }
                Reply::Simulation(d.simulation(fail, fields)?)
            }
            Command::Preview {
                app,
                record,
                factory,
            } => Reply::Preview {
                stamp: self.registry.preview(&app, &record, &factory)?,
            },
            Command::Act { app, action } => Reply::State(self.registry.act(&app, action)?),
            Command::Decide {
                app,
                key,
                pick,
                reason,
            } => Reply::Decision(Box::new(match app {
                Some(id) => self
                    .registry
                    .answer(&id, &key, pick, &reason, factory::Screen::Api)?,
                None => factory::answer(&self.root, &key, pick, &reason, factory::Screen::Api)
                    .map_err(err)?,
            })),
            Command::Link { link, picture } => {
                artifacts::Store::open(&self.root)?.link(&link, picture.as_deref())?;
                Reply::Linked
            }
            Command::Artifact { link } => {
                Reply::Artifact(artifacts::Store::open(&self.root)?.read(&link)?)
            }
            Command::Agent {
                provider,
                model,
                resume,
            } => {
                if !crate::agents::AGENTS.contains(&provider.as_str()) {
                    return Err("Unsupported standalone provider".into());
                }
                let mut home = None;
                let mut _turn = None;
                let thread = resume.clone();
                let resume = if let Some(id) = resume {
                    let cwd = self.root.to_str().ok_or("Invalid directory")?;
                    let mut matches = readers::list(&provider, &[cwd.into()])
                        .into_iter()
                        .filter(|c| c.agent == provider && c.id == id && c.cwd == cwd);
                    let c = matches.next().ok_or("Unknown local conversation")?;
                    if matches.next().is_some() {
                        return Err("Conversation exists in multiple accounts".into());
                    }
                    if !c.account.is_empty() {
                        let variable = match c.agent {
                            "claude" => "CLAUDE_CONFIG_DIR",
                            "codex" => "CODEX_HOME",
                            "pi" => "PI_CODING_AGENT_DIR",
                            _ => return Err("Unexpected provider account".into()),
                        };
                        let (_, dir) = readers::homes(c.agent)
                            .into_iter()
                            .find(|(account, dir)| account == &c.account && c.file.starts_with(dir))
                            .ok_or("Conversation account changed")?;
                        home = Some(format!(
                            "{variable}={}",
                            dir.to_str().ok_or("Invalid account directory")?
                        ));
                    }
                    if provider == "codex" {
                        _turn = Some(crate::mux::resuming(&c, |_| false)?);
                    } else {
                        crate::mux::can_resume(&c, &crate::mux::panes(cwd))?;
                    }
                    readers::resume(&c)
                } else {
                    Vec::new()
                };
                if let Some(model) = &model {
                    if model.is_empty()
                        || model.starts_with('-')
                        || model.len() > 128
                        || model.contains(char::is_whitespace)
                    {
                        return Err("Invalid model".into());
                    }
                    crate::models::allow_with(&crate::models::load()?, &provider, model)?;
                }
                let mut argv = mallee_driver::agents::argv(
                    &provider,
                    model.as_deref().unwrap_or_default(),
                    "",
                    &resume,
                );
                if provider == "codex" {
                    // A blank thread has no rollout to resume. Let the viewer open it on its own server.
                    const VIEW: &str = r#"set -eu
thread=$1; shift
dir=$(mktemp -d /tmp/mallee-view.XXXXXXXX)
sock="unix://$dir/s"
codex app-server --listen "$sock" "$@" </dev/null >"$dir/server.log" 2>&1 &
server=$!
trap 'kill "$server" 2>/dev/null || :; wait "$server" 2>/dev/null || :; rm -f "$dir/s" "$dir/server.log"; rmdir "$dir"' EXIT
trap 'exit 1' HUP INT TERM
n=0
while [ ! -S "$dir/s" ]; do
    if ! kill -0 "$server" 2>/dev/null || [ "$n" -ge 200 ]; then cat "$dir/server.log" >&2; exit 1; fi
    n=$((n+1)); sleep .05
done
if [ -n "$thread" ]; then codex resume --remote "$sock" "$thread"; else codex --remote "$sock"; fi"#;
                    argv = vec!["sh".into(), "-c".into(), VIEW.into(), "sh".into(), thread.unwrap_or_default()];
                    if let Some(model) = model { argv.extend(["-c".into(), format!("model={}", serde_json::json!(model))]); }
                }
                if provider == "opencode" {
                    crate::agents::opencode_ask_allowed(&self.root, &[])?;
                }
                if let Some(home) = home {
                    argv.splice(..0, ["env".into(), home]);
                }
                Reply::Terminal(terminal::launch_as(&self.root, &argv, Some(&provider))?)
            }
            Command::Terminal { action } => match action {
                Terminal::Screen { tab } => Reply::Screen(terminal::screen(&self.root, &tab)?),
                Terminal::Create => Reply::Terminal(terminal::new_tab(&self.root)?),
                Terminal::Launch { argv } => Reply::Terminal(terminal::launch(&self.root, &argv)?),
                Terminal::Attach { tab, cols, rows } => {
                    let connection = crate::local_http::key()?;
                    let pane = terminal::Attachment::open(&self.root, &tab, cols, rows)?;
                    self.panes.insert(connection.clone(), pane);
                    Reply::Attached { connection }
                }
                Terminal::Read {
                    connection,
                    wait_ms,
                } => {
                    let (data, closed) = self
                        .panes
                        .get(&connection)
                        .ok_or("Unknown connection")?
                        .read(wait_ms)?;
                    if closed {
                        self.panes.remove(&connection);
                    }
                    Reply::Output { data, closed }
                }
                Terminal::Write {
                    connection,
                    seq,
                    data,
                } => {
                    self.panes
                        .get_mut(&connection)
                        .ok_or("Unknown connection")?
                        .write(seq, &data)?;
                    Reply::Accepted
                }
                Terminal::Resize {
                    connection,
                    seq,
                    cols,
                    rows,
                } => {
                    self.panes
                        .get_mut(&connection)
                        .ok_or("Unknown connection")?
                        .resize(seq, cols, rows)?;
                    Reply::Accepted
                }
                Terminal::Detach { connection } => {
                    self.panes.remove(&connection).ok_or("Unknown connection")?;
                    Reply::Accepted
                }
                Terminal::Interrupt { tab } => {
                    terminal::interrupt(&self.root, &tab)?;
                    Reply::Terminals(terminal::list(&self.root)?)
                }
                Terminal::Close { tab, sure } => {
                    self.close_terminal(&tab, sure).map_err(err)?;
                    Reply::Terminals(terminal::list(&self.root)?)
                }
                Terminal::Restart { tab } => {
                    terminal::restart(&self.root, &tab)?;
                    Reply::Terminals(terminal::list(&self.root)?)
                }
                Terminal::Terminate { tab } => {
                    terminal::terminate(&self.root, &tab)?;
                    Reply::Terminals(terminal::list(&self.root)?)
                }
            },
        })
    }
    pub fn handle(&mut self, req: Request) -> Response {
        let outcome = if req.version != VERSION {
            Outcome::Error {
                code: "unsupported_version".into(),
                kind: None, undo: None,
                message: format!("Expected version {VERSION}"),
            }
        } else {
            match self.execute(req.command) {
                Ok(reply) => Outcome::Result(reply),
                Err(message) => {
                    let (kind,undo)=failure::describe(&message);
                    Outcome::Error {code:"rejected".into(),message,kind:Some(kind),undo:undo.map(String::from)}
                }
            }
        };
        Response {
            version: VERSION,
            id: Some(req.id),
            outcome,
        }
    }
}
pub fn stdio() -> Result<()> {
    let mut backend = Backend::open(&std::env::current_dir().map_err(err)?)?;
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    let mut bytes = vec![];
    use std::io::Read;
    loop {
        bytes.clear();
        if input
            .by_ref()
            .take(MAX + 1)
            .read_until(b'\n', &mut bytes)
            .map_err(err)?
            == 0
        {
            break;
        }
        if bytes.len() as u64 > MAX {
            return Err("API request exceeds 28 MiB".into());
        }
        let response = match serde_json::from_slice::<Request>(&bytes) {
            Ok(req) => backend.handle(req),
            Err(e) => Response {
                version: VERSION,
                id: serde_json::from_slice::<serde_json::Value>(&bytes)
                    .ok()
                    .and_then(|v| v["id"].as_u64()),
                outcome: Outcome::Error {
                    code: "invalid_request".into(),
                    kind: None, undo: None,
                    message: e.to_string(),
                },
            },
        };
        serde_json::to_writer(&mut output, &response).map_err(err)?;
        output
            .write_all(b"\n")
            .and_then(|_| output.flush())
            .map_err(err)?;
    }
    Ok(())
}
