"""One agent ends or makes room for another, as a person has it in the terminal: whoever is there before is not lost for one that never
comes up, nor closed in the middle of its turn; an agent left over is found; from a helper that ended the way goes back to its lead.
Scripted agents: python3 tests/switch_ends.py <mallee> --browser=chromium [--side=6] [part of a scene's name ...]"""
from __future__ import annotations

from contextlib import contextmanager
import http.client
import json
import os
from pathlib import Path
import queue
import signal
import subprocess
import threading
import time
from typing import Any, Callable, Iterator, Optional
import uuid

from playwright.sync_api import Browser

from phone_home import mux
from switch_terminal import RESTARTED, SWITCHED, boxed, changed, feet, got, launched, panes, put_in, rests, right_of, screen, sends, typed, whole
import tui_terminal
from tui_terminal import Terminal, ends_cleanly
from web_harness import Mallee, main, until
from web_long import begins_in_terminal, once
from web_pages import with_mallee

Json = dict[str, Any]


def chosen(agent: str, model: str, effort: str = "") -> Json: return {"agent": agent, "model": model, "effort": effort}
LISTED = ("shop-one", "shop-two", "shop-never")
# switch_terminal's stand-in, that besides lists the shop's models and, with "slow" there, comes up only once that is gone; and stops at Escape or Ctrl-C
SLOW = changed(SWITCHED,
    ('if sys.argv[1:2] == ["models"] or not os.isatty(0)', f'if sys.argv[1:2] == ["models"]: sys.exit(print("\\n".join({LISTED!r})))\nif not os.isatty(0)'),
    ('if old and (home / "fails").exists()', 'while (home / "slow").exists(): time.sleep(.05)\nif old and (home / "fails").exists()'),
    # ("says": the model that its replies name, as the real one's do)
    ('sessionId=cid, cwd=cwd, timestamp=stamp(), message=dict(role=role,', 'sessionId=cid, cwd=cwd, timestamp=stamp(), message=dict(role=role, '
     '**(dict(model=(home / "says").read_text(), usage=dict(input_tokens=1, output_tokens=1)) if role != "user" and (home / "says").exists() else {}),'),
    # (and what is typed into it as a command it writes down, here 3 s late)
    ('json.dumps([pane, words]) + "\\n")\n            elif words:\n', '''json.dumps([pane, words]) + "\\n")
            if words.startswith(("/model", "/effort")) and (home / "says").exists():
                name, _, rest = words.partition(" ")
                line = f"<command-name>{name}</command-name>\\n<command-message>{name[1:]}</command-message>\\n<command-args>{rest}</command-args>"
                __import__("threading").Timer(3, lambda line=line: write(log, json.dumps(dict(type="user", uuid=f"{cid}-{time.time_ns()}", sessionId=cid, cwd=cwd, timestamp=stamp(), message=dict(role="user", content=line))) + "\\n")).start()
            elif words.startswith(("/model", "/effort", "/thinking")): pass
            elif words:
'''),
    ('        elif part.startswith("\\033"): pass\n', '''        elif part in ("\\033", "\\x03") and now:
            shown, now = [*shown, "  Interrupted"], ""
            write(home / "stopped", pane + "\\n")
        elif part.startswith("\\033"): pass
'''))


class Tab:
    """One window of the browser, without a page: its key, its stream, and what it asks."""

    def __init__(self, m: Mallee, name: str = ""):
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

    def post(self, path: str, body: Json) -> Json:
        to = http.client.HTTPConnection(self.host, timeout=150)
        try:
            to.request("POST", path, json.dumps(body), {"Content-Type": "application/json", "Origin": f"http://{self.host}", "X-Mallee-Key": self.key})
            said: Json = json.loads(to.getresponse().read())
            return said
        finally: to.close()

    def ask(self, method: str, params: Json, key: str = "") -> Json:
        return self.post("/api/do", {"stream": self.stream, "method": method, "params": params, "key": key or str(uuid.uuid4())})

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


