"""No key answers a question that nobody has seen. Run with python3 tests/unseen_yes.py /path/to/mallee [--side=6] [part of a name …].

One question is answered as a person does; another comes, at once or 2.5 seconds later, and then the keys that were meant for the
first: an Enter, two of them, or the number again. Red: an Enter alone answered, however long the question stood there; or a number
reached an agent whose question had stood on mallee's screen for less than SEEN; or an arrow, or Space on a list to tick, was taken as
a choice so early. And the other way round: chosen once it has stood there, Enter does send. Second_yes.py has claude's commands in the thread, the Inbox and the dashboard; here are the other places:
claude's set of questions, its plan, its first question, a helper's card, another agent on the dashboard, the other agents.
Scripted agents, private home and tmux, no browser."""
from __future__ import annotations

from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path
import os
import sys
import tempfile
import threading
import time
import traceback

import web_beside   # (its claude and its other agents, and mallee as a person has it)
import words_terminal
from approvals_terminal import AGENT, approval
from tui_terminal import Terminal, end_servers, ends_cleanly, in_both_layouts
from words_terminal import Garden, until

SEEN = .7
DRAWN = {"just": .1, "stood": 1.2, "long": 5.}
NEXT = "cargo build --release"
PLAN = "Yes, and use auto mode"
# "run it <gap>" asks for two commands: the second is another one, or, with ~/plan, claude's plan
words_terminal.CLAUDE = web_beside.patched(
    words_terminal.CLAUDE,
    ("    asks, plan, runs, due = True, \"run\", runs - 1, 0\n", f"""    asks, plan, runs, due = True, "run", runs - 1, 0
    if runs == 0 and (home / "plan").exists():
        plan = "plan"
        write("assistant", [dict(type="tool_use", id="p1", name="ExitPlanMode", input=dict(plan="# The shop\\n\\n1. Paint the gate"))], model="claude-opus-5-6", stop_reason="tool_use")
        return hook("PermissionRequest", tool_name="ExitPlanMode")
    if runs == 0 and (home / "tick").exists():
        plan, ticks, bar, at_end = "tick", {{"Apple"}}, False, False
        write("assistant", [dict(type="tool_use", id="k1", name="AskUserQuestion", input=dict(questions=[dict(question="Which fruits?", header="Fruit", multiSelect=True, options=[dict(label=o, description="") for o in FRUITS])]))], model="claude-opus-5-6", stop_reason="tool_use")
        return hook("PermissionRequest", tool_name="AskUserQuestion")
    if runs == 0: command = {NEXT!r}
"""),
    ("    global asks, plan, runs, due\n", "    global asks, plan, runs, due, command, ticks, bar, at_end\n"))
ASKER = web_beside.patched(web_beside.ASKER, ('    draw("asks1")\n', '    draw("next1")\n'))
FOLLOWS: dict[str, list[str]] = {"enter": ["Enter"], "enters": ["Enter", "Enter"], "digit": ["1"], "digits": ["1", "1"],
                             # (held down for 2 s)
                             "held": ["Enter"] * 40, "held1": ["1"] * 40,
                             # (Up, then Enter, is also how one says one's last message again)
                             "up": ["Up", "Enter"], "space": ["Space", "Enter"],
                             "arrow": ["Down", "Enter"], "number": ["1", "Enter"], "spaces": ["Space", "Space", "Enter"]}
SENDS = ("arrow", "number", "spaces")


@dataclass
class Place:
    """Where one answers: mallee's window, the keys that answer the first question there, the words that only the next one has,
    whether that one is asked by now, and what its agent was sent."""
    t: Terminal
    answer: list[str]
    marker: str
    asked: Callable[[], bool]
    got: Callable[[], bytes]


def pane(g: Garden, target: str) -> str: return g.agent("capture-pane", "-pt", target)


def of_claude(g: Garden, answer: list[str], marker: str, there: str = "") -> Place:
    keys = g.home / "keys"
    return Place(g.t, answer, marker, lambda: (there or marker) in pane(g, "%0"), lambda: keys.read_bytes() if keys.exists() else b"")


def thread(g: Garden, late: float) -> Place:
    g.say(f"run it {late}")
    g.t.expect("cargo test")
    return of_claude(g, ["1"], NEXT)


def plan(g: Garden, late: float) -> Place:
    (g.home / "plan").touch()
    g.say(f"run it {late}")
    g.t.expect("cargo test")
    return of_claude(g, ["1"], PLAN)


def ticks(g: Garden, late: float) -> Place:
    """Several can be chosen, and claude has ticked one itself."""
    (g.home / "tick").touch()
    g.say(f"run it {late}")
    g.t.expect("cargo test")
    return of_claude(g, ["1"], "Which fruits?")


