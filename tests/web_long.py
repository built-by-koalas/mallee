"""Run python3 tests/web_long.py target/debug/mallee [--browser=firefox] [part of a scene's name]: a long question, and what
waits after a Stop, in a real browser and in mallee's terminal at once. Needs web_harness.py and what that needs."""
from pathlib import Path
import tempfile
import time

from playwright.sync_api import Browser, Route, expect

import web_beside
from tui_terminal import end_servers, ends_cleanly
from web_harness import Server, Window, main, window
from web_pages import takes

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


def late_there(browser: Browser) -> None: waits_after_a_stop(browser, "late paint")


def model_there(browser: Browser) -> None: waits_after_a_stop(browser, "/model opus")


if __name__ == "__main__":
    ends_cleanly()
    main({s.__name__: s for s in (long_question, late_there, model_there)})
