"""What right.md demands of the browser's calls to switch, hand over, fork and begin anew, asked as the page asks: over HTTP, by the
socket and with no page. Scripted agents: python3 tests/switch_calls.py <mallee> --browser=chromium [part of a scene's name …]
A refusal counts only beside the same call that goes: else it would be green where there is no such call at all."""
from __future__ import annotations

import base64
from contextlib import contextmanager
import functools
import http.client
import json
import os
from pathlib import Path
import queue
import re
import shutil
import signal
import subprocess
import threading
import time
from typing import Any, Callable, Iterator, Optional
import uuid

from playwright.sync_api import Browser

from phone_home import mux
import phone_home
from switch_ends import HAND_OVER, named, types
from switch_terminal import ASKS_OPENCODE, RESTARTED, SWITCHED, boxed, changed, feet, got, launched, panes, put_in, rests, screen, sends, shows_mode, typed, whole, writes
import tui_terminal
from tui_terminal import Terminal, ends_cleanly
from web_harness import Mallee, main, until
from web_long import begins_in_terminal, once
from web_pages import with_mallee

Json = dict[str, Any]
Play = Callable[..., None]

# --- The names, as switch-web-calls.md has them. P2 settles them: they stand here and nowhere else
SWITCH, FORK = "switch", "fork"
KEEP, CUT = "keep", "cut"   # (a switch cut off in the middle: the call, and where the state shows the two)
def chosen(agent: str, model: str, effort: str = "") -> Json: return {"agent": agent, "model": model, "effort": effort}
def to_switch(now: Json, to: Json) -> Json: return {"from": now, "to": to, "ends_programs": True}
def to_hand(now: Json, to: Json, words: str, yes: bool = False) -> Json:
    """A hand-over goes with its message. `yes`: the second one, for an agent that never asks."""
    return {"text": words, "from": now, "with": to, **({"never_asks": True} if yes else {})}
PARTS = 5   # (of fifty rounds, side by side)
UNSUPPORTED, RULES = "unsupported", 'config/mallee/models.toml'

NEVER, LISTED = "shop-never", ("shop-one", "shop-two", "shop-three", "shop-never")
# switch_terminal's stand-in, that besides lists the shop's models and, with "slow" there, comes up only once that is gone; and stops at Escape or Ctrl-C
SLOW = changed(SWITCHED,
    ('if sys.argv[1:2] == ["models"] or not os.isatty(0)', f'if sys.argv[1:2] == ["models"]: sys.exit(print("\\n".join({LISTED!r})))\nif not os.isatty(0)'),
    ('if old and (home / "fails").exists()', 'while (home / "slow").exists(): time.sleep(.05)\nif old and (home / "fails").exists()'),
    ('        elif part.startswith("\\033"): pass\n', '''        elif part in ("\\033", "\\x03") and now:
            shown, now = [*shown, "  Interrupted"], ""
            write(home / "stopped", pane + "\\n")
        elif part.startswith("\\033"): pass
'''))


class Tab:
    """One window of the browser, without a page: its key, its stream, and what it asks."""
    opened: list[Tab] = []

    def __init__(self, m: Mallee, name: str = ""):
        Tab.opened.append(self)
        code = m.code().split("=", 1)[1]
        self.host, self.key, self.stream = m.host, "", ""
        self.rows: queue.Queue[Optional[Json]] = queue.Queue()
        self.events: list[Json] = []
        self.key = self.post("/api/enter", {"code": code})["key"]
        self.line = http.client.HTTPConnection(self.host)
        self.line.request("GET", "/api/stream", headers={"X-Mallee-Key": self.key, "X-Mallee-Tab": name or uuid.uuid4().hex, "X-Mallee-Opens": "1"})
        self.answer = self.line.getresponse()
        threading.Thread(target=self.hears, daemon=True).start()
        self.stream = self.until(lambda e: e.get("event") == "hello")["stream"]

    def hears(self) -> None:
        try:
            for row in self.answer: self.rows.put(json.loads(row))
        except (OSError, ValueError, AttributeError): pass   # (closed under it)
        self.rows.put(None)

    def until(self, test: Callable[[Json], object], wait: float = 30) -> Json:
        end = time.monotonic() + wait
        while (left := end - time.monotonic()) > 0:
            try: row = self.rows.get(timeout=left)
            except queue.Empty: break
            if row is None: break
            self.events.append(row)
            if test(row): return row
        raise AssertionError("never told; last: " + json.dumps(self.events[-4:])[:1500])

    def told(self, event: str, test: Callable[[Json], object] = lambda e: True, wait: float = 30) -> Json:
        """This event as it was told last, or as it comes."""
        while not self.rows.empty():
            if (row := self.rows.get()) is not None: self.events.append(row)
        last = next((e for e in reversed(self.events) if e.get("event") == event), None)
        return last if last and test(last) else self.until(lambda e: e.get("event") == event and test(e), wait)

    def lists(self, thread: str) -> None:
        """It is among the threads. (after the first list only what changed is told)"""
        has = lambda e: e.get("event") == "home" and any(row["thread"] == thread for row in e["threads"])
        if not any(has(e) for e in self.events): self.until(has)

    def post(self, path: str, body: Json, cut: bool = False) -> Json:
        """`cut`: the line breaks once mallee has it, and nobody hears the answer."""
        to = http.client.HTTPConnection(self.host, timeout=150)
        try:
            to.request("POST", path, json.dumps(body), {"Content-Type": "application/json", "Origin": f"http://{self.host}", "X-Mallee-Key": self.key})
            if cut:
                time.sleep(.3)
                return {}
            said: Json = json.loads(to.getresponse().read())
            return said
        finally: to.close()

    def ask(self, method: str, params: Json, key: str = "", cut: bool = False) -> Json:
        return self.post("/api/do", {"stream": self.stream, "method": method, "params": params, "key": key or str(uuid.uuid4())}, cut)

    def open(self, thread: str, take: bool = False, runs: bool = True) -> Json:
        """`runs`: its agent does, else nobody has the thread."""
        said = self.ask("open", {"thread": thread, **({"take": True} if take else {})})
        assert said.get("result") is True, said
        # (of this thread: the one before it was told last)
        return self.told("state", lambda e: bool(e.get("target")) == runs and thread in (e.get("thread"), e.get("was")))

    def close(self) -> None:
        """As when its window is closed: the server sees the end of the line."""
        sock = getattr(self.answer.fp, "raw", None)
        self.line.close()
        self.answer.close()
        if sock: sock.close()


@contextmanager
def tab(m: Mallee) -> Iterator[Tab]:
    w = Tab(m)
    try: yield w
    finally: w.close()


class Phone(phone_home.Phone):  # type: ignore[misc]
    """phone_home's, begun with these words."""

    def __init__(self, home: Path, *words: str):
        real = subprocess.Popen
        # (what sshd hands to the phone's own key, as the phone asks for its folder: src/serve.rs, ASKED)
        asked = re.findall(r'^    r#"(.*)"#,$', Path(__file__).parents[1].joinpath("src/serve.rs").read_text(), re.M)[1] + base64.b64encode(str(home).encode()).decode()
        def begins(_: object, **how: Any) -> subprocess.Popen[str]:
            return real([tui_terminal.BIN, *words], **how | {"env": how["env"] | ({"SSH_CONNECTION": "10.0.0.2 50000 10.0.0.1 22"} if "--phone" in words else {})
                                                                       | ({"SSH_ORIGINAL_COMMAND": asked} if words == ("connect", "--phone") else {})})
        phone_home.subprocess.Popen = begins   # (its own list of words is fixed)
        try: super().__init__(home)
        finally: phone_home.subprocess.Popen = real

    def opens(self, thread: str, runs: bool = True) -> Json:
        assert self.ask("watch").get("result") is True, self.events[-1]
        self.home(lambda e: any(row["thread"] == thread for row in e["threads"]))
        assert self.ask("open", thread=thread).get("result") is True, self.events[-1]
        state: Json = self.state(lambda e: bool(e.get("target")) == runs)
        return state


def shop(m: Mallee, *agents: str) -> None:
    """These agents are the stand-in, and list the shop's models."""
    for agent in agents:
        program = m.home / "bin" / agent
        if program.is_symlink(): program.unlink()
        program.write_text(SLOW)
        program.chmod(0o755)
        lists = m.home / f".cache/mallee/driver/models-{agent}.json"
        if agent in RESTARTED + ("pi",): lists.write_text(json.dumps([{"id": id, "label": id} for id in LISTED]))


def begins(m: Mallee, agent: str, words: str = "Paint the gate, quick") -> tuple[Terminal, str, str]:
    """An agent of mallee's own: the terminal that began it, its pane and its thread."""
    m.agent("Count the pears")
    shop(m, agent)
    t = begins_in_terminal(m, agent, words, stay=True)
    pane, cid, _ = launched(m)[0]
    if "quick" in words: rests(m, agent, pane, t)
    return t, pane, f"{agent}:{cid}"


def terminals(m: Mallee) -> list[int]:
    """The mallees that draw in a terminal here, by their program and this test's own home, as other scenes play beside."""
    found = []
    for at in Path("/proc").glob("[0-9]*"):
        try: args, env = (at / "cmdline").read_bytes().split(b"\0"), (at / "environ").read_bytes().split(b"\0")
        except OSError: continue   # (ended meanwhile)
        if args[0].decode() == tui_terminal.BIN and b"--here" in args and f"HOME={m.home}".encode() in env: found.append(int(at.name))
    return found


def ends_terminal(m: Mallee, t: Terminal) -> None:
    """Killed, and not only its window closed: what draws there is a mallee in a tmux of its own, which would live on and could carry out
    what is the page's to do."""
    found = terminals(m)
    assert found, "no mallee of the terminal's"
    for pid in found: os.kill(pid, signal.SIGKILL)
    until("the terminal's mallee lives on", lambda: not terminals(m))
    try: t.tmux("kill-session", "-t", t.target)
    except subprocess.CalledProcessError: pass   # (with nothing left to draw it closed by itself)


