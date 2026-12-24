"""Run python3 tests/web_pages.py target/debug/mallee [--browser=firefox] [part of a scene's name]: mallee in the browser, end to end.
`sample` in place of the program plays only the scenes that need no server, on the page's made-up data."""
from __future__ import annotations

import http.server
import json
import os
from pathlib import Path
from urllib.parse import urlsplit
import random
import re
import shutil
import signal
import struct
import subprocess
import sys
import threading
import time
import zlib
from typing import Callable, Literal, Optional

import playwright
from playwright.sync_api import APIResponse, Browser, Error, Locator, Request, Route, expect

import phone_home
import tui_terminal
from web_harness import PHONE, ROOT, WIDE, ZOOMED, Mallee, NotHere, Scene, Server, Window, between, main, mallee, pictures, sample, until, window


# ---- the page alone

def on(server: Server, kind: str) -> Server:
    return Server(server.host, lambda: f"?sample={kind}")


def list_and_thread(browser: Browser) -> None:
    with sample() as s, window(browser, on(s, "quiet")) as w:
        w.open("Seed packets by season")
        expect(w.conversation).to_contain_text("Two beds are free in March.")
        w.page.go_back()
        expect(w.thread("Seed packets by season")).not_to_have_attribute("aria-current", "page")
        # a second window, and a reload, are at the same place by the address alone
        w.page.go_forward()
        w.page.reload()
        expect(w.title).to_have_text("Seed packets by season")


def by_keyboard(browser: Browser) -> None:
    """The skip link is first, and a thread opens with Enter. (WebKit follows links with Tab only where the person set it.)"""
    with sample() as s, window(browser, on(s, "quiet")) as w:
        expect(w.thread("Seed packets by season")).to_be_visible()
        skip = w.button("Skip the list")
        w.page.keyboard.press("Tab")
        expect(skip).to_be_focused()
        w.thread("Seed packets by season").focus()
        w.page.keyboard.press("Enter")
        expect(w.title).to_have_text("Seed packets by season")


def lost_and_back(browser: Browser) -> None:
    with sample() as s, window(browser, on(s, "lost")) as w:
        w.open("Seed packets by season")
        notice = w.page.get_by_role("status").filter(has_text="Connection lost")
        expect(notice).to_be_visible()
        expect(w.conversation).to_contain_text("Two beds are free in March.")
        expect(notice).to_be_hidden()
        expect(w.conversation).to_contain_text("Two beds are free in March.")


def long_thread(browser: Browser) -> None:
    """5000 turns: its end is there within 1.5 s of the click, and scrolling up brings the earlier ones."""
    with sample() as s, window(browser, on(s, "long")) as w:
        earlier = w.threads.get_by_role("button", name=re.compile("^Earlier"))
        expect(w.thread("Dress the window").or_(earlier).first).to_be_visible()
        if earlier.count(): earlier.first.click()
        expect(w.thread("Dress the window")).to_be_visible()
        began = time.monotonic()
        w.open("Dress the window")
        expect(w.conversation).to_contain_text("Step 1000: count the next shelf.")
        took = time.monotonic() - began
        assert took < 1.5, f"{took:.2f} s"
        w.conversation.evaluate("e => { e.scrollTop = 0 }")
        expect(w.conversation).to_contain_text("Step 980: count the next shelf.")


def names(browser: Browser) -> None:
    """Each page has one title, and all that can be pressed or written in has a name for a screen reader."""
    wrong: list[str] = []
    with sample() as s:
        for kind, path in KINDS.items():
            with window(browser, on(s, kind), path) as w:
                w.page.wait_for_timeout(700)
                titles = w.page.get_by_role("main").get_by_role("heading", level=1).count()
                if titles != 1: wrong.append(f"{kind}: {titles} titles")
                bare = re.findall(r"- (?:button|link|textbox|radio|checkbox)(?=:|$| \[).*", w.page.locator("body").aria_snapshot(), re.M)
                wrong += [f"{kind}: without a name: {b}" for b in bare]
    assert not wrong, "\n".join(wrong)


def stands_still(browser: Browser) -> None:
    """With reduced motion nothing moves, also where something works."""
    with sample() as s, window(browser, on(s, "shop"), "/t/till", still=True) as w:
        expect(w.conversation).to_contain_text("Now the till")
        for _ in range(20):
            moves = w.page.evaluate("document.getAnimations().filter(a => a.playState === 'running').map(a => a.animationName ?? a.transitionProperty ?? 'script')")
            assert not moves, moves
            w.page.wait_for_timeout(100)


def cards(browser: Browser) -> None:
    """The question card's own rules, web/src/cards/check.mjs, with the browsers of this Playwright."""
    with sample() as s:
        core = Path(playwright.__file__).parent / "driver/package"
        ran = subprocess.run(["node", "src/cards/check.mjs"], cwd=ROOT / "web", text=True, capture_output=True, timeout=300,
                             env={**os.environ, "PW": str(core), "AT": f"http://{s.host}", "BROWSER": browser.browser_type.name})
    print("".join(f"      {line}\n" for line in ran.stdout.splitlines()), end="")
    assert ran.returncode == 0, ran.stdout + ran.stderr


KINDS = {"shop": "/t/till", "empty": "/", "many": "/", "slow": "/", "off": "/", "key": "/", "gone": "/t/till", "quiet": "/t/seeds"}


def looks(browser: Browser) -> None:
    """Each kind of made-up data, dark and light, wide, at 200 % and phone: a picture, and nothing wider than its window."""
    wide: list[str] = []
    with sample() as s:
        for kind, path in KINDS.items():
            for theme in ("dark", "light"):
                for size in (WIDE, ZOOMED, PHONE):
                    with window(browser, on(s, kind), path, size, theme, still=True) as w:
                        w.page.wait_for_timeout(700)
                        name = f"{browser.browser_type.name}-{kind}-{theme}-{size[0]}"
                        w.page.screenshot(path=pictures() / f"{name}.png")
                        over = w.page.evaluate("document.documentElement.scrollWidth - innerWidth")
                        if over > 0: wide.append(f"{name}: {over} px too wide")
    assert not wide, "\n".join(wide)


# ---- a real mallee

YES, NO = re.compile(r"^(1 ?)?Yes$"), re.compile(r"No$")

def with_mallee(play: Callable[[Browser, Mallee], None]) -> Scene:
    def scene(browser: Browser) -> None:
        with mallee() as m: play(browser, m)
    return scene


def opens_with_the_key(browser: Browser, m: Mallee) -> None:
    """The code leaves the address at once and is good once; a reload needs none; without one nothing of the threads is shown."""
    m.agent("Count the pears")
    code = m.code()
    began = time.monotonic()
    with window(browser, Server(m.host, lambda: code)) as w:
        expect(w.thread("Count the pears")).to_be_visible()
        print(f"      the list is there after {time.monotonic() - began:.2f} s")
        assert "#" not in w.page.url, w.page.url
        w.page.reload()
        expect(w.thread("Count the pears")).to_be_visible()
    for first in ("", code, "#c=" + "0" * 64):
        with window(browser, Server(m.host, lambda: first)) as w:
            expect(w.page.get_by_role("main")).to_contain_text(re.compile("Open mallee again|Go on in the new page"))
            assert "pears" not in w.page.content()


def loaded_again_before_the_first_line(browser: Browser, m: Mallee) -> None:
    """The code has left the address and was good once: loaded again before mallee's first line came, the page still has its key."""
    m.agent("Count the pears")
    context = browser.new_context()
    try:
        page, held = context.new_page(), list[Route]()
        page.route("**/api/stream", held.append)
        page.goto(m.url("/"))
        until("it never asked for its first line", lambda: held, pause=lambda s: page.wait_for_timeout(s * 1000))
        assert "#" not in page.url, page.url
        page.unroute("**/api/stream")
        page.reload()
        expect(page.get_by_role("link", name=re.compile("^Count the pears"))).to_be_visible()
    finally: context.close()


def shows_a_thread(browser: Browser, m: Mallee) -> None:
    """What an agent says is text, never markup, and comes by itself."""
    said = "Look at <img src=x onerror=alert(1)> now"
    pane = m.agent(said)
    with window(browser, m) as w:
        w.page.on("dialog", lambda d: w.wrong.append(f"a dialog opened: {d.message}"))
        w.thread(said).click()
        expect(w.conversation).to_contain_text(f"Reply to {said}")
        assert w.page.locator("img[src='x']").count() == 0
        # said in the agent's own terminal, seen here
        types(m, pane, "And the plums")
        began = time.monotonic()
        expect(w.conversation).to_contain_text("Reply to And the plums")
        print(f"      seen after {time.monotonic() - began:.2f} s")


def says_once(browser: Browser, m: Mallee) -> None:
    pane = m.agent("Count the pears")
    with window(browser, m) as w:
        w.open("Count the pears")
        w.say("And the plums")
        expect(w.conversation).to_contain_text("Reply to And the plums")
        expect(w.box).to_have_value("")
        assert w.conversation.get_by_text("And the plums", exact=True).count() == 1
    assert m.words(pane) == ["Count the pears", "And the plums"], m.words(pane)


def says_once_when_the_answer_is_lost(browser: Browser, m: Mallee) -> None:
    """mallee did it, and its answer never came back to the page: not said again by itself, and not called unsent."""
    pane = m.agent("Count the pears")
    with window(browser, m) as w:
        w.open("Count the pears")
        def lose(route: Route) -> None:
            if (route.request.post_data_json or {}).get("method") != "say":
                route.continue_()
                return
            route.fetch()
            route.abort()
        w.page.route("**/api/do", lose)
        w.say("And the plums")
        w.until("it did not arrive", lambda: "And the plums" in m.words(pane))
        w.wait(6)
        expect(w.page.get_by_text("Nothing was sent")).to_have_count(0)
        w.page.unroute("**/api/do")
        w.page.reload()
        expect(w.conversation).to_contain_text("Reply to And the plums")
        w.wait(3)
    assert m.words(pane) == ["Count the pears", "And the plums"], m.words(pane)


def answers_a_permission(browser: Browser, m: Mallee) -> None:
    """Nothing is chosen at first; choosing, Enter in it, a click on Send too soon and a held Enter send nothing; one press sends one key."""
    pane = m.agent("run make water")
    with window(browser, m) as w:
        w.thread("run make water").click()
        expect(w.card).to_contain_text("make water")
        expect(w.page).to_have_title(re.compile("run make water"))
        expect(w.card.get_by_role("radio", checked=True)).to_have_count(0)
        first = w.pick(YES)
        first.press("Enter")
        send = w.card.get_by_role("button", name="Send answer")
        w.wait(1)
        send.focus()
        for _ in range(5): w.page.keyboard.down("Enter")   # the first is a press, the others repeat it
        w.page.keyboard.up("Enter")
        expect(w.conversation).to_contain_text("Reply to run make water")
        expect(w.card).to_have_count(0)
        w.wait(1)
    assert m.log(pane, "keys") == b"1", m.log(pane, "keys")


def refuses_a_permission(browser: Browser, m: Mallee) -> None:
    pane = m.agent("ask once")
    with window(browser, m) as w:
        w.thread("ask once").click()
        expect(w.card).to_contain_text("rm -rf build")
        w.answer(NO)
        w.until("no key came", lambda: m.log(pane, "keys"))
        expect(w.card).to_have_count(0)
        w.wait(1)
    assert m.log(pane, "keys") == b"4", m.log(pane, "keys")


def a_late_answer_is_refused(browser: Browser, m: Mallee) -> None:
    """The same words are asked again while the first card is being answered: its choice goes, and no key goes to the second."""
    pane = m.agent("ask again")
    with window(browser, m) as w:
        w.thread("ask again").click()
        expect(w.card).to_contain_text("rm -rf build")
        w.pick(YES)
        w.wait(1)
        (m.home / "again").touch()
        w.until("it did not ask again", lambda: tag(m, pane, "permission") == "ask again1")
        w.card.get_by_role("button", name="Send answer").click(force=True)
        w.wait(2)
        assert m.log(pane, "keys") == b"", m.log(pane, "keys")
        expect(w.card.get_by_role("radio", checked=True)).to_have_count(0)
        w.answer(YES)
        w.until("the second was not answered", lambda: m.log(pane, "keys"))
        w.wait(1)
    assert m.log(pane, "keys") == b"1", m.log(pane, "keys")


def ends_a_word_without_sending(browser: Browser, m: Mallee) -> None:
    """The Enter that ends a Korean, Japanese or Chinese word: Safari tells it after the word has ended, the others within it.
    (The events as each browser gives them, made by the scene: no real input method is here.)"""
    pane = m.agent("Count the pears")
    with window(browser, m) as w:
        w.open("Count the pears")
        w.box.fill("배")
        for within in (True, False):
            w.box.evaluate("""(e, within) => {
                const key = () => e.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', keyCode: 229, isComposing: within, bubbles: true, cancelable: true }));
                const word = (kind) => e.dispatchEvent(new CompositionEvent('composition' + kind, { data: '배', bubbles: true }));
                word('start');
                if (within) { key(); word('end'); } else { word('end'); key(); }
            }""", within)
            w.wait(1.5)
            assert m.words(pane) == ["Count the pears"], (within, m.words(pane))
            expect(w.box).to_have_value("배")
        w.box.press("Enter")
        w.until("the next Enter does not send", lambda: m.words(pane) == ["Count the pears", "배"])


