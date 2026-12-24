"""A thread woken from the list shows its words at once, so it can be written in before its agent is ready.
What is written then reaches the agent once and whole. claude's, codex's and agy's stand-ins (switch_terminal's):
python3 tests/wake_words.py <mallee> [agent …]"""
import json
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from switch_terminal import SWITCHED, changed
from tui_terminal import Terminal, end_servers, prepare

# the one taken up is 4 s before it has its box, and says when it has
SLOW = changed(SWITCHED, ('tty.setraw(0)\n', 'if old and (home / "slow").exists(): time.sleep(4); (home / "up").touch()\ntty.setraw(0)\n'))
FIRST = "quick count the shelf"
# longer than a row of either box, and not all ASCII
LONG = "quick then " + " ".join(f"{n}: pears, «plums» and blåbær ✓" for n in range(1, 8))
SECOND = "quick and the figs"
OTHER = "quick mend the gate"


def told(home: Path) -> list[str]:
    """Every line any of its panes was sent, oldest pane first."""
    return [line for file in sorted(home.glob("chat-*.input"), key=lambda f: f.stat().st_mtime) for line in file.read_text().splitlines()]


def box(t: Terminal) -> str:
    """mallee's message box, its rows joined."""
    rows = [r.split("│", 1)[-1] for r in t.tmux("capture-pane", "-pt", t.target).splitlines()]
    at = max(i for i, r in enumerate(rows) if "❯" in r)
    return "\n".join(rows[at:])


def until(true, says, wait: float = 20) -> None:
    end = time.monotonic() + wait
    while not true():
        assert time.monotonic() < end, says()
        time.sleep(.1)


