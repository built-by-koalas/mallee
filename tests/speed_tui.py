"""How fast mallee's terminal is, on made-up threads: python3 tests/speed_tui.py /path/to/mallee. Under a minute.

A private home and tmux server, a made-up repository, scripted agents. Times come from tmux's control mode, which hands over what
mallee writes as it writes it, so no process is started for a key or a look. Prints one line each and, last, the same as JSON."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import select
import statistics
import subprocess
import sys
import tempfile
import time
import uuid

from tui_terminal import BIN, end_servers, ends_cleanly, environment, prepare

COLS, ROWS = 120, 40
THREADS, WRITERS, TURNS = 20, 8, 1250   # (1250 turns of four rows: 5000 rows)

# an agent at work: its screen moves and its conversation grows, ten times a second
WRITER = r'''#!/usr/bin/env python3
import json, os, subprocess, sys, time
conv, log, cwd = sys.argv[1], sys.argv[2], sys.argv[3]
for key, value in (("agent", "claude"), ("conv", conv), ("started", "1"), ("state", "busy"), ("worktree", cwd), ("session", conv)):
    subprocess.run(["tmux", "set", "-p", "-t", os.environ["TMUX_PANE"], "@mallee_" + key, value], check=True)
n = 0
while True:
    n += 1
    print("\033[2J\033[H" + f"writing line {n}\n" + "─" * 80 + "\n❯ \n" + "─" * 80, flush=True)
    with open(log, "a") as out:
        out.write(json.dumps(dict(type="assistant", cwd=cwd, sessionId=conv, uuid=f"{conv}-{n}", timestamp="2026-12-23T10:00:00Z",
                  message=dict(role="assistant", model="claude-opus-5-6", content=[dict(type="text", text=f"Counted bed {n}.")]))) + "\n")
    time.sleep(.1)
'''


# claude as it rests: its box, and nothing else
CLAUDE = r'''#!/usr/bin/env python3
import os, sys, time, tty
if "--version" in sys.argv: print("2.1.355 (Claude Code)"); sys.exit()
tty.setraw(0)
if os.path.exists(os.environ["HOME"] + "/slow"): time.sleep(3)
print("\033[2J\033[H" + "─" * 80 + "\r\n❯ \r\n" + "─" * 80 + "\r\n  ⏵⏵ auto mode on (shift+tab to cycle)", flush=True)   # (without it mallee waits 1.5 s before it takes it for up)
while True: time.sleep(60)
'''


class Control:
    """mallee in a tmux of its own, seen through control mode."""

    def __init__(self, home: Path, *args: str):
        self.socket, self.buffer = str(home.parent / "mux"), b""
        env = environment(home)
        self.started = time.perf_counter()
        self.proc = subprocess.Popen(
            ["tmux", "-S", self.socket, "-f", "/dev/null", "-C", "new-session", "-s", "speed", "-x", str(COLS), "-y", str(ROWS),
             "-c", str(home.parent / "garden"), "env", *(k + "=" + v for k, v in env.items()), BIN, *args],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
        self.command(f"refresh-client -C {COLS}x{ROWS}")

    def line(self, wait: float) -> str | None:
        assert self.proc.stdout
        while b"\n" not in self.buffer:
            if not select.select([self.proc.stdout], [], [], max(0, wait))[0]: return None
            got = os.read(self.proc.stdout.fileno(), 65536)
            assert got, "tmux ended"
            self.buffer += got
        line, self.buffer = self.buffer.split(b"\n", 1)
        return line.decode(errors="replace")

    def command(self, command: str) -> str:
        """Its answer. What the pane writes meanwhile is dropped: the answer has it."""
        assert self.proc.stdin
        self.proc.stdin.write((command + "\n").encode())
        self.proc.stdin.flush()
        inside, out = False, []
        while True:
            line = self.line(10)
            assert line is not None, f"tmux didn't answer {command!r}"
            if line.startswith("%begin "): inside = True
            elif inside and line.startswith("%end "): return "\n".join(out)
            elif inside and line.startswith("%error "): raise AssertionError("tmux: " + "\n".join(out))
            elif inside: out.append(line)

    def screen(self) -> str: return self.command("capture-pane -p -t speed")
    def keys(self, *keys: str): self.command("send-keys -t speed " + " ".join(keys))

    def until(self, test, began: float, wait: float = 20) -> float:
        """Milliseconds from `began` to the output that made `test(screen)` true."""
        end, seen = time.perf_counter() + wait, time.perf_counter()
        while True:
            if test(self.screen()): return (seen - began) * 1000
            while True:
                line = self.line(min(end - time.perf_counter(), 1))
                if line is None and time.perf_counter() >= end: raise AssertionError("never came:\n" + self.screen())
                if line is None or line.startswith("%output "): break
            seen = time.perf_counter()

    def settled(self, began: float, quiet: float = .05) -> float:
        """Milliseconds from `began` to the last output before it was quiet."""
        last = None
        while True:
            line = self.line(quiet if last else 5)
            if line is None: break
            if line.startswith("%output "): last = time.perf_counter()
        assert last, "it drew nothing:\n" + self.screen()
        return (last - began) * 1000

    def press(self, *keys: str) -> float:
        began = time.perf_counter()
        assert self.proc.stdin
        self.proc.stdin.write(("send-keys -t speed " + " ".join(keys) + "\n").encode())
        self.proc.stdin.flush()
        return began

    def close(self):
        subprocess.run(["tmux", "-S", self.socket, "kill-server"], stderr=subprocess.DEVNULL)
        self.proc.wait(10)


def made_up(home: Path, repo: Path) -> list[tuple[str, Path]]:
    """THREADS conversations of claude's, the first of them TURNS long."""
    folder = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(repo))
    folder.mkdir(parents=True)
    threads = []
    for t in range(THREADS):
        conv = str(uuid.UUID(int=t + 1))
        log = folder / (conv + ".jsonl")
        with log.open("w") as out:
            for i in range(TURNS if t == 0 else 3):
                for role, text in (("user", f"Orchard{t:02d} count shelf {i}"), ("assistant", f"Shelf {i} has pears.\n\nMark{t:02d}x{i}")):
                    content = text if role == "user" else [dict(type="text", text=text)]
                    out.write(json.dumps(dict(type=role, version="2.1.355", cwd=str(repo), sessionId=conv, uuid=f"{conv}-{i}-{role}",
                              timestamp=f"2026-12-2{(t % 3) + 1}T10:00:00Z",
                              message=dict(role=role, content=content, **(dict(model="claude-opus-5-6", stop_reason="end_turn") if role == "assistant" else {})))) + "\n")
        os.utime(log, (time.time() - t * 60,) * 2)
        threads.append((conv, log))
    return threads


