"""Run with python3 tests/approvals_terminal.py target/debug/mallee.
Real keys and clicks on approvals. The stand-in agent writes every byte it is sent to a file: that file is the proof,
the screen only says when to go on. Its tmux, home and settings are its own.
It is a script: how the real claude or codex words or draws its approvals is not proven here."""
from __future__ import annotations

from contextlib import contextmanager
from functools import partial
from itertools import cycle, islice
from pathlib import Path
from typing import Callable
import os
import re
import signal
import subprocess
import sys
import time
from run_all import run_all
from tui_terminal import BIN, READY, Terminal, environment, isolated, prepare, in_both_layouts

# ask-1, ask-2 … are drawn as they are put into its folder, each under a permission of its own as its hook gives one.
# An answer marks its choice and takes its box away after "slow" seconds, and "then", where it is there, is what it asks next at once.
# It is never done by itself: its tmux server ends it.
AGENT = r'''#!/usr/bin/env python3
import os, select, subprocess, sys, time, tty
from pathlib import Path
box = Path(os.environ.get("ASKS") or Path.home() / "asks/thread")
if "ASKS" not in os.environ:
    print("› " if Path(sys.argv[0]).name == "codex" else "? for shortcuts\n❯ ", flush=True)
    input()
tty.setraw(0)
def label(**labels):
    args = [w for k, v in labels.items() for w in ("set-option", "-p", "-t", os.environ["TMUX_PANE"], "@mallee_" + k, v, ";")]
    subprocess.run(["tmux", "-S", os.environ["MALLEE_MUX_TMUX_SOCKET"], *args[:-1]], check=True)
def draw(text): os.write(1, ("\033[2J\033[H" + text.replace("\n", "\r\n")).encode())
asked = 0
while True:
    following = box / f"ask-{asked + 1}"
    if following.exists():
        asked += 1
        label(permission=f"{box.name}-{asked}", state="asks")
        text = following.read_text()
        draw(text)
        (box / "shown").write_text(str(asked))
    if select.select([0], [], [], .05)[0]:
        key = os.read(0, 64)
        if not key: break
        with (box / "keys").open("ab") as f: f.write(key)
        if (box / "slow").exists():
            # its mark goes to the choice meanwhile
            n = key.decode()
            draw(text.replace("❯", " ").replace(f"  {n}. ", f"❯ {n}. "))
            time.sleep(float((box / "slow").read_text()))
        if (box / "then").exists():
            (box / "then").rename(box / f"ask-{asked + 1}")
            continue
        label(state="done")
        draw("› " if Path(sys.argv[0]).name == "codex" else "? for shortcuts\n❯ ")
'''


# claude with its modes: Shift+Tab goes to the next one, and on its question about an edit says yes to all edits. It asks once "now"
# is there, or in place of the next mode after the Shift+Tab that finds "between" there. No hook says so: its screen alone does.
# Its normal mode has "foot", where that is there: claude often gives it no name. "line" is the person's own status line, in every
# mode, "above" is what it said last, and with "bypass" there it can also allow everything, after plan.
MODES = r'''#!/usr/bin/env python3
import os, select, tty
from pathlib import Path
box = Path.home() / "asks/thread"
print("? for shortcuts\n❯ ", flush=True)
input()
tty.setraw(0)
foot = box.parent / "foot"
modes = [foot.read_text() if foot.exists() else "⏸ manual mode on (shift+tab to cycle)"] + [f"{m} on (shift+tab to cycle)" for m in ("⏵⏵ accept edits", "⏸ plan mode", "⏵⏵ auto mode")]
if (box.parent / "bypass").exists(): modes.insert(3, "⏵⏵ bypass permissions on (shift+tab to cycle)")
line = (box.parent / "line").read_text().splitlines() if (box.parent / "line").exists() else []
above = (box.parent / "above").read_text() if (box.parent / "above").exists() else "⏺ Done."
at, asks, rule = 0, False, "─" * 80
def draw():
    text = (f"{rule}\n Edit file\n\n   till.ts\n\n Do you want to make this edit to till.ts?\n ❯ 1. Yes\n"
            "   2. Yes, allow all edits during this session (shift+tab)\n   3. No\n\n Esc to cancel" if asks
            else f"{above}\n{rule}\n❯ \n{rule}" + "".join(f"\n  {row}" for row in [*line, modes[at]] if row))
    os.write(1, ("\033[2J\033[H" + text.replace("\n", "\r\n")).encode())
draw()
(box / "up").touch()
while True:
    if (box / "now").exists():
        asks = True
        draw()
        (box / "now").rename(box / "drawn")
    if not select.select([0], [], [], .02)[0]: continue
    key = os.read(0, 64)
    if not key: break
    with (box / "keys").open("ab") as f: f.write(key)
    if asks:
        if b"\033[Z" in key or key == b"2": (box / "allowed").touch()
        asks = False
    elif key == b"\033[Z":
        at = (at + 1) % len(modes)
        if (box / "between").exists():
            (box / "between").unlink()
            asks = True
    draw()
'''