def told_once(m: Mallee, *words: str) -> dict[str, list[str]]:
    """Each was typed once, into one agent of all."""
    all_of_it = {agent: got(m, agent) for agent in {row[0] for row in map(json.loads, (m.home / "begun").read_text().splitlines())}}
    for one in words:
        times = sum(said.count(one) for panes_ in all_of_it.values() for said in panes_.values())
        assert times == 1, f"{one!r} was typed {times} times: {all_of_it}"
    return {pane: said for panes_ in all_of_it.values() for pane, said in panes_.items()}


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


def label(m: Mallee, pane: str, key: str) -> str: return str(mux(m.home, "display", "-pt", pane, f"#{{@mallee_{key}}}")) if pane in panes(m) else ""


def typed_there(m: Mallee, pane: str, words: str) -> None:
    """Straight into the agent's own window, past mallee."""
    mux(m.home, "send-keys", "-t", pane, "-l", words)
    mux(m.home, "send-keys", "-t", pane, "Enter")
Play = Callable[..., None]


def each(play: Play, *of: Any) -> dict[str, Callable[[Browser], None]]:
    def one(what: Any) -> Callable[[Browser], None]: return with_mallee(lambda browser, m: play(browser, m, what))
    return {f"{play.__name__}_{what}": one(what) for what in of}
RECAP = "Goal: the gate gets painted."
# switch_terminal's stand-in, that besides is known to ps by its name, as the real ones are, and writes a recap when asked for one
NAMED = changed(SWITCHED, ("import json, os, re, select, subprocess, sys, textwrap, time, tty\n", f"""import json, os, re, select, subprocess, sys, textwrap, time, tty
if sys.argv[1:2] == ["-p"]: time.sleep(3); sys.stdin.read(); sys.exit(print({RECAP!r}))
open("/proc/self/comm", "w").write(os.path.basename(sys.argv[0]))
"""))


def named(m: Mallee, *agents: str) -> None:
    for agent in agents:
        shop(m, agent)
        (m.home / "bin" / agent).write_text(NAMED)


def refused_beside(browser: Browser, m: Mallee, agent: str) -> None:
    """One of the same kind stands open in the folder, begun by hand and without hooks, since before the thread's last words. The
    thread's own agent has ended: which conversation the open one shows can't be known (codex goes on in another file after an edited
    message), so words from the page are refused and start nothing. With the other one closed the same words take the thread up again."""
    m.agent("Count the pears")
    named(m, agent)
    (m.home / "late").touch()   # (agy: with nothing open)
    beside = mux(m.home, "new-session", "-d", "-x", "140", "-y", "45", "-s", "own", "-c", str(m.repo), "-P", "-F", "#{pane_id}", "bash", "--norc")
    mux(m.home, "send-keys", "-t", beside, "-l", f"(exec -a {agent} python3 {m.home}/bin/{agent})")
    mux(m.home, "send-keys", "-t", beside, "Enter")
    until("it never began", lambda: (m.home / "launched").exists() and launched(m))
    time.sleep(1.5)
    mux(m.home, "send-keys", "-t", beside, "-l", "Sort the nails, quick")
    mux(m.home, "send-keys", "-t", beside, "Enter")
    until("its turn never ended", lambda: "Done with it." in screen(m, beside))
    (m.home / "late").unlink()
    time.sleep(3)
    thread = begins_beside(m, agent, "Paint the gate, quick")
    pane, cid, _ = launched(m)[1]
    mux(m.home, "kill-pane", "-t", pane)
    time.sleep(2)
    assert beside in panes(m), "the one beside is gone: this shows nothing"
    with tab(m) as w:
        w.lists(thread)
        w.open(thread, runs=False)
        def says(n: int) -> dict:
            said = w.ask("say", {"thread": thread, "text": "Water the beds, quick", "draft": "", "n": n})
            print(f"      {n}, an {agent} begun by hand {'open' if beside in panes(m) else 'closed'}: {json.dumps(said)}", flush=True)
            return said
        said = says(1)
        for part in ("doesn't say which conversation it shows", "Nothing was sent"): assert part in json.dumps(said), said
        assert "result" not in said, said
        time.sleep(5)
        assert len(launched(m)) == 2, f"one was started all the same: {launched(m)}"
        assert got(m, agent)[beside] == ["Sort the nails, quick"], got(m, agent)
        mux(m.home, "kill-pane", "-t", beside)
        until("it is still there", lambda: beside not in panes(m))
        time.sleep(2)
        said = says(2)
        assert "result" in said, said
        until("nobody took it up", lambda: len(launched(m)) == 3, 30)
        until("it never had the words", lambda: got(m, agent).get(launched(m)[2][0], []).count("Water the beds, quick") == 1, 30)
    assert launched(m)[2][1] == cid, f"another conversation: {launched(m)}"


