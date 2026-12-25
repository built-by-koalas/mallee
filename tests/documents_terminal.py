"""Run against a temporary checkout and a pretend Claude, at 200, 120 or 80 columns."""
from pathlib import Path
import os
import sys
import time
import json
import subprocess
from documents_web import prepare, ui, write_note


def play():
    ui.COLS = int(sys.argv[2]) if len(sys.argv)>2 else 200
    ui.ROWS = 50 if ui.COLS==200 else 30
    root=prepare()
    for name in ("open","xdg-open"):
        opener=ui.HOME/"bin"/name
        opener.write_text('#!/bin/sh\nprintf "%s" "$1" >"$HOME/opened"\n')
        opener.chmod(0o700)
    screen=ui.new_frame()
    try:
        mouse="--mouse" in sys.argv

        def wait(words,gone=None):
            return screen.wait(words,gone,secs=12)

        def click(words):
            row, text = next((i,t) for i,t in enumerate(wait(words).splitlines()) if words in t)
            col=text.rindex(words)+1
            screen.keys(f"lit:\x1b[<0;{col};{row+1}M\x1b[<0;{col};{row+1}m")

        if "--edges" in sys.argv:
            header="".join(f"Box{i} 320x200 at 0,0\n" for i in range(12))
            sections="".join(f'<div data-frame="Box{i}"><h1>Panel {i}</h1></div>' for i in range(12))
            for name,html in [("twelve",f"<!--{header}-->{sections}"),("unframed","<p>No header</p>"),
                              ("malformed","<!-- Missing 80x50 at 0,0 --><section data-frame=Missing><p broken")]:
                Path(ui.mallee("design","path",name,cwd=root).strip()).write_text(html)
            screen.keys("C-z","i")
            wait("A shell in")
            screen.keys("lit:docs","Enter")
            for name,expected in [("unframed","no frames yet"),("malformed","No readable text"),("twelve","Panel 0")]:
                wait("Elsewhere in")
                click(name)
                wait(expected)
                if name!="twelve":
                    screen.keys("C-q","1")
            screen.keys(*(["Right"]*11))
            wait("▌Panel 11▐")
            print("Empty, malformed and twelve frames",ui.COLS)
            return
        screen.keys("lit:draw the empty search results","Enter")
        wait("Both sizes are ready.")
        wait("empty-results · version 1")
        screen.keys("C-z","i")
        wait("A shell in")
        screen.keys("lit:docs","Enter")
        wait("From this thread")
        wait("Elsewhere in")
        screen.keys("Enter")
        wait("A sketch in text")
        if "--browser" in sys.argv:
            screen.keys("o")
            opened=ui.HOME/"opened"
            for _ in range(150):
                if opened.exists() and opened.stat().st_size:
                    break
                time.sleep(.1)
            assert opened.exists(),screen.text()
            subprocess.run(["node","web/src/check.mjs"],check=True,timeout=30,env={
                **ui.env(),"PW":os.environ.get("PW","playwright-core"),"CHANNEL":"chrome",
                "DOC_FROM_TERMINAL":Path(opened.read_text()).as_uri()})
            return
        if mouse:
            click("We couldn")
        else:
            screen.keys("Right","Down")
        wait("▌We couldn't")
        screen.shot(f"design-terminal-{ui.COLS}")
        if mouse and ui.COLS<200:
            click("Message the agent")
        elif ui.COLS==200:
            screen.keys("C-q","h")
        else:
            screen.keys("Enter")
        wait("About Title, Phone")
        screen.keys("lit:make it shorter","Enter")
        if ui.COLS==200:
            wait("Both sizes are ready.")
        screen.keys("C-z","i")
        wait("version 2 of 2")
        said=[json.loads(row)[1] for row in (ui.HOME/"told").read_text().splitlines()]
        assert "Title, Phone" in said[1],said
        wait("▌No matches")
        if mouse:
            click("Edit text")
            screen.keys("lit: discarded")
            click("Esc leave")
            click("Edit text")
            screen.keys("lit: third")
            click("Enter save")
        else:
            screen.keys("e","lit: discarded","Escape")
            screen.keys("e","lit: third")
            directory=Path(ui.mallee("design","path","empty-results",cwd=root).strip()).parent
            mode=directory.stat().st_mode
            try:
                directory.chmod(0o500)
                screen.keys("Enter")
                text=wait("Try again")
                assert "No matches third" in text,text
                screen.shot(f"design-retry-{ui.COLS}")
            finally:
                directory.chmod(mode)
            screen.keys("Enter")
        wait("version 3 of 3")
        screen.keys("PPage")
        wait("Version 3 is newer")
        if not mouse:
            screen.keys("b")
        else:
            click("Build it")
        built=root/"src/results.html"
        for _ in range(120):
            if built.exists():
                break
            time.sleep(.1)
        assert built.exists(),screen.text()
        assert "No matches" in built.read_text() and "third" not in built.read_text()
        print("Built version 2 at",ui.COLS)
        if mouse:
            click("Docs")
        else:
            screen.keys("C-q","1")
        wait("Elsewhere in")
        if mouse:
            click("Note ·")
        else:
            screen.keys("Down","Enter")
        wait("Search the catalogue.")
        screen.keys("e","lit: added")
        wait("version 2 of 2")
        screen.keys("Enter")
        screen.shot(f"note-terminal-{ui.COLS}")

        def concurrent(text, base):
            screen.keys("e","lit: mine",pause=0)
            write_note(root,text,base)
            wait("See both")
        concurrent("Second writer",2)
        click("See both") if mouse else screen.keys("s")
        wait("Theirs Second writer")
        wait("Mine   Original text. added mine")
        click("Keep mine") if mouse else screen.keys("k")
        wait("version 4 of 4")
        concurrent("Their latest",4)
        click("Take theirs") if mouse else screen.keys("t")
        wait("Their latest","See both")
        screen.keys("PPage")
        wait("Version 5 is newer")
        click("Use this one") if mouse else screen.keys("u")
        wait("version 6 of 6")
        wait("Original text. added mine")
        print("Both conflict choices and restore at",ui.COLS)
        screen.keys("e","lit: pending")
        wait("Enter save")
        ui.mallee("layout","set","new-layout","false",cwd=root)
        time.sleep(1.1)
        assert "Enter save" in screen.text() and "pending" in screen.text(),screen.text()
        screen.keys("Escape")
        wait("Layout reloaded","Enter save")
        ui.mallee("layout","set","new-layout","true",cwd=root)
        wait("Search")
        print("Live layout change after editing",ui.COLS)
    finally:
        if "--browser" in sys.argv:
            ui.mallee("web","stop",check=False)
        screen.close()


if __name__=="__main__":
    with ui.TEMP:
        try:
            play()
        finally:
            for socket in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME/"private.sock"]:
                if socket.is_socket():
                    ui.sh("tmux","-S",str(socket),"kill-server",env=ui.env(),check=False)
