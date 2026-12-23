"""mallee's window in the terminal stood still (suspended, hung), and a question on it was answered with what was pressed meanwhile:
that never answers another question in the same words. And the price: a window that did not stand still takes an answer at the first
press, and over a line where each round takes a second an answer still goes.
Scripted agents without hooks (web_long's stand-in): python3 tests/stood_still_terminal.py <mallee> --browser=chromium [scene …]"""
from contextlib import contextmanager
import json
import os
import random
import subprocess
import re
import threading
import time
from typing import Callable, Iterator

from playwright.sync_api import Browser

from phone_home import mux
from tui_terminal import Terminal, ends_cleanly
import web_beside
from web_harness import Mallee, main
from web_long import ASKS, FIRST, begins_in_terminal, frozen, keys, nothing_after, of_agent, once, plain, right_of
from web_pages import with_mallee

STOOD = "This window stood still for a while. Look, then choose again."
QUESTION = re.compile("Do you want to proceed|Which fruit")


def foot(t: Terminal) -> str: return " ".join(t.tmux("capture-pane", "-pt", t.target).splitlines()[-1].split("│")[-1].split())


def asks_now(m: Mallee, pane: str) -> bool: return bool(QUESTION.search(str(mux(m.home, "capture-pane", "-pt", pane))))


def in_pane(m: Mallee, pane: str, words: str) -> None:
    mux(m.home, "send-keys", "-t", pane, "-l", words)
    time.sleep(.1)
    mux(m.home, "send-keys", "-t", pane, "Enter")


def same_again(browser: Browser, m: Mallee, agent: str, still: float) -> None:
    """In one conversation: it asks, Esc in its own terminal, the same words again, it asks the same. The window stood still meanwhile,
    `still` seconds in all, with a choice made in the first question and Enter pressed on it."""
    plain(m, agent)
    t = begins_in_terminal(m, agent, ASKS, stay=True)
    t.expect("asks you")
    time.sleep(5)
    t.keys("Down")   # (chosen before: Enter alone would send nothing anyway)
    time.sleep(1)
    [[pane, _]] = of_agent(m, agent)
    with frozen(t):
        began = time.monotonic()
        t.keys("Enter")
        time.sleep(.1)
        assert not keys(m), f"it doesn't stand still: {keys(m)}"
        mux(m.home, "send-keys", "-t", pane, "Escape")
        web_beside.until(lambda: not asks_now(m, pane), lambda: "the first question never went")
        in_pane(m, pane, ASKS)
        web_beside.until(lambda: asks_now(m, pane), lambda: "the second question never came")
        assert [key for _, key in keys(m)] == ["\033"], keys(m)
        ready = time.monotonic() - began
        assert ready < still, f"too slow, this shows nothing: the second question took {ready:.1f} s"
        time.sleep(still - ready)
        stood = time.monotonic() - began
    said: list[str] = []
    for _ in range(20):
        if (now := foot(t)) not in said: said.append(now)
        time.sleep(.2)
    print(f"      stood still {stood:.1f} s, the second question there after {ready:.1f} s; keys {[key for _, key in keys(m)]}; {'refused, and says so' if STOOD in said else said[:3]}", flush=True)
    assert len(keys(m)) == 1, f"the answer to the first question went into the second: {keys(m)}"
    # (tmux 3.8 tells mallee that another question came, and it says that instead; 3.4 doesn't, and only the standstill is known)
    newer = "3.8" in subprocess.run(["tmux", "-V"], text=True, stdout=subprocess.PIPE, check=True).stdout
    assert STOOD in said or newer and "The question changed. Choose again." in said, f"not said why nothing was sent: {said}"
    t.expect("asks you")
    t.keys("1")
    time.sleep(1)
    if len(keys(m)) == 1: t.keys("Enter")   # (the number chooses; for some it answers as well)
    time.sleep(3)
    assert [key for _, key in keys(m)[1:]] in FIRST, f"the second question wasn't answered: {keys(m)}"
    nothing_after(m)