def file_is_the_persons(browser: Browser, m: Mallee) -> None:
    """A hand-over's file is 0600 and the folder it is in 0700: when it is written, and once the recap is put into it."""
    t, pane, thread = begins(m, "claude")
    named(m, "claude", "codex")
    t.keys("-l", "/harness codex")
    time.sleep(1)
    t.keys("Enter")
    time.sleep(2)
    sends(t, "Water the beds, quick")
    seen: dict[tuple[bool, str, str], None] = {}
    def looks() -> bool:
        for file in m.root.rglob("handoffs/**/*.md"):
            seen[("## Recap" in file.read_text(), f"{file.stat().st_mode & 0o777:o}", f"{file.parent.stat().st_mode & 0o777:o}")] = None
        return any(recap for recap, _, _ in seen)
    until("no recap was ever put in", looks, 40)
    print("      (with its recap, the file, its folder):", list(seen), flush=True)
    assert {recap for recap, _, _ in seen} == {False, True}, f"not seen before and after: {list(seen)}"
    assert all((file, folder) == ("600", "700") for _, file, folder in seen), f"others can read: {list(seen)}"


def opened(m: Mallee, title: str) -> Terminal:
    """The terminal, with this thread in front."""
    t = Terminal(m.home, cwd=m.repo)
    t.expect("PROJECTS")
    time.sleep(3)
    if title not in whole(t): t.click("main checkout")
    t.click(title)
    return t


def steps_to(t: Terminal, name: str) -> None:
    t.keys("C-Right")
    t.expect(f"{name} \u00b7 claude")


def who_has(m: Mallee, t: Terminal, words: str, panes_of: dict[str, str]) -> dict[str, int]:
    """Said to whoever is in front now: who was told."""
    t.keys("-l", words)
    time.sleep(1)
    t.keys("Enter")
    time.sleep(4)
    return {name: m.words(pane).count(words) for name, pane in panes_of.items()}


def back_from_ended(browser: Browser, m: Mallee, how: str) -> None:
    """The helper in front ends, and Ctrl+Left: the main agent is there, and has what is said next. "own": the one that ends has a
    helper of its own, which is not where it goes."""
    count, which, when = how.split("_")
    lead = m.agent("Count the pears")
    its = {"lead": lead, "nails": m.agent("Sort the nails", name="nails", task="Sort the nails", parent=lead)}
    if count == "2": its["plums"] = m.agent("Sort the plums", name="plums", task="Sort the plums", parent=lead)
    if which == "own": its["screws"] = m.agent("Sort the screws", name="screws", task="Sort the screws", parent=its["nails"])
    t = opened(m, "Count the pears")
    t.expect("nails claude")
    steps_to(t, "nails")
    if which == "second": steps_to(t, "plums")
    time.sleep(2)
    mux(m.home, "kill-pane", "-t", its["plums" if which == "second" else "nails"])
    time.sleep(float(when))
    t.keys("C-Left")
    time.sleep(3)
    shown = whole(t)
    had = who_has(m, t, "Rake the leaves", its)
    print(f"      {how} s after, the words went: {had}", flush=True)
    assert had == {name: int(name == "lead") for name in its}, f"{had}; after Ctrl+Left:\n{shown}\nafter the words:\n{whole(t)}"


