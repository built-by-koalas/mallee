"""Run with python3 tests/projects_terminal.py target/debug/mallee."""
from pathlib import Path
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from run_all import run_all
from tui_terminal import BIN, READY, Terminal, end_servers, ends_cleanly, environment


CANVAS = os.environ.get("MALLEE_TEST_LAYOUT") == "canvas"


def head(name: str, branch: str) -> str:
    """The end of the tab line: the worktree by its name; a canvas has its mark, and its branch after where that says more."""
    if not CANVAS: return f"{name} ▾"
    return f"⑂ {name} ▾" if name == branch else f"⑂ {name} {branch} ▾"


def heading(screen: str) -> re.Match:
    """The "New thread" at the head of the page: of those after the line's start or a border, the one furthest right. The
    sidebar's row stands left of it, and the tab has its agent's mark before it."""
    return max((m for row in screen.splitlines() if (m := re.search(r"(?:^|.*│) *(New thread)", row))), key=lambda m: m.start(1))


def shortcuts(root: Path):
    home = root / "home"
    config = home / "config/mallee"
    config.mkdir(parents=True)
    (config / "keys.toml").write_text("prefix = 'ctrl-b'\nworkspace-prefix = 'f6'\n[terminal]\nctrl-y = 'ctrl-n'\n")
    t = Terminal(home, cwd=root)
    t.expect(READY)
    t.keys("draft stays", "C-b")
    t.expect("Tabs and panes · ⌃B")
    t.click("Hide sidebar")
    t.keys("C-b")
    t.expect("Show sidebar")
    t.keys("?")
    t.expect("Type to filter")
    t.keys("Escape")
    t.expect("draft stays")
    t.keys("F1")
    t.expect("Type to filter")
    t.keys("End")
    t.expect("Send findings")
    t.keys("Home", "split")
    t.expect("Tabs and panes · ⌃B then")
    t.keys("Escape")
    t.expect("draft stays")
    time.sleep(.15)
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "12")
    t.keys("C-b", "e")
    t.expect("Esc back")
    t.keys("F6")
    t.expect("Projects & tools · F6")
    t.keys("Escape")
    t.keys("C-b")
    assert "Split right" in t.expect("Tabs and panes · ⌃B")
    t.click("Hide sidebar")
    t.expect("draft stays")
    t.keys("F6", "?")
    t.expect("Type to filter")
    t.keys("canvas")
    assert "⌃Y" in t.expect("Switch Chat / Canvas")
    t.keys("F1")
    t.expect("draft stays")
    t.keys("C-u", "/help", "Enter")
    t.expect("Type to filter")
    print("PASS  shortcuts, scroll, remaps, filter and draft preservation")


def sidebar_actions(root: Path):
    home, repo = root / "home", root / "orchard"
    (home / "bin").mkdir(parents=True)
    repo.mkdir()
    subprocess.run(["git", "init", "-q", "-b", "main"], cwd=repo, env=environment(home), check=True)
    # The page commands run normally, but no browser leaves the test home.
    for name in ("open", "xdg-open"):
        stub = home / "bin" / name
        stub.write_text('#!/bin/sh\necho "$1" > "$HOME/page"\n')
        stub.chmod(0o700)
    t = Terminal(home, cwd=repo)
    screen = t.expect("PROJECTS")
    assert screen.index("Search") < screen.index("Inbox") < screen.index("koala") < screen.index("PROJECTS")
    t.keys("C-q", "e", "g", "Enter", "split right")
    t.expect("Split right")
    t.keys("Escape")
    t.expect(READY, absent="Split right")
    # ⌃K searches from the focused sidebar too: it never moves the sidebar's cursor.
    t.keys("C-q", "e", "C-k", "split right")
    t.expect("Split right")
    t.keys("Escape")
    t.expect(READY, absent="Split right")
    t.keys("C-q", "e", "g", "j", "Enter")
    t.expect("Nothing waits on you")
    t.keys("Escape")
    t.expect("PROJECTS", absent="Nothing waits on you")
    t.keys("C-q", "e", "G", "Enter")
    t.expect("No remote machines configured")
    t.keys("Escape")
    t.expect(READY)
    t.keys("C-q", "e", "G", "k", "k", "Enter")
    t.expect("No notes yet")
    t.keys("Escape")
    t.expect(READY, absent="No notes yet")
    t.keys("C-q", "e", "G", "k", "Enter")
    t.expect("Mallee Design")
    for _ in range(60):
        if (home / "page").exists() and (home / "page").read_text().endswith("\n"): break
        time.sleep(.05)
    # The address has a key, and everybody sees a program's arguments: it is in a file only this person can read.
    given = Path((home / "page").read_text().strip())
    assert [p.stat().st_mode & 0o777 for p in (given, given.parent)] == [0o600, 0o700], given
    assert re.search(r'url=http://127\.0\.0\.1:\d+/design\?k=\w+["&]', given.read_text()), given.read_text()
    t.keys("C-c")
    t.expect("PROJECTS")
    t.keys("C-q", "e", "Tab", "one", "C-q", "e", "C-l", "two")
    t.expect("onetwo")
    t.keys("C-u")
    t.click("    New thread  ")
    for _ in range(100):
        if len(t.tmux("list-windows", "-t", t.target).splitlines()) == 2: break
        time.sleep(.05)
    else: raise AssertionError("New thread did not open a new window")
    t.expect("PROJECTS")
    t.keys("C-q", "e", "g", "j", "j", "Enter")
    t.expect("What should koala work on?")
    print("PASS  sidebar places, palette, pages, focus return, new thread and koala")


def palette(root: Path):
    home = root / "home"
    config = home / "config/mallee"
    config.mkdir(parents=True)
    (config / "keys.toml").write_text("prefix = 'ctrl-b'\n")
    repo = root / "olive"
    repo.mkdir()
    def run(*args):
        subprocess.run(args, cwd=repo, env=environment(home), check=True, capture_output=True)
    run("git", "init", "-q", "-b", "main")
    run("git", "-c", "user.name=Demo", "-c", "user.email=test@example.org", "commit", "--allow-empty", "-qm", "base")
    run(BIN, "worktree", "new", "team/cart")
    run(BIN, "worktree", "rename", "team-cart", "Checkout UI")
    t = Terminal(home, cwd=repo)
    t.keys("C-b", "e", "w")
    t.expect("Checkout UI")
    t.keys("Escape")
    t.expect("PROJECTS", absent="Show one worktree")
    t.keys("Tab")
    t.keys("unsent words", "C-b", ":", "toggle sidebar")
    assert "⌃B b" in t.expect("Toggle sidebar")
    t.keys("Escape")
    t.expect("unsent words")
    t.keys("C-z", ":")
    t.keys("split right", "Enter")
    t.expect("a pane at the right")
    t.keys("Escape")
    t.expect("unsent words")
    t.keys("C-b", ":", "split down")
    t.click("Split down")
    t.expect("a pane under")
    t.tmux("resize-window", "-t", t.target, "-x", "38", "-y", "15")
    time.sleep(.25)
    t.keys("Left")
    t.expect("the changes")
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    time.sleep(.25)
    t.keys("Escape")
    t.expect("unsent words")
    t.keys("C-b", ":", "open folder", "Enter")
    t.expect("Enter open")
    t.keys("Escape")
    t.expect("f forget")
    t.keys("q")
    t.expect("unsent words")
    t.keys("C-b", "w")
    t.expect("Worktrees   /")
    t.keys("q")
    t.expect("unsent words")
    t.keys("C-b", ":", "checkout ui")
    t.expect("Worktree · Checkout UI")
    t.keys("C-k")
    t.expect("unsent words")
    t.keys("C-u", "C-k", "team/cart")
    t.click("Worktree · Checkout UI")
    screen = t.expect(head("Checkout UI", "team/cart"))
    assert "unsent words" not in screen, screen
    print("PASS  commands, split directions, worktrees by label or branch, remapped prefix and drafts")


def canvas(root: Path):
    from tui_terminal import prepare
    home, repo, config, agent = prepare(root)
    (config / "tui.toml").write_text('mode = "canvas"\nwidth = 48\ntoolbar = "hidden"\n')
    (config / "keys.toml").write_text("[terminal]\nf4='enter'\nenter='none'\n")
    agent.write_text('#!/bin/sh\necho "? for shortcuts"\nwhile IFS= read -r line; do echo "$line" >> received; done\n')
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo, args=("claude", "--new"))
    for cols, rows in [(112, 32), (46, 16)]:
        t.tmux("resize-window", "-t", t.target, "-x", str(cols), "-y", str(rows))
        start = t.expect("work on?")   # only a thread not begun yet asks that
        x = heading(start).start(1)
        t.keys("first line", "C-j", "second line")
        screen = t.expect("second line").splitlines()
        y = next(i for i, row in enumerate(screen) if "second line" in row)
        assert y < rows // 2 + 1 and "─" not in screen[y - 2] + screen[y + 1], screen
        assert "Send F4" in screen[y] and sum("Send" in line for line in screen) == 1, screen
        ansi = t.tmux("capture-pane", "-pe", "-t", t.target).splitlines()
        assert "48;2;42;42;44" not in ansi[y], ansi[y]
        assert screen[y - 1].index("❯") == x and screen[y].index("second line") == x + 3, screen
        assert screen[y].index("Send F4") + len("Send F4 ") == x + min(48, cols) - 4, screen
        t.keys("C-n")
        chat = t.expect("Chat ·").splitlines()
        assert "second line" in chat[rows - 4] and "Send F4" in chat[rows - 4], chat
        ansi = t.tmux("capture-pane", "-pe", "-t", t.target).splitlines()
        assert "48;2;42;42;44" in ansi[rows - 4], ansi
        t.keys("C-n")
        assert "second line" in t.expect("Canvas ·").splitlines()[y]
        t.click("first line")
        t.keys("!")
        t.expect("firs!t line")
        t.keys("C-u")
        t.expect("work on?", absent="second line")
    # A first draft is part of the page even before an agent has replied.
    t.paste("\n".join(f"first note {i}" for i in range(30)))
    t.expect("first note 29")
    t.keys("PageUp")
    t.expect("first note 19", absent="first note 29")
    t.click("first note 16")
    t.keys("Home", "!")
    t.expect("!first note 16")
    t.keys("PageDown", "PageDown")
    t.expect("first note 29", absent="lines below")
    t.keys("Right", "X")
    t.expect("!fXirst note 16")
    t.keys("C-u")
    t.expect("work on?", absent="first note 29")
    # A wrapped row and the button have separate click targets, even in the narrow view.
    t.paste("x" * 31 + "tail")
    line = next(line for line in t.expect("tail").splitlines() if "tail" in line)
    assert "Send F4" in line and not (repo / "received").exists(), line
    t.click("tail")
    t.keys("!")
    t.expect("t!ail")
    t.click("Send F4")
    for _ in range(100):
        if (repo / "received").exists() and (repo / "received").stat().st_size:
            break
        time.sleep(.08)
    assert (repo / "received").read_text().splitlines() == ["x" * 31 + "t!ail"]
    print("PASS  inline Canvas and pinned Chat share a multiline draft, remapped Send, wrapped editing and single delivery")


def menus(root: Path):
    home = root / "home"
    config = home / "config/mallee"
    config.mkdir(parents=True)
    (config / "tui.toml").write_text('mode = "canvas"\ntoolbar = "hidden"\n')
    (config / "keys.toml").write_text("workspace-prefix='f6'\n[workspace]\nlayout='i'\n[layout]\nfind='f4'\nsave='s'\n")
    cache = home / ".cache/mallee/driver"
    cache.mkdir(parents=True)
    for i in range(12):
        (root / f"report-{i:02}-checkout-state.md").touch()
    ids = ["acme/arc-" + effort for effort in ("minimal", "low", "medium", "high", "xhigh", "max")]
    ids += [f"lab/model-{i}" for i in range(20)]
    (cache / "models-opencode.json").write_text(json.dumps([dict(id=i) for i in ids]))
    (home / "bin").mkdir()
    for agent in ("claude", "opencode"):
        stub = home / "bin" / agent
        stub.write_text("#!/bin/sh\nexit 1\n")
        stub.chmod(0o700)
    t = Terminal(home, cwd=root, args=("claude", "--new"))
    t.expect("opencode")
    t.keys("Tab")
    t.expect("Find a model")
    t.click("opencode")
    t.expect("acme/arc")
    t.click("acme/arc")
    t.click(" high ")
    t.keys("Enter")
    t.expect("work on?")
    t.keys("Tab")
    assert "Effort" in t.expect("acme/arc") and " high " in t.expect("Effort")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "16")
    screen = t.expect("Effort")
    assert "choice" in screen and "…" not in screen.splitlines()[-1], screen
    # one row down is Effort, and back up Model: its last one is brought into view
    t.keys("Down", "Right", "Up", *(["Right"] * 21))
    t.expect("lab/model-19")
    t.paste("acme/arc-h\nignored")
    t.expect("acme/arc-high", absent="ignored")
    t.keys("Home", "X")
    t.expect("Nothing matches")
    t.keys("BSpace")
    t.click("acme/arc-high")
    t.expect("work on")   # (46 columns cut the question mark)
    t.keys("/lay")
    assert "F6 I" in t.expect("/layout")
    t.click("/layout")
    t.expect("F4 Search all settings")
    t.keys("F4", "canvas compact")
    t.expect("Canvas · Compact spacing")
    t.keys("Enter", "Right")
    t.expect("Layout · preview")
    t.click("Search all settings")
    t.paste("no such setting")
    t.expect("No matching settings")
    t.keys("Escape")
    t.expect("Search all settings")
    t.click("Cancel")
    t.expect("work on")   # (46 columns cut the question mark)
    t.keys("C-k", "settings")
    assert "F6 i" in t.expect("Settings · Layout and appearance")
    t.keys("Enter")
    t.expect("F4 Search all settings")
    t.keys("Escape")
    t.expect("work on")   # (46 columns cut the question mark)
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    t.keys("draft remains")
    t.expect("⌃Q : find", absent="⌃K find")
    t.keys("C-q", ":", "layout")
    t.click("Layout and appearance")
    t.click("Search all settings")
    t.keys("sidebar side")
    t.click("Window · Sidebar side")
    t.expect("Sidebar side", absent="Find ›")
    t.keys("Escape")
    t.expect("draft remains")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "10")
    t.keys("C-u", "@report", *(["Down"] * 11))
    t.click("report-11-checkout-state.md")
    # (46 columns, less "Enter Send": the name wraps before its ".md")
    assert ".md" in t.expect("@report-11-checkout-state")
    print("PASS  model efforts, scrolling, search, remapped commands, layout search, cancel and drafts")


def check_modes(t, first, last):
    for draft in ("Message claude", "Unsent draft"):
        if draft == "Unsent draft":
            t.keys("First line", "C-j", draft)
        t.expect(draft)
        t.keys("BTab")
        screen = t.expect("its modes")
        rows = [row.split("│")[-1] for row in screen.splitlines()]
        def at(text):
            return next(i for i, row in enumerate(rows) if text in row)
        title = at("its modes")
        assert 0 <= at(first) < at(last) < at(draft) < title - 1, screen
        assert "Enter Send" not in screen and "────" in rows[title - 1] and "────" in rows[title + 5], screen
        if draft == "Unsent draft":
            assert at("First line") + 1 == at(draft)
            assert rows[at("First line")].index("❯") == rows[at("❯  You")].index("❯")
        colors = t.tmux("capture-pane", "-peN", "-t", t.target).splitlines()
        assert all("48;2;42;42;44" not in row.split("│")[-1] for row in colors[at(draft):title + 6]), screen
        t.click(draft)
        t.expect(draft, absent="its modes")
    t.keys("C-u")
    t.expect("Message claude", absent="First line")


def stats(root: Path):
    import re
    repo = root / "sample"
    repo.mkdir()
    home = root / "home"
    (home / "bin").mkdir(parents=True)
    agent = home / "bin/claude"
    agent.write_text("#!/bin/sh\necho '? for shortcuts'\necho '⏵⏵ auto mode on (shift+tab to cycle)'\nexec sleep 90\n")
    agent.chmod(0o700)
    (home / "config/mallee").mkdir(parents=True)
    (home / "config/mallee/tui.toml").write_text("mode = 'canvas'\nwidth = 68\n")
    history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(repo))
    history.mkdir(parents=True)
    with (history / "test-thread.jsonl").open('w') as out:
        for i in range(24):
            print(json.dumps(dict(type="user", cwd=str(repo), timestamp=f"2026-01-01T10:{i:02}:00Z", message=dict(content=f"sample request {i}"))), file=out)
            msg = dict(content=[dict(type="text", text=f"sample reply {i}")], id=f"m{i}", model="claude-opus-4-6", usage=dict(input_tokens=6143, output_tokens=89))
            print(json.dumps(dict(type="assistant", cwd=str(repo), timestamp=f"2026-01-01T10:{i:02}:12Z", message=msg)), file=out)
    t = Terminal(home, cwd=repo)
    t.click("sample request 0")
    rows = t.expect("sample reply 23").splitlines()
    assert any(row.rstrip().endswith("❯  You") for row in rows)
    assert any(re.search(r"✳  claude  (this computer · )?\d", row) for row in rows)
    t.expect(READY)
    # the status line says how full memory is, never a reply's token count (each reply's own footer may)
    assert not any("3% memory" in row and "tokens" in row for row in t.expect("3% memory").splitlines())
    check_modes(t, "sample request 23", "sample reply 23")
    t.keys("Keep both", "C-j", "draft lines", "BTab")
    t.expect("its modes")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "16")
    small = t.expect("› auto", absent="its modes")
    assert 0 <= small.find("sample request 23") < small.find("sample reply 23") < small.find("Keep both") < small.find("draft lines") < small.find("› auto"), small
    t.keys("Down")
    t.expect("› manual")
    t.keys("C-n")
    opened = t.expect("Enter Send")
    assert 0 <= opened.find("sample reply 23") < opened.find("› manual") < opened.find("Keep both"), opened
    t.keys("C-n")
    t.expect("› manual", absent="Enter Send")
    t.keys("Up", "Enter")
    assert "draft lines" in t.expect("claude in auto", absent="› auto")
    t.keys("C-n")
    chat = t.expect("Chat ·", absent="❯  You").splitlines()
    def column(text):
        return next(row.index(text) for row in chat if text in row)
    assert column("sample request 23") > column("sample reply 23") and "Enter Send" in chat[-4], chat
    t.keys("BTab")
    screen = t.expect("› auto")
    assert 0 <= screen.find("sample reply 23") < screen.find("› auto") < screen.find("Keep both") < screen.find("draft lines"), screen
    t.click("Enter Send")  # dismissed without sending
    t.expect("draft lines", absent="› auto")
    def bottom(screen):
        return re.findall(r"sample (?:request|reply) \d+", screen)[-1]
    t.keys("PageUp")
    reading = t.expect("lines below", absent="sample reply 23")
    assert "draft lines" in reading
    t.keys("C-n")
    page = t.expect("❯  You", absent="draft lines")
    assert bottom(page) == bottom(reading), reading + "\n=====\n" + page
    t.keys("C-n")
    assert bottom(t.expect("draft lines", absent="❯  You")) == bottom(reading)
    t.keys("PageDown")
    t.expect("sample reply 23", absent="lines below")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "12")
    t.keys("BTab")
    tiny = t.expect("› auto")
    assert 0 <= tiny.find("sample request 23") < tiny.find("sample reply 23") < tiny.find("› auto") < tiny.find("draft lines"), tiny
    t.keys("C-n")
    tiny = t.expect("› auto", absent="Enter Send")
    assert 0 <= tiny.find("sample request 23") < tiny.find("sample reply 23") < tiny.find("draft lines") < tiny.find("› auto"), tiny
    t.keys("Enter")
    t.expect("draft lines", absent="› auto")
    # Completion must leave the current command visible on either side of the list.
    t.keys("C-u", "/")
    page = t.expect("/native")
    assert 0 <= page.find("❯  /") < page.find("/native"), page
    t.keys("C-u", "C-n", "/")
    chat = t.expect("Enter Send")
    assert 0 <= chat.find("/native") < chat.find("❯  /"), chat
    t.keys("C-u", "C-n")
    t.expect("Message claude", absent="Enter Send")
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    t.expect("sample request 0")
    t.expect("❯  You")
    # An oversized draft scrolls around the cursor while the latest exchange stays visible.
    t.keys("C-u")
    t.paste("\n".join(f"draft row {i}" for i in range(60)))
    t.expect("draft row 59")
    t.keys("PageUp")
    assert "lines below" in t.expect("draft row 49", absent="draft row 59")
    t.keys("PageDown")
    t.expect("draft row 59", absent="lines below")
    t.keys("BTab")
    tall = t.expect("› auto")
    assert 0 <= tall.find("sample request 23") < tall.find("sample reply 23") < tall.find("draft row 59") < tall.find("› auto"), tall
    t.tmux("resize-window", "-t", t.target, "-x", "32", "-y", "9")
    page = t.expect("Enter choose")
    t.keys("C-n")
    chat = t.expect("Enter Send")
    for tiny in (page, chat):
        assert "Esc" in tiny and "sample request 23" in tiny and "sample reply 23" in tiny, tiny
        # (32 columns, less "Enter Send": the draft's last row wraps, so it is read across rows)
        assert "draft row 59" in "".join(row.strip() for row in tiny.splitlines()) and "› auto" in tiny, tiny
    t.keys("Down", "Down")
    t.expect("› accept edits")
    t.keys("C-n")
    t.expect("› accept edits", absent="Send")
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    t.expect("❯  You")
    t.keys("Escape")
    t.expect(READY, absent="› auto")
    t.keys("C-u", "my draft", "PageUp")
    screen = t.expect("lines below")
    before = bottom(screen)
    assert before != "sample reply 23" and "89 tokens" in screen, screen
    t.keys("BTab")
    assert bottom(t.expect("its modes")) == before
    t.keys("Escape")
    assert bottom(t.expect(READY, absent="its modes")) == before
    # turn stats are on by default: hidden and shown again, the transcript stays where it was read
    t.keys("C-z")
    t.click("Hide turn stats")
    time.sleep(.2)
    plain = t.expect("lines below", absent="89 tokens")
    assert bottom(plain) == before and "89 tokens" not in plain, (before, plain)
    t.keys("C-z")
    t.click("Show turn stats")
    detailed = t.expect("89 tokens")
    assert bottom(detailed) == before and "my draft" not in detailed, (before, detailed)
    t.keys("!")
    assert "my draft!" in t.expect("sample reply 23", absent="lines below")
    t.keys("PageUp")
    t.expect("lines below", absent="my draft!")
    t.click("lines below")
    t.expect("my draft!", absent="lines below")
    t.keys("C-u")
    # A user message awaiting a reply used to show through the lower rule.
    with (history / "test-thread.jsonl").open("a") as out:
        print(json.dumps(dict(type="user", cwd=str(repo), timestamp="2026-01-01T10:24:00Z", message=dict(content="Still waiting for a reply"))), file=out)
    t.expect("Still waiting for a reply")
    check_modes(t, "sample reply 23", "Still waiting for a reply")
    t.keys("my draft")
    t.expect("my draft")
    print("PASS  Canvas modes keep completed and pending turns above the picker, including after resize")
    print("PASS  Canvas, chat and turn stats keep a long transcript anchored and the draft intact")

    t.keys("C-z", "p")
    t.expect("Threads · sample")
    t.expect("sample request 0")
    t.keys("Tab")
    t.expect("a archive")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "16")
    t.expect("Enter trees", absent="a archive")
    t.keys("Escape")
    t.expect("my draft")
    print("PASS  narrowing Projects restores list focus and keeps the conversation draft")