def much_to_draw(m: Mallee, pane: str) -> None:
    """Its thread gets 400 more turns, and 200 more threads stand in the list."""
    log = next(f for f in (m.home / ".claude/projects").rglob("*.jsonl") if f.stem == f"claude-{pane[1:]}")
    [first, *_] = map(json.loads, log.read_text().splitlines())
    def rows(cid: str, n: int) -> str:
        said = "".join(json.dumps(first | {"type": role, "uuid": f"{cid}-more-{i}-{role}", "sessionId": cid, "message": {"role": role, "content": text}}) + "\n"
                       for i in range(n) for role, text in (("user", f"Count shelf {i}"), ("assistant", f"Shelf {i} of the shop has **{i}** pears.\n\n" + "- a row of pears\n" * 12)))
        return said
    with log.open("a") as out: out.write(rows(first["sessionId"], 400))
    for i in range(200): (log.parent / f"shelf-{i}.jsonl").write_text(rows(f"shelf-{i}", 3))


def asked_and_pressed(m: Mallee, t: Terminal, pane: str, presses: int) -> list[str]:
    """One question, answered in mallee's terminal by its number, each 3 s until it goes; what the window said to each that didn't."""
    before = len(keys(m))
    web_beside.until(lambda: "asks you" not in right_of(t), lambda: "the question before still stands:\n" + t.tmux("capture-pane", "-pt", t.target))
    in_pane(m, pane, ASKS)
    web_beside.until(lambda: "asks you" in right_of(t), lambda: t.tmux("capture-pane", "-pt", t.target))
    time.sleep(random.uniform(1.5, 3))   # (as a person looks)
    refused: list[str] = []
    for _ in range(presses):
        t.keys("1")   # (Enter alone rightly sends nothing)
        end = time.monotonic() + 3
        said = ""
        while len(keys(m)) == before and time.monotonic() < end:
            said = foot(t)
            time.sleep(.1)
        if len(keys(m)) > before: break
        refused.append(said)
    else: raise AssertionError(f"never answered in {presses} presses: {refused}")
    time.sleep(2.5)   # (its turn ends)
    assert len(keys(m)) == before + 1, f"more than one key for one question: {keys(m)[before:]}"
    return refused


def honest(browser: Browser, m: Mallee) -> None:
    """Ten questions in a window that never stood still, a long thread and a long list on it: how many first presses are refused?"""
    plain(m, "claude")
    t = begins_in_terminal(m, "claude", "Count the pears, quick", stay=True)
    [[pane, _]] = of_agent(m, "claude")
    time.sleep(2)
    much_to_draw(m, pane)
    time.sleep(8)
    refused = []
    for n in range(10):
        load = os.getloadavg()[0]
        said = asked_and_pressed(m, t, pane, 3)
        if said: refused.append(said)
        print(f"      question {n + 1}, load {load:.0f}: {'at the first press' if not said else f'REFUSED {len(said)} times: {said}'}", flush=True)
    assert not refused, f"{len(refused)} of 10 honest presses refused: {refused}"


@contextmanager
def slow_line(t: Terminal, holds: float) -> Iterator[None]:
    """Each round of the window's takes over a second: it stands `holds` seconds, goes on for a moment, and stands again."""
    done, stood = threading.Event(), 0
    fell: list[Exception] = []
    def pulses() -> None:
        nonlocal stood
        try:
            while not done.is_set():
                with frozen(t): time.sleep(holds)
                stood += 1
                done.wait(.15)
        except Exception as e: fell.append(e)
    beat = threading.Thread(target=pulses)
    beat.start()
    try: yield
    finally:
        done.set()
        beat.join()
    if fell: raise fell[0]
    assert stood >= 10, f"the line was slow {stood} times only"


def over_a_slow_line(browser: Browser, m: Mallee) -> None:
    """Four questions over such a line: each is answered, by the third press at most."""
    plain(m, "claude")
    t = begins_in_terminal(m, "claude", "Count the pears, quick", stay=True)
    [[pane, _]] = of_agent(m, "claude")
    time.sleep(5)
    with slow_line(t, 1.2):
        time.sleep(5)
        for n in range(4):
            said = asked_and_pressed(m, t, pane, 3)
            print(f"      question {n + 1}: answered by press {len(said) + 1}{f', before it: {said}' if said else ''}", flush=True)


def stands(agent: str, still: float) -> Callable[[Browser], None]: return with_mallee(lambda browser, m: same_again(browser, m, agent, still))


if __name__ == "__main__":
    ends_cleanly()
    main(once({f"same_again_{agent}_{name}": stands(agent, still) for agent in ("claude", "grok", "codex") for name, still in (("1_5", 1.5), ("3", 3), ("5", 5))}
              | {"honest": with_mallee(honest), "over_a_slow_line": with_mallee(over_a_slow_line)}))
