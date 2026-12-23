"""Run python3 tests/web_parity.py target/debug/mallee [--browser=firefox] [part of a scene's name]: what the terminal does with
a person's threads, the browser does too. Each rule is told by itself, so that one that is broken hides no other."""
from __future__ import annotations

from datetime import datetime, timedelta, timezone
import json
import os
from pathlib import Path
import re
import subprocess
import time
from typing import Callable, Optional
import uuid

from playwright.sync_api import Browser, Locator, expect

import phone_home
import tui_terminal
from web_harness import WAIT, Mallee, Scene, Server, Window, main, mallee, window


class Rules:
    """What holds, and what doesn't: all of it is said at the end."""
    def __init__(self, w: Window):
        self.w = w
        self.broken: list[str] = []

    def comes(self, rule: str, test: Callable[[], object], wait: float = WAIT) -> None:
        """It holds after a while."""
        try: self.w.until(rule, test, wait)
        except AssertionError: self.now(rule, False)
        else: self.now(rule, True)

    def stays(self, rule: str, test: Callable[[], object], seconds: float = 3) -> None:
        """It holds, and goes on to."""
        end = time.monotonic() + seconds
        held = bool(test())
        while held and time.monotonic() < end:
            self.w.wait(.1)
            held = bool(test())
        self.now(rule, held)

    def now(self, rule: str, holds: object) -> None:
        print(f"      {'holds ' if holds else 'BROKEN'}  {rule}", flush=True)
        if not holds: self.broken.append(rule)

    def end(self) -> None:
        assert not self.broken, f"{len(self.broken)} broken:\n" + "\n".join(self.broken)


def at_rest(m: Mallee, asked: str, said: str, days: float, repo: Optional[Path] = None) -> str:
    """A conversation of the shop's folder, or of another, that ended so many days ago. Its id."""
    repo = repo or m.repo
    conv = str(uuid.uuid4())
    began = datetime.now(timezone.utc) - timedelta(days=days)
    folder = m.home / ".claude/projects" / re.sub("[^a-zA-Z0-9]", "-", str(repo))
    folder.mkdir(parents=True, exist_ok=True)
    file = folder / f"{conv}.jsonl"
    with file.open("w") as out:
        for role, words, later in (("user", asked, 0), ("assistant", said, 9)):
            print(json.dumps({"type": role, "version": "2.1.355", "cwd": str(repo), "sessionId": conv, "uuid": str(uuid.uuid4()),
                              "timestamp": (began + timedelta(seconds=later)).isoformat().replace("+00:00", "Z"),
                              "message": {"role": role, "model": "opus", "content": [{"type": "text", "text": words}]}}), file=out)
    ended = (began + timedelta(seconds=9)).timestamp()
    os.utime(file, (ended, ended))   # (a thread is as old as its file)
    return conv


def conv_of(m: Mallee, pane: str) -> str:
    """The conversation of a stand-in at work."""
    return f"chat-{m.home.name}-{pane[1:]}"


def keep(m: Mallee, mark: str, *lines: str) -> None:
    """As the terminal keeps what a person set apart: in a file for each mark, put in its place whole."""
    file = m.home / "config/mallee" / mark
    beside = file.with_name(f"{mark}.new")
    beside.write_text("".join(f"{line}\n" for line in lines))
    beside.replace(file)


def types(m: Mallee, pane: str, words: str) -> None:
    phone_home.mux(m.home, "send-keys", "-t", pane, words, "Enter")


def asks(m: Mallee, pane: str) -> bool:
    """Its question stands on its screen, and it says so."""
    return "Do you want to proceed?" in phone_home.mux(m.home, "capture-pane", "-pt", pane) \
        and phone_home.mux(m.home, "display", "-pt", pane, "#{@mallee_state}") == "asks"


