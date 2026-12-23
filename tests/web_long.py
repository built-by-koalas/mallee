"""Run python3 tests/web_long.py target/debug/mallee [--browser=firefox] [part of a scene's name]: a long question, and what
waits after a Stop, and a line that is lost, in a real browser and in mallee's terminal at once. Needs web_harness.py and what that needs."""
from contextlib import suppress
import json
from pathlib import Path
import random
import re
import select
import socket
import subprocess
import tempfile
import threading
import time
from typing import Any, Callable

from playwright.sync_api import Browser, Error, Route, expect

import web_beside
from tui_terminal import BIN, Terminal, end_servers, ends_cleanly
from phone_home import mux
from web_harness import Mallee, Server, Window, main, window
from web_pages import in_one_place, inbox, once_in_the_box, tag, takes, types, with_mallee

# what a person sees moved though nobody scrolled it: the page itself, or a part that has no scroll bar of its own
SLID = """() => [document.scrollingElement, ...document.querySelectorAll("body, body *")].filter((e) => e.scrollTop > 0 &&
    (e === document.scrollingElement || !["auto", "scroll"].includes(getComputedStyle(e).overflowY)) && e.tagName !== "TEXTAREA").map((e) =>
    `${e.tagName}.${e.className} by ${Math.round(e.scrollTop)}`)"""


def list_top(w: Window) -> float:
    box = w.threads.bounding_box()
    assert box, "the list of threads isn't there"
    return box["y"]


def stands(w: Window, top: float, when: str) -> None:
    slid, now = w.page.evaluate(SLID), list_top(w)
    assert not slid and abs(now - top) < 1, f"{when}: the window slid away: {slid}, the list's top {top:.0f} -> {now:.0f}"


def wheel(w: Window, top: float, turn: int, there: str, steps: int = 200) -> None:
    for n in range(steps):
        if w.conversation.evaluate("e => " + there): return
        w.page.mouse.wheel(0, turn)
        w.wait(.12)
        stands(w, top, f"wheel, step {n + 1} of {turn}")
    assert steps < 200, "it does not scroll to its end"


def long_question(browser: Browser) -> None:
    """200 lines, read to their end with the wheel and allowed in the browser; asked again, the terminal says No
    while the browser's Yes is on its way. One key each, the late Yes goes nowhere, and the window stays where it is all the time."""
    with tempfile.TemporaryDirectory(prefix="mb-", dir="/tmp", ignore_cleanup_errors=True) as directory:
        root, g = Path(directory).resolve(), None
        try:
            g = web_beside.Both(root)
            def ran() -> str: return (g.home / "ran").read_text() if (g.home / "ran").exists() else ""
            with window(browser, Server(g.web.host, g.web.enter)) as w:
                w.open("Plant the peas")
                takes(w)
                top = list_top(w)
                g.say("run long 4")
                yes = w.choice("Yes")
                expect(yes).to_be_visible()
                g.t.expect("asks you ·")
                stands(w, top, "the question came")
                w.wait(1)
                w.card.get_by_role("button", name="Show the whole command").click()
                w.wait(.5)
                stands(w, top, "opened whole")
                w.conversation.hover(position={"x": 5, "y": 5})
                wheel(w, top, -2000, "e.scrollTop <= 0")
                wheel(w, top, 450, "e.scrollTop + e.clientHeight >= e.scrollHeight - 1")
                # (on at its end, where the thread takes no more of it: web-e2e's find on bf1059ef. Firefox wants a rest before)
                w.wait(2)
                for n in range(4):
                    w.page.mouse.wheel(0, 450)
                    w.wait(.15)
                w.wait(.5)
                stands(w, top, "four more turns at its end")
                high = w.page.evaluate("[document.scrollingElement.scrollHeight, innerHeight]")
                assert high[0] <= high[1] + 1, f"the page is higher than its window: {high}"
                w.pick("Yes")
                stands(w, top, "Yes chosen")
                w.wait(1.2)
                send = w.card.get_by_role("button", name="Send answer")
                expect(send).not_to_have_attribute("aria-disabled", "true")
                send.click()
                w.until("read, and not sent", ran)
                stands(w, top, "sent")
                assert ran() == "1", ran()

                # asked again 4 s later: another box, answered in the terminal while this window reads
                w.until("its end in the browser", lambda: not w.card.count())
                expect(w.choice("Yes")).to_be_visible()
                g.t.expect("asks you ·")
                w.wait(1)
                w.card.get_by_role("button", name="Show the whole command").click()
                w.wait(.5)
                w.conversation.hover(position={"x": 5, "y": 5})
                wheel(w, top, -2000, "e.scrollTop <= 0")
                wheel(w, top, 450, "e.scrollTop + e.clientHeight >= e.scrollHeight - 1")
                w.pick("Yes")
                w.wait(1.2)
                held: list[Route] = []
                def through(route: Route) -> None:
                    if (route.request.post_data_json or {}).get("method") == "answer": held.append(route)
                    else: route.continue_()
                w.page.route("**/api/do", through)
                w.card.get_by_role("button", name="Send answer").click()
                w.until("the browser's Yes never left", lambda: held)
                # (a command it can't show whole gets a no there, and no yes)
                g.t.expect("Don't run it")
                g.t.keys("Down")
                time.sleep(.5)
                g.t.keys("Enter")
                try: w.until("the terminal's No", lambda: len(ran()) == 2, 6)
                except AssertionError as e: raise AssertionError(f"{e}, its screen:\n{g.t.expect('')}") from None
                was = len(w.told("answer"))
                held[0].continue_()
                w.until("the late Yes got no answer", lambda: len(w.told("answer")) > was)
                late = w.told("answer")[-1]
                print(f"      the late Yes: {late}", flush=True)
                assert len(held) == 1 and '"error"' in late, f"a late Yes was taken: {late}, sent {len(held)} times"
                w.wait(2)   # (Firefox keeps a wheel that turns on one thing for that long)
                w.conversation.hover(position={"x": 5, "y": 5})
                for n in range(8):
                    w.page.mouse.wheel(0, 450)
                    w.wait(.2)
                    stands(w, top, f"answered in the terminal, wheel {n + 1}")
                expect(w.card).to_have_count(0)
                w.wait(2)
                stands(w, top, "after it all")
                # (its "Don't run it" is an Esc)
                assert ran() == "1\x1b", repr(ran())
        finally:
            try:
                if g: g.web.close()
            finally: end_servers(root)


