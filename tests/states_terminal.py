"""python3 tests/states_terminal.py target/debug/mallee 120 [--starting | --retry | --outside | --gone-link | --empty-docs | --first | --ended | --missing-folder | --signed-out | --no-agents | --peers | --peer-tabs]
For PNGs set MALLEE_SCREENS_TEXT=0, MALLEE_SCREENS_OUT and MALLEE_SCREENS_THEME (dark, light or mono).
"""
import os
import sys
from frame_terminal import ui


def play():
    ui.COLS=int(sys.argv[2])
    ui.ROWS=50 if ui.COLS==200 else 30
    if "--retry" in sys.argv:
        from runs_web import empty_home
        empty_home()
        registry=ui.HOME/"config/mallee/apps.sqlite"
        registry.write_bytes(b"unreadable fixture"*100)
        copy=ui.HOME/"bin/pbcopy"
        copy.write_text('#!/bin/sh\ncat > "$HOME/clipboard"\n')
        copy.chmod(0o700)
        import shlex, shutil
        mux=ui.HOME/"bin/tmux"
        mux.write_text('#!/bin/sh\nif [ "$1" = load-buffer ]; then exec "$HOME/bin/pbcopy"; fi\n'
                       + 'exec '+shlex.quote(shutil.which("tmux"))+' "$@"\n')
        mux.chmod(0o700)
        s=ui.Screen(ui.HOME,start="koala")
        try:
            s.wait("Enter Try again",secs=10)
            assert "This didn’t work" in s.text() and "Copy details" in s.text()
            s.shot("workspace-error")
            assert registry.read_bytes()==b"unreadable fixture"*100
            def choose(key,x):
                s.keys(f"lit:\x1b[<0;{x};6M\x1b[<0;{x};6m" if "--mouse" in sys.argv else key)
            choose("c",24)
            s.wait("Copied.",secs=4)
            assert (ui.HOME/"clipboard").read_text()==s.text().splitlines()[2].strip()
            registry.unlink()
            import sqlite3
            from contextlib import closing
            with closing(sqlite3.connect(registry)) as db:
                db.execute("BEGIN EXCLUSIVE")
                choose("Enter",9)
                s.wait("Opening the thread…",secs=3)
                s.shot("opening")
                db.rollback()
            s.wait("No projects yet",secs=10)
        finally:
            s.close()
        return
    if "--no-agents" in sys.argv:
        from runs_web import empty_home
        empty_home(no_agents=True)
        s=ui.Screen(ui.HOME,start="koala")
        try:
            s.wait("No agents here yet",secs=10)
            s.shot("no-agent")
            s.keys("Enter")
            s.wait("Get an agent",secs=5)
            s.shot("install")
            s.keys("Escape")
            s.wait("No agents here yet",secs=5)
        finally:
            s.close()
        return
    if any(mode in sys.argv for mode in ("--starting","--ended","--first","--signed-out","--missing-folder")):
        from runs_web import empty_home
        empty_home()
        gate=ui.HOME/"pause-start"
        if "--first" in sys.argv:
            gate.touch()
            pretend=ui.HOME/"bin/claude"
            pretend.write_text(pretend.read_text().replace("def opt(name):",
                'while (home/"pause-start").exists(): time.sleep(.05)\ndef opt(name):'))
        s=ui.Screen(ui.HOME,start="koala")
        try:
            s.wait("No projects yet",secs=12)
            if "--signed-out" not in sys.argv:
                s.shot("no-projects")
            if "--mouse" in sys.argv:
                y,line=next((n,line) for n,line in enumerate(s.text().splitlines(),1) if "Enter Open a folder" in line)
                x=line.index("Open a folder")+2
                s.keys(f"lit:\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m")
            else:
                s.keys("Enter")
            s.wait("Open folder",secs=6)
            s.keys("lit:~/Library demo","Enter")
            s.wait("What should claude work on?",secs=12)
            if "--signed-out" in sys.argv:
                (ui.HOME/"signed-out").touch()
                s.keys("lit:Describe the library","Enter")
                s.wait("claude isn't signed in.",secs=15)
                s.wait("Sign in from Terminal",secs=5)
                s.shot("signed-out")
                return
            s.shot("first-thread")
            s.keys("lit:Describe the library","Enter")
            if "--first" in sys.argv:
                try:
                    s.wait("Starting claude…",secs=4)
                    s.shot("first-starting")
                finally:
                    gate.unlink()
            s.wait("Done: Describe the library",secs=18)
            if "--starting" in sys.argv:
                import json, sqlite3
                s.keys("C-q","c")
                s.wait("Another agent",secs=5)
                s.keys("lit:claude","Enter")
                s.wait("In the folder itself",secs=8)
                from contextlib import closing
                with closing(sqlite3.connect(ui.HOME/"config/mallee/apps.sqlite")) as db:
                    db.execute("BEGIN EXCLUSIVE")
                    s.keys("lit:Check returns","Enter","Enter")
                    s.wait("Starting claude…",secs=3)
                    s.shot("starting")
                    db.rollback()
                s.wait("Done: Check returns",secs=18)
                assert [json.loads(m)[1] for m in (ui.HOME/"told").read_text().splitlines()]==["Describe the library","Check returns"]
                return
            s.shot("first-answer")
            if not ui.TEXT and os.getenv("MALLEE_SCREENS_THEME")=="light":
                # A hosted pane can inherit pale terminal text even on an opaque white page.
                reply="Done: Describe the library"
                row,col=next((i,line.index(reply)) for i,line in enumerate(s.text().splitlines()) if reply in line)
                with ui.Image.open(ui.OUT/"first-answer.png") as image:
                    ink=image.crop((col*ui.CW,row*ui.CH,(col+len(reply))*ui.CW,(row+1)*ui.CH)).convert("L")
                    assert ink.getextrema()[0] <= 118, "reply must have dark ink on white"
            import json
            messages=(ui.HOME/"told").read_text().splitlines()
            assert [json.loads(m)[1] for m in messages]==["Describe the library"]
            def choose(label,key):
                s.wait(label,secs=6)
                if "--mouse" not in sys.argv:
                    s.keys(key)
                    return
                y,line=next((n,line) for n,line in enumerate(s.text().splitlines(),1) if label in line)
                x=line.index(label)+2
                s.keys(f"lit:\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m")
            if "--ended" in sys.argv:
                s.keys("lit:work on the catalogue","Enter")
                end=ui.HOME/"end-turn"
                s.wait("work on the catalogue",secs=8)
                ui.time.sleep(1)
                end.touch()
                s.wait("ended before it was done",secs=10)
                s.wait("connection closed",secs=4)
                s.shot("ended")
                choose("Show its terminal","F6")
                s.wait("Final terminal screen",secs=4)
                s.shot("ended-terminal")
                s.keys("Escape")
                end.unlink()
                choose("Go on","F5")
                s.wait("Done: Go on from where you stopped.",secs=18)
                told=[json.loads(m) for m in (ui.HOME/"told").read_text().splitlines()]
                assert len({sid for sid,_ in told})==1,told
                assert [words for _,words in told]==["Describe the library","work on the catalogue","Go on from where you stopped."],told
                return
            if "--missing-folder" in sys.argv:
                s.keys("lit:Keep this question")
                s.wait("Keep this question",secs=5)
                (ui.HOME/"Library demo").rename(ui.HOME/"Moved library")
                s.wait("Enter Find it",secs=10)
                assert "Done: Describe the library" in s.text()
                assert "The folder ~/Library demo is gone." in s.text(),s.text()
                assert "Enter Send" not in s.text() and "os error 2" not in s.text(),s.text()
                s.shot("missing-folder")
                recent=ui.HOME/"config/mallee/projects"
                before=recent.read_text()
                old=str(ui.HOME/"Library demo")
                assert old in before.splitlines(),before
                choose("Forget this project","Tab")
                choose("Esc Cancel","Escape")
                s.wait("Forget this project",secs=6)
                assert recent.read_text()==before
                choose("Forget this project","Tab")
                choose("Remove from recent projects","Enter")
                s.wait("Removed from recent projects.",secs=6)
                assert recent.read_text()==before.replace(old+"\n","")
                assert "Keep this question" in s.text()
                s.shot("forgotten")
                choose("Find it","Enter")
                s.wait("Open folder",secs=6)
                s.keys("lit:~/Moved library","Enter")
                s.wait("What should claude work on?",secs=14)
                assert "Keep this question" not in s.text()
                assert (ui.HOME/"told").read_text().splitlines()==messages
                s.shot("replacement")
                return
            s.keys("lit:work on the catalogue","Enter")
            s.wait("Esc stop",secs=10)
            s.keys("Escape")
            s.wait("■ Stopped.",secs=10)
            s.wait("F5 Continue",secs=5)
            assert "Interrupted" not in s.text(),s.text()
            s.shot("stopped")
            s.keys("lit:Keep this draft","F5")
            s.wait("Keep this draft",secs=4)
            assert len((ui.HOME/"told").read_text().splitlines())==2
            s.keys("C-u")
            choose("F5 Continue","F5")
            s.wait("Done: Go on from where you stopped.",secs=15)
            (ui.HOME/"usage-limit").touch()
            s.keys("lit:Review the catalogue","Enter")
            s.wait("Go on with another agent",secs=12)
            s.shot("limit")
            s.keys("C-p")
            s.wait("Enter choose",secs=6)
            s.keys("Escape")
            s.wait("Go on with another agent",gone="Enter choose",secs=5)
            messages=(ui.HOME/"told").read_text().splitlines()
            assert [json.loads(m)[1] for m in messages]==["Describe the library","work on the catalogue","Go on from where you stopped.","Review the catalogue"]
            print("First folder, exactly one reply and limit recovery",ui.COLS)
        finally:
            s.close()
        return
    ui.make_home()
    if "--gone-link" in sys.argv:
        file=ui.HOME/"code/sydney/discontinued.txt"
        file.write_text("Old listing")
    if "--peer-tabs" in sys.argv:
        import peer_tabs
        peer=peer_tabs.prepare(ui.HOME,ui.HOME/"code/sydney",ui.BIN)
    if "--peers" in sys.argv:
        ssh=ui.HOME/"bin/ssh"
        assert " " not in str(ssh)
        ssh.write_text("""#!/bin/sh
case "$*" in
  *slow.invalid*) exec sleep 15 ;;
  *fast.invalid*inbox-open*) echo "$*" > "$HOME/opened" ;;
  *fast.invalid*) echo '[{"name":"demo","path":"/shop","branch":"feature/long-remote-branch-for-the-catalogue","windows":[{"pane":"%1","agent":"claude","name":"Sample"}]}]' ;;
  *) exit 255 ;;
esac
""")
        ssh.chmod(0o700)
        (ui.HOME/"config/mallee/runtimes.json").write_text(
            '[{"name":"fast","ssh":"fast.invalid"},{"name":"slow","ssh":"slow.invalid"}]')
    s=ui.new_frame(outside="--outside" in sys.argv)
    try:
        if "--peer-tabs" in sys.argv:
            s.keys("C-z","i")
            s.wait("A shell in",secs=8)
            s.keys("lit:Terminal on studio","Enter")
            s.wait("· studio",secs=10)
            s.wait("‹ Back",secs=10)
            s.keys("lit:echo remote''ready; echo there > check-peer","Enter")
            s.wait("remoteready",secs=10)
            s.keys("C-q","c")
            s.wait("A shell in",secs=10)
            s.keys("1")
            s.wait("‹ Back",secs=10)
            s.keys("lit:echo local''ready; echo here > check-local","Enter")
            s.wait("localready",secs=10)
            s.shot("peer-tabs")
            s.keys("C-q","c")
            s.wait("A shell in",secs=10)
            s.keys("lit:Editor on studio","Enter")
            s.wait("editor-ready",secs=10)
            s.keys("lit:Edited in TUI","Enter")
            s.wait("ended",secs=12)
            root=ui.HOME/"code/sydney"
            assert (root/"check-local").read_text().strip()=="here"
            assert (peer/"check-peer").read_text().strip()=="there"
            assert (peer/"edited").read_text().strip()=="Edited in TUI"
            assert not (peer/"check-local").exists() and not (root/"check-peer").exists()
            print("Mixed local and remote tabs",ui.COLS)
            return
        if "--empty-docs" in sys.argv:
            for page,label in [("Docs","No notes or designs yet"),("Notes","No notes yet"),("Designs","No designs yet")]:
                s.keys("C-k","lit:"+page)
                s.wait("Page",secs=8)
                if "--mouse" in sys.argv:
                    y,line=next((i,line) for i,line in enumerate(s.text().splitlines(),1) if page in line and "Page" in line)
                    x=line.rindex(page)+2
                    s.keys(f"lit:\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m")
                else:
                    s.keys("Enter")
                s.wait(label,secs=8)
                s.shot("empty-"+page.lower())
                if page=="Notes":
                    ui.run_api(op="note",action=dict(op="write",slug="list",title="Stock list",body="A short list",base=0))
                    s.wait("Stock list",secs=8)
            print("Empty document lists and live note",ui.COLS)
            return
        if "--gone-link" in sys.argv:
            s.keys("lit:Keep my draft","C-k","lit:discontinued")
            s.wait("discontinued.txt",secs=8)
            file.unlink()
            s.keys("Enter")
            s.wait("That isn't here any more.",secs=7)
            s.wait("Back",secs=3)
            s.shot("gone-link")
            if "--mouse" in sys.argv:
                y,line=next((i,line) for i,line in enumerate(s.text().splitlines(),1) if "Esc Back" in line)
                x=line.index("Esc Back")+3
                s.keys(f"lit:\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m")
            else:
                s.keys("Escape")
            s.wait("Keep my draft",gone="That isn't here any more.",secs=5)
            assert "Both tests pass" in s.text(),s.text()
            return
        if "--peers" in sys.argv:
            for key, label, scene in [("l","fast · shop","peer-state"), ("p","shop fast ·","peer-tree")]:
                s.keys("C-z",key)
                if ui.COLS<110:
                    s.keys("C-z","e")
                s.wait(label,secs=8)
                s.shot(scene)
                if ui.COLS<110:
                    s.keys("Escape")
            s.keys("C-k","lit:Machines")
            s.wait("Page",secs=6)
            s.keys("Enter")
            s.wait("This Mac",secs=6)
            s.wait("● fast",secs=6)
            s.wait("○ slow",secs=6)
            s.shot("peers")
            s.wait("No answer since",secs=12)
            s.keys("Down","Enter")
            s.wait("Sample",secs=6)
            s.shot("offline")
            s.keys("Down","Down","Enter")
            import time
            opened=ui.HOME/"opened"
            s.wait("could answer for you",secs=4)
            assert not opened.exists()
            s.keys("C-\\")
            for _ in range(100):
                if opened.exists(): break
                time.sleep(.05)
            assert opened.exists(),s.text()
            args=opened.read_text()
            assert all(word in args for word in ("fast.invalid","demo","%1","inbox-open")),args
            print("Responsive peer remains readable while the other times out",ui.COLS)
            return
        s.keys("lit:Keep this draft","C-k","lit:zzzxxyy")
        s.wait("Nothing matches.",secs=6)
        s.keys("C-u","lit:Tasks")
        s.wait("Tasks",secs=6)
        s.shot("search")
        s.keys("Escape")
        s.wait("Keep this draft",gone="Enter open",secs=5)
        s.keys("C-z",",")
        s.wait("Sidebar side",secs=8)
        s.shot("settings")
        def click(text):
            y,line=next((n,line) for n,line in enumerate(s.text().splitlines(),1) if text in line)
            x=line.index(text)+2
            s.keys(f"lit:\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m")
        s.keys("Tab")
        s.wait("[Canvas]",secs=5)
        click("Questions")
        s.wait("[Questions]",secs=5)
        s.keys("lit:\x1b[200~notfoundzz\x1b[201~")
        s.wait("Nothing matches.",secs=6)
        s.keys("C-u")
        s.keys("lit:notices.asks")
        s.wait("Notices · Questions",secs=5)
        def enabled():
            return ui.run_api(op="settings",words="notices.asks")["pages"][0]["rows"][0]["value"]
        before=enabled()
        backup=ui.HOME/"config/mallee/tui.undo.json"
        backup.mkdir()
        s.keys("Right")
        s.wait("Couldn't save:",secs=5)
        s.wait("Enter Try again",secs=5)
        assert enabled()==before
        s.shot("save-failed")
        backup.rmdir()
        if "--mouse" in sys.argv:
            click("Try again")
        else:
            s.keys("Enter")
        s.wait("‹ off ›" if before=="true" else "‹ on ›",gone="Couldn't save:",secs=5)
        assert enabled()!=before
        s.shot("notices")
        ui.run_api(op="set",id="notices.asks",value=before)
        s.wait("‹ on ›" if before=="true" else "‹ off ›",secs=1)
        s.keys("C-u")
        s.wait("Sidebar side",secs=5)
        if "--mouse" in sys.argv:
            click("Esc close")
            s.wait("Keep this draft",gone="Sidebar side",secs=4)
        else:
            s.keys("Escape")
        s.keys("C-k","lit:Machines")
        s.wait("Page",secs=6)
        click("Enter open" if "--mouse" in sys.argv else "Page")
        s.wait("This Mac",secs=6)
        s.keys("Enter")
        s.wait("Add a project",secs=5)
        s.shot("machines")
        print("Search, settings, cross-client change, machines",ui.COLS)
    finally:
        s.close()


if __name__=="__main__":
    with ui.TEMP:
        try:
            play()
        finally:
            for socket in [*ui.ROOT.glob("tmux-*/mallee-ui-*"),*ui.ROOT.rglob("pty-*"),ui.SOCK,ui.HOME/"private.sock"]:
                if socket.is_socket():
                    ui.sh("tmux","-S",str(socket),"kill-server",env=ui.env(),check=False)
