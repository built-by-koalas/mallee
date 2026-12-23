"""The same words from the browser and from the terminal: refused in the browser and said in the terminal, "Try again" doesn't tell them
twice, and "Send it again" always types them. And a Stop pressed in one while the other types a message in: what waits stays there.
Run: python3 tests/again_terminal.py <mallee> --browser=chromium [^scene$]"""
import random
import time
from typing import Callable, Literal

from playwright.sync_api import Browser, expect

from phone_home import mux
from tui_terminal import Terminal, ends_cleanly
import web_beside
from web_harness import Mallee, Window, between, main, window
import web_long
from web_long import begins_in_terminal, got, once, right_of
from web_pages import with_mallee

WORDS = "And the fence"
WORKS = "is working, and Mallee can't tell until it is done which conversation it shows. Nothing was sent. Send it again then, or from the terminal."


def changed(text: str, *pairs: tuple[str, str]) -> str:
    for old, new in pairs:
        assert text.count(old) == 1, f"web_long's stand-in has {text.count(old)} of {old!r}"
        text = text.replace(old, new)
    return text


# The stand-in, that besides: writes in "took" what its turns have, and not only what was typed; Esc or Ctrl-C ends its turn, and what it
# still held back is gone; and with "slowly" there it draws what is typed a second late, so that a Stop falls while mallee types.
HOLDS = changed(web_long.PLAIN,
    ('now, n, until = queue.pop(0), 0, 0.0\n', 'now, n, until = queue.pop(0), 0, 0.0\n        write(home / "took", now + "\\n")\n'),
    ('        elif part.startswith("\\033"): pass\n', '''        elif part in ("\\033", "\\x03") and now:
            if agent == "claude": says("user", "[Request interrupted by user]")
            if agent == "pi": write(log, json.dumps(dict(type="message", timestamp=stamp(), message=dict(role="assistant", content=[], stopReason="aborted", errorMessage="Request was aborted."))) + "\\n")
            shown, now, queue = [*shown, "  Interrupted"], "", []
            tell(state="done")
        elif part.startswith("\\033"): pass
'''),
    ('    typed += os.read(0, 65536).decode(errors="ignore")\n', '    if (home / "slowly").exists(): time.sleep(1)\n    typed += os.read(0, 65536).decode(errors="ignore")\n    write(home / "typed in", repr(typed) + "\\n")\n'))


def holding(m: Mallee, agent: str) -> None:
    program = m.home / "bin" / agent
    if program.is_symlink(): program.unlink()
    program.write_text(HOLDS)
    program.chmod(0o755)


def took(m: Mallee) -> list[str]: return (m.home / "took").read_text().splitlines() if (m.home / "took").exists() else []


def shows(w: Window) -> str: return " ".join(w.page.get_by_role("main").inner_text().split()).replace("\u2019", "'")


def from_terminal(t: Terminal, words: str) -> None:
    t.keys("-l", words)
    web_beside.until(lambda: words in right_of(t), lambda: right_of(t))
    t.keys("Enter")


def told(m: Mallee, agent: str) -> list[str]:
    [said] = got(m, agent).values()
    return said


def finishes(w: Window, m: Mallee, words: list[str]) -> None:
    """The agent's turns have exactly these, and the page no longer says that any wasn't sent."""
    (m.home / "go").touch()
    w.until("a turn never had them", lambda: took(m).count(WORDS) == 1)
    w.until("it still says that they weren't sent", lambda: not any(said in shows(w) for said in ("Not sent.", "Try again", "Send it again")))
    w.wait(3)
    assert took(m) == words, took(m)


