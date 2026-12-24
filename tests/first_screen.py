"""An agent that begins with a screen mallee doesn't know (an update, a first run). Run with python3 tests/first_screen.py /path/to/mallee [scene…].

Private home and tmux, a made-up codex."""
from functools import partial
from pathlib import Path
import sys
import time
from run_all import run_all
from second_task import FIRST, Lead, ends, until
from tui_terminal import Terminal, ends_cleanly, isolated

# It draws a screen that is no box and holds still. ~/got: every byte it is sent. Once ~/answered is there, its box.
FIRST_SCREEN = r'''#!/usr/bin/env python3
import os, select, sys, tty
from pathlib import Path
home = Path.home()
tty.setraw(0)
os.write(1, b"\033[2J\033[HA new version is out.\r\n\r\n  Press u to update, any other key to go on.")
box = False
while True:
    if not box and (home / "answered").exists():
        box = True
        rule = "\u2500" * (os.get_terminal_size().columns - 1)
        os.write(1, ("\033[2J\033[H" + "\r\n".join([rule, "\u203a ", rule, "  GPT-6.3-Astra \u00b7 ~/shop"])).encode())
    if select.select([0], [], [], .1)[0]:
        with (home / "got").open("ab") as f: f.write(os.read(0, 65536))
'''
SAID = "codex shows something Mallee doesn't know"


def got(home: Path) -> bytes: return (home / "got").read_bytes() if (home / "got").exists() else b""


def a_person_s_enter_never_reaches_the_screen_nobody_saw(root: Path) -> None:
    lead = Lead(root)
    (lead.home / "bin/codex").write_text(FIRST_SCREEN)
    t = Terminal(lead.home, cwd=lead.repo)
    t.expect("PROJECTS")
    time.sleep(1)
    t.click("    New thread  ")
    t.expect("←→ agent")
    t.keys("/agent codex", "Enter")
    t.expect("What should codex work on?")
    t.keys("-l", FIRST)
    t.expect(FIRST)
    t.keys("Enter")
    screen = lambda: t.tmux("capture-pane", "-pt", t.target)
    began = time.monotonic()
    # an Enter at every moment of it: while it loads, as it is found out, and on the line that says so
    while time.monotonic() - began < 15:
        t.keys("Enter")
        time.sleep(.2)
        assert "A new version is out." not in screen(), f"its terminal opened by itself:\n{screen()}"
        assert not got(lead.home), f"an Enter reached the screen nobody saw: {got(lead.home)!r}"
    assert SAID in screen() and FIRST in screen(), f"the line or the words are missing:\n{screen()}"
    t.keys("C-\\")
    t.expect("A new version is out.")
    t.keys("C-\\")
    until(lambda: FIRST in screen(), lambda: f"not back with the words:\n{screen()}")
    t.keys("Enter")
    until(lambda: SAID in screen(), lambda: f"Enter doesn't say the line again:\n{screen()}")
    t.click(SAID)
    t.expect("A new version is out.")
    t.keys("C-\\")
    (lead.home / "answered").touch()
    time.sleep(3)
    assert not got(lead.home), f"sent with no Enter of the person's once its box came: {got(lead.home)!r}"
    t.keys("Enter")
    until(lambda: FIRST.encode() in got(lead.home), lambda: f"not sent by the person's Enter:\n{screen()}")
    assert got(lead.home).count(FIRST.encode()) == 1, got(lead.home)
    print("PASS  no Enter reaches an unseen screen; its terminal opens by key or click, the words are kept and go by Enter")


def a_lead_s_task_is_kept_and_given_once_when_the_box_is_there(root: Path) -> None:
    lead = Lead(root)
    (lead.home / "bin/codex").write_text(FIRST_SCREEN)
    began = time.monotonic()
    code, said = ends(lead.begin("start", "codex", "--name", "trim", FIRST))
    took = time.monotonic() - began
    print("      the lead read:", (code, said), flush=True)
    assert code == 0 and "trim has started but not its task: the task is kept, and goes when trim is ready. trim waits at its first screen: answer it in its terminal." in said, said
    assert took < 20, f"said after {took:.0f} s"
    lead.sub("wait", "trim", "--timeout", "4")
    assert not got(lead.home) and FIRST in lead.kept(), (got(lead.home), lead.kept())
    (lead.home / "answered").touch()
    lead.sub("wait", "trim", "--timeout", "12")
    until(lambda: FIRST.encode() in got(lead.home), lambda: f"not given once its box is there: {got(lead.home)!r}, kept {lead.kept()!r}")
    assert got(lead.home).count(FIRST.encode()) == 1, got(lead.home)
    print("PASS  a lead's task waits at a first screen mallee doesn't know, and is given once when the box is there")


def a_lead_hears_it_was_not_given_where_the_helper_is_stopped(root: Path) -> None:
    lead = Lead(root)
    (lead.home / "bin/codex").write_text(FIRST_SCREEN)
    ends(lead.begin("start", "codex", "--name", "trim", FIRST))
    code, said = lead.sub("stop", "trim")
    print("      the lead read:", (code, said), flush=True)
    assert code == 0 and "Its task was not given." in said and not got(lead.home), (said, got(lead.home))
    print("PASS  stopped before its box was there, the lead is told that its task was not given")


SCENES = [a_person_s_enter_never_reaches_the_screen_nobody_saw, a_lead_s_task_is_kept_and_given_once_when_the_box_is_there, a_lead_hears_it_was_not_given_where_the_helper_is_stopped]

if __name__ == "__main__":
    ends_cleanly()
    if not run_all(partial(isolated, s) for s in SCENES if not sys.argv[2:] or s.__name__ in sys.argv[2:]): sys.exit(1)
