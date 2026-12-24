"""Run python3 tests/web_long.py target/debug/mallee [--browser=firefox] [part of a scene's name]: a long question, and what
waits after a Stop, and a line that is lost, in a real browser and in mallee's terminal at once. Needs web_harness.py and what that needs."""
from contextlib import contextmanager, suppress
import json
import os
from pathlib import Path
import random
import re
import select
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
from typing import Any, Callable, Iterator

from playwright.sync_api import Browser, Error, Locator, Route, expect

import phone_home
import web_beside
from tui_terminal import BIN, Terminal, end_servers, ends_cleanly
from phone_home import mux
from web_harness import Mallee, NotHere, Server, Window, main, window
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
                time.sleep(1)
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
                time.sleep(1)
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
        if asks:   # (an asking thread is answered where it stands, in the Inbox)
            expect(w.title).to_have_text("Inbox")
            expect(w.page.get_by_role("main")).to_contain_text("Which fruit?")
        else:
            expect(w.title).to_have_text(name)
            w.wait(3)
            expect(inbox(w)).to_contain_text("Nothing waits for you")
        assert tag(m, pane, "state") == "", f"it has a state after all: {tag(m, pane, 'state')}"


def agy_done(browser: Browser, m: Mallee) -> None: without_hooks(browser, m, "agy", asks=False)


def grok_done(browser: Browser, m: Mallee) -> None: without_hooks(browser, m, "grok", asks=False)


def agy_asks(browser: Browser, m: Mallee) -> None: without_hooks(browser, m, "agy", asks=True)


def grok_asks(browser: Browser, m: Mallee) -> None: without_hooks(browser, m, "grok", asks=True)


