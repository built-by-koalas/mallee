"""Run python3 tests/web_paste.py <test build with files on> [--browser=chromium] [part of a scene's name …]. A picture
pasted into a running thread with a stand-in claude (tests/web_files.py's): it arrives once, as a picture, with its words."""
import base64
import json
import re
from pathlib import Path

from playwright.sync_api import Browser, Route, expect

import phone_home
from web_find import saved
from web_files import PNG, got, nothing_left, once, thread, picture, told_once, with_mallee
from web_harness import Mallee, Window, main, pictures, window


OTHER = picture(b"\xd0\x6a\x2c")

# A question that opens as a picture lands in the box, where the file `trap` is there: what is typed at it is logged.
ASKS = r'''                    typed += f"[Image #{len(images)}] "
                    if (home / "trap").exists():
                        tag("permission", "trap")
                        tag("state", "asks")
                        print("\033[2J\033[H" + box("rm -rf /srv").replace("\n", "\r\n"), end="", flush=True)
                        while True:
                            keys = os.read(0, 4096)
                            with (home / (cid + ".keys")).open("ab", buffering=0) as out: out.write(keys)
'''
assert phone_home.AGENT.count('                    typed += f"[Image #{len(images)}] "\n') == 1
phone_home.AGENT = phone_home.AGENT.replace('                    typed += f"[Image #{len(images)}] "\n', ASKS)
# One that wakes slowly, where the file `slow` is there: it shows nothing, and says nothing of itself, for so long.
TAGS = 'tag("session", cid)\ntag("state", "done")\nprompt()\n'
assert phone_home.AGENT.count(TAGS) == 1
phone_home.AGENT = phone_home.AGENT.replace(TAGS, 'if (home / "slow").exists(): time.sleep(8)\n' + TAGS)


def paste(w: Window, name: str, body: bytes) -> None:
    w.page.evaluate("""([name, body]) => { const d = new DataTransfer(); d.items.add(new File([Uint8Array.from(atob(body), (c) => c.charCodeAt(0))], name, { type: "image/png" }));
        document.querySelector(".box textarea").dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, cancelable: true, bubbles: true })) }""", [name, base64.b64encode(body).decode()])


def small(w: Window, name: str) -> None:
    """It stands above the box as a picture, with its ×."""
    chip = w.page.get_by_role("list", name="Added to the message").get_by_role("listitem").filter(has=w.button(f"Remove {name}"))
    expect(chip).to_have_count(1)
    expect(chip.locator("canvas")).to_be_visible()
    w.page.screenshot(path=pictures() / f"above-the-box-{name}.png")


def sent(message: dict[str, object]) -> list[bytes]:
    paths = message["images"]
    assert isinstance(paths, list)
    return [Path(p).read_bytes() for p in paths]


def send(w: Window, words: str) -> None:
    w.box.fill(words)
    w.wait(.7)
    w.box.press("Enter")


def settled(w: Window, m: Mallee, pane: str, words: str, *bodies: bytes) -> None:
    """Once, as these pictures and these words; nothing left to send again, also after a reload."""
    message = once(w, m, pane, words)
    assert sent(message) == list(bodies), message
    for when in ("then", "loaded again"):
        if when == "loaded again": w.page.reload()
        expect(w.conversation).to_contain_text(words)
        told_once(w)
        nothing_left(w)
    once(w, m, pane, words)


def pasted_arrives_once(browser: Browser, m: Mallee) -> None:
    with window(browser, m) as w:
        pane = thread(m, w)
        paste(w, "mug.png", PNG)
        small(w, "mug.png")
        send(w, "Water the far bed")
        settled(w, m, pane, "Water the far bed", PNG)


def a_picture_without_words(browser: Browser, m: Mallee) -> None:
    """Sent with an empty box: once, and the turn names the picture with no sign of claude's before the name."""
    with window(browser, m) as w:
        pane = thread(m, w)
        paste(w, "mug.png", PNG)
        small(w, "mug.png")
        w.box.press("Enter")
        w.until("nothing arrived", lambda: len(got(m, pane)) >= 1, 30)
        for when in ("then", "loaded again"):
            if when == "loaded again": w.page.reload()
            told_once(w)
            nothing_left(w)
            expect(w.page.get_by_role("list", name="Sent with it")).to_contain_text("mug.png")
            expect(w.conversation).not_to_contain_text("[Image")
            w.page.screenshot(path=pictures() / f"without-words-{when.replace(' ', '-')}.png")
        assert len(got(m, pane)) == 1 and sent(got(m, pane)[0]) == [PNG], got(m, pane)


