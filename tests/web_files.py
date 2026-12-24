"""Run python3 tests/web_files.py target/debug/mallee [--browser=chromium] [part of a scene's name …], with a TEST build
of mallee: web.rs ADDS = true, TAKES_FILES = &["claude"], web/src/New.tsx FIRST = true, web.rs takes_them letting a "start" through to the agent it names (`"start" => vec![named(p).unwrap_or_default()],`, and only "fork" refused), and web/dist built from the same tree. Pictures and files added to
a message in the page reach a stand-in claude once, whole and with their bytes, whatever the line and the window do."""
import base64
import json
from pathlib import Path
import re
import struct
import zlib
import sys
from typing import Callable

from playwright.sync_api import Browser, FilePayload, Route, expect

import phone_home
from web_harness import Mallee, Scene, Window, main, mallee, window



def picture(colour: bytes) -> bytes:
    """A real 40 x 30 PNG of one colour, so that a browser can draw its small picture."""
    part = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", 40, 30, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress((b"\0" + colour * 40) * 30)) + part(b"IEND", b"")


PNG = picture(b"\x2e\x9e\x5b")
CSV = b"bed,watered\n1,yes\n2,no\n"

# A box that takes what is pasted whole, as claude's does: a picture's path pasted by itself becomes [Image #n], and each
# Enter is one message, one line of <cid>.got. It is at work while the file `busy` is there, and shows no turn while `held` is.
BOX = r'''def takes_all():
    tty.setraw(0)
    os.write(1, b"\033[?2004h")
    typed, pasting, chunk, images, was, n, later = "", False, "", [], "", 0, []
    while True:
        n += 1
        now = "busy" if (home / "busy").exists() else "done"
        if now != was:
            tag("state", now)
            was = now
        top = f"Worked {n} steps\n✻ Thinking… ({n}s)" if now == "busy" else "Ready"
        while later and not (home / "held").exists():
            write("user", [dict(type="text", text=later.pop(0))])
            write("assistant", [dict(type="text", text="Noted")])
        os.write(1, ("\033[2J\033[H" + f"{top}\n──────────\n❯ " + typed.replace("\n", "\n  ") + "\n──────────\n? for shortcuts").replace("\n", "\r\n").encode())
        if not select.select([0], [], [], .15)[0]: continue
        data = os.read(0, 65536).decode()
        for part in re.split(r"(\033\[20[01]~|\r|\n)", data):
            if part == "\033[200~": pasting, chunk = True, ""
            elif part == "\033[201~":
                pasting = False
                # (with the file `plain` there, it takes a path as words: a picture it doesn't take)
                if chunk.endswith(".png") and "\n" not in chunk and os.path.isfile(chunk) and not (home / "plain").exists():
                    images.append(chunk)
                    typed += f"[Image #{len(images)}] "
                else: typed += chunk
            elif part in ("\r", "\n"):
                if pasting: chunk += "\n"
                elif typed:
                    with (home / (cid + ".got")).open("a") as log: print(json.dumps(dict(text=typed, images=images)), file=log)
                    later.append(typed)
                    typed, images = "", []
            elif pasting: chunk += part
            else: typed += part
'''
assert phone_home.AGENT.count('    if words.startswith("plan "):') == 1 and phone_home.AGENT.count("tag(\"session\", cid)\n") >= 1
phone_home.AGENT = phone_home.AGENT.replace('def planning():', BOX + 'def planning():', 1).replace('    if words.startswith("plan "):', '    if words == "box": takes_all()\n    if words.startswith("plan "):', 1).replace('todo = []\n', 'if (home / "boxed").exists(): takes_all()   # (one that the page starts takes a paste from its first words)\ntodo = []\n', 1)


def thread(m: Mallee, w: Window, title: str = "Count the pears") -> str:
    """A claude at rest whose box takes all, opened in the page. Its pane."""
    pane = m.agent(title)
    phone_home.mux(m.home, "send-keys", "-t", pane, "box", "Enter")
    w.open(title)
    expect(w.button("Add a picture or a file, at most 20 MB").or_(w.page.get_by_label("Add a picture or a file, at most 20 MB"))).to_be_attached()
    return pane


def got(m: Mallee, pane: str) -> list[dict[str, object]]:
    file = m.home / f"chat-{m.home.name}-{pane[1:]}.got"
    return [json.loads(line) for line in file.read_text().splitlines()] if file.exists() else []


def chosen(m: Mallee, w: Window) -> None:
    """A picture and a list, through the computer's own chooser."""
    both: list[FilePayload] = [{"name": "mug.png", "mimeType": "image/png", "buffer": PNG}, {"name": "beds.csv", "mimeType": "text/csv", "buffer": CSV}]
    w.page.locator("input[type=file]").set_input_files(both)
    chips = w.page.get_by_role("list", name="Added to the message")
    expect(chips).to_contain_text("mug.png")
    expect(chips).to_contain_text("beds.csv")


