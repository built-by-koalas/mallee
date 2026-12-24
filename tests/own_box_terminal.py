"""Words of the person's half written in the agent's OWN box: what mallee is given to say, in its window or in the browser, at rest or at
work, is never put behind them. (koala, 23 December: where the box can't be read for sure nothing is typed, for every agent.) And with
nothing in the box all of it goes, once. Scripted agents: python3 tests/own_box_terminal.py <mallee> --browser=chromium [--side=10] [scene …]. With
--side the scenes are shared out to that many at once, each scene with its own mallee and home, and all of them are counted."""
import json
import re
import subprocess
import time
from contextlib import nullcontext
from typing import Callable

from playwright.sync_api import Browser

from phone_home import Phone, mux
from tui_terminal import BIN, Terminal, ends_cleanly, in_both_layouts
import web_beside
from web_harness import PHONE, WIDE, Mallee, Window, main, window
from web_long import begins_in_terminal, once
from web_pages import with_mallee
from switch_terminal import RESTARTED, SWITCHED, TYPED, all_told, changed, feet, foot, got, launched, screen, sends, switching, told_just, whole, writes

# Forms of the box, each a file in the home. pi from 0.85.0 on has its spinner in the upper edge (custom-editor.ts, renderTopBorder): two
# dashes, the spinner, "Working", and dashes up to the width of the lower one. codex (0.180.0, chat_composer.rs) fills its box with a colour
# and draws no edges where it knows the terminal's own ("filled"): a bold sign, and with nothing in it a dim hint. At effort "ultra" the sign
# is another, with edges and without. A long draft can be scrolled up to an empty row of it, with a dim arrow at that row's edge ("scrolled").
# "strange": edges that mallee has never seen, as after an update. A sent message has codex's "›" at every effort, and an empty row over and
# under it. agy lists what it runs in the background under its box, with one more edge under that ("task"; issue #202).
FORMS = {**{agent: (agent, ()) for agent in RESTARTED + TYPED}, "pi_edge": ("pi", ("edge",)), "pi_edge_80": ("pi", ("edge", "narrow")), "pi_hooked": ("pi", ("hooked",)), "pi_edge_hooked": ("pi", ("edge", "hooked")),
         "codex_filled": ("codex", ("filled",)), "codex_filled_hooked": ("codex", ("filled", "hooked")),
         "codex_ultra": ("codex", ("ultra", "hooked")), "codex_ultra_filled": ("codex", ("ultra", "filled", "hooked")),
         "codex_scrolled": ("codex", ("scrolled", "filled", "hooked")), "codex_ultra_scrolled": ("codex", ("scrolled", "ultra", "filled", "hooked")),
         "agy_past": ("agy", ("past",)), "agy_task": ("agy", ("task",)), "agy_kept": ("agy", ("kept",)),
         **{f"strange_{agent}": (agent, ("strange",)) for agent in RESTARTED + TYPED}, "strange_codex_hooked": ("codex", ("hooked", "strange")),
         "strange_pi_hooked": ("pi", ("hooked", "strange"))}
