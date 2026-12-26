"""Run with a real Codex CLI, a private tmux socket and a disposable offline provider."""
import json
from pathlib import Path
import subprocess
import tempfile
import os, signal, time

import tui_terminal as tui

with tempfile.TemporaryDirectory(dir="/tmp",ignore_cleanup_errors=True) as root:
    home = Path(root).resolve()
    repo = home / "repo"
    repo.mkdir()
    env = tui.environment(home)

    def run(*args):
        return subprocess.check_output(args, env=env, cwd=repo, text=True, timeout=40)

    def updates(*args):
        return run(tui.BIN, "sub", "codex-updates", *args)

    def start(name, *flags):
        return run(tui.BIN, "sub", "start", "codex", "--new", "--name", name, *flags, "Say hello")

    run("git", "init", "-q")
    codex = home / ".codex"
    codex.mkdir()
    config = codex / "config.toml"
    config.write_text(f"""model_provider = "isolated"
model = "gpt-5"
[model_providers.isolated]
name = "isolated"
base_url = "http://127.0.0.1:1/v1"
wire_api = "responses"
[projects."{repo}"]
trust_level = "trusted"
""")

    def hook(command):
        (codex / "hooks.json").write_text(json.dumps({"hooks": {"SessionStart": [
            {"hooks": [{"type": "command", "command": command}]}
        ]}}))

    hook("/usr/bin/true")
    try:
        assert "inherit" in updates()
        updates("off")
        assert "checks: off" in updates()
        assert "started on its task" in start("first", "--mode", "plan")
        hook("/usr/bin/true changed")
        updates("inherit")
        (home / "config/mallee/tui.toml").write_text('new-layout = true\nprotocol = []\n')
        assert "mallee sub terminal second" in start("second", "--terminal")
        assert "started on its task" in start("third", "--mode", "edits")
        assert "trusted_hash" not in config.read_text()
        assert not Path(env["MALLEE_MUX_TMUX_SOCKET"]).exists()
        wires = list((home / ".cache/mallee/streams").glob("w-*/wire"))
        assert len(wires) == 3 and all(w.read_text() == "codex" for w in wires)
        turns = [json.loads(line)["params"] for w in wires
                 for line in w.with_name("in.jsonl").read_text().splitlines()
                 if json.loads(line).get("method") == "turn/start"]
        assert len(turns) == 3
        assert all(t["sandboxPolicy"]["type"] == "readOnly" for t in turns)
        assert sum(t.get("collaborationMode", {}).get("mode") == "plan" for t in turns) == 1
        print("PASS  plan, terminal and edits use app-server without trusting hooks")
        def api(command):
            reply = subprocess.run([tui.BIN, "api"], env=env, cwd=repo, text=True,
                                   input=json.dumps({"version":1,"id":1,"command":command})+"\n",
                                   capture_output=True, check=True, timeout=40)
            result = json.loads(reply.stdout)
            assert "result" in result, result
            return result["result"]["data"]
        tab = api({"op":"agent","provider":"codex"})["id"]
        try:
            def wait_for(text):
                for _ in range(60):
                    screen = api({"op":"terminal","action":{"op":"screen","tab":tab}})
                    if text in screen: return
                    time.sleep(.1)
                raise AssertionError(screen)
            wait_for("Hooks need review")
            sock = next((home / "config/mallee/web").glob("pty-*"))
            run("tmux", "-S", str(sock), "send-keys", "-t", "tab-"+tab, "Escape")
            wait_for("Ask Codex to do anything")
            assert "trusted_hash" not in config.read_text()
            print("PASS  standalone Codex opens its new thread without resuming a missing rollout")
        finally:
            api({"op":"terminal","action":{"op":"terminate","tab":tab}})
    finally:
        for sock in (home / "config/mallee/web").glob("pty-*"):
            if sock.is_socket():
                subprocess.run(["tmux", "-S", str(sock), "kill-server"], env=env, capture_output=True)
        for pid in (home / ".cache/mallee/streams").glob("w-*/pid"):
            try:
                os.killpg(int(pid.read_text()), signal.SIGTERM)
            except ProcessLookupError:
                pass

        for _ in range(50):
            if not any(Path(f.read_text(), "s").exists() for f in (home / ".cache/mallee/streams").glob("w-*/sock")):
                break
            time.sleep(.1)