def waits_after_a_stop(browser: Browser, words: str) -> None:
    """Stopped in the terminal while "then the reeds" waits in the page, then `words` are sent there. What waits never goes into
    a running turn, nor twice, nor away: it stays for the person's "Send now", or goes once the words' own turn is over."""
    with tempfile.TemporaryDirectory(prefix="mb-", dir="/tmp", ignore_cleanup_errors=True) as directory:
        root, g = Path(directory).resolve(), None
        try:
            g = web_beside.Both(root)
            with window(browser, Server(g.web.host, g.web.enter)) as w:
                w.open("Plant the peas")
                takes(w)
                g.works("work on the pond")
                w.box.fill("then the reeds")
                w.button("Send when done").click()
                w.until("it was never kept", lambda: '"result"' in "".join(w.told("queue")))
                g.t.keys("Escape")
                web_beside.until(lambda: "Interrupted" in g.agent("capture-pane", "-pt", "%0"), "the stop")
                w.wait(4)
                assert g.told() == ["Plant the peas", "work on the pond"], f"it went right after the stop: {g.told()}"
                g.say(words)
                # (the late one shows nothing for 10 s)
                went, start = None, time.monotonic()
                while time.monotonic() - start < 20:
                    if went is None and "then the reeds" in g.told() + g.steered(): went = time.monotonic() - start
                    w.wait(.2)
                assert not g.steered(), f"into a running turn: {g.steered()}"
                if words.startswith("/"): assert went is None, f"it went after a command, and nobody knew that this was over: {g.told()}"
                if went is None:
                    expect(w.page.get_by_role("main")).to_contain_text("then the reeds")
                    w.button("Send now").click()
                    w.until("Send now did nothing", lambda: "then the reeds" in g.told())
                    w.wait(2)
                print(f"      {'it stayed, and Send now sent it' if went is None else f'it went by itself after {went:.1f} s'}", flush=True)
                assert g.told() == ["Plant the peas", "work on the pond", words, "then the reeds"] and not g.steered(), (g.told(), g.steered())
        finally:
            try:
                if g: g.web.close()
            finally: end_servers(root)


def held_words_end(browser: Browser) -> None:
    """Answered in the terminal, and in the page before the agent has taken that key: the page's answer is refused, "if this
    stays". The agent gets one key, and those words leave with the question."""
    held = "the agent hasn't taken your answer yet"
    with tempfile.TemporaryDirectory(prefix="mb-", dir="/tmp", ignore_cleanup_errors=True) as directory:
        root, g = Path(directory).resolve(), None
        try:
            g = web_beside.Both(root)
            with window(browser, Server(g.web.host, g.web.enter)) as w:
                w.open("Plant the peas")
                takes(w)
                g.say("ask deafer")   # (reads nothing for 10 s)
                g.t.expect("Send to claude")
                w.pick("Integration")
                w.wait(1)
                before = g.keys()
                g.t.keys("1")
                w.wait(.5)
                g.t.keys("Enter")
                w.wait(.5)
                w.card.get_by_role("button", name="Send answer").click()
                expect(w.card).to_contain_text(held)
                w.until("the agent never took it", lambda: web_beside.answers(g), 20)
                expect(w.page.get_by_role("main")).not_to_contain_text(held, timeout=5_000)
                expect(w.card).to_have_count(0)
                w.wait(3)
                expect(w.page.get_by_role("main")).not_to_contain_text(held)
                assert g.keys() == before + b"1" and web_beside.answers(g) == ["Chosen 1"], (g.keys()[len(before):], web_beside.answers(g))
        finally:
            try:
                if g: g.web.close()
            finally: end_servers(root)


def held_words_end_window(browser: Browser) -> None:
    """Another window of the browser answers, and the first one takes the thread back before the agent has taken that key. It can
    send nothing there and says why; that leaves with the question, and no terminal is told of, for none answered."""
    held = ("the agent hasn't taken your answer yet", "One like this was answered already")
    with tempfile.TemporaryDirectory(prefix="mb-", dir="/tmp", ignore_cleanup_errors=True) as directory:
        root, g = Path(directory).resolve(), None
        try:
            g = web_beside.Both(root)
            server = Server(g.web.host, g.web.enter)
            with window(browser, server) as w:
                w.open("Plant the peas")
                takes(w)
                with window(browser, server, beside=w) as other:
                    other.open("Plant the peas")
                    takes(other)
                    g.say("ask taker")   # (acts on a key 10 s after it)
                    other.pick("Integration")
                    before = g.keys()
                    other.wait(1)
                    other.card.get_by_role("button", name="Send answer").click()
                    web_beside.until(lambda: g.keys() == before + b"2", "the other window's key")
                    takes(w)
                    expect(w.card).to_be_visible(timeout=3_000)
                    expect(w.card).to_contain_text(held[1])
                    expect(w.choice("Unit")).to_be_disabled()
                    expect(w.card.get_by_role("button", name="Send answer")).to_have_count(0)
                    assert not web_beside.answers(g), "the agent took it too early, so this shows nothing"
                    w.until("the agent never took it", lambda: web_beside.answers(g), 20)
                    w.wait(4)
                    for page in (w, other):
                        takes(page)
                        page.wait(2)
                        expect(page.conversation).to_contain_text("Chosen 2")
                        expect(page.card).to_have_count(0)
                        said = page.page.get_by_role("main").inner_text()
                        assert not any(h in said for h in held) and "answered in the terminal" not in said, said[-600:]
                    assert g.keys() == before + b"2" and web_beside.answers(g) == ["Chosen 2"], (g.keys()[len(before):], web_beside.answers(g))
        finally:
            try:
                if g: g.web.close()
            finally: end_servers(root)


def inbox_stays_read(browser: Browser, m: Mallee) -> None:
    """Only the browser is open, and a turn ends in another thread: it is in the Inbox. Opened, it is gone, and stays gone with
    a terminal beside it."""
    m.agent("Count the pears")
    pane = m.agent("work")
    unread = m.home / "config/mallee/unread"
    def kept() -> str: return unread.read_text() if unread.exists() else ""
    with window(browser, m) as w:
        w.open("Count the pears")
        w.wait(3)
        types(m, pane, "finish")
        w.until("it isn't done", lambda: tag(m, pane, "state") == "done")
        them = inbox(w)
        done = them.get_by_role("region", name="Done, not looked at yet")
        expect(done).to_contain_text("work \u00b7 claude \u00b7 garden")
        expect(done.get_by_role("listitem")).to_have_count(1)
        w.wait(4)
        expect(done).to_contain_text("work \u00b7 claude \u00b7 garden")   # (to see it there is not to have looked at it)
        assert tag(m, pane, "turn") == "unread" or pane in kept(), "nowhere is it kept as unread, so its end shows nothing"
        done.get_by_role("link").click()
        expect(w.title).to_have_text("work")
        w.wait(2)
        expect(inbox(w)).to_contain_text("Nothing waits for you")
        t = Terminal(m.home, cwd=m.repo)
        t.expect("Inbox")
        for _ in range(12):
            w.wait(1)
            expect(them).to_contain_text("Nothing waits for you")
            assert pane not in kept(), f"unread again: {kept()}"
            assert tag(m, pane, "turn") != "unread", "unread again for who comes next"
        w.open("Count the pears")
        expect(inbox(w)).to_contain_text("Nothing waits for you")


