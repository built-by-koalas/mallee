"""Play Repair with a private server, fake providers and a throwaway checkout."""
import os
import re
import subprocess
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
            if "--inline" in sys.argv:
                screen.keys("Escape")
                inline = wait("↑ Answer")
                if ui.COLS == 360:
                    assert any("Run the tests" in row and "Review the change" in row
                               for row in inline.splitlines()), inline
                screen.keys("Up")
                wait("◆ Keep this change?")
            if "--browser" in sys.argv:
                url=re.search(r'https?://\S+',ui.mallee("web","--no-open")).group()
                try:
                    width={200:1440,120:1180,80:390}[ui.COLS]
                    subprocess.run(["node","web/src/check.mjs"],env={
                        **ui.env(),"PW":os.environ["PW"],"CHANNEL":"chrome","FRAME_URL":url,
                        "FRAME_RUN_ANSWER":str(width),"OUT":str(ui.OUT)},timeout=45,check=True)
                finally:
                    ui.mallee("web","stop",check=False)
            else:
                screen.keys("1")
                wait("Send answer")
                screen.keys("Enter")
            wait("Finished.")
            g = ui.run_api(op="graph",of=dict(run=run))
            assert g["state"]=="done" and len(g["answers"])==2
            assert g["answers"][-1]["from"]==("browser" if "--browser" in sys.argv else "terminal")
            print("Six steps with failing test, retry and two decisions",ui.COLS)
            return
        screen.keys("lit:/repair Empty search returns every product","Enter")
        wait("nothing runs until")
        screen.shot("run-before")
        screen.keys("s")
        if os.getenv("RUN_LONG"):
            screen.keys("Enter")
            wait("1 of 30 steps done")
            screen.keys("Right","x")
            wait("Stopped. The run waits")
            screen.keys("c")
            wait("1 of 30 steps done","Stopped. The run waits")
            screen.keys("x")
            wait("Stopped. The run waits")
            screen.keys("r")
            wait("2nd try")
            record=ui.run_api(op="sync")["apps"][0]["state"]["records"][0]
            job=record["runs"][0]["run"]
            graph=ui.run_api(op="graph",of=dict(run=job["id"]))
            assert [len(s["attempts"]) for s in graph["rows"][1]]==[1,2,1,1]
            screen.keys(*(["Down"]*28),pause=.2)
            wait("Part 29")
            screen.keys("S")
            wait("Keep running")
            screen.keys("Escape")
            wait("1 of 30 steps done","Keep running")
            screen.keys("S","Enter")
            wait("Stopped. Its work is kept")
            print("30 steps, 4 workers, no git, partial retry and confirmed stop",ui.COLS)
            return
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