def two_pictures(browser: Browser, m: Mallee) -> None:
    with window(browser, m) as w:
        pane = thread(m, w)
        paste(w, "mug.png", PNG)
        small(w, "mug.png")
        paste(w, "cup.png", OTHER)
        small(w, "cup.png")
        send(w, "Water the far bed")
        settled(w, m, pane, "Water the far bed", PNG, OTHER)


def the_cross_takes_it_out(browser: Browser, m: Mallee) -> None:
    with window(browser, m) as w:
        pane = thread(m, w)
        paste(w, "mug.png", PNG)
        small(w, "mug.png")
        paste(w, "cup.png", OTHER)
        small(w, "cup.png")
        w.button("Remove mug.png").click()
        expect(w.button("Remove mug.png")).to_have_count(0)
        w.wait(1)
        send(w, "Water the far bed")
        settled(w, m, pane, "Water the far bed", OTHER)


def loaded_again_before_send(browser: Browser, m: Mallee) -> None:
    with window(browser, m) as w:
        pane = thread(m, w)
        paste(w, "mug.png", PNG)
        small(w, "mug.png")
        w.box.fill("Water the far bed")
        w.wait(1.5)
        w.page.reload()
        small(w, "mug.png")   # (the small picture too, not only its name)
        expect(w.box).to_have_value("Water the far bed")
        w.wait(.7)
        w.box.press("Enter")
        settled(w, m, pane, "Water the far bed", PNG)


def line_lost_as_it_goes_up(browser: Browser, m: Mallee) -> None:
    """The picture's way up breaks before it gets there, then after: the words stay, nothing is sent by itself, and what
    stands above the box is what goes."""
    with window(browser, m, breaks=True) as w:
        pane = thread(m, w)
        w.box.fill("Water the far bed")
        for arrives in (False, True):
            def lost(route: Route) -> None:
                if arrives: route.fetch()
                route.abort()
            w.page.route("**/api/file", lost)
            paste(w, "mug.png", PNG)
            w.wait(3)
            w.page.unroute("**/api/file", lost)
            w.breaks()
            w.wait(3)
            expect(w.page.get_by_text("Adding…")).to_have_count(0)
            expect(w.box).to_have_value("Water the far bed")
            expect(w.page.get_by_role("main").get_by_role("alert")).to_contain_text("nobody knows whether the file was added")
            said = w.page.get_by_role("main").get_by_role("alert").all_inner_texts()
            print(f"      line lost, {'after' if arrives else 'before'} it got there: the page says {said}, above the box {w.button('Remove mug.png').count()}", flush=True)
            assert got(m, pane) == [], got(m, pane)
        w.page.reload()
        expect(w.box).to_have_value("Water the far bed")
        w.wait(2)
        there = w.button("Remove mug.png").count()
        print(f"      line lost, loaded again: above the box {there}", flush=True)
        if not there:
            paste(w, "mug.png", PNG)
            small(w, "mug.png")
            there = 1
        w.wait(.7)
        w.box.press("Enter")
        settled(w, m, pane, "Water the far bed", *[PNG] * there)


def the_agent_is_busy(browser: Browser, m: Mallee) -> None:
    """Enter while it works: it goes once, or it stays in the box with its picture; never both, never neither."""
    with window(browser, m) as w:
        pane = thread(m, w)
        (m.home / "busy").touch()
        expect(w.button("Stop claude")).to_be_enabled()
        paste(w, "mug.png", PNG)
        small(w, "mug.png")
        send(w, "Water the far bed")
        w.wait(10)
        arrived = got(m, pane)
        print(f"      busy, Enter: arrived {len(arrived)}, in the box {w.box.input_value()!r}, above it {w.button('Remove mug.png').count()}", flush=True)
        assert len(arrived) <= 1, arrived
        if arrived:
            assert sent(arrived[0]) == [PNG], arrived
            told_once(w)
            nothing_left(w)
        else:
            # not sent: the words and the picture both stay, in the box or in the bubble that offers it again
            if w.box.input_value() == "Water the far bed": expect(w.button("Remove mug.png")).to_have_count(1)
            else: expect(w.page.get_by_role("main")).to_contain_text(re.compile(r"mug\.png[\s\S]*Water the far bed"))