# claude, codex, pi, agy, grok or opencode 2, by the name it is started with, none with hooks: it sets no state on its pane, and says
# whose conversation it has only as the real one does (claude's session file, agy's lock, grok's lease, the tag of mallee's plugin for
# opencode's window; codex and pi not at all). It has a
# box, takes what is typed or pasted into it, and queues that while it works. A turn is over a second after the file "go" is there;
# one with "quick" in its words does not wait for that. With "ask" in them it asks first (pi has no box of its own for that), in the same words each
# time: a digit or Enter answers, Esc ends the turn, and each key that came to a question is in "keys" with its conversation. Any
# that comes in the 5 s after an answer is in "after": it could answer the next question. With "late" there its process
# says whose conversation it has only once "named" is there too: mallee's label comes while the question stands. A claude with "ticks" or "own" in them asks what takes several keys, and with
# "between" there its pane is labelled as the first of them has come. Resumed, it goes on with that conversation. "begun" has each start.
PLAIN = r"""#!/usr/bin/env python3
import json, os, re, select, subprocess, sys, time, tty
from pathlib import Path
home, cwd, agent = Path.home(), os.getcwd(), Path(sys.argv[0]).name
kept = lambda: [json.loads(f.read_text()) for f in sorted((home / "opencode-kept").glob("ses_*.json"))]
if agent == "opencode" and sys.argv[1:2] == ["api"]: sys.exit(print(json.dumps(dict(data=[k["info"] for k in kept()], cursor={}))))
if agent == "opencode" and sys.argv[1:3] == ["session", "export"]: sys.exit(print(json.dumps(next(k for k in kept() if k["info"]["id"] == sys.argv[3]))))
pane, mine = os.environ["TMUX_PANE"], "ses_" if agent == "opencode" else agent + "-"
old = re.search(rf"(?<![a-z]){mine}\d+", " ".join(sys.argv[1:]))
cid = old[0] if old else mine + pane[1:]
with (home / "begun").open("a") as out: print(json.dumps([agent, pane, cid]), file=out)
folder = re.sub("[^a-zA-Z0-9]", "-", cwd)
stamp = lambda: time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
host, base = home / ".grok/agent-host", home / ".gemini/antigravity-cli"
def place(cid): return {"claude": home / ".claude/projects" / folder / (cid + ".jsonl"), "agy": base / "brain" / cid / ".system_generated/logs/transcript_full.jsonl",
       "codex": home / f".codex/sessions/2026/12/23/rollout-2026-12-23T00-00-00-{cid}.jsonl", "pi": home / ".pi/agent/sessions" / ("-" + cwd.replace("/", "-") + "--") / f"stamp_{cid}.jsonl",
       "grok": host / "projects" / folder.lstrip("-") / "agent-transcripts" / cid / (cid + ".jsonl"), "opencode": home / "opencode-kept" / (cid + ".json")}[agent]
log = place(cid)
def write(file, text, how="a"):
    file.parent.mkdir(parents=True, exist_ok=True)
    with file.open(how) as out: out.write(text)
def says(role, text):
    first = not log.exists()
    if agent == "opencode":
        at = int(time.time() * 1000)
        was = dict(info=dict(id=cid, title=text, location=dict(directory=cwd), time=dict(created=at, updated=at, busy=at, idle=0)), messages=[]) if first else json.loads(log.read_text())
        was["messages"].append(dict(type="user", text=text, time=dict(created=at)) if role == "user" else dict(type="assistant", time=dict(created=at), content=[dict(type="text", text=text)]))
        was["info"]["time"].update(updated=at, **{"busy" if role == "user" else "idle": at})
        write(log, json.dumps(was), "w")
        write(Path(os.environ["XDG_DATA_HOME"]) / "opencode/opencode.db", cid + "\n")
        subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_session", cid], check=True)
        return
    if agent == "claude": rows = [dict(type=role, uuid=f"{cid}-{time.time_ns()}", sessionId=cid, cwd=cwd, timestamp=stamp(), message=dict(role=role, content=text if role == "user" else [dict(type="text", text=text)]))]
    elif agent == "codex": rows = [dict(type="session_meta", timestamp=stamp(), payload=dict(id=cid, cwd=cwd))] * first + [dict(type="response_item", timestamp=stamp(), payload=dict(type="message", role=role, content=[dict(type="input_text" if role == "user" else "output_text", text=text)]))]
    elif agent == "pi": rows = [dict(type="session", id=cid, cwd=cwd, timestamp=stamp())] * first + [dict(type="message", timestamp=stamp(), message=dict(role=role, content=text))]
    elif agent == "agy":
        rows = [dict(step_index=time.time_ns() // 1000, created_at=stamp(), **(dict(type="USER_INPUT", source="USER_EXPLICIT", content="<USER_REQUEST>\n" + text + "\n</USER_REQUEST>") if role == "user" else dict(type="PLANNER_RESPONSE", source="MODEL", content=text)))]
        if first: write(base / "history.jsonl", json.dumps(dict(conversationId=cid, workspace=cwd)) + "\n")
    else:
        rows = [dict(role=role, message=dict(content=[dict(type="text", text="<user_query>" + text + "</user_query>" if role == "user" else text)]))]
        if first: write(host / "sessions" / cid / "meta.json", json.dumps(dict(title=text)), "w")
    write(log, "".join(json.dumps(row) + "\n" for row in rows))
    holds()
def holds():
    # the real codex has its transcript open from its first message, or from when it takes it up, until it ends: mallee asks for that
    global transcript
    if agent == "codex" and log.exists() and (not transcript or transcript.name != str(log)): transcript = open(log, "a")
transcript = None
if old: holds()
def tell(**tags):
    # what mallee's hooks say on its pane (that the real ones do is codex_done's and pi_done's to show); agy and grok have none
    if (home / "hooked").exists() and agent in ("claude", "codex", "pi"):
        for key, value in tags.items(): subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_" + key, value], check=True)
def opened(state=""):
    global held, told
    told = agent not in ("claude", "agy", "grok") or not (home / "late").exists() or (home / "named").exists()
    if not told: return
    if agent == "claude": write(home / f".claude/sessions/{os.getpid()}.json", json.dumps(dict(pid=os.getpid(), sessionId=cid, cwd=cwd)), "w")
    if agent == "grok": write(host / "session-leases" / cid, str(os.getpid()), "w")
    if agent == "agy":
        (base / "presence").mkdir(parents=True, exist_ok=True)
        held = open(base / "presence" / (cid + ".lock"), "w")   # (the one before is closed with it)
    tell(session=cid, state=state)
opened()
rule, shown, box, queue, now, until, n, last = "─" * 100, ["Welcome \u276f"], "", [], "", 0.0, 0, ""
asking, several, given = False, "", 0
def asks():
    fruit = dict(questions=[dict(question="Which fruit?", options=[dict(label="Apple", description="Crisp."), dict(label="Pear", description="Soft.")])])
    call = dict(name="Bash", input=dict(command="make beds", description="Make the beds"))
    if several:
        what = [("Apple", "Pear", "Plum"), "Which fruits?"] if several == "ticks" else [("Apple", "Pear"), "Which fruit?"]
        call = dict(name="AskUserQuestion", input=dict(questions=[dict(question=what[1], header="Fruit", multiSelect=several == "ticks", options=[dict(label=o, description="") for o in what[0]])]))
    if agent == "claude": row = dict(type="assistant", uuid=f"{cid}-{time.time_ns()}", sessionId=cid, cwd=cwd, timestamp=stamp(), message=dict(role="assistant", content=[dict(type="tool_use", id=f"t{time.time_ns()}", **call)]))
    elif agent == "agy": row = dict(step_index=time.time_ns() // 1000, created_at=stamp(), type="PLANNER_RESPONSE", source="MODEL", tool_calls=[dict(name="ask_question", args=fruit)])
    elif agent == "codex": row = dict(type="response_item", timestamp=stamp(), payload=dict(type="function_call", name="request_user_input", call_id=f"c{time.time_ns()}", arguments=json.dumps(fruit)))
    elif agent == "opencode": return
    else: row = dict(role="assistant", message=dict(content=[dict(type="tool_use", id=f"q{time.time_ns()}", name="AskQuestion", input=fruit)]))
    write(log, json.dumps(row) + "\n")
QUESTION = {"claude": [rule, " Bash command", "", "   make beds", "   Make the beds", "", " Do you want to proceed?", " ❯ 1. Yes", "   2. No", "", " Esc to cancel · Tab to amend"],
            "agy": [rule, "Question", rule, "Question 1/1: Which fruit?", "", "> 1. Apple", "  2. Pear", "  3. Write-in...", "", "  ↑/↓ Navigate · enter Select · esc Skip", "esc to cancel   auto · Gemini 4 Neon · low"],
            "codex": ["  Question 1/1 (1 unanswered)", "  Which fruit?", "", "  › 1. Apple  Crisp.", "    2. Pear   Soft.", "", "  tab to add notes | enter to submit answer | esc to interrupt"],
            "opencode": ["  ┃  Questions", "  ┃", "  ┃  Which fruit?", "  ┃", "  ┃  1. Apple", "  ┃     Crisp.", "  ┃  2. Pear", "  ┃     Soft.", "  ┃  3. Type your own answer", "  ┃", "  ┃  ↑↓ select  enter submit  esc dismiss", "  ┃"],
            "grok": ["  ┃  Which fruit?", "  ┃", "  ┃  1 (●) Apple", "  ┃  2 (○) Pear", "  ┃  z (○) Type your answer here", "  ┃", "  ┃  ↑/↓ navigate · y copy     Enter:submit"]}
def drawn():
    if several == "ticks": return ["Which fruits?", *(f"{'❯' if i == 1 and not at_end else ' '} {i}. [{'✔' if i in ticks else ' '}] {o}" for i, o in enumerate(("Apple", "Pear", "Plum"), 1)), "  4. [ ] Type something",
                                   "❯ Submit" if at_end else "  Submit", rule, "  5. Chat about this", "Enter to select · ↑/↓ to navigate · Esc to cancel"]
    if several == "own": return ["☐ Fruit", "", "Which fruit?", "", f"{' ' if at_own else '❯'} 1. Apple", "  2. Pear", f"{'❯' if at_own else ' '} 3. {field or 'Type something.'}", rule, "  4. Chat about this", "", "Enter to select · ↑/↓ to navigate · Esc to cancel"]
    return QUESTION[agent]
def takes(part):
    # one key of an answer that has several; True once it's given
    global at_end, at_own, field
    if (home / "between").exists() and not (home / "came").exists():
        write(home / "came", subprocess.run(["tmux", "display", "-pt", pane, "#{@mallee_conv}"], text=True, stdout=subprocess.PIPE, check=True).stdout.strip())
        subprocess.run(["tmux", "set", "-p", "-t", pane, "@mallee_conv", cid], check=True)
    if several == "ticks":
        for c in part if part[0] != "\033" else "":
            if c in "123": ticks.symmetric_difference_update({int(c)})
        at_end = at_end or part == "\033[C"
        return part == "\r" and at_end
    if part == "3" and not at_own: at_own = True
    elif at_own and part[0] not in "\r\033": field += part
    return part == "\r" or part in ("1", "2") and not at_own
def draw():
    global last
    turn = "⣻⢿⡿⣟"[n % 4]
    works = bool(now)
    rows = {"claude": ([f"✻ Smooshing… ({n}s · ↓ 186 tokens)", ""] * works, [rule, "❯ " + box, rule, "  ? for shortcuts"]),
            "codex": ([f"• Working ({n}s • esc to interrupt)", ""] * works, [rule, "› " + box, rule, "  gpt-6 · ~/garden"]),
            "pi": ([turn + " Working...", ""] * works, [rule, box, rule, "0.0%/1.0M (auto)              (radius) gemini-4-neon • xhigh"]),
            "agy": ([turn + "  Running command..."] * works, [rule, "> " + box, rule, ("esc to cancel" if works else "? for shortcuts") + "        auto · Gemini 4 Neon · low"]),
            "grok": ([f"   {turn} Thinking… {n}s" + " " * 17 + f"{n}s [stop]"] * works, ["  ╭" + "─" * 60 + "╮", "  │ ❯ " + box.ljust(57) + "│", "  ╰" + "─" * 40 + " Grok 4.7 (high) ─╯", "  Shift+Tab:mode  │  " + "Ctrl+c:cancel  │  " * works + "Ctrl+x:shortcuts"]),
            "opencode": ([], ["  ┃  " + box, "  ┃", "  ┃  Build · Kimi K3.1 Pro OpenCode Go", "  ╹" + "▀" * 90, "   ⬝⬝■■ esc interrupt" if works else "  ~/garden:main"])}[agent]
    title = {"claude": (turn if works else "✳") + " garden", "codex": (turn + " " if works else "") + "garden"}.get(agent, "")
    if asking: rows, title = ([], drawn()), {"claude": "✳ garden", "codex": "garden"}.get(agent, "")
    screen = (f"\033]0;{title}\007" if title else "") + "\033[2J\033[H" + "\r\n".join([*shown[-14:], "", *rows[0], *rows[1]])
    if screen != last: os.write(1, screen.encode())
    last = screen
tty.setraw(0)
os.write(1, b"\033[?2004h")
typed, pasting = "", False
while True:
    if not now and queue:
        now, n, until = queue.pop(0), 0, 0.0
        if now == "/clear":   # a new conversation in the same pane
            cid, now, shown = cid + "9", "", ["Welcome"]
            log = place(cid)
            opened()
            continue
        if now.startswith("/edit ") and agent == "codex":   # an earlier message said anew: the same thread in a new file, and the old one is closed
            log, now = log.with_name(f"rollout-2026-12-23T00-00-01-{cid}_{cid}1.jsonl"), now[6:]
        shown = [*(row for row in shown if "Welcome" not in row), {"claude": "❯ ", "codex": "› ", "agy": "> ", "grok": "  ❯ ", "pi": " ", "opencode": "  ┃  "}[agent] + now]
        says("user", now.replace("\r", "\n"))   # (a paste comes with carriage returns; claude's own file has line breaks)
        tell(session=cid, state="busy")
        asking = "ask" in now and agent in QUESTION
        if asking:
            several = next((k for k in ("ticks", "own") if k in now), "") if agent == "claude" else ""
            ticks, at_end, at_own, field = set(), False, False, ""
            asks()
            tell(state="asks", permission=f"p{time.time_ns()}")
    if not told and (home / "named").exists(): opened(state="asks" if asking else "busy" if now else "")
    if now and not asking and not until and ("quick" in now or (home / "go").exists()): until = time.monotonic() + 1
    if now and until and time.monotonic() > until:
        says("assistant", "Done with it.")
        shown, now = [*shown, "  Done with it."], ""
        tell(state="done")
    draw()
    if not select.select([0], [], [], .3)[0]:
        n += 1
        continue
    typed += os.read(0, 65536).decode(errors="ignore")
    if not typed: time.sleep(.3)   # (its terminal has hung up: a read comes back at once and empty, for ever)
    for part in re.findall(r"\033\[20[01]~|\033\[[0-9;]*[A-Za-z~]|\033|\r|[^\033\r]+", typed):
        if not asking and given and time.monotonic() < given + 5: write(home / "after", json.dumps(part) + "\n")
        if asking:
            write(home / "keys", json.dumps([cid, part]) + "\n")
            if part == "\033": shown, now = [*shown, "  Interrupted"], ""
            if part == "\033" or (takes(part) if several else part == "\r" or part[0].isdigit()):
                asking = False
                if part != "\033": given = time.monotonic()
                tell(state="busy" if now else "done", permission="")
        elif part in ("\033[200~", "\033[201~"): pasting = part == "\033[200~"
        elif part == "\r" and not pasting:
            words, box = box.strip(), ""
            if words:
                write(home / ("chat-" + home.name + "-" + pane[1:] + ".input"), words + "\n")
                queue.append(words)
        elif part.startswith("\033"): pass
        elif part == "\x15": box = ""
        elif set(part) == {"\x7f"}: box = box[:-len(part)]
        else: box += "".join(c for c in part if c >= " " or c == "\r")
    typed = ""
"""


