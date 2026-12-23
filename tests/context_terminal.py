"""python3 tests/context_terminal.py target/debug/mallee — isolated homes and SSH transport."""
import json
import subprocess
import tempfile
import time
from pathlib import Path
from tui_terminal import BIN, Terminal, end_servers, ends_cleanly, environment


def check(root):
    mac, box = root / "mac", root / "box"
    repo, remote = mac / "project", box / "project"
    for home in [mac, box]:
        (home / "config/mallee").mkdir(parents=True)
        (home / "config/mallee/hooks-off").touch()
        (home / "bin").mkdir()
        (home / "bin/mallee").symlink_to(BIN)
        (home / "bin/opencode").symlink_to("/usr/bin/false")
        (home / ".local").mkdir()
        (home / ".local/bin").symlink_to(home / "bin")
    repo.mkdir()
    def git(*args):
        subprocess.run(["git", *args], cwd=repo, env=environment(mac), check=True)
    git("init", "-q")
    (repo / "tracked").write_text("base")
    git("add", "tracked")
    git("-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "base", "--allow-empty")
    git("clone", "-q", str(repo), str(remote))
    machines = mac / "config/mallee/runtimes.json"
    machines.parent.mkdir(exist_ok=True)
    machines.write_text('[{"name":"lab","ssh":"lab.invalid"}]')
    ssh = mac / "bin/ssh"
    ssh.write_text("""#!/bin/sh
set -eu
unset GIT_DIR GIT_WORK_TREE
test ! -e "$HOME/offline" || exit 255
while test "$1" != lab.invalid; do shift; done
shift
if test "$1" = --; then shift; fi
export HOME="$(dirname "$HOME")/box"
export MALLEE_START=here XDG_CONFIG_HOME="$HOME/config" XDG_DATA_HOME="$HOME/data" MALLEE_MUX_TMUX_SOCKET="$HOME/private.sock" PATH="$HOME/bin:$PATH"
exec sh -c "$*"
""")
    ssh.chmod(0o700)
    agent = box / "bin/codex"
    ident = "12345678-abcd"
    agent.write_text(f"""#!/bin/sh
set -eu
echo started >> "$HOME/starts"
tmux set-option -p @mallee_session {ident}
echo '? for shortcuts'
exec sleep 60
""")
    agent.chmod(0o700)
    folder = box / ".codex/sessions/2026/01/01"
    folder.mkdir(parents=True)
    rows = [dict(type="session_meta", payload=dict(cwd=str(remote), id=ident))]
    for role, text in [("user", "launch notes"), ("assistant", "use the blue checkout")]:
        rows.append(dict(type="response_item", payload=dict(type="message", role=role, content=[dict(text=text)])))
    (folder / f"rollout-2026-01-01T00-00-00-{ident}.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))

    def run(*args, at=repo, ok=True):
        result = subprocess.run([BIN, *args], cwd=at, env=environment(at.parent), capture_output=True, text=True, timeout=20)
        assert (result.returncode == 0) == ok, (args, result)
        return result.stdout if ok else result.stderr
    history = Terminal(box, cwd=remote)
    history.expect("launch notes")
    history.keys("C-z", "l")
    history.expect("conversations in")
    history.click("Archive")
    history.expect("Archived 1")
    assert "launch notes" in run("threads", "search", "blue", at=remote)
    assert "archived" in run("context", "search", "blue", at=remote)
    history.tmux("kill-session", "-t", history.target)
    history = Terminal(box, cwd=remote)
    assert "launch notes" not in history.expect("Archived 1")
    history.click("Archived 1")
    history.expect("launch notes")
    history.click("Restore")
    history.expect("nothing archived")
    assert "archived" not in run("context", "search", "blue", at=remote)
    history.tmux("kill-session", "-t", history.target)
    print("PASS  archive survives restart, thread and context search, restore")
    run("memory", "add", "box decision", at=remote)
    run("memory", "add", "--global", "shared rule", at=remote)
    run("memory", "add", "--global", "shared rule")
    assert not run("context", "list")
    run("context", "connect")
    result = run("context", "list", "blue")
    assert "@lab" in run("context", "search", "blue")
    assert "@lab" in result and "launch notes" in result, result
    key = result.split()[0]
    assert "blue checkout" in run("context", "show", "lab", key)
    text = run("memory", "context")
    assert "box decision" in text and text.count("shared rule") == 1
    assert "box decision" not in run("context", "export")
    assert "box decision" not in run("memory", "--json")
    print("PASS  SSH, searchable excerpts, local-only export and deduplicated agent memory")
    (mac / "offline").touch()
    run("context", "refresh", ok=False)
    assert "cached" in run("context", "list")
    assert "box decision" in run("memory", "context")
    t = Terminal(mac, cwd=repo)
    t.expect("⌃Z P projects")
    t.keys("C-k", "continue here @lab")
    t.expect("launch notes")
    t.keys("Enter")
    t.expect("use the blue checkout")
    t.keys("C-u")
    t.tmux("kill-session", "-t", t.target)
    print("PASS  offline lookup and unsent local draft")
    (mac / "offline").unlink()
    run("memory", "rm", "1", at=remote)
    t = Terminal(mac, cwd=repo)
    t.expect("⌃Z P projects")
    for _ in range(40):
        if "box decision" not in run("memory", "context"):
            break
        time.sleep(.15)
    else:
        raise AssertionError("background refresh did not remove deleted memory")
    t.keys("C-k", "open @lab", "Enter")
    t.expect("use the blue checkout")
    assert int(t.tmux("display-message", "-pt", t.target, "#{session_windows}")) == 2
    t.tmux("kill-session", "-t", t.target)
    run("context", "refresh")
    assert "· live ·" in run("context", "list")
    t = Terminal(mac, cwd=repo)
    t.expect("⌃Z P projects")
    t.keys("C-k", "open @lab", "Enter")
    t.expect("use the blue checkout")
    assert (box / "starts").read_text().splitlines() == ["started"]
    t.tmux("kill-session", "-t", t.target)
    print("PASS  live reconnect without a second agent")
    (remote / "tracked").write_text("edited")
    (remote / "new").write_text("untracked")
    (repo / "dirty").write_text("mine")
    pull = ("context", "pull", "lab", key, "--with-files")
    error = run(*pull, ok=False)
    assert "Save or stash" in error, error
    assert (repo / "dirty").read_text() == "mine" and (repo / "tracked").read_text() == "base"
    (repo / "dirty").unlink()
    run(*pull)
    assert (repo / "tracked").read_text() == "edited" and (repo / "new").read_text() == "untracked"
    assert "blue checkout" in run("thread", "show", ident)
    print("PASS  explicit file and native transcript transfer, dirty checkout protected")
    machines.write_text('[{"name":"lab","ssh":"different.invalid"}]')
    assert not run("context", "list")
    machines.write_text('[{"name":"lab","ssh":"lab.invalid"}]')
    assert "@lab" in run("context", "list")
    run("context", "disconnect", "lab")
    assert not run("context", "list")
    run("context", "refresh", ok=False)
    assert not run("context", "list")
    print("PASS  removal, exact remote open, machine identity guard and disconnect")
    carried_again(mac, box, git)


def carried_again(mac, box, git):
    """A thread that went on on the other machine since is not carried over what was said there."""
    repo, remote = mac / "project", box / "project"
    commit = ("-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm")
    git("checkout", "-q", "--", "."); git("clean", "-qfd")
    git("-C", str(remote), "add", "-A"); git("-C", str(remote), *commit, "work there")
    git("pull", "-q", "--ff-only", str(remote))
    git(*commit, "work here", "--allow-empty")
    def turn(n, kind, text, cwd): return json.dumps(dict(type=kind, uuid=f"turn-{n}", sessionId="c1a0de", cwd=str(cwd), timestamp=f"2026-01-02T00:00:0{n}Z", message=dict(role=kind, content=text if kind == "user" else [dict(type="text", text=text)]))) + "\n"
    def kept(home, cwd): return home / ".claude/projects" / "".join(c if c.isalnum() else "-" for c in str(cwd)) / "c1a0de.jsonl"
    for home, cwd, own in [(mac, repo, "said here"), (box, remote, "said there")]:
        file = kept(home, cwd)
        file.parent.mkdir(parents=True)
        file.write_text(turn(1, "user", "paint the gate", cwd) + turn(2 if home == mac else 3, "assistant", own, cwd))
        claude = home / "bin/claude"
        claude.write_text("#!/bin/sh\nr=────────────────────\nprintf '%s\\n❯ \\n%s\\n  ? for shortcuts\\n' $r $r\nexec sleep 60\n")
        claude.chmod(0o700)
    there = lambda: (kept(box, remote).read_text(), subprocess.check_output(["git", "for-each-ref"], cwd=remote, text=True))
    before = there()
    t = Terminal(mac, cwd=repo, args=("claude", "--thread", "c1a0de"))
    t.expect("said here")
    t.keys("C-k", "continue on lab")
    t.expect("Continue on lab")
    t.click("Continue on lab")
    try: t.expect("went on over there")
    finally: assert there() == before, there()
    t.tmux("kill-session", "-t", t.target)
    print("PASS  a thread with turns of its own over there is refused before anything goes")


ends_cleanly()
with tempfile.TemporaryDirectory(dir="/tmp") as temp:
    base = Path(temp).resolve()
    try:
        check(base)
    finally:
        end_servers(base)
        time.sleep(.4)
