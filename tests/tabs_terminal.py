"""Terminal tabs in an isolated New layout checkout with a pretend conversation."""
from frame_terminal import ui


def play():
    ui.make_home()
    s = ui.new_frame()
    try:
        def wait(text, gone=None):
            return s.wait(text, gone, secs=9)

        s.keys("C-q", "c")
        wait("Another agent")
        s.keys("lit:claude")
        wait("Another agent", "codex")
        s.keys("Escape")
        wait("Both tests pass", "Another agent")
        s.keys("C-z", "i")
        wait("A shell in")
        s.keys("lit:\x1b[200~printf 'ok%s' 'now' && echo done | cat\x1b[201~")
        wait("Run it in a terminal")
        assert "oknowdone" not in s.text()
        row, text = next((i, t) for i, t in enumerate(s.text().splitlines()) if "Run it in a terminal" in t)
        col = text.index("Run it in a terminal") + 1
        s.keys(f"lit:\x1b[<0;{col};{row+1}M\x1b[<0;{col};{row+1}m")
        wait("oknowdone")
        s.keys("C-q", "c")
        wait("A shell in")
        s.keys("1")
        wait("‹ Back")
        s.keys("lit:echo on''going && sleep 60", "Enter")
        wait("ongoing")
        wait("sleep ●")
        s.keys("F12")
        wait("Both tests pass", "‹ Back")
        s.keys("C-q", "l")
        wait("‹ Back")
        assert "ongoing" in s.text()
        s.keys("C-q", "X")
        wait("Close again to stop it.")
        assert "ongoing" in s.text()
        s.keys("C-q", "X")
        wait("Both tests pass", "ongoing")
        s.keys("C-q", "T")
        wait("‹ Back")
        s.keys("lit:echo bye''bye; exit 7", "Enter")
        wait("ended: 7.")
        assert "byebye" in s.text()
        s.keys("Enter")
        wait("‹ Back", "ended: 7.")
        s.keys("lit:echo re''started", "Enter")
        wait("restarted")
        s.keys("C-q", "X")
        wait("Both tests pass", "restarted")
        assert "Close again" not in s.text()
        assert "Esc back to the agent" not in s.text()
        print("Leave, return, guarded close, restart and idle close passed")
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