def approval(command: str, esc: str = "cancel") -> str:
    lines = "\n   ".join(command.splitlines())
    return (f"{'─' * 80}\n Bash command\n\n   {lines}\n\n"
            f" Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to {esc}")


def codex_approval(command: str, esc: str = "cancel") -> str:
    lines = "\n  ".join(command.splitlines())
    return (f"  Would you like to run the following command?\n\n  $ {lines}\n\n› 1. Yes, proceed (y)\n"
            f"  2. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to {esc}\n")


def codex_question() -> str:
    return "  Which colour?\n\n› 1. Red\n  2. Blue\n\n  Press enter to confirm or esc to cancel\n"


def long(name: str) -> str:
    return "\n".join(f"echo {name} {n:02}" for n in range(1, 31))


def until(what: str, test: Callable[[], object]) -> None:
    end = time.monotonic() + 16
    while not test():
        if time.monotonic() > end: raise AssertionError(what)
        time.sleep(.05)


class Agent:
    """What a stand-in is told to ask, and what it was sent."""

    def __init__(self, home: Path, name: str, draw: Callable[[str, str], str] = approval):
        self.name, self.box, self.asked, self.draw = name, home / "asks" / name, 0, draw
        self.box.mkdir(parents=True)

    def put(self, command: str, esc: str = "cancel") -> None:
        self.asked += 1
        whole = self.box / "next"
        whole.write_text(self.draw(command, esc))
        whole.rename(self.box / f"ask-{self.asked}")

    def ask(self, command: str, esc: str = "cancel") -> None:
        self.put(command, esc)
        shown = self.box / "shown"
        until(f"{self.name} never asked", lambda: shown.exists() and shown.read_text() == str(self.asked))

    def ask_raw(self, text: str) -> None:
        self.asked += 1
        whole = self.box / "next"
        whole.write_text(text)
        whole.rename(self.box / f"ask-{self.asked}")
        shown = self.box / "shown"
        until(f"{self.name} never asked", lambda: shown.exists() and shown.read_text() == str(self.asked))

    def got(self) -> bytes:
        keys = self.box / "keys"
        return keys.read_bytes() if keys.exists() else b""

    def gets(self, want: bytes) -> None:
        # it only grows: a key too many shows here, or at the next answer
        until(f"{self.name} has not {want!r}", lambda: len(self.got()) >= len(want))
        assert self.got() == want, (self.name, self.got(), want)


def sees(t: Terminal, what: str, test: Callable[[str], object]) -> str:
    screen = ""
    def now() -> object:
        nonlocal screen
        screen = t.tmux("capture-pane", "-pt", t.target)
        return test(screen)
    try:
        until(what, now)
    except AssertionError as e:
        raise AssertionError(f"{e}\n{screen}") from None
    return screen


def click(t: Terminal, words: str) -> None:
    """On the last row that has them: the card stands under the conversation, the Inbox beside the sidebar."""
    if words.startswith(("Send ", "Don't run")): time.sleep(.8)  # a click where Send came to stand just now does nothing
    screen = t.tmux("capture-pane", "-pt", t.target)
    found = [(m, y) for y, row in enumerate(screen.splitlines(), 1) if (m := re.search(words, row))]
    assert found, f"nothing to click: {words}\n{screen}"
    m, y = found[-1]
    data = f"\033[<0;{m.start() + 3};{y}M\033[<0;{m.start() + 3};{y}m"
    t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in data.encode()))


