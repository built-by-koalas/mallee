"""python3 tests/discoveries.py target/debug/mallee"""
import json
from pathlib import Path
import subprocess
import tempfile

from tui_terminal import BIN, environment


def check(home: Path) -> None:
    env = environment(home)
    root = home / "garden"
    root.mkdir()

    def run(*args: str, refused: bool = False) -> str:
        proc = subprocess.run(args, cwd=root, env=env, text=True, capture_output=True, timeout=30)
        assert (proc.returncode != 0) == refused, (args, proc)
        return proc.stdout.strip()

    def claims(*args: str, refused: bool = False) -> str:
        return run(BIN, "context", "discoveries", *args, refused=refused)

    def states() -> dict[str, str]:
        rows = (json.loads(line) for line in claims().splitlines())
        return {r["claim"]["kind"]: r["status"] for r in rows}

    run("git", "init", "-q")
    main = root / "main.rs"
    main.write_text("// private message that must remain in this file")
    run("git", "add", "main.rs")
    run("git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "base")
    permitted = ("--for", "codex,claude", "main.rs")
    key = claims("add", "file", *permitted)
    assert claims("add", "file", *permitted) == key
    claims("add", "all_entries", *permitted)
    assert states() == {"file": "observed", "all_entries": "hypothesis"}
    assert "private message" not in (root / ".git/mallee/discoveries.json").read_text()
    (root / "another.rs").write_text("fn main() {}")
    assert states() == {"file": "observed", "all_entries": "needs verification"}
    main.write_text("changed")
    assert states()["file"] == "needs verification"
    claims("rm", key)
    assert "file" not in states()
    (root / ".env").write_text("PRIVATE=value")
    claims("add", "file", "--for", "codex", ".env", refused=True)
    claims("add", "file", "--for", "anyone", "main.rs", refused=True)
    print("PASS  repository evidence, recipients, deletion, hypotheses and invalidation")


with tempfile.TemporaryDirectory() as tmp:
    check(Path(tmp).resolve())
