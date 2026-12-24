"""python3 tests/build_storage.py target/debug/mallee — disposable linked worktrees only."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

BIN = str(Path(sys.argv[1]).resolve())

with tempfile.TemporaryDirectory() as temp:
    root = Path(temp).resolve()
    a, b = root / "first", root / "second tree"
    env = dict(os.environ, HOME=str(root), XDG_CONFIG_HOME=str(root / "config"), MALLEE_MIN_FREE_GIB="0")

    def run(folder: Path, *args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
        return subprocess.run(args, cwd=folder, env=env, text=True, capture_output=True, check=check, timeout=15)

    run(root, "git", "init", "-q", str(a))
    (a / "build").mkdir()
    (a / "build/source.rs").write_text("tracked source")
    run(a, "git", "add", "build")
    run(a, "git", "-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-qm", "source")
    run(a, "git", "worktree", "add", "--detach", "-q", str(b))
    (b / "target").mkdir()
    (b / "target/existing").write_text("unmanaged")
    (a / "dist").symlink_to(b / "target")
    report = run(b, BIN, "storage").stdout
    assert "GiB free" in report and report.count("unmanaged") == 3, report
    assert str(a / "build") in report and str(b / "target") in report and str(a / "dist") not in report
    env["MALLEE_MIN_FREE_GIB"] = "99999999"
    assert "Low disk space" in run(a, BIN, "storage").stderr
    warned = run(b, BIN, "queue", "--", "echo", "still runs")
    assert warned.stdout == "still runs\n" and "Low disk space" in warned.stderr
    env["MALLEE_MIN_FREE_GIB"] = "0"
    print("PASS  worktree usage, symlink exclusion and low-space warnings")
