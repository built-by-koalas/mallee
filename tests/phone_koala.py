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
    cache = home / ".cache/mallee/driver"
    cache.mkdir(parents=True)
    for name in ("pi", "opencode", "agy", "grok"):
        (cache / f"models-{name}.json").write_text(json.dumps([dict(id="test-" + name, label=name.title())]))
    fake.write_text(r'''#!/usr/bin/env python3
import json, os, re, signal, subprocess, sys
from pathlib import Path
home, pane = Path.home(), os.environ["TMUX_PANE"]
cid = "chat-" + pane[1:]
dir = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", os.getcwd())
dir.mkdir(parents=True, exist_ok=True)
model = sys.argv[sys.argv.index("--model")+1] if "--model" in sys.argv else "opus"
(home / (cid + ".argv")).write_text(json.dumps(sys.argv[1:]))
def stopped(*_):
    (home / (cid + ".stopped")).touch()
    subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_state", "done"], check=True)
    print("\033[2J\033[H? for shortcuts", flush=True)
signal.signal(signal.SIGINT, stopped)
print("? for shortcuts", flush=True)
for words in sys.stdin:
    with (home / (cid + ".input")).open("a") as log:
        print(words.strip(), file=log)
    with (dir / (cid + ".jsonl")).open("a") as out:
        for role, content in [("user", words.strip()), ("assistant", "Reply to " + words.strip())]:
            print(json.dumps(dict(type=role, cwd=os.getcwd(), message=dict(role=role, model=model,
                content=[dict(type="text", text=content)]))), file=out)
    if words.strip() != "first koala":
        subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_session", cid], check=True)
    if words.strip() == "work":
        subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_state", "busy"], check=True)
        print("✻ Thinking… (1s)", flush=True)
        continue
    if words.strip() == "ask":
        for key, value in [("state", "asks"), ("permission", "first")]:
            subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_" + key, value], check=True)
        print("\033[2J\033[HWhich build?\n❯ 1. Basic\n  2. All\nEnter to select · ↑/↓ to navigate · Esc to cancel", flush=True)
        (home / (cid + ".choice")).write_text(input())
        subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_state", "done"], check=True)
        print("\033[2J\033[H", end="")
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

    phone = Phone(home, "--sessions")
    try:
        assert phone.hello == {"connect": 1, "koala": 1, "sessions": True}

        def event(name):
            return next((r for r in phone.events if r.get("event") == name), None) or phone.until(lambda r: r.get("event") == name)

        catalog = {a["name"]: a for a in event("agents")["agents"]}
        assert set(catalog) == {"claude", "codex", "agy", "opencode", "pi", "grok"}
        assert all(a["models"] and a["installed"] for a in catalog.values())
        assert catalog["opencode"]["efforts"] == [] and catalog["pi"]["models"][0]["id"] == "test-pi"
        rows = event("koalas")["koalas"]
        assert {r["target"]["pane"] for r in rows} == {pane, other}, rows
        live, = [r["target"] for r in rows if r["current"]]
        assert live["pane"] == pane and live["conv"] == old
        for suspect in [sub, project]:
            pid = int(mux("display", "-pt", suspect, "#{pane_pid}"))
            conv = mux("display", "-pt", suspect, "#{@mallee_session}")
            assert phone.request("select", target=dict(live, pane=suspect, pid=pid, conv=conv))["code"] == "gone"
        assert "error" in phone.request("threads")
        assert "error" in phone.request("inbox-answer")
        assert "error" in phone.request("new", agent="sh", model="", effort="")
        assert "error" in phone.request("new", agent="claude", model="other", effort="")
        assert "error" in phone.request("new", agent="opencode", model="test-opencode", effort="max")
        print("PASS  only main koalas, foreground marker, driver catalog for six agents, no project or sub access")

        def select(target, text):
            assert phone.request("select", target=target).get("result") is True
            phone.until(lambda r: r.get("turn", {}).get("text") == text)
            assert phone.request("state")["result"]["target"] == target

        def new(effort, words):
            assert phone.request("new", agent="claude", model="opus", effort=effort).get("result") is True
            target = phone.until(lambda r: r.get("event") == "state" and r.get("target"))["target"]
            cid = "chat-" + target["pane"][1:]
            argv = json.loads((home / (cid + ".argv")).read_text())
            assert argv[argv.index("--model")+1] == "opus" and argv[argv.index("--effort")+1] == effort
            assert not (home / (cid + ".input")).exists()
            assert phone.request("say", text=words, target=target).get("result") is True
            phone.until(lambda r: r.get("turn", {}).get("text") == "Reply to " + words)
            state = phone.request("state")["result"]
            assert state["conv"] == cid
            return state["target"]

        select(live, "Reply to phone")
        assert phone.request("select", target=live).get("result") is True
        assert phone.request("home").get("result") is True
        a = new("medium", "first koala")
        assert mux("display", "-pt", a["pane"], "#{@mallee_session}") == ""
        assert mux("display", "-pt", a["pane"], "#{@mallee_conv}") == a["conv"]
        b = new("high", "ask")
        assert a != b and b != live
        assert phone.request("say", text="late", target=a)["code"] == "gone"
        assert phone.request("interrupt", target=a)["code"] == "gone"
        assert phone.request("say", text="missing")["code"] == "gone"
        def waiting(r):
            return any(k["waiting"] and k["target"] == b for k in r.get("koalas", []))

        snapshot = next((r for r in reversed(phone.events) if waiting(r)), None)
        rows = (snapshot or phone.until(waiting))["koalas"]
        assert any(k["target"] == a and k["effort"] == "medium" and k["model"] == "opus" for k in rows)
        q = phone.request("state")["result"]["asks"]
        if not q:
            q = phone.until(lambda r: r.get("event") == "state" and r.get("target") == b and r.get("asks"))["asks"]
        assert q["request"] and "Which build?" in q["text"]
        assert "error" in phone.request("say", text="1", target=b)
        mux("set", "-p", "-t", b["pane"], "@mallee_permission", "second")
        assert "error" in phone.request("answer", n=[1], target=b, question=q)
        choice = home / (b["conv"] + ".choice")
        assert not choice.exists()
        q2 = phone.request("state")["result"]["asks"]
        assert q["request"] != q2["request"]
        assert phone.request("answer", n=[2], target=b, question=q2).get("result") is True
        select(a, "Reply to first koala")
        assert choice.read_text() == "2"
        select(live, "Reply to phone")
        select(b, "Reply to ask")
        assert (home / (a["conv"] + ".input")).read_text() == "first koala\n"
        assert (home / (b["conv"] + ".input")).read_text() == "ask\n"
        assert (home / (old + ".input")).read_text() == "desktop\nphone\n"
        assert owner == mux("display", "-pt", pane, "#{@mallee_follower}")
        assert not (home / "unexpected-agent").exists()
        print("PASS  created two koalas, switched among three, rejected late input and stale permission, answered current prompt")

        select(a, "Reply to first koala")
        stopped = home / (a["conv"] + ".stopped")
        assert phone.request("say", text="work", target=a).get("result") is True
        phone.until(lambda r: r.get("turn", {}).get("text") == "Reply to work")
        for _ in range(60):
            if phone.request("state")["result"]["busy"] and mux("display", "-pt", a["pane"], "#{@mallee_state}") == "busy":
                break
            time.sleep(.05)
        else:
            raise AssertionError(phone.events[-3:])
        assert phone.request("interrupt", target=a).get("result") is True
        for _ in range(80):
            if stopped.exists():
                break
            time.sleep(.05)
        assert stopped.exists(), (phone.request("state"), [r for r in phone.events if r.get("event") == "note"][-3:])
        with (config / "locks" / ("input-" + pane.encode().hex())).open("a") as held:
            fcntl.flock(held, fcntl.LOCK_EX)
            desktop.keys("desktop again", "Enter")
            time.sleep(.5)
            assert (home / (old + ".input")).read_text() == "desktop\nphone\n"
        desktop.expect("Reply to desktop again")
        assert (home / (old + ".input")).read_text() == "desktop\nphone\ndesktop again\n"
        print("PASS  selected the same chat twice, found a hookless transcript, stopped only the active fake, desktop input survived contention")
    finally:
        phone.close()


with tempfile.TemporaryDirectory(prefix="koala-", dir="/tmp") as temp:
    root = Path(temp).resolve()
    try:
        exercise(root)
    finally:
        for socket in [*root.glob("home/tmux-*/mallee-ui-*"), root / "mux", root / "home/private.sock"]:
            if socket.is_socket():
                subprocess.run(["tmux", "-S", str(socket), "kill-server"], capture_output=True)
