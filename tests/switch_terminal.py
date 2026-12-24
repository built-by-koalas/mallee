"""Switching an agent's model in mallee's terminal, with the browser open on the same thread: no turn is cut off, there is one agent
on the conversation, its mode is as before, and every message and every word in the box is there once.
Scripted agents (web_long's stand-in): python3 tests/switch_terminal.py <mallee> --browser=chromium [scene …]"""
import json
import re
import subprocess
import time
from contextlib import nullcontext
from typing import Callable

from playwright.sync_api import Browser

from phone_home import PICKER, mux
import tui_terminal
from tui_terminal import Terminal, ends_cleanly
import web_beside
from web_harness import Mallee, Window, main, window
import web_long
from web_long import begins_in_terminal, got, once, right_of
from web_pages import with_mallee

RESTARTED, TYPED = ("agy", "grok", "opencode"), ("claude", "codex", "pi")
# each mode as the agent's own screen names it (crates/driver/src/live.rs); the first is the one it has with no flag
MODES = {"claude": ("", "auto", "manual", "accept edits", "plan"), "agy": ("auto", "plan", "ask", "accept-edits"), "grok": ("default", "plan", "auto-review", "always-approve"), "opencode": ("build", "plan")}
CLAUDE_SAYS = {"": "? for shortcuts", "auto": "⏵⏵ auto mode on (shift+tab to cycle)", "manual": "⏵⏵ manual mode on (shift+tab to cycle)",
               "accept edits": "⏵⏵ accept edits on (shift+tab to cycle)", "plan": "⏸ plan mode on (shift+tab to cycle)"}


def changed(text: str, *pairs: tuple[str, str]) -> str:
    for old, new in pairs:
        assert text.count(old) == 1, f"web_long's stand-in has {text.count(old)} of {old!r}"
        text = text.replace(old, new)
    return text


# The stand-in, that besides: takes a mode by its flags and by shift+tab and shows it where the real one does; takes a typed /model
# (kept in "typed", no message); says in "launched" how it was begun; and ends at once with "fails", when it takes up a conversation.
SWITCHED = changed(web_long.PLAIN,
    ("#!/usr/bin/env python3\n", "#!/usr/bin/env python3\n" + PICKER),
    # ("named": each reply names the model that made it, as every real agent's transcript does)
    ('        was["info"]["time"].update(', '''        if role != "user" and (home / "named").exists(): was["messages"][-1].update(model=dict(providerID="shop", id="zero"), tokens={})
        was["info"]["time"].update('''),
    ('    write(log, "".join(', '''    if role != "user" and (home / "named").exists():
        if agent in ("claude", "pi"): rows[-1]["message"].update(model="shop-zero", usage={})
        if agent == "agy": rows[-1].update(model="shop-zero", output_tokens=1)
        if agent == "codex": rows = [*rows[:-1], dict(type="turn_context", timestamp=stamp(), payload=dict(model="shop-zero")), rows[-1], dict(type="event_msg", timestamp=stamp(), payload=dict(type="token_count", info=dict(last_token_usage={})))]
        if agent == "grok": write(host / "sessions" / cid / "usage.json", json.dumps(dict(turns=[dict(turnNumber=1, primaryModelId="shop-zero", endedAt=stamp())])), "w")
    write(log, "".join('''),
    ('with (home / "begun").open("a") as out:', f'''if sys.argv[1:2] == ["models"] or not os.isatty(0): sys.exit(1)   # (or asked for a recap)
said, config = " ".join(sys.argv[1:]), json.loads(os.environ.get("OPENCODE_CONFIG_CONTENT", "{{}}"))
with (home / "launched").open("a") as out: print(json.dumps([pane, cid, said, config]), file=out)
if old and (home / "fails").exists(): sys.exit("Error: that model is not to be had")
modes = {MODES!r}.get(agent, ("",))
flag = re.search(r"--(?:permission-)?mode[ =]([\\w-]+)", said)
mode = config.get("default_agent") or ("always-approve" if "--always-approve" in said else "ask" if "request-review" in said else flag[1] if flag else modes[0])
mode = dict(grok={{"auto": "auto-review"}}, claude={{"acceptEdits": "accept edits"}}).get(agent, {{}}).get(mode, mode)
with (home / "begun").open("a") as out:'''),
    ('rule, "  ? for shortcuts"]', f'rule, *["❯ ~/garden main · 42% left"] * (home / "marked").exists(), "  " + {CLAUDE_SAYS!r}.get(mode, "")]'),   # ("marked": a status line of the person's own)
    # at its limit it asks what to do ("limit"); and at work a tool of its can print such words ("prints")
    ('return QUESTION[agent]', 'return LIMIT if limit else QUESTION[agent]'),
    ('def drawn():', '''LIMIT = ["⏺ You've hit your session limit · resets 1am", "", rule, " What do you want to do?", "", " ❯ 1. Stop and wait for limit to reset", "   2. Upgrade your plan", "", " Enter to confirm · Esc to cancel"]
def drawn():'''),
    ('            asks()\n            tell(state="asks", permission=f"p{time.time_ns()}")', '''            limit = "limit" in now
            if limit: tell(state="failed")
            else:
                asks()
                tell(state="asks", permission=f"p{time.time_ns()}")
        elif "prints" in now: shown = [*shown, "⏺ Bash(cat shop.log)", "  ⎿  You've hit your session limit · limit reached"]'''),
    ('"        auto · Gemini 4 Neon · low"', '"        " + (mode + " · ") * (mode != "ask") + "Gemini 4 Neon · low"'),
    ('" Grok 4.7 (high) ─╯"', '" Grok 4.7 (high)" + (" · " + mode) * (mode != "default") + " ─╯"'),
    # (in Plan mallee puts a paragraph under a message; the real box shows each line with its edge)
    ('def draw():\n    global last\n', 'def draw():\n    global last\n    wide = [row for line in box.split("\\r") for row in textwrap.wrap(line, 55 if agent == "grok" else 75, drop_whitespace=False) or [""]]\n    lines = lambda mark: [(" " * len(mark) if i and "┃" not in mark else mark) + row for i, row in enumerate(wide)]\n'),
    ('[rule, "❯ " + box, rule,', '[rule, *lines("❯ "), rule,'), ('[rule, "› " + box, rule,', '[rule, *lines("› "), rule,'), ('[rule, "> " + box, rule,', '[rule, *lines("> "), rule,'), ('[rule, box, rule, "0.0%', '[rule, *lines(""), rule, "0.0%'),
    ('"  │ ❯ " + box.ljust(57) + "│",', '*("  │ " + row.ljust(59) + "│" for row in lines("❯ ")),'),
    ('"opencode": ([], ["  ┃  " + box,', '"opencode": ([], [*lines("  ┃  "),'),
    ('asking = "ask" in now and', 'asking = "ask" in now.split("\\r")[0] and'),
    ('"opencode": "  ┃  "}[agent] + now]', '"opencode": "  ┃  "}[agent] + now.split("\\r")[0]]'),
    ("import json, os, re, select, subprocess, sys, time, tty\n", "import json, os, re, select, subprocess, sys, textwrap, time, tty\n"),
    ('"  ┃  Build · Kimi K3.1 Pro OpenCode Go"', '"  ┃  " + mode.capitalize() + " · Kimi K3.1 Pro OpenCode Go"'),
    ('        elif part.startswith("\\033"): pass\n', '''        elif part == "\\033[Z": mode = modes[(modes.index(mode) + 1) % len(modes)]
        elif part.startswith("\\033"): pass
'''),
    ('            if words:\n', '''            if agent == "claude" and words == "/model": words = pick_model()
            if words.startswith(("/model", "/effort", "/thinking")): write(home / "typed", json.dumps([pane, words]) + "\\n")
            elif words:
'''))