def composes_words(browser: Browser, m: Mallee) -> None:
    """Korean, Japanese and Chinese as an input method writes them, put together by the browser itself (Chromium's protocol
    drives it to that), while the agent is at work and the page is drawn again and again: no letter is lost or doubled, the
    Enter that ends a word sends nothing, the next one sends all of it once."""
    if browser.browser_type.name != "chromium": raise NotHere("Playwright has no input method for it")
    words = [("ko", ["ㅂ", "배", "뱆", "배를"], "배를"), ("ja", ["に", "にわ", "庭"], "庭"), ("zh", ["hua", "hua yuan", "花园"], "花园")]
    pane = m.agent("work")
    with window(browser, m) as w:
        w.open("work")
        expect(w.button("Stop claude")).to_be_enabled()
        keys, text = w.page.context.new_cdp_session(w.page), ""
        w.box.click()
        w.page.evaluate("""() => { window.kinds = []; for (const k of ["compositionstart", "compositionend", "keydown"])
            addEventListener(k, (e) => window.kinds.push([k, e.isTrusted, e.isComposing ?? false, e.key ?? e.data]), true); }""")
        for language, steps, word in words:
            for step in steps:
                keys.send("Input.imeSetComposition", {"text": step, "selectionStart": len(step), "selectionEnd": len(step)})
                w.wait(.4)
                assert w.box.input_value() == text + step, (language, step, w.box.input_value())
            keys.send("Input.dispatchKeyEvent", {"type": "rawKeyDown", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 229})
            keys.send("Input.insertText", {"text": word})
            keys.send("Input.dispatchKeyEvent", {"type": "keyUp", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13})
            text += word
            w.wait(1)   # (longer than the box needs to be saved)
            assert w.box.input_value() == text, (language, w.box.input_value())
            assert m.words(pane) == ["work"], (language, m.words(pane))
        kinds = w.page.evaluate("window.kinds")
        # (the protocol's own end of a word is not told as the browser's: starts and keys are)
        assert [k for k in kinds if k[0] == "keydown"] == [["keydown", True, True, "Enter"]] * 3, f"that was no input method: {kinds}"
        assert [k[1] for k in kinds if k[0] == "compositionstart"] == [True] * 3, f"that was no input method: {kinds}"
        w.box.press("Enter")
        w.until("the next Enter does not send", lambda: m.words(pane) == ["work", text])
        w.wait(2)
    assert m.words(pane) == ["work", text], m.words(pane)


def stops_by_its_button_alone(browser: Browser, m: Mallee) -> None:
    """Stop comes to stand where Send was: a double click on Send sends and stops nothing. A press of Stop then stops once.
    One that its agent doesn't hear is said."""
    pane = m.agent("Count the pears")
    with window(browser, m) as w:
        w.open("Count the pears")
        w.box.fill("work")
        w.wait(.6)   # (a button that came just now takes no press yet)
        w.button("Send").dblclick()
        stop = w.button("Stop claude")
        expect(stop).to_be_enabled()
        w.wait(3)
        assert tag(m, pane, "state") == "busy", "the second click stopped it"
        assert m.words(pane) == ["Count the pears", "work"], m.words(pane)
        # this stand-in is deaf to claude's ⌃C while it "works": after 6 s mallee knows that it didn't stop
        stop.click()
        expect(w.page.get_by_role("main")).to_contain_text("claude hasn’t stopped yet")
        phone_home.mux(m.home, "send-keys", "-t", pane, "Escape")   # (it kept the ⌃C among what is typed: no word ends it now)
        expect(stop).to_have_count(0)
        expect(w.page.get_by_role("main")).not_to_contain_text("hasn’t stopped yet")


def stops_once(browser: Browser, m: Mallee) -> None:
    """Pressed, it stops, says so, and what is said next arrives."""
    pane = m.agent("count slowly")
    with window(browser, m) as w:
        w.open("count slowly")
        w.answer(YES)
        stop = w.button("Stop claude")
        expect(stop).to_be_enabled()
        w.wait(1)
        stop.click()
        expect(w.conversation).to_contain_text(re.compile("You stopped claude|Interrupted"))
        expect(stop).to_have_count(0)
        w.wait(1)
        assert m.log(pane, "keys") == b"1\x03", m.log(pane, "keys")
        w.say("And the plums")
        expect(w.conversation).to_contain_text("Reply to And the plums")
    assert m.words(pane)[-1] == "And the plums" and m.words(pane).count("And the plums") == 1, m.words(pane)


def waits_its_turn(browser: Browser, m: Mallee) -> None:
    """What was written for later goes once, when the agent is done, and not before."""
    pane = m.agent("work")
    with window(browser, m) as w:
        w.open("work")
        expect(w.button("Stop claude")).to_be_enabled()
        w.box.fill("And the plums")
        w.button("Send when done").click()
        expect(w.page.get_by_role("list", name="Waiting to be sent")).to_contain_text("And the plums")
        w.wait(3)
        assert m.words(pane) == ["work"], m.words(pane)
        types(m, pane, "finish")
        expect(w.conversation).to_contain_text("Reply to And the plums")
        expect(w.page.get_by_role("list", name="Waiting to be sent")).to_have_count(0)
        w.wait(3)
    assert m.words(pane) == ["work", "finish", "And the plums"], m.words(pane)


def waits_after_a_failed_turn(browser: Browser, m: Mallee) -> None:
    """The agent's turn failed while a message waits: it doesn't go by itself, the page says why, and Send now sends it once."""
    pane = m.agent("work")
    with window(browser, m) as w:
        w.open("work")
        expect(w.button("Stop claude")).to_be_enabled()
        w.box.fill("And the plums")
        w.button("Send when done").click()
        waiting = w.page.get_by_role("list", name="Waiting to be sent")
        expect(waiting).to_contain_text("Goes out when claude is done")
        types(m, pane, "fail")
        expect(waiting).to_contain_text("Its last turn failed: it waits until you send something")
        w.wait(5)   # (the list is up to 2 s behind: what it says must not send it either)
        expect(waiting.get_by_role("listitem")).to_have_count(1)
        expect(waiting).to_contain_text("Its last turn failed: it waits until you send something")
        assert m.words(pane) == ["work", "fail"], m.words(pane)
        assert not w.told("say"), f"the page tried by itself, only mallee's refusal kept it back: {w.told('say')}"
        w.button("Send now").click()
        expect(w.conversation).to_contain_text("Reply to And the plums")
        expect(waiting).to_have_count(0)
        w.wait(3)
        assert len(w.told("say")) == 1, w.told("say")
    assert m.words(pane) == ["work", "fail", "And the plums"], m.words(pane)


def reloads_while_sending(browser: Browser, m: Mallee) -> None:
    """Left at a chance moment before, during and after the send, in four ways: the words are with the agent once, or on
    the page, never twice or lost, and never in the box when the agent has them. Then loaded again at rest: still so."""
    seed = int(os.environ.get("MALLEE_TEST_SEED") or time.time_ns() % 1_000_000_000)
    chance = random.Random(seed)
    pane = m.agent("Count the pears")
    rounds = [(way, moment) for way in ("loaded again", "nothing remembered", "second tab", "second browser") for moment in ("before", "during", "after")]
    chance.shuffle(rounds)
    done: list[str] = [f"MALLEE_TEST_SEED={seed}"]   # all of it is told with a red: it can depend on the rounds before
    for n, (way, moment) in enumerate(rounds):
        words = f"And the plums {n}"
        try:
            with window(browser, m) as w:
                w.open("Count the pears")
                takes(w)   # (what mallee kept is in the box)
                w.box.fill(words)
                if moment != "before": w.box.press("Enter")
                if moment == "after": expect(w.conversation).to_contain_text(f"Reply to {words}")
                # (typed words are saved after half a second; an answer empties the draft within a few ms)
                wait = chance.uniform(0, {"before": 700, "during": 400, "after": 60}[moment])
                w.page.wait_for_timeout(wait)
                done.append(f"{words!r}: {way}, {moment} the send, {wait:.0f} ms, sessionStorage: {w.page.evaluate('sessionStorage.getItem("mallee-sent")')}")
                if way in ("loaded again", "nothing remembered"):
                    if way == "nothing remembered": w.page.evaluate("sessionStorage.clear()")
                    w.page.reload()
                    once_or_kept(m, pane, [w], words, done)
                else:
                    with window(browser, m, urlsplit(w.page.url).path, beside=w if way == "second tab" else None) as other:
                        takes(other)
                        # (what was typed and not sent can still be in the first alone)
                        once_or_kept(m, pane, [other, w], words, done)
        except AssertionError as e:
            if done[0] in str(e): raise
            raise AssertionError(f"{e}\nround {words!r}: {way}, {moment} the send\n" + "\n".join(done)) from None
    said = m.words(pane)
    assert len(set(said)) == len(said), f"sent twice: {said}\n" + "\n".join(done)


def typed_before_it_is_known(browser: Browser, m: Mallee) -> None:
    """Words typed before the page heard what mallee keeps, and then loaded again: they are in the box. In a thread, and
    on the page for a new one, which can be written on while it still connects."""
    seed = int(os.environ.get("MALLEE_TEST_SEED") or time.time_ns() % 1_000_000_000)
    chance = random.Random(seed)
    m.agent("Count the pears")
    reds: list[str] = []
    with window(browser, m) as w:
        w.open("Count the pears")
        thread = w.page.url
        for n, (url, label) in enumerate([(thread, "Message to"), (f"http://{m.host}/new/{m.repo.name}", "What should be done")] * 3):
            words, wait, holds = f"And the plums {n}", chance.uniform(0, 700), True
            held: list[Route] = []
            def hold(route: Route) -> None:
                stream = "/api/stream" in route.request.url and "new" in url
                asks = route.request.url.endswith("/api/do") and (route.request.post_data_json or {}).get("method") == "kept"
                if holds and (stream or asks): held.append(route)
                else: route.continue_()
            w.page.route("**/api/**", hold)
            w.page.goto(url)
            box = w.page.get_by_role("textbox", name=re.compile("^" + label))
            expect(box).to_be_editable()
            if "new" not in url: w.until("the page never asked what is kept", lambda: held)   # (what is typed before that is keeps_its_box's)
            w.wait(.1)
            box.fill(words)
            w.wait(wait / 1000)
            # (all its asking is held: it can also be loaded again before it asked)
            holds = False
            before = f"before it the box: {box.input_value()!r}, held: {len(held)}, sessionStorage: {w.page.evaluate('JSON.stringify(sessionStorage)')}"
            w.page.reload()
            try: expect(box).to_have_value(re.compile(re.escape(words)))
            except AssertionError: reds.append(f"{label}: {words!r}, loaded again after {wait:.0f} ms, the box: {box.input_value()!r}, kept answered: {w.told('kept')[-1:]}; {before}")
            w.wait(1)
            w.page.unroute("**/api/**")
    assert not reds, f"LOST, MALLEE_TEST_SEED={seed}\n" + "\n".join(reds)


def keeps_its_box(browser: Browser, m: Mallee) -> None:
    """A thread opened by its address: who types in its box while the page still connects stays in it, and every letter is
    there."""
    m.agent("Count the pears")
    with window(browser, m) as w:
        w.open("Count the pears")
        held: list[Route] = []
        w.page.route("**/api/stream", held.append)   # (a slow line)
        w.page.reload()
        w.until("it never connected", lambda: held)
        expect(w.box).to_be_editable()
        w.box.focus()
        w.box.evaluate("e => { window.first = e }")
        w.page.keyboard.type("Paint the gate", delay=30)
        w.page.unroute("**/api/stream")   # (which lets what was held go on)
        w.page.keyboard.type(" and the fence and the door", delay=60)
        w.wait(1)
        there, same = w.box.input_value(), w.page.evaluate("window.first.isConnected")
        assert there == "Paint the gate and the fence and the door", f"there is {there!r}, still the same box: {same}"


def sent_while_unread(browser: Browser, m: Mallee) -> None:
    """Sent, now or for when the agent is done, while the words mallee keeps couldn't be read, and more typed after it: what
    was sent goes once and is in no draft, and the older and the later words are both in the box."""
    for busy in (False, True):
        title, words = f"Count the pears {'later' if busy else 'now'}", f"And the plums {'later' if busy else 'now'}"
        pane = m.agent(title)
        if busy: types(m, pane, "work")
        with window(browser, m) as w:
            w.open(title)
            takes(w)
            w.box.fill("Older words")
            w.wait(1.5)   # (saved)
            def unread(route: Route) -> None:
                if (route.request.post_data_json or {}).get("method") == "kept":
                    route.fulfill(json={"error": "The words kept for this thread could not be read.", "code": "unsaved"})
                else: route.continue_()
            w.page.route("**/api/do", unread)
            w.page.evaluate("sessionStorage.clear()")   # (this window knows nothing of them either)
            w.page.reload()
            expect(w.box).to_be_editable()
            if busy: expect(w.button("Stop claude")).to_be_enabled()
            w.box.fill(words)
            w.wait(1)
            w.button("Send when done" if busy else "Send").click()
            w.wait(1)
            adds(w, "Later words")   # (what couldn't go can be back in the box: it is typed after that, not over it)
            w.wait(1.5)
            w.page.unroute("**/api/do")
            w.page.reload()
            in_one_place(m, pane, w, None, words, busy)
            once_in_the_box(w, "Older words", "Later words")
            # (while it can't be read what mallee has nothing may go: then it is said, "Not sent", or the words are the draft's again)
            if words in m.words(pane): assert words not in w.told("kept")[-1].partition('"queue"')[0], f"it is in the draft too: {w.told('kept')[-1]}"
            else: print(f"      {words!r} did not go, and is where a person sees it", flush=True)


