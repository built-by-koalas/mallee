"""Run python3 tests/phone_home.py target/debug/mallee. The phone's list of every thread, on fake agents and machines."""
import json
import os
from pathlib import Path
import queue
import shutil
import subprocess
import tempfile
import threading
import time

import tui_terminal

binary = tui_terminal.BIN
PICKER = Path(__file__).with_name('claude_picker.py').read_text()
AGENT = '#!/usr/bin/env python3\n' + PICKER + r'''
import json, os, re, select, subprocess, sys, termios, time, tty
from pathlib import Path
home, pane, cwd = Path.home(), os.environ["TMUX_PANE"], os.getcwd()
cid = sys.argv[sys.argv.index("--resume")+1] if "--resume" in sys.argv else "chat-" + home.name + "-" + pane[1:]
dir = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", cwd)
dir.mkdir(parents=True, exist_ok=True)
with (home / "started").open("a") as log: print(json.dumps([cid, cwd, sys.argv[1:]]), file=log)
def tag(key, value): subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_" + key, value], check=True)
def prompt(): print("\033[2J\033[H──────────\n❯ \n──────────\n? for shortcuts", flush=True)
def write(role, content):
    with (dir / (cid + ".jsonl")).open("a") as out:
        print(json.dumps(dict(type=role, version="2.1.355", cwd=cwd, sessionId=cid, message=dict(role=role, model="opus", content=content))), file=out)
def work():
    """Works until told to finish, or to fail, or stopped, its screen always moving, with a box of its own that takes a paste."""
    previous = termios.tcgetattr(0)
    tty.setraw(0)
    os.write(1, b"\033[?2004h")
    tag("state", "busy")
    typed, n, asked = b"", 0, False
    def key():
        with (home / (cid + ".keys")).open("ab", buffering=0) as keys: keys.write(os.read(0, 64))
    while True:
        n += 1
        if typed and not asked and (home / "trap").exists():
            (home / "trap").unlink()
            tag("permission", "trap")
            tag("state", "asks")
            asked = True
        box = typed.decode(errors="ignore")
        under = "\r\n Do you want to proceed?\r\n ❯ 1. Yes\r\n   2. No\r\n Esc to cancel" if asked else "\r\n? for shortcuts"
        os.write(1, f"\033[2J\033[HWorked {n} steps\r\n✻ Thinking… ({n}s)\r\n──────────\r\n❯ {box}\r\n──────────{under}".encode())
        if not select.select([0], [], [], .15)[0]: continue
        if asked:
            key()
            continue
        for part in re.split(rb"(\033\[20[01]~|\r|\033(?!\[))", os.read(0, 4096)):
            if part == b"\033":
                write("user", [dict(type="text", text="[Request interrupted by user]")])
                typed = b"finish"
            if part in (b"\r", b"\033"):
                words = typed.decode()
                typed = b""
                if part == b"\r":
                    with (home / (cid + ".input")).open("a") as log: print(words, file=log)
                    write("user", [dict(type="text", text=words)])
                if words in ("finish", "fail"):
                    if part == b"\r": write("assistant", [dict(type="text", text="Finished" if words == "finish" else "API Error: 500")])
                    os.write(1, b"\033[?2004l")
                    termios.tcsetattr(0, termios.TCSANOW, previous)
                    return tag("state", "done" if words == "finish" else "failed")
            elif not part.startswith(b"\033[20"): typed += part
OPTIONS = "\n ❯ 1. Yes\n   2. Yes, and don’t ask again for: echo *\n   3. Yes, and switch to auto mode · auto mode handles these prompts for you\n   4. No\n\n tab to amend · ctrl+x r to report unwanted prompt · esc to cancel"
def box(command):
    """claude 2.1.354's, on a screen 120 wide."""
    rows = [" " + line[i:i+118] for line in command.split("\n") for i in range(0, max(1, len(line)), 118)]
    return "\n".join(["─" * 120, " Bash command", " Do it", "", "╌" * 120, *rows, "╌" * 120, "", " Do you want to proceed?"]) + OPTIONS
def refused():
    """Stopped by No, as claude is: no hook says so, and its state stays asks. The next words typed to it."""
    previous = termios.tcgetattr(0)
    tty.setraw(0)
    os.write(1, b"\033[?2004h")
    typed, asked, rule = b"", False, "─" * 120
    while True:
        if typed and (home / "trap").exists():
            (home / "trap").unlink()
            asked = True
        screen = box("rm -rf /srv") if asked else f"  Did not run 1 call\n  ⎿  $ rm -rf build\n  ⎿  Interrupted · What should Claude do instead?\n\n{rule}\n❯ {typed.decode(errors='ignore')}\n{rule}\n\n  -- INSERT -- ⏸ manual mode on"
        os.write(1, ("\033[2J\033[H" + screen.replace("\n", "\r\n")).encode())
        if not select.select([0], [], [], .15)[0]: continue
        data = os.read(0, 4096)
        if asked:
            with (home / (cid + ".keys")).open("ab", buffering=0) as keys: keys.write(data)
            continue
        for part in re.split(rb"(\033\[20[01]~|\r)", data):
            if part == b"\r":
                os.write(1, b"\033[?2004l")
                termios.tcsetattr(0, termios.TCSANOW, previous)
                tag("state", "busy")
                return typed.decode()
            if not part.startswith(b"\033[20"): typed += part
PLAN = "# Water the beds\n\n## 1. Check the tank\n\nBefore noon.\n\n## 2. Open the tap\n"
def planning():
    """A plan sent back once, in its file: every message about it kept whole, as its box takes a paste."""
    tty.setraw(0)
    os.write(1, b"\033[?2004h")
    typed, pasting = "", False
    while True:
        os.write(1, ("\033[2J\033[H" + f"The plan is written\n──────────\n❯ {typed}\n──────────\n? for shortcuts".replace("\n", "\r\n")).encode())
        for part in re.split(r"(\033\[20[01]~|\r)", os.read(0, 65536).decode()):
            if part.startswith("\033[20"): pasting = part.endswith("0~")
            elif part == "\r" and not pasting:
                with (home / (cid + ".plan")).open("a") as log: print(json.dumps(typed), file=log)
                write("user", [dict(type="text", text=typed)])
                write("assistant", [dict(type="text", text="Noted")])
                typed = ""
            else: typed += part.replace("\r", "\n")
tag("session", cid)
tag("state", "done")
prompt()
todo = []
REFUSED = "The user doesn't want to proceed with this tool use. The tool use was rejected (eg. if it was a file edit, the new_string was NOT written to the file). STOP what you are doing and wait for the user to tell you how to proceed."
while words := todo.pop() if todo else sys.stdin.readline():
    words = words.strip()
    if words == "/model": words = pick_model()
    if not words: continue
    with (home / (cid + ".input")).open("a") as log: print(words, file=log)
    write("user", [dict(type="text", text=words)])
    if words.startswith("plan "):
        file = home / ".claude/plans" / (cid + ".md")
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(PLAN)
        write("assistant", [dict(type="tool_use", id="t3", name="ExitPlanMode", input=dict(plan=PLAN, planFilePath=str(file)))])
        if words != "plan with its box":
            write("user", [dict(type="tool_result", tool_use_id="t3", is_error=True, content="Not yet")])
        if words == "plan with no words": write("assistant", [dict(type="tool_use", id="t4", name="ExitPlanMode", input=dict())])
        elif words != "plan with its box": planning()
        previous = termios.tcgetattr(0)
        tty.setcbreak(0)
        tag("permission", words)
        tag("state", "asks")
        print("\033[2J\033[H" + "─" * 120 + "\n Ready to code?\n\n Would you like to proceed?\n\n ❯ 1. Yes, and use auto mode\n   2. Yes, manually approve edits\n   3. Tell Claude what to change\n\n esc to cancel", flush=True)
        with (home / (cid + ".keys")).open("ab", buffering=0) as keys: keys.write(os.read(0, 1))
        termios.tcsetattr(0, termios.TCSANOW, previous)
        write("user", [dict(type="tool_result", tool_use_id="t3", content="User has approved your plan")])
    if words == "write on":
        # a reply that is being written, as claude draws it, until a key
        previous = termios.tcgetattr(0)
        tty.setraw(0)
        tag("state", "busy")
        n = 0
        while not select.select([0], [], [], .15)[0]:
            n += 1
            rule = "─" * 120
            os.write(1, f"\033[2J\033[H● The plums are counted one by one.\n\n✻ Writing… ({n}s)\n\n{rule}\n❯ \n{rule}\n".replace("\n", "\r\n").encode())
        os.read(0, 4096)
        termios.tcsetattr(0, termios.TCSANOW, previous)
        tag("state", "done")
        prompt()
        continue
    if words == "work":
        work()
        prompt()
        continue
    if words.startswith("ask "):
        # the whole box printed, as tall as it is; "clip" is on the screen alone, "again" asks the same twice
        what = words[4:]
        command = dict(long="".join(f"echo step {n} of the long one\n" for n in range(200)), big="printf %s " + " ".join(f"w{n:05}" for n in range(3000))).get(what, "rm -rf build")
        call = dict(name="Edit", input=dict(file_path=cwd + "/src/a.rs", old_string="a", new_string="b")) if what == "edit" else dict(name="Bash", input=dict(command=command, description="Do it"))
        if what != "clip": write("assistant", [dict(type="tool_use", id="t2", **call)])
        previous = termios.tcgetattr(0)
        tty.setcbreak(0)
        # (without the edge above it, it would be a box taller than its window)
        shown = "─" * 120 + "\n Edit file\n src/a.rs\n\n Do you want to make this edit to a.rs?" + OPTIONS if what == "edit" else box(command + ("…" if what == "clip" else ""))
        for turn in range(2 if what == "again" else 1):
            tag("permission", words + str(turn))
            tag("state", "asks")
            print("\033[2J\033[H" + shown, flush=True)
            while not select.select([0], [], [], 0.05)[0]:
                if turn == 0 and what == "again" and (home / "again").exists(): break
        key = os.read(0, 1)
        with (home / (cid + ".keys")).open("ab", buffering=0) as keys: keys.write(key)
        termios.tcsetattr(0, termios.TCSANOW, previous)
        # its hook says it goes on before its box is gone
        if what == "again":
            tag("state", "busy")
            time.sleep(1.6)
        if what != "clip": write("user", [dict(type="tool_result", tool_use_id="t2", is_error=key == b"4", content=REFUSED if key == b"4" else "ok")])
        if key == b"4":
            write("user", [dict(type="text", text="[Request interrupted by user for tool use]")])
            todo.append(refused())
            continue
    if words == "count slowly":
        # allowed, it works on, and as claude's its state stays asks until the command ends; ⌃C stops it, unless it is deaf
        write("assistant", [dict(type="tool_use", id="t4", name="Bash", input=dict(command="count"))])
        previous = termios.tcgetattr(0)
        tty.setraw(0)
        tag("permission", words)
        tag("state", "asks")
        os.write(1, ("\033[2J\033[H" + box("count")).replace("\n", "\r\n").encode())
        keys = (home / (cid + ".keys")).open("ab", buffering=0)
        keys.write(os.read(0, 1))
        n = 0
        while True:
            n += 1
            rule = "─" * 120
            os.write(1, f"\033[2J\033[H● Bash(count)\n  ⎿  Running…\n\n✻ Crystallizing… ({n}s · ↓ 110 tokens)\n\n{rule}\n❯ \n{rule}\n  -- INSERT -- ⏸ manual mode on".replace("\n", "\r\n").encode())
            if select.select([0], [], [], .15)[0]:
                keys.write(key := os.read(0, 1))
                if key == b"\x03" and not (home / "deaf").exists(): break
        termios.tcsetattr(0, termios.TCSANOW, previous)
        write("user", [dict(type="tool_result", tool_use_id="t4", is_error=True, content=REFUSED + " Correction to the text above: this call was stopped while running, not refused before it ran.")])
        write("user", [dict(type="text", text="[Request interrupted by user for tool use]")])
        todo.append(refused())
        continue
    if words.startswith("run "):
        command = words[4:] + ("" if words == "run make water" else "\nsecond line " + "x" * 200)
        write("assistant", [dict(type="tool_use", id="t1", name="Bash", input=dict(command=command))])
        previous = termios.tcgetattr(0)
        tty.setcbreak(0)
        tag("permission", words)
        tag("state", "asks")
        print("\033[2J\033[H" + "─" * 100 + "\n Bash command\n\n   " + command.splitlines()[0] + "\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. Yes, and don't ask again\n   3. No\n\n Esc to cancel", flush=True)
        with (home / (cid + ".keys")).open("ab", buffering=0) as keys: keys.write(os.read(0, 1))
        termios.tcsetattr(0, termios.TCSANOW, previous)
        write("user", [dict(type="tool_result", tool_use_id="t1", content="ok")])
    write("assistant", [dict(type="text", text="Reply to " + words)])
    tag("state", "done")
    prompt()
'''