def recovery(root: Path):
    home = root / "home"
    (home / "bin").mkdir(parents=True)
    repo = root / "checkout"
    repo.mkdir()
    agent = home / "bin/claude"
    agent.write_text("#!/bin/sh\necho '? for shortcuts'\nwhile read line; do echo \"$line\" >> received; done\n")
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/agent claude", "Enter", "lost receipt", "Enter")
    t.expect("Waiting for claude")
    t.expect("Delivery unconfirmed")
    t.keys("C-z", "d")
    screen = t.expect("Draft recovered")
    assert screen.count("lost receipt") == 1, screen
    assert (repo / "received").read_text().splitlines() == ["lost receipt"]
    t.keys("C-u", "fresh message", "Enter")
    for _ in range(90):
        if (repo / "received").read_text().splitlines()[-1] == "fresh message":
            break
        time.sleep(.05)
    assert (repo / "received").read_text().splitlines() == ["lost receipt", "fresh message"]
    # with words in the box already: they go by Enter, and the one before never again
    t.expect("Delivery unconfirmed")
    t.keys("third message")
    t.expect("sends what you typed")
    t.keys("Enter")
    for _ in range(90):
        if (repo / "received").read_text().splitlines()[-1] == "third message":
            break
        time.sleep(.05)
    time.sleep(1)
    assert (repo / "received").read_text().splitlines() == ["lost receipt", "fresh message", "third message"]
    print("PASS  unconfirmed delivery offers recovery without duplicating or resending the first message")


def spacing(root: Path):
    home = root / "home"
    (home / "bin").mkdir(parents=True)
    agent = home / "bin/claude"
    agent.write_text("#!/bin/sh\necho '? for shortcuts'\nwhile read line; do echo 'Running test'; done\n")
    agent.chmod(0o700)
    repo = root / "sample"
    repo.mkdir()
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/agent claude", "Enter", "test", "Enter")
    t.expect(READY)
    t.keys("draft words")
    for width, height in [(100, 22), (48, 12)]:
        t.tmux("resize-window", "-t", t.target, "-x", str(width), "-y", str(height))
        # (⌃N goes from the one it opened in to the other)
        for mode in (("canvas", "chat") if CANVAS else ("chat", "canvas")):
            time.sleep(.35)
            rows = t.expect("Esc stop").splitlines()
            draft = next(i for i, line in enumerate(rows) if "draft words" in line)
            status = next(i for i, line in enumerate(rows) if "Esc stop" in line)
            # Canvas flows from the top. Chat reserves its field above the status row.
            assert "Enter Send" in rows[draft], rows
            if mode == "chat":
                assert 2 <= status - draft <= 3, rows
            else:
                assert draft <= height // 2 + 2 and draft < status, rows
            # (the sidebar beside the thread keeps its own rows: only the thread's side is blank)
            assert all(not rows[i].split("│", 1)[-1].strip(" │─╰╯╭╮") for i in range(draft + 1, status)), rows
            t.keys("C-n")
    print("PASS  chat and canvas activity spacing")


def exercise(root: Path):
    home = root / "home"
    home.mkdir()
    (home / "config/mallee").mkdir(parents=True)
    (home / "config/mallee/tui.toml").write_text("projects = true\n")
    (home / "bin").mkdir()
    agent = home / "bin/claude"
    agent.write_text("#!/bin/sh\necho '? for shortcuts'\nexec sleep 60\n")
    agent.chmod(0o700)
    first, second = root / "orchard", root / "berry farm"
    def git(path, *args):
        subprocess.run(["git", "-C", str(path), *args], env=environment(home), check=True)
    for path in (first, second):
        path.mkdir()
        git(path, "init", "-q", "-b", "main")
        git(path, "-c", "user.email=test@example.org", "-c", "user.name=Test", "commit", "-qm", "base", "--allow-empty")
    t = Terminal(home, cwd=first)
    t.expect("⌃Z P projects")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "12")
    t.keys("private typing")
    t.expect("private typing")
    t.keys("C-z", "b")
    drawer = t.expect("PROJECTS")
    assert "Esc back" in drawer and not any(s in drawer for s in ("│", "╮", "╯", "private typing", "claude")), drawer
    t.keys("Escape")
    t.expect("private typing")
    t.keys("C-u")
    t.tmux("resize-window", "-t", t.target, "-x", "62", "-y", "18")
    (first / "verify.md").write_text("review this")
    t.keys("C-r")
    t.expect("working tree")
    t.keys("Enter")
    t.expect("verify.md")
    t.keys("Escape", "Escape")
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    t.expect("⌃Q B hide")
    t.click("⌃Z P projects")
    t.expect("No threads yet")
    # The first row under the empty right column must not activate the project on the left.
    click = b"\033[<0;88;4M\033[<0;88;4m"
    t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in click))
    t.keys("/")
    assert "Projects   ·" in t.expect("Enter accept")
    t.keys("Escape")
    t.expect("f forget")
    t.click("a add")
    t.expect("Open folder")
    t.tmux("resize-window", "-t", t.target, "-x", "38", "-y", "14")
    t.paste(str(second) + "x")
    t.expect("berry farmx")
    t.keys("Left", "Delete")
    t.expect("berry farm")
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    t.keys("Enter")
    t.expect("⌃Z P projects")
    t.keys("C-z", "e")
    t.expect("orchard")
    t.keys("G", "k", "k", "k", "n")  # Machines, Designs, Notes, orchard
    t.expect("New worktree  ·  orchard")
    t.keys("Escape")
    t.expect("w trees")
    t.keys("C-z")
    t.click("Switch worktree")
    t.expect("Worktrees   /   " + str(first))
    t.keys("C-c")
    t.expect("w trees")
    t.keys("Escape")
    t.expect("⌃Q B hide")
    t.keys("C-z", "w")
    t.expect("Worktrees   /   " + str(second))
    t.click("p prefix")
    t.expect("Branch prefix")
    t.keys("bad..", "Enter")
    t.expect("Invalid branch prefix")
    t.click("Clear")
    t.keys("team/")
    t.expect("team/fix/login")
    t.click("Enter save")
    t.expect("New branches use team/")
    t.click("d remove")
    t.expect("must stay")
    t.click("n new worktree")
    t.expect("New branch from main")
    t.keys("topic")
    t.expect("Branch team/topic")
    t.click("Enter create")
    t.expect("Created team/topic")
    tree = root / "berry farm.topic"
    assert tree.is_dir(), list(root.iterdir())
    (tree / "draft").write_text("keep me")
    t.keys("Up", "n", "topic", "Enter")
    t.expect("Already checked out")
    t.keys("Escape")
    t.expect("d remove")
    t.keys("Down")
    t.keys("d")
    t.expect("Removal blocked")
    assert (tree / "draft").read_text() == "keep me"
    (tree / "draft").unlink()
    t.keys("Enter")
    t.expect("⌃Z P projects")
    t.keys("/worktrees", "Enter")
    t.expect(str(tree))
    t.keys("d")
    t.expect("must stay")
    t.keys("Up", "Enter")
    t.expect("⌃Z P projects")
    t.keys("/worktrees", "Enter")
    t.expect("main checkout")
    t.keys("/", "topic", "Enter", "d")
    t.expect("type remove")
    (tree / "late").write_text("after preview")
    t.keys("remove", "Enter")
    t.expect("topic stays")
    assert (tree / "late").read_text() == "after preview"
    (tree / "late").unlink()
    t.keys("/", "topic", "Enter", "d")
    t.expect("type remove")
    t.keys("remove", "Enter")
    t.expect("its branch stays")
    assert not tree.exists()
    git(second, "show-ref", "--verify", "--quiet", "refs/heads/team/topic")
    t.keys("Escape")
    t.expect("orchard")
    t.keys("p")
    t.expect("team/fix/login")
    t.keys("C-u", "Enter")
    t.expect("Branch prefix cleared")
    assert not (first / ".git/mallee/config.toml").exists()
    print("PASS  set a project prefix, preview, create a checkout, clear from Projects")
    t.keys("/", "orch", "Enter", "Enter")
    t.expect("Worktrees   /   " + str(first))
    t.keys("Enter")
    t.expect("⌃Z P projects")
    t.keys("my unsent words", "C-z", "p")
    t.expect("f forget")
    t.keys("Down", "Enter")
    t.expect("Worktrees   /   " + str(second))
    t.keys("Enter")
    assert "my unsent words" not in t.expect("⌃Q B hide")
    t.keys("C-z", "d")
    t.expect("No saved draft")
    t.keys("C-z", "p")
    t.expect("f forget")
    t.keys("Down", "Enter")
    t.expect("Worktrees   /   " + str(first))
    t.keys("Enter")
    t.expect("⌃Q B hide")
    t.keys("C-z", "d")
    t.expect("my unsent words")
    t.keys("C-u", "C-z", "p")
    t.expect("f forget")
    t.keys("Down", "f")
    t.expect("type forget")
    t.keys("forget", "Enter")
    assert "berry farm" not in t.expect("Folder kept on disk")
    assert second.is_dir()
    t.keys("q")
    t.expect("⌃Z P projects")
    t.keys("restore this after restart")
    t.expect("restore this after restart")
    drafts = home / "config/mallee/terminal-drafts"
    saved = next(drafts.iterdir())
    assert saved.suffix and not saved.stat().st_mode & 0o077
    other = Terminal(home, "other", cwd=first)
    other.expect("⌃Q B hide")
    other.keys("C-z", "d")
    other.expect("No saved draft")
    other.keys("second draft")
    other.expect("second draft")
    other.keys("C-z", "d")
    assert "second draft" in other.expect("Draft kept")
    other.keys("C-u")
    for _ in range(40):
        if list(drafts.iterdir()) == [saved]:
            break
        time.sleep(0.05)
    assert list(drafts.iterdir()) == [saved] and "restore this after restart" in saved.read_text()
    other.keys("another private draft")
    other.expect("another private draft")
    t.tmux("kill-session", "-t", other.target)
    t.tmux("kill-session", "-t", t.target)
    time.sleep(0.3)
    t = Terminal(home, cwd=first)
    t.expect("⌃Q B hide")
    t.keys("C-z", "d")
    choices = t.expect("Recover draft")
    assert "another private draft" in choices and "restore this after restart" in choices, choices
    t.keys("restore", "Enter")
    assert "restore this after restart" in t.expect("Draft recovered")
    t.keys("C-u")
    for _ in range(40):
        if not saved.exists():
            break
        time.sleep(0.05)
    assert not saved.exists()
    t.keys("C-z", "d")
    t.expect("another private draft")
    t.keys("C-u")
    t.expect("⌃Q B hide")
    print("PASS  narrow sidebar, concurrent private drafts, clearing one, restart and recovery of both")
    # Send bracketed paste bytes directly. tmux paste-buffer normally rewrites newlines.
    wide = "研究-" * 22 + "END-91"
    data = f"\033[200~first\rsecond\r\n{wide}\033[201~"
    t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in data.encode()))
    # (the box is narrower by "Enter Send": the last character stands on the next row)
    screen = t.expect("END-9")
    rows = screen.splitlines()
    end = next(i for i, row in enumerate(rows) if "END-9" in row)
    assert "END-91" in rows[end] or rows[end + 1].split("│")[-1].strip().startswith("1"), screen
    assert screen.count("研") == screen.count("究") == 22 and "first" in screen and "second" in screen, screen
    assert any(json.loads(p.read_text())[0] == "first\nsecond\n" + wide for p in drafts.iterdir())
    t.keys("C-u")
    print("PASS  bracketed paste preserves CR and CRLF line breaks and displays wide text through the end")
    t.keys("follow-up draft", "C-z", "l", "no such thread")
    t.expect("no such thread")
    t.keys("Escape")
    t.expect("follow-up draft")
    t.keys("C-u")
    t.keys("/terminal", "Enter")
    def panes():
        return t.tmux("list-panes", "-s", "-t", t.target, "-F", "#{window_id} #{pane_id} #{pane_current_path}").splitlines()
    for _ in range(80):
        if len(panes()) == 2:
            break
        time.sleep(0.05)
    old = panes()
    assert len(old) == 2 and all(row.endswith(str(first)) for row in old), old
    original = old[0].split()[1]
    t.tmux("send-keys", "-t", original, "/open " + str(second), "Enter")
    for _ in range(100):
        if len(panes()) == 3:
            break
        time.sleep(0.05)
    current = panes()
    assert current[:2] == old and current[2].endswith(str(second)), current
    assert current[2].split()[0] != old[0].split()[0]
    t.expect("⌃Z P projects")
    t.keys("/open " + str(first), "Enter")
    for _ in range(80):
        if t.tmux("display-message", "-pt", t.target, "#{pane_id}").strip() == original:
            break
        time.sleep(0.05)
    else:
        raise AssertionError("Did not focus the existing checkout")
    assert panes() == current
    t.keys("C-q")
    t.expect("Tabs and panes · ⌃Q")
    t.keys("c")
    for _ in range(80):
        if len(panes()) == 4:
            break
        time.sleep(0.05)
    tabs = panes()
    assert len(tabs) == 4 and tabs[-1].endswith(str(first)), tabs
    assert len({row.split()[0] for row in tabs}) == 3
    print("PASS  host shell split, separate checkout window, existing pane reuse and Ctrl-Q c in that checkout")

    def expect_active(expected):
        for _ in range(80):
            active = t.tmux("display-message", "-pt", t.target, "#{pane_id}").strip()
            if active == expected:
                return
            time.sleep(0.05)
        raise AssertionError((expected, active, panes()))

    # Shell tabs don't own Mallee's prefix. Return to the TUI before each chord.
    new_shell = tabs[-1].split()[1]
    expect_active(new_shell)
    for key, target in [("p", new_shell), ("n", current[2].split()[1]), ("l", current[2].split()[1])]:
        t.tmux("select-window", "-t", original)
        expect_active(original)
        t.keys("C-q", key)
        expect_active(target)
    t.tmux("select-window", "-t", original)
    t.tmux("kill-pane", "-t", old[1].split()[1])
    for key, axis, forward, backward in [("%", "left", "Right", "Left"), ('"', "top", "Down", "Up")]:
        t.keys("C-q", key)
        for _ in range(80):
            split = t.tmux("list-panes", "-t", t.target, "-F", "#{pane_id} #{pane_" + axis + "} #{pane_current_path}").splitlines()
            if len(split) == 2:
                break
            time.sleep(0.05)
        assert len(split) == 2 and split[0] == f"{original} 0 {first}", split
        shell, offset, cwd = split[1].split(" ", 2)
        assert int(offset) > 0 and cwd == str(first), split
        expect_active(shell)
        for arrow in (forward, backward):
            t.tmux("select-pane", "-t", original)
            t.keys("C-q", arrow)
            expect_active(shell)
            t.tmux("swap-pane", "-d", "-s", original, "-t", shell)
        t.tmux("kill-pane", "-t", shell)
        expect_active(original)
    print("PASS  Ctrl-Q previous, next, last, right and lower splits, checkout and four focus arrows")
    t.tmux("kill-session", "-t", t.target)
    time.sleep(0.3)
    for _ in range(50):
        if not subprocess.run(["tmux", "-S", str(root / "mux"), "has-session"], capture_output=True).returncode:
            time.sleep(0.05)
        else:
            break
    print("PASS  projects, filtering, switch, create, dirty/current guards, remove, forget")
    # Hold the first prompt inside Mallee until the user has taken it back.
    agent.write_text('#!/bin/sh\nwhile [ ! -f ready ]; do sleep 0.1; done\n'
                     'echo "? for shortcuts"\nwhile IFS= read -r line; do echo "$line" >> received; done\n')
    t = Terminal(home, "startup", cwd=first)
    t.expect("⌃Z P projects")
    t.keys("held during startup", "Enter", "C-z", "d")
    assert "held during startup" in t.expect("Draft recovered · send cancelled")
    (first / "ready").touch()
    assert "held during startup" in t.expect(READY)
    t.keys("C-u", "explicit retry", "Enter")
    for _ in range(100):
        if (first / "received").exists():
            break
        time.sleep(0.05)
    assert (first / "received").read_text().splitlines() == ["explicit retry"]
    print("PASS  recovering a prompt before launch cancels its delivery")


def prompt_panes(home: Path, repo: Path):
    tmux = ["tmux", "-S", home / "private.sock", "-f", "/dev/null"]
    # as claude's hook does: the question is named, else one on another machine is only answered in its terminal
    script = r"""ask() {
  tmux set-option -p -t "$TMUX_PANE" @mallee_permission "$1" \; set-option -p -t "$TMUX_PANE" @mallee_state asks
  printf '\033[2J\033[HWhich %s build?\n ❯ 1. %s quick\n   2. %s full\n ↑/↓ to navigate · enter to select · esc to cancel\n' "$1" "$1" "$1"
  IFS= read -r answer
}
ask "$0"
if test "$answer" = swap; then ask "updated"; fi
tmux set-option -pu -t "$TMUX_PANE" @mallee_state
printf '%s' "$answer" > "$0"
printf '\033[2J\033[HFinished\n'
exec sleep 90"""
    for name, action in [("web", ("new-session", "-s", "checks", "-n", "claude")),
                         ("api", ("split-window", "-t", "checks"))]:
        pane = subprocess.check_output([*tmux, *action, "-d", "-P", "-F", "#{pane_id}", "-c", repo, "/bin/sh", "-c", script, name], env=environment(home), text=True).strip()
        subprocess.run([*tmux, "set-option", "-p", "-t", pane, "@mallee_worktree", repo], env=environment(home), check=True)


