"""A second task for a helper that hasn't taken its first yet. Run with python3 tests/second_task.py /path/to/mallee [scene…].

`mallee sub board give` keeps a task that can't be sent yet; `mallee sub ask` sends it or says that it didn't. No task may be lost
unsaid, given twice or out of order. Private home and tmux, a made-up codex."""
from functools import partial
from pathlib import Path
import os
import subprocess
import sys
import time
from collections.abc import Callable
from run_all import run_all
from tui_terminal import BIN, ends_cleanly, environment, isolated, prepare

# Its box between two rules, as mallee looks for it. ~/told: what it was sent, one line each. An Enter leaves the words in the box
# for `slow` seconds, and for as long as ~/shut is there: then it says that it asks, so nothing more can be sent to it. ~/asks: it asks for as long as that file is there. ~/ends: it ends after so many seconds, without a box.
HELPER = r'''#!/usr/bin/env python3
import os, select, subprocess, termios, time, tty
from pathlib import Path
home = Path.home()
def loading(seconds):
    print("loading", flush=True); (home / "began").touch(); time.sleep(seconds)
if (home / "stuck").exists():
    # (its tty as tmux gave it for 5 s, then taken raw with what was typed still there)
    loading(5); tty.setraw(0, termios.TCSANOW)
    while True: (home / "got").open("ab").write(os.read(0, 65536))
if (home / "loads").exists():
    loading(float((home / "loads").read_text())); (home / "early").write_text(str(bool(select.select([0], [], [], 0)[0])))
if (home / "ends").exists():
    print("loading", flush=True); (home / "began").touch(); time.sleep(float((home / "ends").read_text())); raise SystemExit(23)
box, sent, buf, asked = "", [], b"", None
def hook(word): subprocess.run(["tmux", "set-option", "-p", "-t", os.environ["TMUX_PANE"], "@mallee_state", word])
def draw():
    rule = "─" * (os.get_terminal_size().columns - 1)
    rows = [*sent, ""] + (["  Hooks need review", "  1 hook is new or changed.", "", "› 1. Review hooks", "  2. Trust all and continue", "  3. Continue without trusting (hooks won't run)", "", "  enter confirm · esc skip"]
                          if asked else [rule, "› " + box.replace("\n", "\n  "), rule, "  GPT-6.3-Astra · ~/shop"])
    os.write(1, ("\033[2J\033[H" + "\n".join(rows).replace("\n", "\r\n")).encode())
tty.setraw(0); os.write(1, b"\033[?2004h")
while True:
    if (now := (home / "asks").exists()) != asked:
        asked = now; hook("asks" if asked else "done"); draw()
    if not select.select([0], [], [], .1)[0]: continue
    buf += os.read(0, 65536)
    while buf:
        if buf.startswith(b"\033[200~"):
            if b"\033[201~" not in buf: break
            words, buf = buf[6:].split(b"\033[201~", 1)
            box += words.decode().replace("\r", "\n")
        elif buf[:1] == b"\r":
            buf = buf[1:]
            if box:
                draw(); (home / "shut").exists() and hook("asks"); (home / "entered").touch(); time.sleep(float((home / "slow").read_text()))
                while (home / "shut").exists(): time.sleep(.05)
                with (home / "told").open("a") as f: f.write(repr(box) + "\n")
                sent, box = ["› " + box.split("\n")[0]], ""; hook("busy"); draw(); time.sleep(.5); sent += ["", "• Done."]; hook("done")
        else: buf = buf[1:]
    draw()
'''
FIRST, GATE, FENCE = "Mow the lawn", "Paint the gate", "Mend the fence"


def until(done: Callable[[], bool], what: str | Callable[[], str], seconds: float = 16) -> None:
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if done(): return
        time.sleep(.05)
    raise AssertionError("never came: " + (what if isinstance(what, str) else what()))