def right_of(t: Terminal) -> str:
    """What the terminal shows under its tabs, beside its list of threads."""
    return "\n".join(line.split("\u2502", 1)[-1] for line in t.tmux("capture-pane", "-p", "-t", t.target).splitlines()[4:])


def reads_beside(browser: Browser, m: Mallee, at: str, read: str) -> None:
    """A terminal is open all the time, `at` its Inbox or in another thread. One turn ends and is read in the browser, or in the
    terminal; then another ends, and mallee marks what ended. What was read comes back in neither, nor in a terminal started anew,
    and what nobody looked at stays in both. (These agents have the mark on their pane; the file "unread", for those without
    hooks and on other machines, isn't written here.)"""
    m.agent("Count the pears")
    names = "Count the nuts", "Count the plums", "Count the figs"
    left, first, second = (m.agent(name, "work") for name in names)
    unread = m.home / "config/mallee/unread"
    def kept(pane: str) -> bool: return tag(m, pane, "turn") == "unread" or unread.exists() and any(line.endswith("#" + pane) for line in unread.read_text().splitlines())
    t = Terminal(m.home, cwd=m.repo)
    t.expect("Count the figs")
    def rests_at(where: str) -> None:
        if where == "inbox": t.keys("C-l"); web_beside.until(lambda: re.search("waits on you|need you|to look at|just now", right_of(t)), lambda: right_of(t))
        else: t.click("Count the pears"); web_beside.until(lambda: "Reply to Count the pears" in right_of(t), lambda: right_of(t))
    rests_at(at)
    with window(browser, m) as w:
        def shows(*those: str) -> None:
            """Exactly these are unread in the browser."""
            them = inbox(w)
            for name in names: expect(them.get_by_role("link", name=re.compile(name))).to_have_count(1 if name in those else 0, timeout=8_000)
        def told(*those: str) -> None:
            """And in the terminal's Inbox."""
            rests_at("inbox")
            web_beside.until(lambda: all((name in right_of(t)) == (name in those) for name in names), lambda: f"the terminal should have {those}:\n{right_of(t)}")
        w.open("Count the pears")
        w.wait(3)
        types(m, left, "finish")
        types(m, first, "finish")
        shows(names[0], names[1])
        if at == "inbox": told(names[0], names[1])
        if read == "browser": w.open(names[1])
        else: t.click(names[1]); w.wait(2)
        w.until("it was read, and is kept as unread", lambda: not kept(first))
        shows(names[0])
        if read == "terminal": rests_at(at)
        types(m, second, "finish")
        w.until("the second is kept nowhere as unread", lambda: kept(second))
        for _ in range(10):
            w.wait(1)
            assert not kept(first), "what was read is unread again"
        shows(names[0], names[2])
        told(names[0], names[2])
        t.tmux("kill-session", "-t", t.target)
        t = Terminal(m.home, cwd=m.repo)
        t.expect("What should koala work on?")
        told(names[0], names[2])
        w.wait(3)
        shows(names[0], names[2])
        assert not kept(first) and kept(left) and kept(second), (kept(left), kept(first), kept(second))


def read_in_browser_terminal_in_thread(browser: Browser, m: Mallee) -> None: reads_beside(browser, m, "thread", "browser")


def read_in_browser_terminal_in_inbox(browser: Browser, m: Mallee) -> None: reads_beside(browser, m, "inbox", "browser")


def read_in_terminal_from_thread(browser: Browser, m: Mallee) -> None: reads_beside(browser, m, "thread", "terminal")


def read_in_terminal_from_inbox(browser: Browser, m: Mallee) -> None: reads_beside(browser, m, "inbox", "terminal")


# agy or grok, by the name it is started with. It has no hooks and sets no state on its pane: only its screen tells what it does,
# drawn as in mallee's own tests of the two. It works until the file "go" is there; then it is done, or with "ask" asks first.
BARE = r"""#!/usr/bin/env python3
import json, os, sys, time, tty
from pathlib import Path
home, pane, cwd, agent = Path.home(), os.environ["TMUX_PANE"], os.getcwd(), Path(sys.argv[0]).name
cid, step, rule = agent + "-" + pane[1:], 0, "─" * 100
if agent == "agy":
    base = home / ".gemini/antigravity-cli"
    log = base / "brain" / cid / ".system_generated/logs/transcript_full.jsonl"
    (base / "presence").mkdir(parents=True, exist_ok=True)
    held = open(base / "presence" / (cid + ".lock"), "w")
else:
    host = home / ".grok/agent-host"
    log = host / "projects" / "".join(c if c.isascii() and c.isalnum() else "-" for c in cwd).lstrip("-") / "agent-transcripts" / cid / (cid + ".jsonl")
    (host / "sessions" / cid).mkdir(parents=True, exist_ok=True)
    (host / "session-leases").mkdir(exist_ok=True)
    (host / "session-leases" / cid).write_text(str(os.getpid()))
log.parent.mkdir(parents=True, exist_ok=True)
def write(**row):
    with log.open("a") as out: print(json.dumps(row), file=out)
def says(role, text="", **call):
    global step
    step += 1
    if agent == "agy":
        now = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
        if role == "user": write(step_index=step, type="USER_INPUT", source="USER_EXPLICIT", created_at=now, content="<USER_REQUEST>\n" + text + "\n</USER_REQUEST>")
        else: write(step_index=step, type="PLANNER_RESPONSE", source="MODEL", created_at=now, **(dict(tool_calls=[dict(name="ask_question", args=call)]) if call else dict(content=text)))
    else: write(role=role, message=dict(content=[dict(type="tool_use", id="q1", name="AskQuestion", input=call) if call else dict(type="text", text="<user_query>" + text + "</user_query>" if role == "user" else text)]))
def draw(*rows): print("\033[2J\033[H" + "\n".join(rows), end="", flush=True)
def foot(works):
    if agent == "agy": return rule, ">", rule, ("esc to cancel" if works else "? for shortcuts") + "        auto · Gemini 4 Neon · low"
    return "  ╭" + "─" * 60 + "╮", "  │ ❯" + " " * 58 + "│", "  ╰" + "─" * 40 + " Grok 4.7 (high) ─╯", "  Shift+Tab:mode  │  " + ("Ctrl+c:cancel  │  " if works else "") + "Ctrl+x:shortcuts"
print("❯ ", flush=True)
words = sys.stdin.readline().strip()
if agent == "agy":
    with (base / "history.jsonl").open("a") as out: print(json.dumps(dict(conversationId=cid, workspace=cwd)), file=out)
else: (host / "sessions" / cid / "meta.json").write_text(json.dumps(dict(title=words)))
says("user", words)
with (home / ("chat-" + home.name + "-" + pane[1:] + ".input")).open("a") as out: print(words, file=out)
tty.setcbreak(0)
said = "> " + words if agent == "agy" else "  ❯ " + words
n = 0
while not (home / "go").exists():
    spin = "⣻⢿⡿⣟"[n % 4] + "  Running command..." if agent == "agy" else "   " + "⠧⠇⠏⠋"[n % 4] + f" Thinking… {n * .3:.1f}s" + " " * 17 + f"{n * .3:.1f}s [stop]"
    draw(said, spin, *foot(True))
    n += 1
    time.sleep(.3)
if "ask" in words:
    says("assistant", questions=[dict(question="Which fruit?", options=[dict(label="Apple", description="Crisp."), dict(label="Pear", description="Soft.")])])
    if agent == "agy": draw(said, "", rule, "Question", rule, "Question 1/1: Which fruit?", "", "> 1. Apple", "  2. Pear", "  3. Write-in...", "", "  ↑/↓ Navigate · enter Select · esc Skip", "esc to cancel   auto · Gemini 4 Neon · low")
    else: draw(said, "", "  ┃  Which fruit?", "  ┃", "  ┃  1 (●) Apple", "  ┃  2 (○) Pear", "  ┃  z (○) Type your answer here", "  ┃", "  ┃  ↑/↓ navigate · y copy     Enter:submit")
    os.read(0, 1)
says("assistant", "Done with it.")
draw(said, "  Done with it.", *foot(False))
while True: time.sleep(60)
"""