def split_inbox(root: Path, confirm=False):
    home, repo = root / "home", root / "peach"
    home.mkdir()
    subprocess.run(["git", "init", "-q", "-b", "main", repo], env=environment(home), check=True)
    prompt_panes(home, repo)
    if confirm:
        config = home / "config/mallee"
        config.mkdir(parents=True, exist_ok=True)
        (config / "tui.toml").write_text("[questions]\nconfirm = true\n")
        (config / "keys.toml").write_text("[questions]\nsubmit = 'f4'\n")
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    send = "F4" if confirm else "Enter"
    t.keys("keep this draft", "C-l")
    t.expect("◆2")
    both = t.expect(" quick")
    first, second = ("api", "web") if "api quick" in both else ("web", "api")
    t.keys("C-l")
    t.expect(f"{second} full")
    time.sleep(1)  # (a choice counts once the question has stood there for 0.7 s)
    t.click(f"{second} full")
    t.expect(f"Send “{second} full”")
    # a choice counts only for the question it was made on
    t.keys("C-l")
    t.expect(f"{first} quick")
    assert not (repo / second).exists()
    t.keys("C-l")
    # come to again, nothing is chosen in it: Enter alone sends nothing
    t.expect(f"{second} quick", absent="Send “")
    time.sleep(1)
    t.keys(send)
    t.expect("Choose an answer first")
    assert not (repo / second).exists()
    t.keys("2")
    t.expect(f"Send “{second} full”")
    t.keys(send)
    t.expect(f"{first} quick", absent=f"{second} full")
    assert (repo / second).read_text() == "2" and not (repo / first).exists()
    time.sleep(1)
    t.keys("1")
    t.expect(f"Send “{first} quick”")
    if confirm: t.click("Send answer")
    else: t.keys(send)
    t.expect("Nothing waits on you")
    assert (repo / first).read_text() == "1"
    t.keys("Escape")
    t.expect("keep this draft")
    print("PASS  Inbox distinguishes split panes and preserves the original draft", "with confirmation" if confirm else "")


def remote_inbox(root: Path):
    home, lab = root / "home", root / "lab"
    repo, remote = home / "peach", lab / "peach"
    for base in (home, lab):
        (base / "bin").mkdir(parents=True)
        (base / "bin/mallee").symlink_to(BIN)
        (base / ".local").mkdir()
        (base / ".local/bin").symlink_to(base / "bin")
    def run(*args, user=home):
        return subprocess.check_output(args, env=environment(user), text=True).strip()
    run("git", "init", "-q", "-b", "main", repo)
    run("git", "-C", repo, "-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "--allow-empty", "-qm", "base")
    run("git", "clone", "-q", repo, remote)
    machines = home / "config/mallee/runtimes.json"
    machines.parent.mkdir(parents=True)
    machines.write_text('[{"name":"lab","ssh":"lab.invalid"}]')
    ssh = home / "bin/ssh"
    ssh.write_text("""#!/bin/sh
set -eu
while test "$1" != lab.invalid; do shift; done
shift
if test "$1" = "--"; then shift; fi
test ! -e "$HOME/offline" || exit 255
case "$*" in
  *"mallee connect"*) echo $$ > "$HOME/stream" ;;
  *inbox-answer*)
    echo "$*" >> "$HOME/sent"
    if test -e "$HOME/replace"; then
      tmux -S "$HOME/../lab/private.sock" send-keys -t checks:0.1 "swap" Enter
      sleep .3
    fi ;;
esac
unset TMUX TMUX_PANE
export HOME="$(cd "$HOME/../lab" && pwd)"
export XDG_CONFIG_HOME="$HOME/config" XDG_DATA_HOME="$HOME/data"
export MALLEE_START=here MALLEE_MUX_TMUX_SOCKET="$HOME/private.sock" PATH="$HOME/bin:$PATH"
cd "$HOME"
# the stream exec'd, not forked, so the pid kept is its mallee's (dash forks a -c's last command)
case "$*" in *"mallee connect"*) exec /bin/sh -c "exec $*" ;; esac
exec /bin/sh -c "$*"
""")
    ssh.chmod(0o700)
    prompt_panes(lab, remote)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("unsent draft", "C-l")
    t.expect("◆2")
    both = t.expect(" quick")
    assert "on lab" in both
    if "api quick" not in both:
        t.keys("C-l")
    t.expect("api quick")
    t.keys("C-\\")
    t.expect("Back to Mallee")
    t.keys("F12")
    t.expect("unsent draft")
    t.keys("C-l")
    if "api quick" not in t.expect(" quick"):
        t.keys("C-l")
    t.expect("api quick")
    time.sleep(1)
    (home / "replace").touch()
    t.keys("2", "Enter")
    t.expect("question changed")
    assert not (remote / "api").exists() and not (remote / "web").exists()
    (home / "replace").unlink()
    # the first click only turns to the question that took its place
    t.expect("is gone, ")
    t.click("updated full")
    assert "Send “" not in t.expect("updated full", absent="is gone, ")
    time.sleep(1)
    t.click("updated full")
    t.expect("Send “updated full”")
    t.keys("Enter")
    t.expect("web quick")
    assert (remote / "api").read_text() == "2" and not (remote / "web").exists()
    assert len((home / "sent").read_text().splitlines()) == 2
    # the connection drops (its stream ends) and lab cannot be reached again until it is back
    (home / "offline").touch()
    os.kill(int((home / "stream").read_text()), signal.SIGTERM)
    assert "web quick" not in t.expect("lab offline")
    (home / "offline").unlink()
    t.keys("r")
    t.expect("web quick")
    time.sleep(1)  # (a choice counts once the question has stood there for 0.7 s)
    t.keys("1", "Enter")
    t.expect("Sent to claude on lab")
    t.expect("Nothing waits on you")
    assert (remote / "web").read_text() == "1"
    t.keys("Escape")
    t.expect("unsent draft")
    # Let draft persistence finish before TemporaryDirectory deletes the simulated homes.
    t.tmux("set-option", "-p", "-t", t.target, "remain-on-exit", "on")
    t.keys("C-u", "C-d")
    end = time.monotonic() + 5
    while t.tmux("display-message", "-p", "-t", t.target, "#{pane_dead}").strip() != "1":
        assert time.monotonic() < end, "Mallee did not exit"
        time.sleep(.05)
    print("PASS  simulated SSH inbox guards changed questions, exact panes, duplicate answers and reconnects")


def layout(root: Path):
    repo = root / "grove"
    repo.mkdir()
    home = root / "home"
    config = home / "config/mallee"
    config.mkdir(parents=True)
    file = config / "tui.toml"
    original = "# dotfiles\nwidth = 90 # reading\nsidebar-open = true\n"
    file.write_text(original)
    (config / "keys.toml").write_text("[workspace]\nlayout = 'i'\n[sidebar]\nclose = 'x'\n[layout]\nsave = ['s', 'enter']\n")
    t = Terminal(home, cwd=repo)
    t.expect("PROJECTS")
    t.keys("C-q", "e")
    t.expect("x hide")
    t.keys("x")
    t.expect("⌃Q B sidebar")
    t.keys("C-q", "b")
    t.expect("x hide")
    t.keys("Escape")  # ESC followed immediately by u is Alt+U on a terminal.
    t.expect("⌃Q B hide")
    t.keys("unsent line", "C-z", "i")
    t.expect("Sidebar side")
    t.expect("s Save")
    t.keys("Right")
    t.expect("Layout · preview")
    t.keys("End", "Up")  # (Theme is the last row)
    t.expect("Background")
    t.keys("Left")
    t.expect("solid")
    solid = "\033[48;2;24;30;37m"
    assert solid in t.tmux("capture-pane", "-pe", "-t", t.target)
    t.paste("never insert this")
    t.keys("Escape")
    first = t.expect("unsent line", absent="Sidebar side")
    assert solid not in t.tmux("capture-pane", "-pe", "-t", t.target)
    assert "never insert" not in first and next(line for line in first.splitlines() if "PROJECTS" in line).index("PROJECTS") < 10, first
    assert file.read_text() == original
    t.keys("C-z")
    t.click("Layout")
    t.click("Sidebar side")
    preview = t.expect("Layout · preview")
    assert "Toolbar" not in preview and "Home bar" not in preview, preview
    t.click("Save")
    screen = t.expect("Layout saved")
    assert next(line for line in screen.splitlines() if "PROJECTS" in line).index("PROJECTS") > 75 and "unsent line" in screen, screen
    assert "# dotfiles" in file.read_text() and "# reading" in file.read_text()
    t.keys("C-z", "i")
    t.expect("Sidebar side")
    t.click("Canvas")
    t.expect("Output preview lines")
    t.click("Tool calls")
    t.expect("expanded")
    t.keys("s")
    for _ in range(50):
        if "expanded" in file.read_text(): break
        time.sleep(.04)
    assert "expanded" in file.read_text()
    t.click("Inbox")
    t.expect("Inbox ×")
    t.keys("Escape")
    t.expect("unsent line")
    t.keys("C-z", "i")
    t.expect("Sidebar side")
    t.keys("Right")
    t.expect("Layout · preview")
    external = file.read_text() + "# elsewhere\n"
    file.write_text(external)
    t.keys("Enter")
    t.expect("changed elsewhere")
    assert file.read_text() == external
    result = subprocess.run([BIN, "layout", "undo"], env=environment(home), cwd=repo, capture_output=True, text=True)
    assert result.returncode != 0 and "changed" in result.stderr and file.read_text() == external
    t.keys("Escape")
    time.sleep(1.4)
    t.expect("unsent line")
    file.write_text("mode = 'missing'\n")
    t.expect("tui.toml")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "12")
    # a file that still names the old menu row loads, and nothing is said of it
    file.write_text("toolbar = 'bottom'\n")
    t.expect(READY, absent="tui.toml")
    t.keys("C-z","i")
    t.expect("Sidebar side")
    t.click("‹")
    t.expect("Confirm before sending")
    t.click("›")
    t.expect("Sidebar side")
    t.keys("Tab", "End")
    t.expect("Context meter")
    t.keys("Escape")
    t.expect("unsent line")
    t.keys("C-u", "/layout", "Enter")
    t.expect("Sidebar side")
    print("PASS  Layout preview, moving sidebars, an old toolbar setting, hot reload, safe cancel and narrow controls")


def thread_config(root: Path):
    import re
    repo = root / "sample"
    repo.mkdir()
    home = root / "home"
    (home / "bin").mkdir(parents=True)
    agent = home / "bin/claude"
    agent.write_text("#!/bin/sh\necho '? for shortcuts'\nexec sleep 90\n")
    agent.chmod(0o700)
    config = home / "config/mallee"
    config.mkdir(parents=True)
    layout = config / "tui.toml"
    layout.write_text("# personal\nmode = 'canvas' # keep\nsidebar-open = false\n[canvas]\noutput-lines = 2\n[chat]\nmarkdown = false\n")
    subprocess.run(["git", "init", "-q", "-b", "main"], cwd=repo, env=environment(home), check=True)
    history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(repo))
    history.mkdir(parents=True)
    with (history / "test-thread.jsonl").open("w") as out:
        def event(role, content):
            print(json.dumps(dict(type=role, cwd=str(repo), timestamp="2026-01-01T00:00:00Z", message=dict(content=content))), file=out)
        event("user", "Personalize this view")
        event("assistant", [dict(type="tool_use", name="PreviewMaps", id="map", input={})])
        event("user", [dict(type="tool_result", tool_use_id="map", content="**First street**\nSecond street\nThird street")])
        event("assistant", [dict(type="tool_use", name="Read", id="read", input={"file_path":"secret.txt"})])
        event("user", [dict(type="tool_result", tool_use_id="read", content="permission denied", is_error=True)])
        event("assistant", [dict(type="text", text="## Ready\n**Hello**")])
        print(json.dumps(dict(type="system", subtype="turn_duration", durationMs=73000, cwd=str(repo),
                              timestamp="2026-01-01T00:01:13Z")), file=out)
        event("user", "<command-name>/model</command-name>\n<command-args>opus</command-args>")
        event("user", "<local-command-stdout>Selected **Opus**</local-command-stdout>")
    def set_layout(*args):
        subprocess.run([BIN, "layout", "set", *args], env=environment(home), check=True, capture_output=True)
    source = history / "test-thread.jsonl"
    old = time.time() - 4 * 86400
    os.utime(source, (old, old))
    original = source.read_bytes()
    thread = json.loads(subprocess.check_output([BIN, "thread", "show", "test-thread", "--last", "20", "--json"],
                                                 env=environment(home), cwd=repo))
    tool = next(turn["name"] for turn in thread["turns"] if turn["kind"] == "tool")
    rule = f"canvas.tool.{thread['agent']}:{tool}"
    assert rule == "canvas.tool.claude:PreviewMaps"
    command = next(turn for turn in thread["turns"] if turn["kind"] == "command")
    extra = f"canvas.event.{thread['agent']}:{command['kind']}"
    assert command["text"] == "/model opus" and command["note"] == "Selected **Opus**"
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("C-q", "b")
    # The title also appears on the previous home frame. Wait for the sidebar before clicking it.
    t.expect("▾ sample")
    t.expect("Earlier")
    t.click("▾ sample")
    t.expect("▸ sample", absent="Earlier")
    t.keys("Space", "Down", "Enter")
    rows = t.expect("Personalize").splitlines()
    title = next(row for row in rows if "Personalize" in row)
    assert title.index("Personalize") > next(row for row in rows if "▾ sample" in row).index("sample"), rows
    t.keys("Left")
    t.expect("Earlier", absent="Personalize")
    t.keys("Right")
    t.click("Personalize")
    t.expect(READY)
    check_modes(t, "Personalize this view", "Hello")
    # A sidebar chord consumes its suffix. A separate plain b is still text.
    t.keys("Draft", "C-q", "b")
    assert "Draftb" not in t.expect("Draft", absent="⌃Q B hide")
    t.keys("C-q", "b")
    assert "Draftb" not in t.expect("q hide")
    t.keys("b", "C-b", "C-b", "M-x", "B", " finish")
    screen = t.expect(" finish")
    assert "DraftbB finish" in screen, screen
    t.keys("C-u", "Unsent draft")
    screen = t.expect("Unsent draft")
    assert "First street" not in screen
    assert screen.count("Enter Send") == 1 and "Enter Send" in next(r for r in screen.splitlines() if "Unsent draft" in r), screen
    set_layout("canvas.tools", "hidden", rule, "expanded")
    screen = t.expect("Second street")
    # an expanded tool shows the last lines it printed, how many came before over them
    assert "Third street" in screen and "… +1 line" in screen and "First street" not in screen and "failed" in screen and "**Hello**" not in screen, screen
    assert "Unsent draft" in screen and "Selected" not in screen, screen
    set_layout("canvas.output-lines", "0", rule, "markdown", extra, "text", "canvas.turn-stats", "true")
    # Third street is already on screen: wait for what only the new rule draws
    screen = t.expect("/model opus")
    assert "First street" in screen and "**First street**" not in screen and "failed" in screen, screen
    assert "permission denied" not in screen and "Unsent draft" in screen, screen
    assert "/model opus" in screen and "Selected **Opus**" in screen and "1m 13s" in screen, screen
    rows = screen.splitlines()
    draft = next(i for i, row in enumerate(rows) if "Unsent draft" in row)
    last = next(i for i, row in enumerate(rows) if "Selected **Opus**" in row)
    assert 2 <= draft - last <= 4, screen
    t.keys("C-n")
    t.expect("**Hello**")
    screen = t.expect("Unsent draft", absent="First street")
    assert "First street" not in screen and "Unsent draft" in screen and "Selected" not in screen, screen
    t.keys("C-n")
    t.expect("Second street")
    set_layout(rule, "inherit", extra, "inherit")
    time.sleep(1.3)
    screen = t.expect("Unsent draft")
    assert "Second street" not in screen and "failed" in screen and "Selected" not in screen, screen
    t.keys("C-z", ",")
    t.expect("Sidebar side")
    t.keys("Tab", "End")
    assert "claude:PreviewMaps" in t.expect("claude:command")
    t.keys("Right", "Right", "Enter")
    screen = t.expect("Selected Opus")
    assert "**Opus**" not in screen, screen
    t.expect("Unsent draft")
    assert "# personal" in layout.read_text() and "# keep" in layout.read_text()
    assert source.read_bytes() == original
    print("PASS  per-mode tools, slash commands, durations, output limits, failures, inheritance, drafts and comments")


def live_layout_request(root: Path):
    home, repo = root / "home", root / "garden"
    (home / "bin").mkdir(parents=True)
    repo.mkdir()
    stale = home / "bin/mallee"
    stale.write_text('#!/bin/sh\ntouch "$HOME/wrong-version"\nexit 1\n')
    stale.chmod(0o700)
    agent = home / "bin/claude"
    agent.write_text("""#!/bin/sh
set -e
echo '? for shortcuts'
mallee memory context > "$HOME/guide"
while read -r task; do
    if [ "$task" = "Show slash commands in Canvas, confirm answers and test it" ]; then
        mallee layout show > "$HOME/before"
        while [ ! -f "$HOME/ready" ]; do sleep .05; done
        mallee layout set canvas.event.claude:command text sidebar right questions.confirm true
        mallee layout show > "$HOME/after"
        mallee layout test > "$HOME/results" 2>&1 && touch "$HOME/passed" || touch "$HOME/failed"
    fi
done
""")
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/agent claude", "Enter", "Show slash commands in Canvas, confirm answers and test it", "Enter")
    t.expect(READY)
    t.keys("next draft")
    t.expect("next draft")
    assert not (home / "wrong-version").exists(), "agent ran the stale mallee on PATH"
    (home / "ready").touch()
    for _ in range(100):
        screen = t.expect("next draft")
        if any(row.find("PROJECTS") > 70 for row in screen.splitlines()):
            break
        time.sleep(.06)
    else:
        raise AssertionError(screen)
    assert "mallee layout set canvas.event.claude:command text" in (home / "guide").read_text()
    assert "claude:command" not in (home / "before").read_text()
    for _ in range(600):
        if (home / "passed").exists() or (home / "failed").exists(): break
        time.sleep(.1)
    results = (home / "results").read_text()
    assert (home / "passed").exists() and "46-column question (preview)" in results, results
    assert "mismatched paste guard" in results, results
    t.expect("next draft")
    after = (home / "after").read_text()
    assert after.count("claude:command") == 1 and after.index("[canvas.event]") < after.index("claude:command") < after.index("[chat]"), after
    assert subprocess.check_output([BIN, "layout", "show"], env=environment(home), text=True) == after
    print("PASS  agent updates Canvas, runs layout test from its own pane and preserves the draft and settings")


def review_change(root: Path):
    from tui_terminal import prepare
    home, repo, _, agent = prepare(root, "pi")
    # as pi does: its box first, then its task typed there (longer than a terminal's own line may be), gone from it at Enter
    box = r"printf '\033[2J\033[H? for shortcuts\n%s\n\n%s\n\033[2A' " + " ".join(["─" * 40] * 2) + "\n"
    agent.write_text('#!/bin/sh\nstty -icanon\n' + box + 'read -r line\n' + box + 'printf "%s\\n" "$MALLEE_REVIEW_AGENT" "$MALLEE_REVIEW_AUTHOR" "$@" "$line" > "$HOME/task.new"\nmv "$HOME/task.new" "$HOME/task"\nexec sleep 60\n')
    agent.chmod(0o700)
    def git(*args):
        subprocess.run(["git", *args], cwd=repo, env=environment(home), check=True)
    git("init", "-q", "-b", "main")
    (repo / "fruit").write_text("apples\n")
    git("add", "fruit")
    git("-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-qm", "base")
    (repo / "fruit").write_text("pears\n")
    return home, repo


