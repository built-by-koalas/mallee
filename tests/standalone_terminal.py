"""Run with python3 tests/standalone_terminal.py /path/to/mallee. No user tmux server or live agents."""
from concurrent.futures import ThreadPoolExecutor
from functools import partial
import json
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from run_all import run_all
from tui_terminal import BIN, Terminal, ends_cleanly, environment, isolated, prepare


def named_subs(root):
    home, repo, _, agent = prepare(root)
    agent.write_text('#!/bin/sh\necho "ready $TMUX_PANE"\necho "? for shortcuts"\nwhile read line; do echo "$line" >> "$HOME/$TMUX_PANE"; done\n')
    agent.chmod(0o700)
    env = dict(environment(home), TMUX_TMPDIR=str(root))

    def sub(*args, ok=True, cwd=repo):
        run = subprocess.run([BIN, "sub", *args], cwd=cwd, env=env, capture_output=True, text=True, timeout=15)
        assert (run.returncode == 0) == ok, run
        return run.stdout if ok else run.stderr

    def listed():
        return {p["name"]: p["id"] for p in json.loads(sub("list", "--json"))}

    with ThreadPoolExecutor(2) as pool:
        list(pool.map(lambda _: sub("start", "claude", "--new", "Test relay"), range(2)))
    names = listed()
    assert set(names) == {"test-relay", "test-relay-2"}, names
    sid = names["test-relay-2"]
    pane = "%" + sid[1:]
    assert sid.startswith("s") and pane in sub("screen", sid) == sub("screen", "test-relay-2")
    assert "taken" in sub("start", "claude", "--name", "test-relay", "Another", ok=False)
    assert "taken" in sub("rename", sid, "test-relay", ok=False)
    sub("stop", "test-relay")
    assert listed() == {"test-relay-2": sid}
    sub("rename", sid, "tab")  # a word in tmux, an address in hc
    assert listed() == {"tab": sid}
    sub("rename", sid, "retry")
    assert listed() == {"retry": sid}
    sub("ask", "test-relay-2", "wrong", ok=False)
    assert "mallee sub wait retry" in sub("ask", "retry", "by-name", cwd=root)
    assert "mallee sub wait retry" in sub("ask", sid, "by-id")
    log = home / pane
    wait_for(lambda: log.read_text().splitlines() if log.exists() else [], ["Test relay", "by-name", "by-id"])
    assert sub("wait", sid, "retry", "--timeout", "0").count("still") == 1
    (home / "bin/pi").write_text(agent.read_text())
    sub("start", "pi", "--name", "search-pi", "Check retry")
    assert "taken" in sub("start", "claude,pi", "--name", "search", "Check retry", ok=False)
    sub("start", "claude,claude", "--name", "repeat", "Check retry", ok=False)
    sub("start", "claude,pi", "--name", "broken", "--headless", "Check retry", ok=False)
    assert set(listed()) == {"retry", "search-pi"}, listed()
    other = listed()["search-pi"]
    assert "search-pi" in sub("pass", sid, "search-pi", "Do the review")
    sub("interrupt", other)
    sub("stop", other)
    env["TMUX_PANE"] = pane
    started = sub("start", "claude,pi", "--name", "save", "Check retry")
    assert "save-claude claude started" in started and "save-pi pi started" in started
    assert all(p["parent"] == sid for p in json.loads(sub("list", "--json")))
    del env["TMUX_PANE"]
    assert set(listed()) == {"retry", "save-claude", "save-pi"}
    assert sub("list", "--all").count("(under retry)") == 2
    sub("board", "add", "Coverage")
    # A pane that predates names has just a task. Reassignment must pin its alias.
    subprocess.run(["tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"], "set-option", "-pu", "-t", pane, "@mallee_name"], env=env, check=True)
    old = "test-relay-" + sid[1:]
    assert listed()[old] == sid
    sub("board", "give", "1", old)
    assert listed()[old] == sid
    sub("rename", old, "coverage")
    assert "coverage claude" in sub("board")
    assert json.loads((repo / ".mallee-board.json").read_text())[0]["by"] == sid
    sub("stop", sid)
    sub("start", "claude,claude", "--headless", "Review")
    peers = listed()
    first, second = (home / ("%" + peers[name][1:]) for name in ("review-claude", "review-claude-2"))
    sub("ask", "review-claude", "First only")
    sub("ask", peers["review-claude-2"], "Second only")
    wait_for(lambda: first.exists() and "First only" in first.read_text(), True)
    wait_for(lambda: second.exists() and "Second only" in second.read_text(), True)
    assert "First only" not in second.read_text() and "Second only" not in first.read_text()
    print("PASS  concurrent names, ID aliases, rename, ask, wait, nested compare, board and stop")


