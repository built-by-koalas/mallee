"""Private tmux harness. Also shipped as 'mallee layout test' for installs without a checkout."""
from __future__ import annotations

import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time

BIN = str(Path(sys.argv[1]).resolve())


def environment(home: Path):
    return {"MALLEE_START": "here", "MALLEE_MUX_TMUX_SOCKET": str(home / "private.sock"), "TMUX_TMPDIR": str(home),
            "PATH": str(home / "bin") + os.pathsep + os.environ["PATH"], "HOME": str(home), "TERM": "xterm-256color",
            "XDG_CONFIG_HOME": str(home / "config"), "XDG_DATA_HOME": str(home / "data")}


def in_both_layouts():
    """A safety suite runs in Canvas, where mallee is to open for who chose nothing, and again in Chat. Both count.
    MALLEE_TEST_LAYOUT=canvas (or chat) runs one of them alone."""
    if os.environ.get("MALLEE_TEST_LAYOUT"): return
    worst = 0
    for layout in ("canvas", "chat"):
        print(f"== layout {layout}", flush=True)
        worst = max(worst, abs(subprocess.run([sys.executable, *sys.argv], env={**os.environ, "MALLEE_TEST_LAYOUT": layout}).returncode))
    sys.exit(worst)


# Always on the thread's tab line, whatever else is drawn: mallee is up and shows the thread.
READY = "◨"


