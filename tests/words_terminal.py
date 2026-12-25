"""Nothing a person typed vanishes, goes to another agent, or goes twice. Run with python3 tests/words_terminal.py target/debug/mallee [check…]."""
from functools import partial
from pathlib import Path
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from run_all import run_all
from tui_terminal import Terminal, end_servers, ends_cleanly, environment, prepare

# claude as mallee sees it: its prompt, hooks, transcript, steering, and that, stopped, it goes on at once with what steered it.
# "work" goes on until Esc, ⌃C or the file finish; "ask" asks a question; any other turn is short.
CLAUDE = r'''#!/usr/bin/env python3
import datetime, json, os, re, select, subprocess, sys, time, tty, uuid
from pathlib import Path
args, home, cwd = sys.argv[1:], Path.home(), os.getcwd()
if "-p" in args or "--print" in args: print("Carry on"); sys.exit()
if "--version" in args: print("2.1.0 (Claude Code)"); sys.exit()
def opt(name): return args[args.index(name) + 1] if name in args else None
sid = opt("--resume") or opt("--session-id") or str(uuid.uuid4())
log = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", cwd) / (sid + ".jsonl")
said, field, steered, busy, asks, buf, paste = [], "", [], None, False, b"", False
def told(words):
    with (home / "told").open("a") as f: f.write(json.dumps([sid, words]) + "\n")
def hook(name, **more):
    try: hooks = json.loads((home / ".claude/settings.json").read_text())["hooks"].get(name, [])
    except (OSError, KeyError): return
    for h in hooks:
        for c in h["hooks"]:
            subprocess.run(["/bin/sh", "-c", c["command"]], input=json.dumps(dict(session_id=sid, transcript_path=str(log), cwd=cwd, hook_event_name=name, **more)).encode(), capture_output=True)
def write(kind, content, **more):
    log.parent.mkdir(parents=True, exist_ok=True)
    now = datetime.datetime.now(datetime.timezone.utc).isoformat().replace("+00:00", "Z")
    reset = more.pop("reset", None)
    event = dict(type=kind, cwd=cwd, sessionId=sid, uuid=str(uuid.uuid4()), timestamp=now, message=dict(role=kind, content=content, **more))
    if reset is not None:
        event.update(isApiErrorMessage=True, error="rate_limit", apiError="usage_limit_reached",
                     apiErrorParams=dict(rate_limit_info=dict(status="rejected",resetsAt=reset,rateLimitType="five_hour")))
    with log.open("a") as f: f.write(json.dumps(event) + "\n")
def draw():
    rule = "─" * (os.get_terminal_size().columns - 1)
    out = said[-8:] + ([f"✶ Whirring… ({int(time.time()) % 60}s · ↓ 86 tokens)"] if busy else [])
    if asks: out += [rule, "Which suite should I run?", "", "❯ 1. Unit", "  2. Integration", "  3. Type something.", "", "Enter to select · ↑/↓ to navigate · Esc to cancel"]
    else: out += ["  ❯ " + s for s in steered] + [rule, "❯ " + field.replace("\n", "\r\n  "), rule, "  ⏵⏵ auto mode on (shift+tab to cycle)" + (" · esc to interrupt" if busy else "")]
    out = [""] * (os.get_terminal_size().lines - len(out) - field.count("\n")) + out
    os.write(1, ("\033[2J\033[H" + "\r\n".join(out)).encode())
def begin(words):
    global busy
    told(words); write("user", words); said.append("❯ " + words.replace("\n", " ")); busy = words; hook("UserPromptSubmit", prompt=words)
def reply(words):
    write("assistant", [dict(type="text", text=words)], model="claude-opus-5-6", stop_reason="end_turn"); said.append("⏺ " + words); hook("Stop")
def stop():
    global busy
    if not busy: return
    busy = None; write("user", [dict(type="text", text="[Request interrupted by user]")]); said.append("∷ Interrupted · What should Claude do instead?")
    if steered: words = "\n".join(steered); steered.clear(); begin(words)
tty.setraw(0); os.write(1, b"\033[?2004h"); hook("SessionStart", source="startup"); draw()
while True:
    if busy and (home / "end-turn").exists():
        os.write(1,b"\r\nconnection closed\r\n")
        sys.exit(1)
    if busy and (not busy.startswith("work") or (home / "finish").exists()):
        words, busy = busy, None
        if words.startswith("ask"):
            asks = True
            write("assistant", [dict(type="tool_use", id="t1", name="AskUserQuestion", input=dict(questions=[dict(question="Which suite should I run?", header="Suite", multiSelect=False, options=[dict(label=o, description="") for o in ("Unit", "Integration")])]))], model="claude-opus-5-6", stop_reason="tool_use")
            hook("PermissionRequest", tool_name="AskUserQuestion")
        else:
            if (home / "limit").exists() or (home / "usage-limit").exists():
                reset = int(time.time())+3600 if (home / "usage-limit").exists() else None
                notice = "You've hit your limit · resets " + (time.strftime("%H:%M",time.localtime(reset)) if reset else "4:59pm")
                write("assistant", [dict(type="text", text=notice)], model="<synthetic>", stop_reason="stop_sequence", isApiErrorMessage=True, reset=reset)
                said.append("⏺ " + notice)
                hook("StopFailure")
            elif (home / "signed-out").exists(): reply("Please run /login")
            else: reply("Done: " + words.splitlines()[0])
            if steered: begin(steered.pop(0))
        draw()
    if not select.select([0], [], [], .1)[0]:
        if buf == b"\x1b":
            buf = b""
            stop(); draw()
        if busy: draw()
        continue
    buf += os.read(0, 65536)
    while buf:
        if paste:
            if b"\x1b[201~" not in buf: break
            text, buf = buf.split(b"\x1b[201~", 1); field += text.decode().replace("\r", "\n"); paste = False
        elif buf.startswith(b"\x1b[200~"): paste, buf = True, buf[6:]
        elif buf[:1] == b"\x1b":
            m = re.match(rb"\x1b\[[0-9;?]*[A-Za-z~]", buf)
            if not m: break
            buf = buf[m.end():]
        else:
            n = next((n for n in range(1, 5) if buf[:n].decode(errors="ignore")), 1); c, buf = buf[:n].decode(errors="ignore"), buf[n:]
            if asks:
                if c in "12\r": asks = False; write("user", [dict(type="tool_result", tool_use_id="t1", content="User chose " + c)]); reply("Chosen " + c)
            elif c == "\r":
                words, field = field.strip(), ""
                if words: steered.append(words) if busy else begin(words)
            elif c == "\x03": stop()
            elif c == "\x15": field = field.rpartition("\n")[0]
            elif c == "\x7f": field = field[:-1]
            elif c >= " ": field += c
    draw()
'''


