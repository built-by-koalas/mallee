"""Threads driven over their protocols, played end to end against the stand-ins, with a picture of each step.
python3 tests/protocol_play.py <mallee> <pictures' folder> [agent …]   (in a container: tmux, chromium, playwright)
Stand-ins: tests/acp_stand.py as grok, opencode and agy; crates/driver/src/wire/codex/stand_in.py as codex."""
from __future__ import annotations

import html
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parent.parent
BIN, OUT = str(Path(sys.argv[1]).resolve()), Path(sys.argv[2]).resolve()
# (codex:<kind> plays a request of that kind, which can only be refused)
AGENTS = sys.argv[3:] or ["grok", "opencode", "agy", "codex", "codex:writeStdin", "codex:later", "codex:unanswered",
                        "grok:resume", "opencode:resume", "agy:resume", "codex:resume"]
sys.argv = [sys.argv[0], BIN]
sys.path.insert(0, str(ROOT / "tests"))
import tui_terminal  # noqa: E402  (reads the program from argv)

# What each stand-in asks a permission at.
TASK = {"grok": "stand:ask", "opencode": "stand:ask", "agy": "stand:ask", "codex": "run"}
COLOURS = ["#1d1f21", "#cc6666", "#b5bd68", "#f0c674", "#81a2be", "#b294bb", "#8abeb7", "#c5c8c6",
           "#969896", "#ff7b7b", "#d7e07a", "#ffd97a", "#9cc4ea", "#d6b4dc", "#a6e3da", "#ffffff"]


