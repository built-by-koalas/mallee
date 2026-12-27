"""Drive the opt-in app builder from a private, fictional terminal."""
import json
from pathlib import Path
import sys
from frame_terminal import ui


def play():
    ui.COLS = int(sys.argv[2])
    ui.ROWS = 50 if ui.COLS == 200 else 30
    ui.make_home()
    editor = ui.HOME/"bin/test-editor"
    editor.write_text('#!/bin/sh\nprintf Write >"$2"\n')
    editor.chmod(0o755)
    base_env = ui.env
    ui.env = lambda: {**base_env(), "EDITOR": str(editor)}
    pi = ui.HOME/"bin/pi"
    pi.write_text("#!/bin/sh\ncat >/dev/null\necho 'Sample was written'\n")
    pi.chmod(0o755)
    edits = [
        dict(op="add_step",factory="work",kind="agent",at="end"),
        dict(op="assign",factory="work",step="worker-1",agent="pi"),
        dict(op="add_step",factory="work",kind="command",at="end"),
        dict(op="set_step",factory="work",step="command-1",field="text",value="true"),
        dict(op="add_step",factory="work",kind="decision",at="end"),
    ]
    reply=json.dumps(dict(is_error=False,result=json.dumps(edits)))
    (ui.HOME/"bin/claude").write_text("#!/bin/sh\ncat >/dev/null\ncat <<'END'\n"+reply+"\nEND\n")
    s = ui.new_frame()
    try:
        def wait(text,gone=None):
            return s.wait(text,gone,secs=7)
        s.keys("C-z","e","G","Up","Up","Up","Enter")
        wait("No apps yet")
        if "--import" in sys.argv:
            folder = ui.HOME/"code/sydney/example"
            folder.mkdir()
            source = (Path(__file__).resolve().parents[1]/"examples/apps/brief/mallee.toml").read_text()
            manifest = folder/"mallee.toml"
            manifest.write_text(source)
            s.keys("f")
            wait("Folder containing mallee.toml")
            s.keys("lit:example","Enter")
            wait("Not installed")
            s.keys("I")
            wait("New permissions")
            assert "records" in s.text() and "factories" in s.text()
            s.keys("Enter")
            wait("Not installed","Install these changes?")
            assert not ui.run_api(op="sync")["apps"]
            s.keys("I")
            wait("Install these changes?")
            s.keys("Right","Enter")
            wait("Installed. Nothing started.")
            assert ui.run_api(op="sync")["apps"][0]["manifest"]["id"]=="brief"
            assert manifest.read_text()==source
            print("Imported a local folder after reviewing permissions",ui.COLS)
            return
        s.keys("n")
        wait("Not installed")
        initial=ui.run_api(op="draft")["source"]
        if "--suggest" in sys.argv:
            s.keys("lit::")
            wait("Describe a change")
            s.keys("lit:Write something and check it","Enter")
            wait("Enter Apply")
            assert "New · " in s.text()
            assert ui.run_api(op="draft")["source"]==initial
            s.keys("Enter")
            wait("1 change, not installed")
        else:
            s.keys("a")
            wait("3  Your decision")
            s.keys("1")
            wait("1 change, not installed")
            s.keys("Enter")
            wait("External worker")
            s.keys("g")
            wait("3  Pi")
            s.keys("3")
            wait("Agent          pi")
            s.keys("n")
            wait("Enter save")
            s.keys("C-e")
            wait("Write")
            s.keys("Enter")
            wait("Write","Enter save")
            s.keys("Escape")
            wait("3 changes, not installed")
            s.keys("a","2")
            wait("Fill in this step")
            s.keys("Enter")
            wait("t  Command")
            s.keys("t")
            wait("Enter save")
            s.keys("lit:true","Enter")
            wait("true","Enter save")
            s.keys("Escape")
            wait("5 changes, not installed")
            s.keys("a","3")
            wait("6 changes, not installed")
            before=ui.run_api(op="draft")["source"]
            s.keys("K")
            wait("7 changes, not installed")
            moved=ui.run_api(op="draft")["source"]
            assert moved.index('id = "review-1"') < moved.index('id = "command-1"')
            s.keys("u")
            wait("6 changes, not installed")
            assert ui.run_api(op="draft")["source"]==before
            s.keys("Up","A")
            wait("3  Your decision")
            s.keys("1")
            wait("7 changes, not installed")
            assert 'id = "worker-2"' in ui.run_api(op="draft")["source"]
            s.keys("d")
            wait("8 changes, not installed")
            assert 'id = "worker-2"' not in ui.run_api(op="draft")["source"]
            s.keys("u")
            wait("7 changes, not installed")
            s.keys("u")
            wait("6 changes, not installed")
            assert ui.run_api(op="draft")["source"]==before
        s.keys("T")
        wait("Try · simulation only")
        assert ui.run_api(op="draft")["uninstalled"]
        s.keys("Escape","I")
        wait("Install these changes?")
        assert "› Not now" in s.text()
        s.keys("Enter")
        wait("not installed","Install these changes?")
        assert not ui.run_api(op="sync")["apps"]
        s.keys("I")
        wait("Install these changes?")
        s.keys("Right","Enter")
        wait("Installed. Nothing started.")
        assert not ui.run_api(op="sync")["apps"][0]["state"]["records"]
        s.keys("r")
        wait("What should it do?")
        s.keys("lit:Write the sample","Enter")
        wait("Review before starting")
        s.keys("Right","Enter")
        wait("◆ Approve this work?")
        s.keys("1")
        wait("Send answer")
        s.keys("Enter")
        wait("Finished.")
        def edit(op):
            return ui.run_api(op="edit",revision=ui.run_api(op="draft")["revision"],edit=op)
        edit(dict(op="blank"))
        saved=edit(edits[-1])["source"]
        name=ui.run_api(op="draft")["uninstalled"][0]
        edit(dict(op="blank"))
        assert name in ui.run_api(op="draft")["uninstalled"]
        ui.run_api(op="pane_action",checkout=str(ui.HOME/"code/sydney"),
                   action=dict(action="open",tab=dict(kind="page",page=dict(app=name))))
        assert edit(dict(op="open",id=name))["source"]==saved
        print("Built, tried, installed and ran a three-step app and reopened a saved draft",ui.COLS)
    finally:
        s.close()


if __name__=="__main__":
    with ui.TEMP:
        try:
            play()
        finally:
            for socket in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME/"private.sock"]:
                if socket.is_socket():
                    ui.sh("tmux","-S",str(socket),"kill-server",env=ui.env(),check=False)