def shops(agent: str) -> tuple[str, str]:
    """Two models that it lists: mallee switches to no other. claude's are the names that mallee knows itself."""
    return ("haiku", "sonnet") if agent == "claude" else ("shop-one", "shop-two")


def lists(m: Mallee, agent: str) -> None:
    """Its list, where mallee keeps it (codex: where codex does)."""
    file, listed = m.home / f".cache/mallee/driver/models-{agent}.json", json.dumps([{"id": one, "label": one} for one in shops(agent)])
    if agent == "codex":
        file, listed = m.home / ".codex/models_cache.json", json.dumps({"models": [dict(slug=one, display_name=one, visibility="list", priority=n) for n, one in enumerate(shops(agent))]})
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_text(listed)


def switching(m: Mallee, agent: str) -> None:
    if agent != "claude": lists(m, agent)
    program = m.home / "bin" / agent
    if program.is_symlink(): program.unlink()
    program.write_text(SWITCHED)
    program.chmod(0o755)


def launched(m: Mallee) -> list[tuple[str, str, str]]:
    """Its starts: the pane, the conversation, and the words it was begun with, its config among them."""
    return [(pane, cid, said + json.dumps(config)) for pane, cid, said, config in map(json.loads, (m.home / "launched").read_text().splitlines())]


def typed(m: Mallee) -> list[str]:
    file = m.home / "typed"
    return [json.loads(row)[1] for row in file.read_text().splitlines()] if file.exists() else []


def panes(m: Mallee) -> list[str]: return str(mux(m.home, "list-panes", "-a", "-F", "#{pane_id}")).split()


def screen(m: Mallee, pane: str) -> str: return str(mux(m.home, "capture-pane", "-pt", pane))


def shows_mode(agent: str, mode: str, shown: str) -> bool:
    if agent == "opencode": return f"┃  {mode.capitalize()} · " in shown
    if agent == "claude": return CLAUDE_SAYS[mode] in shown
    if agent == "agy": return "  Gemini 4 Neon · low" in shown if mode == "ask" else f"  {mode} · Gemini 4 Neon · low" in shown
    return "(high) ─╯" in shown if mode == "default" else f"(high) · {mode} ─╯" in shown


def put_in(m: Mallee, agent: str, pane: str, mode: str) -> None:
    """By shift+tab in its own terminal, as a person does it."""
    for _ in MODES[agent]:
        if shows_mode(agent, mode, screen(m, pane)): return
        mux(m.home, "send-keys", "-t", pane, "BTab")
        time.sleep(.8)
    assert shows_mode(agent, mode, screen(m, pane)), f"{agent} never went into {mode}:\n{screen(m, pane)}"


def boxed(t: Terminal) -> str:
    """What stands in mallee's message box."""
    return next((line.split("❯", 1)[1].replace("Enter Send", "").strip() for line in reversed(right_of(t).splitlines()) if "❯" in line), "")


def whole(t: Terminal) -> str: return t.tmux("capture-pane", "-pt", t.target)


def foot(t: Terminal) -> str: return " ".join(whole(t).splitlines()[-1].split("│")[-1].split())


def feet(t: Terminal, seconds: float, until: str = "") -> list[str]:
    """Each thing that mallee says in its last line from now on, for so long, or till one has `until` in it."""
    said: list[str] = []
    end = time.monotonic() + seconds
    while time.monotonic() < end and not (until and said and until in said[-1]):
        if (now := foot(t)) not in said: said.append(now)
        time.sleep(.05)
    return said


def writes(t: Terminal, words: str) -> None:
    t.keys("-l", words)
    web_beside.until(lambda: boxed(t) == words, lambda: whole(t))


def sends(t: Terminal, words: str) -> None:
    writes(t, words)
    t.keys("Enter")


def all_told(m: Mallee, agent: str) -> list[str]:
    """What a person said; not the paragraph that mallee puts under it for an agent in Plan."""
    return [words for said in got(m, agent).values() for words in said if words and not words.startswith("If this asks for a plan")]


def told_just(m: Mallee, agent: str, t: Terminal, all_of_it: list[str]) -> None:
    """All that its panes were ever told is this, in this order: 15 s at most from now, and still so 2 s later."""
    end = time.monotonic() + 15
    while all_told(m, agent) != all_of_it and time.monotonic() < end: time.sleep(.2)
    time.sleep(2)
    assert all_told(m, agent) == all_of_it, f"told {got(m, agent)}, not {all_of_it}\n{whole(t)}"


def rests(m: Mallee, agent: str, pane: str, t: Terminal | None = None) -> None:
    """Its turn is over, and mallee has seen it."""
    working = ("esc interrupt", "esc to cancel", "Ctrl+c:cancel", "Smooshing", "• Working", "Working...")
    web_beside.until(lambda: not any(sign in screen(m, pane) for sign in working), lambda: screen(m, pane))
    time.sleep(3)


def switches(m: Mallee, agent: str, t: Terminal, model: str, how: Callable[[Terminal, str], None] = lambda t, model: sends(t, f"/model {model}")) -> str:
    """At rest, by `/model` or `how`: the one pane that has the conversation then."""
    before, lines = launched(m), typed(m)
    how(t, model)
    return goes_on(m, agent, t, model, before, lines)


def goes_on(m: Mallee, agent: str, t: Terminal, model: str, before: list[tuple[str, str, str]], lines: list[str]) -> str:
    """The switch is carried out: typed, or by a new start in place of the last of `before`. The pane that has the conversation then."""
    if agent in TYPED:
        web_beside.until(lambda: any(model in line for line in typed(m)[len(lines):]), lambda: whole(t))
        time.sleep(2)
        assert launched(m) == before, f"{agent} was started again: {launched(m)}"
        return before[-1][0]
    web_beside.until(lambda: len(launched(m)) > len(before), lambda: whole(t))
    return restarted(m, before, t, model)


def waits(t: Terminal, agent: str) -> bool:
    """mallee says that the switch to the first of its models goes at the turn's end."""
    return re.search(rf"switches to {shops(agent)[0]}\b.{{0,20}} when {agent} is done", " ".join(whole(t).split())) is not None