def named_while_kept_is_on_its_way(browser: Browser, m: Mallee) -> None:
    """The line broke and is back, X is sent and Y typed, and the thread gets its name before mallee's kept words arrive:
    the draft that goes with X is Y alone. A window that dies right then, without a word, leaves X out of the box."""
    pane = m.agent(since=str(int(time.time())))
    id = tag(m, pane, "session")
    phone_home.mux(m.home, "set", "-pu", "-t", pane, "@mallee_session")
    holds = False
    held: list[Route] = []
    says: list[dict[str, object]] = []
    with window(browser, m, breaks=True) as w:
        def through(route: Route) -> None:
            asked = route.request.post_data_json or {}
            if holds and asked.get("method") == "kept": held.append(route); return
            if asked.get("method") == "say": says.append(asked["params"])
            route.continue_()
        w.page.route("**/api/do", through)
        w.threads.locator('a[href^="/t/pane"]').first.click()
        takes(w)
        holds = True
        w.breaks()
        w.until("the line did not break: what is kept was not asked for again", lambda: held)
        w.box.fill("And the plums")
        w.box.press("Enter")
        w.box.fill("Later words")
        phone_home.mux(m.home, "set", "-p", "-t", pane, "@mallee_session", id)
        expect(w.page).to_have_url(re.compile("/t/claude"))
        holds = False
        for route in held: route.continue_()
        w.until("it was never sent", lambda: says)
        w.page.context.set_offline(True)   # (as good as dead to mallee: nothing it still says arrives)
        assert says[0].get("draft") == "Later words", f"the draft that went with it: {says[0].get('draft')!r}"
        with window(browser, m, urlsplit(w.page.url).path) as other:
            in_one_place(m, pane, other, None, "And the plums", False)
            once_in_the_box(other, "Later words")


def typed_while_taking_back(browser: Browser, m: Mallee) -> None:
    """Words typed beside a take-back, before the press and after it, while it is still on its way: it hasn't arrived yet, or
    only its answer is missing, or it goes as it goes. Loaded again at a chance moment, all of them are there, once.
    Closed for good before the answer, what was typed after the press can be gone: known, and stays in 0.4.5 (koala,
    2026-12-22). That is told on a line of its own and is not red; all else that is gone then is: what was typed before the
    press is saved by then. "pressed at once": it is not, and 0a124173 saves nothing until the take-back is answered, so all
    can be gone. So it is asked before the tab closes, 700 ms and more after the last word, whether it was saved since: red if
    not, it holds 0.4.5. MALLEE_TEST_AT_ONCE=known tells it as known, for 0a124173 alone (koala)."""
    seed = int(os.environ.get("MALLEE_TEST_SEED") or time.time_ns() % 1_000_000_000)
    chance = random.Random(seed)
    rounds = [(way, moment, False) for way in ("not arrived", "answer missing", "as it goes") for moment in ((0, 120), (120, 900))]
    rounds += [(way, (0, 900), True) for way in ("not arrived", "answer missing")]
    rounds += [("not arrived, pressed at once", (700, 900), True)] * 2
    chance.shuffle(rounds)
    reds: list[str] = []
    with between(m) as b, window(browser, b) as first:   # (it stays, and has no thread)
        for n, (way, moment, closed) in enumerate(rounds):
            words, title, wait = f"And the plums {n}", f"Count the pears for {n}", chance.uniform(*moment)
            pane = m.agent(title)
            types(m, pane, "work")
            how = f"{way}, {'closed for good' if closed else 'loaded again'} {wait:.0f} ms after the last word"
            with window(browser, b, beside=first) as w:
                w.open(title)
                takes(w)
                expect(w.button("Stop claude")).to_be_enabled()
                w.box.fill(words)
                w.button("Send when done").click()
                expect(w.page.get_by_role("list", name="Waiting to be sent")).to_contain_text(words)
                w.wait(.7)   # (a button that came just now takes no press yet)
                b.drafts.clear()
                w.box.fill("Own words")
                at_once = "at once" in way
                if closed and not at_once:
                    w.until("what was typed was never saved", lambda: "Own words" in b.drafts)
                    w.wait(.1)
                b.hold("answer" if way == "answer missing" else "request" if way.startswith("not arrived") else None)
                w.button("Take it back into the message box").click()
                if way != "as it goes": w.until("nothing was taken back", lambda: b.held)
                b.drafts.clear()
                adds(w, "Later words")
                w.wait(wait / 1000)
                w.wait(.05)
                box, noted, path = w.box.input_value(), w.page.evaluate("sessionStorage.getItem('mallee-sent')"), urlsplit(w.page.url).path
                try:
                    unsaved = at_once and not any("Own words" in d for d in b.drafts)
                    if unsaved:
                        assert os.environ.get("MALLEE_TEST_AT_ONCE") == "known", "what was typed is not saved while the take-back has no answer"
                        how += " (KNOWN on 0a124173, holds 0.4.5: not saved while the take-back has no answer)"
                    if closed:
                        shuts(w)
                        with window(browser, b, path, beside=first) as anew:
                            in_one_place(m, pane, anew, None, words, True)
                            if not unsaved or any("Own words" in d for d in b.drafts): once_in_the_box(anew, "Own words")
                            later = anew.box.input_value().count("Later words")
                            assert later <= 1, f"typed once, there {later} times"
                            assert later or not any("Later words" in d for d in b.drafts), "what was typed last arrived, and is gone"
                            if later == 0 and "KNOWN" not in how: how += " (KNOWN: what was typed after the press is gone)"
                    else:
                        w.page.reload()
                        in_one_place(m, pane, w, None, words, True)
                        once_in_the_box(w, "Own words", "Later words")
                    twice = [a for a in b.arrived if sum(o[:2] == a[:2] for o in b.arrived) > 1]
                    assert not twice, f"one take-back reached mallee twice: {twice}"
                    print(f"      {how}: {'not red' if 'KNOWN' in how else 'fine'}", flush=True)
                except AssertionError as e:
                    gone = way == "as it goes" and words not in box
                    reds.append(f"{how}: {'gone from the box BEFORE it was left; ' if gone else ''}{e}\nbefore it the box: {box!r}, sessionStorage: {noted}")
                    print(f"      {how}: RED", flush=True)
                b.hold(None)   # (what it held is let go before the next tab opens: see `loads`)
    assert not reds, f"MALLEE_TEST_SEED={seed}, {len(reds)} of {len(rounds)} red\n" + "\n".join(reds)


def typed_beside_a_second_take_back(browser: Browser, m: Mallee) -> None:
    """A take-back is answered late, and the one after it never: that is the same asked again, for the page does so with what
    was typed since, or another message's. The window stays open. What is typed on is saved all the same, all words are there
    in a new tab, and each message is in one place (b-review's case). Until mallee has answered it waits, and says that it is being taken back (koala)."""
    one, two = "And the plums", "And the figs"
    reds: list[str] = []
    for other in (False, True):
        title = f"Count the pears {'for two' if other else 'for one'}"
        pane = m.agent(title)
        types(m, pane, "work")
        with between(m) as b, window(browser, b) as w:
            w.open(title)
            takes(w)
            expect(w.button("Stop claude")).to_be_enabled()
            waiting = w.page.get_by_role("list", name="Waiting to be sent")
            def takes_back(words: str) -> None:
                waiting.get_by_role("listitem").filter(has_text=words).get_by_role("button", name="Take it back into the message box").click()
            for words in (one, two) if other else (one,):
                w.box.fill(words)
                w.button("Send when done").click()
                expect(waiting).to_contain_text(words)
            w.wait(.7)   # (a button that came just now takes no press yet)
            def held(what: str) -> bool: return any(r[0] == what for r in b.ruled)
            if other: b.rule = lambda text, n: "answer" if two not in text else None if held("request") else "request"
            else: b.rule = lambda text, n: "request" if n else "answer"
            takes_back(one)
            w.until("the first was not taken back", lambda: held("answer"))
            adds(w, "Middle words")
            if other: takes_back(two)
            w.wait(1.5)   # (it is asked again by then, where the page does so)
            again = len(b.ruled) - 1
            early = [x for x in ((one, two) if other else (one,)) if x in w.box.input_value() or not waiting.get_by_role("listitem").filter(has_text=x).filter(has_text="Taking it back.").count()]
            b.answers()
            if other: w.until("the second was not taken back", lambda: held("request"))
            w.wait(.5)
            b.saved.clear()
            adds(w, "Later words")
            how = f"{'another message' if other else 'the same'} taken back after it and never answered, the first asked again {again} times{'' if again else ', so this shows nothing of asking again'}"
            try:
                assert not early, f"mallee had not answered, and it is not shown as on its way back: {early}"
                w.until("what was typed is not saved while the second take-back has no answer", lambda: any("Later words" in d for d in b.saved), 3)
                w.wait(.5)
                with window(browser, b, urlsplit(w.page.url).path, beside=w) as anew:
                    takes(anew)
                    anew.wait(1)
                    once_in_the_box(anew, "Middle words", "Later words", one)
                    in_one_place(m, pane, anew, None, one, True)
                    # (asked again it arrived, or not: in the box, or it waited and is with the agent by now)
                    if other: in_one_place(m, pane, anew, None, two, False)
                print(f"      {how}: fine", flush=True)
            except AssertionError as e:
                reds.append(f"{how}: {e}")
                print(f"      {how}: RED", flush=True)
    assert not reds, "\n".join(reds)


def another_writes_while(how: Literal["cut", "silent", "refused"], *lengths: int) -> Callable[[Browser, Mallee], None]:
    def scene(browser: Browser, m: Mallee) -> None:
        """A17: this window's line breaks as its message is on the way. Another window writes in the thread, and goes to another
        one. The line is back, and this window sends its message again by itself: the other window's words are still there.
        "refused": mallee has written what the message brings, and then says no to it: its agent is gone."""
        m.agent("Weigh the apples")
        reds: list[str] = []
        for n, secs in enumerate(lengths):
            title, mine, theirs = f"Count the pears for {n}", f"And the plums {n}", f"And the figs {n}"
            pane = m.agent(title)
            with between(m) as b, between(m) as other, window(browser, b) as one, window(browser, other) as two:
                one.open(title)
                takes(one)
                one.box.fill(mine)
                one.until("the message was never kept", lambda: b.drafts[-1:] == [mine])
                b.breaks, b.refuses = "cut" if how == "refused" else how, how == "refused"
                one.button("Send").click()
                one.until("the message was never on its way", lambda: b.broken)
                began = time.monotonic()
                two.open(title)
                takes(two)
                adds(two, theirs)
                two.until("the other window's words were never kept", lambda: other.drafts and theirs in other.drafts[-1])
                two.wait(.3)   # (and it has heard so)
                two.open("Weigh the apples")
                two.wait(max(0, secs - (time.monotonic() - began)))
                was = time.monotonic() - began
                b.mend()
                two.wait(9)   # (up to 5 s to connect again)
                two.open(title)
                takes(two)
                two.wait(1)
                with window(browser, m, urlsplit(two.page.url).path) as third:   # (it knows nothing of these words)
                    takes(third)
                    box, agent = third.box.input_value(), m.words(pane)
                told = f"{how} for {was:.1f} s, said again {len(b.says)} times, box {box!r}, agent {agent}, the first window's box {one.box.input_value() if one.box.count() else None!r}"
                bad = (box.count(theirs) != 1 or theirs in agent) * "the other's words are not once in the box; " + (agent.count(mine) > 1) * "sent twice; "
                bad += (mine in agent and mine in box) * "sent, and still in the box; "
                bad += (not b.says and (how != "cut" or secs <= 5)) * "never said again, so nothing is shown; "
                bad += (how == "refused" and mine in agent) * "it was not refused; "
                bad += (how == "cut" and secs == 3 and mine not in agent) * "not sent, though the line was back in time; "
                bad += (mine not in agent and mine not in box and mine not in one.page.get_by_role("main").inner_text() and mine not in (one.box.input_value() if one.box.count() else "")) * "the message is gone"
                print(f"      {'RED ' + bad if bad else 'fine'}: {told}", flush=True)
                if bad: reds.append(f"{bad}: {told}, the first window's last calls: {one.traffic()[-9:]}")
        assert not reds, "\n".join(reds)
    scene.__name__ = f"another_writes_while_{how}"
    return scene


WRITES = [another_writes_while("cut", 2, 3, 5, 8), another_writes_while("silent", 3, 8, 15), another_writes_while("refused", 3, 5)]


def sends_into_nothing(w: Window, words: str) -> None:
    """Send is pressed, and stays on its way as long as this page is there."""
    w.page.evaluate("""() => { const real = window.fetch.bind(window); window.held = 0;
        window.fetch = (url, init) => { if (!String(url).endsWith("/api/do") || JSON.parse(init.body).method !== "say") return real(url, init);
            window.held = 1; return new Promise(() => {}); }; }""")
    w.box.fill(words)
    w.wait(.7)
    w.button("Send").click()
    w.until("it was never sent", lambda: w.page.evaluate("window.held"))


