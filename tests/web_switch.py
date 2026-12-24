"""The panel to switch agent, model and effort, in a real browser: `web_switch.py <mallee, or "sample" for the
page alone with made-up data> [as web_pages.py]`. A real `mallee web` with scripted agents. What each scene holds to is in the design's rules: nothing is typed or started
before a press, a turn is never cut off, words are never lost, and nobody is allowed more than before."""
from __future__ import annotations

import json
import re
import subprocess
import sys
import time
from typing import Callable

from playwright.sync_api import Browser, Locator, expect

import phone_home
from switch_terminal import SWITCHED, changed, launched, panes, put_in, screen, shows_mode, switching, typed
import tui_terminal
from web_harness import PHONE, WIDE, ZOOMED, Mallee, Server, Theme, Window, main, sample, until, window
from web_long import got
from web_pages import YES, sign_in, started, types, with_mallee


# ---- what a person finds in it

def named(name: str) -> re.Pattern[str]: return re.compile(name, re.I)   # (a model by its id or by its label: sonnet, Sonnet)
def panel(w: Window) -> Locator: return w.page.get_by_role("dialog", name="Switch")
def find(w: Window) -> Locator: return panel(w).get_by_role("textbox", name="Find a model, a command or a thread")
def radio(w: Window, name: str) -> Locator: return w.page.get_by_role("radio", name=named(rf"^{re.escape(name)}\b"))
def choice(w: Window, name: str) -> Locator: return panel(w).locator(radio(w, name))
def press(w: Window) -> Locator: return panel(w).get_by_role("button", name=re.compile(r"^(Switch|Choose \w+)$"))
def row(w: Window, name: str) -> Locator: return panel(w).get_by_role("button", name=named("^" + re.escape(name)))
def runs(w: Window) -> Locator:
    """The agent and its model under the message box, which opens the panel."""
    return w.page.get_by_title("Switch (Ctrl+P)")
def waiting(w: Window) -> Locator: return w.page.get_by_text(re.compile("^Switch(es|ing) to "))


def opened(w: Window) -> Locator:
    expect(runs(w)).to_be_visible()   # (until the page knows what runs there is nothing to open)
    w.wait(.3)   # (and it hears the key a moment after it has drawn that)
    w.page.keyboard.press("Control+p")
    expect(panel(w)).to_be_visible()
    return panel(w)


def choose(w: Window, name: str) -> None:
    """By its label, as a person does: the radio itself can be too small to be hit."""
    panel(w).locator("label").filter(has=radio(w, name)).click()
    expect(choice(w, name)).to_be_checked()


def chosen(w: Window, name: str) -> None:
    opened(w)
    choose(w, name)


# ---- the agents

def takes_model(m: Mallee) -> None:
    """claude's stand-in takes /model and /effort as claude does: no turn, no word of its hooks, and it answers on that model from then on.
    It is in `words` all the same, for its place among the messages. The agents beside it are web-both's (switch_terminal.py)."""
    file = m.home / "bin/claude"
    file.write_text(changed(file.read_text(),
        ('if "--resume" in sys.argv else', 'if "--resume" in sys.argv and "--fork-session" not in sys.argv else'),   # (a fork is a conversation of its own)
        # (each line has its time, and an answer the model that gave it: by both mallee tells whether a switch came later)
        ('message=dict(role=role, model="opus", content=content)', 'timestamp=time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), message=dict(role=role, **dict(model=model) if role == "assistant" else {}, content=content)'),
        ("todo = []\n", 'todo, model = [], "opus"\n'),
        # (stopped, it calls the next words a turn: a command is none, and its state stays as it stands)
        ('                tag("state", "busy")\n                return typed.decode()', '                if typed != b"/model" and not typed.startswith((b"/model ", b"/effort ")): tag("state", "busy")\n                return typed.decode()'),
        ('    write("user", [dict(type="text", text=words)])\n    if words.startswith("plan "):', '''    if words.startswith("/model "):
        model = words.split()[1]
        write("user", f"<command-name>/model</command-name>\\n<command-args>{model}</command-args>")
        write("user", f"<local-command-stdout>Set model to {model}</local-command-stdout>")
        prompt()
        continue
    if words.startswith("/effort "):
        write("user", f"<command-name>/effort</command-name>\\n<command-args>{words.split()[1]}</command-args>")
        write("user", f"<local-command-stdout>Set effort level to {words.split()[1]}</local-command-stdout>")
        prompt()
        continue
    write("user", [dict(type="text", text=words)])
    if words.startswith("plan "):''')))


def claude(m: Mallee, words: str) -> str:
    """At work on these words, begun on opus with high effort. Its pane has the marks that mallee puts on one it starts."""
    return m.agent(words, model="opus", effort="high")


def fails(m: Mallee, agent: str) -> None:
    """From now on each start of it is written down and ends at once, with its reason."""
    file = m.home / "bin" / agent
    if file.is_symlink(): file.unlink()
    file.write_text(changed(SWITCHED, ('if old and (home / "fails")', 'if (home / "fails")')))
    file.chmod(0o755)
    (m.home / "fails").touch()


NOT_STARTED = re.compile("didn.t start|couldn.t be started|that model is not to be had")   # (what it says itself, or mallee for it)


def agy(m: Mallee, words: str) -> str:
    """agy at work on these words until "go" is there, in the mode in which it asks."""
    switching(m, "agy")
    models(m, "agy", "neon", "helium")
    pane = m.agent(words, program="agy", model="neon")
    put_in(m, "agy", pane, "ask")
    return pane


def starts(m: Mallee) -> list[str]:
    """How each of web-both's stand-ins was begun."""
    return [how for _, _, how in launched(m)] if (m.home / "launched").exists() else []


def models(m: Mallee, name: str, *ids: str) -> None:
    (m.home / f".cache/mallee/driver/models-{name}.json").write_text(json.dumps([{"id": i, "label": i} for i in ids]))