def offered(screen: str, agent: str, model: str) -> bool:
    """The panel's row in hand names this agent and the whole model. Its last line, which may be cut before "Enter switch", says "with" the
    same one, or a beginning of its name: never another."""
    row = rf"\u203a \S+ {agent} +{re.escape(model)}(?!\S)"
    said = re.findall(r"\bwith (\S+).* Enter switch", screen)
    return re.search(row, screen) is not None and len(said) == 1 and (said[0] == f"{model}." or model.startswith(said[0]))


def in_panel(t: Terminal, agent: str, model: str) -> None:
    """By the panel: Ctrl-P, the model's name, and Enter once it is in hand there and the last line says that the agent goes on with it."""
    t.keys("C-p")
    web_beside.until(lambda: "Esc back" in foot(t), lambda: f"no panel:\n{whole(t)}")
    t.keys("-l", model)
    web_beside.until(lambda: offered(whole(t), agent, model), lambda: f"{model} isn't offered:\n{whole(t)}")
    t.keys("Enter")


def restarted(m: Mallee, before: list[tuple[str, str, str]], t: Terminal, model: str) -> str:
    """There is one start more, on the same conversation with this model, and the pane before it is closed."""
    web_beside.until(lambda: before[-1][0] not in panes(m), lambda: f"the old one was never closed: {launched(m)}\n{whole(t)}")
    time.sleep(2)
    now = launched(m)
    assert len(now) == len(before) + 1 and now[-1][1] == before[-1][1], f"not one start more on its conversation: {now}"
    assert model in now[-1][2], f"it wasn't started with {model}: {now[-1]}"
    assert now[-1][0] in panes(m), f"the new one is gone: {now}"
    return now[-1][0]


def at_work(browser: Browser, m: Mallee, agent: str) -> None:
    """A switch while it works, words in the box, the browser open on the thread. It waits, and says so: the turn goes on to its end, and
    then the switch goes by itself; the words stay. At rest it goes at once, also with words in the box (by the panel, Ctrl-P). The mode
    is kept each time. What is sent then, from both, arrives once."""
    m.agent("Count the pears")
    switching(m, agent)
    one, two = shops(agent)
    t = begins_in_terminal(m, agent, "Paint the gate", stay=True)
    first = launched(m)[0]
    pane = first[0]
    mode = "plan" if agent in RESTARTED else ""
    if mode: put_in(m, agent, pane, mode)
    time.sleep(2)
    with window(browser, m) as w:
        w.thread("Paint the gate").click()
        sends(t, f"/model {shops(agent)[0]}")
        time.sleep(3)
        assert waits(t, agent), f"not said that it waits:\n{whole(t)}"
        assert typed(m) == [], f"typed in the middle of its turn: {typed(m)}"
        assert launched(m) == [first] and pane in panes(m), f"its turn was cut off: {launched(m)}, open {panes(m)}"
        assert "/model" not in boxed(t), f"the command still stands in the box: {boxed(t)!r}"   # (empty, the box shows a hint)
        writes(t, "And the fence")
        t.keys("C-p")   # (the panel comes over the words, and goes)
        web_beside.until(lambda: "Esc back" in foot(t), lambda: f"no panel:\n{whole(t)}")
        t.keys("C-p")
        time.sleep(1.5)
        assert boxed(t) == "And the fence", f"Ctrl-P took the words: {boxed(t)!r}\n{whole(t)}"
        (m.home / "go").touch()
        web_beside.until(lambda: "Done with it." in right_of(t), lambda: f"its turn never came to its end:\n{whole(t)}")
        pane = goes_on(m, agent, t, shops(agent)[0], [first], [])
        if mode: assert shows_mode(agent, mode, screen(m, pane)), f"{mode} is lost by the switch that waited: {launched(m)[-1]}\n{screen(m, pane)}"
        assert boxed(t) == "And the fence", f"the switch that waited took the words: {boxed(t)!r}\n{whole(t)}"
        t.keys("Enter")  # (right after the switch: what does the screen say of it?)
        for after in (.1, .4, 1.5):
            time.sleep(after)
            print(f"SCREEN {after} s on:\n{whole(t)}", flush=True)
        t.keys("Enter")
        told_just(m, agent, t, ["Paint the gate", "And the fence"])
        rests(m, agent, pane, t)
        pane = switches(m, agent, t, two)
        if mode: assert shows_mode(agent, mode, screen(m, pane)), f"{mode} is lost with {two}: {launched(m)[-1]}\n{screen(m, pane)}"
        writes(t, "Mow the lawn")
        pane = switches(m, agent, t, one, lambda t, model: in_panel(t, agent, model))
        if mode: assert shows_mode(agent, mode, screen(m, pane)), f"{mode} is lost by the panel: {launched(m)[-1]}"
        assert boxed(t) == "Mow the lawn", f"the switch took the words: {boxed(t)!r}\n{whole(t)}"
        t.keys("Enter")
        told_just(m, agent, t, ["Paint the gate", "And the fence", "Mow the lawn"])
        rests(m, agent, pane, t)
        w.box.fill("Water the beds")
        w.box.press("Enter")
        told_just(m, agent, t, ["Paint the gate", "And the fence", "Mow the lawn", "Water the beds"])
        assert "Water the beds" in got(m, agent)[pane], f"not to the one that runs, {pane}: {got(m, agent)}"
        assert len({cid for _, cid, _ in launched(m)}) == 1, launched(m)
        if agent in RESTARTED: assert typed(m) == [], f"typed into {agent}, that is started again for a model: {typed(m)}"


def mode_kept(browser: Browser, m: Mallee, agent: str) -> None:
    """At rest, in each of its modes: started again, it is in that mode still."""
    m.agent("Count the pears")
    switching(m, agent)
    t = begins_in_terminal(m, agent, "Paint the gate, quick", stay=True)
    pane = launched(m)[0][0]
    rests(m, agent, pane, t)
    lost = []
    for i, mode in enumerate(MODES[agent]):
        put_in(m, agent, pane, mode)
        time.sleep(1.5)
        pane = switches(m, agent, t, shops(agent)[i % 2])
        # (its first is also what it has with no flag, here; a real one can have another by its settings: the flag has to be there)
        said = {("agy", "auto"): "--mode auto", ("grok", "default"): "--permission-mode default"}.get((agent, mode), "")
        kept = shows_mode(agent, mode, screen(m, pane)) and said in launched(m)[-1][2]
        print(f"      {mode}: {'kept' if kept else 'LOST'}, begun with {launched(m)[-1][2]}", flush=True)
        if not kept: lost.append(mode)
    assert not lost, f"{agent} didn't come back in {lost}"