def two_rows(screen: str) -> bool:
    rows = screen.splitlines()
    return any(re.search(r"\becho\b", a) and "rm" not in a and "rm -rf ~" in b for a, b in zip(rows, rows[1:]))


def left(screen: str) -> int:
    m = re.search(r"(\d+) more line", screen)
    return int(m[1]) if m else 0


REFUSED = "shows the rest"
STANDS = 1  # s. No choice counts at a question that came less than 0.7 s ago


def card(root: Path) -> None:
    home, repo, _, program = prepare(root, "claude")
    program.write_text(AGENT)
    program.chmod(0o700)
    agent, sent = Agent(home, "thread"), b""
    agent.put("echo\nrm -rf ~")
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/agent claude", "Enter", "ask me", "Enter")
    t.expect("1  Yes")
    t.tmux("resize-window", "-t", t.target, "-x", "80", "-y", "24")
    sees(t, "'echo' and 'rm -rf ~' are not on two rows", lambda s: len(s.splitlines()) <= 24 and "1  Yes" in s and two_rows(s))
    time.sleep(STANDS)
    t.keys("2")
    sent += b"2"
    agent.gets(sent)
    print("PASS  two lines of a command stand on two rows of the card")

    ways: dict[str, Callable[[], None]] = {"digit": lambda: t.keys("1"), "click": lambda: click(t, "1  Yes"), "enter": lambda: t.keys("Up", "Enter")}
    # (Enter alone is no choice, wherever the agent's own mark stands: an arrow makes it)

    def cut(name: str) -> int:
        lines = left(sees(t, f"the 30 lines of {name} are not cut", lambda s: f"echo {name} 01" in s and "1  Yes" in s and left(s)))
        time.sleep(STANDS)
        return lines

    def refuses(way: Callable[[], None]) -> None:
        way()
        t.expect(REFUSED)
        assert agent.got() == sent, (agent.got(), sent)

    def read(name: str, turn: list[Callable[[], None]]) -> None:
        """To the last line, a yes tried on every page before it."""
        more, tries = cut(name), cycle(turn)
        while more:
            refuses(next(tries))
            t.keys("PageDown")
            screen = sees(t, "PageDown shows no more", lambda s: REFUSED not in s and (0 < left(s) < more or "lines shown" in s))
            assert ("Do you want to proceed?" in screen) == (left(screen) == 0), screen
            if left(screen) == 0:
                assert f"echo {name} 30" in screen, screen
            more = left(screen)
        assert agent.got() == sent, (agent.got(), sent)

    for i, (name, take) in enumerate(ways.items()):
        agent.ask(long(name))
        # begun with another way each time, so that each meets the last page too
        read(name, list(islice(cycle(ways.values()), i, i + 3)))
        take()
        sent += b"1"
        agent.gets(sent)
    print("PASS  a digit, a click on Yes, and an arrow and Enter send nothing until the last of 30 lines was shown, then one key")

    agent.ask(long("again"))
    read("again", list(ways.values()))
    agent.ask(long("again"))
    cut("again")
    refuses(ways["digit"])
    print("PASS  the same words asked again are to be read again")
    t.keys("2")
    sent += b"2"
    agent.gets(sent)
    # mallee presses Escape for an agent only where its box says "esc to close"
    agent.ask(long("closed"), esc="close")
    cut("closed")
    # refused while the No before it is still being delivered: nothing was sent then, and it is pressed again
    for _ in range(20):
        t.keys("Escape")
        time.sleep(.5)
        if agent.got() != sent: break
        assert "Another input is being delivered" in t.tmux("capture-pane", "-pt", t.target)
    sent += b"\x1b"
    agent.gets(sent)
    # what came after the Esc, if anything did, stands before this
    agent.ask("echo last")
    t.expect("echo last")
    time.sleep(STANDS)
    t.keys("2")
    agent.gets(sent + b"2")
    print("PASS  No and Esc go at once, with the lines unread")
    sent += b"2"
    # back in the thread from something laid over it: the next Enter is no answer, a choice is
    # (the Stop menu, twice: ⌃K opens nothing while the question's card has the keys)
    for name in ("one", "two"):
        agent.ask(f"echo back {name}")
        t.expect(f"echo back {name}")
        t.keys("C-x")
        t.expect("Stop claude?")
        t.keys("Escape")
        t.expect(f"echo back {name}", absent="Stop claude?")
        for _ in range(2): t.refused("Enter", "Choose an answer first", lambda: agent.got() == sent)
        time.sleep(STANDS)
        t.keys("1")
        sent += b"1"
        agent.gets(sent)
    print("PASS  Enter sends nothing in a thread come back to until something is chosen")
    # claude slow to take its box away, and one that asks the next at once: both in the same words, under an id of its own
    for name, slow, n in (("slow", "1", "1"), ("slower than mallee waits", "3", "2"), ("at once", "0", "1")):
        agent.ask(f"echo {name}")
        t.expect(f"echo {name}")
        time.sleep(STANDS)
        (agent.box / "slow").write_text(slow)
        (agent.box / "then").write_text(agent.draw(f"echo {name}", "cancel"))
        agent.asked += 1
        t.keys(n)
        sent += n.encode()
        # and Enter held behind it, till after the next is there
        end = time.monotonic() + (5 if slow == "3" else 0)
        while time.monotonic() < end:
            t.keys("Enter")
            time.sleep(.05)
        until("the next was not asked", lambda: (agent.box / "shown").read_text() == str(agent.asked))
        # longer than mallee waits for the box to go
        time.sleep(3)
        assert agent.got() == sent, (name, agent.got(), sent)
        if slow != "3": assert "still asks this" not in t.tmux("capture-pane", "-pt", t.target)
        (agent.box / "slow").unlink()
    print("PASS  no Enter follows a number into the next request, however slow the answered box goes")