def right_sidebar(root: Path):
    home, repo = review_change(root)
    (repo / "src").mkdir()
    (repo / "src/basket.rs").write_text("fn count_pears() {}\n")
    subprocess.run([BIN, "notes", "write", "plan/shop", "--title", "The shop"], input="Price per pear",
                   text=True, cwd=repo, env=environment(home), check=True, capture_output=True)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.tmux("resize-window", "-t", t.target, "-x", "160", "-y", "48")
    t.expect("⌃Z W trees")
    t.keys("draft stays")
    t.expect("draft stays")
    # ◨ at the tab line's right end opens it and closes it, as ⌃Z i does
    header = "Files  Changes  Review  Notes"
    t.click(READY)
    t.expect(header)
    t.click(READY)
    t.expect("draft stays", absent=header)
    t.keys("C-z", "i")
    screen = t.expect("Not committed · 2 files · +2 −1")
    assert header in screen and "Changes  garden · this computer" in screen, screen
    assert re.search(r"▾ src +\+1\b.*\n.*A   basket\.rs +\+1", screen) and re.search(r"M fruit +\+1 −1", screen), screen
    assert not (repo / ".git/mallee-review/current").exists()
    # Docked beside the thread: a click in the thread types to the agent; ⌃L gives the keys back.
    # the heading, which the sidebar's row and the tab also say: from its border on, so the click lands on the page
    # whatever stands left of it on that row (on a canvas the Inbox's)
    words = heading(t.expect("draft stays"))[0]
    t.click(words[words.rindex("│"):])
    t.keys(" too")
    screen = t.expect("draft stays too")
    assert header in screen, screen
    t.keys("C-l", "Down", "Down", "Enter")
    t.expect("apples", absent=header)
    assert "fruit · uncommitted" in t.expect("pears")
    assert not (repo / ".git/mallee-review/current").exists(), "a Changes row opens no review"
    t.keys("q")
    t.expect("draft stays too", absent="apples")
    t.keys("C-z", "i")
    t.expect(header)
    t.keys("1")
    t.expect("Files  garden · this computer")     # Changes has a src of its own
    t.expect("▾ src")
    t.keys("Enter")
    t.expect("▸ src", absent="basket.rs")
    t.keys("Enter", "Down", "Enter")
    t.expect("count_pears", absent=header)
    t.keys("q")
    t.expect("draft stays too", absent="count_pears")
    t.tmux("resize-window", "-t", t.target, "-x", "100", "-y", "30")
    t.expect("⌃Z W trees")
    t.keys("C-z", "i", "3")
    t.expect("READ NEXT")
    t.keys("C-r")
    t.expect("READ NEXT", absent=header)
    t.keys("q")
    t.expect("draft stays", absent="READ NEXT")
    t.tmux("resize-window", "-t", t.target, "-x", "80", "-y", "24")
    t.expect("⌃Q B sidebar")
    t.keys("C-z", "i")
    t.expect(header, absent="draft stays")
    t.click("Notes")
    t.expect("plan/shop")
    t.keys("/")
    t.paste("shop")
    t.expect("/ shop")
    t.keys("Enter", "Enter")
    t.expect("Price per pear")
    t.keys("Escape")
    t.expect("plan/shop", absent="Price per pear")
    t.keys("C-z", "i")
    t.expect("draft stays", absent=header)
    t.keys("C-z", "i")
    t.expect(header)
    t.keys("Escape")
    t.expect("draft stays", absent=header)
    # Changes always points at the working tree, even with a branch review as the default.
    for args in [("switch", "-qc", "shop"), ("config", "mallee.review-default", "branch")]:
        subprocess.run(["git", *args], cwd=repo, env=environment(home), check=True)
    t.keys("C-z", "i")
    t.expect("Not committed · 2 files")
    t.keys("G", "Enter")
    t.expect("apples", absent=header)
    print("PASS  right sidebar opens files, review and notes across widths without changing the draft")


def review_pass(root: Path):
    home, repo = review_change(root)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("C-r")
    t.expect("working tree")
    t.keys("R")
    t.expect("first pass · choose agent")
    t.tmux("resize-window", "-t", t.target, "-x", "80", "-y", "10")
    t.keys("j", "j", "j", "j", "j")
    t.expect("grok")
    t.keys("Escape")
    t.expect("READ NEXT", absent="choose agent")
    t.keys("Tab")
    t.expect("pears")
    assert not (home / "task").exists()
    # The review on screen is still the working tree, even when another becomes current.
    subprocess.check_output([BIN, "review", "open", "-r", "HEAD..HEAD"], cwd=repo, env=environment(home))
    t.keys("R", "j", "j", "Enter")
    t.expect("pi started")
    # its words can be on their way still
    end = time.monotonic() + 10
    while not (home / "task").exists() and time.monotonic() < end: time.sleep(0.05)
    task = (home / "task").read_text().splitlines()
    expected = subprocess.check_output([BIN, "review", "-t", "worktree", "pass"], cwd=repo, env=environment(home), text=True)
    assert task[:2] == ["1", "pi"] and task[-1] == expected.strip() and task.count(task[-1]) == 1, task
    assert not (home / "unexpected-agent").exists()
    # The other scripted agents exit immediately. Surface the failure in the pane.
    t.keys("R", "j", "Enter")
    t.expect("codex ended as it started")
    print("PASS  cancel a first pass, start the chosen agent on the displayed review and show launch failures")


def review_outdated(root: Path):
    """A finding whose line has changed: open, on its file, in the list at any size, and handed over with that line."""
    home, repo = review_change(root)
    review = lambda *args: subprocess.check_output([BIN, "review", *args], cwd=repo, env=environment(home), text=True)
    review("open")
    review("add", "-f", "fruit", "-l", "1", "--type", "issue", "why these")
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("C-r")
    t.expect("1 open")
    t.keys("Tab")
    t.expect("why these")
    (repo / "fruit").write_text("quinces\n")
    # the finding can be marked before the changed line is drawn
    t.expect("outdated")
    screen = t.expect("quinces")
    assert "outdated" in screen and "why these" in screen, screen
    # the review's head counts only where it has room for the counts: read them on a wide window
    t.tmux("resize-window", "-t", t.target, "-x", "200", "-y", "48")
    t.expect("1 open")
    for x, y in ((80, 24), (100, 30), (160, 48)):
        t.tmux("resize-window", "-t", t.target, "-x", str(x), "-y", str(y))
        time.sleep(.3)
        t.keys("I")
        t.expect("going out  1")
        t.keys("Enter")
        t.expect("its line was  pears")
        t.keys("I")
        t.expect("quinces", absent="going out")
    t.keys("F")
    screen = t.expect("t1 is outdated")
    assert "> pears" in screen, screen
    print("PASS  a finding whose line changed stays open, in sight and an agent's to fix")


def review_split(root: Path):
    home, repo = review_change(root)
    def open_diff(user, name, split):
        t = Terminal(user, name, cwd=repo)
        t.expect(READY)
        t.keys("C-r")
        t.expect("working tree")
        t.keys("Tab")
        screen = t.expect("pears")
        old = next(line for line in screen.splitlines() if "apples" in line)
        assert ("pears" in old) == split, screen
        return t
    first = open_diff(home, "first", False)
    first.keys("s", "H")
    first.expect("READ NEXT")
    open_diff(root / "lab", "other", False)
    second = open_diff(home, "second", True)
    second.keys("s", "H")
    second.expect("READ NEXT")
    open_diff(home, "third", False)
    print("PASS  side by side and back to one stream across sessions, private to each person")


def review_layout(root: Path):
    home = root / "home"
    repo = root / "orchard"
    repo.mkdir()
    config = home / "config/mallee"
    config.mkdir(parents=True)
    for args in (["init", "-q", "-b", "main"], ["-c", "user.name=Test", "-c", "user.email=test@example.org",
                                                 "commit", "--allow-empty", "-qm", "base"]):
        subprocess.run(["git", *args], cwd=repo, env=environment(home), check=True)
    (repo / "verify.md").write_text("check changes")
    (config / "tui.toml").write_text('sidebar = "right"\nsidebar-width = 28\ntoolbar = "bottom"\n')
    t = Terminal(home, cwd=repo)
    t.expect("PROJECTS")
    t.tmux("resize-window", "-t", t.target, "-x", "236", "-y", "32")
    t.keys("draft for later")
    t.expect("draft for later")
    t.keys("C-r")
    t.expect("working tree")
    t.keys("Enter")
    t.expect("verify.md")
    time.sleep(.4)
    screen = t.expect("verify.md")
    def position(label):
        return next(line.index(label) for line in screen.splitlines() if label in line)
    assert "draft for later" not in screen and "verify.md · diff ×" in screen.splitlines()[0], screen
    assert position("check changes") < position("PROJECTS") and position("PROJECTS") > 180, screen
    t.keys("Escape", "Escape")
    time.sleep(.4)
    screen = t.expect("draft for later")
    assert "verify.md · diff" in screen.splitlines()[0] and "check changes" not in screen and position("PROJECTS") > 180, screen
    t.click("verify.md · diff")
    t.expect("check changes")
    t.click("×")
    t.expect("draft for later", absent="verify.md")
    print("PASS  right sidebar beside Review, restored draft and mouse targets")


def document_tabs(root: Path):
    home, repo = review_change(root)
    (home / "config/mallee/keys.toml").write_text("prefix='ctrl-b'\n[panes]\nclose-document='x'\n")
    (repo / ".git/mallee-designs").mkdir()
    (repo / ".git/mallee-designs/phone.mled").write_text("<p>phone</p>\n")
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("draft for later")
    t.click("+")
    t.keys("fruit")
    t.expect("File · fruit")
    t.keys("Enter")
    t.expect("≡ fruit ×")
    t.expect("pears", absent="apples")
    t.keys("C-b", "p")
    t.expect("draft for later", absent="pears")
    t.keys("C-r")
    t.expect("READ NEXT")
    # Ctrl-R is the review beside the thread; moving in its tree adds no tab, Enter opens one
    t.keys("Tab", "j", "k")
    split = t.expect("fruit")
    assert "· diff" not in split.splitlines()[0] and "draft for later" in split, split
    t.keys("Enter")
    t.expect("fruit · diff ×")
    t.expect("apples")
    # the keys back to the agent from a tab: the thread whole, never half of a split
    t.keys("C-h")
    t.expect("draft for later", absent="apples")
    t.click("fruit · diff")
    t.expect("apples")
    t.click("≡ fruit")
    t.expect("pears", absent="apples")
    t.keys("C-b", "n")
    t.expect("apples")
    t.click("×")
    t.expect("≡ fruit ×", absent=" · diff")
    t.keys("C-b", "p", "C-b", "x")
    row = t.expect("draft for later").splitlines()[0]
    assert "×" not in row and "fruit" in row, row
    hover = f"\033[<35;{row.index('fruit') + 1};1M"
    t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in hover.encode()))
    t.click("×")
    t.expect("draft for later", absent="fruit")
    t.keys("C-b", "g")
    t.expect("1 in")
    assert "≡ fruit" not in t.expect("draft for later").splitlines()[0]
    t.keys("Escape")
    t.keys("C-b", ":", "terminal tab")
    t.expect("New terminal tab")
    t.keys("C-u", "phone")
    t.expect("Design · phone")
    t.keys("Enter")
    t.expect("⧉ phone ×")
    # Ctrl-R over a tab the review is not: the review beside the thread, never hidden behind the tab
    t.keys("C-r")
    t.expect("READ NEXT")
    assert "draft for later" in t.expect("READ NEXT")
    t.keys("Escape")
    # the review slid away: the tabs back where a click finds them
    t.expect(head("garden", "main"), absent="READ NEXT")
    t.click("phone")
    t.expect("mallee design open phone")
    t.paste("do not add this")
    # Ctrl and Alt keys over a design tab are the screen's, as over the thread
    t.keys("C-w")
    t.expect("Esc back")
    t.keys("Escape")
    t.expect("mallee design open phone")
    # prefix Enter lists every tab: Enter goes to the one picked, x closes it
    t.keys("C-b", "Enter")
    t.expect("2 tabs")
    t.expect("x close tab")
    t.keys("Up", "Enter")
    t.expect("draft for later", absent="x close tab")
    t.keys("C-b", "Enter", "Down", "x")
    t.expect("1 tab ", absent="⧉ phone")
    t.keys("Escape")
    t.expect("draft for later", absent="do not add this")
    print("PASS  pinned thread, palette, file, diff and design tabs, the list of tabs, remaps, mouse, hover close and draft")


def thread_tabs(root: Path):
    import re
    from tui_terminal import prepare
    home, repo, config, agent = prepare(root)
    (config / "hooks-off").touch()
    agent.write_text('#!/bin/sh\ntmux -S "$MALLEE_MUX_TMUX_SOCKET" set -pt "$TMUX_PANE" @mallee_session "$2"\necho "? for shortcuts"\nexec sleep 300\n')
    agent.chmod(0o700)
    history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(repo))
    history.mkdir(parents=True)
    for name in ("First", "Second"):
        row = dict(type="user", cwd=str(repo), message=dict(content=f"{name} thread\n{name} message"))
        (history / f"{name}.jsonl").write_text(json.dumps(row) + "\n")
    subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
    (repo / ".git/mallee-designs").mkdir()
    (repo / ".git/mallee-designs/phone.mled").write_text("<p>phone</p>\n")
    t = Terminal(home, cwd=repo, args=("claude", "--thread", "First"))
    t.expect("First message")
    t.keys("C-q", ":", "terminal tab")
    t.expect("New terminal tab")
    t.keys("Enter")
    t.expect("‹ Back  F12")
    t.expect("shell ×")
    t.expect("shell · ")
    def shells():
        out = subprocess.run(["tmux", "-S", str(home / "private.sock"), "list-sessions", "-F", "#{session_name}"],
                             capture_output=True, text=True, check=False).stdout.split()
        return {s for s in out if s.startswith("mallee-shell-")}
    first = shells()
    assert len(first) == 1, first
    t.click("Second thread")
    t.expect("Second message", absent="shell ×")
    # each thread's first shell is its own
    t.keys("C-q", ":", "terminal tab")
    t.expect("New terminal tab")
    t.keys("Enter")
    t.expect("‹ Back  F12")
    t.expect("shell · ")
    both = shells()
    assert len(both) == 2 and first < both, both
    t.click("First thread")
    t.expect("shell ×")
    t.expect("shell · ")
    assert shells() == both, "a shell shown again is the one it was"
    t.keys("C-q", "X")
    t.expect("First message", absent="shell ×")
    assert shells() == both - first, "closing a shell ends only its own"
    # jobs: the popup kept inside its border when cut short, and a terminal beside the thread at any size
    for i in range(6):
        said = f"Local: http://localhost:{5170 + i}/" if i < 3 else "working"
        subprocess.run([BIN, "run", f"job{i}", "--", "sh", "-c", f"echo {said}; exec sleep 60"], cwd=repo, env=environment(home), check=True, capture_output=True)
    t.expect("job5 running")
    t.tmux("resize-window", "-t", t.target, "-x", "80", "-y", "20")
    t.keys("C-z")
    t.expect("Projects & tools")
    t.keys("j")
    t.expect(":5172 → localhost:5172")
    rows = t.expect("Jobs · mallee run").splitlines()
    bottom = next(row for row in rows if "╰" in row)
    assert set(bottom[bottom.index("╰") + 1:bottom.index("╯")]) == {"─"}, rows
    t.keys("Enter")
    t.expect(" · job · ")
    t.keys("C-q", "T")
    t.expect("needs 96 columns · the terminal is a tab")
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    t.expect("⌃Z W trees")
    t.keys("C-q", "T")
    split = t.expect("Message claude…")
    assert " · job · " in split and "needs 96 columns" not in split, split
    # a menu for the draft stays on the thread's side; one for the whole screen has the terminal's room until it closes
    t.keys("/mod")
    menu = t.expect("/model")
    assert " · job · " in menu, menu
    t.keys("C-u", "BTab")
    t.expect("its modes", absent=" · job · ")
    t.keys("Escape")
    assert "Message claude…" in t.expect(" · job · ")
    for x, y in (("96", "24"), ("60", "20"), ("11", "3"), ("112", "32")):
        t.tmux("resize-window", "-t", t.target, "-x", x, "-y", y)
        time.sleep(.3)
    assert " · job · " in t.expect("Message claude…")
    t.keys("C-q", "T")
    t.expect("Message claude…", absent=" · job · ")
    # and a job's tab in front of a window too small for it
    t.keys("C-q", "n")
    t.expect(" · job · ")
    for x, y in (("11", "3"), ("30", "4"), ("112", "32")):
        t.tmux("resize-window", "-t", t.target, "-x", x, "-y", y)
        time.sleep(.3)
    t.expect(" · job · ")
    t.keys("q")
    t.expect("First message", absent=" · job · ")
    # shells mallee started end as it quits
    t.keys("C-d")
    for _ in range(50):
        if not shells(): break
        time.sleep(.1)
    assert not shells(), shells()
    print("PASS  each thread keeps its own tabs, selection and shells; jobs popup and terminal beside the thread at every size")


def action_keys(root: Path):
    home = root / "home"
    config = home / "config/mallee"
    config.mkdir(parents=True)
    (config / "keys.toml").write_text("[terminal]\nf4='enter'\nenter='none'\nf5='esc'\nesc='none'\nf6='ctrl-alt-l'\n"
                                      "[worktrees]\nnew-worktree='c'\nfind='g'\n")
    repo = root / "garden"
    subprocess.run(["git", "init", "-q", "-b", "main", repo], env=environment(home), check=True)
    subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "--allow-empty", "-qm", "base"],
                   cwd=repo, env=environment(home), check=True)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("still typing")
    t.expect("Send F4")
    t.keys("C-q", ":")
    t.expect("F5 back")
    t.keys("Escape")
    time.sleep(.15)
    t.expect("F5 back")
    t.keys("F5")
    t.expect("still typing")
    t.keys("C-z", "n")
    assert "F5 cancel" in t.expect("F4 create")
    t.click("F5 cancel")
    t.expect("still typing")
    t.keys("C-q", "w")
    assert "F4 open" in t.expect("c new worktree")
    t.keys("c")
    t.expect("New branch from main")
    t.keys("cgr")
    assert "F5 cancel" in t.expect("cgr")
    t.keys("F5")
    t.click("g find")
    t.keys("main")
    t.expect("F4 accept")
    t.keys("F4")
    t.expect("F5 clear")
    t.keys("F5", "q")
    t.expect("still typing")
    t.keys("F1", "review focus")
    assert "F6" in t.expect("Chat / review focus")
    t.keys("F5")
    t.expect("still typing")
    t.keys("C-u", "/layout", "Enter")
    time.sleep(.12)
    assert "Sidebar side" not in t.expect("/layout")
    t.keys("F4")
    assert "F4 Save" in t.expect("F5 Cancel")
    t.keys("F5", "C-q", "e")
    t.expect("q hide")
    print("PASS  remapped Enter and Esc keep draft, mouse targets and shortcut labels aligned")


def long_question(root: Path):
    home, repo = root / "home", root / "garden"
    (home / "bin").mkdir(parents=True)
    repo.mkdir()
    cfg = home / "config/mallee"
    cfg.mkdir(parents=True)
    (cfg / "tui.toml").write_text('mode = "chat"\n[questions]\nconfirm = true\nrows = 6\n')
    agent = home / "bin/codex"
    agent.write_text(r'''#!/usr/bin/env python3
import os, tty
from pathlib import Path
print("› ", flush=True)
input()
tty.setraw(0)
def ask():
    os.write(1, ("\033[2J\033[H  Folder access\r\n  Can I proceed?\r\n› 1. Trust and continue\r\n"
          "  2. Back to menu\r\n  3. Third choice\r\n  4. Fourth choice\r\n  5. Fifth choice\r\n  6. Final choice\r\n"
          "  enter continue · esc back · ⌃c quit\r\n").encode())
ask()
while True:
    b = os.read(0, 64)
    with Path("keys").open("ab") as f: f.write(b)
    ask()
''')
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/agent codex", "Enter", "ask me", "Enter")
    screen = t.expect("Trust and continue")
    row = next(i for i, r in enumerate(screen.splitlines(), 1) if "Trust and continue" in r)
    col = screen.splitlines()[row-1].index("Trust") + 1
    wheel = f"\033[<65;{col};{row}M"
    t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in (wheel * 2).encode()))
    t.expect("Final choice")
    t.expect("Show #1")
    t.keys("Enter")
    t.expect("Send to", absent="Show #1")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "12")
    time.sleep(1)  # (a choice counts once the question has stood there for 0.7 s)
    t.keys("5")
    assert "Fifth choice" in t.expect("❯ 5")
    assert not (repo / "keys").exists()
    t.click("Send to")
    typed, end = repo / "keys", time.monotonic() + 16
    while not typed.exists():
        assert time.monotonic() < end, "the number never went"
        time.sleep(.05)
    # the number may have been the answer: no Enter goes after it, also not late
    time.sleep(3)
    assert typed.read_bytes() == b"5", typed.read_bytes()
    # the same words on a tmux that counts redraws, for which the box drawn anew is another question
    t.expect("codex still asks this, or asks it again")
    assert typed.read_bytes() == b"5", typed.read_bytes()
    print("PASS  long Codex prompt, wheel, narrow Chat, preview and ignored selection never confirms the wrong option")


