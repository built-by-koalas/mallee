"""Conversations in Canvas and Chat on a private terminal with a pretend agent."""
import base64
import json
import os
import time

from frame_terminal import ui
from tui_terminal import Terminal, isolated, prepare
from words_terminal import CLAUDE, Garden


def interrupted(root):
    g = Garden(root)
    g.works("work on the beds")
    g.t.expect("Esc stop")
    g.t.keys("Escape")
    g.t.expect("■ Stopped.")
    g.t.keys("-l", "Continue")
    g.t.expect("❯  Continue")
    g.tells("Plant the peas", "work on the beds")
    g.t.keys("Enter")
    g.t.expect("Done: Continue", absent="■ Stopped.")
    g.tells("Plant the peas", "work on the beds", "Continue")
    print("Stopping waits for explicit instructions and delivers them once")


def delivery(root):
    g = Garden(root)
    words = "\n".join(f"line {i}" for i in range(500))
    g.t.keys("-l", "\x1b[200~" + words + "\x1b[201~")
    g.t.expect("[Pasted 500 lines]")
    g.t.keys("Enter")
    g.tells("Plant the peas", words)
    print("The pretend agent received all 500 lines once")


def begin(root):
    g = Garden(root)
    g.t.keys("-l", "prior words")
    g.t.keys("C-q", "c")
    g.t.expect("Another agent")
    g.t.keys("-l", "claude")
    g.t.keys("Enter")
    g.t.expect("What should we do in garden?")
    g.t.expect("In the folder itself")
    g.t.keys("C-p")
    g.t.expect("Enter select")
    g.t.keys("-l", "nonexistent")
    g.t.expect("0 matches")
    g.t.keys("Down", "Enter", "Home", "PageDown", "PageUp", "End")
    g.t.expect("Filter: nonexistent")
    g.t.keys(*(["BSpace"] * len("nonexistent")))
    g.t.keys("-l", "claude")
    g.t.expect("Filter: claude", absent="0 matches")
    g.t.keys("Down","Escape")
    g.t.expect("In the folder itself", absent="Enter select")
    g.t.click("In the folder itself")
    g.t.expect("In its own copy")
    assert not list(root.glob("garden.*"))
    g.t.keys("Escape")
    g.t.expect("prior words", absent="In its own copy")
    assert not list(root.glob("garden.*"))
    g.t.keys("C-q", "c")
    g.t.expect("Another agent")
    g.t.keys("-l", "claude")
    g.t.keys("Enter")
    g.t.expect("In the folder itself")
    g.t.keys("-l", "Grow more herbs")
    before = g.t.expect("Grow more herbs")
    assert g.told() == ["Plant the peas"]
    g.t.keys("Enter", "Enter")
    after = g.t.expect("Done: Grow more herbs")
    def at(screen):
        return next(i for i, row in enumerate(screen.splitlines()) if "Grow more herbs" in row and "❯" in row)
    if os.environ["MALLEE_TEST_LAYOUT"] == "canvas":
        assert at(before) == at(after), after
    else:
        assert "Message claude" in "\n".join(after.splitlines()[-5:]), after
    assert g.told() == ["Plant the peas", "Grow more herbs"]
    sessions = [json.loads(line)[0] for line in (g.home / "told").read_text().splitlines()]
    assert sessions[0] != sessions[1], sessions
    g.t.keys("C-q", "1")
    g.t.expect("prior words")
    print("New tab, place, cancellation, double Enter, distinct recipients and prior draft passed")