class Garden:
    """A person's project with one terminal in it, as they would have it."""
    def __init__(self, root: Path):
        self.home, self.repo, _, agent = prepare(root)
        agent.write_text(CLAUDE)
        agent.chmod(0o700)
        # a short prompt: one with the machine's name and the folder breaks what is typed after it over two rows
        for rc in (".zshrc", ".bashrc", ".profile"): (self.home / rc).write_text("PS1='$ '\n")
        self.git("init", "-q", "-b", "main")
        (self.repo / "seeds.txt").write_text("peas\nbeans\n")
        self.git("add", ".")
        self.git("commit", "-qm", "First seeds")
        self.runs = 0
        self.open()
        self.t.expect("What should claude work on?")
        # (its reply is on the screen before its turn is read, and till then no other message goes)
        self.works("Plant the peas")
        self.t.expect("Done: Plant the peas")
        self.heard("Plant the peas")

    def git(self, *args):
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.org", *args], cwd=self.repo, check=True)

    def open(self):
        self.runs += 1
        self.t = Terminal(self.home, f"run{self.runs}", cwd=self.repo, args=("claude",))

    def again(self, *quit):
        """Mallee ended (killed, or by these keys) and opened again in the same thread."""
        pid = self.t.tmux("display-message", "-pt", self.t.target, "#{pane_pid}").strip()
        self.t.tmux("set-option", "-t", self.t.target, "remain-on-exit", "on")
        # its last session closed, a tmux on its way out takes no new one
        self.t.tmux("set-option", "-s", "exit-empty", "off")
        if quit: self.t.keys(*quit)
        else: os.kill(int(pid), signal.SIGKILL)
        until(lambda: self.t.tmux("display-message", "-pt", self.t.target, "#{pane_dead}").strip() == "1", "mallee's end")
        self.t.tmux("kill-session", "-t", self.t.target)
        self.open()
        self.t.expect("Plant the peas")

    def say(self, words, key="Enter"):
        self.t.keys("-l", words)
        self.t.expect(words)
        self.t.keys(key)

    def works(self, words):
        """Said, and its turn seen here: the next message can go."""
        self.say(words)
        until(lambda: words in self.told(), words)
        self.heard(words)

    def heard(self, words):
        drafts = self.home / "config/mallee/terminal-drafts"
        def gone():
            # (a draft takes another name as it is sent: looked at again then, as it still has the words)
            try: return not any(words in f.read_text() for f in drafts.iterdir())
            except FileNotFoundError: return False
        until(gone, "its turn")

    def told(self):
        """What the agents began a turn with, in order."""
        file = self.home / "told"
        return [json.loads(line)[1] for line in file.read_text().splitlines()] if file.exists() else []

    def tells(self, *words):
        """These and no others, each once, all to one conversation."""
        until(lambda: len(self.told()) >= len(words), f"{words}, not only {self.told()}\n{self.t.expect('')}")
        time.sleep(.6)
        assert self.told() == list(words), (self.told(), self.t.expect(""))
        assert len({json.loads(line)[0] for line in (self.home / "told").read_text().splitlines()}) == 1

    def agent(self, *args):
        """tmux's word on the agents."""
        return subprocess.run(["tmux", "-S", str(self.home / "private.sock"), *args], text=True, stdout=subprocess.PIPE, check=True).stdout.replace("\u00a0", " ")

    def signal_agent(self, what):
        panes = self.agent("list-panes", "-a", "-F", "#{pane_dead} #{pane_pid} #{@mallee_agent}")
        for dead, pid, agent in (line.split(" ") for line in panes.splitlines()):
            if dead == "0" and agent == "claude": os.kill(int(pid), what)