def seen_at_work(w: Window, name: str) -> None:
    w.open("Count the pears")
    expect(w.thread(name).get_by_role("img", name="working")).to_have_count(1, timeout=15_000)   # (else nobody saw it work, and this shows nothing)


def without_hooks(browser: Browser, m: Mallee, agent: str, asks: bool) -> None:
    """An agent that never says its state, only the browser open and on another thread: that it is done, or asks, shows in the
    Inbox. Looked at, what is done leaves it."""
    program = m.home / "bin" / agent
    program.write_text(BARE)
    program.chmod(0o755)
    m.agent("Count the pears")
    name = "Paint the gate and ask" if asks else "Paint the gate"
    pane = m.agent(name, program=agent)
    mux(m.home, "set", "-pt", pane, "@mallee_conv", f"{agent}-{pane[1:]}")   # (as mallee's terminal leaves it there, once it has shown the thread)
    with window(browser, m) as w:
        seen_at_work(w, name)
        (m.home / "go").touch()
        them = inbox(w).get_by_role("region", name="Waits for you" if asks else "Done, not looked at yet")
        expect(them.get_by_role("link", name=re.compile(name))).to_have_count(1, timeout=20_000)
        expect(them).to_contain_text(f"{name} \u00b7 {agent} \u00b7 garden")
        if not asks:
            w.wait(4)
            expect(them.get_by_role("link", name=re.compile(name))).to_have_count(1)   # (to see it there is not to have looked at it)
        them.get_by_role("link", name=re.compile(name)).click()
        expect(w.title).to_have_text(name)
        if asks: expect(w.card).to_contain_text("Which fruit?")
        else:
            w.wait(3)
            expect(inbox(w)).to_contain_text("Nothing waits for you")
        assert tag(m, pane, "state") == "", f"it has a state after all: {tag(m, pane, 'state')}"


def agy_done(browser: Browser, m: Mallee) -> None: without_hooks(browser, m, "agy", asks=False)


def grok_done(browser: Browser, m: Mallee) -> None: without_hooks(browser, m, "grok", asks=False)


def agy_asks(browser: Browser, m: Mallee) -> None: without_hooks(browser, m, "agy", asks=True)


def grok_asks(browser: Browser, m: Mallee) -> None: without_hooks(browser, m, "grok", asks=True)


def begun_in_the_browser(browser: Browser, m: Mallee, agent: str) -> None:
    """agy or grok begun in the browser, with no terminal of mallee's ever: it is ONE thread, with its name, at work."""
    program = m.home / "bin" / agent
    program.write_text(BARE.replace('print("\u276f ", flush=True)', "draw(*foot(False)); print()"))   # (its box is there from the start)
    program.chmod(0o755)
    m.agent("Count the pears")
    with window(browser, m) as w:
        w.open("Count the pears")
        w.threads.get_by_role("link", name="New thread").or_(w.threads.get_by_role("button", name="New thread")).last.click()
        w.page.get_by_role("combobox", name="Agent").select_option(label=agent)
        w.page.get_by_role("combobox", name="Where it works").select_option(label="In the folder itself")
        w.page.get_by_role("textbox", name="What should be done").fill("Paint the gate")
        w.button("Start").click()
        works = w.threads.get_by_role("link").filter(has=w.page.get_by_role("img", name="working"))
        expect(works).to_have_count(1, timeout=20_000)
        expect(works).to_contain_text("Paint the gate", timeout=10_000)
        expect(w.title).to_have_text("Paint the gate")
        expect(w.thread("Paint the gate")).to_have_count(1)


def agy_begun(browser: Browser, m: Mallee) -> None: begun_in_the_browser(browser, m, "agy")


def grok_begun(browser: Browser, m: Mallee) -> None: begun_in_the_browser(browser, m, "grok")


