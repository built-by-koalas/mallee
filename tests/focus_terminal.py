"""Focus belongs to one window. Use the disposable frame fixture and its fake agents."""
import sys

from frame_terminal import ui


def play():
    if "--narrow" in sys.argv:
        ui.COLS, ui.ROWS = 80, 30
    ui.make_home()
    s = ui.new_frame()
    try:
        def wait(text, gone=None):
            return s.wait(text, gone, secs=12)

        def focus(*keys):
            s.keys("C-q", "F")
            wait("Only the conversation")
            s.keys(*keys, "Enter")

        def click(word):
            row, text = next((i, t) for i, t in enumerate(wait(word).splitlines()) if word in t)
            col = text.index(word) + 2
            s.keys(f"lit:\x1b[<0;{col};{row+1}M\x1b[<0;{col};{row+1}m")

        click("Focus")
        click("Only the conversation")
        click("Everything")
        wait("Both tests pass", "Everything")
        s.keys("lit:hold my draft")
        focus("Down")
        wait("hold my draft", "PROJECTS")
        wait("Everything")
        s.keys("C-q", "F")
        wait("Both tests pass", "Everything")
        print("Prompt restores the thread and draft", flush=True)
        focus("Down", "Down")
        wait("‹ Back")
        s.keys("lit:echo code''ready", "Enter")
        wait("codeready")
        s.keys("C-q", "J")
        wait("Back to the terminal")
        s.keys("lit: safely")
        wait("hold my draft safely")
        s.keys("C-q", "K")
        wait("Write to the agent")
        s.keys("lit:echo code''again", "Enter")
        wait("codeagain")
        s.keys("C-q", "F")
        wait("codeagain", "Everything")
        print("Code switches between the shell and the agent", flush=True)
        focus("Up")
        wait("About src/search.js")
        s.keys("lit:]c", "C-q", "j")
        wait("Back to the terminal")
        s.keys("C-u")
        wait("Back to the terminal", "hold my draft")
        s.keys("Down")
        wait("About test/search.test.js")
        s.keys("C-q", "j", "Up")
        wait("About src/search.js")
        s.keys("C-q", "F")
        wait("‹ Back", "Everything")
        print("Review changes files and returns to the tabs", flush=True)
    finally:
        s.close()


if __name__ == "__main__":
    with ui.TEMP:
        try:
            play()
        finally:
            for socket in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME / "private.sock"]:
                if socket.is_socket():
                    ui.sh("tmux", "-S", str(socket), "kill-server", env=ui.env(), check=False)