class Terminal:
    def __init__(self, home: Path, target: str = "", *, cwd: Path | None = None, binary: str = BIN, args: tuple[str, ...] = ()):
        home.mkdir(exist_ok=True)
        # Model discovery starts asynchronously and can otherwise outlive a short test.
        cache = home / ".cache/mallee/driver"
        cache.mkdir(parents=True, exist_ok=True)
        for provider in ("pi", "opencode", "agy", "grok"):
            path = cache / f"models-{provider}.json"
            if not path.exists():
                path.write_text("[]")
        # The suites on this were written for Chat: each home is one whose person chose it, unless a part says otherwise.
        # (the safety suites choose Canvas too: `in_both_layouts`)
        chose = home / "config/mallee/write"
        if not chose.exists():
            chose.parent.mkdir(parents=True, exist_ok=True)
            chose.write_text(os.environ.get("MALLEE_TEST_LAYOUT", "chat") + "\n")
        self.home = home
        self.target = target or home.name
        self.clicked = ""
        self.tmux("new-session", "-d", "-s", self.target, "-x", "112", "-y", "32", "-c", str(cwd or home),
                  "env", *(key + "=" + value for key, value in environment(home).items()),
                  binary, *args)
        self.tmux("set-option", "-s", "set-clipboard", "off")

    def tmux(self, *args: str, data: str = "") -> str:
        return subprocess.run(
            ["tmux", "-S", str(self.home.parent / "mux"), "-f", "/dev/null", *args],
            cwd=self.home, env=environment(self.home), text=True, input=data,
            timeout=10, stdout=subprocess.PIPE, check=True
        ).stdout.replace("\u00a0", " ")   # the clear cell after a sign

    def expect(self, text: str, *, absent: str | None = None) -> str:
        end = time.monotonic() + 16
        while time.monotonic() < end:
            screen = self.tmux("capture-pane", "-pt", self.target)
            if "mallee-thread-v" in screen:
                raise AssertionError("Private invitation visible in the terminal")
            if text in screen and (absent is None or absent not in screen):
                # a frame can be read half painted: the screen once it holds still, or as it is if it never does
                for _ in range(8):
                    time.sleep(0.03)
                    settled = self.tmux("capture-pane", "-pt", self.target)
                    if settled == screen or text not in settled or absent is not None and absent in settled:
                        return screen
                    screen = settled
                return screen
            time.sleep(0.06)
        missing = f"missing {text!r}" if text not in screen else f"still shows {absent!r}"
        raise AssertionError(f"{self.target} {missing}\n{screen}{self.clicked}")

    def keys(self, *keys: str):
        self.tmux("send-keys", "-t", self.target, *keys)

    def paste(self, text: str):
        self.tmux("load-buffer", "-", data=text)
        self.tmux("paste-buffer", "-p", "-t", self.target)

    def refused(self, key: str, why: str, nothing_sent):
        """A key that sends nothing, pressed till it says why: for a moment after an answer it says that this one is on its way."""
        for _ in range(12):
            self.keys(key)
            time.sleep(.5)
            assert nothing_sent(), self.expect("")
            screen = self.expect("")
            if why in screen: return
        raise AssertionError(f"{key} never said {why!r}\n{screen}")

    def click(self, label: str, just_before=lambda: None):
        screen = self.expect(label)
        if label.startswith(("Send ", "Next ·", "Don't run")):
            time.sleep(.8)  # a click where Send came to stand just now does nothing
            screen = self.expect(label)
        for y, row in enumerate(screen.splitlines(), 1):
            if label in row:
                x = row.index(label) + max(1, len(label) // 2)
                self.clicked = f"\nlast click: {label!r} at column {x}, row {y} of\n{screen}"
                data = f"\033[<0;{x};{y}M\033[<0;{x};{y}m"
                just_before()
                self.tmux("send-keys", "-H", "-t", self.target, *(f"{b:02x}" for b in data.encode()))
                return


def prepare(root: Path, provider: str = "claude"):
    home, repo = root / "home", root / "garden"
    (home / "bin").mkdir(parents=True)
    (home / ".claude").mkdir()
    config = home / "config/mallee"
    config.mkdir(parents=True)
    if os.environ.get("MALLEE_TEST_FRAME"):
        (config / "tui.toml").write_text("new-layout = true\n")
    repo.mkdir()
    stale = home / "bin/mallee"
    stale.write_text('#!/bin/sh\ntouch "$HOME/wrong-version"\nexit 1\n')
    stale.chmod(0o700)
    for name in ("claude", "codex", "pi", "opencode", "agy", "grok"):
        if name == provider: continue
        stub = home / "bin" / name
        stub.write_text('#!/bin/sh\ntouch "$HOME/unexpected-agent"\nexit 1\n')
        stub.chmod(0o700)
    return home, repo, config, home / "bin" / provider


def personal_flow(root: Path):
    home, repo, config, agent = prepare(root)
    for name, filename in (("layout", "tui.toml"), ("keys", "keys.toml")):
        current = subprocess.check_output([BIN, name, "show"], text=True, timeout=5).split("\n", 1)[1]
        (config / filename).write_text(current)
        copied = subprocess.check_output([BIN, name, "show"], text=True, env=environment(home), timeout=5)
        assert copied.split("\n", 1)[1] == current, f"Effective {name} did not round-trip"
    agent.write_text(r'''#!/usr/bin/env python3
import os, subprocess, time, tty
from pathlib import Path
print("? for shortcuts\n❯ ", flush=True)
assert input() == "Test my settings"
tty.setraw(0)
# A digit is the whole answer, like at a hooked permission request.
for key, value in (("permission", "sample"), ("state", "asks")):
    subprocess.run(["tmux", "-S", os.environ["MALLEE_MUX_TMUX_SOCKET"], "set", "-pt", os.environ["TMUX_PANE"], "@mallee_" + key, value], check=True)
def ask(n):
    os.write(1, ("\033[2J\033[HWhich sample?\r\n" + ("❯" if n == 1 else " ") + " 1. Sample A\r\n"
                 + ("❯" if n == 2 else " ") + " 2. Sample B\r\nEnter to select · ↑/↓ to navigate · Esc to cancel").encode())
ask(1)
assert os.read(0, 1) == b"2"
Path("selected").touch()
os.write(1, "\033[2J\033[H? for shortcuts\r\n❯ ".encode())
Path("confirmed").touch()
time.sleep(60)
''')
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo, args=("claude", "--say", "Test my settings"))
    t.expect("Sample B")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "16")
    t.expect("Which sample?")
    # (a question takes no key and no click in its first 0.7 s)
    time.sleep(1)
    t.click("Sample B")
    if sys.argv[2] == "preview":
        t.expect("❯ 2")
        assert not (repo / "selected").exists()
        time.sleep(1)
        t.click("Send to")
    for _ in range(100):
        if (repo / "confirmed").exists(): break
        time.sleep(.05)
    else: raise AssertionError("The agent did not receive the second choice")
    assert not (home / "unexpected-agent").exists()
    print(f"PASS  current layout and keys, 46-column question ({sys.argv[2]})")


