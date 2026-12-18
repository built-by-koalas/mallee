//! The commands: a worktree's environment shown, made, stopped, taken away, entered and checked;
//! its services, ports, image, tools and dotfiles; in words or as JSON (--json) for what is not
//! Rust.

use crate::{Config, Engine, Env, Worktree, at};
use serde_json::json;
use std::io::{Read, Write};

/// The commands' help, under the name they are run by.
pub fn help(name: &str) -> String {
    format!("\
{name} ready [--compose] [--json]              whether the engine can run containers (--compose: compose)
{name} show [--json]                          the environment: container, image, state, ports, services
{name} describe | ports | services | drift | image [--json]
                                              one of those alone (drift: no longer what the config says;
                                              image --base: the one it is built from, the engine not asked)
{name} up [--recreate] [--json]               made, or started again, as the config says
{name} down | rm [--json]                     stopped; taken away with its private volumes
{name} build [--json]                         the repository's image, built with image_setup
{name} shell | setup [--argv] [--json]        a login shell, or the config's setup, inside on this terminal
{name} exec [--argv] -- <command>…            a command inside on this terminal (--argv: the words, to run there)
{name} check [--json] -- <command>…           a command run inside when it runs, else in the worktree
{name} service start|stop <id> [--json]       a service started or stopped
{name} logs <id> [--lines <n>] [--follow [--argv]] [--json]
{name} wait [--json]                          until autostart services run and declared ports listen
{name} tools [--credentials] [--json]         [tools] files (and logins) carried into the environment's home
{name} dotfiles [--machine] [--json]          [dotfiles] put in place (--machine: only the machine's files)
{name} compose-check [--json]                 whether the compose file is one an environment can be
{name} dial <port>                            a connection to the port inside, on stdin and stdout

-C <worktree>: the worktree, else this folder. --name <n>: its name, which names the container
(mallee-<n>), else its folder's. --repo <dir>: the repository (built images and caches are named for
it), else the worktree. --config <json|file>: [env], [[service]], [tools] and [dotfiles], as JSON
or a TOML or JSON file. --engine <podman|docker|path>: else podman, else docker, on PATH.
--container <c>: a compose service's container an earlier up said.
--on-prefix <json>: the engine on another machine, after that start of a command, a JSON array of
words (mallee-machines prefix <m> --json says it); --dir <path>: the worktree's copy there, which is
mounted; --machine <name>: what it is called.
--json: JSON on stdout, what went wrong as {{\"error\": …}} (exit 2); what it does goes to stderr.")
}

/// A flag's value taken out of the words.
fn flag(args: &mut Vec<String>, name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    let v = args.get(i + 1).cloned();
    args.drain(i..(i + 2).min(args.len()));
    v
}

/// A bare flag taken out of the words: whether it was there.
fn take(args: &mut Vec<String>, name: &str) -> bool {
    let had = args.iter().any(|a| a == name);
    args.retain(|a| a != name);
    had
}

/// The worktree and its environments, as the flags say.
fn open(args: &mut Vec<String>) -> Result<(Env, Worktree), String> {
    let dir = flag(args, "-C").unwrap_or_else(|| ".".into());
    // as given, made absolute: the path it is mounted at is the one mallee knows it by
    let path = std::path::absolute(&dir).map_err(|e| format!("{dir}: {e}"))?;
    let name = flag(args, "--name").unwrap_or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let mut wt = Worktree::here(&path, &name);
    wt.container = flag(args, "--container").filter(|c| !c.is_empty());
    let repo = flag(args, "--repo").map(Into::into).unwrap_or_else(|| path.clone());
    let config = match flag(args, "--config") {
        Some(c) => Config::read(&c)?,
        None => Config::default(),
    };
    let at = match flag(args, "--on-prefix") {
        Some(p) => at::parse(&p)?,
        None => at::At::default(),
    };
    if let Some(there) = flag(args, "--dir") {
        wt.dir = there;
    }
    let machine = flag(args, "--machine").or_else(|| at.target().map(String::from));
    let engine = match flag(args, "--engine") {
        Some(binary) => Engine { binary, at },
        None if at.is_here() => Engine::find()?,
        None => return Err("--engine names the engine on the machine (podman or docker)".into()),
    };
    Ok((Env { engine, machine, repo, config }, wt))
}

/// The commands, as `mallee-env` runs them and others take them up: `name` is what their messages
/// call the command. A command run on this terminal exits as it did.
pub fn run(name: &str, rest: &[String]) -> Result<(), String> {
    let mut args = rest.to_vec();
    let program: Vec<String> = match args.iter().position(|a| a == "--") {
        Some(i) => args.drain(i..).skip(1).collect(),
        None => vec![],
    };
    let as_json = take(&mut args, "--json");
    match go(name, args, program, as_json) {
        // empty: said already (an up's failure, with its environment)
        Err(e) if as_json && !e.is_empty() => {
            print(&json!({"error": e}));
            Err(String::new())
        }
        Err(e) => Err(e),
        Ok(()) => Ok(()),
    }
}

fn print(v: &serde_json::Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

/// A command run on this terminal: its words, or it run and this process exiting as it did.
fn terminal(env: &Env, argv: Result<Vec<String>, String>, words: bool, as_json: bool) -> Result<(), String> {
    let argv = argv?;
    if words {
        if as_json { print(&json!({"argv": argv})) } else { println!("{}", crate::shell_join(&argv)) }
        return Ok(());
    }
    let (_, rest) = argv.split_first().ok_or("nothing to run")?;
    let status = env.engine.command(&rest.iter().map(String::as_str).collect::<Vec<_>>(), true).status().map_err(|e| e.to_string())?;
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

fn go(name: &str, mut args: Vec<String>, program: Vec<String>, as_json: bool) -> Result<(), String> {
    let (env, wt) = open(&mut args)?;
    let words = take(&mut args, "--argv");
    let Some(cmd) = args.first().cloned() else { return Err(help(name)) };
    args.remove(0);
    let done = || if as_json { print(&json!({})) };
    let mut err = std::io::stderr();
    match cmd.as_str() {
        "show" | "snapshot" => {
            let s = env.snapshot(&wt);
            if as_json {
                print(&json!(s));
            } else {
                let e = &s.environment;
                println!("{}  {}  {}  ({})", e.name, e.state.as_deref().unwrap_or("absent"), e.image.reference, e.image.source.as_str());
                if let Some(error) = &e.error {
                    println!("  {error}");
                }
                for p in s.ports.listening.iter().flatten() {
                    println!("  listening {p}");
                }
                for st in &s.services {
                    let health = match st.healthy { Some(true) => " healthy", Some(false) => " unhealthy", None => "" };
                    println!("  {} {}{health}{}", st.id, if st.running { "running" } else { "stopped" }, st.error.as_deref().map(|e| format!(" ({e})")).unwrap_or_default());
                }
            }
        }
        "ready" => {
            match take(&mut args, "--compose") {
                true => env.engine.compose_ready()?,
                false => env.engine.ready()?,
            }
            if as_json { print(&json!({"engine": env.engine.binary})) } else { println!("{}", env.engine.binary) }
        }
        "describe" => print(&json!(env.describe(&wt))),
        "ports" => {
            let p = env.ports(&wt)?;
            if as_json { print(&json!(p)) } else { p.listening.iter().flatten().for_each(|p| println!("{p}")) }
        }
        "services" => {
            let all = env.service_status(&wt);
            if as_json { print(&json!(all)) } else { all.iter().for_each(|s| println!("{} {}", s.id, if s.running { "running" } else { "stopped" })) }
        }
        "drift" => {
            let d = env.drift(&wt)?;
            if as_json { print(&json!({"drift": d})) } else { println!("{}", if d { "changed" } else { "as configured" }) }
        }
        "image" => {
            let i = match (env.compose_image(), take(&mut args, "--base")) {
                (Some(i), _) => i,
                (None, true) => crate::image::discover(&wt.path, env.config.env.image.as_deref()),
                (None, false) => env.image(&wt),
            };
            if as_json { print(&json!(i)) } else { println!("{}  ({})", i.reference, i.source.as_str()) }
        }
        "up" => {
            let recreate = take(&mut args, "--recreate");
            match env.up(&wt, &mut err, recreate, as_json) {
                Ok(e) if as_json => print(&json!(e)),
                Ok(e) => println!("{}  {}  {}", e.name, e.state.as_deref().unwrap_or("absent"), e.image.reference),
                Err(f) if as_json => {
                    print(&json!({"error": f.error, "environment": f.environment}));
                    return Err(String::new());
                }
                Err(f) => return Err(f.error),
            }
        }
        "down" | "stop" => {
            env.down(&wt)?;
            done()
        }
        "rm" | "remove" => {
            env.remove(&wt)?;
            done()
        }
        "build" => {
            let tag = env.build_image(&wt, &mut err)?;
            if as_json { print(&json!({"tag": tag})) } else { println!("{tag}") }
        }
        "shell" => terminal(&env, env.exec_argv(&wt, &env.shell_command()), words, as_json)?,
        "setup" => {
            let setup = env.setup_command()?.to_vec();
            if !words {
                let _ = writeln!(err, "setup: {}", setup.join(" "));
            }
            terminal(&env, env.exec_argv(&wt, &setup), words, as_json)?
        }
        "exec" => {
            if program.is_empty() {
                return Err(format!("{name} exec -- <command>…"));
            }
            terminal(&env, env.exec_argv(&wt, &program), words, as_json)?
        }
        "check" => {
            if program.is_empty() {
                return Err(format!("{name} check -- <command>…"));
            }
            let c = env.check(&wt, &program);
            if as_json {
                print(&json!(c));
            } else {
                print!("{}", c.output);
                std::process::exit(c.exit.clamp(0, 255));
            }
        }
        "service" => {
            let (verb, id) = match &args[..] {
                [verb, id, ..] => (verb.as_str(), id.as_str()),
                _ => return Err(format!("{name} service start|stop <id>")),
            };
            match verb {
                "start" => env.start_service(&wt, id)?,
                "stop" => env.stop_service(&wt, id)?,
                _ => return Err(format!("{name} service start|stop <id>")),
            }
            done()
        }
        "logs" => {
            let lines = flag(&mut args, "--lines").map(|n| n.parse::<usize>().map_err(|e| format!("--lines: {e}"))).transpose()?.unwrap_or(40);
            let follow = take(&mut args, "--follow");
            let id = args.first().ok_or(format!("{name} logs <id>"))?.clone();
            if follow {
                return terminal(&env, env.follow_argv(&wt, &id), words, as_json);
            }
            let log = env.logs(&wt, &id, lines)?;
            if as_json { print(&json!({"log": log})) } else { println!("{log}") }
        }
        "wait" => {
            env.wait(&wt)?;
            done()
        }
        "tools" => {
            let credentials = take(&mut args, "--credentials");
            env.carry_tools(&wt, &env.config.tools, credentials, &mut err)?;
            done()
        }
        "dotfiles" => {
            if take(&mut args, "--machine") {
                env.copy_machine_dotfiles(&mut err)?;
            } else {
                env.apply_dotfiles(&wt, &mut err)?;
            }
            done()
        }
        "compose-check" => {
            env.config.env.compose.validate()?;
            env.check_compose(&wt)?;
            done()
        }
        "dial" => {
            let port: u16 = args.first().ok_or(format!("{name} dial <port>"))?.parse().map_err(|e| format!("a port: {e}"))?;
            let name = env.running(&wt)?;
            let mut conn = env.engine.dial(&name, port)?;
            let (Some(mut to), Some(mut from)) = (conn.stdin.take(), conn.stdout.take()) else { return Err("no connection".into()) };
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut std::io::stdin(), &mut to);
            });
            let mut buf = [0u8; 65536];
            let mut out = std::io::stdout();
            while let Ok(n) = from.read(&mut buf) {
                if n == 0 || out.write_all(&buf[..n]).and_then(|_| out.flush()).is_err() {
                    break;
                }
            }
            let _ = conn.kill();
            let _ = conn.wait();
        }
        _ => return Err(help(name)),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_taken_out_of_the_words() {
        let mut args: Vec<String> = ["up", "--name", "k", "--recreate"].map(String::from).to_vec();
        assert_eq!(flag(&mut args, "--name").as_deref(), Some("k"));
        assert!(take(&mut args, "--recreate"));
        assert_eq!(args, ["up"]);
    }
}
