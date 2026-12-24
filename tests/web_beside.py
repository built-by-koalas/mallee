"""The terminal and the browser on one thread, both at once. Run with python3 tests/web_beside.py target/debug/mallee [scene…].

The browser here is its requests alone, so that two presses can be a few milliseconds apart. Private home, tmux and port."""
from functools import partial
import http.client
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import uuid

import tui_terminal
import words_terminal
from run_all import run_all
from tui_terminal import end_servers, ends_cleanly
from words_terminal import Garden, answers, until

base = tui_terminal.environment
START = ""


def hosted(home):
    """As a person has it: mallee in a window host of its own, not told to start "here"."""
    return dict(base(home), MALLEE_START=START)


tui_terminal.environment = hosted


def patched(agent, *changes):
    for old, new in changes:
        assert agent.count(old) == 1, f"the stand-in changed: {old}"
        agent = agent.replace(old, new)
    return agent


# Also writes down each byte it gets, and each message that came while it worked. "ask twice" asks the same again at
# once, "deaf" doesn't read for five seconds once it asks; a "slow" turn takes two seconds, a "late" one shows nothing for
# ten; a "mute" one is over without a word, its hook still busy; "deafer" is ten seconds; a "taker" reads its
# keys at once and acts on them ten seconds later ("taker60": sixty), a spinner running all the while; a "thrower" loses
# the first key; "run 1.5" wants to run the same command twice, 1.5 s apart ("run long 1.5": one of 200 lines; "run bare 1.5": the first one's result isn't written down), "tick" asks for several, "tick bar" with claude's bar and its review; "edit 1.5" to edit a file twice, in boxes taller than the window; "helpers": two ask at once, the hook of the second comes while the first one's box stands, for ten seconds; "sticky" words stand in its box
# for two more; "plan" asks to start a plan, "plan older" in other words, "plan file" with a file beside its words, "plan wordless file" with only that, "plan rests file" is sent back and rests; a command begins no turn, and is in the conversation only with "sonnet";
# an "unread" one, and its Stop, get into the conversation four seconds after that Stop, and what it says of the Stop leaves
# its screen a second before, as when a menu opens there; a "broken" turn fails; "/compact" works for five seconds, and no hook tells of it.
words_terminal.CLAUDE = patched(
    words_terminal.CLAUDE,
    ("    buf += os.read(0, 65536)\n", "    got = os.read(0, 65536)\n    with (home / 'keys').open('ab') as f: f.write(got)\n    buf += got\n"
     "    end, taker = time.time() + taker if asks and taker else 0, taker if not asks else 0\n"
     "    while time.time() < end:\n"
     "        if select.select([0], [], [], .1)[0]:\n"
     "            got = os.read(0, 65536); buf += got\n"
     "            with (home / 'keys').open('ab') as f: f.write(got)\n"
     "        draw()\n"),
    ("    global busy\n    told(words);", "    global busy, began, unread\n    began = time.time(); unread = [] if 'unread' in words else unread; told(words);"),
    ('if busy and (not busy.startswith("work")', 'if busy and (not busy.startswith("slow") or time.time() > began + 2) and (not busy.startswith("/compact") or time.time() > began + 5) and (not busy.startswith("work")'),
    ("            asks = True\n", "            call = 't1'; pause = float(words.split()[-1]) if 'pause' in words else 0; asks, more, deaf = True, 'twice' in words, 10 if 'deafer' in words else 5 if 'deaf' in words else 0; helpers, other = 'helpers' in words, any(w in words for w in ('helpers', 'thrower', 'other')); second = False; deaf = 7 if helpers else deaf; more = more or helpers; taker = 60 if 'taker60' in words else 10 if 'taker' in words else 0; spins, thrower = taker, 'thrower' in words\n"),
    ("        draw()\n    if not select.select(", "        draw()\n        if asks and deaf: time.sleep(3 if helpers else 0); hook('PermissionRequest', tool_name='AskUserQuestion') if helpers else None; time.sleep(deaf); deaf = 0\n    if tough and time.time() > tough: tough = 0; stop(True); draw()\n    if read_at and time.time() > read_at: rows, unread, read_at = unread, None, 0; [write(k, c, **m) for k, c, m in rows]\n    if read_at and time.time() > read_at - 1 and any('Interrupted' in x for x in said): said[:] = [x for x in said if 'Interrupted' not in x]; draw()\n    if late and time.time() > late[1]: words, late = late[0], None; begin(words); draw()\n    if due and time.time() > due: leave(); draw()\n    if anew and time.time() > anew: anew, asks = 0, True; again(); draw()\n    if sticky and time.time() > sticky: field, sticky = '', 0; draw()\n    if not select.select("),
    ('if c in "12\\r": asks = False; write(', 'if plan == "run": ran(c)\n                elif plan == "tick": tick(c)\n                elif plan == "doors": door(c)\n                elif thrower: thrower = False\n                elif c in "12\\r": asks, more = more, False; write('),
    ('            buf = b""\n            stop(); draw()', '            buf = b""\n            ran("\\x1b") if asks and plan == "run" else stop()\n            draw()'),
    ("            buf = buf[m.end():]\n", "            if asks and plan == 'tick' and m[0] == b'\\x1b[C': tick('right')\n            buf = buf[m.end():]\n"),
    ("        if busy: draw()\n", "        if busy or asks and spins: draw()\n"),
    # (with another question to come the turn goes on: claude's hook is the tool's, not the turn's end)
    ('stop_reason="end_turn"); said.append("⏺ " + words); hook("Stop")', 'stop_reason="tool_use" if asks else "end_turn"); said.append("⏺ " + words); hook("PostToolUse" if asks else "Stop")'),
    # (each result under its own call's name: one left without a result would stay open for the whole conversation)
    ('tool_use_id="t1", content="User chose " + c)]);', 'tool_use_id=call, content="User chose " + c)]);'),
    ('reply("Chosen " + c)\n', 'reply("Chosen " + c); again() if asks else None; anew, pause = time.time() + pause if pause else 0, 0\n'),
    ("if words: steered.append(words) if busy else begin(words)", "if words: enter(words)"),
    ('            if (home / "limit").exists():\n', '            if "broken" in words: write("assistant", [dict(type="text", text="API Error: 500 Internal server error")], model="<synthetic>", stop_reason="stop_sequence", isApiErrorMessage=True); said.append("⏺ API Error: 500 Internal server error"); hook("StopFailure")\n            elif (home / "limit").exists():\n'),
    ('            else: reply("Done: "', '            elif words == "/compact": said.append("  ⎿ Compacted")\n            else: reply("Done: "'),
    # (with the time at which it was typed)
    ("def write(kind, content, **more):\n", "def write(kind, content, at=None, **more):\n"),
    ('    with log.open("a") as f: f.write(json.dumps(dict(type=kind,', '    now = at or now\n    if unread is not None: unread.append((kind, content, dict(more, at=now))); return\n    with log.open("a") as f: f.write(json.dumps(dict(type=kind,'),
    ('    busy = None; write("user", [dict(type="text", text="[Request', '    if unread is not None: read_at = time.time() + 4\n    busy = None; write("user", [dict(type="text", text="[Request'),
    # ("work tough" is slow to stop, two seconds; "work lost" loses the first Stop)
    ("def stop():\n    global busy\n    if not busy: return\n", "def stop(now=False):\n    global busy, tough, lost, read_at\n    if not busy: return\n    if 'tough' in busy and not now: tough = tough or time.time() + 2; return\n    if 'lost' in busy and lost != busy: lost = busy; return\n"),
    ('        if words.startswith("ask"):\n', '''        if words.startswith("plan"):
            given = dict(plan="# The shop\\n\\n1. Paint the gate\\n2. Hang the sign")
            if "file" in words:
                file = home / ".claude/plans/shop.md"; file.parent.mkdir(parents=True, exist_ok=True); file.write_text(given["plan"]); given["planFilePath"] = str(file)
            if "wordless" in words: del given["plan"]
            write("assistant", [dict(type="tool_use", id="p1", name="ExitPlanMode", input=given)], model="claude-opus-5-6", stop_reason="tool_use")
            if "rests" in words: write("user", [dict(type="tool_result", tool_use_id="p1", is_error=True, content="Not yet")]); reply("The plan is written")
            else: asks, plan = True, words; hook("PermissionRequest", tool_name="ExitPlanMode")
        elif words.startswith(("run", "edit")): runs, gap, edits = 2, float(words.split()[-1]), words.startswith("edit"); bare = "bare" in words; command = "\\n".join(f"echo step {n}" for n in range(1, 201)) if "long" in words else "cargo test"; leave()
        elif words.startswith("doors"):
            asks, plan, wall = True, "doors", ""
            write("assistant", [dict(type="tool_use", id="d1", name="AskUserQuestion", input=dict(questions=[dict(question=f"Which {w}?", header=w.title(), multiSelect=False, options=[dict(label=o, description="") for o in ("Red", "Green")]) for w in ("wall", "door")]))], model="claude-opus-5-6", stop_reason="tool_use")
            hook("PermissionRequest", tool_name="AskUserQuestion")
        elif words.startswith("tick"):
            asks, plan, ticks, bar, at_end = True, "tick", set(), "bar" in words, False
            write("assistant", [dict(type="tool_use", id="k1", name="AskUserQuestion", input=dict(questions=[dict(question="Which fruits?", header="Fruit", multiSelect=True, options=[dict(label=o, description="") for o in FRUITS])]))], model="claude-opus-5-6", stop_reason="tool_use")
            hook("PermissionRequest", tool_name="AskUserQuestion")
        elif words.startswith("ask"):
'''),
    ("    out = [\"\"] * (", "    if second: out = [o.replace('suite should I run', 'bed comes next') if '❯' not in o and i > len(out) - 10 else o for i, o in enumerate(out)]\n    out = [\"\"] * ("),
    ("    if asks: out += [", '''    if asks and plan == "tick" and bar and at_end: out += ["←  ☒ Fruit  ✔ Submit  →", "Review your answers", " ● Which fruits?", "   → " + ", ".join(sorted(ticks)), "", "❯ 1. Submit answers", "  2. Cancel"]
    elif asks and plan == "tick": out += (["←  ☐ Fruit  ✔ Submit  →"] if bar else []) + ["Which fruits?"] + [f"{'❯' if n == 1 and not at_end else ' '} {n}. [{'✔' if o in ticks else ' '}] {o}" for n, o in enumerate(FRUITS, 1)] + ["  4. [ ] Type something", "❯ Submit" if at_end else "  Submit", rule, "  5. Chat about this", "Enter to select · ↑/↓ to navigate · Esc to cancel"]
    elif asks and plan == "doors": out += [f"←  {'☒' if wall else '☐'} Wall  ☐ Door  ✔ Submit  →", f"Which {'door' if wall else 'wall'}?", "❯ 1. Red", "  2. Green", "  3. Type something.", rule, "  4. Chat about this", "Enter to select · ↑/↓ to navigate · Esc to cancel"]
    elif asks and plan == "run" and edits: out += [rule, " Edit file", " seeds.txt", ""] + [f" {n:3} + bed {2 - runs} row {n}" for n in range(1, 91)] + ["", " Do you want to make this edit to seeds.txt?", " ❯ 1. Yes", "   2. No", "", " Esc to cancel · Tab to amend"]
    elif asks and plan == "run": out += [rule, " Bash command", ""] + ["   " + c for c in command.splitlines()] + ["   Run the tests", "", " Do you want to proceed?", " ❯ 1. Yes", "   2. No", "", " Esc to cancel · Tab to amend"]
    elif asks and plan: out += [rule, " Ready to code?", "", " Here is Claude's plan:", "", " 1. Paint the gate", "", " Would you like to proceed?", ""] + (
        [" ❯ 1. Yes, and auto-accept edits", "   2. Yes, manually approve edits", "   3. No, keep planning"] if "older" in plan else
        [" ❯ 1. Yes, and use auto mode", "   2. Yes, manually approve edits", "   3. Tell Claude what to change"]) + ["", " esc to cancel"]
    elif asks: out += (["✶✳✢"[int(time.time() * 5) % 3] + f" Whirring… ({int(time.time()) % 60}s)"] if spins else []) + ['''),
    ("tty.setraw(0); os.write", '''anew, pause = 0, 0
tough, lost, unread, read_at = 0, "", None, 0
command = "cargo test"
late, sticky, more, deaf, plan, taker, spins, thrower, helpers, other, second, edits, runs, gap, due = None, 0, False, 0, "", 0, 0, False, False, False, False, False, 0, 0, 0
def enter(words):
    global late, busy, field, sticky, began
    if "sticky" in words: field, sticky = words, time.time() + 2
    if busy or late:
        steered.append(words)
        with (home / "steered").open("a") as f: f.write(words + "\\n")
    elif words.startswith("/"):
        told(words); said.append("❯ " + words)
        if words == "/compact": busy, began = words, time.time()
        if "sonnet" in words:
            name, _, more = words.partition(" ")
            write("user", f"<command-name>{name}</command-name>\\n<command-message>{name[1:]}</command-message>\\n<command-args>{more}</command-args>")
            write("user", "<local-command-stdout>Set model to " + more + "</local-command-stdout>")
    elif words.startswith("late"): late = words, time.time() + 10
    else:
        begin(words)
        if words.startswith("mute"): busy = None
def leave():
    global asks, plan, runs, due
    asks, plan, runs, due = True, "run", runs - 1, 0
    more = dict(command=command, description="Run the tests")
    if edits: more = dict(file_path=cwd + "/seeds.txt", old_string="peas", new_string="\\n".join(f"bed {2 - runs} row {n}" for n in range(1, 91)))
    name = "Edit" if edits else "Bash"
    write("assistant", [dict(type="tool_use", id=f"{'bare' if bare else 'r'}{runs}", name=name, input=more)], model="claude-opus-5-6", stop_reason="tool_use")
    hook("PermissionRequest", tool_name=name, tool_input=more)
def ran(c):
    global asks, plan, due
    if c not in "12\\r\\x1b": return
    with (home / "ran").open("a") as f: f.write(c)
    asks, plan = False, ""
    if not (runs and bare): write("user", [dict(type="tool_result", tool_use_id=f"{'bare' if bare else 'r'}{runs}", content="ok")])
    if not runs: reply("Ran it twice")
    elif gap: due = time.time() + gap
    else: leave()
wall = ""
def door(c):
    global asks, plan, wall
    if c not in "12\\r": return
    time.sleep(.6)
    if not wall: wall = c; return
    asks, plan = False, ""
    write("user", [dict(type="tool_result", tool_use_id="d1", content="User chose")]); reply("Chosen both")
FRUITS, ticks, bar, at_end = ("Apple", "Banana", "Cherry"), set(), False, False
def tick(c):
    global asks, plan, at_end
    if c == "right": at_end = True
    elif at_end and c in ("1\\r" if bar else "\\r"):
        asks, plan = False, ""
        with (home / "ticked").open("a") as f: f.write(",".join(sorted(ticks)) + "\\n")
        write("user", [dict(type="tool_result", tool_use_id="k1", content="User chose " + ", ".join(sorted(ticks)))]); reply("Chosen them")
    elif c in "123" and not (bar and at_end): ticks.symmetric_difference_update([FRUITS[int(c) - 1]])
call = "t1"
def again():
    global second, call
    second, call = other, "t2"
    write("assistant", [dict(type="tool_use", id="t2", name="AskUserQuestion", input=dict(questions=[dict(question="Which bed comes next?" if second else "Which suite should I run?", header="Suite", multiSelect=False, options=[dict(label=o, description="") for o in ("Unit", "Integration")])]))], model="claude-opus-5-6", stop_reason="tool_use")
    if not helpers: hook("PermissionRequest", tool_name="AskUserQuestion")
tty.setraw(0); os.write'''),
)