def answer_flow(root: Path):
    home, repo, config, agent = prepare(root)
    original = '# My layout\nmode = "chat" # keep this comment\n'
    layout = config / "tui.toml"
    layout.write_text(original)
    (config / "keys.toml").write_text("[questions]\nup='k'\ndown='j'\nsubmit='f4'\nreset='f5'\n")
    agent.write_text(r'''#!/usr/bin/env python3
import json, os, subprocess, time, tty
from pathlib import Path
home = Path.home()
Path("pane").write_text(os.environ["TMUX_PANE"])
hooks = json.loads((home / ".claude/settings.json").read_text())["hooks"]
def fire(name):
    command = hooks[name][0]["hooks"][0]["command"]
    return subprocess.check_output(["/bin/sh", "-c", command], input=b'{"session_id":"test"}')
def show(text):
    os.write(1, ("\033[2J\033[H" + text.replace("\n", "\r\n")).encode())
def key():
    b = os.read(0, 64)
    with Path("received").open("ab") as f: f.write(b)
    return b
# (a program that reads whole lines waits on an empty one: words are typed nowhere else)
show("? for shortcuts\n❯ \n")
Path("guide").write_bytes(fire("SessionStart"))
task = input()
if task != "Ask me before sending answers": raise ValueError(task)
fire("UserPromptSubmit")
while not Path("ready").exists(): time.sleep(.05)
subprocess.check_call(["mallee", "layout", "set", "mode", "canvas", "sidebar", "right",
                       "questions.notes", "focused", "questions.confirm", "true", "questions.rows", "8"])
tty.setraw(0)
fire("PermissionRequest")
while not Path("prompt").exists(): time.sleep(.05)
show("Auto mode can't check actions in this session\nThe check isn't getting through.\n"
     "You can stay in auto mode and approve each action that needs the check yourself.\n"
     "enter to stay in auto mode · shift+tab to leave for accept edits mode and stop · esc to cancel")
assert os.read(0, 32) == b"\r"
def ask(i):
    show("Which test suite?\n" + ("❯" if i == 1 else " ") + " 1. Unit\n     Fast checks.\n"
         + ("❯" if i == 2 else " ") + " 2. Integration\n     Includes the database.\n"
         + ("❯" if i == 3 else " ") + " 3. Type something.\nEnter to select · ↑/↓ to navigate · Esc to cancel")
ask(1)
assert key() == b"2"
question = "What else?\n❯ 1. Basic checks\n  2. Type something.\nEnter to select · ↑/↓ to navigate · Esc to cancel"
show(question)
while not Path("repaint").exists(): time.sleep(.03)
show("")
time.sleep(.4)
show(question)
assert key() == b"2"
show("What else?\n  1. Basic checks\n❯ 2. Type something.\nEnter to select · ↑/↓ to navigate · Esc to cancel")
data = b""
while not data.endswith(b"more tests"): data += key()
assert data == b"12 hours\rmore tests", data
show("What else?\n  1. Basic checks\n❯ 2. 12 hours\n     more tests\nEnter to select · ↑/↓ to navigate · Esc to cancel")
data += key()
assert data == b"12 hours\rmore tests\r", data
def many(tick):
    show("Ask  Checks   Runner   Submit\nWhich checks? Pick any.\n❯ 1. [✔] Core\n  2. [" + tick + "] Bench\n  3. [ ] Extra\n  Submit\n ↑/↓ to navigate · space to toggle · esc to cancel")
many(" ")
assert key() == b"2"
time.sleep(.48)  # A slow provider can repaint after the old 300 ms submit delay.
many("✔")
assert key() == b"\x1b[C"
show("Ask  Checks ✔   Runner   Submit\nWhere to run?\n❯ 1. Local\n  2. CI\nEnter to select · ↑/↓ to navigate · Esc to cancel")
assert key() == b"1"
show("Ask  Checks ✔   Runner ✔   Submit\n Checks: Core, Bench\n Runner: Local\n ❯ 1. Submit answers\n   2. Cancel")
assert key() == b"1"
show("Done\n? for shortcuts\n❯ ")
fire("Stop")
time.sleep(60)
''')
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/mallee-hooks", "Enter")
    assert "current   claude" in t.expect("Auto-install on")
    t.keys("Escape")
    t.expect(READY, absent="Agent hooks")
    report = json.loads(subprocess.check_output([BIN, "hooks", "status", "--json"], cwd=repo, env=environment(home), timeout=5))
    assert report["auto_install"] and any(e["agent"] == "claude" and e["state"] == "current" for e in report["entries"])
    t.keys("/agent claude", "Enter", "Ask me before sending answers", "Enter")
    t.expect(READY)
    t.keys("next draft")
    t.expect("next draft")
    (repo / "ready").touch()
    for _ in range(100):
        screen = t.expect("next draft")
        if any(row.find("PROJECTS") > 70 for row in screen.splitlines()): break
        time.sleep(.06)
    else: raise AssertionError(screen)
    assert not (home / "wrong-version").exists()
    guide = (repo / "guide").read_text()
    assert "mallee layout set" in guide and "mallee hooks status --json" in guide
    def pane(name):
        return subprocess.check_output(["tmux", "-S", home / "private.sock", "show-options", "-p", "-v",
                                        "-t", (repo / "pane").read_text(), name],
                                       env=environment(home), text=True, timeout=5).strip()
    def wait_state(expected):
        for _ in range(80):
            if pane("@mallee_state") == expected: return
            time.sleep(.05)
        raise AssertionError(f"Expected hook state {expected}")
    wait_state("asks")
    assert pane("@mallee_session") == "test"
    print("PASS  startup and permission hooks, matching CLI and live Canvas layout")
    (repo / "prompt").touch()
    # words in the message box: a digit and enter are theirs, till an arrow gives the card the keys
    assert "↑ to answer" in t.expect("Stay in auto mode")
    time.sleep(1)  # (a choice counts once the question has stood there for 0.7 s)
    t.keys("1", "Enter")
    t.expect("next draft1")
    t.expect("Answer the question before sending")
    assert not (repo / "received").exists()
    t.keys("BSpace", "Up")
    t.expect("Enter Send to", absent="↑ to answer")
    # over the draft the agent's own mark is no answer: it is chosen first
    t.keys("F4")
    t.expect("Your words are in the message box")
    assert not (repo / "received").exists()
    # (its keys are others here: k is up)
    t.keys("k")
    t.keys("F4")
    first = t.expect("Fast checks.")
    # (nothing is chosen in the next question: its foot names the keys that choose, and F4 only then)
    assert "Includes the database" not in first and "kj choose" in first and "F4 choose" not in first, first
    time.sleep(1)
    t.click("Integration")
    second = t.expect("Includes the database.")
    assert "F4 choose" in second, second
    for option in ("Unit", "Integration"):
        assert first.split(option)[0].count("\n") == second.split(option)[0].count("\n"), second
    t.keys("k")
    t.expect("Fast checks.")
    t.keys("j")
    t.expect("❯ 2")
    assert not (repo / "received").exists()
    t.keys("F4")
    t.expect("What else?")
    assert (repo / "received").read_bytes() == b"2"
    t.paste("12 hours\nmore tests")
    t.expect("more tests")
    (repo / "repaint").touch()
    time.sleep(.7)
    t.keys("C-v")
    t.expect("Paste text here")
    t.expect("12 hours")
    t.keys("Escape")
    t.expect("Resume typed answer")
    t.click("Type something")
    t.expect("more tests")
    t.click("Send answer")
    t.expect("Which checks?")
    print("PASS  click preview, remapped keys, redraw and multiline answer")
    t.expect("Next · 1 selected")
    time.sleep(1)
    t.click("Bench")
    t.expect("Next · 2 selected")
    received = (repo / "received").read_bytes()
    t.click("Runner")
    t.expect("Next or Reset")
    t.keys("Right")
    t.expect("Next or Reset")
    assert (repo / "received").read_bytes() == received
    t.click("Reset")
    t.expect("Next · 1 selected")
    t.click("Bench")
    t.expect("Next · 2 selected")
    t.keys("F5")
    t.expect("Next · 1 selected")
    t.click("Bench")
    t.click("Next · 2 selected")
    t.expect("Where to run?")
    # (nothing is chosen in it, nor on the last page: neither goes on by itself)
    time.sleep(1)
    t.keys("1")
    t.click("Next · 1")
    t.expect("Review answers")
    time.sleep(1)
    received = (repo / "received").read_bytes()
    # (said so while a draft stands there)
    t.refused("F4", "Your words are in the message box", lambda: (repo / "received").read_bytes() == received)
    t.keys("1", "F4")
    t.expect("next draft")
    wait_state("done")
    actual = (repo / "received").read_bytes()
    assert actual == b"2212 hours\rmore tests\r2\x1b[C11", actual
    assert not (home / "unexpected-agent").exists()
    print("PASS  checklist, next question, final review and original draft")
    t.keys("C-z", ",")
    t.expect("Sidebar side")
    t.click("Questions")
    assert "required" in t.expect("Confirm before sending")
    t.expect("Fast local checks", absent="Include integration tests")
    t.click("Full suite")
    t.expect("Include integration tests", absent="Fast local checks")
    t.keys("Right")
    t.expect("Set Option details to all")
    t.keys("Down", "Right")
    assert "Include integration tests" in t.expect("Fast local checks")
    t.keys("Left")
    t.expect("Include integration tests", absent="Fast local checks")
    assert (repo / "received").read_bytes() == actual
    t.click("u Undo")
    restored = t.expect("next draft", absent="Confirm before sending")
    assert layout.read_text() == original and "PROJECTS" in restored
    assert any(0 <= row.find("PROJECTS") < 10 for row in restored.splitlines())
    print("PASS  example question, undo and original Chat configuration")