def again(browser: Browser, m: Mallee, agent: str, how: Literal["same", "stopped", "cut", "others"]) -> None:
    """The agent works. Words are refused in the browser (pi without hooks by itself, claude's as its process is another), or the line
    is cut as they are sent. Then from the terminal: the same words, or others. Then "Try again".
    (pi's show its sentence and that nothing is told twice; they are green also without what "Try again" learned, claude's are not.)"""
    m.agent("Count the pears")
    holding(m, agent)
    t = begins_in_terminal(m, agent, "Paint the gate", stay=True)
    [pane] = got(m, agent)
    time.sleep(2)
    with between(m) as b, window(browser, b) as w:
        w.open("Paint the gate")
        w.wait(1)
        if how == "cut": b.breaks = "cut"
        elif agent != "pi": b.refuses = True
        w.box.fill(WORDS)
        w.box.press("Enter")
        other = "Mow the lawn" if how == "others" else WORDS
        if how == "cut":   # (the page says them by itself once the line is back: the terminal has said them by then)
            w.until("the message was never on its way", lambda: b.broken)
            from_terminal(t, other)
            w.until("the terminal's words never went", lambda: told(m, agent) == ["Paint the gate", other])
            b.mend()
            w.wait(6)
            print("      the line is back:", shows(w)[-260:], flush=True)
            if w.button("Try again").count(): w.button("Try again").click()
            w.wait(3)
            if agent == "claude":
                # KNOWN in 0.4.6, as in 0.4.5: the page repeats a send that never reached mallee by itself, and that one doesn't say how
                # old its words are, so claude is told twice. Once it does, this is red: then demand them once, as of pi below.
                assert told(m, agent) == ["Paint the gate", WORDS, WORDS], f"no longer told twice after a cut line? {told(m, agent)}"
                return
            assert told(m, agent) == ["Paint the gate", WORDS], f"told twice, once from the terminal and once by the page: {told(m, agent)}"
            return finishes(w, m, ["Paint the gate", WORDS])
        try: w.until("never refused", lambda: "Not sent." in shows(w))
        except AssertionError as e: raise AssertionError(f"{e}: {shows(w)[-420:]}; told {told(m, agent)}") from None
        print("      refused:", shows(w)[-260:], flush=True)
        if agent == "pi": assert WORKS in shows(w), shows(w)[-420:]
        b.refuses = False
        assert told(m, agent) == ["Paint the gate"], told(m, agent)
        from_terminal(t, other)
        w.until("the terminal's words never went", lambda: told(m, agent) == ["Paint the gate", other])
        w.wait(1.5)
        if how == "others":   # (once it is done, for a pi at work refuses again)
            (m.home / "go").touch()
            w.until("its turns never ended", lambda: took(m) == ["Paint the gate", other] and "Done with it." in shows(w))
            w.wait(3)
        w.button("Try again").click()
        if how == "others":
            w.until("the browser's words never reached it", lambda: took(m)[-1] == WORDS)
        else:
            w.wait(3)
            assert told(m, agent) == ["Paint the gate", WORDS], f"told twice, once from the terminal and once by Try again: {told(m, agent)}"
        if how == "stopped":   # (before a turn had them)
            mux(m.home, "send-keys", "-t", pane, "Escape")
            # (of a pi without hooks the page doesn't know that its turn is over: it offers the words back for the box, to be sent anew)
            press = w.button("Put it back in the box" if agent == "pi" else "Send it again")
            expect(press).to_be_visible(timeout=20_000)
            print("      stopped:", shows(w)[-260:], flush=True)
            assert took(m) == ["Paint the gate"], took(m)
            (m.home / "go").touch()
            press.click()
            if agent == "pi":
                w.until("the words never came back into the box", lambda: w.box.input_value() == WORDS)
                w.box.press("Enter")
                # KNOWN in 0.4.6, as in 0.4.5: stopped before its first word (a real one's file has an empty "aborted" entry then), a pi
                # without hooks doesn't show whose conversation it has. The words are refused and kept, by a sentence that isn't true,
                # for pi is there. thread-look's f97b68a4 says it truly: with it this is red, and is to demand its sentence.
                w.until("no longer refused after a stop?", lambda: "Not sent. The saved agent is no longer available in that pane." in shows(w))
                w.wait(3)
                assert shows(w).count(WORDS) == 1 and took(m) == ["Paint the gate"], f"{took(m)}; {shows(w)[-300:]}"
                return
            w.until("sent again, they never arrived", lambda: took(m) == ["Paint the gate", WORDS])
        finishes(w, m, ["Paint the gate", *([other] if how == "others" else []), WORDS])


