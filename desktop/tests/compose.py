"""Private home, server and two scripted panes for the GPUI interaction test."""
import os
from pathlib import Path
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tests"))
from tui_terminal import ends_cleanly, environment, isolated, prepare


def run(root):
    home, repo, _, agent = prepare(root)
    (home / "bin/tmux").symlink_to(shutil.which("tmux"))
    env = environment(home)
    env.update(PATH=f"{home}/bin:/usr/bin:/bin", TMUX_TMPDIR=str(root), MALLEE_MUX="tmux",
               MALLEE_DESKTOP_FIXTURE=str(repo),
               # what answers codex's approvals is off, and tested all the same
               MALLEE_TEST_CODEX_APPROVALS="1")
    agent.write_text("#!" + sys.executable + "\n" + r'''import os, sys, time, tty, select, shutil
from pathlib import Path
tty.setraw(0)
out = Path(sys.argv[-1])
if sys.argv[1] == "--resume":
    Path("cli").write_text(shutil.which("mallee"))
out.touch()
shown = 0
def show(n):
    global shown
    shown = n
    if n == 9: sys.exit(0)
    body = ("Which suite?\r\n" + ("❯" if n == 1 else " ") + " 1. Unit\r\n"
            + ("❯" if n == 2 else " ") + " 2. Integration\r\n"
            + ("❯" if n == 3 else " ") + " 3. Type something.\r\n"
            "Enter to select · ↑/↓ to navigate · Esc to cancel") if n else "? for shortcuts\r\n❯ "
    # One command after the other, asked for in the same words, and one whose heading has scrolled off.
    if n in (5, 6, 7):
        body = ("" if n == 7 else "  Would you like to run the following command?\r\n\r\n") + "  $ " + ("ls build", "rm -rf build", "cargo test")[n - 5]
        body += ("\r\n\r\n› 1. Yes, proceed (y)\r\n  2. No, and tell Codex what to do differently (esc)\r\n\r\n"
                 "  Press enter to confirm or esc to cancel")
    if n == 8: body = "• Working (1s • esc to interrupt)\r\n\r\n› "
    # at work, with no sign of it but a line that moves
    if n == 10: body = f"{time.monotonic():.1f} s\r\n❯ "
    if n == 4: body = "────────────\r\n❯ keep this\r\n────────────"
    os.write(1, ("\033[2J\033[H" + body).encode())
show(1 if out.name == "guard" else 0)
control = out.with_suffix(".screen")
while True:
    if control.exists():
        show(int(control.read_text()))
        control.unlink()
    if shown == 10: show(10)
    if not select.select([0], [], [], .01)[0]: continue
    b = os.read(0, 1)
    if not b: break
    with out.open("ab") as f:
        f.write(b)
    if b == b"!": show(1)
    # its question at the start has no hook: the number is the answer, as claude takes it
    if out.name == "guard" and b == b"2": show(0)
    if 0 < shown < 4 and b in (b"2", b"3"): show(int(b))
    if shown == 5 and b == b"1": show(6)
    if shown == 7 and b == b"\x1b": show(8)
''')
    agent.chmod(0o700)

    def tmux(*args):
        return subprocess.check_output(["tmux", "-S", home / "private.sock", "-f", "/dev/null", *args],
                                       cwd=repo, env=env, text=True, timeout=10).strip()

    for cmd, name in [("new-session", "parent"), ("new-window", "tests")]:
        pane = tmux(cmd, "-d", "-P", "-F", "#{pane_id}", "-n", "claude", sys.executable, agent, name)
        for k, v in {"agent": "claude", "started": "1", "session": name, "name": name, "permission": name}.items():
            tmux("set-option", "-pt", pane, "@mallee_" + k, v)
        if name == "parent":
            parent = pane
        else:
            tmux("set-option", "-pt", pane, "@mallee_parent", parent)
    subprocess.run([sys.argv[1], "--exact", sys.argv[2], "--nocapture"], env=env, cwd=repo, timeout=120, check=True)


ends_cleanly()
isolated(run)