def left_for_another(browser: Browser, m: Mallee) -> None:
    """From the ended helper another thread is opened, one without helpers: 4 s later nothing leads back from it to the main agent of
    the thread before, and it has what is said."""
    lead = m.agent("Count the pears")
    its = {"lead": lead, "nails": m.agent("Sort the nails", name="nails", task="Sort the nails", parent=lead), "other": m.agent("Weigh the apples")}
    t = opened(m, "Count the pears")
    t.expect("nails claude")
    steps_to(t, "nails")
    time.sleep(2)
    mux(m.home, "kill-pane", "-t", its["nails"])
    time.sleep(5)
    if "Weigh the apples" not in whole(t):
        t.keys("C-s")   # (the helpers' column stands where the list was)
        time.sleep(1.5)
    t.click("Weigh the apples")
    t.expect("Reply to Weigh the apples")
    time.sleep(4)
    t.keys("C-Left")
    time.sleep(3)
    shown = whole(t)
    had = who_has(m, t, "Rake the leaves", its)
    print(f"      the words went: {had}", flush=True)
    assert had == {"lead": 0, "nails": 0, "other": 1}, f"{had}; after Ctrl+Left:\n{shown}"
    assert "back to it" not in shown and "nails claude" not in shown, f"the rows of the thread before are still there:\n{shown}"


def ended_row_clicked(browser: Browser, m: Mallee) -> None:
    """The ended helper's row is clicked, with words begun in the box: they stay, and Ctrl+Left still goes to the main agent."""
    lead = m.agent("Count the pears")
    its = {"lead": lead, "nails": m.agent("Sort the nails", name="nails", task="Sort the nails", parent=lead)}
    t = opened(m, "Count the pears")
    t.expect("nails claude")
    steps_to(t, "nails")
    time.sleep(2)
    mux(m.home, "kill-pane", "-t", its["nails"])
    time.sleep(5)
    assert "nails claude" in whole(t), f"its row is not there to be clicked:\n{whole(t)}"
    t.keys("-l", "Mow the lawn")
    time.sleep(1)
    t.click("nails claude")
    time.sleep(2)
    shown = whole(t)
    print("      it says:", shown.splitlines()[-1].strip(), flush=True)
    assert "Mow the lawn" in shown and "Reply to Sort the nails" in shown, f"the words or the thread are gone:\n{shown}"
    t.keys("C-u")
    t.keys("C-Left")
    time.sleep(3)
    had = who_has(m, t, "Rake the leaves", its)
    assert had == {"lead": 1, "nails": 0}, f"{had}\n{whole(t)}"


def main_ended_too(browser: Browser, m: Mallee) -> None:
    """The helper in front has ended, and the main agent as well: Ctrl+Left says something, and what stands on the screen stays."""
    lead = m.agent("Count the pears")
    nails = m.agent("Sort the nails", name="nails", task="Sort the nails", parent=lead)
    m.agent("Weigh the apples")   # (else its tmux ends with them)
    t = opened(m, "Count the pears")
    t.expect("nails claude")
    steps_to(t, "nails")
    time.sleep(2)
    for pane in (nails, lead): mux(m.home, "kill-pane", "-t", pane)
    time.sleep(5)
    before = whole(t)
    t.keys("C-Left")
    time.sleep(3)
    shown = whole(t)
    print("      before:", before.splitlines()[-1].strip(), "\n      it says:", shown.splitlines()[-1].strip(), flush=True)
    assert "Reply to Sort the nails" in shown or "Reply to Count the pears" in shown, f"neither thread is there:\n{shown}"
    assert shown.splitlines()[-1] != before.splitlines()[-1], f"nothing is said:\n{shown}"


