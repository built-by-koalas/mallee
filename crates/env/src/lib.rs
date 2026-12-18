//! mallee-env: a worktree's environment the way mallee keeps them, for Mallee and anything else
//! that runs one. A worktree's environment is a container of its own, `mallee-<name>`, on podman or
//! docker (or a compose file's service), mounting the worktree at its own path: its image (the
//! config's, its devcontainer's, its stack's, or one built with `image_setup`), private volumes
//! for paths only the container keeps, cache volumes the repository's worktrees share, services
//! kept running inside, the ports they listen on, tools and dotfiles carried in, and whether the
//! container still is what the config says (a fingerprint in its label).
//!
//! Here, or on another machine through a prefix (`at`): the engine runs there and the worktree is
//! mounted from its copy there (`Worktree::dir`); keeping that copy in step is the caller's.

pub mod at;
pub mod cli;
pub mod config;
pub mod dial;
pub mod engine;
pub mod image;
pub mod service;
mod tools;

pub use config::{Compose, Config, Dotfiles, Restart, Service, Settings, Tools};
pub use engine::Engine;
pub use image::{Image, Source};
pub use service::Status;

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The label that names a container's worktree.
pub const LABEL: &str = "dev.mallee.worktree";
/// The label that keeps the fingerprint of what a container was made from.
pub const CONFIG_LABEL: &str = "dev.mallee.config";

/// The worktree an environment is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// on this computer: where its files are read (image, globs, compose file)
    pub path: PathBuf,
    /// mallee's name for it, which names its container
    pub name: String,
    /// where the engine mounts it: its path here, its copy on another machine
    pub dir: String,
    /// a compose service's container, as an earlier `up` found it
    pub container: Option<String>,
}

impl Worktree {
    /// A worktree on this computer.
    pub fn here(path: &Path, name: &str) -> Worktree {
        Worktree { path: path.into(), name: name.into(), dir: path.to_string_lossy().into_owned(), container: None }
    }
}

/// Environments: an engine (and where it runs), the repository, and the config.
#[derive(Debug, Clone)]
pub struct Env {
    pub engine: Engine,
    /// what the machine the engine runs on is called; None here
    pub machine: Option<String>,
    /// the repository's main checkout: built images and caches are named for it
    pub repo: PathBuf,
    pub config: Config,
}

/// An environment as it stands.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Environment {
    pub worktree: PathBuf,
    pub name: String,
    pub container: String,
    pub image: Image,
    /// the engine's word (running, exited, …); None when there is no container
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// the ports listened on inside, when it runs (forwarded ones left out)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listening: Option<Vec<u16>>,
    /// "local", or the machine's name
    pub machine: String,
    /// why the engine could not say
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The ports: listened on (when it runs), declared, and the one a browser opens.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Ports {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listening: Option<Vec<u16>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub declared: Vec<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u16>,
}

/// Everything at once, each engine question asked once: the environment, its ports and its
/// services, what failed of each said by each.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Snapshot {
    #[serde(flatten)]
    pub environment: Environment,
    pub ports: Ports,
    pub services: Vec<Status>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ports_error: Option<String>,
}

/// An `up` that failed: why, and the environment as it stands when it got far enough to have one.
#[derive(Debug, Clone, PartialEq)]
pub struct Failed {
    pub environment: Option<Box<Environment>>,
    pub error: String,
}

impl From<String> for Failed {
    fn from(error: String) -> Failed {
        Failed { environment: None, error }
    }
}

/// A command run to check the worktree: how it exited, what it printed, and where it ran.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Check {
    pub exit: i32,
    pub output: String,
    #[serde(rename = "where")]
    pub place: String,
}

/// A compose project's service, as the environment.
#[derive(Debug, Clone, PartialEq)]
struct ComposeEnv {
    project: String,
    file: String,
    service: String,
    container: String,
}

const LOGIN_SHELL: [&str; 3] = ["/bin/sh", "-lc", "exec ${SHELL:-/bin/bash} -l"];

impl Env {
    fn remote(&self) -> bool {
        !self.engine.at.is_here()
    }