def codex_note(root: Path):
    home, repo, cfg, agent = prepare(root, "codex")
    (cfg / "tui.toml").write_text('[questions]\nconfirm = true\nnotes = "focused"\n')
    (cfg / "keys.toml").write_text('[questions]\nnote = "f6"\nsubmit = "f5"\n')
    agent.write_text(r'''#!/usr/bin/env python3
import os, tty
from pathlib import Path
print("› ", flush=True)
input()
tty.setraw(0)
def ask(step, pick=1, note=None, *, saved=False):
    question, one, two = ("Which colour?", "Red", "Blue") if step == 1 else ("Which style?", "Folk", "Pop")
    text = f"  Question {step}/2 (2 unanswered)\n  {question}\n\n"
    for i, name in enumerate((one, two, "None of the above"), 1):
        detail = "Optionally, add details in notes (tab)" if i == 3 else f"Use {name}."
        text += ("› " if pick == i else "  ") + f"{i}. {name:<18}  {detail}\n"
    if note is not None:
        text += f"\n──────────\n› {note}\n──────────\n  tab or esc to clear notes"
    else: text += "\n  tab to add notes"
    text += " | enter to submit " + ("answer" if step == 1 else "all")
    if note is None or saved: text += " | ←/→ to navigate questions"
    os.write(1, ("\033[2J\033[H" + text.replace("\n", "\r\n")).encode())
def read(expected):
    got = b"".join(os.read(0, 1) for _ in expected)
    with Path("received").open("ab") as f: f.write(got)
    if got != expected: raise ValueError(got)
ask(1)
read(b"\033[C")
ask(2)
read(b"\033[D")
ask(1)
read(b"\033[B")
ask(1, 2)
read(b"\t")
ask(1, 2, "Add notes")
read(b"Orange instead")
ask(1, 2, "Orange instead")
read(b"\r")
ask(2)
read(b"\033[D")
ask(1, 2, "Orange instead", saved=True)
read(b"\033[A")
ask(1, 1, "Orange instead", saved=True)
read(b"\t")
ask(1, 1, "Orange instead")
read(b"\025")
ask(1, 1, "Add notes")
read(b"Green")
ask(1, 1, "Green")
read(b"\r")
ask(2)
read(b"2")
ask(1)
read(b"\t")
ask(1, 1, "Add notes")
read(b"Teal")
ask(1, 1, "Unrelated text")
read(b"\r")
''')
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/agent codex", "Enter", "ask me", "Enter")
    assert "F6 add note" in t.expect("Add note")
    t.tmux("resize-window", "-t", t.target, "-x", "40", "-y", "18")
    time.sleep(1)
    t.keys("3")
    narrow = t.expect("Next · 3", absent="Answer in Terminal")
    assert "F6 add note" in narrow and "(tab)" not in narrow, narrow
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    t.expect("Answer in Terminal")
    t.click("Q2")
    t.expect("Which style?")
    time.sleep(1)  # Wait out the new-question input guard.
    t.keys("Left")
    t.expect("Which colour?")
    time.sleep(1)
    t.keys("Down", "F6")
    t.expect("Send #2 + note")
    t.keys("Orange instead", "Escape")
    t.click("Resume note")
    t.expect("Orange instead")
    assert (repo / "received").read_bytes() == b"\033[C\033[D"
    t.click("Send #2 + note")
    t.expect("Which style?")
    time.sleep(1)  # Wait out the new-question input guard.
    t.keys("Left")
    assert "Orange instead" in t.expect("Attached note")
    time.sleep(1)
    t.keys("Up", "F6")
    t.expect("Send #1 + note")
    t.keys("Green", "Enter")
    t.expect("Which style?")
    time.sleep(1)
    t.keys("Down")
    t.expect("Submit all · 2")
    t.keys("F5")
    t.expect("Which colour?")
    time.sleep(1)
    t.keys("Up")  # (a note goes with a choice)
    t.click("Add note")
    t.expect("Send #1 + note")
    t.keys("Teal", "Enter")
    t.expect("Check the selected option and note")
    assert (repo / "received").read_bytes().endswith(b"2\tTeal"), (repo / "received").read_bytes()
    assert not (home / "unexpected-agent").exists()
    print("PASS  grouped Codex answers, remapped keys, saved note replacement and mismatched paste guard")