class Lead:
    def __init__(self, root: Path, slow: float = 0):
        self.home, self.repo, _, _ = prepare(root, "codex")
        (self.home / "bin/codex").write_text(HELPER)
        (self.home / "bin/codex").chmod(0o700)
        (self.home / "slow").write_text(str(slow))
        self.env = environment(self.home)
        for task in (GATE, FENCE): self.sub("board", "add", task)

    def begin(self, *args: str) -> subprocess.Popen[str]:
        return subprocess.Popen([BIN, "sub", *args], cwd=self.repo, env=self.env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)

    def sub(self, *args: str) -> tuple[int, str]: return ends(self.begin(*args))

    def there(self, file: str) -> bool: return (self.home / file).exists()

    def tmux(self, *args: str) -> str:
        return subprocess.run(["tmux", "-S", self.env["MALLEE_MUX_TMUX_SOCKET"], *args], env=self.env, text=True, capture_output=True, check=True).stdout.strip()

    def told(self) -> str: return (self.home / "told").read_text() if self.there("told") else ""

    def kept(self) -> str: return self.tmux("list-panes", "-a", "-F", "#{@mallee_pending}")

    def once_in_order(self, *tasks: str, said: object) -> None:
        """Whoever waits for it gives it what is kept."""
        self.sub("wait", "trim", "--timeout", "12")
        until(lambda: all(t in self.told() for t in tasks), lambda: f"not told all of {tasks}, though the lead read {said}: told {self.told()!r}, kept {self.kept()!r}", 15)
        told = self.told()
        assert [told.count(t) for t in tasks] == [1] * len(tasks) and sorted(tasks, key=told.index) == list(tasks), f"not each once and in order: {told}"
        assert not self.kept(), f"kept still: {self.kept()!r}"


def ends(run: subprocess.Popen[str]) -> tuple[int, str]:
    said = run.communicate(timeout=70)[0].strip()
    return run.returncode, said


def given_while_the_first_is_typed(root: Path) -> None:
    """The first task's words stand in the box still, its Enter pressed, and the helper takes nothing more as the second comes.
    0.4.9 joined the second to the first, said that it was kept, and forgot both as the first arrived."""
    lead = Lead(root)
    (lead.home / "shut").touch()
    first = lead.begin("start", "codex", "--name", "trim", FIRST)
    until(lambda: lead.there("entered"), "the first task's Enter", 30)
    giving = lead.begin("board", "give", "1", "trim")
    # (mallee looks for 5 seconds whether the first left the box)
    time.sleep(2)
    (lead.home / "shut").unlink()
    second = ends(giving)
    said = (ends(first), second)
    print("      the lead read:", said, flush=True)
    lead.once_in_order(FIRST, GATE, said=said)
    assert second[0] == 0, f"told or kept, and the lead's command failed: {second}"
    print("PASS  a second task given while the first is typed comes after it, once")


def given_behind_one_that_waits(root: Path) -> None:
    """The helper asks, so nothing can be sent: two are kept, and the lead's commands end well and say so."""
    lead = Lead(root)
    lead.sub("start", "codex", "--name", "trim", FIRST)
    until(lambda: FIRST in lead.told(), "its first task", 20)
    (lead.home / "asks").touch()
    until(lambda: lead.tmux("list-panes", "-a", "-F", "#{@mallee_state}") == "asks", "its question")
    said = [lead.sub("board", "give", n, "trim") for n in ("1", "2")]
    print("      the lead read:", said, flush=True)
    (lead.home / "asks").unlink()
    until(lambda: lead.tmux("list-panes", "-a", "-F", "#{@mallee_state}") == "done", "the question's end")
    lead.once_in_order(FIRST, GATE, FENCE, said=said)
    assert said == [(0, "Kept, not sent yet: trim is given it once it can be. Don't give it again."),
                    (0, "Kept, not sent yet: trim gets the task before this one first, then this one. Don't give it again.")], said
    print("PASS  two tasks for a helper that asks are kept, said so, and come once and in order")


def asked_twice(root: Path) -> None:
    """`mallee sub ask` keeps nothing: each of two is told once, in order, or its command fails and says that nothing was sent."""
    lead = Lead(root, slow=3)
    lead.sub("start", "codex", "--name", "trim", FIRST)
    until(lambda: FIRST in lead.told(), "its first task", 20)
    (lead.home / "entered").unlink()
    one = lead.begin("ask", "trim", GATE)
    until(lambda: lead.there("entered"), "the first one's Enter", 30)
    said = [lead.sub("ask", "trim", FENCE)]
    said.insert(0, ends(one))
    print("      the lead read:", said, flush=True)
    assert all(code == 0 or "Nothing was sent" in words for code, words in said), f"a failure that doesn't say whether it was sent: {said}"
    went = [task for task, (code, _) in zip((GATE, FENCE), said) if code == 0]
    lead.once_in_order(FIRST, *went, said=said)
    assert GATE in went and all((task in lead.told()) == (task in went) for task in (GATE, FENCE)), f"{said}, told {lead.told()}"
    print("PASS  two asks right after each other:", " and ".join("told" if code == 0 else "refused in words" for code, _ in said))