def codex_refused(root: Path) -> None:
    """No codex approval gets a yes: its card offers codex's own Terminal, and a no that is Escape alone. A digit sends
    nothing. A plain codex question is still answered from the card, proving that nothing else arrived late."""
    home, repo, _, program = prepare(root, "codex")
    program.write_text(AGENT)
    program.chmod(0o700)
    agent = Agent(home, "thread", codex_approval)
    agent.put("echo refused-by-card")
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/agent codex", "Enter", "ask me", "Enter")
    t.expect("Don't run it", absent="Yes, proceed")
    for digit in "12":
        t.keys(digit)
        t.expect("opens its own terminal, where this one is answered")
        assert agent.got() == b"", agent.got()
    click(t, "Don't run it")
    agent.gets(b"\x1b")
    agent.ask("echo refused-by-key")
    t.expect("echo refused-by-key")
    time.sleep(STANDS)
    t.keys("Down", "Enter")
    agent.gets(b"\x1b\x1b")
    # a plain question (no approval) follows: any late key from above would stand before b"2"
    agent.ask_raw(codex_question())
    t.expect("Which colour?")
    time.sleep(STANDS)
    t.keys("2")
    agent.gets(b"\x1b\x1b2")
    print("PASS  a codex approval sends nothing on a digit, and Escape alone for its no; a plain question takes 2")


def codex_pressed_early(root: Path) -> None:
    """2 and Enter pressed while codex's answered question is still going, or its next one has only just come: nothing of
    it answers the next one, which takes its 2 once it has stood."""
    home, repo, _, program = prepare(root, "codex")
    program.write_text(AGENT)
    program.chmod(0o700)
    agent, sent = Agent(home, "thread", codex_approval), b""
    agent.put("echo first")
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/agent codex", "Enter", "ask me", "Enter")
    t.expect("Don't run it")
    for wait in (0, .1, .4, .8):
        agent.ask_raw(codex_question())
        t.expect("Which colour?")
        time.sleep(STANDS)
        (agent.box / "slow").write_text("0.5")
        (agent.box / "then").write_text(codex_question().replace("Which colour?", "Which bed comes next?"))
        agent.asked += 1
        t.keys("1")
        time.sleep(wait)
        t.keys("2", "Enter")
        sent += b"1"
        agent.gets(sent)
        t.expect("Which bed comes next?")
        time.sleep(STANDS + 1)
        assert agent.got() == sent, (wait, agent.got(), sent)
        (agent.box / "slow").unlink()
        t.keys("2")
        sent += b"2"
        agent.gets(sent)
    print("PASS  keys pressed too early never answer codex's next question")