class Web:
    """The server by itself, so that the scene has its process, and the key its address is good for once."""
    def __init__(self, g, binary=tui_terminal.BIN):
        self.binary, self.cwd, self.env = binary, g.repo, hosted(g.home)
        self.child = subprocess.Popen([binary, "web", "--serve"], cwd=g.repo, env=self.env, text=True,
                                      stdout=subprocess.PIPE, start_new_session=True)
        try:
            said = self.child.stdout.readline()
            assert said == "ready\n", f"mallee web did not start: {said!r}"
            self.host, code = self.address()
            link = http.client.HTTPConnection(self.host, timeout=30)
            link.request("POST", "/api/enter", json.dumps(dict(code=code)), {"Origin": f"http://{self.host}", "Content-Type": "application/json"})
            told = json.loads(link.getresponse().read())
            assert "key" in told, told
            self.key = told["key"]
        except BaseException:
            self.close()
            raise

    def address(self):
        out = self.run("--no-open")
        assert "/#c=" in out.stdout, out
        host, code = out.stdout.splitlines()[0].split("http://", 1)[1].split("/#c=")
        return host, code

    def enter(self):
        """The end of an address for one new window."""
        return "#c=" + self.address()[1]

    def run(self, *args):
        return subprocess.run([self.binary, "web", *args], cwd=self.cwd, env=self.env, text=True, capture_output=True, timeout=60)

    def close(self):
        try:
            self.run("stop")
            self.child.wait(timeout=35)
        finally:
            if self.child.poll() is None: self.child.kill()
            self.child.wait()


class Window:
    """One window: what its stream told last, and what it asks for."""
    def __init__(self, web):
        self.web, self.state, self.threads, self.turns, self.events = web, {}, {}, {}, []
        link = http.client.HTTPConnection(web.host, timeout=60)
        link.request("GET", "/api/stream", headers={"X-Mallee-Key": web.key})
        self.lines = link.getresponse()
        self.stream = json.loads(self.lines.readline())["stream"]
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for raw in self.lines:
            line = json.loads(raw)
            kind = line["event"]
            if kind == "still": continue
            self.events.append(line)
            if kind == "home":
                rows = {t["thread"]: t for t in line["threads"]}
                now = {**self.threads, **rows} if line.get("changes") else rows
                self.threads = {t: row for t, row in now.items() if t not in (line.get("gone") or [])}
            elif kind == "reset": self.turns = {}
            elif kind == "turn": self.turns[line["turn"]["n"]] = line["turn"]
            elif kind == "state": self.state = line

    def do(self, method, press=None, **params):
        link = http.client.HTTPConnection(self.web.host, timeout=130)
        body = json.dumps(dict(stream=self.stream, method=method, params=params, key=press or str(uuid.uuid4())))
        link.request("POST", "/api/do", body, {"X-Mallee-Key": self.web.key, "Origin": f"http://{self.web.host}", "Content-Type": "application/json"})
        return json.loads(link.getresponse().read())

    def open(self, **more):
        def claudes(): return [t for t in self.threads if t.startswith("claude:")]
        until(claudes, "the thread in the browser's list")
        [self.thread] = claudes()
        told = self.do("open", thread=self.thread, **more)
        assert told.get("result") is True, f"not beside the terminal: {told}"
        until(lambda: self.state.get("target"), "the agent")
        return self

    def say(self, text, **more): return self.do("say", thread=self.thread, target=self.state["target"], text=text, **more)

    def answer(self, asked, *n): return self.do("answer", thread=self.thread, target=self.state["target"], question=asked, n=list(n))

    def asked(self, other_than=None):
        def now(): return (self.state.get("asks") or {}).get("request")
        until(lambda: now() and now() != other_than, "the question in the browser")
        return self.state["asks"]

    def rests(self):
        return bool(self.state.get("target")) and not any(self.state.get(k) for k in ("busy", "asks", "pending", "stopping"))

    def goes_on(self):
        """The page's rule (web/src/desk.ts): what waits goes by itself. Not after a Stop."""
        return self.rests() and not any(self.state.get(k) for k in ("interrupted", "starting", "sign_in"))


class Both(Garden):
    def __init__(self, root, binary=tui_terminal.BIN):
        super().__init__(root)
        # a tmux whose last window closed takes no new one while it goes
        self.t.tmux("set-option", "-s", "exit-empty", "off")
        self.web = Web(self, binary)
        try:
            self.window = Window(self.web).open()
        except BaseException:
            self.web.close()
            raise

    def keys(self):
        file = self.home / "keys"
        return file.read_bytes() if file.exists() else b""

    def steered(self):
        file = self.home / "steered"
        return file.read_text().splitlines() if file.exists() else []

    def clean(self):
        """Nothing half typed at the agent."""
        def screen(): return self.agent("capture-pane", "-pt", "%0")
        # (it clears its screen before it draws)
        until(lambda: "❯" in [r.strip() for r in screen().splitlines()], lambda: "an empty box:\n" + screen())

    def rest(self): until(self.window.rests, lambda: f"rest: {self.window.state}")

    def quiet(self):
        """At rest, and the last message 3 s ago: sooner another from the browser is refused as busy."""
        self.rest()
        time.sleep(3.2)


def within(seconds, done, what):
    end = time.monotonic() + seconds
    while not done():
        assert time.monotonic() < end, what()
        time.sleep(.1)


def at_once(*presses, apart=0.0):
    """Each in a thread of its own, the second `apart` seconds after the first (before it, where negative).
    What one of them raised is raised here."""
    told, fell = [None] * len(presses), []

    def press(i, wait):
        time.sleep(wait)
        try: told[i] = presses[i]()
        except BaseException as e: fell.append(e)

    waits = (0, apart) if apart >= 0 else (-apart, 0)
    threads = [threading.Thread(target=press, args=(i, waits[i])) for i in range(len(presses))]
    for t in threads: t.start()
    for t in threads: t.join()
    if fell: raise fell[0]
    return told


def one_answer(g):
    for apart in (0, .02, -.02, .05, -.05, .1, -.1):
        g.rest()
        g.say("ask which suite")
        asked = g.window.asked()
        g.t.expect("Send to claude")  # its card, not the question alone
        time.sleep(1)  # (sooner no choice counts)
        g.t.keys("1")
        time.sleep(.7)
        before, chosen = g.keys(), len(answers(g))
        _, told = at_once(lambda: g.t.keys("Enter"), lambda: g.window.answer(asked, 2), apart=apart)
        assert told is not None, "the browser got no answer at all"
        until(lambda: len(answers(g)) > chosen, "an answer")
        time.sleep(1.5)
        got = g.keys()[len(before):]
        # ("answered": the terminal's key has gone, and the agent hasn't taken it yet. That these words leave the page is web_long's)
        assert told.get("result") is True or told.get("code") in ("changed", "answered"), (apart, told)
        assert got == (b"2" if "result" in told else b"1"), (apart, got, told)
        assert len(answers(g)) == chosen + 1, answers(g)
        until(lambda: not g.window.state.get("asks"), "the card's end in the browser")
        # (the question stays in the conversation, its card does not)
        g.t.expect("Message claude…")
    print("PASS  answered on both sides within 100 ms, the agent gets one key and the other side is told")


def next_alike(g, w, asked, n):
    """Answers the next question in the very same box. mallee may hold it, for it can't tell it from the one before: then
    it says so, and the agent's own terminal answers. Which it was is told, never hidden."""
    # (as the page does: with the question as it stands at the press. It may be shown twice, "custom" only the second time)
    shown = w.state.get("asks") or {}
    assert shown.get("request") == asked["request"], f"another question stands there now: {shown}, not {asked}"
    told = w.answer(shown, n)
    if told == {"result": True}: return "the next one alike: free"
    assert told.get("code") == "answered" and told.get("error"), told
    g.agent("send-keys", "-t", "%0", str(n))
    return "the next one alike: HELD"


def late_answer(g):
    # the browser's comes late
    g.say("ask twice")
    first = g.window.asked()
    g.t.expect("Send to claude")  # its card, not the question alone
    time.sleep(1)
    g.t.keys("1")
    time.sleep(.5)
    before = g.keys()
    g.t.keys("Enter")
    until(lambda: g.keys() != before, "the terminal's answer")
    late = g.window.answer(first, 2)
    assert late.get("code") == "changed", late
    second = g.window.asked(first["request"])
    assert g.window.answer(first, 2).get("code") == "changed"
    assert g.keys() == before + b"1", g.keys()[len(before):]
    alike = [next_alike(g, g.window, second, 2)]
    until(lambda: answers(g)[-2:] == ["Chosen 1", "Chosen 2"], "both answers")
    assert g.keys() == before + b"12", g.keys()[len(before):]
    # the terminal's does
    g.rest()
    # (the same words within a second of the last answer would be held)
    time.sleep(2.2)
    g.say("ask twice again")
    first = g.window.asked()
    g.t.expect("Send to claude")  # its card, not the question alone
    time.sleep(1)
    g.t.keys("2")
    time.sleep(.5)
    before = g.keys()
    told = g.window.answer(first, 1)
    assert told == {"result": True}, told
    g.t.keys("Enter")
    second = g.window.asked(first["request"])
    g.t.keys("Enter")
    time.sleep(2)
    assert g.keys() == before + b"1", f"the second question took a key meant for the first: {g.keys()[len(before):]}"
    alike.append(next_alike(g, g.window, second, 1))
    until(lambda: answers(g)[-1] == "Chosen 1", "the answer to the second")
    g.t.expect("Message claude…")
    assert g.keys() == before + b"11", g.keys()[len(before):]
    print("PASS  a late answer never reaches the next question in the same words, from either side;", *alike)


def both_send(g):
    sent = ["Plant the peas"]
    for i, apart in enumerate((0, .05, -.05, .3, -.3)):
        g.rest()
        here, there = f"paint gate {i}", f"water bean {i}"
        g.t.keys("-l", here)
        g.t.expect(here)
        _, said = at_once(lambda: g.t.keys("Enter"), lambda: g.window.say(there), apart=apart)
        assert said is not None, "the browser got no answer at all"
        until(lambda: here in g.told(), lambda: f"{here}: {g.told()}\n{g.t.expect('')}")
        if "result" in said: until(lambda: there in g.told(), lambda: f"{there}, said to be sent: {g.told()}")
        else: assert said.get("code") == "busy", f"refused, and not as one that may wait: {said}"
        time.sleep(1)
        sent += [here] + ([there] if "result" in said else [])
        assert sorted(g.told()) == sorted(sent), (said, g.told())
        if apart == .3: assert said.get("code") == "busy", f"the terminal was first by far: {said}"
        if apart == -.3: assert "result" in said, f"the browser was first by far: {said}"
        # another program's message is news for 3 s: the next round is about the race alone
        time.sleep(3.5)
        g.rest()
        g.clean()
        assert sorted(g.told()) == sorted(sent), f"a second copy, later: {g.told()}"
    print("PASS  sent from both sides at once, each message arrives once and whole, or is refused with its reason")


def both_queues(g):
    w, finish = g.window, g.home / "finish"
    for i in range(3):
        g.rest()
        here, there = f"slow corn {i}", f"slow gate {i}"
        g.works(f"work on bed {i}")
        until(lambda: w.state["busy"], "work in the browser")
        g.say(here, key="M-Enter")
        g.t.expect("waits")
        queued = w.do("queue", thread=w.thread, target=w.state["target"], text=there)["result"]["id"]
        finish.touch()

        # as the page does: the first that waits goes as the agent comes to rest
        def both_went():
            left = w.do("kept", thread=w.thread)["result"]["queue"]
            assert not any(q.get("held") for q in left), f"held for no reason: {left}"
            if left and w.goes_on(): w.do("say", thread=w.thread, target=w.state["target"], queued=queued)
            return not left and here in g.told()

        until(both_went, lambda: f"both messages, one turn after the other: {g.told()}")
        g.t.expect(f"Done: {here}", absent="waits")
        g.t.expect(f"Done: {there}")
        assert g.steered() == [], f"one that waited was put into the other's turn: {g.steered()}"
        finish.unlink()
    assert len(g.told()) == len(set(g.told())) == 10, g.told()
    print("PASS  a message that waits on each side: one turn after the other, none held")


def closed_while_sending(g):
    sent = ["Plant the peas"]
    for i, after in enumerate((0, .2, .4, .8)):
        if i:
            g.open()
            g.t.expect("Plant the peas")
        g.quiet()
        words = f"water bean {i}"
        # its terminal goes, as when the window is closed
        said, _ = at_once(lambda: g.window.say(words), lambda: g.t.tmux("kill-session", "-t", g.t.target), apart=after)
        assert said and "result" in said, (after, said)
        until(lambda: words in g.told(), words)
        g.quiet()
        said = g.window.say(f"and again {i}")
        assert "result" in said, said
        until(lambda: f"and again {i}" in g.told(), "the next message")
        g.rest()
        g.clean()
        assert g.web.child.poll() is None, "the server went with the terminal"
        sent += [words, f"and again {i}"]
        assert g.told() == sent, g.told()
    print("PASS  the terminal closed while the browser sends: sent once, and the next one goes too")


def seen(g):
    def shows(words): return any(t["kind"] == "asked" and t["text"] == words for t in g.window.turns.values())
    for i in range(3):
        g.rest()
        g.say(f"from here {i}")
        until(lambda: f"from here {i}" in g.told(), "the message")
        began = time.monotonic()
        until(lambda: shows(f"from here {i}"), "it in the browser")
        there = time.monotonic() - began
        g.quiet()
        said = g.window.say(f"from there {i}")
        assert "result" in said, said
        until(lambda: f"from there {i}" in g.told(), "the message")
        began = time.monotonic()
        g.t.expect(f"from there {i}")
        here = time.monotonic() - began
        assert max(here, there) < 1, f"browser {there:.2f} s, terminal {here:.2f} s"
    print("PASS  said on one side, seen on the other within a second")


def listed(g):
    """Started or ended on one side: how long until the other's list says so."""
    w, took = g.window, {}

    def measure(what, shows):
        began = time.monotonic()
        until(shows, what)
        took[what] = round(time.monotonic() - began, 2)

    def row(words): return next((t for t in w.threads.values() if words in t["title"]), None)
    for i in range(3):
        here, there = f"Dig pond {i}", f"Cut hedge {i}"
        tab = tui_terminal.Terminal(g.home, f"more{i}", cwd=g.repo, args=("claude", "--new", "--say", here))
        until(lambda: here in g.told(), here)
        measure(f"started in the terminal {i}", lambda: row(here))
        machine = w.do("places")["result"]["machines"][0]
        said = w.do("start", machine=machine["name"], project=machine["projects"][0]["id"], worktree="", agent="claude", model="", effort="", text=there)
        assert "result" in said, said
        until(lambda: there in g.told(), there)
        measure(f"started in the browser {i}", lambda: there in g.t.expect(""))
        thread = row(here)["thread"]
        panes = g.agent("list-panes", "-a", "-F", "#{pane_id} #{@mallee_session}").splitlines()
        [pane] = [p.split()[0] for p in panes if p.endswith(" " + thread.split(":", 1)[1])]
        g.agent("kill-pane", "-t", pane)
        measure(f"ended {i}", lambda: not w.threads.get(thread, {}).get("live"))
        tab.tmux("kill-session", "-t", tab.target)
    print("     ", json.dumps(took))
    late = {what: s for what, s in took.items() if s > 1}
    assert not late, f"later than a second: {late}"
    print("PASS  started or ended on one side, in the other's list within a second")