# codex, pi or opencode, by the name it is started with, with mallee's REAL hooks as `mallee hooks on` wrote them: codex runs the
# commands of its hooks.json, for the others node loads the plugin and gets the events that the agent would send. It never sets a
# state by itself. It works until the file "go" is there. opencode is 1 or, with the file "opencode-2", 2, which loads another part.
HOOKED = r"""#!/usr/bin/env python3
import json, os, subprocess, sys, time, tty
from pathlib import Path
home, cwd, agent = Path.home(), os.getcwd(), Path(sys.argv[0]).name
config = Path(os.environ["XDG_CONFIG_HOME"])
kept = lambda: [json.loads(f.read_text()) for f in sorted((home / "opencode-kept").glob("ses_*.json"))]
if sys.argv[1:2] == ["api"]: sys.exit(print(json.dumps(dict(data=[k["info"] for k in kept()], cursor={}))))
if sys.argv[1:3] == ["session", "export"]: sys.exit(print(json.dumps(next(k for k in kept() if k["info"]["id"] == sys.argv[3]))))
if sys.argv[1:]: sys.exit(1)
pane = os.environ["TMUX_PANE"]
cid = ("ses_" if agent == "opencode" else agent + "-") + pane[1:]
two = agent == "opencode" and (home / "opencode-2").exists()
stamp = lambda: time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
def note(what):
    with (home / "fired").open("a") as out: print(agent, what, file=out)
if agent == "codex":
    hooks = json.loads((home / ".codex/hooks.json").read_text())["hooks"]
    def fire(name, **more):
        note(name)
        for entry in hooks.get(name, []):
            for hook in entry["hooks"]:
                subprocess.run(["/bin/sh", "-c", hook["command"]], input=json.dumps(dict(session_id=cid, cwd=cwd, hook_event_name=name, **more)), text=True, capture_output=True)
else:
    plugin = home / ".pi/agent/extensions/mallee-state.ts" if agent == "pi" else config / "opencode/plugins/mallee-state.js"
    helper = home / f"helper-{agent}.mjs"
    helper.write_text('''
import { createInterface } from "node:readline";
const [plugin, agent, id, cwd] = process.argv.slice(2), loaded = await import(plugin), heard = new Map();
let fire;
if (agent === "pi") {
  loaded.default({ on: (name, handler) => { heard.set(name, [...(heard.get(name) ?? []), handler]); } });
  const ctx = { sessionManager: { getSessionId: () => id } };
  fire = async ([name, event]) => { for (const h of heard.get(name) ?? []) await h({ type: name, ...event }, ctx); };
} else if (agent === "opencode 2") {
  await loaded.default.setup({ session: { hook: async (name, handler) => { heard.set(name, handler); return async () => {}; }, instructions: { entry: { put: async () => {} } } } });
  // and its window's own plugin, which says the session it shows
  let shown = { type: "home" };
  const own = await import(plugin.replace("mallee-state.js", "mallee-window/tui.js"));
  await own.default.setup({ ui: { router: { current: () => shown } }, data: { session: { get: (id) => ({ id }) } } });
  fire = async ([name, event]) => { shown = { type: "session", sessionID: event.sessionID }; await heard.get(name)?.(event); };
} else {
  const hooks = await loaded.MalleeStatePlugin({ directory: cwd });
  fire = async ([name, event]) => { await (name === "event" ? hooks.event({ event }) : hooks[name]?.(event, {})); };
}
console.log("loaded");
for await (const line of createInterface({ input: process.stdin })) { await fire(JSON.parse(line)); console.log("fired"); }
''')
    node = subprocess.Popen(["node", str(helper), str(plugin), "opencode 2" if two else agent, cid, cwd], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=(home / "node-says").open("a"), text=True)
    assert node.stdout.readline() == "loaded\n", (home / "node-says").read_text()
    def fire(name, **event):
        note(name + " " + str(event.get("type", "")))
        print(json.dumps([name, event]), file=node.stdin, flush=True)
        assert node.stdout.readline() == "fired\n", (home / "node-says").read_text()
        time.sleep(.2)   # (tmux is told beside it)
def says(role, text):
    if agent == "codex":
        log = home / time.strftime(f".codex/sessions/%Y/%m/%d/rollout-%Y-%m-%dT00-00-00-{cid}.jsonl")
        row = dict(type="response_item", timestamp=stamp(), payload=dict(type="message", role=role, content=[dict(type="input_text" if role == "user" else "output_text", text=text)]))
        first = dict(type="session_meta", timestamp=stamp(), payload=dict(id=cid, cwd=cwd))
    elif agent == "pi":
        log = home / ".pi/agent/sessions" / ("-" + cwd.replace("/", "-") + "--") / f"stamp_{cid}.jsonl"
        row, first = dict(type="message", timestamp=stamp(), message=dict(role=role, content=text)), dict(type="session", id=cid, cwd=cwd, timestamp=stamp())
    else:
        file, at = home / "opencode-kept" / (cid + ".json"), int(time.time() * 1000)
        file.parent.mkdir(exist_ok=True)
        was = json.loads(file.read_text()) if file.exists() else dict(info=dict(id=cid, title=text, location=dict(directory=cwd), time=dict(created=at, updated=at, busy=at, idle=0)), messages=[])
        was["messages"].append(dict(type="user", text=text, time=dict(created=at)) if role == "user" else dict(type="assistant", time=dict(created=at), content=[dict(type="text", text=text)]))
        was["info"]["time"].update(updated=at, **(dict(idle=at) if role != "user" else {}))
        file.write_text(json.dumps(was))
        data = Path(os.environ["XDG_DATA_HOME"]) / "opencode"
        data.mkdir(parents=True, exist_ok=True)
        with (data / "opencode.db").open("a") as db: print(cid, file=db)
        return
    log.parent.mkdir(parents=True, exist_ok=True)
    rows = ([] if log.exists() else [first]) + [row]
    with log.open("a") as out: out.writelines(json.dumps(x) + "\n" for x in rows)
def draw(works, *said):
    rule = "─" * 100
    foot = {"codex": ["• Working (3s • esc to interrupt)"] * works + [rule, "› ", rule, "  gpt-6 · ~/garden"],
            "pi": ["⠧ Working..."] * works + [rule, "", rule, "0.0%/1.0M (auto)              (radius) gemini-4-neon • xhigh"],
            "opencode": ["  ┃", "  ┃  Build · DeepSeek", "  ╹▀▀▀▀", "   ⬝⬝■■ esc interrupt                ctrl+p commands" if works else "                ctrl+p commands"]}[agent]
    print("\033[2J\033[H" + "\n".join([*said, "", *foot]), end="", flush=True)
if agent == "codex": fire("SessionStart", source="startup")
elif agent == "pi": fire("session_start")
print("❯ ", flush=True)
words = sys.stdin.readline().strip()
says("user", words)
if agent == "codex": fire("UserPromptSubmit", prompt=words); fire("PreToolUse", tool_name="exec_command"); fire("PostToolUse", tool_name="exec_command")
elif agent == "pi": fire("before_agent_start", systemPrompt=""); fire("agent_start")
elif two: fire("prompt", sessionID=cid)
else: fire("event", type="tui.session.select", properties=dict(sessionID=cid)); fire("chat.message", sessionID=cid); fire("event", type="session.status", properties=dict(sessionID=cid, status=dict(type="busy")))
with (home / ("chat-" + home.name + "-" + pane[1:] + ".input")).open("a") as out: print(words, file=out)
tty.setcbreak(0)
draw(True, words)
while not (home / "go").exists(): time.sleep(.2)
if (home / "asks").exists():
    print("\033[2J\033[H" + (home / "asks").read_text(), end="", flush=True)
    os.read(0, 1)
says("assistant", "Done with it.")
draw(False, words, "  Done with it.")
if agent == "codex": fire("Stop")
elif agent == "pi": fire("agent_end"); fire("agent_settled")
elif not two: fire("event", type="session.status", properties=dict(sessionID=cid, status=dict(type="idle"))); fire("event", type="session.idle", properties=dict(sessionID=cid))
while True: time.sleep(60)
"""