def saves_as_it_closes(browser: Browser, m: Mallee) -> None:
    """Typed, and the tab closed before the page saves by itself, whether it is asked first or not, with a Send on its way or
    without. What was typed before is there. The last half second can be gone, known (koala, 2026-12-22), but not each time,
    in either way: then the page has no last save. (A log inside the page, or Playwright's route, can lose that save by itself.)"""
    reds: list[str] = []
    came: list[bool] = []   # of each last save that came, whether a Send was on its way
    with between(m) as b, window(browser, b) as first:
        for n, (asked, pending) in enumerate(((True, True), (True, False), (False, True), (False, False))):
            title, mine = f"Count the pears for {n}", f"And the plums {n}"
            m.agent(title)
            with window(browser, b, beside=first) as w:
                w.open(title)
                takes(w)
                if pending: sends_into_nothing(w, mine)
                w.box.fill("Early words")
                w.until("the early words were never kept", lambda: any("Early words" in d for d in b.drafts))
                w.wait(1.2)   # (nor is another save due)
                b.drafts.clear()
                w.box.fill("Early words, late words")
                wait = random.uniform(.05, .4)
                w.wait(wait)
                before = any("late words" in d for d in b.drafts)
                path = urlsplit(w.page.url).path
                if asked: shuts(w)
                else: w.page.close()
                first.wait(1.5)
            with window(browser, b, path, beside=first) as anew:
                takes(anew)
                box = anew.box.input_value()
            how = f"{'asked first' if asked else 'closed'}, {'a Send on its way' if pending else 'only typed'}, {wait * 1000:.0f} ms, the box: {box!r}"
            if "late words" in box and before: print(f"      {how}: saved before it closed, says nothing", flush=True)
            elif "late words" in box: came.append(pending)
            elif any("late words" in d for d in b.drafts): reds.append(f"{how}: what was typed last arrived, and is gone")
            else: print(f"      {how} (KNOWN: the last half second is gone)", flush=True)
            if box.count("Early words") != 1 or (pending and box.count(mine) != 1): reds.append(how)
    print(f"      the last save came in {len(came)} of 4", flush=True)
    assert not reds, f"words are gone, or there twice: {reds}"
    assert True in came, "no last save came with a Send on its way"
    assert False in came, "no last save came where it was only typed"


def left_for_another_page(browser: Browser, m: Mallee) -> None:
    """Typed while a message is on its way, and the tab goes to another page. On Back all is there. In a new tab at most the
    last half second is gone: Firefox and WebKit drop a last save there. Known (koala, 2026-12-22), and told on its line."""
    class Other(http.server.BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            self.send_response(200)
            self.send_header("content-type", "text/html")
            self.end_headers()
            self.wfile.write(b"<title>Another page</title>")
        def log_message(self, format: str, *args: object) -> None: pass
    reds: list[str] = []
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Other) as other, between(m) as b, window(browser, b, visits=f"http://127.0.0.1:{other.server_port}/") as first:
        threading.Thread(target=other.serve_forever, daemon=True).start()
        first.page.context.on("close", lambda _: other.shutdown())
        for n, (pending, back) in enumerate(((True, False), (True, True), (False, False), (False, True))):
            title = f"Count the pears for {n}"
            m.agent(title)
            with window(browser, b, beside=first) as w:
                w.open(title)
                takes(w)
                if pending:
                    sends_into_nothing(w, f"And the plums {n}")
                w.box.fill("Early words")
                w.wait(2)
                b.drafts.clear()
                w.box.fill("Early words, late words")
                w.wait(random.uniform(.05, .4))
                path = urlsplit(w.page.url).path
                w.page.goto(f"http://127.0.0.1:{other.server_port}/")
                first.wait(1)
                if back:
                    w.page.go_back()
                    expect(w.box).to_have_value(re.compile("late words"))
                    continue
                w.page.close()
                with window(browser, b, path, beside=first) as anew:
                    takes(anew)
                    box = anew.box.input_value()
            how = f"{'a message on its way' if pending else 'only typed'}, a new tab: {box!r}"
            if box.count("Early words") != 1 or (pending and box.count(f"And the plums {n}") != 1): reds.append(how)
            elif "late words" not in box and any("late words" in d for d in b.drafts): reds.append(f"{how}: its last save arrived, and is gone")
            elif "late words" not in box: print(f"      {how} (KNOWN: the last half second is gone)", flush=True)
    assert not reds, f"words are gone, or there twice: {reds}"


def eight_tabs(browser: Browser, m: Mallee) -> None:
    """A browser has six connections to one address, and each window's stream keeps one. Mallee gives three windows one: every
    further tab loads all the same, says so, and can be used once the others are closed."""
    m.agent("Count the pears")
    with window(browser, m) as w:
        w.open("Count the pears")
        tabs = [w.page.context.new_page() for _ in range(7)]
        for n, tab in enumerate(tabs, 2):
            tab.goto(f"http://{m.host}/", timeout=10_000)
            if n <= 3: expect(tab.get_by_role("navigation", name="Threads")).to_contain_text("Count the pears")
            else: expect(tab.get_by_role("status").filter(has_text="open in 3 windows already")).to_be_visible()
        for tab in tabs[:-1]: tab.close()
        w.wait(.5)   # (mallee hears that they are gone)
        tabs[-1].reload(timeout=10_000)
        expect(tabs[-1].get_by_role("navigation", name="Threads")).to_contain_text("Count the pears")


def closed_for_good(browser: Browser, m: Mallee) -> None:
    """Sent, now or for when the agent is done, and no answer: it never arrived, or the answer was lost, or is still missing.
    More is typed, and the tab is closed at a chance moment, its memory with it. In a new tab what was sent is in one
    place, and what was typed is in the box. The last half second of typing can be gone, if the browser never sent it: known."""
    seed = int(os.environ.get("MALLEE_TEST_SEED") or time.time_ns() % 1_000_000_000)
    chance = random.Random(seed)
    rounds = [(busy, way) for busy in (False, True) for way in ("never arrived", "answer lost", "answer missing")]
    chance.shuffle(rounds)
    reds: list[str] = []
    with between(m) as b, window(browser, b) as w:   # (it stays, and has no thread: the browser is not closed)
        for n, (busy, way) in enumerate(rounds):
            words, title, wait = f"And the plums {n}", f"Count the pears for {n}", chance.uniform(0, 900)
            pane = m.agent(title)
            if busy: types(m, pane, "work")
            sent: list[Route] = []
            with window(browser, b, beside=w) as tab:
                def through(route: Route) -> None:
                    if (route.request.post_data_json or {}).get("method") not in ("say", "queue") or sent: route.continue_(); return
                    if way != "never arrived": route.fetch()
                    if way != "answer missing": route.abort()
                    sent.append(route)
                tab.page.route("**/api/do", through)
                tab.open(title)
                takes(tab)
                if busy: expect(tab.button("Stop claude")).to_be_enabled()
                tab.box.fill(words)
                tab.wait(.7)
                tab.button("Send when done" if busy else "Send").click()
                tab.until("it was never sent", lambda: sent)
                b.drafts.clear()
                tab.box.fill("Later words")
                tab.wait(wait / 1000)
                path = urlsplit(tab.page.url).path
                tab.page.unroute("**/api/do")   # (or its last words would stop here)
                shuts(tab)
            how = f"{'Send when done' if busy else 'Send'}, {way}, closed {wait:.0f} ms after the last word"
            with window(browser, b, path, beside=w) as anew:
                try:
                    in_one_place(m, pane, anew, None, words, busy)
                    if wait < 500 and "Later words" not in anew.box.input_value() and not any("Later words" in d for d in b.drafts): how += " (KNOWN: the last half second is gone)"
                    else: once_in_the_box(anew, "Later words")
                    print(f"      {how}: {'not red' if 'KNOWN' in how else 'fine'}", flush=True)
                except AssertionError as e:
                    reds.append(f"{how}: {e}")
                    print(f"      {how}: RED", flush=True)
    assert not reds, f"MALLEE_TEST_SEED={seed}, {len(reds)} of {len(rounds)} red\n" + "\n".join(reds)


# A key that comes a few ms after the page itself put words into the box, before that is drawn: from outside it can't be timed.
KEY = """const key = (after) => setTimeout(() => { const e = document.querySelector(".dock textarea");
    window.gap = e.value; e.focus(); e.setSelectionRange(e.value.length, e.value.length); document.execCommand("insertText", false, "\\n\\nLater words"); }, after);"""


def typed_in_the_gap(browser: Browser, m: Mallee) -> None:
    """What the page puts into the box by itself, and a key 1 to 14 ms after it: one taken back, the kept draft that comes
    while somebody types already, as a thread is opened and as it is used here again after another window wrote in it, and
    one that didn't go put back. No word is gone, then and loaded again."""
    reds: list[str] = []
    n = 10
    for way in ("taken back", "kept draft", "used here", "put back"):
        for after in (1, 5, 9, 14):
            n += 1
            words, title = f"And the plums {n}", f"Count the pears for {n}"
            pane = m.agent(title)
            if way == "taken back": types(m, pane, "work")
            if way == "kept draft":
                with window(browser, m) as before: writes(before, title, words)
            with window(browser, m) as w:
                w.page.evaluate("""({ way, after }) => { """ + KEY + """ window.key = key;
                    const real = window.fetch, asks = { "taken back": (a) => a.method === "unqueue" || a.method === "draft" && a.params.unqueue, "kept draft": (a) => a.method === "kept" && a.params.thread !== "new", "used here": (a) => a.method === "kept" && window.armed }[way];
                    let once = false;
                    window.fetch = async (to, how = {}) => { const got = await real(to, how);
                        if (once || !asks || !String(to).endsWith("/api/do") || !asks(JSON.parse(how.body))) return got;
                        once = true;
                        const text = await got.text();
                        if (way === "kept draft" || way === "used here") await new Promise((go) => setTimeout(go, 1500));   // (time to type meanwhile)
                        key(after);
                        return new Response(text, { status: got.status, headers: got.headers }); }; }""", {"way": way, "after": after})
                if way == "put back": w.page.route("**/api/do", lambda route: route.abort() if (route.request.post_data_json or {}).get("method") == "say" else route.continue_())
                w.open(title)
                own = ["Own words"]
                if way == "kept draft":
                    expect(w.box).to_be_editable()
                    w.box.fill("Own words")
                elif way == "used here":
                    takes(w)
                    with window(browser, m) as other: writes(other, title, words)
                    w.page.evaluate("window.armed = true")
                    if w.button("Use it here").is_visible(): w.button("Use it here").click()
                    else: raise AssertionError("the other window did not take it")
                    # (where nothing can be written before it was read, only the key comes)
                    try: w.box.fill("Own words", timeout=1200)
                    except Error: own = []
                else:
                    takes(w)
                    w.box.fill(words)
                    if way == "taken back":
                        expect(w.button("Send when done")).to_be_enabled()
                        w.button("Send when done").click()
                        press = w.button("Take it back into the message box")
                    else:
                        w.box.press("Enter")
                        press = w.page.get_by_role("button", name=re.compile("^(Put it back in the box|Change it)$"))
                    expect(press).to_be_enabled()
                    w.wait(.7)   # (a button that came just now takes no press yet)
                    w.box.fill("Own words")
                    w.wait(.8)   # (saved and drawn: a drawing on its way already would come between by luck)
                    if way == "taken back": press.click()
                    else: press.evaluate("(e, after) => { window.key(after); e.click(); }", after)
                w.until("no key came", lambda: w.page.evaluate("window.gap !== undefined"))
                shown = w.page.evaluate("window.gap")
                how = f"{way}, a key after {after} ms{', before it was drawn' if words not in shown else ''}"
                try:
                    w.wait(1.2)   # (drawn, and saved)
                    once_in_the_box(w, words, *own, "Later words")
                    w.page.unroute_all(behavior="ignoreErrors")
                    w.page.reload()
                    takes(w)
                    w.until(f"loaded again, the box: {w.box.input_value()!r}", lambda: "Later words" in w.box.input_value())
                    once_in_the_box(w, words, *own, "Later words")
                    print(f"      {how}: fine", flush=True)
                except AssertionError as e:
                    reds.append(f"{how}: {e}; at the key the box had {shown!r}")
                    print(f"      {how}: RED", flush=True)
    assert not reds, f"{len(reds)} of 16 red\n" + "\n".join(reds)


def writes(w: Window, title: str, words: str) -> None:
    """In that thread's box, until mallee has it."""
    w.open(title)
    takes(w)
    w.box.fill(words)
    w.until("it was never saved", lambda: any(words in str(json.loads(r.request.post_data or "{}").get("params")) for r in w.asked))
    w.wait(.3)


def shuts(w: Window) -> None:
    """Closes the tab as a person does: the page hears that it goes, and its memory goes with it."""
    browser = w.page.context.browser
    if browser and browser.browser_type.name == "webkit":   # (Playwright's never says that a tab closed that way)
        w.page.goto("about:blank")
        w.page.close()
        return
    with w.page.expect_event("close"): w.page.close(run_before_unload=True)


def adds(w: Window, words: str) -> None:
    """Typed after what is in the box."""
    w.box.evaluate("e => { e.focus(); e.setSelectionRange(e.value.length, e.value.length) }")
    w.page.keyboard.insert_text("\n\n" + words)


def once_in_the_box(w: Window, *all: str) -> None:
    box = w.box.input_value()
    assert all and not [x for x in all if box.count(x) != 1], f"each of {all} once, the box: {box!r}, kept answered: {w.told('kept')[-1:]}"


def cuts(act: str) -> Callable[[Browser, Mallee], None]:
    """b-review's list: the window is loaded again, or a second one takes the thread, between any two calls of this act.
    Each call is cut twice: before it arrives, and after, so that only its answer is lost. The words are in one place."""
    def scene(browser: Browser, m: Mallee) -> None:
        reds: list[str] = []
        played = tries = 0
        for leave in ("loaded again", "second window", "line breaks"):
            if os.environ.get("MALLEE_TEST_LEAVE", "") not in leave: continue   # (one way alone, to find something out)
            for arrives in (False, True):
                for nth in range(1, 8):
                    how = f"{act}, call {nth} {'arrived, its answer lost' if arrives else 'never arrived'}, {leave}"
                    tries += 1
                    try: method = cut(browser, m, act, nth, arrives, leave, f"And the plums {tries}")
                    except AssertionError as e: method = "?"; reds.append(f"{how}: {str(e)[:1500]}"); print(f"      {str(e)[:500]}", flush=True)
                    if not method: break
                    played += 1
                    print(f"      {how} ({method}): {'RED' if reds and reds[-1].startswith(how) else 'fine'}", flush=True)
        assert played, "no call was cut"
        assert not reds, f"{len(reds)} of {played} red\n" + "\n".join(reds)
    scene.__name__ = "cuts_" + act.replace(" ", "_")
    return scene