def begins(w: Window, agent: str, words: str) -> None:
    """A new thread of this agent, begun in the browser as a person does it, in the folder itself."""
    w.threads.get_by_role("link", name="New thread").or_(w.threads.get_by_role("button", name="New thread")).last.click()
    agents = w.page.get_by_role("combobox", name="Agent")
    expect(agents.locator("option").filter(has_text=re.compile("^" + agent))).to_have_count(1)
    label = next(a for a in agents.locator("option").all_inner_texts() if a.split(" ")[0] == agent)
    agents.select_option(label=label)
    w.page.get_by_role("combobox", name="Where it works").select_option(label="In the folder itself")
    w.page.get_by_role("textbox", name="What should be done").fill(words)
    w.button("Start").click()


def of_agent(m: Mallee, agent: str) -> list[list[str]]:
    """Its starts: the pane and the conversation of each."""
    file = m.home / "begun"
    return [row[1:] for row in map(json.loads, file.read_text().splitlines()) if row[0] == agent] if file.exists() else []


def got(m: Mallee, agent: str) -> dict[str, list[str]]:
    """What was typed into each of its panes, and sent."""
    said = {}
    for pane, _ in of_agent(m, agent):
        file = m.home / f"chat-{m.home.name}-{pane[1:]}.input"
        said[pane] = file.read_text().splitlines() if file.exists() else []
    return said


def plain(m: Mallee, agent: str) -> None:
    program = m.home / "bin" / agent
    if program.is_symlink(): program.unlink()
    program.write_text(PLAIN)
    program.chmod(0o755)


def says_in(t: Terminal) -> str:
    """What stands beside the list; or in the whole tab, where a thread was not opened and it says why."""
    whole = " ".join(t.tmux("capture-pane", "-pJ", "-t", t.target).split())
    return whole if "mallee: " in whole and "PROJECTS" not in whole else " ".join(right_of(t).split())


def writes_in(m: Mallee, w: Window | None, where: str, name: str, words: str) -> Terminal | None:
    """The thread opened by its name, in the browser or in a terminal of mallee's started now, and a message sent there."""
    if where == "browser":
        assert w
        w.thread(name).click()
        expect(w.title).to_have_text(name)
        w.wait(1)
        w.box.fill(words)
        w.box.press("Enter")
        return None
    t = Terminal(m.home, cwd=m.repo)
    t.expect("main checkout")
    for _ in range(4):   # (the checkout can be folded, and a click on it turns that round)
        time.sleep(2)
        if name in t.tmux("capture-pane", "-pt", t.target): break
        t.click("main checkout")
    t.click(name)
    web_beside.until(lambda: name in right_of(t) or "mallee: " in says_in(t), lambda: t.tmux("capture-pane", "-pt", t.target))
    time.sleep(2)
    if "mallee: " in says_in(t):
        (m.home / "never typed").touch()
        return t   # (refused as it is opened: there is no box to write in)
    t.paste(words)
    t.expect(words)
    t.keys("Enter")
    return t


def says_on_phone(m: Mallee, name: str, words: str) -> str:
    """The thread opened by its name over the phone's door, and a message said there: what the phone hears."""
    phone_home.binary = BIN
    phone = phone_home.Phone(m.home)
    try:
        assert phone.ask("watch")["result"] is True
        thread = phone_home.row(phone.home(lambda h: phone_home.row(h, name)), name)["thread"]
        assert phone.ask("open", thread=thread).get("result") is True
        time.sleep(2)
        phone.ask("places")   # (what was told meanwhile is read with its answer: the state is the newest)
        at = next(r for r in reversed(phone.events) if r.get("event") == "state")
        print(f"      the phone has {name!r} at {at['target']}", flush=True)
        heard = phone.ask("say", thread=thread, text=words, **(dict(target=at["target"]) if at["target"] else {}))
        time.sleep(7)
        return json.dumps({key: value for key, value in heard.items() if key != "id"})
    finally: phone.close()


def begins_in_terminal(m: Mallee, agent: str, words: str, stay: bool = False) -> Terminal:
    """The same in a terminal of mallee's, which is closed then: the agent goes on."""
    t = Terminal(m.home, cwd=m.repo)
    t.expect("PROJECTS")
    time.sleep(1)
    t.click("    New thread  ")
    t.expect("←→ agent")   # (the New thread page itself: the koala's page asks "work on?" too, and the sidebar says "New thread")
    t.keys("/agent " + agent, "Enter")
    t.expect(f"What should {agent} work on?")
    t.keys("-l", words)
    t.expect(words)
    t.keys("Enter")
    web_beside.until(lambda: [words] in got(m, agent).values(), lambda: t.tmux("capture-pane", "-pt", t.target))
    if stay: return t
    time.sleep(3)
    t.tmux("kill-session", "-t", t.target)
    return t


def begun_in_terminal(browser: Browser, m: Mallee, agent: str, where: str) -> None: begun_there(browser, m, agent, where, "terminal")


def unnamed(w: Window) -> Locator:
    """The row of a pane whose conversation mallee doesn't know, "New thread": by where it leads, as the way to begin one has that name too."""
    return w.threads.locator('a[href*="/t/pane"]')


def must_refuse(m: Mallee, agent: str) -> bool:
    """codex and pi without hooks never say whose conversation their pane has: a message in the thread's named row is refused while
    such a one, begun by the browser or the phone, is open. The notes say so, and that its row "New thread" takes it."""
    return agent in ("codex", "pi") and not (m.home / "hooked").exists()


def refused(said: str) -> None:
    said = said.replace("\u2019", "'")
    bare = "".join(said.split())   # (a terminal wraps where the line ends, inside a word too)
    for part in ("doesn't say which thread it shows", "Nothing was sent"): assert "".join(part.split()) in bare, f"refused without {part!r}: {said[-420:]}"


def both_arrive(m: Mallee, agent: str, both: dict[str, list[str]]) -> None:
    """What each of its panes got is exactly this, 20 s at most from now, and still so 2 s later."""
    end = time.monotonic() + 20
    while got(m, agent) != both and time.monotonic() < end: time.sleep(.2)
    time.sleep(2)
    assert got(m, agent) == both, f"told {got(m, agent)}, not {both}"


def begun_there_hooked(browser: Browser, m: Mallee, agent: str, where: str) -> None:
    (m.home / "hooked").touch()
    begun_there(browser, m, agent, where)


def begun_there_rests(browser: Browser, m: Mallee, agent: str, where: str) -> None: begun_there(browser, m, agent, where, rests=True)


