"""An agent that a person started by hand in a shell of their own, in a tmux session named as mallee's are or in one of theirs: ended from
mallee, whichever way, it goes alone, with what it started; the shell stays, and so does what runs beside it. A switch or a hand-over that
would close the shell does nothing, and a fork leaves both.
Scripted agents, a private tmux: python3 tests/own_shell_terminal.py <mallee> --browser=chromium [--side=6] [part of a scene's name ...]"""
from __future__ import annotations

from pathlib import Path
import subprocess
import time

from playwright.sync_api import Browser

from phone_home import mux
from switch_ends import chosen, each, label, opened, tab, typed_there
from switch_terminal import SWITCHED, boxed, changed, feet, launched, panes, picks, rests, screen, sends, shops, switching, taken_over, typed, whole
import tui_terminal
from tui_terminal import Terminal, ends_cleanly
from web_harness import Mallee, main, until
from web_long import once

WORDS = "Paint the gate, quick"
# switch_terminal's stand-in, that has a program of its own running, as an agent has a server or a command; and with "deaf" there takes no TERM or HUP
STARTS = changed(SWITCHED, ("import json, os, re, select, subprocess, sys, textwrap, time, tty\n", """import json, os, re, select, subprocess, sys, textwrap, time, tty
import pathlib, signal
if os.isatty(0):
    pathlib.Path(os.environ["HOME"], "its").write_text(str(subprocess.Popen(["sleep", "986"]).pid))
    if pathlib.Path(os.environ["HOME"], "deaf").exists():
        for one in (signal.SIGTERM, signal.SIGHUP): signal.signal(one, signal.SIG_IGN)
"""))
SESSIONS = ("mallee-own", "work")   # (only the first is told apart by its name)


def runs(pid: str) -> bool: return Path(f"/proc/{pid}").exists()


class Shell:
    """The person's: a sleep in the background, then the agent in front, which the hook's own command tells mallee of."""

    def __init__(self, m: Mallee, session: str, agent: str, words: str):
        self.m, self.agent = m, agent
        self.pane = str(mux(m.home, "new-session", "-d", "-x", "140", "-y", "45", "-s", session, "-c", str(m.repo), "-P", "-F", "#{pane_id}",
                            "env", "HISTFILE=/dev/null", "bash", "--norc"))
        self.shell = str(mux(m.home, "display", "-pt", self.pane, "#{pane_pid}"))
        (m.home / "bin" / agent).write_text(STARTS)
        beside = m.home / "beside"
        typed_there(m, self.pane, f"sleep 987 & echo $! > {beside}")
        until("the sleep never began", lambda: beside.exists() and beside.read_text().strip())
        self.beside = beside.read_text().strip()
        typed_there(m, self.pane, f"(exec -a {agent} python3 {m.home}/bin/{agent})")
        until("the agent never began", lambda: (m.home / "launched").exists() and any(row[0] == self.pane for row in launched(m)))
        self.conv = next(row[1] for row in launched(m) if row[0] == self.pane)
        self.its = (m.home / "its").read_text()
        self.pid = subprocess.run(["ps", "-o", "tpgid=", "-p", self.shell], text=True, stdout=subprocess.PIPE, check=True).stdout.strip()
        assert self.pid not in (self.shell, self.beside) and runs(self.pid), f"which one is the agent? {self.pid}"
        subprocess.run([tui_terminal.BIN, "adopt", agent], cwd=m.repo, env={**m.env, "TMUX_PANE": self.pane}, check=True)
        assert label(m, self.pane, "agent") == agent and not label(m, self.pane, "started"), "mallee didn't take it in as one begun by hand"
        if words:
            typed_there(m, self.pane, words)
            rests(m, agent, self.pane)
            mux(m.home, "set-option", "-p", "-t", self.pane, "@mallee_session", self.conv)   # (as its hook says it)

    def stays(self, when: str) -> None:
        there = self.pane in panes(self.m) and str(mux(self.m.home, "display", "-pt", self.pane, "#{pane_pid}")) == self.shell
        assert there and runs(self.shell) and runs(self.beside), \
            f"{when}: pane {'there' if there else 'GONE'}, shell {'runs' if runs(self.shell) else 'GONE'}, the sleep beside it {'runs' if runs(self.beside) else 'GONE'}"

    def answers(self) -> None:
        """It takes a command again, as the person's own."""
        typed_there(self.m, self.pane, "echo still $((40+2))")
        until("the shell takes nothing any more", lambda: "still 42" in screen(self.m, self.pane), 10)


def ends(m: Mallee, s: Shell, way: str) -> None:
    if way == "command":
        print("      says:", subprocess.run([tui_terminal.BIN, "stop"], cwd=m.repo, env=m.env, text=True, stdout=subprocess.PIPE, check=True).stdout, flush=True)
        return
    if way == "row":
        t = Terminal(m.home, cwd=m.repo)
        t.expect("PROJECTS")
        time.sleep(3)
        def at() -> tuple[int, int] | None:
            """Told nothing, it is in the list by its agent's name."""
            return next(((line.index(s.agent) + 2, y) for y, line in enumerate(whole(t).splitlines(), 1) if s.agent in line.split("│")[0] and y > 3), None)
        if not at(): t.click("main checkout")
        until("it has no row", at, 15)
        found = at()
        assert found
        x, y = found
        t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in f"\033[<2;{x};{y}M\033[<2;{x};{y}m".encode()))
        t.expect("Delete…")
        time.sleep(1)   # (tmux 3.4 loses a press that comes at once)
        t.click("Stop")
        return
    t = opened(m, WORDS)
    t.expect("Done with it.")
    time.sleep(2)
    if way == "slash": return sends(t, "/stop")
    t.keys("C-x")
    t.expect(f"Stop {s.agent}?")
    time.sleep(1)
    if way == "keys": t.keys("C-x")
    else: t.click("End the thread")