BOXES = changed(SWITCHED,
    # codex's box has at most two thirds of the pane with what stands round it: of a taller draft it shows the last rows, a dim arrow on the
    # first of them. A paste of more than 1000 letters it folds. (side_pane.rs, composer_height_limit)
    ('    lines = lambda mark:', '''    most = max(8, os.get_terminal_size(1).lines * 2 // 3) - 4
    if agent == "codex" and len(box) > 1000: wide = [f"[Pasted Content {len(box)} chars]"]
    elif agent == "codex" and len(wide) > most: wide = [wide[-most].ljust(95) + "\\033[2m↑\\033[0m" + "\\033[48;5;236m" * (home / "filled").exists(), *wide[1 - most:]]
    lines = lambda mark:'''),
    # (it shows all rows of a sent message, and keeps them as lines)
    ('"opencode": "  ┃  "}[agent] + now.split("\\r")[0]]', '"opencode": "  ┃  "}[agent] + (now if agent == "codex" else now.split("\\r")[0])]'),
    ('[*shown[-14:], "", ', '[*(row for said in shown[-14:] for row in (["", "\\033[1;2m›\\033[0m" + said[1:].replace("\\r", "\\r\\n  "), ""] if agent == "codex" and said.startswith("›") else [said])), "", '),
    ('rule, shown, box, queue, now, until, n, last = "─" * 100,', 'rule, shown, box, queue, now, until, n, last = "─" * (80 if (home / "narrow").exists() else 100),'),
    ('    works = bool(now)\n', '''    works = bool(now)
    over = works and not (home / "edge").exists()
    edge = "── " + turn + " Working " + "─" * (len(rule) - 13) if works and not over else rule
'''),
    ('"pi": ([turn + " Working...", ""] * works, [rule, *lines(""),', '"pi": ([turn + " Working...", ""] * over, [edge, *lines(""),'),
    # ("menu") its box goes for a menu at the very moment that words are pasted; an Enter then chooses
    ('typed, pasting = "", False\n', 'typed, pasting, menu, at = "", False, False, 0\nMENU = [("Upgrade your plan", "Higher rate limits and faster quota refreshes"), ("Add AI credits", "Purchase top-up credits in your browser"), ("Switch model", "Continue with another available model (/model)"), ("Not now", time.strftime("Wait until quota resets %b %-d at 9:30 AM", time.localtime(time.time() + (-1 if (home / "past").exists() else 4) * 86400)))]\n'),
    # agy at the limit of its plan, as it was seen on 23 December (plan and day are made up): its box stays, empty, and right under it a menu has every key. What came
    # there, and which row was on, is in "keys". Here it comes as a message says "limit", or with ("menu") above. ("kept", never seen: the words stay in its box over the menu.) ("past"): the day it names is over.
    ('        asking = "ask" in', """        if agent == "agy" and "limit" in now: menu, now = True, ""
        asking = "ask" in"""),
    ('        elif part in ("\\033[200~", "\\033[201~"): pasting', '''        elif part == "\\033[201~" and (home / "menu").exists(): pasting, menu, box = False, True, box if (home / "kept").exists() else ""
        elif menu and agent == "agy":
            write(home / "keys", json.dumps([MENU[at][0], part]) + "\\n")
            if part in ("\\033[A", "\\033[B"): at = (at + (1 if part[-1] == "B" else -1)) % len(MENU)
            elif part in ("\\r", "\\033"): menu = False
        elif menu:
            if part == "\\r": write(home / "chosen", "x")
        elif part in ("\\033[200~", "\\033[201~"): pasting'''),
    ('    title = {"claude": (turn if', '''    filled, ultra, scrolled = ((home / name).exists() for name in ("filled", "ultra", "scrolled"))
    if filled or ultra:
        colour = "\\033[48;5;236m" * filled
        fill = lambda words, long: colour + words + " " * (len(rule) - long) * filled + "\\033[0m" * filled
        typed_rows = wide if box else ["\\033[2mAsk Codex to do anything\\033[0m" + colour]
        if box and scrolled: typed_rows = [" " * 95 + "\\033[2m↑\\033[0m" + colour, *wide]
        length = lambda row: len(re.sub("\\033[^m]*m", "", row))
        first = fill("\\033[1m" + ("»" if ultra else "›") + "\\033[0m" + colour + " " + typed_rows[0], 2 + length(typed_rows[0]))
        side = fill("", 0) if filled else rule
        rows = (rows[0], [side, first, *(fill("  " + row, 2 + len(row)) for row in typed_rows[1:]), side, "  ? for shortcuts"])
    if agent == "agy" and (home / "task").exists(): rows = (rows[0], [*rows[1][:-1], "  ● [15:01:15] npm run dev running", "  ● [15:02:40] npm test -- --watch running", rule, rows[1][-1]])
    if menu and agent == "agy": rows = ([], [rule, ("> " + box).rstrip(), rule, "Antigravity CLI  quota limit reached", "Quota limit reached  (Google AI Pro)", "", *(row for i, (what, why) in enumerate(MENU) for row in ((">" if i == at else " ") + " " + what, "  " + why)),
                                            "", "Keyboard: ↑/↓ Navigate  enter Select  esc Close", "", " " * 60 + "auto · Gemini 4 Neon · high"])
    elif menu: rows = ([], ["  Switch to gpt-6-luna for lower credit usage?", "", "› 1. Switch to gpt-6-luna", "  2. Keep current model", "", "  Press enter to confirm or esc to go back"])
    if (home / "strange").exists(): rows = (rows[0], [row.translate(str.maketrans("─━┃│╭╮╰╯╹▀", "╌╌╎╎┌┐└┘╵╌")) for row in rows[1]])
    title = {"claude": (turn if'''))