def tmux(m: Mallee, *args: str) -> str: return str(phone_home.mux(m.home, *args))
def switches(m: Mallee, pane: str) -> list[str]: return [words for words in m.words(pane) if words.startswith("/model")]


# ---- the panel itself

def opens_over_the_words(browser: Browser, m: Mallee) -> None:
    """Ctrl-P opens and closes it, Esc closes it, a click on the model opens it: the words stay, the keyboard is back in the
    box, and the agent hears nothing."""
    pane = claude(m, "Fix the till")
    with window(browser, m) as w:
        w.open("Fix the till")
        w.box.fill("Also count the bags")
        for shut in ("Escape", "Control+p"):
            opened(w)
            expect(find(w)).to_be_focused()
            w.page.keyboard.press(shut)
            expect(panel(w)).to_have_count(0)
            expect(w.box).to_be_focused()
            expect(w.box).to_have_value("Also count the bags")
        runs(w).click()
        expect(panel(w)).to_be_visible()
        for name in ("claude", "opus", "sonnet", "haiku", "high"): expect(choice(w, name)).to_have_count(1)
        expect(row(w, "New thread")).to_be_visible()
        expect(row(w, "Stop")).to_have_attribute("aria-disabled", "true")
        expect(row(w, "Stop")).to_contain_text(re.compile("claude isn.t working"))
        row(w, "Stop").click(force=True)
        expect(panel(w)).to_be_visible()
        choose(w, "sonnet")
        w.page.keyboard.press("Escape")
        w.wait(3)
        expect(w.box).to_have_value("Also count the bags")
    assert m.words(pane) == ["Fix the till"], m.words(pane)


def by_keys_alone(browser: Browser, m: Mallee) -> None:
    """An arrow goes to the next model, Enter switches; what is typed finds."""
    pane = claude(m, "Fix the till")
    with window(browser, m) as w:
        w.open("Fix the till")
        opened(w)
        find(w).press_sequentially("haik")
        expect(row(w, "haiku")).to_be_visible()
        expect(panel(w)).not_to_contain_text(named("sonnet"))
        w.page.keyboard.press("Escape")
        opened(w)
        choose(w, "opus")
        choice(w, "opus").focus()
        w.page.keyboard.press("ArrowRight")
        expect(choice(w, "sonnet")).to_be_checked()
        assert not switches(m, pane), "an arrow alone switched it"
        w.page.keyboard.press("Enter")
        w.until("Enter did not switch it", lambda: switches(m, pane))
        w.wait(2)
    assert switches(m, pane) == ["/model sonnet"], m.words(pane)


def switches_at_rest(browser: Browser, m: Mallee) -> None:
    """The line says what will happen, nothing happens before the press, and one press switches once."""
    pane = claude(m, "Fix the till")
    with window(browser, m) as w:
        w.open("Fix the till")
        w.box.fill("Also count the bags")
        chosen(w, "sonnet")
        expect(panel(w)).to_contain_text(named("claude goes on with sonnet.* from your next message"))
        w.wait(3)
        assert m.words(pane) == ["Fix the till"], m.words(pane)
        press(w).dblclick()
        w.until("it was not switched", lambda: switches(m, pane))
        expect(runs(w)).to_contain_text(named("sonnet"))
        expect(w.box).to_have_value("Also count the bags")
        w.wait(3)
        w.page.reload()
        expect(runs(w)).to_contain_text(named("sonnet"))   # (opened anew it still names the model that runs)
    assert m.words(pane) == ["Fix the till", "/model sonnet"], m.words(pane)


def waits_before_the_messages(browser: Browser, m: Mallee) -> None:
    """At work it waits, and the page names the model that runs until then. It goes before the message that waited longer."""
    pane = claude(m, "work")
    with window(browser, m) as w:
        w.open("work")
        expect(w.button("Stop claude")).to_be_enabled()
        w.box.fill("And the bags")
        w.button("Send when done").click()
        chosen(w, "sonnet")
        expect(panel(w)).to_contain_text("claude works to the end of this turn, then goes on with")
        press(w).click()
        expect(waiting(w)).to_contain_text(named("sonnet"))
        expect(runs(w)).to_contain_text(named("opus"))
        w.page.reload()   # (it is mallee's to keep, not the page's)
        expect(waiting(w)).to_contain_text(named("sonnet"))
        w.wait(3)
        assert m.words(pane) == ["work"], m.words(pane)
        types(m, pane, "finish")
        expect(w.conversation).to_contain_text("Reply to And the bags")
        expect(waiting(w)).to_have_count(0)
        w.wait(3)
    assert m.words(pane) == ["work", "finish", "/model sonnet", "And the bags"], m.words(pane)
    [conversation] = (m.home / ".claude/projects").glob(f"*/chat-{m.home.name}-{pane[1:]}.jsonl")
    last = json.loads(conversation.read_text().splitlines()[-1])["message"]
    assert "Reply to And the bags" in json.dumps(last) and last["model"] == "sonnet", last


def one_waits_and_is_taken_back(browser: Browser, m: Mallee) -> None:
    """A second choice takes the first one's place, and the page says so. Taken back, nothing is switched."""
    pane = claude(m, "work")
    with window(browser, m) as w:
        w.open("work")
        for name in ("sonnet", "haiku"):
            chosen(w, name)
            press(w).click()
            expect(waiting(w)).to_contain_text(named(name))
        expect(waiting(w)).to_have_count(1)
        expect(waiting(w)).not_to_contain_text(named("sonnet"))
        w.button("Take it back").click()
        expect(waiting(w)).to_have_count(0)
        types(m, pane, "finish")
        expect(w.conversation).to_contain_text("Finished")
        w.wait(4)
    assert m.words(pane) == ["work", "finish"], m.words(pane)


# ---- when it must not