def late_thread(root: Path):
    import re
    home, repo = root / "home", root / "garden"
    (home / "bin").mkdir(parents=True)
    repo.mkdir()
    history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(repo))
    history.mkdir(parents=True)
    (history / "saved.jsonl").write_text(json.dumps(dict(type="user", cwd=str(repo), message=dict(content="Ready thread"))) + "\n")
    agent = home / "bin/claude"
    agent.write_text("#!/bin/sh\necho \"$@\" > \"$HOME/launched\"\necho '? for shortcuts'\nexec sleep 45\n")
    agent.chmod(0o700)
    (home / "data/opencode").mkdir(parents=True)
    session = dict(id="late", location=dict(directory=str(repo)), time=dict(updated=int((time.time() + 60) * 1000)))
    (home / "list").write_text(json.dumps(dict(data=[session])))
    (home / "export").write_text(json.dumps(dict(info=session, messages=[dict(type="user", text="Late thread")])))
    slow = home / "bin/opencode"
    slow.write_text("""#!/bin/sh
case "$1" in
  api)
    touch "$HOME/reading"
    left=200
    while ! test -e "$HOME/release" && [ "$left" -gt 0 ]; do sleep .1; left=$((left - 1)); done
    cat "$HOME/list" ;;
  session) cat "$HOME/export" ;;
esac
""")
    slow.chmod(0o700)
    t = Terminal(home, cwd=repo)
    try:
        t.expect(READY)
        screen = t.expect("Ready thread")
        t.keys("C-q", "e", "Down")
        t.expect("a archive")
        assert "Late thread" not in screen and (home / "reading").exists()
    finally:
        (home / "release").touch()
    both = t.expect("Late thread")
    assert both.index("Late thread") < both.index("Ready thread"), both
    t.keys("Enter")
    t.expect(READY)
    # READY was on screen before Enter too: the thread's agent starts a moment later
    for _ in range(100):
        if (home / "launched").exists(): break
        time.sleep(0.08)
    assert "saved" in (home / "launched").read_text()
    print("PASS  ready providers paint early and focus follows the same thread across late arrivals")


def hook_health(root: Path):
    home, repo = root / "home", root / "garden"
    repo.mkdir()
    for path in (".claude", ".codex", "config/opencode/plugins", ".pi/agent", ".agents/skills"):
        (home / path).mkdir(parents=True, exist_ok=True)
    plugin = home / "config/opencode/plugins/mallee-state.js"
    plugin.write_text("hand written\n")
    claude = home / ".claude/settings.json"
    claude.write_text('{"hooks":{"Stop":null}}')
    codex = home / ".codex/hooks.json"
    codex.write_text('{"private":"SECRET"}')
    def hooks(*args, ok=True):
        run = subprocess.run([BIN, "hooks", *args], cwd=repo, env=environment(home), capture_output=True, text=True)
        assert (run.returncode == 0) == ok and "SECRET" not in run.stdout + run.stderr, run
        return run.stdout if ok else run.stderr
    assert not (home / "config/mallee").exists()
    assert "blocked" in hooks("on", "--dry-run", ok=False)
    assert not (home / "config/mallee").exists()
    assert codex.read_text() == '{"private":"SECRET"}'
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/mallee-hooks", "Enter")
    screen = t.expect("Auto-install on")
    assert "Agent hooks" in screen and "current" in screen and "blocked" in screen and "SECRET" not in screen, screen
    t.keys("claude")
    t.expect("hooks.Stop", absent="codex")
    report = json.loads(hooks("status", "--json"))
    states = {e["agent"]: e["state"] for e in report["entries"]}
    assert states["claude"] == states["opencode"] == "blocked"
    assert states["codex"] == states["pi"] == "current"
    assert claude.read_text() == '{"hooks":{"Stop":null}}' and plugin.read_text() == "hand written\n"
    claude.write_text("{}")
    hooks("on", ok=False)
    t.click("refresh")
    t.expect("current   claude", absent="blocked")
    t.keys("Escape")
    t.expect(READY, absent="Agent hooks")
    t.keys("stay here", "C-q", ":", "agent hooks", "Enter")
    t.expect("Auto-install on")
    hooks("off", ok=False)
    assert json.loads(codex.read_text())["private"] == "SECRET" and plugin.read_text() == "hand written\n"
    assert not json.loads(hooks("--json"))["auto_install"]
    t.keys("Enter")
    t.expect("Auto-install off · 0/6 files current")
    t.keys("Escape")
    t.expect("stay here", absent="Agent hooks")
    print("PASS  hook status, filter, refresh, disabled marker and independent provider recovery")

def interrupted_layout(root: Path):
    home = root / "home"
    t = Terminal(home, cwd=root)
    t.expect(READY)
    t.keys("keep this draft")
    with subprocess.Popen([BIN, "layout", "test"], cwd=root, env=environment(home),
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True) as child:
        for _ in range(200):
            socket = next(Path("/tmp").glob(f"mallee-tui-{child.pid}-*/home/private.sock"), None)
            if socket and socket.is_socket(): break
            if child.poll() is not None: raise AssertionError(child.communicate())
            time.sleep(.05)
        else: raise AssertionError("The layout test did not start")
        folder = socket.parent.parent
        pids = [int(subprocess.check_output(["tmux", "-S", path, "display-message", "-p", "#{pid}"]))
                for path in (socket, folder / "mux")]
        child.terminate()
        log = child.communicate(timeout=8)[0]
        assert child.returncode == 143 and not folder.exists(), log
    for _ in range(80):
        if all(subprocess.run(["ps", "-p", str(pid)], capture_output=True).returncode == 1 for pid in pids): break
        time.sleep(.05)
    else: raise AssertionError("A disposable tmux server survived")
    t.expect("keep this draft")
    print("PASS  stopping a layout test closes its two servers and preserves the original terminal")


def inbox(root: Path):
    home = root / "home"
    config = home / "config/mallee"
    config.mkdir(parents=True)
    repos = [root / "apple", root / "berry"]
    (config / "projects").write_text("".join(f"{repo}\n" for repo in repos))
    # Two real ttys with deterministic prompts. Each records only the keys it receives.
    for repo in repos:
        subprocess.run(["git", "init", "-q", "-b", "main", repo], env=environment(home), check=True)
        # as claude's hook does: the question is named
        script = """tmux set-option -p -t "$TMUX_PANE" @mallee_permission "$0" \\; set-option -p -t "$TMUX_PANE" @mallee_state asks
printf 'Which %s suite?\\n ❯ 1. %s quick\\n   2. %s full\\n   3. Type something else\\n ↑/↓ to navigate · enter to select · esc to cancel\\n' "$0" "$0" "$0"
IFS= read -r answer
tmux set-option -pu -t "$TMUX_PANE" @mallee_state
printf '%s' "$answer" > selected
printf '\\033[2J\\033[HFinished\\n'
exec sleep 60"""
        subprocess.run(["tmux", "-S", str(home / "private.sock"), "-f", "/dev/null",
                        "new-session", "-d", "-s", repo.name, "-n", "claude", "-c", str(repo),
                        "/bin/sh", "-c", script, repo.name, ";", "set-option", "-p", "-t", repo.name,
                        "@mallee_worktree", str(repo)], env=environment(home), check=True)
    t = Terminal(home, cwd=repos[0])
    t.expect("⌃Z P projects")
    t.keys("C-l")
    t.expect("◆2")
    both = t.expect(" suite?")
    assert both.count(" suite?") == 1 and "claude asks" not in both, both
    first, other = repos if "apple full" in both else repos[::-1]
    # words of your own are typed there; a choice made after them is what goes
    time.sleep(1)
    t.click("something else")
    t.expect("Your own answer to claude")
    # a paste goes to the page, not to the message box behind it
    t.paste("2 of them")
    t.expect("› 2 of them")
    t.click(f"{first.name} full")
    t.expect(f"Send “{first.name} full”")
    time.sleep(.5)
    assert not (first / "selected").exists()
    t.keys("Enter")
    t.expect(f"{other.name} quick")
    assert (first / "selected").read_text() == "2" and not (other / "selected").exists()
    time.sleep(1)
    t.click(f"{other.name} quick")
    t.expect(f"Send “{other.name} quick”")
    t.keys("Enter")
    t.expect("Nothing waits on you")
    assert (other / "selected").read_text() == "1"
    print("PASS  Inbox across two projects, one question target, keyboard and mouse answers")


def create(root: Path):
    # A terminal-only install must switch checkouts without waiting for an absent agent.
    home, repo = root / "home", root / "shop"
    tools = home / "bin"
    tools.mkdir(parents=True)
    (tools / "tmux").symlink_to(shutil.which("tmux"))
    os.environ["PATH"] = f"{tools}:/usr/bin:/bin"
    repo.mkdir()

    def git(*args):
        return subprocess.check_output(["git", "-c", "user.name=Test", "-c", "user.email=test@example.org",
                                        *args], cwd=repo, env=environment(home), text=True).strip()

    git("init", "-q", "-b", "main")
    git("commit", "-qm", "base", "--allow-empty")
    git("switch", "-qc", "dev")
    git("commit", "-qm", "dev only", "--allow-empty")
    t = Terminal(home, cwd=repo)
    t.expect("⌃Z P projects")
    t.keys("private draft")
    t.keys("C-z")
    t.click("New worktree")
    t.expect("New worktree")
    t.paste("fix/a bc.1x\n")
    t.keys("Left", "Delete")
    screen = t.expect("shop.fix-a-bc-1")
    assert "fix/a-bc.1" in screen and "private draft" not in screen, screen
    t.click("Esc cancel")
    assert "fix/a-bc" not in t.expect("private draft")
    t.keys("C-u", "/worktree", "Enter")
    t.expect("New worktree")
    t.keys("dev", "Enter")
    assert "dev" in t.expect("Already checked out")
    t.keys("C-u", "fix/v1.2")
    t.expect("shop.fix-v1-2")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "10")
    screen = t.expect("…/shop.fix-v1-2")
    assert "main" in screen and "Enter create" in screen and "Local" in screen, screen
    t.keys("Down", "Right")
    t.expect("‹ dev ›")
    t.click("Enter create")
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    t.expect("⌃Z P projects")
    assert git("rev-parse", "fix/v1.2") == git("rev-parse", "dev")
    assert t.tmux("display-message", "-pt", t.target, "#{pane_current_path}").strip() == str(root / "shop.fix-v1-2")
    t.keys("C-z", "w")
    t.expect("n new worktree")
    t.keys("n")
    t.expect("New branch from fix/v1.2")
    t.paste("quick fix")
    t.expect("shop.quick-fix")
    t.keys("Escape")
    t.expect("n new worktree")
    t.keys("Escape")
    t.expect("f forget")
    t.keys("Escape")
    t.expect("⌃Z P projects")
    assert not (root / "shop.quick-fix").exists()
    print("PASS  worktree form, draft isolation, retry, narrow terminal, chosen base, switch and cancel")

    t.keys("/worktree try-shell", "Enter")
    t.expect("shop.try-shell")
    t.keys("Up", "Left", "Down")
    t.expect("Command")
    t.paste("pwd > marker; echo local-$((2+3));")
    t.expect("pwd > marker;")
    t.keys("Enter")
    t.expect("local-5")
    target = root / "shop.try-shell"
    assert (target / "marker").read_text().strip() == str(target)
    assert git("rev-parse", "try-shell") == git("rev-parse", "main")
    assert not (repo / "marker").exists() and not (root / "shop.fix-v1-2/marker").exists()
    assert len(t.tmux("list-windows", "-t", t.target).splitlines()) == 2
    t.keys("exit", "Enter")
    t.expect("⌃Z P projects")
    print("PASS  first shell command in the new checkout, separate tmux servers, original window retained")

    agent = tools / "claude"
    agent.write_text("#!/bin/sh\necho '? for shortcuts'\nwhile IFS= read -r line; do echo \"$line\" >> received; done\n")
    agent.chmod(0o700)
    t = Terminal(home, "agent", cwd=repo)
    t.expect("⌃Z P projects")
    t.keys("/worktree assist", "Enter")
    t.expect("shop.assist")
    t.keys("Up", "Right", "Down")
    t.expect("Task")
    task = "check 'login' here; stay safe"
    t.paste(task)
    t.expect(task)
    t.keys("Up", "Left", "Left", "Down")
    assert task not in t.expect("Command")
    t.keys("Up", "Right", "Right", "Down")
    assert task in t.expect("Task")
    t.keys("Enter")
    received = root / "shop.assist/received"
    for _ in range(150):
        if received.exists() and received.stat().st_size:
            break
        time.sleep(0.08)
    assert received.read_text().splitlines() == [task] and not (repo / "received").exists()
    print("PASS  agent task survives changing launch type and reaches only the new worktree")

    # The new checkout runs inside the agent server. The original window runs on the host.
    def native_screen(click=False):
        t.keys("C-z", "o")
        t.expect("? for shortcuts")
        if click:
            t.click("Back to Mallee")
        else:
            t.tmux("send-keys", "-t", t.target, "-H", "1c")
        t.expect("⌃Z P projects")
    native_screen(click=True)
    t.tmux("select-window", "-t", "agent:^")
    t.expect("⌃Z P projects")
    t.keys("second checkout")
    t.click("Enter Send")
    for _ in range(100):
        if (repo / "received").exists():
            break
        time.sleep(0.08)
    assert (repo / "received").read_text().splitlines() == ["second checkout"]
    native_screen()
    assert received.read_text().splitlines() == [task]
    print("PASS  native agent screen and back in both the host and nested tmux sessions")

    # ⌃Z o shows it whole, as above; beside the chat it is in ⌃K
    t.keys("C-k", "terminal in a split")
    t.expect("Agent terminal in a split")
    t.keys("Enter")
    t.expect("Open in Chat")
    assert "second checkout" in t.expect("? for shortcuts")
    assert len(t.tmux("list-panes", "-t", t.target).splitlines()) == 2
    t.click("Open in Chat")
    t.expect("⌃Z P projects")
    assert len(t.tmux("list-panes", "-t", t.target).splitlines()) == 1
    assert (repo / "received").read_text().splitlines() == ["second checkout"]
    print("PASS  open the same agent alongside chat, then close just its terminal view")

    # Identical pane numbers on two servers must not share mallee show requests.
    for server in (root / "mux", home / "private.sock"):
        subprocess.run([BIN, "show", "file", server.name], cwd=repo, check=True, capture_output=True,
                       env={**environment(home), "TMUX_PANE": "%9999", "MALLEE_MUX_TMUX_SOCKET": str(server)})
    pending = home / ".cache/mallee/show"
    assert {p.read_text() for p in pending.iterdir()} == {"file\nmux", "file\nprivate.sock"}
    print("PASS  each tmux server has its own display requests")

    # Run both ends locally. The fake SSH transport has its own home and tmux socket.
    lab = root / "lab"
    for user in (home, lab):
        checkout = user / "some project"
        checkout.mkdir(parents=True)
        git("clone", "-q", "--branch", "main", str(repo), str(checkout))
        prefix = "team/" if user == home else "remote/"
        subprocess.run([BIN, "worktree", "prefix", prefix], cwd=checkout, env=environment(user), check=True)
    machines = home / "config/mallee/runtimes.json"
    machines.parent.mkdir(exist_ok=True)
    machines.write_text('[{"name":"lab","ssh":"lab.invalid"}]')
    (tools / "mallee").symlink_to(BIN)
    ssh = tools / "ssh"
    ssh.write_text("""#!/bin/sh
set -eu
while test "$#" -gt 0 && test "$1" != lab.invalid; do shift; done
shift
if test "$1" = "--"; then shift; fi
unset TMUX TMUX_PANE
export HOME="$(cd "$HOME/../lab" && pwd)"
export XDG_CONFIG_HOME="$HOME/config" XDG_DATA_HOME="$HOME/data"
export MALLEE_START=here MALLEE_MUX_TMUX_SOCKET="$HOME/private.sock" TMUX_TMPDIR="$HOME" HISTFILE=/dev/null
cd "$HOME"
exec /bin/sh -c "$*"
""")
    ssh.chmod(0o700)
    t = Terminal(home, "remote", cwd=home / "some project")
    t.expect("⌃Z P projects")
    t.keys("/worktree feat/v1.2", "Enter")
    t.expect("New worktree")
    t.expect("Git branch · team/feat/v1.2")
    t.keys("Down", "Down", "Right", "Down", "Down")
    assert "lab" in t.expect("~/some project.feat-v1-2")
    t.paste("pwd > marker; echo hosted-$((12+23))")
    t.expect("pwd > marker")
    t.keys("Enter")
    t.expect("hosted-35")
    target = lab / "some project.feat-v1-2"
    assert (target / "marker").read_text().strip() == str(target)
    assert git("-C", str(target), "branch", "--show-current") == "team/feat/v1.2"
    assert subprocess.check_output([BIN, "worktree", "prefix"], cwd=target, env=environment(lab), text=True).strip() == "remote/"
    assert not (home / target.name).exists()
    t.keys("exit", "Enter")
    t.expect("⌃Z P projects")
    print("PASS  remote worktree, home-relative path, shell and private tmux attachment over simulated SSH")


def sidebar_mouse(root: Path):
    home = root / "home"
    home.mkdir()
    repo = root / "grove"
    repo.mkdir()
    feature = root / "grove.feature"
    for args in (["init", "-q", "-b", "main"], ["commit", "-qm", "base", "--allow-empty"],
                 ["worktree", "add", "-q", "-b", "feature", str(feature)]):
        subprocess.run(["git", "-c", "user.email=test@example.org", "-c", "user.name=Test", *args],
                       env=environment(home), cwd=repo, check=True)
    # Rapid re-execs must not start external model discovery in the fixture.
    cache = home / ".cache/mallee/driver"
    cache.mkdir(parents=True)
    for provider in ("opencode", "agy", "pi", "grok"):
        (cache / f"models-{provider}.json").write_text("[]")
    # Replace the executable while this session is live, just like an atomic upgrade.
    staged = home / "mallee"
    shutil.copy2(BIN, staged)
    t = Terminal(home, cwd=repo, binary=str(staged))

    def active(path):
        for _ in range(100):
            if t.tmux("display-message", "-pt", t.target, "#{pane_current_path}").strip() == str(path):
                return
            time.sleep(.05)
        raise AssertionError(t.tmux("capture-pane", "-pt", t.target))

    t.tmux("resize-window", "-t", t.target, "-x", "180", "-y", "32")
    top = t.expect("⌃Z W trees").splitlines()[0]
    assert top.startswith(" ⌃Z P projects") and "│  ✳ New thread" in top, top
    ansi = t.tmux("capture-pane", "-pe", "-t", t.target).splitlines()[0].split("│")[0]
    assert "projects" in ansi and "trees" in ansi and "\033[1m" not in ansi, ansi
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    t.expect(READY)   # cut off until Mallee itself has the new size; a resize puts ⌃Z's menu away
    os.replace(shutil.copy2(BIN, home / "upgrade"), staged)
    t.keys("keep my draft")
    # under the tab line only its rule: the menu row is gone, and everything in it is a key or a click away
    screen = t.expect("keep my draft")
    assert "More" not in screen and set(screen.splitlines()[1]) <= set("─━│┼ "), screen
    t.keys("C-z")
    t.expect("Projects & tools")
    menu = t.expect("Keyboard shortcuts")   # its last row: all of it is painted
    for label in ("Switch worktree", "New worktree", "Right sidebar", "Review changes", "Inbox", "Agents, board, memory", "Jobs and servers",
                  "Popups", "Open in the browser", "Agent terminal", "Shell", "Agent commands", "Switch to Chat" if CANVAS else "Switch to Canvas", "Commands", "Layout", "Keyboard shortcuts"):
        assert label in menu, (label, menu)
    t.keys("Escape")
    t.expect("keep my draft", absent="Projects & tools")
    t.click("+")
    t.expect("a command, a thread or a file")
    t.keys("Escape")
    t.expect("keep my draft", absent="a command, a thread or a file")
    t.keys("C-u", "C-z")
    t.click("Hide sidebar")
    t.expect("⌃Z E sidebar", absent="PROJECTS")
    t.keys("C-z")
    t.click("Show sidebar")
    assert "    New thread" in t.expect("PROJECTS")
    t.click("▾ grove")
    t.expect("▸ grove", absent="    New thread")
    t.keys("Space")
    t.expect("▾ grove")
    subprocess.run([BIN, "layout", "set", "sidebar", "right"], cwd=repo, env=environment(home), check=True, capture_output=True)
    right = t.expect("Layout reloaded")
    assert next(line for line in right.splitlines() if "▾ grove" in line).index("▾ grove") > 75
    t.click("▾ grove")
    t.expect("▸ grove")
    t.keys("C-q", "e", "l")
    t.expect("▾ grove")
    def switch(name, path):
        t.keys("C-q", "e", "w")
        t.expect("Show one worktree   grove ")
        t.expect("No agents")
        t.keys(name, ".", "o")
        active(path)
        t.expect(head(path.name, name))   # the folder changes before the mallee there reads keys
    for _ in range(4):
        switch("feature", feature)
        switch("main", repo)
    t.expect("⌃Q B hide")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "12")
    t.expect("⌃Z E sidebar")   # drawn narrow, or the key would hide the wide one
    t.keys("C-z", "b")
    t.expect("Esc back")
    t.keys("w", "feature", ".", "o")
    active(feature)
    t.expect(READY)
    t.keys("C-z", "b")
    t.click("▾ grove")
    t.expect("▸ grove")
    t.click("▸ grove")
    switch("main", repo)
    t.expect(READY)
    t.keys("C-z", "$")
    for _ in range(80):
        if len(t.tmux("list-panes", "-t", t.target).splitlines()) == 2:
            break
        time.sleep(.05)
    else:
        raise AssertionError("Shell did not split the checkout")
    t.tmux("resize-window", "-t", t.target, "-x", "240", "-y", "36")
    original = t.tmux("list-panes", "-t", t.target, "-F", "#{pane_id}").splitlines()[0]
    t.tmux("select-pane", "-t", original)
    switch("feature", feature)
    switch("main", repo)
    assert t.tmux("display-message", "-pt", t.target, "#{pane_id}").strip() == original
    assert len(t.tmux("list-windows", "-t", t.target).splitlines()) == 2
    print("PASS  no menu row, its items in ⌃Z, sidebar mouse and keyboard, return to main, narrow drawer")


