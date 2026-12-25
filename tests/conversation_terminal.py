"""Conversations in Canvas and Chat on a private terminal with a pretend agent."""
import os
import time

from frame_terminal import ui
from tui_terminal import isolated
from words_terminal import Garden


def delivery(root):
    g = Garden(root)
    words = "\n".join(f"line {i}" for i in range(500))
    g.t.keys("-l", "\x1b[200~" + words + "\x1b[201~")
    g.t.expect("[Pasted 500 lines]")
    g.t.keys("Enter")
    g.tells("Plant the peas", words)
    print("The pretend agent received all 500 lines once")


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
            isolated(delivery)
        finally:
            for socket in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME / "private.sock"]:
                if socket.is_socket():
                    ui.sh("tmux", "-S", str(socket), "kill-server", env=ui.env(), check=False)