def once(w: Window, m: Mallee, pane: str, words: str) -> dict[str, object]:
    """One message has arrived, and after 3 s still one."""
    w.until("nothing arrived", lambda: len(got(m, pane)) >= 1, 30)
    w.wait(3)
    all_ = got(m, pane)
    assert len(all_) == 1, f"{len(all_)} messages arrived: {all_}"
    assert words in str(all_[0]["text"]), all_[0]
    return all_[0]


def whole(message: dict[str, object]) -> None:
    """Each file it names is there with the bytes that were chosen."""
    text, images = str(message["text"]), message["images"]
    assert isinstance(images, list)
    for name, ending, body in (("beds.csv", "csv", CSV), ("mug.png", "png", PNG)):
        named = re.search(re.escape(name) + r" \([0-9a-f]{12}\):[ ]*'?([^'\n]*)'?", text)
        assert named, message
        # (a picture pasted by itself has left the words: its path is the sign's)
        path = named[1] or str(images[0])
        assert path.endswith("." + ending) and Path(path).read_bytes() == body, message


def nothing_left(w: Window) -> None:
    expect(w.box).to_have_value("")
    expect(w.page.get_by_role("list", name="Added to the message")).to_have_count(0)
    expect(w.page.get_by_role("list", name="Waiting to be sent")).to_have_count(0)


def told_once(w: Window) -> None:
    """The message stands once: one turn with its files, and no bubble beside it that still sends it or offers it again."""
    expect(w.page.get_by_role("list", name="Sent with it")).to_have_count(1)
    w.wait(5)   # (after 4 s the page says what may not have arrived)
    expect(w.page.get_by_role("list", name="Sent with it")).to_have_count(1)
    expect(w.page.get_by_text("Sending…")).to_have_count(0)
    expect(w.button("Send it again")).to_have_count(0)


def shown(w: Window) -> None:
    """The turn says what was written and names what went with it, and no path."""
    expect(w.conversation).to_contain_text("Water the far bed")
    expect(w.conversation).to_contain_text("mug.png")
    expect(w.conversation).to_contain_text("beds.csv")
    expect(w.conversation).not_to_contain_text("web-files")
    told_once(w)


def chosen_and_sent_once(browser: Browser, m: Mallee) -> None:
    with window(browser, m) as w:
        pane = thread(m, w)
        chosen(m, w)
        w.box.fill("Water the far bed")
        w.wait(.7)
        w.box.press("Enter")
        whole(once(w, m, pane, "Water the far bed"))
        nothing_left(w)
        shown(w)
        w.page.reload()
        shown(w)
        nothing_left(w)
        once(w, m, pane, "Water the far bed")


def dropped_and_pasted_go_without_words(browser: Browser, m: Mallee) -> None:
    with window(browser, m) as w:
        pane = thread(m, w)
        for event, name, kind, body in (("drop", "beds.csv", "text/csv", CSV), ("paste", "mug.png", "image/png", PNG)):
            w.page.evaluate("""([event, name, kind, body]) => { const d = new DataTransfer(); d.items.add(new File([Uint8Array.from(atob(body), (c) => c.charCodeAt(0))], name, { type: kind }));
                if (event === "drop") { window.dispatchEvent(new DragEvent("dragover", { dataTransfer: d, cancelable: true, bubbles: true })); window.dispatchEvent(new DragEvent("drop", { dataTransfer: d, cancelable: true, bubbles: true })) }
                else document.querySelector(".box textarea").dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, cancelable: true, bubbles: true })) }""",
                [event, name, kind, base64.b64encode(body).decode()])
            expect(w.page.get_by_role("list", name="Added to the message")).to_contain_text(name)
        w.wait(.7)
        w.box.press("Enter")
        whole(once(w, m, pane, "beds.csv"))
        told_once(w)
        nothing_left(w)


def added_then_loaded_again(browser: Browser, m: Mallee) -> None:
    """What was added stays in the box through a reload, and goes once."""
    with window(browser, m) as w:
        pane = thread(m, w)
        chosen(m, w)
        w.box.fill("Water the far bed")
        w.wait(1.5)
        w.page.reload()
        chips = w.page.get_by_role("list", name="Added to the message")
        expect(chips).to_contain_text("mug.png")
        expect(chips).to_contain_text("beds.csv")
        expect(w.box).to_have_value("Water the far bed")
        w.wait(.7)
        w.box.press("Enter")
        whole(once(w, m, pane, "Water the far bed"))
        shown(w)
        nothing_left(w)


