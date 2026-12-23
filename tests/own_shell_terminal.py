"""An agent that a person started by hand in a shell of their own, in a tmux session named as mallee's are or in one of theirs: ended from
mallee, whichever way, it goes alone, with what it started; the shell stays, and so does what runs beside it. A switch or a hand-over that
would close the shell does nothing, and a fork leaves both.
Scripted agents, a private tmux: python3 tests/own_shell_terminal.py <mallee> --browser=chromium [--side=6] [part of a scene's name ...]"""
from __future__ import annotations

import json
import os
from pathlib import Path
import signal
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
    pathlib.Path(os.environ["HOME"], "itself").write_text(str(os.getpid()))
    pathlib.Path(os.environ["HOME"], "its").write_text(str(subprocess.Popen(["sleep", "986"]).pid))
    if pathlib.Path(os.environ["HOME"], "deaf").exists():
        for one in (signal.SIGTERM, signal.SIGHUP): signal.signal(one, signal.SIG_IGN)
"""))
LONG = "Paint the fence"   # (works till it is told to end)
OWN = ("own terminal", "own shell", "shell of your own")
SESSIONS = ("mallee-own", "work")   # (only the first is told apart by its name)


def runs(pid: str) -> bool: return Path(f"/proc/{pid}").exists()


class Shell:
    """The person's: a sleep in the background, then the agent in front, which the hook's own command tells mallee of."""

    def __init__(self, m: Mallee, session: str, agent: str, words: str, script: bool = False):
        """`script`: the agent is begun by one of the person's, which has more to do after it."""
        self.m, self.agent = m, agent
        mux(m.home, "new-session", "-d", "-s", "yard", "cat")   # (another of the person's: with its last pane tmux itself would end)
        self.pane = str(mux(m.home, "new-session", "-d", "-x", "140", "-y", "45", "-s", session, "-c", str(m.repo), "-P", "-F", "#{pane_id}",
                            "env", "HISTFILE=/dev/null", "bash", "--norc"))
        self.shell = str(mux(m.home, "display", "-pt", self.pane, "#{pane_pid}"))
        (m.home / "bin" / agent).write_text(STARTS)
        beside = m.home / "beside"
        typed_there(m, self.pane, f"sleep 987 & echo $! > {beside}")
        until("the sleep never began", lambda: beside.exists() and beside.read_text().strip())
        self.beside = beside.read_text().strip()
        begin = f"(exec -a {agent} python3 {m.home}/bin/{agent})"
        if script: (m.home / "work.sh").write_text(f"{begin}\necho on > {m.home}/went_on\nsleep 984\n")
        typed_there(m, self.pane, f"bash {m.home}/work.sh" if script else begin)
        until("the agent never began", lambda: (m.home / "launched").exists() and any(row[0] == self.pane for row in launched(m)))
        self.conv = next(row[1] for row in launched(m) if row[0] == self.pane)
        self.its = (m.home / "its").read_text()
        self.pid = (m.home / "itself").read_text()
        group = subprocess.run(["ps", "-o", "tpgid=", "-p", self.shell], text=True, stdout=subprocess.PIPE, check=True).stdout.strip()
        assert (self.pid == group) != script and runs(self.pid), f"the agent is {self.pid}, in front is {group}"
        subprocess.run([tui_terminal.BIN, "adopt", agent], cwd=m.repo, env={**m.env, "TMUX_PANE": self.pane}, check=True)
        assert label(m, self.pane, "agent") == agent and not label(m, self.pane, "started"), "mallee didn't take it in as one begun by hand"
        assert label(m, self.pane, "adopted") == f"group:{group}", label(m, self.pane, "adopted")
        if words:
            typed_there(m, self.pane, words)
            if "quick" in words: rests(m, agent, self.pane)
            mux(m.home, "set-option", "-p", "-t", self.pane, "@mallee_session", self.conv)   # (as its hook says it)

    def stays(self, when: str) -> None:
        there = self.pane in panes(self.m) and str(mux(self.m.home, "display", "-pt", self.pane, "#{pane_pid}")) == self.shell
        assert there and runs(self.shell) and runs(self.beside), \
            f"{when}: pane {'there' if there else 'GONE'}, shell {'runs' if runs(self.shell) else 'GONE'}, the sleep beside it {'runs' if runs(self.beside) else 'GONE'}"

    def let_go(self) -> None:
        """It counts as an agent's no more: by its label, or in the list of threads."""
        try: return until("", lambda: not label(self.m, self.pane, "agent"), 10)
        except AssertionError: pass
        with tab(self.m) as w: at = [row.get("at") or "" for row in w.told("home")["threads"]]
        assert not any(one.endswith("#" + self.pane) for one in at), f"the bare shell is still listed as {self.agent}: {at}"

    def answers(self) -> None:
        """It takes a command again, as the person's own."""
        typed_there(self.m, self.pane, "echo still $((40+2))")
        until("the shell takes nothing any more", lambda: "still 42" in screen(self.m, self.pane), 10)


