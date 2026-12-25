"""python3 tests/discoveries.py target/debug/mallee"""
import json
from pathlib import Path
import subprocess
import tempfile
import time

from tui_terminal import BIN, environment
from efficiency import compare_briefs


def check(home: Path) -> None:
    env = environment(home)
    root = home / "garden"
    root.mkdir()

    def run(*args: str, refused: bool = False) -> str:
        proc = subprocess.run(args, cwd=root, env=env, text=True, capture_output=True, timeout=30)
        assert (proc.returncode != 0) == refused, (args, proc)
        return proc.stdout.strip()

    def claims(*args: str, refused: bool = False) -> str:
        return run(BIN, "context", "discoveries", *args, refused=refused)

    def states() -> dict[str, str]:
        rows = (json.loads(line) for line in claims().splitlines())
        return {r["claim"]["kind"]: r["status"] for r in rows}

    run("git", "init", "-q")
    main = root / "main.rs"
    main.write_text("// private message that must remain in this file")
    run("git", "add", "main.rs")
    run("git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "base")
    permitted = ("--for", "codex,claude", "main.rs")
    key = claims("add", "file", *permitted)
    assert claims("add", "file", *permitted) == key
    claims("add", "all_entries", *permitted)
    assert states() == {"file": "observed", "all_entries": "hypothesis"}
    assert "private message" not in (root / ".git/mallee/discoveries.json").read_text()
    def brief(agent="codex", task="Review main"):
        return run(BIN, "context", "brief", agent, task)

    review = brief()
    assert review.count("main.rs") == 1 and "hypothesis" not in review and "private message" not in review, review
    assert brief("claude") == review and not brief("grok") and not brief(task="Review sidebar")
    (home / "bin").mkdir()
    agent = home / "bin/claude"
    agent.write_text('#!/bin/sh\nread -r line\nprintf "%s\\n" "$line" > "$HOME/received"\nsleep 60\n')
    agent.chmod(0o700)
    received = home / "received"
    try:
        sessions = home / ".codex/sessions/2026/01/01"
        sessions.mkdir(parents=True)
        thread = "12345678-abcd"
        rows = [dict(type="session_meta", payload=dict(cwd=str(root), id=thread))]
        for text in ["First goal", "private middle turn", "Last request"]:
            rows.append(dict(type="response_item", payload=dict(type="message", role="user", content=[dict(text=text)])))
        (sessions / f"rollout-2026-01-01T00-00-00-{thread}.jsonl").write_text("".join(json.dumps(row) + "\n" for row in rows))
        thread = thread[:8]
        start = (BIN, "sub", "start", "claude", "--headless")
        run(*start, "--independent", "--fresh-from", thread, "Review main", refused=True)
        for name, flags in [("reviewer", ["--independent"]), ("plain", ["--independent", "--no-brief"]),
                            ("summary", ["--fresh-from", thread])]:
            pinned = ["--route", "review", "--model", "sonnet"] if name == "reviewer" else []
            result = run(*start, "--name", name, *pinned, *flags, "Review main")
            if pinned:
                assert "Kept claude" in result and "pinned" in result, result
            for _ in range(100):
                if received.exists() and received.stat().st_size:
                    break
                time.sleep(.1)
            message = received.read_text()
            assert "Review main" in message and ("main.rs" in message) == (name == "reviewer"), message
            assert "hypothesis" not in message and "private message" not in message
            if name == "summary":
                assert "First goal" in message and "Last request" in message and "private middle turn" not in message, message
            received.unlink()
        task = "Investigate #42"
        run(*start, "--name", "owner", task)
        tmux = ("tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"])
        panes = run(*tmux, "list-panes", "-a", "-F", "#{pane_id} #{@mallee_name}")
        owner = next(row.split()[0] for row in panes.splitlines() if row.endswith(" owner"))
        run(*tmux, "set-option", "-p", "-t", owner, "@mallee_state", "working")
        policy = root / ".git/mallee/config.toml"
        policy.write_text("[efficiency]\ncoordination = false\n")
        run(*start[:-1], "--coordinate", task, refused=True)
        policy.write_text("[efficiency]\nsharing = false\n")
        result = run(*start[:-1], "--coordinate", task)
        assert "already owns" in result, result
        assert panes == run(*tmux, "list-panes", "-a", "-F", "#{pane_id} #{@mallee_name}")
        policy.unlink()
    finally:
        subprocess.run(["tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"], "kill-server"], env=env)
    policy = root / ".git/mallee/config.toml"
    stable = [review, brief(task="Check main")]
    assert brief(task=review) == review
    policy.write_text("[efficiency]\nstable_context = false\n")
    minimal = [brief(), brief(task="Check main")]
    for task, a, b in zip(["Review main", "Check main"], stable, minimal):
        for msg in (a, b):
            assert msg.count(task) == msg.count("main.rs") == 1 and "Verify current behavior" in msg
    comparison = compare_briefs(minimal, stable)
    print(comparison)
    assert comparison["stable"]["shared_prefix_bytes"] > comparison["minimal"]["shared_prefix_bytes"]
    policy.write_text("[efficiency]\nsharing = false\n")
    assert not brief()
    policy.unlink()
    main.chmod(0)
    try:
        assert not brief()
    finally:
        main.chmod(0o644)
    assert brief() == review
    (root / "another.rs").write_text("fn main() {}")
    assert states() == {"file": "observed", "all_entries": "needs verification"}
    main.write_text("changed")
    assert states()["file"] == "needs verification"
    assert not brief()
    key = claims("add", "file", *permitted)
    assert "local changes" in brief()
    claims("rm", key)
    assert not brief()
    assert "file" not in states()
    (root / ".env").write_text("PRIVATE=value")
    claims("add", "file", "--for", "codex", ".env", refused=True)
    claims("add", "file", "--for", "anyone", "main.rs", refused=True)
    print("PASS  repository evidence, recipients, deletion, hypotheses and invalidation")


with tempfile.TemporaryDirectory() as tmp:
    check(Path(tmp).resolve())
