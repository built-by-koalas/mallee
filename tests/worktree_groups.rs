//! A project's threads grouped by worktree: where each stands, in what order, what is open, who waits outside a focus.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use mallee::places::{Machine, Worktree};
use mallee::sub::State::{self, *};
use mallee::worktrees::*;
use std::collections::HashMap;

fn tree(name: &str, branch: &str) -> Worktree {
    let path = if name.is_empty() { "/src/shop".into() } else { format!("/src/shop.{name}") };
    Worktree { name: path[5..].into(), path, branch: branch.into(), main: name.is_empty(), ..Default::default() }
}

fn machine(name: &str, answers: Option<bool>, worktrees: Vec<Worktree>) -> Machine {
    Machine { name: name.into(), answers, worktrees, ..Default::default() }
}

/// shop with a, b and c here, and d on box.
fn shop() -> Vec<Machine> {
    vec![
        machine("", None, vec![tree("", "main"), tree("a", "one"), tree("b", "two"), tree("c", "three")]),
        machine("box", Some(true), vec![tree("d", "four")]),
    ]
}

/// The worktree a, or d@box.
fn at(name: &str) -> Key {
    let (name, machine) = name.split_once('@').unwrap_or((name, ""));
    Key { machine: machine.into(), path: tree(name, "").path }
}

fn thread(id: &str, place: &str, state: State) -> Agent {
    Agent { id: id.into(), agent: "claude".into(), at: Some(at(place)), state, live: true, active: Some(100), ..Default::default() }
}

fn sub(id: &str, parent: &str, place: &str, state: State) -> Agent {
    Agent { parent: Some(parent.into()), ..thread(id, place, state) }
}

/// "name: rows", a sub's behind a dot for each step, its worktree's name after an @.
fn rows(rows: &[Placed]) -> String {
    let row = |r: &Placed| format!("{}{}{}", ".".repeat(r.depth), r.agent.id, r.place.as_ref().map(|p| format!("@{p}")).unwrap_or_default());
    rows.iter().map(row).collect::<Vec<_>>().join(" ")
}

fn trees(g: &Groups) -> Vec<String> {
    g.trees.iter().map(|t| format!("{}{}: {}", if t.open { "" } else { ">" }, t.name, rows(&t.threads))).collect()
}

/// Every row the app would draw, folded or not.
fn all<'a>(g: &Groups<'a>) -> Vec<&'a str> {
    let trees = g.trees.iter().flat_map(|t| t.threads.iter().chain(&t.earlier));
    let mut ids: Vec<_> = g.pinned.iter().chain(g.sections.iter().flat_map(|(_, rows)| rows)).chain(&g.loose).chain(trees).chain(&g.hidden)
        .map(|r| r.agent.id.as_str()).collect();
    ids.sort();
    ids
}

#[test]
fn each_thread_stands_once_pinned_first_then_sections_then_its_worktree_and_hidden_last() {
    let section = |at: usize, name: &str| Some((at, name.to_owned()));
    let agents = [
        thread("work", "a", Working),
        sub("away", "work", "b", Working),
        sub("deep", "away", "b", Done),
        sub("same", "work", "a", Done),
        Agent { section: section(1, "Phone"), ..thread("phone", "a", Done) },
        Agent { section: section(0, "Release"), ..thread("release", "c", Done) },
        Agent { section: section(1, "Phone"), pinned: true, ..thread("pin", "b", Waiting) },
        sub("pins", "pin", "b", Done),
        Agent { hidden: true, ..thread("hidden", "a", Working) },
        // back until it is answered
        Agent { hidden: true, ..thread("asks", "a", Idle) },
        sub("asked", "asks", "a", Waiting),
        // a sub's own marks don't take it from its parent
        Agent { pinned: true, hidden: true, ..sub("marked", "work", "a", Done) },
    ];
    let places = shop();
    let g = groups(&places, &agents, None, &Folds::new());
    assert_eq!(rows(&g.pinned), "pin@b .pins");
    let sections: Vec<_> = g.sections.iter().map(|(name, r)| format!("{name}: {}", rows(r))).collect();
    assert_eq!(sections, ["Release: release@c", "Phone: phone@a"]);
    assert_eq!(trees(&g), ["a: work .away@b ..deep .same .marked asks .asked"]);
    assert_eq!(rows(&g.hidden), "hidden@a");
    let a = &g.trees[0];
    assert_eq!((a.waiting, a.working, a.failed, a.done), (1, 2, 0, 0), "a sub's end is its parent's to hear");
    // the main checkout, b, c and d have no heading
    assert_eq!((g.more, g.headings), (4, true));
    assert_eq!(all(&g).len(), agents.len());
}