def colour(n: int) -> str:
    if n < 16: return COLOURS[n]
    if n < 232:
        r, g, b = ((n - 16) // 36, (n - 16) // 6 % 6, (n - 16) % 6)
        return "#%02x%02x%02x" % tuple(v and 55 + v * 40 for v in (r, g, b))
    return "#%02x%02x%02x" % ((8 + (n - 232) * 10,) * 3)


def as_html(screen: str) -> str:
    """`capture-pane -e`, its SGR colours and weight kept."""
    out, style = [], {}
    for part in re.split(r"(\x1b\[[0-9;:]*m)", screen):
        if part.startswith("\x1b["):
            codes = [int(c or 0) for c in re.split("[;:]", part[2:-1])]
            while codes:
                c = codes.pop(0)
                if c == 0: style = {}
                elif c == 1: style["font-weight"] = "bold"
                elif c in (38, 48) and codes:
                    kind = codes.pop(0)
                    value = colour(codes.pop(0)) if kind == 5 else "#%02x%02x%02x" % tuple(codes.pop(0) for _ in range(3))
                    style["color" if c == 38 else "background"] = value
                elif 30 <= c <= 37: style["color"] = colour(c - 30)
                elif 90 <= c <= 97: style["color"] = colour(c - 82)
                elif 40 <= c <= 47: style["background"] = colour(c - 40)
                elif c == 39: style.pop("color", None)
                elif c == 49: style.pop("background", None)
        elif part:
            css = ";".join(f"{k}:{v}" for k, v in style.items())
            out.append(f'<span style="{css}">{html.escape(part)}</span>')
    return ('<body style="margin:0;background:#1d1f21"><pre style="margin:0;padding:12px;color:#c5c8c6;'
            'font:14px/1.25 "DejaVu Sans Mono",monospace;display:inline-block">' + "".join(out) + "</pre>")


# (the agent's own screen as its stand-in draws it: the mode line mallee reads to come back)
SCREENS = {"grok": "╭────╮\n│ ❯  │\n╰── Grok 4.7 (high) ─╯\nShift+Tab:mode", "opencode": "  ┃ \n  ┃\n  ┃  Build · stand\n  ╹▀▀▀▀", "agy": "────────\n> \n────────\n? for shortcuts        stand · shop", "codex": "────────\n› Ask Codex to do anything\n────────\n  gpt-6 · ~/shop"}


def stands(home: Path) -> None:
    """Each agent: its protocol stand-in when started as one, else a screen of its own that stays."""
    bin_, real = home / "bin", home / "stand-bin"
    bin_.mkdir(parents=True)
    real.mkdir()
    for name, screen in SCREENS.items():
        source = "crates/driver/src/wire/codex/stand_in.py" if name == "codex" else "tests/acp_stand.py"
        shutil.copy(ROOT / source, real / name)
        (real / name).chmod(0o700)
        (bin_ / name).write_text(f"""#!/bin/sh
case " $* " in *" stdio "*|*" acp "*|*" app-server "*|*" --version "*) exec "{real / name}" "$@";; esac
printf '%s\\n' "$@" > "$HOME/{name}-terminal-argv"
printf '%s own terminal, a stand-in\\n\\n%b\\n' {name} '{screen.replace(chr(10), chr(92) + "n")}'
exec sleep 600
""")
        (bin_ / name).chmod(0o700)


def refused(t, page_of, mallee, home: Path, out: Path, name: str) -> None:
    """A card that can only be refused: no key, click or command says yes to it."""
    def waits() -> None:
        time.sleep(1)
        assert "asks" in mallee("sub", "list"), "it was answered"
    shown = t.tmux("capture-pane", "-pt", "look")
    assert "Not a new command" in shown and "Yes" not in shown and "❯ 1" not in shown and "Send to " not in shown, shown
    for key in ("Enter", "y", "2", "Enter"):
        t.keys(key)
    waits()
    mallee("sub", "answer", "till", "2", may_fail=True)
    mallee("sub", "answer", "till", "yes", may_fail=True)
    waits()
    page = page_of()
    card = page.locator("section.q")
    assert not card.get_by_role("button", name=re.compile("^(Allow|Yes|Approve|Once|Always|Start)")).count(), card.inner_text()
    assert card.inner_text().count("can only be refused") == 1, card.inner_text()
    assert "Answer in Terminal" not in t.tmux("capture-pane", "-pt", "look"), "it leads nowhere here"
    assert "open this thread in mallee in the terminal" not in card.inner_text(), "sent to the terminal for a yes it has not"
    for key in ("Enter", "y", "2", "Enter"):
        page.keyboard.press(key)
    waits()
    page.screenshot(path=out / f"{name}-browser-asks.png")
    card.get_by_text("No", exact=True).first.click()
    time.sleep(1)
    send = card.get_by_role("button", name=re.compile("^Send"))
    if send.count(): send.first.click()
    card.wait_for(state="detached", timeout=15000)
    page.close()
    told = "".join(f.read_text() for f in (home / ".cache/mallee/streams").glob("w-*/in.jsonl"))
    assert '"decision":"decline"' in told and '"decision":"accept' not in told, told


def resumed(t, mallee, own, home: Path, in_browser, in_env: dict) -> None:
    """A stopped thread, and a closed one, go on over the protocol with the same session: never in a terminal of its own."""
    def took_up() -> list[str]:
        """The session of every stream that took one up."""
        found = []
        for sent in (home / ".cache/mallee/streams").glob("w-*/in.jsonl"):
            for line in sent.read_text().splitlines():
                said = json.loads(line)
                if said.get("method") in ("session/resume", "session/load", "thread/resume"):
                    found.append(said["params"].get("sessionId") or said["params"]["threadId"])
        return found

    def shows(*words: str) -> str:
        for _ in range(30):
            shown = t.tmux("capture-pane", "-pt", "look")
            if all(w in shown for w in words):
                return shown
            time.sleep(1)
        raise AssertionError(f"not shown: {words}\n{t.tmux('capture-pane', '-pt', 'look')}")

    shows("hello shop")
    time.sleep(3)
    mallee("sub", "stop", "till")
    shows("your next message goes on")
    t.tmux("send-keys", "-t", "look", "-l", "again shop")
    t.keys("Enter")
    time.sleep(6)
    assert not own(), "it went on in a terminal of its own:\n" + t.tmux("capture-pane", "-pt", "look") + own() + "\n".join(f"{p.parent.name} {p.name}: {p.read_text()[:300]}" for p in (home / ".cache/mallee/streams").glob("w-*/*") if p.name in ("labels.json", "labels.closed", "session", "mode", "session.json", "in.jsonl", "refused", "held"))
    assert len(took_up()) == 1, f"its session was not taken up over the protocol: {took_up()}\n{t.tmux('capture-pane', '-pt', 'look')}"
    # every message of the person's is there, the earlier ones too
    shows("hello shop", "again shop")
    time.sleep(12)
    # once: it is not drawn again as one still on its way (the side list's line and the stand-in's reply say the words too)
    shown = t.tmux("capture-pane", "-pt", "look")
    assert "unconfirmed" not in shown and shown.count("again shop") <= 3, f"said twice, or never seen to arrive:\n{shown}"
    # and in the browser: each message once
    talk = in_browser()
    assert "hello shop" in talk and "again shop" in talk and "unconfirmed" not in talk, talk
    listed = mallee("sub", "list", "--all", "--json")
    assert '"till"' in listed, f"its name is lost: {listed}\n" + t.tmux("capture-pane", "-pt", "look") + "\n".join(f"{p.parent.name}/{p.name}: {p.read_text()[-400:]}" for p in sorted((home / ".cache/mallee/streams").glob("w-*/*")) if p.name != "session.json")
    mallee("sub", "close", "till")
    # asked twice at once (a person and a lead): one takes it up, the other is told, and one agent is started
    two = [subprocess.Popen([BIN, "sub", "resume", "till"], cwd=home.parent / "shop", env=in_env, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE) for _ in range(2)]
    answers = [(p.wait(timeout=60), p.stdout.read() + p.stderr.read()) for p in two]
    assert sorted(code == 0 for code, _ in answers) == [False, True], answers
    time.sleep(4)
    assert not own(), "resumed in a terminal of its own"
    t.click("till")
    shows("hello shop", "again shop")
    assert len(took_up()) == 2 and len(set(took_up())) == 1, f"not the same session: {took_up()}"
    modes = {p.read_text() for p in (home / ".cache/mallee/streams").glob("w-*/mode")}
    assert len(modes) == 1, f"another mode: {modes}"


def unanswered(t, mallee, said: list[str], home: Path, serve, look) -> None:
    """Codex takes a lead's second message and says nothing: it is there once, the lead is told to look, and nothing sends it
    again, a mallee started anew included."""
    def sends() -> list[str]:
        return [line for sent in (home / ".cache/mallee/streams").glob("w-*/in.jsonl") for line in sent.read_text().splitlines()
                if '"unanswered"' in line and '"turn/' in line]
    mallee("sub", "ask", "till", "unanswered", may_fail=True)
    assert " -> 0\n" not in said[-1] and "may already be" in said[-1] and "look before you send it again" in said[-1], said[-1]
    assert len(sends()) == 1, sends()
    serve()
    time.sleep(10)
    mallee("web", "stop")
    t.tmux("kill-session", "-t", "look")
    serve()
    again = look()
    again.click("till")
    time.sleep(20)
    assert len(sends()) == 1, f"sent again: {sends()}"
    assert "steered: unanswered" in again.tmux("capture-pane", "-pt", "look"), again.tmux("capture-pane", "-pt", "look")


def play(agent: str, browser) -> list[str]:
    agent, _, kind = agent.partition(":")
    name = f"{agent}-{kind}" if kind else agent
    task = "slow" if kind == "unanswered" else "hello shop" if kind == "resume" else f"kind-{kind}" if kind else TASK[agent]
    said: list[str] = []
    root = Path(tempfile.mkdtemp(prefix="pp-", dir="/tmp"))
    home, repo = root / "home", root / "shop"
    stands(home)
    (home / "config/mallee").mkdir(parents=True)
    repo.mkdir()
    env = {**tui_terminal.environment(home), "XDG_CACHE_HOME": str(home / ".cache"),
           "ACP_STAND_HOME": str(home / "stand")}
    for args in (["init", "-q", "-b", "main"], ["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-q", "--allow-empty", "-m", "shop"]):
        subprocess.run(["git", *args], cwd=repo, env=env, check=True)

    def mallee(*args: str, may_fail: bool = False) -> str:
        done = subprocess.run([BIN, *args], cwd=repo, env=env, text=True, capture_output=True, timeout=60)
        said.append(f"$ mallee {' '.join(args)} -> {done.returncode}\n{done.stdout}{done.stderr}")
        assert may_fail or done.returncode == 0, said[-1]
        return done.stdout

    def tmux(*args: str) -> str:
        return subprocess.run(["tmux", "-S", env["MALLEE_MUX_TMUX_SOCKET"], *args], env=env, text=True, capture_output=True, timeout=10).stdout

    def picture(what: str, screen: str) -> None:
        page = browser.new_page(viewport={"width": 1100, "height": 700})
        page.set_content(as_html(screen))
        page.locator("pre").screenshot(path=OUT / f"{name}-{what}.png")
        page.close()

    def own() -> str:
        """What the panes running the agent's own screen show."""
        ids = tmux("list-panes", "-a", "-F", "#{pane_id}").split()
        return "".join(s for i in ids if "own terminal, a stand-in" in (s := tmux("capture-pane", "-pt", i)))

    web = None
    try:
        mallee("sub", "start", agent, "--mode", "ask", "--name", "till", task)
        time.sleep(2)
        listed = mallee("sub", "list", "--json")
        initial = json.loads(listed)[0]
        assert '"w-' in listed or "sw-" in listed, f"no pane-less thread:\n{listed}"
        panes = tmux("list-panes", "-a", "-F", "#{pane_current_command}")
        assert not panes.strip(), f"a tmux pane was made for it:\n{panes}"

        # the terminal: the thread, its question, the answer
        t = tui_terminal.Terminal(home, "look", cwd=repo, binary="env", args=(f"ACP_STAND_HOME={home / 'stand'}", BIN))
        def screen() -> str: return t.tmux("capture-pane", "-epNt", "look")
        t.expect(tui_terminal.READY)
        t.click("till")
        time.sleep(3)
        picture("terminal-asks", screen())
        if kind == "unanswered":
            def serve() -> None:
                nonlocal web
                if web:
                    web.kill(); web.wait()
                web = subprocess.Popen([BIN, "web", "--serve"], cwd=repo, env=env, stdout=subprocess.PIPE, text=True, start_new_session=True)
                assert web.stdout and web.stdout.readline() == "ready\n", "mallee web did not start"

            def look():
                again = tui_terminal.Terminal(home, "look", cwd=repo, binary="env", args=(f"ACP_STAND_HOME={home / 'stand'}", BIN))
                again.expect(tui_terminal.READY)
                return again

            unanswered(t, mallee, said, home, serve, look)
            return said
        if kind == "resume":
            def in_browser() -> str:
                nonlocal web
                web = subprocess.Popen([BIN, "web", "--serve"], cwd=repo, env=env, stdout=subprocess.PIPE, text=True, start_new_session=True)
                assert web.stdout and web.stdout.readline() == "ready\n", "mallee web did not start"
                page = browser.new_page(viewport={"width": 1200, "height": 800})
                page.goto(re.search(r"http://\S+", mallee("web", "--no-open"))[0])
                page.get_by_role("navigation", name="Threads").get_by_text(task).first.click()
                page.get_by_role("main").get_by_text("again shop").first.wait_for(timeout=15000)
                time.sleep(1.5)
                page.screenshot(path=OUT / f"{name}-browser-resumed.png")
                said_there = page.get_by_role("main").inner_text()
                page.close()
                return said_there
            resumed(t, mallee, own, home, in_browser, env)
            picture("terminal-resumed", screen())
            mallee("sub", "stop", "till", may_fail=True)
            return said
        if kind:
            def page_of():
                nonlocal web
                web = subprocess.Popen([BIN, "web", "--serve"], cwd=repo, env=env, stdout=subprocess.PIPE, text=True, start_new_session=True)
                assert web.stdout and web.stdout.readline() == "ready\n", "mallee web did not start"
                page = browser.new_page(viewport={"width": 1200, "height": 800})
                page.goto(re.search(r"http://\S+", mallee("web", "--no-open"))[0])
                page.get_by_role("navigation", name="Threads").get_by_text(task).first.click()
                page.locator("section.q").wait_for(timeout=15000)
                time.sleep(1.5)
                return page
            refused(t, page_of, mallee, home, OUT, name)
            picture("terminal-answered", screen())
            return said
        # a command is drawn as one: its heading, and it as a block
        assert "Run this command?" in t.tmux("capture-pane", "-pt", "look"), "the command is not drawn as one"
        assert "Answer in Terminal" not in t.tmux("capture-pane", "-pt", "look"), "it leads nowhere here"
        # (the card's own lines: the side list's preview is the request's words as they are)
        card = [l.split("\u2502")[0] for l in t.tmux("capture-pane", "-pt", "look").splitlines() if l.lstrip().startswith("\u258c")]
        assert card, "no card to read"
        # the request's text is whole, its own lines with it; another folder than the thread's is said under it
        if agent == "codex":
            assert any("in: /w" in l for l in card) and any("not this thread's folder" in l for l in card), card
        # nothing is chosen at first, so Enter at once sends nothing
        assert "❯ 1" not in (shown := t.tmux("capture-pane", "-pt", "look")) and "Send to " not in shown, shown
        t.keys("Enter")
        time.sleep(2)
        assert "asks" in mallee("sub", "list"), "Enter alone answered"
        mallee("sub", "screen", "till", may_fail=True)

        # the browser, on the same question
        web = subprocess.Popen([BIN, "web", "--serve"], cwd=repo, env=env, stdout=subprocess.PIPE, text=True, start_new_session=True)
        assert web.stdout and web.stdout.readline() == "ready\n", "mallee web did not start"
        url = re.search(r"http://\S+", mallee("web", "--no-open"))
        assert url, "no address"
        page = browser.new_page(viewport={"width": 1200, "height": 800})
        page.goto(url[0])
        page.get_by_role("navigation", name="Threads").get_by_text(task).first.click()
        page.locator("section.q").wait_for(timeout=15000)
        time.sleep(1.5)
        page.screenshot(path=OUT / f"{name}-browser-asks.png")
        # what was told it is there, transcript or none; and a command is drawn as claude's are
        assert not page.get_by_text("Nothing said yet").count(), "an empty talk after sending"
        assert "wants to run a command" in page.locator("section.q").inner_text(), "the command is not drawn as one"
        page.locator("section.q").get_by_text(re.compile("^(Deny|Reject|No|Decline|Cancel)")).first.click()
        time.sleep(1)
        send = page.locator("section.q").get_by_role("button", name=re.compile("^Send"))
        said.append("card: " + page.locator("section.q").inner_text())
        if send.count(): send.first.click()
        page.locator("section.q").wait_for(state="detached", timeout=15000)
        time.sleep(3)
        page.screenshot(path=OUT / f"{name}-browser-answered.png")
        ran = "make shop" if agent == "codex" else "echo stand-1"
        # (the talk folds its steps, as claude's)
        page.get_by_role("main").get_by_text("1 rejected").click()
        page.screenshot(path=OUT / f"{name}-browser-step.png")
        assert page.get_by_role("main").get_by_text(f"You refused {ran}").count(), "the command it asked about is no step of the talk"
        assert not page.get_by_role("main").get_by_text(f"Ran {ran}").count(), "said to have run, after a no"
        page.close()
        time.sleep(2)
        picture("terminal-answered", screen())

        # Codex attaches an interactive client to the existing app-server.
        if agent == "codex":
            native = tui_terminal.Terminal(home, "native", cwd=repo, binary=BIN, args=("sub", "terminal", "till"))
            try:
                picture("terminal-own", native.expect("codex own terminal, a stand-in"))
                args = (home / "codex-terminal-argv").read_text().splitlines()
                assert "--remote" in args and args[args.index("--remote") + 1].startswith("unix://"), args
                assert initial["session"] in args, args
            finally:
                native.tmux("kill-session", "-t", "=native")
            [back] = json.loads(mallee("sub", "list", "--json"))
            assert (back["session"], back["id"]) == (initial["session"], initial["id"]), back
            return said

        # the ACP agents switch from their protocol to a native pane and back
        mallee("sub", "terminal", "till")
        time.sleep(4)
        assert len(json.loads(mallee("sub", "list", "--json"))) == 1
        picture("terminal-own", screen())
        assert f"{agent} own terminal, a stand-in" in own(), "its own screen is not there"
        # the screen that showed it goes along
        assert "ended ·" not in (shown := t.tmux("capture-pane", "-pt", "look")), shown
        t.keys("C-\\")
        time.sleep(2)
        picture("terminal-own-screen", screen())
        assert f"{agent} own terminal, a stand-in" in t.tmux("capture-pane", "-pt", "look"), "ctrl-\\ does not show it"
        t.keys("C-\\")
        time.sleep(1)
        mallee("sub", "back", "till")
        time.sleep(4)
        picture("terminal-back", screen())
        assert not own(), "its terminal is still there"
        assert '"w-' in (listed := mallee("sub", "list", "--json")) or "sw-" in listed, listed
        assert "ended ·" not in (shown := t.tmux("capture-pane", "-pt", "look")), shown
    finally:
        subprocess.run(["tmux", "-S", str(root / "mux"), "kill-server"], env=env, capture_output=True, timeout=10)
        mallee("sub", "stop", "till", may_fail=True)
        (OUT / f"{name}.txt").write_text("\n".join(said))
        if web:
            subprocess.run([BIN, "web", "stop"], cwd=repo, env=env, timeout=60, capture_output=True)
            web.kill(); web.wait()
        tmux("kill-server")
    return said


def main() -> int:
    OUT.mkdir(parents=True, exist_ok=True)
    failed = 0
    with sync_playwright() as p:
        browser = p.chromium.launch()
        for agent in AGENTS:
            try:
                play(agent, browser)
                print(f"PASS  {agent}", flush=True)
            except Exception as e:  # each agent is played whatever became of the one before
                failed += 1
                print(f"FAIL  {agent}: {e}", flush=True)
        browser.close()
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