def begun_there(browser: Browser, m: Mallee, agent: str, where: str, begun: str = "browser", rests: bool = False) -> None:
    """Begun in the browser and at work, left, and then opened by its name, `where`, and written to: there is ONE agent, it gets
    both messages, once each, by what it got itself; and it is one thread, with its name. (But see must_refuse.)"""
    m.agent("Count the pears")
    plain(m, agent)
    words = "And the fence"
    with window(browser, m) as w:
        w.open("Count the pears")
        if begun == "browser": begins(w, agent, "Paint the gate")
        else: begins_in_terminal(m, agent, "Paint the gate")
        w.until("the first message never came", lambda: list(got(m, agent).values()) == [["Paint the gate"]])
        if rests: (m.home / "go").touch()   # (its first turn is over when it is written to again)
        w.wait(3)
        w.open("Count the pears")
        expect(w.thread("Paint the gate")).to_have_count(1, timeout=10_000)
        t = writes_in(m, w, where, "Paint the gate", words)
        w.wait(6)
        shows = lambda: " ".join(w.page.get_by_role("main").inner_text().split()) if t is None else says_in(t)
        starts, first = of_agent(m, agent), of_agent(m, agent)[0][0]
        # (its row says that it works; of pi without hooks nobody can know it)
        works = w.thread("Paint the gate").get_by_role("img", name="working").count() == 1 or agent == "pi" and not (m.home / "hooked").exists()
        print(f"      once written: starts {starts}, told {got(m, agent)}; {where}: {shows()[:330]!r}", flush=True)
        if begun == "browser" and must_refuse(m, agent):
            assert len(starts) == 1, f"a second {agent} was started on the same conversation: {starts}"
            assert got(m, agent) == {first: ["Paint the gate"]}, got(m, agent)
            refused(shows())
            there = (shows() + (w.box.input_value() if t is None else "")).count(words)
            assert there == (0 if (m.home / "never typed").exists() else 1), f"the words are back {there} times: {shows()[-330:]}"
            unnamed(w).click()
            w.wait(1)
            w.box.fill(words)
            w.box.press("Enter")
            (m.home / "go").touch()
            both_arrive(m, agent, {first: ["Paint the gate", words]})
            assert len(of_agent(m, agent)) == 1, of_agent(m, agent)
            print("      refused in its named row by the sentence; in the row New thread both arrived", flush=True)
            return
        if begun == "terminal" and where == "browser" and agent == "pi" and must_refuse(m, agent) and not rests:
            # (known, accepted for 0.4.5: while such a pi works the browser's message is refused; "Try again" goes once its turn is over)
            assert "Not sent." in shows() and shows().count(words) == 1, f"neither told nor refused: {shows()[-330:]}"
            assert got(m, agent) == {first: ["Paint the gate"]}, got(m, agent)
            (m.home / "go").touch()
            w.until("its turn never ended", lambda: "Done with it." in shows())
            w.wait(1)
            w.page.get_by_role("button", name="Try again").click()
            print("      refused while it works; sent again after its turn", flush=True)
        (m.home / "go").touch()
        try: both_arrive(m, agent, {first: ["Paint the gate", words]})
        except AssertionError as e: raise AssertionError(f"{e}; {where} says: {shows()[-330:]}; starts {of_agent(m, agent)}") from None
        assert len(of_agent(m, agent)) == 1, f"a second {agent} was started on the same conversation: {of_agent(m, agent)}"
        assert tag(m, first, "agent") == agent, "the first agent was ended"
        assert rests or works, "its row stood there as at rest while its agent worked"
        expect(w.thread("Paint the gate")).to_have_count(1)
        assert unnamed(w).count() == 0, f"it is in the list twice: {w.threads.get_by_role('link').all_inner_texts()}"


def resumed_beside_silent(browser: Browser, m: Mallee, agent: str, where: str) -> None: resumed_beside(browser, m, agent, where, silent=True)


def after_clear(browser: Browser, m: Mallee, agent: str, where: str) -> None:
    """/clear in the agent's own terminal, and another thing asked there: that thread is the pane's, and written to it is told to
    it; the one before is nobody's now, and is taken up by an agent of its own. (Not for codex and pi without hooks: a known limit,
    nothing outside them says that there was a /clear.)"""
    m.agent("Count the pears")
    plain(m, agent)
    (m.home / "go").touch()
    with window(browser, m) as w:
        w.open("Count the pears")
        begins(w, agent, "Paint the gate")
        w.until("the first message never came", lambda: list(got(m, agent).values()) == [["Paint the gate"]])
        w.wait(3)
        w.open("Count the pears")
        [[pane, first]] = of_agent(m, agent)
        for words in ("/clear", "Pick the plums"):
            mux(m.home, "send-keys", "-t", pane, words, "Enter")
            w.wait(1)
        w.wait(4)
        t = None if where == "phone" else writes_in(m, w, where, "Pick the plums", "And the figs")
        heard = says_on_phone(m, "Pick the plums", "And the figs") if where == "phone" else ""
        w.wait(6)
        heard = heard or (says_in(t) if t else " ".join(w.page.get_by_role("main").inner_text().split()))
        print(f"      starts {of_agent(m, agent)}, told {got(m, agent)}\n      HEARD {heard[-420:]!r}", flush=True)
        assert len(of_agent(m, agent)) == 1, f"a second {agent} was started on the conversation after /clear: {of_agent(m, agent)}"
        assert got(m, agent)[pane] == ["Paint the gate", "/clear", "Pick the plums", "And the figs"], (got(m, agent), heard[-300:])
        if t: t.tmux("kill-session", "-t", t.target)
        if where == "phone": says_on_phone(m, "Paint the gate", "And the fence")
        else: writes_in(m, w, where, "Paint the gate", "And the fence")
        w.wait(8)
        starts = of_agent(m, agent)
        print(f"      then starts {starts}, told {got(m, agent)}", flush=True)
        assert "And the fence" not in got(m, agent)[pane], "the old thread's message went into the new conversation"
        assert len(starts) == 2 and starts[1][1] == first and got(m, agent)[starts[1][0]] == ["And the fence"], (starts, got(m, agent))


def resumed_beside(browser: Browser, m: Mallee, agent: str, where: str, silent: bool = False) -> None:
    """A thread whose agent has ended is taken up again when it is written to, though another of the same agent, begun in the
    browser, works in the same folder (or `silent`, one that nobody has spoken to yet): that one gets nothing of it."""
    m.agent("Count the pears")
    plain(m, agent)
    pane = m.agent("Water the beds, quick", program=agent)
    web_beside.until(lambda: "Done with it." in str(mux(m.home, "capture-pane", "-pt", pane)), lambda: str(mux(m.home, "capture-pane", "-pt", pane)))
    ended = of_agent(m, agent)[0][1]
    mux(m.home, "kill-pane", "-t", pane)
    time.sleep(6)   # (what is told apart by time has some seconds of grace)
    with window(browser, m) as w:
        w.open("Count the pears")
        if silent: m.agent(program=agent)
        else:
            begins(w, agent, "Paint the gate")
            w.until("the other never began", lambda: ["Paint the gate"] in got(m, agent).values())
        w.wait(3)
        w.open("Count the pears")
        other = of_agent(m, agent)[1][0]
        t = writes_in(m, w, where, "Water the beds, quick", "And the lawn, quick")
        w.wait(8)
        if silent and agent == "opencode":
            # (on purpose: it doesn't say what it shows, so it may be this very thread. Once it says that it is on its start page, as
            # mallee's plugin does in opencode 2's window, the thread goes on)
            refused(" ".join((w.page.get_by_role("main").inner_text() if t is None else t.tmux("capture-pane", "-pt", t.target)).split()))
            assert len(of_agent(m, agent)) == 2 and got(m, agent)[other] == [], f"refused, but {of_agent(m, agent)} got {got(m, agent)}"
            mux(m.home, "set-option", "-p", "-t", other, "@mallee_start", str(mux(m.home, "display", "-pt", other, "#{pane_pid}")).strip())
            if t is None: w.page.get_by_role("button", name="Try again").click()
            else:
                t.keys("C-c")   # (refused as it was opened: there was no box, and this closes mallee's window)
                w.wait(2)
                t = writes_in(m, w, where, "Water the beds, quick", "And the lawn, quick")
            w.wait(8)
        said = " ".join((w.page.get_by_role("main").inner_text() if t is None else right_of(t)).split())
        print(f"      starts {of_agent(m, agent)}, told {got(m, agent)}; {where}: {said[:330]!r}", flush=True)
        assert got(m, agent)[other] == ([] if silent else ["Paint the gate"]), "the other agent got what was not for it"
        starts = of_agent(m, agent)
        assert len(starts) == 3 and starts[2][1] == ended, f"it was not taken up again: {starts}"
        assert got(m, agent)[starts[2][0]] == ["And the lawn, quick"], got(m, agent)