def from_the_terminal(m: Mallee, conv: str) -> Server:
    """The address that /web address gives in this thread, good once."""
    found = re.search(r"http://(127\.0\.0\.1:\d+)/(#c=[\w-]+)", m.run(f"claude:{conv}", "--no-open"))
    assert found, "no address"
    host, code = found.groups()
    return Server(host, lambda: code)


def opens(rules: Rules, browser: Browser, m: Mallee, conv: str, title: str, said: str, what: str) -> None:
    with window(browser, from_the_terminal(m, conv)) as w:
        at = Rules(w)
        at.comes(f"{what}: its address from the terminal opens it", lambda: w.title.count() and w.title.inner_text() == title
                 and w.conversation.count() and said in w.conversation.inner_text())
        rules.broken += at.broken


def unfold(w: Window) -> None:
    """All that the list can show."""
    folded = w.threads.get_by_role("button", name=re.compile("^Earlier"), expanded=False)
    more = w.threads.get_by_role("button", name=re.compile(r"^Show \d+ more"))
    for button in (folded, more):
        while button.count(): button.first.click(); w.wait(.1)


def says_how_many_more(rules: Rules, w: Window, of: int) -> None:
    unfold(w)
    shown = w.threads.locator(".name", has_text=re.compile("^Shelf ")).count()
    assert shown, "none is listed"
    left = of - shown
    rules.comes(f"{shown} of {of} are listed, and the list says that {left} are not",
                lambda: left == 0 or re.search(rf"(?<!\d){left}(?!\d)", w.threads.inner_text()), 5)


def older_threads(browser: Browser, m: Mallee) -> None:
    """131 conversations in one folder: the list says how many of them it doesn't show, and one of those opens by its address."""
    convs = [at_rest(m, f"Shelf {n:03}: count what is left", f"There are {n} left on it", 2 + n / 24) for n in range(1, 132)]
    with window(browser, m) as w:
        rules = Rules(w)
        expect(w.threads.get_by_role("button", name=re.compile("^Earlier"))).to_be_visible()
        says_how_many_more(rules, w, len(convs))
        opens(rules, browser, m, convs[119], "Shelf 120: count what is left", "There are 120 left on it", "one that isn't listed")
        rules.end()


def older_threads_of_two_projects(browser: Browser, m: Mallee) -> None:
    """Two folders with 60 conversations each, as many as one folder shows: over all projects fewer are listed, and that is
    said too. (Not played: a machine that is away, whose threads nobody can count.)"""
    orchard = m.root / "orchard"
    orchard.mkdir()
    phone_home.git("init", "-qb", "main", cwd=orchard)
    phone_home.git("commit", "-qm", "one", "--allow-empty", cwd=orchard)
    convs = [at_rest(m, f"Shelf {n:03}: count what is left", f"There are {n} left on it", 2 + n / 24, m.repo if n % 2 else orchard) for n in range(1, 121)]
    keep(m, "projects", str(m.repo), str(orchard))
    with window(browser, m) as w:
        rules = Rules(w)
        expect(w.threads.get_by_role("button", name=re.compile("^Earlier"))).to_have_count(2)
        says_how_many_more(rules, w, len(convs))
        opens(rules, browser, m, convs[119], "Shelf 120: count what is left", "There are 120 left on it", "the oldest")
        rules.end()


# What the stand-in answers, one after the other: the words it is known by, how it stands on its screen while it grows, then whole,
# what its transcript has, and whether that is written only 1.5 s after it is done. The second begins as the first does.
REPLIES = (
    ("Two beds are dry.", "Two beds are dry.", "Two beds are dry. The rest is wet.", "Two beds are dry. The rest is wet.", False),
    ("Two beds are dry, and", "Two beds are dry, and", "Two beds are dry, and one is new.", "Two beds are dry, and one is new.", True),
    ("Three plums are ripe", "Three plums are ripe", "Three plums are ripe already.", "**Three plums** are `ripe` already.", False),
    ("Four pears are left", "Pears\n\n  Four pears are left", "Pears\n\n  Four pears are left today.", "# Pears\n\nFour pears are left today.", True),
    ("Five gates are red", "- Five gates are red", "- Five gates are red\n  - One gate is blue", "- Five gates are red\n- One gate is blue", True),
    ("Six hinges squeak", "Six hinges squeak", "Six hinges squeak loudly.", "**Six** hinges squeak loudly.", True),
)

