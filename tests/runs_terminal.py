"""Play Repair with a private server, fake providers and a throwaway checkout."""
import sys
from runs_web import prepare, ui


def play():
    ui.COLS = int(sys.argv[2]) if len(sys.argv)>2 else 200
    ui.ROWS = 50 if ui.COLS == 200 else 30
    full = "--full" in sys.argv
    if full:
        ui.make_home()
        ui.install_repair()
    else:
        prepare()
    screen = ui.new_frame()
    try:
        def wait(text, gone=None):
            return screen.wait(text,gone,secs=9)

        if full:
            run = ui.try_repair(screen,"--mouse" in sys.argv)
            screen.keys("1")
            wait("Send answer")
            screen.keys("Enter")
            wait("Finished.")
            g = ui.run_api(op="graph",of=dict(run=run))
            assert g["state"]=="done" and len(g["answers"])==2
            assert g["answers"][-1]["from"]=="terminal"
            print("Six steps with failing test, retry and two decisions",ui.COLS)
            return
        screen.keys("lit:/repair Empty search returns every product","Enter")
        wait("nothing runs until")
        screen.shot("run-before")
        screen.keys("s")
        wait("Approve the change")
        screen.keys("Enter")
        wait("0 of 2 steps done")
        screen.shot("run-graph")
        screen.keys("x")
        wait("Stopped. The run waits")
        screen.keys("c")
        wait("0 of 2 steps done","Stopped. The run waits")
        screen.keys("Enter")
        wait("A step of Repair")
        screen.keys("m")
        wait("Message this agent")
        screen.keys("lit:Check spaces too","Enter")
        wait("Spaces handled")
        screen.keys("Escape")
        wait("◆ Keep this change?")
        screen.keys("2")
        wait("What should change?")
        screen.keys("Enter")
        wait("What should change?")
        screen.keys("lit:Check spaces too","Enter")
        wait("3rd try")
        wait("◆ Keep this change?")
        screen.keys("1")
        wait("Send answer")
        screen.keys("Enter")
        wait("Finished.")
        print("Started, paused, continued, messaged, sent back, approved",ui.COLS)
    finally:
        screen.close()


if __name__=="__main__":
    with ui.TEMP:
        try:
            play()
        finally:
            for socket in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME/"private.sock"]:
                if socket.is_socket():
                    ui.sh("tmux","-S",str(socket),"kill-server",env=ui.env(),check=False)