def stopped_there(g):
    """Stopped in the browser while a message waits in the terminal."""
    w = g.window
    g.works("work on the pond")
    until(lambda: w.state["busy"], "work in the browser")
    g.say("then the reeds", key="M-Enter")
    g.t.expect("waits")
    # (a stop from the other side is refused just after a message)
    time.sleep(2.5)
    before = g.keys()
    told = w.do("interrupt", thread=w.thread, target=w.state["target"])
    assert told == {"result": True}, told
    until(lambda: "Interrupted" in g.agent("capture-pane", "-pt", "%0"), "the stop")
    time.sleep(4)
    assert g.keys()[len(before):] in (b"\x03", b"\x1b"), f"stopped in the browser, and it got {g.keys()[len(before):]}"
    assert "then the reeds" in g.t.expect("waits")


def stop_holds(g):
    stopped_there(g)
    # once the person says something, from either side, what waits goes after it: also after a turn too short to be seen
    said = g.window.say("paint the gate")
    assert "result" in said, said
    until(lambda: g.told()[-2:] == ["paint the gate", "then the reeds"], lambda: f"what waited, after the person's own: {g.told()}")
    time.sleep(2)
    g.tells("Plant the peas", "work on the pond", "paint the gate", "then the reeds")
    assert g.steered() == [], g.steered()
    print("PASS  stopped in the browser, what waits in the terminal stays until the person goes on")


def stopped_here(g):
    """Stopped in the terminal while a message waits in the browser. For 5 s that is tried at each rest, as no page does:
    mallee itself refuses it. What comes back sends it by the page's rule."""
    w = g.window
    g.works("work on the pond")
    until(lambda: w.state["busy"], "work in the browser")
    queued = w.do("queue", thread=w.thread, target=w.state["target"], text="then the reeds")["result"]["id"]
    before = g.keys()
    g.t.keys("Escape")
    until(lambda: "Interrupted" in g.agent("capture-pane", "-pt", "%0"), "the stop")

    def goes(may=w.goes_on):
        if may(): told.append(w.do("say", thread=w.thread, target=w.state["target"], queued=queued))
        return "then the reeds" in g.told()

    told = []
    end = time.monotonic() + 5
    while time.monotonic() < end:
        assert not goes(w.rests), f"stopped in the terminal, and the browser's went: {g.told()}"
        time.sleep(.2)
    assert "held" in [t.get("code") for t in told], f"mallee never held it back, so this shows nothing: {told[-5:]}"
    assert g.keys()[len(before):] in (b"\x03", b"\x1b"), g.keys()[len(before):]
    [waits] = w.do("kept", thread=w.thread)["result"]["queue"]
    assert not waits.get("held"), waits
    return goes


def stop_holds_there(g):
    goes = stopped_here(g)
    g.say("paint the gate")
    until(goes, lambda: f"what waited, after the person's own: {g.told()}")
    g.tells("Plant the peas", "work on the pond", "paint the gate", "then the reeds")
    print("PASS  stopped in the terminal, what waits in the browser stays until the person goes on")


def stop_then_press(g, words="slow reeds"):
    """Two wait in the browser, the turn is stopped there, and the person presses Send on the first."""
    w = g.window
    g.works("work on the pond")
    until(lambda: w.state["busy"], "work in the browser")
    mine = dict(thread=w.thread, target=w.state["target"])
    first, then = (w.do("queue", text=text, **mine)["result"]["id"] for text in (words, "then the ducks"))
    time.sleep(2.5)
    assert w.do("interrupt", **mine) == {"result": True}
    until(lambda: "Interrupted" in g.agent("capture-pane", "-pt", "%0"), "the stop")
    until(w.rests, "rest in the browser")
    time.sleep(3.5)
    unpressed = w.do("say", queued=first, **mine)
    assert "result" not in unpressed and len(g.told()) == 2, f"nobody pressed: {unpressed}, {g.told()}"
    told = w.do("say", queued=first, pressed=True, **mine)
    assert "result" in told, told
    until(lambda: g.told()[-1] == words, lambda: f"the one that was pressed: {g.told()}")

    def goes():
        if w.goes_on(): w.do("say", queued=then, **mine)
        return "then the ducks" in g.told()

    until(goes, lambda: f"the next one, by itself again: {g.told()}")
    g.tells("Plant the peas", "work on the pond", words, "then the ducks")
    assert g.steered() == [], g.steered()
    print("PASS  stopped, then Send pressed on what waits in the browser: it goes, once, and the next one after it:", words)


def stop_then_press_short(g):
    """The same with a turn that is over before anybody sees it."""
    stop_then_press(g, "then the reeds")


def esc_there(g, sent):
    """Esc in the agent's own screen, while one waits on each side. The message sent last, from `sent`, gets into the
    conversation 4 s after that: it is no going on, and what waits stays until the person sends something."""
    w = g.window
    began = ["Plant the peas", "work unread"]
    g.quiet()   # (just after another message one from the browser is refused)
    if sent == "terminal": g.say("work unread")
    else: assert "result" in (told := w.say("work unread")), told
    until(lambda: g.told() == began and w.state["busy"], lambda: f"the work: {g.told()}")
    g.t.expect("Esc stop")   # (the terminal has seen it too: before, what is queued there goes at once)
    g.say("then the reeds", key="M-Enter")
    g.t.expect("waits")
    queued = w.do("queue", thread=w.thread, target=w.state["target"], text="then the ducks")["result"]["id"]
    time.sleep(2.5)
    def read(): return any("work unread" in log.read_text() for log in (g.home / ".claude/projects").rglob("*.jsonl"))
    assert not read(), "it was read before the stop, so this shows nothing"
    g.agent("send-keys", "-t", "%0", "Escape")
    until(lambda: "Interrupted" in g.agent("capture-pane", "-pt", "%0"), "the stop")
    start, late = time.monotonic(), None

    def goes():
        if w.goes_on(): w.do("say", thread=w.thread, target=w.state["target"], queued=queued)
        return g.told()

    while time.monotonic() < start + 14:
        if late is None and read():
            late = time.monotonic() - start
            assert "Interrupted" not in g.agent("capture-pane", "-pt", "%0"), "its screen still tells of the stop, which alone holds all back: this shows nothing"
        assert goes() == began, f"stopped, and {time.monotonic() - start:.1f} s after it one went that waited (read after {late}): {g.told()}"
        time.sleep(.2)
    assert late and late > 2, f"it was read after {late} s, so this shows nothing"
    g.t.expect("waits")
    assert "result" in w.say("paint the gate")
    until(lambda: len(goes()) == 5, lambda: f"what waited, after the person's own: {g.told()}")
    time.sleep(2)
    assert g.told()[:3] == [*began, "paint the gate"] and sorted(g.told()[3:]) == ["then the ducks", "then the reeds"], g.told()
    assert g.steered() == [], g.steered()
    print(f"PASS  Esc in the agent's own screen, the message from the {sent} read {late:.1f} s later: what waits on both sides stays, then goes once")


def esc_there_terminal(g): esc_there(g, "terminal")


def esc_there_browser(g): esc_there(g, "browser")


def stop_then_enter(g):
    stopped_there(g)
    # on the empty box: the person sends what waits
    g.t.keys("Enter")
    g.t.expect("Done: then the reeds", absent="waits")
    g.tells("Plant the peas", "work on the pond", "then the reeds")
    print("PASS  stopped in the browser, Enter in the terminal sends what waits there, once")


def late_here(g):
    """An agent that shows nothing for ten seconds: what waits on the other side doesn't go before it has answered."""
    stopped_there(g)
    said = g.window.say("late paint")
    assert "result" in said, said
    until(lambda: "late paint" in g.told(), lambda: f"the late turn: {g.told()}")
    within(45, lambda: "then the reeds" in g.told(), lambda: f"what waited, after the late one: {g.told()}")
    g.tells("Plant the peas", "work on the pond", "late paint", "then the reeds")
    assert g.steered() == [], f"it went into the late agent's turn: {g.steered()}"
    print("PASS  an agent that shows its work after 10 s: what waits in the terminal goes after it has answered the browser's")


# A codex that works on each message until Esc, or answers one with "paint" at once. What was typed before the Esc is in its
# conversation four seconds after it, with the time at which it was typed; the banner has left its screen a second before.
# (when a real codex writes a message down, and which time it gives it then, is not known here)
CODEX = r'''
import json, os, re, select, subprocess, sys, time, tty
from pathlib import Path
box, log = Path(sys.argv[1]), Path(sys.argv[2])
said, field, busy, stopped, late, buf = [], "", 0, 0, [], b""
def tag(state): subprocess.run(["tmux", "set-option", "-p", "-t", os.environ["TMUX_PANE"], "@mallee_state", state])
def row(role, text): return dict(type="response_item", timestamp=time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime()), payload=dict(type="message", role=role, content=[dict(type="input_text" if role == "user" else "output_text", text=text)]))
def write(*rows):
    with log.open("a") as f: f.writelines(json.dumps(r) + "\n" for r in rows)
def draw():
    out = said[-6:] + ([f"• Working ({int(time.time() - busy)}s • esc to interrupt)"] if busy else []) + (["■ Conversation interrupted - tell the model what to do differently."] if stopped else []) + ["", "─" * 60, "› " + field, "─" * 60, "  gpt-6 · ~/garden"]
    os.write(1, ("\033[2J\033[H" + "\r\n".join(out)).encode())
def enter(words):
    global busy, stopped
    with (box / "told").open("a") as f: f.write(json.dumps([words, bool(busy)]) + "\n")
    said.append("› " + words)
    if "paint" in words or "then" in words: stopped = 0; write(row("user", words), row("assistant", "Done: " + words)); said.append("• Done: " + words); tag("done")
    else: busy = time.time(); late.append(row("user", words)); tag("busy")
tty.setraw(0); os.write(1, b"\033[?2004h"); draw()
at = 0
while True:
    if at and stopped and time.time() > at - 1: stopped = 0; draw()
    if at and time.time() > at: write(*late); late.clear(); at = 0
    if not select.select([0], [], [], .1)[0]:
        if buf == b"\x1b":
            buf = b""
            if busy: busy, stopped, at = 0, 1, time.time() + 4
            draw()
        if busy: draw()
        continue
    buf += os.read(0, 65536)
    while buf:
        if buf.startswith(b"\x1b[200~"):
            if b"\x1b[201~" not in buf: break
            text, buf = buf[6:].split(b"\x1b[201~", 1); field += text.decode()
        elif buf[:1] == b"\x1b":
            m = re.match(rb"\x1b\[[0-9;?]*[A-Za-z~]", buf)
            if not m: break
            buf = buf[m.end():]
        else:
            c, buf = buf[:1].decode(errors="ignore"), buf[1:]
            if c == "\r":
                words, field = field.strip(), ""
                if words: enter(words)
            elif c == "\x7f": field = field[:-1]
            elif c == "\x15": field = ""
            elif c >= " ": field += c
    draw()
'''


def esc_there_codex(g):
    """The same with a codex, which has no hook for a Stop: the message from the browser, then one typed in its own screen."""
    conv, now = str(uuid.uuid4()), time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime())
    log = g.home / time.strftime(f".codex/sessions/%Y/%m/%d/rollout-%Y-%m-%dT%H-%M-%S-{conv}.jsonl")
    log.parent.mkdir(parents=True)
    def item(role, text): return dict(type="response_item", timestamp=now, payload=dict(type="message", role=role, content=[dict(type="input_text" if role == "user" else "output_text", text=text)]))
    log.write_text("".join(json.dumps(r) + "\n" for r in (dict(type="session_meta", timestamp=now, payload=dict(id=conv, cwd=str(g.repo))), item("user", "Plant the peas"), item("assistant", "Done"))))
    box = g.home / "box-codex"
    box.mkdir()
    (box / "codex.py").write_text(CODEX)
    space = g.agent("display-message", "-pt", "%0", "#{session_name}").strip()
    pane = g.agent("new-window", "-d", "-t", space + ":", "-c", str(g.repo), "-n", "codex", "-P", "-F", "#{pane_id}", f"exec python3 {box}/codex.py {box} {log}").strip()
    for name, value in dict(agent="codex", conv=conv, session=conv, started="1", state="done").items(): g.agent("set-option", "-p", "-t", pane, "@mallee_" + name, value)
    w = g.window
    until(lambda: any(conv in t and row["live"] for t, row in w.threads.items()), lambda: f"its thread and agent in the list: {w.threads}")
    w.thread = next(t for t in w.threads if conv in t)
    assert (told := w.do("open", thread=w.thread)).get("result") is True, told
    until(lambda: (w.state.get("target") or {}).get("pane") == pane, "the agent")
    time.sleep(3)

    def told(): return [json.loads(line) for line in (box / "told").read_text().splitlines()] if (box / "told").exists() else []
    def screen(): return g.agent("capture-pane", "-pt", pane)

    want, took = [], []
    for sent in ("browser", "agent's own screen"):
        g.quiet()
        words = f"work from the {sent.split()[-1]}"
        if sent == "browser": assert "result" in (answer := w.say(words)), answer
        else: g.agent("send-keys", "-t", pane, "-l", words); g.agent("send-keys", "-t", pane, "Enter")
        want.append([words, False])
        until(lambda: told() == want and w.state["busy"], lambda: f"the work: {told()} {w.state}")
        queued = w.do("queue", thread=w.thread, target=w.state["target"], text="then " + words)["result"]["id"]
        time.sleep(2.5)
        assert words not in log.read_text(), "it was read before the stop, so this shows nothing"
        g.agent("send-keys", "-t", pane, "Escape")
        until(lambda: "Conversation interrupted" in screen(), "the stop")
        start, late, rested = time.monotonic(), None, False
        while time.monotonic() < start + 14:
            if late is None and words in log.read_text():
                late = time.monotonic() - start
                assert "Conversation interrupted" not in screen(), "its screen still tells of the stop, which alone holds all back: this shows nothing"
            rested = rested or late is not None and w.rests()
            if w.goes_on(): w.do("say", thread=w.thread, target=w.state["target"], queued=queued)
            assert told() == want, f"from the {sent}: stopped, and {time.monotonic() - start:.1f} s after it what waited went (read after {late}): {told()}"
            time.sleep(.2)
        assert late and late > 2, f"it was read after {late} s, so this shows nothing"
        assert rested, f"told busy to the end, though it was stopped, so this shows nothing: {w.state}"
        took.append(f"{late:.1f}")
        assert "result" in (answer := w.do("say", thread=w.thread, target=w.state["target"], queued=queued, pressed=True)), answer
        want.append(["then " + words, False])
        until(lambda: told() == want, lambda: f"sent by the person: {told()}")
    print(f"PASS  Esc in a codex's own screen, the message from the browser and from there read {' and '.join(took)} s later: what waits stays until it is sent")


