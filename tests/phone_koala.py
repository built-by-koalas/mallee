"""Run python3 tests/phone_koala.py target/debug/mallee. Only private, fake agents."""
import fcntl
import json
import os
from pathlib import Path
import queue
import shutil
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
    print("\033[2J\033[H──────────\n❯ \n──────────\n? for shortcuts", flush=True)
signal.signal(signal.SIGINT, stopped)
print("──────────\n❯ \n──────────\n? for shortcuts", flush=True)
for words in sys.stdin:
    if words.strip() == "fixture":
        # the sub's task is typed to it: taken without a word, as a reply would be told to the desktop's koala.
        # (Its tmux is the probe below: a pane starts with the PATH of who asked for it)
        print("──────────\n❯ \n──────────\n? for shortcuts", flush=True)
        continue
    with (home / (cid + ".input")).open("a") as log:
        print(words.strip(), file=log)
    with (dir / (cid + ".jsonl")).open("a") as out:
        for role, content in [("user", words.strip()), ("assistant", "Reply to " + words.strip())]:
            print(json.dumps(dict(type=role, cwd=os.getcwd(), message=dict(role=role, model=model,
                content=[dict(type="text", text=content)]))), file=out)
    if words.strip() == "first koala":
        (home / ".claude/sessions").mkdir(exist_ok=True)
        (home / f".claude/sessions/{os.getpid()}.json").write_text(json.dumps(dict(sessionId=cid)))
        print("❯ first koala\n⏺ Reply to first koala", flush=True)
    else:
        subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_session", cid], check=True)
    if words.strip() == "work":
        subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_state", "busy"], check=True)
        print("✻ Thinking… (1s)\n──────────\n❯ \n──────────\n? for shortcuts", flush=True)
        continue
    if words.strip() in ("multi", "repeated", "raw-again"):
        import termios, tty
        previous = termios.tcgetattr(0)
        tty.setcbreak(0)
        def tag(key, value):
            subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_" + key, value], check=True)
        def show(ready):
            basic = "❯ 1. Basic\n  2. All\nEnter to select · ↑/↓ to navigate · Esc to cancel"
            if words.strip() == "raw-again" and not ready:
                basic = "  1. Basic\n❯ 2. All\nEnter to select · ↑/↓ to navigate · Esc to cancel"
            boxes = ("  1. [✔] Core\n  2. [✔] Bench\n❯ Submit" if ready else
                     "❯ 1. [✔] Core\n  2. [ ] Bench\n  Submit")
            options = boxes + "\n↑/↓ to navigate · space to toggle · esc to cancel" if words.strip() == "multi" else basic
            print("\033[2J\033[HWhich build?\n" + options, flush=True)
        if words.strip() != "raw-again":
            tag("permission", "one")
            tag("state", "asks")
        show(False)
        with (home / (cid + ".keys")).open("wb", buffering=0) as keys:
            keys.write(os.read(0, 1))
            if words.strip() == "repeated":
                tag("permission", "two")
            show(True)
            keys.write(os.read(0, 1))
        termios.tcsetattr(0, termios.TCSANOW, previous)
        tag("state", "done")
        print("\033[2J\033[H", end="")
    if words.strip() == "ask":
        import termios, tty
        previous = termios.tcgetattr(0)
        tty.setcbreak(0)
        for key, value in [("state", "asks"), ("permission", "first")]:
            subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_" + key, value], check=True)
        print("\033[2J\033[HWhich build?\n❯ 1. Basic\n  2. All\nEnter to select · ↑/↓ to navigate · Esc to cancel", flush=True)
        (home / (cid + ".choice")).write_bytes(os.read(0, 1))
        termios.tcsetattr(0, termios.TCSANOW, previous)
        subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_state", "done"], check=True)
        print("\033[2J\033[H", end="")
    print("──────────\n❯ \n──────────\n? for shortcuts", flush=True)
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
    def extra(session, name, command="cat"):
        action = ["new-window", "-t", session + ":"] if session == space else ["new-session", "-s", session]
        p = mux(*action, "-dP", "-F", "#{pane_id}", "-n", name, command)
        for key, value in [("started", "1"), ("agent", "claude"), ("session", name)]:
            mux("set", "-p", "-t", p, "@mallee_" + key, value)
        return p

    other = extra(space, "other", r"""printf '──────────\n❯ \n──────────\n? for shortcuts\n'; cat > "$HOME/cold.input" """)
    sub = extra(space, "sub")
    mux("set", "-p", "-t", sub, "@mallee_parent", pane)
    project = extra("mallee-project", "project")
    named = extra(space, "claude-99")
    mux("set", "-pu", "-t", named, "@mallee_agent")
    # When Home first sees the agent, its name and parent must both be visible.
    tools = home / "probe"
    tools.mkdir()
    probe = tools / "tmux"
    probe.write_text(r'''#!/bin/sh
test "$3" = "$HOME/private.sock" || exit 1
if test "$4" = has-session && test "$#" = 4; then exit 1; fi
"$PRIVATE_TMUX" "$@" || exit $?
if test "$8" = @mallee_agent; then
  "$PRIVATE_TMUX" -S "$3" display -pt "$7" '#{@mallee_parent} #{@mallee_name}' > "$HOME/first-parent"
  "$PRIVATE_TMUX" -S "$3" set -pt "$7" @mallee_session fixture-sub
fi
''')
    probe.chmod(0o700)
    child = dict(env, PATH=str(tools) + os.pathsep + env["PATH"], PRIVATE_TMUX=shutil.which("tmux"), TMUX_PANE=pane)
    subprocess.run([binary, "sub", "start", "claude", "--new", "fixture"], cwd=config / "agent", env=child, timeout=12, check=True)
    assert (home / "first-parent").read_text().strip() == f"{pane} fixture"
    # These dummy subs have nothing to report. Otherwise after 15 seconds the desktop
    # legitimately types a missing-reply notice, interleaving it with our lock test.
    for dummy in mux("list-panes", "-a", "-F", "#{pane_id}", "-f", "#{@mallee_parent}").split():
        sent = mux("display", "-pt", dummy, "#{@mallee_sent}")
        mux("set", "-pt", dummy, "@mallee_reported", sent + ":replied:")
    print("PASS  sub already has a name and parent when discovery can first identify its agent")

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
            racing = phone.request("say", text="racing input", prompt=True)
        mux("set", "-p", "-t", pane, "@mallee_session", "changed")
        wrong = phone.request("say", text="wrong session", prompt=True)
        mux("set", "-p", "-t", pane, "@mallee_session", old)
        hand = phone.request("hand", agent="codex")
        escape = phone.request("say", text="escape\x1b", prompt=True)
        print("Refused", racing, wrong, hand, escape)
        assert all("error" in r for r in (racing, wrong, hand, escape))
        assert (home / (old + ".input")).read_text() == "desktop\n"
        print("PASS  second phone, overlapping input, changed conversation, handoff and control keys refused")
        said = phone.request("say", text="phone", prompt=True)
        print("Said from the phone", said)
        # The desktop's own message is some seconds old at most: until 3 are over nothing goes there from another mallee.
        if "Another message has just gone there." in said.get("error", ""):
            assert said["code"] == "busy" and (home / (old + ".input")).read_text() == "desktop\n"
            time.sleep(3)
            said = phone.request("say", text="phone", prompt=True)
        assert said.get("result") is True, said
        phone.until(lambda r: r.get("turn", {}).get("text") == "Reply to phone")
        desktop.expect("Reply to phone")
    finally:
        phone.close()
    assert mux("display", "-pt", pane, "#{@mallee_follower}") == owner
    assert (home / (old + ".input")).read_text() == "desktop\nphone\n"
    print("PASS  active untagged desktop beats the free pane, both see the transcript, one explicit send")

    # An installed agent's expired cache is never an acceptable startup choice.
    os.utime(cache / "models-pi.json", (1, 1))
    (home / "bin/pi").write_text('#!/bin/sh\ntest "$1" = --list-models || exit 1\nwhile test -d "$HOME" && ! test -e "$HOME/let-pi-finish"; do sleep .05; done\nprintf "example current\\n"\n')
    phone = Phone(home, "--sessions")
    try:
        host = phone.hello.pop("host")
        assert host and host != "this computer"
        assert phone.hello.pop("version")
        assert phone.hello == {"connect": 1, "koala": 1, "sessions": True, "home": 1}

        def event(name):
            return next((r for r in phone.events if r.get("event") == name), None) or phone.until(lambda r: r.get("event") == name)

        # One slow provider must not block choosing Claude or any other ready model.
        def ready(r):
            return r.get("event") == "agents" and sum(bool(a["models"]) for a in r["agents"]) >= 5
        try:
            early = next((r for r in phone.events if ready(r)), None) or phone.until(ready)
            by_name = {a["name"]: a for a in early["agents"]}
            assert by_name["claude"]["installed"] and not by_name["pi"]["models"]
            assert "error" in phone.request("new", agent="pi", model="test-pi", effort="")
        finally:
            (home / "let-pi-finish").touch()
        current = phone.until(lambda r: r.get("event") == "agents" and all(a["models"] for a in r["agents"]))
        catalog = {a["name"]: a for a in current["agents"]}
        assert set(catalog) == {"claude", "codex", "agy", "opencode", "pi", "grok"}
        assert all(a["models"] and a["installed"] for a in catalog.values())
        assert catalog["opencode"]["efforts"] == []
        pi_model = catalog["pi"]["models"][0]["id"]
        print("PASS  five catalogs arrived before pi finished, first pi model offered", pi_model)
        rows = event("koalas")["koalas"]
        assert {r["target"]["pane"] for r in rows} == {pane, other}, rows
        live, = [r["target"] for r in rows if r["current"]]
        assert live["pane"] == pane and live["conv"] == old
        for suspect in [sub, project, named]:
            pid = int(mux("display", "-pt", suspect, "#{pane_pid}"))
            conv = mux("display", "-pt", suspect, "#{@mallee_session}")
            assert phone.request("select", target=dict(live, pane=suspect, pid=pid, conv=conv))["code"] == "gone"
        assert "error" in phone.request("threads")
        assert "error" in phone.request("inbox-answer")
        assert "error" in phone.request("new", agent="sh", model="", effort="")
        assert "error" in phone.request("new", agent="claude", model="other", effort="")
        assert "error" in phone.request("new", agent="opencode", model="test-opencode", effort="max")
        print("PASS  only main koalas, foreground marker, driver catalog for six agents, no project or sub access")

        # A cold lookup must not choose a later request from the last 32 KiB.
        folder = next((home / ".claude/projects").iterdir())
        def record(name, **entry):
            with (folder / (name + ".jsonl")).open("a") as log:
                print(json.dumps(entry), file=log)

        record(old, type="custom-title", customTitle="Desktop build")
        for question in ["/model opus", "/goal Check the release", "x" * 40000, "A much later question"]:
            record("review", type="user", message=dict(role="user", content=question))
        titled = extra(space, "review")

        def titles():
            frame = phone.until(lambda r: any(k["target"]["pane"] == titled for k in r.get("koalas", [])))
            return {k["target"]["pane"]: (k["title"], k["target"]) for k in frame["koalas"]}

        first_titles = titles()
        assert first_titles[pane] == ("Desktop build", live), first_titles
        assert first_titles[titled][0] == "Check the release", first_titles
        record(old, type="custom-title", customTitle="Phone build")
        record("review", type="ai-title", aiTitle="Desktop build")
        renamed = titles()
        assert renamed[pane] == ("Phone build", live)
        assert renamed[titled] == ("Desktop build", first_titles[titled][1])
        print("PASS  full first request, preferred title, rename and reuse never change targets")

        # New hooks name sessions before a reader has seen even one line.
        empty = next(r["target"] for r in rows if r["target"]["pane"] == other)
        assert phone.request("select", target=empty).get("result") is True
        cold = phone.request("state")["result"]["target"]
        first = phone.request("say", target=empty, text="first words")
        print("Cold koala", cold, first)
        assert phone.request("home").get("result") is True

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
            assert phone.request("say", text=words, target=target).get("result") == {"through": 0}
            phone.until(lambda r: r.get("turn", {}).get("text") == "Reply to " + words)
            state = phone.request("state")["result"]
            assert state["conv"] == cid
            return state["target"]

        select(live, "Reply to phone")
        assert phone.request("select", target=live).get("result") is True
        assert phone.request("home").get("result") is True
        a = new("medium", "first koala")
        assert mux("display", "-pt", a["pane"], "#{@mallee_session}") == ""
        # no hook says its conversation: labelled with its own, if with any
        assert mux("display", "-pt", a["pane"], "#{@mallee_conv}") in ("", a["conv"])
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
        summary = next(r for r in rows if r["target"] == a)
        legacy = Phone(home, "--new", "--agent", "claude")
        try:
            joined = legacy.request("reconnect", id=b["conv"], pane=b["pane"])
            print("Legacy lease", joined, "home summary", summary["title"], summary["doing"])
        finally:
            legacy.close()
        q = phone.request("state")["result"]["asks"]
        if not q:
            q = phone.until(lambda r: r.get("event") == "state" and r.get("target") == b and r.get("asks"))["asks"]
        assert q["request"] and "Which build?" in q["text"]
        assert "error" in phone.request("say", text="1", target=b)
        mux("set", "-p", "-t", b["pane"], "@mallee_permission", "second")
        assert "error" in phone.request("answer", n=[1], target=b, question=q)
        choice = home / (b["conv"] + ".choice")
        assert not choice.exists()
        # the screen is read again a moment after the hook: until then the question is still the old one
        end = time.monotonic() + 8
        while (q2 := phone.request("state")["result"]["asks"])["prompt"] != q2["request"] and time.monotonic() < end:
            time.sleep(.1)
        assert q["request"] != q2["request"]
        assert phone.request("answer", n=[2], target=b, question=q2).get("result") is True
        select(a, "Reply to first koala")
        assert choice.read_text() == "2"
        select(live, "Reply to phone")
        select(b, "Reply to ask")
        assert (home / (a["conv"] + ".input")).read_text() == "first koala\n"
        assert (home / (b["conv"] + ".input")).read_text() == "ask\n"
        assert (home / (old + ".input")).read_text() == "desktop\nphone\n", repr((home / (old + ".input")).read_text())
        assert owner == mux("display", "-pt", pane, "#{@mallee_follower}")
        assert not (home / "unexpected-agent").exists()
        print("PASS  created two koalas, switched among three, rejected late input and stale permission, answered current prompt")

        select(a, "Reply to first koala")
        stopped = home / (a["conv"] + ".stopped")
        assert phone.request("say", text="work", target=a).get("result") == {"through": 2}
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
            recorded = (home / (old + ".input")).read_text()
            assert recorded == "desktop\nphone\n", repr(recorded)
        desktop.expect("Reply to desktop again")
        assert (home / (old + ".input")).read_text() == "desktop\nphone\ndesktop again\n", repr((home / (old + ".input")).read_text())
        print("PASS  selected the same chat twice, found a hookless transcript, stopped only the active fake, desktop input survived contention")

        desktop.keys("raw-again", "Enter")
        desktop.expect("Which build?")
        time.sleep(1)  # (a choice counts once the question has stood there for 0.7 s)
        desktop.keys("Up", "Enter")
        desktop_keys = home / (old + ".keys")
        for _ in range(100):
            if desktop_keys.exists() and desktop_keys.stat().st_size:
                break
            time.sleep(.05)
        time.sleep(.8)
        print("Desktop keys before replacement question", desktop_keys.read_bytes())

        def respond(mode, choices):
            target = new("medium", mode)
            q = phone.request("state")["result"]["asks"]
            if not q:
                q = phone.until(lambda r: r.get("event") == "state" and r.get("target") == target and r.get("asks"))["asks"]
            assert q["request"] and q["multi"] == (mode == "multi"), q
            result = phone.request("answer", target=target, question=q, n=choices)
            time.sleep(.2)
            return result, (home / (target["conv"] + ".keys")).read_bytes()

        multi, toggled = respond("multi", [1, 2])
        repeated, pressed = respond("repeated", [1])
        # its 1 was taken: the hook names another request already, in the same words and the same box
        assert multi.get("result") and toggled == b"2\n" and repeated.get("result") is True and pressed == b"1", (
            multi, toggled, repeated, pressed)
        # That one can't be told from the one answered: it is shown, and takes no key from here.
        end = time.monotonic() + 8
        while time.monotonic() < end:
            now = phone.request("state")["result"]
            if now["asks"] and now["asks"]["request"] == now["asks"]["prompt"]: break
            time.sleep(.1)
        second = phone.request("answer", target=now["target"], question=now["asks"], n=[1])
        time.sleep(.5)
        pressed = (home / (now["target"]["conv"] + ".keys")).read_bytes()
        print("The same asked again", second, pressed)
        assert "hasn't taken your answer yet" in second.get("error", "") and pressed == b"1", (now, second, pressed)
        print("PASS  multi-select submits under one lock, no delayed Enter into an identical replacement prompt, and no second answer")

        # A letter shortcut isn't proof that the resulting field still belongs to this question.
        cmd = r"""stty -icanon -echo; printf '  ┃  Which color?\n  ┃\n  ┃  1 (○) Red\n  ┃  2 (○) Blue\n  ┃  z (○) Type your answer here\n  ┃\n  ┃  ↑/↓ navigate · y copy     Enter:submit\n'; cat > "$HOME/grok.input" """
        grok = extra(space, "write-in", cmd)
        for key, value in [("agent", "grok"), ("state", "asks"), ("permission", "grok")]:
            mux("set", "-p", "-t", grok, "@mallee_" + key, value)
        mux("set", "-pu", "-t", grok, "@mallee_session")
        target = dict(agent="grok", pane=grok, pid=int(mux("display", "-pt", grok, "#{pane_pid}")), conv="")
        assert phone.request("select", target=target).get("result") is True
        q = phone.until(lambda r: r.get("event") == "state" and r.get("target") == target and r.get("asks"))["asks"]
        assert q["request"] and "color" in q["text"]
        for text in ("bad\x1b", "green"):
            assert "error" in phone.request("answer", target=target, question=q, text=text)
        assert (home / "grok.input").stat().st_size == 0
        print("PASS  no text delivered to an unverifiable write-in field")

        # opencode fades its tab bar as it asks: only the redraw counter names its question, and one that rested is told
        # A tmux before 3.8 doesn't count them: no request, however long it rests.
        counts = mux("display", "-pt", live["pane"], "#{pane_output_generation}")
        for name, redraws in [("fades", 6), ("spins", 10**6)]:
            pane = extra(space, name, r"""stty -icanon -echo; i=0
printf '\033[2J\033[H tab\n  ┃  Questions\n  ┃\n  ┃  Which plum?\n  ┃\n  ┃  1. Red\n  ┃     The red one.\n  ┃  2. Blue\n  ┃     The blue one.\n  ┃  3. Type your own answer\n  ┃\n  ┃  ↑↓ select  enter submit  esc dismiss\n  ┃\n'
(while [ $i -lt %d ]; do printf '\0337\033[H\033[48;5;%%dm tab\033[0m\0338' $((232 + i %% 9)); i=$((i+1)); sleep .1; done) &
dd bs=1 count=1 of="$HOME/%s.input" 2>/dev/null
printf '\033[2J\033[H  ┃\n  ┃  Build\n  ╹▀▀▀▀▀▀▀▀\n'; cat >> "$HOME/%s.input" """ % (redraws, name, name))
            mux("set", "-p", "-t", pane, "@mallee_agent", "opencode")
            mux("set", "-pu", "-t", pane, "@mallee_session")
            target = dict(agent="opencode", pane=pane, pid=int(mux("display", "-pt", pane, "#{pane_pid}")), conv="")
            assert phone.request("select", target=target).get("result") is True
            mine = lambda r: r.get("event") == "state" and r.get("target") == target and r.get("asks")
            if name == "spins" or not counts:
                end = time.monotonic() + 2
                while time.monotonic() < end:
                    q = phone.request("state")["result"]["asks"]
                    assert not q or q["request"] is None, q
                    time.sleep(.1)
                mux("kill-pane", "-t", pane)
                continue
            seen = len(phone.events)
            q = phone.until(lambda r: mine(r) and r["asks"]["request"])["asks"]
            asked = {r["asks"]["request"] for r in phone.events[seen:] if mine(r)}
            time.sleep(1.2)
            again = phone.request("state")["result"]["asks"]
            assert asked <= {None, q["request"]} and again["request"] == q["request"], (asked, q, again)
            q = again
            # what this older stream's state last read can be a second behind its request
            end = time.monotonic() + 3
            while q["prompt"] != q["request"] and time.monotonic() < end: q = phone.request("state")["result"]["asks"]
            assert q["request"] == again["request"]
            # (its number is the answer, and its box goes: an Enter after it would be the next question's)
            assert phone.request("answer", target=target, question=q, n=[1]).get("result") is True, phone.events[-1]
            time.sleep(.5)
            assert (home / "fades.input").read_bytes() == b"1"
        print("PASS  a question still being drawn has no request, and the one told after is the one answered" if counts else
              "PASS  a question that nothing names has no request on a tmux that doesn't count redraws")

        def interrupted(name, line, agent="codex"):
            banner = "■ Conversation interrupted - tell the model what to do differently." if agent == "codex" else "⎿ Interrupted · What should Claude do instead?"
            cmd = r"""printf '""" + banner + r"""\n──────────\n› %s\n──────────\n' '""" + line + """'; cat > "$HOME/""" + name + """.input" """
            pid = extra(space, name, cmd)
            for key, value in [("agent", agent), ("state", "busy" if not line else "done")]:
                mux("set", "-p", "-t", pid, "@mallee_" + key, value)
            mux("set", "-pu", "-t", pid, "@mallee_session")
            target = dict(agent=agent, pane=pid, pid=int(mux("display", "-pt", pid, "#{pane_pid}")), conv="")
            assert phone.request("select", target=target).get("result") is True
            phone.until(lambda r: r.get("event") == "state" and r.get("target") == target and r.get("interrupted"))
            return phone.request("say", text="next", target=target)

        draft, idle = interrupted("draft", "keep ──────── private"), interrupted("stale", "")
        claude = interrupted("claude-stop", "", "claude")
        print("Claude after Stop", claude)
        assert "error" in draft and idle.get("result"), (draft, idle)
        assert not (home / "draft.input").read_text() and (home / "stale.input").read_text() == "next\n"
        # An unfinished answer in a canonical tty must never combine with the phone's digit.
        options = r"\n".join(("❯ " if i == 1 else "  ") + str(i) + ". Build " + str(i) for i in range(1, 13))
        p = extra(space, "line", r"""stty -icanon -echo; printf 'Which build?\n""" + options + r"""\nEnter to select · ↑/↓ to navigate · Esc to cancel\n'
while ! test -f "$HOME/line-mode"; do sleep .03; done
stty icanon echo; touch "$HOME/canonical"
while ! test -f "$HOME/redraw"; do sleep .03; done
printf '\r\033[2K'; cat > "$HOME/line" """)
        mux("set", "-pt", p, "@mallee_state", "asks")
        mux("set", "-pt", p, "@mallee_permission", "line-1")
        line = dict(agent="claude", pane=p, pid=int(mux("display", "-pt", p, "#{pane_pid}")), conv="line")
        assert phone.request("select", target=line).get("result")
        ask = phone.until(lambda r: r.get("target") == line and r.get("asks"))["asks"]
        assert len(ask["options"]) == 12 and ask["request"]
        (home / "line-mode").touch()
        for _ in range(40):
            if (home / "canonical").exists(): break
            time.sleep(.05)
        else: raise AssertionError("terminal did not enter line mode")
        mux("send-keys", "-t", p, "1")
        assert mux("display", "-pt", p, "#{cursor_x}") == "1"
        (home / "redraw").touch()
        for _ in range(40):
            if mux("display", "-pt", p, "#{cursor_x}") == "0": break
            time.sleep(.05)
        else: raise AssertionError("canonical terminal did not redraw")
        assert not phone.request("state")["result"]["asks"].get("request")
        combined = phone.request("answer", question=ask, target=line, n=[2])
        time.sleep(.1)
        print("Answer with 1 already typed", combined, (home / "line").read_bytes())

        # A permission can replace the composer during paste, even before all options are drawn.
        def paste_race(name, more, keep=False):
            cmd = r"""stty -icanon -echo; printf '──────────\n❯ \n──────────\n'
dd bs=1 count=5 of="$HOME/NAME.pasted" 2>/dev/null
printf '\033[2J\033[HEDITORAllow this edit?\n❯ 1. Yes\nMORE'
cat > "$HOME/NAME.approval" """.replace("NAME", name).replace("MORE", more)
            cmd = cmd.replace("EDITOR", r"──────────\n❯ draft\n──────────\n" if keep else "")
            p = extra(space, name, cmd)
            race = dict(agent="claude", pane=p, pid=int(mux("display", "-pt", p, "#{pane_pid}")), conv=name)
            assert phone.request("select", target=race).get("result")
            sent = phone.request("say", target=race, text="draft")
            time.sleep(.2)
            assert (home / (name + ".pasted")).read_text() == "draft"
            keys = (home / (name + ".approval")).read_bytes()
            print("Approval after paste", name, sent, keys)
            return "error" in sent and not keys

        full = paste_race("paste-race", r"  2. No\nEnter to select · ↑/↓ to navigate · Esc to cancel\n")
        partial = paste_race("partial", "")
        appended = paste_race("below", "", keep=True)
        p = extra(space, "echo", r"""printf '──────────\n❯ \n──────────\n'; cat > "$HOME/echo" """)
        echo = dict(agent="claude", pane=p, pid=int(mux("display", "-pt", p, "#{pane_pid}")), conv="echo")
        assert phone.request("select", target=echo).get("result")
        words = "Why does it say not authenticated?"
        accepted = phone.request("say", target=echo, text=words)
        print("Quoted sign-in text", accepted)

        # A hookless Codex editor redraw would invalidate the question after Tab.
        cmd = r"""stty -icanon -echo; printf 'Question 1/1\nChoose one?\n› 1. Red\n  2. None of the above\n\ntab to add notes | enter to submit answer\n'
cat > "$HOME/note" """
        p = extra(space, "hookless-note", cmd)
        mux("set", "-pt", p, "@mallee_agent", "codex")
        note = dict(agent="codex", pane=p, pid=int(mux("display", "-pt", p, "#{pane_pid}")), conv="hookless-note")
        assert phone.request("select", target=note).get("result")
        ask = phone.until(lambda r: r.get("target") == note and r.get("asks"))["asks"]
        assert "error" in phone.request("answer", question=ask, target=note, text="Blue")
        print("Hookless note", ask["custom"], (home / "note").read_bytes())
        assert full and partial and appended and accepted.get("result") and (home / "echo").read_text() == words + "\n"
        assert "error" in combined and not (home / "line").read_bytes()
        assert (home / "note").stat().st_size == 0 and not ask["custom"]
        assert desktop_keys.read_bytes() == b"1" and claude.get("result")
        print("PASS  no extra desktop Enter, no permission after paste, no unsafe note, stale Stop hooks and drafts guarded")


        def untagged(agent, words):
            cmd = r"""printf '──────────\n \n──────────\n? for shortcuts\n'; read -r first
echo "$first" > "$HOME/agy.input"
printf '\033[2J\033[H> %s\nLocal reply\n──────────\n> \n──────────\n' "$first"
lease="$HOME/.gemini/antigravity-cli/presence/local.lock"
while ! test -f "$lease"; do sleep .05; done
exec 8<"$lease"
exec cat >> "$HOME/agy.input" """
            if agent == "pi":
                cmd = r"""printf '──────────\n \n──────────\n'; read -r first
echo "$first" > "$HOME/pi.input"
printf '\033[2J\033[H> %s\nRight here\n──────────\n \n──────────\n' "$first"
while ! test -f "$HOME/switch"; do sleep .05; done
printf '\033[2J\033[HNew session\n──────────\n \n──────────\n'; cat >> "$HOME/pi.input" """
            p = extra(space, agent, cmd)
            mux("set", "-pt", p, "@mallee_agent", agent)
            mux("set", "-pu", "-t", p, "@mallee_session")
            target = dict(agent=agent, pane=p, pid=int(mux("display", "-pt", p, "#{pane_pid}")), conv="")
            assert phone.request("select", target=target).get("result")
            assert phone.request("say", text=words, target=target).get("result")
            return target

        prefix = "repeated introduction " * 12
        agy = untagged("agy", prefix + "local request")
        base = home / ".gemini/antigravity-cli"

        def agy_file(name, text, answer="Other reply"):
            logs = base / "brain" / name / ".system_generated/logs"
            logs.mkdir(parents=True)
            with (logs / "transcript_full.jsonl").open("w") as out:
                print(json.dumps(dict(type="USER_INPUT", source="USER_EXPLICIT", content=text)), file=out)
                print(json.dumps(dict(type="PLANNER_RESPONSE", content=answer)), file=out)

        agy_file("elsewhere", "a different project")
        agy_file("sibling", prefix + "different request")
        def place(name):
            with (base / "history.jsonl").open("a") as history:
                print(json.dumps(dict(workspace=str(config / "agent"), conversationId=name)), file=history)
        place("sibling")
        time.sleep(1)
        unexpected = mux("display", "-pt", agy["pane"], "#{@mallee_conv}")
        print("Unrelated conversation adopted", unexpected or "none")
        marker = mux("display", "-pt", agy["pane"], "#{@mallee_phone_first}")
        assert phone.request("home").get("result")
        assert not unexpected and phone.request("select", target=agy).get("result")
        assert "error" in phone.request("say", text="second request", target=agy)
        assert marker and mux("display", "-pt", agy["pane"], "#{@mallee_phone_first}") == marker
        # Two phones may start with identical words, and the other pane may reply first.
        sibling = extra(space, "sibling", r"""printf '──────────\n> \n──────────\n'; cat > "$HOME/sibling.input" """)
        mux("set", "-pt", sibling, "@mallee_agent", "agy")
        mux("set", "-pu", "-t", sibling, "@mallee_session")
        duplicate = dict(agent="agy", pane=sibling, pid=int(mux("display", "-pt", sibling, "#{pane_pid}")), conv="")
        assert phone.request("select", target=duplicate).get("result")
        assert phone.request("say", target=duplicate, text=prefix + "local request").get("result")
        assert phone.request("select", target=agy).get("result")
        agy_file("identical", prefix + "local request", "Local reply")
        place("identical")
        time.sleep(1.6)
        assert phone.request("state")["result"]["target"] == agy
        assert (home / "sibling.input").read_text() == prefix + "local request\n"
        mux("set", "-pt", sibling, "@mallee_session", "identical")
        # Even an identical exchange and a leftover presence file cannot identify the pane.
        assert phone.request("home").get("result")
        exited = extra(space, "exited")
        mux("set", "-pt", exited, "@mallee_agent", "agy")
        mux("set", "-pu", "-t", exited, "@mallee_session")
        agy_file("orphan", prefix + "local request", "Local reply")
        place("orphan")
        mux("kill-pane", "-t", exited)
        presence = base / "presence"
        presence.mkdir()
        (presence / "orphan.lock").touch()
        assert phone.request("select", target=agy).get("result")
        time.sleep(1.6)
        assert phone.request("state")["result"]["target"] == agy
        assert not any(r.get("turn", {}).get("text") in ("Other reply", "Local reply") for r in phone.events)
        agy_file("local", prefix + "local request", "Local reply")
        (presence / "local.lock").touch()
        phone.until(lambda r: r.get("turn", {}).get("text") == "Local reply")
        assert phone.request("state")["result"]["target"] == dict(agy, conv="local")
        # labelled with its own conversation, if with any
        assert mux("display", "-pt", agy["pane"], "#{@mallee_conv}") in ("", "local")
        place("local")
        assert phone.request("home").get("result")
        select(dict(duplicate, conv="identical"), "Local reply")
        assert phone.request("home").get("result")
        print("PASS  only the open agy lock identifies an unplaced thread beside identical live and exited siblings")

        pi = untagged("pi", "New session")
        assert phone.request("home").get("result")
        folder = home / ".pi/agent/sessions" / ("-" + str(config / "agent").replace("/", "-") + "--")
        folder.mkdir(parents=True, exist_ok=True)

        def pi_file(name, text, answer=None):
            with (folder / f"stamp_{name}.jsonl").open("w") as out:
                for role, content in [("user", text), ("assistant", answer)]:
                    if content:
                        print(json.dumps(dict(type="message", message=dict(role=role, content=content))), file=out)

        pi_file("a", "New session", "Right here")
        assert phone.request("select", target=pi).get("result")
        # A delayed desktop association, not the matching words, identifies this conversation.
        time.sleep(1.2)
        assert phone.request("state")["result"]["target"] == pi
        mux("set", "-pt", pi["pane"], "@mallee_conv", "a")
        phone.until(lambda r: r.get("turn", {}).get("text") == "Right here")
        (home / "switch").touch()
        for _ in range(40):
            if mux("capture-pane", "-p", "-t", pi["pane"]).startswith("New session"):
                break
            time.sleep(.05)
        else:
            raise AssertionError("private pi did not switch")
        unnamed = phone.request("say", text="wrong chat", target=dict(pi, conv="a"))
        print("Send after hookless switch to identical banner", unnamed)
        pi_file("b", "new chat in Terminal")
        stale = phone.request("say", text="misdirected", target=dict(pi, conv="a"))
        mux("set", "-pt", pi["pane"], "@mallee_session", "b")

        def plain_pi(name, cmd, conversation=""):
            p = extra(space, name, cmd)
            mux("set", "-pt", p, "@mallee_agent", "pi")
            mux("set", "-pu", "-t", p, "@mallee_session")
            if conversation:
                mux("set", "-pt", p, "@mallee_conv", conversation)
            target = dict(agent="pi", pane=p, pid=int(mux("display", "-pt", p, "#{pane_pid}")), conv=conversation)
            assert phone.request("select", target=target).get("result")
            return target

        pi_file("short", "Hi", "Hello!")
        short = plain_pi("short", r"""printf '> Hi\nHello!\n──────────\n \n──────────\n'; cat > "$HOME/short.input" """, "short")
        phone.until(lambda r: r.get("turn", {}).get("text") == "Hello!")
        follow = phone.request("say", target=short, text="next")
        print("Send after short exchange", follow)
        slash = plain_pi("slash", r"""printf '──────────\n \n──────────\n'; read -r command
echo "$command" > "$HOME/slash.input"
printf '\033[2J\033[HThinking high\n──────────\n \n──────────\n'; cat >> "$HOME/slash.input" """)
        assert phone.request("say", target=slash, text="/thinking high").get("result")
        for _ in range(100):  # (drawn anew before the next one is typed there)
            if "Thinking high" in mux("capture-pane", "-p", "-t", slash["pane"]): break
            time.sleep(.05)
        assert phone.request("home").get("result")
        assert phone.request("select", target=slash).get("result")
        actual = phone.request("say", target=slash, text="First actual question")
        print("Send after a local command", actual)
        assert "error" in stale and (home / "pi.input").read_text() == "New session\n", stale
        assert "error" in unnamed
        assert follow.get("result") and (home / "short.input").read_text() == "next\n"
        assert actual.get("result") and (home / "slash.input").read_text() == "/thinking high\nFirst actual question\n"
        print("PASS  short exchanges, local commands and identical first prompts stay with their own panes")
        assert pi_model == "example/current", pi_model
        print("PASS  ignored an unplaced agy, recovered a late pi transcript and refused input after a hookless switch")

        # The session list, index or metadata can name a thread independently of its requests.
        cwd = str(config / "agent")
        def write(file, *rows):
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text("".join(json.dumps(row) + "\n" for row in rows))

        write(home / ".codex/sessions/2026/12/20/rollout-2026-12-20T12-00-00-review-code.jsonl",
              dict(type="session_meta", payload=dict(id="review-code", cwd=cwd)),
              dict(type="response_item", payload=dict(type="message", role="user", content=[dict(type="input_text", text="First words")])))
        write(home / ".codex/session_index.jsonl", dict(id="review-code", thread_name="Review the retry"))
        write(base / "cache/conversation_metadata.json", dict(conversations=dict(local=dict(
            summary=dict(Title="Run the tests", WorkspaceURIs=["file://" + cwd])))))
        with (folder / "stamp_short.jsonl").open("a") as f:
            print(json.dumps(dict(type="session_info", name="[iOS] Fix the build")), file=f)
        grok = home / ".grok/agent-host"
        project_id = "".join(c if c.isalnum() else "-" for c in cwd).lstrip("-")
        write(grok / "projects" / project_id / "agent-transcripts/release/release.jsonl",
              dict(role="user", message=dict(content=[dict(type="text", text="First words")])))
        write(grok / "sessions/release/meta.json", dict(title="Prepare the release"))
        (home / "data/opencode").mkdir(parents=True, exist_ok=True)
        write(home / "page.json", dict(data=[dict(id="tables", title="Format tables", location=dict(directory=cwd))]))
        write(home / "export.json", dict(info=dict(id="tables"), messages=[dict(type="user", text="First words")]))
        (home / "bin/opencode").write_text('#!/bin/sh\ncase "$1 $2" in\n"api GET") cat "$HOME/page.json";;\n"session export") cat "$HOME/export.json";;\n*) exit 1;;\nesac\n')
        for name, agent in [("review-code", "codex"), ("release", "grok"), ("tables", "opencode")]:
            mux("set", "-pt", extra(space, name), "@mallee_agent", agent)

        # A dotfiles repository enclosing the config folder is not koala's project.
        subprocess.run(["git", "init", "-q", str(config.parent)], env=env, check=True)
        # A host upgraded in place can already have a request-only summary for the whole file.
        previous = folder / "stamp_short.jsonl"
        stat = previous.stat()
        write(home / ".cache/mallee-threads/heads-14.json", {
            str(previous): [stat.st_mtime_ns, stat.st_size, ["Hi", "Hello!", 1, ""]]})
        enclosed = Phone(home, "--sessions")
        try:
            print("Koala root", enclosed.opened["root"])
            assert Path(enclosed.opened["root"]) == config / "agent"
            listing = enclosed.until(lambda r: "koalas" in r)["koalas"]
            assert any(k["target"] == live for k in listing)
            wanted = {old: "Phone build", "review-code": "Review the retry", "local": "Run the tests",
                      "short": "[iOS] Fix the build", "tables": "Format tables", "release": "Prepare the release"}
            shown = {k["target"]["conv"]: k["title"] for k in listing if k["target"]["conv"] in wanted}
            assert shown == wanted, shown
            with (folder / "stamp_short.jsonl").open("a") as f:
                print(json.dumps(dict(type="session_info", name="")), file=f)
            enclosed.until(lambda r: any(k["target"] == short and k["title"] == "Hi" for k in r.get("koalas", [])))
            print("PASS  all six provider titles win over the original request, clearing a title restores the request")
        finally:
            enclosed.close()
        assert empty == cold and first.get("result") == {"through": 0} and (home / "cold.input").read_text() == "first words\n"
        assert joined.get("code") == "occupied" and summary["title"] == "first koala" and summary["doing"] == "Reply to first koala"
        print("PASS  first prompt before transcript, fresh Home preview, legacy lease and isolated koala root")
    finally:
        phone.close()


tui_terminal.ends_cleanly()
with tempfile.TemporaryDirectory(prefix="koala-", dir="/tmp") as temp:
    root = Path(temp).resolve()
    try:
        exercise(root)
    finally:
        tui_terminal.end_servers(root)