    /// The machine as messages name it.
    fn machine_name(&self) -> String {
        match (&self.machine, self.engine.at.target()) {
            (Some(m), _) => m.clone(),
            (None, Some(t)) => t.into(),
            (None, None) => "this computer".into(),
        }
    }

    fn compose(&self) -> Option<&str> {
        self.config.env.compose.file.as_deref().filter(|f| !f.is_empty())
    }

    /// The container a worktree's environment is: `mallee-<name>`, or its compose service's.
    pub fn container_name(&self, wt: &Worktree) -> String {
        let base = container_name(&sanitise(&wt.name));
        match (self.compose(), &wt.container) {
            (None, _) => base,
            (Some(_), Some(c)) if !c.is_empty() => c.clone(),
            (Some(_), _) => format!("{base}-{}-1", self.config.env.compose.service_name()),
        }
    }

    /// The services: the config's, and a forwarder for each host port.
    pub fn services(&self) -> Vec<Service> {
        let mut all = self.config.service.clone();
        all.extend(self.config.env.host_ports.iter().map(|p| service::host_forward(*p)));
        all
    }

    /// The image the worktree's container runs: the one built from it when there is one.
    pub fn image(&self, wt: &Worktree) -> Image {
        let base = image::discover(&wt.path, self.config.env.image.as_deref());
        if self.config.env.image_setup.is_empty() {
            return base;
        }
        let tag = image::built_tag(&self.repo, &base.reference, &self.config.env.image_setup);
        match self.engine.has_image(&tag) {
            true => Image { reference: tag, source: Source::Built },
            false => base,
        }
    }

    fn compose_image(&self) -> Option<Image> {
        self.compose().map(|f| Image { reference: f.into(), source: Source::Compose })
    }

    /// Everything about it, each engine question asked once.
    pub fn snapshot(&self, wt: &Worktree) -> Snapshot {
        let (environment, ports_error) = self.describe_with(wt);
        let ports = Ports { listening: environment.listening.clone(), declared: self.config.env.ports.clone(), page: self.config.env.page };
        let services = self.statuses(wt, &environment.container, environment.state.as_deref() == Some("running"));
        Snapshot { environment, ports, services, ports_error }
    }

    /// The environment as it stands.
    pub fn describe(&self, wt: &Worktree) -> Environment {
        self.describe_with(wt).0
    }

    fn describe_with(&self, wt: &Worktree) -> (Environment, Option<String>) {
        let container = self.container_name(wt);
        let mut e = Environment {
            worktree: wt.path.clone(),
            name: wt.name.clone(),
            image: self.compose_image().unwrap_or_else(|| self.image(wt)),
            state: self.engine.state(&container),
            container,
            listening: None,
            machine: self.machine.clone().unwrap_or_else(|| "local".into()),
            error: None,
        };
        if e.state.is_none() {
            e.error = self.engine.ready().err();
        }
        if e.state.as_deref() == Some("running") {
            match self.engine.listening(&e.container) {
                Ok(ports) => e.listening = Some(self.config.env.without_forwarded(ports)),
                Err(err) => return (e, Some(err)),
            }
        }
        (e, None)
    }