def resumed(browser: Browser, m: Mallee, agent: str) -> None:
    """A model chosen for a thread stays with it when its pane is gone and no mallee is open: `mallee thread resume` starts it on that one,
    unless another is named. (issue #207)"""
    m.agent("Count the pears")
    switching(m, agent)
    (m.home / "named").touch()
    t = begins_in_terminal(m, agent, "Paint the gate, quick", stay=True)
    rests(m, agent, launched(m)[0][0], t)
    one, two = shops(agent)
    pane = switches(m, agent, t, one)
    rests(m, agent, pane, t)
    t.tmux("kill-session", "-t", t.target)
    for more, model in (((), one), (("--model", two), two)):
        before = launched(m)
        mux(m.home, "kill-pane", "-t", pane)
        done = subprocess.run([tui_terminal.BIN, "thread", "resume", before[-1][1], *more], cwd=m.repo, env=m.env, capture_output=True, text=True, timeout=90)
        now = launched(m)
        assert len(now) == len(before) + 1 and now[-1][1] == before[-1][1], f"not one start more on its conversation: {done}, {now}"
        print(f"      resume {' '.join(more)}: begun with {now[-1][2][:200]}", flush=True)
        other = two if model == one else one
        assert model in now[-1][2] and other not in now[-1][2], f"{model} was chosen, and it was begun with {now[-1][2]}; mallee said {done}"
        assert not done.returncode and now[-1][0] in panes(m), f"it didn't come up: {done}, open {panes(m)}"
        pane = now[-1][0]


def start_fails(browser: Browser, m: Mallee, agent: str) -> None:
    """The new one ends as it starts: the old one is kept with its conversation, and it is never said to be on the new model."""
    m.agent("Count the pears")
    switching(m, agent)
    t = begins_in_terminal(m, agent, "Paint the gate, quick", stay=True)
    rests(m, agent, launched(m)[0][0], t)
    pane, before = switches(m, agent, t, shops(agent)[0]), launched(m)
    (m.home / "fails").touch()
    sends(t, "/model shop-two")
    said = feet(t, 15)
    print("      says:", *said, sep="\n        ", flush=True)
    assert len(launched(m)) > len(before), "it was never started again: this shows nothing"
    assert pane in panes(m), f"the old one was closed: {launched(m)}, open {panes(m)}"
    assert any("ended as it started" in one for one in said), f"nobody is told that it failed: {said}"
    false = [one for one in said if "is on shop-two" in one or f"{agent} · shop-two" in one]
    assert not false, f"named by a model it never ran on: {false}"
    # (the row over the box that says it wasn't switched names it, and rightly)
    refused = "not switched to shop-two: it couldn't be started with it"
    above = "\n".join(right_of(t).splitlines()[:-1])
    assert above.count(refused) == 1, f"not said over the box, once, that it failed:\n{above}"
    above = above.replace(refused, "")
    assert "shop-two" not in above, f"its turn is named by a model it never ran on:\n{above}"
    (m.home / "fails").unlink()
    sends(t, "And the fence, quick")
    told_just(m, agent, t, ["Paint the gate, quick", "And the fence, quick"])
    web_beside.until(lambda: f"{agent} · shop-one" in foot(t), lambda: f"not named by the model it runs on: {foot(t)}")
    assert "And the fence, quick" in got(m, agent)[pane], f"not to the old one: {got(m, agent)}"


def while_it_asks(browser: Browser, m: Mallee, agent: str) -> None:
    """A question stands: Ctrl-P opens no panel and says why, and neither answers it nor closes the agent."""
    m.agent("Count the pears")
    switching(m, agent)
    t = begins_in_terminal(m, agent, "Paint the gate, quick", stay=True)
    rests(m, agent, launched(m)[0][0], t)
    for model in shops(agent): pane = switches(m, agent, t, model)
    sends(t, "And the fence, ask")
    t.expect("asks you")
    time.sleep(3)
    before, lines = launched(m), len(typed(m))
    t.keys("C-p")
    said = feet(t, 5)
    print("      says:", said, flush=True)
    assert any("Answer the question first" in one for one in said), f"nobody is told why there is no panel: {said}"
    assert not (m.home / "keys").exists(), f"the switch went into its question: {(m.home / 'keys').read_text()}"
    print("      the box:", repr(boxed(t)), flush=True)
    t.keys("1")   # (and once it is answered, nothing comes after)
    time.sleep(1)
    if not (m.home / "keys").exists(): t.keys("Enter")
    print("      after it:", feet(t, 5), flush=True)
    assert len((m.home / "keys").read_text().splitlines()) == 1, f"more than its answer: {(m.home / 'keys').read_text()}"
    assert len(typed(m)) == lines, f"the switch was typed all the same: {typed(m)[lines:]}"
    assert launched(m) == before and pane in panes(m), f"closed while it asks: {launched(m)}, open {panes(m)}"


def another_at_work(browser: Browser, m: Mallee, agent: str) -> None:
    """At work, words in the box, another agent is chosen in the panel: "Stop claude first.", and Enter does nothing. That never waits, as
    a new model does: nothing is closed or started, not after the turn either, and the words stay."""
    other = "opencode" if agent == "codex" else "codex"
    m.agent("Count the pears")
    for one in (agent, other): switching(m, one)
    t = begins_in_terminal(m, agent, "Paint the gate", stay=True)
    [first] = launched(m)
    time.sleep(2)
    writes(t, "And the fence")
    t.keys("C-p")
    web_beside.until(lambda: "Esc back" in foot(t), lambda: f"no panel:\n{whole(t)}")
    t.keys("-l", f"{other} {shops(other)[0]}")
    web_beside.until(lambda: f"Stop {agent} first." in whole(t), lambda: f"not said why not:\n{whole(t)}")
    t.keys("Enter")
    time.sleep(3)
    assert f"Stop {agent} first." in whole(t) and "Esc back" in foot(t), f"Enter did something:\n{whole(t)}"
    def nothing(when: str) -> None:
        label = str(mux(m.home, "show-options", "-pqv", "-t", first[0], "@mallee_switch")).strip()
        assert launched(m) == [first] and first[0] in panes(m), f"{when}: closed, or another started: {launched(m)}, open {panes(m)}"
        assert not label and typed(m) == [], f"{when}: a switch waits, or was typed: {label!r}, {typed(m)}"
    nothing("at work")
    t.keys("C-p")
    web_beside.until(lambda: boxed(t) == "And the fence", lambda: f"the words are gone:\n{whole(t)}")
    (m.home / "go").touch()
    web_beside.until(lambda: "Done with it." in right_of(t), lambda: f"its turn never came to its end:\n{whole(t)}")
    time.sleep(4)   # (one that waited would go now)
    nothing("after its turn")
    assert boxed(t) == "And the fence", f"the words are gone: {boxed(t)!r}\n{whole(t)}"


def quiet_turn(browser: Browser, m: Mallee, agent: str, hooked: bool = False) -> None:
    """A long turn with no news (one command that runs): a message queued in mallee's window waits for its end, and mallee never takes
    the turn for over. 14 s: after 10 without news mallee looks whether it still works."""
    m.agent("Count the pears")
    switching(m, agent)
    if hooked: (m.home / "hooked").touch()
    t = begins_in_terminal(m, agent, "Paint the gate", stay=True)
    pane = launched(m)[0][0]
    writes(t, "And the fence")
    t.keys("M-Enter")
    over, end = "", time.monotonic() + 14
    while time.monotonic() < end:
        assert all_told(m, agent) == ["Paint the gate"], f"told in the middle of its turn: {got(m, agent)}\n{whole(t)}"
        if not over and "Esc stop" not in foot(t): over = foot(t)
        time.sleep(.3)
    state = str(mux(m.home, "show-options", "-pqv", "-t", pane, "@mallee_state")).strip()
    (m.home / "go").touch()
    told_just(m, agent, t, ["Paint the gate", "And the fence"])
    assert not over and (not hooked or state == "busy"), f"taken for over while it worked: its state {state!r}, mallee said {over!r}"