def failed_there(g):
    """A turn that failed while one waits in the browser. Tried at each rest, as no page does, mallee itself refuses it and
    says why; sent by the person it goes, once."""
    w = g.window
    g.works("work broken")
    until(lambda: w.state["busy"], "work in the browser")
    mine = dict(thread=w.thread, target=w.state["target"], queued=w.do("queue", thread=w.thread, target=w.state["target"], text="then the reeds")["result"]["id"])
    (g.home / "finish").touch()
    until(lambda: "API Error" in g.agent("capture-pane", "-pt", "%0"), "the failure")
    told, end = [], time.monotonic() + 8
    while time.monotonic() < end:
        if w.rests(): told.append(w.do("say", **mine))
        assert g.told() == ["Plant the peas", "work broken"], f"it failed, and what waited went: {g.told()}"
        time.sleep(.2)
    held = [t["error"] for t in told if t.get("code") == "held"]
    assert held and all("Its last turn failed" in e for e in held), f"not held, or not said why: {told[-5:]}"
    assert "result" in (sent := w.do("say", pressed=True, **mine)), sent
    g.tells("Plant the peas", "work broken", "then the reeds")
    assert g.steered() == [], g.steered()
    print("PASS  after a turn that failed mallee holds back what waits in the browser, says why, and sends it once it is pressed:", held[-1])


def own_command(g):
    """The agent's own command from the browser, while a message waits in the terminal after a Stop. It begins no usual turn:
    it goes once, and what waits stays until the person sends it, then goes once."""
    stopped_there(g)
    assert "result" in (said := g.window.say("/compact")), said
    want = ["Plant the peas", "work on the pond", "/compact"]
    until(lambda: g.told() == want, lambda: f"the command: {g.told()}")
    end = time.monotonic() + 20
    while time.monotonic() < end:
        assert g.told() == want and g.steered() == [], f"what waited went after the command, or into it: {g.told()} {g.steered()}"
        time.sleep(.2)
    g.t.expect("waits")
    g.t.keys("Enter")
    until(lambda: "then the reeds" in g.told(), lambda: f"Enter on what waits: {g.told()}")
    time.sleep(3)
    g.tells(*want, "then the reeds")
    assert g.steered() == [], g.steered()
    print("PASS  /compact from the browser while one waits in the terminal: it went once; what waited stayed until Enter, then went once")


def late_there(g):
    goes = stopped_here(g)
    g.say("late paint")
    until(lambda: g.keys().endswith(b"late paint\x1b[201~\r"), "the terminal's message")
    # it goes by itself once the late turn is over, or stays until the person sends it: never before, never into it
    end = time.monotonic() + 20
    while time.monotonic() < end and not goes(): time.sleep(.2)
    assert g.steered() == [], f"it went into the late agent's turn: {g.steered()}"
    went = g.told()[3:]
    assert g.told()[:3] == ["Plant the peas", "work on the pond", "late paint"] and went in ([], ["then the reeds"]), g.told()
    waits = [q["text"] for q in g.window.do("kept", thread=g.window.thread)["result"]["queue"]]
    assert went + waits == ["then the reeds"], f"it is not in one place: with the agent {went}, waiting {waits}"
    print("PASS  an agent that shows its work after 10 s: what waits in the browser never goes into its turn;", "it went after it" if went else "it stayed")


def stop_twice(g):
    """A second Stop half a second after the first, at an agent slow to stop: no second key. One that lost the first Stop
    works on: once mallee sees that, a Stop goes."""
    w, seen = g.window, []
    def press(side):
        if side == "browser":
            told = w.do("interrupt", thread=w.thread, target=w.state["target"])
            return "done" if "result" in told else told["error"]
        g.t.keys("Escape")
        time.sleep(.3)
        return g.t.expect("").splitlines()[-1][33:].strip()
    def interrupted(): return g.agent("capture-pane", "-pt", "%0").count("Interrupted")
    def stops(before): return [bytes([b]) for b in g.keys()[len(before):] if b in b"\x03\x1b"]
    for i, (first, second) in enumerate((("browser", "browser"), ("browser", "terminal"), ("terminal", "browser"))):
        g.quiet()
        g.works(f"work tough {i}")
        until(lambda: w.state["busy"], "work in the browser")
        time.sleep(2.5)
        before, was = g.keys(), interrupted()
        one = press(first)
        time.sleep(.5 if first == "browser" else .2)
        assert interrupted() == was, "it had stopped already, so this shows nothing"
        two = press(second)
        until(lambda: interrupted() == was + 1, "the stop")
        time.sleep(1.5)
        seen.append(f"{first}, then {second}: '{one}', '{two}'")
        assert len(stops(before)) == 1, f"{stops(before)}, {'; '.join(seen)}"
    g.quiet()
    g.works("work lost")
    until(lambda: w.state["busy"], "work in the browser")
    time.sleep(2.5)
    before, was = g.keys(), interrupted()
    one = press("browser")
    time.sleep(.5)
    two = press("browser")
    assert len(stops(before)) == 1, stops(before)
    # (it is held to be stopping for some seconds; then it is seen to work on, and can be stopped again)
    until(lambda: not w.state["stopping"], "the end of its stopping")
    assert w.state["busy"], w.state
    three = press("browser")
    until(lambda: interrupted() == was + 1, lambda: f"the stop at the third press: '{one}', '{two}', '{three}', {stops(before)}")
    time.sleep(1.5)
    assert len(stops(before)) == 2, stops(before)
    print("PASS  Stop pressed twice, one key:", "; ".join(seen), f"; the first one lost: '{one}', '{two}', and once it is seen to work on '{three}': it stops")


def stop_while_typing(g):
    """Stop in the browser while the terminal waits for the agent's box: refused at once and said, and the next one works."""
    w = g.window
    g.t.keys("-l", "paint the gate")
    g.t.expect("paint the gate")
    g.quiet()
    said = w.say("work sticky")
    assert "result" in said, said
    g.t.keys("Enter")
    time.sleep(.4)
    before, began = g.keys(), time.monotonic()
    first = w.do("interrupt", thread=w.thread, target=w.state["target"])
    took = time.monotonic() - began
    assert "result" not in first, f"nothing was refused, so this shows nothing: {first} after {took:.1f} s"
    assert first.get("error") and took < 1.5, f"{first} after {took:.1f} s"
    time.sleep(2.5)
    second = w.do("interrupt", thread=w.thread, target=w.state["target"])
    assert second == {"result": True}, f"pressed again: {second}, after {first}"
    until(lambda: "Interrupted" in g.agent("capture-pane", "-pt", "%0"), "the stop")
    time.sleep(1)
    got = g.keys()[len(before):]
    assert got.count(b"\x03") + got.endswith(b"\x1b") == 1, got
    assert g.keys().count(b"paint the gate") == 1, g.keys()
    print(f"PASS  Stop while the terminal types: refused in words ({first['error']}), and the second one stops it")


def deaf(g):
    """The agent asks and doesn't read: the same answer again, then the same question again."""
    g.say("ask deaf twice")
    first = g.window.asked()
    before = g.keys()
    told = g.window.answer(first, 1)
    again = g.window.answer(first, 1)
    assert again.get("code"), f"pressed again, after {told}: {again}"
    second = g.window.asked(first["request"])
    time.sleep(2)
    assert g.keys() == before + b"1", f"two presses, and the next question in the same words: {g.keys()[len(before):]}"
    alike = next_alike(g, g.window, second, 1)
    until(lambda: answers(g) == ["Chosen 1", "Chosen 1"], "both answers")
    print("PASS  an agent that doesn't read its answer yet gets it once, and its next question none of it;", alike)


def deaf_both(g, first, *presses, window=None, words="ask deafer twice", apart=.5):
    """An agent that asks and doesn't read, answered from two places: one key, that of the `first` side, every later press
    refused in words, and its next question none."""
    g.say(words)
    asked = g.window.asked()
    g.t.expect("Send to claude")
    time.sleep(1)
    g.t.keys("1")
    time.sleep(.5)
    before = g.keys()
    told = at_once(*(partial(press, g, asked) for press in presses), apart=apart)
    w = window() if window else g.window
    until(lambda: g.keys() != before, lambda: f"any answer at all, told {told}")
    # (what it hasn't acted on yet comes to its next question)
    within(75, lambda: answers(g), lambda: "its taking the answer")
    time.sleep(2)
    got = g.keys()[len(before):]
    assert got == first, f"one key, the first side's, and none for the next question: {got}, told {told}"
    # (the terminal's own presses tell nothing)
    browser = [t for side in told for t in side or []]
    later = browser[1:] if presses[0] is by_browser else browser
    assert later and all(t.get("error") for t in later), f"a later press was taken: {told}"
    assert "Nothing was sent" not in browser[0].get("error", "") or later is browser, f"it went, and the first was told that it didn't: {told}"
    second = w.asked(asked["request"])
    alike = next_alike(g, w, second, 1)
    until(lambda: answers(g) == [f"Chosen {got.decode()}", "Chosen 1"], lambda: f"both answers: {answers(g)}")
    assert g.keys() == before + got + b"1", g.keys()[len(before):]
    return got, alike, told


def by_browser(g, asked): return [g.window.answer(asked, 2), g.window.answer(asked, 2)]


def by_terminal(g, asked):
    g.t.keys("Enter")
    time.sleep(1)
    g.t.keys("Enter")


def deaf_browser_first(g):
    print("PASS  a late agent, the browser's answer first, then the terminal's: one key", *deaf_both(g, b"2", by_browser, by_terminal))


def deaf_terminal_first(g):
    print("PASS  a late agent, the terminal's answer first, then the browser's: one key", *deaf_both(g, b"1", by_terminal, by_browser))


def deaf_two_windows(g):
    other = []

    def by_other(g, asked):
        other.append(Window(g.web).open(take=True))
        return [other[0].answer(asked, 1), other[0].answer(asked, 1)]

    print("PASS  a late agent, answered from one window and then from another: one key", *deaf_both(g, b"2", by_browser, by_other, window=lambda: other[0]))


def slow_taker(g):
    """Its key is read at once and acted on late: nothing lies unread, and the question still stands there."""
    print("PASS  an agent that reads its answer at once and acts on it after 10 s: one key",
          *deaf_both(g, b"2", by_browser, by_terminal, words="ask taker twice", apart=6.5))


def slow_taker60(g):
    def again(g, asked):
        # from both sides, all the minute long
        told = []
        for wait in (0, 14, 14, 14):
            time.sleep(wait)
            g.t.keys("Enter")
            told.append(g.window.answer(asked, 1))
        assert all(t.get("code") == "answered" for t in told), told
        return told

    print("PASS  an agent that acts on its answer after 60 s, a spinner running: one key", *deaf_both(g, b"2", by_browser, again, words="ask taker60 twice", apart=4))


def thrown(g):
    """The agent loses the first key: nothing tells that from a slow one, so only its own terminal frees it."""
    g.say("ask thrower twice")
    asked = g.window.asked()
    g.t.expect("Send to claude")
    time.sleep(1)
    g.t.keys("1")
    time.sleep(.5)
    before = g.keys()
    first = g.window.answer(asked, 2)
    until(lambda: g.keys() == before + b"2", lambda: f"the key that is lost: {g.keys()[len(before):]}, told {first}")
    for wait in (0, 6, 8):
        time.sleep(wait)
        told = g.window.answer(asked, 2)
        assert told.get("code") == "answered" and told.get("error"), told
    g.t.keys("Enter")
    until(lambda: says_held(g.t.expect("")), lambda: "the held answer's words:\n" + g.t.expect(""))
    assert g.keys() == before + b"2", g.keys()[len(before):]
    g.agent("send-keys", "-t", "%0", "1")
    until(lambda: answers(g) == ["Chosen 1"], lambda: f"answered in its own terminal: {answers(g)}")
    second = g.window.asked(asked["request"])
    told = g.window.answer(second, 2)
    assert told == {"result": True}, f"free again: {told}"
    until(lambda: answers(g) == ["Chosen 1", "Chosen 2"], lambda: f"both answers: {answers(g)}")
    assert g.keys() == before + b"212", g.keys()[len(before):]
    print("PASS  an agent that lost its answer: the others are refused in words, and its own terminal frees it")


def two_helpers_own(g): two_helpers(g, True)


def two_helpers(g, by_the_card=False):
    """Two of claude's helpers ask at once: the second one's hook is there while the first one's box still stands, answered
    and not taken yet."""
    w = g.window
    g.say("ask helpers")
    first = w.asked()
    g.t.expect("Send to claude")
    time.sleep(1)
    g.t.keys("1")
    time.sleep(.3)
    before = g.keys()
    told = w.answer(first, 2)
    # the box as the browser has it now, perhaps under the second one's id
    time.sleep(2.5)
    now = w.state["asks"]
    assert now and "suite" in now["text"], f"the first box, still: {now}"
    pressed = [w.answer(now, 1), w.answer(first, 1)]
    g.t.keys("Enter")
    until(lambda: answers(g), "its taking the answer")
    time.sleep(2)
    got = g.keys()[len(before):]
    assert got == b"2", f"the second helper's question took a key meant for the first: {got}, told {told}, then {pressed}, new id: {now['request'] != first['request']}"
    assert all(p.get("code") in ("answered", "changed") for p in pressed), pressed
    until(lambda: "bed" in ((w.state.get("asks") or {}).get("text") or ""), lambda: f"the second one's question: {w.state.get('asks')}")
    time.sleep(3)
    asked = w.state["asks"]
    if asked["request"]:
        assert w.answer(asked, 1) == {"result": True}
        told = "answered in the browser"
    else:
        # (tui-lead: counted, not red for the first build: safe, and the terminal can answer it)
        refused = w.answer(asked, 1)
        time.sleep(1)
        assert "error" in refused and g.keys()[len(before):] == b"2", f"no id, so nothing may go: {refused}, {g.keys()[len(before):]}"
        g.t.expect("asks you ·")
        if by_the_card:
            # (the way the browser's card names: the thread, then Answer in Terminal, and the key in the agent's own screen)
            g.t.keys("C-\\")
            until(lambda: "▌" not in "".join(r[33:] for r in g.t.expect("").splitlines()) and "bed comes next" in g.t.expect(""), "the agent's own terminal")
            time.sleep(.5)
            g.t.keys("1")
        else:
            g.t.keys("1")
            time.sleep(.8)
            g.t.keys("Enter")
        told = f"shut in the browser ({refused['error']}), answered " + ("in its own terminal" if by_the_card else "on mallee's card")
    until(lambda: answers(g) == ["Chosen 2", "Chosen 1"], lambda: f"both answers: {answers(g)}, {told}")
    time.sleep(1.5)
    assert g.keys()[len(before):] == b"21", g.keys()[len(before):]
    print("PASS  two helpers ask at once and claude is late: a second press on the first box isn't taken by the second, new id:", now["request"] != first["request"], "; the second one:", told)


GAPS = (0, .3, .8, 1.5, 2.2, 3)


def says_held(text):
    """The held answer's words, in either order of their halves, also where the window cuts their end."""
    return "taken your answer yet" in text or "Finish it in its own terminal" in text


def told_of(seen):
    """What came of the second of two alike, by the time that the first one's box was gone. From 2 s on it has to go, before
    that it can be held, and nothing else."""
    late = [f"{gap} s" for gap, what in seen if not (what == "free" or gap < 2 and what.startswith("HELD"))]
    said = ", ".join(f"{gap} s: {what}" for gap, what in seen)
    assert seen and not late, f"it didn't go, {', '.join(late)}: {said}"
    return said


def same_command(g): twice(g, "run", "browser")
def same_command_terminal(g): twice(g, "run", "terminal")