def pi_picked_twice(browser: Browser, m: Mallee, how: str) -> None:
    """pi is picked in place of a claude that asks, of one in auto, and for a fork: once, and it says that pi never asks; words go to
    claude still. Picked twice, they go to pi."""
    t, pane, thread = begins(m, "claude")
    named(m, "pi")
    if how == "auto": put_in(m, "claude", pane, "auto")
    time.sleep(2)
    pick = "/fork pi" if how == "fork" else "/harness pi"
    sends(t, pick)
    said = feet(t, 4)
    print("      the first pick says:", said, flush=True)
    assert any("Pick pi again" in one for one in said), f"nothing said: {said}\n{whole(t)}"
    sends(t, "And the fence, quick")
    until("the words went nowhere", lambda: any("And the fence, quick" in words for words in got(m, "claude").values()), 20)
    rests(m, "claude", pane, t)
    assert len(launched(m)) == 1, f"one pick started it: {launched(m)}"
    time.sleep(4)
    sends(t, pick)
    said = feet(t, 3)
    if any("Pick pi again" in one for one in said): sends(t, pick)   # (words between the two: it asks once more)
    time.sleep(2)
    sends(t, "Mow the lawn, quick")
    try: until("pi never had the words", lambda: any("Mow the lawn, quick" in " ".join(words) for words in got(m, "pi").values()), 15)
    except AssertionError as e: raise AssertionError(f"{e}; {launched(m)}, claude {got(m, 'claude')}, pi {got(m, 'pi')}\n{whole(t)}" + "".join(screen(m, row[0]) for row in launched(m)[1:] if row[0] in panes(m)))
    time.sleep(3)
    assert len(launched(m)) == 2 and (pane in panes(m)) == (how == "fork"), f"{launched(m)}, open {panes(m)}"
WORDS, MODEL, HAND_OVER = "Water the beds, quick", "/model shop-one", "/harness codex"


def types(t: Terminal, words: str) -> None:
    """Straight into the box: what `sends` reads there isn't right beside the helpers' panel."""
    t.keys("-l", words)
    time.sleep(1)
    t.keys("Enter")
    time.sleep(1.5)


def goes_over(m: Mallee, t: Terminal, how: str) -> str:
    """The new agent's pane, with nothing on its screen as long as "slow" is there."""
    (m.home / "slow").touch()
    types(t, MODEL if how == "model" else HAND_OVER)
    if how != "model": types(t, WORDS)
    until("the new one never began", lambda: len(launched(m)) == 2, 30)
    return launched(m)[-1][0]


def runs_on(m: Mallee, pane: str) -> tuple[str, str]: return label(m, pane, "model"), label(m, pane, "effort")


BOTH = ("started", "gone", "noted")   # the model and the effort are sure


def same_again(browser: Browser, m: Mallee, how: str) -> None:
    """The model alone, then the effort alone: its pane says both ("marked"). Ended, and written to ("started"): it is started once more,
    on its conversation, with both; also where its pane was closed meanwhile ("gone"), and where only
    0.4.8's note on that pane says them ("noted"). After a reply on them ("replied") with the model alone: no reply says its effort, and the person may
    have set another in claude itself. After one by another model ("changed") with neither."""
    (m.home / "says").write_text("claude-sonnet-5-6")
    t, pane, thread = begins(m, "claude")
    sends(t, "/model opus")
    until("the model was never marked", lambda: runs_on(m, pane)[0] == "opus")
    time.sleep(2)
    sends(t, "/effort high")
    until("the effort was never marked", lambda: runs_on(m, pane)[1] == "high")
    assert runs_on(m, pane) == ("opus", "high") and typed(m)[0] == "/model opus" and typed(m)[-1] == "/effort high", f"{runs_on(m, pane)} {typed(m)}"
    if how == "marked": return
    time.sleep(5)   # (claude's own lines for both are there by now, later than mallee's mark)
    if how in ("replied", "changed"):
        (m.home / "says").write_text("claude-opus-5-6" if how == "replied" else "claude-haiku-5-5")
        sends(t, "Rake the leaves, quick")
        until("it never took the words", lambda: "Rake the leaves, quick" in got(m, "claude").get(pane, []))
        rests(m, "claude", pane, t)
    os.kill(int(str(mux(m.home, "display", "-pt", pane, "#{pane_pid}"))), signal.SIGKILL)
    t.expect("your next message goes on")
    kept = Path(m.env.get("XDG_CONFIG_HOME") or m.home / ".config") / "mallee" / "chosen"
    was = kept.read_text()
    if how == "gone":
        mux(m.home, "kill-pane", "-t", pane)
        time.sleep(3)
    if how == "noted":
        mux(m.home, "set-option", "-p", "-t", pane, "@mallee_chosen", was.strip().split("\t")[1])
        kept.write_text("")
    before = launched(m)
    sends(t, "And the fence, quick")
    until("it was never started again", lambda: len(launched(m)) > len(before))
    time.sleep(3)
    now = launched(m)
    assert len(now) == len(before) + 1 and f"claude:{now[-1][1]}" == thread, f"not once more on its conversation: {now}"
    if how == "changed": assert "--model" not in now[-1][2] and "--effort" not in now[-1][2], f"started on what isn't sure: {now[-1][2]}"
    else:
        assert "--model opus" in now[-1][2], f"started again without the model it was on: {now[-1][2]}"
        assert ("--effort high" in now[-1][2]) == (how in BOTH) and now[-1][2].count("--effort") == (how in BOTH), f"{how}: another effort than is sure: {now[-1][2]}"
    if how == "noted": until("the old note was never taken over", lambda: '"model":"opus"' in kept.read_text())


