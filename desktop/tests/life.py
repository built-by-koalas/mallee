"""Private home and tmux server with a scripted claude that keeps a transcript, for tests of a thread's whole life."""
import os
from pathlib import Path
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tests"))
from tui_terminal import ends_cleanly, environment, isolated, prepare


def run(root):
    home, repo, config, agent = prepare(root)
    (home / "bin/tmux").symlink_to(shutil.which("tmux"))
    (config / "projects").write_text(f"{repo}\n")
    env = environment(home)
    env.update(PATH=f"{home}/bin:/usr/bin:/bin", TMUX_TMPDIR=str(root), MALLEE_MUX="tmux",
               MALLEE_DESKTOP_FIXTURE=str(repo))
    # Words with "long" in them are worked on until $HOME/finish is there; what is said meanwhile waits in its memory.
    # $HOME/told has a line for each message its turn began with. Escape or ^C ends a turn, as claude's own does.
    agent.write_text("#!" + sys.executable + "\n" + r'''import json, os, re, select, subprocess, sys, time, tty, uuid
from pathlib import Path
home, cwd = Path(os.environ["HOME"]), os.getcwd()
if "--version" in sys.argv: print("2.1.0 (Claude Code)"); sys.exit()
def opt(*names): return next((sys.argv[sys.argv.index(n) + 1] for n in names if n in sys.argv[:-1]), None)
sid = opt("--session-id", "--resume", "-r") or str(uuid.uuid4())
folder = home / ".claude/projects" / "".join(c if c.isascii() and c.isalnum() else "-" for c in cwd)
folder.mkdir(parents=True, exist_ok=True)
if "TMUX_PANE" not in os.environ:  # on another machine
    with (home / "argv").open("a") as f: f.write(json.dumps(sys.argv[1:]) + "\n")
    if "--resume" in sys.argv and not (folder / f"{sid}.jsonl").exists():
        print("Welcome to box", flush=True); time.sleep(2); print("No conversation found with session ID"); sys.exit(1)
    if "--resume" in sys.argv and (home / "slow").exists():
        print("Welcome to box", flush=True)
        while (home / "slow").exists(): time.sleep(.05)
elif "--resume" in sys.argv:
    while (home / "late").exists(): time.sleep(.05)  # slow to come up again
def tag(k, v):
    if "TMUX_PANE" not in os.environ: return  # on another machine no hook of its reaches this one
    subprocess.run(["tmux", "-S", os.environ["MALLEE_MUX_TMUX_SOCKET"], "set-option", "-pt", os.environ["TMUX_PANE"], "@mallee_" + k, v])
def keep(role, text):
    now = time.time()
    at = time.strftime("%Y-%m-%dT%H:%M:%S.", time.gmtime(now)) + f"{int(now * 1000) % 1000:03}Z"
    with (folder / f"{sid}.jsonl").open("a") as f:
        f.write(json.dumps({"type": role, "uuid": str(uuid.uuid4()), "message": {"role": role, "content": text}, "cwd": cwd, "sessionId": sid, "timestamp": at}) + "\n")
def hook(event, **more):
    for group in json.loads(opt("--settings") or "{}").get("hooks", {}).get(event, []):
        for h in group["hooks"]: subprocess.run(["sh", "-c", h["command"]], input=json.dumps({"session_id": sid, **more}).encode())
def draw(s): os.write(1, ("\033[2J\033[H" + s).encode())
until, waiting, held = None, [], b""
def start(text):
    global until, sid
    if text == "/clear":
        sid = str(uuid.uuid4()); hook("SessionStart"); draw("? for shortcuts\r\n❯ ")
        with (home / "told").open("a") as f: f.write(json.dumps(text) + "\n")
        return
    hook("UserPromptSubmit", prompt=text)
    tag("state", "busy")  # as its hook does, before the turn is anywhere to be seen
    with (home / "told").open("a") as f: f.write(json.dumps(text) + "\n")
    keep("user", text)
    if "plan" in text:
        plan = home / ".claude/plans/plan-for-review.md"
        plan.parent.mkdir(exist_ok=True)
        plan.write_text("# Save plan\n\n- Keep the lock brief\n- Rename last\n")
        keep("assistant", [{"type": "tool_use", "id": "call_plan", "name": "Write", "input": {"file_path": str(plan), "content": "# Plan"}}])
    draw("✻ Working… (esc to interrupt)\r\n\r\n❯ ")
    until = float("inf") if "long" in text else time.time() + .3
def rest(said):
    global until
    until = None
    keep(*said); tag("state", "done"); draw("? for shortcuts\r\n❯ ")
    if waiting: start(waiting.pop(0))
tty.setraw(0); os.write(1, b"\033[?2004h"); tag("session", sid); hook("SessionStart"); draw("? for shortcuts\r\n❯ ")
if "--" in sys.argv: start(sys.argv[-1])
while True:
    if until and (time.time() > until or (home / "finish").exists()):
        rest(("assistant", "Done.")); (home / "finish").unlink(missing_ok=True)
    if not select.select([0], [], [], .02)[0]:
        if held == b"\x1b":
            held = b""
            if until: rest(("user", "[Request interrupted by user]"))
        continue
    b = os.read(0, 65536)
    if not b: break
    with (home / "typed").open("ab") as f: f.write(b)
    if (home / "deaf").exists(): continue  # up, and what is typed goes nowhere
    if b == b"\x03": b, held = b"\x1b", b""
    held += b
    # Each message by itself, however many came in one read: a paste may have line ends of its own.
    while m := re.match(rb"((?:\x1b\[200~.*?\x1b\[201~|\x1b(?!\[200~)|[^\r\x1b])*)\r", held, re.S):
        held = held[m.end():]
        text = re.sub(rb"\x1b\[20[01]~", b"", m[1]).decode().replace("\r", "\n").strip().lstrip("\x15\x1b")
        if text: (waiting.append if until else start)(text)
''')
    agent.chmod(0o700)
    # "box" is a machine behind this ssh, with a home of its own; while $BOX/away is there it can't be reached.
    box = root / "box"
    (box / "shop").mkdir(parents=True)
    (box / ".bash_profile").write_text(f"PATH={home}/bin:/usr/bin:/bin\n")
    env.update(BOX=str(box))
    ssh = home / "bin/ssh"
    ssh.write_text('''#!/bin/bash
while [ $# -gt 0 ]; do case "$1" in -o) shift 2;; -O) exit 255;; -*) shift;; *) shift; break;; esac; done
[ "$1" = -- ] && shift
if [ -e "$BOX/away" ]; then echo "ssh: connect to host box port 22: Connection timed out" >&2; exit 255; fi
[ -e "$BOX/drops" ] && case "$*" in *"mallee-own running"*) exit 255;; esac  # lost while it is looked up
cd "$BOX"; exec env -i HOME="$BOX" SHELL=/bin/bash TERM=xterm LANG=C.UTF-8 PATH=/usr/bin:/bin sh -c "$*"
''')
    ssh.chmod(0o700)
    subprocess.run([sys.argv[1], "--exact", sys.argv[2], "--nocapture"], env=env, cwd=repo, timeout=120, check=True)


ends_cleanly()
isolated(run)