def answer_lost_and_the_line_cut(browser: Browser, m: Mallee) -> None:
    """The say reaches mallee, its answer is lost and the line breaks: one message, and nothing left to send again."""
    with window(browser, m, breaks=True) as w:
        pane = thread(m, w)
        chosen(m, w)
        w.box.fill("Water the far bed")
        w.wait(.7)
        held: list[Route] = []
        def through(route: Route) -> None:
            if not held and (route.request.post_data_json or {}).get("method") == "say":
                route.fetch()
                held.append(route)
            else: route.fallback()
        w.page.route("**/api/do", through)
        w.box.press("Enter")
        w.until("the message was never sent to mallee", lambda: held, 30)
        def gone() -> None:
            for route in held: route.abort()
        w.breaks(gone)
        whole(once(w, m, pane, "Water the far bed"))
        w.until("the box never emptied", lambda: w.box.input_value() == "", 30)
        nothing_left(w)
        w.page.reload()
        shown(w)
        nothing_left(w)
        once(w, m, pane, "Water the far bed")


def answer_lost_and_loaded_again(browser: Browser, m: Mallee) -> None:
    with window(browser, m) as w:
        pane = thread(m, w)
        chosen(m, w)
        w.box.fill("Water the far bed")
        w.wait(.7)
        held: list[Route] = []
        def through(route: Route) -> None:
            if not held and (route.request.post_data_json or {}).get("method") == "say":
                route.fetch()
                held.append(route)
            else: route.fallback()
        w.page.route("**/api/do", through)
        w.box.press("Enter")
        w.until("the message was never sent to mallee", lambda: held, 30)
        w.page.unroute("**/api/do", through)
        w.page.reload()
        whole(once(w, m, pane, "Water the far bed"))
        shown(w)
        nothing_left(w)
        w.wait(6)   # (after 4 s the page says what may not have arrived)
        nothing_left(w)
        once(w, m, pane, "Water the far bed")


def send_when_done(browser: Browser, m: Mallee) -> None:
    with window(browser, m) as w:
        pane = thread(m, w)
        (m.home / "busy").touch()
        expect(w.button("Stop claude")).to_be_enabled()
        chosen(m, w)
        w.box.fill("Water the far bed")
        w.wait(.7)
        w.button("Send when done").click()
        queue = w.page.get_by_role("list", name="Waiting to be sent")
        expect(queue).to_contain_text("Water the far bed")
        expect(queue).to_contain_text("mug.png")
        w.wait(2)
        assert got(m, pane) == [], f"it went while the agent was at work: {got(m, pane)}"
        w.page.reload()
        expect(queue).to_contain_text("Water the far bed")
        expect(queue).to_contain_text("beds.csv")
        (m.home / "busy").unlink()
        whole(once(w, m, pane, "Water the far bed"))
        nothing_left(w)
        w.page.reload()
        shown(w)
        once(w, m, pane, "Water the far bed")


def another_agent_takes_none(browser: Browser, m: Mallee) -> None:
    """For an agent not in the table there is no button, and a drop is answered in words; the words still go."""
    (m.home / "opencode-boxed").touch()   # (its box takes what is typed, as opencode's does)
    pane = m.agent("Count the apples", program="opencode")
    with window(browser, m) as w:
        w.threads.get_by_role("link").filter(has_text="Count the apples").first.click()
        expect(w.box).to_be_visible()
        w.wait(2)
        expect(w.page.locator("input[type=file]")).to_have_count(0)
        w.page.evaluate("""() => { const d = new DataTransfer(); d.items.add(new File(["a"], "beds.csv", { type: "text/csv" }));
            window.dispatchEvent(new DragEvent("drop", { dataTransfer: d, cancelable: true, bubbles: true })) }""")
        expect(w.page.get_by_role("main")).to_contain_text("opencode wasn't seen to take files in mallee yet.")
        expect(w.page.get_by_role("list", name="Added to the message")).to_have_count(0)
        w.box.fill("And the apples")
        w.wait(.7)
        w.box.press("Enter")
        w.until("the words never went", lambda: "And the apples" in m.words(pane), 30)
        assert not (m.home / "config/mallee/web-files").exists() or not list((m.home / "config/mallee/web-files").iterdir()), "a file was kept"


def the_picture_goes_as_a_picture(browser: Browser, m: Mallee) -> None:
    """Its path is pasted by itself, as from the terminal, so the agent takes it as a picture: added.rs says so."""
    with window(browser, m) as w:
        pane = thread(m, w)
        chosen(m, w)
        w.box.fill("Water the far bed")
        w.wait(.7)
        w.box.press("Enter")
        message = once(w, m, pane, "Water the far bed")
        assert message["images"], f"no picture was pasted by itself: {message['text']!r}"


