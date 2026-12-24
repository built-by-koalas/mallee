"""One answer is one yes. claude asks, the person answers with a number, and claude has a next question; then the person's next key comes: an
Enter, as where a number was not enough, or the number again, or still held down. Was the second question answered by it, and how long had it
stood on mallee's screen? In the thread, the Inbox and the dashboard; the second question is the same command again, or another one. It comes
at once, or ("late") just before the key. Red: an Enter alone or a number held down answers it, ever; a number pressed anew answers it that
had stood there for less than 0.7 s, or in the thread doesn't where it had stood for a second (in the other two it may only mark it). (DOUBLE-YES.md)
"empty": no answer before, claude's first question comes over an empty message box, and an Enter 0.1 to 3 s after it is drawn, or held down.
"two": two agents ask, each in a worktree; on the dashboard the first is answered, the next one comes into the hand, and the number comes again. Scripted claude, private home and tmux, no browser:
python3 tests/second_yes.py <mallee> [--side=6] [part of a scene's name …], as thread_late_other_0.8"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import sys
import tempfile
import threading
import time
import traceback
import uuid

import web_beside   # (its claude, and mallee as a person has it)
import words_terminal
from tui_terminal import Terminal, end_servers, ends_cleanly, in_both_layouts
from words_terminal import Garden, answers, until

GAPS: dict[str, tuple[float, ...]] = {"late": (.8, 1.2, 2, 3), "enter": (.3, .8, 1.2, 2, 3), "digit": (.1, .3, .5, 1.5, 3), "held": (3,)}
LEAST, ENOUGH = .7, 1.0
FIRST, OTHER, BEDS = "cargo test", "cargo build --release", "cargo bench"
NOTES = """    with (home / "times").open("a") as f: f.write(" ".join([%s, os.environ["TMUX_PANE"], str(time.time())]) + "\\n")
"""
words_terminal.CLAUDE = web_beside.patched(
    words_terminal.CLAUDE,
    ("def leave():\n    global asks, plan, runs, due\n", f"def leave():\n    global asks, plan, runs, due, command\n    if (home / 'other').exists() and runs == 1: command = {OTHER!r}\n    if cwd.endswith('.beds'): command = {BEDS!r}\n"),
    ('    hook("PermissionRequest", tool_name=name, tool_input=more)\n', '    hook("PermissionRequest", tool_name=name, tool_input=more)\n' + NOTES % "'asked'"),
    ('    with (home / "ran").open("a") as f: f.write(c)\n', '    with (home / "ran").open("a") as f: f.write(c)\n' + NOTES % "'answered'"))


class Dashboard(Garden):
    """The same agent, and mallee opened anew on its dashboard."""
    def dash(self) -> None:
        self.t.tmux("set-option", "-s", "exit-empty", "off")
        self.t.tmux("kill-session", "-t", self.t.target)
        self.t = Terminal(self.home, "dash", cwd=self.repo, args=("dash",))


def times(g: Garden, what: str) -> list[float]:
    """When claude did that, of whichever pane."""
    file = g.home / "times"
    return [float(at) for name, _, at in map(str.split, file.read_text().splitlines()) if name == what] if file.exists() else []


def runs(g: Garden, pane: str, words: str) -> None:
    g.agent("send-keys", "-t", pane, "-l", words)
    g.agent("send-keys", "-t", pane, "Enter")


def empty(root: Path, held: bool, gap: float) -> str:
    g = Garden(root)
    time.sleep(3)
    runs(g, "%0", "run it 0")
    end = time.time() + 16
    while FIRST not in g.t.tmux("capture-pane", "-pt", g.t.target):
        assert time.time() < end, "the question never came"
        if held: g.t.keys("Enter")
        time.sleep(.03)
    drawn = time.time()
    while held and time.time() < drawn + gap and not times(g, "answered"):
        g.t.keys("Enter")
        time.sleep(.03)
    if not held:
        time.sleep(gap)
        g.t.keys("Enter")
    came = time.time()
    time.sleep(3)
    answered = times(g, "answered")
    told = f"{'ANSWERED' if answered else 'waits'}: the key {'held for' if held else ''} {came - drawn:.1f} s after the first question was drawn"
    assert not answered, f"{told}\n{g.t.expect('')}"
    return told


def choice(root: Path, held: bool, gap: float) -> str:
    """Down, Up and Enter in claude's first question: a choice, once it has stood there for a second; none as it is just drawn."""
    g = Garden(root)
    time.sleep(3)
    runs(g, "%0", "run it 9")
    until(lambda: FIRST in g.t.tmux("capture-pane", "-pt", g.t.target), "the question")
    time.sleep(gap)
    for key in ("Down", "Up", "Enter"):
        g.t.keys(key)
        time.sleep(.05)
    time.sleep(3)
    answered = len(times(g, "answered"))
    told = f"{'ANSWERED' if answered else 'waits'}: arrows and the key Enter {gap} s after the first question was drawn"
    assert answered == (gap > ENOUGH), f"{told}\n{g.t.expect('')}"
    return told