def with_real_hooks(browser: Browser, m: Mallee, agent: str, version: int = 1) -> None:
    """Only the browser open and on another thread: a turn of this agent ends, told by mallee's own hooks alone, and is in the Inbox."""
    for folder in (".codex", ".pi/agent", "config/opencode"): (m.home / folder).mkdir(parents=True, exist_ok=True)
    print(f"      {subprocess.run([BIN, 'hooks', 'on'], cwd=m.repo, env=m.env, text=True, capture_output=True, timeout=30, check=True).stdout.strip()[:300]!r}")
    if version == 2: (m.home / "opencode-2").touch()
    program = m.home / "bin" / agent
    program.write_text(HOOKED)
    program.chmod(0o755)
    m.agent("Count the pears")
    pane = m.agent("Paint the gate", program=agent)
    with window(browser, m) as w:
        seen_at_work(w, "Paint the gate")
        busy = tag(m, pane, "state")
        (m.home / "go").touch()
        w.wait(3)
        fired = (m.home / "fired").read_text().splitlines()
        print(f"      its state on the pane: {busy!r} at work, {tag(m, pane, 'state')!r} after it; events: {fired}")
        done = inbox(w).get_by_role("region", name="Done, not looked at yet")
        expect(done.get_by_role("link", name=re.compile("Paint the gate"))).to_have_count(1, timeout=20_000)
        done.get_by_role("link", name=re.compile("Paint the gate")).click()
        expect(w.title).to_have_text("Paint the gate")
        w.wait(3)
        expect(inbox(w)).to_contain_text("Nothing waits for you")


def codex_done(browser: Browser, m: Mallee) -> None: with_real_hooks(browser, m, "codex")


def pi_done(browser: Browser, m: Mallee) -> None: with_real_hooks(browser, m, "pi")


def opencode_1_done(browser: Browser, m: Mallee) -> None: with_real_hooks(browser, m, "opencode")


def opencode_2_done(browser: Browser, m: Mallee) -> None: with_real_hooks(browser, m, "opencode", version=2)


# opencode's two boxes, as in mallee's own tests of them
QUESTION = "\n".join(("  ┃  Questions", "  ┃", "  ┃  Red or blue?", "  ┃", "  ┃  1. Red", "  ┃     Choose red.", "  ┃  2. Blue", "  ┃     Choose blue.",
                      "  ┃  3. Type your own answer", "  ┃", "  ┃  ↑↓ select  enter submit  esc dismiss", "  ┃"))
PERMISSION = "\n".join(("  ┃  △ Permission required", "  ┃", "  ┃  $ ls -la", "  ┃",
                        "  ┃   Allow once   Always allow   Reject              ctrl+f fullscreen  ⇆ select  enter confirm", "  ┃", ""))


def opencode_2_out_of_sight(browser: Browser, m: Mallee, screen: str, says: str) -> None:
    """opencode 2, which says no state, asks while only the browser is open and on another thread: it is under "Waits for you"."""
    (m.home / "config/opencode").mkdir(parents=True, exist_ok=True)
    subprocess.run([BIN, "hooks", "on"], cwd=m.repo, env=m.env, capture_output=True, timeout=30, check=True)
    (m.home / "opencode-2").touch()
    (m.home / "asks").write_text(screen)
    program = m.home / "bin/opencode"
    program.write_text(HOOKED)
    program.chmod(0o755)
    m.agent("Count the pears")
    pane = m.agent("Paint the gate", program="opencode")
    with window(browser, m) as w:
        seen_at_work(w, "Paint the gate")
        (m.home / "go").touch()
        waits = inbox(w).get_by_role("region", name="Waits for you").get_by_role("link", name=re.compile("Paint the gate"))
        expect(waits).to_have_count(1, timeout=20_000)
        waits.click()
        expect(w.title).to_have_text("Paint the gate")
        expect(w.card).to_contain_text(says)
        assert tag(m, pane, "state") == "", f"it has a state after all: {tag(m, pane, 'state')}"


def opencode_2_asks(browser: Browser, m: Mallee) -> None: opencode_2_out_of_sight(browser, m, QUESTION, "Red or blue?")


def opencode_2_wants(browser: Browser, m: Mallee) -> None: opencode_2_out_of_sight(browser, m, PERMISSION, "ls -la")


def next_goes_too(browser: Browser, stop: str) -> None:
    """Two wait in the page, the turn is stopped, and the person sends the first. Its turn is too short to be seen, and the
    second goes after it by itself, once."""
    with tempfile.TemporaryDirectory(prefix="mb-", dir="/tmp", ignore_cleanup_errors=True) as directory:
        root, g = Path(directory).resolve(), None
        try:
            g = web_beside.Both(root)
            with window(browser, Server(g.web.host, g.web.enter)) as w:
                w.open("Plant the peas")
                takes(w)
                g.works("work on the pond")
                queue = w.page.get_by_role("list", name="Waiting to be sent")
                for words in ("then the reeds", "then the ducks"):
                    w.box.fill(words)
                    w.button("Send when done").click()
                    expect(queue).to_contain_text(words)
                w.wait(2.5)   # (a stop from the other side is refused just after a message)
                if stop == "terminal": g.t.keys("Escape")
                else: w.button("Stop claude").click()
                web_beside.until(lambda: "Interrupted" in g.agent("capture-pane", "-pt", "%0"), "the stop")
                w.wait(4)
                assert g.told() == ["Plant the peas", "work on the pond"], f"it went right after the stop: {g.told()}"
                w.button("Send now").click()
                w.until("the next one never went", lambda: "then the ducks" in g.told(), 15)
                w.wait(2)
                assert g.told() == ["Plant the peas", "work on the pond", "then the reeds", "then the ducks"] and not g.steered(), (g.told(), g.steered())
                expect(queue).to_have_count(0)
        finally:
            try:
                if g: g.web.close()
            finally: end_servers(root)


def next_goes_too_browser(browser: Browser) -> None: next_goes_too(browser, "browser")


def next_goes_too_terminal(browser: Browser) -> None: next_goes_too(browser, "terminal")


def esc_there(browser: Browser) -> None:
    """Esc in the agent's own screen while one waits in the page. The message that the page sent gets into the conversation
    4 s later: what waits stays, and says that the turn was stopped, until the person sends it."""
    with tempfile.TemporaryDirectory(prefix="mb-", dir="/tmp", ignore_cleanup_errors=True) as directory:
        root, g = Path(directory).resolve(), None
        try:
            g = web_beside.Both(root)
            with window(browser, Server(g.web.host, g.web.enter)) as w:
                w.open("Plant the peas")
                takes(w)
                w.wait(3.5)   # (just after another message one from the browser is refused)
                w.say("work unread")
                w.until("the work never came", lambda: "work unread" in g.told())
                w.box.fill("then the reeds")
                w.button("Send when done").click()
                queue = w.page.get_by_role("list", name="Waiting to be sent")
                expect(queue).to_contain_text("then the reeds")
                w.wait(2.5)
                g.agent("send-keys", "-t", "%0", "Escape")
                web_beside.until(lambda: "Interrupted" in g.agent("capture-pane", "-pt", "%0"), "the stop")
                start, late = time.monotonic(), None
                def read() -> bool: return any("work unread" in log.read_text() for log in (g.home / ".claude/projects").rglob("*.jsonl"))
                while time.monotonic() - start < 14:
                    if late is None and read():
                        late = time.monotonic() - start
                        assert "Interrupted" not in g.agent("capture-pane", "-pt", "%0"), "its screen still tells of the stop, which alone holds all back: this shows nothing"
                    assert g.told() == ["Plant the peas", "work unread"], f"{time.monotonic() - start:.1f} s after the stop it went (read after {late}): {g.told()}"
                    w.wait(.2)
                assert late and late > 2, f"it was read after {late} s, so this shows nothing"
                expect(queue).to_contain_text("Stopped: it waits until you send something")
                w.button("Send now").click()
                w.until("Send now did nothing", lambda: "then the reeds" in g.told())
                w.wait(2)
                assert g.told() == ["Plant the peas", "work unread", "then the reeds"] and not g.steered(), (g.told(), g.steered())
        finally:
            try:
                if g: g.web.close()
            finally: end_servers(root)


