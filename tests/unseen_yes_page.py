"""No key and no click in the browser answers a question that nobody has seen (unseen_yes.py is the terminal's). Run with
python3 tests/unseen_yes_page.py /path/to/mallee [--browser=chromium] [part of a scene's name …].

claude asks for a command, and at once for an edit. The first is answered on its card, and twice the same press comes again, by keyboard or
mouse: so long after it, or as soon as the next card is drawn. The next question waits, with nothing chosen, and can be answered."""
from __future__ import annotations

import phone_home
from playwright.sync_api import Browser, expect

from web_harness import Mallee, Scene, main, window
from web_beside import patched
from web_pages import YES, tag, with_mallee

phone_home.AGENT = patched(phone_home.AGENT, ('        if key == b"4":\n', '        if what == "twice":\n            todo.append("ask edit")\n            continue\n        if key == b"4":\n'))


def again(way: str, gap: float | None) -> Scene:
    def scene(browser: Browser, m: Mallee) -> None:
        pane = m.agent("ask twice")
        with window(browser, m) as w:
            w.thread("ask twice").click()
            w.pick(YES)
            w.wait(1)
            send = w.card.get_by_role("button", name="Send answer")
            at = send.bounding_box()
            assert at, "Send isn't drawn"
            x, y = at["x"] + at["width"] / 2, at["y"] + at["height"] / 2
            send.focus()

            def press() -> None:
                if way == "enter": w.page.keyboard.press("Enter")
                else: w.page.mouse.click(x, y)
            press()
            if gap is None:
                w.until("the next question", lambda: tag(m, pane, "permission") == "ask edit0")
                expect(w.card.get_by_role("radio", checked=True)).to_have_count(0)
                expect(w.choice(YES)).to_be_enabled()
                w.wait(.1)
            else: w.wait(gap)
            for _ in range(2):
                press()
                w.wait(.15)
            w.wait(2.5)
            assert tag(m, pane, "permission") == "ask edit0", "the next question never came: nothing is proven"
            assert m.log(pane, "keys") == b"1", f"the next question was answered unseen: {m.log(pane, 'keys')!r}"
            expect(w.card.get_by_role("radio", checked=True)).to_have_count(0)
            w.answer(YES)
            w.until("the next one can't be answered", lambda: m.log(pane, "keys") == b"11")
    return with_mallee(scene)


if __name__ == "__main__":
    main({f"{way}_{'just' if gap is None else gap}": again(way, gap) for way in ("enter", "click") for gap in (.2, .8, 2., None)})