def stops(m: Mallee) -> tuple[int, str]:
    said = subprocess.run([tui_terminal.BIN, "stop"], cwd=m.repo, env=m.env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    print("      says:", said.returncode, said.stdout, flush=True)
    return said.returncode, said.stdout


def ends(m: Mallee, s: Shell, way: str) -> None:
    """`stops`, where it is the command: that all went as it should."""
    if way == "command":
        code, said = stops(m)
        assert code == 0, f"mallee stop returned {code}: {said}"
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
        time.sleep(1)   # (tmux 3.4 loses a press that comes at once)
        found = at()
        assert found
        x, y = found
        t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in f"\033[<2;{x};{y}M\033[<2;{x};{y}m".encode()))
        t.expect("Delete…")
        time.sleep(1)   # (here too)
        t.click("Stop")
        return
    t = shown(m)
    if way == "slash": return sends(t, "/stop")
    t.keys("C-x")
    t.expect(f"Stop {s.agent}?")
    time.sleep(1)
    if way == "keys": t.keys("C-x")
    else: t.click("End the thread")


def ended(browser: Browser, m: Mallee, how: str) -> None:
    """Each way there is in the terminal: the agent ends, and nothing else of the person's."""
    way, session = how.split("_", 1)
    if way == "row":
        # (mallee's own must be another agent, to tell the rows apart, and has to run)
        other = m.home / "bin/codex"
        other.unlink(missing_ok=True)
        other.write_text((m.home / "bin/claude").read_text())
        other.chmod(0o755)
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
    s.let_go()
    # (one that mallee opened closes with its pane, as ever; `mallee stop` ends every one of the folder)
    assert (mallees in panes(m)) == (way != "command"), f"mallee's own agent {mallees}: {panes(m)}"
    if way == "thread": until("its thread isn't in the archive", lambda: s.conv in "".join(f.read_text() for f in m.home.rglob("mallee/archived")), 10)


def shown(m: Mallee) -> Terminal:
    """The terminal, with its thread in front, at rest."""
    t = opened(m, WORDS)
    t.expect("Done with it.")
    time.sleep(2)
    return t


def twice(t: Terminal) -> None:
    t.keys("C-x")
    t.expect("Stop claude?")
    time.sleep(1)
    t.keys("C-x")


def hard(browser: Browser, m: Mallee, how: str) -> None:
    """One that doesn't end when told to ("deaf"), or of which mallee has another process noted ("other"): said, and nothing is closed or
    killed; killed, it would leave the person's terminal without echo."""
    why, session = how.split("_", 1)
    m.agent("Count the pears")
    switching(m, "claude")
    if why == "deaf": (m.home / "deaf").touch()
    s = Shell(m, session, "claude", WORDS)
    if why == "other":
        # (with another group noted mallee asks claude's own file which conversation the process has)
        file = m.home / f".claude/sessions/{s.pid}.json"
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(json.dumps({"sessionId": s.conv}))
        mux(m.home, "set-option", "-p", "-t", s.pane, "@mallee_adopted", f"group:{s.beside}")
    t = shown(m)
    twice(t)
    time.sleep(8)
    print(f"      the agent {'runs' if runs(s.pid) else 'ended'}; the window:\n{whole(t)}", flush=True)
    s.stays("after its Stop")
    if why == "other" and session != "work":
        # (in a session of this name mallee goes by the process that is in front, never by the label: it knows the right one)
        assert not runs(s.pid) and not runs(s.its), "what mallee said it stopped runs on"
        s.answers()
        return s.let_go()
    assert runs(s.pid), "it was killed"
    assert any(one in whole(t) for one in ("Not stopped", "still runs", *OWN)), "it runs, and mallee doesn't say so"
    assert label(m, s.pane, "agent") == "claude", "it runs, and mallee let it go"


