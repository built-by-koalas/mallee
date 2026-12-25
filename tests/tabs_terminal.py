"""Terminal tabs in an isolated New layout checkout with a pretend conversation."""
import re
import sys
import time

from frame_terminal import ui


def play():
    if "--narrow" in sys.argv:
        ui.COLS, ui.ROWS = 80, 30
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
        s.keys("lit:\x1b[200~true && echo 'ok'nowdone | cat\x1b[201~")
        wait("Run it in a terminal")
        assert "oknowdone" not in s.text()
        row, text = next((i, t) for i, t in enumerate(s.text().splitlines()) if "Run it in a terminal" in t)
        col = text.index("Run it in a terminal") + 1
        s.keys(f"lit:\x1b[<0;{col};{row+1}M\x1b[<0;{col};{row+1}m")
        wait("oknowdone")
        s.keys("lit:export STILL=original; echo shell''ready", "Enter")
        wait("shellready")

        # Lose the disposable attachment, keeping the multiplexer and shell alive.
        def private(*args):
            return ui.sh("tmux", "-S", str(ui.HOME / "private.sock"), *args, env=ui.env(), check=False)

        def clients():
            rows = private("list-sessions", "-F", "#{session_id} #{session_name}").splitlines()
            return [r.split()[0] for r in rows if " mallee-shell-" in r]

        old, = clients()
        private("kill-session", "-t", old)
        for _ in range(80):
            if any(client != old for client in clients()) and "‹ Back" in s.text():
                break
            time.sleep(.1)
        else:
            raise AssertionError(s.text())
        wait("shellready", "Not connected")
        s.keys('lit:echo "still-$STILL"', "Enter")
        wait("still-original")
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
        wait("oknowdone", "ongoing")
        s.keys("C-q", "T")
        wait("‹ Back")
        s.keys("lit:echo bye''bye; exit 7", "Enter")
        wait("ended: 7.")
        assert "byebye" in s.text()
        s.keys("Enter")
        wait("‹ Back", "ended: 7.")
        s.keys("lit:echo re''started", "Enter")
        wait("restarted")
        root = ui.HOME / "code/sydney"
        (root / "mouse.py").write_text(r"""
import os, tty, termios, select
save = termios.tcgetattr(0)
try:
    tty.setraw(0)
    print("\033[?1000h\033[?1006h\033[31mMOUSE-READY\033[0m", flush=True)
    data = b""
    while not data.endswith(b"!") and select.select([0], [], [], 8)[0]:
        data += os.read(0, 128)
        open("received", "wb").write(data)
finally:
    print("\033[?1006l\033[?1000l", flush=True)
    termios.tcsetattr(0, termios.TCSANOW, save)
""")
        s.keys("lit:python3 mouse.py", "Enter")
        screen = wait("MOUSE-READY")
        color = ui.tmux("capture-pane", "-ep", "-t", s.name)
        assert re.search(r"\x1b\[(?:31|38;5;1)mMOUSE-READY", color), repr(next(r for r in color.splitlines() if "MOUSE-READY" in r))
        x = next(line.index("MOUSE-READY") for line in screen.splitlines() if "MOUSE-READY" in line)
        s.keys(f"lit:\x1b[<4;{x+3};6M\x1b[<4;{x+3};6m")
        assert not (root / "received").exists()
        s.keys(f"lit:\x1b[<0;{x+3};6M\x1b[<0;{x+3};6m")
        assert (root / "received").read_bytes().startswith(b"\x1b[<0;3;2M"), s.text()
        s.keys("C-c", "Escape", "Tab", "Up", "Down", "Left", "Right", "C-w", "lit:!")
        received = (root / "received").read_bytes()
        assert received.endswith(b"\x03\x1b\t\x1b[A\x1b[B\x1b[D\x1b[C\x17!"), received
        s.keys('lit:env -u TMUX -u TMUX_PANE TMUX_TMPDIR="$HOME" tmux -S "$HOME/nested.sock" -f /dev/null new-session', "Enter")
        wait("[0]")
        s.keys("lit:echo nested''ready", "Enter")
        wait("nestedready")
        s.keys("lit:exit", "Enter")
        wait("restarted", "[0]")
        s.keys("C-q", "X")
        wait("oknowdone", "restarted")
        s.keys("C-q", "X")
        wait("Both tests pass", "oknowdone")
        assert "Close again" not in s.text()
        assert "Esc back to the agent" not in s.text()
        print("New tab, paste, pointer, guarded close, restart, colour, mouse and nested tmux passed")
    finally:
        s.close()


if __name__ == "__main__":
    with ui.TEMP:
        try:
            play()
        finally:
            for socket in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.HOME / "nested.sock", ui.SOCK, ui.HOME / "private.sock"]:
                if socket.is_socket():
                    ui.sh("tmux", "-S", str(socket), "kill-server", env=ui.env(), check=False)