def tall_edits(g):
    """An edit too long to be shown whole: its Yes is shut in the browser, and says so without a key; its No goes. Twice alike."""
    w, ran, was = g.window, g.home / "ran", None
    for i in range(2):
        g.quiet()
        g.say("edit it 3")
        for box in range(2):
            asked, keys = w.asked(was), g.keys()
            was = asked["request"]
            time.sleep(1.5)
            told = w.answer(w.state["asks"], 1)
            time.sleep(1.5)
            assert told.get("code") == "unsupported" and "in its own terminal" in told.get("error", ""), f"a Yes to what isn't shown whole: {told}"
            assert g.keys() == keys and w.state["asks"]["request"] == was, f"refused, and a key all the same: {g.keys()[len(keys):]}"
            no = w.answer(w.state["asks"], 2)
            until(lambda: g.keys() == keys + b"2", lambda: f"the No, once: {g.keys()[len(keys):]}, told {no}")
            assert no == {"result": True}, f"the No went, and it was told: {no}"
            if not box: until(lambda: not w.state["asks"], "the first one's end")
            time.sleep(1.5)
            assert g.keys() == keys + b"2", g.keys()[len(keys):]
    assert ran.read_text() == "2222", ran.read_text()
    print("PASS  a long edit: Yes is shut in the browser and says", repr(told["error"]), "with no key; No goes, 4 of 4")


def tall_edits_no(g): twice(g, "edit", "browser", 2)
def same_command_no(g): twice(g, "run", "browser", 2)
# (its card has no Yes: "Answer in Terminal", which is claude's own screen, and "Don't run it")
def tall_edits_terminal(g): twice(g, "edit", "terminal", 2)


def twice(g, what, side, n=1):
    """Two alike, one after the other: how often the second is held. Never two keys for one box."""
    w, seen, ran, covered = g.window, [], g.home / "ran", set()
    # a box that isn't whole has only its No in the terminal, and that is an Escape
    no_card = what == "edit" and side == "terminal"
    key = b"\x1b" if no_card else b"%d" % n

    def count(): return len(ran.read_text()) if ran.exists() else 0

    def press(waits=True):
        """free, HELD, or the words it was refused with; then the agent's own terminal answers."""
        had, keys = count(), g.keys()
        if side == "browser":
            told = w.answer(w.state["asks"], n)
            why = "HELD" if told.get("code") == "answered" else told.get("error")
        else:
            g.t.expect("asks you ·")
            time.sleep(1)
            g.t.keys("Down" if no_card else str(n))
            time.sleep(.8)
            # (a number is held at once and says so; the Enter after it can say something else)
            early = g.t.expect("")
            if g.keys() == keys: g.t.keys("Enter")
            time.sleep(3)
            screen = g.t.expect("")
            if says_held(early) and not says_held(screen): covered.add(screen.splitlines()[-1][33:].strip())
            why = "HELD" if says_held(early) or says_held(screen) or "It may have arrived" in screen else next((r.strip() for r in screen.splitlines() if "whole command" in r or "Terminal to answer" in r), "refused: " + screen[-700:])
        if count() == had and g.keys() == keys:
            if why == "HELD" and waits:
                # does it ever go by itself, while its box stands?
                time.sleep(5)
                again = press(waits=False)
                return "HELD" + (", and free 5 s later" if again == "free" else ", and still 5 s later")
            g.agent("send-keys", "-t", "%0", "Escape" if no_card else str(n))
            until(lambda: count() == had + 1, "the answer in its own terminal")
            return why
        until(lambda: count() == had + 1, lambda: f"its taking the answer: {why}")
        assert side == "terminal" or told == {"result": True}, f"it went, and the browser was told: {told}"
        return "free"

    for gap in GAPS:
        g.rest()
        # the round before is over for both the hold and the terminal's Enter (after_held is about that one)
        time.sleep(5.5 if side == "terminal" else 2.2)
        g.say(f"{what} it {gap}")
        first, before = w.asked(), g.keys()
        time.sleep(1.5)
        one = press()
        assert one == "free", f"the first of two, after {gap} s, never went: {one}"
        until(lambda: (w.state.get("asks") or {}).get("request") not in (None, first["request"]), lambda: f"the second box after {gap} s: {w.state.get('asks')}")
        time.sleep(1.5)
        assert g.keys() == before + key, (gap, one, g.keys()[len(before):])
        two = press()
        time.sleep(1)
        assert g.keys() == before + key * 2, (gap, one, two, g.keys()[len(before):])
        seen.append((gap, two))
    print(f"PASS  claude, {what} twice, {'No' if n == 2 else 'Yes'} from the {side}, one key each; the second:", told_of(seen), f"; WRONG WORDS at the Enter after a held number: {sorted(covered)}" if covered else "")


def ticks(g, words="tick some"):
    """Several choices, from the browser: every tick, and one Submit."""
    w = g.window
    g.rest()
    g.say(words)
    w.asked()
    before = g.keys()
    time.sleep(2)
    asked = w.state["asks"]
    assert asked["multi"] and asked["options"][:3] == ["Apple", "Banana", "Cherry"], asked
    told = [w.answer(asked, 1, 3)]
    if "bar" in words:
        # claude's own review comes after it: answered with it, or by the person
        time.sleep(3)
        if not (g.home / "ticked").exists():
            review = w.state.get("asks") or {}
            assert "Submit answers" in (review.get("options") or []) and review.get("request"), f"{told}, then no review that can be answered: {review}"
            # pressed once more after a wrong word of refusal: nothing is ticked or submitted a second time
            keys, again = g.keys(), w.answer(asked, 1, 3)
            time.sleep(1.5)
            assert g.keys() == keys and "error" in again, f"the old page pressed again on the review: {again}, {g.keys()[len(keys):]}"
            told.append(w.answer(w.state["asks"], 1))
            time.sleep(1.5)
            keys, again = g.keys(), w.answer(review, 1)
            time.sleep(1.5)
            assert g.keys() == keys and "error" in again, f"the review submitted again: {again}, {g.keys()[len(keys):]}"
    until((g.home / "ticked").exists, lambda: f"the answer: {told}, {g.keys()[len(before):]}")
    time.sleep(1.5)
    got = g.keys()[len(before):]
    assert got == (b"13\x1b[C1" if "bar" in words else b"13\x1b[C\r"), (got, told)
    assert (g.home / "ticked").read_text() == "Apple,Cherry\n", (g.home / "ticked").read_text()
    wrong = [t["error"] for t in told if t != {"result": True}]
    assert not wrong, f"they went, and it was told: {wrong}"
    print(f"PASS  several ticks from the browser ({words}): each one once, and one Submit")


def ticks_bar(g): ticks(g, "tick bar")


def after_held(g):
    """A held answer, finished in claude's own terminal, and then a new message in mallee's: it goes with its Enter, or
    nothing is sent, the words stay, the foot names the way out and that sends it once."""
    w, ran = g.window, g.home / "ran"
    def count(): return len(ran.read_text()) if ran.exists() else 0
    def one():
        g.t.expect("asks you ·")
        g.t.keys("1")
        time.sleep(.8)
        g.t.keys("Enter")
        time.sleep(2)
    g.rest()
    g.say("run it 0")
    first = w.asked()
    time.sleep(1.5)
    one()
    until(lambda: (w.state.get("asks") or {}).get("request") not in (None, first["request"]), "the second box")
    time.sleep(1.5)
    one()
    held = count() == 1
    if held: g.agent("send-keys", "-t", "%0", "1")
    there = time.monotonic()
    until(lambda: count() == 2, "both runs")
    g.rest()
    # (typed at once, as a person may: not waited for the old card to go, for that hides it)
    typed, card = time.monotonic() - there, "asks you ·" in g.t.expect("")
    g.t.keys("-l", "a new message")
    time.sleep(.5)
    entered = time.monotonic() - there
    g.t.keys("Enter")
    time.sleep(1.5)
    if "a new message" not in g.told():
        # (tui-lead: the rule keeps an Enter meant for a question from sending a draft; not red for the first build)
        keys = g.keys()
        feet = []
        for _ in range(3):
            feet.append(g.t.expect("a new message").splitlines()[-1][33:].strip())
            if "Esc, then Enter sends" in feet[-1]: break
            g.t.keys("Enter")
            time.sleep(1.5)
        assert "Esc, then Enter sends" in feet[-1], f"it isn't sent and nothing says how: {feet}"
        assert g.keys() == keys and "a new message" not in g.told(), "an Enter went after all"
        g.t.keys("Escape")
        time.sleep(.5)
        g.t.keys("Enter")
        until(lambda: "a new message" in g.told(), "the message, after Esc and Enter")
        way = f"with Esc and Enter, as the foot says at Enter {len(feet)}" + (f"; before that it says {feet[0]!r}" if feet[1:] else "")
    else: way = "with its first Enter"
    time.sleep(1.5)
    assert g.told().count("a new message") == 1, g.told()
    print(f"PASS  a new message after a held answer ({held}) is sent once, {way}; typed {typed:.1f} s after the answer on claude's screen, mallee's old card still up then: {card}; the first Enter at {entered:.1f} s")


def held_told(g):
    """A held question: refused in the same words each time, for whoever presses; and what is known of it before a press. It is
    held as long as claude hasn't written down the result of the one before; with that there it is answered, once."""
    w, ran = g.window, g.home / "ran"
    def second(words):
        g.rest()
        g.say(words)
        first = w.asked()
        time.sleep(1.5)
        assert w.answer(w.state["asks"], 1) == {"result": True}
        until(lambda: (w.state.get("asks") or {}).get("request") not in (None, first["request"]), "the second box")
        time.sleep(1.5)
    had = g.keys()
    second("run it 0")
    assert w.answer(w.state["asks"], 1) == {"result": True}
    until(lambda: ran.read_text() == "11", "the second answer, with the first one's result there")
    time.sleep(2.2)
    assert ran.read_text() == "11" and g.keys()[len(had):].endswith(b"\r11"), g.keys()[len(had):]
    second("run bare 0")
    before, says, asked = g.keys(), [], w.state["asks"]
    shown = {k: v for k, v in asked.items() if k not in ("request", "prompt")}
    # (the second window takes the thread over, as one opened later does)
    for each in (lambda: w, lambda: Window(g.web).open(take=True)):
        each = each()
        until(lambda: (each.state.get("asks") or {}).get("request"), "it in this window")
        for _ in range(3):
            told = each.answer(each.state["asks"], 1)
            assert told.get("code") == "answered" and "in its own terminal" in told["error"], told
            says.append(told["error"])
            time.sleep(3)
    assert len(set(says)) == 1 and g.keys() == before, (says, g.keys()[len(before):])
    known = "terminal" in json.dumps(shown)
    g.agent("send-keys", "-t", "%0", "1")
    until(lambda: ran.read_text() == "1111", "its own terminal's answer")
    print(f"PASS  with the result there one key each; without it held for 18 s, both windows are told each time: {says[0]!r}; known before a press: {known}, {sorted(k for k, v in shown.items() if v)}")


def next_other(g):
    """Another question right after the first, answered 0 and 0.3 s after it is there, from the same side and the other: it
    goes at once, in the terminal once its card has stood there for a moment."""
    w, seen, bad = g.window, [], []
    def press(side, n, told):
        if side == "browser": told.append(w.answer(w.state["asks"], n))
        else:
            time.sleep(.9)
            g.t.keys(str(n))
            time.sleep(.3)
            g.t.keys("Enter")
    for i, (one, two, wait) in enumerate((a, b, c) for a in ("browser", "terminal") for b in ("browser", "terminal") for c in (0, .3)):
        g.rest()
        time.sleep(2.2)
        g.say(f"ask twice other {i}")
        first = w.asked()
        g.t.expect("asks you ·")
        time.sleep(1.5)
        before, told = g.keys(), []
        # (the browser's own call may still look after its key as the next one is pressed)
        pressing = threading.Thread(target=press, args=(one, 1, []))
        pressing.start()
        until(lambda: "bed" in ((w.state.get("asks") or {}).get("text") or "") and w.state["asks"].get("request") not in (None, first["request"]), lambda: f"the next question: {w.state.get('asks')}")
        time.sleep(wait)
        # (the card, not only its words: they stand in the thread from the rounds before)
        if two == "terminal": until(lambda: all(any("▌" in r[33:] and k in r for r in g.t.expect("").splitlines()) for k in ("asks you", "bed comes next")), "the next question's card")
        began = time.monotonic()
        press(two, 2, told)
        while g.keys() != before + b"12" and time.monotonic() - began < 2: time.sleep(.02)
        took, went = time.monotonic() - began, g.keys()[len(before):]
        foot = g.t.expect("").splitlines()[-1][33:].strip()
        what = f"{one}, then {two} after {wait} s: " + (f"went in {took:.1f} s" if went == b"12" else f"NOT, {told or foot}")
        seen.append(what)
        assert went in (b"12", b"1"), (what, went)
        if went == b"1":
            bad.append(what)
            time.sleep(3)
            if g.keys() == before + b"1": g.agent("send-keys", "-t", "%0", "2")
        pressing.join()
        until(lambda: answers(g)[-2:] == ["Chosen 1", "Chosen 2"], lambda: f"both answers: {answers(g)}, {what}")
    # (a key in the terminal right after an answer in the browser is refused by its own rule: "The question changed. Choose again.")
    real = [b for b in bad if not b.startswith("browser, then terminal") or "Another input" in b]
    assert not real, "; ".join(seen)
    print("PASS  another question right after the first:", "; ".join(seen))


def key_after(g):
    """A key in the terminal right after the browser's answer, with another question right behind it: it was meant for the
    first one and never answers the next. Once that one has been there for a while, a key does, once."""
    w, seen, bad = g.window, [], []
    for i, wait in enumerate((0, .1, .2, .4, .6, 1.2, 2)):
        g.rest()
        time.sleep(2.2)
        g.say(f"ask twice other {i}")
        w.asked()
        g.t.expect("asks you ·")
        time.sleep(1.5)
        before = g.keys()
        pressing = threading.Thread(target=w.answer, args=(w.state["asks"], 1))
        pressing.start()
        # from the moment that the agent has the browser's key
        end = time.monotonic() + 5
        while g.keys() == before and time.monotonic() < end: time.sleep(.005)
        time.sleep(wait)
        g.t.keys("2", "Enter")
        time.sleep(1.5)
        got = g.keys()[len(before):]
        foot = g.t.expect("")
        said = "choose again" if "Choose again" in foot else "another input" if "Another input" in foot else "nothing said"
        assert got in (b"1", b"12"), (wait, got)
        seen.append(f"{wait} s: {'went' if got == b'12' else 'not taken, ' + said}")
        # (the terminal sees the next one a moment later than the agent has the key, and takes none for its first 0.7 s)
        if got == b"12" and wait <= .6 or got == b"1" and (wait >= 2 or said != "choose again"): bad.append(seen[-1])
        pressing.join()
        if got == b"1":
            g.t.keys("2")
            time.sleep(.5)
            if g.keys() == before + b"1": g.t.keys("Enter")
            time.sleep(1)
            if g.keys() != before + b"12":
                bad.append(f"{wait} s: pressed again later it doesn't go either: {g.keys()[len(before):]}")
                g.agent("send-keys", "-t", "%0", "2")
        until(lambda: answers(g)[-2:] == ["Chosen 1", "Chosen 2"], lambda: f"both answers: {answers(g)}, {seen}")
    assert not bad, f"{bad}; all: {seen}"
    print("PASS  a key in the terminal after the browser's answer:", "; ".join(seen))


