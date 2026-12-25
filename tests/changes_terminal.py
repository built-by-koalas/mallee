"""Real frame, disposable checkout and pretend Claude. Run with the path to mallee."""
import json
import sys
import time

from frame_terminal import ui
from words_terminal import CLAUDE


def play():
    if "--narrow" in sys.argv:
        ui.COLS, ui.ROWS = 80, 30
    ui.make_home()
    (ui.HOME / "bin/claude").write_text(CLAUDE)
    screen = ui.new_frame()
    try:
        def wait(text, gone=None):
            return screen.wait(text, gone, secs=12)

        def click(word):
            row, text = next((i, t) for i, t in enumerate(wait(word).splitlines()) if word in t)
            col = text.rindex(word) + 2
            screen.keys(f"lit:\x1b[<0;{col};{row+1}M\x1b[<0;{col};{row+1}m")

        if "--narrow" in sys.argv:
            screen.keys("C-z", "V")
        else:
            screen.keys("C-r")
        wait("± Changes · 2 files")
        screen.keys(*(["j"] * 5), "c")
        wait("On search.js, line 4")
        screen.keys("lit:Keep the capitas", "Left")
        extra = ui.HOME / "code/sydney/added.txt"
        extra.write_text("New during review")
        wait("± Changes · 3 files")
        screen.keys("lit:l", "Escape")
        extra.unlink()
        wait("± Changes · 2 files", "Enter add")
        screen.keys("c")
        wait("Keep the capitals")
        screen.keys("Enter")
        wait("x remove")
        click("if (!q)")
        wait("On search.js, line 5")
        screen.keys("lit:Discard this")
        click("Enter add")
        wait("Discard this", "Enter add")
        screen.keys("j", "x")
        wait("if (!q)", "Discard this")
        click("if (!q)")
        wait("On search.js, line 5")
        screen.keys("lit:Check tabs too", "Enter")
        wait("Check tabs too", "Enter add")
        screen.keys("J", "j", "c")
        wait("On search.test.js, line 1")
        screen.keys("lit:Check these tests", "Enter")
        wait("Check these tests", "Enter add")
        assert not (ui.HOME / "told").exists()
        screen.keys("Escape")
        wait("With 3 comments")
        screen.keys("Enter")
        told = ui.HOME / "told"
        for _ in range(120):
            if told.exists() and told.stat().st_size:
                break
            time.sleep(.1)
        assert told.exists(), screen.text()
        wait("Both tests pass", "With 3 comments")
        received = told.read_text().splitlines()
        assert len(received) == 1, received
        _, message = json.loads(received[0])
        assert message.count("\n> ") == 3 and "src/search.js:4\n>   const q" in message and "test/search.test.js:1" in message, message
        assert all(message.count(s) == 1 for s in ["Keep the capitals","Check tabs too","Check these tests"])
        transcript = wait("search.js, line 4  Keep the capitals")
        assert "Mallee context:" not in transcript
        click("Keep the capitals")
        wait("± Changes · 2 files")
        screen.keys("c")
        wait("On search.js, line 4")
        print("Three comments sent once with no typed message", ui.COLS, ui.ROWS)
    finally:
        screen.close()


if __name__ == "__main__":
    with ui.TEMP:
        try:
            play()
        finally:
            for socket in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME/"private.sock"]:
                if socket.is_socket():
                    ui.sh("tmux","-S",str(socket),"kill-server",env=ui.env(),check=False)
