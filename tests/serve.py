"""python3 tests/serve.py target/release/mallee -- exercise an idle tab and a cold thread list."""
import json
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

binary = Path(sys.argv[1]).resolve()


def rss(pid: int) -> int:
    return int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)])) // 1024


with tempfile.TemporaryDirectory() as folder:
    home = Path(folder).resolve()
    (home / "git").symlink_to(shutil.which("git"))
    for program in ("pi", "tmux"):
        probe = home / program
        probe.write_text(f'#!/bin/sh\necho "$@" >> "$HOME/{program}-probes"\nexit 1\n')
        probe.chmod(0o700)
    env = {"HOME": str(home), "PATH": f"{home}:/bin:/usr/bin", "MALLEE_START": "here", "MALLEE_MUX_TMUX_SOCKET": str(home / "mux")}
    root = home / "repo"
    root.mkdir()
    subprocess.run(["git", "init", "-q"], cwd=root, env=env, check=True)
    history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(root))
    history.mkdir(parents=True)
    line = json.dumps({"type": "user", "message": {"content": "a" * 2048}}) + "\n"
    for i in range(32):
        (history / f"thread-{i}.jsonl").write_text('{"type":"user","message":{"content":"first"}}\n' + line * 799)
    with subprocess.Popen([binary, "serve", "--new"], cwd=root, env=env, text=True,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as tab:
        try:
            assert json.loads(tab.stdout.readline())["event"] == "opened"
            time.sleep(2)
            idle = rss(tab.pid)
            assert not (home / "pi-probes").exists(), "idle tab launched an agent to list models"
            assert not (home / "tmux-probes").exists(), "idle tab asked tmux about an empty pane"
            replies, _ = tab.communicate('{"id":1,"method":"threads"}\n{"id":2,"method":"quit"}\n', timeout=30)
        finally:
            if tab.poll() is None:
                tab.kill()
    answers = [v for v in map(json.loads, replies.splitlines()) if "id" in v]
    assert [v["id"] for v in answers] == [1, 2] and answers[-1]["result"] is True
    heads = answers[0]["result"]
    assert {h["id"] for h in heads} == {f"thread-{i}" for i in range(32)}
    assert all(h["asked"] == "first" and h["turns"] == 800 for h in heads)
    print(f"Idle tab with 50 MiB of transcript text: {idle} MiB RSS. Listed {len(heads)} threads on request.")
    assert idle < 50, "idle tab retained a full copy of the repository history"

    # A blank line and a bad request leave the queue usable. EOF drains it and ends serve.
    replies = subprocess.check_output([binary, "serve", "--new"], cwd=root, env=env, text=True,
                                      input='\n{\n{"method":"state","id":3}\n{"method":"turns","id":4}\n', timeout=10)
    answers = [v for v in map(json.loads, replies.splitlines()) if "id" in v]
    assert [v["id"] for v in answers] == [None, 3, 4]
    assert "error" in answers[0] and answers[1]["result"]["event"] == "state" and answers[2]["result"] == []