def until(done, what):
    end = time.monotonic() + 16
    while time.monotonic() < end:
        if done(): return
        time.sleep(.05)
    raise AssertionError("never came: " + (what if isinstance(what, str) else what()))


def field(screen):
    """The rows of the message being written."""
    rows = [row.split("│")[-1] for row in screen.splitlines()]
    at = max(i for i, row in enumerate(rows) if row.lstrip().startswith("❯"))
    return "\n".join(row.replace("❯", "").replace("Enter Send", "").strip() for row in rows[at:at + 2])


def steered(root: Path):
    g = Garden(root)
    g.works("work on the beds")
    g.say("work on the fence too")
    # At once: the stop finds it typed in, and claude goes on with it; or still waiting to be, and then it is back in the
    # field, never both (the lock in Session::call_off). Which of them it is, the machine's load decides.
    g.t.keys("Escape")
    def called_off(): return "Cancelled before sending" in g.t.expect("")
    until(lambda: len(g.told()) == 3 or called_off(), lambda: f"the next turn, or its words back; told {g.told()}\n{g.t.expect('')}\n{g.agent('capture-pane', '-pt', '%0')}")
    if len(g.told()) == 2:
        until(lambda: "work on the fence too" in field(g.t.expect("")), lambda: "its words in the field\n" + g.t.expect(""))
        until(lambda: "Interrupted" in g.agent("capture-pane", "-pt", "%0"), "the first turn's end")
        assert len(g.told()) == 2, g.told()
        g.t.keys("Enter")
        until(lambda: len(g.told()) == 3, lambda: f"the words sent again; told {g.told()}\n{g.t.expect('')}")
    for _ in range(20):
        screen = g.t.expect("work on the fence too")
        assert "Interrupted" not in screen.splitlines()[-1], screen
        time.sleep(.1)
    assert "Esc stop" in screen, screen
    # That one stopped as well: nothing is left to go on with. A Stop within 3 s of the one before is refused (FRESH in
    # src/acts.rs); the looks above took 2 s of them.
    time.sleep(1.5)
    g.t.keys("Escape")
    g.t.expect("Interrupted")
    g.say("paint it green")
    g.tells("Plant the peas", "work on the beds", "work on the fence too", "paint it green")
    print("PASS  claude stopped goes on with the message that steered it, shown as sent, and each arrives once")


def esc(root: Path):
    g = Garden(root)
    # At rest, with nothing typed and with words in the field.
    g.t.keys("Escape")
    time.sleep(.5)
    g.say("please add corn")
    g.tells("Plant the peas", "please add corn")
    g.t.expect("Done: please add corn")
    g.t.keys("-l", "fix the beds")
    g.t.expect("fix the beds")
    g.t.keys("Escape")
    time.sleep(.5)
    g.say(" and weeds in the corn")
    g.t.expect("Done: fix the beds and weeds in the corn")
    # Back through the thread, then a message.
    g.t.keys("Up", "Up", "Down")
    g.say("do the beds again")
    g.t.expect("Done: do the beds again")
    # One Esc to stop, one more after it.
    g.works("work on the beds")
    g.t.keys("Escape")
    g.t.expect("Interrupted")
    g.t.keys("Escape")
    time.sleep(.5)
    g.say("go on then")
    g.tells("Plant the peas", "please add corn", "fix the beds and weeds in the corn", "do the beds again", "work on the beds", "go on then")
    # Vim's keys, asked for, say so in the box.
    subprocess.run([Path(sys.argv[1]).resolve(), "layout", "set", "vim-keys", "true"], env=environment(g.home), check=True, capture_output=True)
    until(lambda: (g.t.keys("Escape"), time.sleep(.5), "NORMAL" in field(g.t.expect("")))[-1], "the mode in the box")
    g.t.keys("i")
    g.say("and water")
    g.t.expect("Done: and water")
    print("PASS  what is typed after Esc is sent whole, and vim's keys are a setting that shows in the box")