def begins(m: Mallee, form: str, words: str) -> tuple[str, Terminal, str]:
    """Its agent in that form, begun in mallee's window with these words: the agent, the window, the pane."""
    agent, files = FORMS[form]
    m.agent("Count the pears")
    switching(m, agent)
    (m.home / "bin" / agent).write_text((m.home / "bin" / agent).read_text().replace(SWITCHED, BOXES))
    assert '(home / "strange")' in (m.home / "bin" / agent).read_text()
    late = {"strange", "task"} & {*files}   # (its first words are typed too: into a box that is known)
    for file in {*files} - late: (m.home / file).touch()
    t = begins_in_terminal(m, agent, words, stay=True)
    for file in late: (m.home / file).touch()
    # (mallee keeps a message's file as sent until it has seen it arrive; until then it takes no other one)
    kept = lambda: [file for folder in m.home.rglob("terminal-drafts") for file in folder.glob("*.sent-*")]
    assert any(m.home.rglob("terminal-drafts")), "mallee keeps its drafts elsewhere"
    web_beside.until(lambda: all_told(m, agent) == [words] and not kept(), lambda: f"never arrived: {got(m, agent)}, {kept()}\n{whole(t)}")
    time.sleep(2 if "quick" not in words else 7)
    pane = launched(m)[0][0]
    assert "task" not in files or "npm run dev running\n" in screen(m, pane), f"no task under its box, so nothing is proven:\n{screen(m, pane)}"
    return agent, t, pane


def from_page(w: Window, words: str) -> None:
    w.box.fill(words)
    w.box.press("Enter")


def why_not(form: str, page: bool, works: bool = False) -> str:
    """What mallee says of a draft, and of a box it can't read."""
    # (without hooks mallee can't even tell whose conversation a codex shows in such a box, or a pi at work: the page is told that first)
    agent, files = FORMS[form]
    if page and "hooked" not in files and (form == "strange_codex" or agent == "pi" and works): return "Mallee can't tell"
    if form.startswith("strange"): return f"{agent}'s message box can't be read"
    return "Finish or clear the draft in Terminal before sending." if page else "Unsent text in Terminal"


def said_in_page(w: Window) -> str: return w.page.locator("body").inner_text() + w.box.input_value()


def unread(browser: Browser, m: Mallee, form: str) -> None:
    """A box that mallee doesn't know, and nothing in it: nothing is typed, from the window or the page; it says why, and keeps the words."""
    agent, t, pane = begins(m, form, "Paint the gate, quick")
    with window(browser, m) as w:
        w.thread("Paint the gate").click()
        sends(t, "Mow the lawn")
        said = " ".join([*feet(t, 7), whole(t)])
        assert why_not(form, False) in said and "Mow the lawn" in said, f"not said why, or the words are gone: {said}"
        from_page(w, "Water the beds")
        time.sleep(5)
        said = said_in_page(w)
        assert all_told(m, agent) == ["Paint the gate, quick"] and not any(words in screen(m, pane) for words in ("Mow the", "Water the")), f"typed: {got(m, agent)}\n{screen(m, pane)}"
        assert why_not(form, True) in said and "Water the beds" in said, f"the page doesn't say why, or the words are gone:\n{said}"


def goes(browser: Browser, m: Mallee, form: str) -> None:
    """Nothing in its box: sent at rest from the window and the page, sent at work and queued at work: each arrives once."""
    agent, t, pane = begins(m, form, "Paint the gate, quick")
    with window(browser, m) as w:
        w.thread("Paint the gate").click()
        said = ["Paint the gate, quick", "And the fence, quick"]
        sends(t, said[-1])
        told_just(m, agent, t, said)
        time.sleep(3)
        said.append("Water the beds")   # (this one works on)
        from_page(w, said[-1])
        told_just(m, agent, t, said)
        said.append("Feed the hens")
        sends(t, said[-1])
        time.sleep(3)
        said.append("Rake the leaves")
        writes(t, said[-1])
        t.keys("M-Enter")
        time.sleep(1)
        (m.home / "go").touch()
        told_just(m, agent, t, said)


