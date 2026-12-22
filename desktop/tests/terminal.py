"""A private checkout and tmux server, including when Cargo runs tests concurrently."""
import os
from pathlib import Path
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tests"))
from tui_terminal import ends_cleanly, environment, isolated, prepare


def run(root):
    home, repo, config, _ = prepare(root)
    repo = repo.rename(root / "repo's café #{session_name};")
    (home / "bin/tmux").symlink_to(shutil.which("tmux"))
    env = environment(home)
    env.update(PATH=f"{home}/bin:/usr/bin:/bin", SHELL="/bin/sh", TMUX_TMPDIR=str(root),
               MALLEE_DESKTOP_TERMINAL_TEST=str(repo), LANG="en_US.UTF-8")
    subprocess.run([sys.argv[1], "--exact", sys.argv[2], "--nocapture"], env=env, cwd=repo,
                   timeout=120, check=True)


ends_cleanly()
isolated(run)
