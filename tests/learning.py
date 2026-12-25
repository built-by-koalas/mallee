"""Offline background admission and evidence checks. Uses only a temporary CLI stand-in."""
import fcntl
import json
import subprocess
import tempfile
import time
from pathlib import Path
from tui_terminal import BIN, environment

with tempfile.TemporaryDirectory() as directory:
    home = Path(directory).resolve()
    env = environment(home)
    repo = home / "repo"
    repo.mkdir()
    def run(*args, fail=False, data=""):
        p = subprocess.run(args, cwd=repo, env=env, capture_output=True, text=True, input=data, timeout=20)
        assert (p.returncode != 0) == fail, (args, p)
        return p.stdout.strip()

    run("git", "init", "-q")
    for name in ("test.rs", "main.rs"):
        (repo / name).write_text("do not send")
    run("git", "add", ".")
    run("git", "-c", "user.name=Test", "-c", "user.email=t@example.invalid", "commit", "-qm", "base")
    cli = home / "bin/claude"
    cli.parent.mkdir()
    cli.write_text("""#!/bin/sh
if [ "$1" = auth ]; then
  echo '{"authMethod":"claude.ai","loggedIn":true}'
  exit
fi
echo "$@" >> "$HOME/calls"
echo '{"result":"1","is_error":false,"usage":{"input_tokens":82},"total_cost_usd":0.01}'
""")
    cli.chmod(0o700)
    context = (BIN, "context")
    key = run(*context, "discoveries", "add", "entry", "--for", "claude", "main.rs", "test.rs")
    learn = (*context, "learn")
    assert json.loads(run(*learn))["main.rs"] == [key]
    run(*learn, key, fail=True)
    folder = repo / ".git/mallee"
    policy = folder / "config.toml"
    settings = """[efficiency]
proactive = true
[learning]
claude_subscription = true
model = "sonnet"
reserve = {"5 hours" = 25, week = 40}
max_input_bytes = 512
max_cost_usd = 0.04
"""
    policy.write_text(settings)
    run(*learn, key, fail=True)
    transcript = home / ".claude/projects/test/test.jsonl"
    transcript.parent.mkdir(parents=True)
    transcript.touch()
    run(BIN, "status-line", "on")
    now = int(time.time())
    data = dict(session_id="test", transcript_path=str(transcript), cwd=str(repo),
                rate_limits=dict(five_hour=dict(used_percentage=20, resets_at=now+600),
                                 seven_day=dict(used_percentage=30, resets_at=now+12000)))
    run(BIN, "status-line", data=json.dumps(data))
    time.sleep(6)  # The previous empty capacity snapshot lasts five seconds.
    policy.write_text(settings.replace("512", "10"))
    run(*learn, key, fail=True)
    assert not (home / "calls").exists()
    policy.write_text(settings)
    with (folder / "learning/.mallee.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        pending = subprocess.Popen([*learn, key], cwd=repo, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        time.sleep(.3)
        policy.write_text(settings.replace("proactive = true", "proactive = false"))
    _, refused = pending.communicate(timeout=10)
    assert pending.returncode and b"off" in refused, refused
    policy.write_text(settings)
    tmux = ("tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"])
    try:
        pane = run(*tmux, "new-session", "-d", "-P", "-F", "#{pane_id}", "sleep 30")
        for keyname, value in [("agent", "claude"), ("pending", "foreground")]:
            run(*tmux, "set-option", "-pt", pane, "@mallee_" + keyname, value)
        run(*learn, key, fail=True)
        assert not (home / "calls").exists()
    finally:
        subprocess.run([*tmux, "kill-server"], env=env)
    assert json.loads(run(*learn, key))["suggested_first"] == 1
    run(*learn, key, fail=True)
    calls = (home / "calls").read_text()
    assert calls.count("--max-budget-usd 0.04") == 1 and "do not send" not in calls
    assert json.loads((folder / "learning/usage.jsonl").read_text().splitlines()[-1])["usage"]["input_tokens"] == 82
    (repo / "main.rs").write_text("changed")
    assert "suggested_first" not in run(*context, "discoveries", "list")
    assert json.loads(run(*learn)) == {}
    print("PASS  opt-in, missing capacity, budget, one call, accounting and invalidation")
