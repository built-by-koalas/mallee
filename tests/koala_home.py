"""python3 tests/koala_home.py target/debug/mallee. Private terminal, checkouts and SSH fixture."""
import json
from pathlib import Path
import re
import subprocess
import tempfile
import time

import tui_terminal
from tui_terminal import Terminal

base = tui_terminal.environment
tui_terminal.environment = lambda home: dict(base(home), MALLEE_START="koala", TMUX_TMPDIR=str(home), SHELL="/bin/sh")


def exercise(root):
    home = root / "home"
    repo, checkout = home / "shop", home / "shop.linked"
    repo.mkdir(parents=True)
    env = tui_terminal.environment(home)

    def git(*args, cwd=repo):
        return subprocess.check_output(["git", "-c", "user.name=t", "-c", "user.email=t@t", *args],
                                       cwd=cwd, env=env, text=True).strip()

    git("init", "-q", "-b", "main")
    git("commit", "-q", "--allow-empty", "-m", "first")
    git("worktree", "add", "-q", "-b", "fix/tabs", str(checkout))
    git("commit", "-q", "--allow-empty", "-m", "only on linked", cwd=checkout)
    (checkout / "src").mkdir()
    config = home / "config/mallee"
    config.mkdir(parents=True)
    (config / "hooks-off").touch()
    (config / "last").write_text("claude\nclaude-haiku-5-5\n")
    (config / "tui.toml").write_text("mode='canvas'\nwidth=60\ntoolbar='hidden'\n")
    (config / "runtimes.json").write_text(json.dumps([{"name": n, "ssh": n + ".invalid"} for n in ("alpha", "beta", "gamma")]))
    (config / "machine-roots.json").write_text(json.dumps({str(repo): {"beta": "~/mapped-shop"}}))
    (home / "bin").mkdir()
    for agent in ("claude", "codex", "pi", "opencode", "agy", "grok"):
        stub = home / "bin" / agent
        stub.write_text("#!/bin/sh\nexit 1\n")
        stub.chmod(0o700)
    ssh = home / "bin/ssh"
    ssh.write_text('''#!/bin/sh
echo "$@" >> "$HOME/calls"
while test -f "$HOME/hold"; do sleep 0.05; done
case "$*" in *"mallee connect"*) ;; *) echo '[]'; exit 0 ;; esac
# a machine's stream: its version, then its worktrees each time they change, until it goes offline
echo '{"connect":1}'
case "$*" in *alpha.invalid*) said="$HOME/reply" ;; *gamma.invalid*) said="$HOME/destination" ;; *) said=/nonexistent ;; esac
last=
while kill -0 $PPID 2>/dev/null; do
  if test -f "$HOME/offline" && ! { case "$*" in *gamma.invalid*) test -f "$HOME/destination" ;; *) false ;; esac; }; then
    echo "Connection refused on port 22. Check the SSH host and retry." >&2; exit 255
  fi
  now=$(cat "$said" 2>/dev/null || echo '[]')
  if [ "$now" != "$last" ]; then echo "$now" || exit 0; last=$now; fi
  sleep 0.1
done
''')
    ssh.chmod(0o700)
    (home / "hold").touch()
    (home / "reply").write_text("[]")
    t = Terminal(home, "koala", cwd=checkout / "src")

    def host(*args):
        socket, = home.glob("tmux-*/mallee-ui-*")
        return subprocess.check_output(["tmux", "-u", "-S", str(socket), *args], env=env, text=True, timeout=5).strip()

    def info(fmt):
        return host("display-message", "-p", fmt)

    def back():
        t.keys("Escape")
        return t.expect("Resume conversation")

    def page(screen):
        """The conversation's column under its tabs, without the sidebar beside it, and where that column starts."""
        rows = screen.splitlines()
        rule = next(i for i, row in enumerate(rows) if "━" in row)
        left = rows[rule].index("━") - 1
        return "\n".join(row[left:] for row in rows[rule + 1:]), left

    def sidebar(screen):
        return [row.split("│")[0].rstrip() for row in screen.splitlines()[2:]]

    def resize(cols, rows):
        t.tmux("resize-window", "-t", t.target, "-x", str(cols), "-y", str(rows))
        for _ in range(100):
            if info("#{pane_width} #{pane_height}") == f"{cols} {rows-2}":
                time.sleep(0.12)
                return
            time.sleep(0.05)
        raise AssertionError("resize did not reach the private host")

    screen = t.expect("Checking…")
    assert "0/3" not in screen and "offline" not in screen.lower(), screen
    t.expect("fix/tabs")  # The local worktree scan and remote replies arrive independently.
    t.keys("C-w", "Home")
    t.expect("› shop ", absent="› shop.linked")
    t.keys("Down")
    t.expect("› shop.linked")

    def anchored(label):
        rows = t.expect(label).splitlines()
        header = next(i for i, row in enumerate(rows) if "~/shop.linked" in row)
        assert header == 2 and label in rows[header + 1] and "local" in rows[header + 3], rows
        return next(i for i, row in enumerate(rows) if "› shop.linked" in row)

    local = anchored("Checking…")
    (home / "hold").unlink()
    assert anchored("3 of 3 responding") == local
    # each machine's stream stays open: a refresh has them said again, not checked anew
    t.click("refresh")
    assert anchored("3 of 3 responding") == local
    back()
    screen = t.expect("3 of 3 responding")
    assert "Needs you" not in screen and "Projects" not in screen and "fix/tabs" in screen, screen
    assert screen.startswith("    Mallee ") and "🐨" not in screen, screen
    assert "~/shop.linked" in screen and "What should koala work on?" in screen, screen
    # Check the actual cells use the palette measured by the Rust contrast test.
    ansi = t.tmux("capture-pane", "-pe", "-t", t.target)
    for color, label in [(255, "~/shop.linked"), (250, "inbox"), (117, "Ctrl+Z then L"), (117, " × ")]:
        assert f"\033[38;5;{color}m{label}" in ansi, (color, label, ansi)
    instructions = (config / "agent/AGENTS.md").read_text()
    assert "MALLEE_KOALA_PROJECT" in instructions and str(checkout) not in instructions
    assert info("#{pane_current_path}") == str(config / "agent")
    calls = (home / "calls").read_text().splitlines()
    for host_name in ("alpha", "beta", "gamma"):
        # the main checkout's folder there (a linked one exists only here), or the one mapped for this machine
        expected = "~/mapped-shop" if host_name == "beta" else "~/shop"
        # koala's own stream asks for every project there, so it names no folder
        checks = [s for s in calls if host_name + ".invalid" in s and "--koala" not in s]
        assert checks and all(f"not in {expected} there" in s and "mallee/agent" not in s for s in checks), checks
    subprocess.run([tui_terminal.BIN, "go", "shop@alpha", "--pane", "%7"], cwd=checkout, env=env,
                   capture_output=True, timeout=8, check=True)
    opened = [s for s in (home / "calls").read_text().splitlines() if "inbox-open" in s]
    assert opened and all("~/shop" in s and "shop.linked" not in s for s in opened), opened
    print("PASS  machine checks use the main checkout of the displayed linked one and honor explicit project mappings")

    t.keys("C-z", "s")
    assert "fix/tabs" in t.expect("restack")
    back()
    assert info("#{pane_current_path}") == str(config / "agent")
    print("PASS  the coordinator opens the stack of the displayed linked checkout")

    for cols, rows in [(186, 45), (80, 24), (46, 16)]:
        resize(cols, rows)
        screen = t.expect("Switch project")
        assert "shop.linked" in screen and "fix/tabs" in screen, screen
        assert screen.splitlines()[0].count("×") == 1 and "✳" in screen.splitlines()[2], screen
        whole, (screen, left) = screen, page(screen)
        assert screen.lstrip("\n").startswith("  ~/shop.linked") and "\n  ❯" in screen, whole
        # koala's agent under the field, with its model where there is room
        assert "✳ koala" in screen.splitlines()[-1] and screen.count("haiku 5.5") == (cols > 46), whole
        actions = ["Resume conversation", "New worktree", "Switch project", "Find commands"]
        lines = [next(line for line in screen.splitlines() if a in line) for a in actions]
        assert len(set(lines)) == 4 and len({line.index(a) for a, line in zip(actions, lines)}) == 1, lines
        assert all(line.endswith(key) for line, key in zip(lines, ["Ctrl+Z then L", "Ctrl+Z then N", "Ctrl+Z then P", "Ctrl+K"])), lines
        cursor = t.tmux("display-message", "-p", "-t", t.target, "#{cursor_x} #{cursor_y} #{cursor_flag}")
        cx, cy, visible = map(int, cursor.split())
        assert visible and cx == left + 4 and rows - 6 <= cy and whole.splitlines()[cy][left:].startswith("  ❯") and "─" not in screen, whole
        t.keys("Down")
        t.expect("› Resume conversation")
        t.keys("Up")
        t.expect("Resume conversation", absent="› Resume")
        t.keys("Down", "Down", "Enter")
        assert "fix/tabs" in t.expect("New worktree  ·  shop.linked")
        back()
        t.click("New worktree")
        t.expect("New worktree  ·  shop.linked")
        back()
        t.click("Switch project")
        t.expect("Projects   ·")
        back()
        print(f"PASS  {cols} × {rows} aligned actions, focused borderless Canvas, arrow navigation and pointer targets")

    t.click("+ ▾")
    menu = t.expect("Terminal")
    assert "New thread with" in menu and "claude" in menu, menu
    t.click("+ ▾")
    t.click("Terminal")
    t.expect("Terminal", absent="⏎ open")
    assert info("#{session_windows} #{window_index} #{pane_current_path}") == f"2 1 {checkout}"
    t.keys("exit", "Enter")
    t.expect("Resume conversation")
    t.keys("C-q", "c")
    t.expect("⏎ open")
    # the six agents, then the terminal; from the first one up is the last, and back
    t.keys("Up")
    t.expect("A thread you have")
    t.keys("Down", *["Down"] * 6, "Enter")
    t.expect("Terminal", absent="⏎ open")
    assert info("#{session_windows} #{window_index} #{pane_current_path}") == f"2 1 {checkout}"
    t.keys("exit", "Enter")
    t.expect("Resume conversation")
    t.keys("C-q", "c")
    t.expect("⏎ open")
    t.keys("Down")
    t.keys("2")
    t.expect("codex · s")
    assert info("#{@mallee_tab}") == "codex · shop.linked"
    assert info("#{session_windows} #{window_index} #{pane_current_path}") == f"2 1 {checkout}"
    # beside the tabs the branch has the room there is; the machines are named from a wider window on
    assert "fix/tabs" in t.expect("New conversation").splitlines()[2]
    resize(100, 24)
    assert "fix/tabs" in t.expect("3 of 3 responding").splitlines()[2]
    t.keys("keep this draft", "C-q", ":", "layout")
    t.expect("Layout and appearance")
    t.click("3 of 3 responding")
    anchored("3 of 3 responding")
    t.keys("Escape")
    t.expect("keep this draft")
    t.keys("C-u", "/quit", "Enter")
    t.expect("Resume conversation")
    print("PASS  narrow + New tab and Ctrl+Q then C create and focus terminal and agent tabs in the checkout")

    resize(186, 45)
    t.keys("Down", "x")
    t.expect("❯ x", absent="› Resume")
    t.paste("a" * 120 + "\nnext line")
    screen = t.expect("next line")
    assert "x" + "a" * 120 in screen and "Ctrl+Q then :" in screen, screen
    t.click("Find commands")
    t.expect("a command, a conversation or a file")
    assert "next line" in back()
    t.keys("C-u", "C-u")
    t.expect("What should koala work on?")
    t.keys("C-n")
    t.expect("Chat")
    t.keys("C-n")
    t.expect("Canvas")
    print("PASS  full-width multiline draft survives Find commands, and Chat and Canvas switch both ways")

    (config / "tui.toml").write_text("mode='canvas'\nwidth=60\n")
    # Popup discovery and execution both use the displayed checkout.
    t.keys("C-z", "u")
    t.expect("Typing game")
    back()
    output = home / "popup-result"
    for folder in (config / "popups", checkout / ".mallee/popups"):
        folder.mkdir(parents=True)
        tool = folder / "show status"
        tool.write_text('#!/bin/sh\nprintf "%s|%s|%s" "$0" "$MALLEE_ROOT" "$MALLEE_POPUP" > "$HOME/popup-result"\n')
        tool.chmod(0o755)
    t.keys("/popup", "Enter")
    screen = t.expect("/popup show status")
    assert "Project popup" in screen and "Personal popup" not in screen, screen
    t.click("/popup show status")
    for _ in range(100):
        if output.exists() and output.read_text():
            break
        time.sleep(.05)
    assert output.read_text() == f"{tool}|{checkout}|show status"
    print("PASS  home popup picker, project precedence, spaced filename and linked checkout")
    t.keys("C-z")
    t.expect("Jobs and servers")
    t.click("Shell")
    for _ in range(100):
        if info("#{window_panes} #{pane_current_path}") == f"2 {checkout}":
            break
        time.sleep(.05)
    else:
        raise AssertionError(host("list-panes", "-F", "#{pane_current_path}"))
    t.keys("exit", "Enter")
    t.expect("Resume conversation")
    print("PASS  ⌃Z lists the servers and opens Shell inside the linked checkout")

    (config / "keys.toml").write_text("prefix='ctrl-b'\n[workspace]\nprojects='i'\n[panes]\nnew-tab='t'\n[terminal]\nctrl-y='ctrl-z'\nctrl-r='none'\n")
    screen = t.expect("Ctrl+Y then I")
    assert "Ctrl+Y then P" not in screen and "Ctrl+R" not in screen and "Ctrl+B then T" in screen, screen
    t.keys("C-y", "i")
    t.expect("Projects   ·")
    back()
    t.keys("Down", "Enter")
    t.expect("find a conversation")
    back()
    (checkout / "linked-only.md").write_text("review this")
    t.keys("C-y")
    t.click("Review changes")
    t.expect("working tree")
    t.keys("Enter")
    t.expect("linked-only.md")
    t.keys("Escape")
    back()
    t.click("fix/tabs")
    assert "fix/tabs" in t.expect("Worktrees")
    t.keys("q")
    t.expect("Resume conversation")
    print("PASS  remapped shortcuts, resume, clickable checkout and Review with its shortcut disabled")

    (home / "offline").touch()
    t.keys("C-l")
    t.expect("Nothing waits on you")
    t.expect("alpha offline")
    back()
    t.expect("0 of 3 responding")
    # a machine seen before and now away: among the machines with when it was last seen
    t.click("Remote machines")
    t.expect("Away · seen just now · alpha.invalid: Connection refused")
    resize(46, 16)
    narrow = t.expect("retry.")
    assert "alpha.invalid: Connection refused on port 22. Check the SSH host and retry." in " ".join(narrow.split()), narrow
    resize(46, 11)
    t.keys("End")
    end = t.expect("gamma")
    assert "0 of 3 responding" in end and "local" not in end, end
    t.keys("Home")
    start = t.expect("local")
    assert "0 of 3 responding" in start and "gamma" not in start, start
    # Wrap, reflow and replace the diagnostics above a selected remote checkout.
    (home / "destination").write_text(json.dumps([dict(name="target", path="/target", branch="main", windows=[])]))
    t.keys("r")
    t.expect("1 of 3 responding")
    t.keys("End")
    t.expect("› target")
    resize(186, 45)
    assert "› target" in t.expect("Away · seen just now · alpha.invalid")
    (home / "offline").unlink()
    t.click("refresh")
    assert "› target" in t.expect("3 of 3 responding")
    (home / "destination").unlink()
    back()
    print("PASS  anchored machine status, wrapped errors, paging and checkout selection through reflow and refresh")
    preview = dict(said="", doing="", sign_in=False, question="Ship this?", options=["Yes", "No"], notes=[], own="")
    window = dict(name="claude", kind="agent", agent="claude", pane="%7", inbox=preview)
    helper = dict(name="relay-tests", kind="agent", agent="codex", pane="%8")
    (home / "reply").write_text(json.dumps([dict(name="shop", path="/shop", branch="main", windows=[window, helper])]))
    t.keys("C-l")
    t.expect("Ship this?")
    # it came without an id, so it is answered where it is asked
    t.expect("Answer in Terminal")
    back()
    t.expect("Needs you · 1 question")
    t.keys("Down")
    t.expect("› Needs you")
    resize(46, 16)
    t.expect("› Needs you")
    t.keys("Enter")
    t.expect("Waiting on you")
    back()
    resize(186, 45)
    t.click("Needs you")
    t.expect("Ship this?")
    back()
    # the sidebar lists the agents on the other machines under their project, each with its machine
    side = sidebar(t.expect("relay-tests @alpha"))
    project = side.index(next(row for row in side if "▾ shop" in row))
    asks = next(i for i, row in enumerate(side) if "shop @alpha" in row)
    assert project < asks and "◆" in side[asks] and any("relay-tests @alpha" in row for row in side[project:]), side
    print("PASS  real SSH exit codes from a stub, visible issue detail and a conditional inbox action")

    t.keys("C-y", "n")
    t.expect("New worktree  ·  shop.linked")
    t.keys("more-tests", "Enter")
    t.expect("claude · shop.more-tests")
    assert info("#{pane_current_path}") == str(home / "shop.more-tests")
    assert git("rev-parse", "more-tests") == git("rev-parse", "fix/tabs") != git("rev-parse", "main")
    t.keys("Escape")
    t.expect("~/shop.more-tests")
    t.expect("Resume conversation")
    assert info("#{@mallee_checkout}") == str(home / "shop.more-tests")
    t.keys("C-y", "w")
    t.expect("Worktrees")
    t.keys("Enter")
    t.expect("claude · shop.more-tests")
    assert info("#{pane_current_path}") == str(home / "shop.more-tests")
    print("PASS  a new checkout branches from the displayed linked checkout and Escape brings it back to Mallee")

    # Two conversations in the same checkout need different names even with the same agent.
    history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(checkout))
    history.mkdir(parents=True, exist_ok=True)
    (home / "bin/claude").write_text('''#!/bin/sh
printf '%s' "$MALLEE_KOALA_PROJECT" > "$HOME/$2.project"
tmux set -p -t "$TMUX_PANE" @mallee_session "$2"
echo "? for shortcuts"
exec sleep 60
''')
    # A tab is named by the whole request on one line, without the "#[" that begins a style for tmux.
    titles = ["Review [bg=red] #3", "Fix empty results"]
    for i, (asked, title) in enumerate(zip(["Review #[bg=red] #3", "Fix empty results"], titles)):
        record = dict(type="user", cwd=str(checkout), message=dict(content=asked + "\nMore detail"))
        (history / f"thread-{i}.jsonl").write_text(json.dumps(record) + "\n")
        host("new-window", "-c", str(checkout), tui_terminal.BIN, "claude", "--thread", f"thread-{i}")
        t.expect("More detail")
        for _ in range(100):
            strip = t.tmux("capture-pane", "-pt", t.target).splitlines()[0]
            if title in strip:
                break
            time.sleep(.05)
        else:
            raise AssertionError(strip)
        tab = info("#{@mallee_tab}")
        assert tab == f"{title} More detail", (tab, strip, info("#{window_index} #{pane_id} #{pane_title}"), t.tmux("capture-pane", "-pt", t.target))
    assert all(title in strip for title in titles) and strip.count("×") == 1, strip
    assert strip.index(titles[1]) - strip.index(titles[0]) == 39, strip
    print("PASS  two saved tasks in one checkout stay distinct, literal and aligned")

    # The + menu's pickers: each in a window of its own, which goes when it is not needed.
    def agents():
        return subprocess.check_output(["tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"], "list-panes", "-a", "-F", "#{pane_id}"], env=env, text=True)

    def at(pane, windows):
        for _ in range(100):
            if (info("#{pane_id}"), info("#{session_windows}")) == (pane, windows): return
            time.sleep(.05)
        raise AssertionError((pane, windows, info("#{pane_id} #{session_windows} #{pane_current_command}"), t.tmux("capture-pane", "-pt", t.target)))

    t.keys("draft in hand")
    t.expect("draft in hand")
    mine, windows, running = info("#{pane_id}"), info("#{session_windows}"), agents()
    for key, shows in (("p", "Projects   ·"), ("m", "responding"), ("o", "find a conversation")):
        t.click("+ New tab")
        t.expect("Somewhere else")
        t.keys(key)
        t.expect(shows)
        assert info("#{session_windows}") == str(int(windows) + 1) and info("#{pane_id}") != mine
        t.keys("Escape")
        at(mine, windows)
        t.expect("draft in hand")
    # a thread that is open already: its window comes forward, and nothing starts (a tab has its title without "#[")
    reviews = lambda: len(re.findall(r"Review #?\[", t.tmux("capture-pane", "-pt", t.target)))
    named = reviews()
    t.click("+ New tab")
    t.expect("Somewhere else")
    t.keys("o")
    t.expect("find a conversation")
    t.keys("Review")
    # in the list too, not only on its tab
    for _ in range(100):
        if reviews() > named: break
        time.sleep(.05)
    t.keys("Enter")
    for _ in range(100):
        if info("#{@mallee_tab}").startswith("Review "): break
        time.sleep(.05)
    first = info("#{pane_id}")
    assert first != mine and info("#{@mallee_tab}").startswith("Review "), t.tmux("capture-pane", "-pt", t.target)
    at(first, windows)
    assert agents() == running, (running, agents())
    host("select-window", "-t", mine)
    t.expect("draft in hand")
    t.keys("C-u")
    print("PASS  the + menu opens a picker in a window of its own, finds an open thread's window and leaves the draft")

    folder = config / "agent"
    history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(folder))
    history.mkdir(parents=True, exist_ok=True)
    record = dict(type="user", cwd=str(folder), message=dict(content="Continue work\nSaved koala thread"))
    (history / "remember.jsonl").write_text(json.dumps(record) + "\n")
    host("new-window", "-c", str(checkout), "env", "MALLEE_START=koala", tui_terminal.BIN, "--thread", "remember")
    t.expect("Saved koala thread")
    assert (home / "remember.project").read_text() == str(checkout)
    assert (home / "thread-1.project").read_text() == ""
    print("PASS  opening a saved koala thread preserves the launching checkout")

    before = (home / "calls").read_text()
    blank = home / "plain"
    blank.mkdir()
    other = Terminal(home, "plain", cwd=blank)
    screen = other.expect("3 remote machines · Not checked")
    assert "responding" not in screen and "0/3" not in screen, screen
    other.click("Not checked")
    other.expect("Could not identify the project history")
    other.keys("Escape")
    other.expect("Resume conversation")
    assert "plain" not in (home / "calls").read_text()[len(before):]
    here = Terminal(home, "here", cwd=repo, args=("--here",))
    assert "Resume conversation" not in here.expect("claude · shop")
    print("PASS  skipped project validation never reports offline and --here still opens the folder")

    # Check the header against the folder recorded by the agent process.
    for tab, label, folder in [(other, "coordinator", config / "agent"), (here, "direct", repo)]:
        history = home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(folder))
        history.mkdir(parents=True, exist_ok=True)
        record = dict(type="user", cwd=str(folder), message=dict(content=label + "\nRead folder"))
        (home / "bin/claude").write_text(f'''#!/bin/sh
pwd > "$HOME/{label}.cwd"
printf '%s' "$MALLEE_KOALA_PROJECT" > "$HOME/{label}.project"
printf '%s' "$TMUX_PANE" > "$HOME/{label}.pane"
echo "? for shortcuts"
read -r words
printf '%s\\n' '{json.dumps(record)}' > "{history}/{label}.jsonl"
tmux set -p -t "$TMUX_PANE" @mallee_session {label}
if [ "{label}" = direct ]; then
    read -r start
    for question in "Which build?" "Which tests?" "Which tests?"; do
        printf '\\033[2J\\033[H%s\\n❯ 1. Basic\\n  2. All\\nEnter to select · ↑/↓ to navigate · Esc to cancel\\n' "$question"
        echo "$question" >> "$HOME/questions"
        read -r choice
    done
    printf '%s' "$choice" > "$HOME/choice"
fi
exec sleep 60
''')
        tab.keys(label, "Enter")
        tab.expect("Read folder")
        assert (home / f"{label}.cwd").read_text().strip() == str(folder)
        assert (home / f"{label}.project").read_text() == (str(blank) if tab is other else "")
    direct = here.expect("~/shop")
    assert "~/shop" in direct.splitlines()[2] and "mallee/agent" not in direct.splitlines()[2], direct
    other.tmux("resize-window", "-t", other.target, "-x", "186", "-y", "30")
    other.expect("Project ~/plain")
    for layout in ("Chat", "Canvas"):
        other.keys("C-n")
        header = other.expect(f"{layout} · ").splitlines()[2]
        assert "koala in ~/config/mallee/agent" in header and "Project ~/plain" in header, header
    other.tmux("resize-window", "-t", other.target, "-x", "46", "-y", "16")
    assert "koala in ~/config/mallee/agent" in other.expect("koala in", absent="Project ~/plain").splitlines()[2]
    other.tmux("resize-window", "-t", other.target, "-x", "40", "-y", "16")
    narrow = other.expect("…mallee/agent").splitlines()[2]
    assert "koala in …mallee/agent   ◨" in narrow, narrow
    print("PASS  the coordinator identifies its own folder and project, and --here runs in the checkout")

    pane = (home / "coordinator.pane").read_text()
    phone = [tui_terminal.BIN, "connect", "--koala", "--agent", "claude"]
    request = json.dumps(dict(id=1, method="reconnect", params=dict(id="coordinator", pane=pane)))
    mux = ["tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"]]

    def owner():
        return subprocess.check_output([*mux, "display", "-pt", pane, "#{@mallee_follower}"], env=env, text=True).strip()

    desktop = owner()
    assert desktop
    for folder, code in [(blank, None), (checkout, "gone")]:
        output = subprocess.check_output([*phone, "--new"], input=request + "\n", cwd=folder, env=env, text=True, timeout=10)
        replies = [row for row in map(json.loads, output.splitlines()) if isinstance(row, dict) and row.get("id") == 1]
        assert len(replies) == 1 and replies[0].get("code") == code and (replies[0].get("result") is True) == (code is None), replies
        assert owner() == desktop
    print("PASS  a phone can rejoin a desktop koala without taking ownership or crossing projects")
    for method in ("open", "attach"):
        switch = json.dumps(dict(id=1, method=method, params=dict(id="coordinator", pane=pane)))
        output = subprocess.check_output([*phone, "--new"], input=switch + "\n", cwd=blank, env=env, text=True, timeout=10)
        reply = next(r for r in map(json.loads, output.splitlines()) if isinstance(r, dict) and r.get("id") == 1)
        assert "reconnect" in reply.get("error", ""), reply
    print("PASS  desktop open and attach cannot steal a koala pane")

    # A koala started before project tags existed must still be joinable on upgrade.
    subprocess.run([*mux, "set-option", "-pu", "-t", pane, "@mallee_koala_project"], env=env, check=True)
    output = subprocess.check_output(phone, input="", cwd=blank, env=env, text=True, timeout=10)
    assert json.loads(output.splitlines()[1])["pane"] == pane and owner() == desktop, output
    print("PASS  automatic join prefers the untagged desktop and leaves it in charge")
    other.keys("/quit", "Enter")
    for _ in range(100):
        if other.target not in other.tmux("list-sessions", "-F", "#{session_name}").splitlines():
            break
        time.sleep(.05)
    else:
        raise AssertionError("koala terminal did not close")
    output = subprocess.check_output(phone, input="", cwd=blank, env=env, text=True, timeout=10)
    assert json.loads(output.splitlines()[1])["pane"] == pane, output
    print("PASS  an upgraded client finds the untagged koala")

    for reconnect in (True, False):
        args = phone + (["--new"] if reconnect else [])
        peers = [subprocess.Popen(args, cwd=blank, env=env, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
                 for _ in range(2)]
        try:
            opened = []
            for peer in peers:
                assert json.loads(peer.stdout.readline())["koala"] == 1
                opened.append(json.loads(peer.stdout.readline())["pane"])
            if reconnect:
                for peer in peers:
                    print(request, file=peer.stdin, flush=True)
                replies = [next(r for r in map(json.loads, peer.stdout) if isinstance(r, dict) and r.get("id") == 1)
                           for peer in peers]
                assert sum(r.get("code") == "occupied" for r in replies) == 1, replies
                won = [r.get("result") is True for r in replies]
            else:
                won = [p == pane for p in opened]
            assert won.count(True) == 1, won
            assert owner() == str(peers[won.index(True)].pid)
            peers[won.index(False)].communicate(timeout=5)
            assert owner() == str(peers[won.index(True)].pid)
        finally:
            for peer in peers:
                if peer.poll() is None:
                    peer.communicate(timeout=5)
        assert not owner(), owner()
    print("PASS  simultaneous reconnects and initial joins have one owner until it disconnects")
    subprocess.run([*mux, "kill-pane", "-t", pane], env=env, check=True)
    output = subprocess.check_output([*phone, "--new"], input=request + "\n", cwd=blank, env=env, text=True, timeout=10)
    assert any(r.get("code") == "gone" for r in map(json.loads, output.splitlines()) if isinstance(r, dict)), output
    print("PASS  closed pane returns gone instead of a retryable refusal")

    # Only the question changes. The pane, worktree and two numbered buttons stay identical.
    pane = (home / "direct.pane").read_text()

    def press(*keys):
        subprocess.run(["tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"], "send-keys", "-t", pane, *keys],
                       env=env, timeout=5, check=True)

    def prompt(question):
        here.expect(question)
        with subprocess.Popen([tui_terminal.BIN, "connect"], cwd=repo, env=env, text=True,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as stream:
            assert json.loads(stream.stdout.readline())["connect"] == 1  # (and its heartbeat)
            trees = json.loads(stream.stdout.readline())
            stream.communicate(timeout=5)
        return next(w["inbox"].get("prompt") for tree in trees for w in tree["windows"] if w["pane"] == pane)

    def named(request):
        """As claude's hook names its question."""
        for key, value in dict(permission=request, state="asks").items():
            subprocess.run([*mux, "set-option", "-p", "-t", pane, "@mallee_" + key, value], env=env, check=True)

    counts = subprocess.check_output([*mux, "display", "-pt", pane, "#{pane_output_generation}"], env=env, text=True).strip()
    press("Enter")
    if not counts:
        # a tmux before 3.8 can't tell a question from the next one in the same words: no id, and no answer from afar
        assert prompt("Which build?") is None
        refused = subprocess.run([tui_terminal.BIN, "worktree", "inbox-answer", repo, "shop", pane, "any", "1"], cwd=repo, env=env,
                                 capture_output=True, text=True, timeout=10)
        assert refused.returncode and "Answer it in Terminal" in refused.stderr, refused
        named("one")
    old = prompt("Which build?")
    if not counts: named("two")
    press("1", "Enter")
    previous = prompt("Which tests?")
    assert previous == prompt("Which tests?")
    if not counts: named("three")
    press("1", "Enter")
    for _ in range(100):
        if len((home / "questions").read_text().splitlines()) == 3:
            break
        time.sleep(.02)
    current = prompt("Which tests?")
    assert previous != current, "identical-looking questions reused the same prompt id"
    requests = [dict(id=n, method="inbox-answer", params=dict(worktree="shop", pane=pane, prompt=p, n=n))
                for n, p in enumerate([old, current], 1)]
    requests.insert(1, dict(id=3, method="inbox-answer", params=dict(worktree="shop", pane=pane, prompt=previous, n=1)))
    output = subprocess.check_output([tui_terminal.BIN, "connect", "--koala", "--new"], cwd=repo, env=env,
                                     input="".join(json.dumps(r) + "\n" for r in requests), text=True, timeout=10)
    replies = [r for r in map(json.loads, output.splitlines()) if isinstance(r, dict) and "id" in r]
    assert all("question changed" in r["error"] for r in replies[:2]) and "Answered claude" in replies[2].get("result", ""), replies
    # (its shell writes what it read a moment after it took the key)
    for _ in range(100):
        if (home / "choice").exists() and (home / "choice").read_text(): break
        time.sleep(.02)
    assert (home / "choice").read_text() == "2"
    print("PASS  the phone can answer only the current question in the same project pane")


tui_terminal.ends_cleanly()
with tempfile.TemporaryDirectory(prefix="mallee-koala-", dir="/tmp") as folder:
    root = Path(folder).resolve()
    try:
        exercise(root)
    finally:
        tui_terminal.end_servers(root)