def not_while_it_asks(browser: Browser, m: Mallee) -> None:
    """Its question comes first: no key of the switch reaches it, and the switch doesn't come by itself after the answer."""
    pane = claude(m, "run make water")
    with window(browser, m) as w:
        w.open("run make water")
        expect(w.card).to_contain_text("make water")
        chosen(w, "sonnet")
        expect(panel(w)).to_contain_text("Answer the question first, then switch the agent or model.")
        press(w).click(force=True)
        w.page.keyboard.press("Enter")
        w.wait(2)
        assert m.log(pane, "keys") == b"", m.log(pane, "keys")
        w.page.keyboard.press("Escape")
        w.answer(YES)
        expect(w.conversation).to_contain_text("Reply to run make water")
        w.wait(4)
    assert m.log(pane, "keys") == b"1" and m.words(pane) == ["run make water"], (m.log(pane, "keys"), m.words(pane))


def not_over_words_in_its_own_box(browser: Browser, m: Mallee) -> None:
    """Half a message stands in the agent's own box: it stays there, unsent, the page says why nothing was switched, and
    nothing is kept: once the box is empty again no switch comes by itself."""
    pane = claude(m, "plan the shop")   # (from here on its box is drawn with what is typed in it, and "plan" has what it was sent)
    until("it wrote no plan", lambda: "The plan is written" in screen(m, pane))   # (what is typed before that is thrown away)
    tmux(m, "send-keys", "-t", pane, "-l", "half a mess")
    with window(browser, m) as w:
        w.open("plan the shop")
        chosen(w, "sonnet")
        press(w).click()
        expect(w.page.get_by_role("main")).to_contain_text(re.compile("own box|own terminal"))
        w.wait(3)
        assert "half a mess" in screen(m, pane) and "/model" not in screen(m, pane), screen(m, pane)
        expect(runs(w)).to_contain_text(named("opus"))
        expect(waiting(w)).to_have_count(0)
        tmux(m, "send-keys", "-t", pane, "Enter")
        w.wait(5)
        plan = m.home / f"chat-{m.home.name}-{pane[1:]}.plan"
        assert plan.read_text().splitlines() == ['"half a mess"'] and "/model" not in screen(m, pane), (plan.read_text(), screen(m, pane))


def waits_on_over_words_in_its_own_box(browser: Browser, m: Mallee) -> None:
    """One that waits already finds words in the agent's own box as its turn ends: it waits on and says why, and goes once
    the box is empty."""
    switching(m, "pi")
    (m.home / "hooked").touch()
    models(m, "pi", "small", "large")
    pane = m.agent("Fix the till", program="pi", model="small")
    with window(browser, m) as w:
        w.open("Fix the till")
        chosen(w, "large")
        press(w).click()
        expect(waiting(w)).to_contain_text("large")
        tmux(m, "send-keys", "-t", pane, "-l", "half a mess")
        (m.home / "go").touch()
        expect(w.conversation).to_contain_text("Done with it.")
        w.wait(5)
        assert "half a mess" in screen(m, pane) and not typed(m), (typed(m), screen(m, pane))
        expect(waiting(w)).to_contain_text("large")
        expect(w.page.get_by_role("main")).to_contain_text(re.compile("own box|own terminal"))
        tmux(m, "send-keys", "-t", pane, "C-u")
        w.until("it did not go once the box was empty", lambda: typed(m))
        w.wait(3)
        expect(waiting(w)).to_have_count(0)
    assert len(typed(m)) == 1 and "large" in typed(m)[0] and got(m, "pi")[pane] == ["Fix the till"], (typed(m), got(m, "pi"))


def after_a_stop_it_goes_and_no_message_does(browser: Browser, m: Mallee) -> None:
    """Stopped by a person, a switch that waits goes once the agent rests: it sends no words. The message that waits is still
    a person's to send, also when the switch is done."""
    pane = claude(m, "count slowly")   # (at "work" it is deaf to ⌃C)
    with window(browser, m) as w:
        w.open("count slowly")
        w.answer(YES)
        w.box.fill("And the bags")
        w.button("Send when done").click()
        held = w.page.get_by_role("list", name="Waiting to be sent")
        chosen(w, "sonnet")
        press(w).click()
        expect(waiting(w)).to_contain_text(named("sonnet"))
        w.button("Stop claude").click()
        w.until("it was not switched after the Stop", lambda: switches(m, pane))
        expect(waiting(w)).to_have_count(0)
        expect(runs(w)).to_contain_text(named("sonnet"))
        w.wait(5)   # (the message would go by itself within that)
        assert "And the bags" not in m.words(pane), m.words(pane)
        expect(held).to_contain_text("And the bags")
        w.button("Send now").click()
        expect(w.conversation).to_contain_text("Reply to And the bags")
        expect(held).to_have_count(0)
        w.wait(2)
    assert m.words(pane) == ["count slowly", "/model sonnet", "And the bags"], m.words(pane)


def never_is_never(browser: Browser, m: Mallee) -> None:
    """The person's own rule: the model is grey and says why, in the panel and where a new thread is started."""
    (m.home / "config/mallee/models.toml").write_text('"*:*haiku*" = "never"\n')
    pane = claude(m, "Fix the till")
    with window(browser, m) as w:
        w.open("Fix the till")
        opened(w)
        expect(choice(w, "haiku")).to_be_disabled()
        find(w).fill("haiku")
        expect(row(w, "haiku")).to_contain_text("your rule: never")
        w.page.keyboard.press("Enter")
        w.wait(2)
        assert m.words(pane) == ["Fix the till"], m.words(pane)
        w.page.goto(f"http://{m.host}/new/garden")
        w.page.get_by_role("button", name=re.compile("^Model:")).click()
        offered = w.page.get_by_role("dialog", name="Models").get_by_role("button")
        expect(offered.filter(has_text=named("sonnet"))).not_to_have_count(0)   # (the list is there)
        expect(offered.filter(has_text=named("haiku"))).to_have_attribute("aria-disabled", "true")


# ---- started again, and handed over