def own_effort_kept(browser: Browser, m: Mallee) -> None:
    """One window, two threads: this one on high, then the other on low. Back in this one, at work, another model is chosen alone: its
    effort is still high, on its pane too, and nothing is typed for it."""
    t, other, _ = begins(m, "claude")
    begins_beside(m, "claude", "Sort the nails, quick")
    pane = launched(m)[-1][0]

    def goes_to(title: str) -> None:
        if title not in whole(t): t.click("main checkout")
        t.click(title)
        until(f"{title} never opened", lambda: title in right_of(t))
        time.sleep(3)

    def is_on(pane: str, model: str, effort: str) -> None:
        sends(t, f"/model {model} {effort}")
        until(f"never on {model} and {effort}", lambda: runs_on(m, pane) == (model, effort))
        time.sleep(2)

    goes_to("Sort the nails")
    is_on(pane, "sonnet", "high")
    goes_to("Paint the gate")
    is_on(other, "sonnet", "low")
    goes_to("Sort the nails")
    sends(t, "Rake the leaves")
    until("it never went to work", lambda: "Smooshing" in screen(m, pane))
    time.sleep(4)   # (longer than a message is news)
    lines = typed(m)
    sends(t, "/model opus")
    time.sleep(2)
    assert typed(m) == lines, f"typed while it was at work: {typed(m)}"
    (m.home / "go").touch()
    until("the model never came", lambda: runs_on(m, pane)[0] == "opus")
    time.sleep(2)
    assert runs_on(m, pane) == ("opus", "high"), f"its pane says another effort than its own: {runs_on(m, pane)}, typed {typed(m)[len(lines):]}"
    assert typed(m)[len(lines):] == ["/model opus"], f"more was typed than the model: {typed(m)[len(lines):]}"
    assert runs_on(m, other) == ("sonnet", "low"), f"the other thread's was changed: {runs_on(m, other)}"


def never_comes_up(browser: Browser, m: Mallee, how: str) -> None:
    """No clock closes the old agent. After half a minute with nothing on the new one's screen: the old one is there, the new one, told
    nothing, is closed, mallee says so, and the message is in the box again. An Enter sends it to the old one, once."""
    agent = "agy" if how == "model" else "claude"
    t, old, _ = begins(m, agent)
    shop(m, "codex")
    time.sleep(3)
    new = goes_over(m, t, how)
    end, seen = time.monotonic() + 45, ""
    while time.monotonic() < end and "didn't come up" not in seen:
        seen = whole(t)
        assert old in panes(m), f"the old one was closed for one that never showed itself:\n{seen}"
        time.sleep(.3)
    said = "The new agy didn't come up. The old one stays." if how == "model" else "codex didn't come up. claude stays."
    assert said in seen, f"not said:\n{seen}"
    until("the new one, told nothing, is still there", lambda: new not in panes(m), 10)
    (m.home / "slow").unlink()
    time.sleep(3)
    assert old in panes(m) and len(launched(m)) == 2, f"open {panes(m)}, {launched(m)}"
    if how == "model": types(t, WORDS)
    else:
        assert boxed(t) == WORDS, f"the message isn't in the box: {boxed(t)!r}\n{whole(t)}"
        t.keys("Enter")
    until("the old one never had the words", lambda: WORDS in got(m, agent)[old], 20)
    rests(m, agent, old, t)
    told_once(m, WORDS)
    assert len(launched(m)) == 2, f"another one was started: {launched(m)}"


