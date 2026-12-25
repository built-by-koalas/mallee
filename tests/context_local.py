"""python3 tests/context_local.py target/debug/mallee"""
import json
from pathlib import Path
import subprocess
import tempfile

from tui_terminal import BIN, environment


def check(home: Path) -> None:
    env = environment(home)
    repo = home / "shop"
    repo.mkdir()

    def git(*args: str) -> None:
        subprocess.run(["git", *args], cwd=repo, env=env, check=True)

    def ask(*args: str, cwd: Path = repo, refused: bool = False) -> dict:
        result = subprocess.run([BIN, "context", *args], cwd=cwd, env=env, capture_output=True, text=True, timeout=30)
        assert (result.returncode != 0) == refused, (args, result)
        return {} if refused else json.loads(result.stdout)

    git("init", "-q")
    item = repo / "item"
    item.write_text("base")
    git("add", "item")
    git("-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "base")
    sibling = home / "second"
    git("worktree", "add", "-q", "--detach", str(sibling))
    item.write_text("local")
    (sibling / "item").write_text("other")
    stamp = ask("read", "item")["stamp"]
    repeat = ("read", "--since", stamp, "item")
    hit = ask(*repeat)
    assert hit["unchanged"] and "text" not in hit and hit["age_seconds"] >= 0
    assert ask(*repeat, cwd=sibling)["text"] == "other"
    item.chmod(0o600 if item.stat().st_mode & 0o077 else 0o644)
    assert not ask(*repeat)["unchanged"]
    item.write_text("edited")
    assert ask(*repeat)["text"] == "edited"
    extra = repo / "new"
    extra.write_text("edited too")
    grep = ("edited", "item", "new")
    first = ask("grep", *grep)
    assert len(first["matches"]) == 2
    again = ("grep", "--since", first["stamp"])
    assert ask(*again, *grep)["unchanged"]
    assert not ask(*again, "too", "item", "new")["unchanged"]
    extra.write_text("other")
    assert len(ask(*again, *grep)["matches"]) == 1
    config = repo / ".git/mallee/config.toml"
    config.parent.mkdir(exist_ok=True)
    config.write_text("[efficiency]\nlocal_reads = false\n")
    assert ask("read", "--since", ask("read", "item")["stamp"], "item")["text"] == "edited"
    item.unlink()
    ask(*repeat, refused=True)
    item.symlink_to(extra)
    ask(*repeat, refused=True)
    ask("read", "../outside", refused=True)
    print("PASS  edits, permission changes, untracked search, two worktrees, disable, deletion and links")


with tempfile.TemporaryDirectory() as tmp:
    check(Path(tmp).resolve())