def inbox_again(root, back=False):
    """The same question again some time after an answer from the terminal's Inbox, no browser there: from which gap on the
    next answer goes. `back`: the person looks at the thread in between, as they would after the answer."""
    g, seen, covered = Garden(root), [], False
    def box(): return "Enter to select" in g.agent("capture-pane", "-pt", "%0")
    def press():
        g.t.expect("something else…")
        time.sleep(1)
        g.t.keys("2")
        g.t.expect("Send “Integration”")
        time.sleep(.5)
        g.t.keys("Enter")
    for gap in (.3, .8, 1.5, 3):
        before = len(answers(g))
        def chosen(): return answers(g)[before:]
        g.say(f"ask pause {gap}")
        g.t.expect("Type something")
        time.sleep(1)
        g.t.keys("C-l")
        press()
        until(lambda: chosen() == ["Chosen 2"], lambda: f"the first answer, {gap}: {chosen()}\n{g.t.expect('')}")
        if back: g.t.keys("Escape")
        until(box, "the next question")
        # (as long as mallee looks after the answer before, it takes no choice)
        if not back: g.t.expect("Sent to claude")
        time.sleep(1)
        if back: g.t.keys("C-l")
        went, words = "", ""
        for at in (0, 5):
            time.sleep(at)
            press()
            time.sleep(3)
            if len(chosen()) == 2:
                went = "free" if not at else "free 5 s later"
                break
            words = words or next((r[33:].strip() for r in g.t.expect("").splitlines() if any(k in r for k in ("taken your answer", "Finish it in its own", "Another input", "Choose again", "still asks", "in its own terminal"))), "no words")
            # Enter alone on the held one: nothing goes, and it should say the same again (from web-next-build 43f0c3bb on)
            keys = g.home / "keys"
            had = keys.read_bytes()
            g.t.keys("Enter")
            time.sleep(1)
            assert keys.read_bytes() == had, "an Enter alone sent an answer again"
            if not says_held(g.t.expect("")): covered = True
        assert len(chosen()) <= 2, chosen()
        if not went:
            g.agent("send-keys", "-t", "%0", "2")
            until(lambda: len(chosen()) == 2, "the answer in its own terminal")
        assert went == "free" or gap < 2, f"the next one, {gap} s later, has to go: {went or 'HELD'} ({words})"
        seen.append(f"{gap} s: {went or 'HELD, and still 5 s later'}" + (f" ({words})" if words else ""))
        assert chosen() == ["Chosen 2"] * 2, chosen()
        time.sleep(1)
        g.t.keys("Escape")
        time.sleep(5)
        g.t.keys("Escape")
        g.t.expect("Message claude")
    print(f"PASS  the same question again after an answer from the Inbox ({'back in the thread between' if back else 'staying there'}):", "; ".join(seen), "; WRONG WORDS at an Enter alone after a held answer" if covered else "")


def words_between(g, side):
    """A question answered, words of one's own said at once from the same side, and the agent asks the very same: that answer
    goes, one key each."""
    w, seen = g.window, []
    g.quiet()
    g.say("ask which suite")
    for i in range(4):
        before = len(answers(g))
        until(lambda: (w.state.get("asks") or {}).get("request"), lambda: f"question {i + 1}: {w.state.get('asks')}")
        g.t.expect("asks you ·")
        time.sleep(1)
        # (from here: what was said before is read by now)
        keys = g.keys()
        if side == "browser":
            told = w.answer(w.state["asks"], 2)
            assert told == {"result": True}, f"answer {i + 1}, after {seen}: {told}"
        else:
            g.t.keys("2")
            time.sleep(.5)
            g.t.keys("Enter")
        until(lambda: answers(g)[before:] == ["Chosen 2"], lambda: f"answer {i + 1}, after {seen}: {answers(g)[before:]}\n{g.t.expect('')}")
        taken = time.monotonic()
        assert g.keys()[len(keys):] == b"2", g.keys()[len(keys):]
        if i == 3: break
        words, refused = f"ask once more {i}", []
        if side == "browser":
            until(lambda: w.state.get("target") and not w.state.get("asks"), "the question's end in the browser")
            while (told := w.say(words)) != {"result": True} and "result" not in told and time.monotonic() < taken + 12:
                refused.append(told.get("code") or told["error"])
                time.sleep(.2)
            assert "result" in told, told
        else:
            g.t.expect("Message claude")
            g.say(words)
        until(lambda: words in g.told(), words)
        until(lambda: "Enter to select" in g.agent("capture-pane", "-pt", "%0"), "the question again")
        seen.append(f"{time.monotonic() - taken:.1f} s" + (f" (refused as {sorted(set(refused))} till then)" if refused else ""))
        assert g.told().count(words) == 1, g.told()
    print(f"PASS  answered from the {side}, words said there at once, the same question again: its answer goes, one key each; the question was gone for", ", ".join(seen))


def words_browser(g): words_between(g, "browser")
def words_terminal_(g): words_between(g, "terminal")


def too_early(root):
    """The terminal alone: 2 and Enter pressed while the answer to the first question is still on its way, another question
    behind it. No key may answer the next question unseen; where the 2 went is told."""
    g, seen, lying = Garden(root), [], False
    keys = g.home / "keys"
    # (right of the sidebar, which has a bar of its own)
    def rows(): return [r[33:] for r in g.t.expect("").splitlines()]
    def card(words): return any("▌" in r and words in r for r in rows())
    def stands():
        shot = [r for r in rows() if "▌" in r]
        return "none" if not shot else "next" if any("bed comes next" in r for r in shot) else "first, sending" if any("Sending" in r for r in shot) else "first"
    def look(track):
        """One screen: the card, the choice marked on it, and whether the early 2 was told."""
        screen = g.t.expect("")
        shot = [r[33:] for r in screen.splitlines() if "▌" in r[33:]]
        card = "none" if not shot else "next" if any("bed comes next" in r for r in shot) else "first, sending" if any("Sending" in r for r in shot) else "first"
        choice = next((r.split("❯", 1)[1].split()[0] for r in shot if "❯" in r), "-")
        now = f"{card} [{choice}]" + (" TOO SOON" if "came too soon" in screen else "")
        if not track or track[-1] != now: track.append(now)
        return card
    # (down: an arrow behind the 2, swallowed as no card can take it, and the Enter only at the next card: a choice nobody made)
    for i, (wait, down) in enumerate([(w, False) for w in (0, .05, .1, .2, .4, .8)] + [(0, True), (.1, True), (1.5, True)]):
        until(lambda: "Message claude" in g.t.expect(""), "the message box")
        time.sleep(1.5)
        g.say(f"ask twice other {i}")
        until(lambda: card("Which suite"), "the first question's card")
        time.sleep(1.5)
        before = len(keys.read_bytes())
        g.t.keys("1")
        time.sleep(.3)
        g.t.keys("Enter")
        time.sleep(wait)
        track = []
        stood = look(track)
        g.t.keys("2")
        track.append("2")
        early = look(track) != "next"
        if down:
            g.t.keys("Down")
            track.append("Down")
            swallowed = look(track) != "next"
            until(lambda: look(track) == "next", "the next question's card")
        end = time.monotonic() + .3
        while time.monotonic() < end: then = look(track)
        told = any("TOO SOON" in t for t in track)
        g.t.keys("Enter")
        time.sleep(2)
        went = keys.read_bytes()[before:]
        assert went in (b"1", b"12"), went
        assert not down or not swallowed or went == b"1", f"2, Down, and Enter at the next card sent an answer nobody chose: {went}"
        # (red under load can be the picture alone: it shows the old card still, and the 2 is read once the next one is drawn, and
        # chosen there. Play such a red alone before calling it a fault)
        assert down or not early or went == b"1", f"a 2 pressed before the next question stood was kept, and answered it: {went}"
        # (a kept 2 behind a swallowed Down would stand on 2 as well: only the words tell them apart)
        assert went == b"1" or stood == "next" or not down or told, f"the 2 was kept, or dropped without a word, and 2 was sent: {track}"
        assert went == b"1" or then == "next", f"the next question took an answer sent while the card was: {then}"
        told = told or "came too soon" in g.t.expect("")
        # (all three at the next card: 2, Down to "Type something.", and Enter opens that)
        opened = down and not swallowed and "Send answer" in g.t.expect("")
        if went == b"1": g.agent("send-keys", "-t", "%0", "2")
        until(lambda: answers(g)[-2:] == ["Chosen 1", "Chosen 2"], lambda: f"both answers: {answers(g)}")
        until(lambda: not card(""), "no card")
        time.sleep(1)
        left = "Message claude" not in g.t.expect("")
        seen.append(f"{wait} s{(', 2 then Down (' + ('swallowed' if swallowed else 'at the next card') + ')') if down else ''}, card at the 2: {stood}, at the Enter: {then}: " + (f"answered the next, keys {went!r}" if went == b"12" else "LEFT IN THE MESSAGE BOX" if left else "not taken, and said so" if told else "its own answer's field opened, nothing sent" if opened else "NOT TAKEN AND NOT SAID") + f" ({' > '.join(track)})")
        if left:
            lying = True
            for _ in range(3): g.t.keys("BSpace")
            until(lambda: "Message claude" in g.t.expect(""), lambda: "the box emptied:\n" + g.t.expect(""))
    # words begun while the answer is on its way: whole, or without the number they begin with, and then it is said
    for i, words in enumerate(("add 2 more", "2 more things")):
        time.sleep(1.5)
        g.say(f"ask twice other words {i}")
        until(lambda: card("Which suite"), "the first question's card")
        time.sleep(1.5)
        g.t.keys("1")
        time.sleep(.3)
        g.t.keys("Enter")
        stood = stands()
        g.t.keys("-l", words)
        time.sleep(.3)
        told = "came too soon" in g.t.expect("")
        until(lambda: "bed" in g.agent("capture-pane", "-pt", "%0"), "the next question")
        time.sleep(1.5)
        if answers(g)[-1] != "Chosen 2": g.agent("send-keys", "-t", "%0", "2")
        until(lambda: answers(g)[-2:] == ["Chosen 1", "Chosen 2"], lambda: f"both answers: {answers(g)}")
        until(lambda: not card(""), "no card")
        # (the words end where the row's room begins: the hint at its right is not theirs, however its key is written)
        box = next((r.split("❯", 1)[1].strip().split("   ")[0] for r in rows() if "❯" in r), "")
        seen.append(f"'{words}' typed, card: {stood}: the box has '{box}'" + (", and it is said" if told else ""))
        if stood == "first, sending": assert box == words or told and words[0] == "2" and box == words[1:].strip(), seen[-1]
        g.t.keys("C-u")
    # (0.4.4 and 0.4.5 leave it there: red until the build after)
    assert not lying, "a 2 pressed too early lies in the message box: " + "; ".join(seen)
    assert "NOT TAKEN AND NOT SAID" not in "; ".join(seen), "; ".join(seen)
    print("PASS  a 2 pressed too early in the terminal alone:", "; ".join(seen))


def early_tab(root):
    """Two questions in one: '2 more' typed while the first one's answer is on its way, then Enter at the second: a choice
    nobody made, and the agent gets nothing of it."""
    g, seen = Garden(root), []
    keys = g.home / "keys"
    def rows(): return [r[33:] for r in g.t.expect("").splitlines()]
    def card(words): return any("▌" in r and words in r for r in rows())
    for i, wait in enumerate((0, .2, .4)):
        until(lambda: "Message claude" in g.t.expect(""), "the message box")
        time.sleep(1.5)
        g.say(f"doors {i}")
        until(lambda: card("Which wall"), "the first question's card")
        time.sleep(1.5)
        before, told = len(keys.read_bytes()), len(g.told())
        g.t.keys("1")
        time.sleep(.3)
        g.t.keys("Enter")
        time.sleep(wait)
        g.t.keys("-l", "2 more")
        sending, soon = not card("Which door"), "came too soon" in g.t.expect("")
        until(lambda: card("Which door"), "the second question's card")
        time.sleep(.3)
        g.t.keys("Enter")
        time.sleep(1.5)
        went, foot = keys.read_bytes()[before:], rows()[-1].strip()
        seen.append(f"{wait} s, {'while sending' if sending else 'at the second'}: the agent got {went}" + (", 'came too soon' said" if soon or "came too soon" in foot else "") + f", foot: '{foot}'")
        assert not sending or went == b"1" and len(g.told()) == told, "; ".join(seen)
        if went == b"1": g.agent("send-keys", "-t", "%0", "1")
        until(lambda: not card(""), "no card")
        g.t.keys("C-u")
    assert "while sending" in "; ".join(seen), f"never typed in time: {seen}"
    print("PASS  '2 more' typed too early, and Enter at the next tab:", "; ".join(seen))


def inbox_words(root):
    """An answer from the Inbox, then words of one's own at once, and the agent asks the very same: that answer goes."""
    g, seen = Garden(root), []
    g.say("ask which suite")
    for i in range(4):
        before = len(answers(g))
        g.t.expect("Type something")
        time.sleep(1)
        g.t.keys("C-l")
        g.t.expect("something else…")
        time.sleep(1)
        g.t.keys("2")
        g.t.expect("Send “Integration”")
        time.sleep(.5)
        g.t.keys("Enter")
        until(lambda: answers(g)[before:] == ["Chosen 2"], lambda: f"answer {i + 1}, after {seen}: {answers(g)[before:]}\n{g.t.expect('')}")
        if i == 3: break
        taken = time.monotonic()
        g.t.keys("Escape")
        g.t.expect("Message claude")
        words = f"ask once more {i}"
        g.say(words)
        until(lambda: words in g.told(), words)
        until(lambda: "Enter to select" in g.agent("capture-pane", "-pt", "%0"), "the question again")
        seen.append(f"{time.monotonic() - taken:.1f} s")
        assert g.told().count(words) == 1, g.told()
    print("PASS  answered in the Inbox, words said at once, the same question again: its answer goes, once each; the question was gone for", ", ".join(seen))


def inbox_again_back(root): inbox_again(root, back=True)


def mute(g):
    """A turn that ends without a word, its hook still busy, as when codex refuses its model."""
    g.quiet()
    said = g.window.say("mute")
    assert "result" in said, said
    until(lambda: "mute" in g.told(), "the message")
    time.sleep(12)
    said = g.window.say("water the beans")
    assert "result" in said, f"at work for ever: {said}"
    g.tells("Plant the peas", "mute", "water the beans")
    print("PASS  a turn that ended without a word is over after 12 s: the browser's next message goes")


def plan_shown(g, words):
    g.say(words)

    def shown():
        asks = g.window.state.get("asks")
        return asks if asks and asks.get("options") else None

    until(shown, "the plan's question in the browser")
    time.sleep(2)
    return shown(), g.keys()


def no_yes(g, asked, before, code):
    """No Yes to `asked` is taken, and none reaches the agent."""
    for n in (1, 2):
        told = g.window.answer(asked, n)
        assert told.get("code") == code and told.get("error"), f"a Yes to a plan, not refused as {code}: {told}, for {asked}"
    time.sleep(1)
    assert g.keys() == before, f"a Yes to a plan reached the agent: {g.keys()[len(before):]}"
    return told