#[test]
fn waiting_comes_first_then_working_then_the_main_checkout_then_the_last_active() {
    let old = |id: &str, place: &str, active| Agent { active, ..thread(id, place, Done) };
    let agents = [
        old("1", "a", Some(10)), old("2", "", Some(1)), old("3", "b", None), old("4", "d@box", Some(20)), thread("5", "c", Working),
    ];
    let mut places = shop();
    let names = |places: &[Machine], agents: &[Agent]| groups(places, agents, None, &Folds::new()).trees.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&places, &agents), ["c", "main checkout", "d", "a", "b"]);
    let mut asks = agents.to_vec();
    asks[2].state = Waiting;
    assert_eq!(names(&places, &asks), ["b", "c", "main checkout", "d", "a"]);
    // nothing changed but the order they were read in: nothing jumps, two alike neither
    let mut alike = agents.to_vec();
    for a in &mut alike { (a.active, a.state) = (Some(5), Done); }
    let first = names(&places, &alike);
    alike.reverse();
    places.reverse();
    for m in &mut places { m.worktrees.reverse(); }
    assert_eq!(names(&places, &alike), first);
    // the nickname, then the branch, then the machine
    places[1].worktrees.iter_mut().find(|w| w.branch == "one").unwrap().label = Some("shop.till".into());
    let g = groups(&places, &agents, None, &Folds::new());
    let said: Vec<_> = g.trees.iter().map(|t| (t.name.as_str(), t.branch.as_str(), t.key.as_ref().unwrap().machine.as_str(), t.main)).collect();
    assert_eq!(said[1..4], [("main checkout", "main", "", true), ("d", "four", "box", false), ("shop.till", "one", "", false)]);
}

#[test]
fn it_is_open_where_something_goes_on_or_is_in_hand_unless_the_person_said_otherwise() {
    let agents = [
        thread("asks", "a", Waiting), thread("works", "b", Working), thread("done", "c", Done), thread("failed", "", Failed),
        sub("sub", "failed", "d@box", Done),
        Agent { old: true, ..thread("old", "c", Done) },
        Agent { old: true, ..thread("old but at work", "c", Idle) },
        sub("works too", "old but at work", "c", Failed),
    ];
    let places = shop();
    let mut folds = Folds::new();
    assert_eq!(trees(&groups(&places, &agents, None, &folds)), [
        "a: asks", "b: works", ">main checkout: failed .sub@d", ">c: done old but at work .works too",
    ]);
    // the thread in hand opens and marks the one it stands in, even as a sub from another worktree, or an old one
    let g = groups(&places, &agents, Some("sub"), &folds);
    assert_eq!(g.trees.iter().map(|t| (t.in_hand, t.open)).collect::<Vec<_>>(), [(false, true), (false, true), (true, true), (false, false)]);
    let g = groups(&places, &agents, Some("old"), &folds);
    assert!(g.trees[3].in_hand && g.trees[3].open && g.trees[3].earlier.is_empty());
    // what the person did counts first, and a folded one gives its sums
    folds.extend([(Some(at("a")), false), (Some(at("c")), true)]);
    let g = groups(&places, &agents, Some("asks"), &folds);
    let sums: Vec<_> = g.trees.iter().map(|t| (t.open, t.waiting, t.working, t.failed, t.done)).collect();
    assert_eq!(sums, [(false, 1, 0, 0, 0), (true, 0, 1, 0, 0), (false, 0, 0, 1, 0), (true, 0, 0, 1, 1)]);
    assert!(g.trees[0].in_hand && rows(&g.trees[3].earlier) == "old");
}

#[test]
fn a_project_of_one_worktree_has_no_heading_and_nothing_folded() {
    let places = [machine("local", None, vec![tree("", "main")])];
    let agents = [thread("done", "", Done)];
    let folds = Folds::from([(Some(at("")), false)]);
    let g = groups(&places, &agents, None, &folds);
    assert_eq!((trees(&g), g.more, g.headings), (vec!["main checkout: done".to_owned()], 0, false));
    // a second one, with nothing in it yet, is said
    let g = groups(&shop(), &agents, None, &folds).headings;
    assert!(g);
}

