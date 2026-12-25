"""python3 tests/around_terminal.py target/debug/mallee 120 [--outside]"""
import sys
from frame_terminal import ui


def play():
    ui.COLS=int(sys.argv[2])
    ui.ROWS=50 if ui.COLS==200 else 30
    ui.make_home()
    ui.install_repair()
    s=ui.new_frame(outside="--outside" in sys.argv)
    try:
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