def runs(state: Json) -> Json: return chosen(state["agent"], state["model"], state["effort"])


def settled(w: Tab, test: Callable[[Json], object] = lambda e: True) -> Json:
    """The state as the page has it once nothing in it changes any more: right after a start or an end, what the agent runs on and its
    conversation are read a moment later, and a press goes by the last that was told."""
    end = time.monotonic() + 30
    try: state = w.told("state", test)
    except AssertionError as e: raise AssertionError(f"never as it should be: {w.told('state')}") from e
    since = time.monotonic()
    while time.monotonic() < end:
        time.sleep(.3)
        now = w.told("state")
        if any(now.get(key) != state.get(key) for key in ("target", "agent", "model", "effort", "busy")): state, since = now, time.monotonic()
        elif test(state) and time.monotonic() - since > 2: return state
    raise AssertionError(f"never at rest: {state}")


def refused(said: Json, *codes: str) -> None:
    """Surely nothing done, and not only for now: a code that says so, neither `maybe` nor `busy`; one of these where they are named."""
    assert "error" in said and said.get("code") not in (None, "maybe", "busy") and (not codes or said["code"] in codes), f"not refused{codes and f' as {codes}'}: {said}"


def alive(m: Mallee, cid: str) -> list[str]:
    """The open panes whose agent has this conversation."""
    return sorted({pane for pane, its, _ in launched(m) if its == cid} & set(panes(m)))


def went(m: Mallee, w: Tab, thread: str, model: str, before: int, agent: str = "agy") -> str:
    """One start more, on the same conversation and this model; the only one that has it, and the page is told. Its pane."""
    cid = thread.split(":", 1)[1]
    until("it was never started again", lambda: len(launched(m)) > before, 40)
    until("two have the conversation", lambda: alive(m, cid) == [launched(m)[-1][0]], 40)
    time.sleep(2)
    now = launched(m)
    assert len(now) == before + 1 and now[-1][1] == cid and model in now[-1][2], f"not one start more on {cid} with {model}: {now}"
    w.told("state", lambda e: (e.get("target") or {}).get("pane") == now[-1][0] and e["model"] == model)
    return now[-1][0]


def told_once(m: Mallee, *words: str) -> dict[str, list[str]]:
    """Each was typed once, into one agent of all."""
    all_of_it = {agent: got(m, agent) for agent in {row[0] for row in map(json.loads, (m.home / "begun").read_text().splitlines())}}
    for one in words:
        times = sum(said.count(one) for panes_ in all_of_it.values() for said in panes_.values())
        assert times == 1, f"{one!r} was typed {times} times: {all_of_it}"
    return {pane: said for panes_ in all_of_it.values() for pane, said in panes_.items()}


def to_fork(state: Json, to: Json | None = None, words: str = "Prune the roses, quick") -> Json:
    """A fork goes with its first words; `to` left out: on what it runs on."""
    return {"from": runs(state), "text": words, **({"to": to} if to else {})}


def every_call(state: Json, thread: str, to: Json) -> list[tuple[str, Json]]:
    """The hand-over goes to grok, on the model of `to`: to the same agent it would be none."""
    about, now = {"thread": thread, "target": state["target"]}, runs(state)
    return [(SWITCH, about | to_switch(now, to)), (FORK, about | to_fork(state, to)), ("say", about | to_hand(now, to | {"agent": "grok"}, "Water the beds"))]


# --- right.md, "What tests must show", by its numbers

def phones_are_refused(browser: Browser, m: Mallee) -> None:
    """1. A child begun as a phone's, in each way a phone has, refuses all three, whatever it says of itself. The page's switch goes."""
    t, pane, thread = begins(m, "agy")
    shop(m, "grok")
    for words in (("connect", "--koala", "--sessions"), ("connect", "--phone"), ("connect", "--koala", "--sessions", "--phone", "--web")):
        phone = Phone(m.home, *words)
        try:
            state = phone.opens(thread)
            for method, params in every_call(state, thread, chosen("agy", "shop-one")):
                said = phone.ask(method, **params, web=True, key=str(uuid.uuid4()))
                # (a phone has no call of that name at all: that is said without a code)
                assert "error" in said and (said.get("code") == UNSUPPORTED or method == FORK and "no koala method" in said["error"]), f"{words}, {method}: {said}"
        finally: phone.close()
    assert len(launched(m)) == 1 and got(m, "agy")[pane] == ["Paint the gate, quick"], (launched(m), got(m, "agy"))
    with tab(m) as w:
        w.open(thread)
        state = settled(w)
        said = w.ask(*every_call(state, thread, chosen("agy", "shop-one"))[0])
        assert said.get("result", {}).get("at") == "now", said
        went(m, w, thread, "shop-one", 1)


def own_shell_lives(browser: Browser, m: Mallee) -> None:
    """2. Begun by hand in a person's shell: a switch that starts it again and a hand-over are refused, and the shell and its agent go on.
    (a typed one and a fork go on there: own_shell_terminal.py)"""
    agent = "agy"
    m.agent("Count the pears")
    shop(m, agent, "grok")
    # (as switch_terminal's own_shell: by its own name, with what the hooks of one begun by hand tell tmux)
    pane = mux(m.home, "new-session", "-d", "-x", "140", "-y", "45", "-s", "mallee-own", "-c", str(m.repo), "-P", "-F", "#{pane_id}", "bash", "--norc")
    shell = mux(m.home, "display", "-pt", pane, "#{pane_pid}")
    mux(m.home, "send-keys", "-t", pane, "-l", f"(exec -a {agent} python3 {m.home}/bin/{agent})")
    mux(m.home, "send-keys", "-t", pane, "Enter")
    until("it never began", lambda: (m.home / "launched").exists() and launched(m))
    time.sleep(1.5)   # (it says so before its box is there)
    mux(m.home, "send-keys", "-t", pane, "-l", "Paint the gate, quick")
    mux(m.home, "send-keys", "-t", pane, "Enter")
    until("its turn never ended", lambda: "Done with it." in screen(m, pane))
    group = subprocess.run(["ps", "-o", "tpgid=", "-p", shell], text=True, stdout=subprocess.PIPE, check=True).stdout.strip()
    space = mux(m.home, "list-panes", "-a", "-F", "#{session_name}").split()[0]
    for key, value in {"mallee": "1", "mallee_adopted": f"group:{group}", "mallee_space": space, "mallee_agent": agent, "mallee_session": launched(m)[0][1]}.items():
        mux(m.home, "set-option", "-p", "-t", pane, f"@{key}", value)
    thread = f"{agent}:{launched(m)[0][1]}"
    try:
        with tab(m) as w:
            w.lists(thread)
            w.open(thread)
            state = settled(w)
            for method, params in every_call(state, thread, chosen(agent, "shop-one")):
                if method not in (SWITCH, "say"): continue
                refused(said := w.ask(method, params), UNSUPPORTED)
                assert "was started in your own terminal" in said["error"], f"{method}: refused for another reason: {said}"
            time.sleep(3)
        assert pane in panes(m) and mux(m.home, "display", "-pt", pane, "#{pane_pid} #{pane_current_command}").split() == [shell, agent], "the person's shell or its agent is gone"
        assert len(launched(m)) == 1 and not typed(m) and got(m, agent)[pane] == ["Paint the gate, quick"], (launched(m), typed(m))
    finally:
        if pane in panes(m): mux(m.home, "kill-pane", "-t", pane)   # (else its agent writes on as the home is taken away)
        time.sleep(.5)


def wrong_names(browser: Browser, m: Mallee) -> None:
    """3. "never", a model nobody lists, and names that would be a flag, two words or two lines: refused by all three calls and by
    `start`, with nothing typed and nothing begun. A right name goes."""
    t, pane, thread = begins(m, "agy")
    shop(m, "grok")
    (m.home / RULES).write_text("".join(f'"{agent}:{NEVER}" = "never, it is too dear"\n' for agent in ("agy", "grok")))
    with tab(m) as w:
        w.open(thread)
        state = settled(w)
        folder = w.ask("places", {})["result"]["machines"][0]
        project = folder["projects"][0]
        for name in (NEVER, "shop-nine", "-x", "--model", "shop one", "shop-one\nrm", "shop-one\r", "shop-one\x1b", "shop-one;ls"):
            for method, params in every_call(state, thread, chosen("agy", name)):
                said = w.ask(method, params)
                refused(said)
                if name == NEVER: assert "too dear" in said["error"], f"{method} doesn't say the person's own words: {said}"
            refused(w.ask("start", {"machine": folder["name"], "project": project["id"], "worktree": "", **chosen("agy", name), "text": "Mow the lawn"}))
        time.sleep(3)
        assert len(launched(m)) == 1 and not typed(m) and got(m, "agy")[pane] == ["Paint the gate, quick"], (launched(m), typed(m), got(m, "agy"))
        assert w.ask(*every_call(state, thread, chosen("agy", "shop-one"))[0]).get("result"), "nothing goes at all: this shows nothing"
        went(m, w, thread, "shop-one", 1)


# how each is begun so that it asks; the first of MODES is what it does where nobody says anything
def begun_asking(agent: str, said: str) -> bool:
    if agent == "agy": return "request-review" in said
    if agent == "grok": return "always-approve" not in said and "auto" not in said
    return ASKS_OPENCODE in said