#[test]
fn deleted_worktrees_are_one_group_and_what_is_not_known_is_not_called_deleted() {
    let gone = |id: &str, place: &str| Agent { gone: true, live: false, ..thread(id, place, Done) };
    let agents = [
        gone("1", "x"), gone("2", "y"),
        // still listed by git: it has its name
        gone("3", "a"),
        // on a machine that doesn't answer, one it said before and one it didn't
        thread("4", "k@away", Working), thread("5", "l@away", Done),
        thread("6", "z", Done),
    ];
    let mut places = shop();
    places.push(machine("away", Some(false), vec![tree("k", "kilwa")]));
    let g = groups(&places, &agents, None, &Folds::from([(None, true)]));
    assert_eq!(trees(&g), ["k: 4", ">a: 3", ">l: 5", "worktree deleted: 1 2", ">z: 6"]);
    let unreachable: Vec<_> = g.trees.iter().filter(|t| t.unreachable).map(|t| t.name.as_str()).collect();
    assert_eq!(unreachable, ["k", "l"]);
    assert!(g.trees[3].key.is_none());

    assert_eq!([at("a"), at("x"), at("d@box"), at("x@box")].map(|k| stands(&k, &places)), [Some(true), Some(false), Some(true), Some(false)]);
    assert_eq!([at("k@away"), at("l@away"), at("a@unknown")].map(|k| stands(&k, &places)), [Some(true), None, None]);
    assert_eq!(stands(&at("a"), &[machine("", None, vec![])]), None, "not read yet");
    places[1].detail = "its mallee is too old".into();
    assert_eq!(stands(&at("x@box"), &places), None, "it answers, and can't say them");
}

#[test]
fn a_thread_moved_while_it_works_stands_in_its_new_worktree_alone() {
    let places = shop();
    let mut agents = vec![thread("moves", "a", Working), sub("sub", "moves", "a", Working), thread("stays", "a", Done)];
    assert_eq!(trees(&groups(&places, &agents, None, &Folds::new())), ["a: moves .sub stays"]);
    agents[0].at = Some(at("b"));
    assert_eq!(trees(&groups(&places, &agents, None, &Folds::new())), ["b: moves .sub@a", ">a: stays"]);
}

/// Whatever it is given: parents that go round, that aren't there or are the row itself, an id twice, no worktree.
#[test]
fn what_goes_in_comes_out_exactly_once() {
    let loose = |id: &str, state| Agent { at: None, ..thread(id, "", state) };
    let round = [sub("under", "x", "a", Done), sub("x", "y", "a", Done), sub("y", "x", "b", Waiting)];
    let places = shop();
    let g = groups(&places, &round, None, &Folds::new());
    assert_eq!(trees(&g), ["a: x .under .y@b"], "one of the two that name each other stands for the thread");

    let agents = [
        loose("page", Idle), loose("run", Waiting), sub("step", "run", "a", Working), loose("team", Done),
        sub("self", "self", "a", Done), sub("lost", "nobody", "b", Done), thread("twice", "a", Done), thread("twice", "b", Done), sub("of twice", "twice", "a", Done),
        Agent { hidden: true, ..loose("hidden", Done) }, Agent { old: true, ..loose("old", Done) }, Agent { id: String::new(), ..loose("", Done) },
        round[0].clone(), round[1].clone(), round[2].clone(),
    ];
    let g = groups(&places, &agents, None, &Folds::new());
    assert_eq!(rows(&g.loose), "page run .step@a team old ", "in the order they came in");
    let mut given: Vec<_> = agents.iter().map(|a| a.id.as_str()).collect();
    given.sort();
    assert_eq!(all(&g), given);

    // and however they are mixed
    let states = [Idle, Done, Working, Failed, Waiting];
    let many: Vec<_> = (0..400_usize).map(|i| Agent {
        id: format!("{:03}", i % 390),
        parent: (i % 3 != 0).then(|| format!("{:03}", i * 7 % 400)),
        at: (i % 11 != 0).then(|| at(["", "a", "b", "c", "d@box", "x", "l@away"][i % 7])),
        state: states[i % 5], pinned: i % 13 == 0, hidden: i % 6 == 0, old: i % 4 == 0, gone: i % 7 == 5,
        section: (i % 17 == 0).then(|| (i % 2, format!("section {}", i % 2))), ..Default::default()
    }).collect();
    let g = groups(&places, &many, Some("007"), &Folds::new());
    let mut given: Vec<_> = many.iter().map(|a| a.id.as_str()).collect();
    given.sort();
    assert_eq!(all(&g), given);
}