def shell(root: Path):
    g = Garden(root)
    def typed(name, back, *keys):
        g.t.keys(*keys)
        g.t.expect(back)
        g.t.keys("-l", f"touch {name}; echo -n 'it is; '")
        g.t.keys("Left", "Right", "Enter")
        until((g.repo / name).exists, name)
    g.t.keys("-l", "unsent words")
    g.t.expect("unsent words")
    typed("beside", "‹ Back  F12", "C-q", "T")
    screen = g.t.expect("unsent words")
    assert "touch beside" in screen and "Plant the peas" in screen, screen
    # F12, or a click on the thread, and the keys are the thread's; a click on the shell, and they are its own.
    g.t.keys("F12")
    g.t.expect("shell · ", absent="‹ Back")
    g.t.keys("-l", " and more")
    g.t.expect("unsent words and more")
    g.t.click("touch beside")
    typed("clicked", "‹ Back  F12")
    g.t.click("Done: Plant the peas")
    g.t.expect("shell · ", absent="‹ Back")
    g.t.keys("-l", " still")
    g.t.expect("unsent words and more still")
    # The one beside the thread put away, then no room for one.
    g.t.keys("C-q", "T")
    g.t.expect("unsent words", absent="shell · ")
    g.t.tmux("resize-window", "-t", g.t.target, "-x", "80", "-y", "24")
    time.sleep(.5)
    typed("narrow", "Back to Mallee", "C-q", "T")
    g.t.keys("F12")
    g.t.expect("the terminal is a tab")
    g.t.tmux("resize-window", "-t", g.t.target, "-x", "112", "-y", "32")
    time.sleep(.5)
    typed("tab", "‹ Back  F12", "C-q", "C")
    g.t.keys("F12")
    g.t.expect("unsent words and more still", absent="‹ Back")
    assert g.told() == ["Plant the peas"], g.told()
    print("PASS  a terminal that opens has the keys, beside the thread, with no room there, and as a tab")


def inbox(root: Path):
    g = Garden(root)
    window = lambda: g.t.tmux("display-message", "-p", "-t", "=run1:", "#{window_index}").strip()
    g.t.target = "=run1:"
    first = window()
    g.say("ask which suite")
    g.t.expect("Which suite should I run?")
    g.t.click("New thread")
    until(lambda: window() != first, "the new thread's tab")
    second = window()
    g.t.expect("What should")
    g.t.keys("-l", "words in another thread")
    g.t.expect("words in another thread")
    # The Inbox's way to the one that asks leaves this tab as it was.
    g.t.keys("C-l")
    g.t.expect("Which suite")
    g.t.keys("o")
    until(lambda: window() == first, "the first thread's tab")
    # (tmux turns to the other window before this one is drawn again)
    until(lambda: "words in another thread" in g.t.tmux("capture-pane", "-pt", f"=run1:{second}"), "the words left in the new thread")
    # New thread is that one again, not an empty one.
    g.t.click("New thread")
    until(lambda: window() == second, "the new thread with words")
    assert len(g.t.tmux("list-windows", "-t", "=run1:").splitlines()) == 2
    g.t.expect("words in another thread")
    # A new thread opened besides says where the words are.
    g.t.tmux("new-window", "-t", "=run1:", "-c", str(g.repo), str(Path(sys.argv[1]).resolve()), "--here", "--new")
    g.t.expect("What should", absent="words in another")
    g.t.keys("C-z", "d")
    g.t.expect(f"The draft is in another tab · {second}:mallee")
    print("PASS  the Inbox closes behind you, New thread goes to the one with words, and a draft in another tab says where")


def unsent(root: Path):
    g = Garden(root)
    # Mallee killed: the words are in the field again.
    g.t.keys("-l", "water the beans")
    g.t.expect("water the beans")
    time.sleep(.5)
    g.again()
    until(lambda: "water the beans" in field(g.t.expect("")), "the words after a kill")
    # Cleared by ⌃C, and back by ⌃Z D; not by themselves.
    g.t.keys("C-c")
    g.t.expect("brings it back", absent="water the beans")
    g.again()
    time.sleep(1)
    assert "water the beans" not in g.t.expect("Message claude"), g.t.expect("")
    g.t.keys("C-z", "d")
    g.t.expect("water the beans")
    g.t.keys("Enter")
    g.t.expect("Done: water the beans")
    # Sent, and Mallee killed just after: told once, and not in the field to go twice.
    g.say("paint the gate")
    time.sleep(1)
    g.again()
    time.sleep(1)
    assert "paint the gate" not in field(g.t.expect("")), g.t.expect("")
    g.t.expect("Done: paint the gate")
    g.again()
    g.t.expect("Done: paint the gate")
    time.sleep(1)
    assert "paint the gate" not in field(g.t.expect("")), g.t.expect("")
    g.t.keys("C-z", "d")
    g.t.expect("No saved draft here")
    g.tells("Plant the peas", "water the beans", "paint the gate")
    print("PASS  unsent words are in the field again, cleared ones by ⌃Z D, and sent ones never by themselves")