def play(root: Path, agent: str, case: str) -> None:
    home, repo, config, program = prepare(root, agent)
    program.write_text(SLOW)
    program.chmod(0o755)
    # "across": the thread woken is another agent's than the one on screen
    other = ("codex" if agent == "claude" else "claude") if case.startswith("across") else agent
    if other != agent:
        (home / "bin" / other).write_text(SLOW)
        (home / "bin" / other).chmod(0o755)
    subprocess.run(["git", "init", "-q", "-b", "main", str(repo)], check=True)
    (config / "projects").write_text(str(repo) + "\n")
    t = Terminal(home, "first", cwd=repo, args=(agent,))
    t.expect(f"What should {agent} work on?")
    time.sleep(1)

    def says(words: str) -> None:
        t.keys("-l", words)
        t.expect(words)
        t.keys("Enter")
        t.expect("Done with it.")
        time.sleep(2)

    def new_page() -> None:
        t.click("    New thread")
        t.expect(f"What should {agent} work on?")

    def beside() -> str: return "\n".join(r.split("│", 1)[-1] for r in t.tmux("capture-pane", "-pt", t.target).splitlines()[4:])

    def resumed() -> int: return len([row for row in (home / "begun").read_text().splitlines() if f'"{first}"' in row])

    says(FIRST)
    first = json.loads((home / "begun").read_text().splitlines()[0])[2]
    if case != "start":   # another one after it: mallee wakes the last on its own as it opens, and FIRST is to rest till clicked
        if other == agent:
            new_page()
        else:
            end_servers(root)
            t = Terminal(home, "other", cwd=repo, args=(other,))
            t.expect(f"What should {other} work on?")
            time.sleep(1)
        says(OTHER)
    end_servers(root)   # their agents with them: the threads rest

    before = [FIRST] if case == "start" else [FIRST, OTHER]
    if case == "start": (home / "slow").touch()
    t = Terminal(home, "again", cwd=repo, args=(other,))
    if case != "start":
        until(lambda: "Done with it." in beside() and OTHER in beside() and "waking" not in t.expect(""), lambda: f"the last one never came up:\n{t.expect('')}")
        time.sleep(3)
        assert resumed() == 1, "the thread to be woken was woken already"
        (home / "slow").touch()
        if case == "across-fails": (home / "fails").touch()
        if case == "home": new_page()
        t.click(FIRST[:14])
    # its words, the agent still starting
    until(lambda: "Done with it." in beside() and FIRST in beside() and OTHER not in beside(), lambda: f"its words never came:\n{t.expect('')}", 3)
    assert not (home / "up").exists(), "the agent was up before the words showed"

    def named() -> None:
        """The agent named beside the box is the thread's."""
        foot = [r for r in t.tmux("capture-pane", "-pt", t.target).splitlines() if r.strip()][-1]
        assert f" {agent}  ⌄" in foot, f"not named {agent}: {foot.strip()}"
    if case != "across-fails": named()
    if case == "picks":   # a pick typed while it starts would be overwritten: refused, in words
        for command in ("/model shop-one", "/agent pi", "/effort high"):
            t.keys("-l", command)
            t.expect(command)
            t.keys("Enter")
            t.expect("pick once it is up")
            named()
            t.keys("C-u")
        assert not (home / "up").exists(), "too slow to pick before the agent was up"
        until(lambda: (home / "up").exists() and "waking" not in t.expect(""), lambda: f"never up:\n{t.expect('')}")
        time.sleep(1)
        named()
        assert told(home) == before, told(home)
        return
    if case == "across-fails":   # its agent ends as it starts: the thread stays its own agent's, and takes it up again
        t.expect("that model is not to be had")
        time.sleep(1)
        (home / "fails").unlink()
        before_n = len((home / "begun").read_text().splitlines())
        t.keys("-l", SECOND)
        t.expect(SECOND)
        t.keys("Enter")
        # (the line that says why it failed stood where the name is until now)
        until(lambda: "waking" in t.expect(""), lambda: f"not taken up again:\n{t.expect('')}", 3)
        named()
        until(lambda: told(home) == [*before, SECOND], lambda: f"told {told(home)!r}\n{t.expect('')}")
        new = [json.loads(row) for row in (home / "begun").read_text().splitlines()[before_n:]]
        assert [(row[0], row[2]) for row in new] == [(agent, first)], f"taken up by {new}, not {agent}'s {first}"
        return

    def writes(words: str) -> None:
        t.keys("-l", words)
        until(lambda: words[-18:] in box(t), lambda: f"{words!r} never stood in the box:\n{t.expect('')}")

    def arrives(*want: str) -> None:
        until(lambda: told(home) == [*before, *want], lambda: f"told {told(home)!r}, not {[*before, *want]!r}\n{t.expect('')}")

    writes(LONG)
    if case != "typed":
        t.keys("Enter")
        time.sleep(.5)
    if case == "two":   # one is held for the start; the next stays in the box till that one has gone
        writes(SECOND)
        t.keys("Enter")
    assert not (home / "up").exists(), "too slow to write before the agent was up"
    assert told(home) == before, told(home)
    until((home / "up").exists, lambda: "the agent never came up")
    if case == "typed":
        time.sleep(3)
        assert told(home) == before, f"sent without Enter: {told(home)}"
        assert LONG[-18:] in box(t), f"the words left the box:\n{t.expect('')}"
        t.keys("Enter")
    arrives(LONG)
    want = [*before, LONG]
    if case == "two":
        time.sleep(4)
        assert told(home) == want, f"the second went by itself: {told(home)!r}"
        assert SECOND in box(t), f"the second left the box:\n{t.expect('')}"
        t.keys("Enter")
        arrives(LONG, SECOND)
        want.append(SECOND)
    time.sleep(5)
    assert told(home) == want, f"told again, or more: {told(home)!r}"


def main() -> None:
    agents = sys.argv[2:] or ["claude", "codex", "agy"]
    failed = []
    for agent in agents:
        for case in ("sent", "typed", "two", "home", "start", "across", "across-fails", "picks"):
            with tempfile.TemporaryDirectory(prefix="ww-", dir="/tmp", ignore_cleanup_errors=True) as tmp:
                try:
                    play(Path(tmp), agent, case)
                    print(f"ok {agent} {case}", flush=True)
                except (AssertionError, subprocess.SubprocessError) as error:
                    failed.append(f"{agent} {case}")
                    print(f"RED {agent} {case}: {error}", flush=True)
                finally:
                    end_servers(Path(tmp))
    assert not failed, f"red: {failed}"


if __name__ == "__main__": main()
