"""Exercise the opt-in terminal frame. Run with python3 tests/frame_terminal.py target/debug/mallee."""
import fcntl
import os
import subprocess
from pathlib import Path
import sys

os.environ.setdefault("MALLEE_SCREENS_TEXT", "1")
os.environ["MALLEE_SCREENS_SIZE"] = "200x50"
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "design"))
import screens as ui


def play():
    ui.make_home()
    main = ui.Thread(ui.SHOP, "a2b3c4d5-main", "Main checkout check")
    main.you("First prompt").says("Main only")
    main.you("This follow-up fits the full window but wraps across two lines beside Machines.").says("Second reply").write()
    ui.frame_settings_file()
    (ui.HOME / "config/mallee/projects").write_text(f"{ui.SHOP}\n")
    fresh = ui.Screen(ui.SHOP, "claude")
    try:
        header = fresh.wait("PROJECTS", secs=8).splitlines()[0]
        assert "New thread" in header and "Main checkout check" in header, header
        fresh.keys("lit:unsent-qa", "C-q", "e", "End", "Up", "Enter")
        fresh.wait("This Mac", secs=8)
        fresh.keys("C-q", "h")
        screen_text = fresh.wait("unsent-qa", secs=8)
        assert "New thread" in screen_text.splitlines()[0] and "Main only" not in screen_text, screen_text
        fresh.keys("C-q", "1")
        fresh.wait("Main only", secs=8)
        newer = ui.Thread(ui.SHOP, "b2b3c4d5-other", "Second window")
        newer.t += 3600
        newer.you("Second window").says("Other reply").write()
        other = ui.Screen(ui.SHOP, "claude", "--thread", "b2b3c4d5-other")
        try:
            other.wait("Other reply", secs=8)
            fresh.keys("C-q", "e", "End", "Up", "Enter")
            split = fresh.wait("This Mac", secs=8)
            assert "First prompt" in split and "beside Machines." in split and "Second reply" in split, split
            header = split.splitlines()[0]
            assert "Main checkout check" in header, header
            fresh.keys("Escape")
            wide = fresh.wait("Main only", "This Mac", secs=8)
            assert "First prompt" in wide and "Second reply" in wide, wide
        finally:
            other.close()
    finally:
        fresh.close()
    screen = ui.new_frame()
    try:
        rows = ui.run_api(op="side", group="project")
        trees = {r["note"]: r for r in rows if r["kind"] == "worktree"}
        for branch, folder, identity in [(ui.git("branch", "--show-current").strip(), ui.SHOP, "a2b3c4d5-main"), ("fix-empty-search", ui.HOME/"code/sydney", "a1b2c3d4-fix-empty")]:
            tree = trees[branch]
            assert tree["count"] and tree["id"] == f"tree:{folder}", tree
            assert any(r["kind"] == "thread" and r["thread"]["id"] == identity
                       and r["thread"]["cwd"] == str(folder) and r["project"] == tree["project"] for r in rows), rows
        def resize(width, height):
            ui.tmux("resize-window", "-t", screen.name, "-x", str(width), "-y", str(height))

        def wait(text, gone=None):
            return screen.wait(text, gone, secs=8)

        wait("PROJECTS")
        screen.keys("lit:\x1b[<0;5;7M\x1b[<0;5;7m")
        wait("THREADS  ⇄ Projects")
        screen.keys("lit:\x1b[<0;5;7M\x1b[<0;5;7m")
        wait("PROJECTS  ⇄ Status")
        screen.keys("C-k", "lit:Both tests pass")
        wait("Ctrl+R read only")
        screen.keys("C-r")
        wait("Read only · recent messages")
        wait("search ignores case")
        screen.keys("Escape", "Escape")
        wait("PROJECTS", "Read only")
        screen.keys("C-z", "b")
        wait("Both tests pass", "PROJECTS")
        screen.keys("C-q", "e")
        wait("j k move")
        screen.keys("Escape", "C-z", "l")
        wait("THREADS")
        screen.keys("C-z", "p")
        wait("PROJECTS")
        screen.keys("C-z", "i")
        assert "Both tests pass" in wait("Esc back to the agent")
        for width, height in [(120, 30), (80, 30)]:
            resize(width, height)
            wait("Esc back to the agent", "Both tests pass")
        screen.keys("Escape")
        wait("Both tests pass", "Esc back to the agent")
        screen.keys("C-z", "e")
        wait("PROJECTS", "Both tests pass")
        screen.keys("Escape", "C-z", "i")
        wait("A shell in")
        screen.keys("lit:apps", "Enter")
        wait("Apps")
        resize(200, 50)
        assert "Apps" in wait("Both tests pass")
        resize(59, 17)
        wait("Make the window at least 60 by 18.")
        resize(200, 50)
        assert "Apps" in wait("Both tests pass")
        screen.keys("Escape")
        wait("Both tests pass", "Apps ×")
        screen.keys("C-z", "i")
        wait("Enter edit  n New app")
        assert "Apps" in screen.text().splitlines()[0], screen.text()
        # A real SGR press and release inside this fixture's private outer pty.
        def click(x, y):
            ui.tmux("send-keys", "-t", screen.name, "-l", f"\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m")

        click(5, 45)
        wait("Notes ×")
        click(5, 46)
        wait("Apps ×")
        first = screen.text().splitlines()[0]
        click(first.rindex("×") + 1, 1)
        wait("Notes ×", "Apps ×")
        screen.keys("Escape")
        screen.keys("C-z", "e", "End")
        text = wait("▌⚙ Settings")
        assert sum(row.startswith("▌") for row in text.splitlines()) == 1, text
        screen.keys("PageUp")
        wait("▌⌕ Search")
        screen.keys("PageDown")
        wait("▌⚙ Settings")
        screen.keys("Home")
        wait("▌⌕ Search")
        screen.keys("G", "Up", "Enter")
        wait("This Mac")
        wait("mallee machine check")
        screen.keys("Enter")
        wait("Add a project")
        screen.shot("machines-expanded")
        screen.keys("Escape")
        wait("Both tests pass")
        print("Frame grouping, resize, reopen and mouse controls passed")
    finally:
        screen.close()