def a_typed_picture_path(browser: Browser, m: Mallee) -> None:
    """Words that name a picture that is there, with nothing added: the words go as typed, the path among them, and count as arrived."""
    (m.repo / "bed.png").write_bytes(PNG)
    words = f"Look at {m.repo / 'bed.png'} before noon"
    with window(browser, m) as w:
        pane = thread(m, w)
        w.box.fill(words)
        w.wait(.7)
        w.box.press("Enter")
        message = once(w, m, pane, "before noon")
        assert message["images"] == [] and words in str(message["text"]), message
        for when in ("then", "loaded again"):
            if when == "loaded again": w.page.reload()
            expect(w.conversation).to_contain_text("before noon")
            w.wait(8)   # (after 4 s the page says what may not have arrived)
            expect(w.button("Send it again")).to_have_count(0)
            expect(w.page.get_by_text("Sending…")).to_have_count(0)
            expect(w.page.get_by_text("may or may not have arrived")).to_have_count(0)
            expect(w.box).to_have_value("")
        once(w, m, pane, "before noon")


def a_picture_not_taken_sends_nothing(browser: Browser, m: Mallee) -> None:
    """Not one sign for it in the box: Enter isn't pressed, the page says so, and the words can be had back."""
    with window(browser, m) as w:
        pane = thread(m, w)
        (m.home / "plain").touch()
        chosen(m, w)
        w.box.fill("Water the far bed")
        w.wait(.7)
        w.box.press("Enter")
        w.wait(12)
        assert got(m, pane) == [], got(m, pane)
        main = w.page.get_by_role("main")
        print("PAGE, after:", repr(main.inner_text()[-1200:]), "BOX:", repr(w.box.input_value()))
        w.page.reload()
        w.wait(5)
        print("PAGE, loaded again:", repr(main.inner_text()[-1200:]), "BOX:", repr(w.box.input_value()))
        expect(main).to_contain_text("Water the far bed")
        assert got(m, pane) == [], got(m, pane)


def a_new_thread_of_a_file_alone(browser: Browser, m: Mallee) -> None:
    """Started with a file and no words: it arrives once, and the page does not leave a bubble that invites a second send."""
    (m.home / "boxed").touch()
    (m.home / "held").touch()
    arrived = lambda: [json.loads(line) for f in m.home.glob("*.got") for line in f.read_text().splitlines()]
    with window(browser, m, "/new") as w:
        w.page.get_by_role("combobox", name=re.compile("agent", re.I)).select_option("claude")
        only: list[FilePayload] = [{"name": "beds.csv", "mimeType": "text/csv", "buffer": CSV}]
        w.page.locator("input[type=file]").set_input_files(only)
        expect(w.page.get_by_role("list", name="Added to the message")).to_contain_text("beds.csv")
        w.wait(.7)
        w.button("Start").click()
        w.until("nothing arrived", lambda: len(arrived()) >= 1, 40)
        w.page.wait_for_url(re.compile("/t/"))
        # loaded again before its first turn: what was sent still stands with its file
        w.page.reload()
        expect(w.page.get_by_role("list", name="Sent with it")).to_contain_text("beds.csv")
        expect(w.conversation).not_to_contain_text("Noted")
        (m.home / "held").unlink()
        expect(w.conversation).to_contain_text("Noted", timeout=20_000)
        assert "beds.csv" in arrived()[0]["text"], arrived()
        for when in ("then", "loaded again"):
            if when == "loaded again": w.page.reload()
            expect(w.conversation).to_contain_text("beds.csv")
            w.wait(8)
            for name, there in (("Send it again", w.button("Send it again")), ("Try again", w.button("Try again")), ("Sending…", w.page.get_by_text("Sending…")),
                    ("no sign of it", w.page.get_by_text("no sign of it yet")), ("may or may not", w.page.get_by_text("may or may not have arrived"))):
                expect(there, f"{when}: {name}").to_have_count(0)
            expect(w.page.get_by_role("list", name="Sent with it")).to_have_count(1)
            expect(w.box).to_have_value("")
            # the thread is named by the file, never by the line written for it with its path
            expect(w.page.locator("nav"), f"{when}: the title").to_contain_text("beds.csv")
            for inside in ("web-files", "beds.csv ("):
                expect(w.page.locator("body"), f"{when}: {inside}").not_to_contain_text(inside)
        assert len(arrived()) == 1, arrived()


def with_mallee(play: Callable[[Browser, Mallee], None]) -> Scene:
    def scene(browser: Browser) -> None:
        with mallee() as m: play(browser, m)
    return scene


REAL = [chosen_and_sent_once, dropped_and_pasted_go_without_words, added_then_loaded_again, answer_lost_and_the_line_cut, answer_lost_and_loaded_again, send_when_done, another_agent_takes_none, the_picture_goes_as_a_picture, a_typed_picture_path, a_picture_not_taken_sends_nothing, a_new_thread_of_a_file_alone]

if __name__ == "__main__": main({s.__name__: with_mallee(s) for s in REAL})