def buttons_flow(root: Path):
    home, repo, cfg, agent = prepare(root)
    (cfg / "tui.toml").write_text('[[buttons]]\nlabel = "Settings"\nsend = "/layout"\n\n'
                                  '[[buttons]]\nlabel = "Mark it"\nrun = "touch marked"\n')
    agent.write_text('#!/bin/sh\nprintf "? for shortcuts\\n❯ \\n"\nread line\nsleep 60\n')
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo, args=("claude", "--say", "Hello"))
    # a late resize or loss of focus as it starts puts the buttons away again
    t.expect("Hello")
    t.keys("C-z")
    t.click("Settings")
    t.expect("Sidebar side")
    t.keys("Escape")
    t.expect("Hello", absent="Sidebar side")
    t.keys("C-z", "2")
    for _ in range(100):
        if (repo / "marked").exists(): break
        time.sleep(.05)
    else: raise AssertionError("The run button did not start its job\n" + t.tmux("capture-pane", "-pt", t.target))
    assert not (home / "unexpected-agent").exists()
    print("PASS  custom /command and run buttons from tui.toml")


def drag_flow(root: Path):
    home, repo, cfg, agent = prepare(root)
    (cfg / "tui.toml").write_text("sidebar-open = true\n")
    agent.write_text('#!/bin/sh\nprintf "? for shortcuts\\n❯ \\n"\nread line\nsleep 60\n')
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo, args=("claude", "--say", "Hello"))
    t.expect("Hello")
    rule = lambda: t.tmux("capture-pane", "-pt", t.target).splitlines()[10].index("│") + 1
    start = rule()
    to = start + 15
    for event in (f"\033[<0;{start};11M", f"\033[<32;{to - 5};11M", f"\033[<32;{to};11M", f"\033[<0;{to};11m"):
        t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in event.encode()))
        time.sleep(.1)
    for _ in range(50):
        if rule() == to: break
        time.sleep(.06)
    else: raise AssertionError(f"the sidebar's rule stayed at {rule()}, not {to}\n" + t.tmux("capture-pane", "-pt", t.target))
    print("PASS  dragging the sidebar's rule widens it")