def queued(root: Path):
    g = Garden(root)
    finish = g.home / "finish"
    for i, end in enumerate((("C-d",), ())):
        g.works(f"work on bed {i}")
        g.say(f"then the corn {i}", key="M-Enter")
        g.t.expect("waits")
        time.sleep(.5)
        g.again(*end)
        assert f"then the corn {i}" in g.t.expect("waits")
        # Seen at work, then at rest: it goes by itself.
        g.t.expect("Esc stop")
        finish.touch()
        g.t.expect(f"Done: then the corn {i}", absent="waits")
        finish.unlink()
    # The turn ended while Mallee was away: it waits for a key, and the row says which.
    g.works("work on the fence")
    g.say("then the gate", key="M-Enter")
    g.t.expect("waits")
    time.sleep(.5)
    pid = g.t.tmux("display-message", "-pt", g.t.target, "#{pane_pid}").strip()
    os.kill(int(pid), signal.SIGKILL)
    finish.touch()
    until(lambda: "Done: work on the fence" in g.agent("capture-pane", "-pt", "%0"), "the turn's end")
    g.open()
    screen = g.t.expect("sends · ⌥↑")
    assert "waits" in screen and "then the gate" in screen, screen
    time.sleep(2)
    assert g.told()[-1] == "work on the fence", g.told()
    g.t.keys("Enter")
    g.t.expect("Done: then the gate", absent="waits")
    g.again()
    time.sleep(1)
    assert "waits" not in g.t.expect("Done: then the gate")
    g.tells("Plant the peas", "work on bed 0", "then the corn 0", "work on bed 1", "then the corn 1", "work on the fence", "then the gate")
    print("PASS  queued messages wait again after quitting and after a kill, and each goes once")


def refused(root: Path):
    g = Garden(root)
    g.works("work on the beds")
    for words in ("then the fence", "then the gate"):
        g.say(words, key="M-Enter")
        g.t.expect("waits")
        time.sleep(.5)
    (g.home / "limit").touch()
    (g.home / "finish").touch()
    g.t.expect("You've hit your limit")
    time.sleep(5)
    assert g.told()[-1] == "work on the beds", g.told()
    assert "then the fence" in g.t.expect("waits")
    # The person looked, and sends the first: the next goes by itself again.
    (g.home / "limit").unlink()
    g.t.keys("Enter")
    g.t.expect("Done: then the gate", absent="waits")
    g.tells("Plant the peas", "work on the beds", "then the fence", "then the gate")
    print("PASS  queued messages are not spent on an agent whose turn failed")


# tmux that has no word on the agent from one look after a paste to another (`blind`), its list by turns failing and coming
# empty; at the first of them `play` happens. (Without a control client each look is a tmux of its own.)
BLIND = r"""#!/bin/sh
case " $* " in
  *" -C "*) exit 1;;
  *" paste-buffer "*) "$REAL" "$@"; r=$?; touch "$HOME/pasted"; exit $r;;
  *" list-panes "*) if [ -e "$HOME/pasted" ]; then
      echo x >> "$HOME/looks"; n=$(($(wc -l < "$HOME/looks"))); read from to < "$HOME/blind"
      if [ $n -ge $from ] && [ $n -le $to ]; then
        if [ $n = $from ]; then . "$HOME/play"; fi
        exit $((n % 2))
      fi
    fi;;
esac
exec "$REAL" "$@"
"""


def asked(root: Path):
    """`mallee sub ask` while tmux has no word on the agent, between the paste and the Enter."""
    home, repo, _, agent = prepare(root)
    agent.write_text(CLAUDE)
    agent.chmod(0o700)
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    real, env = shutil.which("tmux"), environment(home)
    def mux(*args): return subprocess.run([real, "-S", str(home / "private.sock"), *args], text=True, capture_output=True, check=True, timeout=10).stdout.strip()
    pane = mux("new-session", "-dPF", "#{pane_id}", "-s", "mallee-plot", "-x", "112", "-y", "32", "-c", str(repo), "env", *(f"{k}={v}" for k, v in env.items()), str(agent))
    for key, value in dict(agent="claude", parent="%99", name="plot", started="1", session="c-plot").items(): mux("set", "-pt", pane, "@mallee_" + key, value)
    until(lambda: "auto mode" in mux("capture-pane", "-pt", pane), "the agent's prompt")
    (home / "bin/tmux").write_text(BLIND)
    (home / "bin/tmux").chmod(0o700)
    def ask(words, blind, play=""):
        for name in ("pasted", "looks"): (home / name).unlink(missing_ok=True)
        (home / "blind").write_text(blind + "\n")
        (home / "play").write_text(play)
        return subprocess.run([Path(sys.argv[1]).resolve(), "sub", "ask", "plot", words], cwd=repo, env=dict(env, REAL=real), text=True, capture_output=True, timeout=60)
    def told(): return [json.loads(line)[1] for line in (home / "told").read_text().splitlines()] if (home / "told").exists() else []
    def screen(): return mux("capture-pane", "-pt", pane)
    went = []
    # At the first look, and at the last one before the Enter.
    for words, blind in (("water the beans\nand then the peas", "1 5"), ("mulch the beds", "2 6")):
        out = ask(words, blind)
        went.append(words)
        assert out.returncode == 0 and "was told" in out.stdout, out
        until(lambda: told() == went, lambda: f"the words; told {told()}")
        assert len((home / "looks").read_text().splitlines()) > int(blind[-1]), "it was never blind"
        until(lambda: "Done: " + words.splitlines()[0] in screen(), "the turn's end")
        time.sleep(1.5)
    # Nothing goes, and the sender hears that: it asks meanwhile, or stays unseen; someone types on after the words, or
    # sends them and begins their own.
    def do(what, more): return f'"$REAL" -S "$MALLEE_MUX_TMUX_SOCKET" {what} -t {pane} {more}\n'
    for words, blind, play, left in (
        ("prune the plums", "1 5", do("set -p", "@mallee_state asks"), "prune the plums"),
        ("rake the path", "1 9999", "", "rake the path"),
        ("sweep the shed", "2 12", do("send-keys", "-l ' and mine'"), "sweep the shed and mine"),
        ("sharpen the spade", "2 12", do("send-keys", "-l '?'"), "sharpen the spade?"),
        ("oil the gate", "2 12", do("send-keys", "Enter") + "sleep .3\n" + do("send-keys", "-l 'half a'"), "❯ half a"),
    ):
        out = ask(words, blind, play)
        if "Enter" in play: went.append(words)
        assert out.returncode and "didn't press Enter" in out.stderr and "Nothing was sent" not in out.stderr, (words, out)
        time.sleep(.6)
        assert left in screen() and told() == went, (words, told(), screen())
        mux("set", "-pt", pane, "@mallee_state", "done")
        mux("send-keys", "-t", pane, "C-u")
        until(lambda: left not in screen(), "an empty box")
        time.sleep(1.5)
    print("PASS  words asked of a sub go once though tmux misses it for a moment; where it asks, stays unseen or someone typed there, no Enter, and the sender is told")