def done_without(browser: Browser, m: Mallee, agent: str) -> None:
    """claude or codex with mallee's hooks off, only the browser open and on another thread: done, it is in the Inbox."""
    m.agent("Count the pears")
    plain(m, agent)
    pane = m.agent("Paint the gate", program=agent)
    mux(m.home, "set", "-pt", pane, "@mallee_conv", of_agent(m, agent)[0][1])   # (as mallee's terminal leaves it there)
    with window(browser, m) as w:
        w.open("Count the pears")
        w.wait(6)
        print(f"      seen at work in the list: {w.thread('Paint the gate').get_by_role('img', name='working').count() == 1}", flush=True)
        (m.home / "go").touch()
        done = inbox(w).get_by_role("region", name="Done, not looked at yet").get_by_role("link", name=re.compile("Paint the gate"))
        expect(done).to_have_count(1, timeout=20_000)
        done.click()
        expect(w.title).to_have_text("Paint the gate")
        w.wait(3)
        expect(inbox(w)).to_contain_text("Nothing waits for you")
        assert tag(m, pane, "state") == "", "it has a state after all"


def claude_without_hooks_done(browser: Browser, m: Mallee) -> None: done_without(browser, m, "claude")


def codex_without_hooks_done(browser: Browser, m: Mallee) -> None: done_without(browser, m, "codex")


def pi_without_hooks_is_not_told(browser: Browser, m: Mallee) -> None:
    """A known limit, and the notes say so: nothing tells mallee that a pi without hooks works, so that it is done isn't told either.
    (This one's window has no title. A real pi's with a spinner in it would be read.) Red once mallee can tell: then the notes change."""
    m.agent("Count the pears")
    plain(m, "pi")
    pane = m.agent("Paint the gate", program="pi")
    mux(m.home, "set", "-pt", pane, "@mallee_conv", of_agent(m, "pi")[0][1])
    with window(browser, m) as w:
        w.open("Count the pears")
        w.wait(6)
        expect(w.thread("Paint the gate")).to_have_count(1)
        expect(w.thread("Paint the gate").get_by_role("img", name="working")).to_have_count(0)
        (m.home / "go").touch()
        web_beside.until(lambda: "Done with it." in str(mux(m.home, "capture-pane", "-pt", pane)), lambda: "it never ended")
        w.wait(10)
        expect(inbox(w)).to_contain_text("Nothing waits for you")


def edited_there(browser: Browser, m: Mallee, where: str) -> None:
    """codex without hooks, begun in the browser; in its own screen an earlier message is said anew. It goes on in a new file then, and
    nobody has the old one open, whose row stands in the list still. Written to there: refused, and no second codex on that thread."""
    m.agent("Count the pears")
    plain(m, "codex")
    (m.home / "go").touch()
    with window(browser, m) as w:
        w.open("Count the pears")
        begins(w, "codex", "Paint the gate")
        w.until("the first message never came", lambda: list(got(m, "codex").values()) == [["Paint the gate"]])
        w.wait(3)
        w.open("Count the pears")
        [[pane, _]] = of_agent(m, "codex")
        mux(m.home, "send-keys", "-t", pane, "-l", "/edit Pick the plums")
        mux(m.home, "send-keys", "-t", pane, "Enter")
        w.until("it never went on in a new file", lambda: len(list((m.home / ".codex/sessions").rglob("*.jsonl"))) == 2)
        w.wait(4)
        t = writes_in(m, w, where, "Paint the gate", "And the fence")
        w.wait(8)
        shows = says_in(t) if t else " ".join(w.page.get_by_role("main").inner_text().split())
        print(f"      starts {of_agent(m, 'codex')}, told {got(m, 'codex')}\n      HEARD {shows[-330:]!r}", flush=True)
        assert len(of_agent(m, "codex")) == 1, f"a second codex was started on the same thread: {of_agent(m, 'codex')}"
        assert got(m, "codex") == {pane: ["Paint the gate", "/edit Pick the plums"]}, got(m, "codex")
        refused(shows)


def everyday(browser: Browser, m: Mallee, agent: str, hooks: bool, since: bool, where: str) -> None:
    """(See must_refuse for codex and pi without hooks.) Three of one agent at work in a folder, one of them begun by a mallee that never labelled it (0.4.4, over the phone); and a
    thread of the same agent there that has ended, before all of them began or (`since`) while the unlabelled one ran. Written to, it
    goes on: one agent for it, the words once, and nothing of it to the three."""
    m.agent("Count the pears")
    plain(m, agent)
    if hooks: (m.home / "hooked").touch()
    screen = lambda pane: str(mux(m.home, "capture-pane", "-pt", pane))
    now = lambda: str(int(time.time()))
    def ends() -> str:
        pane = m.agent("Water the beds, quick", program=agent, since=now())
        web_beside.until(lambda: "Done with it." in screen(pane), lambda: screen(pane))
        cid = of_agent(m, agent)[-1][1]
        mux(m.home, "set", "-pt", pane, "@mallee_conv", cid)
        time.sleep(1)
        mux(m.home, "kill-pane", "-t", pane)
        time.sleep(6)   # (what is told apart by time has some seconds of grace)
        return cid
    if not since: ended = ends()
    three = [m.agent("Paint the gate", program=agent, since=now())]
    if since:
        time.sleep(6)
        ended = ends()
    for words in ("Mend the roof", "Sweep the path"):
        three.append(m.agent(words, program=agent, since=now()))
        mux(m.home, "set", "-pt", three[-1], "@mallee_conv", of_agent(m, agent)[-1][1])
    time.sleep(2)
    before, words = len(of_agent(m, agent)), "And the lawn, quick"
    if where == "phone":
        phone_home.binary = BIN
        phone = phone_home.Phone(m.home)
        try:
            assert phone.ask("watch")["result"] is True
            thread = phone_home.row(phone.home(lambda h: phone_home.row(h, "Water the beds, quick")), "Water the beds, quick")["thread"]
            assert phone.ask("open", thread=thread).get("result") is True
            time.sleep(2)
            heard = str(phone.ask("say", thread=thread, text=words))
            time.sleep(7)
        finally: phone.close()
    elif where == "terminal":
        t = writes_in(m, None, where, "Water the beds, quick", words)
        time.sleep(9)
        heard = says_in(t)
    else:
        with window(browser, m) as w:
            w.open("Count the pears")
            writes_in(m, w, where, "Water the beds, quick", words)
            w.wait(9)
            heard = " ".join((w.page.get_by_role("main").inner_text() + " " + w.box.input_value()).split())
    new, told = of_agent(m, agent)[before:], got(m, agent)
    print(f"      new {new}, told {told}\n      HEARD {heard[-420:]}", flush=True)
    assert all(len(told[pane]) == 1 for pane in three), f"one of the three got what was not for it: {told}"
    if since and must_refuse(m, agent):   # (the silent one could have this very thread open: accepted, and in the notes)
        assert new == [], f"it was not refused: {new}, {told}"
        refused(heard)
        assert all(len(told[pane]) == 1 for pane in three), told
        # (the phone keeps them itself: it heard an error)
        assert where == "phone" or heard.count(words) == (0 if (m.home / "never typed").exists() else 1), f"the words are back {heard.count(words)} times: {heard[-300:]}"
        return
    assert len(new) == 1 and new[0][1] == ended, f"REFUSED: it did not go on: {new}, {heard[-300:]}"
    assert told[new[0][0]] == [words], told


def everydays() -> dict[str, Callable[[Browser], None]]:
    def one(agent: str, hooks: bool, since: bool, where: str) -> Callable[[Browser], None]: return with_mallee(lambda browser, m: everyday(browser, m, agent, hooks, since, where))
    return {f"everyday_{agent}_{'on' if hooks else 'off'}_{'since' if since else 'older'}_{where}": one(agent, hooks, since, where)
            for agent in ("agy", "codex", "claude", "pi") for hooks in ((False,) if agent == "agy" else (False, True)) for since in (False, True) for where in ("browser", "terminal", "phone")}