def named_tabs(root):
    home, repo, _, agent = prepare(root)
    folder = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(repo))
    folder.mkdir(parents=True)
    session = "a1b2c3d4-search"
    (folder / (session + ".jsonl")).write_text(json.dumps({
        "type": "user", "sessionId": session, "cwd": str(repo), "timestamp": "2026-01-01T00:00:00Z",
        "message": {"role": "user", "content": "Check search"},
    }) + "\n")
    agent.write_text(r'''#!/bin/sh
if test "$1" = "-p"; then cat >/dev/null; echo "Carry on"; exit; fi
if test -f "$HOME/main"; then
    # as its hook does: the question is named, else `sub answer` leaves it to its terminal
    was=$(tmux -S "$MALLEE_MUX_TMUX_SOCKET" show-options -pqv -t "$TMUX_PANE" @mallee_state)
    tmux -S "$MALLEE_MUX_TMUX_SOCKET" set-option -p -t "$TMUX_PANE" @mallee_permission one \; set-option -p -t "$TMUX_PANE" @mallee_state asks
    printf 'Which cases?\n❯ 1. Empty queries\n  2. All filters\nEnter to select · ↑/↓ to navigate · Esc to cancel\n'
    read choice
    tmux -S "$MALLEE_MUX_TMUX_SOCKET" set-option -p -t "$TMUX_PANE" @mallee_state "$was"
    printf '\033[2J\033[H────────\n❯ \n────────\n? for shortcuts\n'
else
    echo "$TMUX_PANE" > "$HOME/main"
    tmux -S "$MALLEE_MUX_TMUX_SOCKET" set-option -p -t "$TMUX_PANE" @mallee_state busy
    printf '? for shortcuts\n❯ \n'
fi
read line
sleep 60
''')
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo, args=("claude", "--thread", session))
    t.expect("Check search")
    wait_for(lambda: (home / "main").exists() and (home / "main").read_text().startswith("%"), True)
    env = dict(environment(home), TMUX_PANE=(home / "main").read_text().strip())
    # A coordinator can assign tasks from a separate project.
    project = root / "project"
    project.mkdir()

    def sub(*args, cwd=project, pane=env["TMUX_PANE"]):
        return subprocess.check_output([BIN, "sub", *args], env=dict(env, TMUX_PANE=pane), cwd=cwd, text=True, timeout=15)

    def tag(pane, key):
        return subprocess.check_output(["tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"], "display", "-pt", pane,
                                        "#{@mallee_" + key + "}"], env=env, text=True).strip()

    wait_for(lambda: tag(env["TMUX_PANE"], "conv"), session)
    sub("start", "claude", "--name", "search-tests", "Review cases")
    t.expect("search-tests")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "18")
    t.expect("search-tests asks")
    t.keys("C-s")
    t.expect("agents  2")
    t.keys("2")
    t.expect("Empty queries", absent="agents  2")
    name = "search-audit-123"
    sub("rename", "search-tests", name)
    screen = t.expect(name + " asks", absent="search-tests")
    assert name in screen.splitlines()[0] and screen.count("Which cases?") == 1, screen
    assert "Check search" not in screen, screen
    t.keys("C-s")
    assert name in t.expect("agents  2").splitlines()[4].split("│")[-1]
    print("PASS  live rename in the sidebar, 46-column header, question and drawer")
    t.keys("Escape")
    t.expect("Which cases?", absent="agents  2")
    ask = re.search(r"--ask (\w+)", sub("read", name))[1]
    sub("answer", name, "--ask", ask, "1")
    t.expect(name, absent="Which cases?")
    old, = json.loads(sub("list", "--json"))
    sub("board", "add", "Review findings", cwd=repo)
    sub("board", "take", "1", cwd=repo, pane="%" + old["id"][1:])
    sub("board", "add", "Review cases")
    sub("board", "give", "1", name)
    (home / "bin/codex").write_text(r'''#!/bin/sh
echo "$TMUX_PANE" > "$HOME/replacement"
while ! test -f "$HOME/ready"; do sleep .05; done
echo "? for shortcuts"
state() { tmux -S "$MALLEE_MUX_TMUX_SOCKET" set-option -p -t "$TMUX_PANE" @mallee_state "$1"; }
# as its hooks do: a turn begins with the message, and ends
while read line; do state busy; echo "$line" >> "$HOME/codex.log"; (sleep 2; state done) & done
''')
    # What the board just gave it isn't begun yet: for 3 seconds the program refuses to close it for another.
    time.sleep(3.2)
    t.keys("/harness codex", "Enter")
    t.expect("starts with what")
    t.keys("Continue now", "Enter")
    # A pending helper must be invisible both to phone discovery and to sub commands.
    replacement = home / "replacement"
    wait_for(lambda: replacement.exists() and replacement.read_text().startswith("%"), True)
    pending = replacement.read_text().strip()
    wait_for(lambda: tag(pending, "agent"), "codex")
    assert tag(pending, "parent")
    assert [p["id"] for p in json.loads(sub("list", "--all", "--json"))] == [old["id"]]
    (home / "ready").touch()
    log = home / "codex.log"
    wait_for(lambda: log.exists() and "Continue now" in log.read_text(), True)
    # The old one stays until the new one's hook says that it has the message.
    wait_for(lambda: [p["agent"] for p in json.loads(sub("list", "--json"))], ["codex"])
    row, = json.loads(sub("list", "--json"))
    assert (row["name"], row["agent"], row["task"]) == (name, "codex", "Review cases"), row
    for folder in (repo, project):
        task, = json.loads((folder / ".mallee-board.json").read_text())
        assert old["id"] != row["id"] == task["by"] and task["pid"] and name + " codex" in sub("board", cwd=folder), task
    wait_for(lambda: tag("%" + row["id"][1:], "state"), "done")
    sub("ask", name, "Still here")
    wait_for(lambda: "Still here" in log.read_text(), True)
    t.expect(name)
    print("PASS  /harness keeps the renamed child, both boards and delivery under the same parent")


def failed_sub(root):
    home, repo, _, claude = prepare(root)
    for agent, flags in ((claude, []), (claude, ["--headless"]), (home / "bin/codex", [])):
        # Claude fails after a banner. Codex fails while Mallee checks for a late question.
        banner = "starting" if agent == claude else "? for shortcuts"
        agent.write_text(f'#!/bin/sh\necho "{banner}"\nsleep 1\nexit 23\n')
        agent.chmod(0o700)
        result = subprocess.run([BIN, "sub", "start", agent.name, *flags, "task"], cwd=repo, env=environment(home),
                                capture_output=True, text=True, timeout=10)
        assert result.returncode and "ended as it started" in result.stderr, result
        assert "started on its task" not in result.stdout, result
    print("PASS  failed starts, headless and typed")