def checkout_branch(root: Path):
    home, repo, linked = root / "home", root / "project", root / "linked"
    config = home / "config/mallee"
    config.mkdir(parents=True)
    (config / "tui.toml").write_text("mode='canvas'\n")
    env = environment(home)
    def git(*args, cwd=linked):
        return subprocess.check_output(["git", "-c", "user.name=t", "-c", "user.email=t@t", *args],
                                       cwd=cwd, env=env, text=True).strip()
    git("init", "-q", "-b", "main", str(repo), cwd=root)
    git("commit", "-qm", "base", "--allow-empty", cwd=repo)
    git("worktree", "add", "-q", "-b", "first", str(linked), cwd=repo)
    t = Terminal(home, cwd=linked)
    t.expect("⑂ linked first ▾")
    t.keys("unsent draft", "C-z", "s", "n", "second", "Enter", "Escape")
    screen = t.expect("⑂ linked second ▾", absent="Branch stack")
    assert git("branch", "--show-current") == "second"
    assert "⑂ linked second ▾" in screen.splitlines()[0] and "unsent draft" in screen, screen
    git("checkout", "-q", "first")
    t.keys("C-q", "e")  # refresh worktrees after a checkout made outside Mallee
    t.expect("⑂ linked first ▾")
    assert git("branch", "--show-current", cwd=repo) == "main"
    print("PASS  header follows stack and external checkouts in the active worktree")


def branch_stack(root: Path):
    import re
    from tui_terminal import prepare
    home, repo, config, agent = prepare(root)
    agent.write_text("#!/bin/sh\necho '? for shortcuts'\nexec sleep 90\n")
    agent.chmod(0o700)
    (config / "hooks-off").touch()
    (config / "tui.toml").write_text("mode='canvas'\n")
    history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(repo))
    history.mkdir(parents=True)
    (history / "parent.jsonl").write_text(json.dumps(dict(type="user", cwd=str(repo), message=dict(content="Original message"))) + "\n")

    def run(*args):
        return subprocess.check_output(args, cwd=repo, env=environment(home), text=True).strip()
    def record(name):
        (repo / (name + ".txt")).write_text(name + "\n")
        run("git", "add", name + ".txt")
        run("git", "commit", "-qm", name)
    assert "i insert" in run(BIN, "stack", "--help")  # also outside a checkout
    run("git", "init", "-q", "-b", "main")
    run("git", "config", "user.name", "Test")
    run("git", "config", "user.email", "test@example.org")
    record("base")
    for branch in ("first", "second"):
        run(BIN, "stack", "new", branch)
        record(branch)
    t = Terminal(home, cwd=repo)
    t.click("Original message")
    t.keys("keep this", "C-j", "unsent", "C-z", "s")
    screen = t.expect("p copy PRs", absent="unsent")
    assert screen.lstrip().startswith("Branch stack") and "Original message" not in screen and "Open Terminal" not in screen, screen
    t.click("n new layer")
    t.expect("New on second")
    t.paste("third")
    t.keys("Enter")
    t.expect("› ● 4 third")
    record("third")
    t.keys("Up", "Up")
    screen = t.expect("›   2 first")
    assert "Checked out  third" in screen and "● 4 third" in screen, screen
    t.keys("Enter")
    t.expect("› ● 2 first")
    t.click("i insert")
    t.expect("Insert after first")
    t.keys("inserted", "Enter")
    t.expect("› ● 3 inserted")
    record("inserted")
    t.click("Esc back")
    assert "keep this" in t.expect("unsent") and "⑂ garden inserted ▾" in t.expect("PROJECTS")
    t.keys("C-z", "s")
    screen = t.expect("needs restack")
    for number, pair in enumerate(("main Base", "first main", "inserted first", "second inserted", "third second"), 1):
        assert f"{number} {pair}" in " ".join(screen.split()), screen
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "12")
    t.expect("! second needs restack")
    t.click("r restack")
    t.expect("restacked", absent="needs restack")
    assert run("git", "branch", "--show-current") == "inserted"
    run("git", "merge-base", "--is-ancestor", "inserted", "third")
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    t.expect("p copy PRs")
    t.keys("v")
    assert "first..inserted" in t.expect("1 file")
    t.keys("Enter")
    t.expect("inserted.txt")
    t.keys("Escape", "Escape")
    t.expect("unsent", absent="first..inserted")

    # A sibling shares the base, but it belongs to a different PR series.
    run(BIN, "stack", "go", "main")
    run(BIN, "stack", "new", "other")
    record("other")
    assert "● 6 other on main · checked out" in run(BIN, "stack")
    assert [row["branch"] for row in json.loads(run(BIN, "stack", "--json"))] == ["other"]
    t.keys("C-z", "s")
    t.expect("› ● 6 other")
    t.keys("p")
    screen = t.expect("--head 'other'")
    assert "1 command" in screen and "--head 'first'" not in screen, screen
    t.keys("Escape")
    t.expect("p copy PRs")
    t.tmux("resize-window", "-t", t.target, "-x", "32", "-y", "9")
    t.keys("Home")
    t.expect("›   1 main", absent="6 other")
    t.keys("NPage", "End")
    t.expect("› ● 6 other", absent="1 main")
    t.keys("Escape")
    t.expect(READY, absent="Branch stack")
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    t.expect("⌃Z W trees")
    t.keys("C-z", "s")
    screen = t.expect("› ● 6 other")
    assert "1 main" in screen, screen
    print("PASS  separate Stack page, selection vs checkout, creation, insertion, restack, review and draft")


def places(root: Path):
    home = root / "home"
    config = home / "config/mallee"
    config.mkdir(parents=True)
    (config / "places.toml").write_text('names = ["Sydney", "Perth"]')
    repo = root / "shop"
    repo.mkdir()
    def run(*args):
        return subprocess.check_output(args, cwd=repo, env=environment(home), text=True).strip()
    run("git", "init", "-q", "-b", "main")
    run("git", "-c", "user.email=test@example.org", "-c", "user.name=Test", "commit", "-qm", "base", "--allow-empty")
    run(BIN, "worktree", "prefix", "team/")
    run(BIN, "stack", "new", "cart", "--worktree")
    assert str(config / "places.toml") in run(BIN, "worktree", "--help")
    before = run("git", "worktree", "list", "--porcelain")
    run(BIN, "worktree", "rename", "sydney", "Bag UI")
    cart = next(w for w in json.loads(run(BIN, "worktrees", "--json")) if w["name"] == "sydney")
    assert cart["label"] == "Bag UI" and cart["branch"] == "team/cart"
    t = Terminal(home, cwd=repo)
    # (before it reads the keys the terminal takes ⌃Q for itself, and e and w are words)
    t.expect(READY)
    def place(name):
        t.keys("C-q", "e", "w")
        screen = t.expect(name)
        t.keys("Escape")
        t.expect("PROJECTS", absent="Show one worktree")
        t.keys("Tab")
        t.expect("⌃Q B hide")
        return screen
    assert "team/cart" in next(line for line in place("Bag UI").splitlines() if "Bag UI" in line)
    t.keys("C-z", "w")
    t.expect("Bag UI   team/cart")
    t.keys("q")
    place("Bag UI")
    run(BIN, "worktree", "rename", "sydney", "Client checkout review")
    place("Client checkou")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "12")
    t.keys("C-w")
    t.expect("review  team/cart")
    t.keys("Escape")
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "32")
    run(BIN, "worktree", "rename", "sydney", "--clear")
    assert before == run("git", "worktree", "list", "--porcelain")
    place("team/cart")
    t.keys("keep draft", "C-q", "f")
    # what is in hand is there: it stays, words and all
    assert "keep draft" in t.expect("New thread in main")
    t.keys("C-q", "f")
    t.expect("    New thread", absent="New thread in")
    t.expect("keep draft")
    time.sleep(.15)
    t.keys("C-u", "C-q", "b")
    assert "PROJECTS" not in t.expect("⌃Q B sidebar")
    t.keys("C-q", "e")
    t.expect("w trees")
    t.keys("q")
    t.expect("⌃Q B sidebar")
    t.keys("C-z")
    t.click("Show sidebar")
    t.expect("w trees")
    t.keys("Escape")
    t.expect("⌃Q B hide")
    t.keys("unsent draft")
    t.keys("C-z", "s")
    screen = t.expect("p copy PRs", absent="unsent draft")
    assert "2 branches · base first" in screen and "› ● 1 main" in screen and "team/cart" in screen and "sydney" in screen, screen
    t.keys("Escape")
    t.expect("unsent draft")
    t.keys("C-u", "C-z", "n")
    t.expect("shop.perth")
    t.keys("checkout", "Enter")
    t.expect(head("perth", "team/checkout"))
    t.expect("⌃Q B hide")
    place("team/cart")
    assert (root / "shop.perth/.git").exists()
    t.keys("C-q", "e", "w")
    t.expect("Show one worktree")
    t.keys("cart", ".", "o")
    t.expect(head("sydney", "team/cart"))
    t.keys("C-z", "s")
    screen = t.expect("p copy PRs")
    assert "2 branches · base first" in screen and "› ● 2 team/cart" in screen and "1 main" in screen, screen
    assert run(BIN, "worktree", "new", "third") == str(root / "shop.sydney-2")
    t.keys("Escape")
    for layer in ("api", "form", "tests", "docs"):
        subprocess.run([BIN, "stack", "new", layer], cwd=root / "shop.sydney", env=environment(home), check=True)
    t.tmux("kill-session", "-t", t.target)
    t = Terminal(home, cwd=root / "shop.sydney")
    screen = t.expect("PROJECTS")
    assert "team/tests" not in screen and "team/form" not in screen
    t.keys("C-z", "s")
    screen = t.expect("› ● 6 team/docs")
    assert "team/tests" in screen and "team/form" in screen, screen
    print("PASS  Mallee place previews, prefixed branches, stack page, draft and sidebar")


def servers(root: Path, name: str):
    from http.client import HTTPConnection
    home = root / "home"
    (home / "bin").mkdir(parents=True)
    (home / "bin/mallee").symlink_to(BIN)
    repo = root / "garden"
    repo.mkdir()
    subprocess.run(["git", "init", "-q", "-b", "main"], cwd=repo, env=environment(home), check=True)
    subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.org",
                    "commit", "-qm", "base", "--allow-empty"], cwd=repo, env=environment(home), check=True)
    (repo / "index.html").write_text("alive")
    (repo / "server.py").write_text("""from http.server import HTTPServer, SimpleHTTPRequestHandler
from pathlib import Path
s = HTTPServer(('127.0.0.1', 0), SimpleHTTPRequestHandler)
Path('port').write_text(str(s.server_port))
print('garden listening', flush=True)
s.serve_forever()
""")
    agent = home / "bin" / name
    agent.write_text("""#!/bin/sh
mallee memory context >instructions
mallee run web -- python3 server.py >result 2>&1 && touch started
""")
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/agent " + name, "Enter", "start web", "Enter")
    for _ in range(100):
        if (repo / "port").exists() and (repo / "started").exists(): break
        time.sleep(.08)
    assert (repo / "started").exists() and (repo / "port").exists(), (repo / "result").read_text()
    assert "mallee run web" in (repo / "instructions").read_text()
    def probe():
        conn = HTTPConnection("127.0.0.1", int((repo / "port").read_text()), timeout=3)
        conn.request("GET", "/")
        assert conn.getresponse().read() == b"alive"
        conn.close()
    t.tmux("kill-session", "-t", t.target)
    probe()
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    # not in the sidebar: the status line says it runs, and a click there lists the jobs
    screen = t.expect("web running")
    assert "web running" in screen.splitlines()[-1] and "▸ web" not in screen, screen
    t.click("web running")
    t.expect("Jobs · mallee run")
    t.keys("Escape")
    t.expect(READY, absent="Jobs · mallee run")
    t.keys("C-z")
    t.expect("Projects & tools · ⌃Z")
    t.click("Jobs and servers")
    t.expect("Jobs · mallee run")
    t.expect("web running")
    # Open shows the job's tab with its live screen; Enter there puts its terminal in front.
    if name == "claude":
        t.click("web running")
    else:
        t.keys("Enter")
    t.expect("web · job · running")
    t.expect("garden listening")
    probe()
    t.expect("GET / HTTP")
    t.keys("Enter")
    t.expect("Back to Mallee")
    t.click("F12")
    t.expect("web · job · running")
    probe()
    # s in the job's tab stops this run of it (its id passed), and a run that replaced it is refused that id
    run = json.loads(subprocess.run([BIN, "jobs", "--json"], cwd=repo, env=environment(home), check=True, capture_output=True, text=True).stdout)[0]["id"]
    t.keys("s")
    t.expect("KeyboardInterrupt")
    subprocess.run([BIN, "run", "web", "--", "sleep", "30"], cwd=repo, env=environment(home), check=True, capture_output=True)
    replaced = subprocess.run([BIN, "jobs", "--run-id", run, "stop", "web"], cwd=repo, env=environment(home), capture_output=True, text=True)
    assert replaced.returncode != 0 and "was replaced" in replaced.stderr, replaced
    t.keys("q")
    t.expect(READY, absent="This job was cleared")
    t.keys("C-z")
    t.expect("Projects & tools")
    t.keys("j")
    t.expect("web running")
    t.keys("Escape")
    t.expect(READY, absent="Jobs · mallee run")
    t.keys("C-z")
    t.click("Review changes")
    t.expect("working tree")
    print(f"PASS  managed server survives {name} and TUI exit, live preview, attach, detach, stop")


def agent_menu(root: Path, name: str, command: str, prompt: str):
    home = root / "home"
    (home / "bin").mkdir(parents=True)
    repo = root / "grove"
    repo.mkdir()
    agent = home / "bin" / name
    agent.write_text(f"""#!/usr/bin/env python3
import os, tty
from pathlib import Path
tty.setraw(0)
def show(text):
    os.write(1, ("\\033[2J\\033[H" + text.replace("\\n", "\\r\\n")).encode())
def menu(i):
    rows = ["Manage permissions", "Reconnect extension", "Turn off by default"]
    show("  Claude in Chrome\\n  Status: not enabled in this session\\n  Extension: installed\\n  By default: on\\n\\n" +
         "".join(("  ❯ " if k == i else "    ") + s + "\\n" for k,s in enumerate(rows)) +
         "\\n  ↑/↓ to navigate · enter to select · esc to close")
i = 0
show("? for shortcuts\\n{prompt} ")
while True:
    b = os.read(0, 64)
    with Path("keys").open("ab") as f: f.write(b)
    if b == b"m": menu(i)
    elif b == b"\\x1b[B": i += 1; menu(i)
    elif b == b"\\x1b[A": i -= 1; menu(i)
    elif b == b"\\x1b": show("? for shortcuts\\n{prompt} ")
    elif b == b"\\r": Path("selected").write_text(str(i)); menu(i)
    else: os.write(1,b)
""")
    agent.chmod(0o700)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/agent " + name, "Enter")
    t.keys("/" + command)
    t.expect(name + " · terminal")
    t.keys("Enter")
    t.expect("Back to Mallee")
    t.expect(prompt + " /" + command)
    assert (repo / "keys").read_bytes() == ("/" + command).encode()
    if name == "claude":
        t.keys("m")
        t.expect("Manage permissions")
        t.click("Back to Mallee")
        t.click("Answer in Terminal")
        t.expect("Manage permissions")
        t.click("Back to Mallee")
        t.expect("Answer in Terminal")
        time.sleep(1)  # (a choice counts once the question has stood there for 0.7 s)
        t.click("Reconnect extension")
        # (there a moment before anything is in it)
        chosen = lambda: (repo / "selected").exists() and (repo / "selected").read_text()
        for _ in range(60):
            if chosen(): break
            time.sleep(.1)
        assert chosen() == "1", (chosen(), (repo / "keys").read_bytes())
        t.expect("Answer in Terminal")
        t.keys("Escape")
        t.expect(READY)
        # pressed while "Reconnect extension" may still be on its way: held, then sent
        for _ in range(60):
            if (repo / "keys").read_bytes().endswith(b"\x1b"): break
            time.sleep(.1)
        assert (repo / "keys").read_bytes().endswith(b"\x1b"), (repo / "keys").read_bytes()
    else:
        t.click("Back to Mallee")
        t.expect(READY)
        t.keys("C-z")
        t.click("Agent commands")
        t.expect("Back to Mallee")
        assert (repo / "keys").read_bytes() == ("/" + command).encode()
    print("PASS ", name, "native picker, input and menu routing")


def sidebar_menus(root: Path):
    """`.` a thread's menu: into a new section, muted, hidden until it replies; `o` the list options."""
    import re
    home, repo = root / "home", root / "orchard"
    repo.mkdir(parents=True)
    history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(repo))
    history.mkdir(parents=True)
    for sid, asked in (("s-ready", "Ready thread"), ("s-other", "Other thread")):
        (history / f"{sid}.jsonl").write_text(json.dumps(dict(type="user", cwd=str(repo), sessionId=sid, message=dict(content=asked))) + "\n")
    kept = home / "config/mallee"
    kept.mkdir(parents=True)
    (kept / "sidebar").write_text("place\tevery\n")
    t = Terminal(home, cwd=repo)
    t.tmux("resize-window", "-t", t.target, "-x", "176", "-y", "40")
    t.expect("Ready thread")
    t.expect("Other thread")
    t.keys("C-q", "e", "Down", ".")
    t.expect("Add to section")
    assert "Delete…" in t.expect("Hide")
    t.keys("s")
    t.expect("New section…")
    t.keys("Enter", "Release", "Enter")
    screen = t.expect("Release", absent="New section")
    assert screen.index("Release") < screen.index("Today"), screen
    assert (kept / "sections").read_text().endswith("\tRelease\n")
    t.keys(".", "m")
    t.expect("· muted")
    assert (kept / "muted").read_text().strip()
    t.keys(".", "h")
    t.expect("Until it replies")
    t.keys("Enter")
    t.expect("Hidden")
    assert (kept / "hidden").read_text().strip()
    # Delete… asks first, and Esc keeps it. The hidden row went: the cursor lands on the project.
    t.keys("Down", ".", "d")
    t.expect("keep it")
    t.keys("Escape")
    t.expect("orchard", absent="keep it")
    assert {f.name for f in history.glob("*.jsonl")} == {"s-ready.jsonl", "s-other.jsonl"}
    # K takes a section past the one above it, threads between them or not.
    (kept / "hidden").write_text("")
    (kept / "sections").write_text("s-ready\tRelease\ns-other\tPhone\n")
    screen = t.expect("Phone", absent="Hidden")
    assert screen.index("Release") < screen.index("Phone"), screen
    to(t, "Phone")
    t.keys("K")
    for _ in range(40):
        screen = t.expect("Release")
        if screen.index("Phone") < screen.index("Release"): break
        time.sleep(.1)
    else: raise AssertionError(screen)
    t.keys("o")
    t.expect("Mark all read")
    assert "Last activity" in t.expect("Sub count when folded")
    t.keys("Down", "Down", "Down", "Down", "Down", "Enter")
    t.expect("THREADS")
    assert "group\tnone" in (kept / "sidebar").read_text()
    t.keys("o")
    t.expect("THREADS", absent="Mark all read")
    print("PASS  sidebar thread menu (section, mute, hide, delete asks) and list options")


def to(t, label, cursor="›"):
    """The sidebar's cursor on a row, from the top."""
    t.keys("g")
    for _ in range(40):
        time.sleep(.15)
        if any(cursor in line[:2] and label in line for line in t.expect("Machines").splitlines()): return
        t.keys("Down")
    raise AssertionError("the cursor never came to " + label + "\n" + t.expect("Machines"))