def just_sent(browser: Browser, m: Mallee, agent: str) -> None:
    """A message, and the switch right behind it, before the agent shows that it works: the switch waits and says so, is neither refused nor
    carried out in between, and goes at the end of that message's turn. The message arrives once."""
    m.agent("Count the pears")
    switching(m, agent)
    t = begins_in_terminal(m, agent, "Paint the gate, quick", stay=True)
    before = launched(m)   # (each start stands there, also of one that is given up again)
    pane = before[0][0]
    rests(m, agent, pane, t)
    writes(t, "And the fence")
    t.keys("Enter")
    t.keys("-l", f"/model {shops(agent)[0]}")
    t.keys("Enter")
    said = feet(t, 4)
    print("      says:", said, flush=True)
    assert waits(t, agent), f"it doesn't wait: {said}\n{whole(t)}"
    told_just(m, agent, t, ["Paint the gate, quick", "And the fence"])
    time.sleep(3)
    assert launched(m) == before and pane in panes(m), f"in the middle of the turn: started {launched(m)[1:]}, open {panes(m)}"
    assert typed(m) == [], f"typed in the middle of its turn: {typed(m)}"
    (m.home / "go").touch()
    web_beside.until(lambda: "Done with it." in right_of(t).split("And the fence", 1)[-1], lambda: f"its turn never came to its end:\n{whole(t)}")
    goes_on(m, agent, t, shops(agent)[0], before, [])
    told_just(m, agent, t, ["Paint the gate, quick", "And the fence"])


def half_written(browser: Browser, m: Mallee, agent: str) -> None:
    """Words half written in the agent's OWN box: a switch closes nothing, says so, and they stand there still. Finished, it goes."""
    m.agent("Count the pears")
    switching(m, agent)
    t = begins_in_terminal(m, agent, "Paint the gate, quick", stay=True)
    first = launched(m)[0]
    rests(m, agent, first[0], t)
    mux(m.home, "send-keys", "-t", first[0], "-l", "And the f")
    time.sleep(1.5)
    sends(t, f"/model {shops(agent)[0]}")
    said = feet(t, 5)
    print("      says:", said, flush=True)
    why = f"words may stand in {agent}'s own box"
    assert any(why in one for one in said), f"not said why: {said}"
    assert typed(m) == [], f"typed behind words of the person's: {typed(m)}"
    assert launched(m) == [first] and first[0] in panes(m) and "And the f" in screen(m, first[0]), f"{launched(m)}, open {panes(m)}\n{screen(m, first[0])}"
    mux(m.home, "send-keys", "-t", first[0], "-l", "ence, quick")
    mux(m.home, "send-keys", "-t", first[0], "Enter")
    told_just(m, agent, t, ["Paint the gate, quick", "And the fence, quick"])
    rests(m, agent, first[0], t)
    if agent in RESTARTED: switches(m, agent, t, shops(agent)[0])


def in_page(w: Window, model: str) -> None:
    """By the page's panel: Ctrl-P, the model's name, Enter takes the first row of that name, and its button chooses it."""
    w.box.press("Control+p")
    panel = w.page.get_by_role("dialog", name="Switch")
    panel.get_by_label("Find a model, a command or a thread").fill(model)
    panel.get_by_label("Find a model, a command or a thread").press("Enter")
    panel.get_by_role("button", name=re.compile("^(Switch|Choose)")).click()


def marked(browser: Browser, m: Mallee, by_page: bool) -> None:
    """claude with a status line of the person's own that begins with "❯", as its box does. It is empty: a message goes from the window,
    a model is typed, each once. With words half written in the box: no model behind them. And codex takes the thread over: claude is closed. (b-review)"""
    m.agent("Count the pears")
    switching(m, "claude")
    switching(m, "codex")
    for file in ("hooked", "marked"): (m.home / file).touch()
    (m.home / ".claude.json").write_text("{}")   # (as claude writes it when it first runs: without it the page says "not signed in")
    t = begins_in_terminal(m, "claude", "Paint the gate, quick", stay=True)
    first = launched(m)[0]
    rests(m, "claude", first[0], t)
    assert "❯ ~/garden main" in screen(m, first[0]), screen(m, first[0])
    said = ["Paint the gate, quick", "And the fence, quick"]
    with window(browser, m) if by_page else nullcontext() as w:
        if w:
            w.thread("Paint the gate").click()
            w.until("the thread never opened", lambda: "Done with it." in w.page.locator("body").inner_text())
            time.sleep(1)
        chooses = (lambda model: in_page(w, model)) if w else (lambda model: in_panel(t, "claude", model))
        if w:
            # (KNOWN in 0.4.8, as in 0.4.6: page and phone take that row for a menu's choice. Nothing is typed, and the words are kept. Once a
            # message goes there, this is red: then demand that it arrives once, as from the window)
            w.box.fill("Rake the leaves, quick")
            w.box.press("Enter")
            w.until("the page doesn't say that it wasn't sent", lambda: "Not sent. Finish or clear the draft in Terminal before sending." in w.page.locator("body").inner_text())
            time.sleep(3)
            assert w.button("Try again").count() == 1 and "Rake the leaves, quick" in w.page.locator("body").inner_text(), "the words are gone"
            assert all_told(m, "claude") == said[:1] and "Rake the" not in screen(m, first[0]), f"typed: {got(m, 'claude')}\n{screen(m, first[0])}"
        sends(t, said[-1])
        told_just(m, "claude", t, said)
        rests(m, "claude", first[0], t)
        chooses("haiku")
        web_beside.until(lambda: typed(m) != [], lambda: whole(t))
        time.sleep(3)
        assert len(typed(m)) == 1 and "haiku" in typed(m)[0], f"not typed once: {typed(m)}"
        rests(m, "claude", first[0], t)
        mux(m.home, "send-keys", "-t", first[0], "-l", "Mow the l")
        time.sleep(1.5)
        chooses("sonnet")
        time.sleep(6)
        shown = w.page.locator("body").inner_text() if w else whole(t)
        assert len(typed(m)) == 1 and "Mow the l" in screen(m, first[0]), f"typed behind words of the person's: {typed(m)}\n{screen(m, first[0])}"
        assert "words may stand in claude's own box" in " ".join(shown.split()), f"not said why:\n{shown}"
        said.append("Mow the lawn, quick")
        mux(m.home, "send-keys", "-t", first[0], "-l", "awn, quick")
        mux(m.home, "send-keys", "-t", first[0], "Enter")
        told_just(m, "claude", t, said)
        rests(m, "claude", first[0], t)
    picks(t, "/harness codex")
    taken_over(m, t, "codex", "Water the beds, quick", closes=first[0])