def quick_draft():
    ui.make_home()
    ui.frame_settings_file()
    (ui.HOME / "config/mallee/projects").write_text(f"{ui.SHOP}\n")
    (ui.HOME / "data/opencode").mkdir(parents=True, exist_ok=True)
    slow = ui.HOME / "bin/opencode"
    slow.write_text("""#!/bin/sh
[ "$1" = api ] || exit 1
touch "$HOME/reading"
for i in $(seq 1 150); do [ -f "$HOME/release" ] && break; sleep .1; done
echo '{"data":[]}'
""")
    slow.chmod(0o700)
    screen = ui.Screen(ui.SHOP, "claude")
    try:
        screen.wait("PROJECTS", secs=5)
        screen.keys("C-q", "c")
        screen.wait("Another agent", secs=4)
        screen.keys("lit:codex")
        screen.wait("Another agent", secs=3)
        # One input burst, without the fixture's usual pause between keys.
        ui.tmux("send-keys", "-t", screen.name, "Enter", "quick-draft")
        screen.wait("quick-draft", secs=2)
        text = screen.wait("In the folder itself", secs=3)
        assert text.count("quick-draft") == 1 and "Talk to koala" not in text, text
        assert "codex" in next(row for row in text.splitlines() if "In the folder itself" in row), text
        assert (ui.HOME / "reading").exists()
        (ui.HOME / "release").touch()
        screen.keys("BSpace", "lit:X")
        screen.wait("quick-drafX", secs=2)
        print("The selected agent keeps immediate typing while OpenCode is busy")
    finally:
        (ui.HOME / "release").touch()
        screen.close()


def cold_start():
    ui.make_home()
    ui.frame_settings_file()
    (ui.HOME / "config/mallee/projects").write_text(f"{ui.SHOP}\n")
    for name in ("codex", "opencode", "pi", "agy", "grok", "gh"):
        agent = ui.HOME / "bin" / name
        agent.write_text("#!/bin/sh\nexit 1\n")
        agent.chmod(0o700)
    (ui.HOME / "data/opencode").mkdir(parents=True, exist_ok=True)
    cache = ui.HOME / ".cache/mallee-threads"
    cache.mkdir(parents=True, exist_ok=True)
    with (cache / "opencode-1.lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        for folder in (ui.SHOP, ui.HOME):
            screen = ui.Screen(folder, start="koala")
            try:
                screen.wait("PROJECTS", secs=6)
                screen.keys("C-z", ",")
                screen.wait("Sidebar side", secs=6)
            finally:
                screen.close()
    print("Plain launch reaches Settings from the checkout and home with the OpenCode cache busy")
    panes = ui.HOME / "config/mallee/panes"
    panes.rename(panes.with_name("panes-backup"))
    panes.touch()
    for key in ("Escape", "C-c"):
        screen = ui.Screen(ui.SHOP, start="koala")
        screen.wait("Your draft stays here.", secs=6)
        screen.keys("Enter")
        screen.wait("Esc Close", secs=6)
        screen.keys(key)
        try:
            ui.tmux("has-session", "-t", "=" + screen.name)
        except subprocess.CalledProcessError as error:
            assert error.returncode == 1
        else:
            raise AssertionError(f"{key} did not close the failed workspace")
    print("The startup error offers retry and closes on Escape or Ctrl+C")


if __name__ == "__main__":
    with ui.TEMP:
        try:
            if sys.argv[2:] == ["quick-draft"]:
                quick_draft()
            elif sys.argv[2:] == ["cold-start"]:
                cold_start()
            else:
                play()
        finally:
            for socket in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME / "private.sock"]:
                if socket.is_socket():
                    ui.sh("tmux", "-S", str(socket), "kill-server", env=ui.env(), check=False)