def end_servers(root: Path):
    """Ends every tmux server a check started under its folder: its own, the agents' and each window mallee opened."""
    for socket in [p for p in root.rglob("*") if p.is_socket()]:
        subprocess.run(["tmux", "-S", str(socket), "kill-server"], capture_output=True, check=False)


def cut_screen(root: Path):
    """Its pane made smaller and back faster than mallee looks: the same size again, but what it drew is cut."""
    home, repo, _, _ = prepare(root)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("a draft")
    t.expect("a draft")
    pid = t.tmux("display-message", "-p", "-t", t.target, "#{pane_pid}").strip()
    t.tmux("send-keys", "-R", "-t", t.target)
    assert READY not in t.tmux("capture-pane", "-pt", t.target)
    os.kill(int(pid), signal.SIGWINCH)
    assert "a draft" in t.expect(READY)


def ends_cleanly():
    """A stopped run still cleans up: without this, SIGTERM and SIGHUP skip every finally."""

    def interrupted(signum, _):
        raise SystemExit(128 + signum)

    signal.signal(signal.SIGHUP, interrupted)
    signal.signal(signal.SIGTERM, interrupted)


def isolated(flow):
    with tempfile.TemporaryDirectory(prefix=f"mallee-tui-{os.getpid()}-", dir="/tmp") as directory:
        root = Path(directory).resolve()
        try:
            flow(root)
        finally:
            end_servers(root)


if __name__ == "__main__":
    ends_cleanly()
    if len(sys.argv) > 2: isolated(personal_flow)
    isolated(answer_flow)
    isolated(codex_note)
    isolated(buttons_flow)
    isolated(drag_flow)
    isolated(cut_screen)