def works_meanwhile(browser: Browser, m: Mallee, agent: str) -> None:
    """At rest as another agent is picked, and its turn begins while that one comes up: it is not closed in the middle of it, and the
    turn comes to its end. The other one is closed, the message was told to nobody and is in the box again, so that not two have the
    conversation. (pi has no hooks here: only its screen says that it works)"""
    t, old, _ = begins(m, agent)
    shop(m, "codex")
    time.sleep(3)
    new = goes_over(m, t, "hand_over")
    time.sleep(4)
    typed_there(m, old, "Mow the lawn")
    until("its turn never began", lambda: "Mow the lawn" in got(m, agent)[old])
    time.sleep(2)
    (m.home / "slow").unlink()   # (codex is up)
    end = time.monotonic() + 12
    while time.monotonic() < end:
        assert old in panes(m), f"closed in the middle of its turn:\n{whole(t)}"
        time.sleep(.2)
    (m.home / "go").touch()
    until("its turn never ended", lambda: old in panes(m) and "Done with it." in screen(m, old).split("Mow the lawn", 1)[-1], 20, lambda _: time.sleep(.05))
    time.sleep(3)   # (nor is it told, or closed, once it is at rest again)
    assert old in panes(m) and new not in panes(m), f"open {panes(m)}, old {old}, new {new}:\n{whole(t)}"
    everyone = {who: got(m, who) for who in (agent, "codex")}
    assert not any(WORDS in said for of in everyone.values() for rows in of.values() for said in rows), f"told, though nothing went over: {everyone}"
    assert boxed(t) == WORDS, f"the message isn't in the box: {boxed(t)!r}\n{whole(t)}"


def slow_but_up(browser: Browser, m: Mallee, how: str) -> None:
    """One that needs 20 s, and then does come up, takes the other's place: the old one is there until then and closed after, and the
    message is told once, to the new one."""
    agent, to = ("agy", "agy") if how == "model" else ("claude", "codex")
    t, old, _ = begins(m, agent)
    shop(m, "codex")
    time.sleep(3)
    new = goes_over(m, t, how)
    end = time.monotonic() + 20
    while time.monotonic() < end:
        assert {old, new} <= set(panes(m)), f"one was closed before the new one was up: open {panes(m)}, old {old}, new {new}"
        time.sleep(.2)
    (m.home / "slow").unlink()
    until("the old one was never closed, though the new one is up", lambda: old not in panes(m), 15)
    if how == "model":
        rests(m, to, new, t)
        types(t, WORDS)
    until("the new one never had the words", lambda: WORDS in got(m, to).get(new, []), 20)
    rests(m, to, new, t)
    told_once(m, WORDS)
    assert new in panes(m) and len(launched(m)) == 2, f"open {panes(m)}, {launched(m)}"