def begun_on_the_phone(browser: Browser, m: Mallee, agent: str, rests: bool = False) -> None:
    """Begun over the phone's door and at work, then written to there in the row that has its name: one agent, which gets both
    messages once (one refused while it works is said again once it rests), and one row. (But see must_refuse.)"""
    plain(m, agent)
    phone_home.binary = BIN
    phone = phone_home.Phone(m.home)
    try:
        assert phone.ask("watch")["result"] is True
        here = phone.ask("places")["result"]["machines"][0]
        garden = next(p for p in here["projects"] if p["name"] == "garden")
        ask = dict(machine=here["name"], project=garden["id"], worktree="", agent=agent, model="", effort="")
        assert "result" in phone.ask("start", **ask, text="Paint the gate", key="0a1b2c3d-gate")
        web_beside.until(lambda: ["Paint the gate"] in got(m, agent).values(), lambda: str(got(m, agent)))
        if rests: (m.home / "go").touch()
        time.sleep(4)
        thread = phone_home.row(phone.home(lambda h: phone_home.row(h, "Paint the gate")), "Paint the gate")["thread"]
        assert phone.ask("open", thread=thread).get("result") is True
        time.sleep(1.5)
        target = phone.state(lambda r: thread in (r.get("thread"), r.get("was")))["target"]
        [[first, _]] = of_agent(m, agent)
        if must_refuse(m, agent):
            said = phone.ask("say", thread=thread, text="And the fence", **(dict(target=target) if target else {}))
            time.sleep(6)
            assert "error" in said, f"it was not refused: {said}, {got(m, agent)}"
            refused(said["error"])
            assert got(m, agent) == {first: ["Paint the gate"]} and len(of_agent(m, agent)) == 1, (got(m, agent), of_agent(m, agent))
            (m.home / "go").touch()
            time.sleep(4)
            unnamed = phone_home.row(phone.home(lambda h: phone_home.row(h, "New thread")), "New thread")["thread"]
            assert phone.ask("open", thread=unnamed).get("result") is True
            at = phone.state(lambda r: unnamed in (r.get("thread"), r.get("was")) and r["target"])
            said = phone.ask("say", thread=at["thread"], target=at["target"], text="And the fence")
            assert "result" in said, said
            both_arrive(m, agent, {first: ["Paint the gate", "And the fence"]})
            assert len(of_agent(m, agent)) == 1, of_agent(m, agent)
            print("      refused in its named row by the sentence; in the row New thread both arrived", flush=True)
            return
        to = dict(thread=thread, text="And the fence", **(dict(target=target) if target else {}))
        said = phone.ask("say", **to)
        time.sleep(6)
        assert len(of_agent(m, agent)) == 1, f"a second {agent} was started on the same conversation: {of_agent(m, agent)}"
        (m.home / "go").touch()
        time.sleep(4)
        if "error" in said:
            print(f"      refused while it worked: {said}", flush=True)
            # (as the phone does it: to where the thread is told to be now)
            now = next(r for r in reversed(phone.events) if r.get("event") == "state")
            print(f"      its state now: {json.dumps(now)[:300]}", flush=True)
            said = phone.ask("say", thread=now["thread"], text="And the fence", **(dict(target=now["target"]) if now["target"] else {}))
        time.sleep(5)
        told = [line for lines in got(m, agent).values() for line in lines]
        print(f"      starts {of_agent(m, agent)}, told {got(m, agent)}, the phone heard {said}", flush=True)
        assert len(of_agent(m, agent)) == 1, f"a second {agent} was started on the same conversation: {of_agent(m, agent)}"
        assert told == ["Paint the gate", "And the fence"], f"told {told}, and the phone heard {said}"
        rows = [r["title"] for r in json.loads(json.dumps(phone.home(lambda h: phone_home.row(h, "Paint the gate")))).get("threads", [])]
        assert rows.count("Paint the gate") == 1 and "New thread" not in rows, f"its rows: {rows}"
    finally: phone.close()


ASKS = "Paint the gate, ask quick"
CODEX_ASLEEP = "codex_asleep"
ASKING, ASKED_IN = ("claude", "codex", "agy", "grok", "opencode"), ("browser", "phone", "terminal")
FIRST = (["1"], ["\r"])   # (the first choice taken: by its number, or as the one that stands marked)


def keys(m: Mallee) -> list[list[str]]:
    """Each key that came to a question: the conversation that asked it, and the key."""
    file = m.home / "keys"
    return [json.loads(row) for row in file.read_text().splitlines()] if file.exists() else []


def choice_of(agent: str) -> re.Pattern[str]: return re.compile("Yes" if agent == "claude" else "Apple")


def can_answer(state: dict[str, Any]) -> bool:
    """The phone may answer what this state asks. (Before its box has stood still, it's shown without a request.)"""
    return bool(state.get("event") == "state" and state.get("target") and (state.get("asks") or {}).get("request"))


def named(scene: str) -> bool:
    """Whether this scene of the known ones (LATER) was asked for."""
    return any(scene in said or said.strip("^$") in scene for said in sys.argv[2:] if said and not said.startswith("--"))


def offered(m: Mallee, agent: str, where: str) -> bool:
    """Whether its question may be answered from elsewhere: a hook names it, or the call in agy's transcript, or tmux counts how
    often a pane was drawn (3.8 does, 3.4 doesn't). Else only its own terminal, or mallee's there. In the browser nor a codex's or
    an opencode's that no hook names: it may be a plan, and the page says so."""
    pane = of_agent(m, agent)[0][0]
    if where == "browser" and agent in ("codex", "opencode") and not (m.home / "hooked").exists(): return False
    return agent == "agy" or (m.home / "hooked").exists() or mux(m.home, "display", "-pt", pane, "#{pane_output_generation}").strip() != ""


def label_comes(m: Mallee, agent: str) -> None:
    """While the question stands there. By this hand where mallee doesn't in 6 s; but none comes to a codex without hooks, of which
    nobody can say whose conversation it has."""
    [[pane, cid]] = of_agent(m, agent)
    before = tag(m, pane, "conv")
    (m.home / "named").touch()
    if before:
        assert not (m.home / "late").exists(), f"it was labelled {before!r} before its process said so"
        print(f"      the label {before!r} was there before", flush=True)
        return
    end = time.monotonic() + 6
    while not tag(m, pane, "conv") and time.monotonic() < end: time.sleep(.05)
    by = "mallee"
    if agent == "codex" and not (m.home / "hooked").exists() and not tag(m, pane, "conv"): by = "nobody"
    elif not tag(m, pane, "conv"): by = "this hand"; mux(m.home, "set", "-pt", pane, "@mallee_conv", cid)
    print(f"      the label: {before!r}, then {tag(m, pane, 'conv')!r} by {by}", flush=True)


def pressed(m: Mallee) -> list[str]: return [key for _, key in keys(m)]


def nothing_after(m: Mallee) -> None:
    """No key came once the question had its answer, 5 s from then."""
    time.sleep(max(0.0, (m.home / "keys").stat().st_mtime + 5.5 - time.time()))
    after = m.home / "after"
    assert not after.exists(), f"keys after the answer {pressed(m)}: {after.read_text().split()}"


def answered_hooked(browser: Browser, m: Mallee, agent: str, where: str) -> None:
    (m.home / "hooked").touch()
    answered_soon(browser, m, agent, where)


def named_late(browser: Browser, m: Mallee, agent: str, where: str) -> None:
    """The process itself says whose conversation it has only while its question stands."""
    (m.home / "late").touch()
    answered_soon(browser, m, agent, where)


