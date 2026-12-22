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
AGENT = r'''#!/usr/bin/env python3
import json, os, re, subprocess, sys, termios, tty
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
        print(json.dumps(dict(type=role, cwd=cwd, sessionId=cid, message=dict(role=role, model="opus", content=content))), file=out)
tag("session", cid)
tag("state", "done")
prompt()
for words in sys.stdin:
    words = words.strip()
    if not words: continue
    with (home / (cid + ".input")).open("a") as log: print(words, file=log)
    write("user", [dict(type="text", text=words)])
    if words == "work":
        tag("state", "busy")
        print("\033[2J\033[H✻ Thinking… (1s)\n──────────\n❯ \n──────────\n? for shortcuts", flush=True)
        continue
    if words.startswith("run "):
        command = words[4:] + "\nsecond line " + "x" * 200
        write("assistant", [dict(type="tool_use", id="t1", name="Bash", input=dict(command=command))])
        previous = termios.tcgetattr(0)
        tty.setcbreak(0)
        tag("permission", words)
        tag("state", "asks")
        print("\033[2J\033[H Bash command\n\n   " + command.splitlines()[0] + "\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. Yes, and don't ask again\n   3. No\n\n Esc to cancel", flush=True)
        with (home / (cid + ".keys")).open("ab", buffering=0) as keys: keys.write(os.read(0, 1))
        termios.tcsetattr(0, termios.TCSANOW, previous)
        write("user", [dict(type="tool_result", tool_use_id="t1", content="ok")])
    write("assistant", [dict(type="text", text="Reply to " + words)])
    tag("state", "done")
    prompt()
'''


class Phone:
    def __init__(self, home):
        self.child = subprocess.Popen([binary, "connect", "--koala", "--sessions"], cwd=home, env=tui_terminal.environment(home),
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.rows, self.events, self.n = queue.Queue(), [], 10

        def read():
            for row in self.child.stdout: self.rows.put(json.loads(row))
            self.rows.put(None)

        threading.Thread(target=read, daemon=True).start()
        self.hello = self.until(lambda r: "connect" in r)

    def until(self, condition, wait=20):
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

    def home(self, condition):
        """The list once it holds, as last told or as it comes."""
        last = next((r for r in reversed(self.events) if r.get("event") == "home"), None)
        ok = lambda r: r.get("event") == "home" and condition(r)
        return last if last and ok(last) else self.until(ok)

    def close(self):
        self.child.stdin.close()
        self.child.wait(timeout=8)


def row(home, title):
    return next((t for t in home["threads"] if t["title"] == title), None)


def machine(home, name):
    return next(m for m in home["machines"] if m["name"] == name)


def wait_for(condition, what):
    end = time.monotonic() + 15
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
        (h / ".local/bin/mallee").symlink_to(binary)
    old = root / "old"
    old.mkdir()
    ssh = home / "bin/ssh"
    ssh.write_text(f'''#!/bin/sh
while [ "$1" = -o ]; do shift 2; done
target=$1; shift; [ "$1" = -- ] && shift
case $target in
box) [ -e {root}/box-away ] && {{ echo "no route to host" >&2; exit 255; }}
  exec env HOME={box} XDG_CONFIG_HOME={box}/config XDG_DATA_HOME={box}/data MALLEE_MUX_TMUX_SOCKET={box}/private.sock TMUX_TMPDIR={box} PATH={box}/bin:$PATH sh -c "cd {box}; $*";;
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


def agent(home, cwd, *said, **tags):
    """A fake agent as mallee starts one, in the tmux session it keeps for the folder, told these words."""
    hash = 5381
    for b in str(cwd).encode(): hash = (hash * 33 & 0xffffffff) ^ b
    session = "mallee-" + "".join(c if c.isalnum() or c == "-" else "-" for c in Path(cwd).name) + f"-{hash & 0xffffff:06x}"
    has = subprocess.run(["tmux", "-S", str(home / "private.sock"), "has-session", "-t", "=" + session], capture_output=True).returncode == 0
    where = ["new-window", "-t", session + ":"] if has else ["new-session", "-s", session, "-x", "120", "-y", "40"]
    pane = mux(home, *where, "-dP", "-F", "#{pane_id}", "-c", str(cwd), str(home / "bin/claude"))
    for key, value in dict(started="1", space=session, agent="claude", **tags).items(): mux(home, "set", "-p", "-t", pane, "@mallee_" + key, value)
    mux(home, "set", "-t", session, "@mallee", "1")
    mux(home, "set", "-p", "-t", pane, "@mallee", "1")
    wait_for(lambda: "❯" in mux(home, "capture-pane", "-pt", pane), "the agent did not start")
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
    assert phone.hello["home"] == 1 and host and host != "this Mac"
    time.sleep(3)
    while not phone.rows.empty(): phone.events.append(phone.rows.get())
    assert not any(r.get("event") == "home" for r in phone.events), "nothing is told before it is asked for"
    assert phone.ask("watch")["result"] is True
    seen = phone.home(lambda h: all(row(h, t) for t in ("Fix the till", "work", "Test the cart", "Plan the week")))
    till, cart, tests, koala = (row(seen, t) for t in ("Fix the till", "work", "Test the cart", "Plan the week"))
    assert (till["state"], till["project"], till["worktree"], till["branch"], till["machine"]) == ("unread", "garden", "", "main", host), till
    assert (cart["state"], cart["worktree"], cart["helpers"]) == ("working", "cart", 1), cart
    assert (tests["state"], tests["parent"], tests["name"], tests["asks"]) == ("asks", cart["thread"], "cart-tests", "Bash command · make test · Do you want to proceed?"), tests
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


def exercise(root):
    home, repo, box = prepare(root)
    phone, panes = home_part(home, repo, box)
    phone.close()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="ph-", dir="/tmp") as temp:
        root = Path(temp).resolve()
        try: exercise(root)
        finally:
            for socket in [*root.glob("*/tmux-*/*"), root / "mux", root / "home/private.sock", root / "box/private.sock"]:
                if socket.is_socket(): subprocess.run(["tmux", "-S", str(socket), "kill-server"], capture_output=True)