    /// The environment made, or started again, as the config says: its image pulled, its
    /// volumes, setup on a fresh one, autostart services started. What it does is said to `out`.
    /// With `recreate`, the container (or compose project) is made anew, its volumes kept; without,
    /// a config it no longer matches is said. Its setup runs on this terminal, what it prints to
    /// stdout unless `quiet_stdout`, where it goes to stderr.
    pub fn up(&self, wt: &Worktree, out: &mut dyn Write, recreate: bool, quiet_stdout: bool) -> Result<Environment, Failed> {
        self.engine.ready()?;
        let mut wt = wt.clone();
        let mut name = self.container_name(&wt);
        let mut compose = self.compose_for(&wt)?;
        let mut image = None;
        match &compose {
            Some(c) => {
                name = c.container.clone();
                wt.container = Some(name.clone());
            }
            None => image = Some(self.image(&wt)),
        }
        let described = |wt: &Worktree, error: String| Failed { environment: Some(Box::new(self.describe(wt))), error };
        let mut state = self.engine.state(&name);
        let changed = match &image {
            Some(i) => self.drifted(&wt, i, state.is_some()).map_err(|e| described(&wt, format!("read the environment's configuration: {e}")))?,
            None => false,
        };
        if recreate && let Some(c) = &compose {
            let _ = writeln!(out, "recreating {}; compose volumes and sync are kept", wt.name);
            self.engine.compose_remove(&wt.dir, &c.project, &c.file).map_err(|e| described(&wt, e))?;
            state = None;
        } else if recreate && state.is_some() {
            let _ = writeln!(out, "recreating {}; its volumes and sync are kept", wt.name);
            self.engine.remove(&name).map_err(|e| described(&wt, e))?;
            state = None;
        } else if changed {
            let _ = writeln!(out, "⚠ environment configuration changed — `mallee env up --recreate {}` applies it", wt.name);
        }
        let fresh = state.is_none();
        if let Some(i) = image.as_ref().filter(|i| fresh && !self.engine.has_image(&i.reference)) {
            let _ = writeln!(out, "pulling {} ({})", i.reference, i.source.as_str());
            self.engine.pull(&i.reference)?;
        }
        match (&mut compose, &image) {
            (Some(c), _) => {
                self.engine.compose_up(&wt.dir, &c.project, &c.file)?;
                let id = self.engine.compose_id(&wt.dir, &c.project, &c.file, &c.service)?.ok_or_else(|| format!("compose service {} did not create a container", c.service))?;
                c.container = id.clone();
                name = id.clone();
                wt.container = Some(id);
            }
            (None, Some(i)) => {
                let mut volumes = self.private_volumes(&wt, &name);
                let (caches, not_absolute) = self.cache_volumes();
                for dir in not_absolute {
                    let _ = writeln!(out, "⚠ [env] cache {dir:?} is not an absolute path inside the container — skipped");
                }
                volumes.extend(caches);
                let labels = BTreeMap::from([(LABEL.to_string(), wt.name.clone()), (CONFIG_LABEL.to_string(), self.fingerprint(&wt, i))]);
                self.engine.start(&engine::Spec { name: name.clone(), image: i.reference.clone(), mount: wt.dir.clone(), labels, pass: self.config.env.passing(), private: volumes })?;
            }
            (None, None) => unreachable!("an image when there is no compose file"),
        }
        let setup = &self.config.env.setup;
        if fresh && !setup.is_empty() {
            let _ = writeln!(out, "setup: {}", setup.join(" "));
            let done = self.engine.exec_interactive(&name, &wt.dir, setup, quiet_stdout).and_then(|s| if s.success() { Ok(()) } else { Err(engine::exit_text(s)) });
            if let Err(e) = done {
                return Err(described(&wt, format!("setup failed: {e} — the environment is up; `mallee env shell {}` to look", wt.name)));
            }
        }
        if !self.config.env.host_ports.is_empty() && self.engine.exec(&name, &["sh", "-c", "command -v socat >/dev/null"]).is_err() {
            let _ = writeln!(out, "⚠ host_ports needs socat in the image — add it to `image_setup`");
        }
        for problem in self.start_autostart(&wt) {
            let _ = writeln!(out, "⚠ {problem}");
        }
        Ok(self.describe(&wt))
    }

    /// The container (or compose project) stopped.
    pub fn down(&self, wt: &Worktree) -> Result<(), String> {
        match self.compose_for(wt)? {
            Some(c) => self.engine.compose_stop(&wt.dir, &c.project, &c.file),
            None => self.engine.stop(&self.container_name(wt)),
        }
    }

    /// The container (or compose project) and its private volumes taken away; caches are the
    /// repository's, and kept.
    pub fn remove(&self, wt: &Worktree) -> Result<(), String> {
        let name = self.container_name(wt);
        if let Some(c) = self.compose_for(wt)? {
            return self.engine.compose_remove(&wt.dir, &c.project, &c.file);
        }
        let volumes = self.private_volumes(wt, &name);
        self.engine.remove(&name)?;
        self.engine.remove_volumes(&volumes.into_keys().collect::<Vec<_>>());
        Ok(())
    }