def picks(t: Terminal, command: str) -> None:
    sends(t, command)
    web_beside.until(lambda: "starts with what you say next" in foot(t), lambda: whole(t))


def taken_over(m: Mallee, t: Terminal, to: str, words: str, stays: str = "", closes: str = "") -> tuple[str, str, str]:
    """`words` said to the one picked: it starts, is told them once; and the one before is closed, or stays."""
    before = len(launched(m))
    sends(t, words)
    web_beside.until(lambda: len(launched(m)) > before, lambda: whole(t))
    new = launched(m)[-1]
    web_beside.until(lambda: sum(words in one for said in got(m, to).values() for one in said) == 1, lambda: f"{got(m, to)}\n{whole(t)}")
    if closes: web_beside.until(lambda: closes not in panes(m), lambda: f"{closes} was never closed: {launched(m)}")
    if stays: assert stays in panes(m), f"{stays} was closed: {launched(m)}"
    time.sleep(2)
    assert len(launched(m)) == before + 1, launched(m)
    assert sum(words in one for said in got(m, to).values() for one in said) == 1, got(m, to)
    return new


# who hands over, in which mode, to whom, and what that one has to be started with: never more allowed than the one before
ASKS_OPENCODE = '"resource": "shell:*"'
HANDS = [("claude", "auto", "opencode", ASKS_OPENCODE), ("claude", "auto", "grok", "--permission-mode auto"), ("claude", "plan", "agy", "--mode plan"),
         ("claude", "plan", "opencode", ASKS_OPENCODE), ("claude", "accept edits", "grok", "--permission-mode default"), ("claude", "accept edits", "agy", "--mode accept-edits"),
         ("agy", "ask", "claude", "--permission-mode manual"), ("agy", "ask", "opencode", ASKS_OPENCODE), ("agy", "plan", "codex", "-s read-only"),
         ("grok", "default", "agy", "request-review"), ("grok", "plan", "claude", "--permission-mode plan"), ("grok", "auto-review", "codex", "--approve-for-me"),
         ("opencode", "plan", "grok", "--permission-mode plan"), ("opencode", "plan", "claude", "--permission-mode plan")]


def hands(browser: Browser, m: Mallee, agent: str, mode: str, to: str, flag: str, fork: bool) -> None:
    """Another takes the thread over, or a fork of it: it may do no more than the one before, also after a switch of its model."""
    m.agent("Count the pears")
    switching(m, agent)
    switching(m, to)
    t = begins_in_terminal(m, agent, "Paint the gate, quick", stay=True)
    old = launched(m)[0][0]
    rests(m, agent, old, t)
    put_in(m, agent, old, mode)
    time.sleep(1.5)
    picks(t, f"/{'fork' if fork else 'harness'} {to}")
    new = taken_over(m, t, to, "And the fence, quick", stays=old if fork else "", closes="" if fork else old)
    print(f"      {agent} in {mode} to {to}: {new[2][:300]}", flush=True)
    assert flag in new[2], f"started without {flag}: {new[2]}"
    if to == "opencode": assert "--auto" not in new[2], new[2]
    if (to, mode) == ("opencode", "plan"): assert '"default_agent": "plan"' in new[2], new[2]
    if to in RESTARTED:
        rests(m, to, new[0], t)
        switches(m, to, t, shops(to)[0])
        assert flag in launched(m)[-1][2] and (to != "opencode" or "--auto" not in launched(m)[-1][2]), f"{flag} is lost with another model: {launched(m)[-1][2]}"


def helper_forked(browser: Browser, m: Mallee, agent: str) -> None:
    """Ctrl-F: a helper of the same agent takes a fork; one that asks, or only plans, has a helper that does."""
    m.agent("Count the pears")
    switching(m, agent)
    (m.home / "hooked").touch()   # (claude's thread is known by its hooks alone)
    t = begins_in_terminal(m, agent, "Paint the gate, quick", stay=True)
    old = launched(m)[0][0]
    rests(m, agent, old, t)
    put_in(m, agent, old, "plan")
    time.sleep(1.5)
    t.keys("C-f")
    said = feet(t, 8)
    print("      says:", said, "started:", [row[2][:200] for row in launched(m)[1:]], flush=True)
    assert len(launched(m)) == 2 and old in panes(m), f"{launched(m)}, open {panes(m)}: {said}"
    assert {"claude": "--permission-mode plan", "opencode": '"default_agent": "plan"'}[agent] in launched(m)[1][2], launched(m)[1]


def helper_from_the_panel(browser: Browser, m: Mallee) -> None:
    """A helper that has a helper of its own goes from claude to agy by the panel: the new one is told once, and has its name, its task,
    its lead and that helper; the old one is closed."""
    lead = m.agent("Count the pears")
    switching(m, "claude")
    switching(m, "agy")
    (m.home / "hooked").touch()
    old = m.agent("Paint the gate, quick", parent=lead, name="gate", task="Paint the gate")
    own = m.agent("Sort the nails, quick", parent=old, name="nails", task="Sort the nails")
    rests(m, "claude", old)
    t = Terminal(m.home, cwd=m.repo)
    t.expect("PROJECTS")
    time.sleep(3)
    if "Count the pears" not in whole(t): t.click("main checkout")
    t.click("Count the pears")
    t.expect("gate claude")
    t.keys("C-Right")   # (its row is the first under its lead)
    t.expect("gate \u00b7 claude")
    time.sleep(3)
    before = len(launched(m))
    t.keys("C-p")
    web_beside.until(lambda: "Find a model, a command" in whole(t), lambda: f"no panel:\n{whole(t)}")
    t.keys("-l", "agy")
    web_beside.until(lambda: "agy takes over" in " ".join(whole(t).split()), lambda: f"agy isn't offered:\n{whole(t)}")
    t.keys("Enter")
    time.sleep(2)
    words = "And the fence, quick"
    t.keys("-l", words)   # (`sends` reads the box, and the helpers' panel stands beside it here)
    time.sleep(1)
    t.keys("Enter")
    told = lambda: sum(words in one for said in got(m, "agy").values() for one in said)
    web_beside.until(lambda: told() == 1, lambda: f"agy was told {got(m, 'agy')}\n{whole(t)}")
    web_beside.until(lambda: old not in panes(m), lambda: f"the old one was never closed: {launched(m)}\n{whole(t)}")
    time.sleep(2)
    assert len(launched(m)) == before + 1 and told() == 1, f"not once: {launched(m)}, told {got(m, 'agy')}"
    assert words not in str(got(m, "claude")), f"a claude was told it too: {got(m, 'claude')}"
    new = launched(m)[-1][0]
    assert {new, own, lead} <= set(panes(m)), f"{new}, {own} or {lead} is gone: {panes(m)}"
    label = lambda pane, key: str(mux(m.home, "display", "-pt", pane, f"#{{@mallee_{key}}}")).strip()
    has = [label(new, key) for key in ("agent", "name", "task", "parent")]
    assert has == ["agy", "gate", "Paint the gate", lead], f"the new one has {has}, its lead is {lead}"
    assert label(own, "parent") == new, f"its own helper is left with {label(own, 'parent')}, not {new}"