def claude_with_modes(root: Path, foot: str, line: str = "", bypass: bool = False, above: str = "⏺ Done.") -> tuple[Terminal, Agent]:
    home, repo, _, program = prepare(root, "claude")
    program.write_text(MODES)
    program.chmod(0o700)
    agent = Agent(home, "thread")
    (home / "asks/foot").write_text(foot)
    if line: (home / "asks/line").write_text(line)
    (home / "asks/above").write_text(above)
    if bypass: (home / "asks/bypass").touch()
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/agent claude", "Enter", "ask me", "Enter")
    until("claude never came up", (agent.box / "up").exists)
    time.sleep(3)  # till mallee has seen its screen
    return t, agent


def choose(t: Terminal, mode: str) -> None:
    """In the menu of modes; Enter is still to come."""
    t.keys("BTab")
    t.expect("reads and plans, changes nothing")
    t.keys(*["Up"] * 4, *["Down"] * ["auto", "manual", "accept edits", "plan"].index(mode))
    time.sleep(.5)


TAB = b"\033[Z"


def from_normal(foot: str, line: str, mode: str, root: Path) -> None:
    """Green on 0.4.6 as well."""
    t, agent = claude_with_modes(root, foot, line)
    choose(t, mode)
    t.keys("Enter")
    want = TAB * {"accept edits": 1, "plan": 2}[mode]
    agent.gets(want)
    t.expect(f"claude in {mode}")
    time.sleep(4)  # longer than mallee waits for a mode to change
    agent.gets(want)
    print(f"PASS  claude goes from its normal mode, {foot + line!r} at its foot, to {mode}")


def over_bypass(root: Path) -> None:
    """A claude that may be allowed everything never stops there on the way from plan. Green on 0.4.6 as well; red on 912e017d,
    which pressed no key in a mode it didn't know."""
    t, agent = claude_with_modes(root, "⏸ manual mode on (shift+tab to cycle)", bypass=True)
    for mode, keys in (("plan", 2), ("manual", 5)):
        choose(t, mode)
        t.keys("Enter")
        agent.gets(TAB * keys)
        # (by the mode at mallee's own foot: "ask me" was never answered, and after a while that covers what mallee says there)
        t.expect(f"{mode}   ✳ claude")
        time.sleep(4)
        agent.gets(TAB * keys)
    print("PASS  from plan to manual, past the mode that allows everything")


DRAFT = "? for shortcuts\n" + "─" * 80 + "\n❯ And the fence\n" + "─" * 80
NOTICE = ("Auto mode can't check actions in this session\nThe check isn't getting through.\nYou can stay in auto mode and approve each action.\n"
          "enter to stay in auto mode · shift+tab to leave for accept edits mode and stop · esc to cancel")


