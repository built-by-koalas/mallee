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

    env.setdefault("RUSTUP_HOME", str(Path.home() / ".rustup"))
    env["CARGO_HOME"] = str(root / "cargo")
    for tree in (a, b):
        (tree / "Cargo.toml").write_text('[package]\nname="demo"\nversion="0.1.0"\nedition="2021"\n')
        (tree / "src").mkdir()
        (tree / "src/main.rs").write_text('fn main() { println!("' + tree.name + '"); }')

    build = [BIN, "queue", "--build", "native", "--", "sh", "-ec",
             'cargo build --offline -j 1; echo "$MALLEE_BUILD_DIR"']

    def output(tree: Path) -> Path:
        result = run(tree, *build, check=False)
        assert result.returncode == 0, result.stderr
        out = Path(result.stdout.strip())
        assert run(tree, str(out / "debug/demo")).stdout.strip() == tree.name
        return out

    first = output(a)
    second = output(b)
    assert first != second and first == output(a)
    env["RUSTFLAGS"] = "-C opt-level=1"
    different = output(a)
    assert different not in (first, second)
    del env["RUSTFLAGS"]
    assert (b / "target/existing").read_text() == "unmanaged"
    print("PASS  real Cargo outputs reused locally and isolated across worktrees and compiler settings")

    def preview() -> dict[Path, str]:
        text = run(b, BIN, "storage", "clean").stdout
        return {Path(line.split("Would remove ")[1].split(" only. Run ")[0]): line.split()[-1]
                for line in text.splitlines() if "Would remove " in line}

    clean = [BIN, "storage", "clean", "--apply"]
    plan = preview()
    assert set(plan) == {first, second, different} and all(p.is_dir() for p in plan)
    assert first == output(a)
    assert run(b, *clean, plan[first], check=False).returncode and first.exists()
    assert run(a, *clean, str(a / "build"), check=False).returncode
    print("PASS  preview only, stale cleanup rejected after reuse, arbitrary paths refused")

    script = 'echo "$MALLEE_BUILD_DIR"; read done'
    with subprocess.Popen([BIN, "queue", "--build", "live", "--", "sh", "-c", script],
                          cwd=b, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as active:
        assert active.stdout is not None and active.stdin is not None
        live = Path(active.stdout.readline().strip())
        assert live.is_absolute() and live.is_dir()
        assert "active" in run(a, BIN, "storage").stdout
        assert live not in preview()
        (second / "link").symlink_to(a / "build")
        run(a, *clean, preview()[second])
        assert not second.exists() and first.is_dir() and different.is_dir() and live.is_dir()
        assert (a / "build/source.rs").read_text() == (b / "build/source.rs").read_text() == "tracked source"
        assert (b / "target/existing").read_text() == "unmanaged"
        active.communicate("done\n", timeout=5)
    assert live in preview()
    print("PASS  only selected idle output removed, active build and source untouched")

    # Some launchers close inherited descriptors before doing work.
    close_fds = "import os; os.closerange(3, 256); print(os.environ['MALLEE_BUILD_DIR'], flush=True); input()"
    with subprocess.Popen([BIN, "queue", "--build", "closed-fds", "--", sys.executable, "-c", close_fds],
                          cwd=a, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as job:
        assert job.stdout is not None
        busy = Path(job.stdout.readline().strip())
        assert busy.is_absolute() and busy not in preview()
        job.communicate("done\n", timeout=5)
    assert busy in preview()
    print("PASS  closing inherited descriptors does not expose active output to cleanup")

    token = preview()[first]
    first.rename(first.with_name("saved"))
    first.symlink_to(a / "build")
    assert run(a, *clean, token, check=False).returncode
    assert (a / "build/source.rs").read_text() == "tracked source"
    print("PASS  replacement symlink cannot redirect cleanup")