def asked_at_once(root):
    """A codex that asks the moment it is told may have its task: it is said so, and not kept to be told twice."""
    home, repo, _, _ = prepare(root)
    agent = home / "bin/codex"
    agent.write_text(r'''#!/bin/sh
echo "$TMUX_PANE" > "$HOME/pane"
echo "? for shortcuts"
read line; echo "$line" >> "$HOME/told"
printf '\033[2J\033[H  Question 1/1 (1 unanswered)\n  Do you want to keep the old API?\n\n  › 1. Yes (Recommended)  Nothing breaks.\n    2. No                 Less to keep.\n\n  tab to add notes | enter to submit answer\n'
while read line; do echo "$line" >> "$HOME/told"; done
''')
    agent.chmod(0o700)
    env = environment(home)
    said = subprocess.run([BIN, "sub", "start", "codex", "Trim the API"], cwd=repo, env=env, capture_output=True, text=True, timeout=20)
    assert said.returncode == 0 and "may have its task already" in said.stdout and "keep the old API?" in said.stdout, said
    kept = subprocess.check_output(["tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"], "display", "-pt", (home / "pane").read_text().strip(),
                                    "#{@mallee_pending}"], env=env, text=True).strip()
    assert (kept, (home / "told").read_text()) == ("", "Trim the API\n"), kept
    print("PASS  a task that may have arrived is not given again by itself")


# A codex as mallee sees it, its box between two rules. ~/mode: it `asks` after the first paste, is at its `limit`, or is `plain`.
CODEX = r'''#!/usr/bin/env python3
import os, subprocess, time, tty
from pathlib import Path
mode = (Path.home() / "mode").read_text()
told, box, asks, asked, sent, buf = Path.home() / "told", "", False, mode != "asks", [], b""
def hook(word): subprocess.run(["tmux", "set-option", "-p", "-t", os.environ["TMUX_PANE"], "@mallee_state", word])
def note(what):
    with told.open("a") as f: f.write(what + "\n")
def draw():
    rule = "─" * (os.get_terminal_size().columns - 1)
    out = [*sent, ""]
    if asks: out += ["  Hooks need review", "  1 hook is new or changed.", "", "› 1. Review hooks", "  2. Trust all and continue", "  3. Continue without trusting (hooks won't run)", "", "  enter confirm · esc skip"]
    else: out += [rule, "› " + box, rule, "  GPT-6.3-Astra · ~/shop"]
    os.write(1, ("\033[2J\033[H" + "\r\n".join(out)).encode())
tty.setraw(0); os.write(1, b"\033[?2004h"); draw()
while True:
    buf += os.read(0, 65536)
    while buf:
        if buf.startswith(b"\033[200~"):
            if b"\033[201~" not in buf: break
            words, buf = buf[6:].split(b"\033[201~", 1)
            box += words.decode(); note("pasted")
            if not asked: asks = asked = True
        elif asks and buf[:1] in b"3\r": note("answered " + repr(buf[:1])); asks, buf = False, buf[1:]
        elif buf[:1] == b"\r":
            if box:
                note("sent " + box); sent.append("› " + box); box = ""; hook("busy"); draw(); time.sleep(1)
                if mode == "limit": sent += ["", "■ You've hit your usage limit. Visit https://chatgpt.com/settings/usage to purchase more credits or try again at", "  Dec 26th, 2026 4:59 PM."]
                else: sent += ["", "• Done."]; hook("done")
            buf = buf[1:]
        else:
            if buf[:1] == b"\x1b": note("escape")
            buf = buf[1:]
    draw()
'''


def codex_there(root, mode):
    home, repo, _, _ = prepare(root)
    agent = home / "bin/codex"
    agent.write_text(CODEX)
    agent.chmod(0o700)
    (home / "mode").write_text(mode)
    env = environment(home)
    def sub(*args): return subprocess.run([BIN, "sub", *args], cwd=repo, env=env, capture_output=True, text=True, timeout=60)
    return home, sub


def asked_before_enter(root):
    """A codex that asks between a task's paste and its Enter: the task is kept, and sent once, by that Enter alone, after the answer."""
    home, sub = codex_there(root, "asks")
    said = sub("start", "codex", "--name", "trim", "Trim the API").stdout
    assert "asks before it takes the task" in said and "may have its task" not in said, said
    assert (home / "told").read_text() == "pasted\n"
    assert sub("recover", "trim", "--to", "claude:opus", "--checked", "stale").returncode != 0
    assert (home / "told").read_text() == "pasted\n"
    if "--ask " in said:
        said = sub("answer", "trim", "--ask", said.split("--ask ", 1)[1].split()[0], "3")
        assert said.returncode == 0 and "given its task" in said.stdout, said
    else:
        # (a tmux that doesn't count what it draws: it is answered in its terminal, and who waits gives the Enter)
        tmux = ["tmux", "-S", environment(home)["MALLEE_MUX_TMUX_SOCKET"]]
        pane = next(l.split()[0] for l in subprocess.check_output([*tmux, "list-panes", "-a", "-F", "#{pane_id} #{@mallee_name}"], text=True).splitlines() if l.endswith(" trim"))
        subprocess.run([*tmux, "send-keys", "-l", "-t", pane, "3"], check=True)
    # nobody who looks at it later gives it again
    sub("wait", "trim", "--timeout", "8")
    assert (home / "told").read_text() == "pasted\nanswered b'3'\nsent Trim the API\n", (home / "told").read_text()
    print("PASS  a task typed as a question came is sent once, after the answer")