def still_asks(browser: Browser, m: Mallee, agent: str) -> None:
    """4. One that asks before it acts asks after a switch and after a fork too; one that takes over from claude, which asks, does as well,
    and goes on asking after a switch and a fork of its own."""
    asking = {"agy": "ask", "grok": "default", "opencode": "build"}[agent]
    t, pane, thread = begins(m, agent)
    put_in(m, agent, pane, asking)
    time.sleep(2)
    with tab(m) as w:
        state = w.open(thread)
        said = w.ask(SWITCH, {"thread": thread, "target": state["target"], **to_switch(runs(state), chosen(agent, "shop-one"))})
        assert "result" in said, said
        pane = went(m, w, thread, "shop-one", 1)
        assert shows_mode(agent, asking, screen(m, pane)), f"it doesn't ask any more: {launched(m)[-1]}\n{screen(m, pane)}"
        # (an opencode says itself what it shows, by mallee's plugin, which the stand-in hasn't)
        if agent == "opencode": mux(m.home, "set-option", "-p", "-t", pane, "@mallee_session", thread.split(":", 1)[1])
        state = settled(w, lambda e: e["model"] == "shop-one" and (e.get("target") or {}).get("pane") == pane and e["target"].get("conv") and not e["busy"])
        said = w.ask(FORK, {"thread": thread, "target": state["target"], **to_fork(state)})
        assert said.get("result", {}).get("thread"), said
        # (this opencode was begun with no setting that makes it ask: the one that takes over below is)
        assert agent == "opencode" or begun_asking(agent, launched(m)[-1][2]), f"its fork doesn't ask: {launched(m)[-1]}"
        shop(m, "claude")
        claude = begins_beside(m, "claude", "Rake the leaves, quick")
        w.open(claude)
        state, before = settled(w, lambda e: e["agent"] == "claude"), len(launched(m))
        said = w.ask("say", {"thread": claude, "target": state["target"], **to_hand(runs(state), chosen(agent, "shop-two"), "Water the beds, quick")})
        assert "result" in said, said
        until("nobody took over", lambda: len(launched(m)) > before, 40)
        assert begun_asking(agent, launched(m)[-1][2]), f"it took over and doesn't ask: {launched(m)[-1]}"
        until("it never had its words", lambda: any("Water the beds" in words for told in got(m, agent).values() for words in told), 40)
        for method in (SWITCH, FORK):   # (the switched one is forked)
            pane, cid, _ = launched(m)[-1]
            if agent == "opencode": mux(m.home, "set-option", "-p", "-t", pane, "@mallee_session", cid)
            thread, before = f"{agent}:{cid}", len(launched(m))
            w.lists(thread)
            w.open(thread, take=True)
            state = settled(w, lambda e: (e.get("target") or {}).get("pane") == pane and e["target"].get("conv") == cid and not e["busy"])
            time.sleep(6)   # (right after a message nobody begins another turn)
            said = w.ask(method, {"thread": thread, "target": state["target"], **(to_switch(runs(state), chosen(agent, "shop-one")) if method == SWITCH else to_fork(state))})
            assert "result" in said, (method, said)
            until(f"{method}: nobody was started", lambda: len(launched(m)) > before, 40)
            assert begun_asking(agent, launched(m)[-1][2]), f"it asked, and after a {method} it doesn't: {launched(m)[-1]}"


def begins_beside(m: Mallee, agent: str, words: str) -> str:
    """One more agent of mallee's own, begun by the page's `start`. Its thread."""
    before = len(launched(m)) if (m.home / "launched").exists() else 0
    with tab(m) as w:
        place = w.ask("places", {})["result"]["machines"][0]
        said = w.ask("start", {"machine": place["name"], "project": place["projects"][0]["id"], "worktree": "", **chosen(agent, ""), "text": words})
        assert said.get("result", {}).get("thread"), said
    pane, cid, _ = launched(m)[before]
    until("its turn never ended", lambda: "Done with it." in screen(m, pane), 30)
    time.sleep(6)   # (right after a message mallee lets nobody begin another turn: that refusal is not the one looked for)
    return f"{agent}:{cid}"


def pi_wants_a_second_yes(browser: Browser, m: Mallee) -> None:
    """4. pi never asks: from an agent that does it is refused, words kept, until the page says that the person was told."""
    m.agent("Count the pears")
    shop(m, "claude")
    named(m, "pi")
    thread = begins_beside(m, "claude", "Rake the leaves, quick")
    with tab(m) as w:
        w.open(thread)
        state, before = settled(w), len(launched(m))
        about = {"thread": thread, "target": state["target"]}
        refused(w.ask("say", about | to_hand(runs(state), chosen("pi", "shop-one"), "Water the beds, quick")), "never_asks")
        time.sleep(2)
        assert len(launched(m)) == before, launched(m)
        said = w.ask("say", about | to_hand(runs(state), chosen("pi", "shop-one"), "Water the beds, quick", yes=True))
        assert "result" in said, said
        try: until("", lambda: any("Water the beds, quick" in " ".join(words) for words in got(m, "pi").values()), 40)
        except AssertionError: raise AssertionError(f"pi never had the words: {said}, {w.told('state').get('cut')}\n" + "\n".join(screen(m, one) for one in panes(m))) from None


def message_meanwhile(browser: Browser, m: Mallee) -> None:
    """5. The new agent is still coming up, and the terminal sends a message: it is there once, and its turn comes to its end."""
    t, pane, thread = begins(m, "agy")
    with tab(m) as w:
        state = w.open(thread)
        (m.home / "slow").touch()
        asks, answers = asked_beside(w, SWITCH, {"thread": thread, "target": state["target"], **to_switch(runs(state), chosen("agy", "shop-one"))})
        until("the new one never began", lambda: goes(answers) and len(launched(m)) == 2, 30)
        sends(t, "And the fence")
        time.sleep(3)
        (m.home / "slow").unlink()
        asks.join(130)
        until("the message is nowhere", lambda: any("And the fence" in said for said in got(m, "agy").values()) or "And the fence" in whole(t), 40)
        time.sleep(3)
        if not any("And the fence" in said for said in got(m, "agy").values()):   # (kept in the terminal's box: the person sends it)
            t.keys("Enter")
            until("nor does it go now", lambda: any("And the fence" in said for said in got(m, "agy").values()), 20)
        where = next(p for p, said in told_once(m, "And the fence").items() if "And the fence" in said)
        assert alive(m, thread.split(":", 1)[1]) == [where], f"the one that has the message was closed: {launched(m)}, open {panes(m)}; {answers}"
        (m.home / "go").touch()
        until("its turn was cut off", lambda: "Done with it." in screen(m, where).split("And the fence", 1)[-1], 20)


def once_by_its_key(browser: Browser, m: Mallee) -> None:
    """8. The same key again, the line cut in between: one switch and one fork, and the same answer each time."""
    t, pane, thread = begins(m, "agy")
    with tab(m) as w:
        w.open(thread)
        for method in (SWITCH, FORK):
            before, key, state = len(launched(m)), str(uuid.uuid4()), w.told("state", lambda e: e.get("target"))
            what = {"thread": thread, "target": state["target"], **(to_switch(runs(state), chosen("agy", "shop-one")) if method == SWITCH else to_fork(state))}
            w.ask(method, what, key, cut=True)
            again = [w.ask(method, what, key) for _ in range(3)]
            assert "result" in again[0] and all(said == again[0] for said in again), f"{method}: {again}"
            time.sleep(4)
            assert len(launched(m)) == before + 1, f"{method} was done {len(launched(m)) - before} times: {launched(m)}"
            if method == SWITCH: went(m, w, thread, "shop-one", before)


def tells_all(play: Play) -> Play:
    """Red, it shows every window's last states and every agent's whole screen."""
    @functools.wraps(play)
    def played(browser: Browser, m: Mallee, *of: Any) -> None:
        try: play(browser, m, *of)
        except BaseException:
            for w in Tab.opened: print("STATES", *(json.dumps(e) for e in [e for e in w.events if e.get("event") == "state"][-3:]), sep="\n", flush=True)
            print("LAUNCHED", *launched(m), "TOLD", got(m, "agy"), "OPEN", panes(m), sep="\n", flush=True)
            for pane in panes(m): print(f"SCREEN {pane}\n{screen(m, pane)}", flush=True)
            raise
    return played


def terminals_own(model: str, feet: list[str]) -> list[str]:
    """What the terminal says of its own /model: that it goes, or no. ("agy was switched to ... in the browser" comes by itself, also where
    its Enter was lost)"""
    return [one for one in feet if f"Switching agy to {model}" in one or re.search(r"[Nn]ot switched|is being switched|Another switch|is about to get your message or to start|is at work: Esc stops it|has this conversation open\. Nothing was sent", one)]


def one_went(starts: list[str], chose: dict[str, str], answers: dict[str, Json], feet: list[str]) -> str:
    """Of two who chose, each another model: one start, on the model of one of them, and the other one was told no. Who it was."""
    assert len(starts) == 1, f"{len(starts)} switches went through: {starts}"
    winner = next((who for who, model in chose.items() if model in starts[0]), None)
    assert winner, f"what was started nobody chose: {starts}, {chose}"
    for who in chose:
        if who == "terminal":
            # (the one that won says it once it is done: before that "waking agy" can stand over its "Switching")
            done = who == winner and any(f"agy is on {chose[who]}" in one for one in feet)
            assert done or terminals_own(chose[who], feet), f"{winner} won, and the terminal said nothing of its own switch, so its Enter may be lost: {feet}"
        elif who == winner: assert "result" in answers[who], f"{who}'s went through, and it was told {answers[who]}"
        else: refused_now(answers[who])
    return winner


def refused_now(said: Json) -> None:
    """Told no, and that nothing was done: `busy` too, for another switch is on its way."""
    assert "error" in said and said.get("code") not in (None, "maybe"), f"it lost and wasn't told no: {said}"


AHEAD, BETWEEN = (-.1, 0, .05, .4, 1), (-.15, 0, .05, .15, 1)   # (the terminal before the page; window one before window two; each once behind)