def ended(browser: Browser, m: Mallee, how: str) -> None:
    """Each way there is in the terminal: the agent ends, and nothing else of the person's."""
    way, session = how.split("_", 1)
    mallees = m.agent("Count the pears", program="codex" if way == "row" else "claude")
    switching(m, "claude")
    s = Shell(m, session, "claude", "" if way == "row" else WORDS)
    s.stays("before anything")
    ends(m, s, way)
    until("the agent runs on", lambda: not runs(s.pid), 15)
    until("what it started runs on", lambda: not runs(s.its), 5)
    time.sleep(2)   # (what goes with it goes in that time)
    s.stays("after its end")
    s.answers()
    # (one that mallee opened closes with its pane, as ever; `mallee stop` ends every one of the folder)
    assert (mallees in panes(m)) == (way != "command"), f"mallee's own agent {mallees}: {panes(m)}"
    if way == "thread": until("its thread isn't in the archive", lambda: s.conv in "".join(f.read_text() for f in m.home.rglob("mallee/archived")), 10)


def hard(browser: Browser, m: Mallee, how: str) -> None:
    """One that doesn't end when told to ("deaf"), or of which mallee has another process noted ("other"): ended alone all the same, or said
    that it was not stopped. Its shell is never closed for it."""
    why, session = how.split("_", 1)
    m.agent("Count the pears")
    switching(m, "claude")
    if why == "deaf": (m.home / "deaf").touch()
    s = Shell(m, session, "claude", WORDS)
    if why == "other": mux(m.home, "set-option", "-p", "-t", s.pane, "@mallee_adopted", f"group:{s.beside}")
    t = opened(m, WORDS)
    t.expect("Done with it.")
    time.sleep(2)
    t.keys("C-x")
    t.expect("Stop claude?")
    time.sleep(1)
    t.keys("C-x")
    time.sleep(10)
    print(f"      the agent {'runs' if runs(s.pid) else 'ended'}; the window:\n{whole(t)}", flush=True)
    s.stays("after its Stop")
    if runs(s.pid): assert "Not stopped" in whole(t) or "still runs" in whole(t), "it runs, and mallee doesn't say so"
    else: s.answers()


def refused(s: Shell, said: list[str]) -> None:
    print("      says:", said, flush=True)
    s.stays("afterwards")
    assert runs(s.pid) and len(launched(s.m)) == 1, f"another one was started, or it ended: {launched(s.m)}"
    assert any("own terminal" in one or "own shell" in one for one in said), f"not said why: {said}"


def switched(browser: Browser, m: Mallee, how: str) -> None:
    """Another model, for one that has to be started again for it, or another agent: refused, and why; it and the shell stay."""
    way, session = how.split("_", 1)
    agent = "claude" if way == "harness" else "agy"
    m.agent("Count the pears")
    switching(m, agent)
    switching(m, "codex")
    s = Shell(m, session, agent, WORDS)
    if way == "browser":
        with tab(m) as w:
            w.lists(f"{agent}:{s.conv}")
            state = w.open(f"{agent}:{s.conv}")
            has = chosen(agent, state["model"], state["effort"])
            said = w.ask("switch", {"thread": f"{agent}:{s.conv}", "target": state["target"], "from": has, "to": chosen(agent, shops(agent)[0])})
            time.sleep(8)
        return refused(s, [said.get("error", str(said))])
    t = opened(m, WORDS)
    t.expect("Done with it.")
    time.sleep(2)
    sends(t, "/harness codex" if way == "harness" else f"/model {shops(agent)[0]}")
    said = feet(t, 5)
    if way == "harness" and "codex" in boxed(t) + " ".join(said) and not any("own" in one for one in said):
        sends(t, "Mow the lawn, quick")   # (picked, it takes over with the next words)
        said += feet(t, 8)
    refused(s, said)


def typed_in(browser: Browser, m: Mallee, session: str) -> None:
    """Another model for one that takes it as a command: typed into it, and nothing is closed or started."""
    m.agent("Count the pears")
    switching(m, "claude")
    s = Shell(m, session, "claude", WORDS)
    t = opened(m, WORDS)
    t.expect("Done with it.")
    time.sleep(2)
    sends(t, "/model haiku")
    until("it was never typed", lambda: typed(m) == ["/model haiku"], 15)
    time.sleep(3)
    s.stays("after /model")
    assert runs(s.pid) and len(launched(m)) == 1, f"another one was started, or it ended: {launched(m)}"


def forked(browser: Browser, m: Mallee, session: str) -> None:
    m.agent("Count the pears")
    switching(m, "claude")
    switching(m, "codex")
    s = Shell(m, session, "claude", WORDS)
    t = opened(m, WORDS)
    t.expect("Done with it.")
    time.sleep(2)
    picks(t, "/fork codex")
    taken_over(m, t, "codex", "Mow the lawn, quick", stays=s.pane)
    s.stays("after a fork")
    assert runs(s.pid), "the agent it was forked from ended"


if __name__ == "__main__":
    ends_cleanly()
    main(once(each(ended, *(f"{way}_{session}" for way in ("slash", "command", "keys", "thread", "row") for session in SESSIONS))
              | each(switched, *(f"{way}_{session}" for way in ("model", "harness", "browser") for session in SESSIONS))
              | each(hard, *(f"{why}_{session}" for why in ("deaf", "other") for session in SESSIONS)) | each(typed_in, *SESSIONS) | each(forked, *SESSIONS)))