def late_there(browser: Browser) -> None: waits_after_a_stop(browser, "late paint")


def model_there(browser: Browser) -> None: waits_after_a_stop(browser, "/model opus")


class Line(Server):
    """A line to mallee that breaks: every connection at once, and none until it is mended. `at`: the call it breaks at, before
    mallee has it, or once mallee answered it and the page did not hear."""

    def __init__(self, m: Mallee, act: str):
        self.there, self.act = m.host, act
        self.reached = self.answered = False   # whether that call came to mallee, and whether the page had mallee's answer
        self.at: tuple[str, str] | None = None
        self.down = False
        self.cut_at = ""
        self.go = threading.Event()   # that call is held until this is set
        self.go.set()
        self.door = socket.create_server(("127.0.0.1", 0))
        super().__init__(f"127.0.0.1:{self.door.getsockname()[1]}", m.code)
        threading.Thread(target=self.serve, daemon=True).start()

    def serve(self) -> None:
        while True:
            try: page, _ = self.door.accept()
            except OSError: return
            threading.Thread(target=self.one, args=(page,), daemon=True).start()

    def breaks(self, how: str) -> None:
        self.cut_at, self.at, self.down = how, None, True

    def one(self, page: socket.socket) -> None:
        with page, suppress(OSError):
            asked = b""
            while b"\r\n\r\n" not in asked or len(asked.split(b"\r\n\r\n", 1)[1]) < int((re.search(rb"(?i)\r\ncontent-length: *(\d+)", asked) or [b"", b"0"])[1]):
                more = page.recv(65536)
                if not more: return
                asked += more
            if self.down: return
            method = ""
            if asked.startswith(b"POST /api/do "):
                said = json.loads(asked.split(b"\r\n\r\n", 1)[1])
                method = "unqueue" if said["params"].get("unqueue") else said["method"]
            if method == self.act: self.go.wait(20)
            when = self.at[1] if self.at and self.at[0] == method else ""
            if when == "refused":
                self.at, said = None, b'{"error":"The disk is full.","code":"unsaved"}'
                page.sendall(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: %d\r\nconnection: close\r\n\r\n%s" % (len(said), said))
                return
            if when == "before": self.breaks(f"{method} never arrived"); return
            with socket.create_connection(("127.0.0.1", int(self.there.split(":")[1]))) as there:
                self.reached |= method == self.act
                there.sendall(asked.replace(self.host.encode(), self.there.encode()))
                if when == "after":
                    while there.recv(65536): pass
                    self.breaks(f"{method} arrived, its answer lost")
                while not self.down:
                    ready = select.select([there, page], [], [], .02)[0]
                    if page in ready and not page.recv(65536): return
                    if there in ready:
                        more = there.recv(65536)
                        if not more: return
                        self.answered |= method == self.act
                        page.sendall(more)


def shown(w: Window, words: str) -> dict[str, Any]:
    """Where the page shows these words now: how often in the box, among what waits, or beside the box as not surely sent; and what it
    says: in their row, in the notes, and anywhere that something was not sent."""
    return dict(w.page.evaluate("""(x) => { const all = (these, text) => [...document.querySelectorAll(these)].filter((e) => text(e).split("\\n").includes(x));
        const row = all(".queue li .cut", (e) => e.textContent), told = document.querySelectorAll(".dock .note");
        return { box: [...document.querySelectorAll(".dock textarea")].flatMap((e) => e.value.split("\\n")).filter((l) => l === x).length, waits: row.length, beside: all(".person:has(.note)", (e) => e.innerText).length,
            row: row[0]?.closest("li").innerText.replaceAll("\\n", " ") ?? "", notes: [...told].map((e) => e.innerText).join(" "),
            unsent: /[^\\n]*(?<!perhaps )(nothing was|not|n[’']t) sent[^\\n]*/i.exec(document.querySelector("main")?.innerText ?? "")?.[0] ?? "" } }""", words))


def line_lost(browser: Browser, m: Mallee, act: str) -> None:
    """b-review's: the line is lost just as this goes, and comes back. The words are in one place: with the agent, or with
    the person as not sent; never in both, never in none. Again once the agent is done, and once the page is loaded anew.
    And in every look: what mallee has not answered isn't shown as done, neither as taken back nor as sent."""
    reds, back, panes, ends = [], act == "unqueue", {}, {}
    for n, when in enumerate(("before", "after", "at any moment", "at any moment", *(("without a line",) if back else ()))):
        title, words = f"Count the pears for {n}", f"And the plums {n}"
        pane = m.agent(title)
        if back: types(m, pane, "work")
        panes[words] = pane
        line = Line(m, act)
        try:
            with window(browser, line) as w:
                w.open(title)
                takes(w)
                w.box.fill(words)
                press = w.button("Send")
                if back:
                    w.button("Send when done").click()
                    expect(w.page.get_by_role("list", name="Waiting to be sent")).to_contain_text(words)
                    w.box.fill("Own words")
                    press = w.button("Take it back into the message box")
                w.wait(.8)
                moment = random.uniform(0, .15)
                if when == "without a line":
                    line.breaks(when)
                    w.wait(random.choice((0, 2)))   # (the page hasn't seen it yet, or has)
                elif when != "at any moment": line.at = (act, when)
                else: threading.Timer(moment, line.breaks, (f"{moment * 1000:.0f} ms after the press began",)).start()
                pressed = True
                try: press.click(timeout=2000)
                except Error: pressed = False   # (the line broke first, and the button was shut)
                w.until("the line never broke", lambda: line.down)
                away = random.choice((.3, 1, 3, 7, 12))
                how = f"{line.cut_at}, {'reached mallee' if line.reached else 'never reached it'}, {'answered' if line.answered else 'no answer'}, away for {away} s"
                untrue: list[str] = []
                heard = False   # whether the page said what became of the take-back, or put the words into the box
                since: dict[str, float] = {}   # the first bad look of those in a row
                def look() -> None:
                    nonlocal heard
                    gone = m.words(pane).count(words)   # (asked first: what the agent has is in no box after)
                    now, at = shown(w, words), time.monotonic()
                    waiting = line.down and not line.answered
                    # (the box is empty a frame before "Sending…" is drawn: 13 to 55 ms measured; and that it went has to come to the page)
                    def lasts(what: str, bad: object) -> float:
                        if not bad: since.pop(what, None)
                        return at - since.setdefault(what, at) if bad else 0
                    nowhere = lasts("nowhere", waiting and not (back or gone or now["box"] or now["beside"]))
                    unsent = lasts("not sent", gone and now["unsent"])
                    said = now["row"] + " " + now["notes"]
                    def says(what: str) -> bool: return re.search(what, said, re.I) is not None
                    # (where the call never left, it can say at once that nothing was taken back. It draws "may still be sent" after 1 s)
                    silent = lasts("silent", back and pressed and waiting and not (says("may still (be sent|go)") or says("not taken back") and not line.reached))
                    heard = heard or bool(not line.down and (now["box"] or says("still waits|already sent|and was sent|may have been sent")))
                    wrong = [lasts(what, not line.down and says(what) and not fits) for what, fits in (
                        ("still waits", now["waits"]), ("already sent|and was sent", gone), ("may have been sent", not (now["waits"] or now["box"])))]
                    # (the page itself comes back up to 5 s after the line: it tries again after ever longer waits)
                    old = lasts("not connected", not line.down and says("taken back: not connected"))
                    for bad, what in ((gone and now["box"], "the agent has it, and it stands in the box"),
                                      (now["box"] > 1, "it stands in the box more than once"),
                                      (waiting and back and (now["box"] or not now["waits"]), "shown as taken back, and mallee has not answered"),
                                      (waiting and back and line.reached and (now["unsent"] or says("(not|n[’']t) taken back|still waits")), "mallee has the take-back and its answer is lost, and the page says that nothing came of it"),
                                      (nowhere > .5, "shown as sent, and neither has mallee answered nor has the agent got it"),
                                      (unsent > 1, "the agent has it, and the page says that it was not sent"),
                                      (max(wrong) > 1 or old > 6.5, "the page says something else than where it is"),
                                      (silent > 1.5, "the take-back has no answer, and the page doesn't say that it may still go")):
                        if bad and not untrue: untrue.append(f"UNTRUE: {what}: {now}")
                def wait(secs: float, real: Callable[[float], None] = w.wait) -> None:
                    """With a look at least every 0.1 s: `in_one_place` waits by it too."""
                    end = time.monotonic() + secs
                    look()
                    while (left := end - time.monotonic()) > 0: real(min(left, .1)); look()
                w.wait = wait   # type: ignore[method-assign]
                w.wait(away)
                line.down = False
                w.wait(2)
                try:
                    in_one_place(m, pane, w, None, words, back)
                    ends[words] = m.words(pane).count(words)
                    assert not untrue, untrue[0]
                    assert pressed or when != "without a line", "the press did not land"
                    assert heard or not back or not pressed, "the page never said what became of the take-back"
                    if back: once_in_the_box(w, "Own words")
                    where = "with the agent" if m.words(pane).count(words) else "with the person"
                    print(f"      {how}: {'once' if pressed else 'NOT PRESSED, the line broke first'}, {where}", flush=True)
                except AssertionError as e:
                    reds.append(f"{how}: {' '.join(untrue)} {str(e) if str(e) not in untrue else ''}"[:1800])
                    print(f"      RED {reds[-1][:600]}", flush=True)
        finally:
            line.door.close()
            line.down = True
    time.sleep(5)   # (a second copy can come late: the page asks again for up to 10 s)
    reds += [f"{words} was with the agent {had} times, and {n} times in the end" for words, had in ends.items() if (n := m.words(panes[words]).count(words)) != had]
    assert not reds, "\n".join(reds)


def line_lost_as_it_is_sent(browser: Browser, m: Mallee) -> None: line_lost(browser, m, "say")


def line_lost_as_it_is_taken_back(browser: Browser, m: Mallee) -> None: line_lost(browser, m, "unqueue")


def taken_back_on_its_way_in(browser: Browser, m: Mallee) -> None:
    """A message is taken back before mallee has answered that it waits. Then that is refused, comes late, or the line is lost
    before or after it: the words are in one place, and once there."""
    reds = []
    for n, (when, own) in enumerate((when, own) for when in ("refused", "late", "before", "after") for own in ("", "Own words")):
        title, words = f"Count the pears for {n}", f"And the plums {n}"
        pane = m.agent(title)
        types(m, pane, "work")
        line = Line(m, "queue")
        try:
            with window(browser, line) as w:
                w.open(title)
                takes(w)
                w.box.fill(words)
                w.wait(.8)
                line.at = ("queue", when)
                line.go.clear()
                w.button("Send when done").click()
                expect(w.page.get_by_role("list", name="Waiting to be sent")).to_contain_text(words)
                if own: w.box.fill(own)
                w.wait(.8)   # (a button that came just now takes no press yet)
                w.button("Take it back into the message box").click()
                w.wait(.2)
                line.go.set()
                twice: list[str] = []
                def wait(secs: float, real: Callable[[float], None] = w.wait) -> None:
                    now = shown(w, words)
                    if now["box"] > 1 and not twice: twice.append(f"it stands in the box more than once: {w.box.input_value()!r}")
                    real(secs)
                w.wait = wait   # type: ignore[method-assign]
                for _ in range(10): w.wait(.1)
                line.down = False
                how = f"{when}{', with own words in the box' if own else ''}"
                try:
                    in_one_place(m, pane, w, None, words, True)
                    if own: once_in_the_box(w, own)
                    assert not twice, twice[0]
                    assert when == "late" or line.at is None, "the call never came, so nothing was refused or lost"
                    # (the agent works on until long after the line is back: there is time to take it back)
                    assert not m.words(pane).count(words), "the take-back was forgotten: the agent has it"
                    print(f"      {how}: once, with the person", flush=True)
                except AssertionError as e:
                    reds.append(f"{how}: {' '.join(t for t in twice if t != str(e))} {e}")
                    print(f"      RED {reds[-1][:600]}", flush=True)
        finally:
            line.go.set()
            line.door.close()
            line.down = True
    assert not reds, "\n".join(reds)


if __name__ == "__main__":
    ends_cleanly()
    main({s.__name__: s for s in (long_question, late_there, model_there, held_words_end, held_words_end_window, next_goes_too_browser, next_goes_too_terminal, esc_there)}
         | {s.__name__: with_mallee(s) for s in (line_lost_as_it_is_sent, line_lost_as_it_is_taken_back, taken_back_on_its_way_in, inbox_stays_read, read_in_browser_terminal_in_thread, read_in_browser_terminal_in_inbox,
                                                     read_in_terminal_from_thread, read_in_terminal_from_inbox,
                                                     agy_done, grok_done, agy_asks, grok_asks, codex_done, pi_done, opencode_1_done, opencode_2_done, opencode_2_asks, opencode_2_wants,
                                                     agy_begun, grok_begun)})