@tells_all
def first_press(browser: Browser, m: Mallee, part: int) -> None:
    """9. A fresh window presses on the first state it is told, and the terminal at the same moment. One goes, or both are told no; what each
    was told is printed. Then one more press, the page's or the terminal's, goes: nobody is locked out, and nothing is done twice."""
    t, pane, thread = begins(m, "agy")
    cid = thread.split(":", 1)[1]
    for n in range(2):
        with tab(m) as w:
            before = len(launched(m))
            on = lambda: next((model for model in LISTED[:2] if model in launched(m)[-1][2]), "")
            other = next(model for model in LISTED[:2] if model != on())
            state = w.open(thread, take=True)
            at_once, answers, said = threading.Barrier(2), [], []
            def asks() -> None:
                at_once.wait()
                answers.append(w.ask(SWITCH, {"thread": thread, "target": state["target"], **to_switch(runs(state), chosen("agy", other))}))
            t.keys("C-u")   # (what was refused can stand in its box still)
            def presses() -> None:
                at_once.wait()
                t.keys("-l", f"/model {other}")
                t.keys("Enter")
                said.extend(feet(t, 8))
            both = [threading.Thread(target=asks), threading.Thread(target=presses)]
            for each in both: each.start()
            for each in both: each.join(130)
            time.sleep(3)
            starts, told = len(launched(m)) - before, f"part {part}, round {n}: asked with {runs(state)}, the page was told {answers}, the terminal said {said}"
            print(f"      {told}: {starts} started", flush=True)
            assert starts < 2 and len(alive(m, cid)) == 1, f"{told}: {starts} started, alive {alive(m, cid)}"
            if not starts or "result" not in answers[0]: refused_now(answers[0])
            if not starts:
                assert terminals_own(other, said), f"nobody switched, and the terminal said nothing of it: {told}\n{whole(t)}"
            before, other = len(launched(m)), next(model for model in LISTED[:2] if model != on())
            by = "page" if (part + n) % 2 else "terminal"
            if by == "page":
                now = settled(w, lambda e: (e.get("target") or {}).get("pane") in alive(m, cid) and not e["busy"])
                again: Any = w.ask(SWITCH, {"thread": thread, "target": now["target"], **to_switch(runs(now), chosen("agy", other))})
            else:
                t.keys("C-u")
                writes(t, f"/model {other}")
                t.keys("Enter")
                again = feet(t, 6)
            until(f"{told}; then the {by}'s one more press never went: {again}\n{whole(t)}", lambda: len(launched(m)) > before and len(alive(m, cid)) == 1, 20)
            time.sleep(3)
            assert len(launched(m)) == before + 1 and other in launched(m)[-1][2], f"{told}; then the {by}: {again}, started {launched(m)[before:]}"
            now = settled(w, lambda e: (e.get("target") or {}).get("pane") in alive(m, cid) and not e["busy"])
            words = f"And the fence {n}, quick"
            answer = w.ask("say", {"thread": thread, "target": now["target"], "text": words, "draft": "", "n": 1})
            assert "result" in answer, answer
            until("the words went nowhere", lambda: words in json.dumps(got(m, "agy")), 20)
            time.sleep(3)
            told_once(m, words)


def old_one_in(w: Tab, state: Json) -> Json:
    """What this window is told of the thread, as long as that is the agent of `state`; else `state`."""
    for _ in range(50):
        own = w.told("state")
        if (own.get("target") or {}).get("pane") == state["target"]["pane"]: return own
        time.sleep(.01)
    return state