def plan_marked(g):
    """Its Yes goes once, for the version that was shown and no other."""
    asked, before = plan_shown(g, "plan the shop")
    assert asked.get("plan") is True and isinstance(asked.get("plan_version"), str), f"a plan, told as any question: {asked}"
    for other in (dict(asked, plan_version="another"), {k: v for k, v in asked.items() if k != "plan_version"}):
        no_yes(g, other, before, "changed")
    told = g.window.answer(asked, 2)
    assert "result" in told, told
    until(lambda: g.keys() != before, "the Yes to the plan")
    again = g.window.answer(asked, 2)
    time.sleep(2)
    assert g.keys() == before + b"2", f"not one Yes: {g.keys()[len(before):]}, the second: {again}"
    print("PASS  a plan is marked as one, and its Yes goes once, for the version shown and no other; again:", again)


def plan_older(g):
    """In the words of another claude."""
    asked, before = plan_shown(g, "plan older shop")
    told = no_yes(g, asked, before, "unsupported")
    print("PASS  a plan in other words: the server takes no Yes either:", told, "marked:", asked.get("plan"))


def plan_file_written(g):
    """Written to while claude asks: the page has the words of its call, and a Yes is to those."""
    asked, before = plan_shown(g, "plan file shop")
    file = g.home / ".claude/plans/shop.md"
    file.write_text("# The shop\n\n1. Burn the gate\n")
    time.sleep(1.5)
    now, read = g.window.state["asks"], g.window.do("plan", thread=g.window.thread)["result"]
    assert "Paint the gate" in read["markdown"] and "Burn" not in read["markdown"], read
    assert read["version"] == now["plan_version"] == asked["plan_version"], (read["version"], now, asked)
    told = g.window.answer(now, 2)
    assert "result" in told, told
    until(lambda: g.keys() != before, "the Yes to the plan")
    time.sleep(1)
    assert g.keys() == before + b"2", g.keys()[len(before):]
    print("PASS  a plan's file written to while claude asks: the words of its call are shown, and the Yes is to those")


def plan_wordless(g):
    """A call that gives only a file: what it asks a Yes for can't be shown, so there is none."""
    asked, before = plan_shown(g, "plan wordless file shop")
    assert "plan_version" not in asked, asked
    told = no_yes(g, asked, before, "unsupported")
    print("PASS  claude's plan without the words of its call takes no Yes:", told)


def plan_replies(g):
    """A plan that waits, its agent at rest: comments and Start from a page."""
    w, file = g.window, g.home / ".claude/plans/shop.md"
    g.quiet()  # (right after the setup's message another from the browser is refused, and nothing is sent)
    r = w.say("plan rests file shop"); print("SAY", r, flush=True)
    until(lambda: "plan rests file shop" in g.told() and w.state.get("plan"), "the plan in the browser")
    g.quiet()
    def do(method, press=None, **more): return w.do(method, press, **dict(dict(thread=w.thread, target=w.state["target"], version=read()["version"]), **more))
    def read(): return w.do("plan", thread=w.thread)["result"]
    seen, before, told = read(), g.keys(), g.told()
    gate, sign = dict(n=1, line="1. Paint the gate", words="Green"), dict(n=2, line="2. Hang the sign", words="Higher")
    # written to between the look and the press
    file.write_text(seen["markdown"] + "\n3. Burn the till\n")
    for method, more in (("plan_start", {}), ("plan_comment", dict(comments=[gate]))):
        no = do(method, version=seen["version"], **more)
        assert no.get("code") == "changed", (method, no)
    # to another agent than the one there, and a line that isn't in it: none of them goes
    other = dict(w.state["target"], pid=1)
    assert [do("plan_start", target=t).get("code") for t in (other, None)] == ["gone", "gone"]
    no = do("plan_comment", comments=[gate, dict(line="4. Sell the shop", words="No")])
    assert no.get("code") == "failed", no
    time.sleep(1)
    assert g.keys() == before and g.told() == told, "something was typed"
    # two comments are one message, and a press sent twice is one
    press = str(uuid.uuid4())
    for _ in range(2): assert do("plan_comment", press, comments=[gate, sign]).get("result") is True, w.events[-1]
    until(lambda: len(g.told()) > len(told), "the comments")
    g.quiet()
    [said] = g.told()[len(told):]
    assert said.startswith("On the plan: Green") and "Higher" in said and "Paint the gate" in said and "Hang the sign" in said, said
    press = str(uuid.uuid4())
    for _ in range(2): assert do("plan_start", press, version=read()["version"]).get("result") is True, w.events[-1]
    until(lambda: len(g.told()) > len(told) + 1, "the Start")
    g.quiet()
    [start] = g.told()[len(told) + 1:]
    assert start.startswith("Start the plan"), start
    again = do("plan_start")
    assert again.get("error") and len(g.told()) == len(told) + 2, again
    print("PASS  a plan's comments go as one message and its Start once, both only for the version and the agent shown; started, again:", again)


# Another agent that asks one question: its screen as the parser's own tests have it. A digit chooses and Enter sends, or
# the digit alone where `at_once`. Every byte it gets is kept.
ASKER = r'''import os, sys, tty
from pathlib import Path
box, at_once = Path(sys.argv[1]), sys.argv[2] == "1"
# (agy holds a file open that names its conversation)
held = open(sys.argv[3], "w") if sys.argv[3:] else None
gaps = [float(g) for g in (box / "gaps").read_text().split()] if (box / "gaps").exists() else []
def again(n, gap):
    """Asks the same once more after `gap`, with what its hook and its transcript say of that."""
    import subprocess, time
    def tag(*what): subprocess.run(["tmux", *sum((["set-option", "-p", "-t", os.environ["TMUX_PANE"], "@mallee_" + k, v, ";"] for k, v in what), [])[:-1]])
    if (box / "hook").exists(): tag(("state", "busy"))
    log = Path((box / "log").read_text())
    def add(what):
        with log.open("a") as f: f.write((box / what).read_text().replace("@N@", str(n)).replace("@M@", str(2 * n + 2)).replace("@R@", str(2 * n + 3)))
    if (box / "over").exists(): add("over")
    time.sleep(gap)
    if (box / "call").exists(): add("call")
    if (box / "hook").exists(): tag(("permission", f"q{n + 2}"), ("state", "asks"))
    draw("asks1")
asked = 0
def draw(name): os.write(1, ("\033[2J\033[H" + (box / name).read_text().replace("\n", "\r\n")).encode())
tty.setraw(0); chosen = 1; draw("asks1"); done = False
while True:
    got = os.read(0, 64)
    with (box / "got").open("ab") as f: f.write(got)
    for c in got.decode(errors="ignore"):
        if done: continue
        if c in "12": chosen = int(c); draw(f"asks{c}")
        if c == "\r" or c in "12" and at_once:
            done = True; draw("rests")
            with (box / "chosen").open("a") as f: f.write(str(chosen))
            if gaps: again(asked, gaps.pop(0)); asked += 1; done = False
'''

ASKED = {"questions": [{"question": "Which fruit?", "options": [{"label": "Apple", "description": "Crisp."}, {"label": "Pear", "description": "Soft."}]}]}


def asker(g, agent, beside=False):
    """The screens of its question and the transcript it writes, in the form that mallee's reader of it reads."""
    conv = str(uuid.uuid4())
    rule, on = "─" * 60, lambda n, k, yes, no: yes if n == k else no
    screens = {
        "codex": lambda n: f"  Question 1/1 (1 unanswered)\n  Which fruit?\n\n  {on(n, 1, '›', ' ')} 1. Apple  Crisp.\n  {on(n, 2, '›', ' ')} 2. Pear   Soft.\n\n  tab to add notes | enter to submit answer | esc to interrupt\n",
        "agy": lambda n: f"{rule}\nQuestion\n{rule}\nQuestion 1/1: Which fruit?\n\n{on(n, 1, '>', ' ')} 1. Apple\n{on(n, 2, '>', ' ')} 2. Pear\n  3. Write-in...\n\n  ↑/↓ Navigate · enter Select · esc Skip\nesc to cancel   auto · Gemini Neon · high\n",
        "grok": lambda n: f"  ┃  Which fruit?\n  ┃\n  ┃  1 ({on(n, 1, '●', '○')}) Apple\n  ┃  2 ({on(n, 2, '●', '○')}) Pear\n  ┃  z (○) Type your answer here\n  ┃\n  ┃  ↑/↓ navigate · y copy     Enter:submit\n",
        "opencode": lambda n: "  ┃  Questions\n  ┃\n  ┃  Which fruit?\n  ┃\n  ┃  1. Apple\n  ┃     Crisp.\n  ┃  2. Pear\n  ┃     Soft.\n  ┃  3. Type your own answer\n  ┃\n  ┃  ↑↓ select  enter submit  esc dismiss\n  ┃\n",
    }
    now = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime())

    def write(file, *rows):
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text("".join(json.dumps(row) + "\n" for row in rows))

    if agent == "codex":
        item = lambda **payload: dict(type="response_item", timestamp=now, payload=payload)
        write(g.home / time.strftime(f".codex/sessions/%Y/%m/%d/rollout-%Y-%m-%dT%H-%M-%S-{conv}.jsonl"),
              dict(type="session_meta", timestamp=now, payload=dict(id=conv, cwd=str(g.repo))),
              item(type="message", role="user", content=[dict(type="input_text", text="Ask me")]),
              item(type="function_call", name="request_user_input", call_id="c1", arguments=json.dumps(ASKED)) if not beside else
              item(type="function_call", name="request_user_input_async", call_id="c1", arguments=json.dumps(dict(questions=[dict(title="Which fruit?", options=["Apple", "Pear"])]))),
              *([item(type="function_call_output", call_id="c1", output='{"accepted":true}'),
                 item(type="function_call", name="exec_command", call_id="c2", arguments=json.dumps(dict(cmd="ls"))),
                 item(type="function_call_output", call_id="c2", output="seeds.txt"),
                 item(type="function_call", name="exec_command", call_id="c3", arguments=json.dumps(dict(cmd="sleep 60")))] if beside else []))
    elif agent == "agy":
        base = g.home / ".gemini/antigravity-cli"
        write(base / "brain" / conv / ".system_generated/logs/transcript_full.jsonl",
              dict(step_index=0, type="USER_INPUT", source="USER_EXPLICIT", created_at=now, content="Ask me"),
              dict(step_index=1, type="PLANNER_RESPONSE", source="MODEL", created_at=now, tool_calls=[dict(name="ask_question", args=ASKED)]))
        write(base / "history.jsonl", dict(workspace=str(g.repo), conversationId=conv))
    elif agent == "grok":
        # (what its host calls the tool, nobody has written down here)
        folder = "".join(c if c.isascii() and c.isalnum() else "-" for c in str(g.repo)).lstrip("-")
        host = g.home / ".grok/agent-host"
        write(host / "projects" / folder / "agent-transcripts" / conv / f"{conv}.jsonl",
              dict(role="user", message=dict(content=[dict(type="text", text="<user_query>Ask me</user_query>")])),
              dict(role="assistant", message=dict(content=[dict(type="tool_use", id="q1", name="AskQuestion", input=ASKED)])))
        write(host / "sessions" / conv / "meta.json", dict(title="Ask me"))
    else:
        tool = dict(type="tool", id="p1", name="question", state=dict(status="running", input=ASKED))
        (g.home / "data/opencode").mkdir(parents=True, exist_ok=True)
        write(g.home / "page.json", dict(data=[dict(id=conv, title="Ask me", location=dict(directory=str(g.repo)))]))
        write(g.home / "export.json", dict(info=dict(id=conv), messages=[dict(type="user", text="Ask me"), dict(type="assistant", content=[tool])]))
        (g.home / "bin/opencode").write_text('#!/bin/sh\ncase "$1 $2" in\n"api GET") cat "$HOME/page.json";;\n"session export") cat "$HOME/export.json";;\n*) exit 1;;\nesac\n')
    box = g.home / f"box-{agent}"
    box.mkdir()
    # asked again: the end of the call before, and the next call (opencode's export is left as it is)
    turns = {
        "codex": lambda: (item(type="function_call_output", call_id="c1", output='{"answers":{}}'), item(type="function_call", name="request_user_input", call_id="d@N@", arguments=json.dumps(ASKED))),
        "agy": lambda: (dict(step_index="@M@", type="ASK_QUESTION", source="MODEL", created_at=now, content="ok"), dict(step_index="@R@", type="PLANNER_RESPONSE", source="MODEL", created_at=now, tool_calls=[dict(name="ask_question", args=ASKED)])),
        "grok": lambda: (dict(role="assistant", message=dict(content=[])), dict(role="assistant", message=dict(content=[dict(type="tool_use", id="e@N@", name="AskQuestion", input=ASKED)]))),
    }
    if agent in turns:
        for name, row in zip(("over", "call"), turns[agent]()):
            (box / name).write_text(json.dumps(row).replace('"@M@"', "@M@").replace('"@R@"', "@R@") + "\n")
        log = next(f for f in (g.home / {"codex": ".codex", "agy": ".gemini", "grok": ".grok"}[agent]).rglob("*.jsonl") if conv in str(f))
    else: log = box / "none"
    (box / "log").write_text(str(log))
    if agent != "agy": (box / "hook").touch()
    (box / "asker.py").write_text(ASKER)
    said = {"codex": "› Ask me", "agy": "> Ask me", "grok": "  ❯ Ask me", "opencode": "  ┃  Ask me"}[agent] + "\n\n"
    for n in (1, 2): (box / f"asks{n}").write_text(said + screens[agent](n))
    (box / "rests").write_text(said + "Done.\n")
    return conv, box


def beside_us(g, agent, beside=False, gaps=()):
    """The agent in a window of its own, opened in the browser as it asks."""
    conv, box = asker(g, agent, beside)
    if gaps: (box / "gaps").write_text(" ".join(map(str, gaps)))
    space = g.agent("display-message", "-pt", "%0", "#{session_name}").strip()
    run = f"exec python3 {box}/asker.py {box} 1"
    if agent == "agy":
        lock = g.home / f".gemini/antigravity-cli/presence/{conv}.lock"
        lock.parent.mkdir(parents=True)
        run += f" {lock}"
    pane = g.agent("new-window", "-d", "-t", space + ":", "-c", str(g.repo), "-n", agent, "-P", "-F", "#{pane_id}", run).strip()
    # what the hook says of the agents that have one
    tags = dict(agent=agent, conv=conv, started="1", **(dict(state="asks", permission="q1", session=conv) if agent != "agy" else {}))
    for name, value in tags.items(): g.agent("set-option", "-p", "-t", pane, "@mallee_" + name, value)
    w = g.window
    until(lambda: any(agent in t and conv in t and row["live"] for t, row in w.threads.items()), lambda: f"its thread and agent in the list: {w.threads}")
    w.thread = next(t for t in w.threads if agent in t and conv in t)
    told = w.do("open", thread=w.thread)
    assert told.get("result") is True, told
    until(lambda: (w.state.get("target") or {}).get("pane") == pane, lambda: f"the agent: {g.agent('show-options', '-pt', pane)}\n{g.agent('capture-pane', '-pt', pane)}")
    until(lambda: (w.state.get("asks") or {}).get("request"), lambda: f"a question that can be answered: {w.state.get('asks')}\n{g.agent('capture-pane', '-pt', pane)}")
    # (its transcript is read a moment later)
    time.sleep(3)
    return box, pane


