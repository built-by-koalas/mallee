"""Split and switch two pretend conversations and two disposable shells."""
import sys

from frame_terminal import ui


def play():
    ui.make_home()
    root = ui.HOME / "code/sydney"
    ui.Thread(root, "b2345678-other", "Check inventory").you("Count products").says("Twelve products").write()
    s = ui.new_frame(outside="--outside" in sys.argv)
    try:
        def wait(text, gone=None):
            return s.wait(text, gone, secs=10)
        s.keys("lit:first draft", "C-q", "|")
        wait("New tab")
        s.keys("Down", "Enter")
        wait("Twelve products", "New tab")
        s.keys("lit:second draft", "C-q", "z")
        wait("second draft", "Both tests pass")
        assert "Zoomed" in s.text()
        s.keys("C-q", "h")
        wait("first draft", "Zoomed")
        s.keys("C-q", "l")
        wait("second draft")
        s.keys("C-q", "X")
        wait("first draft", "Twelve products")
        s.keys("C-q", "-")
        wait("New tab")
        s.keys("C-q", "k", "C-q", "z")
        wait("first draft", "New tab")
        s.keys("C-q", "z", "C-q", "j", "C-q", "X")
        wait("first draft", "New tab")
        def click(x, y, button=0):
            s.keys(f"lit:\x1b[<{button};{x};{y}M\x1b[<{button};{x};{y}m")
        click(55, 1, 2)
        menu = wait("Split beside").splitlines()
        y = next(i for i, row in enumerate(menu) if "Split beside" in row)
        click(menu[y].index("Split beside") + 1, y + 1)
        wait("New tab")
        click(135, 5)
        wait("second draft")
        ui.tmux("resize-window", "-t", s.name, "-x", "80", "-y", "30")
        wait("second draft", "Both tests pass")
        ui.tmux("resize-window", "-t", s.name, "-x", "200", "-y", "50")
        wait("Both tests pass")
        click(55, 9)
        wait("first draft")
        click(s.text().splitlines()[0].rindex("×") + 1, 1)
        wait("first draft", "Twelve products")
        print("Split, switch, zoom, close and restore independent drafts passed", flush=True)
        s.keys("C-q", "T")
        wait("‹ Back")
        s.keys("lit:nvim -u NONE -i NONE --noplugin", "Enter")
        wait("0,0-1")
        s.keys("C-q", "|")
        wait("New")
        s.keys("C-q", "T")
        wait("‹ Back")
        s.keys("lit:while true; do echo testing-log; sleep 1; done", "Enter")
        wait("testing-log")
        s.keys("C-q", "h", "lit:iEDITOR", "Escape")
        wait("EDITOR")
        assert "testing-log" in s.text()
        s.keys("C-q", "l")
        assert s.text().splitlines()[2].index("‹ Back") > 140, s.text()
        s.keys("C-c", "lit:echo second > probe", "Enter", pause=1)
        assert (root / "probe").exists(), s.text()
        assert (root / "probe").read_text() == "second\n", s.text()
        s.keys("C-q", "h", "lit::qa!", "Enter")
        print("nvim and a live log received separate input")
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