def answered_soon(browser: Browser, m: Mallee, agent: str, where: str) -> None:
    """Begun there, it asks at once, and mallee's label comes on its pane, for some while the question stands: the first answer is
    taken, once. One that is refused is given again, to tell if that goes."""
    plain(m, agent)
    heard: list[str] = []
    if where == "terminal":
        t = begins_in_terminal(m, agent, ASKS, stay=True)
        t.expect("asks you")
        time.sleep(1)
        label_comes(m, agent)
        for _ in range(2):
            t.keys("1")
            time.sleep(1)
            if not pressed(m): t.keys("Enter")   # (Enter alone is no answer; for some the number is one)
            time.sleep(4)
            if pressed(m): break
            heard.append(" ".join(t.tmux("capture-pane", "-pt", t.target).split())[-400:])
    elif where == "browser":
        with window(browser, m) as w:
            begins(w, agent, ASKS)
            expect(w.card).to_have_count(1, timeout=20_000)
            if not offered(m, agent, where):
                w.wait(4)
                expect(w.choice(choice_of(agent))).to_be_disabled()
                print("      SHOWN ONLY, not offered for an answer", flush=True)
                return
            hooked = (m.home / "hooked").exists()
            if not hooked: label_comes(m, agent)   # (before mallee knows whose it is, the page only shows it, and says so)
            expect(w.card.locator("input:checked, [aria-checked=true]")).to_have_count(0)   # (nothing is chosen at first)
            w.pick(choice_of(agent))
            w.wait(1)
            if hooked: label_comes(m, agent)
            for _ in range(2):
                w.card.get_by_role("button", name="Send answer").click()
                w.wait(5)
                if pressed(m): break
                heard.append(" ".join(w.page.get_by_role("main").inner_text().split())[-300:])
                w.pick(choice_of(agent))
                w.wait(1)
    else:
        phone, state = begun_by_phone(m, agent)
        try:
            if not state: return
            if agent != "agy": label_comes(m, agent)
            for _ in range(2):
                said = phone.ask("answer", thread=state["thread"], target=state["target"], question=state["asks"], n=[1])
                time.sleep(4)
                print(f"      answered: {json.dumps({k: v for k, v in said.items() if k != 'id'})}", flush=True)
                if "result" in said: break
                heard.append(said["error"])
                phone.ask("places")   # (what was told meanwhile is read with its answer)
                state = next(r for r in reversed(phone.events) if can_answer(r))
        finally: phone.close()
    print(f"      keys {pressed(m)}", flush=True)
    assert pressed(m) in FIRST, f"the question got {pressed(m)}; heard {heard}"
    assert not heard, f"the first answer was refused, the second went: {heard}"
    nothing_after(m)


def begun_by_phone(m: Mallee, agent: str, words: str = ASKS) -> tuple[Any, dict[str, Any]]:
    """Begun over the phone's door and open there, until it may answer what is asked: the phone, and that state. No state: it's
    only shown there."""
    phone_home.binary = BIN
    phone = phone_home.Phone(m.home)
    assert phone.ask("watch")["result"] is True
    here = phone.ask("places")["result"]["machines"][0]
    garden = next(p for p in here["projects"] if p["name"] == "garden")
    begun = phone.ask("start", machine=here["name"], project=garden["id"], worktree="", agent=agent, model="", effort="", text=words, key="0a1b2c3d-gate")
    assert phone.ask("open", thread=begun["result"]["thread"]).get("result") is True
    phone.state(lambda r: r.get("asks"))
    if not offered(m, agent, "phone"):
        time.sleep(4)
        phone.ask("places")
        assert not any(map(can_answer, phone.events)), "it's offered for an answer after all"
        print("      SHOWN ONLY, not offered for an answer", flush=True)
        return phone, {}
    if agent == "agy": label_comes(m, agent)
    return phone, phone.state(can_answer)


def several_keys(browser: Browser, m: Mallee, what: str, where: str) -> None:
    """A claude's question that takes several keys, ticks or own words, answered from there, and its pane is labelled between the
    first key and the next: all of them go, each once. (From elsewhere they go only where a hook names the question.)"""
    plain(m, "claude")
    # (without a hook: elsewhere such a question isn't answered, and in the terminal mallee puts the label back before any key)
    (m.home / "hooked").touch()
    (m.home / "between").touch()
    if where != "terminal": (m.home / "late").touch()
    words, own = f"Paint the gate, ask {what} quick", "green plums"
    if where == "phone":
        phone, state = begun_by_phone(m, "claude", words)
        try:
            label = tag(m, of_agent(m, "claude")[0][0], "conv")
            said = phone.ask("answer", thread=state["thread"], target=state["target"], question=state["asks"], **(dict(n=[1, 2]) if what == "ticks" else dict(text=own)))
            time.sleep(3)
        finally: phone.close()
        heard = json.dumps({k: v for k, v in said.items() if k != "id"})
    elif where == "browser":
        with window(browser, m) as w:
            begins(w, "claude", words)
            expect(w.card).to_have_count(1, timeout=20_000)
            w.wait(2)
            mux(m.home, "set", "-pu", "-t", of_agent(m, "claude")[0][0], "@mallee_conv")   # (it can be there already)
            label = ""
            w.wait(1)
            if what == "ticks":
                for fruit in ("Apple", "Pear"): w.card.get_by_role("checkbox", name=fruit).check()
            else: w.card.get_by_role("textbox").fill(own)
            w.wait(1)
            w.card.get_by_role("button", name="Send answer").click()
            w.wait(5)
            heard = " ".join(w.page.get_by_role("main").inner_text().split())[-300:]
    else:
        t = begins_in_terminal(m, "claude", words, stay=True)
        t.expect("asks you")
        time.sleep(2)
        pane = of_agent(m, "claude")[0][0]
        mux(m.home, "set", "-pu", "-t", pane, "@mallee_conv")
        label = ""
        if what == "ticks": t.keys("1"); time.sleep(.5); t.keys("2")
        else:
            t.keys("3")
            time.sleep(.5)
            t.paste(own)
        time.sleep(.5)
        t.keys("Enter")
        time.sleep(4)
        heard = t.tmux("capture-pane", "-pt", t.target)
    print(f"      the label before: {label!r}; keys {pressed(m)}; heard {heard[-600:]}", flush=True)
    assert (m.home / "came").exists(), "no key came"
    assert (m.home / "came").read_text() == "", "its pane was labelled before the first key: this shows nothing"
    keyed = "".join(pressed(m))
    if what == "ticks": assert keyed == "12\033[C\r", keyed
    else: assert keyed.count(own) == 1 and keyed.replace("\033[200~", "").replace("\033[201~", "") == "3" + own + "\r", keyed
    nothing_after(m)


def old_answer_hooked(browser: Browser, m: Mallee, agent: str, where: str) -> None:
    (m.home / "hooked").touch()
    old_answer(browser, m, agent, where)


@contextmanager
def frozen(t: Terminal) -> Iterator[None]:
    """mallee's window stands still, and the tmux of its own that it's drawn in, which else would wake it. A key pressed meanwhile
    reaches it as it goes on, the old question still drawn."""
    def run(*args: str) -> list[list[str]]: return [row.split(None, 2) for row in subprocess.run(args, text=True, stdout=subprocess.PIPE, check=True).stdout.splitlines()]
    rows = run("ps", "-A", "-o", "pid=,ppid=,args=")
    under = [t.tmux("display", "-pt", t.target, "#{pane_pid}").strip()]
    name = next(found[0] for pid, parent, args in rows if parent in under and (found := re.search(r"mallee-ui-\w+", args)))
    host = next(pid for pid, parent, args in rows if name in args and parent not in under and "tmux" in args)
    still = [int(host), *(int(pid) for pid, parent, _ in rows if parent == host)]
    try:
        for pid in still: os.kill(pid, signal.SIGSTOP)
        yield
    finally:
        for pid in still: os.kill(pid, signal.SIGCONT)


