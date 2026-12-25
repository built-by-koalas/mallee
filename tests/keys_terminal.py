"""Play the frame keys against a pretend agent in a disposable tmux."""
import sys

from frame_terminal import ui


def play():
    ui.make_home()
    screen = ui.new_frame()
    try:
        screen.wait("PROJECTS", secs=8)
        for width, height in [(200, 50), (120, 30), (80, 30)]:
            ui.tmux("resize-window", "-t", screen.name, "-x", str(width), "-y", str(height))
            for key, text in [("C-z", "Threads by project"), ("C-q", "Split beside")]:
                screen.keys(key)
                shown = screen.wait(text, secs=6)
                assert "Esc close" in shown and "Empty search" in shown, shown
                if "↓ scroll" in shown:
                    screen.keys("Down")
                    assert screen.text() != shown
                    screen.keys("Up")
                screen.keys("Escape")
                screen.wait("Both tests pass", "Esc close", secs=6)
        screen.keys("C-q", "y")
        screen.wait("Nothing on y", secs=6)
        screen.keys("C-q", "|")
        screen.wait("No room for two here", secs=6)
        ui.tmux("resize-window", "-t", screen.name, "-x", "200", "-y", "50")
        screen.keys("C-z")
        lines = screen.wait("Threads by project", secs=6).splitlines()
        row = next(i for i, line in enumerate(lines) if "Sidebar" in line)
        col = lines[row].index("Sidebar")
        screen.keys(f"lit:\x1b[<0;{col+1};{row+1}M\x1b[<0;{col+1};{row+1}m")
        screen.wait("Both tests pass", "PROJECTS", secs=6)
        screen.keys("C-q", "b")
        screen.wait("PROJECTS", secs=6)
        screen.keys("lit:\x1b[200~draft\x1ab\x1btext\x1b[201~")
        assert "PROJECTS" in screen.text() and "Esc close" not in screen.text()
        screen.close()
        settings = ui.HOME / "config/mallee"
        (settings / "tui.toml").write_text("new-layout = true\nvim-keys = true\n")
        (settings / "keys.toml").write_text("[workspace]\ninbox = 'y'\n")
        screen = ui.Screen(ui.HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty")
        screen.wait("Both tests pass", secs=12)
        screen.keys("lit:half draft", "Left", "Escape")
        screen.wait("NORMAL", secs=6)
        screen.keys("k", "Space")
        menu = screen.wait("Esc close", secs=6)
        assert any(line.split()[:2] == ["y", "Inbox"] for line in menu.splitlines()), menu
        screen.keys("Escape", "i", "lit:X")
        screen.wait("half drafXt", "NORMAL", secs=6)
        print("Leader menus, small-window scrolling, blocked and unknown keys, click and paste passed")
    finally:
        screen.close()


def nvim():
    ui.make_home()
    screen = ui.new_frame()
    try:
        root = ui.HOME / "code/sydney"
        keys = ["Esc", "Space", "C-z", "C-w", "C-q"]
        (root / "test.vim").write_text("set ttimeoutlen=30\n" + "".join(
            f'nnoremap <{k}> <Cmd>call writefile(["{k}"], "received", "a")<CR>\n' for k in keys))
        screen.keys("C-q", "T")
        screen.wait("‹ Back", secs=8)
        screen.keys("lit:nvim -u test.vim -i NONE --noplugin", "Enter")
        screen.wait("0,0-1", secs=8)
        for key in ("Escape", "Space", "C-z", "C-w"):
            screen.keys(key, pause=.15)
            assert "Esc close" not in screen.text()
        screen.keys("C-q")
        screen.wait("Split beside", secs=5)
        screen.keys("C-q")
        assert (root / "received").read_text().splitlines() == keys
        screen.keys("lit::qa!", "Enter", "lit:exit", "Enter")
        print("nvim received Esc, Space, Ctrl+Z, Ctrl+W and one doubled leader")
    finally:
        screen.close()


def menu_line(prefix, key, width):
    """One fresh checkout per command, so even Shell cannot affect the next play."""
    ui.make_home()
    screen = ui.new_frame()
    try:
        ui.tmux("resize-window", "-t", screen.name, "-x", width, "-y", "30" if width == "80" else "50")
        screen.keys(prefix, pause=.1)
        screen.wait("Esc close", secs=6)
        screen.keys(r"\;" if key == ";" else key)
        text = screen.text()
        assert "Nothing on " not in text and not text.splitlines()[-1].strip().startswith("Esc close"), (prefix, key, text)
        print(width, prefix, key, "recognized", flush=True)
    finally:
        screen.close()


def every_line():
    import subprocess
    rows = {"C-z": "x v l p w j g b i z F t h % u a / $ o q d n s Space Enter e f , ?",
            "C-q": "h j k l o n p a 1 ; e | - z F b c X T :"}
    for width in ("200", "80"):
        for prefix, keys in rows.items():
            for key in keys.split():
                subprocess.run([sys.executable, "-B", __file__, ui.BIN, prefix, key, width], check=True)


if __name__ == "__main__":
    with ui.TEMP:
        try:
            if sys.argv[2:] == ["--all"]:
                every_line()
            elif sys.argv[2:] == ["--nvim"]:
                nvim()
            elif len(sys.argv) == 5:
                menu_line(*sys.argv[2:])
            else:
                play()
        finally:
            for socket in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME / "private.sock"]:
                if socket.is_socket():
                    ui.sh("tmux", "-S", str(socket), "kill-server", env=ui.env(), check=False)