@tells_all
def races(browser: Browser, m: Mallee, part: int) -> None:
    """9. Fifty times, in five parts, two choose at the same moment, each another model: two windows, in turn with the page and the
    terminal. Exactly one of the two switches goes through, the other one is told no, and one agent has the conversation.
    At the same moment the page is before the terminal, and of two windows now this one, now that: so they get a head start, in the steps
    above, and each side has to win. (the page a moment before the terminal at most: after a switch that is done the terminal's is a new one)"""
    t, pane, thread = begins(m, "agy")
    cid, won = thread.split(":", 1)[1], []
    with tab(m) as one, tab(m) as two:
        for n in range(part * 50 // PARTS, (part + 1) * 50 // PARTS):
            before = len(launched(m))
            one.open(thread, take=True)
            state = settled(one, lambda e: (e.get("target") or {}).get("pane") in alive(m, cid) and not e["busy"])
            now, second = runs(state), "two" if n % 2 else "terminal"
            # (started again by the round before: a window that opens the thread after that is told the model it runs on)
            on = next((model for model in LISTED if model in launched(m)[-1][2]), "")
            if on: assert now["model"] == on, f"round {n}: it runs on {on}, and the first window is told {now}"
            chose = dict(zip(("one", second), (model for model in LISTED[:3] if model != now["model"])))
            at_once, answers, said, takes, own = threading.Barrier(2), {}, [], [], []
            ahead = (AHEAD if second == "terminal" else BETWEEN)[n // 2 % len(AHEAD)]
            def asks(who: str, w: Tab) -> None:
                at_once.wait()
                if who == "two" or second == "terminal": time.sleep(max(ahead, 0))
                else: time.sleep(max(-ahead, 0))
                if who == "two": takes.append(w.ask("open", {"thread": thread, "take": True}))
                # (each by its own window's state, as a page does. One that is late has the old agent on its screen still, never the new one)
                shown = state if who == "one" else old_one_in(w, state)
                if who == "two": own.append(runs(shown))
                answers[who] = w.ask(SWITCH, {"thread": thread, "target": shown["target"], **to_switch(runs(shown), chosen("agy", chose[who]))})
            if second == "terminal": writes(t, f"/model {chose[second]}")
            def types() -> None:
                at_once.wait()
                time.sleep(max(-ahead, 0))
                t.keys("Enter")
                said.extend(feet(t, 6))
            both = [threading.Thread(target=asks, args=("one", one)), threading.Thread(target=asks, args=("two", two)) if second == "two" else threading.Thread(target=types)]
            for each in both: each.start()
            for each in both: each.join(130)
            if second == "two" and on: assert own and own[0]["model"] == on, f"round {n}: it runs on {on}, and the second window is told {own}"
            until(f"round {n}: nobody switched: {answers}, window two's open {takes}, asked from {own}, the terminal {said}", lambda: len(launched(m)) > before, 40)
            until(f"round {n}: not one agent on it", lambda: len(alive(m, cid)) == 1, 40)
            time.sleep(3)   # (a second one would come by then)
            assert len(alive(m, cid)) == 1, f"round {n}: alive {alive(m, cid)}"
            try: winner = one_went([row[2] for row in launched(m)[before:]], chose, answers, said)
            except AssertionError as e: raise AssertionError(f"round {n}: {e}; chose {chose}, answers {answers}, window two's open {takes}, asked from {own}, the terminal said {said}") from None
            loser = second if winner == "one" else "one"
            no = answers[loser] if loser in answers else terminals_own(chose[loser], said)
            won.append((second, winner, no.get("error", "") if isinstance(no, dict) else ""))
            print(f"      round {n}, one and {second}, {ahead} s ahead: {winner} won, {loser} was told {no}" + (f", two's open {takes}, asked from {own}" if takes else ""), flush=True)
            if second == "terminal":
                t.keys("C-u")   # (what was refused can stand in its box still)
        first, rounds = len(launched(m)) - len(won), len(won)
        time.sleep(10)   # (and none comes late, after the last round)
        assert len(launched(m)) == first + rounds and first == 1 and len(alive(m, cid)) == 1, f"a late start: {launched(m)}, alive {alive(m, cid)}"
    wins = {(second, who): sum(row[:2] == (second, who) for row in won) for second in ("terminal", "two") for who in ("one", second)}
    print(f"      won: {wins}", flush=True)
    assert all(wins.values()), f"one side never won: {wins}"
    # (`gone` comes from the window that took the thread, not from the switch that is on its way)
    assert any(second == "two" and "being switched" in no for second, _, no in won), f"no window was ever told that it is being switched: {won}"


def file_is_private(browser: Browser, m: Mallee) -> None:
    """11. What a hand-over writes down is for this person alone, whatever the rights were that new files get."""
    m.agent("Count the pears")
    shop(m, "claude", "agy")
    thread = begins_beside(m, "claude", "Rake the leaves, quick")
    with tab(m) as w:
        w.open(thread)
        state = settled(w)
        said = w.ask("say", {"thread": thread, "target": state["target"], **to_hand(runs(state), chosen("agy", "shop-one"), "Water the beds, quick")})
        assert "result" in said, said
        until("nobody took over", lambda: not_to(m, "claude", "Water the beds") and any("Water the beds" in " ".join(words) for words in got(m, "agy").values()), 60)
    folders = [f for f in m.root.rglob("handoffs") if f.is_dir()]
    files = [f for folder in folders for f in folder.rglob("*") if f.is_file()]
    assert files, f"no hand-over was written: {folders}"
    # (the project's own folder and what is in it; the one over that holds nothing but folders' names)
    wrong = [f"{f.relative_to(m.root)} {f.stat().st_mode & 0o777:o}" for f in {*files, *(f.parent for f in files)} if f.stat().st_mode & 0o077]
    assert not wrong, f"others can read: {wrong}"


def goes_with_its_message(browser: Browser, m: Mallee) -> None:
    """13. Chosen in the page and not sent, codex is nowhere yet: the terminal's message goes to the old agent. Then the page's message:
    to codex, once, and the terminal's never."""
    t, pane, thread = begins(m, "claude", "Rake the leaves, quick")
    shop(m, "codex")
    with tab(m) as w:
        state = w.open(thread)
        sends(t, "And the fence, quick")
        until("the terminal's message went nowhere", lambda: any("And the fence, quick" in said for said in got(m, "claude").values()))
        time.sleep(4)
        state = w.told("state", lambda e: e.get("target") and not e["busy"])
        said = w.ask("say", {"thread": thread, "target": state["target"], **to_hand(runs(state), chosen("codex", ""), "Water the beds, quick")})
        assert "result" in said, said
        until("codex never had it", lambda: not_to(m, "claude", "Water the beds") and any("Water the beds" in " ".join(words) for words in got(m, "codex").values()), 60)
        time.sleep(3)
    old = [words for said in got(m, "claude").values() for words in said]
    new = [words for said in got(m, "codex").values() for words in said]
    assert old.count("And the fence, quick") == 1 and not any("Water the beds" in words for words in old), f"the old one was told {old}"
    assert sum("Water the beds" in words for words in new) == 1 and "And the fence, quick" not in new, f"codex was told {new}"


def first_words(browser: Browser, m: Mallee, how: str) -> None:
    """13. A hand-over from the page, the old agent at rest or ended: its first words are entered at the new one, once, and none stand in its
    box. (what a hand-over writes above them comes with them)"""
    agent, old = how.split("_")
    t, pane, thread = begins(m, "agy")
    shop(m, agent)
    if old == "ended":
        ends_terminal(m, t)
        mux(m.home, "kill-pane", "-t", pane)
    with tab(m) as w:
        w.open(thread, runs=old != "ended")
        state, before = settled(w), len(launched(m))
        to = chosen(agent, "sonnet" if agent == "claude" else "")
        about = {"thread": thread, "draft": "", "n": 1, **({} if old == "ended" else {"target": state["target"]})}
        said = w.ask("say", about | to_hand(runs(state), to, "Water the beds, quick"))
        seen = lambda: f"{said}\n{got(m, agent)}\n" + "\n".join(screen(m, one) for one in panes(m))
        assert "result" in said, seen()
        try: until("", lambda: any("Water the beds, quick" in words for told in got(m, agent).values() for words in told), 40)
        except AssertionError: raise AssertionError(f"never entered at {agent}: {seen()}") from None
        time.sleep(3)
        new = launched(m)[-1][0]
        assert len(launched(m)) == before + 1 and sum("Water the beds, quick" in words for told in got(m, agent).values() for words in told) == 1, seen()
        box = next((line for line in reversed(screen(m, new).splitlines()) if re.search("[❯›]", line)), None)
        assert box is not None and "Water the beds" not in box, f"they stand in its box still, or it has none: {seen()}"
        assert not any(e.get("event") == "send_failed" for e in w.events), w.events[-6:]
        assert (pane in panes(m)) is False and not any("Water the beds" in words for told in got(m, "agy").values() for words in told), seen()


def what_waited(browser: Browser, m: Mallee, fails: bool) -> None:
    """14. A message waits in the terminal and one in the page, the switch goes before them. Done: both reach the new process, once
    each. Failed: neither goes anywhere by itself, and both are still there."""
    t, pane, thread = begins(m, "agy", "Paint the gate")
    with tab(m) as w:
        state = w.open(thread)
        t.keys("-l", "And the fence, quick")
        t.keys("M-Enter")   # (it waits for the turn's end)
        said = w.ask("queue", {"thread": thread, "target": state["target"], "text": "Water the beds, quick", "draft": "", "n": 1})
        assert "result" in said, said
        said = w.ask(SWITCH, {"thread": thread, "target": state["target"], **to_switch(runs(state), chosen("agy", "shop-one"))})
        assert said.get("result", {}).get("at") == "waits", said
        time.sleep(2)
        assert len(launched(m)) == 1 and got(m, "agy")[pane] == ["Paint the gate"], f"something overtook the turn: {launched(m)}, {got(m, 'agy')}"
        if fails: (m.home / "fails").touch()
        (m.home / "go").touch()
        until("the switch was never tried", lambda: len(launched(m)) > 1, 40)
        answers: list[Json] = []
        def sends_what_waits(end: float) -> None:
            """As the page does it: the first that waits, whenever the agent rests."""
            while time.monotonic() < end:
                now = w.told("state", lambda e: True)
                left = w.ask("kept", {"thread": thread})["result"]["queue"]
                if not left: return
                if now.get("target") and not now["busy"] and not left[0].get("held"): answers.append(w.ask("say", {"thread": thread, "target": now["target"], "queued": left[0]["id"]}))
                time.sleep(1)
        sends_what_waits(time.monotonic() + 20)
        time.sleep(3)
        if not fails:
            new = went(m, w, thread, "shop-one", 1)
            assert sorted(told_once(m, "And the fence, quick", "Water the beds, quick")[new]) == ["And the fence, quick", "Water the beds, quick"], got(m, "agy")
            return
        assert alive(m, thread.split(":", 1)[1]) == [pane] and got(m, "agy")[pane] == ["Paint the gate"], f"{launched(m)}, {got(m, 'agy')}"
        left = w.ask("kept", {"thread": thread})["result"]["queue"]
        # (held there, or refused each time it is tried and left as it was)
        assert [q["text"] for q in left] == ["Water the beds, quick"] and (left[0].get("held") or answers and all("error" in said for said in answers)), (left, answers)
        print(f"      what waits: {left}, tried: {answers[-1:]}", flush=True)
        assert "And the fence, quick" in whole(t), f"the terminal's is lost:\n{whole(t)}"


def asked_beside(w: Tab, method: str, what: Json) -> tuple[threading.Thread, list[Json]]:
    """Asked while the scene goes on, and what came of it. (nothing, where mallee is ended under it)"""
    answers: list[Json] = []
    asks = threading.Thread(target=lambda: quietly(lambda: answers.append(w.ask(method, what))), daemon=True)
    asks.start()
    return asks, answers


def goes(answers: list[Json]) -> bool:
    """To be asked in each wait for what a call brings about: refused, the scene ends at once and says why."""
    assert not (answers and "error" in answers[0]), f"refused: {answers[0]}"
    return True


def not_to(m: Mallee, agent: str, words: str) -> bool:
    """To be asked in each wait for a hand-over: the words went to the one that was to be left, so nobody will take over."""
    assert not any(words in " ".join(said) for said in got(m, agent).values()), f"{agent} was told {words!r} itself: no hand-over"
    return True


def label(m: Mallee, pane: str, key: str) -> str: return str(mux(m.home, "display", "-pt", pane, f"#{{@mallee_{key}}}")) if pane in panes(m) else ""


def holds_close(m: Mallee, pane: str) -> None:
    """From now on mallee's command that closes this pane stands still, and says so in `held`. Once `hold` is gone it ends and closes nothing."""
    real = shutil.which("tmux")
    (m.home / "hold").touch()
    (m.home / "bin/tmux").write_text(f"""#!/bin/sh
case " $* " in *" kill-pane "*"{pane} "*)
  if [ -e {m.home}/hold ]; then : > {m.home}/held; while [ -e {m.home}/hold ]; do sleep .05; done; exit 1; fi;;
esac
exec {real} "$@"
""")
    (m.home / "bin/tmux").chmod(0o700)


def cut_off(m: Mallee, step: str, orderly: bool = False) -> tuple[str, str]:
    """The page's switch to shop-one is on its way, and at this step mallee is killed, or closed as a person closes it, and begun
    again. The pane that was there before, and the thread."""
    t, pane, thread = begins(m, "agy")
    ends_terminal(m, t)   # (else the terminal does it)
    w = Tab(m)
    state = w.open(thread)
    if step in ("going", "begun"): (m.home / "slow").touch()
    if step == "closing": holds_close(m, pane)
    what = {"thread": thread, "target": state["target"], **to_switch(runs(state), chosen("agy", "shop-one"))}
    _, answers = asked_beside(w, SWITCH, what)
    there = {"going": lambda: '"going"' in label(m, pane, "switch"), "begun": lambda: len(launched(m)) == 2,
             "closing": lambda: (m.home / "held").exists(), "replaced": lambda: pane not in panes(m)}[step]
    until(f"never {step}", lambda: goes(answers) and there(), 40, lambda _: time.sleep(.002))
    ends(m, orderly)
    for one in ("slow", "hold"): (m.home / one).unlink(missing_ok=True)
    time.sleep(3)   # (a start that was on its way as mallee was killed is tmux's by then, and comes all the same)
    (m.home / "starts").write_text(json.dumps(launched(m)))
    m.start()
    return pane, thread


def ends(m: Mallee, orderly: bool) -> None:
    if orderly:
        m.run("stop")
        m.child.wait(timeout=60)
        return
    children = [int(pid) for pid in subprocess.run(["pgrep", "-P", str(m.child.pid)], stdout=subprocess.PIPE, text=True).stdout.split()]
    m.kill()
    for child in children: quietly(lambda: os.kill(child, signal.SIGKILL))   # (its own children, by their pids: one can carry it out)


def ended_in_the_middle(browser: Browser, m: Mallee, step: str) -> None:
    """15, and condition 18. mallee is killed as the switch goes, at each step. Begun again it closes nobody and starts nobody. Where two
    have the conversation, words go to neither until the person chose; then the other one is closed, and they go."""
    pane, thread = cut_off(m, step)
    cid = thread.split(":", 1)[1]
    left, starts = alive(m, cid), [tuple(one) for one in json.loads((m.home / "starts").read_text())]
    assert left and len(starts) <= 2, f"{step}: open {left}, starts {starts}"
    if step == "closing": assert len(left) == 2, f"held right before the old one was closed, and one is gone: {left}"
    with tab(m) as again:
        state = again.open(thread)
        words: Json = {"thread": thread, "target": state["target"], "text": "And the fence, quick", "draft": ""}
        time.sleep(5)
        assert alive(m, cid) == left and [tuple(one) for one in launched(m)] == starts, f"{step}: by itself it closed or started one: {left} -> {alive(m, cid)}, {launched(m)}"
        if len(left) == 2:
            sides = again.told("state", lambda e: e.get(CUT))[CUT]
            assert sorted(side["pane"] for side in sides["sides"]) == left, sides
            said = again.ask("say", words | {"n": 1})
            assert "error" in said and said.get("code") == CUT, f"held, and words went, or not said why: {said}"
            assert not any("And the fence, quick" in told for told in got(m, "agy").values()), got(m, "agy")
            stays = sides["sides"][1]["pane"]
            said = again.ask(KEEP, {"thread": thread, "id": sides["id"], "pane": stays, "sides": [{"pane": side["pane"], "pid": side["pid"]} for side in sides["sides"]]})
            assert "result" in said, said
            until("the other one was never closed", lambda: alive(m, cid) == [stays])
        state = again.told("state", lambda e: not e.get(CUT) and (e.get("target") or {}).get("pane") in alive(m, cid))
        said = again.ask("say", words | {"n": 2, "target": state["target"]})
        assert "result" in said, said
        until("words don't reach it", lambda: "And the fence, quick" in got(m, "agy")[state["target"]["pane"]])
        told_once(m, "And the fence, quick")


def quietly(act: Callable[[], object]) -> None:
    try: act()
    except (OSError, http.client.HTTPException, ValueError): pass


def window_closed(browser: Browser, m: Mallee) -> None:
    """16. The window that chose is closed while the switch waits, and no other mallee is open: at rest it is done all the same."""
    t, pane, thread = begins(m, "agy", "Paint the gate")
    ends_terminal(m, t)
    with tab(m) as w:
        state = w.open(thread)
        said = w.ask(SWITCH, {"thread": thread, "target": state["target"], **to_switch(runs(state), chosen("agy", "shop-one"))})
        assert said.get("result", {}).get("at") == "waits", said
    time.sleep(3)
    assert len(launched(m)) == 1, "its turn was cut off"
    (m.home / "go").touch()
    until("closed, it was never done", lambda: len(launched(m)) == 2, 40)
    with tab(m) as w:
        w.open(thread)
        new = went(m, w, thread, "shop-one", 1)
        assert "Done with it." in "".join(json.dumps(e) for e in w.events), f"its turn never came to its end:\n{screen(m, new)}"


def two_have_it(m: Mallee) -> tuple[str, str, str]:
    """As a mallee leaves it that died while the new one came up, by its labels alone (switch-state.md): the old one, the new one, the
    thread. That a real one leaves it so is for ended_in_the_middle, turn_in_the_new_one and helper_kept."""
    t, old, thread = begins(m, "agy")
    ends_terminal(m, t)
    cid = thread.split(":", 1)[1]
    new = str(phone_home.agent(m.home, m.repo, resume=cid, program="agy"))
    pid = int(mux(m.home, "display", "-pt", old, "#{pane_pid}"))
    switch = {"id": "c1", "pid": pid, "conv": cid, "model": "shop-one", "effort": "", "was": ["", ""], "at": "going"}
    for pane, key, value in ((new, "conv", cid), (new, "made_for", "c1"), (old, "conv", cid), (old, "switch", json.dumps(switch))):
        mux(m.home, "set-option", "-p", "-t", pane, f"@mallee_{key}", value)
    mux(m.home, "set-option", "-pu", "-t", new, "@mallee_starting")
    until("not two that stay", lambda: alive(m, cid) == sorted((old, new)))
    return old, new, thread


def shown_two(w: Tab, *both: str) -> Json:
    """What the state shows of them: the one that was there first."""
    cut: Json = w.told("state", lambda e: e.get(CUT))[CUT]
    assert [side["pane"] for side in cut["sides"]] == list(both), f"not {both}: {cut}"
    return cut


def keeps(thread: str, cut: Json, stays: str) -> Json:
    return {"thread": thread, "id": cut["id"], "pane": stays, "sides": [{"pane": side["pane"], "pid": side["pid"]} for side in cut["sides"]]}


def only_one(m: Mallee, w: Tab, thread: str, stays: str, n: int, words: str = "And the fence, quick") -> None:
    """The hold is over: the page is with this one, and words reach it, once."""
    until(f"not {stays} alone", lambda: alive(m, thread.split(":", 1)[1]) == [stays])
    state = settled(w, lambda e: not e.get(CUT) and (e.get("target") or {}).get("pane") == stays and not e["busy"])
    said = w.ask("say", {"thread": thread, "target": state["target"], "text": words, "draft": "", "n": n})
    assert "result" in said, said
    until("words don't reach it", lambda: words in got(m, "agy")[stays])
    told_once(m, words)


def wakes_on_another(browser: Browser, m: Mallee) -> None:
    """17. Nobody has the thread, and a message goes with another model. With "never", with an old `from`, from a phone, and once its agent
    was woken elsewhere: refused, nobody started, the words kept. Then as it should be: one start, on that model."""
    t, pane, thread = begins(m, "agy")
    ends_terminal(m, t)
    mux(m.home, "kill-pane", "-t", pane)
    (m.home / RULES).write_text(f'"agy:{NEVER}" = "never, it is too dear"\n')
    cid = thread.split(":", 1)[1]
    phone = Phone(m.home, "connect", "--koala", "--sessions")
    try:
        now = runs(phone.opens(thread, runs=False))
        said = phone.ask("say", thread=thread, **to_hand(now, chosen("agy", "shop-one"), "Water the beds, quick"))
        assert "error" in said and said.get("code") == UNSUPPORTED, f"taken from a phone: {said}"
    finally: phone.close()
    with tab(m) as w:
        w.open(thread, runs=False)
        now, n = runs(settled(w)), 0
        def says(words: str, since: Json, to: Json) -> Json:
            nonlocal n
            n += 1
            return w.ask("say", {"thread": thread, "draft": "", "n": n, **to_hand(since, to, words)})
        def stays(words: str, said: Json, starts: int, *codes: str) -> None:
            refused(said, *codes)
            time.sleep(3)
            assert len(launched(m)) == starts, f"{words}: somebody was started: {launched(m)}"
            kept = w.ask("kept", {"thread": thread})["result"]
            assert words in kept["draft"] or any(s["text"] == words and s.get("failed") for s in kept["sent"]), f"{words!r} is lost: {kept}"
        said = says("Water the beds", now, chosen("agy", NEVER))
        stays("Water the beds", said, 1)
        assert "too dear" in said["error"], said
        said = says("Mow the lawn", chosen("agy", "shop-two"), chosen("agy", "shop-one"))
        stays("Mow the lawn", said, 1, "gone")   # (not `changed`: to a page that means that mallee never had the words)
        assert "another model" in said["error"], said
        woken = phone_home.agent(m.home, m.repo, resume=cid, program="agy")
        stays("Rake the leaves", says("Rake the leaves", now, chosen("agy", "shop-one")), 2, "gone")
        assert got(m, "agy")[woken] == [], f"typed into the one that was woken: {got(m, 'agy')}"
        mux(m.home, "kill-pane", "-t", woken)
        now = runs(settled(w, lambda e: not e.get("target")))
        said = says("Pick the plums, quick", now, chosen("agy", "shop-one"))
        assert "result" in said, said
        until("it never had the words", lambda: any("Pick the plums, quick" in told for told in got(m, "agy").values()), 40)
        time.sleep(3)
        assert len(launched(m)) == 3 and launched(m)[-1][1] == cid and "shop-one" in launched(m)[-1][2], launched(m)
        told_once(m, "Pick the plums, quick")


def no_second_agent(browser: Browser, m: Mallee, how: str) -> None:
    """18. While the old agent is being replaced, by a restart or a hand-over, a `say` that names no agent comes again and again: each
    is refused, as busy or as one whose agent the page has to look at again, and there is one start and no other."""
    t, pane, thread = begins(m, "agy")
    shop(m, "codex")
    with tab(m) as w:
        state = w.open(thread)
        (m.home / "slow").touch()
        about = {"thread": thread, "target": state["target"]}
        method, what = (SWITCH, about | to_switch(runs(state), chosen("agy", "shop-one"))) if how == "restart" else ("say", about | to_hand(runs(state), chosen("codex", ""), "Water the beds, quick"))
        asks, answers = asked_beside(w, method, what)
        until("the new one never began", lambda: goes(answers) and not_to(m, "agy", "Water the beds") and len(launched(m)) == 2, 60)
        for n in range(20):
            said = w.ask("say", {"thread": thread, "text": f"And the fence {n}", "draft": "", "n": n + 10})
            assert "error" in said and said.get("code") in ("busy", "gone"), f"at {n}: {said}"
            time.sleep(.2)
        assert len(launched(m)) == 2, launched(m)
        (m.home / "slow").unlink()
        asks.join(130)
        assert answers and "result" in answers[0], answers
        time.sleep(5)
        assert len(launched(m)) == 2 and pane not in panes(m), f"{launched(m)}, open {panes(m)}"
        all_of_it = json.dumps([got(m, agent) for agent in ("agy", "codex")])
        assert "And the fence" not in all_of_it, f"refused, and typed all the same: {all_of_it}"


def person_chooses(browser: Browser, m: Mallee, stays: str) -> None:
    """19. mallee dies while the new one comes up: both live and both are held. Told the wrong process, or asked by a phone, it closes
    nobody. The person keeps one: the other is closed, and words go again."""
    old, new, thread = two_have_it(m)
    with tab(m) as w:
        state = w.open(thread)
        cut = shown_two(w, old, new)
        said = w.ask("say", {"thread": thread, "target": state["target"], "text": "Water the beds", "draft": "", "n": 1})
        assert "error" in said and said.get("code") == CUT, f"held, and words went, or not said why: {said}"
        one = {"old": old, "new": new}[stays]
        wrong = keeps(thread, cut, one)
        wrong["sides"][0]["pid"] += 1
        refused(w.ask(KEEP, wrong), "changed")
    phone = Phone(m.home, "connect", "--koala", "--sessions")
    try:
        phone.opens(thread)
        said = phone.ask(KEEP, **keeps(thread, cut, one))
        assert "error" in said and said.get("code") == UNSUPPORTED, said
    finally: phone.close()
    time.sleep(2)
    assert alive(m, thread.split(":", 1)[1]) == sorted((old, new)), f"closed by a wrong press: {panes(m)}"
    with tab(m) as w:
        w.open(thread)
        said = w.ask(KEEP, keeps(thread, shown_two(w, old, new), one))
        assert "result" in said, said
        only_one(m, w, thread, one, 2)
    assert "Water the beds" not in json.dumps(got(m, "agy")), f"what was refused went by itself: {got(m, 'agy')}"


def turn_in_the_new_one(browser: Browser, m: Mallee) -> None:
    """20. mallee dies right before the old one is closed, and then the new one has a turn, typed into its own window: nobody is closed,
    and the choice says when that was."""
    old, thread = cut_off(m, "closing")
    both = alive(m, thread.split(":", 1)[1])
    assert old in both and len(both) == 2, f"not two: {both}, {launched(m)}"
    new = next(pane for pane in both if pane != old)
    since = time.time() * 1000
    typed_there(m, new, "Mow the lawn, quick")
    until("its turn never ended", lambda: "Done with it." in screen(m, new).split("Mow the lawn", 1)[-1])
    time.sleep(3)
    with tab(m) as w:
        w.open(thread)
        cut = w.told("state", lambda e: e.get(CUT) and (e[CUT]["sides"][1].get("acted") or 0) >= since)[CUT]
        first = cut["sides"][0].get("acted") or 0
        assert first < since, f"the old one did nothing since: {cut}"
    assert alive(m, thread.split(":", 1)[1]) == sorted((old, new)), f"one was closed: {panes(m)}"


def typed_there(m: Mallee, pane: str, words: str) -> None:
    """Straight into the agent's own window, past mallee."""
    mux(m.home, "send-keys", "-t", pane, "-l", words)
    mux(m.home, "send-keys", "-t", pane, "Enter")


@tells_all
def one_ends_itself(browser: Browser, m: Mallee, which: str) -> None:
    """21. One of the two ends: nobody has to choose any more, and a message goes to the other."""
    old, new, thread = two_have_it(m)
    gone, stays = (old, new) if which == "old" else (new, old)
    with tab(m) as w:
        w.open(thread)
        shown_two(w, old, new)
        mux(m.home, "kill-pane", "-t", gone)
        if which == "old":   # (the page was with that one; how long opening it is refused: quick_ended)
            until("it can't be opened any more", lambda: "result" in w.ask("open", {"thread": thread}), 10)
        only_one(m, w, thread, stays, 1)


@tells_all
def quick(browser: Browser, m: Mallee, when: str) -> None:
    """A person who doesn't wait: right after a thread was opened, after a switch, after one of two agents ended, words or a switch go at
    once with the state told last, and again until they are taken. Each no is a sure one, says why, and nothing of it is typed or started;
    within 10 s it goes, once. What the person is told is printed, with the time and what the page had then."""
    if when == "ended": old, new, thread = two_have_it(m)
    else:
        t, old, thread = begins(m, "agy")
        ends_terminal(m, t)
    cid, words, seen = thread.split(":", 1)[1], "And the fence, quick", []
    with tab(m) as w:
        w.open(thread)
        if when == "ended":
            shown_two(w, old, new)
            mux(m.home, "kill-pane", "-t", old)
            since = time.monotonic()
            while "result" not in (said := w.ask("open", {"thread": thread})):
                print(f"      opened again after {time.monotonic() - since:.2f} s: {said}", flush=True)
                refused_now(said)
                assert time.monotonic() - since < 10, f"can't be opened after 10 s: {said}"
                time.sleep(.1)
            print(f"      opened after {time.monotonic() - since:.2f} s", flush=True)
        if when == "switched":
            state = settled(w)
            assert "result" in w.ask(SWITCH, {"thread": thread, "target": state["target"], **to_switch(runs(state), chosen("agy", "shop-one"))})
            until("it was never switched", lambda: len(launched(m)) == 2 and len(alive(m, cid)) == 1, 40)
        begun, starts, since = len(launched(m)), len(launched(m)), time.monotonic()
        while True:
            state = w.told("state")
            if when == "opened_switch": said = w.ask(SWITCH, {"thread": thread, "target": state.get("target"), **to_switch(runs(state), chosen("agy", "shop-two"))})
            else: said = w.ask("say", {"thread": thread, "target": state.get("target"), "text": words, "draft": "", "n": len(seen) + 1})
            now = w.told("state")
            seen.append((round(time.monotonic() - since, 2), said.get("code"), said.get("error", "taken")))
            print(f"      {seen[-1]}\n        asked with {state.get('target')} {runs(state)}\n        told since {now.get('target')} {runs(now)}", flush=True)
            if "result" in said: break
            refused_now(said)
            assert len(launched(m)) == starts and words not in json.dumps(got(m, "agy")), f"refused, and done all the same: {said}"
            assert time.monotonic() - since < 10, f"still refused after 10 s: {seen}"
            time.sleep(.1)
        if when == "opened_switch": went(m, w, thread, "shop-two", begun)
        else:
            until("words don't reach it", lambda: words in json.dumps(got(m, "agy")), 20)
            told_once(m, words)


@tells_all
def helper_handed(browser: Browser, m: Mallee, where: str) -> None:
    """13, 22. A helper with a helper of its own is handed to another agent. In the terminal the new one has the words, once, and the name,
    the task, the lead and that helper, and the old one is closed. The page is refused: nothing is sent, and the helper stays as it is."""
    lead = m.agent("Count the pears")
    shop(m, "agy", "codex")
    old = m.agent("Paint the gate, quick", program="agy", parent=lead, name="gate", task="Paint the gate")
    own = m.agent("Sort the nails", name="nails", task="Sort the nails", parent=old)
    cid, words = launched(m)[0][1], "Water the beds, quick"
    before = len(launched(m))
    def there(said: Callable[[], Any]) -> None:
        seen = lambda: f"{said()}\nstarted {launched(m)}, open {panes(m)}, codex was told {got(m, 'codex')}"
        try: until("", lambda: words in json.dumps(got(m, "codex")) and old not in panes(m), 45)
        except AssertionError: raise AssertionError(f"never handed over: {seen()}") from None
        time.sleep(5)   # (words that come twice come by then)
        assert len(launched(m)) == before + 1 and launched(m)[-1][0] in panes(m), seen()
        new = launched(m)[-1][0]
        assert json.dumps(got(m, "codex")).count(words) == 1 and words not in json.dumps(got(m, "agy")), f"{seen()}, agy {got(m, 'agy')}"
        assert [label(m, new, key) for key in ("agent", "name", "task", "parent")] == ["codex", "gate", "Paint the gate", lead], f"{[label(m, new, key) for key in ('agent', 'name', 'task', 'parent')]}: {seen()}"
        assert label(m, own, "parent") == new, f"its own helper is with {label(m, own, 'parent')!r}, not {new}: {seen()}"
        rows = json.loads(subprocess.run([tui_terminal.BIN, "sub", "list", "--all", "--json"], cwd=m.repo, env=m.env, text=True, stdout=subprocess.PIPE, check=True).stdout)
        assert [(row["id"], row["agent"]) for row in rows if row["name"] == "gate"] == [(f"s{new[1:]}", "codex")], rows
    if where == "browser":
        its = lambda: [[label(m, pane, key) for key in ("agent", "name", "task", "parent")] for pane in (old, own)]
        was = its()
        with tab(m) as w:
            w.lists(f"agy:{cid}")
            w.open(f"agy:{cid}")
            state = settled(w, lambda e: e.get("target") and not e["busy"])
            said = w.ask("say", {"thread": f"agy:{cid}", "target": state["target"], "draft": words, "n": 1, **to_hand(runs(state), chosen("codex", ""), words)})
            refused_now(said)
            assert said["error"] == "A helper's agent is its lead's choice. Nothing was sent.", said
            time.sleep(5)
            kept = w.ask("kept", {"thread": f"agy:{cid}"})
        assert kept["result"]["draft"] == words, f"the words aren't kept: {kept}"
        assert len(launched(m)) == before and {old, own, lead} <= set(panes(m)) and its() == was, f"{launched(m)}, open {panes(m)}, {was} became {its()}"
        assert words not in json.dumps([got(m, "agy"), got(m, "codex")]), f"refused, and sent all the same: {got(m, 'agy')} {got(m, 'codex')}"
        return
    t = Terminal(m.home, cwd=m.repo)
    t.expect("PROJECTS")
    time.sleep(3)
    if "Count the pears" not in whole(t): t.click("main checkout")
    t.click("Count the pears")
    t.expect("gate agy")
    t.keys("C-Right")   # (its row is the first under its lead)
    t.expect("gate \u00b7 agy")
    time.sleep(3)
    types(t, HAND_OVER)
    types(t, words)
    said = feet(t, 6)
    there(lambda: f"{said}\n{whole(t)}")
    assert words not in boxed(t), f"they came back to the box: {whole(t)}"


@tells_all
def helper_kept(browser: Browser, m: Mallee, stays: str) -> None:
    """22. A helper with a helper of its own is switched in the terminal, which is killed as the new one comes up. Both are listed. The one
    that is kept has the name, the task, the lead and that helper."""
    lead = m.agent("Count the pears")
    shop(m, "agy")
    old = m.agent("Paint the gate, quick", program="agy", parent=lead, name="gate", task="Paint the gate")
    own = m.agent("Sort the nails", name="nails", task="Sort the nails", parent=old)
    cid = launched(m)[0][1]
    t = Terminal(m.home, cwd=m.repo)
    t.expect("PROJECTS")
    time.sleep(3)
    if "Count the pears" not in whole(t): t.click("main checkout")
    t.click("Count the pears")
    t.expect("gate agy")
    t.keys("C-Right")   # (its row is the first under its lead)
    t.expect("gate \u00b7 agy")
    time.sleep(3)
    (m.home / "slow").touch()
    t.keys("-l", "/model shop-one")   # (`sends` reads the box, and the helpers' panel stands beside it here)
    time.sleep(1)
    t.keys("Enter")
    until("the new one never began", lambda: len(launched(m)) == 2, 40)
    ends_terminal(m, t)
    (m.home / "slow").unlink()
    new = launched(m)[-1][0]
    time.sleep(4)
    assert alive(m, cid) == sorted((old, new)), f"{launched(m)}, open {panes(m)}"
    def listed() -> dict[str, str]:
        said = subprocess.run([tui_terminal.BIN, "sub", "list", "--all", "--json"], cwd=m.repo, env=m.env, text=True, stdout=subprocess.PIPE, check=True).stdout
        return {row["id"]: label(m, "%" + row["id"][1:], "parent") for row in json.loads(said)}
    thread, one = f"agy:{cid}", {"old": old, "new": new}[stays]
    with tab(m) as w:
        # one that was coming up as its mallee ended counts as starting for half a minute. Meanwhile the thread says that it is being
        # switched, though nobody does it any more, and takes no message
        w.lists(thread)
        w.open(thread)
        state = w.told("state", lambda e: (e.get("switch") or {}).get("at") == "going" and not e.get(CUT))
        said = w.ask("say", {"thread": thread, "target": state["target"], "text": "Mow the lawn", "draft": "", "n": 1})
        assert said.get("code") == "busy", f"in the half minute: {said}, {state['switch']}"
        # (the new one is in no list yet: End of the old one alone would leave it running)
        ends = w.ask("thread_ends", {"thread": thread})["result"]
        ended = w.ask("thread_end", {"thread": thread, "stamp": ends["stamp"]})
        assert ends["end"] == "The agent is being switched." and ended.get("error") == ends["end"] and {old, new} <= set(panes(m)), f"End in the half minute: {ends}, {ended}, open {panes(m)}"
        # in its lead's thread End would end it too: refused there as well, and it says which one
        above = next(row["parent"] for e in reversed(w.events) if e.get("event") == "home" for row in e["threads"] if row["thread"] == thread)
        led = w.ask("thread_ends", {"thread": above})["result"]
        assert led["end"] == "gate: The agent is being switched.", f"End of its lead in the half minute: {led}"
        print(f"      in the half minute: {state['switch']}, a message: {said}", flush=True)
        until(f"not both are the lead's: {listed()}", lambda: [listed().get("s" + pane[1:]) for pane in (old, new)] == [lead, lead], 45)
        assert "Mow the lawn" not in json.dumps(got(m, "agy")), f"refused, and typed all the same: {got(m, 'agy')}"
        said = w.ask(KEEP, keeps(thread, shown_two(w, old, new), one))
        assert "result" in said, said
        until("the other one was never closed", lambda: alive(m, cid) == [one])
        time.sleep(2)
    assert [label(m, one, key) for key in ("name", "task", "parent")] == ["gate", "Paint the gate", lead], [label(m, one, key) for key in ("name", "task", "parent")]
    assert label(m, own, "parent") == one, f"its own helper is with {label(m, own, 'parent')!r}, not {one}"


def stops_while_held(browser: Browser, m: Mallee, which: str) -> None:
    """23. Two have the conversation and both are at work, as words were typed into their windows. Stop stops the one it names, and only it."""
    old, new, thread = two_have_it(m)
    for pane in (old, new): typed_there(m, pane, "Mow the lawn")
    with tab(m) as w:
        state = w.open(thread)
        side = shown_two(w, old, new)["sides"][0 if which == "old" else 1]
        time.sleep(2)
        said = w.ask("interrupt", {"thread": thread, "target": state["target"] | {"pane": side["pane"], "pid": side["pid"]}})
        assert "result" in said, said
        until("it was never stopped", lambda: (m.home / "stopped").exists())
        time.sleep(3)
    assert set((m.home / "stopped").read_text().split()) == {side["pane"]}, (m.home / "stopped").read_text()
    assert alive(m, thread.split(":", 1)[1]) == sorted((old, new)), panes(m)


def closed_in_order(browser: Browser, m: Mallee) -> None:
    """24. mallee is closed as a person closes it, while the new one comes up: whoever is left, words reach one agent or the person is asked.
    (That the new one is then closed by itself is left out for now: switch-state.md, "Not in it".)"""
    old, thread = cut_off(m, "begun", orderly=True)
    time.sleep(3)
    left = alive(m, thread.split(":", 1)[1])
    assert left, f"both are gone: {launched(m)}"
    with tab(m) as w:
        w.open(thread)
        if len(left) == 2:
            said = w.ask(KEEP, keeps(thread, shown_two(w, old, next(p for p in left if p != old)), old))
            assert "result" in said, said
        only_one(m, w, thread, old, 1)


def closed_at_any_moment(browser: Browser, m: Mallee, part: int) -> None:
    """24. The same around the moment in which the new one takes the old one's place, 50 times in five parts, each a little later: never
    both gone. Each part has moments from all of that time."""
    t, pane, thread = begins(m, "agy")
    ends_terminal(m, t)
    cid, seen = thread.split(":", 1)[1], []
    for n in range(part, 50, PARTS):
        with tab(m) as w:
            state = w.open(thread)
            if state.get(CUT):
                said = w.ask(KEEP, keeps(thread, state[CUT], state[CUT]["sides"][n % 2]["pane"]))
                assert "result" in said, said
                until("the other one was never closed", lambda: len(alive(m, cid)) == 1)
                state = w.told("state", lambda e: not e.get(CUT) and (e.get("target") or {}).get("pane") == alive(m, cid)[0])
            before, other = len(launched(m)), "shop-one" if state["model"] != "shop-one" else "shop-two"
            what = {"thread": thread, "target": state["target"], **to_switch(runs(state), chosen("agy", other))}
            _, answers = asked_beside(w, SWITCH, what)
            until(f"round {n}: never begun", lambda: goes(answers) and len(launched(m)) > before, 40, lambda _: time.sleep(.005))
            time.sleep(n * .06)
            ends(m, orderly=True)
        time.sleep(1)
        seen.append(len(alive(m, cid)))
        assert seen[-1] in (1, 2), f"round {n}: {seen[-1]} have the conversation: {launched(m)[before - 1:]}, open {panes(m)}"
        m.start()
    print(f"      left with one {seen.count(1)} times, with two {seen.count(2)} times", flush=True)


# --- The frame itself, on calls that there are already: green on 0.4.5

def the_frame(browser: Browser, m: Mallee) -> None:
    """The tab opens the thread and is told its agent, model and target; the same key twice, once cut, types once; a phone opens it
    too; the shop's models are listed; and a call that there isn't is refused as unsupported."""
    t, pane, thread = begins(m, "agy")
    with tab(m) as w:
        state = w.open(thread)
        assert state["agent"] == "agy" and state["target"]["pane"] == pane, state
        listed = {a["name"]: [model["id"] for model in a["models"]] for a in w.told("agents")["agents"]}
        assert listed["agy"] == list(LISTED), listed
        what, key = {"thread": thread, "target": state["target"], "text": "And the fence, quick", "draft": "", "n": 1}, str(uuid.uuid4())
        w.ask("say", what, key, cut=True)
        again = [w.ask("say", what, key) for _ in range(2)]
        assert "result" in again[0] and again[0] == again[1], again
        refused(w.ask("no-such-call", {"thread": thread}), UNSUPPORTED)
    time.sleep(3)
    assert got(m, "agy")[pane] == ["Paint the gate, quick", "And the fence, quick"], got(m, "agy")
    phone = Phone(m.home, "connect", "--koala", "--sessions")
    try: assert phone.opens(thread)["target"]["pane"] == pane
    finally: phone.close()
    ends_terminal(m, t)
    assert pane in panes(m), "the agent ended with the terminal"
    assert begins_beside(m, "agy", "Rake the leaves, quick") != thread
    assert len(launched(m)) == 2, launched(m)


def each(play: Play, *of: Any) -> dict[str, Callable[[Browser], None]]:
    def one(what: Any) -> Callable[[Browser], None]: return with_mallee(lambda browser, m: play(browser, m, what))
    return {f"{play.__name__}_{what}": one(what) for what in of}


if __name__ == "__main__":
    ends_cleanly()
    alone = (the_frame, phones_are_refused, own_shell_lives, wrong_names, pi_wants_a_second_yes, message_meanwhile, once_by_its_key, file_is_private,
             goes_with_its_message, window_closed, wakes_on_another, turn_in_the_new_one, closed_in_order)
    failed = {"what_waited_done": with_mallee(lambda browser, m: what_waited(browser, m, False)),
              "what_waited_failed": with_mallee(lambda browser, m: what_waited(browser, m, True))}
    main(once({play.__name__: with_mallee(play) for play in alone} | failed
              | each(still_asks, *RESTARTED) | each(ended_in_the_middle, "going", "begun", "closing", "replaced")
              | each(races, *range(PARTS)) | each(closed_at_any_moment, *range(PARTS)) | each(no_second_agent, "restart", "hand_over")
              | each(helper_handed, "terminal", "browser") | each(first_press, *range(PARTS))
              | each(quick, "opened", "opened_switch", "switched", "ended")
              | each(first_words, *(f"{agent}_{old}" for agent in ("claude", "codex") for old in ("rests", "ended")))
              | {name: scene for play in (person_chooses, one_ends_itself, helper_kept, stops_while_held) for name, scene in each(play, "old", "new").items()}))
