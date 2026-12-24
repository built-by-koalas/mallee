"""python3 tests/command_queue.py target/debug/mallee — real commands in two linked worktrees."""
from pathlib import Path
import subprocess
import sys
import tempfile
import time

QUEUE = [str(Path(sys.argv[1]).resolve()), "queue"]


def run(folder: Path, *args: str) -> str:
    return subprocess.check_output(args, cwd=folder, text=True, timeout=10)


def wait_for(folder: Path, count: int) -> list[str]:
    end = time.monotonic() + 10
    while time.monotonic() < end:
        rows = run(folder, *QUEUE, "list").splitlines()
        if len(rows) == count and sum("  running  " in row for row in rows) == min(count, 1):
            return rows
        time.sleep(.05)
    raise AssertionError(rows)


with tempfile.TemporaryDirectory() as temp:
    root = Path(temp).resolve()
    a, b = root / "one", root / "two words"
    run(root, "git", "init", "-q", str(a))
    (a / "Makefile").write_text("""build:
	@pwd
	@echo "$(NAME) diagnostic" >&2
	@touch began
	@while test -e hold; do sleep .1; done
	@echo $(NAME) > result
""")
    run(a, "git", "add", "Makefile")
    run(a, "git", "-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-qm", "fixture")
    run(a, "git", "worktree", "add", "--detach", "-q", str(b))

    def start(folder: Path, *args: str) -> subprocess.Popen[str]:
        return subprocess.Popen([*QUEUE, "--", *args], cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

    (a / "hold").touch()
    first = start(a, "make", "NAME=one")
    try:
        wait_for(b, 1)
        end = time.monotonic() + 10
        while not (a / "began").exists():
            assert time.monotonic() < end, "first build did not start"
            time.sleep(.05)
        second = start(b, "make", "NAME=two")
        rows = wait_for(a, 2)
        assert str(a) in rows[0] and str(b) in rows[1] and "waiting" in rows[1], rows
        assert "NAME=" not in str(rows)
        assert not (b / "began").exists(), rows
    finally:
        (a / "hold").unlink()
    for job, folder, name in [(first, a, "one"), (second, b, "two")]:
        out, err = job.communicate(timeout=10)
        assert (job.returncode, out.strip(), err.strip()) == (0, str(folder), name + " diagnostic"), (job.returncode, out, err)
        assert (folder / "result").read_text().strip() == name
    assert not wait_for(a, 0)
    print("PASS  two worktrees serialize Make builds with separate output and directories")

    runner = start(a, "sleep", "30")
    try:
        running, = wait_for(b, 1)
        refusal = subprocess.run([*QUEUE, "cancel", running.split()[0]], cwd=b, capture_output=True, timeout=5)
        assert refusal.returncode and b"already running" in refusal.stderr
        cancelled = start(b, "touch", "unexpected")
        _, waiting = wait_for(a, 2)
        run(a, *QUEUE, "cancel", waiting.split()[0])
        _, error = cancelled.communicate(timeout=5)
        assert cancelled.returncode and "cancelled" in error and not (b / "unexpected").exists()
        gone = start(a, "touch", "unexpected")
        wait_for(b, 2)
        gone.kill()
        gone.wait(timeout=5)
        assert wait_for(a, 1) == [running]
        other = root / "unrelated"
        run(root, "git", "init", "-q", str(other))
        assert run(other, *QUEUE, "--", "echo", "free").strip() == "free"
        failed = start(b, "sh", "-c", 'echo "$1"; echo diagnostic >&2; touch finished; exit 37', "sh", "a b; $HOME")
        wait_for(a, 2)
        last = start(a, "test", "-f", str(b / "finished"))
        wait_for(b, 3)
        assert not (b / "finished").exists()
    finally:
        runner.kill()
        runner.wait(timeout=5)
    assert failed.communicate(timeout=10) == ("a b; $HOME\n", "diagnostic\n")
    assert failed.returncode == 37 and last.wait(timeout=10) == 0
    assert not (a / "unexpected").exists() and not wait_for(b, 0)
    print("PASS  cancel, killed waiter and runner, FIFO recovery, literal arguments and exit 37")

    nested = start(a, *QUEUE, "--", "touch", "unexpected")
    _, error = nested.communicate(timeout=5)
    assert nested.returncode and "already inside" in error
    missing = start(a, "./missing-program")
    missing.communicate(timeout=5)
    assert missing.returncode and not wait_for(b, 0)
    assert run(b, *QUEUE, "--", "echo", "recovered").strip() == "recovered"
    print("PASS  nested submission refused and launch failure releases the queue")