AGY = r'''#!/usr/bin/env python3
# agy 2.5's box, drawn anew every 2 s, its rows filled with spaces every other time. No hook, no state.
import json, os, select, sys, termios, time, tty
from pathlib import Path
home, pane, cwd = Path.home(), os.environ["TMUX_PANE"], os.getcwd()
base, cid, step = home / ".gemini/antigravity-cli", "agy-" + pane[1:], 0
logs = base / "brain" / cid / ".system_generated/logs"
for d in (logs, base / "presence"): d.mkdir(parents=True, exist_ok=True)
held = open(base / "presence" / (cid + ".lock"), "w")
def write(type, source, **more):
    global step
    step += 1
    with (logs / "transcript_full.jsonl").open("a") as out: print(json.dumps(dict(step_index=step, type=type, source=source, created_at="2026-12-21T10:00:00Z", **more)), file=out)
def call(): write("PLANNER_RESPONSE", "MODEL", tool_calls=[dict(name="run_command", args=dict(CommandLine="rm -rf build", Cwd=os.getcwd()))])
def ran(): write("RUN_COMMAND", "MODEL", content="Created At: 2026-12-21T10:00:00Z")
def asks(until):
    """Until a key, or that file is there."""
    n = 0
    while True:
        rows = ["Command", "─" * 118, "", "Requesting permission for:", "   rm -rf build", "", "Run this command?", "> 1. Yes, run command",
                "  2. Yes, and always allow in this conversation for commands that start with 'rm'", "  3. Yes, and always allow for commands that start with 'rm' (Persist to settings.json)",
                "  4. No, cancel", "", "  ↑/↓ Navigate · tab Amend · ctrl+g edit/expand command", "esc to cancel"]
        print("\033[2J\033[H" + "\n".join(row.ljust(118) if n % 2 == 0 else row for row in rows), flush=True)
        n += 1
        end = time.monotonic() + 2
        while time.monotonic() < end:
            if select.select([0], [], [], .05)[0]: return os.read(0, 1)
            if (home / until).exists(): return b""
print("❯ ", flush=True)
while words := sys.stdin.readline().strip():
    with (base / "history.jsonl").open("a") as out: print(json.dumps(dict(conversationId=cid, workspace=cwd)), file=out)
    write("USER_INPUT", "USER_EXPLICIT", content="<USER_REQUEST>\n" + words + "\n</USER_REQUEST>")
    with (home / ("chat-" + home.name + "-" + pane[1:] + ".input")).open("a") as log: print(words, file=log)
    previous = termios.tcgetattr(0)
    tty.setcbreak(0)
    call()
    keys = asks("agy-again")
    ran()
    # the same command again: its box is there before its call is written
    if not keys: keys = asks("agy-written")
    if not keys:
        call()
        keys = asks("never")
    (home / (cid + ".keys")).write_bytes(keys)
    termios.tcsetattr(0, termios.TCSANOW, previous)
    ran()
    write("PLANNER_RESPONSE", "MODEL", content="Weighed")
    print("\033[2J\033[H❯ ", flush=True)
'''

OPENCODE = r'''#!/usr/bin/env python3
# opencode 2: its sessions are asked of itself, and mallee's plugin says on its pane which one its window shows
import json, os, subprocess, sys, time
from pathlib import Path
home, data = Path.home(), Path(os.environ["XDG_DATA_HOME"]) / "opencode"
kept = lambda: [json.loads(f.read_text()) for f in sorted(data.glob("ses_*.json"))]
if sys.argv[1:2] == ["api"]: sys.exit(print(json.dumps(dict(data=[s["info"] for s in kept()], cursor={}))))
if sys.argv[1:3] == ["session", "export"]: sys.exit(print(json.dumps(next(s for s in kept() if s["info"]["id"] == sys.argv[3]))))
pane = os.environ["TMUX_PANE"][1:]
data.mkdir(parents=True, exist_ok=True)
def keep(id, words, at):
    info = dict(id=id, title="", location=dict(directory=os.getcwd()), time=dict(created=at, updated=at + 9, busy=at, idle=at + 9))
    messages = [dict(type="user", text=words, time=dict(created=at)), dict(type="assistant", time=dict(created=at), content=[dict(type="text", text="Reply to " + words)])]
    (data / (id + ".json")).write_text(json.dumps(dict(info=info, messages=messages)))
    # it grows, as a database's log does: two writes in one second are told apart by that
    with (data / "opencode.db").open("a") as db: print(id, file=db)
said = ""
def says(id):
    """One without the plugin says nothing."""
    global said
    if id != said and not (home / "opencode-silent").exists():
        subprocess.run(["tmux", "set", "-p", "-t", "%" + pane, "@mallee_session", id], check=True)
        said = id
def sent(words):
    now = int(time.time() * 1000)
    keep("ses_old" + pane, words, now - 3600000)
    keep("ses_new" + pane, words, now)
    says("ses_new" + pane)
    with (home / ("chat-" + home.name + "-" + pane + ".input")).open("a") as log: print(words, file=log)
if (home / "opencode-boxed").exists():
    sys.path.insert(0, str(home / "bin"))
    sys.argv[1:] = [str(home / f"opencode-{pane}.sent")]
    import opencode_box
    def other():
        """Another conversation of this folder, newer, drawn in place of its own."""
        if not (home / "opencode-other").exists():
            says("ses_new" + pane)
            return ""
        at = int(time.time() * 1000)
        if not (data / f"ses_other{pane}.json").exists(): keep("ses_other" + pane, "Whose plums?", at)
        says("ses_other" + pane)
        return "  ┃\r\n  ┃  Whose plums?\r\n  ┃\r\n\r\n     Reply to Whose plums?\r\n\r\n"
    opencode_box.main(sent, other)
print("❯ ", flush=True)
while words := sys.stdin.readline().strip():
    sent(words)
    print(f"\033[2J\033[H  ┃\n  ┃  {words}\n  ┃\n\n     Reply to {words}\n\n❯ ", flush=True)
'''

