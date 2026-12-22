"""Run with debug Mallee and tmux. Exercise the actual private terminal and serve, offline."""
import json
import os
import queue
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import tty
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target/debug/mallee"
SESSION = "01994026-51f0-74aa-bfa2-3312f8caf21d"


def monitor() -> None:
    """A real interactive process. It deliberately leaves the hook busy after Escape."""
    tty.setraw(0)
    subprocess.run([BIN, "adopt", "codex"], check=True)
    for tag, value in [("session", SESSION), ("state", "busy")]:
        subprocess.run(["tmux", "set-option", "-p", f"@mallee_{tag}", value], check=True)
    print("› run tools\r\n• Working (7m 11s • esc to interrupt)\r\n────\r\n›\r\n────", flush=True)
    while True:
        char = os.read(0, 1)
        if char == b"\x1b":
            time.sleep(0.6)
            print("\033[2J\033[H› run tools\r\n• Ran 4 commands\r\n■ Conversation interrupted - tell the model what to do differently.\r\n────\r\n›\r\n────", flush=True)
        if not char:
            break


def check(home: Path) -> None:
    repo = home / "demo"
    tools = home / ".cargo/bin"
    tools.mkdir(parents=True)
    (tools / "tmux").symlink_to(shutil.which("tmux"))
    env = dict(HOME=str(home), TMPDIR=str(home), PATH=f"{tools}:{os.defpath}", TERM="xterm-256color",
               MALLEE_START="here", MALLEE_MUX_TMUX_SOCKET=str(home / "mux"), SHELL="/bin/sh",
               XDG_CONFIG_HOME=str(home / ".config"), XDG_CACHE_HOME=str(home / ".cache"))
    subprocess.run(["git", "init", "-q", "-b", "main", repo], check=True, env=env)
    mux = ["tmux", "-u", "-S", env["MALLEE_MUX_TMUX_SOCKET"]]

    def tmux(*args: str) -> str:
        return subprocess.check_output([*mux, *args], cwd=repo, env=env, text=True).strip()

    try:
        pane = tmux("-f", "/dev/null", "new-session", "-dP", "-F", "#{pane_id}", "-s", "mallee-sh-1",
                    sys.executable, str(Path(__file__).resolve()), "monitor")
        for _ in range(80):
            if tmux("display-message", "-pt", pane, "#{@mallee_state}") == "busy":
                break
            time.sleep(0.1)
        else:
            raise AssertionError("terminal did not start")
        with subprocess.Popen([BIN, "serve", "--agent", "codex"], cwd=repo, env=env, text=True,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as tab:
            events = queue.Queue()
            def drain():
                for line in tab.stdout:
                    events.put(json.loads(line))

            threading.Thread(target=drain, daemon=True).start()

            def wait_for(**want):
                until = time.monotonic() + 8
                while time.monotonic() < until:
                    try:
                        row = events.get(timeout=1)
                    except queue.Empty:
                        continue
                    if all(row.get(k) == v for k, v in want.items()):
                        return row
                raise AssertionError(f"Timed out waiting for {want}")

            try:
                wait_for(event="opened", pane=pane)
                wait_for(event="state", busy=True)
                print('{"id":1,"method":"interrupt"}', file=tab.stdin, flush=True)
                wait_for(id=1, result=True)
                wait_for(event="state", busy=True, stopping=True)
                wait_for(event="state", busy=False, stopping=False, interrupted=True)
                assert tmux("display-message", "-pt", pane, "#{@mallee_state}") == "done"
                time.sleep(1.2)
                print('{"id":2,"method":"state"}', file=tab.stdin, flush=True)
                status = wait_for(id=2)
                assert not status["result"]["busy"], status
            finally:
                print('{"id":3,"method":"quit"}', file=tab.stdin, flush=True)
                tab.wait(timeout=5)
        print("Escape reached the agent. Its banner cleared the stale hook, and the session stayed idle.")
    finally:
        subprocess.run([*mux, "kill-server"], env=env, stderr=subprocess.DEVNULL)


if __name__ == "__main__":
    if sys.argv[1:] == ["monitor"]:
        monitor()
    else:
        for stop in (signal.SIGTERM, signal.SIGHUP):    # a stopped run still ends its server above
            signal.signal(stop, lambda signum, _: sys.exit(128 + signum))
        with tempfile.TemporaryDirectory(prefix="mallee-agent-") as tmp:
            check(Path(tmp).resolve())