def started_again_it_asks_as_before(browser: Browser, m: Mallee) -> None:
    """agy takes another model only as it starts. It asked before, so it comes back asking, on its conversation; the page said
    before the press that it starts again."""
    old = agy(m, "Fix the till")
    (m.home / "go").touch()
    with window(browser, m) as w:
        w.open("Fix the till")
        expect(w.conversation).to_contain_text("Done with it.")
        chosen(w, "helium")
        expect(panel(w)).to_contain_text("Starts agy again on this thread, with")
        w.wait(2)
        assert len(launched(m)) == 1, launched(m)
        press(w).click()
        w.until("it was not started again", lambda: len(launched(m)) == 2)
        w.until("the old one is still there", lambda: old not in panes(m))
        expect(runs(w)).to_contain_text("helium")
        w.wait(2)
    (_, before, _), (pane, now, how) = launched(m)
    assert now == before and "helium" in how and pane in panes(m), launched(m)
    assert shows_mode("agy", "ask", screen(m, pane)), f"it asked before: {how}\n{screen(m, pane)}"
    assert [words for said in got(m, "agy").values() for words in said] == ["Fix the till"], got(m, "agy")


def the_old_one_stays_where_the_new_one_fails(browser: Browser, m: Mallee) -> None:
    """The new one ends as it starts: the page says why, and the old one, its name and the words in the box are there. What
    waited is held with that reason, until a person sends it to the old one."""
    old = agy(m, "Fix the till")
    with window(browser, m) as w:
        w.open("Fix the till")
        w.box.fill("And the bags")
        w.button("Send when done").click()
        held = w.page.get_by_role("list", name="Waiting to be sent")
        expect(held).to_contain_text("And the bags")
        w.box.fill("Also count the sacks")
        chosen(w, "helium")
        press(w).click()
        expect(waiting(w)).to_contain_text("helium")
        assert len(launched(m)) == 1, launched(m)
        fails(m, "agy")
        (m.home / "go").touch()
        w.until("no other start was tried", lambda: len(launched(m)) == 2, 60)
        expect(w.page.get_by_role("main")).to_contain_text(NOT_STARTED, timeout=60000)
        expect(w.box).to_have_value("Also count the sacks")
        expect(runs(w)).not_to_contain_text("helium")
        w.wait(5)   # (the message would go by itself within that)
        assert got(m, "agy")[old] == ["Fix the till"] and old in panes(m), (got(m, "agy"), panes(m))
        expect(held).to_contain_text("And the bags")
        expect(held).to_contain_text(re.compile("switch", re.I))   # (why it is held)
        w.button("Send now").click()
        w.until("it was not sent", lambda: len(got(m, "agy")[old]) == 2)
        w.wait(3)
    assert got(m, "agy")[old] == ["Fix the till", "And the bags"] and len(launched(m)) == 2, (got(m, "agy"), launched(m))


def handed_over_with_the_message(browser: Browser, m: Mallee) -> None:
    """Another agent is only chosen in the panel, which says who gets the conversation. One typed in the terminal meanwhile goes
    to the agent that is there. The new one starts with this message, asking before it does something, and gets it alone, once."""
    switching(m, "codex")
    pane = claude(m, "Fix the till")
    t = tui_terminal.Terminal(m.home, cwd=m.repo)
    t.expect(tui_terminal.READY)
    t.click("main checkout")
    t.click("Fix the till")
    t.expect("Reply to Fix the till")
    with window(browser, m) as w:
        w.open("Fix the till")
        chosen(w, "codex")
        expect(panel(w)).to_contain_text("codex takes over with this message.")
        expect(panel(w)).to_contain_text(re.compile("sums it up.*usage"))   # (a model writes it, which costs)
        press(w).click()
        t.keys("-l", "Water the beds")
        t.expect("Water the beds")
        t.keys("Enter")
        expect(w.conversation).to_contain_text("Reply to Water the beds")
        w.wait(3)
        assert not starts(m), starts(m)
        expect(w.page.get_by_role("main")).to_contain_text("codex takes over with this message")
        w.box.fill("Also count the bags")
        w.box.press("Enter")
        told = lambda: [words for said in got(m, "codex").values() for words in said if "Also count the bags" in words]
        w.until("codex did not hear it", told, 60)
        w.wait(4)
        assert len(starts(m)) == 1 and len(told()) == 1 and told()[0].count("Also count the bags") == 1, (starts(m), got(m, "codex"))
    assert "-a on-request -s read-only" in starts(m)[0], f"it may do more than claude, which asked: {starts(m)}"
    assert m.words(pane) == ["Fix the till", "Water the beds"], m.words(pane)


def a_hand_over_that_fails_gives_the_words_back(browser: Browser, m: Mallee) -> None:
    pane = claude(m, "Fix the till")
    fails(m, "codex")
    with window(browser, m) as w:
        w.open("Fix the till")
        chosen(w, "codex")
        press(w).click()
        w.box.fill("Also count the bags")
        w.box.press("Enter")
        w.until("no start was tried", lambda: starts(m), 60)
        expect(w.page.get_by_role("main")).to_contain_text(NOT_STARTED, timeout=60000)
        expect(w.box).to_have_value("Also count the bags")
        expect(runs(w)).to_contain_text("claude")
        w.wait(2)
    assert m.words(pane) == ["Fix the till"] and len(starts(m)) == 1, (m.words(pane), starts(m))


def another_agent_not_while_it_works(browser: Browser, m: Mallee) -> None:
    switching(m, "codex")
    pane = claude(m, "work")
    with window(browser, m) as w:
        w.open("work")
        chosen(w, "codex")
        expect(panel(w)).to_contain_text("Stop claude first.")
        press(w).click(force=True)
        w.wait(3)
        expect(w.button("Stop claude")).to_be_enabled()
    assert m.words(pane) == ["work"] and not starts(m), (m.words(pane), starts(m))