def mallees(home: Path) -> list[int]:
    found = []
    for p in Path("/proc").iterdir():
        if not p.name.isdigit(): continue
        try:
            if os.path.basename(os.readlink(p / "exe")) == os.path.basename(BIN) and f"HOME={home}\0".encode() in (p / "environ").read_bytes(): found.append(int(p.name))
        except OSError: pass
    return found


def cpu_and_memory(home: Path, seconds: float, control: Control) -> tuple[float, float]:
    """Percent of one core, and MB resident, of all of mallee's processes."""
    tick = os.sysconf("SC_CLK_TCK")
    def used() -> float:
        total = 0
        for pid in mallees(home):
            f = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
            total += sum(int(x) for x in f[11:15])
        return total / tick
    before, began = used(), time.perf_counter()
    while time.perf_counter() - began < seconds: control.line(.2)   # (read, or tmux holds mallee back)
    cpu = (used() - before) / (time.perf_counter() - began) * 100
    rss = 0
    for pid in mallees(home):
        for row in Path(f"/proc/{pid}/status").read_text().splitlines():
            if row.startswith("VmRSS:"): rss += int(row.split()[1])
    return cpu, rss / 1024


def p(values: list[float]) -> str: return f"median {statistics.median(values):.1f} ms, worst {max(values):.1f} ms"


