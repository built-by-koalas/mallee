//! The worktree filter on real repositories: which worktree an agent is in, the picker's rows, and what one shows.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use mallee::places::{Machine, Worktree};
use mallee::sub::State::{self, *};
use mallee::worktrees::{Agent, Entry, Key, Why, entries, matches, shown};
use mallee::{alone, session};
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(dir: &Path, args: &[&str]) {
    let id = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
    let out = Command::new("git").arg("-C").arg(dir).args(id).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A repository `garden` in a folder of its own.
fn garden() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("garden");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["commit", "-q", "--allow-empty", "-m", "one"]);
    (temp, root)
}

/// This machine as the apps read it, but for its agents' panes: no tmux is asked.
fn here(root: &Path) -> Machine {
    let root = root.to_str().unwrap();
    let worktrees = session::project_checkouts(root).iter().map(|(path, _)| alone::checkout_status(root, path).unwrap()).collect();
    Machine { worktrees, ..Default::default() }
}

fn machine(name: &str, answers: bool, trees: &[(&str, &str)]) -> Machine {
    let tree = |(path, branch): &(&str, &str)| Worktree {
        name: path.rsplit('.').next().unwrap().into(), path: path.to_string(), branch: branch.to_string(), machine: name.into(), ..Default::default()
    };
    Machine { name: name.into(), answers: Some(answers), worktrees: trees.iter().map(tree).collect(), ..Default::default() }
}

fn agent(id: &str, parent: &str, at: &Key, state: State) -> Agent {
    let parent = (!parent.is_empty()).then(|| parent.to_owned());
    Agent { id: id.into(), parent, agent: "claude".into(), at: Some(at.clone()), state, live: true, ..Default::default() }
}

fn key(machine: &str, path: impl AsRef<Path>) -> Key {
    Key { machine: machine.into(), path: path.as_ref().to_str().unwrap().into() }
}

fn named<'a>(all: &'a [Entry], name: &str) -> &'a Entry {
    all.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("no {name}"))
}

/// The names alone leave out what costs a git call for each worktree, and nothing the picker shows.
#[test]
fn the_names_alone_are_the_same_worktrees() {
    let (_temp, root) = garden();
    git(&root, &["worktree", "add", "-q", "-b", "seeds", "../garden.seeds"]);
    git(&root, &["worktree", "add", "-q", "--detach", "../garden.wall"]);
    std::fs::write(root.join(".git/worktrees/garden.seeds/mallee-label"), "Seeds").unwrap();
    std::fs::write(root.join("new"), "x").unwrap();
    let mut full = here(&root).worktrees;
    assert!(full.iter().any(|w| w.dirty));
    for w in &mut full { (w.dirty, w.changed, w.added, w.deleted, w.ahead) = (false, 0, 0, 0, 0); }
    let mut names = alone::worktree_names(root.to_str().unwrap());
    for all in [&mut full, &mut names] { all.sort_by(|a, b| a.path.cmp(&b.path)); }
    assert_eq!(names.iter().find_map(|w| w.label.as_deref()), Some("Seeds"));
    assert_eq!(serde_json::to_string(&names).unwrap(), serde_json::to_string(&full).unwrap());
}

