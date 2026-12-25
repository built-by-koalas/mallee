"""Focus belongs to one window. Use the disposable frame fixture and its fake agents."""
import json
import subprocess
import sys

from frame_terminal import ui


def decide(s, wait, click):
    root = ui.HOME / "code/sydney"

    def ask(**cmd):
        request = json.dumps(dict(version=1, id=17, command=cmd)) + "\n"
        response = subprocess.run([ui.BIN, "api"], cwd=root, env=ui.env(), input=request,
                                  check=True, capture_output=True, text=True, timeout=15)
        reply = json.loads(response.stdout)
        assert "result" in reply, reply
        return reply["result"]["data"]

    def act(op, **args):
        return ask(op="act", app="brief", action=dict(op=op, id="topic", **args))

    def answers():
        state = next(app["state"] for app in ask(op="sync")["apps"] if app["manifest"]["id"] == "brief")
        return state["records"][0]["runs"][0]["run"]["answered"]

    rev = ask(op="edit", revision=0, edit=dict(op="starter"))["revision"]
    ask(op="edit", revision=rev, edit=dict(op="install"))
    act("create", title="Fixture", fields={})
    stamp = ask(op="preview", app="brief", record="topic", factory="summarize")["stamp"]
    origin = dict(cwd=str(root), id="a1b2c3d4-fix-empty", agent="claude")
    run = act("start", factory="summarize", stamp=stamp, request="test", origin_thread=origin)["records"][0]["runs"][0]["run"]
    act("submit", run=run["id"], revision=run["revision"], output="Source: example")
    s.keys("C-q", "F", "Down", "Down", "Enter")
    wait("Approve Brief?")
    s.keys("C-q", "j", "Enter")
    wait("Choose an answer first.")
    click("3 Stop")
    wait("Ends the run")
    s.keys("2", "Enter")
    wait("Say what should change first.")
    assert not answers()
    s.keys("lit:Check 3 sources")
    wait("Check 3 sources")
    if "--narrow" in sys.argv:
        click("Send answer")
    else:
        s.keys("Enter")
    wait("Back to the terminal", "Approve Brief?")
    answer, = answers()
    assert answer["pick"] == "send_back" and answer["reason"] == "Check 3 sources", answer
    print("Only explicit submission answered the linked run")


def play():
    if "--narrow" in sys.argv:
        ui.COLS, ui.ROWS = 80, 30
    ui.make_home()
    s = ui.new_frame()
    try:
        def wait(text, gone=None):
            return s.wait(text, gone, secs=12)

        def focus(*keys):
            s.keys("C-q", "F")
            wait("Only the conversation")
            s.keys(*keys, "Enter")

        def click(word):
            row, text = next((i, t) for i, t in enumerate(wait(word).splitlines()) if word in t)
            col = text.index(word) + 2
            s.keys(f"lit:\x1b[<0;{col};{row+1}M\x1b[<0;{col};{row+1}m")

        if "--decision" in sys.argv:
            return decide(s, wait, click)
        click("Focus")
        click("Only the conversation")
        click("Everything")
        wait("Both tests pass", "Everything")
        s.keys("lit:hold my draft")
        focus("Down")
        wait("hold my draft", "PROJECTS")
        wait("Everything")
        s.keys("C-q", "F")
        wait("Both tests pass", "Everything")
        print("Prompt restores the thread and draft", flush=True)
        focus("Down", "Down")
        wait("‹ Back")
        s.keys("lit:echo code''ready", "Enter")
        wait("codeready")
        s.keys("C-q", "J")
        wait("Back to the terminal")
        s.keys("lit: safely")
        wait("hold my draft safely")
        s.keys("C-q", "K")
        wait("Write to the agent")
        s.keys("lit:echo code''again", "Enter")
        wait("codeagain")
        s.keys("C-q", "F")
        wait("codeagain", "Everything")
        print("Code switches between the shell and the agent", flush=True)
        focus("Up")
        wait("About src/search.js")
        s.keys("lit:]c", "C-q", "j")
        wait("Back to the terminal")
        s.keys("C-u")
        wait("Back to the terminal", "hold my draft")
        s.keys("Down")
        wait("About test/search.test.js")
        s.keys("C-q", "j", "Up")
        wait("About src/search.js")
        s.keys("C-q", "F")
        wait("‹ Back", "Everything")
        print("Review changes files and returns to the tabs", flush=True)
    finally:
        s.close()


if __name__ == "__main__":
    with ui.TEMP:
        try:
            play()
        finally:
            for socket in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME / "private.sock"]:
                if socket.is_socket():
                    ui.sh("tmux", "-S", str(socket), "kill-server", env=ui.env(), check=False)