def wheel(t, label):
    """The wheel turned down over a row."""
    y = next(y for y, line in enumerate(t.expect(label).splitlines(), 1) if label in line)
    t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in f"\033[<65;12;{y}M".encode()))
    time.sleep(.2)


def private(home, *args):
    return subprocess.run(["tmux", "-S", str(home / "private.sock"), "-f", "/dev/null", *args], env=environment(home),
                          check=True, capture_output=True, text=True).stdout.strip()


def pane_of(home, cwd, state, **tags):
    """An agent's pane, as mallee labels one, that only sleeps."""
    # (it says which thread it shows, as a real agent does: a delete is refused beside one that doesn't)
    new = ["new-window", "-dP", "-t", "agents:"] if (home / "private.sock").exists() else ["new-session", "-dP", "-s", "agents"]
    pane = private(home, *new, "-F", "#{pane_id}", "-c", str(cwd), "-n", "work", "sleep", "600")
    for key, value in {"started": "1", "agent": "claude", "state": state, "session": "s-said-%d" % time.time_ns(), **tags}.items():
        private(home, "set-option", "-p", "-t", pane, "@mallee_" + key, value)
    private(home, "set-option", "-p", "-t", pane, "remain-on-exit", "on")
    return pane


def exits(home, *panes):
    """Their agents gone, the panes left as mallee leaves them."""
    for pane in panes:
        os.kill(int(private(home, "display-message", "-pt", pane, "#{pane_pid}")), signal.SIGTERM)
    for _ in range(60):
        if all(private(home, "display-message", "-pt", pane, "#{pane_dead}") == "1" for pane in panes): return
        time.sleep(.05)
    raise AssertionError("an agent lived on")


def mouse(t, button, label):
    y, line = next((y, line) for y, line in enumerate(t.expect(label).splitlines(), 1) if label in line)
    x = line.index(label) + 2
    t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in f"\033[<{button};{x};{y}M\033[<{button};{x};{y}m".encode()))


def live(home):
    return set(private(home, "list-panes", "-a", "-F", "#{pane_id}").split())


def threads(home, repo, *said):
    """Claude threads of a project, the first the most recent; each (id, words, seconds ago)."""
    import re
    history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(repo))
    history.mkdir(parents=True)
    for sid, words, ago in said:
        file = history / f"{sid}.jsonl"
        file.write_text(json.dumps(dict(type="user", cwd=str(repo), sessionId=sid, message=dict(content=words))) + "\n")
        os.utime(file, (time.time() - ago,) * 2)
    return history


def sidebar_agents(root: Path):
    """Delete… stops the agents it named and no others; a thread waiting on you is not hidden."""
    home, repo = root / "home", root / "orchard"
    repo.mkdir(parents=True)
    history = threads(home, repo, ("s-other", "Other thread", 0), ("s-doomed", "Doomed thread", 60), ("s-waits", "Waiting thread", 120))
    other = pane_of(home, repo, "done", session="s-other")
    auth = pane_of(home, repo, "busy", name="fix-auth", parent=other)
    kept = {other, auth, pane_of(home, repo, "asks", session="s-waits")}
    doomed = pane_of(home, repo, "done", session="s-doomed")
    tests = pane_of(home, repo, "busy", name="relay-tests", parent=doomed)
    gone = {doomed, tests, pane_of(home, repo, "done", name="relay-docs", parent=tests)}
    alive = lambda: live(home)

    t = Terminal(home, cwd=repo)
    for name in ("Other thread", "Doomed thread", "Waiting thread", "fix-auth", "relay-tests", "relay-docs"):
        t.expect(name)
    t.keys("C-q", "e")
    to(t, "Waiting thread")
    t.keys(".", "h")
    screen = t.expect("waiting on you")
    assert "Until it replies" not in screen and "Hidden" not in screen, screen
    assert not (home / "config/mallee/hidden").exists()

    # Rename names the thread its menu was opened on, wherever the wheel is turned meanwhile.
    to(t, "Other thread")
    t.keys(".", "r")
    t.expect("Enter keep")
    wheel(t, "Doomed thread")
    t.keys(" two", "Enter")
    t.expect("Other thread two", absent="Enter keep")
    assert (home / "config/mallee/names").read_text() == "s-other\tOther thread two\n"
    # → and l go into a submenu, and never run Stop or Delete….
    to(t, "fix-auth")
    t.keys(".")
    t.expect("Stop")
    for key in ("Down", "Down", "Right", "l", "Down", "Right", "l"): t.keys(key)
    time.sleep(.4)
    assert "keep it" not in t.expect("Delete…") and auth in alive()
    t.keys("r", "-2", "Enter")
    t.expect("fix-auth-2", absent="Enter keep")
    assert private(home, "display-message", "-pt", auth, "#{@mallee_name}") == "fix-auth-2"

    # Its own agent running, Delete only says to stop it; once it has exited, its subs are named.
    to(t, "Doomed thread")
    t.keys(".", "d")
    t.expect("its agent is running: stop it first", absent="keep it")
    assert kept | gone <= alive() and (history / "s-doomed.jsonl").exists()
    exits(home, doomed)
    t.keys(".", "d")
    screen = t.expect("keep it")
    assert "Delete “Doomed thread”?" in screen and "Stops 2 running subs (relay-tests, relay-docs)" in screen, screen
    # A sub begun since was not named: asked again, with nothing stopped. The wheel changes nothing.
    late = pane_of(home, repo, "busy", name="late-sub", parent=doomed)
    wheel(t, "Other thread")
    t.keys("Enter")
    t.expect("3 running subs")
    assert kept | gone | {late} <= alive()
    gone.add(late)
    t.keys("Enter")
    screen = t.expect("Other thread", absent="Doomed thread")
    for _ in range(60):
        if not gone & alive(): break
        time.sleep(.1)
    assert not gone & alive() and kept <= alive(), (gone, kept, alive())
    assert "fix-auth" in screen and "Waiting thread" in screen, screen
    assert not (history / "s-doomed.jsonl").exists() and (history / "s-other.jsonl").exists() and (history / "s-waits.jsonl").exists()
    assert (home / "data/mallee/deleted/claude/s-doomed.jsonl").exists()
    print("PASS  Delete stops the thread it named and its subs only, and a waiting thread is not hidden")


def sidebar_opencode(root: Path):
    """opencode is asked for its messages beside the screen: Delete is off until it says them, refused where it doesn't in 20 s or where one came since."""
    home, repo, data = root / "home", root / "orchard", root / "home/data/opencode"
    repo.mkdir(parents=True)
    data.mkdir(parents=True)
    threads(home, repo, ("s-other", "Other thread", 0))
    at, kept = int(time.time() * 1000), data / "ses_1.json"
    info = dict(id="ses_1", title="", location=dict(directory=str(repo)), time=dict(created=at, updated=at, busy=at, idle=at))
    says = lambda *words: kept.write_text(json.dumps(dict(info=info, messages=[dict(type="user", text=w, time=dict(created=at)) for w in words])))
    says("Water the kettles")
    (data / "opencode.db").write_text("1")
    program = home / "bin/opencode"
    program.parent.mkdir(exist_ok=True)
    program.write_text(f"""#!/usr/bin/env python3
import json, sys, time
from pathlib import Path
kept, hold = Path({str(kept)!r}), Path({str(home / "hold")!r})
if sys.argv[1:2] == ["api"]: sys.exit(print(json.dumps(dict(data=[json.loads(kept.read_text())["info"]] if kept.exists() else [], cursor={{}}))))
if sys.argv[1:3] == ["session", "export"]:
    while hold.exists(): time.sleep(.05)
    sys.exit(print(kept.read_text()))
if sys.argv[1:3] == ["session", "delete"]: sys.exit(kept.unlink())
sys.exit("not asked for here: " + " ".join(sys.argv[1:]))
""")
    program.chmod(0o755)
    hold, bin = home / "hold", home / "data/mallee/deleted/opencode"
    t = Terminal(home, cwd=repo)
    t.expect("Water the kettles")
    t.keys("C-q", "e")
    to(t, "Water the kettles")
    hold.touch()
    t.keys(".", "d")
    screen = t.expect("looking at opencode's messages")
    assert "Enter delete" not in screen and "keep it" in screen, screen
    t.keys("Enter")
    time.sleep(1)
    assert "looking at opencode's messages" in t.expect("keep it") and kept.exists(), "Delete was on before it answered"
    # no answer: it says so, and Enter deletes nothing
    time.sleep(10)   # (20 s in all; `expect` waits 16)
    t.expect("opencode did not answer. Nothing was deleted.", absent="looking at")
    t.keys("Enter")
    t.expect("Water the kettles", absent="keep it")
    assert kept.exists() and not list(bin.glob("*"))
    # one that came after the look
    hold.unlink()
    t.keys(".", "d")
    t.expect("Enter delete")
    says("Water the kettles", "And the pans")
    t.keys("Enter")
    t.expect("It was written to since you looked")
    assert kept.exists() and not list(bin.glob("*"))
    t.keys(".", "d")
    t.expect("Enter delete")
    t.keys("Enter")
    t.expect("Other thread", absent="Water the kettles")
    [copy] = bin.glob("ses_1*.json")
    assert not kept.exists() and "And the pans" in copy.read_text() and copy.stat().st_mode & 0o777 == 0o600
    print("PASS  opencode is asked beside the screen before its thread is deleted, and one that it doesn't answer for stays")


def sidebar_menu_mouse(root: Path):
    """A right-click opens the menu of the row under it; a section takes a pinned thread out of Pinned."""
    home, repo = root / "home", root / "orchard"
    repo.mkdir(parents=True)
    threads(home, repo, ("s-first", "First thread", 0), ("s-second", "Second thread", 60))
    kept = home / "config/mallee"
    t = Terminal(home, cwd=repo)
    t.expect("Second thread")
    t.keys("C-q", "e")
    to(t, "First thread")
    mouse(t, 2, "Second thread")
    t.expect("Add to section")
    mouse(t, 0, "Pin ")
    screen = t.expect("Pinned", absent="Add to section")
    assert (kept / "pinned").read_text() == "s-second\n"
    assert screen.index("Pinned") < screen.index("Second thread") < screen.index("First thread"), screen
    mouse(t, 2, "Second thread")
    t.expect("Unpin")
    t.keys("s", "Enter", "Release", "Enter")
    screen = t.expect("Release", absent="Pinned")
    assert screen.index("Release") < screen.index("Second thread") < screen.index("First thread"), screen
    assert not (kept / "pinned").read_text() and (kept / "sections").read_text() == "s-second\tRelease\n"
    mouse(t, 2, "First thread")
    t.keys("m")
    t.expect("muted: no unread mark", absent="Add to section")
    assert (kept / "muted").read_text() == "s-first\n"
    print("PASS  a right-click opens the menu of its row, and a section unpins a thread")


def sidebar_delete(root: Path):
    """Delete… of a thread that can't be moved stops nothing; another project's sub is put away in its own."""
    from urllib.parse import quote
    home, orchard, berry = root / "home", root / "orchard", root / "berry"
    config = home / "config/mallee"
    config.mkdir(parents=True)
    (config / "tui.toml").write_text("projects = true\n")
    (config / "projects").write_text(f"{orchard}\n{berry}\n")

    def git(repo, *args):
        return subprocess.run(["git", "-C", str(repo), *args], env=environment(home), check=True, capture_output=True, text=True).stdout.strip()

    for repo in (orchard, berry):
        repo.mkdir()
        git(repo, "init", "-q", "-b", "main")
        git(repo, "-c", "user.email=test@example.org", "-c", "user.name=Test", "commit", "-qm", "base", "--allow-empty")
    git(orchard, "branch", "fix")
    subprocess.run([BIN, "worktree", "new", str(berry), "fix"], env=environment(home), cwd=berry, check=True, capture_output=True)
    tree = next(line[9:] for line in git(berry, "worktree", "list", "--porcelain").splitlines() if line.startswith("worktree ") and line[9:] != str(berry.resolve()))
    # grok keeps a folder's threads in one file.
    shared = home / ".grok/sessions" / quote(str(orchard), safe="") / "prompt_history.jsonl"
    shared.parent.mkdir(parents=True)
    shared.write_text(json.dumps(dict(session_id="g-shared", prompt="Shared thread", timestamp="2026-12-20T10:00:00Z")) + "\n")
    history = threads(home, berry, ("s-berry", "Berry thread", 5))
    held = pane_of(home, orchard, "done", agent="grok", session="g-shared")
    sub = pane_of(home, orchard, "busy", name="relay-tests", parent=held)
    doomed = pane_of(home, berry, "done", session="s-berry")
    fix = pane_of(home, tree, "done", name="fix-berry", parent=doomed, worktree=tree, base=git(berry, "rev-parse", "HEAD"), branch="fix")

    exits(home, held, doomed)
    t = Terminal(home, cwd=orchard)
    t.tmux("resize-window", "-t", t.target, "-x", "176", "-y", "40")
    t.expect("Shared thread")
    t.keys("C-q", "e")
    to(t, "Shared thread")
    t.keys(".", "d")
    t.expect("1 running sub (relay-tests)")
    t.keys("Enter")
    t.expect("keeps its threads together", absent="keep it ")
    time.sleep(.5)
    assert {held, sub} <= live(home) and shared.exists()
    to(t, "berry")
    t.keys("Space")
    t.expect("main checkout")
    to(t, "main checkout")
    t.keys("Space")
    t.expect("fix-berry")
    to(t, "Berry thread")
    t.keys(".", "d")
    t.expect("1 running sub (fix-berry)")
    t.keys("Enter")
    for _ in range(80):
        if not git(berry, "branch", "--list", "fix") and not {doomed, fix} & live(home): break
        time.sleep(.1)
    assert not (history / "s-berry.jsonl").exists() and not {doomed, fix} & live(home)
    assert not Path(tree).exists() and not git(berry, "branch", "--list", "fix"), git(berry, "branch")
    assert git(orchard, "branch", "--list", "fix"), "another project's branch of the same name went"
    print("PASS  Delete is refused before anything stops, and ends a sub in its own project")


def sidebar_hidden(root: Path):
    """A thread whose sub waits isn't hidden; hidden, a sub that asks, Unhide or a section brings it back for good."""
    home, repo = root / "home", root / "orchard"
    repo.mkdir(parents=True)
    (home / "bin").mkdir(parents=True)
    claude = home / "bin/claude"
    claude.write_text("#!/bin/sh\nexec sleep 600\n")
    claude.chmod(0o700)
    threads(home, repo, ("s-parent", "Parent thread", 60), ("s-other", "Other thread", 90))
    parent = pane_of(home, repo, "done", session="s-parent")
    sub = pane_of(home, repo, "asks", name="relay-tests", parent=parent)
    state = lambda word: private(home, "set-option", "-p", "-t", sub, "@mallee_state", word)
    kept = home / "config/mallee/hidden"
    t = Terminal(home, cwd=repo)
    t.tmux("resize-window", "-t", t.target, "-x", "176", "-y", "40")
    t.expect("relay-tests")
    t.keys("C-q", "e")
    to(t, "Parent thread")
    t.keys(".", "h")
    assert "Until it replies" not in t.expect("waiting on you") and not kept.exists()
    state("busy")
    time.sleep(4.5)
    t.keys(".", "h")
    t.expect("Until it replies")
    t.keys("Enter")
    t.expect("Hidden", absent="Parent thread")
    state("asks")
    t.expect("Parent thread", absent="Hidden")
    time.sleep(2.5)
    state("done")
    time.sleep(4.5)
    t.expect("Parent thread", absent="Hidden")
    assert not kept.read_text()
    # Unhide, from its menu, and a section of its own bring it back too.
    to(t, "Parent thread")
    for back in (("h",), ("s", "Enter", "Release", "Enter")):
        t.keys(".", "h")
        t.expect("Until it replies")
        t.keys("Enter")
        if back == ("h",):
            t.expect("Hidden", absent="Parent thread")
            to(t, "Hidden")
            t.keys("Space")
        to(t, "Parent thread")   # whole: only its menu says until when
        assert "until reply" not in t.expect("Parent thread")
        t.keys(".")
        t.expect("Unhide · until reply")
        t.keys(*back)
        t.expect("Parent thread", absent="Hidden")
        assert not kept.read_text()
        to(t, "Parent thread")
    assert "\tRelease" in (home / "config/mallee/sections").read_text()
    print("PASS  a waiting sub keeps its thread from being hidden, and brings a hidden one back for good")


def sidebar_by_hand(root: Path):
    """J in a project with many old threads folded away moves one thread, and leaves the days as they were."""
    home, repo = root / "home", root / "orchard"
    repo.mkdir(parents=True)
    threads(home, repo, *((f"s-new{i}", f"Recent {i}", 60 * i) for i in range(10)),
            *((f"s-old{i}", f"Old {i}", 86400 * (5 + i)) for i in range(9)))
    t = Terminal(home, cwd=repo)
    t.tmux("resize-window", "-t", t.target, "-x", "112", "-y", "44")
    t.expect("Recent 7", absent="Recent 8")
    t.keys("C-q", "e")
    to(t, "Recent 0")
    t.keys("J")
    for _ in range(40):
        screen = t.expect("Recent 1")
        if "Recent 0" in screen and screen.index("Recent 1") < screen.index("Recent 0"): break
        time.sleep(.1)
    else: raise AssertionError(screen)
    time.sleep(2.5)
    screen = t.expect("Earlier")
    assert all(f"Recent {i}" in screen for i in range(8)) and "Recent 8" not in screen and "Old" not in screen, screen
    # Another mallee's list options are kept when this one changes its own.
    options = home / "config/mallee/sidebar"
    t.keys("o")
    t.expect("Mark all read")
    options.write_text(options.read_text().replace("time\toff", "time\ton"))
    t.keys("Up", "Up", "Enter")
    for _ in range(40):
        if "sort\tactivity" in options.read_text(): break
        time.sleep(.1)
    assert "sort\tactivity" in options.read_text() and "time\ton" in options.read_text(), options.read_text()
    print("PASS  a thread moved by hand among many, and options changed elsewhere kept")


def sidebar_ungrouped(root: Path):
    """One list with no thread in hand still takes the keys; its menu goes with it, on the keys you chose."""
    home, repo = root / "home", root / "orchard"
    config = home / "config/mallee"
    config.mkdir(parents=True)
    repo.mkdir()
    (config / "sidebar").write_text("group\tnone\n")
    (config / "keys.toml").write_text("[sidebar]\noptions = 'x'\ndown = ['t', 'down']\n")
    t = Terminal(home, cwd=repo)
    t.tmux("resize-window", "-t", t.target, "-x", "80", "-y", "16")
    t.expect(READY, absent="THREADS")
    t.keys("C-q", "e")
    t.expect("THREADS")
    t.keys("x")
    t.expect("Last activity")
    t.keys("x")
    t.expect("THREADS", absent="Last activity")
    t.keys("x")
    t.expect("Last activity")
    # A short screen scrolls to the last entry.
    t.keys(*"ttttttttttt")
    t.expect("Mark all read")
    t.keys("C-q", "b")
    t.expect(READY, absent="THREADS")
    t.keys("typed")
    t.expect("❯  typed")
    print("PASS  one list focused with no thread in hand, and no menu left on keys once it is hidden")


def sidebar_overlay(root: Path):
    """On 80 columns the sidebar lies over the thread, which a click or a key goes back to."""
    home, repo = root / "home", root / "orchard"
    repo.mkdir(parents=True)
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.tmux("resize-window", "-t", t.target, "-x", "80", "-y", "24")
    t.expect(READY, absent="PROJECTS")

    def opened():
        t.keys("C-q", "e")
        t.expect("Esc close")
        time.sleep(.2)
        screen = t.expect("PROJECTS")
        lines = screen.splitlines()
        assert all(line[32:33] == "│" for line in lines[:23]) and READY in screen and "Esc close" in lines[23], screen

    opened()
    t.keys("Escape")
    t.expect(READY, absent="PROJECTS")
    opened()
    click = b"\033[<0;78;1M\033[<0;78;1m"  # on ◨, which only goes back
    t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in click))
    assert "Changes" not in t.expect(READY, absent="PROJECTS")
    opened()
    t.keys("y")
    t.expect("❯  y", absent="PROJECTS")
    t.tmux("resize-window", "-t", t.target, "-x", "46", "-y", "16")
    t.keys("C-q", "e")
    assert "│" not in t.expect("Esc back")
    print("PASS  the sidebar over the thread on 80 columns, closed by Esc, a click and a key; the whole screen on 46")