def helper_found(browser: Browser, m: Mallee, how: str) -> None:
    """A helper is switched, and mallee killed, or left by /quit, as the new one comes up. Both live, neither is closed or told anything
    by itself. The old one is the lead's helper as before, and the new one stands beside it, where a person finds it: it can be opened, and a
    Stop closes it, and only it. (which one stays, by the choice: switch_calls.py, helper_kept)"""
    way, end = how.rsplit("_", 1)
    lead = m.agent("Count the pears")
    shop(m, "agy", "codex")
    old = m.agent("Paint the gate, quick", program="agy", parent=lead, name="gate", task="Paint the gate")
    t = opened(m, "Count the pears")
    t.expect("gate agy")
    t.keys("C-Right")   # (its row is the first under its lead)
    t.expect("gate \u00b7 agy")
    time.sleep(3)
    new = goes_over(m, t, way)
    if end == "killed": ends_terminal(m, t)
    else:
        types(t, "/quit")
        until("/quit never ended it", lambda: not terminals(m), 40)
    (m.home / "slow").unlink()
    until("it never came up", lambda: screen(m, new).strip())
    time.sleep(31)   # (as long as one counts as starting)
    t = opened(m, "Count the pears")
    said = subprocess.run([tui_terminal.BIN, "sub", "list", "--all", "--json"], cwd=m.repo, env=m.env, text=True, stdout=subprocess.PIPE, check=True).stdout
    assert {old, new} <= set(panes(m)), f"one was closed: open {panes(m)}, old {old}, new {new}"
    listed = {row["id"]: row["name"] for row in json.loads(said)}
    assert listed.get(f"s{old[1:]}") == "gate" and f"s{new[1:]}" in listed, f"not both are listed: {said}"
    assert [label(m, one, "parent") for one in (old, new)] == [lead, lead], f"not both are the lead's: {[label(m, one, 'parent') for one in (old, new)]}"
    with tab(m) as w:
        has = lambda e: e.get("event") == "home" and any((row.get("at") or "").endswith("#" + new) for row in e["threads"])
        try: home = next((e for e in reversed(w.events) if has(e)), None) or w.until(has, 15)
        except AssertionError as e: raise AssertionError(f"{new} runs, and stands in no list; its parent is {label(m, new, 'parent')!r}") from e
        thread = next(row["thread"] for row in home["threads"] if (row.get("at") or "").endswith("#" + new))
        assert w.open(thread)["target"]["pane"] == new
    program = "agy" if way == "model" else "codex"
    row = f"{program}-{new[1:]} {program}"
    t.expect("gate agy")
    t.expect(row)
    if end == "killed":   # as a person: Stop in the menu of its row in the list
        if "PROJECTS" not in whole(t): t.keys("C-z", "e")   # (beside a lead's helpers the list is hidden at this width)
        t.expect("PROJECTS")
        t.expect(name := row.split()[0])
        time.sleep(1)
        y, x = next((y, line.index(name) + 2) for y, line in enumerate(whole(t).splitlines(), 1) if name in line[:32])
        t.tmux("send-keys", "-H", "-t", t.target, *(f"{b:02x}" for b in f"\033[<2;{x};{y}M\033[<2;{x};{y}m".encode()))
        t.expect("Delete\u2026")
        time.sleep(1)   # (as a person: tmux 3.4 loses a press right after the other button)
        t.click("Stop")
        said = whole(t)
    else: said = subprocess.run([tui_terminal.BIN, "sub", "stop", f"s{new[1:]}"], cwd=m.repo, env=m.env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT).stdout
    until(f"its Stop never closed it: {said}", lambda: new not in panes(m), 15)
    # (in the list on the left, or among the lead's helpers on the right: what the lead was told can name it too)
    until("its row is still there", lambda: not any(row.split()[0] in (line[:32] if end == "killed" else line[76:]) for line in whole(t).splitlines()), 15)
    assert old in panes(m) and lead in panes(m), f"another one was closed too: {panes(m)}"
    assert not any(WORDS in said for agent in ("agy", "codex") for rows in got(m, agent).values() for said in rows), f"told by itself: {got(m, 'agy')} {got(m, 'codex')}"


if __name__ == "__main__":
    ends_cleanly()
    main(once(each(same_again, "marked", "started", "gone", "noted", "replied", "changed") | each(never_comes_up, "model", "hand_over") | each(slow_but_up, "model", "hand_over") | each(works_meanwhile, "pi", "claude")
              | each(helper_found, *(f"{way}_{end}" for way in ("model", "hand_over") for end in ("killed", "quit")))
              | each(refused_beside, "codex", "pi", "agy") | each(pi_picked_twice, "asks", "auto", "fork")
              | {play.__name__: with_mallee(play) for play in (own_effort_kept, file_is_the_persons, left_for_another, ended_row_clicked, main_ended_too)}
              | each(back_from_ended, *(f"{form}_{after}" for form in ("1_first", "2_first", "2_second", "1_own") for after in ("0.3", "0.8", "1.3", "2", "5")))))