    /// The container, when it runs.
    pub fn running(&self, wt: &Worktree) -> Result<String, String> {
        let name = self.container_name(wt);
        match self.engine.state(&name).as_deref() {
            Some("running") => Ok(name),
            _ => Err(format!("{} has no environment running — `mallee env up {}`", wt.name, wt.name)),
        }
    }

    /// The login shell a terminal in the environment opens: the dotfiles' where it has it.
    pub fn shell_command(&self) -> Vec<String> {
        match self.config.dotfiles.shell.as_deref().filter(|s| !s.is_empty()) {
            None => LOGIN_SHELL.map(String::from).to_vec(),
            Some(sh) => vec!["/bin/sh".into(), "-lc".into(), format!("command -v {sh} >/dev/null && exec {sh} -l || exec ${{SHELL:-/bin/bash}} -l")],
        }
    }

    /// The words that run `argv` in the running environment on a terminal, on the machine it
    /// runs on (no prefix).
    pub fn exec_argv(&self, wt: &Worktree, argv: &[String]) -> Result<Vec<String>, String> {
        let name = self.running(wt)?;
        Ok(self.engine.exec_argv(&name, &wt.dir, argv))
    }

    /// `argv` run in the running environment on this terminal: how it ended.
    pub fn exec(&self, wt: &Worktree, argv: &[String]) -> Result<std::process::ExitStatus, String> {
        let name = self.running(wt)?;
        self.engine.exec_interactive(&name, &wt.dir, argv, false)
    }

    /// The setup command, checked there is one.
    pub fn setup_command(&self) -> Result<&[String], String> {
        match self.config.env.setup.as_slice() {
            [] => Err("no environment setup is configured — `[env] setup = [...]` in `mallee config` names it".into()),
            setup => Ok(setup),
        }
    }

    /// The ports: listened on (when it runs), declared, the page.
    pub fn ports(&self, wt: &Worktree) -> Result<Ports, String> {
        let mut ports = Ports { listening: None, declared: self.config.env.ports.clone(), page: self.config.env.page };
        let name = self.container_name(wt);
        if self.engine.state(&name).as_deref() == Some("running") {
            ports.listening = Some(self.config.env.without_forwarded(self.engine.listening(&name)?));
        }
        Ok(ports)
    }

    /// `argv` run to check the worktree: in the environment when it runs, else in the worktree.
    pub fn check(&self, wt: &Worktree, argv: &[String]) -> Check {
        let name = self.container_name(wt);
        if self.engine.state(&name).as_deref() != Some("running") {
            return check_here(wt, argv);
        }
        let (exit, output) = self.engine.exec_status(&name, &wt.dir, &["sh".into(), "-c".into(), shell_join(argv)]);
        Check { exit, output, place: format!("inside {}", wt.name) }
    }

    /// Whether the compose file and service are ones mallee can run.
    pub fn check_compose(&self, wt: &Worktree) -> Result<(), String> {
        self.compose_for(wt).map(drop)
    }

    fn compose_for(&self, wt: &Worktree) -> Result<Option<ComposeEnv>, String> {
        let Some(file) = self.compose() else { return Ok(None) };
        let project = container_name(&sanitise(&wt.name));
        let file = join(&wt.dir, file);
        let config = self.engine.compose_config(&wt.dir, &project, &file).map_err(|e| format!("read {file}: {e}"))?;
        let service = self.config.env.compose.service_name().to_string();
        let Some(selected) = config.services.get(&service) else {
            let available: Vec<&str> = config.services.keys().map(String::as_str).collect();
            return Err(format!("compose service {service:?} is not in {file}; available: {}", available.join(", ")));
        };
        for (name, s) in &config.services {
            if !s.ports.is_empty() {
                return Err(format!("compose service {name} publishes host ports; use `expose` so environments cannot collide"));
            }
            if s.network_mode == "host" {
                return Err(format!("compose service {name} uses the host network; use an isolated compose network"));
            }
        }
        let mut container = match selected.container_name.as_str() {
            "" => format!("{project}-{service}-1"),
            c => c.to_string(),
        };
        if let Some(id) = self.engine.compose_id(&wt.dir, &project, &file, &service)? {
            container = id;
        }
        Ok(Some(ComposeEnv { project, file, service, container }))
    }