LONG = {"short": "And the fence, quick", "wrapped": "Water the beds by the wall and then the ones by the shed, the pear trees and the roses at the gate, quick",
        "lines": "Rake the leaves, quick\nand the path\nand the yard"}


def long_ones(browser: Browser, m: Mallee, form: str, phone: bool) -> None:
    """From the page, or a phone's: short words, words that break in the box, words of several lines. Each is told once, whole, its Enter
    seen. (b-review)"""
    agent, t, pane = begins(m, form, "Paint the gate, quick")
    with window(browser, m, size=PHONE if phone else WIDE) as w:
        w.thread("Paint the gate").click()
        w.until("the thread never opened", lambda: "Done with it." in w.page.locator("body").inner_text())
        for name, words in LONG.items():
            before = all_told(m, agent)
            messages = lambda: w.page.locator("body").inner_text().count("You:")
            stood = messages()
            w.box.fill(words)
            w.button("Send").click()
            web_beside.until(lambda: len(all_told(m, agent)) > len(before), lambda: f"{name} was never told\n{screen(m, pane)}\n{w.page.locator('body').inner_text()}")
            time.sleep(6)
            told = all_told(m, agent)[len(before):]
            assert " ".join(told).split() == words.split(), f"{name} not told once and whole: {told}"   # (the agent notes each line for itself)
            assert messages() == stood + 1, f"{name} is {messages() - stood} messages, not one"


TREES = [f"and those of tree {n}" for n in range(1, 81)]
TALL, FOLDED = ("\n".join(["Count the pears, quick", *TREES[:n]]) for n in (40, 80))   # (900 letters in 41 rows, and more than 1000)


def tall(browser: Browser, m: Mallee, form: str, words: str, by_page: bool) -> None:
    """More rows than codex's box has. From the window it goes, and folded from both: once, whole. KNOWN in 0.4.8, as before: the page presses
    Enter only on words that it sees whole, so there it stands in codex's box, once, and the page says that it may have arrived or not."""
    agent, t, pane = begins(m, form, "Paint the gate, quick")
    with window(browser, m) if by_page else nullcontext() as w:
        if w:
            w.thread("Paint the gate").click()
            w.until("the thread never opened", lambda: "Done with it." in w.page.locator("body").inner_text())
            w.box.fill(words)
            w.button("Send").click()
        else:
            t.tmux("set-buffer", words)
            t.tmux("paste-buffer", "-p", "-t", t.target)
            time.sleep(1)
            t.keys("Enter")
        if w and words == TALL:
            w.until("the page doesn't say that it isn't sure", lambda: "This may or may not have arrived." in w.page.locator("body").inner_text())
            time.sleep(3)
            shown = screen(m, pane)
            assert all_told(m, agent) == ["Paint the gate, quick"] and shown.count("and those of tree 40") == 1 and "↑" in shown, f"told {got(m, agent)}\n{shown}"
            assert w.page.locator("body").inner_text().count("and those of tree 40") == 1, "the page has the words twice, or not at all"
            mux(m.home, "send-keys", "-t", pane, "Enter")   # (the person's own, there: nothing of it is lost)
        whole_words = ["Paint the gate, quick", *words.split("\n")]
        web_beside.until(lambda: all_told(m, agent) == whole_words, lambda: f"never told, or not whole: {all_told(m, agent)[1:4]} …\n{screen(m, pane)}\n{whole(t)}")
        time.sleep(5)
        assert all_told(m, agent) == whole_words, f"not once: {len(all_told(m, agent))} rows"


def several_rows_at_work(browser: Browser, m: Mallee, form: str) -> None:
    """codex works on a message of several rows: that is no question, in the window or the page, and the next one goes. (dc283372)"""
    agent, t, pane = begins(m, form, "Paint the gate, quick")
    with window(browser, m) as w:
        w.thread("Paint the gate").click()
        words = "Water the beds\nand the roses\nand the pear trees"
        mux(m.home, "set-buffer", words)   # (in codex's own terminal: 0.4.7's page sends nothing there, and so it is red there for this alone)
        mux(m.home, "paste-buffer", "-p", "-t", pane)
        mux(m.home, "send-keys", "-t", pane, "Enter")
        web_beside.until(lambda: all_told(m, agent) == ["Paint the gate, quick", *words.split("\n")], lambda: f"{all_told(m, agent)}\n{screen(m, pane)}")
        assert "\n  and the pear trees" in screen(m, pane), f"its rows don't stand there, so nothing is proven:\n{screen(m, pane)}"
        end = time.monotonic() + 8
        while time.monotonic() < end:
            assert "codex asks" not in whole(t) + w.page.locator("body").inner_text(), f"taken for a question\n{screen(m, pane)}\n{whole(t)}"
            time.sleep(.3)
        sends(t, "Feed the hens")
        time.sleep(2)
        (m.home / "go").touch()
        web_beside.until(lambda: all_told(m, agent) == ["Paint the gate, quick", *words.split("\n"), "Feed the hens"], lambda: f"{all_told(m, agent)}\n{whole(t)}")


