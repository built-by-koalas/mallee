"""Two isolated Mallee homes via phone_home's SSH stand-in. Run with a Mallee binary."""
import json
import subprocess
import tempfile
from pathlib import Path

from phone_home import agent, binary, prepare, tui_terminal, wait_for

with tempfile.TemporaryDirectory(prefix="mallee-far-", dir="/tmp") as temp:
    root = Path(temp).resolve()
    try:
        home, repo, box = prepare(root)
        for h in (home, box):
            (h/"config/mallee/tui.toml").write_text("new-layout = true\n")
        (home/"config/mallee/runtimes.json").write_text('[{"name":"box","ssh":"box"}]')
        pane = agent(box, box/"garden", "ask edit")
        keys = box/f"chat-box-{pane[1:]}.keys"
        with subprocess.Popen([binary, "api"], env=tui_terminal.environment(home), cwd=repo,
                              text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as api:
            def desk(op, **fields):
                command = dict(op="desk", action=dict(op=op, **fields))
                print(json.dumps(dict(version=1, id=1, command=command)), file=api.stdin, flush=True)
                reply = json.loads(api.stdout.readline())
                assert "result" in reply, reply
                return reply["result"].get("data")

            def until(test):
                for _ in range(100):
                    event = desk("next", wait_ms=250) or {}
                    if value := test(event):
                        return value
                raise AssertionError(event)

            desk("connect", remote=True)
            thread = until(lambda e: next((t["thread"] for t in e.get("threads", [])
                                          if t["thread"].startswith("@box/claude:")), None))
            assert desk("request", method="open", params=dict(thread=thread)).get("result")
            state = until(lambda e: e if e.get("asks") and e["asks"].get("whole") else None)
            question = state["asks"]
            assert question["machine"] == "box" and "a.rs" in question["text"], question
            params = dict(thread=thread, target=state["target"], question=question, n=[question["once"]])

            def answer(key, **changes):
                return desk("request", method="answer", key=key, params=dict(params, **changes))

            assert "error" in answer("wrong-host", target=dict(state["target"], machine="other"))
            assert "error" in answer("wrong-folder", question=dict(question, cwd="/other"))
            assert "error" in answer("wrong-process", target=dict(state["target"], pid=0))
            assert not keys.exists()
            approved = answer("approve-once")
            assert approved.get("result") is True, approved
            wait_for(lambda: keys.exists() and keys.read_bytes() == b"1", "exact choice did not arrive")
            assert "error" in answer("stale-card")
            assert keys.read_bytes() == b"1"
            desk("close")
            print("Remote edit accepted once, stale and mismatched requests refused")
    finally:
        for socket in root.glob("*/private.sock"):
            if socket.is_socket():
                subprocess.run(["tmux", "-S", str(socket), "kill-server"], capture_output=True)