def old_answer(browser: Browser, m: Mallee, agent: str, where: str) -> None:
    """It asks; in its own terminal the question is dropped, then /clear, and the same words again: it asks the same. The answer that
    was given to the first question comes only now: it is not taken for the second, which can still be answered. In the terminal
    mallee stands still meanwhile, the key already pressed."""
    plain(m, agent)

    def again() -> None:
        [[pane, first]] = of_agent(m, agent)
        for typed in (["Escape"], ["-l", "/clear"], ["Enter"], ["-l", ASKS], ["Enter"]):
            mux(m.home, "send-keys", "-t", pane, *typed)
            time.sleep(1.5)
        assert keys(m) == [[first, "\033"]], keys(m)
        assert "Interrupted" not in (screen := mux(m.home, "capture-pane", "-pt", pane)) and ("Do you want" in screen or "Which fruit?" in screen), screen

    def not_taken(heard: str) -> None:
        print(f"      the old answer: {heard}; keys {keys(m)}", flush=True)
        assert len(keys(m)) == 1, f"the answer to the first question went into the second: {keys(m)}, {heard}"

    def taken() -> None:
        [[_, first]] = of_agent(m, agent)
        assert {cid for cid, _ in keys(m)[1:]} == {first + "9"} and [key for _, key in keys(m)[1:]] in FIRST, f"the second question wasn't answered: {keys(m)}"
        nothing_after(m)

    if where == "terminal":
        t = begins_in_terminal(m, agent, ASKS, stay=True)
        if agent == "codex" and not offered(m, agent, where) and not named(CODEX_ASLEEP):
            raise NotHere("known and accepted: a codex without hooks, on a tmux that doesn't count redraws; see LATER")
        t.expect("asks you")
        time.sleep(5)
        t.keys("Down")   # (chosen before: Enter alone would send nothing anyway)
        time.sleep(1)
        with frozen(t):
            t.keys("Enter")
            time.sleep(1)
            assert not keys(m), f"it doesn't stand still: {keys(m)}"
            again()
        time.sleep(4)
        said = t.tmux("capture-pane", "-pt", t.target).splitlines()[-1].split("\u2502")[-1].strip()
        not_taken(said)
        assert said in ("The question changed. Choose again.", "The question changed or closed. Nothing was sent."), f"nothing shows that the old answer reached mallee: {said!r}"
        t.expect("asks you")   # (the new question, drawn)
        t.keys("1")
        time.sleep(1)
        if len(keys(m)) == 1: t.keys("Enter")   # (the number chooses; for some it answers as well)
        time.sleep(4)
        taken()
        return
    if where == "browser":
        with window(browser, m) as w:
            held: list[Any] = []
            def hold(route: Any) -> None:
                if not held and json.loads(route.request.post_data or "{}").get("method") == "answer": held.append(route)
                else: route.continue_()
            w.page.route("**/api/do", hold)
            begins(w, agent, ASKS)
            expect(w.card).to_have_count(1, timeout=20_000)
            w.wait(5)   # (its label has come)
            if not offered(m, agent, where):
                expect(w.choice(choice_of(agent))).to_be_disabled()
                print("      SHOWN ONLY, not offered for an answer", flush=True)
                return
            w.answer(choice_of(agent))
            w.wait(.5)
            assert held, "no answer was sent"
            again()
            held[0].continue_()
            w.wait(5)
            not_taken(" ".join(w.page.get_by_role("main").inner_text().split())[-300:])
            assert "error" in (said := w.told("answer")[0]), f"the old answer wasn't refused: {said}"
            if not w.card.count(): inbox(w).get_by_role("region", name="Waits for you").get_by_role("link").first.click()
            w.answer(choice_of(agent))
            w.wait(4)
            taken()
        return
    phone, state = begun_by_phone(m, agent)
    try:
        if not state: return
        time.sleep(5)
        phone.ask("places")
        state = next(r for r in reversed(phone.events) if can_answer(r))
        again()
        said = phone.ask("answer", thread=state["thread"], target=state["target"], question=state["asks"], n=[1])
        time.sleep(4)
        not_taken(json.dumps({k: v for k, v in said.items() if k != "id"}))
        assert "error" in said, said
        row = next(t for t in phone.home(lambda h: any(t.get("asks") for t in h["threads"]))["threads"] if t.get("asks"))
        assert phone.ask("open", thread=row["thread"]).get("result") is True
        time.sleep(3)
        phone.ask("places")
        now = phone.state(can_answer)
        said = phone.ask("answer", thread=now["thread"], target=now["target"], question=now["asks"], n=[1])
        time.sleep(3)
        assert "result" in said, said
        taken()
    finally: phone.close()


def for_each(play: Callable[[Browser, Mallee, str, str], None], agents: tuple[str, ...] = ("claude", "codex", "pi", "agy", "grok", "opencode"),
             places: tuple[str, ...] = ("browser", "terminal")) -> dict[str, Callable[[Browser], None]]:
    """One scene for each agent, from the browser and from the terminal: begun_there_agy_browser and so on."""
    def one(agent: str, where: str) -> Callable[[Browser], None]: return with_mallee(lambda browser, m: play(browser, m, agent, where))
    return {f"{play.__name__}_{agent}_{where}": one(agent, where) for agent in agents for where in places}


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
        waits.click()   # (an asking thread is answered where it stands, in the Inbox)
        expect(w.title).to_have_text("Inbox")
        expect(w.page.get_by_role("main")).to_contain_text(says)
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


def once(scenes: dict[str, Callable[[Browser], None]]) -> dict[str, Callable[[Browser], None]]:
    """In Chromium alone: these ask what mallee does, not what a browser makes of the page."""
    def only(scene: Callable[[Browser], None]) -> Callable[[Browser], None]:
        def play(browser: Browser) -> None:
            if browser.browser_type.name != "chromium": raise NotHere("in Chromium alone: it is about mallee, not the page")
            scene(browser)
        return play
    return {name: only(scene) for name, scene in scenes.items()}


# Red, and known. Played only when named, and in no whole round.
# named_late: an agent whose process says only after its question whose conversation it has. The first answer is refused, a fresh
# one goes, nothing is lost. Older than 0.4.5, to be mended after it.
# codex_asleep: a codex without hooks, on a tmux that doesn't count redraws (3.4), and mallee's window saw nothing from before the
# Esc until the same question after /clear: the old Enter answers the new one, as nothing tells the two apart. Accepted for 0.4.5.
# On tmux 3.8 old_answer_codex_terminal demands it.
# (not claude and grok in the terminal: there mallee has the name from what they wrote before their process says it)
NAMED_LATE = for_each(named_late, ("claude", "agy", "grok"), ("browser", "phone")) | for_each(named_late, ("agy",), ("terminal",))
LATER = {name: NAMED_LATE.pop(name) for name in ("named_late_claude_phone", "named_late_grok_phone", "named_late_agy_terminal")} | {
         CODEX_ASLEEP: with_mallee(lambda browser, m: old_answer(browser, m, "codex", "terminal"))}


if __name__ == "__main__":
    ends_cleanly()
    main({name: scene for name, scene in LATER.items() if named(name)} | {s.__name__: s for s in (long_question, late_there, model_there, held_words_end, held_words_end_window, next_goes_too_browser, next_goes_too_terminal, esc_there)}
         | {s.__name__: with_mallee(s) for s in (line_lost_as_it_is_sent, line_lost_as_it_is_taken_back, taken_back_on_its_way_in, inbox_stays_read, read_in_browser_terminal_in_thread, read_in_browser_terminal_in_inbox,
                                                     read_in_terminal_from_thread, read_in_terminal_from_inbox,
                                                     agy_done, grok_done, agy_asks, grok_asks, codex_done, pi_done, opencode_1_done, opencode_2_done, opencode_2_asks, opencode_2_wants,
                                                     claude_without_hooks_done, codex_without_hooks_done, pi_without_hooks_is_not_told)}
         | {name: scene for name, scene in (for_each(begun_there) | for_each(begun_there_rests)).items() if name.endswith("_browser")}
         | once({name: scene for name, scene in (for_each(begun_there) | for_each(begun_there_rests)).items() if name.endswith("_terminal")}
                | for_each(begun_there_hooked, ("claude", "codex", "pi")) | for_each(begun_in_terminal)
                | {f"edited_there_codex_{where}": with_mallee(lambda browser, m, where=where: edited_there(browser, m, where)) for where in ("browser", "terminal")}
                | {f"begun_on_the_phone_{'rests_' if rests else ''}{agent}": with_mallee(lambda browser, m, agent=agent, rests=rests: begun_on_the_phone(browser, m, agent, rests))
                   for rests in (False, True) for agent in ("claude", "codex", "pi", "agy", "grok", "opencode")}
                | for_each(resumed_beside) | for_each(resumed_beside_silent) | for_each(after_clear, ("claude", "agy", "grok", "opencode"), ("browser", "terminal", "phone"))
                | for_each(answered_soon, ASKING, ASKED_IN) | for_each(answered_hooked, ("claude", "codex"), ASKED_IN)
                | for_each(several_keys, ("ticks", "own"), ASKED_IN) | NAMED_LATE
                | for_each(old_answer, ASKING, ASKED_IN) | for_each(old_answer_hooked, ("claude", "codex"), ASKED_IN) | everydays()))