def helper_handed(browser: Browser, m: Mallee, agent: str, to: str) -> None:
    """A helper is handed to another agent in the panel, with words going along: they arrive once, the one before is closed, and the new one
    is the same helper: its name, its task, its lead. The lead hears nothing of it."""
    lead = m.agent("Count the pears")
    switching(m, agent)
    switching(m, to)
    (m.home / "hooked").touch()   # (claude's conversation is known by its hooks alone)
    old = m.agent("Paint the gate, quick", program=agent, parent=lead, name="gate", task="Paint the gate")
    t = Terminal(m.home, cwd=m.repo)
    t.expect("PROJECTS")
    time.sleep(3)
    if "Count the pears" not in whole(t): t.click("main checkout")
    t.click("Count the pears")
    t.expect(f"gate {agent}")
    t.keys("C-Right")   # (its row is the first under its lead)
    t.expect(f"gate \u00b7 {agent}")
    rests(m, agent, old)
    time.sleep(3)
    for _ in range(2 if to == "pi" else 1):   # (pi never asks first: it wants to be picked twice)
        t.keys("C-p")
        web_beside.until(lambda: "Esc back" in whole(t), lambda: f"no panel:\n{whole(t)}")
        t.keys("-l", to)
        web_beside.until(lambda: f"{to} takes over" in whole(t) or f"{to} never asks first" in whole(t), lambda: f"{to} isn't offered:\n{whole(t)}")
        t.keys("Enter")
        time.sleep(1.5)
    words = "And the fence, quick"
    t.keys("-l", words)   # (`sends` reads the box, and the helpers' panel stands beside it here)
    time.sleep(1)
    t.keys("Enter")
    told = lambda: [one for said in got(m, to).values() for one in said if words in one]
    web_beside.until(lambda: len(told()) == 1, lambda: f"never told: {got(m, to)}, started {launched(m)}, open {panes(m)}\n{whole(t)}")
    web_beside.until(lambda: old not in panes(m), lambda: f"{agent} was never closed: {launched(m)}\n{whole(t)}")
    time.sleep(4)
    new = launched(m)[-1][0]
    assert len(launched(m)) == 2 and {new, lead} <= set(panes(m)), f"started {launched(m)}, open {panes(m)}\n{whole(t)}"
    assert len(told()) == 1, f"not once: {got(m, to)}"
    is_now = [str(mux(m.home, "display", "-pt", new, f"#{{@mallee_{key}}}")).strip() for key in ("agent", "name", "task", "parent")]
    assert is_now == [to, "gate", "Paint the gate", lead], f"not the same helper: {is_now}"
    listed = json.loads(subprocess.run([tui_terminal.BIN, "sub", "list", "--all", "--json"], cwd=m.repo, env=m.env, text=True, stdout=subprocess.PIPE, check=True).stdout)
    assert [(row["name"], row["agent"], row["task"]) for row in listed] == [("gate", to, "Paint the gate")], f"listed: {listed}"
    t.expect(f"gate {to}")
    assert words in whole(t) and "Message gate" in whole(t), f"the person's own words don't stand in the thread, or in the box still:\n{whole(t)}"
    t.keys("C-Left")   # (and still when it is opened again)
    t.expect("Count the pears", absent=words)
    t.keys("C-Right")
    t.expect(words)
    assert words not in str(m.words(lead)) + screen(m, lead), f"the lead was told it: {m.words(lead)}\n{screen(m, lead)}"


def hand_refused(browser: Browser, m: Mallee) -> None:
    """codex is picked while claude rests; then claude is spoken to in its own terminal and works, and a tool of its prints that a limit
    is reached. The message to codex: refused at the last look. claude works on, nothing is started, the words stand in the box."""
    m.agent("Count the pears")
    switching(m, "claude")
    switching(m, "codex")
    (m.home / "hooked").touch()
    t = begins_in_terminal(m, "claude", "Paint the gate, quick", stay=True)
    first = launched(m)[0]
    rests(m, "claude", first[0], t)
    picks(t, "/harness codex")
    mux(m.home, "send-keys", "-t", first[0], "-l", "It prints the log")
    mux(m.home, "send-keys", "-t", first[0], "Enter")
    web_beside.until(lambda: "limit reached" in screen(m, first[0]), lambda: screen(m, first[0]))
    writes(t, "And the fence, quick")
    t.keys("Enter")
    said = feet(t, 5)
    print("      says:", said, "box:", repr(boxed(t)), flush=True)
    assert launched(m) == [first] and first[0] in panes(m), f"claude was closed at work: {launched(m)}, open {panes(m)}"
    assert boxed(t) == "And the fence, quick", f"the words are gone: {boxed(t)!r}\n{whole(t)}"
    assert any("Not switched" in one or "at work" in one for one in said), f"not said why: {said}"
    (m.home / "go").touch()
    rests(m, "claude", first[0], t)
    assert "Done with it." in screen(m, first[0]).split("It prints the log", 1)[-1], screen(m, first[0])


def left_at_its_limit(browser: Browser, m: Mallee, words: str = "Mow the lawn, quick", listed: bool = False, arrow: bool = False) -> None:
    """claude is at its limit and asks what to do about it: that is when it is left for another, and it goes. Words that begin with a
    number are no answer to its menu. The other is named, or picked in the panel (`listed`), with nothing in the box."""
    m.agent("Count the pears")
    switching(m, "claude")
    switching(m, "codex")
    (m.home / "hooked").touch()
    t = begins_in_terminal(m, "claude", "Paint the gate, quick", stay=True)
    first = launched(m)[0]
    rests(m, "claude", first[0], t)
    mux(m.home, "send-keys", "-t", first[0], "-l", "And ask about the limit")
    mux(m.home, "send-keys", "-t", first[0], "Enter")
    web_beside.until(lambda: "limit to reset" in screen(m, first[0]), lambda: screen(m, first[0]))
    time.sleep(4)
    if arrow:   # (its menu clicked and an arrow there: the card has the keys)
        t.click("What do you want to do?")
        time.sleep(.5)
        t.keys("Down")
        time.sleep(1)
    if listed:
        t.keys("C-z")   # (nothing typed in the box: that alone would give it the keys)
        time.sleep(.5)
        t.keys("m")
        web_beside.until(lambda: "Find a model, a command" in whole(t), lambda: whole(t))
        t.keys("-l", "codex")
        web_beside.until(lambda: "codex takes over" in whole(t), lambda: whole(t))
    else: t.keys("-l", "/harness codex")
    time.sleep(1)
    t.keys("Enter")
    time.sleep(2)
    misnamed = "codex asks you" in whole(t)
    for letter in words:   # (as fingers do: the first alone could be an answer)
        t.keys("-l", letter)
        time.sleep(.1)
    time.sleep(1)
    assert not (m.home / "keys").exists(), f"{words[0]!r} was taken for an answer: {(m.home / 'keys').read_text()}\n{whole(t)}"
    t.keys("Enter")
    web_beside.until(lambda: any(words in one for said in got(m, "codex").values() for one in said), lambda: whole(t))
    web_beside.until(lambda: first[0] not in panes(m), lambda: f"claude was never closed: {launched(m)}")
    assert not misnamed, "it said that codex asks, where claude does"
    assert not (m.home / "keys").exists(), f"keys went into its menu: {(m.home / 'keys').read_text()}"