def script(browser: Browser, m: Mallee, session: str) -> None:
    """Begun by a script of the person's, which is of the same group: the agent ends, and the script goes on with what comes after it."""
    m.agent("Count the pears")
    switching(m, "claude")
    s = Shell(m, session, "claude", WORDS, script=True)
    twice(shown(m))
    until("the agent runs on", lambda: not runs(s.pid), 15)
    until("the script ended with it", lambda: (m.home / "went_on").exists(), 5)
    time.sleep(2)
    s.stays("after its end")
    front = subprocess.run(["ps", "-o", "tpgid=", "-p", s.shell], text=True, stdout=subprocess.PIPE, check=True).stdout.strip()
    assert front != s.shell, "the script ended too"
    s.let_go()


def left(browser: Browser, m: Mallee, session: str) -> None:
    """The agent ended by itself and nobody said so, as codex; the person runs something else there. `mallee stop` leaves that alone, and what the
    agent had started; it says that it has ended, and the shell is no thread's any more."""
    m.agent("Count the pears")
    switching(m, "claude")
    s = Shell(m, session, "claude", WORDS)
    os.kill(int(s.pid), signal.SIGKILL)
    until("it runs on", lambda: not runs(s.pid), 5)
    assert label(m, s.pane, "agent") == "claude", "its label is gone already: this shows nothing"
    front = m.home / "front"
    typed_there(m, s.pane, f"bash -c 'echo $$ > {front}; exec sleep 985'")
    until("the other program never began", lambda: front.exists() and front.read_text().strip())
    code, said = stops(m)
    time.sleep(4)
    s.stays("after mallee stop")
    assert runs(front.read_text().strip()), "what the person runs there was ended"
    assert runs(s.its), "what claude had started was ended"
    print("      what the person runs there, and what claude had started, goes on", flush=True)
    assert code == 0, f"mallee stop returned {code}: {said}"
    # (in a session of mallee's name the shell counted as no agent's before that)
    if session == "work": assert "claude has already ended. Your shell stays open." in said, said
    s.let_go()


def waiting(browser: Browser, m: Mallee, session: str) -> None:
    """A message waits while its agent is ended: it never reaches the person's shell, where Enter would run it."""
    m.agent("Count the pears")
    switching(m, "claude")
    s = Shell(m, session, "claude", LONG)
    t = opened(m, LONG)
    time.sleep(3)
    t.keys("-l", f"touch {m.home}/ran")
    time.sleep(1)
    t.keys("M-Enter")
    t.expect("waits")
    twice(t)
    until("the agent runs on", lambda: not runs(s.pid), 15)
    time.sleep(8)
    s.stays("after its end")
    print("      the shell shows:\n" + screen(m, s.pane), flush=True)
    assert not (m.home / "ran").exists() and "touch " not in screen(m, s.pane), "the message that waited went into the person's shell"
    s.answers()
    s.let_go()


def refused(s: Shell, said: list[str]) -> None:
    print("      says:", said, flush=True)
    s.stays("afterwards")
    assert runs(s.pid) and len(launched(s.m)) == 1, f"another one was started, or it ended: {launched(s.m)}"
    assert any(word in one for one in said for word in OWN), f"not said why: {said}"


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
    t = shown(m)
    sends(t, "/harness codex" if way == "harness" else f"/model {shops(agent)[0]}")
    said = feet(t, 5)
    if way == "harness" and "codex" in boxed(t) + " ".join(said) and not any(word in one for one in said for word in OWN):
        sends(t, "Mow the lawn, quick")   # (picked, it takes over with the next words)
        said += feet(t, 8)
    refused(s, said)


def typed_in(browser: Browser, m: Mallee, session: str) -> None:
    """Another model for one that takes it as a command: typed into it, and nothing is closed or started."""
    m.agent("Count the pears")
    switching(m, "claude")
    s = Shell(m, session, "claude", WORDS)
    t = shown(m)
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
    t = shown(m)
    picks(t, "/fork codex")
    taken_over(m, t, "codex", "Mow the lawn, quick", stays=s.pane)
    s.stays("after a fork")
    assert runs(s.pid), "the agent it was forked from ended"


if __name__ == "__main__":
    ends_cleanly()
    main(once(each(ended, *(f"{way}_{session}" for way in ("slash", "command", "keys", "thread", "row") for session in SESSIONS))
              | each(switched, *(f"{way}_{session}" for way in ("model", "harness", "browser") for session in SESSIONS))
              | each(hard, *(f"{why}_{session}" for why in ("deaf", "other") for session in SESSIONS))
              | each(script, *SESSIONS) | each(left, *SESSIONS) | each(waiting, *SESSIONS) | each(typed_in, *SESSIONS) | each(forked, *SESSIONS)))
