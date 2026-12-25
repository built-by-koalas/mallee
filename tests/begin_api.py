"""Run python3 tests/begin_api.py target/debug/mallee. Only a private server and a pretend Claude."""
import json
from pathlib import Path
import subprocess
import tempfile
import time

import tui_terminal as ui


def exercise(root):
    home, repo, config, agent = ui.prepare(root)
    env = dict(ui.environment(home), SHELL="/bin/sh", XDG_CACHE_HOME=str(home / "cache"))
    socket = env["MALLEE_MUX_TMUX_SOCKET"]
    (config / "projects").write_text(f"{repo}\n")
    (config / "tui.toml").write_text("new-layout = true\n")

    def run(*args):
        return subprocess.check_output(args, env=env, cwd=repo, text=True).strip()

    run("git", "init", "-q", "-b", "main")
    run("git", "-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "--allow-empty", "-m", "base")

    def session(key):
        with subprocess.Popen([ui.BIN, "api"], cwd=repo, env=env, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, text=True) as api:
            def call(op, **params):
                print(json.dumps(dict(version=1, id=1, command=dict(op=op, **params))), file=api.stdin, flush=True)
                reply = json.loads(api.stdout.readline())
                assert "result" in reply, reply
                return reply["result"].get("data")

            def desk(op, **params):
                return call("desk", action=dict(op=op, **params))

            desk("connect")
            for _ in range(40):
                if (desk("next", wait_ms=250) or {}).get("event") == "home":
                    break
            else:
                raise AssertionError("no home event")
            reply = call("begin", project=str(repo), place="own", agent="claude", text="Hello forest", key=key)
            choice = call("places", project=str(repo))["last"]
            desk("close")
            return reply, choice

    try:
        agent.write_text("#!/bin/sh\nexit 1\n")
        agent.chmod(0o700)
        failed, choice = session("failed-start")
        assert failed.get("code") == "not_started" and choice is None, (failed, choice)
        assert run("git", "branch", "--list") == "* main"
        assert not list(root.glob("garden.*"))
        agent.write_text(r'''#!/bin/sh
printf '\n──────────\n❯ \n──────────\n? for shortcuts\n'
while IFS= read -r line; do printf '%s\n' "$line" >> "$HOME/sent"; done
''')
        first, choice = session("repeat-start")
        assert first.get("result", {}).get("thread"), first
        assert choice == dict(place="own", agent="claude", model=""), choice
        assert session("repeat-start") == (first, choice)
        assert len(list(root.glob("garden.*"))) == 1
        for _ in range(30):
            if (home / "sent").exists():
                break
            time.sleep(.1)
        assert (home / "sent").read_text().splitlines() == ["Hello forest"]
    finally:
        subprocess.run(["tmux", "-S", socket, "kill-server"], env=env, stderr=subprocess.DEVNULL)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
        exercise(Path(tmp).resolve())