def to_one_that_never_asks_takes_a_second_yes(browser: Browser, m: Mallee) -> None:
    """pi never asks. The panel says so, and without the second yes nothing goes; with it pi takes over, once."""
    switching(m, "pi")
    models(m, "pi", "small")
    (m.home / ".pi/agent").mkdir(parents=True, exist_ok=True)
    (m.home / ".pi/agent/auth.json").write_text("")
    pane = claude(m, "Fix the till")
    with window(browser, m) as w:
        w.open("Fix the till")
        chosen(w, "pi")
        expect(panel(w)).to_contain_text("pi never does")
        expect(press(w)).to_be_disabled()
        press(w).click(force=True)
        choice(w, "pi").press("Enter")
        expect(panel(w)).to_be_visible()
        w.page.keyboard.press("Escape")
        w.say("Also count the bags")
        expect(w.conversation).to_contain_text("Reply to Also count the bags")
        w.wait(3)
        assert not starts(m), starts(m)
        chosen(w, "pi")
        panel(w).get_by_role("checkbox").check()
        press(w).click()
        w.box.fill("Then the sacks")
        w.box.press("Enter")
        w.until("pi did not hear it", lambda: any("Then the sacks" in words for said in got(m, "pi").values() for words in said), 60)
        w.wait(3)
    assert len(starts(m)) == 1 and m.words(pane) == ["Fix the till", "Also count the bags"], (starts(m), m.words(pane))


# ---- the rows, and both places

def new_thread_gets_models_late(browser: Browser, m: Mallee) -> None:
    """An agent that lists its models seconds after the page is there: New thread has no model button for it until then,
    gets it without being loaded again, keeps what was chosen and written, and starts on the model that is then picked."""
    (m.home / ".cache/mallee/driver/models-opencode.json").unlink()
    opencode = m.home / "bin/opencode"
    lists = 'if sys.argv[1:] == ["models"]: time.sleep(5); sys.exit(print("shop/shop-one\\nshop/shop-two"))\n'
    there = "home, data = Path.home()"
    assert opencode.read_text().count(there) == 1
    opencode.write_text(opencode.read_text().replace(there, lists + there))
    with window(browser, m, "/new/garden") as w:
        agent = w.page.get_by_role("combobox", name="Agent")
        agent.select_option("opencode")
        words = w.page.get_by_role("textbox", name="What should be done")
        words.fill("Count the bags")
        model = w.page.get_by_role("button", name=re.compile("^Model:"))
        expect(model).to_have_count(0)
        expect(model).to_be_visible(timeout=20_000)
        expect(agent.locator("option:checked")).to_have_text("opencode")
        expect(words).to_have_value("Count the bags")
        model.click()
        w.page.get_by_role("dialog", name="Models").get_by_role("button").filter(has_text="shop-two").click()
        expect(model).to_have_accessible_name("Model: shop/shop-two")
        w.button("Start").click()
        expect(w.page).to_have_url(re.compile("/t/"))
        commands = lambda: phone_home.mux(m.home, "list-panes", "-a", "-F", "#{pane_start_command}")
        w.until("it was not started on the model", lambda: "shop/shop-two" in commands(), 20)
        assert commands().count("shop/shop-two") == 1, commands()


def a_new_conversation_keeps_the_old_one(browser: Browser, m: Mallee) -> None:
    """It opens New thread, on what runs here and where it works, and starts nothing by itself. Start pressed twice in a hurry
    is one thread: the words are heard there, and the old one stays in the list and hears nothing."""
    pane = claude(m, "Fix the till")
    sign_in(m)
    before = started(m)
    with window(browser, m) as w:
        w.open("Fix the till")
        expect(w.conversation).to_contain_text("Reply to Fix the till")
        opened(w)
        row(w, "New thread").dblclick()
        expect(w.page).to_have_url(re.compile("/new/"))
        expect(w.page.get_by_text("The old thread stays in the list, with claude in it.")).to_be_visible()
        expect(w.page.get_by_label("Agent", exact=True)).to_have_value("claude")
        expect(w.page.get_by_label("Where it works")).to_have_value("folder")
        w.wait(2)
        assert started(m) == before, "it started one before anybody said so"
        w.page.get_by_role("textbox", name="What should be done").fill("Water the beds")
        w.button("Start").dblclick()
        expect(w.page).to_have_url(re.compile("/t/"))
        expect(w.conversation).to_contain_text("Reply to Water the beds")
        expect(w.conversation).not_to_contain_text("Fix the till")
        w.wait(3)
        expect(w.thread("Water the beds")).to_have_count(1)
        w.open("Fix the till")
        expect(w.conversation).to_contain_text("Reply to Fix the till")
        expect(w.conversation).not_to_contain_text("Water the beds")
    assert started(m) == before + 1 and m.words(pane) == ["Fix the till"], (started(m) - before, m.words(pane))


def a_fork_says_where_it_works(browser: Browser, m: Mallee) -> None:
    """Both then work in one folder, which is said before the press. Without a task there is no fork. Pressed twice in a hurry
    it gives one helper, which has the words, and the thread itself hears nothing."""
    pane = claude(m, "Fix the till")
    before = started(m)
    with window(browser, m) as w:
        w.open("Fix the till")
        expect(w.conversation).to_contain_text("Reply to Fix the till")
        old = w.page.url
        opened(w)
        expect(row(w, "Fork to a helper")).to_contain_text("Write its task in the message box first")
        expect(row(w, "Fork to a helper")).to_have_attribute("aria-disabled", "true")
        w.page.keyboard.press("Escape")
        w.box.fill("Count the bags")
        opened(w)
        expect(row(w, "Fork to a helper")).to_contain_text("same folder")
        row(w, "Fork to a helper").dblclick()
        w.until("no helper was started", lambda: started(m) > before)
        w.until("the helper's thread was not opened", lambda: w.page.url != old)
        expect(w.conversation).to_contain_text("Count the bags")
        w.wait(4)
        w.page.goto(old)
        expect(w.conversation).to_contain_text("Reply to Fix the till")
        expect(w.box).to_have_value("")
    assert started(m) == before + 1 and m.words(pane) == ["Fix the till"], (started(m) - before, m.words(pane))