def ends(root: Path):
    g = Garden(root)
    g.works("work on the pond")
    g.say("then the reeds", key="M-Enter")
    g.t.expect("waits")
    g.t.keys("C-x")
    g.t.expect("1 message stays waiting")
    g.t.keys("Up", "Up", "Enter")
    queues = g.home / "config/mallee/terminal-queues"
    until(lambda: all(l.split(" ")[0] == "1" for l in g.agent("list-panes", "-a", "-F", "#{pane_dead} #{@mallee_agent}").splitlines() if l.endswith("claude")), "the agent's end")
    time.sleep(1)
    assert any("then the reeds" in f.read_text() for f in queues.iterdir()), "the queue went with its thread"
    # opened again, though the Mallee it was ended in is still there
    sid = json.loads((g.home / "told").read_text().splitlines()[0])[0]
    t = Terminal(g.home, "later", cwd=g.repo, args=("claude", "--thread", sid))
    assert "then the reeds" in t.expect("waits")
    g.tells("Plant the peas", "work on the pond")
    print("PASS  a thread ended with a message queued keeps it waiting")


def killed(root: Path):
    g = Garden(root)
    finish = g.home / "finish"
    sent = []
    # The turn ends, the message that waited goes, and Mallee is killed somewhere on its way.
    for i, wait in enumerate((.05, .3, .6, .9, 1.3, 2)):
        words = f"then the corn {i}"
        g.works(f"work on bed {i}")
        g.t.expect("Esc stop")
        g.say(words, key="M-Enter")
        g.t.expect("waits")
        time.sleep(.5)
        finish.touch()
        until(lambda: f"Done: work on bed {i}" in g.agent("capture-pane", "-pt", "%0"), "the turn's end")
        time.sleep(wait)
        g.again()
        finish.unlink()
        time.sleep(1.5)
        screen = g.t.expect("")
        if words in g.told():
            sent.append("arrived")
        elif "waits" in screen:
            sent.append("waits")
            assert words in screen and "sends · ⌥↑" in screen, screen
            g.t.keys("Enter")
        elif "Delivery unconfirmed" not in screen:
            # it came while the screen was read
            sent.append("arrived late")
        else:
            # Not known: it is there to choose, and goes by a key alone.
            sent.append("yours")
            g.agent("send-keys", "-t", "%0", "C-u")
            g.t.keys("C-z", "d")
            until(lambda: words in field(g.t.expect("")), "the message that may have gone")
            g.t.expect("check Terminal before sending again")
            g.t.keys("Enter")
        until(lambda: words in g.told(), words)
        g.t.expect(f"Done: {words}")
    g.tells("Plant the peas", *(w for i in range(6) for w in (f"work on bed {i}", f"then the corn {i}")))
    print(f"PASS  a waiting message goes once wherever Mallee is killed on its way ({', '.join(sent)})")