# phone_home's claude, and told "tell 0" and so on it answers as claude does: what it said before stands on its screen still as the
# next turn begins, the reply grows there, and stays when it is done. After the reply its transcript has how long the turn took
TELLS = r'''    if words.startswith("tell "):
        n = int(words[5:])
        _, begun, done, turn, late = REPLIES[n]
        rule, old = "─" * 118, globals().get("old", "")
        def draw(new, under): print(f"\033[2J\033[H{old}❯ {words}\n\n{new}{under}\n\n{rule}\n❯ \n{rule}\n  ? for shortcuts", flush=True)
        def told():
            write("assistant", [dict(type="text", text=turn)])
            with (dir / (cid + ".jsonl")).open("a") as out: print(json.dumps(dict(type="system", subtype="turn_duration", durationMs=3200, cwd=cwd, sessionId=cid)), file=out)
        tag("state", "busy")
        time.sleep(.7)
        draw("", "✶ Whirring… (1s · ↓ 8 tokens)")
        time.sleep(.7)
        draw(f"● {begun}\n\n", "✶ Whirring… (3s · ↓ 86 tokens)")
        while not (home / f"go-{n}").exists(): time.sleep(.02)
        if not late: told()
        draw(f"● {done}\n\n", "✻ Churned for 3s · done 1:32 AM")
        tag("state", "done")
        if late:
            time.sleep(1.5)
            told()
        old = "\n".join((old + f"❯ {words}\n\n● {done}\n\n✻ Churned for 3s · done 1:32 AM\n\n").split("\n")[-24:])
        (home / f"ended-{n}").touch()
        continue
'''
LAST = '    write("assistant", [dict(type="text", text="Reply to " + words)])\n'

# How often each of these words stands in the conversation, in every frame that is drawn: [ms, how often each] whenever that changes.
LOOKS = """begins => { window.looks = []; let was = ""; const look = () => {
    const words = document.querySelector('[role=region][aria-label=Conversation]')?.innerText ?? "";
    const now = begins.map(b => words.split(b).length - 1), text = String(now);
    if (text !== was) { was = text; window.looks.push([Math.round(performance.now()), now]); }
    requestAnimationFrame(look); }; look(); }"""


def a_reply_once(browser: Browser, m: Mallee) -> None:
    """A short reply is there while it is written, is in no frame gone as its agent ends, and stands there once: also as the next
    message goes, and after loading anew. Twice for a moment, as it is done, may be."""
    assert phone_home.AGENT.count(LAST) == 1, "phone_home's claude is another one now"
    (m.home / "bin/claude").write_text(phone_home.AGENT.replace(LAST, TELLS.replace("REPLIES", repr(REPLIES)) + LAST))
    m.agent("Count the pears")
    begins = [r[0] for r in REPLIES]
    with window(browser, m) as w:
        rules = Rules(w)
        expect(w.thread("Count the pears")).to_be_visible()
        w.open("Count the pears")
        expect(w.conversation).to_contain_text("Reply to Count the pears")
        w.page.evaluate(LOOKS, begins)
        def clock() -> float: return float(w.page.evaluate("performance.now()"))
        def looks() -> list[tuple[int, list[int]]]: return [(at, counts) for at, counts in w.page.evaluate("window.looks")]
        def between(n: int, since: float, to: float) -> list[int]:
            """How often this reply stood there, in each frame of that time."""
            every = looks()
            before = [counts[n] for at, counts in every if at <= since][-1:]
            return before + [counts[n] for at, counts in every if since < at <= to]
        for n, (_, _, _, turn, late) in enumerate(REPLIES):
            what = f"{turn!r}, {'written down after' if late else 'written down before'} its agent is done"
            sent = clock()
            w.say(f"tell {n}")
            rules.comes(f"{what}: there while it is written", lambda: between(n, clock(), clock())[-1] == 1)
            written = clock()
            if n:
                stood = between(n - 1, sent, written)
                rules.now(f"{what}: the reply before it stands once, till this one is there", set(stood) == {1})
                if set(stood) != {1}: print(f"              it stood there {stood} times")
            (m.home / f"go-{n}").touch()
            w.until("the stand-in never ended", (m.home / f"ended-{n}").exists)
            w.wait(2)
            settled = clock()
            w.wait(1)
            seen = between(n, written, clock())
            rules.now(f"{what}: gone in no frame", 0 not in seen)
            rules.now(f"{what}: once it is done it stands there once", set(between(n, settled, clock())) == {1})
            if 0 in seen or seen[-1] != 1: print(f"              it stood there {seen} times")
        w.page.reload()
        expect(w.conversation).to_contain_text(begins[-1])
        w.wait(2)
        words = w.conversation.inner_text()
        rules.now("loaded anew each stands there once", [words.count(b) for b in begins] == [1] * len(begins))
        rules.end()


