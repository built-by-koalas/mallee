"""The right-side jobs page uses the existing checkout jobs. Never open a real URL."""
import json
import sys

from frame_terminal import ui


def play():
    if "--narrow" in sys.argv:
        ui.COLS, ui.ROWS = 80, 30
    ui.make_home()
    root = ui.HOME / "code/sydney"
    opener = ui.HOME / "bin/open"
    opener.write_text('#!/bin/sh\nprintf "%s" "$1" > "$HOME/opened"\n')
    opener.chmod(0o755)
    (ui.HOME / "bin/xdg-open").symlink_to(opener)
    ui.mallee("run", "server", "--", "sh", "-c", "echo ready http://localhost:45678; exec sleep 90", cwd=root)

    def job():
        row, = json.loads(ui.mallee("jobs", "--json", cwd=root))
        return row

    original = job()
    s = ui.new_frame()
    try:
        def wait(text, gone=None):
            return s.wait(text, gone, secs=10)

        def click(word):
            row, text = next((i, t) for i, t in enumerate(wait(word).splitlines()) if word in t)
            col = text.index(word) + 2
            s.keys(f"lit:\x1b[<0;{col};{row+1}M\x1b[<0;{col};{row+1}m")

        s.keys("C-z", "j")
        wait("ready http://localhost:45678")
        wait("Preview :45678")
        s.keys("Right")
        wait("Enter open in browser")
        assert not (ui.HOME / "opened").exists()
        if "--narrow" in sys.argv:
            click("Enter open in browser")
        else:
            s.keys("Enter")
        assert (ui.HOME / "opened").read_text() == "http://localhost:45678"
        click("$ server")
        wait("Enter attach")
        s.keys("C-z", "i")
        wait("Both tests pass", "Enter attach")
        s.keys("C-z", "i")
        wait("Enter attach")
        s.keys("C-q", "X")
        wait("Both tests pass", "Enter attach")
        assert job()["id"] == original["id"]
        s.keys("C-z", "i")
        wait("Open something")
        s.keys("lit:Jobs, servers", "Enter")
        wait("ready http://localhost:45678")
        assert job()["id"] == original["id"]
        if "--narrow" in sys.argv:
            click("Stop")
        else:
            s.keys("s")
        wait("Enter attach", "Preview :45678")
        assert job()["status"] != original["status"]
        print("Jobs, preview, hide, reopen and stop passed")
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
