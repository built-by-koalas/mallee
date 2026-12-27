"""Run with python3 tests/manager.py /absolute/path/to/mallee. Only disposable repositories."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def test(binary: Path, home: Path) -> None:
    repo = home / "shop"
    repo.mkdir()
    env = dict(os.environ, HOME=str(home), TMUX_TMPDIR=str(home),
               XDG_CONFIG_HOME=str(home / "config"), XDG_DATA_HOME=str(home / "data"),
               XDG_CACHE_HOME=str(home / "cache"), MALLEE_MUX_TMUX_SOCKET=str(home / "mux"),
               GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
    for key in ("TMUX", "TMUX_PANE", "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"):
        env.pop(key, None)

    def run(*args: str, data: str = "", cwd: Path = repo) -> str:
        result = subprocess.run(args, cwd=cwd, env=env, text=True, input=data,
                                capture_output=True, timeout=45)
        assert result.returncode == 0, (args, result.stderr)
        return result.stdout.strip()

    def cli(name: str, **args: str) -> str:
        return run(str(binary), "manage", name, "-", data=json.dumps(args))

    def mcp(name: str, fail: bool = False, **args: str) -> str:
        req = dict(id=1, method="tools/call", params=dict(name=name, arguments=args))
        reply = json.loads(run(str(binary), "mcp", "--manage", data=json.dumps(req) + "\n"))["result"]
        assert reply["isError"] == fail, (name, reply)
        return reply["content"][0]["text"]

    run("git", "init", "-q", "-b", "main")
    run("git", "config", "user.name", "QA")
    run("git", "config", "user.email", "qa@example.invalid")
    (repo / "value").write_text("base\n")
    run("git", "add", "value")
    run("git", "commit", "-qm", "base")
    assert len(json.loads(cli("worktree_list"))) == 1
    tree = Path(mcp("worktree_new", branch="feature", **{"from": "main"}))
    assert tree.is_dir()
    cli("worktree_rename", tree=str(tree), label="First task")
    assert json.loads(mcp("git_status", in_tree=str(tree)))["branch"] == "feature"
    mcp("git_status", fail=True, in_tree="missing")
    (tree / "value").write_text("updated\n")
    assert "+updated" in cli("git_diff", in_tree=str(tree))
    run("git", "commit", "-qam", "feature", cwd=tree)
    assert "+updated" in mcp("git_diff", branch="feature")
    cli("git_check", branch="feature")
    stamp = json.loads(mcp("git_merge_preview", branch="feature"))["stamp"]
    mcp("git_merge", fail=True, branch="feature", stamp="stale", user_decision="test")
    assert (repo / "value").read_text() == "base\n"
    cli("git_merge", branch="feature", stamp=stamp, user_decision="Approve fixture only")
    assert (repo / "value").read_text() == "updated\n"
    preview = json.loads(cli("worktree_preview", tree=str(tree)))
    (tree / "draft").write_text("keep")
    mcp("worktree_remove", fail=True, tree=str(tree), stamp=preview["stamp"])
    assert (tree / "draft").read_text() == "keep"
    (tree / "draft").unlink()
    preview = json.loads(mcp("worktree_preview", tree=str(tree)))
    cli("worktree_remove", tree=str(tree), stamp=preview["stamp"])
    assert not tree.exists()
    assert run("git", "rev-parse", "feature") == run("git", "rev-parse", "HEAD")
    mcp("stack_new", branch="layer")
    assert "layer" in cli("stack_show", in_tree="layer")
    cli("stack_forget", branch="layer")
    run(str(binary), "stack", "new", "parent")
    run("git", "commit", "--allow-empty", "-qm", "start parent")
    run(str(binary), "stack", "new", "child")
    (repo / "child").write_text("child change\n")
    run("git", "add", "child")
    run("git", "commit", "-qm", "child change")
    mcp("stack_go", branch="parent")
    (repo / "parent").write_text("parent change\n")
    run("git", "add", "parent")
    run("git", "commit", "-qm", "advance parent")
    assert "restacked child" in cli("stack_restack")
    cli("stack_go", branch="child")
    assert (repo / "parent").read_text() == "parent change\n"
    run("git", "switch", "-q", "main")
    run("git", "switch", "-qc", "diverged")
    (repo / "value").write_text("other\n")
    run("git", "commit", "-qam", "other change")
    run("git", "switch", "-q", "main")
    (repo / "value").write_text("local\n")
    run("git", "commit", "-qam", "local change")
    assert "conflict" in mcp("git_merge_preview", fail=True, branch="diverged").lower()
    assert (repo / "value").read_text() == "local\n"
    assert not run("git", "status", "--porcelain")
    assert json.loads(cli("task_add", task="build"))["number"] == 1
    mcp("task_add", task="check", after="1")
    mcp("task_done", fail=True, number="2", result="early")
    mcp("task_done", number="1", result="built")
    cli("task_done", number="2", result="passed")
    status = json.loads(mcp("manager_status"))
    assert all("error" not in data for data in status.values()), status
    assert status["task_list"][1]["came_to"] == "passed"
    assert not json.loads(cli("task_reopen", number="2"))["done"]
    assert not json.loads(cli("task_list", in_tree="layer"))
    print("Passed worktree, merge, stack, dependency and restart checks")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        test(Path(sys.argv[1]).resolve(), Path(folder).resolve())