def cut(browser: Browser, m: Mallee, act: str, nth: int, arrives: bool, leave: str, words: str) -> str:
    """Plays the act and cuts its nth call that changes something. Which that was; "" where there are not so
    many. An act that asks for nothing at once is left all the same, for what it asks later."""
    title = f"Count the pears for {words.split()[-1]}"
    unnamed = act == "send as it is named"
    # (one that says since when it runs is in the list before its conversation has a name)
    pane = m.agent(since=str(int(time.time()))) if unnamed else m.agent(title)
    id = tag(m, pane, "session")
    if unnamed: phone_home.mux(m.home, "set", "-pu", "-t", pane, "@mallee_session")
    waits = act in ("send when done", "take back")
    if waits: types(m, pane, "work")
    phase, calls = "pass", 0
    held: list[tuple[Route, str, Optional[APIResponse]]] = []
    with window(browser, m, breaks=leave == "line breaks") as w:
        def through(route: Route) -> None:
            nonlocal phase, calls
            method = str((route.request.post_data_json or {}).get("method"))
            if method not in ("draft", "say", "queue", "unqueue") or phase == "pass": route.continue_(); return
            if phase == "no say":
                if method == "say": route.abort()
                else: route.continue_()
                return
            calls += 1
            if phase == "count" and calls < nth: route.continue_(); return
            # (this one, and all that this window asks after it)
            held.append((route, method, route.fetch() if arrives and phase == "count" else None))
            phase = "gone"
        w.page.route("**/api/do", through)
        if unnamed: w.threads.locator('a[href^="/t/pane"]').first.click()
        else: w.open(title)
        takes(w)
        if waits: expect(w.button("Stop claude")).to_be_enabled()
        queue = w.page.get_by_role("list", name="Waiting to be sent")
        if act in ("put back", "send again"):
            phase = "no say"
            w.say(words)
            press = w.page.get_by_role("button", name=re.compile("^(Put it back in the box|Change it)$" if act == "put back" else "^(Send it again|Try again)$"))
            expect(press).to_be_enabled()
        else:
            w.box.fill(words)
            press = w.button("Send when done")
            if act == "take back":
                press.click()
                expect(queue).to_contain_text(words)
                w.box.fill("Own words")
                press = w.button("Take it back into the message box")
        w.wait(.7)   # (what was typed is saved; a new button takes presses)
        phase = "count"
        if act.startswith("send as") or act == "send": w.box.press("Enter")
        else: press.click()
        end = time.monotonic() + 1.5
        while not held and time.monotonic() < end: w.wait(.02)
        if not held and nth > 1: return ""
        if unnamed: phone_home.mux(m.home, "set", "-p", "-t", pane, "@mallee_session", id)
        if leave == "line breaks":
            asked = len(w.told("kept"))
            def gone() -> None:
                nonlocal phase
                phase = "pass"   # (offline, nothing passes)
                for route, _, _ in held: route.abort()
                if act == "take back": adds(w, "More words")
            # (when the page asked, answered or not: an answer that doesn't come in time is another fault than no question)
            sent: list[float] = []
            streams: list[float] = []   # (whether it came back to mallee at all)
            def asks(r: Request) -> None:
                if r.url.endswith("/api/stream"): streams.append(time.monotonic())
                if r.url.endswith("/api/do") and (r.post_data_json or {}).get("method") == "kept": sent.append(time.monotonic())
            w.page.on("request", asks)
            w.breaks(gone)
            back = time.monotonic()
            def got() -> str: return f"the agent got the words {m.words(pane).count(words)} times, held: {[h[1] for h in held]}"
            assert m.words(pane).count(words) <= 1, got()   # (first, what matters most)
            try: w.until("the line did not break: what is kept was not asked for again", lambda: len(w.told("kept")) > asked)
            except AssertionError as no:
                when = ", ".join(f"{t - back:+.2f}" for t in sent) or "never"
                raise AssertionError(f"{no}; {got()}; the line was opened again {len(streams)} times; the page asked {len(sent)} times, seconds from when the line was back: {when}") from None
            in_one_place(m, pane, w, None, words, waits)
            if act == "take back": once_in_the_box(w, "Own words", "More words")
        elif leave == "loaded again":
            phase = "pass"   # (what a page still says as it closes does arrive)
            w.page.reload()
            in_one_place(m, pane, w, None, words, waits)
            if act == "take back": once_in_the_box(w, "Own words")
        else:
            with window(browser, m, urlsplit(w.page.url).path) as other:
                takes(other)
                phase = "pass"
                for route, _, told in held:   # late, but there
                    if told: route.fulfill(response=told)
                    else: route.continue_()
                in_one_place(m, pane, other, w, words, waits)
                if act == "take back": once_in_the_box(other, "Own words")
        return held[0][1] if held else "asks for nothing"


def takes(w: Window) -> bool:
    """Has the thread to itself. Whether it had to be asked for, as it is open elsewhere."""
    here, asked = w.button("Use it here"), False
    end, there = time.monotonic() + 15, 0.0
    while time.monotonic() < end:
        # (the box can stand there for a moment before the page is told that another window has the thread)
        there = (there or time.monotonic()) if w.box.count() and w.told("kept") else 0.0
        if here.is_visible(): here.click(); asked = True
        elif there and time.monotonic() - there > .5: return asked
        w.wait(.1)
    raise AssertionError(f"no box to write in, the page says: {w.page.get_by_role('main').inner_text()[-500:]!r}")


def in_one_place(m: Mallee, pane: str, w: Window, first: Optional[Window], words: str, waits: bool) -> None:
    """With the agent, in the box, among what waits or beside the box: in one of them, for 2 s on end, and again after what
    could change it. Words that never left the first window may still be there."""
    def places(one: Window) -> dict[str, int]:
        return dict(one.page.evaluate("""(x) => { const count = (all, text) => [...document.querySelectorAll(all)].filter((e) => text(e).split("\\n").includes(x)).length;
            return { box: count(".dock textarea", (e) => e.value), waits: count(".queue li .cut", (e) => e.textContent), beside: count(".person:has(.note)", (e) => e.innerText) } }""", words))
    for when in ("then", *(("its agent done",) if waits else ()), "loaded once more"):
        if when == "its agent done": types(m, pane, "finish")
        if when == "loaded once more": w.page.reload()
        if takes(w) and when == "loaded once more": print("      (loaded again, it was asked once more whether to use the thread here)", flush=True)
        began, good = time.monotonic(), 0.0
        end = began + 20   # (a page that lost its line waits a while before it tries again)
        # (after 4 s the page says what may not have arrived: "then" is looked at for longer)
        while good == 0 or time.monotonic() - good < 2 or (when == "then" and time.monotonic() - began < 6):
            now = {"agent": m.words(pane).count(words), **places(w)}
            # (the window that let go shows as text what mallee isn't known to have)
            there = {**places(first), "shown": first.page.evaluate("(x) => document.querySelector('main')?.innerText.split('\\n').filter((l) => l.trim() === x).length ?? 0", words)} if first else {}
            right = sum(now.values()) == 1 or (sum(now.values()) == 0 and any(there.values()))
            good = (good or time.monotonic()) if right else 0.0
            if time.monotonic() > end and not right:
                raise AssertionError(f"{when}: {now}, the first window: {there or 'gone'}, kept answered: {w.told('kept')[-1:]}")
            w.wait(.1)


def once_or_kept(m: Mallee, pane: str, windows: list[Window], words: str, done: list[str]) -> None:
    """With the agent once and in no box, or not sent: then in one box, or to be read, in the window that let go of the
    thread too. True for 2 s on end, again where that one uses the thread once more (then in its box), and again after
    the other is loaded once more."""
    def reads(one: Window) -> bool:
        return bool(one.page.evaluate("""(x) => { const main = document.querySelector("main"); if (!main) return false;
            return [main.innerText, ...[...main.querySelectorAll("textarea")].map((e) => e.value)].some((t) => t.includes(x)) }""", words))
    for when in ("then", *(("used in the first window again",) if len(windows) > 1 else ()), "loaded once more"):
        w = windows[1] if when.startswith("used") else windows[0]
        if when == "loaded once more": w.page.reload()
        takes(w)
        end, good = time.monotonic() + 12, 0.0
        while good == 0 or time.monotonic() - good < 2:
            sent, boxes = m.words(pane).count(words), [one.box.input_value().count(words) if one.box.count() else 0 for one in windows]
            read = [reads(one) for one in windows]
            if sent: right = sent == 1 and sum(boxes) == 0
            elif when.startswith("used"): right = boxes[1] == 1 and boxes[0] == 0 or sum(boxes) == 0 and read[1]   # (beside the box: it may not have arrived)
            else: right = sum(boxes) == 1 or sum(boxes) == 0 and any(read)
            good = (good or time.monotonic()) if right else 0.0
            if time.monotonic() > end and not right:
                told = f"{when}: with the agent {sent} times, in the boxes: {boxes}, to be read in: {read}, kept answered: {w.told('kept')[-1:]}"
                if sent == 0 and not any(read) and when == "then" and len(windows) > 1:
                    takes(windows[1])
                    windows[1].wait(2)
                    back = words in windows[1].box.input_value()
                    told = f"{'HIDDEN: back in the first window once the thread is used there again' if back else 'LOST: not in the first window either, used there again'}; {told}"
                raise AssertionError(told + "\n" + "\n".join(done))
            w.wait(.1)


def answered_in_the_terminal(browser: Browser, m: Mallee) -> None:
    """The card goes, says so to one who was at it, and what was chosen in it goes nowhere."""
    pane = m.agent("run make water")
    with window(browser, m) as w:
        w.thread("run make water").click()
        w.pick(NO)
        # all that the card says from here on, for the one who reads a red
        w.page.evaluate("""() => { const all = window.cardSaid = []; const look = () => { const now = [...document.querySelectorAll("section.q, .q-over")].map((e) => e.innerText + (e.querySelector("[role=radio][aria-checked=true], input[type=radio]:checked") ? " [chosen]" : "")).join(" | "); if (now !== all.at(-1)) all.push(now) };
            look(); new MutationObserver(look).observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true }) }""")
        phone_home.mux(m.home, "send-keys", "-t", pane, "1")
        expect(w.card).to_have_count(0)
        w.wait(1)   # (the card says it after half a second: a redraw can take a question away for a moment)
        said = w.page.evaluate("window.cardSaid")
        print(f"      the card said: {json.dumps(said, ensure_ascii=False)}", flush=True)
        assert w.page.get_by_role("status").filter(has_text="answered somewhere else").count() == 1, said
        assert not [x for x in said if "new question" in x], "it was the same question all the time"
        expect(w.conversation).to_contain_text("Reply to run make water")
        w.wait(1)
    assert m.log(pane, "keys") == b"1", m.log(pane, "keys")


def stays_where_it_is(browser: Browser, m: Mallee) -> None:
    """A long question is read to its end and the wheel turned on: only the conversation scrolls, never the whole window."""
    m.agent("ask long")
    with window(browser, m) as w:
        w.thread("ask long").click()
        w.wait(.5)
        w.card.get_by_role("button", name="Show the whole command").click()
        w.conversation.hover(position={"x": 5, "y": 5})
        for _ in range(20):
            w.page.mouse.wheel(0, 450)
            w.wait(.15)
        assert w.conversation.evaluate("e => e.scrollTop + e.clientHeight >= e.scrollHeight - 1"), "it was not read to its end"
        slid = w.page.evaluate("document.scrollingElement.scrollTop")
        assert slid == 0, f"the whole window slid by {slid} px"


def reads_all_before_a_yes(browser: Browser, m: Mallee) -> None:
    """200 lines: no Yes until they were opened and scrolled through, a No at any time."""
    pane = m.agent("ask long")
    with window(browser, m) as w:
        w.thread("ask long").click()
        expect(w.choice(YES)).to_be_disabled()
        expect(w.choice(NO)).to_be_enabled()
        w.wait(.5)   # (a card that came just now takes no press yet)
        w.card.get_by_role("button", name="Show the whole command").click()   # (the conversation has one too)
        w.pick(YES)
        send = w.card.get_by_role("button", name="Send answer")
        # (picking by its name scrolls there at once: what lies between was never in view)
        w.wait(1)
        send.click()
        w.wait(1)
        assert m.log(pane, "keys") == b"", "sent unread"
        # with the wheel, as a person: up to its beginning, then down, each step drawn before the next
        w.conversation.hover(position={"x": 5, "y": 5})
        went: list[int] = []
        for turn, there in ((-2000, "e.scrollTop <= 0"), (450, "e.scrollTop + e.clientHeight >= e.scrollHeight - 1")):
            end = time.monotonic() + 20
            while not w.conversation.evaluate("e => " + there):
                assert time.monotonic() < end, f"it does not scroll: {went}"
                w.page.mouse.wheel(0, turn)
                w.wait(.15)
                went.append(round(w.conversation.evaluate("e => e.scrollTop")))
        print(f"      scrolled by {went}", flush=True)
        w.wait(1.2)   # (and Send counts once the card has stood still)
        expect(send).not_to_have_attribute("aria-disabled", "true")
        send.click()
        w.until("read, and not sent", lambda: m.log(pane, "keys"))
        w.wait(1)
    assert m.log(pane, "keys") == b"1", m.log(pane, "keys")