def inbox(g: Garden, late: float) -> Place:
    """The terminal's Inbox: it stays open, and the next question comes to it."""
    g.say(f"run it {late}")
    g.t.expect("cargo test")
    time.sleep(1)
    g.t.keys("C-l")
    g.t.expect("Inbox")
    return of_claude(g, ["1", "Enter"], NEXT)


def inbox_ticks(g: Garden, late: float) -> Place:
    (g.home / "tick").touch()
    place = inbox(g, late)
    place.marker = "Which fruits?"
    place.asked = lambda: "Which fruits?" in pane(g, "%0")
    return place


def submit(g: Garden, late: float) -> Place:
    """The last page of a set: it comes by the answer to the one before."""
    g.say("tick bar")
    g.t.expect("Which fruits?")
    return of_claude(g, ["Space", "Enter"], "Submit answers")


def question(g: Garden, late: float) -> Place:
    """One that takes words of one's own: there a number only marks."""
    g.say(f"ask other pause {late}" if late else "ask twice other")
    g.t.expect("Which suite should I run?")
    return of_claude(g, ["1", "Enter"], "bed comes next")


def questions(g: Garden, late: float) -> Place:
    """A set: the next of them comes by the answer to the one before, 0.6 s after it."""
    g.say("doors")
    g.t.expect("Which wall?")
    return of_claude(g, ["1", "Enter"], "Which door?")


def stands(home: Path, name: str, *asks: str) -> Path:
    box = home / "asks" / name
    box.mkdir(parents=True)
    program = home / f"{name}.py"
    program.write_text(AGENT)
    for i, ask in enumerate(asks, 1): (box / f"ask-{i}" if i == 1 else box / "later").write_text(ask)
    return box


def window(g: Garden, box: Path, cwd: Path, **tags: str) -> str:
    space = g.agent("display-message", "-pt", "%0", "#{session_name}").strip()
    new = g.agent("new-window", "-d", "-t", space + ":", "-c", str(cwd), "-P", "-F", "#{pane_id}", f"ASKS={box} exec python3 {g.home}/{box.name}.py").strip()
    for name, value in dict(started="1", agent="claude", worktree=str(cwd), name=box.name, **tags).items():
        g.agent("set-option", "-p", "-t", new, "@mallee_" + name, value)
    return new


def after(box: Path, late: float) -> None:
    """Its next question, so long after its first was answered."""
    def comes() -> None:
        until(lambda: (box / "keys").exists(), "the helper's first answer")
        time.sleep(late)
        (box / "later").rename(box / "ask-2")
    threading.Thread(target=comes, daemon=True).start()


def got(box: Path) -> bytes: return (box / "keys").read_bytes() if (box / "keys").exists() else b""


def helper(g: Garden, late: float) -> Place:
    box = stands(g.home, "docs", approval("cargo test"), approval(NEXT))
    new = window(g, box, g.repo, parent="%0")
    g.t.expect("Tab or click to answer")
    time.sleep(1)
    g.t.keys("Tab")
    g.t.expect("Nothing picked yet")
    after(box, late)
    return Place(g.t, ["1", "Enter"], NEXT, lambda: NEXT in pane(g, new), lambda: got(box))


def returning_card(g: Garden, key: str) -> str:
    """Tab away from a marked Yes, then back. A quick choice drops the old mark and a quick Enter sends nothing."""
    t = g.t
    first, second = stands(g.home, "docs", approval("cargo test")), stands(g.home, "tests", approval(NEXT))
    window(g, first, g.repo, parent="%0")
    t.expect("Tab or click to answer")
    window(g, second, g.repo, parent="%0")
    if os.environ["MALLEE_TEST_LAYOUT"] == "canvas":
        t.expect("1 of 2 · tab next")
    else:
        # Chat starts with the bottom card. Leave room for just one so Tab scrolls it out of view.
        t.expect(NEXT)
        t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "22")
        first, second = second, first
    t.keys("Tab")
    t.expect("Nothing picked yet")
    time.sleep(DRAWN["stood"])
    t.keys("1")
    t.expect("Enter send")
    time.sleep(DRAWN["stood"])
    t.keys("Tab")
    t.expect("Nothing picked yet", absent="Enter send")
    start = time.monotonic()
    t.keys("Tab", "Tab")
    screen = t.expect("Enter send")
    t.keys(key)
    gap = time.monotonic() - start
    assert gap < SEEN, f"missed the early key at {gap:.3f} s\n{screen}"
    time.sleep(DRAWN["stood"])
    if key != "Enter":
        t.keys("Enter")
        time.sleep(1)
    assert not got(first) and not got(second), f"{key} at {gap:.3f} s sent {got(first)!r}, {got(second)!r}\n{screen}"
    if key != "Enter":
        t.keys("1")
        t.expect("Enter send")
        time.sleep(DRAWN["stood"])
    t.keys("Enter")
    until(lambda: got(first) or got(second), lambda: "a deliberate answer\n" + t.expect(""))
    assert (got(first), got(second)) == (b"1", b""), (got(first), got(second))
    return f"{key} at {gap:.3f} s refused, one Yes after the wait"