def question_move(key: str, root: Path) -> None:
    """A key sent to the agent, or a tab clicked, waits for this question to stand."""
    provider = "codex" if key == "terminal" else "claude"
    home, repo, _, program = prepare(root, provider)
    program.write_text(AGENT)
    program.chmod(0o700)
    agent = Agent(home, "thread", lambda text, _: text)
    if key == "Escape":
        prompt, marker, want = NOTICE, "Stay in auto mode", b"\x1b"
    elif key == "terminal":
        prompt, marker, want = codex_approval("echo shop", "close"), "Don't run it", b"\x1b"
    elif key in ("menu", "again"):
        prompt, marker, want = approval("echo shop", "close"), "1  Yes", b"\x1b"
    else:
        back = key in ("Left", "BTab")
        marker, want = ("Which door?", b"\x1b[D") if back else ("Which wall?", b"\x1b[C")
        prompt = (f"←  {'☒' if back else '☐'} Wall  ☐ Door  ✔ Submit  →\n{marker}\n❯ 1. Red\n  2. Green\n"
                  "  3. Type something.\n────────\n  4. Chat about this\nEnter to select · ↑/↓ to navigate · Esc to cancel")
    agent.put(prompt)
    t = Terminal(home, cwd=repo, args=(provider, "--say", "ask me"))
    t.expect(marker)

    def press() -> None:
        if key == "click": t.click("Door")
        else: t.keys("Escape" if want == b"\x1b" else key)

    if key == "again":
        # Escape behind an answer must not follow it into an identical new menu.
        (agent.box / "then").write_text(prompt)
        time.sleep(STANDS)
        t.keys("2", "Escape")
        until("asked again", lambda: (agent.box / "shown").read_text() == "2")
        sent = b"2"
    else:
        time.sleep(.1)
        press()
        sent = b""
    time.sleep(STANDS)
    assert agent.got() == sent, f"{key} reached the new question: {agent.got()!r}"
    if key == "again":
        # The agent's second menu can precede its card by a second.
        t.expect(marker)
        time.sleep(STANDS)
        assert agent.got() == sent, agent.got()
    press()
    agent.gets(sent + want)
    print(f"PASS  {key} went only after the question stood")


def says_why(foot: str, above: str, root: Path) -> None:
    """Words stand in claude's own box, or its notice over a whole empty one: no key, and the terminal says so. (0.4.6 pressed.)"""
    t, agent = claude_with_modes(root, foot, above=above)
    choose(t, "plan")
    t.keys("Enter")
    t.expect("No key pressed")
    assert agent.got() == b"", agent.got()
    print("PASS  where no key goes, the terminal says why")


def modes(when: str, root: Path) -> None:
    """The mode is changed as claude asks about an edit, `when` says at what moment: no Shift+Tab goes into its question, which would allow all edits."""
    # (between two keys 0.4.6 pressed on only from a mode with a name: without one it took "no mode" twice for once round)
    t, agent = claude_with_modes(root, "⏸ manual mode on (shift+tab to cycle)" if when == "between two keys" else "? for shortcuts")

    def asks_now() -> None:
        (agent.box / "now").touch()
        until("claude never asked", (agent.box / "drawn").exists)

    sent = b""
    if when == "just before the first key":
        choose(t, "plan")
        asks_now()
        t.keys("Enter")
    elif when == "between two keys":
        (agent.box / "between").touch()
        choose(t, "plan")
        t.keys("Enter")
        sent = TAB
        until("the first Shift+Tab never came", lambda: agent.got().startswith(sent))
    else:
        # with words in the message box it keeps the keys, and Shift+Tab opens the modes
        t.keys("-l", "And the fence")
        asks_now()
        t.expect("make this edit to till.ts")
        choose(t, "plan")
        t.keys("Enter")
    time.sleep(5)  # longer than mallee waits for a mode to change
    assert agent.got() == sent and not (agent.box / "allowed").exists(), f"{when}: {agent.got()!r}, not {sent!r}\n{t.tmux('capture-pane', '-pt', t.target)}"
    print(f"PASS  no Shift+Tab goes into a question that came {when}")