    /// The image of the repository's own, built from the worktree's with `image_setup`: its tag.
    pub fn build_image(&self, wt: &Worktree, out: &mut dyn Write) -> Result<String, String> {
        let setup = &self.config.env.image_setup;
        if setup.is_empty() {
            return Err("nothing to build — `[env] image_setup` is what describes the machine".into());
        }
        self.engine.ready()?;
        let base = image::discover(&wt.path, self.config.env.image.as_deref());
        let tag = image::built_tag(&self.repo, &base.reference, setup);
        if self.engine.has_image(&tag) {
            let _ = writeln!(out, "{tag} is already built on {}", self.machine_name());
            return Ok(tag);
        }
        if !self.engine.has_image(&base.reference) {
            self.engine.pull(&base.reference)?;
        }
        let _ = writeln!(out, "building {tag} on {} from {}", self.machine_name(), base.reference);
        self.engine.build(&tag, &image::containerfile(&base.reference, setup))?;
        Ok(tag)
    }

    /// What the container was made from, as its config label keeps it: the image, setup,
    /// volumes, passed variables and services.
    pub fn fingerprint(&self, wt: &Worktree, image: &Image) -> String {
        #[derive(Serialize)]
        struct Payload<'a> {
            image: &'a str,
            #[serde(skip_serializing_if = "<[String]>::is_empty")]
            setup: &'a [String],
            #[serde(skip_serializing_if = "BTreeMap::is_empty")]
            volumes: BTreeMap<String, String>,
            #[serde(skip_serializing_if = "BTreeMap::is_empty")]
            pass: BTreeMap<String, String>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            services: Vec<Service>,
        }
        let mut volumes = self.private_volumes(wt, &self.container_name(wt));
        volumes.extend(self.cache_volumes().0);
        let payload = Payload { image: &image.reference, setup: &self.config.env.setup, volumes, pass: self.config.env.passing(), services: self.services() };
        let json = go_json(&serde_json::to_string(&payload).unwrap_or_default());
        Sha256::digest(json).iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Whether the container is no longer what the config says (never for compose, nor when
    /// there is no container).
    pub fn drift(&self, wt: &Worktree) -> Result<bool, String> {
        if self.compose().is_some() {
            return Ok(false);
        }
        let there = self.engine.state(&self.container_name(wt)).is_some();
        self.drifted(wt, &self.image(wt), there)
    }

    fn drifted(&self, wt: &Worktree, image: &Image, there: bool) -> Result<bool, String> {
        if self.compose().is_some() || !there {
            return Ok(false);
        }
        let recorded = self.engine.label(&self.container_name(wt), CONFIG_LABEL)?;
        Ok(recorded != self.fingerprint(wt, image))
    }

    fn private_volumes(&self, wt: &Worktree, container: &str) -> BTreeMap<String, String> {
        let mut volumes = BTreeMap::new();
        for pattern in &self.config.env.container_only {
            for rel in relative_matches(&wt.path, pattern) {
                volumes.insert(volume_for(container, &rel), join(&wt.dir, &rel));
            }
        }
        volumes
    }

    /// The repository's cache volumes (name → path inside), and the configured paths that are
    /// not absolute.
    fn cache_volumes(&self) -> (BTreeMap<String, String>, Vec<String>) {
        let repo = sanitise(&base(&self.repo));
        let mut volumes = BTreeMap::new();
        let mut not_absolute = vec![];
        for dir in &self.config.env.cache {
            let at = clean(dir);
            match at.strip_prefix('/') {
                Some(inside) => volumes.insert(format!("mallee-cache-{repo}-{}", sanitise(inside)), at.clone()),
                None => {
                    not_absolute.push(dir.clone());
                    continue;
                }
            };
        }
        (volumes, not_absolute)
    }

    /// A service started, unless it runs.
    pub fn start_service(&self, wt: &Worktree, id: &str) -> Result<(), String> {
        let service = self.services().into_iter().find(|s| s.id == id).ok_or_else(|| format!("no service called {id:?} — `mallee env service` lists them"))?;
        let name = self.running(wt)?;
        if self.service_running(&name, id).unwrap_or(false) {
            return Ok(());
        }
        service.validate()?;
        self.engine.exec_detached(&name, &wt.dir, &["sh".into(), "-c".into(), service.script()])
    }

    /// A service stopped; nothing when the environment does not run.
    pub fn stop_service(&self, wt: &Worktree, id: &str) -> Result<(), String> {
        let Ok(name) = self.running(wt) else { return Ok(()) };
        let pid = service::pid_file(id);
        self.engine.exec(&name, &["sh", "-c", &format!("[ -f {pid} ] && kill $(cat {pid}) 2>/dev/null; rm -f {pid}; true")]).map(drop)
    }

    /// The last `lines` of a service's log.
    pub fn logs(&self, wt: &Worktree, id: &str, lines: usize) -> Result<String, String> {
        let name = self.running(wt)?;
        let log = service::log_file(id);
        let nothing = shell_join(&[format!("({id} has printed nothing)")]);
        self.engine.exec(&name, &["sh", "-c", &format!("if [ -s {log} ]; then tail -n {lines} {log}; else printf '%s\\n' {nothing}; fi")])
    }

    /// What follows a service's log: the words for a terminal there.
    pub fn follow_argv(&self, wt: &Worktree, id: &str) -> Result<Vec<String>, String> {
        self.exec_argv(wt, &["tail".into(), "-n".into(), "40".into(), "-f".into(), service::log_path(id)])
    }

    fn service_running(&self, container: &str, id: &str) -> Result<bool, String> {
        let pid = service::pid_file(id);
        let out = self.engine.exec(container, &["sh", "-c", &format!("[ -f {pid} ] && kill -0 $(cat {pid}) 2>/dev/null && echo yes || echo no")])?;
        Ok(out.trim() == "yes")
    }

    /// How each service stands, by id.
    pub fn service_status(&self, wt: &Worktree) -> Vec<Status> {
        let name = self.container_name(wt);
        let up = self.engine.state(&name).as_deref() == Some("running");
        self.statuses(wt, &name, up)
    }

    fn statuses(&self, wt: &Worktree, name: &str, up: bool) -> Vec<Status> {
        let mut statuses: Vec<Status> = self
            .services()
            .into_iter()
            .map(|s| {
                let mut status = Status { id: s.id.clone(), run: s.run.clone(), ..Status::default() };
                if !up {
                    return status;
                }
                match self.service_running(name, &s.id) {
                    Err(e) => status.error = Some(e),
                    Ok(running) => status.running = running,
                }
                if status.running && !s.health.is_empty() {
                    let (exit, output) = self.engine.exec_status(name, &wt.dir, &["sh".into(), "-c".into(), shell_join(&s.health)]);
                    if exit < 0 {
                        let said = output.trim();
                        status.error = Some(if said.is_empty() { format!("health check for {} did not complete", s.id) } else { said.into() });
                    } else {
                        status.healthy = Some(exit == 0);
                    }
                }
                status
            })
            .collect();
        statuses.sort_by(|a, b| a.id.cmp(&b.id));
        statuses
    }

    /// The autostart services started: what failed of them.
    pub fn start_autostart(&self, wt: &Worktree) -> Vec<String> {
        self.services().iter().filter(|s| s.autostart).filter_map(|s| self.start_service(wt, &s.id).err().map(|e| format!("{}: {e}", s.id))).collect()
    }

    /// Until the autostart services run (and answer) and the declared ports are listened on:
    /// a minute, or the longest grace of an autostart service.
    pub fn wait(&self, wt: &Worktree) -> Result<(), String> {
        let grace = self.services().iter().filter(|s| s.autostart).map(|s| s.grace).max().unwrap_or(0);
        let timeout = Duration::from_secs(60.max(grace as u64));
        let deadline = Instant::now() + timeout;
        loop {
            let pending = self.unready(wt)?;
            if pending.is_empty() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("environment not ready after {}: {}", go_duration(timeout), pending.join(", ")));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn unready(&self, wt: &Worktree) -> Result<Vec<String>, String> {
        let mut pending = vec![];
        let autostart: Vec<String> = self.services().into_iter().filter(|s| s.autostart).map(|s| s.id).collect();
        if !autostart.is_empty() {
            for s in self.service_status(wt).into_iter().filter(|s| autostart.contains(&s.id)) {
                match (&s.error, s.running, s.healthy) {
                    (Some(e), _, _) => pending.push(format!("{} ({e})", s.id)),
                    (None, false, _) => pending.push(format!("{} (not running)", s.id)),
                    (None, true, Some(false)) => pending.push(format!("{} (unhealthy)", s.id)),
                    _ => {}
                }
            }
        }
        if !self.config.env.ports.is_empty() {
            let listening = self.ports(wt)?.listening.unwrap_or_default();
            pending.extend(self.config.env.ports.iter().filter(|p| !listening.contains(p)).map(|p| format!("port {p}")));
        }
        Ok(pending)
    }
}

impl Source {
    /// What it is called.
    pub fn as_str(&self) -> &'static str {
        match self {
            Source::Devcontainer => "devcontainer.json",
            Source::Config => "[env] image",
            Source::Stack => "detected stack",
            Source::Default => "default base",
            Source::Built => "built by `mallee env image`",
            Source::Compose => "compose file",
        }
    }
}

/// `argv` run in the worktree on this computer: how it exited (127 when it did not start) and
/// what it printed.
pub fn check_here(wt: &Worktree, argv: &[String]) -> Check {
    let place = "in the worktree".to_string();
    let Some((program, args)) = argv.split_first() else { return Check { exit: 127, output: String::new(), place } };
    let mut c = std::process::Command::new(program);
    c.args(args).current_dir(&wt.path);
    match engine::combined(c) {
        None => Check { exit: 127, output: String::new(), place },
        Some((0, output)) => Check { exit: 0, output: output.trim().into(), place },
        Some((exit, output)) => Check { exit, output, place },
    }
}

/// A path's last element, as Go's filepath.Base says it: `.` for none, `/` for the root.
pub(crate) fn base(path: &Path) -> String {
    let s = path.to_string_lossy();
    match s.trim_end_matches('/') {
        "" if s.is_empty() => ".".into(),
        "" => "/".into(),
        t => t.rsplit('/').next().unwrap_or(t).into(),
    }
}

/// The container named for a worktree.
pub fn container_name(worktree: &str) -> String {
    format!("mallee-{worktree}")
}

/// A name made of what a container's may hold: letters, digits, `-` and `_`; the rest `-`.
pub fn sanitise(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect()
}

/// Words quoted, each, for a POSIX shell.
pub fn shell_join(argv: &[String]) -> String {
    argv.iter().map(|a| format!("'{}'", a.replace('\'', r"'\''"))).collect::<Vec<_>>().join(" ")
}

/// A slash path made plain, as Go's path.Clean: no `.`, `..` taken back, no doubled or trailing
/// slash.
pub(crate) fn clean(path: &str) -> String {
    let rooted = path.starts_with('/');
    let mut parts: Vec<&str> = vec![];
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|p| *p != "..") => {
                parts.pop();
            }
            ".." if rooted => {}
            p => parts.push(p),
        }
    }
    match (rooted, parts.join("/")) {
        (true, joined) => format!("/{joined}"),
        (false, joined) if joined.is_empty() => ".".into(),
        (false, joined) => joined,
    }
}