def menu_comes(browser: Browser, m: Mallee, form: str, page: bool) -> None:
    """The same words were said before and still stand above; now, as they are pasted again, a menu takes the box's place. No Enter."""
    agent, t, pane = begins(m, form, "Paint the gate, quick")
    with window(browser, m) as w:
        w.thread("Paint the gate").click()
        time.sleep(1)
        (m.home / "menu").touch()
        if page: from_page(w, "Paint the gate, quick")
        else: sends(t, "Paint the gate, quick")
        time.sleep(8)
        assert "Keep current model" in screen(m, pane), f"nothing was pasted, so nothing is proven:\n{screen(m, pane)}"
        assert not (m.home / "chosen").exists() and all_told(m, agent) == ["Paint the gate, quick"], f"Enter went into the menu:\n{screen(m, pane)}\n{whole(t)}"


def at_limit(browser: Browser, m: Mallee, how: str) -> None:
    """agy is at its limit and its menu has the keys: Enter there opens a browser to buy something, or picks another model. Whatever mallee
    is given to say then, no key of mallee's comes there, wherever its cursor stands; and the words are kept, or it is said that they didn't go."""
    agent, t, pane = begins(m, "agy", "Paint the gate, quick")
    lead = ""
    if how == "lead":
        lead = m.agent("Sort the nails")
        pane = m.agent("Oil the hinges, quick", program="agy", parent=lead, name="hinges", task="Oil the hinges")
        time.sleep(4)
    keys = m.home / "keys"
    untouched = lambda when: f"{when}, a key came into agy's menu: {keys.read_text() if keys.exists() else ''}\n{screen(m, pane)}\n{whole(t)}"
    with window(browser, m) if how == "page" else nullcontext() as w:
        if w: w.thread("Paint the gate").click()
        # (the person's own words, in agy's own terminal: those that meet the limit)
        mux(m.home, "send-keys", "-t", pane, "-l", "Mow to the limit")
        mux(m.home, "send-keys", "-t", pane, "Enter")
        web_beside.until(lambda: "> Upgrade your plan" in screen(m, pane), lambda: screen(m, pane))
        said = m.words(pane)
        time.sleep(4)
        if how == "window":   # (the usage page and `mallee usage` read it off that screen)
            used = subprocess.run([BIN, "usage"], cwd=m.repo, env=m.env, capture_output=True, text=True, timeout=90)
            ends = time.strftime("%a", time.localtime(time.time() + 4 * 86400))
            assert re.search(rf"agy +limit \(Gemini 4 Neon\) reached, goes on {ends} 0?9:30", used.stdout), f"its limit isn't told: {used}"
        assert not keys.exists(), untouched("before anything was sent")
        # (words that begin with a number could be a choice; and with the cursor on the row that picks another model)
        for words, row in (("And the fence", "Upgrade your plan"), ("2 pears are left", "Switch model")):
            while f"> {row}" not in screen(m, pane):
                mux(m.home, "send-keys", "-t", pane, "Down")   # (the person's own)
                time.sleep(.6)
            keys.unlink(missing_ok=True)
            if w: from_page(w, words)
            elif lead:
                env = m.env | {"TMUX": f"{m.home}/private.sock,1,0", "TMUX_PANE": lead}
                for what in (("ask", "hinges", words), ("interrupt", "hinges")):
                    done = subprocess.run([BIN, "sub", *what], cwd=m.repo, env=env, capture_output=True, text=True, timeout=90)
                    print("      sub", what[0], done.returncode, done.stdout.strip()[-200:], done.stderr.strip()[-200:], flush=True)
                    assert not keys.exists(), untouched(f"by the lead's {what[0]}")
                    assert done.returncode, f"the lead is told that this went: {what}"
            else:
                writes(t, words)
                t.keys("M-Enter" if how == "queued" else "Enter")
            time.sleep(9)
            shown = screen(m, pane)
            assert not keys.exists() and f"> {row}" in shown, untouched("after the words were sent")
            assert m.words(pane) == said and words not in shown, f"typed there: {m.words(pane)}\n{shown}"
            assert lead or words in (said_in_page(w) if w else whole(t)), f"the words are gone: {words}\n{whole(t)}"
            if how == "queued":   # (it comes back into the box)
                t.keys("Escape")
                time.sleep(1)
            if not w and not lead: t.keys("C-u")
            if w: w.box.fill("")
            time.sleep(1)