#[test]
fn whoever_waits_is_in_sight_of_a_focus_or_counted_outside_it() {
    let here = [
        thread("lead", "a", Working), sub("inside", "lead", "b", Waiting),
        thread("other", "b", Waiting), sub("its sub", "other", "b", Waiting), sub("comes in", "other", "a", Waiting),
        Agent { at: None, ..thread("run", "", Waiting) }, thread("done", "b", Done),
    ];
    let next = [Agent { at: Some(Key { path: "/src/till".into(), ..Default::default() }), ..thread("till", "", Waiting) }, here[2].clone()];
    let projects = [&here[..], &next[..]];
    let ids = |in_hand| waiting_elsewhere(&at("a"), in_hand, &projects).iter().map(|a| a.id.as_str()).collect::<Vec<_>>();
    assert_eq!(ids(None), ["other", "its sub", "run", "till"], "each once");
    // the thread in hand has its row wherever it is from, and that row alone
    assert_eq!(ids(Some("other")), ["its sub", "run", "till"]);
    let sight = shown(&at("a"), &here);
    for a in here.iter().filter(|a| a.state == Waiting) {
        assert!(ids(None).contains(&a.id.as_str()) != sight.agents.iter().any(|(s, _)| s.id == a.id), "{}", a.id);
    }
}

#[test]
fn a_focus_goes_to_the_worktrees_own_thread_or_its_new_page() {
    let last = |id: &str, place: &str, active| Agent { active: Some(active), ..thread(id, place, Done) };
    let mut agents = vec![
        last("older", "a", 1), last("last", "a", 9), last("alike", "a", 9), sub("its sub", "older", "b", Done),
        Agent { hidden: true, ..last("hidden", "a", 20) }, last("elsewhere", "c", 30), sub("its parent ended", "gone", "b", Waiting),
    ];
    let goes = |agents: &[Agent], in_hand: Option<&str>, to: &str| goes_to(&at(to), in_hand, agents).map(|a| a.id.clone());
    assert_eq!(goes(&agents, Some("elsewhere"), "a").as_deref(), Some("last"));
    // what is in hand and in sight there stays, a sub too
    for id in ["older", "its sub", "hidden"] { assert_eq!(goes(&agents, Some(id), "a").as_deref(), Some(id)); }
    // b has only subs of others, d nothing
    assert_eq!((goes(&agents, None, "b"), goes(&agents, None, "d@box")), (None, None));
    agents[2].state = Working;
    assert_eq!(goes(&agents, None, "a").as_deref(), Some("alike"));
    agents[3].state = Waiting;
    assert_eq!(goes(&agents, None, "a").as_deref(), Some("older"), "its sub asks");
    agents[3].state = Done;
    agents[4].state = Waiting;
    assert_eq!(goes(&agents, None, "a").as_deref(), Some("hidden"), "back while it asks");
}

/// Alone in setting the environment: no other test here reads it.
#[test]
fn folds_are_shared_and_a_window_begins_with_the_last_focus() {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: nothing else in this program reads or sets a variable while it runs
    unsafe { std::env::set_var("XDG_CONFIG_HOME", dir.path()) };
    let odd = Key { machine: "box".into(), path: "/src/two  spaces\tand \"a tab\"\nand a line ".into() };
    keep_fold("/src/shop", Some(&odd), Some(true)).unwrap();
    keep_fold("/src/shop", None, Some(true)).unwrap();
    keep_fold("/src/till", Some(&odd), Some(false)).unwrap();
    let now = keep_fold("/src/shop", Some(&odd), Some(false)).unwrap();
    assert_eq!(now, HashMap::from([(Some(odd.clone()), false), (None, true)]));
    assert_eq!((folds("/src/shop"), folds("/src/till")), (now, HashMap::from([(Some(odd.clone()), false)])));
    assert_eq!(keep_fold("/src/shop", Some(&odd), None).unwrap(), HashMap::from([(None, true)]), "by the rule again");

    // a line the desktop app left there until 0.4.9 is not the terminal's, and stays
    let theirs = r#"["desktop","/src/shop","","/src/shop/a"]"#;
    let file = dir.path().join("mallee/worktree-focus");
    std::fs::write(&file, format!("{theirs}\n")).unwrap();
    assert_eq!(last_focus("/src/shop"), None);
    keep_focus("/src/shop", Some(&at("b"))).unwrap();
    keep_focus("/src/shop", Some(&odd)).unwrap();
    assert_eq!((last_focus("/src/shop"), last_focus("/src/till")), (Some(odd), None));
    keep_focus("/src/shop", None).unwrap();
    assert_eq!(last_focus("/src/shop"), None);
    assert!(std::fs::read_to_string(&file).unwrap().contains(theirs));
}