def the_terminal_hears_of_it(browser: Browser, m: Mallee) -> None:
    """Open in both: switched in the browser, the terminal says so and follows."""
    pane = claude(m, "Fix the till")
    t = tui_terminal.Terminal(m.home, cwd=m.repo)
    t.expect(tui_terminal.READY)
    t.click("main checkout")
    t.click("Fix the till")
    t.expect("Reply to Fix the till")
    with window(browser, m) as w:
        w.open("Fix the till")
        chosen(w, "sonnet")
        press(w).click()
        w.until("it was not switched", lambda: switches(m, pane))
        said = " ".join(t.expect("claude was switched to sonnet").split())
        assert re.search("claude was switched to sonnet( · high)? in the browser", said), said
        w.wait(2)
    assert switches(m, pane) == ["/model sonnet"], m.words(pane)


def two_windows_name_the_last_one(browser: Browser, m: Mallee) -> None:
    """Only one window follows a thread. The one that takes it over names the model the other switched to, and goes on from there.
    (That an old choice is refused is shown without a page, where its moment is sure.)"""
    pane = claude(m, "Fix the till")
    with window(browser, m) as first, window(browser, m) as second:
        first.open("Fix the till")
        chosen(first, "sonnet")
        press(first).click()
        first.until("it was not switched", lambda: switches(m, pane) == ["/model sonnet"])
        expect(runs(first)).to_contain_text(named("sonnet"))
        first.wait(3)   # (taken over in the very moment of a switch, a window can still name the model before: told to its author)
        second.open("Fix the till")
        second.button("Use it here").click()
        expect(runs(second)).to_contain_text(named("sonnet"))
        chosen(second, "haiku")
        press(second).click()
        second.until("it was not switched again", lambda: switches(m, pane) == ["/model sonnet", "/model haiku"])
        expect(runs(second)).to_contain_text(named("haiku"))
        second.wait(3)
        first.button("Use it here").click()
        expect(runs(first)).to_contain_text(named("haiku"))
        first.wait(2)
    assert switches(m, pane) == ["/model sonnet", "/model haiku"], m.words(pane)


# ---- the page alone

TILL, PATHS = "/t/till", "/t/paths"   # at work, at rest


def shop(s: Server) -> Server: return Server(s.host, lambda: "?sample=shop")


def keys(browser: Browser) -> None:
    """Without a mouse: Ctrl-P, the arrows through field, rows and choices, Enter. Nothing is switched before that, and a
    second Enter, held down, does nothing to what stands in the box."""
    with sample() as s, window(browser, shop(s), TILL) as w:
        w.box.fill("Also count the bags")
        press_key = w.page.keyboard.press
        opened(w)
        expect(find(w)).to_be_focused()
        press_key("ArrowDown")
        expect(row(w, "Stop")).to_be_focused()
        press_key("ArrowDown")
        expect(row(w, "Compact")).to_be_focused()
        for _ in range(2): press_key("ArrowUp")
        expect(find(w)).to_be_focused()
        choice(w, "opus").focus()
        press_key("ArrowRight")
        expect(choice(w, "sonnet")).to_be_checked()
        press_key("ArrowLeft")
        expect(choice(w, "opus")).to_be_checked()
        press_key("ArrowRight")
        expect(waiting(w)).to_have_count(0)
        w.page.keyboard.down("Enter")
        w.page.keyboard.down("Enter")   # (held down)
        w.page.keyboard.up("Enter")
        expect(panel(w)).to_have_count(0)
        expect(waiting(w)).to_contain_text(named("sonnet"))
        expect(runs(w)).to_contain_text(named("opus"))
        expect(w.box).to_be_focused()
        expect(w.box).to_have_value("Also count the bags")
        w.button("Take it back").click()
        expect(waiting(w)).to_have_count(0)


def looks(browser: Browser) -> None:
    """Dark and light, wide, at 200 % and 390, over a half written message: nothing wider than its window, all of the panel in
    it, and Switch in sight or a scroll away. On a phone, which has no Ctrl-P, a sheet from below with room for a finger."""
    wrong: list[str] = []
    themes: tuple[Theme, ...] = ("dark", "light")
    with sample() as s:
        for theme in themes:
            for size in (WIDE, ZOOMED, PHONE):
                for path in (TILL, PATHS):
                    with window(browser, shop(s), path, size, theme, still=True) as w:
                        name = f"switch-{path[3:]}-{theme}-{size[0]}"
                        w.box.fill("Also count the bags")
                        runs(w).click()
                        choose(w, "sonnet")
                        press(w).scroll_into_view_if_needed()
                        w.wait(.4)
                        expect(press(w)).to_be_in_viewport(ratio=1)
                        w.picture(name)
                        box = panel(w).bounding_box()
                        assert box
                        if w.page.evaluate("document.documentElement.scrollWidth > innerWidth"): wrong.append(f"{name}: wider than its window")
                        if panel(w).evaluate("e => e.scrollWidth > e.clientWidth"): wrong.append(f"{name}: wider than the panel")
                        if box["x"] < 0 or box["y"] < 0 or box["x"] + box["width"] > size[0] + 1 or box["y"] + box["height"] > size[1] + 1: wrong.append(f"{name}: not all in the window, {box}")
                        if size != WIDE and (abs(box["y"] + box["height"] - size[1]) > 1 or box["width"] < size[0] - 1): wrong.append(f"{name}: no sheet from below, {box}")
                        small = panel(w).locator("label, button").evaluate_all("(all, least) => all.filter((e) => e.offsetHeight && e.offsetHeight < least).map((e) => e.textContent + ' ' + e.offsetHeight)", 40 if size == PHONE else 24)
                        if small: wrong.append(f"{name}: too small to hit: {small}")
                        press(w).click()
                        expect(panel(w)).to_have_count(0)
                        w.wait(.3)
                        w.picture(name + "-pressed")
                        if w.page.evaluate("document.documentElement.scrollWidth > innerWidth"): wrong.append(f"{name}: wider than its window, once pressed")
    assert not wrong, "\n".join(wrong)