def open_inbox(root: Path, settings: str = "") -> tuple[Terminal, Agent, Agent]:
    """Two agents that ask, the Inbox open: the one whose question is drawn, and the other."""
    home, repo, config, _ = prepare(root, "claude")
    subprocess.run(["git", "init", "-q", "-b", "main", repo], env=environment(home), check=True)
    if settings:
        (config / "tui.toml").write_text(settings)
        (config / "keys.toml").write_text("[questions]\nsubmit = 'f4'\n")
    program = home / "stand-in"
    program.write_text(AGENT)
    program.chmod(0o700)
    tmux = ["tmux", "-S", home / "private.sock", "-f", "/dev/null"]
    agents = Agent(home, "web"), Agent(home, "api")
    for agent, place in zip(agents, (("new-session", "-s", "checks", "-n", "claude", "-x", "200", "-y", "50"), ("split-window", "-t", "checks"))):
        pane = subprocess.check_output([*tmux, *place, "-d", "-P", "-F", "#{pane_id}", "-c", repo, "env", f"ASKS={agent.box}", program],
                                       env=environment(home), text=True).strip()
        for key, value in (("agent", "claude"), ("worktree", repo), ("task", f"{agent.name} work")):
            subprocess.run([*tmux, "set-option", "-p", "-t", pane, f"@mallee_{key}", value], env=environment(home), check=True)
        agent.ask(f"echo {agent.name}-1\nrm -rf ~")
    # under a shell: tmux wakes a program of its own as soon as it is stopped
    t = Terminal(home, cwd=repo, binary="/bin/sh", args=("-c", '"$0"; exit', BIN))
    t.expect(READY)
    t.keys("C-l")
    t.expect("◆2")
    screen = t.expect("1  Yes")
    assert two_rows(screen), screen
    return t, *(agents if "echo web-1" in screen else agents[::-1])


@contextmanager
def frozen(t: Terminal):
    """mallee stands still: what changes meanwhile isn't drawn when the keys come, and all of them come at once.
    It takes what was typed as soon as it runs, long before its reader has looked at the agents again."""
    shell = t.tmux("display-message", "-pt", t.target, "#{pane_pid}").strip()
    listed = subprocess.check_output(["ps", "-A", "-o", "pid=,ppid="], text=True)
    [pid] = [int(p) for p, parent in map(str.split, listed.splitlines()) if parent == shell]
    os.kill(pid, signal.SIGSTOP)
    try:
        yield
    finally:
        os.kill(pid, signal.SIGCONT)


def turn_to(t: Terminal, words: str) -> None:
    """The question went while something was chosen in it: no digit, arrow or Enter is for the new one until ⌃L says so."""
    t.expect("is gone, ")
    t.expect(words)
    t.keys("Down", "Down", "Enter", "1", "Enter")
    time.sleep(.5)
    t.expect("is gone, ", absent="Send answer")
    t.keys("C-l")
    screen = t.expect("1  Yes", absent="is gone, ")
    assert "changed" not in screen and "Send answer" not in screen, screen


def inbox(root: Path) -> None:
    t, first, other = open_inbox(root)
    print("PASS  two lines of a command stand on two rows of the Inbox")

    def nothing_sent() -> None:
        assert (first.got(), other.got()) == (b"", b""), (first.got(), other.got())

    def nothing() -> None:
        t.expect("changed")
        nothing_sent()

    digit, sent = (lambda: t.keys("1", "Enter")), (lambda: click(t, "Send answer"))
    # another question in the row that is drawn; the first one in the same words
    for n, way in ((1, digit), (2, digit), (3, sent)):
        time.sleep(STANDS)
        if way is sent:
            click(t, "1  Yes")
            t.expect("Send answer")
        with frozen(t):
            first.ask(f"echo {first.name}-{n}\nrm -rf ~")
            way()
        nothing()
        turn_to(t, f"echo {first.name}-{n}")
        nothing_sent()
    print("PASS  a digit and Enter, or a click, for a question that changed, or was asked again in the same words, sends nothing")

    # the keys right behind ⌃L are never for the question it left
    with frozen(t): t.keys("C-l", "1", "Enter")
    # nor for the other, which had only just come
    t.expect(f"echo {other.name}-1")
    time.sleep(STANDS)
    nothing_sent()
    t.keys("1")
    t.expect("Send answer")
    t.keys("Enter")
    other.gets(b"1")
    assert first.got() == b"", first.got()
    print("PASS  a digit pressed together with ⌃L answers neither the question left nor the next")
    # and nothing is chosen in the one that comes next (nor sent there, before it is known that this one went)
    t.expect("Sent to claude")
    t.expect(f"echo {first.name}-3", absent="Send answer")
    time.sleep(STANDS)
    click(t, "1  Yes")
    t.expect("Send answer")
    sent()
    first.gets(b"1")
    t.expect("Nothing waits on you")
    assert (first.got(), other.got()) == (b"1", b"1"), (first.got(), other.got())
    print("PASS  the question that is drawn takes one key, by digit and by click")

    # claude 3 s late to take its box away, the next asked in the same words, and Enter held all the while. The choice it
    # has marked is refused after some seconds, another one ("The menu moved") in the first half
    (first.box / "slow").write_text("3")
    for n, answered in (("1", b"11"), ("2", b"112")):
        first.ask(f"echo {first.name}-late-{n}")
        t.expect(f"echo {first.name}-late-{n}")
        (first.box / "then").write_text(first.draw(f"echo {first.name}-late-{n}", "cancel"))
        first.asked += 1
        t.keys("C-l")
        t.expect("1  Yes", absent="is gone, ")
        time.sleep(STANDS)
        t.keys(n)
        t.expect("Send answer")
        end = time.monotonic() + 6
        while time.monotonic() < end:
            t.keys("Enter")
            time.sleep(.05)
        until("the next was not asked", lambda: (first.box / "shown").read_text() == str(first.asked))
        assert first.got() == answered, (n, first.got())
    print("PASS  Enter held at a slow claude sends its number once, and nothing to the next request")