def a_send_that_stands_still_counts(browser: Browser, m: Mallee) -> None:
    """The conversation glides to its end when the room under it changes. A second after that Send has stood still, and a
    press of it counts."""
    pane = m.agent("ask long")
    with window(browser, m) as w:
        w.thread("ask long").click()
        expect(w.choice(NO)).to_be_enabled()
        w.wait(.5)
        w.card.get_by_role("button", name="Show the whole command").click()
        w.conversation.hover(position={"x": 5, "y": 5})
        for turn, there in ((-2000, "e.scrollTop <= 0"), (450, "e.scrollTop + e.clientHeight >= e.scrollHeight - 1")):
            end = time.monotonic() + 20
            while not w.conversation.evaluate("e => " + there):
                assert time.monotonic() < end, "it does not scroll"
                w.page.mouse.wheel(0, turn)
                w.wait(.15)
        w.pick(YES)
        w.wait(2)
        size = w.page.viewport_size
        assert size
        w.page.set_viewport_size({"width": size["width"], "height": size["height"] - 20})
        w.wait(1)
        w.card.get_by_role("button", name="Send answer").click()
        w.until("it stood still for a second, and the press did nothing", lambda: m.log(pane, "keys"), 3)
    assert m.log(pane, "keys") == b"1", m.log(pane, "keys")


def opens_at_its_end_while_a_reply_is_written(browser: Browser, m: Mallee) -> None:
    """A long thread opened while its agent writes: the reply, under the last thing said, not the thread's beginning."""
    pane = m.agent("Count the pears")
    [told] = (m.home / ".claude/projects").glob(f"*/chat-{m.home.name}-{pane[1:]}.jsonl")
    with told.open("a") as out:
        for n in range(1, 1001):
            for role, said in (("user", f"And shelf {n}"), ("assistant", f"Step {n} of the long shelf.")):
                out.write(json.dumps({"type": role, "version": "2.1.355", "cwd": str(m.repo), "sessionId": told.stem, "uuid": f"{role}-{n}",
                    "message": {"role": role, "model": "opus", "content": said if role == "user" else [{"type": "text", "text": said}]}}) + "\n")
    phone_home.mux(m.home, "send-keys", "-t", pane, "write on", "Enter")
    with window(browser, m) as w:
        w.thread("Count the pears").click()
        expect(w.conversation).to_contain_text("counted one by one")
        w.wait(2)
        expect(w.conversation.get_by_text("counted one by one")).to_be_in_viewport()
        expect(w.conversation.get_by_text("Step 1000 of the long shelf.")).to_be_attached()


def says_only_no_to_what_is_cut(browser: Browser, m: Mallee) -> None:
    pane = m.agent("ask clip")
    with window(browser, m) as w:
        w.thread("ask clip").click()
        expect(w.card).to_contain_text("rm -rf build")
        expect(w.choice(YES)).to_be_disabled()
        w.answer(NO)
        w.until("no key came", lambda: m.log(pane, "keys"))
        w.wait(1)
    assert m.log(pane, "keys") == b"4", m.log(pane, "keys")


def inbox(w: Window) -> Locator:
    """The Inbox, opened from the list."""
    w.threads.get_by_role("link", name=re.compile("Inbox")).click()
    expect(w.title).to_have_text("Inbox")
    return w.page.get_by_role("region", name="Inbox")


def inbox_shows_what_waits(browser: Browser, m: Mallee) -> None:
    """One agent asks, one failed, one rests: the first two are there, each under its own heading, and lead to their threads.
    What is dealt with is gone by itself, and with the last of them it says that nothing waits."""
    m.agent("Count the pears")
    asks, fails = m.agent("run make water"), m.agent("work")
    until("work took the terminal", lambda: tag(m, fails, "state") == "busy")   # (what is typed before that is thrown away)
    types(m, fails, "fail")
    with window(browser, m) as w:
        expect(w.page).to_have_title(re.compile("run make water waits for you"))
        them = inbox(w)
        waiting, failed = them.get_by_role("region", name="Waits for you"), them.get_by_role("region", name="Ended early")
        expect(waiting.get_by_role("listitem")).to_have_count(1)
        expect(waiting).to_contain_text("run make water \u00b7 claude \u00b7 garden")
        expect(failed.get_by_role("listitem")).to_have_count(1)
        expect(failed).to_contain_text("work \u00b7 claude \u00b7 garden")
        expect(w.thread("Count the pears")).to_be_visible()
        expect(them).not_to_contain_text("Count the pears")
        expect(w.page.get_by_role("main")).to_contain_text("1 waiting")
        w.picture("inbox")
        waiting.get_by_role("link").click()
        expect(w.title).to_have_text("run make water")
        expect(w.card).to_contain_text("make water")
        inbox(w)
        phone_home.mux(m.home, "send-keys", "-t", asks, "1")   # (answered in the terminal, the Inbox open)
        expect(waiting).to_have_count(0)
        expect(w.page).not_to_have_title(re.compile("waits for you"))
        failed.get_by_role("link").click()
        expect(w.title).to_have_text("work")
        types(m, fails, "And the plums")
        expect(w.conversation).to_contain_text("Reply to And the plums")
        inbox(w)
        expect(them).to_contain_text("Nothing waits for you")


def inbox_has_what_the_terminal_left_unread(browser: Browser, m: Mallee) -> None:
    """Done and not looked at, as the terminal keeps it: it is there until it is opened, and then for the terminal too."""
    pane = m.agent("Count the pears")
    unread = m.home / "config/mallee/unread"
    unread.write_text(f"{m.repo}\tlocal:{m.repo}#{pane}\n")
    with window(browser, m) as w:
        done = inbox(w).get_by_role("region", name="Done, not looked at yet")
        expect(done).to_contain_text("Count the pears \u00b7 claude \u00b7 garden")
        w.wait(3)
        assert str(pane) in unread.read_text(), "to see it in the Inbox is not to have looked at it"
        done.get_by_role("link").click()
        expect(w.conversation).to_contain_text("Reply to Count the pears")
        w.until("the terminal still has it as unread", lambda: unread.read_text() == "")
        expect(inbox(w)).to_contain_text("Nothing waits for you")


def done(w: Window) -> Locator:
    return w.page.get_by_role("region", name="Inbox").get_by_role("region", name="Done, not looked at yet")


def finish(w: Window, m: Mallee, pane: str) -> None:
    """Its turn ends, after mallee saw it at work: it looks every 2 s, and one between two looks is never unread."""
    w.until("mallee didn't see it at work", lambda: tag(m, pane, "turn") == "ran")
    types(m, pane, "finish")
    w.until("it isn't done", lambda: tag(m, pane, "state") == "done")


def inbox_has_what_was_done_meanwhile(browser: Browser, m: Mallee) -> None:
    """"When an agent asks you something or is done, it shows here", with no terminal open: done while another thread was
    looked at. Once it was opened it is gone for good, and what is done before the person's eyes never comes."""
    m.agent("Count the pears")
    pane = m.agent("work")
    with window(browser, m) as w:
        w.open("Count the pears")
        finish(w, m, pane)
        inbox(w)
        expect(done(w)).to_contain_text("work \u00b7 claude \u00b7 garden")
        w.picture("inbox-done")
        done(w).get_by_role("link").click()
        expect(w.conversation).to_contain_text("Finished")
        w.wait(3)
        expect(inbox(w)).to_contain_text("Nothing waits for you")
        w.page.reload()
        expect(w.thread("work")).to_be_visible()
        w.wait(5)
        expect(w.page.get_by_role("region", name="Inbox")).to_contain_text("Nothing waits for you")
        w.open("work")
        types(m, pane, "work")
        expect(w.button("Stop claude")).to_be_enabled()
        finish(w, m, pane)
        w.until("mallee didn't take it as read", lambda: tag(m, pane, "turn") == "")
        inbox(w)
        w.wait(3)
        expect(w.page.get_by_role("region", name="Inbox")).to_contain_text("Nothing waits for you")


def inbox_has_what_was_done_beside_a_terminal(browser: Browser, m: Mallee) -> None:
    """As before, and a terminal is open too, on another thread."""
    m.agent("Count the pears")
    pane = m.agent("work")
    t = tui_terminal.Terminal(m.home, cwd=m.repo)
    t.expect(tui_terminal.READY)
    t.click("Count the pears")
    t.expect("Count the pears \u00b7 claude")   # (its tab)
    with window(browser, m) as w:
        w.open("Count the pears")
        finish(w, m, pane)
        inbox(w)
        expect(done(w)).to_contain_text("work \u00b7 claude \u00b7 garden")
        t.expect(tui_terminal.READY)   # (it was open all the time)


def inbox_leaves_out_a_helper_that_is_done(browser: Browser, m: Mallee) -> None:
    """A helper with a lead is the lead's to look at when it is done. One that asks shows all the same, and the lead when it is done."""
    m.agent("Count the pears")
    lead = m.agent("work")
    helper = m.agent("work", parent=lead, name="cart-tests", task="Test the cart")
    m.agent("run make water", parent=lead, name="cart-water", task="Water the cart")
    with window(browser, m) as w:
        w.open("Count the pears")
        w.until("the helper isn't at work", lambda: tag(m, helper, "state") == "busy")
        w.wait(3)   # (a look of mallee's is every 2 s; a helper gets no mark of it)
        types(m, helper, "finish")
        w.until("the helper isn't done", lambda: tag(m, helper, "state") == "done")
        w.wait(4)
        finish(w, m, lead)
        them = inbox(w)
        expect(done(w)).to_contain_text("work \u00b7 claude \u00b7 garden")   # (it came later than the helper would have)
        expect(done(w).get_by_role("listitem")).to_have_count(1)
        expect(them.get_by_role("region", name="Waits for you").get_by_role("listitem")).to_have_count(1)
        expect(them.get_by_role("region", name="Waits for you")).to_contain_text("make water")
        expect(them).not_to_contain_text("Test the cart")
        expect(them).not_to_contain_text("cart-tests")
        w.picture("inbox-helper")


def only(m: Mallee, *agents: str) -> None:
    for name in ("claude", "codex", "pi", "opencode", "agy", "grok"):
        if name not in agents: (m.home / "bin" / name).unlink()


def welcome_where_it_is_not_known(browser: Browser, m: Mallee) -> None:
    """Of codex mallee can't tell whether somebody signed in: it is on this computer, not ready, the steps stand there, and a
    folder can be chosen all the same."""
    only(m, "codex")
    with window(browser, m, "/start") as w:
        page = w.page.get_by_role("main")
        expect(page.get_by_role("heading", name="codex is on this computer")).to_be_visible()
        expect(page).to_contain_text("If it asks you to sign in, do that in its own terminal:")
        expect(page.get_by_role("code")).to_have_text("codex")
        expect(page).not_to_contain_text("ready")
        expect(page).not_to_contain_text("needs a sign-in")
        expect(w.button("Choose a folder\u2026")).to_be_enabled()
        w.picture("first-codex")


def says_nothing_where_a_key_may_do(browser: Browser) -> None:
    """Nobody signed in to claude, but there is a key in the environment: it isn't called not signed in, nowhere."""
    with mallee({"ANTHROPIC_API_KEY": "made-up"}) as m:
        only(m, "claude")
        with window(browser, m, "/new/garden") as w:
            expect(w.page.get_by_role("combobox", name="Agent").locator("option:not([disabled])")).to_have_text(["claude"])   # (those not here are named, and can't be picked)
            w.page.goto(f"http://{m.host}/start")
            page = w.page.get_by_role("main")
            expect(page.get_by_role("heading", name="claude is on this computer")).to_be_visible()
            expect(page).not_to_contain_text("needs a sign-in")
            expect(page.get_by_role("heading", name="Sign in to claude")).to_have_count(0)
            assert "made-up" not in w.page.content()
            w.picture("first-key")


def begins_with_no_agent(browser: Browser, m: Mallee) -> None:
    """The whole first time: no agent, no project. The page notices by itself that claude was installed, then that somebody
    signed in, and only then asks for a folder. No step is there before its turn."""
    m.run("stop")
    m.child.wait(timeout=35)
    programs, claude = m.home / "bin", m.home / "bin/claude"
    program = claude.read_text()
    for name in ("claude", "codex", "pi", "opencode", "agy", "grok"):
        (programs / name).unlink()
        real = shutil.which(name, path=m.env["PATH"])
        assert real is None, f"this machine has an agent of its own, {real}: the scene can't be played here"
    (m.home / "config/mallee/projects").unlink()
    shop_at_home(m)
    assert not (m.home / ".claude/.credentials.json").exists()
    m.repo = m.home   # (not started from within a project)
    m.start()
    with window(browser, m) as w:
        page, folder = w.page.get_by_role("main"), w.button("Choose a folder…")
        said = lambda what: w.picture(f"first-{what}")
        expect(w.title).to_have_text("Welcome")
        expect(page.get_by_role("heading", name="Get an agent")).to_be_visible()
        expect(page.locator("a[href^='https://claude.com/']")).to_have_text(re.compile("How to get it"))
        expect(folder).to_have_count(0)
        said("none")
        claude.write_text(program)
        claude.chmod(0o700)
        expect(page.get_by_role("heading", name="Sign in to claude")).to_be_visible()
        expect(page.get_by_role("code")).to_have_text("claude")
        expect(folder).to_have_count(0)
        said("signin")
        sign_in(m)
        expect(page.get_by_role("heading", name="claude is ready")).to_be_visible()
        said("ready")
        folder.click()
        chooser = w.page.get_by_role("dialog", name="Choose a folder")
        chooser.get_by_role("button", name="shop", exact=True).click()
        chooser.get_by_role("button", name=re.compile("^Use ")).click()
        expect(w.page.get_by_role("heading", name="What should we do in shop?")).to_be_visible()
        expect(w.page.get_by_role("combobox", name="Agent").locator("option:not([disabled])")).to_have_text(["claude"])   # (those not here are named, and can't be picked)
        w.page.get_by_role("textbox", name="What should be done").fill("Paint the gate")
        w.button("Start").click()
        expect(w.conversation).to_contain_text("Reply to Paint the gate")