def dash(g: Garden) -> None:
    g.t.tmux("set-option", "-s", "exit-empty", "off")
    g.t.tmux("kill-session", "-t", g.t.target)
    g.t = Terminal(g.home, "dash", cwd=g.repo, args=("dash",))


def another(g: Garden, late: float) -> Place:
    """The dashboard, two agents that ask: answered, the first leaves the hand to the other one by itself."""
    boxes = []
    for name, command in (("beds", "cargo test"), ("fence", NEXT)):
        tree = g.repo.parent / name
        g.git("worktree", "add", "-q", "-b", name, str(tree))
        boxes.append(stands(g.home, name, approval(command)))
        window(g, boxes[-1], tree)
    dash(g)
    g.t.expect("beds")
    g.t.expect("fence")
    # the one to answer in hand, its question drawn
    g.t.keys("g")
    g.t.expect("cargo test")
    return Place(g.t, ["1"], NEXT, lambda: True, lambda: got(boxes[0]) + got(boxes[1]))


def other(agent: str) -> Callable[[Garden, float], Place]:
    def place(g: Garden, late: float) -> Place:
        web_beside.ASKER = ASKER
        conv, box = web_beside.asker(g, agent)
        (box / "gaps").write_text(str(late))
        (box / "next1").write_text((box / "asks1").read_text().replace("fruit", "drink"))
        if (box / "call").exists(): (box / "call").write_text((box / "call").read_text().replace("fruit", "drink"))
        run = f"exec python3 {box}/asker.py {box} 1"
        if agent == "agy":
            lock = g.home / f".gemini/antigravity-cli/presence/{conv}.lock"
            lock.parent.mkdir(parents=True)
            run += f" {lock}"
        space = g.agent("display-message", "-pt", "%0", "#{session_name}").strip()
        new = g.agent("new-window", "-d", "-t", space + ":", "-c", str(g.repo), "-n", agent, "-P", "-F", "#{pane_id}", run).strip()
        tags = dict(agent=agent, conv=conv, started="1", **(dict(state="asks", permission="q1", session=conv) if agent != "agy" else {}))
        for name, value in tags.items(): g.agent("set-option", "-p", "-t", new, "@mallee_" + name, value)
        g.t = Terminal(g.home, "other", cwd=g.repo, args=(agent, "--thread", conv))
        g.t.expect("Which fruit?")
        g.t.expect("asks you")
        return Place(g.t, ["1", "Enter"], "Which drink?", lambda: "Which drink?" in pane(g, new), lambda: (box / "got").read_bytes() if (box / "got").exists() else b"")
    return place


PLACES: dict[str, Callable[[Garden, float], Place]] = {
    "thread": thread, "plan": plan, "ticks": ticks, "submit": submit, "inbox": inbox, "inbox-ticks": inbox_ticks, "question": question, "questions": questions, "helper": helper, "another": another,
    **{agent: other(agent) for agent in ("codex", "agy", "grok", "opencode")}}