def waiting(w: Window) -> Locator: return w.page.get_by_role("region", name="Waits for you")


def set_apart(browser: Browser, m: Mallee) -> None:
    """Archived, or hidden until it replies, a thread leaves the list, and its address opens it still. A question brings either
    back, in the list and in the Inbox. The archived one can be answered there, and is gone again once it is."""
    m.agent("Count the pears")
    old = at_rest(m, "Prune the roses", "The roses are pruned", .01)
    archived, hidden = m.agent("Paint the gate"), m.agent("Oil the hinges")
    with window(browser, m) as w:
        rules = Rules(w)
        w.open("Count the pears")   # (a thread that is open may keep its row)
        for name in ("Prune the roses", "Paint the gate", "Oil the hinges"): expect(w.thread(name)).to_be_visible()
        keep(m, "archived", old, conv_of(m, archived))
        keep(m, "hidden", f"{conv_of(m, hidden)}\t{int(time.time()) + 5}")
        rules.comes("archived, at rest: gone from the list", lambda: w.thread("Prune the roses").count() == 0)
        rules.comes("archived, its agent still there: gone from the list", lambda: w.thread("Paint the gate").count() == 0, 5)
        rules.comes("hidden until it replies: gone from the list", lambda: w.thread("Oil the hinges").count() == 0, 5)
        expect(w.thread("Count the pears")).to_be_visible()
        opens(rules, browser, m, old, "Prune the roses", "The roses are pruned", "archived, at rest")
        opens(rules, browser, m, conv_of(m, archived), "Paint the gate", "Reply to Paint the gate", "archived, its agent still there")
        opens(rules, browser, m, conv_of(m, hidden), "Oil the hinges", "Reply to Oil the hinges", "hidden")
        for pane in (archived, hidden): types(m, pane, "run make water")
        for pane in (archived, hidden): w.until("it never asked", lambda: asks(m, pane))
        for name, what in (("Oil the hinges", "hidden"), ("Paint the gate", "archived")):
            rules.comes(f"{what}, it asks: in the list", lambda: w.thread(name).count() == 1)
        rules.now("archived and quiet: still not in the list", w.thread("Prune the roses").count() == 0)
        w.page.get_by_role("link", name=re.compile("^Inbox")).click()
        for name, what in (("Oil the hinges", "hidden"), ("Paint the gate", "archived")):
            rules.comes(f"{what}, it asks: in the Inbox", lambda: waiting(w).count() and name in waiting(w).inner_text())
        if w.thread("Paint the gate").count():
            w.open("Paint the gate")
            w.answer(re.compile(r"^(1 ?)?Yes$"))
            rules.comes("archived, it asks: answered in the browser", lambda: m.log(archived, "keys") == b"1")
            expect(w.conversation).to_contain_text("Reply to run make water")
            w.open("Count the pears")
            rules.comes("archived, it is answered: gone from the list again", lambda: w.thread("Paint the gate").count() == 0)
            w.page.get_by_role("link", name=re.compile("^Inbox")).click()
            rules.stays("archived, it is answered: not in the Inbox", lambda: "Paint the gate" not in w.page.get_by_role("main").inner_text())
        rules.end()