#[test]
fn an_agent_is_in_the_innermost_worktree_around_its_folder() {
    let (temp, root) = garden();
    // One inside the main one, one beside it with a name that begins the same, and one an agent made for itself.
    git(&root, &["worktree", "add", "-q", "-b", "seeds", "trees/seeds"]);
    git(&root, &["worktree", "add", "-q", "--detach", "../garden.wall"]);
    git(&root, &["worktree", "add", "-q", "-b", "own", ".claude/worktrees/own"]);
    std::fs::create_dir_all(root.join("trees/seeds/src/deep")).unwrap();
    let link = temp.path().join("link");
    std::os::unix::fs::symlink(root.join("trees/seeds/src"), &link).unwrap();
    // The terminal app's own list has that one too.
    let mut local = here(&root);
    local.worktrees.push(alone::checkout_status(root.to_str().unwrap(), root.join(".claude/worktrees/own").to_str().unwrap()).unwrap());
    let places = [local, machine("box", true, &[("/src/garden", "main"), ("/src/garden/trees/seeds", "seeds")])];

    let of = |machine: &str, folder: &Path| Key::of(machine, folder.to_str().unwrap(), &places);
    let (seeds, wall) = (root.join("trees/seeds"), root.with_file_name("garden.wall"));
    assert_eq!(of("", &root), key("", &root));
    assert_eq!(of("local", &root.join("trees")), key("", &root), "local is this machine");
    assert_eq!(of("", &root.join("trees/seeds/src/deep")), key("", &seeds));
    assert_eq!(of("", &link), key("", &seeds), "through a link");
    assert_eq!(of("", &wall), key("", &wall));
    assert_eq!(of("", &root.join(".claude/worktrees/own")), key("", &root));
    assert_eq!(of("", temp.path()), key("", temp.path()), "in none: its folder");
    // Another machine's paths are its own.
    assert_eq!(of("box", Path::new("/src/garden/trees/seeds/src")), key("box", "/src/garden/trees/seeds"));
    assert_eq!(of("box", Path::new("/src/garden/")), key("box", "/src/garden"));
    assert_eq!(of("box", &seeds.join("src")), key("box", seeds.join("src")));

    let all = entries(&places, &[agent("%1", "", &of("", &link), Working)]);
    let rows: Vec<_> = all.iter().map(|e| (e.name.as_str(), e.branch.as_str(), e.main, e.key.machine.as_str(), e.agents.len())).collect();
    assert_eq!(rows, [
        ("seeds", "seeds", false, "", 1),
        ("garden", "main", true, "", 0),
        ("/src/garden", "main", false, "box", 0),
        ("/src/garden/trees/seeds", "seeds", false, "box", 0),
        ("garden.wall", "", false, "", 0),
    ]);
}

#[test]
fn those_with_agents_come_first_and_typing_finds_by_name_branch_or_machine() {
    let (_temp, root) = garden();
    for (name, branch) in [("arusha", "factory-core"), ("dodoma", "plan-fixes"), ("moshi", "tui-tabs")] {
        git(&root, &["worktree", "add", "-q", "-b", branch, &format!("../garden.{name}")]);
    }
    let mut local = here(&root);
    local.name = "local".into();
    let dodoma = local.worktrees.iter_mut().find(|w| w.branch == "plan-fixes").unwrap();
    dodoma.label = Some("fixes".into());
    let at = |name: &str| key("", root.with_file_name(format!("garden.{name}")));
    let places = [local, machine("box", false, &[("/src/garden.kilwa", "atomic-save")])];
    let ended = Agent { live: false, ..agent("old", "", &at("dodoma"), Done) };
    let all = entries(&places, &[
        agent("%1", "", &at("moshi"), Working),
        agent("%2", "", &at("moshi"), Done),
        agent("%3", "", &at("moshi"), Working),
        agent("%4", "", &at("arusha"), Waiting),
        agent("box:%1", "", &key("box", "/src/garden.kilwa"), Idle),
        ended,
    ]);
    let rows: Vec<_> = all.iter().map(|e| (e.name.as_str(), e.waiting, e.running, e.agents.len(), e.unreachable)).collect();
    assert_eq!(rows, [
        ("garden.arusha", 1, 0, 1, false),
        ("garden.moshi", 0, 2, 3, false),
        ("kilwa", 0, 0, 1, true),
        ("garden", 0, 0, 0, false),
        ("fixes", 0, 0, 0, false),
    ]);
    assert_eq!(all[1].agents, [("claude".into(), Working), ("claude".into(), Done), ("claude".into(), Working)]);
    assert_eq!(all[0].key, at("arusha"), "local is written as no name");

    let found = |typed: &str| all.iter().filter(|e| matches(e, typed)).map(|e| e.name.as_str()).collect::<Vec<_>>();
    assert_eq!(found("ARUSHA"), ["garden.arusha"]);
    assert_eq!(found("tabs"), ["garden.moshi"]);
    assert_eq!(found("box atomic"), ["kilwa"]);
    assert_eq!(found(mallee::places::this_host()).len(), 4);
    assert_eq!(found("").len(), 5);
    assert!(found("nowhere").is_empty());
}