def inbox_ask(root: Path, came: bool, first: str, gap: float) -> str:
    """An ordinary question ("Which suite?") in the Inbox: opened with it there, or it comes as the Inbox is open (`came`). Enter alone never
    sends; an arrow or a number and Enter do, once it has stood there for a second. "late": the Enter comes 1.5 s after a key that was too soon."""
    g = Garden(root)
    time.sleep(3)
    if came:
        g.t.keys("C-l")
        time.sleep(2)
    runs(g, "%0", "ask which suite")
    if not came:
        g.t.expect("Type something")
        time.sleep(2)
        g.t.keys("C-l")
    until(lambda: "something else…" in g.t.tmux("capture-pane", "-pt", g.t.target), lambda: f"the question in the Inbox:\n{g.t.expect('')}")
    time.sleep(gap)
    if first != "enter":
        g.t.keys("2" if "number" in first else "Down")
        time.sleep(1.5 if "late" in first else .05)
    g.t.keys("Enter")
    time.sleep(3)
    sent = answers(g)
    told = f"{'ANSWERED' if sent else 'waits'}: {first}, the key {gap} s after it was drawn, claude has {sent}"
    assert bool(sent) == (first != "enter" and gap > ENOUGH) and len(sent) < 2, f"{told}\n{g.t.expect('')}"
    return told


def two(root: Path, held: bool, gap: float) -> str:
    g = Dashboard(root)
    beds = root / "garden.beds"
    g.git("worktree", "add", "-q", "-b", "beds", str(beds))
    space = g.agent("display-message", "-pt", "%0", "#{session_name}").strip()
    conv = str(uuid.uuid4())
    pane = g.agent("new-window", "-d", "-t", space + ":", "-c", str(beds), "-n", "beds", "-P", "-F", "#{pane_id}", f"exec {g.home}/bin/claude --session-id {conv}").strip()
    for name, value in dict(agent="claude", conv=conv, started="1").items(): g.agent("set-option", "-p", "-t", pane, "@mallee_" + name, value)
    time.sleep(2)
    # (each asks its next one 9 s after an answer: what a second key answers here is the other agent's)
    for one in ("%0", pane): runs(g, one, "run it 9")
    until(lambda: len(times(g, "asked")) == 2, "two questions")
    g.dash()
    until(lambda: any(c in g.t.tmux("capture-pane", "-pt", g.t.target) for c in (FIRST, BEDS)), lambda: f"no question on the dashboard:\n{g.t.expect('')}")
    time.sleep(3)
    before = g.t.expect("")
    g.t.keys("1")
    time.sleep(.3)
    if not times(g, "answered") and not held: g.t.keys("Enter")   # (where a number only marks it)
    until(lambda: held or times(g, "answered"), lambda: f"the first answer never went:\n{before}\n{g.t.expect('')}")
    pressed = time.time()
    if held:
        while time.time() < pressed + gap and len(times(g, "answered")) < 2:
            g.t.keys("1")
            time.sleep(.03)
    else:
        time.sleep(gap)
        g.t.keys("1")
    came, after = time.time(), g.t.tmux("capture-pane", "-pt", g.t.target)
    time.sleep(3)
    answered = times(g, "answered")
    assert answered, f"not even the first one was answered: nothing is proven\n{before}\n{g.t.expect('')}"
    told = f"{'ANSWERED TWO' if len(answered) > 1 else 'the other waits'}: the key {came - pressed:.1f} s after the first answer; answered, by pane: {[row.split()[1] for row in (g.home / 'times').read_text().splitlines() if row.startswith('answered')]}, the other is {pane}"
    assert len(answered) == 1 or not held and gap > LEAST, f"{told}\nbefore:\n{before}\nas the key came:\n{after}\nthen:\n{g.t.expect('')}"
    return told