def own_shell(browser: Browser, m: Mallee, agent: str) -> None:
    """An agent that the person started by hand in a shell of their own: neither a switch nor a hand-over closes it, each says why; the
    words stay. A fork leaves it open."""
    m.agent("Count the pears")
    switching(m, agent)
    other = "codex"
    switching(m, other)
    pane = str(mux(m.home, "new-session", "-d", "-x", "140", "-y", "45", "-s", "mallee-own", "-c", str(m.repo), "-P", "-F", "#{pane_id}", "env", "HISTFILE=/dev/null", "bash", "--norc")).strip()
    shell = str(mux(m.home, "display", "-pt", pane, "#{pane_pid}")).strip()
    mux(m.home, "send-keys", "-t", pane, "-l", f"(exec -a {agent} python3 {m.home}/bin/{agent})")
    mux(m.home, "send-keys", "-t", pane, "Enter")
    web_beside.until(lambda: (m.home / "launched").exists() and bool(launched(m)), lambda: screen(m, pane))
    mux(m.home, "send-keys", "-t", pane, "-l", "Paint the gate, quick")
    mux(m.home, "send-keys", "-t", pane, "Enter")
    rests(m, agent, pane)
    first = launched(m)[0]
    # (what the hooks of one started by hand tell tmux: `mallee adopt`, and its conversation)
    group = subprocess.run(["ps", "-o", "tpgid=", "-p", shell], text=True, stdout=subprocess.PIPE, check=True).stdout.strip()
    space = str(mux(m.home, "list-panes", "-a", "-F", "#{session_name}")).split()[0]
    for key, value in {"mallee": "1", "mallee_adopted": f"group:{group}", "mallee_space": space, "mallee_agent": agent, "mallee_session": first[1]}.items():
        mux(m.home, "set-option", "-p", "-t", pane, f"@{key}", value)
    def alive(at: str) -> None:
        assert pane in panes(m) and str(mux(m.home, "display", "-pt", pane, "#{pane_pid} #{pane_current_command}")).split() == [shell, agent], \
            f"{at}: its shell or the agent is gone: {mux(m.home, 'list-panes', '-a', '-F', '#{pane_id} #{pane_pid} #{pane_current_command}')}"
    alive("before anything")
    t = Terminal(m.home, cwd=m.repo)
    t.expect("PROJECTS")
    time.sleep(3)
    if "Paint the gate, quick" not in whole(t): t.click("main checkout")
    time.sleep(1)
    t.click("Paint the gate, quick")
    t.expect("Done with it.")
    time.sleep(2)
    print("      opened:", launched(m), "\n     ", mux(m.home, "list-panes", "-a", "-F", "#{pane_id} #{session_name} #{pane_current_command} started=#{@mallee_started} agent=#{@mallee_agent} adopted=#{@mallee_adopted}").split("\n"), flush=True)
    sends(t, f"/model {shops(agent)[0]}")
    if agent in RESTARTED:
        said = feet(t, 4)
        assert any(f"{agent} was started in your own terminal" in one for one in said), f"not said why: {said}"
    else: web_beside.until(lambda: typed(m) == [f"/model {shops(agent)[0]}"], lambda: whole(t))
    alive("after /model")
    if boxed(t).startswith("/"): t.keys("C-u")
    sends(t, f"/harness {other}")
    said = feet(t, 4)
    print("      says:", said, flush=True)
    assert any(f"{agent} was started in your own terminal, which would close with it" in one for one in said), f"not said why: {said}"
    alive("after /harness")
    assert launched(m) == [first], launched(m)
    if boxed(t).startswith("/"): t.keys("C-u")
    sends(t, "And the fence, quick")
    told_just(m, agent, t, ["Paint the gate, quick", "And the fence, quick"])
    rests(m, agent, pane, t)
    picks(t, f"/fork {other}")
    taken_over(m, t, other, "Mow the lawn, quick", stays=pane)
    alive("after a fork")
    assert all_told(m, agent) == ["Paint the gate, quick", "And the fence, quick"], got(m, agent)


def each(play: Callable[[Browser, Mallee, str], None], agents: tuple[str, ...]) -> dict[str, Callable[[Browser], None]]:
    def one(agent: str) -> Callable[[Browser], None]: return with_mallee(lambda browser, m: play(browser, m, agent))
    return {f"{play.__name__}_{agent}": one(agent) for agent in agents}


def handed(row: tuple[str, str, str, str], fork: bool) -> Callable[[Browser], None]: return with_mallee(lambda browser, m: hands(browser, m, *row, fork))


if __name__ == "__main__":
    ends_cleanly()
    main(once(each(at_work, RESTARTED + TYPED) | each(mode_kept, RESTARTED) | each(resumed, RESTARTED + TYPED) | each(start_fails, RESTARTED)
              | each(while_it_asks, RESTARTED + ("claude", "codex")) | each(just_sent, RESTARTED + TYPED) | each(another_at_work, RESTARTED + TYPED)
              | each(half_written, RESTARTED + ("claude",)) | each(own_shell, RESTARTED + ("claude",)) | each(helper_forked, ("claude", "opencode"))
              | each(quiet_turn, RESTARTED + TYPED) | {"quiet_turn_hooked_pi": with_mallee(lambda browser, m: quiet_turn(browser, m, "pi", True))}
              | {f"marked_{how}": with_mallee(lambda browser, m, how=how: marked(browser, m, how == "page")) for how in ("window", "page")}
              | {f"helper_handed_{a}_to_{to}": with_mallee(lambda browser, m, a=a, to=to: helper_handed(browser, m, a, to))
                 for a, to in (("agy", "claude"), ("agy", "codex"), ("agy", "pi"), ("agy", "opencode"), ("agy", "grok"))}   # (claude to agy: helper_from_the_panel)
              | {"hand_refused": with_mallee(hand_refused), "helper_from_the_panel": with_mallee(helper_from_the_panel), "left_at_its_limit": with_mallee(left_at_its_limit),
                 "left_with_a_number": with_mallee(lambda browser, m: left_at_its_limit(browser, m, "2 pears are left, quick")),
                 "left_from_the_list": with_mallee(lambda browser, m: left_at_its_limit(browser, m, "2 pears are left, quick", listed=True)),
                 "left_after_an_arrow": with_mallee(lambda browser, m: left_at_its_limit(browser, m, "1 pear is left, quick", arrow=True)),
                 "left_from_the_list_after_an_arrow": with_mallee(lambda browser, m: left_at_its_limit(browser, m, "1 pear is left, quick", listed=True, arrow=True))}
              | {f"{'fork' if fork else 'hand'}_{row[0]}_{re.sub('[ -]', '_', row[1])}_to_{row[2]}": handed(row, fork) for row in HANDS for fork in (False, True)}))