def at_its_limit(root):
    """A codex refused at its limit, which no hook says: its turn is over, and who waits hears why and until when."""
    _, sub = codex_there(root, "limit")
    said = sub("start", "codex", "--name", "trim", "Trim the API")
    assert said.returncode == 0, said
    said = sub("wait", "trim", "--timeout", "12").stdout
    assert "trim codex ended: limit reached: You've hit your usage limit." in said and "4:59 PM" in said, said
    assert "limit reached" in sub("list").stdout, sub("list").stdout
    assert "queued" in said and "sub recover" in said, said
    for _ in range(2):
        report = sub("recover", "trim")
        assert report.returncode == 0 and "queued" in report.stdout, report
    assert sub("recover", "trim", "--to", "claude:opus", "--checked", "stale").returncode != 0
    print("PASS  a codex at its limit is said to be, in its own words")


def two_starts(root):
    """Two tasks given at once, one codex idle: it takes one of them, and the other gets a codex of its own."""
    home, sub = codex_there(root, "plain")
    sub("start", "codex", "--name", "first", "Count the shelves")
    assert "replied" in sub("wait", "first", "--timeout", "20").stdout
    with ThreadPoolExecutor(2) as both: said = [s.stdout for s in both.map(lambda task: sub("start", "codex", task), ("Paint the sign", "Sweep the floor"))]
    assert sum("was idle and took the task" in s for s in said) == 1, said
    # (one still coming up is given its task by who waits for it)
    sub("wait", "--timeout", "20")
    told = (home / "told").read_text()
    assert told.count("sent Paint the sign\n") == told.count("sent Sweep the floor\n") == 1, told
    print("PASS  two tasks at once don't both go to one idle codex")


def named_mode(root: Path) -> None:
    home, sub = codex_there(root, "plain")
    # Exercise terminal reuse with a stand-in that only speaks terminal.
    (home / "config/mallee/tui.toml").write_text("protocol = []\n")
    sub("start", "codex", "--name", "first", "--mode", "auto", "Count the shelves")
    assert "replied" in sub("wait", "first", "--timeout", "20").stdout
    said = sub("start", "codex", "--mode", "ask", "Paint the sign")
    assert "Paint the sign" not in sub("screen", "first").stdout, said
    assert said.returncode == 0 and "fresh" in said.stdout and "ask" in said.stdout, said
    assert "Paint the sign" in sub("screen", "paint-the-sign").stdout, said
    refused = sub("start", "codex", "--mode", "edits", "Sweep the floor")
    assert refused.returncode != 0 and "no edits mode" in refused.stderr, refused
    assert "Sweep the floor" not in (home / "told").read_text()
    pi = home / "bin/pi"
    pi.write_text('#!/bin/sh\ntouch "$HOME/pi-started"\n')
    pi.chmod(0o700)
    refused = sub("start", "pi", "--mode", "ask", "Sweep the floor")
    assert refused.returncode != 0 and "pi never asks" in refused.stderr, refused
    assert not (home / "pi-started").exists()
    print("PASS  a named mode starts fresh when an idle helper cannot confirm it, and a mode the agent lacks is refused")


def interrupted_at_rest(root):
    """A codex at rest isn't said to have stopped, and no key goes to it."""
    home, sub = codex_there(root, "plain")
    sub("start", "codex", "--name", "trim", "Trim the API")
    assert "replied" in sub("wait", "trim", "--timeout", "20").stdout
    time.sleep(3)
    said = sub("interrupt", "trim")
    assert said.returncode != 0 and "trim is not working" in said.stderr and "stopped" not in said.stdout, said
    assert "escape" not in (home / "told").read_text(), (home / "told").read_text()
    print("PASS  an agent at rest isn't said to have stopped")


def pictures(root):
    """A task naming pictures that are there is claude's argument, whole; with none there it is typed. Once, either way."""
    home, repo, _, agent = prepare(root)
    agent.write_text(r'''#!/bin/sh
printf '%s\n' "$*" >> "$HOME/argv"
echo "? for shortcuts"
while read -r line; do printf '%s\n' "$line" >> "$HOME/typed"; done
''')
    agent.chmod(0o700)
    env = environment(home)
    task = f"Compare {root}/a.png with {root}/b.png"
    start = [BIN, "sub", "start", "claude", "--new", task]

    def counts():
        return [(home / f).read_text().count(task) if (home / f).exists() else 0 for f in ("argv", "typed")]

    def labels(key):
        return subprocess.check_output(["tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"], "list-panes", "-a", "-F", "#{@mallee_" + key + "}"],
                                       env=env, text=True).strip()

    subprocess.run(start, cwd=repo, env=env, check=True, timeout=20)
    wait_for(counts, [0, 1])
    for name in ("a.png", "b.png"):
        (root / name).touch()
    said = subprocess.run(start, cwd=repo, env=env, capture_output=True, text=True, timeout=20)
    assert "started on its task" in said.stdout and counts() == [1, 1], (said, counts())
    # killed while it starts one: whoever watches after it gives it nothing again
    killed = subprocess.Popen(start, cwd=repo, env=env)
    wait_for(lambda: counts()[0], 2)
    killed.kill()
    killed.wait()
    said = subprocess.run([BIN, "sub", "wait", "--timeout", "6"], cwd=repo, env=env, capture_output=True, text=True, timeout=20)
    assert "may already be" not in said.stdout and counts() == [2, 1], (said, counts())
    assert not labels("pending") + labels("giving") and "unsure" not in labels("reported"), labels("reported")
    print("PASS  a task that names pictures arrives whole, once")


