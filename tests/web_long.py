"""Run python3 tests/web_long.py target/debug/mallee [--browser=firefox] [part of a scene's name]: a long question, and what
waits after a Stop, and a line that is lost, in a real browser and in mallee's terminal at once. Needs web_harness.py and what that needs."""
from contextlib import suppress
import json
from pathlib import Path
import random
import re
import select
import socket
import tempfile
import threading
import time
from typing import Any, Callable

from playwright.sync_api import Browser, Error, Route, expect

import web_beside
from tui_terminal import end_servers, ends_cleanly
from web_harness import Mallee, Server, Window, main, window
from web_pages import in_one_place, once_in_the_box, takes, types, with_mallee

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
    main({s.__name__: s for s in (long_question, late_there, model_there, held_words_end, next_goes_too_browser, next_goes_too_terminal, esc_there)}
         | {s.__name__: with_mallee(s) for s in (line_lost_as_it_is_sent, line_lost_as_it_is_taken_back, taken_back_on_its_way_in)})