def the_picture_waits_with_its_words(browser: Browser, m: Mallee) -> None:
    """Send when done while it works: nothing goes, the picture and the words wait together, also over a reload, and go once."""
    with window(browser, m) as w:
        pane = thread(m, w)
        (m.home / "busy").touch()
        expect(w.button("Stop claude")).to_be_enabled()
        paste(w, "mug.png", PNG)
        small(w, "mug.png")
        w.box.fill("Water the far bed")
        w.wait(.7)
        w.button("Send when done").click()
        queue = w.page.get_by_role("list", name="Waiting to be sent")
        for when in ("then", "loaded again"):
            if when == "loaded again": w.page.reload()
            expect(queue).to_contain_text("Water the far bed")
            expect(queue).to_contain_text("mug.png")
            w.wait(3)
            assert got(m, pane) == [], f"{when}: it went while the agent was at work: {got(m, pane)}"
        (m.home / "busy").unlink()
        settled(w, m, pane, "Water the far bed", PNG)


def no_enter_at_a_question(browser: Browser, m: Mallee) -> None:
    """The agent asks as the picture lands in its box: no Enter, nothing typed at the question, and the page says so."""
    with window(browser, m) as w:
        pane = thread(m, w)
        (m.home / "trap").touch()
        paste(w, "mug.png", PNG)
        small(w, "mug.png")
        send(w, "Water the far bed")
        w.wait(12)
        keys = m.log(pane, "keys")
        said = w.page.get_by_role("main").inner_text()
        print(f"      a question: typed at it {keys!r}; words on the page {said.count('Water the far bed')}, in the box {w.box.input_value()!r}, above it {w.button('Remove mug.png').count()}", flush=True)
        print(f"      the page: {said[-900:]!r}", flush=True)
        w.page.screenshot(path=pictures() / "paste-at-a-question.png")
        assert b"\r" not in keys and b"\n" not in keys and b"1" not in keys and b"y" not in keys, f"an answer was typed at the question: {keys!r}"
        assert got(m, pane) == [], got(m, pane)
        assert "Water the far bed" in said or w.box.input_value() == "Water the far bed", "the words are gone"


def pasted_while_it_wakes(browser: Browser, m: Mallee) -> None:
    """A thread that sleeps is woken by words, and a picture is pasted before it takes files: it waits, shown as waiting,
    and not at another thread; then it stands with what is added, and goes once, with the words, to the woken thread only."""
    other = m.agent("Fix the till")
    phone_home.mux(m.home, "send-keys", "-t", other, "box", "Enter")
    saved(m, 0)
    (m.home / "boxed").touch()
    (m.home / "slow").touch()
    woken = m.home / "00000000-0000-4000-8000-000000000000.got"
    arrived = lambda: [json.loads(line) for line in woken.read_text().splitlines()] if woken.exists() else []
    pictured = lambda: [one for one in arrived() if one["images"]]
    with window(browser, m) as w:
        w.open("Bed number 0")
        w.box.fill("Wake up")
        w.wait(.7)
        w.box.press("Enter")
        w.until("it was not woken", lambda: '"--resume"' in (m.home / "started").read_text(), 20)
        expect(w.box).to_have_value("")
        paste(w, "mug.png", PNG)
        waits = w.page.get_by_role("list", name="Waiting to be added")
        expect(waits).to_contain_text("mug.png")
        w.page.screenshot(path=pictures() / "waits-while-it-wakes.png")
        w.open("Fix the till")
        expect(waits).to_have_count(0)
        expect(w.page.get_by_role("list", name="Added to the message")).to_have_count(0)
        w.open("Bed number 0")
        small(w, "mug.png")
        expect(waits).to_have_count(0)
        assert pictured() == [], arrived()
        send(w, "Water the far bed")
        w.until("the picture never arrived", lambda: len(pictured()) >= 1, 30)
        w.wait(3)
        one, = pictured()
        assert "Water the far bed" in str(one["text"]) and sent(one) == [PNG], arrived()
        assert sum("Water the far bed" in str(a["text"]) for a in arrived()) == 1, arrived()
        assert got(m, other) == [], got(m, other)
        nothing_left(w)


REAL = [pasted_arrives_once, a_picture_without_words, two_pictures, the_cross_takes_it_out, loaded_again_before_send, line_lost_as_it_goes_up, the_agent_is_busy, the_picture_waits_with_its_words, no_enter_at_a_question, pasted_while_it_wakes]

if __name__ == "__main__": main({s.__name__: with_mallee(s) for s in REAL})
