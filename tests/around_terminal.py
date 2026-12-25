"""python3 tests/around_terminal.py target/debug/mallee 120 [--outside]"""
import sys
from frame_terminal import ui


def game(s):
    def active():
        return next(row.get("open") for row in ui.run_api(op="popups",checkout=str(ui.HOME/"code/sydney")) if row["name"]=="type")
    s.keys("C-z","u")
    s.wait("Built in",secs=8)
    s.keys("Enter")
    s.wait("type this line",secs=10)
    s.keys("lit:testing")
    s.wait("testing",secs=6)
    tab=active()
    assert tab
    ui.interrupt_repair()
    s.wait("Repair asks you something",secs=12)
    s.shot("game-question")
    s.keys("C-q","a")
    s.wait("1 Approve",secs=10)
    s.keys("1")
    s.wait("Send answer",secs=8)
    s.keys("Enter")
    s.wait("Approved by you",secs=10)
    s.keys("C-z","u")
    s.wait("Built in · open",secs=8)
    s.keys("Enter")
    s.wait("testing",secs=8)
    assert active()==tab
    s.keys("Escape")
    s.wait("Approved by you",gone="type this line",secs=10)
    assert not active()
    print("Resumed popup",ui.COLS)


def project(s):
    folder=ui.HOME/"code/sydney/.mallee/popups"
    folder.mkdir(parents=True,exist_ok=True)
    exe=folder/"probe"
    marker=folder.parent/"ran"
    exe.write_text('#!/bin/sh\necho "$MALLEE_POPUP" > "$MALLEE_ROOT/.mallee/ran"\necho "Project started"\nread line\n')
    exe.chmod(0o755)
    def choose():
        s.keys("C-z","u")
        s.wait("This project",secs=8)
        s.keys("Down","Enter")
        s.wait("probe comes with this project",secs=8)
    choose()
    assert not marker.exists()
    s.keys("n")
    choose()
    assert not marker.exists()
    s.keys("r")
    s.wait("Project started",secs=10)
    assert marker.read_text().strip()=="probe"
    s.keys("C-q","h")
    s.wait("Both tests pass",gone="Project started",secs=8)
    s.keys("C-z","u")
    s.wait("This project · open",secs=8)
    s.keys("Down","Enter")
    s.wait("Project started",secs=8)
    s.keys("Enter")
    s.wait("Both tests pass",gone="Project started",secs=10)
    exe.write_text(exe.read_text()+"# changed\n")
    marker.unlink()
    choose()
    assert not marker.exists()
    s.keys("n")
    print("Project trust",ui.COLS)


def tasks(s):
    s.keys("C-z","x")
    s.wait("Nothing waits",secs=8)
    s.keys("C-q","c")
    s.wait("A shell in",secs=8)
    s.keys("lit:Tasks","Enter")
    s.wait("No tasks yet",secs=8)
    from pathlib import Path
    board=Path(ui.git("rev-parse","--absolute-git-dir",cwd=ui.HOME/"code/sydney").strip())/"mallee-board.json"
    partial='[{"n":3,"what":"Keep me"},'
    with board.open("x") as f:
        f.write(partial)
    s.wait("Couldn't read tasks",secs=8)
    s.wait("Enter Try again",secs=5)
    s.shot("board-error")
    assert board.read_text()==partial
    board.unlink()
    s.keys("Enter")
    s.wait("No tasks yet",gone="Couldn't read tasks",secs=8)
    s.keys("a","lit:Try the filter","Enter")
    s.wait("· Try the filter",secs=8)
    s.shot("tasks")
    s.keys("x")
    s.wait("✓ Try the filter",secs=8)
    s.keys("x")
    s.wait("· Try the filter",secs=8)
    s.keys("g")
    s.wait("Try the filter",gone="Give to",secs=8)
    assert not ui.run_api(op="tasks",checkout=str(ui.HOME/"code/sydney"))[0]["done"]
    print("Tasks",ui.COLS)


def usage(s):
    if "--agent" in sys.argv:
        s.keys("C-p")
        s.keys("u")
    else:
        s.keys("C-z","%")
    s.wait("Used here",secs=10)
    s.wait("Not asked yet",secs=8)
    s.shot("usage")
    report=ui.run_api(op="usage",days=1,by=["agent"])
    for _ in report["askable"]:
        s.keys("Down",pause=.1)
    for name in ("Project","Model","Day","Thread","Agent"):
        s.keys("Right")
        s.wait("‹ "+name+" ›",secs=9)
    s.keys("Down","Right")
    s.wait("7 days",secs=9)
    s.keys("Enter")
    s.wait("30 days",secs=9)
    print("Usage",ui.COLS)


def play():
    ui.COLS=int(sys.argv[2])
    ui.ROWS=50 if ui.COLS==200 else 30
    ui.make_home()
    ui.install_repair()
    s=ui.new_frame(outside="--outside" in sys.argv)
    try:
        if "--project" in sys.argv:
            return project(s)
        if "--usage" in sys.argv:
            return usage(s)
        if "--tasks" in sys.argv:
            return tasks(s)
        if "--game" in sys.argv:
            return game(s)
        s.keys("C-z","x")
        s.wait("Nothing waits on you",secs=10)
        s.keys("Escape")
        s.keys("lit:Leave this text here")
        s.wait("Leave this text here",secs=6)
        ui.interrupt_repair()
        s.wait("Repair asks you something",secs=12)
        assert "Leave this text here" in s.text(),s.text()
        s.shot("notice")
        s.keys("C-z","Enter")
        s.wait("1 Approve",secs=10)
        s.keys("C-z","x")
        s.wait("Waiting on you  1",secs=10)
        s.shot("inbox")
        s.keys("Enter")
        s.wait("1 Approve",secs=10)
        s.keys("1")
        s.wait("Send answer",secs=10)
        s.keys("Enter")
        s.wait("Approved by you",secs=10)
        s.keys("C-z","x")
        s.wait("Nothing waits on you",secs=10)
        assert not ui.run_api(op="inbox")
        print("Answered in Inbox",ui.COLS)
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