def late_prompt(root):
    """An agent that draws its prompt late is said to have no task yet, and is given it once, whoever watches."""
    home, repo, _, _ = prepare(root)
    agent = home / "bin/pi"
    agent.write_text(r'''#!/bin/sh
echo "loading"
while test ! -f "$HOME/up"; do sleep .1; done
echo "? for shortcuts"
while read -r line; do printf '%s\n' "$line" >> "$HOME/typed"; done
''')
    agent.chmod(0o700)
    env = environment(home)
    typed = home / "typed"

    def pending():
        return subprocess.check_output(["tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"], "list-panes", "-a", "-F", "#{@mallee_pending}"],
                                       env=env, text=True).strip()

    said = subprocess.run([BIN, "sub", "start", "pi", "--name", "late", "Trim the API"], cwd=repo, env=env, capture_output=True, text=True, timeout=60)
    assert said.returncode == 0 and "late has started but not its task: the task is kept, and goes when late is ready." in said.stdout, said
    assert pending() == "Trim the API" and not typed.exists(), pending()
    watching = [subprocess.Popen([BIN, "sub", "wait", "late", "--timeout", "30"], cwd=repo, env=env, stdout=subprocess.PIPE, text=True) for _ in range(2)]
    time.sleep(3)
    assert pending() == "Trim the API" and not typed.exists(), pending()
    (home / "up").touch()
    heard = [w.communicate(timeout=60)[0] for w in watching]
    assert typed.read_text() == "Trim the API\n" and not pending(), (typed.read_text(), pending(), heard)
    assert not any("may already be" in h for h in heard), heard
    print("PASS  a task waits for a late prompt and arrives once, two of them watching")


def gone_folder(root):
    """+ New tab in a checkout that is gone: tmux opens the menu, and would open the agent, in the home folder."""
    home, repo, _, agent = prepare(root)
    agent.write_text('#!/bin/sh\npwd > "$HOME/ran"\necho "? for shortcuts"\nexec sleep 60\n')
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo, binary="env", args=("-u", "MALLEE_START", BIN))
    t.expect("What should koala work on?")
    # another checkout in a tab of its own, as mallee opens one
    other = root / "orchard"
    other.mkdir()
    socket, = home.glob("tmux-*/mallee-ui-*")
    subprocess.run(["tmux", "-S", str(socket), "new-window", "-c", str(other), f"exec {BIN} --here"], env=environment(home), check=True)
    t.expect("claude · orchard")
    shutil.rmtree(other)
    t.click("+ New tab")
    menu = t.expect("New thread with")
    t.keys("1")
    for _ in range(100):
        if (home / "ran").exists() or "Folder gone" in t.tmux("capture-pane", "-pt", t.target): break
        time.sleep(0.05)
    assert not (home / "ran").exists(), f"claude started in {(home / 'ran').read_text()}"
    assert "/orchard" in menu, menu
    t.expect("Folder gone. Nothing started.")
    t.keys("t")
    time.sleep(0.5)
    t.expect("Folder gone. Nothing started.")
    t.keys("Escape")
    t.expect("What should claude work on?", absent="Folder gone")
    print("PASS  + New tab starts no agent and no shell when the checkout is gone")

    def panes():
        """Every pane there is, on the host and on the server the threads' shells are on."""
        servers = [p for p in root.rglob("*") if p.is_socket()]
        return sorted(line for s in servers for line in subprocess.run(
            ["tmux", "-S", str(s), "list-panes", "-a", "-F", "#{pane_id} #{session_name}"],
            env=environment(home), text=True, capture_output=True).stdout.splitlines() if "mallee-watch" not in line)

    before = panes()
    for name, keys in [("/terminal", ["/terminal", "Enter"]), ("/popup", ["/popup type", "Enter"]),
                       ("split", ["/split", "Enter", "Up", "Up", "Up", "Enter"]), ("terminal tab", ["C-q", "C"])]:
        # a note of its own each time, so that none is taken for the one before
        t.keys("/popup nope", "Enter")
        t.expect("No popup nope")
        for key in keys:
            t.keys(key)
            time.sleep(0.2)
        t.expect("The folder /")
        assert panes() == before, (name, before, panes())
        print(f"PASS  {name} starts nothing when the checkout is gone")


def wait_for(read, expected):
    for _ in range(100):
        actual = read()
        if actual == expected:
            return
        time.sleep(0.05)
    raise AssertionError((expected, actual, SCREEN() if SCREEN else ""))


SCREEN = None  # set once the host runs: what it shows, printed with a wait that fails