def names_pins_and_mute(browser: Browser, m: Mallee) -> None:
    """A new name is in the list and at the top of its thread, a pinned thread leads the others however old it is, and a muted
    one doesn't tell that it is done, but does ask."""
    pears, muted, loud = m.agent("Count the pears"), m.agent("Paint the gate"), m.agent("Oil the hinges")
    old = at_rest(m, "Prune the roses", "The roses are pruned", 5)
    with window(browser, m) as w:
        rules = Rules(w)
        w.open("Count the pears")
        expect(w.thread("Prune the roses")).to_have_count(0)   # (folded away under Earlier)

        keep(m, "names", f"{conv_of(m, pears)}\tFruit for the week")
        rules.comes("a new name: in the list", lambda: w.thread("Fruit for the week").count() == 1)
        rules.comes("a new name: at the top of the open thread", lambda: w.title.inner_text() == "Fruit for the week", 5)
        rules.now("a new name: the old one is gone from the list", w.thread("Count the pears").count() == 0)
        w.page.reload()
        rules.comes("a new name: still there after loading anew", lambda: w.title.count() and w.title.inner_text() == "Fruit for the week", 5)

        keep(m, "pinned", old)
        rules.comes("pinned: in sight, however old", lambda: w.thread("Prune the roses").count() == 1)
        def first() -> str:
            its = w.threads.locator("a:not(.new) .name").filter(has_text=re.compile("roses|pears|Fruit|gate|hinges"))
            return its.first.inner_text() if its.count() else ""
        rules.now("pinned: above the threads of today", first().startswith("Prune the roses"))

        keep(m, "muted", conv_of(m, muted))
        keep(m, "unread", *(f"{m.repo}\tlocal:{m.repo}#{pane}" for pane in (muted, loud)))
        w.page.get_by_role("link", name=re.compile("^Inbox")).click()
        inbox = w.page.get_by_role("main")
        expect(inbox).to_contain_text("Oil the hinges")
        rules.stays("muted, it is done: not in the Inbox", lambda: "Paint the gate" not in inbox.inner_text())
        types(m, muted, "run make water")
        rules.comes("muted, it asks: in the Inbox", lambda: waiting(w).count() and "Paint the gate" in waiting(w).inner_text())
        rules.end()


def findings(browser: Browser, m: Mallee) -> None:
    """A finding of the review is named beside the changes for as long as it is open."""
    def review(*args: str) -> str:
        return subprocess.run([tui_terminal.BIN, "review", *args], cwd=m.repo, env=m.env, text=True, capture_output=True, timeout=60, check=True).stdout
    m.agent("Count the pears")
    (m.repo / "a.txt").write_text("one\nand corn\n")
    review("open")
    filed = re.search(r"\bt\d+\b", review("add", "-f", "a.txt", "-l", "2", "Corn needs a price"))
    assert filed, "the finding has no name"
    named = re.compile(r"Corn needs a price|\b1 (open )?finding\b", re.I)
    with window(browser, m) as w:
        rules = Rules(w)
        w.open("Count the pears")
        w.page.get_by_role("link", name=re.compile("^Changes")).first.click(timeout=30_000)
        page = w.page.get_by_role("main")
        expect(page).to_contain_text("and corn")
        rules.comes("an open finding is named", lambda: named.search(page.inner_text()), 5)
        review("resolve", filed[0])
        w.page.reload()
        expect(page).to_contain_text("and corn")
        rules.stays("a resolved one is not", lambda: not named.search(page.inner_text()))
        rules.end()


