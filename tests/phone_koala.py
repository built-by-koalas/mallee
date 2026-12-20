"""Run python3 tests/phone_koala.py target/debug/mallee. Only private, fake agents."""
import fcntl
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading
import time

import tui_terminal

binary = tui_terminal.BIN
base = tui_terminal.environment
tui_terminal.environment = lambda home: dict(base(home), MALLEE_START="koala", TMUX_TMPDIR=str(home), SHELL="/bin/sh")


class Phone:
    def __init__(self, home, *flags):
        self.child = subprocess.Popen([binary, "connect", "--koala", *flags], cwd=home,
                                      env=tui_terminal.environment(home), stdin=subprocess.PIPE,
                                      stdout=subprocess.PIPE, text=True)
        self.rows = queue.Queue()
        self.events = []

        def read():
            for row in self.child.stdout:
                self.rows.put(json.loads(row))
            self.rows.put(None)

        threading.Thread(target=read, daemon=True).start()
        self.hello = self.until(lambda row: "connect" in row)
        self.opened = self.until(lambda row: row.get("event") == "opened")

    def until(self, condition):
        end = time.monotonic() + 12
        while time.monotonic() < end:
            try:
                row = self.rows.get(timeout=max(0, end - time.monotonic()))
            except queue.Empty:
                break
            if row is None:
                break
            if isinstance(row, dict):
                self.events.append(row)
                if condition(row):
                    return row
        raise AssertionError(self.events[-4:])

    def request(self, method, **params):
        print(json.dumps(dict(id=1, method=method, params=params)), file=self.child.stdin, flush=True)
        return self.until(lambda r: r.get("id") == 1)

    def close(self):
        self.child.stdin.close()
        assert self.child.wait(timeout=8) == 0


def exercise(root):
    home, _, config, fake = tui_terminal.prepare(root)
    env = tui_terminal.environment(home)
    (config / "hooks-off").touch()
    (config / "last").write_text("claude\nopus\n")
    fake.write_text('''#!/usr/bin/env python3
import json, os, re, subprocess, sys
from pathlib import Path
home, pane = Path.home(), os.environ["TMUX_PANE"]
cid = "chat-" + pane[1:]
dir = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", os.getcwd())
dir.mkdir(parents=True, exist_ok=True)
model = sys.argv[sys.argv.index("--model")+1] if "--model" in sys.argv else "opus"
(home / (cid + ".argv")).write_text(json.dumps(sys.argv[1:]))
print("? for shortcuts", flush=True)
for words in sys.stdin:
    with (home / (cid + ".input")).open("a") as log:
        print(words.strip(), file=log)
    with (dir / (cid + ".jsonl")).open("a") as out:
        for role, content in [("user", words.strip()), ("assistant", "Reply to " + words.strip())]:
            print(json.dumps(dict(type=role, cwd=os.getcwd(), message=dict(role=role, model=model,
                content=[dict(type="text", text=content)]))), file=out)
    subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_session", cid], check=True)
    print("? for shortcuts", flush=True)
''')
    fake.chmod(0o700)
    desktop = tui_terminal.Terminal(home, "desktop", cwd=home)
    desktop.expect("What should koala work on?")
    desktop.keys("desktop", "Enter")
    desktop.expect("Reply to desktop")

    def mux(*args):
        return subprocess.check_output(["tmux", "-S", str(home / "private.sock"), *args],
                                       env=env, text=True, timeout=4).strip()

    pane, space, owner = mux("list-panes", "-a", "-F", "#{pane_id} #{session_name} #{@mallee_follower}",
                             "-f", "#{@mallee_agent}").split()
    old = "chat-" + pane[1:]
    mux("set", "-pu", "-t", pane, "@mallee_koala_project")
    # A more recent free pane and a sub must not outrank the active desktop.
    def extra(session, name):
        action = ["new-window", "-t", session + ":"] if session == space else ["new-session", "-s", session]
        p = mux(*action, "-dP", "-F", "#{pane_id}", "-n", name, "cat")
        for key, value in [("started", "1"), ("agent", "claude"), ("session", name)]:
            mux("set", "-p", "-t", p, "@mallee_" + key, value)
        return p

    other = extra(space, "other")
    sub = extra(space, "sub")
    mux("set", "-p", "-t", sub, "@mallee_parent", pane)
    project = extra("mallee-project", "project")
    phone = Phone(home)
    try:
        assert phone.opened["pane"] == pane, (phone.opened, pane)
        phone.until(lambda r: r.get("turn", {}).get("text") == "Reply to desktop")
        assert mux("display", "-pt", pane, "#{@mallee_follower}") == owner
        assert mux("display", "-pt", pane, "#{@mallee_koala_project}") == ""
        assert (home / (old + ".input")).read_text() == "desktop\n"
        second = Phone(home, "--new", "--agent", "claude")
        try:
            assert second.request("reconnect", id=old, pane=pane)["code"] == "occupied"
        finally:
            second.close()
        with (config / "locks" / ("input-" + pane.encode().hex())).open("a") as held:
            fcntl.flock(held, fcntl.LOCK_EX)
            assert "error" in phone.request("say", text="racing input", prompt=True)
        mux("set", "-p", "-t", pane, "@mallee_session", "changed")
        assert "error" in phone.request("say", text="wrong session", prompt=True)
        mux("set", "-p", "-t", pane, "@mallee_session", old)
        assert "error" in phone.request("hand", agent="codex")
        assert "error" in phone.request("say", text="escape\x1b", prompt=True)
        assert (home / (old + ".input")).read_text() == "desktop\n"
        print("PASS  second phone, overlapping input, changed conversation, handoff and control keys refused")
        assert phone.request("say", text="phone", prompt=True).get("result") is True
        phone.until(lambda r: r.get("turn", {}).get("text") == "Reply to phone")
        desktop.expect("Reply to phone")
    finally:
        phone.close()
    assert mux("display", "-pt", pane, "#{@mallee_follower}") == owner
    assert (home / (old + ".input")).read_text() == "desktop\nphone\n"
    print("PASS  active untagged desktop beats the free pane, both see the transcript, one explicit send")


with tempfile.TemporaryDirectory(prefix="koala-", dir="/tmp") as temp:
    root = Path(temp).resolve()
    try:
        exercise(root)
    finally:
        for socket in [*root.glob("home/tmux-*/mallee-ui-*"), root / "mux", root / "home/private.sock"]:
            if socket.is_socket():
                subprocess.run(["tmux", "-S", str(socket), "kill-server"], capture_output=True)