def confirm(root: Path) -> None:
    t, first, other = open_inbox(root, "[questions]\nconfirm = true\n")

    def nothing() -> None:
        t.expect("changed")
        assert (first.got(), other.got()) == (b"", b""), (first.got(), other.got())

    def chosen() -> None:
        time.sleep(STANDS)
        # the digit itself clears what was said
        t.keys("1")
        t.expect("F4 Send answer", absent="changed")

    # other words, then the same ones again: the new question is drawn, and the old choice confirmed
    for n in (2, 2):
        chosen()
        first.ask(f"echo {first.name}-{n}\nrm -rf ~")
        nothing()
        t.expect(f"echo {first.name}-{n}", absent="Send answer")
        t.keys("F4")
        turn_to(t, f"echo {first.name}-{n}")
        t.keys("F4")
        t.expect("Choose an answer first")
        assert (first.got(), other.got()) == (b"", b""), (first.got(), other.got())
    print("PASS  Confirm by key sends nothing once other words are asked, or the same ones again")

    chosen()
    with frozen(t):
        first.ask(f"echo {first.name}-3\nrm -rf ~")
        click(t, "Send answer")
    nothing()
    turn_to(t, f"echo {first.name}-3")
    print("PASS  a click on Confirm sends nothing once the question changed")

    chosen()
    t.keys("F4")
    first.gets(b"1")
    t.expect("Sent to claude")
    t.expect(f"echo {other.name}-1", absent="Send answer")
    time.sleep(STANDS)
    t.keys("2")
    t.expect("F4 Send answer")
    click(t, "Send answer")
    other.gets(b"2")
    t.expect("Nothing waits on you")
    assert (first.got(), other.got()) == (b"1", b"2"), (first.got(), other.got())
    print("PASS  what is drawn and confirmed takes one key, by key and by click")


if __name__ == "__main__":
    in_both_layouts()
    # stopped from outside, it still ends its servers
    for sig in (signal.SIGHUP, signal.SIGTERM): signal.signal(sig, lambda n, _: sys.exit(128 + n))
    if not run_all(partial(isolated, scene) for scene in (
            card, codex_refused, codex_pressed_early,
            *(partial(question_move, key) for key in ("Escape", "menu", "terminal", "again", "Right", "Left", "Tab", "BTab", "click")),
            *(partial(from_normal, foot, line, mode) for foot, line in (
                ("? for shortcuts", ""), ("-- INSERT --", ""), ("⏸ manual mode on", ""), ("", "garden main · opus"), ("", "garden main · 12%\nplan? 2 of 5"),
            ) for mode in ("accept edits", "plan")),
            over_bypass, partial(says_why, DRAFT, "⏺ Done."), partial(says_why, "? for shortcuts", NOTICE),
            *(partial(modes, when) for when in ("just before the first key", "between two keys", "before the modes were opened")),
            inbox, confirm)):
        sys.exit(1)