def given_to_one_that_does_not_come_up(root: Path) -> None:
    lead = Lead(root)
    (lead.home / "ends").write_text("4")
    first = lead.begin("start", "codex", "--name", "trim", FIRST)
    until(lambda: lead.there("began"), "its start", 20)
    second = lead.sub("board", "give", "1", "trim")
    neither(lead, second, ends(first))
    print("PASS  a task for a helper that doesn't come up is said to be neither sent nor kept")


def given_to_one_that_loads(root: Path) -> None:
    """Loading, its screen stands still: that is not up. Both tasks wait for its box."""
    lead = Lead(root)
    (lead.home / "loads").write_text("5")
    first = lead.begin("start", "codex", "--name", "trim", FIRST)
    until(lambda: lead.there("began"), "its start", 20)
    second = lead.sub("board", "give", "1", "trim")
    said = (ends(first), second)
    print("      the lead read:", said, flush=True)
    lead.once_in_order(FIRST, GATE, said=said)
    assert (lead.home / "early").read_text() == "False", "something was typed while it was loading"
    print("PASS  nothing is typed to a helper that is loading, and both tasks come once its box is there")


def given_to_one_that_never_draws_its_box(root: Path) -> None:
    lead = Lead(root)
    (lead.home / "stuck").touch()
    first = lead.begin("start", "codex", "--name", "trim", FIRST)
    until(lambda: lead.there("began"), "its start", 20)
    second = lead.sub("board", "give", "1", "trim")
    said = (ends(first), second)
    print("      the lead read:", said, flush=True)
    assert all(code == 0 for code, _ in said) and "trim has started but not its task: the task is kept, and goes when trim is ready." in said[0][1] and all(t in lead.kept() for t in (FIRST, GATE)), (said, lead.kept())
    lead.sub("wait", "trim", "--timeout", "4")
    got = (lead.home / "got").read_bytes() if lead.there("got") else b""
    assert not got, f"typed into one that never showed its box: {got[:120]!r}"
    print("PASS  a helper that never draws its box is typed nothing, and both tasks stay kept")


def given_to_one_that_ended(root: Path) -> None:
    """Its pane stands there still, as with tmux's remain-on-exit."""
    lead = Lead(root)
    lead.sub("start", "codex", "--name", "trim", FIRST)
    until(lambda: FIRST in lead.told(), "its first task", 20)
    lead.tmux("set-option", "-g", "remain-on-exit", "on")
    os.kill(int(lead.tmux("list-panes", "-a", "-F", "#{pane_pid}")), 9)
    until(lambda: lead.tmux("list-panes", "-a", "-F", "#{pane_dead}") == "1", "its end")
    neither(lead, lead.sub("board", "give", "1", "trim"))
    print("PASS  a task for a helper that ended is said to be neither sent nor kept")


def neither(lead: Lead, said: tuple[int, str], first: tuple[int, str] | None = None) -> None:
    print("      the lead read:", said, "its start:", first, flush=True)
    kept = subprocess.run(["tmux", "-S", lead.env["MALLEE_MUX_TMUX_SOCKET"], "list-panes", "-a", "-F", "#{@mallee_pending}"], env=lead.env, text=True, capture_output=True).stdout
    assert said[0] != 0 and GATE not in lead.told() + kept, f"{said}, told {lead.told()!r}, kept {kept!r}"
    assert "Not sent and not kept" in said[1], f"the lead isn't told that it is neither sent nor kept: {said}"


SCENES: list[Callable[[Path], None]] = [given_while_the_first_is_typed, given_behind_one_that_waits, asked_twice, given_to_one_that_does_not_come_up, given_to_one_that_loads, given_to_one_that_never_draws_its_box, given_to_one_that_ended]

if __name__ == "__main__":
    ends_cleanly()
    unknown = set(sys.argv[2:]) - {s.__name__ for s in SCENES}
    if unknown: sys.exit(f"no such scene: {', '.join(sorted(unknown))}")
    if not run_all(partial(isolated, s) for s in SCENES if not sys.argv[2:] or s.__name__ in sys.argv[2:]): sys.exit(1)
