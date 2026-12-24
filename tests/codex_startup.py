"""Run with a real Codex CLI, a private tmux socket and a disposable offline provider."""
import json
from pathlib import Path
import subprocess
import tempfile
import time

import tui_terminal as tui

with tempfile.TemporaryDirectory(dir="/tmp") as root:
    home = Path(root).resolve()
    repo = home / "repo"
    repo.mkdir()
    env = tui.environment(home)

    def run(*args):
        return subprocess.check_output(args, env=env, cwd=repo, text=True, timeout=40)

    def tmux(*args):
        return run("tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"], *args)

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
        first = start("first")
        assert "Hooks need review" in first and "Skipping once" in first
        # Explicitly trust the sole inert fixture in this temporary home.
        assert "1 hook is new or changed" in tmux("capture-pane", "-pt", "%0")
        tmux("send-keys", "-t", "%0", "Down", "Enter")
        for _ in range(50):
            if "trusted_hash" in config.read_text():
                break
            time.sleep(.1)
        assert "started on its task" in start("second")
        flags = "check_for_update_on_startup=false"
        assert tmux("list-panes", "-a", "-F", "#{pane_start_command}").count(flags) == 2
        assert "check_for_update_on_startup" not in config.read_text()
        hook("/usr/bin/true changed")
        updates("inherit")
        (home / "config/mallee/tui.toml").write_text('protocol = ["codex"]\n')
        assert "Hooks need review" in start("third", "--terminal")
        assert tmux("list-panes", "-a", "-F", "#{pane_start_command}").count(flags) == 2
        print("PASS  two helpers share the explicit decisions, changed hook needs review")
    finally:
        subprocess.run(["tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"], "kill-server"], env=env)