def measure(root: Path) -> dict[str, float]:
    home, repo, config, claude = prepare(root)
    claude.write_text(CLAUDE)
    claude.chmod(0o700)
    subprocess.run(["git", "init", "-q", "-b", "main", str(repo)], check=True)
    threads = made_up(home, repo)
    (config / "projects").write_text(str(repo) + "\n")
    agent = home / "bin/writer.py"
    agent.write_text(WRITER)
    out: dict[str, float] = {}
    last = f"Mark00x{TURNS - 1}"
    args = ("claude", "--thread", threads[0][0])

    starts = []
    for _ in range(3):
        c = Control(home, *args)
        starts.append(c.until(lambda s: last in s, c.started))
        c.close()
        end_servers(root)
    out["start_ms"] = statistics.median(starts)
    print(f"start, a 5000-row thread to its last line: {p(starts)}", flush=True)

    c = Control(home, *args)
    c.until(lambda s: last in s, c.started)
    time.sleep(1.5)
    key_ms = []
    for i in range(30):
        began = c.press("-l", "ƶ")
        key_ms.append(c.until(lambda s, n=i % 10: s.count("ƶ") > n, began))
        if i % 10 == 9: c.keys("C-u"); c.until(lambda s: "ƶ" not in s, time.perf_counter())
    out["key_ms"], out["key_worst_ms"] = statistics.median(key_ms), max(key_ms)
    print(f"a key in the message box to the frame: {p(key_ms)}", flush=True)

    scroll_ms = []
    for i in range(20):
        began = c.press("PageUp" if i < 10 else "PageDown")
        scroll_ms.append(c.settled(began))
    out["scroll_ms"] = statistics.median(scroll_ms)
    print(f"a page of scrolling in 5000 rows: {p(scroll_ms)}", flush=True)

    switch_ms = []
    for n in (1, 2, 3, 1, 2, 3):
        screen = c.screen().splitlines()
        row = next((y for y, r in enumerate(screen, 1) if f"Orchard{n:02d}" in r[:36]), None)
        assert row, f"thread {n} isn't in the list:\n" + "\n".join(screen)
        data = f"\033[<0;8;{row}M\033[<0;8;{row}m".encode()
        began = c.press("-H", *(f"{b:02x}" for b in data))
        switch_ms.append(c.until(lambda s, m=f"Mark{n:02d}x2": m in s, began))
        c.until(lambda s: "waking" not in s, began)   # (no other thread is taken up while one starts)
    out["open_ms"], out["switch_ms"] = statistics.median(switch_ms[:3]), statistics.median(switch_ms[3:])
    print(f"a thread opened from the list for the first time (its words; its agent starts): {p(switch_ms[:3])}", flush=True)
    print(f"back to a thread already open: {p(switch_ms[3:])}", flush=True)

    # an agent that takes 3 s to show its box: are the thread's words there before it?
    (home / "slow").touch()
    screen = c.screen().splitlines()
    row = next(y for y, r in enumerate(screen, 1) if "Orchard04" in r[:36])
    began = c.press("-H", *(f"{b:02x}" for b in f"\033[<0;8;{row}M\033[<0;8;{row}m".encode()))
    out["slow_agent_words_ms"] = c.until(lambda s: "Mark04x2" in s, began)
    print(f"a thread's words, its agent taking 3 s to start: {out['slow_agent_words_ms']:.0f} ms", flush=True)
    (home / "slow").unlink()

    time.sleep(3)
    out["rest_cpu"], out["rest_mb"] = cpu_and_memory(home, 6, c)
    print(f"at rest: {out['rest_cpu']:.1f} % CPU, {out['rest_mb']:.0f} MB", flush=True)

    for i, (conv, log) in enumerate(threads[1:WRITERS + 1], 1):
        subprocess.run(["tmux", "-S", str(home / "private.sock"), "new-window" if i > 1 else "new-session", "-d", *(["-s", "shop"] if i == 1 else ["-t", "shop:"]),
                        "-c", str(repo), f"exec python3 {agent} {conv} {log} {repo}"], env=environment(home), check=True)
    time.sleep(4)
    if os.environ.get("SPEED_SHOW"): print(c.screen(), subprocess.run(["tmux", "-S", str(home / "private.sock"), "list-panes", "-a", "-F", "#{pane_id} #{@mallee_state} #{@mallee_conv}"], capture_output=True, text=True).stdout, sep="\n")
    busy_ms = []
    for i in range(30):
        began = c.press("-l", "ƶ")
        busy_ms.append(c.until(lambda s, n=i % 10: s.count("ƶ") > n, began))
        if i % 10 == 9: c.keys("C-u"); c.until(lambda s: "ƶ" not in s, time.perf_counter())
    out["busy_key_ms"], out["busy_key_worst_ms"] = statistics.median(busy_ms), max(busy_ms)
    print(f"a key with {WRITERS} agents writing: {p(busy_ms)}", flush=True)
    out["busy_cpu"], out["busy_mb"] = cpu_and_memory(home, 6, c)
    print(f"{WRITERS} agents writing: {out['busy_cpu']:.1f} % CPU, {out['busy_mb']:.0f} MB", flush=True)
    c.close()
    return out


if __name__ == "__main__":
    ends_cleanly()
    with tempfile.TemporaryDirectory(prefix="sp-", dir="/tmp", ignore_cleanup_errors=True) as directory:
        root = Path(directory).resolve()
        try:
            tmux = subprocess.run(["tmux", "-V"], stdout=subprocess.PIPE, text=True).stdout.strip()
            load = os.getloadavg()[0]
            out = measure(root)
            print(json.dumps(dict(tmux=tmux, load=round(load, 1), load_after=round(os.getloadavg()[0], 1), **{k: round(v, 1) for k, v in out.items()})))
        finally: end_servers(root)