def marked_in_terminal(browser: Browser, m: Mallee) -> None:
    pair = [claude(m, words) for words in ("Fix the till", "Count pears")]
    t = tui_terminal.Terminal(m.home, cwd=m.repo)
    t.expect("main checkout")
    t.keys("C-q", "e", "Down", "Down", "Right")
    t.expect("Count pears")
    t.keys("Down", "m", "Down", "m")
    t.expect("2 marked")
    t.keys("C-p")
    t.expect("Esc back")
    t.keys("-l", "sonnet")
    t.expect("Switch 2 marked agents to claude · sonnet")
    t.keys("Enter")
    until("both selected agents switched once", lambda: all(switches(m, p) == ["/model sonnet"] for p in pair))


def marked_in_browser(browser: Browser, m: Mallee) -> None:
    pair = [claude(m, words) for words in ("Fix the till", "Count pears")]
    with window(browser, m) as w:
        w.open("Fix the till")
        w.page.get_by_role("button", name="Switch models…").click()
        for i in range(2):
            w.page.locator(".side input[type=checkbox]").nth(i).check()
        w.page.keyboard.press("Control+p")
        choice(w, "sonnet").click()
        press(w).click()
        w.page.locator(".side [role=status] p").nth(1).wait_for()
        assert all(switches(m, p) == ["/model sonnet"] for p in pair)


def helper_limit_stream(browser: Browser, m: Mallee) -> None:
    def run(*args: str) -> str:
        return subprocess.check_output([tui_terminal.BIN, "sub", *args], cwd=m.repo, env=m.env, text=True, timeout=45)

    switching(m, "codex")
    (m.home / "bin/claude").write_text("""#!/usr/bin/env python3
import json, sys, time
from pathlib import Path
home = Path.home()
for line in sys.stdin:
    words = json.loads(line)["message"]["content"]
    (home / words).touch()
    if words == "first":
        while not (home / "finish").exists(): time.sleep(.1)
        print(json.dumps({"type":"result","result":"Done"}), flush=True)
    else: sys.exit(1)
""")
    run("limit", "1")
    run("start", "claude", "--headless", "--name", "first", "first")
    until("no headless task", lambda: (m.home / "first").exists())
    assert "queued" in run("start", "claude", "--headless", "--name", "second", "second")
    assert "queued" in run("start", "codex", "--name", "third", "ask about fruit")
    assert not (m.home / "second").exists() and not any(got(m, "codex").values())
    (m.home / "finish").touch()
    until("a completed turn held the slot", lambda: (m.home / "second").exists(), 30)
    until("a failed helper held the slot", lambda: any(got(m, "codex").values()), 30)
    assert "queued" in run("start", "codex", "--name", "fourth", "Count fruit")
    assert "asks" in run("list")
    assert sum(map(len, got(m, "codex").values())) == 1
    assert "queued" in run("wait", "fourth", "--timeout", "1")
    subprocess.check_output([tui_terminal.BIN, "stop"], cwd=m.repo, env=m.env, text=True, timeout=45)
    assert sum(map(len, got(m, "codex").values())) == 1
    assert json.loads(run("list", "--json")) == []


def helper_limit(browser: Browser, m: Mallee) -> None:
    from concurrent.futures import ThreadPoolExecutor
    switching(m, "codex")

    def run(*args: str) -> str:
        return subprocess.check_output([tui_terminal.BIN, *args], cwd=m.repo, env=m.env, text=True, timeout=60)

    def start(name: str) -> str:
        return run("sub", "start", "codex", "--name", name, "Count " + name)

    def queued() -> list[str]:
        return [p["name"] for p in json.loads(run("sub", "list", "--json")) if p["phase"] == "queued"]

    def sent() -> list[str]:
        return [word for lines in got(m, "codex").values() for word in lines]

    assert "off" in run("sub", "limit")
    run("sub", "limit", "4")
    names = ["one", "two", "three", "four", "five", "six"]
    with ThreadPoolExecutor(6) as pool:
        results = list(pool.map(start, names))
    waiting = [name for name, result in zip(names, results) if "queued" in result]
    assert len(waiting) == 2 and sorted(waiting) == sorted(queued()), (results, queued())
    assert sorted(sent()) == sorted("Count " + n for n in names if n not in waiting), sent()
    assert "queued" in run("sub", "list")
    run("sub", "stop", waiting[0])
    assert queued() == waiting[1:]
    assert "queued" in start("seven")
    active = [n for n in names if n not in waiting]
    run("sub", "stop", active[0])
    until("oldest remaining helper did not start", lambda: len(sent()) >= 5, 30)
    assert "Count " + waiting[1] in sent() and queued() == ["seven"], (sent(), queued())
    run("stop", "--work")
    run("sub", "stop", active[1])
    time.sleep(4)
    assert len(sent()) == 5 and queued() == ["seven"], (sent(), queued())
    run("lift")
    until("queued work did not resume", lambda: "Count seven" in sent(), 30)
    assert len(sent()) == 6 and not queued(), (sent(), queued())
    run("sub", "limit", "off")


def codex_speed(browser: Browser, m: Mallee) -> None:
    switching(m, "codex")
    start = [tui_terminal.BIN, "sub", "start"]
    for args in (["claude", "--fast"], ["codex,claude", "--no-fast"], ["codex", "--fast", "--no-fast"]):
        result = subprocess.run([*start, *args, "Check till"], cwd=m.repo, env=m.env, capture_output=True, text=True)
        assert result.returncode and "--fast" in result.stderr, result
    for name, flags, tier in [("quick", ["--fast"], "priority"), ("steady", ["--no-fast"], "default"), ("usual", [], "")]:
        subprocess.check_output([*start, "codex", "--name", name, *flags, "Check till"], cwd=m.repo, env=m.env)
        args = launched(m)[-1][2]
        assert re.findall(r"-c service_tier=(\w+)", args) == ([tier] if tier else []), args
    assert len(launched(m)) == 3