/// A slash path joined, as Go's path.Join.
fn join(dir: &str, rel: &str) -> String {
    clean(&format!("{dir}/{rel}"))
}

/// A pattern's matches under `root`, relative to it; a path with no glob in it, as it is.
fn relative_matches(root: &Path, pattern: &str) -> Vec<String> {
    if !pattern.contains(['*', '?', '[']) {
        return vec![pattern.to_string()];
    }
    let Ok(found) = glob::glob(&root.join(pattern).to_string_lossy()) else { return vec![] };
    found.flatten().filter_map(|m| m.strip_prefix(root).ok().map(|r| r.to_string_lossy().into_owned())).collect()
}

fn volume_for(container: &str, rel: &str) -> String {
    format!("{container}-{}", rel.replace(['/', '.', '_'], "-"))
}

/// JSON as Go's encoding/json writes it: <, > and & escaped (they are only ever in strings).
fn go_json(json: &str) -> String {
    json.replace('<', "\\u003c").replace('>', "\\u003e").replace('&', "\\u0026").replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029")
}

/// A whole number of seconds as Go says a duration (`1m0s`, `1m30s`, `45s`).
fn go_duration(d: Duration) -> String {
    let (m, s) = (d.as_secs() / 60, d.as_secs() % 60);
    if m == 0 { format!("{s}s") } else { format!("{m}m{s}s") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(config: Config) -> Env {
        Env { engine: Engine { binary: "podman".into(), at: at::At::default() }, machine: None, repo: "/src/my shop".into(), config }
    }

    #[test]
    fn names_paths_and_json_as_mallee_says_them() {
        assert_eq!(container_name(&sanitise("bondi.2/x")), "mallee-bondi-2-x");
        assert_eq!(clean("/root/.cache/"), "/root/.cache");
        assert_eq!(clean("a/../../b/./c//"), "../b/c");
        assert_eq!(clean("/../x"), "/x");
        assert_eq!(join("/src/shop.k", "node_modules"), "/src/shop.k/node_modules");
        assert_eq!(volume_for("mallee-k", "web/node_modules/.cache_x"), "mallee-k-web-node-modules--cache-x");
        assert_eq!(go_json(r#"{"a":"<&>"}"#), r#"{"a":"\u003c\u0026\u003e"}"#);
        assert_eq!(go_duration(Duration::from_secs(60)), "1m0s");
        assert_eq!(go_duration(Duration::from_secs(90)), "1m30s");
        assert_eq!((base(Path::new("")), base(Path::new("/")), base(Path::new("/src/shop/"))), (".".into(), "/".into(), "shop".into()));
    }

    #[test]
    fn caches_are_the_repositorys_and_private_volumes_the_containers() {
        let mut c = Config::default();
        c.env.cache = vec!["/root/.cache/go-build/".into(), "relative".into()];
        c.env.container_only = vec!["node_modules".into()];
        let e = env(c);
        let (caches, not_absolute) = e.cache_volumes();
        assert_eq!(caches, BTreeMap::from([("mallee-cache-my-shop-root--cache-go-build".to_string(), "/root/.cache/go-build".to_string())]));
        assert_eq!(not_absolute, ["relative"]);
        let wt = Worktree { path: "/src/shop.k".into(), name: "k".into(), dir: "/home/me/.mallee/shop/k".into(), container: None };
        assert_eq!(e.private_volumes(&wt, "mallee-k"), BTreeMap::from([("mallee-k-node-modules".to_string(), "/home/me/.mallee/shop/k/node_modules".to_string())]));
    }

    #[test]
    fn a_compose_service_names_the_container_by_what_up_found() {
        let mut c = Config::default();
        c.env.compose.file = Some("compose.yaml".into());
        let e = env(c);
        let mut wt = Worktree::here(Path::new("/src/shop.k"), "k");
        assert_eq!(e.container_name(&wt), "mallee-k-app-1");
        wt.container = Some("abc123".into());
        assert_eq!(e.container_name(&wt), "abc123");
        assert_eq!(env(Config::default()).container_name(&wt), "mallee-k");
    }
}