def one_agent_is_not_signed_in(browser: Browser, m: Mallee) -> None:
    """claude is not signed in, of codex it isn't known, pi is: claude is named as that, and the new thread is pi's unless
    another is chosen."""
    for name in ("opencode", "agy", "grok"): (m.home / "bin" / name).unlink()
    for file in (".codex/config.toml", ".pi/agent/auth.json"):
        (m.home / file).parent.mkdir(parents=True, exist_ok=True)
        (m.home / file).write_text("")
    assert not (m.home / ".claude/.credentials.json").exists()
    with window(browser, m, "/new/garden") as w:
        agent = w.page.get_by_role("combobox", name="Agent")
        expect(agent.locator("option", has_text="claude")).to_have_text("claude (needs a sign-in)")
        expect(agent.locator("option", has_text="codex")).to_have_text("codex")
        expect(agent.locator("option:checked")).to_have_text("pi")
        w.picture("first-one")
        agent.select_option("claude")
        w.wait(4)   # (the agents are looked at every 3 s: that must not take the choice away)
        expect(agent.locator("option:checked")).to_have_text("claude (needs a sign-in)")


def sign_in(m: Mallee) -> None:
    """Somebody signed in to claude, as far as mallee can tell on Linux: nothing in it is anybody's. Without it another agent
    is picked first."""
    (m.home / ".claude/.credentials.json").write_text('{"claudeAiOauth": {"accessToken": "made-up"}}')


def starts_a_thread(browser: Browser, m: Mallee) -> None:
    """One press starts one agent, in the folder that was chosen, with the words as they were written."""
    m.agent("Count the pears")
    sign_in(m)
    before = started(m)
    with window(browser, m, "/new/garden") as w:
        words = w.page.get_by_role("textbox", name="What should be done")
        words.fill("Paint the gate")
        w.button("Start").dblclick()
        expect(w.page).to_have_url(re.compile("/t/"))
        expect(w.conversation).to_contain_text("Reply to Paint the gate")
        expect(w.thread("Paint the gate")).to_be_visible()
        # (the page opens one again that was refused: the server must not have refused it)
        assert not [t for t in w.told("open") if '"error"' in t], w.told("open")
    assert started(m) == before + 1, started(m)


def keeps_the_model_it_was_begun_on(browser: Browser, m: Mallee) -> None:
    """A thread begun in New thread on a chosen model goes on with it after its agent ended. Its transcript is there before
    its first turn is: what was chosen waits for that."""
    claude = m.home / "bin/claude"
    said = claude.read_text()
    # (as claude's own: a transcript that holds no turn yet, and each reply says its time, its model and what it used)
    for old, new in (
        ('tag("session", cid)\n', 'tag("session", cid)\nwith (dir / (cid + ".jsonl")).open("a") as out: print(json.dumps(dict(type="mode", cwd=cwd, sessionId=cid)), file=out)\n'),
        ('def write(role, content):\n', 'def write(role, content):\n    while (home / "held").exists(): time.sleep(.05)\n'),
        ('type=role, version="2.1.355",', 'type=role, version="2.1.355", timestamp=time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime()),'),
        ('message=dict(role=role, model="opus", content=content)',
         'message=dict(role=role, model="claude-%s-5-6" % (sys.argv[sys.argv.index("--model")+1] if "--model" in sys.argv else "opus"), usage=dict(input_tokens=1, output_tokens=1), content=content)'),
    ):
        assert said.count(old) == 1, f"the stand-in writes in another way now: {old}"
        said = said.replace(old, new)
    claude.write_text(said)
    m.agent("Count the pears")
    sign_in(m)
    before = started(m)

    def starts() -> list[tuple[str, str, list[str]]]:
        return [json.loads(line) for line in (m.home / "started").read_text().splitlines()[before:]]

    with window(browser, m, "/new/garden") as w:
        w.page.get_by_role("button", name=re.compile("^Model:")).click()
        w.page.get_by_role("dialog", name="Models").get_by_role("button", name=re.compile("^sonnet", re.I)).click()
        (m.home / "held").touch()
        w.page.get_by_role("textbox", name="What should be done").fill("Paint the gate")
        w.button("Start").click()
        expect(w.page).to_have_url(re.compile("/t/"))
        w.until("its agent did not start", lambda: len(starts()) == 1)
        cid, _, argv = starts()[0]
        assert argv[argv.index("--model") + 1] == "sonnet", argv
        pane = "%" + cid.rsplit("-", 1)[1]
        w.until("what was chosen is not noted", lambda: tag(m, pane, "begun_on"))
        w.wait(5)   # (the list is read every 2 s: with no turn yet, the note stays)
        assert tag(m, pane, "begun_on"), "the note went before the conversation had a turn"
        (m.home / "held").unlink()
        expect(w.conversation).to_contain_text("Reply to Paint the gate")
        w.until("what was chosen never went to the conversation", lambda: not tag(m, pane, "begun_on"))
        phone_home.mux(m.home, "kill-pane", "-t", pane)
        w.wait(5)
        w.say("And the plums")
        expect(w.conversation).to_contain_text("Reply to And the plums")
    assert len(starts()) == 2, starts()
    again, _, argv = starts()[1]
    assert again == cid and "--model" in argv and argv[argv.index("--model") + 1] == "sonnet", starts()


def a_label_makes_no_new_question(browser: Browser, m: Mallee) -> None:
    """mallee learns which conversation an agent has while its question stands here: what was picked stays picked. One that
    is new, in the very same words, takes the pick away and says so."""
    claude = m.home / "bin/claude"
    says = 'tag("session", cid)\n'   # (its hook does, as it begins)
    assert says in claude.read_text(), "the stand-in says its conversation in another way now"
    claude.write_text(claude.read_text().replace(says, ""))
    sign_in(m)
    with window(browser, m, "/new/garden") as w:
        w.page.get_by_role("combobox", name="Where it works").select_option(label="In the folder itself")
        w.page.get_by_role("textbox", name="What should be done").fill("ask again")
        w.button("Start").click()
        expect(w.card).to_contain_text("rm -rf build")
        pane = next(a.split()[0] for a in phone_home.mux(m.home, "list-panes", "-a", "-F", "#{pane_id} #{@mallee_agent}").splitlines() if a.endswith(" claude"))
        no = w.card.get_by_role("radio").last   # (what isn't known whole can only be refused)
        w.wait(1)
        no.check()
        assert not tag(m, pane, "conv"), "it was known before anything was picked"
        sessions = m.home / ".claude/sessions"
        sessions.mkdir(exist_ok=True)
        thread = next((m.home / ".claude/projects").rglob(f"chat-*-{pane[1:]}.jsonl"))
        pid = phone_home.mux(m.home, "display", "-pt", pane, "#{pane_pid}").strip()
        (sessions / f"{pid}.json").write_text(json.dumps({"sessionId": thread.stem}))
        with thread.open("a") as more: more.write("\n")   # it looks again when a thread was written to
        w.until("mallee did not learn its conversation", lambda: tag(m, pane, "conv") == thread.stem)
        w.wait(4)
        expect(no).to_be_checked()
        expect(w.card).not_to_contain_text("new question")
        (m.home / "again").touch()
        w.until("it did not ask again", lambda: tag(m, pane, "permission") == "ask again1")
        expect(w.card).to_contain_text("This is a new question")
        expect(w.card.get_by_role("radio", checked=True)).to_have_count(0)
        assert m.log(pane, "keys") == b"", m.log(pane, "keys")
        w.wait(.5)   # (a card that came just now takes no choice yet)
        no.check()
        w.wait(1)
        w.card.get_by_role("button", name="Send answer").click()
        w.until("the answer did not arrive", lambda: m.log(pane, "keys"))
        w.wait(1)
    assert m.log(pane, "keys") == b"4", m.log(pane, "keys")


def shop_at_home(m: Mallee) -> Path:
    """A project mallee doesn't know yet, where the page for choosing a folder begins to look."""
    shop: Path = m.home / "shop"
    shop.mkdir()
    phone_home.git("init", "-qb", "main", cwd=shop)
    (shop / "till.txt").write_text("one\n")
    phone_home.git("add", ".", cwd=shop)
    phone_home.git("commit", "-qm", "one", cwd=shop)
    return shop


def begins_with_no_project(browser: Browser, m: Mallee) -> None:
    """Somebody's first time: a folder is chosen, the page for a new thread has it, Start is on by itself, and the thread
    begins in that folder and no other."""
    m.run("stop")
    m.child.wait(timeout=35)
    shop = shop_at_home(m)
    (m.home / "config/mallee/projects").unlink()
    sign_in(m)
    m.repo = m.home   # (not started from within a project)
    m.start()
    before = started(m)
    with window(browser, m) as w:
        expect(w.title).to_have_text("Welcome")
        w.button("Choose a folder…").click()
        chooser = w.page.get_by_role("dialog", name="Choose a folder")
        chooser.get_by_role("button", name="shop", exact=True).click()
        chooser.get_by_role("button", name=re.compile("^Use ")).click()
        # it is the folder that was chosen, not one around it: nothing is to be said about that
        expect(chooser).to_have_count(0)
        expect(w.page.get_by_role("heading", name="What should we do in shop?")).to_be_visible()
        project = w.page.get_by_role("combobox", name="Project")
        expect(project.locator("option:checked")).to_have_text("shop")
        w.page.get_by_role("textbox", name="What should be done").fill("Paint the gate")
        expect(w.button("Start")).to_be_enabled()
        # (an own copy, which stands there at first, is starts_a_thread's)
        w.page.get_by_role("combobox", name="Where it works").select_option(label="In the folder itself")
        w.button("Start").click()
        expect(w.conversation).to_contain_text("Reply to Paint the gate")
        expect(w.thread("Paint the gate")).to_be_visible()
        # (the page opens one again that was refused: the server must not have refused it)
        assert not [t for t in w.told("open") if '"error"' in t], w.told("open")
    lines = (m.home / "started").read_text().splitlines()[before:]
    folders = [json.loads(line)[1] for line in lines]
    assert folders == [str(shop)], folders


def says_that_it_is_gone(browser: Browser, m: Mallee) -> None:
    """mallee web ends without a word: the page says so and keeps what is there. Its agents go on."""
    pane = m.agent("Count the pears")
    with between(m) as b, window(browser, b) as w:
        w.open("Count the pears")
        expect(w.conversation).to_contain_text("Reply to Count the pears")
        b.ends()
        expect(w.page.get_by_role("status").filter(has_text="Connection lost")).to_be_visible(timeout=20_000)
        expect(w.conversation).to_contain_text("Reply to Count the pears")
    types(m, pane, "And the plums")
    until("its agent ended with it", lambda: "And the plums" in m.words(pane))


def keeps_it_when_another_mallee_answers(browser: Browser, m: Mallee) -> None:
    """mallee ends, and another one has its address, which doesn't know this page: the way on is said, and the words that
    were typed are there to take along."""
    m.agent("Count the pears")
    with mallee() as other, between(m) as b, window(browser, b) as w:
        w.open("Count the pears")
        w.box.fill("Half a wor")
        b.m = other
        m.kill()
        main = w.page.get_by_role("main")
        expect(main).to_contain_text("Go on in the new page", timeout=20_000)
        expect(main).to_contain_text("Half a wor")


def keeps_what_is_typed(browser: Browser, m: Mallee) -> None:
    """Without a connection Enter sends nothing and the words stay."""
    pane = m.agent("Count the pears")
    with between(m) as b, window(browser, b) as w:
        w.open("Count the pears")
        w.box.fill("Half a wor")
        b.ends()
        expect(w.page.get_by_role("status").filter(has_text="Connection lost")).to_be_visible(timeout=20_000)
        w.box.press("Enter")
        expect(w.box).to_have_value("Half a wor")
    assert m.words(pane) == ["Count the pears"], m.words(pane)


def sleeps_and_wakes(browser: Browser, m: Mallee) -> None:
    """Nothing comes for longer than the page waits, as while a computer sleeps: it says so, comes back by itself, and has
    what was said meanwhile, once."""
    pane = m.agent("Count the pears")
    with window(browser, m) as w:
        w.open("Count the pears")
        expect(w.conversation).to_contain_text("Reply to Count the pears")
        m.child.send_signal(signal.SIGSTOP)
        types(m, pane, "And the plums")
        lost = w.page.get_by_role("status").filter(has_text="Connection lost")
        expect(lost).to_be_visible(timeout=20_000)
        expect(w.conversation).to_contain_text("Reply to Count the pears")
        m.child.send_signal(signal.SIGCONT)
        began = time.monotonic()
        expect(lost).to_be_hidden(timeout=20_000)
        expect(w.conversation).to_contain_text("Reply to And the plums")
        print(f"      back after {time.monotonic() - began:.2f} s")
        assert w.conversation.get_by_text("Reply to And the plums", exact=True).count() == 1