def picture(root):
    g = Garden(root)
    # Pretend Claude consumes an uploaded path and displays a picture chip.
    agent = g.home / "bin/claude"
    agent.write_text(CLAUDE.replace("paste = False\n        elif", """paste = False
            if field.startswith("/") and field.endswith(".png"):
                (home / "saw.png").write_bytes(Path(field).read_bytes())
                field = "[Image #1] "
        elif"""))
    g.t.keys("C-q", "c")
    g.t.expect("Another agent")
    g.t.keys("-l", "claude")
    g.t.keys("Enter")
    g.t.expect("In the folder itself")
    bad = root / "not-a-picture.png"
    bad.write_text("text")
    g.t.keys("-l", "Keep these words ")
    g.t.paste(str(bad))
    g.t.expect("[Image #1]")
    g.t.keys("Enter")
    assert "Keep these words" in g.t.expect("That isn't a picture Mallee can send.")
    assert g.told() == ["Plant the peas"]
    g.t.keys("C-u")
    g.t.expect("What should we do in garden?")
    png = root / "sample.png"
    png.write_bytes(base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aDUcAAAAASUVORK5CYII="))
    g.t.paste(str(png))
    g.t.expect("[Image #1]")
    g.t.keys("Enter")
    g.t.expect("Done: [Image #1]")
    assert (g.home / "saw.png").read_bytes() == png.read_bytes()
    assert len(g.told()) == 2
    print("Picture alone reached the new agent once, byte for byte")


def own_copy(root):
    g = Garden(root)
    g.t.keys("C-z", "n")
    g.t.expect("In its own copy")
    g.t.keys("-l", "Grow thyme")
    assert not list(root.glob("garden.*"))
    g.t.click("Enter start")
    g.t.expect("Done: Grow thyme")
    assert g.told() == ["Plant the peas", "Grow thyme"]
    assert len(list(root.glob("garden.*"))) == 1
    tabs = g.home / "config/mallee/panes"
    for file in tabs.glob("*.json"):
        assert '"begin"' not in file.read_text()
    print("Mouse start opened exactly one new checkout and retired its draft")


def folder(root):
    home, repo, config, agent = prepare(root)
    agent.write_text(CLAUDE)
    agent.chmod(0o700)
    (config / "projects").write_text(f"{repo}\n")
    t = Terminal(home, cwd=repo, args=("claude",))
    t.expect("New thread")
    t.keys("C-q", "c")
    t.expect("Another agent")
    t.keys("-l", "claude")
    t.keys("Enter")
    t.expect("In the folder itself")
    t.keys("Down")
    t.expect("Its own copy needs git.")
    t.keys("-l", "Count the trees")
    t.keys("Enter")
    t.expect("Done: Count the trees")
    assert not (repo / ".git").exists()
    print("Started in a folder without Git")


def long_history():
    repo = ui.HOME / "code/sydney"
    story = ui.Thread(repo, "e2345678-long", "Long history")
    for i in range(1000):
        story.you(f"Question {i}").says(f"Answer {i}")
    story.write()
    for width, height in [(200, 50), (80, 30)]:
        ui.COLS, ui.ROWS = width, height
        start = time.monotonic()
        screen = ui.Screen(repo, "claude", "--thread", story.sid)
        try:
            while "Answer 999" not in screen.text():
                if time.monotonic() - start >= 5:
                    raise AssertionError(screen.text())
                time.sleep(.02)
            opened = time.monotonic() - start
            ui.tmux("send-keys", "-t", screen.name, "-l", "One more question")
            screen.wait("One more question", secs=2)
            print(f"{width}×{height} opened 2,000 turns in {opened:.3f}s")
            assert opened < 1, opened
        finally:
            screen.close()


def play():
    ui.make_home()
    s = ui.new_frame()
    try:
        for width, height in [(200, 50), (120, 30), (80, 30)]:
            ui.tmux("resize-window", "-t", s.name, "-x", str(width), "-y", str(height))
            s.wait("Message claude", secs=8)
            s.keys("lit:漢字 مرحبا 🌱")
            canvas = s.wait("漢字 مرحبا 🌱", secs=5)
            s.keys("C-n")
            chat = s.wait("漢字 مرحبا 🌱", secs=5)
            row = next(i for i, line in enumerate(chat.splitlines()) if "漢字" in line)
            assert "────" in chat.splitlines()[row - 1], chat
            s.keys("C-n")
            s.wait("漢字 مرحبا 🌱", secs=5)
            s.keys("C-u")
            s.wait("Message claude", "漢字", secs=5)
            assert "Both tests pass" in canvas, canvas
        s.keys("lit:\x1b[200~" + "A complete line\n" * 500 + "\x1b[201~")
        s.wait("[Pasted 500 lines]", "A complete line", secs=8)
        s.keys("Left")
        s.wait("A complete line", "[Pasted 500 lines]", secs=8)
        print("Canvas, Chat, Unicode and a 500-line paste passed")
    finally:
        s.close()


if __name__ == "__main__":
    with ui.TEMP:
        try:
            play()
            long_history()
            os.environ["MALLEE_TEST_FRAME"] = "1"
            isolated(interrupted)
            isolated(delivery)
            for mode in ("canvas", "chat"):
                os.environ["MALLEE_TEST_LAYOUT"] = mode
                isolated(begin)
            isolated(picture)
            isolated(own_copy)
            isolated(folder)
        finally:
            for socket in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME / "private.sock"]:
                if socket.is_socket():
                    ui.sh("tmux", "-S", str(socket), "kill-server", env=ui.env(), check=False)