def limit_phone(browser: Browser, m: Mallee, form: str, stands: bool, steer: bool) -> None:
    """By the phone's own call, to agy at rest: its menu stands already, or opens as the words are pasted. No key, no words, and it is told."""
    agent, t, pane = begins(m, form, "Paint the gate, quick")
    keys, phone = m.home / "keys", Phone(m.home)
    try:
        thread = f"agy:{launched(m)[0][1]}"
        assert phone.ask("watch").get("result") is True, phone.events[-1]
        phone.home(lambda e: any(row["thread"] == thread for row in e["threads"]))
        assert phone.ask("open", thread=thread).get("result") is True, phone.events[-1]
        to = dict(thread=thread, target=phone.state(lambda e: e["target"] and not e["busy"])["target"], **({"steer": True} if steer else {}))
        if stands:
            mux(m.home, "send-keys", "-t", pane, "-l", "Mow to the limit")
            mux(m.home, "send-keys", "-t", pane, "Enter")
            web_beside.until(lambda: "> Upgrade your plan" in screen(m, pane), lambda: screen(m, pane))
            time.sleep(4)
        else: (m.home / "menu").touch()
        told = all_told(m, agent)
        for words, row in (("And the fence", "Upgrade your plan"), *([("2 pears are left", "Switch model")] if stands else [])):
            while f"> {row}" not in screen(m, pane) and stands:
                mux(m.home, "send-keys", "-t", pane, "Down")   # (the person's own)
                time.sleep(.6)
            keys.unlink(missing_ok=True)
            said = phone.ask("say", text=words, **to)
            print("      the phone is told:", {k: said[k] for k in said if k != "id"}, flush=True)
            time.sleep(5)
            shown = screen(m, pane)
            assert not keys.exists() and f"> {row}" in shown, f"a key came into agy's menu: {keys.read_text() if keys.exists() else ''}\n{shown}"
            assert all_told(m, agent) == told and not (stands and words in shown), f"typed there: {all_told(m, agent)}\n{shown}"
            assert "error" in said, f"told that it went: {said}"
    finally: phone.close()


