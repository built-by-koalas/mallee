"""python3 tests/threads.py target/release/mallee -- local and simulated remote thread reads."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

binary = Path(sys.argv[1]).resolve()

with tempfile.TemporaryDirectory() as folder:
    home = Path(folder).resolve()
    config = home / "config"
    repo = home / "repo"
    repo.mkdir()
    env = {"HOME": str(home), "PATH": f"{home}:/bin:/usr/bin", "XDG_CONFIG_HOME": str(config)}
    (config / "mallee").mkdir(parents=True)
    (config / "mallee/runtimes.json").write_text('[{"name":"lab","ssh":"test.invalid"}]')
    (config / "mallee/projects").write_text(str(repo) + "\n")
    (home / "ssh").write_text('#!/bin/sh\ncase "$*" in *show*) cat "$HOME/show" ;; *) cat "$HOME/search" ;; esac\n')
    (home / "ssh").chmod(0o700)
    directory = home / ".codex/sessions/2026/01/01"
    directory.mkdir(parents=True)
    session = "12345678-abcd"
    rows = [{"type": "session_meta", "payload": {"cwd": str(repo), "id": session}}]
    for i in range(50):
        rows.append({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"text": f"needle {i}"}]}})
    (directory / f"rollout-2026-01-01T00-00-00-{session}.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
    remote = {"n": 1, "kind": "said", "text": "needle " + "x" * (1 << 20)}
    (home / "search").write_text(json.dumps([{"session": "other", "matches": [remote]}]))
    (home / "show").write_text(json.dumps({"turns": [remote]}))

    def run(*args: str, stdin: str = "") -> str:
        return subprocess.check_output([binary, *args], cwd=repo, env=env, text=True, input=stdin, timeout=25)

    assert run("thread", "list").startswith("needle 0")
    assert run("thread", "show", session[:8], "--last", "1").startswith("needle 0")
    assert json.loads(run("thread", "list", "--json"))[0]["session"] == session
    found = {h["session"]: h for h in json.loads(run("thread", "search", "needle", "--all", "--json"))}
    assert found["other"]["machine"] == "lab" and found["other"]["matches"] == [remote]
    assert len(found[session]["matches"]) == 50
    calls = [("conversation", {"id": session, "cwd": str(repo), "turn": 25}),
             ("conversation", {"id": "other", "machine": "lab"}), ("recall", {"text": "needle"})]
    requests = "".join(json.dumps({"id": i, "jsonrpc": "2.0", "method": "tools/call", "params": {"name": name, "arguments": args}}) + "\n"
                       for i, (name, args) in enumerate(calls))
    answers = [json.loads(line)["result"] for line in run("mcp", stdin=requests).splitlines()]
    assert not any(a["isError"] for a in answers)
    local, away, recall = (a["content"][0]["text"] for a in answers)
    assert "[25] person: needle 24" in local and local.count("person:") == 40
    assert away.startswith("[1] agent: needle ") and len(away) < 1600
    assert "needle 0" in recall and "machine lab" in recall
    print("PASS  Full search results, large SSH reply, local and remote MCP conversation and recall.")

    def git(*args: str) -> str:
        return subprocess.check_output(["git", "-c", "user.name=Test", "-c", "user.email=test@example.org", *args],
                                       env=env, cwd=repo, text=True).strip()

    git("init", "-q")
    (repo / "tracked").write_text("first line\n")
    git("add", "tracked")
    git("commit", "-qm", "initial")
    short = git("rev-parse", "HEAD")[:7]
    source = next(directory.glob("*.jsonl"))
    with source.open("a") as log:
        def item(**payload):
            print(json.dumps({"type": "response_item", "payload": payload}), file=log)

        item(type="message", role="user", content=[{"text": f"mention {short}"}])
        log.flush()
        assert f"names {short}" in run("thread", "why", "HEAD")
        item(type="function_call_output", output=f"[main (root-commit) {short}] initial")
        item(type="message", role="user", content=[{"text": "next task"}])
    why = run("thread", "why", "tracked:1")
    assert f"committed {short} initial" in why and f"asked: mention {short}" in why and "next task" not in why
    print("PASS  Commit lookup by file and line, prior request and mention fallback.")
