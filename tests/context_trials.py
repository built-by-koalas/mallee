"""Offline, isolated opt-in context comparison. No live provider."""
import json
from pathlib import Path
import subprocess
import tempfile
import time
from tui_terminal import BIN, environment

with tempfile.TemporaryDirectory() as directory:
    home = Path(directory).resolve()
    env = environment(home)
    repo = home / "repo"
    repo.mkdir()
    def run(*args, fail=False):
        p = subprocess.run(args, cwd=repo, env=env, text=True, capture_output=True, timeout=30)
        assert (p.returncode != 0) == fail, (args, p)
        return p.stdout

    run("git", "init", "-q")
    (repo / "guide.md").write_text("Local guide")
    run("git", "add", "guide.md")
    run("git", "-c", "user.name=Test", "-c", "user.email=t@example.invalid", "commit", "-qm", "base")
    run(BIN, "context", "discoveries", "add", "file", "--for", "claude", "guide.md")
    cli = home / "bin/claude"
    cli.parent.mkdir()
    cli.write_text("""#!/bin/sh
read -r line
printf '%s' "$line" > "$HOME/message"
echo "$@" >> "$HOME/args"
sleep 90
""")
    cli.chmod(0o700)
    folder = repo / ".git/mallee"
    policy = folder / "config.toml"
    message = home / "message"
    try:
        for i in range(8):
            if i == 6:
                policy.write_text("[efficiency]\nexperiments = true\n")
            task = f"Read guide.md and check example {i}"
            result = run(BIN, "sub", "start", "claude", "--headless", "--mode", "ask", "--name", f"docs-{i}",
                         "--model", "sonnet", "--low-risk", "docs", task)
            assert "Context v1" in result, result
            for _ in range(100):
                if message.exists() and message.stat().st_size:
                    break
                time.sleep(.1)
            prompt = message.read_text()
            message.unlink()
            assert task in prompt and "Verify current behavior" in prompt and "guide.md" in prompt
            rows = json.loads((folder / "evaluation/context.json").read_text())
            row = rows[-1]
            assert row["strategy"] == ("task-first" if i == 6 else "stable"), row
            report = (BIN, "context", "outcome", row["id"])
            if i == 6:
                run(*report, "diagnostics", "accepted")
                run(*report, "accepted", fail=True)
            else:
                run(*report, "accepted")
        assert all("sonnet" in line for line in (home / "args").read_text().splitlines())
        assert rows[6]["attempts"] == ["diagnostics", "accepted"]
        print("PASS  six baselines, one opt-in trial, pinned model, complete retries and rollback")
    finally:
        subprocess.run(["tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"], "kill-server"], env=env)
