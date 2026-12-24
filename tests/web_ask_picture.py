"""Run python3 tests/web_ask_picture.py target/debug/mallee [--browser=chromium] [part of a scene's name …], with a build that
takes files for claude. A permission is answered while a picture waits in the box, or is still going up: one press sends the
one key, and the picture stays in the box, sent with nothing."""
from typing import Callable

from playwright.sync_api import Browser, FilePayload, Route, expect

import phone_home
from web_files import PNG
from web_harness import Mallee, Scene, Window, main, mallee, window

NO = "No"
ADD = "Add a picture or a file, at most 20 MB"
MUG: list[FilePayload] = [{"name": "mug.png", "mimeType": "image/png", "buffer": PNG}]


def resting(m: Mallee, w: Window) -> str:
    """A claude at rest, open in the page. Its pane."""
    pane = m.agent("Count the pears")
    w.open("Count the pears")
    return pane


def asks(m: Mallee, w: Window, pane: str) -> None:
    phone_home.mux(m.home, "send-keys", "-t", pane, "ask once", "Enter")
    expect(w.card).to_contain_text("rm -rf build")


def add(w: Window) -> None:
    w.page.locator(f'input[type=file][aria-label="{ADD}"]').first.set_input_files(MUG)


def chip(w: Window) -> None:
    expect(w.page.get_by_role("list", name="Added to the message")).to_contain_text("mug.png")


def answered_once(w: Window, m: Mallee, pane: str) -> None:
    w.until("no key came", lambda: m.log(pane, "keys"))
    expect(w.card).to_have_count(0)
    w.wait(3)
    assert m.log(pane, "keys") == b"4", m.log(pane, "keys")
    chip(w)
    expect(w.page.get_by_role("list", name="Sent with it")).to_have_count(0)


def a_permission_with_a_picture_waiting(browser: Browser, m: Mallee) -> None:
    with window(browser, m) as w:
        pane = resting(m, w)
        add(w)
        chip(w)
        w.box.fill("Water the far bed")
        asks(m, w, pane)
        w.box.press("Enter")   # (words and picture are kept while the question stands)
        w.wait(2)
        assert not m.log(pane, "keys"), m.log(pane, "keys")
        w.answer(NO)
        answered_once(w, m, pane)
        expect(w.box).to_have_value("Water the far bed")


def a_permission_while_a_picture_goes_up(browser: Browser, m: Mallee) -> None:
    with window(browser, m) as w:
        pane = resting(m, w)
        held: list[Route] = []
        w.page.route("**/api/file", held.append)
        add(w)
        w.until("the picture never set out", lambda: held)
        asks(m, w, pane)
        w.answer(NO)
        w.until("no key came", lambda: m.log(pane, "keys"))
        held[0].continue_()
        answered_once(w, m, pane)


def with_mallee(play: Callable[[Browser, Mallee], None]) -> Scene:
    def scene(browser: Browser) -> None:
        with mallee() as m: play(browser, m)
    return scene


if __name__ == "__main__": main({s.__name__: with_mallee(s) for s in [a_permission_with_a_picture_waiting, a_permission_while_a_picture_goes_up]})