def fresh_cli(browser: Browser, m: Mallee) -> None:
    old = m.agent("Fix the till", "obsolete discussion", "Test receipts", model="opus", parent="-", name="till")
    switching(m, "claude")
    time.sleep(3.2)
    cmd = [tui_terminal.BIN, "sub", "model", "claude:sonnet", "till", "--fresh", "--json"]
    tmux(m, "set", "-pt", old, "@mallee_pending", "Check change")
    assert "undelivered task" in subprocess.check_output(cmd, cwd=m.repo, env=m.env, text=True)
    tmux(m, "set", "-put", old, "@mallee_pending")
    result = subprocess.check_output(cmd, cwd=m.repo, env=m.env, text=True)
    assert old not in panes(m), result
    original = json.loads((m.home / "started").read_text())
    replacement, = launched(m)
    assert original[0] != replacement[1] and "--resume" not in replacement[2] and "sonnet" in replacement[2], replacement
    log = next((m.home / ".claude/projects").glob("*/" + replacement[1] + ".jsonl"))
    requests = [r["message"]["content"] for r in map(json.loads, log.read_text().splitlines()) if r["type"] == "user"]
    assert len(requests) == 1, requests
    text = json.dumps(requests[0])
    assert "Goal: Fix the till" in text and "Test receipts" in text and "Outstanding:" in text, text
    assert "obsolete discussion" not in text and "handoffs/" not in text, text
    assert not list(m.repo.rglob("handoffs/*.md"))


def fresh_waits(browser: Browser, m: Mallee) -> None:
    old = m.agent("work", model="opus", parent="-", name="till")
    switching(m, "codex")
    result = subprocess.check_output([tui_terminal.BIN, "sub", "model", "codex:shop-one", "--fresh", "--all", "--json"],
                                     cwd=m.repo, env=m.env, text=True)
    assert json.loads(result)[0]["result"] == "after this turn" and not starts(m), result
    types(m, old, "finish")
    until("fresh switch stayed pending", lambda: old not in panes(m), 45)
    (words,) = got(m, "codex").values()
    assert "Progress: Finished" in words and "Goal: work" in words, words
    assert not list(m.repo.rglob("handoffs/*.md"))


def fresh_now(browser: Browser, m: Mallee) -> None:
    # This stand-in stops on Escape. Claude also takes Ctrl+C, which sub model sends.
    program = m.home / "bin/claude"
    program.write_text(changed(program.read_text(), ('os.read(0, 4096)):', r'os.read(0, 4096).replace(b"\x03", b"\033")):')))
    old = m.agent("work", model="opus", parent="-", name="till")
    switching(m, "claude")
    result = subprocess.check_output([tui_terminal.BIN, "sub", "model", "claude:sonnet", "till", "--fresh", "--now", "--json"],
                                     cwd=m.repo, env=m.env, text=True)
    until("interrupted helper was not replaced: " + result, lambda: old not in panes(m), 30)
    (words,) = got(m, "claude").values()
    assert words.count("Goal: work") == 1 and not any("Your turn was cut off" in line for line in words), words


def fresh_failure(browser: Browser, m: Mallee) -> None:
    old = m.agent("Fix the till", model="opus", parent="-", name="till")
    switching(m, "codex")
    fails(m, "codex")
    time.sleep(3.2)
    result = subprocess.check_output([tui_terminal.BIN, "sub", "model", "codex:shop-one", "till", "--fresh", "--json"],
                                     cwd=m.repo, env=m.env, text=True)
    assert json.loads(result)[0]["result"] == "not changed" and starts(m), (result, starts(m))
    assert old in panes(m) and m.words(old) == ["Fix the till"]
    subprocess.check_output([tui_terminal.BIN, "sub", "ask", "till", "Continue"], cwd=m.repo, env=m.env)
    until("original helper could not continue", lambda: m.words(old) == ["Fix the till", "Continue"])


def bulk_cli(browser: Browser, m: Mallee) -> None:
    lead = claude(m, "Check the shop")
    other = m.agent("Count pears", model="opus", parent=lead, name="pears")
    mine = m.agent("Fix till", model="opus", parent="-", name="till")
    for model, selector in [("sonnet", ["--from", "claude:opus"]), ("haiku", ["--all"])]:
        time.sleep(3.2)  # Mallee treats a just-sent message as work for three seconds.
        result = subprocess.check_output([tui_terminal.BIN, "sub", "model", f"claude:{model}", *selector, "--json"],
                                         cwd=m.repo, env=m.env, text=True)
        assert [(r["name"], r["result"]) for r in json.loads(result)] == [("till", "changed")], result
    assert switches(m, mine) == ["/model sonnet", "/model haiku"]
    assert not switches(m, other) and not switches(m, lead)


SCENES = (fresh_cli, fresh_waits, fresh_now, fresh_failure, helper_limit_stream, helper_limit, codex_speed, bulk_cli, marked_in_terminal, marked_in_browser, opens_over_the_words, by_keys_alone, switches_at_rest, waits_before_the_messages, one_waits_and_is_taken_back, not_while_it_asks,
          not_over_words_in_its_own_box, waits_on_over_words_in_its_own_box, after_a_stop_it_goes_and_no_message_does, never_is_never, started_again_it_asks_as_before,
          the_old_one_stays_where_the_new_one_fails, handed_over_with_the_message, a_hand_over_that_fails_gives_the_words_back,
          another_agent_not_while_it_works, to_one_that_never_asks_takes_a_second_yes, new_thread_gets_models_late, a_new_conversation_keeps_the_old_one,
          a_fork_says_where_it_works, the_terminal_hears_of_it, two_windows_name_the_last_one)
ALONE = (keys, looks)


def real(scene: Callable[[Browser, Mallee], None]) -> Callable[[Browser], None]:
    def play(browser: Browser, m: Mallee) -> None:
        takes_model(m)
        (m.home / "hooked").touch()   # (codex and pi tell how they are, as with mallee's hooks)
        sign_in(m)   # (else the panel offers no claude)
        scene(browser, m)
    return with_mallee(play)

if __name__ == "__main__": main({s.__name__: s for s in ALONE} if sys.argv[1] == "sample" else {s.__name__: real(s) for s in SCENES})