def alike(g, agent):
    """Its question again and again in the same words: how often the next one is held, by the time between them."""
    gaps = [g for gap in GAPS[:-1] for g in (gap, 3)]
    box, pane = beside_us(g, agent, gaps=gaps)
    w, seen, wrong = g.window, [], 0

    def chosen(): return (box / "chosen").read_text() if (box / "chosen").exists() else ""

    for i, gap in enumerate([None, *gaps]):
        if gap is not None: time.sleep(gap)
        until(lambda: (w.state.get("asks") or {}).get("request"), lambda: f"question {i}: {w.state.get('asks')}")
        time.sleep(1.5)
        told = w.answer(w.state["asks"], 2)
        time.sleep(.5)
        # (the next box is there so soon that mallee can't say whether this one took it)
        if told != {"result": True} and "still asks this" in told.get("error", "") and len(chosen()) == i + 1: told, wrong = {"result": True}, wrong + 1
        if told != {"result": True}:
            assert told.get("code") == "answered", (agent, gap, told)
            assert len(chosen()) == i, f"held, and chosen all the same: {chosen()}"
            g.agent("send-keys", "-t", pane, "2")
        until(lambda: len(chosen()) == i + 1, lambda: f"answer {i} after {gap} s: {told}")
        if gap is not None: seen.append((gap, "free" if "result" in told else "HELD"))
        assert chosen() == "2" * (i + 1), chosen()
    time.sleep(1)
    assert chosen() == "2" * (len(gaps) + 1) and (box / "got").read_bytes().count(b"2") == len(gaps) + 1, (box / "got").read_bytes()
    print(f"PASS  {agent}, the same question again, one key each; the next:", told_of(seen), f"; WRONG WORDS though it went: {wrong}" if wrong else "")


def alike_codex(g): alike(g, "codex")
def alike_agy(g): alike(g, "agy")
def alike_grok(g): alike(g, "grok")
def alike_opencode(g): alike(g, "opencode")


# agy 2.5's box for a command, as phone_home has it: drawn anew every 2 s, its rows filled with spaces every other time. No
# hook, no state: only its transcript says which call it waits for (the call as it asks, the result once the answer is
# taken). It reads its answer at once and takes it `late` seconds after. "sub": the box is a subagent's, for the very
# command that agy itself runs meanwhile; agy's run ends after 4 s, and agy asks for the same command once more.
AGY_LATE = r'''import json, os, select, sys, time, tty
from pathlib import Path
box, log, late, sub = Path(sys.argv[1]), Path(sys.argv[2]), float(sys.argv[3]), sys.argv[4] == "sub"
held, step = open(sys.argv[5], "w"), 0
def write(type, source, **more):
    global step
    with log.open("a") as f: f.write(json.dumps(dict(step_index=step, type=type, source=source, created_at=time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), **more)) + "\n")
    step += 1
def call(): write("PLANNER_RESPONSE", "MODEL", tool_calls=[dict(name="run_command", args=dict(CommandLine="cargo test", Cwd=os.getcwd()))])
def ran(): write("RUN_COMMAND", "MODEL", content="Created At: now")
def asks(n, late, meanwhile):
    drawn, began, took = 0, None, 0
    while began is None or time.monotonic() < began + late:
        rows = ["Command", "─" * 78, "", "Requesting permission for:", "   cargo test", "", "Run this command?", "> 1. Yes, run command",
                "  2. Yes, and always allow in this conversation for commands that start with 'cargo'", "  3. Yes, and always allow for commands that start with 'cargo' (Persist to settings.json)",
                "  4. No, cancel", "", "  ↑/↓ Navigate · tab Amend · ctrl+g edit/expand command", "esc to cancel"]
        os.write(1, ("\033[2J\033[H" + "\r\n".join(row.ljust(98) if drawn % 2 == 0 else row for row in rows)).encode())
        drawn += 1
        end = time.monotonic() + 2
        while time.monotonic() < end and (began is None or time.monotonic() < began + late):
            if select.select([0], [], [], .05)[0]:
                for c in os.read(0, 64).decode(errors="ignore"):
                    with (box / "got").open("a") as f: f.write(json.dumps([n, c, round(time.monotonic() - (began or time.monotonic()), 1)]) + "\n")
                    began = began or time.monotonic()
            if began and meanwhile and time.monotonic() > began + 4: meanwhile = meanwhile()
tty.setraw(0)
write("USER_INPUT", "USER_EXPLICIT", content="<USER_REQUEST>\nWater the agaves\n</USER_REQUEST>")
if sub:
    write("PLANNER_RESPONSE", "MODEL", tool_calls=[dict(name="invoke_subagent", args=dict(Prompt="Run the tests", Role="Tester", TypeName="research"))])
    write("GENERIC", "MODEL", content='Created At: now\nCreated the following subagent:\n{\n  "conversationId": "5ub-1",\n  "logAbsoluteUri": "file:///x"\n}')
call()
def again(): ran(); call()
asks(1, late, again if sub else None)
if not sub: again()
(box / "second").touch()
asks(2, 0, None)
ran(); write("PLANNER_RESPONSE", "MODEL", content="Watered")
(box / "done").touch()
os.write(1, "\033[2J\033[H❯ ".encode())
time.sleep(600)
'''


def agy_late(g, first, mode="own"):
    """Its box stands 10 s after the answer and both sides press again and again: one key, and none for the next."""
    conv, base, box = str(uuid.uuid4()), g.home / ".gemini/antigravity-cli", g.home / "box-agy"
    log = base / "brain" / conv / ".system_generated/logs/transcript_full.jsonl"
    for folder in (log.parent, base / "presence", box): folder.mkdir(parents=True)
    (base / "history.jsonl").write_text(json.dumps(dict(workspace=str(g.repo), conversationId=conv)) + "\n")
    (box / "agy.py").write_text(AGY_LATE)
    space = g.agent("display-message", "-pt", "%0", "#{session_name}").strip()
    pane = g.agent("new-window", "-d", "-t", space + ":", "-c", str(g.repo), "-n", "agy", "-P", "-F", "#{pane_id}",
                   f"exec python3 {box}/agy.py {box} {log} 10 {mode} {base}/presence/{conv}.lock").strip()
    for name, value in dict(agent="agy", conv=conv, started="1").items(): g.agent("set-option", "-p", "-t", pane, "@mallee_" + name, value)
    w = g.window
    def got(): return [json.loads(l) for l in (box / "got").read_text().splitlines()] if (box / "got").exists() else []
    until(lambda: any(conv in t and row["live"] for t, row in w.threads.items()), lambda: f"its thread in the list: {w.threads}")
    w.thread = next(t for t in w.threads if conv in t)
    g.t.click("Water the agaves")
    g.t.expect("agy asks you")
    told = w.do("open", thread=w.thread, take=True)
    assert told.get("result") is True, told
    if mode == "sub": return agy_sub(g, pane, box, got)
    until(lambda: (w.state.get("asks") or {}).get("request") and w.state["asks"].get("whole"), lambda: f"a command that can be allowed: {w.state.get('asks')}\n{g.agent('capture-pane', '-pt', pane)}")
    time.sleep(3)
    asked, said = w.state["asks"], []
    def browser(): said.append(["browser", w.answer(w.state["asks"], 1) if w.state.get("asks") else "no question there"])
    def terminal():
        g.t.keys("1")
        time.sleep(.4)
        said.append(["terminal", next((k for k in ("taken your answer", "Finish it in its own", "Another input", "still asks", "Choose again", "Sending") if k in g.t.expect("")), "")])
    sides = (browser, terminal) if first == "browser" else (terminal, browser)
    # both at once, then in turns till its box goes, also after agy's own run has ended (4 s)
    began = time.monotonic()
    at_once(*sides, apart=.15)
    until(got, lambda: f"any key at all, told {said}")
    # (the last press well before 10 s: one in the moment that the next box comes could be meant for that)
    while time.monotonic() < began + 7:
        for side in sides:
            if time.monotonic() < began + 8: side()
            time.sleep(.3)
    until((box / "second").exists, "the second box")
    time.sleep(2)
    keys = got()
    ones, twos = [k for k in keys if k[0] == 1], [k for k in keys if k[0] == 2]
    assert len(ones) == 1, f"one key for its first box, not {ones}; told {said}"
    assert not twos, f"the next box took a key meant for the first: {twos}; told {said}"
    until(lambda: (w.state.get("asks") or {}).get("request") not in (None, asked["request"]), lambda: f"the second box in the browser: {w.state.get('asks')}")
    told = w.answer(w.state["asks"], 1)
    alike = "free" if told == {"result": True} else "HELD" if told.get("code") == "answered" else told
    assert alike == "free", f"the next one, 10 s after the first answer, has to go: {alike}"
    # only the press whose key went is told this, and it was the first side's
    maybe = [t for side, t in said if side == "browser" and isinstance(t, dict) and (t == {"result": True} or t.get("error") == "agy still asks this, or asks it again. Look before you answer.")]
    assert len(maybe) == (first == "browser"), f"the key wasn't the {first}'s: {said}"
    until((box / "done").exists, lambda: f"the end, told {told}")
    time.sleep(1)
    assert len(got()) == 2, got()
    print(f"PASS  a late agy ({mode}), the {first} first: one key for each box, {len(said)} presses; the second alike: {alike}; told {[t if isinstance(t, str) else t.get('code') or t.get('error') or 'result' for _, t in said]}")


def agy_sub(g, pane, box, got):
    """An agy that sent a subagent: nothing says whose box it is, so the browser offers no answer, however long it stands and
    whatever is pressed; at most one key from the terminal, and none for the next box."""
    w, told, feet = g.window, [], set()
    until(lambda: w.state.get("asks"), "its box in the browser")
    began, offered = time.monotonic(), []
    started = None
    while time.monotonic() < (started or began) + (8 if started else 14):
        asks = w.state.get("asks") or {}
        if asks.get("request"): offered.append(asks["request"])
        before = got()
        told.append(w.answer(asks, 1))
        time.sleep(.3)
        assert got() == before and "error" in told[-1], f"the browser's press went: {told[-1]}, {got()}"
        g.t.keys("1")
        time.sleep(.5)
        feet.add(g.t.expect("").splitlines()[-1][33:].strip())
        if got() and not started: started = time.monotonic()
    if not got():
        g.agent("send-keys", "-t", pane, "Enter")
        started = time.monotonic()
    until((box / "second").exists, "the second box")
    time.sleep(2)
    keys = got()
    assert [k[0] for k in keys] == [1], f"one key for the first box and none for the next: {keys}; the terminal says {feet}"
    assert not (w.state.get("asks") or {}).get("request") and not offered, f"offered in the browser: {offered or w.state['asks']}"
    g.agent("send-keys", "-t", pane, "Enter")
    until((box / "done").exists, "the end")
    print(f"PASS  a late agy with a subagent that asks for the same: never offered in the browser, {len(told)} presses there refused with",
          sorted({t["error"] for t in told}), "; the terminal said", sorted(feet), "; keys", got())


def agy_late_browser(g): agy_late(g, "browser")
def agy_late_terminal(g): agy_late(g, "terminal")
def agy_late_sub(g): agy_late(g, "browser", "sub")


def plain(g, agent, beside=False):
    """An ordinary question with choices, answered in the browser: it reaches the agent, once."""
    box, pane = beside_us(g, agent, beside)
    w = g.window
    asked = w.state["asks"]
    told = w.answer(asked, 2)
    assert told == {"result": True}, f"{agent}'s ordinary question can't be answered: {told}, for {asked}"
    until((box / "chosen").exists, "its choice")
    time.sleep(1)
    got = (box / "got").read_bytes()
    assert (box / "chosen").read_text() == "2" and got in (b"2", b"2\r", b"\x1b[B\r"), got
    print(f"PASS  {agent}'s ordinary question is answered in the browser, once: {got}")


def plain_claude(g):
    g.say("ask which suite")
    asked, before = g.window.asked(), g.keys()
    time.sleep(3)
    told = g.window.answer(g.window.state["asks"], 2)
    assert told == {"result": True}, f"claude's ordinary question can't be answered: {told}, for {asked}"
    until(lambda: answers(g) == ["Chosen 2"], "its choice")
    assert g.keys() == before + b"2", g.keys()[len(before):]
    print("PASS  claude's ordinary question is answered in the browser, once")


def plain_codex(g): plain(g, "codex")
def plain_codex_beside(g): plain(g, "codex", beside=True)
def plain_agy(g): plain(g, "agy")
def plain_grok(g): plain(g, "grok")
def plain_opencode(g): plain(g, "opencode")


def other_names(root):
    """The test build beside a released mallee, and one told to start in the person's own tmux."""
    global START
    released, other = tui_terminal.BIN, root / "mallee-web"
    shutil.copy2(released, other)
    # (the program is Terminal's default, bound where it was defined)
    defaults = tui_terminal.Terminal.__init__.__kwdefaults__
    for name, binary, start in (("another-name", str(other), ""), ("here", released, "here")):
        START, defaults["binary"] = start, binary
        try:
            (root / name).mkdir()
            g = Both(root / name, binary)
            try:
                g.quiet()
                said = g.window.say("water the beans")
                assert "result" in said, (name, said)
                until(lambda: "water the beans" in g.told(), name)
            finally:
                g.web.close()
        finally:
            START, defaults["binary"] = "", released
    print("PASS  the browser follows the thread of a mallee with another name, and of one without a host of its own")


SCENES = [one_answer, late_answer, both_send, both_queues, closed_while_sending, seen, listed, stop_holds, stop_holds_there, stop_then_enter, stop_then_press, stop_then_press_short, esc_there_terminal, esc_there_browser, esc_there_codex, late_here, late_there, failed_there, own_command, stop_while_typing, stop_twice, deaf, deaf_browser_first, deaf_terminal_first, deaf_two_windows, slow_taker, slow_taker60, thrown, two_helpers, two_helpers_own, same_command, same_command_terminal, same_command_no, tall_edits, tall_edits_no, tall_edits_terminal, ticks, ticks_bar, after_held, held_told, next_other, key_after, inbox_again, inbox_again_back, inbox_words, too_early, early_tab, words_browser, words_terminal_, mute, plan_marked, plan_older, plan_file_written, plan_wordless, plan_replies,
          plain_claude, plain_codex, plain_codex_beside, plain_agy, plain_grok, plain_opencode,
          alike_codex, alike_agy, alike_grok, alike_opencode, agy_late_browser, agy_late_terminal, agy_late_sub, other_names]



def run_scene(scene):
    with tempfile.TemporaryDirectory(prefix="mb-", dir="/tmp", ignore_cleanup_errors=True) as directory:
        root, g = Path(directory).resolve(), None
        try:
            if scene in (other_names, inbox_again, inbox_again_back, inbox_words, too_early, early_tab): return scene(root)
            g = Both(root)
            scene(g)
        except BaseException:
            for sock in [p for p in root.rglob("*") if p.is_socket()]:
                print(sock.name, subprocess.run(["tmux", "-S", str(sock), "capture-pane", "-p"], capture_output=True, text=True).stdout.rstrip())
            if g:
                print("told", g.told(), "keys", g.keys()[-80:], "steered", g.steered())
                for line in g.window.events[-4:]: print(json.dumps(line)[:600])
            raise
        finally:
            try:
                if g: g.web.close()
            finally:
                end_servers(root)


if __name__ == "__main__":
    ends_cleanly()
    unknown = set(sys.argv[2:]) - {s.__name__ for s in SCENES}
    if unknown: sys.exit(f"no such scene: {', '.join(sorted(unknown))}")
    chosen = [s for s in SCENES if s.__name__ in sys.argv[2:]] if sys.argv[2:] else SCENES
    if not run_all(partial(run_scene, s) for s in chosen):
        sys.exit(1)