def home_button(root: Path):
    """A button that says something on Home leaves the draft there, on the screen and on disk, sent or refused."""
    home, repo = root / "home", root / "orchard"
    config, drafts = home / "config/mallee", home / "config/mallee/terminal-drafts"
    config.mkdir(parents=True)
    (home / "bin").mkdir()
    repo.mkdir()
    agent = home / "bin/claude"
    agent.write_text("#!/bin/sh\necho '? for shortcuts'\nwhile read line; do echo \"$line\" >> received; done\n")
    agent.chmod(0o700)
    (config / "tui.toml").write_text("[[buttons]]\nlabel = 'Mend'\nsend = 'fix the tests'\n")
    t = Terminal(home, cwd=repo)
    t.expect(READY)
    t.keys("/agent claude", "Enter", "half a thought")
    t.expect("half a thought")

    def kept():
        return [f.read_text() for f in drafts.iterdir() if "half a thought" in f.read_text()]

    for _ in range(60):
        if drafts.is_dir() and kept(): break
        time.sleep(.05)
    assert len(kept()) == 1
    drafts.chmod(0o500)   # nothing can be saved, so nothing is sent
    t.keys("C-z", ":", "mend", "Enter")
    assert "half a thought" in t.expect("Cannot send"), "refused"
    drafts.chmod(0o700)
    assert len(kept()) == 1 and not (repo / "received").exists()
    t.keys("C-z", ":", "mend", "Enter")
    for _ in range(200):
        if (repo / "received").exists(): break
        time.sleep(.05)
    assert (repo / "received").read_text().splitlines() == ["fix the tests"]
    t.expect("half a thought")
    assert len(kept()) == 1, [f.read_text() for f in drafts.iterdir()]
    print("PASS  a button's words start a thread from Home, and the draft there stays, refused or sent")


def one_worktree(root: Path):
    """`w`: one worktree in focus, found by typing, until `f` or ×; its new thread, name and folder from there."""
    home, repo = root / "home", root / "orchard"
    repo.mkdir(parents=True)
    def run(*args):
        return subprocess.run(args, cwd=repo, env=environment(home), check=True, capture_output=True, text=True).stdout
    run("git", "init", "-q", "-b", "main")
    run("git", "-c", "user.email=test@example.org", "-c", "user.name=Test", "commit", "-qm", "base", "--allow-empty")
    for name in ("quince", "medlar", "loquat", "damson"):
        run("git", "worktree", "add", "-q", "-b", f"fix/{name}", str(root / f"orchard.{name}"))
    t = Terminal(home, cwd=repo)
    t.expect("⌃Z P projects")
    t.keys("half a thought", "C-q", "e", "w")
    screen = t.expect("3 more")   # none has an agent: two, then how many more
    for words in ("Show one worktree   orchard", "✓ All worktrees", "0 agents", "No agents", "+ New worktree…", "Enter show"):
        assert words in screen, (words, screen)
    t.keys("nothing like it")
    t.expect("No worktree has that", absent="All worktrees")
    t.keys(*["BSpace"] * 15)
    t.expect("All worktrees")
    t.keys("medl")
    t.expect("fix/medlar", absent="fix/quince")
    t.keys("Enter")
    # it has no thread: its new thread's page, in a window of its own, and that begins with this focus
    screen = t.expect("New thread in medlar", absent="Show one worktree")
    row = next(line for line in screen.splitlines() if "⑂ " in line.split("│")[0])
    assert "medlar" in row and row.split("│")[0].rstrip().endswith("×"), row
    for words in ("fix/medlar", "No threads here yet", "ONE WORKTREE", "It starts in ⑂ medlar"):
        assert words in screen, f"{words}\n{screen}"
    assert "half a thought" not in screen, screen
    t.tmux("select-window", "-t", f"{t.target}:^")   # the page it left has its words, and the list as it is
    assert "half a thought" in t.expect("New thread in medlar")
    t.keys("C-q", "e", "Escape")
    t.expect("New thread in medlar")
    t.keys("C-q", "e", "f")
    t.expect("    New thread", absent="New thread in")
    t.keys("w", "quin", "Enter")
    lines = t.expect("New thread in quince").splitlines()
    y = next(i for i, line in enumerate(lines) if "×" in line.split("│")[0])
    click = f"\033[<0;{lines[y].index('×') + 1};{y + 1}M\033[<0;{lines[y].index('×') + 1};{y + 1}m".encode()
    t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in click))
    t.expect("    New thread", absent="New thread in")
    t.keys("C-q", "e", "w", "medl", ".")
    screen = t.expect("Delete…")
    assert "Open" in screen and "Rename…" in screen and "Stack" not in screen, screen
    t.keys("r", *["BSpace"] * 20, "Hedge", "Enter", *["BSpace"] * 4)
    t.expect("Hedge")
    assert (repo / ".git").is_dir() and "Hedge" in run(BIN, "worktrees", "--json")
    t.keys("damson", ".", "d")
    t.expect("Worktrees   /   ")
    assert "damson" in t.expect("damson")
    t.keys("Escape")
    t.expect("Projects   ·")
    t.keys("Escape")
    t.expect("PROJECTS")
    assert (root / "orchard.damson").is_dir()
    t.keys("C-q", "e", "w", "damson", "Enter")
    t.expect("New thread in damson")
    for _ in range(100):
        paths = t.tmux("list-panes", "-s", "-t", t.target, "-F", "#{pane_current_path}").splitlines()
        if str(root / "orchard.damson") in paths: break
        time.sleep(.05)
    else: raise AssertionError(paths)
    print("PASS  one worktree in focus: found, gone to, left by f and ×, renamed, its folder asked about, a thread begun there")


def asking_subs(root: Path, reply: str = "All said.", width: int = 130, height: int = 44, layout: str = ""):
    """A thread of claude's, open, and how to start a sub of it that asks as agy does."""
    from tui_terminal import prepare
    home, repo, config, agent = prepare(root)
    (config / "hooks-off").touch()
    if layout: (config / "write").write_text(layout + "\n")
    history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(repo))
    history.mkdir(parents=True)
    said = lambda who, text: json.dumps(dict(type=who, cwd=str(repo), message=dict(role=who, stop_reason="end_turn", content=[dict(type="text", text=text)]))) + "\n"
    (history / "First.jsonl").write_text(said("user", "First thread\nFirst message") + said("assistant", reply))
    # a turn of its own ends at once: esc in the stop menu would stop one that runs
    agent.write_text(f"#!{sys.executable}" + r'''
import json, os, signal, subprocess, sys, tty
from pathlib import Path
for key, value in (("session", sys.argv[2]), ("state", "done")):
    subprocess.run(["tmux", "-S", os.environ["MALLEE_MUX_TMUX_SOCKET"], "set", "-pt", os.environ["TMUX_PANE"], "@mallee_" + key, value], check=True)
thread = next(Path.home().glob(".claude/projects/*/First.jsonl"))
tty.setraw(0)
got = b""
typed = lambda: got.replace(b"\x1b[200~", b"").replace(b"\x1b[201~", b"").decode(errors="ignore").rstrip("\r").replace("\r", "\n")
# its box, with what is typed in it: words go only where that is seen to be empty
def draw(*_):
    os.write(1, ("\033[?2004h\033[2J\033[H? for shortcuts\n" + "─" * 40 + "\n\u276f " + typed() + "\n" + "─" * 40).replace("\n", "\r\n").encode())
signal.signal(signal.SIGWINCH, draw)
draw()
while True:
    got += os.read(0, 4096)
    draw()
    if not got.endswith(b"\r") or got.count(b"\x1b[200~") != got.count(b"\x1b[201~"): continue
    text, got = typed(), b""
    draw()
    with thread.open("a") as f:
        for who, words in (("user", text), ("assistant", "Noted.")):
            f.write(json.dumps(dict(type=who, cwd=os.getcwd(), message=dict(role=who, stop_reason="end_turn", content=[dict(type="text", text=words)]))) + "\n")
''')
    agent.chmod(0o700)
    subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
    def private(*args):
        return subprocess.run(["tmux", "-S", str(home / "private.sock"), *args], env=environment(home), capture_output=True, text=True, check=True).stdout.strip()
    def alive():
        return set(private("list-panes", "-a", "-F", "#{pane_id}").split())
    # a sub that asks as agy does: what is on its screen is in a file, and what it is sent is kept
    asker = root / "asker.py"
    asker.write_text(r'''
import os, select, sys, time, tty
from pathlib import Path
here = Path(sys.argv[1])
tty.setraw(0)
shown = ""
while True:
    now = (here / "screen").read_text()
    if now != shown:
        os.write(1, ("\033[2J\033[H" + now.replace("\n", "\r\n")).encode()); shown = now
    if select.select([0], [], [], .02)[0]:
        key = os.read(0, 64)
        # its mark goes down, and Enter ends its question (before the key is noted: the next question comes after that)
        if b"\x1b[B" in key:
            rows = now.split("\n")
            now = "\n".join([rows[0], "  " + rows[1][2:], "> " + rows[2][2:], *rows[3:]])
            (here / "screen").write_text(now)
        if b"\r" in key: (here / "screen").write_text("Working\n")
        with (here / "sent").open("ab") as f: f.write(key)
''')
    def sub(parent, name, who, state, *command):
        pane = private("new-window", "-dP", "-F", "#{pane_id}", "-t", host + ":", "-n", name, *(command or ("sleep", "300")))
        for key, value in dict(started="1", parent=parent, name=name, agent=who, state=state).items():
            private("set-option", "-p", "-t", pane, "@mallee_" + key, value)
        return pane
    t = Terminal(home, cwd=repo, args=("claude", "--thread", "First"))
    t.tmux("resize-window", "-t", t.target, "-x", str(width), "-y", str(height))
    t.expect("All said.")
    # the thread's words can show before its pane is tagged: wait for the tag, 10 s at most
    for _ in range(100):
        tagged = [p.split()[:2] for p in private("list-panes", "-a", "-F", "#{session_name} #{pane_id} #{@mallee_session}").splitlines() if "First" in p]
        if tagged: break
        time.sleep(.1)
    assert tagged, "no pane was ever tagged @mallee_session for the First thread"
    host, main = tagged[0]
    return home, repo, private, alive, sub, host, main, asker, t


def standing_card(root: Path):
    """On a canvas a sub's question stands still right over the writing line, one card at a time."""
    words = "\n".join(f"word {n}" for n in range(60))
    home, repo, private, alive, sub, host, main, asker, t = asking_subs(root, words + "\nAll said.", layout="canvas")
    def asks(name, text, a, b):
        (root / name).mkdir(exist_ok=True)
        (root / name / "screen").write_text(f"{text}\n> {a}\n  {b}\n  ↑/↓ Navigate · enter Confirm\n")
    def row(screen, words): return next(i for i, line in enumerate(screen.split("\n")) if words in line)
    asks("docs", "Keep the log append-only?", "Yes, append-only", "Allow checkpoints")
    sub(main, "docs", "agy", "asks", sys.executable, str(asker), str(root / "docs"))
    screen = t.expect("Allow checkpoints")
    at = row(screen, "Allow checkpoints")
    assert at > 44 - 12, screen
    # what the lead says goes by above it
    time.sleep(.9)
    t.keys("say more", "Enter")
    screen = t.expect("say more")
    time.sleep(1)
    screen = t.expect("Noted.")
    assert row(screen, "Allow checkpoints") == at, screen
    # a later one only counts
    asks("till", "Rotate the key?", "Yes, rotate it", "Not now")
    sub(main, "till", "agy", "asks", sys.executable, str(asker), str(root / "till"))
    screen = t.expect("1 of 2 · tab next")
    assert "asks, below" in screen and "Not now" not in screen and row(screen, "Allow checkpoints") == at, screen
    # a new question of the first goes to the back of the line
    asks("docs", "Delete the old log?", "Yes, delete it", "Keep it")
    screen = t.expect("Not now", absent="Open docs to answer")
    assert "Keep it" not in screen and "1 of 2 · tab next" in screen, screen
    # scrolled up, the card stays and what lies below is told over it
    at = row(screen, "Not now")
    t.keys("PageUp")
    screen = t.expect("pgdn")
    assert row(screen, "Not now") == at and row(screen, "pgdn") < row(screen, "│ Rotate the key?"), screen
    t.keys("PageDown", "PageDown")
    t.expect("Not now", absent="pgdn")
    # no room for its choices: one line that opens its thread
    t.tmux("resize-window", "-t", t.target, "-x", "130", "-y", "11")
    screen = t.expect("asks · tab or click to answer")
    assert "Not now" not in screen, screen
    t.tmux("resize-window", "-t", t.target, "-x", "80", "-y", "24")
    screen = t.expect("Not now", absent="tab or click to answer")
    assert not (root / "till" / "sent").exists(), (root / "till" / "sent").read_bytes()


def stops_and_answers(root: Path):
    """The stop menu ends only what it named, and an answer goes only to the question it was given for."""
    home, repo, private, alive, sub, host, main, asker, t = asking_subs(root)
    history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(repo))
    ask = lambda text, a, b: (root / "screen").write_text(f"{text}\n> {a}\n  {b}\n  ↑/↓ Navigate · enter Confirm\n")
    ask("Keep the log append-only?", "Yes, append-only", "Allow checkpoints")
    docs = sub(main, "docs", "agy", "asks", sys.executable, str(asker), str(root))
    t.expect("Yes, append-only")
    t.expect("Tab or click to answer")
    screen = t.expect("Allow checkpoints")
    assert "Enter send" not in screen and "❯ 1" not in screen, "nothing is chosen yet"
    # by keys: Tab gives them to the card, Enter alone sends nothing, Esc gives them back
    t.keys("Tab")
    t.expect("Nothing picked yet")
    t.keys("Enter")
    t.expect("Choose first")
    t.keys("Escape")
    t.expect("Tab or click to answer")
    # (a card just come takes no click for a moment)
    time.sleep(.9)
    t.click("Yes, append-only")
    t.expect("Enter send")
    assert not (root / "sent").exists(), (root / "sent").read_bytes()
    time.sleep(.9)
    # clicked just as it asks something else: that is not answered, and its card says so
    t.click("Enter send", lambda: ask("Delete the old log?", "Yes, delete it", "Keep it"))
    t.expect("Yes, delete it")
    # (the question changed, or, drawn already, the card just moved)
    t.expect("Nothing was")
    time.sleep(.5)
    assert not (root / "sent").exists(), (root / "sent").read_bytes()
    # (claude at rest: while it works the card moves as its last line comes and goes, and one click goes beside it)
    t.expect("Message claude", absent="Waiting for claude")
    # (the lead is told of each question and says so, the second time about now: on a canvas that pushes the card down)
    end = time.monotonic() + 16
    while t.tmux("capture-pane", "-pt", t.target).count("Noted.") < 2:
        assert time.monotonic() < end, t.tmux("capture-pane", "-pt", t.target)
        time.sleep(.05)
    # (at rest, that line has just gone and the card has moved: a click counts once it has stood still)
    time.sleep(.9)
    t.click("Keep it")
    t.expect("❯ 2")
    # (a send just come to this row takes no click for a moment)
    time.sleep(.9)
    t.click("Enter send")
    def answered(times):
        """The second choice, whole: its mark moved there, then one Enter."""
        got = lambda: (root / "sent").read_bytes() if (root / "sent").exists() else b""
        for _ in range(200):
            if got().count(b"\r") >= times: break
            time.sleep(.05)
        assert got() == b"\x1b[B\r" * times, (got(), t.tmux("capture-pane", "-pt", t.target))
    answered(1)
    # the next by keys alone
    ask("Rotate the key?", "Yes, rotate it", "Not now")
    t.expect("Not now")
    t.expect("Tab or click to answer")
    t.keys("Tab")
    t.expect("Nothing picked yet")
    time.sleep(.9)
    t.keys("2")
    t.expect("Enter send")
    time.sleep(.9)
    t.keys("Enter")
    answered(2)
    print("PASS  a sub's question answered from the thread, and never the one that took its place")
    # it asks again: what follows is seen with a question up
    ask("Rotate the key?", "Yes, rotate it", "Not now")
    t.expect("Not now")
    # windows too small for a sub, its question or the menu
    size = lambda x, y: (t.tmux("resize-window", "-t", t.target, "-x", str(x), "-y", str(y)), time.sleep(.3))
    for x, y in ((40, 12), (9, 9), (5, 5), (3, 3), (1, 1)): size(x, y)
    size(130, 44)
    t.keys("C-x")
    t.expect("With docs")
    for x, y in ((40, 6), (12, 5), (3, 3), (1, 1)): size(x, y)
    size(130, 44)
    t.expect("With docs")
    t.keys("Escape")
    t.expect("First message", absent="With docs")
    print("PASS  a sub's question and the stop menu live through any window")
    # a queued message stays with its thread, and the menu says so before it is ended
    # (claude hears of the sub's questions by itself: that turn over first, or its end lets the queue go)
    told, since = None, time.monotonic()
    while time.monotonic() - since < 3:
        now = (history / "First.jsonl").read_text()
        if now != told: told, since = now, time.monotonic()
        time.sleep(.1)
    t.expect("Noted.")
    private("set-option", "-p", "-t", main, "@mallee_state", "busy")
    # answered by keys, the card has them for the next question too: Esc gives them back first, and stops nothing
    t.expect("Working", absent="Esc stop")
    t.expect("Esc or click to write")
    t.keys("Escape")
    t.expect("Esc stop")
    t.keys("later words", "M-Enter")
    t.expect("later words")
    t.keys("C-x")
    # (beside the agents' column there is no room for all of it: "… 1 message stays waiting")
    t.expect("End the thread: it goes to the archive, 1 message")
    t.keys("x")
    t.expect("later words", absent="End the thread")
    assert {main, docs} <= alive()
    private("set-option", "-p", "-t", main, "@mallee_state", "done")
    for _ in range(100):
        if "later words" in (history / "First.jsonl").read_text(): break
        time.sleep(.05)
    else: raise AssertionError(t.tmux("capture-pane", "-pt", t.target))
    print("PASS  the stop menu says a queued message stays with its thread")
    # another sub since the menu opened: named, and nothing stopped until that is confirmed
    other = sub("", "bystander", "codex", "busy")
    t.keys("C-x")
    assert "goes to the archive" in t.expect("With docs")
    tests = sub(main, "tests", "codex", "busy")
    t.keys("C-x")
    t.expect("Changed since: now docs, tests")
    assert {main, docs, tests, other} <= alive()
    t.keys("Escape")
    t.expect("First message", absent="Changed since")
    # a sub's thread is not ended from its menu
    t.expect("Noted.")  # it has heard of docs: nothing is on its way
    t.keys("C-Right")
    t.expect("docs asks you")
    t.keys("C-x")
    t.expect("Stop docs", absent="goes to the archive")
    t.keys("C-x")
    for _ in range(100):
        if docs not in alive(): break
        time.sleep(.05)
    assert {main, tests, other} <= alive() and docs not in alive()
    t.keys("C-Left")
    t.expect("First message")
    t.keys("C-x")
    t.expect("Stop claude?")
    t.keys("C-x")
    screen = t.expect("claude ended")
    assert "✕" in screen.splitlines()[0], screen
    print("PASS  the stop menu ends the agent it names and only the subs it named, and its tab says so")


if __name__ == "__main__":
    ends_cleanly()

    def run_check(check, name=None):
        def part():
            with tempfile.TemporaryDirectory(prefix="mallee-projects-", dir="/tmp") as directory:
                root = Path(directory).resolve()
                path = os.environ["PATH"]
                try:
                    check(root)
                finally:
                    os.environ["PATH"] = path
                    end_servers(root)
        part.__name__ = name or check.__name__
        return part

    checks = (
        run_check(lambda r: agent_menu(r, "claude", "chrome", "❯"), "agent_menu claude"),
        run_check(lambda r: agent_menu(r, "codex", "keymap", "›"), "agent_menu codex"),
        run_check(lambda r: agent_menu(r, "agy", "artifact", ">"), "agent_menu agy"),
        run_check(lambda r: servers(r, "claude"), "servers claude"),
        run_check(lambda r: servers(r, "codex"), "servers codex"),
        *(run_check(check) for check in (
            shortcuts, sidebar_actions, sidebar_menus, sidebar_agents, sidebar_opencode, sidebar_menu_mouse, sidebar_delete, sidebar_hidden, sidebar_by_hand, sidebar_ungrouped, sidebar_overlay, home_button, one_worktree, palette, canvas, menus, stats, recovery, spacing, split_inbox,
        )),
        run_check(lambda r: split_inbox(r, True), "split_inbox True"),
        *(run_check(check) for check in (
            remote_inbox, layout, thread_config,
            live_layout_request, right_sidebar, review_layout, review_pass, review_outdated, review_split, document_tabs, thread_tabs, action_keys, long_question, standing_card, stops_and_answers, late_thread, hook_health, interrupted_layout, checkout_branch, branch_stack, places, sidebar_mouse, exercise, create, inbox,
        )),
    )
    if not run_all(checks):
        sys.exit(1)