def ended(root: Path):
    g = Garden(root)
    # Dead at rest, then in a turn with a message waiting.
    g.signal_agent(signal.SIGKILL)
    g.t.expect("goes on")
    screen = g.t.expect("Message claude")
    # (beside an empty box Chat keeps its Send, a canvas shows none)
    assert ("Send" in screen) != (os.environ.get("MALLEE_TEST_LAYOUT") == "canvas"), screen
    g.say("water the beans")
    g.t.expect("Done: water the beans")
    g.works("work on the beds")
    g.say("then the corn", key="M-Enter")
    g.t.expect("waits")
    g.signal_agent(signal.SIGKILL)
    g.t.expect("goes on")
    g.say("go on please")
    g.t.expect("Done: then the corn", absent="waits")
    # The same words again are another message, though their turn is in what is read again.
    g.signal_agent(signal.SIGKILL)
    g.t.expect("goes on")
    g.say("go on please")
    until(lambda: g.told().count("go on please") == 2, "the same words again")
    g.t.expect("Message claude")
    # Nothing typed: what waits goes.
    g.works("work on the fence")
    g.say("then the gate", key="M-Enter")
    g.t.expect("waits")
    g.signal_agent(signal.SIGKILL)
    g.t.expect("sends · ⌥↑")
    g.t.keys("Enter")
    g.t.expect("Done: then the gate", absent="waits")
    g.tells("Plant the peas", "water the beans", "work on the beds", "go on please", "then the corn", "go on please", "work on the fence", "then the gate")
    print("PASS  a message to an agent that ended takes the conversation up again, what waited after it, each once")


def comment(root: Path):
    g = Garden(root)
    (g.repo / "seeds.txt").write_text("peas\nrunner beans\ncorn\n")
    def review():
        g.t.keys("C-r")
        return g.t.expect("READ NEXT")
    review()
    g.t.keys("Enter")
    g.t.expect("runner beans")
    time.sleep(.5)
    g.t.keys("j", "c")
    time.sleep(.3)
    g.t.keys("-l", "why corn")
    g.t.expect("why corn")
    time.sleep(.5)
    g.again()
    # its tab is in front again
    g.t.expect("Unsent comment on seeds.txt:")
    g.t.keys("Enter")
    g.t.expect("runner beans")
    time.sleep(.5)
    g.t.keys("j", "c")
    g.t.expect("why corn")
    g.t.keys("-l", " here")
    g.t.expect("why corn here")
    g.t.keys("Enter")
    g.t.expect("1 open")
    # Put aside by Esc, it is still there when the review is moved through and opened again.
    g.t.keys("k", "c")
    time.sleep(.3)
    g.t.keys("-l", "and the peas")
    g.t.expect("and the peas")
    g.t.keys("Escape")
    # (read together, Esc and a letter are Alt with it)
    time.sleep(.5)
    g.t.keys("j")
    g.t.expect("Unsent comment on seeds.txt:")
    g.again()
    g.t.expect("Unsent comment on seeds.txt:")
    g.t.keys("Enter")
    time.sleep(.5)
    g.t.keys("k", "c")
    g.t.expect("and the peas")
    g.t.keys("Enter")
    g.t.expect("2 open")
    # A reply put aside is there for its finding alone.
    g.t.keys("p")
    time.sleep(.3)
    g.t.keys("-l", "as the soup needs it")
    g.t.expect("as the soup needs it")
    g.t.keys("Escape")
    g.t.expect("Unsent reply on seeds.txt:")
    time.sleep(.5)
    g.again()
    g.t.expect("Unsent reply on seeds.txt:")
    g.t.keys("Enter")
    time.sleep(.5)
    g.t.keys("k", "p")
    g.t.expect("as the soup needs it")
    g.t.keys("Enter")
    time.sleep(1)
    assert "Unsent" not in g.t.expect("as the soup needs it"), g.t.expect("")
    # Filed, it is offered no more.
    time.sleep(.5)
    g.again()
    time.sleep(1)
    assert "Unsent comment" not in g.t.expect("2 open"), g.t.expect("")
    print("PASS  a half-written review comment is offered when the review opens again, and no more once filed")


def search(root: Path):
    g = Garden(root)
    # From a file's tab, and from a diff: the words are looked for, not taken as commands.
    (g.repo / "seeds.txt").write_text("peas\nrunner beans\n")
    for keys, shown in ((("C-q", "g"), "seeds.txt"), (("C-r",), "READ NEXT")):
        g.t.keys(*keys)
        g.t.expect(shown)
        time.sleep(.5)
        g.t.keys("C-k")
        time.sleep(.3)
        g.t.keys("-l", "peas")
        g.t.expect("Plant the peas")
        g.t.keys("Escape")
        time.sleep(.5)
        g.t.keys("Escape")
        g.t.expect("Message claude", absent="runner beans" if shown == "seeds.txt" else shown)
    assert g.told() == ["Plant the peas"], g.told()
    print("PASS  ⌃K looks from a file and from a diff")


def panel(root: Path):
    g = Garden(root)
    g.t.keys("-l", "hello")
    g.t.expect("hello")
    g.t.click("◨")
    g.t.expect("Changes")
    g.t.keys("-l", " there")
    g.t.expect("hello there")
    g.t.click("◨")
    g.t.keys("-l", " again")
    g.t.keys("Enter")
    g.t.expect("Done: hello there again")
    g.tells("Plant the peas", "hello there again")
    print("PASS  the panel button leaves what is typed in the field")