def exercise(root):
    repo = root / "a user's checkout"
    repo.mkdir()
    env = dict(environment(root), TMUX_TMPDIR=str(root), SHELL="/bin/sh")
    (root / "config/mallee").mkdir(parents=True)
    (root / "config/mallee/hooks-off").touch()
    # a tool of yours with every quote and a $ in its name: the + menu runs it in a tab, told where it is
    tools = root / "config/mallee/popups"
    tools.mkdir()
    tool = tools / 'Jen\'s "tool" $HOME'
    said = root / "tool-said"
    tool.write_text(f'#!/bin/sh\nprintf "%s|%s" "$MALLEE_POPUP" "$MALLEE_ROOT" > \'{said}\'\n')
    tool.chmod(0o755)
    subprocess.run(["git", "init", "-q"], cwd=repo, env=env, check=True)
    outer = root / "pty"
    agents = root / "private.sock"

    def tmux(socket, *args):
        return subprocess.check_output(["tmux", "-u", "-S", str(socket), "-f", "/dev/null", *args],
                                       cwd=repo, env=env, text=True, timeout=5).rstrip("\n")

    def hosts():
        return [path for path in root.glob("tmux-*/mallee-ui-*") if path.is_socket()]

    try:
        # The outer server supplies only a PTY. Mallee has no inherited tmux host.
        tmux(agents, "new-session", "-d", "-s", "keep", "sleep 120")
        tmux(outer, "new-session", "-d", "-x", "120", "-y", "32",
             "env", "-u", "TMUX", "-u", "TMUX_PANE", BIN, "--new")
        wait_for(lambda: len(hosts()), 1)
        host, = hosts()
        def info(fmt):
            return tmux(host, "display-message", "-p", fmt)
        def keys(*seq):
            tmux(outer, "send-keys", *seq)
        def screen():
            return tmux(host, "capture-pane", "-p")
        global SCREEN
        SCREEN = lambda: tmux(outer, "capture-pane", "-p")
        wait_for(lambda: "⌃Z P projects" in screen(), True)
        assert info("#{pane_current_path}") == str(repo)
        def bar(bottom=False):
            screen = tmux(outer, "capture-pane", "-p")
            return screen.rpartition("\n")[2] if bottom else screen.partition("\n")[0]
        wait_for(lambda: "a user's check" in bar() and "×" in bar(), True)
        assert "🐨" not in bar() and "0:" not in bar() and bar().index("×") == 37, bar()
        # tmux draws the bar and the screen under it one after the other: until both are there, no row follows the bar
        wait_for(lambda: tmux(outer, "capture-pane", "-p").splitlines()[1:2], [""])
        assert "\033[48;2;53;65;77m" in tmux(outer, "capture-pane", "-pe").splitlines()[0]
        layout = root / "config/mallee/tui.toml"
        layout.write_text("tabs = 'bottom'\naccent = '#87c0ba'\nbackground = 'solid'\n")
        wait_for(lambda: tmux(host, "show-options", "-gv", "status-position"), "bottom")
        assert "#87c0ba" in tmux(host, "show-options", "-gwv", "window-status-current-format")
        wait_for(lambda: "a user's check" in bar(bottom=True) and "×" in bar(bottom=True), True)
        solid = "\033[48;2;24;30;37m"
        assert solid in tmux(outer, "capture-pane", "-pe")
        layout.write_text("tabs = 'hidden'\n")
        wait_for(lambda: tmux(host, "show-options", "-gv", "status"), "off")
        layout.write_text("")
        wait_for(lambda: "a user's check" in bar() and "×" in bar(), True)
        assert solid not in tmux(outer, "capture-pane", "-pe")
        print("PASS  active tab, live solid and transparent backgrounds, move, hide and restore the strip")
        if tmux(host, "show-options", "-sqv", "extended-keys-format"):
            # Exercise the host's translation, not just direct input to the pane.
            for sequence in (b"\x1b[13;2u", b"\x1b[27;2;13~"):
                keys("First line")
                keys("-H", *(f"{b:02x}" for b in sequence))
                keys("Second line")
                wait_for(lambda: "Second line" in screen(), True)
                rows = screen().splitlines()
                first = next(i for i, row in enumerate(rows) if "First line" in row)
                assert "Second line" in rows[first + 1], rows
                keys("C-u", "C-n")
                wait_for(lambda: "Second line" not in screen(), True)
            print("PASS  Shift+Enter through the host adds a line in both layouts")
        keys("C-q", "b")
        wait_for(lambda: "⌃Q B sidebar" in screen(), True)
        keys("C-q", "e")
        wait_for(lambda: "w trees" in screen(), True)
        keys("Escape")
        wait_for(lambda: "⌃Q B hide" in screen(), True)
        # the focus is this session's: said on mallee's own host, and heard there as from another of its tabs
        wait_for(lambda: info("#{@mallee_focus}"), "-")
        keys("C-z", "f")
        wait_for(lambda: "ONE WORKTREE" in screen() and "PROJECTS" not in screen(), True)
        wait_for(lambda: info("#{@mallee_focus}") not in ("", "-"), True)
        focus = info("#{@mallee_focus}")
        tmux(host, "set-option", "@mallee_focus", "-")
        wait_for(lambda: "PROJECTS" in screen(), True)
        tmux(host, "set-option", "@mallee_focus", focus)
        wait_for(lambda: "ONE WORKTREE" in screen(), True)
        keys("C-z", "f")
        wait_for(lambda: ("PROJECTS" in screen(), info("#{@mallee_focus}")), (True, "-"))
        assert len(tmux(host, "list-windows").splitlines()) == 1
        print("PASS  one focus for the tabs of a session, kept on mallee's own host")
        original = info("#{pane_id}")
        assert "+ New tab ▾  ⌃Q C" in bar() and info("#{@mallee_tab}").endswith("a user's checkout"), (bar(), info("#{@mallee_tab}"))

        def surface():
            return tmux(outer, "capture-pane", "-p")

        def mouse(x, y, event):
            data = f"\x1b[<{35 if event == 'move' else 0};{x};{y}{'m' if event == 'up' else 'M'}"
            keys("-H", *(f"{b:02x}" for b in data.encode()))

        def click_tab(label):
            x = bar().index(label) + 1
            mouse(x, 1, "down")
            mouse(x, 1, "up")

        # (a tab is there before the menu that opened it is gone, and until then the menu swallows the next key or click)
        def chooser():
            return "Enter open" in surface()

        # The game is available even with no installed "type" script. Search keeps the draft.
        keys("keep this draft")
        wait_for(lambda: "keep this draft" in screen(), True)
        keys("C-z", "u")
        wait_for(lambda: "Search popups" in surface(), True)
        assert "Typing game" in surface() and "Personal popup" in surface(), surface()
        keys("game")
        wait_for(lambda: "Personal popup" in surface(), False)
        keys("Enter")
        wait_for(lambda: "type this line" in surface(), True)
        keys("the quick brown fox jumps over the lazy dog")
        wait_for(lambda: "100% right" in surface(), True)
        keys("Enter")
        # the game's popup gone before typing on: else the keys go to it while it closes
        wait_for(lambda: "100% right" in surface() or "type this line" in surface(), False)
        wait_for(lambda: "keep this draft" in surface(), True)
        keys("C-u", "/pop")
        # the slash menu first: a Tab sent with the letters can come before it (slow runners)
        wait_for(lambda: "/popup" in surface(), True)
        keys("Tab")
        wait_for(lambda: "Typing game" in surface(), True)
        keys("ty", "Tab")
        wait_for(lambda: "/popup type" in screen(), True)
        keys("Enter")
        wait_for(lambda: "type this line" in surface(), True)
        keys("Escape")
        wait_for(lambda: "type this line" in surface(), False)
        keys("C-k", "typing")
        wait_for(lambda: "Popup · type" in surface(), True)
        keys("Escape")
        wait_for(lambda: "Popup · type" in surface(), False)
        print("PASS  popup picker, typing score, draft restoration, slash completion and command search")

        # A real press lasts long enough to open the chooser before release.
        for _ in range(2):
            mouse(100, 1, "down")
            wait_for(chooser, True)
            mouse(100, 1, "up")
            time.sleep(0.12)
            assert chooser() and info("#{session_windows}") == "1", surface()
        terminal = next(i for i, line in enumerate(surface().splitlines(), 1) if "Terminal" in line)
        # (a row changes its ground under the pointer; not the first one, picked already: Terminal is, with no agent here)
        other = next(i for i, line in enumerate(surface().splitlines(), 1) if "Another project" in line)
        row = lambda: tmux(outer, "capture-pane", "-pe").splitlines()[other - 1]
        plain = row()
        mouse(98, other, "move")
        wait_for(lambda: row() != plain, True)
        keys("Escape")
        wait_for(chooser, False)
        assert info("#{pane_id}") == original
        # Two clicks in one input packet used to queue another popup behind the first.
        double = "\x1b[<0;100;1M\x1b[<0;100;1m" * 2
        keys("-H", *(f"{b:02x}" for b in double.encode()))
        wait_for(chooser, True)
        keys("Escape")
        wait_for(chooser, False)
        time.sleep(.25)
        assert not chooser() and info("#{session_windows}") == "1", surface()
        mouse(100, 1, "down")
        mouse(100, 1, "up")
        wait_for(chooser, True)
        # Jump straight to a row with no preceding motion event.
        mouse(98, terminal, "down")
        mouse(98, terminal, "up")
        wait_for(lambda: info("#{session_windows} #{window_index}"), "2 1")
        wait_for(chooser, False)
        assert info("#{pane_current_path}") == str(repo)
        # The same trigger must immediately work again from a shell, even in a burst.
        for index in (2, 3):
            mouse(100, 1, "down")
            mouse(100, 1, "up")
            wait_for(chooser, True)
            keys("t")
            wait_for(lambda: info("#{session_windows} #{window_index}"), f"{index + 1} {index}")
            wait_for(chooser, False)
        for count in ("3", "2"):
            keys("exit", "Enter")
            wait_for(lambda: info("#{session_windows}"), count)
        keys("exit", "Enter")
        wait_for(lambda: info("#{pane_id}"), original)
        print("PASS  status click survives release and repeat, hover highlights, Esc cancels, direct click opens one focused tab")
        keys("C-q", "c")
        wait_for(chooser, True)
        keys("t")
        wait_for(lambda: info("#{session_windows}"), "2")
        wait_for(chooser, False)
        assert info("#{pane_current_path}") == str(repo)
        tmux(host, "select-window", "-t", ":0")
        keys("C-q", "c")
        wait_for(lambda: 'Jen\'s "tool" $HOME' in tmux(outer, "capture-pane", "-p"), True)
        # over the three places at the end
        keys("Up", "Up", "Up", "Up", "Enter")
        wait_for(lambda: said.exists() and said.read_text(), f'Jen\'s "tool" $HOME|{repo}')
        wait_for(lambda: info("#{session_windows}"), "2")
        wait_for(chooser, False)
        tmux(host, "select-window", "-t", ":1")
        print("PASS  + new runs a tool with quotes and $ in its name, at the checkout, told which")
        wait_for(lambda: "Terminal" in bar() and "×" in bar().partition("Terminal")[2], True)
        assert "a user's check" in bar().partition("Terminal")[0] and bar().count("×") == 1, bar()
        shell = info("#{pane_id}")
        assert original != shell
        click_tab("a user's")
        wait_for(lambda: info("#{pane_id}"), original)
        wait_for(lambda: bar().index("×") == 37, True)
        click_tab("Terminal")
        wait_for(lambda: info("#{pane_id}"), shell)
        gutter = 2 if tmux(host, "show-options", "-gqw", "pane-scrollbars") else 0
        keys("seq 120", "Enter")
        wait_for(lambda: "\n119\n120\n" in screen(), True)
        assert surface().splitlines()[2].startswith(" " * gutter)
        # a click in the scrollbar gutter is empty space, not a scroll (tmux 3.6+ has the gutter)
        if gutter:
            mouse(1, 3, "down")
            mouse(1, 3, "up")
            assert info("#{pane_in_mode}") == "0"
        keys("C-q", "p")
        wait_for(lambda: info("#{pane_id}"), original)
        keys("C-q", "n")
        wait_for(lambda: info("#{pane_id}"), shell)
        for split, axis in [("|", "left"), ("-", "top")]:
            keys("C-q", split)
            wait_for(lambda: info("#{window_panes}"), "2")
            assert int(info("#{pane_" + axis + "}")) > (2 if axis == "left" else 0)
            if split == "|":
                left, right = tmux(host, "list-panes", "-F", "#{pane_left} #{pane_right}").splitlines()
                assert int(left.split()[0]) == gutter and int(right.split()[0]) == int(left.split()[1]) + 2 + gutter
                click_tab("×")
                wait_for(lambda: "Close all 2 panes in tab? [y/N]" in bar(), True)
                keys("Enter")
                wait_for(lambda: "Terminal" in bar(), True)
                assert info("#{window_panes}") == "2"
                layout.write_text("background = 'solid'\n")
                wait_for(lambda: solid in tmux(outer, "capture-pane", "-pe"), True)
                for option in ("window-style", "window-active-style", "pane-border-style", "pane-active-border-style"):
                    assert "bg=#181e25" in tmux(host, "show-options", "-gwv", option).lower()
                layout.write_text("")
                wait_for(lambda: solid not in tmux(outer, "capture-pane", "-pe"), True)
            keys("exit", "Enter")
            wait_for(lambda: info("#{pane_id}"), shell)
        for arrow in ("Left", "Right"):
            keys("C-q", arrow)
            wait_for(lambda: info("#{pane_id}"), original)
            keys("C-q", arrow)
            wait_for(lambda: info("#{pane_id}"), shell)
        wait_for(lambda: "Terminal" in bar() and "×" in bar().partition("Terminal")[2], True)
        click_tab("×")
        wait_for(lambda: "Close this tab? [y/N]" in bar(), True)
        keys("y")
        wait_for(lambda: info("#{session_windows} #{pane_id}"), "1 " + original)
        print("PASS  tab focus by click and arrow, split gutters, cancel and confirm close")
        for split, direction in [("|", "Left"), ("-", "Up"), ("%", "Left"), ('"', "Up")]:
            keys("C-q", split)
            wait_for(lambda: info("#{window_panes}"), "2")
            assert info("#{pane_current_path}") == str(repo)
            keys("C-q", direction)
            wait_for(lambda: info("#{pane_id}"), original)
            keys("C-q", "o")
            wait_for(lambda: info("#{pane_id}") != original, True)
            keys("exit", "Enter")
            wait_for(lambda: info("#{window_panes}"), "1")
        for base in (53, 92, 39):
            keys("C-q")
            wait_for(lambda: "Tabs and panes · ⌃Q" in screen(), True)
            tmux(host, "send-keys", "-H", *(f"{b:02x}" for b in f"\x1b[{base};2u".encode()))
            wait_for(lambda: info("#{window_panes}"), "2")
            assert int(info("#{pane_top}" if base == 39 else "#{pane_left}")) > (0 if base == 39 else 2)
            keys("exit", "Enter")
            wait_for(lambda: info("#{pane_id}"), original)
        keys("C-q", "5")
        wait_for(lambda: "No tab 5" in screen(), True)
        config = root / "config/mallee/keys.toml"
        config.write_text("prefix='ctrl-b'\n[terminal]\nctrl-y='ctrl-z'\n[panes]\n"
                          "sidebar='s'\nnew-tab='t'\nprevious-tab='u'\nsplit-right='x'\n[workspace]\nprojects='i'\n")
        wait_for(lambda: "⌃B S hide" in screen() and "⌃Y I projects" in screen(), True)
        wait_for(lambda: "⌃B T" in bar(), True)
        keys("C-b", "b")
        wait_for(lambda: "⌃B S hide" in screen(), True)
        keys("C-b", "s")
        wait_for(lambda: "⌃B S sidebar" in screen(), True)
        keys("C-b", "t")
        wait_for(chooser, True)
        keys("t")
        wait_for(lambda: info("#{session_windows}"), "2")
        wait_for(chooser, False)
        keys("C-b", "x")
        wait_for(lambda: info("#{window_panes}"), "2")
        keys("exit", "Enter")
        wait_for(lambda: info("#{window_panes}"), "1")
        keys("C-b", "u")
        wait_for(lambda: info("#{pane_id}"), original)
        keys("C-b", "n")
        wait_for(lambda: info("#{pane_id}") != original, True)
        keys("exit", "Enter")
        wait_for(lambda: info("#{pane_id}"), original)
        config.write_text("[panes]\nsidebar='c'\n")
        wait_for(lambda: "bound to both" in screen(), True)
        keys("C-b", "s")
        wait_for(lambda: "w trees" in screen(), True)
        keys("Escape")
        wait_for(lambda: "⌃B S hide" in screen(), True)
        print("PASS  live pane and workspace bindings, shell routing and last good config")
        config.write_text("[terminal]\nf3='ctrl-q'\nf4='ctrl-q'\nctrl-q='none'\n")
        wait_for(lambda: "F3 B hide" in screen(), True)
        keys("F3", "c")
        wait_for(chooser, True)
        keys("t")
        wait_for(lambda: info("#{session_windows}"), "2")
        wait_for(chooser, False)
        keys("F4", "p")
        wait_for(lambda: info("#{pane_id}"), original)
        keys("F4", "n")
        wait_for(lambda: info("#{pane_id}") != original, True)
        keys("F3", "p")
        wait_for(lambda: info("#{pane_id}"), original)
        config.write_text("prefix='none'\n")
        wait_for(lambda: "⌃Z B hide" in screen(), True)
        assert "mallee-shell" not in tmux(host, "list-keys", "-T", "root")
        assert bar().endswith("+ New tab ▾") and "then" not in bar(), bar()
        tmux(host, "select-window", "-t", ":1")
        keys("exit", "Enter")
        wait_for(lambda: info("#{pane_id}"), original)
        print("PASS  both prefix aliases reach the shell and disabling the prefix removes both")
        keys("/quit", "Enter")
        wait_for(hosts, [])
        assert tmux(agents, "list-sessions", "-F", "#{session_name}") == "keep"
        print("PASS  standalone host, shell return, tabs, splits, checkout, exit and agent isolation")
    finally:
        for socket in [*hosts(), outer, agents]:
            subprocess.run(["tmux", "-S", str(socket), "kill-server"], env=env, capture_output=True)


def run_exercise():
    with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
        exercise(Path(tmp).resolve())


if __name__ == "__main__":
    ends_cleanly()
    if not run_all([*(partial(isolated, flow) for flow in (named_subs, named_tabs, failed_sub, asked_at_once, asked_before_enter, at_its_limit, two_starts, named_mode, interrupted_at_rest, pictures, late_prompt, gone_folder)), run_exercise]):
        sys.exit(1)
