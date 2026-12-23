"""Code review end to end, offline: python3 tests/review.py target/debug/mallee"""
import json
import subprocess
import sys
import tempfile
from pathlib import Path

mallee = str(Path(sys.argv[1]).resolve())
with tempfile.TemporaryDirectory() as temp:
    repo = Path(temp) / "shop"
    repo.mkdir()
    env = dict(PATH="/usr/bin:/bin", HOME=temp, MALLEE_REVIEW_AUTHOR="reviewer", GIT_CONFIG_GLOBAL="/dev/null")

    def run(*args, agent=False, refused=False, stdin=None):
        who = dict(MALLEE_REVIEW_AGENT="1", MALLEE_REVIEW_AUTHOR="claude") if agent else {}
        result = subprocess.run(args, cwd=repo, env={**env, **who}, text=True, capture_output=True, timeout=20, input=stdin)
        assert bool(result.returncode) == refused, (args, result.stdout, result.stderr)
        return result.stderr if refused else result.stdout

    def review(*args, **kw):
        return run(mallee, "review", *args, **kw)

    def commit(message: str) -> None:
        run("git", "-c", "user.name=lab", "-c", "user.email=lab@example.org", "commit", "-qam", message)

    # Replay the command from the task, including the target the agent was handed.
    def assigned(task: str, verb: str) -> list[str]:
        words = next(s.split() for s in task.split("`") if s.startswith("mallee review ") and f" {verb} " in s)
        return words[2:words.index(verb) + 1]

    run("git", "init", "-q", "-b", "main")
    source = repo / "hello.py"
    source.write_text('print("hello")\n')
    run("git", "add", ".")
    commit("base")
    source.write_text('print("hello!")\nprint("bye")\n')

    assert "1 files" in review("open")
    written = lambda: json.loads(next((repo / ".git/mallee-review/reviews").glob("*.json")).read_text()).get("agent_at")
    assert written() is None, "only an agent's own writing says so"
    assert "M hello.py" in review("files"), review("files")
    filed = review("add", "-f", source.name, "-l", "1", "--type", "issue", "Keep", "original", "greeting", agent=True)
    assert written(), "a mallee beside it is told an agent wrote"
    tid = filed.split()[0]
    assert tid == "t1", filed
    assert "Keep original greeting" in review("brief")
    shown = review("show", tid)
    assert "claude (agent):" in shown and "Keep original greeting" in shown, shown
    # an agent files and addresses; resolving is the person's
    review("resolve", tid, agent=True, refused=True)
    fix = review("fix", tid)
    source.write_text('print("hello")\nprint("bye")\n')
    review(*assigned(fix, "address"), tid, "-m", "kept it", agent=True)
    assert f"{tid}  addressed" in review("threads")
    review("reply", tid, "-m", "thanks")
    review("resolve", tid)
    assert "findings:" not in review("brief")
    # a reading path: drafted, then written from JSON
    assert "hello.py" in review("path", "propose")
    stops = [dict(file="hello.py", line=1, why="the greeting changes", part="Greeting"), dict(file="hello.py", line=2, why="a new goodbye")]
    assert "2 stops" in review("path", "set", stdin=json.dumps(stops))
    path = review("path")
    assert "— Greeting" in path and "1. hello.py:1  the greeting changes" in path and "2. hello.py:2" in path, path
    review("path", "set", stdin=json.dumps([dict(file="hello.py", line=9, why="past the end")]), refused=True)
    state = json.loads(review("state", "--json"))
    assert len(state["files"]) == 1 and len(state["path"]) == 2, state
    review("read", "hello.py")
    assert "1 read" in review("brief")
    # a first pass: the words an agent is handed, naming this review, its diff, and that it only files
    slug = state["slug"]
    handed = review("pass")
    assert f"-t {slug}" in handed and " add -f FILE" in handed and "git diff " in handed and "Do not change any file" in handed, handed
    assert review("-t", slug, "pass") == handed
    assert "no verb" in review("nonsense", refused=True)
    print("PASS  open, file as an agent, refuse its resolve, address, reply, resolve, draft and write a path, read, state")

    # A second finding on the same commit is fine. A refresh to a new commit invalidates both tasks.
    run("git", "switch", "-qc", "topic")
    commit("add a farewell")
    review("open", "-r", "main..HEAD")
    task = review("pass")
    add = [*assigned(task, "add"), "-f", source.name, "-l", "2", "--type", "issue"]
    assert review(*add, "Spell out goodbye", agent=True).startswith("t1 ")
    address = [*assigned(review("fix", "t1"), "address"), "t1", "-m", "fixed"]
    review("open", "-r", "main..HEAD")
    assert review(*add, "Check punctuation", agent=True).startswith("t2 ")
    source.write_text('print("hello!")\nprint("bye")\n')
    commit("change only the greeting")
    review("open", "-r", "main..HEAD")
    before = review("state", "--json")
    for cmd in ([*add, "Old finding"], [*assigned(task, "summary"), "-m", "Old summary"], address):
        assert "review changed" in review(*cmd, agent=True, refused=True)
    assert review("state", "--json") == before
    assert "addressed" in review(*assigned(review("fix", "t1"), "address"), "t1", "-m", "fixed", agent=True)
    # The working-tree fix could edit the file, but its task expires when HEAD moves.
    review("open")
    assert "review changed" in review(*assigned(fix, "show"), tid, agent=True, refused=True)
    print("PASS  pass and fix stay on the assigned commit across a review refresh")