def costs_little_at_rest(browser: Browser, m: Mallee) -> None:
    """One window with a thread at rest: what mallee web and its processes use of a core. (Linux; the build says how fast.)"""
    m.agent("Count the pears")
    with window(browser, m) as w:
        w.open("Count the pears")
        expect(w.conversation).to_contain_text("Reply to Count the pears")
        w.wait(5)
        before = used(m.child.pid)
        w.wait(20)
        share = (used(m.child.pid) - before) / 20
        print(f"      {share * 100:.1f} % of a core")
        assert share < .05, f"{share * 100:.1f} % of a core"


def says_that_it_was_stopped(browser: Browser, m: Mallee) -> None:
    pane = m.agent("Count the pears")
    with between(m) as b, window(browser, b) as w:
        w.open("Count the pears")
        b.ends("stopped")
        expect(w.page.get_by_role("main")).to_contain_text(re.compile("Open mallee again|Go on in the new page"))
    types(m, pane, "And the plums")
    until("its agent ended with it", lambda: "And the plums" in m.words(pane))


def shows_pictures(browser: Browser, m: Mallee) -> None:
    """A changed picture stands before and after, a new one alone, a renamed one is said to be; one marked looked at that changes
    again says so, and shows what it is now."""
    def git(*args: str) -> None: subprocess.run(["git", *args], cwd=m.repo, env=m.env, check=True, stdout=subprocess.DEVNULL)
    def paint(name: str, shade: int) -> None:
        def chunk(kind: bytes, data: bytes) -> bytes: return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
        rows = b"".join(b"\0" + bytes([shade, 0, 0]) * 40 for _ in range(30))
        (m.repo / name).write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 40, 30, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))
    def edits() -> None:
        """An edit of the agent's own, and the turn that says so: the page offers Changes, and reads them again."""
        with (m.repo / "list.txt").open("a") as file: file.write("plums\n")
        [told] = (m.home / ".claude/projects").glob(f"*/chat-{m.home.name}-{pane[1:]}.jsonl")
        call = f"edit-{time.monotonic_ns()}"
        turns: list[tuple[str, dict[str, object]]] = [("assistant", {"type": "tool_use", "id": call, "name": "Edit", "input": {"file_path": str(m.repo / "list.txt"), "old_string": "figs", "new_string": "figs\nplums"}}),
            ("user", {"type": "tool_result", "tool_use_id": call, "content": "ok"})]
        with told.open("a") as out:
            for role, said in turns:
                out.write(json.dumps({"type": role, "version": "2.1.355", "cwd": str(m.repo), "sessionId": told.stem, "message": {"role": role, "model": "opus", "content": [said]}}) + "\n")
    (m.repo / "art").mkdir()
    paint("art/shelf.png", 60)
    paint("art/door.png", 90)
    (m.repo / "list.txt").write_text("figs\n")
    git("add", ".")
    git("-c", "user.name=shop", "-c", "user.email=shop@example.com", "commit", "-qm", "art")
    pane = m.agent("Paint the sign")
    paint("art/shelf.png", 120)
    paint("art/sign.png", 150)
    git("mv", "art/door.png", "art/gate.png")
    edits()
    with window(browser, m) as w:
        expect(w.page.get_by_role("navigation", name="Threads")).to_contain_text("Paint the sign")
        w.page.reload()
        w.open("Paint the sign")
        w.page.get_by_role("link", name=re.compile("^Changes")).first.click()
        def card(name: str) -> Locator: return w.page.get_by_role("group", name=f"art/{name}", exact=True)
        def shade(side: str) -> int:
            picture = card("shelf.png").get_by_role("img", name=f"{side}: art/shelf.png")
            picture.scroll_into_view_if_needed()
            return int(picture.evaluate("(c) => c.getContext('2d').getImageData(1, 1, 1, 1).data[0]"))
        for name, said in (("shelf.png", "changed"), ("sign.png", "new"), ("gate.png", "renamed")):
            expect(card(name).locator(".ch-card-head .ch-told")).to_have_text(said)
        assert (shade("Before"), shade("After")) == (60, 120), (shade("Before"), shade("After"))
        card("sign.png").get_by_role("img", name="New: art/sign.png").scroll_into_view_if_needed()
        # (a renamed one's old side is asked by its old name)
        card("gate.png").scroll_into_view_if_needed()
        expect(card("gate.png").get_by_role("img")).to_have_count(2)
        card("shelf.png").locator(".ch-look").click()
        paint("art/shelf.png", 200)
        edits()
        expect(card("shelf.png")).to_contain_text("Changed since you looked at it.")
        card("shelf.png").scroll_into_view_if_needed()
        until("the old bytes still stand", lambda: shade("After") == 200)


def reads_changes(browser: Browser, m: Mallee) -> None:
    """An agent edited one file, and 44 more changed by its command: all are listed, the first 40 drawn, the others on asking.
    (With no edit of its own the page offers no Changes.) It goes on changing files while one of them is read: what is new comes in, and the file that is read stays where it is. A read that fails says so, with the way to try
    again, and keeps the list that was there; that there are no changes is said only where there are none."""
    beds = [f"beds/bed-{n:02}.txt" for n in range(46)]
    def git(*args: str) -> None: subprocess.run(["git", *args], cwd=m.repo, env=m.env, check=True, stdout=subprocess.DEVNULL)
    def changes(bed: str, words: str) -> None:
        with (m.repo / bed).open("a") as file: file.write("".join(f"{words} {n}\n" for n in range(8)))
    def edits(bed: str, words: str) -> None:
        """An edit of the agent's own: the file, and the turn that says so."""
        changes(bed, words)
        [told] = (m.home / ".claude/projects").glob(f"*/chat-{m.home.name}-{pane[1:]}.jsonl")
        call = f"edit-{time.monotonic_ns()}"
        turns: list[tuple[str, dict[str, object]]] = [("assistant", {"type": "tool_use", "id": call, "name": "Edit", "input": {"file_path": str(m.repo / bed), "old_string": "row 29", "new_string": f"row 29\n{words}"}}),
            ("user", {"type": "tool_result", "tool_use_id": call, "content": "ok"})]
        with told.open("a") as out:
            for role, said in turns:
                out.write(json.dumps({"type": role, "version": "2.1.355", "cwd": str(m.repo), "sessionId": told.stem, "message": {"role": role, "model": "opus", "content": [said]}}) + "\n")
    (m.repo / "beds").mkdir()
    for bed in beds: (m.repo / bed).write_text("".join(f"row {n}\n" for n in range(30)))
    git("add", ".")
    git("-c", "user.name=shop", "-c", "user.email=shop@example.com", "commit", "-qm", "beds")
    pane = m.agent("Water the beds")
    for bed in beds[1:45]: changes(bed, "Water the plums")
    edits(beds[0], "Water the plums")
    index = m.repo / ".git/index"
    with between(m) as b, window(browser, b) as w:
        # every word of the page, also one that stands there for a moment
        w.page.context.add_init_script("""window.none = 0; new MutationObserver(() => { if (/No changes/.test(document.body?.innerText ?? "")) window.none++; }).observe(document, { subtree: true, childList: true, characterData: true });""")
        expect(w.page.get_by_role("navigation", name="Threads")).to_contain_text("Water the beds")   # (its key is kept by then)
        w.page.reload()
        w.open("Water the beds")
        takes(w)
        types(m, pane, "work")
        w.page.get_by_role("link", name=re.compile("^Changes")).first.click()
        files, cards = w.page.get_by_role("navigation", name="Changed files"), w.page.locator(".ch-card[id]")
        def listed() -> None:
            """Where the pane is narrow, the files are behind "Files"."""
            fold = w.page.get_by_role("button", name="Files", exact=True)
            expect(fold.or_(files)).to_be_visible()
            if not files.is_visible(): fold.click()
        listed()
        expect(files).to_contain_text("45 files")
        expect(files.get_by_role("listitem").filter(has_not=w.page.locator("[aria-expanded]"))).to_have_count(45)   # (folders have rows of their own)
        expect(cards).to_have_count(40)
        w.button("Show 5 more files").click()
        expect(cards).to_have_count(45)
        # one in the middle is read, as the agent changes one above it, one below it, and itself makes a new one
        files.get_by_role("button", name=re.compile("bed-20")).click()
        read = w.page.get_by_role("group", name=beds[20], exact=True)
        w.wait(.5)
        def top() -> float:
            box = read.bounding_box()
            assert box, "what is read is gone"
            return box["y"]
        listed()   # (a file chosen may fold the list again)
        stood, far, seen = top(), 0.0, 0
        for n in range(5):
            changes(beds[40], f"Pick the figs {n}")
            if n == 2: changes(beds[45], "Sow the beans")
            edits(beds[3], f"Pick the figs {n}")
            end = time.monotonic() + 1.5
            while time.monotonic() < end:
                far = max(far, abs(top() - stood))
                w.wait(.05)
            seen += w.page.get_by_role("group", name=beds[3], exact=True).get_by_text(f"Pick the figs {n} 7", exact=True).count()
        expect(files).to_contain_text("46 files")
        expect(w.page.get_by_role("group", name=beds[3], exact=True)).to_contain_text("Pick the figs 4 7")
        print(f"      what is read moved by {far:.0f} px at most, {seen} of 5 changes were there within 1.5 s", flush=True)
        assert far <= 2, f"what is read moved by {far:.0f} px as the agent changed other files"
        # git can't be read: with the list there it stays, and as the page is loaded now
        kept = index.read_bytes()
        index.write_bytes(b"broken")
        edits(beds[3], "Pick the last figs")
        expect(w.page.get_by_text("Could not refresh changes")).to_be_visible()
        assert cards.count() >= 40, "the list that was there is gone"
        assert w.page.evaluate("window.none") == 0, "it said that there are no changes"
        w.page.reload()
        expect(w.page.get_by_text("The changes can’t be read right now")).to_be_visible()
        w.wait(1)
        index.write_bytes(kept)
        w.button("Try again").click()
        listed()
        expect(files).to_contain_text("46 files")
        expect(w.page.get_by_role("group", name=beds[3], exact=True)).to_contain_text("Pick the last figs 7")
        assert w.page.evaluate("window.none") == 0, "it said that there are no changes"
        # and where there are none, it says so
        git("checkout", "-q", "--", ".")
        w.page.reload()
        expect(w.page.get_by_text("No changes to show")).to_be_visible()
        assert w.page.evaluate("window.none") > 0, "the watch for these words hears nothing"


def types(m: Mallee, pane: str, words: str) -> None:
    phone_home.mux(m.home, "send-keys", "-t", pane, words, "Enter")


def tag(m: Mallee, pane: str, name: str) -> str:
    return str(phone_home.mux(m.home, "display", "-pt", pane, f"#{{@mallee_{name}}}")).strip()


def used(pid: int) -> float:
    """Seconds of processor time of this process and all under it, those that ended too."""
    stat: dict[int, tuple[int, float]] = {}
    for file in Path("/proc").glob("[0-9]*/stat"):
        try: part = file.read_text().rsplit(")", 1)[1].split()
        except OSError: continue   # it ended meanwhile
        stat[int(file.parent.name)] = int(part[1]), sum(map(int, part[11:15])) / os.sysconf("SC_CLK_TCK")
    under = {pid}
    while more := {p for p, (parent, _) in stat.items() if parent in under} - under: under |= more
    return sum(stat[p][1] for p in under if p in stat)


def started(m: Mallee) -> int:
    file = m.home / "started"
    return len(file.read_text().splitlines()) if file.exists() else 0


ALONE: tuple[Scene, ...] = (list_and_thread, by_keyboard, lost_and_back, long_thread, names, stands_still, cards, looks)
CUTS = tuple(cuts(act) for act in ("send", "send as it is named", "send when done", "take back", "put back", "send again"))
REAL = (opens_with_the_key, loaded_again_before_the_first_line, shows_a_thread, says_once, says_once_when_the_answer_is_lost, answers_a_permission, refuses_a_permission, opens_at_its_end_while_a_reply_is_written, a_send_that_stands_still_counts,
        a_late_answer_is_refused, answered_in_the_terminal, reads_all_before_a_yes, stays_where_it_is, reads_changes, shows_pictures, says_only_no_to_what_is_cut,
        ends_a_word_without_sending, composes_words, stops_by_its_button_alone, stops_once, waits_its_turn, waits_after_a_failed_turn, reloads_while_sending, *CUTS, typed_before_it_is_known, sent_while_unread,
        named_while_kept_is_on_its_way, typed_while_taking_back, typed_beside_a_second_take_back, closed_for_good, *WRITES, saves_as_it_closes, left_for_another_page, eight_tabs, typed_in_the_gap, keeps_its_box, starts_a_thread, keeps_the_model_it_was_begun_on, a_label_makes_no_new_question, begins_with_no_project, begins_with_no_agent, one_agent_is_not_signed_in, inbox_shows_what_waits, inbox_has_what_the_terminal_left_unread, inbox_has_what_was_done_meanwhile, inbox_has_what_was_done_beside_a_terminal,
        inbox_leaves_out_a_helper_that_is_done, welcome_where_it_is_not_known, says_that_it_is_gone, keeps_it_when_another_mallee_answers, keeps_what_is_typed, sleeps_and_wakes, costs_little_at_rest, says_that_it_was_stopped)

if __name__ == "__main__":
    main({s.__name__: s for s in ALONE} if sys.argv[1] == "sample" else {**{s.__name__: with_mallee(s) for s in REAL}, says_nothing_where_a_key_may_do.__name__: says_nothing_where_a_key_may_do})