#[test]
fn a_worktree_shows_what_runs_there_and_all_it_started_each_once() {
    let (_temp, root) = garden();
    git(&root, &["worktree", "add", "-q", "-b", "a", "../garden.a"]);
    git(&root, &["worktree", "add", "-q", "-b", "b", "../garden.b"]);
    let places = [here(&root)];
    let [main, a, b] = ["garden", "garden.a", "garden.b"].map(|n| key("", root.with_file_name(n)));
    let agents = [
        agent("lead", "", &a, Working),
        agent("same", "lead", &a, Working),
        agent("away", "lead", &b, Waiting),
        agent("deep", "away", &main, Done),
        agent("lost", "gone", &b, Idle),
        Agent { live: false, ..agent("old", "", &main, Done) },
        agent("x", "y", &main, Idle),
        agent("y", "x", &main, Idle),
    ];
    let ids = |k: &Key| {
        let s = shown(k, &agents);
        (s.agents.iter().map(|(a, why)| (a.id.as_str(), *why)).collect::<Vec<_>>(), s.left_out)
    };
    use Why::{RunsHere, WithParent};
    assert_eq!(ids(&a), (vec![("lead", RunsHere), ("same", RunsHere), ("away", WithParent), ("deep", WithParent)], 3));
    // `away` without its parent, which is elsewhere, but with what it started.
    assert_eq!(ids(&b), (vec![("away", RunsHere), ("deep", WithParent), ("lost", RunsHere)], 4));
    assert_eq!(ids(&main), (vec![("deep", RunsHere), ("old", RunsHere), ("x", RunsHere), ("y", RunsHere)], 4));
    assert_eq!(ids(&key("box", &a.path)), (vec![], 7), "the same folder on another machine");

    // The picker's row has what picking it shows, but for what has ended.
    let all = entries(&places, &agents);
    for e in &all {
        let s = shown(&e.key, &agents);
        let live: Vec<_> = s.agents.iter().filter(|(a, _)| a.live).map(|(a, _)| (a.agent.clone(), a.state)).collect();
        assert_eq!(e.agents, live, "{}", e.name);
        assert_eq!(live.len() + s.left_out, 7);
    }
    assert_eq!((named(&all, "garden.a").waiting, named(&all, "garden.a").running), (1, 2));
}

/// Seventy worktrees and a few hundred agents: quick enough to work out at each key typed, and whichever is picked,
/// everyone who waits is still in what the inbox and the waiting marks are read from.
#[test]
fn seventy_worktrees_with_hundreds_of_agents_are_quick_and_hide_no_question() {
    let (_temp, root) = garden();
    for i in 1..70 {
        git(&root, &["worktree", "add", "-q", "-b", &format!("work-{i}"), &format!("../garden.{i}")]);
    }
    let places = [here(&root)];
    assert_eq!(places[0].worktrees.len(), 70);
    let states = [Working, Waiting, Done, Idle, Failed];
    let agents: Vec<_> = (0..350).map(|i| {
        let folder = format!("{}/src", places[0].worktrees[i * 7 % 70].path);
        let parent = if i % 3 == 0 { String::new() } else { format!("%{}", i - 1) };
        agent(&format!("%{i}"), &parent, &Key::of("", &folder, &places), states[i % 5])
    }).collect();
    let asks: Vec<_> = agents.iter().filter(|a| a.state == Waiting).collect();
    assert_eq!(asks.len(), 70);

    let began = std::time::Instant::now();
    let all = entries(&places, &agents);
    let found = all.iter().filter(|e| matches(e, "work 6")).count();
    let took = began.elapsed();
    println!("the picker in {took:?}");
    assert!(took < std::time::Duration::from_millis(200), "{took:?}");
    assert_eq!((all.len(), found), (70, 16));

    for e in &all {
        let s = shown(&e.key, &agents);
        assert_eq!(s.agents.len() + s.left_out, 350);
        assert_eq!(e.waiting, s.agents.iter().filter(|(a, _)| a.state == Waiting).count());
    }
    // Each question is counted on its own worktree's row, and picking that one shows it.
    for a in asks {
        assert!(all.iter().any(|e| Some(&e.key) == a.at.as_ref() && e.waiting > 0), "{}", a.id);
        assert!(shown(a.at.as_ref().unwrap(), &agents).agents.iter().any(|(s, _)| s.id == a.id), "{}", a.id);
    }
}
