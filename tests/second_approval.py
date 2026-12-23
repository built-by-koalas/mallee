#!/usr/bin/env python3
"""A scripted codex that asks for one command after another in the same words: `mallee sub answer` answers only the
one that was read. usage: second_approval.py <mallee>. Its tmux, home and settings are its own.
It is a script: real codex queuing two approvals is not proven here."""
import os, re, subprocess, sys, tempfile, time
from pathlib import Path
binary = str(Path(sys.argv[1]).resolve())

FAKE = r'''
import os, signal, subprocess, sys, tty
mode, log = sys.argv[1], open(sys.argv[2], "ab", buffering=0)
tty.setcbreak(0)
rule = "\n  " + "─" * 20 + "\n  echo done"
asked = iter(["ls build" + rule, "rm -rf build" + rule] if mode == "rule" else ["ls build", "rm -rf build/" + "x" * 70, "touch last"])
now = next(asked)
def draw(*_):
    if mode == "plan":
        print("\033[2J\033[H  Implement this plan?\n\n› 1. Yes, implement this plan\n  2. No, stay in Plan mode\n\n  Press enter to confirm or esc to go back", flush=True)
        return
    head = "" if mode == "cut" else "  Would you like to run the following command?\n\n"
    print("\033[2J\033[H" + head + "  $ " + now + "\n\n› 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel", flush=True)
signal.signal(signal.SIGWINCH, draw)
draw()
while key := os.read(0, 1):
    log.write(key)
    # (a plan's no closes it too: codex stays in Plan mode, without the question)
    if key in b"1\n\r\x1b" or mode == "plan" and key == b"2":
        now = None if mode == "plan" else next(asked, None)
        if now is None: break
        draw()
print("\033[2J\033[Hdone", flush=True)
os.read(0, 1)
'''

def exercise(root):
    home = root / "home"; (home / ".config/mallee").mkdir(parents=True); (home / ".config/mallee/hooks-off").touch()
    repo = root / "shop"; repo.mkdir(); subprocess.run(["git", "init", "-q", str(repo)], check=True)
    (root / "codex").write_text("#!/usr/bin/env python3\n" + FAKE); (root / "codex").chmod(0o700)
    sock = root / "private.sock"
    env = {k: v for k, v in os.environ.items() if not k.startswith(("TMUX", "MALLEE"))}
    env |= dict(HOME=str(home), XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / "data"), MALLEE_MUX_TMUX_SOCKET=str(sock), TMUX_TMPDIR=str(root), TERM="xterm-256color",
               # what answers codex's approvals is off, and tested all the same
               MALLEE_TEST_CODEX_APPROVALS="1")
    def mux(*a): return subprocess.run(["tmux", "-S", str(sock), *a], env=env, capture_output=True, text=True, check=True, timeout=5).stdout.strip()
    def sub(*a): r = subprocess.run([binary, "sub", *a], cwd=repo, env=env, capture_output=True, text=True, timeout=30); return r.returncode, r.stdout + r.stderr
    def codex(name, mode="plain"):
        log = root / (name + ".keys"); log.touch()
        pane = mux("new-session", "-dPF", "#{pane_id}", "-s", "mallee-" + name, "-x", "120", "-y", "30", "-c", str(repo), f"{root}/codex {mode} {log}")
        # the hook of the second fired while the first stood there: one mark for both
        for key, value in dict(agent="codex", parent="%99", name=name, state="asks", permission="one-hook", started="1", session="c-" + name).items(): mux("set", "-pt", pane, "@mallee_" + key, value)
        for _ in range(100):
            if "Press enter" in mux("capture-pane", "-pt", pane): return pane, log
            time.sleep(.05)
        raise AssertionError("never drawn")
    def seen(name):
        code, said = sub("read", name); assert code == 0, said
        return re.search(r"--ask (\w+)", said).group(1), said
    try:
        pane, log = codex("late")
        first, said = seen("late")
        assert "$ ls build" in said, said
        on = env.pop("MALLEE_TEST_CODEX_APPROVALS")
        code, said = sub("answer", "late", "--ask", first, "1")
        assert code and "answered in codex's own terminal" in said and log.read_bytes() == b"", said
        _, refused = codex("ships")
        shown, _ = seen("ships")
        code, said = sub("answer", "ships", "--ask", shown, "2")
        time.sleep(.5)
        assert code == 0 and refused.read_bytes() == b"\x1b", (said, refused.read_bytes())
        code, said = sub("answer", "ships", "--ask", shown, "2")
        assert code and "changed" in said and refused.read_bytes() == b"\x1b", said
        env["MALLEE_TEST_CODEX_APPROVALS"] = on
        print("PASS  as it ships, codex's approval gets no yes; its no is Escape alone, once, and none for the second")
        code, said = sub("answer", "late", "1")
        assert code and "Say which question" in said and first in said and log.read_bytes() == b"", said
        code, said = sub("answer", "late", "--ask", first, "1")
        assert code == 0, said
        time.sleep(.5)
        assert log.read_bytes() == b"1", ("Enter went into the second approval", log.read_bytes())
        print("PASS  a number answers the first; no Enter follows into the second, asked in the same words")
        code, said = sub("answer", "late", "--ask", first, "1")
        assert code and "changed" in said and "rm -rf build" in said and log.read_bytes() == b"1", said
        print("PASS  a late answer to the first is none to the second, and says what is asked now")
        second, _ = seen("late")
        mux("resize-window", "-t", pane, "-x", "60", "-y", "30")
        time.sleep(.5)
        assert len([l for l in mux("capture-pane", "-pt", pane).splitlines() if "xxx" in l]) == 2, "not wrapped"
        assert seen("late")[0] == second
        code, said = sub("answer", "late", "--ask", second, "1")
        assert code == 0 and log.read_bytes() == b"11", said
        print("PASS  the same question at another width is still that question")
        pane, log = codex("cut", "cut")
        shown, _ = seen("cut")
        code, said = sub("answer", "cut", "--ask", shown, "1")
        assert code and "whole command" in said and log.read_bytes() == b"", said
        code, said = sub("answer", "cut", "--ask", shown, "2")
        time.sleep(.5)
        assert code == 0 and log.read_bytes() == b"\x1b", (said, log.read_bytes())
        print("PASS  a command that can't be read whole gets no yes; its no is Escape alone")
        _, log = codex("rule", "rule")
        shown, _ = seen("rule")
        code, said = sub("answer", "rule", "--ask", shown, "1")
        time.sleep(.5)
        assert code == 0 and log.read_bytes() == b"1", (said, log.read_bytes())
        assert seen("rule")[0] != shown
        print("PASS  a rule in the command hides nothing above it: the second gets no Enter and has an id of its own")
        _, log = codex("plan", "plan")
        shown, said = seen("plan")
        assert "only the person can say yes" in said, said
        code, said = sub("answer", "plan", "--ask", shown, "1")
        time.sleep(.5)
        assert code and "Only the person" in said and log.read_bytes() == b"", (said, log.read_bytes())
        code, said = sub("answer", "plan", "--ask", shown, "2")
        time.sleep(.5)
        assert code == 0 and log.read_bytes() in (b"2", b"\x1b"), (said, log.read_bytes())
        print("PASS  a plan gets no yes from a command, and its no goes")
    finally:
        subprocess.run(["tmux", "-S", str(sock), "kill-server"], env=env, capture_output=True)

with tempfile.TemporaryDirectory(prefix="mallee-second-", dir="/tmp") as root: exercise(Path(root).resolve())