def stop_while_typed(browser: Browser, m: Mallee, stops: Literal["browser", "terminal"]) -> None:
    """The agent works, one message waits for its end. A message is typed in from one side, and Stop is pressed on the other in that
    moment: the one that waits stays held, also where the Stop couldn't end the turn."""
    m.agent("Count the pears")
    holding(m, "claude")
    t = begins_in_terminal(m, "claude", "Paint the gate", stay=True)
    time.sleep(2)
    with window(browser, m) as w:
        w.open("Paint the gate")
        w.wait(1)
        w.box.fill("Water the beds")
        w.button("Send when done").click()
        waiting = w.page.get_by_role("list", name="Waiting to be sent")
        expect(waiting).to_contain_text("Water the beds")
        if stops == "browser":
            t.keys("-l", WORDS)
            web_beside.until(lambda: WORDS in right_of(t), lambda: right_of(t))
        else: w.box.fill(WORDS)
        stop = w.button("Stop claude")
        expect(stop).to_be_enabled()
        w.wait(1)
        (m.home / "slowly").touch()
        after = random.uniform(.1, .8)
        if stops == "browser":
            t.keys("Enter")
            time.sleep(after)
            stop.click()
        else:
            w.box.press("Enter")
            w.wait(after)
            t.keys("Escape")
        w.wait(.5)
        print("      the terminal then:", " ".join(t.tmux("capture-pane", "-pt", t.target).splitlines()[-1].split()), flush=True)
        w.wait(9)
        (m.home / "slowly").unlink()
        ended = "Interrupted" in str(mux(m.home, "capture-pane", "-pt", [*got(m, "claude")][0]))
        # (from the browser a Stop is refused while the terminal types, and says so: then the turn ends by itself)
        if stops == "browser" and not ended:
            assert "Couldn't stop claude" in shows(w), shows(w)[-300:]
            (m.home / "go").touch()
            w.until("its turns never ended", lambda: took(m)[-1:] == [WORDS] and "Done with it." in shows(w))
        w.wait(6)
        print(f"      Stop {after:.2f} s after Enter: told {told(m, 'claude')}, took {took(m)}; {shows(w)[-200:]!r}", flush=True)
        assert ended or stops == "browser", f"NOT STOPPED: the Stop never reached it\n{right_of(t)}\n{mux(m.home, 'capture-pane', '-pt', [*got(m, 'claude')][0])}\n{(m.home / 'typed in').read_text()[-600:]}"
        assert "Water the beds" not in told(m, "claude"), "STRUCK: what waited went after a Stop"
        expect(waiting).to_contain_text("Water the beds")
        box = w.box.input_value() if stops == "terminal" else next((row for row in reversed(right_of(t).splitlines()) if "❯" in row), "")
        places = {"told": told(m, "claude").count(WORDS), "back in its box": box.count(WORDS), "not sent, says the page": shows(w).count("Not sent.") if stops == "terminal" else 0}
        print("      the words typed as it came:", places, flush=True)
        assert sum(places.values()) == 1, f"the words typed as the Stop came are not in one place: {places}; {shows(w)[-300:]}"


def scene(agent: str, how: Literal["same", "stopped", "cut", "others"]) -> Callable[[Browser], None]: return with_mallee(lambda browser, m: again(browser, m, agent, how))
def stopped(where: Literal["browser", "terminal"]) -> Callable[[Browser], None]: return with_mallee(lambda browser, m: stop_while_typed(browser, m, where))


if __name__ == "__main__":
    ends_cleanly()
    main(once({f"again_{how}_{agent}": scene(agent, how) for agent in ("claude", "pi") for how in ("same", "stopped", "cut", "others")}
              | {f"stop_in_{where}_while_typed": stopped(where) for where in ("browser", "terminal")}))