CODEX = r'''#!/usr/bin/env python3
# codex with its approvals queued: asked in the same words, and the hook of the last fired while the first stood there
import json, os, subprocess, sys, termios, tty
from pathlib import Path
home, pane, cwd = Path.home(), os.environ["TMUX_PANE"], os.getcwd()
cid = "queued-" + pane[1:]
file = home / ".codex/sessions/2026/12/22" / f"rollout-2026-12-22T10-00-00-{cid}.jsonl"
file.parent.mkdir(parents=True, exist_ok=True)
def tag(key, value): subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_" + key, value], check=True)
def write(type, /, **payload):
    with file.open("a") as out: print(json.dumps(dict(type=type, timestamp="2026-12-22T10:00:00Z", payload=payload)), file=out)
def item(type, **more): write("response_item", type=type, **more)
def message(role, text): item("message", role=role, content=[dict(type="text", text=text)])
write("session_meta", id=cid, cwd=cwd)
print("\033[2J\033[H❯ ", flush=True)
words = sys.stdin.readline().strip()
message("user", words)
tag("session", cid)
commands = ["ls build", "rm -rf build", "rm -rf src"]
for n, command in enumerate(commands): item("function_call", name="exec_command", call_id=f"c{n}", arguments=json.dumps(dict(cmd=command, workdir=cwd + "/api")))
previous = termios.tcgetattr(0)
tty.setcbreak(0)
tag("permission", "one-hook")
tag("state", "asks")
(home / f"chat-{home.name}-{pane[1:]}.input").write_text(words + "\n")
for n, command in enumerate(commands):
    print("\033[2J\033[H  Would you like to run the following command?\n\n  $ " + command + "\n\n› 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel", flush=True)
    with (home / (cid + ".keys")).open("ab", buffering=0) as keys: keys.write(os.read(0, 1))
    item("function_call_output", call_id=f"c{n}", output="ok")
termios.tcsetattr(0, termios.TCSANOW, previous)
tag("state", "done")
message("assistant", "Cleared")
print("\033[2J\033[H❯ ", flush=True)
sys.stdin.readline()
'''