def new_file(root: Path):
    g = Garden(root)
    (g.repo / "compost.md").write_text("leaves\n")
    g.t.keys("-l", "read @comp")
    g.t.expect("compost.md")
    g.t.keys("Enter")
    g.t.expect("@compost.md")
    print("PASS  @ offers a file made since")


def number(root: Path):
    g = Garden(root)
    def unsent(): return "Chosen" not in g.t.expect("")
    g.say("ask which suite")
    g.t.expect("Type something")
    time.sleep(1)  # (a choice counts once the question has stood there for 0.7 s)
    # It could begin words of your own: marked, and sent by Enter.
    g.t.keys("2")
    g.t.expect("❯ 2  Integration")
    time.sleep(.5)
    assert unsent()
    g.t.keys("Enter")
    # At once, while the answer is still on its way: it waits in the message box.
    g.say("ask again", key="End")
    g.t.expect("Chosen 2", absent="Type something")
    g.t.expect("ask again")
    g.t.keys("Enter")
    g.t.expect("Type something")
    time.sleep(1)
    # The number of words of your own is none of them.
    g.t.keys("-l", "3ten minutes")
    g.t.expect("› ten minutes")
    assert "Chosen 1" not in g.t.expect("")
    g.t.keys("Escape")
    g.t.expect("Resume typed answer")
    # With words begun a number is a choice as ever, and they don't go with it.
    g.t.keys("1", "Enter")
    g.t.expect("Chosen 1", absent="Type something")
    g.t.expect("Message claude")
    g.say("ask a third time")
    g.t.expect("Type something")
    time.sleep(1)
    # A number typed on at once begins your words; a space is a character too.
    g.t.keys("-l", "2 beds")
    g.t.expect("2 beds")
    g.t.keys(*["BSpace"] * 6, "Escape")
    g.t.expect("Type something", absent="2 beds")
    # Pasted is not typed on, digits or not: the number before it only chose.
    g.t.keys("3")
    g.t.paste("2026-12-22")
    g.t.expect("› 2026-12-22")
    g.t.keys(*["BSpace"] * 10, "Escape")
    g.t.expect("Type something", absent="2026-12-22")
    # The same from the Inbox; a click is the choice.
    for typed in (True, False):
        g.t.keys("C-l")
        g.t.expect("something else…")
        time.sleep(1)  # (a choice counts once the question has stood there for 0.7 s)
        before = len(answers(g))
        if typed: g.t.keys("2")
        else: g.t.click("Integration")
        g.t.expect("Send “Integration”")
        time.sleep(.5)
        assert len(answers(g)) == before
        g.t.keys("Enter")
        until(lambda: answers(g)[before:] == ["Chosen 2"], "the answer from the Inbox")
        g.t.keys("Escape")
        g.t.expect("Message claude")
        g.say("ask once more")
        g.t.expect("Type something")
    # "Confirm before sending" is the same there.
    subprocess.run([Path(sys.argv[1]).resolve(), "layout", "set", "questions.confirm", "true"], env=environment(g.home), check=True, capture_output=True)
    time.sleep(1.5)
    before = len(answers(g))
    g.t.keys("1")
    time.sleep(1)
    assert len(answers(g)) == before
    g.t.keys("Enter")
    until(lambda: answers(g)[before:] == ["Chosen 1"], "the answer")
    print("PASS  a number marks a choice where it could begin your own words, in the thread and in the Inbox")


def answers(g):
    """What the agent said was chosen. Whole lines only: the agent may be halfway through writing one."""
    logs = (g.home / ".claude/projects").rglob("*.jsonl")
    texts = [c.get("text", "") for log in logs for line in log.read_text().split("\n")[:-1] for c in json.loads(line)["message"]["content"] if isinstance(c, dict)]
    return [t for t in texts if t.startswith("Chosen")]


CHECKS = [steered, esc, shell, inbox, unsent, queued, refused, asked, ends, killed, ended, comment, search, panel, new_file, number]

if __name__ == "__main__":
    ends_cleanly()

    def run_check(check):
        # (a shell that ends can still write its history while the folder goes)
        with tempfile.TemporaryDirectory(prefix="mw-", dir="/tmp", ignore_cleanup_errors=True) as directory:
            root = Path(directory).resolve()
            try:
                check(root)
            except BaseException:
                for sock, target in ((root / "mux", "run1"), (root / "home/private.sock", "%0")):
                    print(subprocess.run(["tmux", "-S", str(sock), "capture-pane", "-pt", target], capture_output=True, text=True).stdout.rstrip())
                for f in (root / "home/config/mallee/terminal-drafts").glob("*"): print(f.name, f.read_text())
                print(subprocess.run(["tmux", "-S", str(root / "home/private.sock"), "list-panes", "-a", "-F", "#{pane_id} #{@mallee_conv}"], capture_output=True, text=True).stdout)
                raise
            finally:
                end_servers(root)

    checks = [check for check in CHECKS if not sys.argv[2:] or check.__name__ in sys.argv[2:]]
    if not run_all(partial(run_check, check) for check in checks):
        sys.exit(1)