def play(root: Path, place: str, key: str, second: str, gap: float) -> str:
    g = Dashboard(root)
    if second == "other": (g.home / "other").touch()
    if place == "dash": g.dash()
    time.sleep(3)
    # (in claude's own terminal, so that all three begin alike)
    g.agent("send-keys", "-t", "%0", "-l", f"run it {gap - .3:.1f}" if key == "late" else "run it 0")
    g.agent("send-keys", "-t", "%0", "Enter")
    until(lambda: len(times(g, "asked")) == 1, "the first question")
    if place == "inbox":
        time.sleep(1)
        g.t.keys("C-l")
    g.t.expect(FIRST)
    time.sleep(2)
    before, seen = g.t.expect(""), []
    # (the second one is known on mallee's screen by its command; the same one again can't be told from the first there)
    def looks() -> None:
        end = time.time() + gap + 6
        while time.time() < end and not seen:
            if OTHER in g.t.tmux("capture-pane", "-pt", g.t.target): seen.append(time.time())
            time.sleep(.03)
    watch = threading.Thread(target=looks)
    if second == "other": watch.start()
    g.t.keys("1")
    time.sleep(.4)
    if not times(g, "answered") and place != "thread": g.t.keys("Enter")   # (there a number only marks it)
    pressed = time.time()
    if times(g, "answered"): pressed -= .4
    if key == "late":
        # (a tenth of a second after it is drawn; the same one again: after claude asked, and mallee has had time to draw it)
        until(lambda: seen if second == "other" else len(times(g, "asked")) == 2 and time.time() > times(g, "asked")[1] + .2, "the second question")
        time.sleep(.1)
    elif key == "held":
        while time.time() < pressed + gap and len(times(g, "answered")) < 2:
            g.t.keys("1")
            time.sleep(.03)
    else: time.sleep(max(0, pressed + gap - time.time()))
    if key != "held": g.t.keys("1" if key == "digit" else "Enter")
    came, after = time.time(), g.t.tmux("capture-pane", "-pt", g.t.target)
    time.sleep(3.5)
    if second == "other": watch.join()
    asked, answered = times(g, "asked"), times(g, "answered")
    assert answered and len(asked) == 2, f"the first answer never went, or no second question came: nothing is proven\n{before}\n{g.t.expect('')}"
    if key == "held" and len(answered) > 1: came = answered[1]
    stood = came - asked[1]
    shown = f", on mallee's screen for {came - seen[0]:.1f} s" if seen and seen[0] < came else ", not on mallee's screen yet" if second == "other" else ""
    yes = len(answered) > 1
    told = f"{'ANSWERED' if yes else 'waits'}: the key {came - pressed:.1f} s after the answer, the question had stood at claude's for {stood:.1f} s{shown}"
    on = came - seen[0] if seen else 0.0 if second == "other" else stood
    # (the same words again: mallee looks for the answer before to be gone first, up to 1.3 s, and its time begins after that)
    wrong = yes if key != "digit" else yes and on < LEAST or place == "thread" and not yes and on > (ENOUGH if second == "other" else 2.5)
    assert not wrong, f"{told}\nas the key came:\n{after}\nthen:\n{g.t.expect('')}"
    return told


def scene(name: str, what, *how) -> bool:
    with tempfile.TemporaryDirectory(prefix="sy-", dir="/tmp", ignore_cleanup_errors=True) as directory:
        root = Path(directory).resolve()
        try:
            print(f"PASS  {name}: {what(root, *how)}", flush=True)
            return True
        except Exception as e:
            print(f"FAIL  {name}: {e}\n{'' if isinstance(e, AssertionError) and 'the key ' in str(e) else traceback.format_exc()}", flush=True)
            return False
        finally: end_servers(root)


if __name__ == "__main__":
    in_both_layouts()
    ends_cleanly()
    side = next((int(a.split("=")[1]) for a in sys.argv[2:] if a.startswith("--side=")), 1)
    parts = [a for a in sys.argv[2:] if not a.startswith("--")]
    rows = {f"{place}_{key}_{second}_{gap}": (place, key, second, gap) for place in ("thread", "inbox", "dash") for key, gaps in GAPS.items()
            for second in ("other", "same") for gap in gaps}
    rows = {name: (play, *how) for name, how in rows.items()}
    rows |= {f"{what.__name__}_{'held' if held else 'key'}_{gap}": (what, held, gap) for what, gaps in ((empty, (.1, .4, 3)), (choice, (.1, 2)), (two, (.1, .3, .5, 1.5)))
             for held, gap in [*((False, gap) for gap in gaps), *([(True, 2)] if what is not choice else [])]}
    rows |= {f"inbox_ask_{'comes' if came else 'opened'}_{first}_{gap}": (inbox_ask, came, first, gap)
             for came in (False, True) for first, gaps in (("enter", (.1, 1, 5)), ("arrow", (.1, 2)), ("number", (.1, 2)), ("arrow_late", (.1,)), ("number_late", (.1,))) for gap in gaps}
    chosen = {name: how for name, how in rows.items() if not parts or any(part in name for part in parts)}
    if not chosen: sys.exit("no such scene")
    with ThreadPoolExecutor(side) as pool: went = list(pool.map(lambda row: scene(row[0], *row[1]), chosen.items()))
    print(f"{sum(went)} passed, {len(went) - sum(went)} failed")
    if not all(went): sys.exit(1)