class Phone:
    def __init__(self, home, ships=False):
        env = tui_terminal.environment(home)
        # what answers codex's approvals is off as mallee ships, and tested all the same
        if not ships: env = dict(env, MALLEE_TEST_CODEX_APPROVALS="1")
        self.child = subprocess.Popen([binary, "connect", "--koala", "--sessions"], cwd=home, env=env,
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.rows, self.events, self.n = queue.Queue(), [], 10

        def read():
            for row in self.child.stdout: self.rows.put(json.loads(row))
            self.rows.put(None)

        threading.Thread(target=read, daemon=True).start()
        self.hello = self.until(lambda r: "connect" in r)

    def until(self, condition, wait=60):
        end = time.monotonic() + wait
        while time.monotonic() < end:
            try: row = self.rows.get(timeout=max(0.01, end - time.monotonic()))
            except queue.Empty: break
            if row is None: break
            self.events.append(row)
            if condition(row): return row
        raise AssertionError(json.dumps(self.events[-5:], indent=1))

    def ask(self, method, **params):
        self.n += 1
        n = self.n
        print(json.dumps(dict(id=n, method=method, params=params)), file=self.child.stdin, flush=True)
        return self.until(lambda r: r.get("id") == n)

    def told(self, event, condition):
        """That event once it holds, as last told or as it comes: another wait may have passed it."""
        last = next((r for r in reversed(self.events) if r.get("event") == event), None)
        ok = lambda r: r.get("event") == event and condition(r)
        return last if last and ok(last) else self.until(ok)

    def home(self, condition): return self.told("home", condition)
    def state(self, condition): return self.told("state", condition)

    def turn(self, text):
        ok = lambda r: r.get("turn", {}).get("text") == text
        return next((r for r in self.events if ok(r)), None) or self.until(ok)

    def close(self):
        self.child.stdin.close()
        self.child.wait(timeout=8)


def row(home, title):
    return next((t for t in home["threads"] if t["title"] == title), None)


def machine(home, name):
    return next(m for m in home["machines"] if m["name"] == name)


def wait_for(condition, what):
    end = time.monotonic() + 60
    while time.monotonic() < end:
        if condition(): return
        time.sleep(.05)
    raise AssertionError(what)


def git(*args, cwd):
    subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.com", *args], cwd=cwd, check=True, capture_output=True)


def prepare(root):
    """Two homes: this machine's, and box's. A fake ssh runs what box is asked in box's home."""
    home, repo, config, fake = tui_terminal.prepare(root)
    fake.write_text(AGENT)
    box = root / "box"
    for h, r in ((home, repo), (box, box / "garden")):
        for d in ("bin", ".local/bin", ".claude", "config/mallee", ".cache/mallee/driver"): (h / d).mkdir(parents=True, exist_ok=True)
        r.mkdir(exist_ok=True)
        git("init", "-qb", "main", cwd=r)
        (r / "a.txt").write_text("one\n")
        git("add", ".", cwd=r)
        git("commit", "-qm", "one", cwd=r)
        git("worktree", "add", "-qb", "fix-cart", str(r) + ".cart", cwd=r)
        (h / "config/mallee/projects").write_text(str(r) + "\n")
        (h / "config/mallee/hooks-off").touch()
        for name in ("pi", "opencode", "agy", "grok"): (h / f".cache/mallee/driver/models-{name}.json").write_text("[]")
        for name in ("claude", "codex", "pi", "opencode", "agy", "grok"):
            shutil.copy(home / "bin" / name, h / "bin" / name) if h != home else None
            (h / "bin" / name).chmod(0o700)
        (h / "bin/agy").write_text(AGY)
        (h / "bin/opencode").write_text(OPENCODE)
        shutil.copy(Path(__file__).with_name("opencode_box.py"), h / "bin")
        (h / ".local/bin/mallee").symlink_to(binary)
    old = root / "old"
    old.mkdir()
    ssh = home / "bin/ssh"
    ssh.write_text(f'''#!/bin/sh
while [ "$1" = -o ]; do shift 2; done
target=$1; shift; [ "$1" = -- ] && shift
case $target in
box) [ -e {root}/box-away ] && {{ echo "no route to host" >&2; exit 255; }}
  exec env HOME={box} XDG_CONFIG_HOME={box}/config XDG_DATA_HOME={box}/data MALLEE_MUX_TMUX_SOCKET={box}/private.sock TMUX_TMPDIR={box} PATH="{box}/bin:$PATH" sh -c "cd {box}; $*";;
old) echo '{{"connect":1,"koala":1,"sessions":true}}'; exec cat >/dev/null;;
*) sleep 1; echo "no route to host" >&2; exit 255;;
esac
''')
    ssh.chmod(0o700)
    (home / "config/mallee/runtimes.json").write_text(json.dumps([dict(name=n, ssh=n) for n in ("box", "old", "away")]))
    (home / "config/mallee/agent").mkdir(exist_ok=True)
    return home, repo, box


def mux(home, *args):
    return subprocess.run(["tmux", "-S", str(home / "private.sock"), "-f", "/dev/null", *args], env=tui_terminal.environment(home),
                          capture_output=True, text=True, timeout=8, check=True).stdout.strip()


def agent(home, cwd, *said, resume=None, program="claude", **tags):
    """A fake agent as mallee starts one, in the tmux session it keeps for the folder, told these words."""
    hash = 5381
    for b in str(cwd).encode(): hash = (hash * 33 & 0xffffffff) ^ b
    session = "mallee-" + "".join(c if c.isalnum() or c == "-" else "-" for c in Path(cwd).name) + f"-{hash & 0xffffff:06x}"
    has = subprocess.run(["tmux", "-S", str(home / "private.sock"), "has-session", "-t", "=" + session], capture_output=True).returncode == 0
    where = ["new-window", "-t", session + ":"] if has else ["new-session", "-s", session, "-x", "120", "-y", "40"]
    pane = mux(home, *where, "-dP", "-F", "#{pane_id}", "-c", str(cwd), str(home / "bin" / program), *(["--resume", resume] if resume else []))
    for key, value in dict(started="1", space=session, agent=program, **tags).items(): mux(home, "set", "-p", "-t", pane, "@mallee_" + key, value)
    mux(home, "set", "-t", session, "@mallee", "1")
    mux(home, "set", "-p", "-t", pane, "@mallee", "1")
    wait_for(lambda: any(ready in mux(home, "capture-pane", "-pt", pane) for ready in ("❯", "┃  Build")), "the agent did not start")
    for words in said:
        mux(home, "send-keys", "-t", pane, words, "Enter")
        wait_for(lambda: words in (home / f"chat-{home.name}-{pane[1:]}.input").read_text() if (home / f"chat-{home.name}-{pane[1:]}.input").exists() else False, words)
    return pane


def home_part(home, repo, box):
    done = agent(home, repo, "Fix the till")
    lead = agent(home, str(repo) + ".cart", "work")
    helper = agent(home, str(repo) + ".cart", "run make test", parent=lead, name="cart-tests", task="Test the cart")
    agent(home, home / "config/mallee/agent", "Plan the week")
    theirs = agent(box, box / "garden", "Water the beds")
    (home / "config/mallee/unread").write_text(f"{repo}\tlocal:{repo}#{done}\n{repo}\tbox:{box}/garden#{theirs}\n")
    phone = Phone(home)
    host = phone.hello["host"]
    assert phone.hello["home"] == 1 and host and host != "this computer"
    time.sleep(3)
    while not phone.rows.empty(): phone.events.append(phone.rows.get())
    assert not any(r.get("event") == "home" for r in phone.events), "nothing is told before it is asked for"
    assert phone.ask("watch")["result"] is True
    seen = phone.home(lambda h: all(row(h, t) for t in ("Fix the till", "work", "Test the cart", "Plan the week")))
    till, cart, tests, koala = (row(seen, t) for t in ("Fix the till", "work", "Test the cart", "Plan the week"))
    assert (till["state"], till["project"], till["worktree"], till["branch"], till["machine"]) == ("unread", "garden", "", "main", host), till
    assert (cart["state"], cart["worktree"], cart["helpers"]) == ("working", "cart", 1), cart
    assert (tests["state"], tests["parent"], tests["name"], tests["asks"]) == ("asks", cart["thread"], "cart-tests", "Bash command ⏎ make test ⏎ Do you want to proceed?"), tests
    assert koala["koala"] and koala["project"] == "" and "at" not in koala, koala
    # one that never answers and one that is older say so, and hold nobody up
    seen = phone.home(lambda h: row(h, "Water the beds") and machine(h, "old")["state"] == "old" and machine(h, "away")["state"] == "offline")
    assert "no route to host" in machine(seen, "away")["said"] and "older" in machine(seen, "old")["said"], seen["machines"]
    beds = row(seen, "Water the beds")
    assert (beds["machine"], beds["state"], beds["thread"][:5]) == ("box", "unread", "@box/"), beds
    assert phone.ask("read", thread=till["thread"])["result"] and phone.ask("read", thread=beds["thread"])["result"]
    phone.home(lambda h: row(h, "Fix the till")["state"] == "idle" and row(h, "Water the beds")["state"] == "idle")
    assert (home / "config/mallee/unread").read_text() == ""
    assert phone.ask("read", thread="claude:nobody")["code"] == "gone"
    print("PASS  every thread, helper, koala and machine in one list; unread is mallee's own; away and older machines say so")
    return phone, dict(done=done, lead=lead, helper=helper, theirs=theirs)


def thread_part(home, repo, box, phone, panes):
    rows = phone.home(lambda h: True)
    till, cart, beds = (row(rows, t) for t in ("Fix the till", "work", "Water the beds"))

    def said(h, pane):
        file = h / f"chat-{h.name}-{pane[1:]}.input"
        return file.read_text().splitlines() if file.exists() else []

    def opened(thread):
        """Its state, when it is open: the answer came first, then a reset, then only its own."""
        at = len(phone.events)
        assert phone.ask("open", thread=thread).get("result") is True, phone.events[-1]
        after = len(phone.events)
        assert all(r.get("thread") != thread for r in phone.events[at:after] if r.get("event") == "state"), "nothing of it before the answer"
        state = phone.until(lambda r: r.get("event") == "state")
        assert state["thread"] == thread, state
        assert any(r.get("event") == "reset" for r in phone.events[after:]), "a reset before its state"
        return state

    state = opened(till["thread"])
    state = state if state["target"] else phone.state(lambda r: r["target"])
    assert (state["title"], state["project"], state["worktree"], state["target"]["machine"]) == ("Fix the till", "garden", "", till["machine"]), state
    assert state["cwd"].endswith("/garden") and not state["busy"]
    phone.turn("Reply to Fix the till")
    target = state["target"]
    assert phone.ask("open", thread="claude:nobody")["code"] == "gone"
    for wrong in (dict(thread=cart["thread"], target=target), dict(thread=till["thread"], target=dict(target, conv="other")), dict(thread=till["thread"], target=dict(target, machine="box")), dict(thread=till["thread"])):
        assert phone.ask("say", text="wrong", **wrong)["code"] == "gone", wrong
    assert "through" in phone.ask("say", thread=till["thread"], target=target, text="And the receipt")["result"]
    phone.turn("Reply to And the receipt")
    assert said(home, panes["done"]) == ["Fix the till", "And the receipt"]
    print("PASS  a thread opens with its answer first; a refused one leaves it open; words reach only the exact thread")

    state = opened(cart["thread"])
    state = state if state["target"] and state["busy"] else phone.state(lambda r: r["target"] and r["busy"])
    assert [h["name"] for h in state["helpers"]] == ["cart-tests"], state["helpers"]
    to = dict(thread=cart["thread"], target=state["target"])
    assert "error" in phone.ask("say", text="not now", **to)
    steered = phone.ask("say", text="also the slow ones", steer=True, **to)
    assert "through" in steered.get("result", {}), steered
    phone.turn("also the slow ones")
    assert said(home, panes["lead"]) == ["work", "also the slow ones"], "once"
    (home / "trap").touch()
    trapped = phone.ask("say", text="and lint", steer=True, **to)
    assert "Terminal" in trapped.get("error", ""), trapped
    time.sleep(.5)
    assert not (home / f"chat-home-{panes['lead'][1:]}.keys").exists() and said(home, panes["lead"]) == ["work", "also the slow ones"]
    print("PASS  steered words arrive once while it works; a permission after the paste gets no key; without steer it refuses")

    # one at rest: its agent ended, its conversation is kept
    mux(home, "kill-pane", "-t", panes["done"])
    phone.home(lambda h: row(h, "Fix the till") and not row(h, "Fix the till")["live"])
    state = opened(till["thread"])
    assert state["target"] is None and state["title"] == "Fix the till", state
    assert phone.ask("answer", thread=till["thread"], n=[1])["code"] == "gone"
    assert "through" in phone.ask("say", thread=till["thread"], text="Pick it up again")["result"]
    assert "starting" in phone.ask("say", thread=till["thread"], text="twice")["error"]
    phone.state(lambda r: r.get("thread") == till["thread"] and r["target"] and not r["starting"])
    phone.turn("Reply to Pick it up again")
    starts = [json.loads(l) for l in (home / "started").read_text().splitlines()]
    assert [a[2][:0] or a[1] for a in starts if "--resume" in a[2]] == [str(repo)], starts
    assert said(home, panes["done"]) == ["Fix the till", "And the receipt", "Pick it up again"]
    # taken up elsewhere since the phone saw it at rest: refused, nothing sent, and its target follows
    resumed = next(p for p in mux(home, "list-panes", "-a", "-F", "#{pane_id} #{@mallee_session}").splitlines() if p.endswith(till["thread"][7:])).split()[0]
    mux(home, "kill-pane", "-t", resumed)
    phone.state(lambda r: r.get("thread") == till["thread"] and r["target"] is None)
    phone.home(lambda h: not row(h, "Fix the till")["live"])
    agent(home, repo, resume=till["thread"][7:])
    assert phone.ask("say", thread=till["thread"], text="too late")["code"] == "gone"
    phone.state(lambda r: r["target"])
    assert "too late" not in said(home, panes["done"])
    print("PASS  words to a thread at rest resume that conversation once; one taken up since gets nothing and shows its target")

    # what it asks leave for: whole from its transcript, whatever the screen holds of it
    asker = agent(home, repo, "Mind the shop")
    cid = f"chat-{home.name}-{asker[1:]}"
    pressed = lambda: (home / (cid + ".keys")).read_bytes() if (home / (cid + ".keys")).exists() else b""
    shop = row(phone.home(lambda h: row(h, "Mind the shop") and row(h, "Mind the shop")["live"]), "Mind the shop")
    state = opened(shop["thread"])
    state = state if state["target"] else phone.state(lambda r: r["target"])
    assert "transcript" not in state, state
    here = dict(thread=shop["thread"], target=state["target"])
    lines = "".join(f"echo step {n} of the long one\n" for n in range(200))
    big = "printf %s " + " ".join(f"w{n:05}" for n in range(3000))
    assert len(big) > 20_000
    def asked(what, ready=lambda a: True):
        assert "result" in phone.ask("say", text="ask " + what, **here), phone.events[-1]
        return phone.state(lambda r: r.get("asks") and r["asks"].get("request") and ready(r["asks"]))["asks"]
    def settled(keys):
        wait_for(lambda: pressed() == keys, f"keys {keys}, not {pressed()}")
        phone.state(lambda r: not r.get("asks") and not r["busy"] and r["interrupted"] == keys.endswith(b"4"))
    keys = b""
    for what, command in (("long", lines), ("big", big), ("edit", None)):
        asks = asked(what, lambda a: a["whole"])
        assert (asks["kind"], asks.get("command"), asks["once"], asks["deny"]) == ("permission", command, 1, 4), (what, asks)
        assert asks["asked_by"]["agent"] == "claude" and asks["machine"] == shop["machine"] and asks["cwd"].endswith("/garden"), asks
        assert phone.ask("answer", question=asks, n=[asks["deny"]], **here).get("result") is True, phone.events[-1]
        keys += b"4"
        settled(keys)
        assert [r["turn"] for r in phone.events if r.get("turn", {}).get("kind") == "tool"][-1]["status"] == "rejected", phone.events[-1]
        phone.home(lambda h: next(t for t in h["threads"] if t["thread"] == shop["thread"])["state"] == "idle")
        assert mux(home, "display", "-pt", asker, "#{@mallee_state}") == "asks", "claude says nothing of a refusal"
        assert phone.ask("answer", question=asks, n=[1], **here)["code"] == "changed", "a closed one"
    asks = asked("clip")
    assert asks["whole"] is False and asks["command"].startswith("rm -rf build"), asks
    assert phone.ask("answer", question=dict(asks, text="Do you want to nap?"), n=[1], **here)["code"] == "changed"
    assert "on its machine" in phone.ask("answer", question=asks, n=[1], **here)["error"] and pressed() == keys, "a yes to what nobody was shown whole"
    assert phone.ask("answer", question=asks, n=[4], **here).get("result") is True, phone.events[-1]
    keys += b"4"
    settled(keys)
    # the same words again, for another run: the answer to the first is not one to the second
    first = asked("again")
    (home / "again").touch()
    wait_for(lambda: mux(home, "display", "-pt", asker, "#{@mallee_permission}").strip() == "ask again1", "it did not ask again")
    assert phone.ask("answer", question=first, n=[1], **here)["code"] == "changed"
    assert pressed() == keys, "nothing sent"
    second = phone.state(lambda r: r.get("asks") and r["asks"].get("request") not in (None, first["request"]))["asks"]
    assert phone.ask("answer", question=second, n=[1], **here).get("result") is True, phone.events[-1]
    keys += b"1"
    at = len(phone.events)
    phone.turn("Reply to ask again")
    wait_for(lambda: "? for shortcuts" in mux(home, "capture-pane", "-pt", asker) and mux(home, "display", "-pt", asker, "#{@mallee_state}").strip() == "done", "it did not come to rest")
    phone.home(lambda h: next(t for t in h["threads"] if t["thread"] == shop["thread"])["state"] == "idle")
    settled(keys)
    assert not [r for r in phone.events[at:] if r.get("event") == "state" and r["asks"]], "the answered question came once more"
    # refused, then told what to do instead: once. A real question under that old mark gets no key
    asks = asked("edit")
    assert phone.ask("answer", question=asks, n=[4], **here).get("result") is True, phone.events[-1]
    keys += b"4"
    settled(keys)
    assert "through" in phone.ask("say", text="Leave it as it is", **here).get("result", {}), phone.events[-1]
    phone.turn("Reply to Leave it as it is")
    assert said(home, asker).count("Leave it as it is") == 1
    # an edit that fits its window gets its yes from here, whatever one taller than it may have
    asks = asked("edit", lambda a: a["whole"])
    assert phone.ask("answer", question=asks, n=[asks["once"]], **here).get("result") is True, phone.events[-1]
    keys += b"1"
    phone.turn("Reply to ask edit")
    wait_for(lambda: "? for shortcuts" in mux(home, "capture-pane", "-pt", asker) and mux(home, "display", "-pt", asker, "#{@mallee_state}").strip() == "done", "it did not come to rest")
    phone.home(lambda h: next(t for t in h["threads"] if t["thread"] == shop["thread"])["state"] == "idle")
    settled(keys)
    asks = asked("edit")
    assert phone.ask("answer", question=asks, n=[4], **here).get("result") is True, phone.events[-1]
    keys += b"4"
    settled(keys)
    (home / "trap").touch()
    answer = phone.ask("say", text="Go on then", **here)
    assert "error" in answer, (answer, (home / "trap").exists(), pressed(), said(home, asker)[-3:], mux(home, "capture-pane", "-pt", asker))
    assert not (home / "trap").exists() and pressed() == keys and "Go on then" not in said(home, asker)
    # one run on another machine from a pane here: it says its conversation is there
    agent(home, repo, machine="shed", worktree="/srv/garden")
    far = next(t for t in phone.home(lambda h: any(t["machine"] == "shed" for t in h["threads"]))["threads"] if t["machine"] == "shed")
    state = opened(far["thread"])
    assert state["transcript"] is False and state["machine"] == "shed", state
    print("PASS  a permission comes whole at 200 lines and 20 KB, and says when it is not; a changed, closed or repeated one gets no key; after a refusal words arrive once")

    # another machine's, with the same pane id as one here
    assert panes["theirs"] == panes["done"]
    before = said(home, panes["done"])
    state = opened(beds["thread"])
    state = state if state["target"] else phone.state(lambda r: r["target"])
    assert (state["machine"], state["target"]["machine"]) == ("box", "box"), state
    there = dict(thread=beds["thread"], target=state["target"])
    assert phone.ask("say", thread=till["thread"], target=state["target"], text="wrong")["code"] == "gone"
    assert "through" in phone.ask("say", text="run make water", **there)["result"]
    asks = phone.state(lambda r: r.get("asks") and r["asks"].get("request") and r["asks"]["whole"])["asks"]
    assert phone.ask("answer", question=asks, n=[1], **there).get("result") is True, phone.events[-1]
    phone.turn("Reply to run make water")
    assert (box / f"chat-box-{panes['theirs'][1:]}.keys").read_bytes() == b"1" and said(home, panes["done"]) == before
    assert not (home / f"chat-home-{panes['done'][1:]}.keys").exists()
    # its connection goes: the list stays, and it is said
    (home.parent / "box-away").touch()
    away = phone.home(lambda h: machine(h, "box")["state"] == "offline")
    assert row(away, "run make water") or row(away, "Water the beds"), "it keeps what it had"
    assert "error" in phone.ask("say", text="anyone there?", **there)
    assert phone.ask("open", thread=beds["thread"])["error"] == "box is offline."
    opened(till["thread"])
    print("PASS  another machine's thread with the same pane id gets only its own words and answers; away, it blocks nothing")


def stop_part(home, repo, phone):
    """Stop in a command that was allowed at its box: its hook says asks until the command ends."""
    pane = agent(home, repo, "Count the seeds")
    cid = f"chat-{home.name}-{pane[1:]}"
    thread = "claude:" + cid
    mine = lambda h: next((t for t in h["threads"] if t["thread"] == thread and t["live"]), None)
    phone.home(mine)
    assert phone.ask("open", thread=thread).get("result") is True, phone.events[-1]
    here = dict(thread=thread, target=phone.state(lambda r: r.get("thread") == thread and r["target"])["target"])
    keys = lambda: (home / (cid + ".keys")).read_bytes()
    resting = phone.ask("interrupt", **here)
    assert "No turn to stop" in resting.get("error", ""), resting
    (home / "deaf").touch()
    assert "result" in phone.ask("say", text="count slowly", **here), phone.events[-1]
    asks = phone.state(lambda r: r.get("asks") and r["asks"].get("request"))["asks"]
    assert "waiting for you" in phone.ask("interrupt", **here).get("error", "")
    assert phone.ask("answer", question=asks, n=[1], **here).get("result") is True, phone.events[-1]
    phone.state(lambda r: r["busy"] and not r["asks"])
    assert mux(home, "display", "-pt", pane, "#{@mallee_state}") == "asks"
    phone.home(lambda h: mine(h)["state"] == "working" and "asks" not in mine(h))
    # it does not stop: that is said, and it is at work still
    assert phone.ask("interrupt", **here).get("result") is True, phone.events[-1]
    phone.until(lambda r: r.get("event") == "note" and "Stop not confirmed" in r["text"])
    state = phone.ask("state")["result"]
    assert state["busy"] and not state["stopping"] and not state["interrupted"] and keys() == b"1\x03", (state, keys())
    (home / "deaf").unlink()
    before = len(phone.events)
    assert phone.ask("interrupt", **here).get("result") is True, phone.events[-1]
    phone.state(lambda r: r["interrupted"] and not r["busy"] and not r["stopping"])
    # its step can be told before its state
    stopped = lambda r: r.get("turn", {}).get("kind") == "tool" and r["turn"].get("status") == "interrupted"
    any(map(stopped, phone.events[before:])) or phone.until(stopped)
    assert keys() == b"1\x03\x03", keys()
    phone.home(lambda h: mine(h)["state"] == "idle")
    assert "stopped already" in phone.ask("interrupt", **here).get("error", ""), phone.events[-1]
    assert "through" in phone.ask("say", text="Then count the pots", **here).get("result", {}), phone.events[-1]
    phone.turn("Reply to Then count the pots")
    print("PASS  Stop reaches a command allowed at its box, says so when it does not stop, and never says yes to nothing")


def start_part(home, repo, box, phone):
    """New threads: in a listed place only, once for each key, here and on another machine."""
    started = lambda h: [json.loads(l) for l in (h / "started").read_text().splitlines()]
    places = phone.ask("places")["result"]["machines"]
    here, there = places[0], next(m for m in places if m["name"] == "box")
    assert here["name"] == phone.hello["host"] and {m["name"] for m in places} == {here["name"], "box", "old", "away"}, places
    garden = next(p for p in here["projects"] if p["name"] == "garden")
    assert {"name": "", "branch": "main"} in garden["worktrees"] and {"name": "cart", "branch": "fix-cart"} in garden["worktrees"], garden
    assert any(a["name"] == "claude" and a["installed"] for a in here["agents"]) and any(a["name"] == "claude" for a in there["agents"]), places
    ask = dict(machine=here["name"], project=garden["id"], agent="claude", model="", effort="")
    before = len(started(home)), len(started(box))
    for i, bad in enumerate((dict(project="/etc", worktree=""), dict(worktree="../garden"), dict(worktree="nowhere"), dict(machine="nowhere", worktree=""), dict(agent="sh", worktree=""), dict(agent="", worktree=""),
                dict(model="x; touch pwned", worktree=""), dict(worktree=None, branch="--with=shell"), dict(worktree=None, branch="a b;$(touch pwned)"), dict(worktree=None, branch="fix-cart"),
                dict(text="", worktree=""), dict(key="../../x", worktree=""))):
        assert "error" in phone.ask("start", **{**ask, "text": "Go", "key": f"bad-key-{i}", **bad}), bad
    assert (len(started(home)), len(started(box))) == before and not list(home.parent.rglob("pwned"))
    # in a worktree there is; asked again on this connection
    first = dict(ask, worktree="cart", text="Paint the cart", key="0a1b2c3d-first")
    thread = phone.ask("start", **first)["result"]["thread"]
    assert phone.ask("start", **first)["result"]["thread"] == thread
    assert phone.ask("open", thread=thread).get("result") is True, phone.events[-1]
    state = phone.state(lambda r: thread in (r.get("thread"), r.get("was")) and r["target"])
    assert state["worktree"] == "cart", state
    phone.turn("Reply to Paint the cart")
    # a new worktree, the connection lost as it starts, and asked again on another
    second = dict(ask, worktree=None, branch="fix/gate", text="Mend the gate", key="0a1b2c3d-second")
    lost = Phone(home)
    assert lost.ask("watch")["result"] is True
    lost.home(lambda h: True)
    lost.ask("places")
    print(json.dumps(dict(id=99, method="start", params=second)), file=lost.child.stdin, flush=True)
    lost.child.stdin.close()
    again = phone.ask("start", **second)["result"]["thread"]
    lost.child.wait(timeout=40)
    folders = [a[1] for a in started(home)[before[0]:]]
    assert len(folders) == 2 and folders[0] == str(repo) + ".cart", folders
    assert subprocess.run(["git", "branch", "--show-current"], cwd=folders[1], capture_output=True, text=True).stdout.strip() == "fix/gate", folders
    seen = phone.home(lambda h: row(h, "Mend the gate") and row(h, "Mend the gate")["branch"] == "fix/gate")
    assert again == row(seen, "Mend the gate")["thread"] or again.startswith("pane:"), again
    # koala, and one with a branch named after its words
    assert "result" in phone.ask("start", **dict(ask, project=None, worktree=None, agent="", text="Plan tomorrow", key="0a1b2c3d-koala")), phone.events[-1]
    assert row(phone.home(lambda h: row(h, "Plan tomorrow")), "Plan tomorrow")["koala"] is True
    assert "result" in phone.ask("start", **dict(ask, worktree=None, text="Count the seeds again", key="0a1b2c3d-named")), phone.events[-1]
    phone.home(lambda h: row(h, "Count the seeds again") and row(h, "Count the seeds again")["branch"] == "count-the-seeds")
    # on box, by its own ids
    theirs = next(p for p in there["projects"] if p["name"] == "garden")
    far = dict(ask, machine="box", project=theirs["id"], worktree="", text="Turn the compost", key="0a1b2c3d-box")
    thread = phone.ask("start", **far)["result"]["thread"]
    assert thread.startswith("@box/") and phone.ask("start", **far)["result"]["thread"] == thread
    assert len(started(box)) == before[1] + 1 and len(started(home)) == before[0] + 4
    assert "error" in phone.ask("start", **dict(far, project=garden["id"], key="0a1b2c3d-wrong")), "this machine's project on box"
    assert "error" in phone.ask("start", **dict(far, machine="away", key="0a1b2c3d-away"))
    assert phone.ask("start", **dict(far, machine="old", key="0a1b2c3d-old"))["code"] == "unsupported"
    print("PASS  a new thread starts in a listed place only, once for each key, even as its connection is lost; here, for koala and on another machine")


def hookless_part(home, repo, phone, lead):
    """agy's box is its call's, however often drawn; an opencode is in the thread its window says, and in none while it says nothing."""
    now = str(int(time.time()))
    pane = agent(home, str(repo) + ".cart", "Weigh the apples", program="agy", parent=lead, name="apples", task="Weigh the apples", since=now)
    thread = row(phone.home(lambda h: (row(h, "Weigh the apples") or {"thread": ""})["thread"].startswith("agy:")), "Weigh the apples")["thread"]
    assert phone.ask("open", thread=thread).get("result") is True, phone.events[-1]
    state = phone.state(lambda r: r["target"] and (r.get("asks") or {}).get("whole"))
    here, asks = dict(thread=thread, target=state["target"]), state["asks"]
    assert (asks["kind"], asks["command"], asks["once"], asks["deny"]) == ("permission", "rm -rf build", 1, 4) and asks["request"], asks
    try: phone.until(lambda r: r.get("event") == "state" and r["asks"] != asks, 5)
    except AssertionError: pass
    else: raise AssertionError(f"another question for a redraw: {phone.events[-1]}")
    changed = lambda q: phone.ask("answer", question=q, n=[1], **here).get("code") == "changed"
    (home / "agy-again").touch()
    phone.state(lambda r: r.get("asks") and not r["asks"]["whole"])
    assert changed(asks), phone.events[-1]
    (home / "agy-written").touch()
    again = phone.state(lambda r: (r.get("asks") or {}).get("whole"))["asks"]
    assert again["command"] == asks["command"] and again["request"] != asks["request"] and changed(asks), again
    time.sleep(2.2)
    assert phone.ask("answer", question=again, n=[1], **here).get("result") is True, phone.events[-1]
    keys = home / f"agy-{pane[1:]}.keys"
    # the choice marked takes Enter alone
    wait_for(lambda: keys.exists() and keys.read_bytes() in (b"\r", b"\n"), "the key did not arrive once")
    phone.turn("Weighed")
    # opencode: one mallee gave a task, one with none
    sub = agent(home, str(repo) + ".cart", "Sort the pears", program="opencode", parent=lead, name="pears", task="Sort the pears", since=now)
    main = agent(home, repo, "Pick the plums", program="opencode", since=now)
    phone.home(lambda h: any(t["thread"] == "opencode:ses_new" + sub[1:] and t["live"] for t in h["threads"]))
    for pane, words in ((sub, "Sort the pears"), (main, "Pick the plums")):
        id = "ses_new" + pane[1:]
        listed = phone.home(lambda h: any(t["live"] and t["thread"] in ("opencode:" + id, f"pane:{mux(home, 'display', '-pt', pane, '#{pane_pid}')}:{pane}") for t in h["threads"]))
        thread = next(t["thread"] for t in listed["threads"] if t["live"] and (t["thread"] == "opencode:" + id or t["thread"].endswith(":" + pane)))
        assert phone.ask("open", thread=thread).get("result") is True, phone.events[-1]
        phone.state(lambda r: r["target"] and r["target"]["conv"] == id)
        phone.turn("Reply to " + words)
        phone.home(lambda h: any(t["thread"] == "opencode:" + id and t["live"] for t in h["threads"]))
    # one that says nothing is in no thread: not guessed, and not remembered
    (home / "opencode-silent").touch()
    unsure = agent(home, repo, "Pit the cherries", program="opencode", since=str(int(time.time())))
    thread = "opencode:ses_new" + unsure[1:]
    alone = f"pane:{mux(home, 'display', '-pt', unsure, '#{pane_pid}')}:{unsure}"
    phone.home(lambda h: any(t["thread"] == alone and t["live"] for t in h["threads"]) and any(t["thread"] == thread and not t["live"] for t in h["threads"]))
    time.sleep(3)
    assert mux(home, "display", "-pt", unsure, "#{@mallee_conv}#{@mallee_session}") == ""
    # and nothing said to that thread from the phone starts a second agent on it
    panes = mux(home, "list-panes", "-aF", "#{pane_id}")
    assert phone.ask("open", thread=thread).get("result") is True, phone.events[-1]
    refused = phone.ask("say", thread=thread, text="And the plums")
    # (the code says that nothing was typed: without one the browser can't know)
    assert "doesn't say which thread it shows" in refused.get("error", "") and refused.get("code") == "busy", refused
    assert mux(home, "list-panes", "-aF", "#{pane_id}") == panes
    (home / "opencode-silent").unlink()
    mux(home, "kill-pane", "-t", unsure)
    print("PASS  agy's box stays one question through its redraws, and the same command asked again is another; opencode is in the thread its window says")


def paste_part(home, repo, phone):
    """Several lines to opencode, which draws them folded: from a phone, `mallee sub ask` and the terminal app's session."""
    (home / "opencode-boxed").touch()
    now = str(int(time.time()))
    lead = agent(home, repo, "Lead the plums")
    pane = agent(home, str(repo) + ".cart", "Pick the red plums", program="opencode", parent=lead, name="plums", task="Pick the red plums", since=now)
    said = lambda pane: [json.loads(l) for l in (home / f"opencode-{pane[1:]}.sent").read_text().splitlines()]
    thread = "opencode:ses_new" + pane[1:]
    phone.home(lambda h: any(t["thread"] == thread and t["live"] for t in h["threads"]))
    assert phone.ask("open", thread=thread).get("result") is True, phone.events[-1]
    target = phone.state(lambda r: r.get("thread") == thread and r["target"] and r["target"]["conv"])["target"]
    words = ["Which plums?\n\nThe red ones\nor the blue?", "One long line, " * 20 + "end", "Two\nlines", "From the lead:\n1. wash\n2. dry\n3. eat"]
    for n, text in enumerate(words[:3], 2):
        assert "through" in phone.ask("say", thread=thread, target=target, text=text, steer=True).get("result", {}), phone.events[-1]
        wait_for(lambda: len(said(pane)) == n, "it was not sent")
        phone.turn("Reply to " + text)
    env = dict(tui_terminal.environment(home), TMUX=f"{home}/private.sock,1,0", TMUX_PANE=lead)
    out = subprocess.run([binary, "sub", "ask", "plums", words[3]], cwd=repo, env=env, capture_output=True, text=True, timeout=60)
    assert out.returncode == 0, out
    wait_for(lambda: len(said(pane)) == 5, "sub ask did not send it")
    assert said(pane) == ["Pick the red plums", *words], said(pane)
    # drawn bit by bit over 4 seconds: waited for; stopped half way: left there, not entered
    slow = "slowly come the plums\nof the old tree by the wall"
    assert "through" in phone.ask("say", thread=thread, target=target, text=slow, steer=True).get("result", {}), phone.events[-1]
    wait_for(lambda: len(said(pane)) == 6, "the slow words were not sent")
    out = subprocess.run([binary, "sub", "ask", "plums", slow + " again"], cwd=repo, env=env, capture_output=True, text=True, timeout=60)
    assert out.returncode == 0, out
    wait_for(lambda: len(said(pane)) == 7, "sub ask did not send the slow words")
    assert said(pane)[5:] == [slow, slow + " again"], said(pane)
    half = "half way down the path\nstands the last tree of plums"
    assert "error" in phone.ask("say", thread=thread, target=target, text=half, steer=True), phone.events[-1]
    mux(home, "send-keys", "-t", pane, "C-u")
    out = subprocess.run([binary, "sub", "ask", "plums", half], cwd=repo, env=env, capture_output=True, text=True, timeout=60)
    assert out.returncode and "already be in Terminal" in out.stderr and len(said(pane)) == 7, out
    mux(home, "send-keys", "-t", pane, "C-u")
    # two Escapes stop it, one after the other
    keys = home / f"opencode-{pane[1:]}.sent.keys"
    def writing(n):
        mux(home, "send-keys", "-t", pane, "-l", f"write long {n}")
        mux(home, "send-keys", "-t", pane, "Enter")
        wait_for(lambda: "esc interrupt" in mux(home, "capture-pane", "-pt", pane), "it does not write")
    writing(1)
    out = subprocess.run([binary, "sub", "interrupt", "plums"], cwd=repo, env=env, capture_output=True, text=True, timeout=60)
    assert out.returncode == 0 and [json.loads(l) for l in keys.read_text().splitlines()] == ["\x1b", "\x1b"], (out, keys.read_text())
    wait_for(lambda: "esc " not in mux(home, "capture-pane", "-pt", pane), "it did not stop")
    # its message scrolled off: Stop goes from a phone too; neither it nor words do where the window shows another conversation
    writing(2)
    here = dict(thread=thread, target=target)
    phone.state(lambda r: r.get("thread") == thread and r["busy"])
    (home / "opencode-other").write_text(pane[1:])
    wait_for(lambda: "Whose plums?" in mux(home, "capture-pane", "-pt", pane), "the other one is not drawn")
    # refused from the first moment, and once mallee has let go of the window that says so
    for let_go in (False, True):
        if let_go: phone.state(lambda r: r.get("thread") == thread and not r["target"])
        for no in (phone.ask("say", text="Stop that", steer=True, **here), phone.ask("interrupt", **here)):
            assert no.get("code") == "gone" or not let_go and "This thread changed" in no.get("error", ""), no
    assert len(keys.read_text().splitlines()) == 2, keys.read_text()
    (home / "opencode-other").unlink()
    wait_for(lambda: "Whose plums?" not in mux(home, "capture-pane", "-pt", pane), "the other one is still drawn")
    # the next list has it in its thread again
    phone.state(lambda r: r.get("thread") == thread and r["target"] == target and r["busy"])
    stopped = phone.ask("interrupt", **here)
    if "error" in stopped:
        # soon after the first one's Stop: said so, no key goes, and pressed again it is stopped
        assert "Stop was pressed there a moment ago" in stopped["error"] and len(keys.read_text().splitlines()) == 2, (stopped, keys.read_text())
        time.sleep(3)
        stopped = phone.ask("interrupt", **here)
    assert stopped.get("result") is True, stopped
    phone.state(lambda r: r.get("thread") == thread and not r["busy"] and not r["stopping"])
    assert [json.loads(l) for l in keys.read_text().splitlines()] == ["\x1b"] * 4 and len(said(pane)) == 9, keys.read_text()
    # words already in the box: nothing is typed behind them, whoever sends
    mux(home, "send-keys", "-t", pane, "-l", "mine")
    box = lambda: [l for l in mux(home, "capture-pane", "-pt", pane).splitlines() if "mine" in l]
    wait_for(box, "the draft is not drawn")
    draft = box()
    out = subprocess.run([binary, "sub", "ask", "plums", words[0]], cwd=repo, env=env, capture_output=True, text=True, timeout=60)
    assert out.returncode and "Unsent text in Terminal" in out.stderr and len(said(pane)) == 9 and box() == draft, (out, box())
    # the terminal app's session, which its composer sends by
    own = home / "own-plot"
    shutil.copytree(repo, own)
    pane = agent(home, own, "Dig here", program="opencode", since=now)
    with subprocess.Popen([binary, "serve"], cwd=own, env=tui_terminal.environment(home), text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as tab:
        try:
            opened = json.loads(tab.stdout.readline())
            assert opened["event"] == "opened", opened
            time.sleep(2)
            print(json.dumps(dict(id=1, method="say", params=dict(text=words[0]))), file=tab.stdin, flush=True)
            wait_for(lambda: said(pane) == ["Dig here", words[0]], "the terminal's session did not send it")
        finally:
            tab.kill()
    (home / "opencode-boxed").unlink()
    print("PASS  several lines reach opencode once, as they are, from a phone, sub ask and the terminal's session; never beside a draft")


def plan_part(home, repo, phone):
    def planner(words):
        pane = agent(home, repo, words)
        thread = "claude:chat-home-" + pane[1:]
        phone.home(lambda h: any(t["thread"] == thread and t["live"] for t in h["threads"]))
        assert phone.ask("open", thread=thread).get("result") is True, phone.events[-1]
        phone.state(lambda r: r.get("thread") == thread and r["plan"] and r["target"])
        return pane, thread, home / f"chat-home-{pane[1:]}"

    pane, thread, kept = planner("plan the beds")
    here = lambda: phone.ask("plan", thread=thread)["result"]
    told = lambda: [json.loads(l) for l in kept.with_suffix(".plan").read_text().splitlines()] if kept.with_suffix(".plan").exists() else []
    plan = here()
    assert (plan["agent"], plan["started"], plan["title"]) == ("claude", False, "Water the beds"), plan
    assert plan["steps"] == [dict(n=1, line="## 1. Check the tank", text="Check the tank"), dict(n=2, line="## 2. Open the tap", text="Open the tap")], plan
    comment = lambda version, line="## 2. Open the tap", text="Which tap?": phone.ask("plan-comment", thread=thread, version=version, line=line, text=text)
    # it changed since the phone read it
    file = home / ".claude/plans" / (kept.name + ".md")
    file.write_text(plan["markdown"] + "\n## 3. Close it\n")
    assert comment(plan["version"])["code"] == "changed" and phone.ask("plan-start", thread=thread, version=plan["version"])["code"] == "changed"
    now = here()
    assert len(now["steps"]) == 3 and now["version"] != plan["version"], now
    assert "line" in comment(now["version"], line="## 4. Not in it")["error"] and "error" in comment(now["version"], text="a\x1bb")
    assert phone.ask("plan-start", thread="claude:nobody", version=now["version"])["code"] == "gone"
    time.sleep(.5)
    assert told() == [], told()
    # two in a row, each once and whole
    for text in ("Which tap?", "And when?"): assert comment(now["version"], text=text).get("result") is True, phone.events[-1]
    wait_for(lambda: len(told()) == 2, "the comments did not arrive")
    assert [t.split("\n")[0] for t in told()] == ["On the plan: Which tap?", "On the plan: And when?"] and all('data: "2. Open the tap"' in t for t in told()), told()
    phone.turn("On the plan, “2. Open the tap”:\nWhich tap?")
    # at rest: its agent is started on that conversation and told once
    mux(home, "kill-pane", "-t", pane)
    phone.state(lambda r: r.get("thread") == thread and r["target"] is None)
    phone.home(lambda h: not next(t for t in h["threads"] if t["thread"] == thread)["live"])
    # changed since it was seen: not started, at rest either
    seen = here()["version"]
    file.write_text(now["markdown"] + "\n## 4. Look again\n")
    assert phone.ask("plan-start", thread=thread, version=seen)["code"] == "changed"
    assert phone.ask("plan-start", thread=thread, version=here()["version"]).get("result") is True, phone.events[-1]
    said = lambda: kept.with_suffix(".input").read_text().splitlines()
    wait_for(lambda: "Start the plan" in said(), "Start did not arrive")
    phone.state(lambda r: r.get("thread") == thread and r["target"] and not r["plan"])
    again = here()
    assert again["started"] and "started" in phone.ask("plan-start", thread=thread, version=again["version"])["error"], again
    assert said().count("Start the plan") == 1 and len(told()) == 2

    # at claude's own approval Start is the option that lets no edit through by itself, pressed once
    pane, thread, kept = planner("plan with its box")
    phone.state(lambda r: r.get("thread") == thread and r.get("asks"))
    # its file written to since claude asked: seen, and no yes from here
    file = home / ".claude/plans" / (kept.name + ".md")
    asked = file.read_text()
    file.write_text(asked + "\n## 3. Close it\n")
    no = phone.ask("plan-start", thread=thread, version=here()["version"])
    assert "another version" in no.get("error", ""), no
    # a link in its place is no plan file: what is shown are the words claude asks about
    aside = file.with_suffix(".aside")
    file.rename(aside)
    file.symlink_to(aside)
    assert here()["markdown"].strip() == asked.strip(), here()
    file.unlink()
    aside.unlink()
    file.write_text(asked)
    time.sleep(.5)
    assert not kept.with_suffix(".keys").exists() or kept.with_suffix(".keys").read_bytes() == b"", "nothing was pressed"
    version = here()["version"]
    assert phone.ask("plan-start", thread=thread, version=version).get("result") is True, phone.events[-1]
    assert "error" in phone.ask("plan-start", thread=thread, version=version)
    wait_for(lambda: here()["started"], "it was not started")
    assert kept.with_suffix(".keys").read_bytes() == b"2"

    # asked again without its words: the plan sent back before is not what it asks about, however a Yes comes
    pane, thread, kept = planner("plan with no words")
    now = phone.state(lambda r: r.get("thread") == thread and r.get("asks") and r["asks"].get("request"))
    assert now["asks"]["plan"] is True and "plan_version" not in now["asks"], now["asks"]
    for no in (phone.ask("plan-start", thread=thread, version=here()["version"]), phone.ask("answer", thread=thread, target=now["target"], question=now["asks"], n=[2])):
        assert "another version" in no.get("error", ""), no
    time.sleep(.5)
    assert not kept.with_suffix(".keys").exists() or kept.with_suffix(".keys").read_bytes() == b"", "a yes to a plan nobody saw"
    mux(home, "kill-pane", "-t", pane)
    print("PASS  a plan is read, commented on and started once, at rest as well; one that changed gets nothing; claude's own approval gets the careful yes")


def review_part(home, repo, phone):
    """The changes of a thread's checkout, with and without a review kept there, and findings sent to its agent."""
    pane = agent(home, repo, "Tidy the shed")
    thread = "claude:chat-home-" + pane[1:]
    phone.home(lambda h: any(t["thread"] == thread and t["live"] for t in h["threads"]))
    assert phone.ask("open", thread=thread).get("result") is True, phone.events[-1]
    phone.state(lambda r: r.get("thread") == thread and r["target"])
    said = lambda: (home / f"chat-home-{pane[1:]}.input").read_text().splitlines()
    (repo / "shed.txt").write_text("rake\nspade\n")
    review = phone.ask("review", thread=thread)["result"]
    shed = next(s for s in review["stops"] if s["file"] == "shed.txt")
    assert [(r["kind"], r["new"], r["text"]) for r in shed["rows"]] == [("add", 1, "rake"), ("add", 2, "spade")] and not shed["findings"], shed
    fix = lambda *ids, **more: phone.ask("fix", thread=thread, findings=list(ids), **more)
    assert fix("t1")["code"] == "changed", "no review is kept there"
    def reviewer(*args):
        out = subprocess.run([binary, "review", *args], cwd=repo, env=dict(tui_terminal.environment(home), MALLEE_REVIEW_AUTHOR="codex", MALLEE_REVIEW_AGENT="1"), capture_output=True, text=True)
        assert out.returncode == 0, out
    reviewer("open")
    reviewer("add", "-f", "shed.txt", "-l", "2", "--type", "issue", "--severity", "major", "Two spades are needed.")
    reviewer("add", "-f", "shed.txt", "-l", "1", "--type", "note", "A good rake.")
    review = phone.ask("review", thread=thread)["result"]
    found = {f["text"]: f for s in review["stops"] if s["file"] == "shed.txt" for f in s["findings"]}
    issue, note = found["Two spades are needed."], found["A good rake."]
    assert {k: issue[k] for k in ("by", "agent", "severity", "line", "state")} == dict(by="codex", agent="codex", severity="Major", line=2, state="open"), issue
    assert (issue["fixable"], note["fixable"], note["state"]) == (True, False, "open"), (issue, note)
    assert "error" in fix() and "error" in fix(note["id"]) and fix(issue["id"], "t99")["code"] == "changed"
    assert phone.ask("fix", thread="claude:nobody", findings=[issue["id"]])["code"] == "gone"
    time.sleep(.5)
    assert said() == ["Tidy the shed"], said()
    # this made-up agent reads lines: more than one is refused, whole
    assert "line-mode" in fix(issue["id"], text="Mind the rake.")["error"]
    assert "through" in fix(issue["id"]).get("result", {}), phone.events[-1]
    wait_for(lambda: len(said()) == 2, "the finding did not arrive")
    assert said()[1].startswith("Fix the findings of the review") and f"{issue['id']} (shed.txt:2)" in said()[1], said()
    phone.state(lambda r: r.get("thread") == thread and r["review"] and not r["busy"])
    reviewer("address", issue["id"], "-m", "Bought one")
    assert fix(issue["id"])["code"] == "changed", "claimed since"
    print("PASS  a checkout's changes are read with their findings; only an open one is sent to its agent, once")


def queued_part(home, repo, phone):
    """Two approvals in the same words under one hook: a yes reaches only the command it was shown with."""
    (home / "bin/codex").write_text(CODEX)
    pane = agent(home, repo, "Clear the build", program="codex")
    keys = home / f"queued-{pane[1:]}.keys"
    thread = f"codex:queued-{pane[1:]}"
    # as it ships: shown, and answered on its machine, a no too
    other = Phone(home, ships=True)
    try:
        assert other.ask("watch")["result"] is True
        other.home(lambda h: any(t["thread"] == thread and t["live"] for t in h["threads"]))
        assert other.ask("open", thread=thread).get("result") is True, other.events[-1]
        shown = other.state(lambda r: r.get("thread") == thread and r["target"] and (r.get("asks") or {}).get("command") == "ls build" and r["asks"]["request"])
        asks = shown["asks"]
        assert asks["kind"] == "permission" and asks["whole"] is False and "once" not in asks and asks["deny"] == 2, asks
        # no yes from here (its no would be taken, and answer it)
        assert "on its machine" in other.ask("answer", question=asks, n=[1], thread=thread, target=shown["target"]).get("error", ""), other.events[-1]
        assert not keys.exists() or keys.read_bytes() == b""
    finally:
        other.close()
    phone.home(lambda h: any(t["thread"] == thread and t["live"] for t in h["threads"]))
    assert phone.ask("open", thread=thread).get("result") is True, phone.events[-1]
    asking = lambda command: phone.state(lambda r: r.get("thread") == thread and r["target"] and (r.get("asks") or {}).get("command") == command and r["asks"]["whole"])
    state = asking("ls build")
    here, first = dict(thread=thread, target=state["target"]), state["asks"]
    assert first["cwd"].endswith("/garden/api") and first["once"] == 1, first
    # answered on the desktop; the phone's yes to it comes late
    mux(home, "send-keys", "-t", pane, "1")
    wait_for(lambda: "$ rm -rf build" in mux(home, "capture-pane", "-pt", pane), "the second was not asked")
    late = phone.ask("answer", question=first, n=[1], **here)
    assert "error" in late and keys.read_bytes() == b"1", (late, keys.read_bytes())
    second = asking("rm -rf build")["asks"]
    assert [first[k] for k in ("options", "notes")] == [second[k] for k in ("options", "notes")]
    # its number is the answer, and the third stands there when Enter would come
    phone.ask("answer", question=second, n=[1], **here)
    wait_for(lambda: "$ rm -rf src" in mux(home, "capture-pane", "-pt", pane), "the third was not asked")
    time.sleep(1)
    assert keys.read_bytes() == b"11", keys.read_bytes()
    mux(home, "kill-pane", "-t", pane)
    print("PASS  of codex's approvals in the same words, a yes reaches only the command it was shown with, and no Enter goes to the next")


def exercise(root):
    home, repo, box = prepare(root)
    peer_mallee = box / ".local/bin/mallee"
    peer_mallee.rename(peer_mallee.with_name("fixture-mallee"))
    peer_mallee.write_text('''#!/usr/bin/env python3
import os, subprocess, sys, time
from pathlib import Path

home = Path.home()
exe = str(home / ".local/bin/fixture-mallee")
args = [exe, *sys.argv[1:]]
if sys.argv[1:] != ["connect", "--koala", "--sessions"]:
    os.execv(exe, args)
peer = subprocess.Popen(args)
while peer.poll() is None:
    if (home.parent / "box-away").exists():
        peer.terminate()
        break
    time.sleep(.05)
sys.exit(peer.wait())
''')
    peer_mallee.chmod(0o700)
    phone, panes = home_part(home, repo, box)
    start_part(home, repo, box, phone)
    thread_part(home, repo, box, phone, panes)
    plan_part(home, repo, phone)
    review_part(home, repo, phone)
    stop_part(home, repo, phone)
    hookless_part(home, repo, phone, panes["lead"])
    paste_part(home, repo, phone)
    queued_part(home, repo, phone)
    phone.close()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="ph-", dir="/tmp") as temp:
        root = Path(temp).resolve()
        try: exercise(root)
        finally:
            for socket in [*root.glob("*/tmux-*/*"), root / "mux", root / "home/private.sock", root / "box/private.sock"]:
                if socket.is_socket(): subprocess.run(["tmux", "-S", str(socket), "kill-server"], capture_output=True)