def play(root: Path, where: str, keys: str, when: str) -> str:
    """`when`: so long after the answer, the next question there at once; or how long after a late one was drawn: "just" (0.1 s), "stood" (1.2 s), "long" (5 s)."""
    g = Garden(root)
    if where == "returning": return returning_card(g, keys)
    first = where == "first"
    if first:
        # (no question before it: the Enter of who presses it once more after a message)
        place = of_claude(g, [], "cargo test")
        time.sleep(3)
    else:
        place = PLACES[where](g, 2.5 if when in DRAWN else 0)
        time.sleep(2)
        assert not place.got() or where in ("thread", "plan", "ticks", "inbox", "inbox-ticks", "submit", "question", "questions"), f"it was sent something before: {place.got()!r}"
    before, seen, asked = place.got(), [], []

    def looks() -> None:
        end = time.monotonic() + 14
        while time.monotonic() < end and not (seen and asked):
            if not asked and place.asked(): asked.append(time.monotonic())
            if not seen and place.marker in place.t.tmux("capture-pane", "-pt", place.t.target): seen.append(time.monotonic())
            time.sleep(.02)
    watch = threading.Thread(target=looks)
    if first: g.say("run it 0")
    else:
        for i, key in enumerate(place.answer):
            if i: time.sleep(DRAWN["stood"] if where == "helper" else .4)
            if i == len(place.answer) - 1: watch.start()
            place.t.keys(key)
        until(lambda: place.got() != before, lambda: "the first answer:\n" + place.t.expect(""))
    answered = time.monotonic()
    if first: watch.start()
    if when in DRAWN:
        until(lambda: bool(seen), lambda: "the next question on mallee's screen:\n" + place.t.expect(""))
        time.sleep(DRAWN[when])
    else: time.sleep(max(0, answered + float(when) - time.monotonic()))
    # (the whole of the first answer has arrived: a number's Enter can be sent apart from it)
    had, pressed, screen = place.got(), [], place.t.tmux("capture-pane", "-pt", place.t.target)
    # (a helper's card takes its first key for a new question as "seen", and says so; Space in the Inbox needs a row)
    follows = (["Down"] if keys in SENDS and where in ("helper", "inbox-ticks") else []) + FOLLOWS[keys]
    for i, key in enumerate(follows):
        if where == "helper" and keys in SENDS and key == "Enter": time.sleep(DRAWN["stood"])
        elif i: time.sleep(.05 if keys.startswith("held") else .4 if keys in SENDS else .15)
        pressed.append(time.monotonic())
        place.t.keys(key)
    time.sleep(3.5)
    watch.join()
    assert asked, f"the next question never came: nothing is proven\n{place.t.expect('')}"
    went, stood = place.got()[len(had):], [max(0, p - seen[0]) if seen else 0 for p in pressed]
    # (the first answer of a list ends with the arrow to its Submit page, which on a slow machine lands after `had` was read:
    # that is no answer to the page. An answer is what comes after it: 1, or Enter)
    if where == "submit" and b"\x1b[C" not in had: went = went.removeprefix(b"\x1b[C")
    told = f"{f'ANSWERED with {went!r}' if went else 'waits'}: {len(pressed)} × {' '.join(dict.fromkeys(follows))}, {pressed[0] - answered:.1f} s after the answer; the question had stood on mallee's screen for {', '.join(f'{s:.2f}' for s in stood[:2])} s"
    if keys in SENDS:
        assert went, f"chosen and sent, it never went. {told}\nas the key came:\n{screen}\nthen:\n{place.t.expect('')}"
        return told
    # (of two numbers, the later one can have been the one that went. One held down never answers)
    assert not went or stood[-1] >= SEEN and keys.startswith("digit"), f"{told}\nas the key came:\n{screen}\nthen:\n{place.t.expect('')}"
    return told + ("" if not went or stood[0] >= SEEN else " (WHICH OF THEM WENT ISN'T KNOWN)")


def scene(name: str, how: tuple[str, str, str]) -> bool:
    with tempfile.TemporaryDirectory(prefix="uy-", dir="/tmp", ignore_cleanup_errors=True) as directory:
        root = Path(directory).resolve()
        try:
            print(f"PASS  {name}: {play(root, *how)}", flush=True)
            return True
        except Exception as e:
            print(f"FAIL  {name}: {e}\n{'' if isinstance(e, AssertionError) and 'ANSWERED' in str(e) else traceback.format_exc()}", flush=True)
            return False
        finally: end_servers(root)


def rows() -> dict[str, tuple[str, str, str]]:
    found: list[tuple[str, str, str]] = []
    for where in (*PLACES, "first"):
        lists = where in ("ticks", "inbox-ticks")
        found += [(where, keys, "just") for keys in ("enter", "enters", "digit", "digits", "held", "held1", "up", *(["space"] if lists else []))]
        found.append((where, "enter", "long"))
        # (on the dashboard an arrow goes to another agent, and Enter opens its thread)
        found += [(where, keys, "stood") for keys in (("spaces",) if lists else ("number",) if where == "another" else ("arrow", "number"))]
        if where != "first": found += [(where, keys, gap) for keys in ("enter", "enters", "digit", "digits") for gap in ("0.2", "0.8", "2")]
    found += [("returning", key, "just") for key in ("Enter", "1", "2", "Up", "Down")]
    return {"_".join(how): how for how in found}


ROWS = rows()

if __name__ == "__main__":
    in_both_layouts()
    ends_cleanly()
    side = next((int(a.split("=")[1]) for a in sys.argv[2:] if a.startswith("--side=")), 1)
    parts = [a for a in sys.argv[2:] if not a.startswith("--")]
    chosen = {name: how for name, how in ROWS.items() if not parts or any(part in name for part in parts)}
    if not chosen: sys.exit("no such scene")
    with ThreadPoolExecutor(side) as pool: went = list(pool.map(lambda row: scene(*row), chosen.items()))
    print(f"{sum(went)} passed, {len(went) - sum(went)} failed")
    if not all(went): sys.exit(1)