# (the last three the terminal takes too, though its menu doesn't list them)
OWN = ("/inbox", "/review", "/clear", "/fix", "/exit", "/all", "/new")
WHY = "That is a command of the terminal app."
ITS = ("/compact", "/tmp/x")


def own_commands(browser: Browser, m: Mallee) -> None:
    """What the terminal does itself reaches no agent, the words stay in the box, and the page says why. What begins with / and
    isn't mallee's goes."""
    pane, busy = m.agent("Count the pears"), m.agent("work")
    # somebody signed in to claude, as far as mallee can tell on Linux (made up): else a new thread takes another agent first
    (m.home / ".claude/.credentials.json").write_text('{"claudeAiOauth": {"accessToken": "made-up"}}')
    with window(browser, m) as w:
        rules = Rules(w)
        def why() -> bool: return WHY in w.page.get_by_role("main").inner_text()
        w.open("Count the pears")
        expect(w.conversation).to_contain_text("Reply to Count the pears")
        for words in OWN:
            w.say(words)
            w.wait(2)
            rules.now(f"{words}, sent: the page says why", why())
            rules.now(f"{words}, sent: the words stay in the box", w.box.input_value() == words)
            rules.now(f"{words}, sent: not told the agent", words not in m.words(pane))
        for words in ITS:
            w.say(words)
            rules.comes(f"{words}, sent: told the agent", lambda: m.words(pane).count(words) == 1)

        w.open("work")
        expect(w.button("Stop claude")).to_be_enabled()
        for words in OWN:
            w.box.fill(words)
            w.button("Send when done").click()
            w.wait(1)
            rules.now(f"{words}, to wait: the page says why", why())
            rules.now(f"{words}, to wait: the words stay in the box", w.box.input_value() == words)
        for words in ITS:
            w.box.fill(words)
            w.button("Send when done").click()
            expect(w.page.get_by_role("list", name="Waiting to be sent")).to_contain_text(words)
        types(m, busy, "finish")
        for words in ITS: rules.comes(f"{words}, to wait: told the agent when it was done", lambda: m.words(busy).count(words) == 1, 40)
        for words in OWN: rules.now(f"{words}, to wait: not told the agent", words not in m.words(busy))

        log = m.home / "started"
        def agents() -> int: return len(log.read_text().splitlines())
        def begin(words: str, kept: str) -> Locator:
            w.page.goto(f"http://{m.host}/new/garden")
            box = w.page.get_by_role("textbox", name="What should be done")
            expect(box).to_have_value(kept)   # (typed before the draft of the last time is there, both would stand in the box)
            box.fill(words)
            w.page.get_by_role("combobox", name="Where it works").select_option(label="In the folder itself")
            w.button("Start").click()
            return box
        for kept, words in zip(("", *OWN), OWN):
            before = agents()
            box = begin(words, kept)
            w.wait(4)
            rules.now(f"{words}, as the first message: the page says why", why())
            rules.now(f"{words}, as the first message: the words stay in the box", box.count() == 1 and box.input_value() == words)
            rules.now(f"{words}, as the first message: no agent began", agents() == before)
        begin("/tmp/x", OWN[-1])
        rules.comes("/tmp/x, as the first message: told the agent", lambda: w.conversation.count() and "Reply to /tmp/x" in w.conversation.inner_text())
        rules.end()


def with_mallee(play: Callable[[Browser, Mallee], None]) -> Scene:
    def scene(browser: Browser) -> None:
        with mallee() as m: play(browser, m)
    return scene


if __name__ == "__main__":
    main({s.__name__: with_mallee(s) for s in (older_threads, older_threads_of_two_projects, a_reply_once, set_apart, names_pins_and_mute, findings, own_commands)})