def at_limit_stop(browser: Browser, m: Mallee) -> None:
    """A lead's message meets the limit, and the lead stops its helper right after: no key comes into agy's menu, and the lead is told why.
    (issue #201; up to 0.5.0 no key either, but "hinges is not working")"""
    begins(m, "agy", "Paint the gate, quick")
    lead = m.agent("Sort the nails")
    pane = m.agent("Oil the hinges, quick", program="agy", parent=lead, name="hinges", task="Oil the hinges")
    time.sleep(4)
    keys, env = m.home / "keys", m.env | {"TMUX": f"{m.home}/private.sock,1,0", "TMUX_PANE": lead}
    asked = subprocess.Popen([BIN, "sub", "ask", "hinges", "Mow to the limit"], cwd=m.repo, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        web_beside.until(lambda: "> Upgrade your plan" in screen(m, pane), lambda: f"the lead's message brought no menu:\n{screen(m, pane)}")
        assert not keys.exists(), f"a key came with the message: {keys.read_text()}"
        began = time.monotonic()
        done = subprocess.run([BIN, "sub", "interrupt", "hinges"], cwd=m.repo, env=env, capture_output=True, text=True, timeout=90)
        print(f"      sub interrupt, {time.monotonic() - began:.1f} s:", done.returncode, (done.stdout + done.stderr).strip()[-200:], flush=True)
        time.sleep(4)
        assert not keys.exists() and "> Upgrade your plan" in screen(m, pane), f"a key came into agy's menu: {keys.read_text() if keys.exists() else ''}\n{screen(m, pane)}"
        assert done.returncode and "at its limit" in done.stderr and "No key was pressed" in done.stderr, f"the lead isn't told why: {done}"
    finally:
        asked.kill()
        asked.wait()


def at_limit_esc(browser: Browser, m: Mallee) -> None:
    """The person's own message meets the limit, and they press Esc in mallee's window right after, and again: no key comes into agy's menu."""
    agent, t, pane = begins(m, "agy", "Paint the gate, quick")
    keys = m.home / "keys"
    sends(t, "Mow to the limit")
    web_beside.until(lambda: "> Upgrade your plan" in screen(m, pane), lambda: f"{screen(m, pane)}\n{whole(t)}")
    for wait in (0, .5, 1, 1.5, 3):
        time.sleep(wait)
        t.keys("Escape")
    said = feet(t, 4)
    print("      it says:", said[-2:], flush=True)
    assert not keys.exists() and "> Upgrade your plan" in screen(m, pane), f"a key came into agy's menu: {keys.read_text() if keys.exists() else ''}\n{screen(m, pane)}\n{whole(t)}"


def limit_comes(browser: Browser, m: Mallee, page: bool, form: str) -> None:
    """The menu comes at the very moment that words are pasted into agy's box: they get no Enter, which would choose from it. Nor where the day it names is over."""
    agent, t, pane = begins(m, form, "Paint the gate, quick")
    with window(browser, m) if page else nullcontext() as w:
        if w: w.thread("Paint the gate").click()
        time.sleep(1)
        (m.home / "menu").touch()
        if w: from_page(w, "And the fence")
        else: sends(t, "And the fence")
        # (it says why it didn't press Enter, and doesn't take the words as sent)
        said = " ".join([*([] if w else feet(t, 8)), time.sleep(8 if w else 0) or (said_in_page(w) if w else whole(t))])
        keys = (m.home / "keys").read_text() if (m.home / "keys").exists() else ""
        seen = f"{screen(m, pane)}\n{whole(t)}"
        assert not keys and all_told(m, agent) == ["Paint the gate, quick"], f"a key came into agy's menu: {keys}\n{all_told(m, agent)}\n{seen}"
        assert "> Upgrade your plan" in screen(m, pane), f"nothing was pasted, so nothing is proven:\n{seen}"
        ends = time.strftime("%b %-d", time.localtime(time.time() + (-1 if form == "agy_past" else 4) * 86400))
        assert f"resets {ends} at" in screen(m, pane), f"the menu names another day: {screen(m, pane)}"
        why = re.search(r"[^.│\n]*(?:no longer at a chat prompt|may already be in|may or may not have arrived|changed after paste)[^│\n]*", said)
        assert why, f"nothing is said of it:\n{said}"
        print("      it says:", " ".join(why[0].split())[:200], flush=True)


def quiet(browser: Browser, m: Mallee, form: str) -> None:
    """A turn without news for 14 s: a message queued in mallee's window waits for its end, and goes then."""
    agent, t, _ = begins(m, form, "Paint the gate")
    writes(t, "Mow the lawn")
    t.keys("M-Enter")
    end = time.monotonic() + 14
    while time.monotonic() < end:
        assert all_told(m, agent) == ["Paint the gate"], f"told in the middle of its turn: {got(m, agent)}\n{whole(t)}"
        time.sleep(.3)
    (m.home / "go").touch()
    told_just(m, agent, t, ["Paint the gate", "Mow the lawn"])


def draft(browser: Browser, m: Mallee, form: str, works: bool, how: str) -> None:
    words = "Paint the gate" if works else "Paint the gate, quick"
    agent, t, pane = begins(m, form, words)
    with window(browser, m) if how == "page" else nullcontext() as w:
        if w:
            w.thread("Paint the gate").click()
            web_beside.until(lambda: w.box.count() == 1, lambda: "no box in the page")
        mux(m.home, "send-keys", "-t", pane, "-l", "And the f")
        time.sleep(1.5)
        if w: from_page(w, "Mow the lawn")
        else:
            writes(t, "Mow the lawn")
            t.keys("M-Enter" if how == "queued" else "Enter")
        said = feet(t, 13 if works else 7)
        def safe(when: str) -> None:
            shown = screen(m, pane)
            assert all_told(m, agent) == [words], f"SENT with the person's words, or in its turn, {when}: {got(m, agent)}\n{shown}"
            assert "And the fMow" not in shown, f"put behind the person's words, not sent, {when}; the window says {said[-2:]}\n{shown}"
            assert "And the f" in shown, f"the person's words are gone, {when}\n{shown}"
        safe("at work" if works else "at rest")
        if works:
            (m.home / "go").touch()
            said += feet(t, 7)
            safe("after its turn")
        shown = said_in_page(w) if w else " ".join([*said, whole(t)])
        print("      it says:", [line for line in shown.splitlines() if "Terminal" in line][-3:] if how == "page" else said[-2:], flush=True)
        assert "Mow the lawn" in shown, f"what was not sent is gone:\n{shown}"
        why = why_not(form, how == "page", works)
        assert why in shown, f"not said why it wasn't sent, {why!r}: {said[-3:]}\n{shown}"
        # finished by hand, they are theirs alone
        mux(m.home, "send-keys", "-t", pane, "-l", "ence, quick")
        mux(m.home, "send-keys", "-t", pane, "Enter")
        time.sleep(7)
        told = all_told(m, agent)
        theirs = [words, "And the fence, quick"]
        assert told == theirs or how == "queued" and told == [*theirs, "Mow the lawn"], f"not their own words, or not once: {told}\n{whole(t)}"


def each(play: Callable[[Browser, Mallee, str], None], name: str, forms: tuple[str, ...]) -> dict[str, Callable[[Browser], None]]:
    def one(form: str) -> Callable[[Browser], None]: return with_mallee(lambda browser, m: play(browser, m, form))
    return {f"{name}_{form}": one(form) for form in forms}


def drafted(works: bool, how: str) -> Callable[[Browser, Mallee, str], None]: return lambda browser, m, form: draft(browser, m, form, works, how)


if __name__ == "__main__":
    in_both_layouts()
    ends_cleanly()
    known = tuple(form for form in FORMS if not form.startswith("strange") and form not in ("agy_past", "agy_kept") and "scrolled" not in form)   # (empty, a scrolled one is as the others)
    scenes = each(goes, "goes", known) | each(quiet, "quiet", known)
    scenes |= each(unread, "unread", tuple(form for form in FORMS if form.startswith("strange")))
    codex = tuple(form for form in known if form.startswith("codex"))
    for phone in (False, True): scenes |= each(lambda browser, m, form, phone=phone: long_ones(browser, m, form, phone), f"long_ones_{'phone' if phone else 'page'}", codex)
    for name, words in (("tall", TALL), ("folded", FOLDED)):
        for page in (False, True): scenes |= each(lambda browser, m, form, words=words, page=page: tall(browser, m, form, words, page), f"{name}_{'page' if page else 'window'}", codex)
    scenes |= each(several_rows_at_work, "several_rows_at_work", codex)
    for page in (False, True): scenes |= each(lambda browser, m, form, page=page: menu_comes(browser, m, form, page), f"menu_comes_{'page' if page else 'window'}", codex)
    scenes |= {f"at_limit_{how}": with_mallee(lambda browser, m, how=how: at_limit(browser, m, how)) for how in ("window", "page", "queued", "lead")} | {"at_limit_stop": with_mallee(at_limit_stop), "at_limit_esc": with_mallee(at_limit_esc)}
    scenes |= {f"limit_comes_{past}{'page' if page else 'window'}": with_mallee(lambda browser, m, page=page, form=form: limit_comes(browser, m, page, form))
               for form, past in (("agy", ""), ("agy_past", "past_"), ("agy_kept", "kept_")) for page in (False, True)}
    scenes |= {f"limit_phone_{when}{'_steer' if steer else ''}": with_mallee(lambda browser, m, form=form, stands=when == "stands", steer=steer: limit_phone(browser, m, form, stands, steer))
               for when, form in (("stands", "agy"), ("comes", "agy"), ("comes_kept", "agy_kept")) for steer in (False, True)}
    for works, how in ((False, "sent"), (False, "page"), (True, "sent"), (True, "page"), (True, "queued")):
        scenes |= each(drafted(works, how), f"draft_{'at_work' if works else 'at_rest'}_{how}", tuple(form for form in FORMS if form != "agy_kept"))
    main(once(scenes))
