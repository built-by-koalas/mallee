"""What the page asks to find a thread and to set one apart, asked of a real mallee web without a page: older ones, words that were said, a
name, marks; and that the terminal's own files have it. Scripted agents: python3 tests/web_find.py <mallee> --browser=chromium [scene ...]"""
from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
import json
import os
import re
import subprocess
import time
from typing import Any

from playwright.sync_api import Browser

from own_shell_terminal import LONG, WORDS, Shell, runs
from phone_home import mux
from switch_ends import Tab, each, tab
from switch_terminal import launched, panes, switching
import tui_terminal
from tui_terminal import ends_cleanly
from web_harness import Mallee, main, until
from web_pages import with_mallee

Json = dict[str, Any]


def saved(m: Mallee, n: int, said: str = "") -> str:
    """A conversation at rest, a minute older than the one before. Its thread."""
    cid, at = f"00000000-0000-4000-8000-{n:012}", time.time() - 3600 - 60 * n
    folder = m.home / ".claude/projects" / re.sub(r"[^A-Za-z0-9]", "-", str(m.repo))
    folder.mkdir(parents=True, exist_ok=True)
    stamp = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(at))
    rows = [{"type": "user", "message": {"role": "user", "content": f"Bed number {n}"}},
            {"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": said or "Dug."}]}}]
    file = folder / f"{cid}.jsonl"
    file.write_text("".join(json.dumps({**row, "sessionId": cid, "cwd": str(m.repo), "uuid": f"{n}-{i}", "timestamp": stamp}) + "\n" for i, row in enumerate(rows)))
    os.utime(file, (at, at))
    return f"claude:{cid}"


def asked(w: Tab, method: str, **params: Any) -> Any:
    said = w.ask(method, params)
    assert "result" in said, f"{method} {params}: {said}"
    return said["result"]


def refused(w: Tab, method: str, code: str, **params: Any) -> None:
    said = w.ask(method, params)
    assert said.get("code") == code, f"{method} {params}: {said}"


def pages(w: Tab, method: str, **params: Any) -> list[Json]:
    found = [asked(w, method, **params)]
    while "next" in found[-1]:
        assert len(found) < 200, "it never ends"
        found.append(asked(w, method, **{**params, "next": found[-1]["next"]}))
    return found


def total(w: Tab, of: str) -> int: return int(asked(w, "older", of=of)["total"])


def kept(m: Mallee, name: str) -> str:
    file = m.home / "config/mallee" / name
    return file.read_text() if file.exists() else ""


def older(browser: Browser, m: Mallee) -> None:
    """Each thread is in the list or among the older ones, once; put away it is in neither, and comes back."""
    all = {saved(m, n) for n in range(130)}
    with tab(m) as w:
        listed = {row["thread"] for row in w.told("home", lambda e: any(row["thread"] in all for row in e["threads"]))["threads"]}
        until("not all were read", lambda: total(w, "older") + len(listed & all) == len(all), 20)
        found = [row["thread"] for page in pages(w, "older", of="older") for row in page["threads"]]
        assert len(found) == len(set(found)) and set(found) | listed >= all and not set(found) & listed, f"{len(found)} older, {len(listed)} listed"
        old = found[-1]
        for mark, of in (("archived", "archived"), ("hidden", "hidden")):
            for _ in range(2): asked(w, "mark", thread=old, **{mark: True})
            until(f"it isn't {of}", lambda: total(w, of) == 1, 8)
            row = asked(w, "older", of=of)["threads"][0]
            assert (row["thread"], row["away"]) == (old, of), row
            assert kept(m, mark).count(old.split(":")[1]) == 1, kept(m, mark)
            asked(w, "mark", thread=old, **{mark: False})
            until("it never came back", lambda: total(w, of) == 0, 8)
            assert old.split(":")[1] not in kept(m, mark), kept(m, mark)
        asked(w, "mark", thread=old, pinned=True)
        w.until(lambda e: e.get("event") == "home" and any(row["thread"] == old and row.get("pinned") for row in e["threads"]), 8)
        asked(w, "rename", thread=old, name="  The \u202eshop's\n till ")
        w.until(lambda e: e.get("event") == "home" and any(row["thread"] == old and row["title"] == "The shop's till" for row in e["threads"]), 8)
        asked(w, "rename", thread=old, name="")
        w.until(lambda e: e.get("event") == "home" and any(row["thread"] == old and row["title"].startswith("Bed number") for row in e["threads"]), 8)
        refused(w, "rename", "failed", thread=old, name="a" * 121)
        refused(w, "mark", "gone", thread="claude:nobody", pinned=True)
        refused(w, "mark", "unsupported", thread=old, pinned=True, muted=True)


def found(browser: Browser, m: Mallee) -> None:
    """Every thread is looked through once, those put away too, and the latest place of each is told as a line."""
    for n in range(130): saved(m, n, "Watered the kettles, all of them." if n % 13 == 0 else "")
    with tab(m) as w:
        until("not all were read", lambda: asked(w, "search", words="kettle")["of"] >= 130, 20)
        away = f"claude:00000000-0000-4000-8000-{117:012}"
        asked(w, "mark", thread=away, archived=True)
        until("it isn't archived", lambda: total(w, "archived") == 1, 8)
        for words in ("kettle", "KETTLES watered"):
            began = time.monotonic()
            answers = pages(w, "search", words=words)
            said = [row for page in answers for row in page["said"]]
            print(f"      {words!r}: {len(answers)} answers, {time.monotonic() - began:.2f} s, looked {[page['looked'] for page in answers]}", flush=True)
            assert len(said) == len({row["thread"] for row in said}) == 10, [row["thread"] for row in said]
            assert all(row["text"] == "Watered the kettles, all of them." and row["who"] == "agent" for row in said), said[0]
            assert next(row for row in said if row["thread"] == away)["away"] == "archived"
            assert answers[-1]["looked"] == answers[-1]["of"]
        named = asked(w, "search", words="bed 77")
        assert [row["title"] for row in named["threads"]] == ["Bed number 77"], named["threads"]
        nobody = pages(w, "search", words="kettledrum")
        assert not any(page["said"] or page["threads"] for page in nobody) and nobody[-1]["looked"] == nobody[-1]["of"]
        assert asked(w, "search", words="k")["said"] == []


def beside(browser: Browser, m: Mallee) -> None:
    """Two windows search at once, and each is told all, never to wait; and a thread written to between two pages takes no other one with it."""
    all = [saved(m, n, "Watered the kettles, all of them." if n % 13 == 0 else "") for n in range(130)]
    with tab(m) as one, tab(m) as two:
        for w in (one, two): until("not all were read", lambda: asked(w, "search", words="kettle")["of"] >= 130, 20)
        with ThreadPoolExecutor(2) as both:
            for answers in both.map(lambda w: pages(w, "search", words="kettle"), (one, two)):
                assert len({row["thread"] for page in answers for row in page["said"]}) == 10, [page["looked"] for page in answers]
        first = asked(one, "older", of="older")
        moved = all[-1]
        [file] = (m.home / ".claude/projects").rglob(moved.split(":")[1] + ".jsonl")
        with file.open("a") as f: f.write(file.read_text().splitlines()[0].replace("Bed number", "And bed") + "\n")
        until("mallee never saw that it was written to", lambda: total(one, "older") != first["total"] or asked(one, "older", of="older")["threads"][0] != first["threads"][0], 20)
        left = [row["thread"] for page in pages(one, "older", of="older", next=first["next"]) for row in page["threads"]]
        shown = [row["thread"] for row in first["threads"]]
        assert not set(left) & set(shown), "one came twice"
        assert first["total"] - len(shown) - len(left) <= 1, f"{first['total']} there were, {len(shown)} and {len(left)} told"


def goes_on(browser: Browser, m: Mallee) -> None:
    """Archived while it works: its agent works on. While it asks it can't be hidden, and archived it stays in the list."""
    pane = m.agent("work")
    asks = m.agent("ask once")
    with tab(m) as w:
        def row(state: str) -> Json:
            """As soon as its conversation is known: before that it has no marks."""
            is_it = lambda r: r["state"] == state and r["thread"].startswith("claude:")
            has = lambda e: e.get("event") == "home" and any(is_it(r) for r in e["threads"])
            home = next((e for e in reversed(w.events) if has(e)), None) or w.until(has)
            return next(r for r in home["threads"] if is_it(r))
        waits, works = row("asks")["thread"], row("working")["thread"]
        refused(w, "mark", "failed", thread=waits, hidden=True)
        # (the asking one first: once the other is told to be gone, both marks were read. A later `home` has only what changed)
        before = len(w.events)
        asked(w, "mark", thread=waits, archived=True)
        asked(w, "mark", thread=works, archived=True)
        w.until(lambda e: e.get("event") == "home" and works in e.get("gone", []), 15)
        assert not any(waits in e.get("gone", []) for e in w.events[before:]), "it asks, and is no longer in the list"
        until("it isn't archived", lambda: total(w, "archived") == 1, 8)
        assert waits not in [r["thread"] for r in asked(w, "older", of="archived")["threads"]], "nobody sees that it asks"
        time.sleep(3)
        assert asked(w, "thread_ends", thread=works)["agent"]["does"] == "works", "archived, it no longer works"
        print("      works:", works, " asks:", waits, flush=True)
        assert {pane, asks} <= set(panes(m)), f"archiving ended one: {panes(m)}"


def deleted(browser: Browser, m: Mallee) -> None:
    """Looked at, then deleted: its file is moved, the search forgets its words, and one that runs, or was written to since the look, stays."""
    thread = saved(m, 1, "Watered the kettles, all of them.")
    cid = thread.split(":")[1]
    [file] = (m.home / ".claude/projects").rglob(f"{cid}.jsonl")
    pane = m.agent("Count the pears")
    with tab(m) as w:
        live = next(row["thread"] for row in w.told("home", lambda e: {thread} < {row["thread"] for row in e["threads"]})["threads"] if row["thread"] != thread)
        until("its words aren't found", lambda: asked(w, "search", words="kettles")["said"], 20)
        words = [f for f in m.home.rglob("said-3/*.json") if "kettles" in f.read_text()]
        assert words, "no index of it: this shows nothing"
        until("the other one never rests", lambda: asked(w, "thread_ends", thread=live)["agent"]["does"] == "rests", 20)
        look = asked(w, "thread_ends", thread=live)
        assert look["agent"]["name"] == "claude" and look["delete"] is not True, look
        refused(w, "thread_delete", "failed", thread=live, stamp=look["stamp"])
        refused(w, "thread_delete", "changed", thread=thread, stamp=look["stamp"])
        look = asked(w, "thread_ends", thread=thread)
        assert look["delete"] is True and "agent" not in look and look["waiting"] == 0 and "draft" not in look, look
        asked(w, "draft", thread=thread, text="And the pans")
        refused(w, "thread_delete", "changed", thread=thread, stamp=look["stamp"])
        look = asked(w, "thread_ends", thread=thread)
        assert look["draft"] is True, "nobody is told of the words in its box"
        with file.open("a") as f: f.write(file.read_text().splitlines()[0].replace("Bed number", "And bed") + "\n")
        # (at once: the list has not seen it)
        refused(w, "thread_delete", "changed", thread=thread, stamp=look["stamp"])
        assert file.exists() and pane in panes(m)
        kept_at = asked(w, "thread_delete", thread=thread, stamp=asked(w, "thread_ends", thread=thread)["stamp"])["kept"]
        assert kept_at.startswith("~/") and "/deleted/claude/" in kept_at, kept_at
        at = m.home / kept_at[2:]
        assert not file.exists() and at.exists() and (at.parent.parent.stat().st_mode & 0o777) == 0o700
        assert not any("kettles" in f.read_text() for f in m.home.rglob("said-3/*.json")), "the search still keeps its words"
        until("it is still found", lambda: not asked(w, "search", words="kettles")["said"], 15)
        assert pane in panes(m)


def silent(browser: Browser, m: Mallee) -> None:
    """A claude in the same folder doesn't say which thread it shows: Delete is refused by its name and folder, Archive is not; closed, it is deleted."""
    thread = saved(m, 1)
    pane = m.agent("Count the pears")
    pid = mux(m.home, "display", "-pt", pane, "#{pane_pid}")
    for key in ("session", "conv"): mux(m.home, "set-option", "-pu", "-t", pane, f"@mallee_{key}")
    (m.home / f".claude/sessions/{pid}.json").unlink(missing_ok=True)
    says = f"A claude in {m.repo.name} doesn't say which thread it shows. Close it first, then delete."
    with tab(m) as w:
        w.lists(thread)
        until("it says which one it shows", lambda: asked(w, "thread_ends", thread=thread)["delete"] == says, 10)
        said = w.ask("thread_delete", {"thread": thread, "stamp": asked(w, "thread_ends", thread=thread)["stamp"]})
        assert (said.get("code"), said.get("error")) == ("failed", says), said
        asked(w, "mark", thread=thread, archived=True)
        until("it isn't archived", lambda: total(w, "archived") == 1, 8)
        mux(m.home, "kill-pane", "-t", pane)
        until("it is still refused", lambda: asked(w, "thread_ends", thread=thread)["delete"] is True, 10)
        asked(w, "thread_delete", thread=thread, stamp=asked(w, "thread_ends", thread=thread)["stamp"])
        assert not list((m.home / ".claude/projects").rglob(thread.split(":")[1] + ".jsonl"))


def ended(browser: Browser, m: Mallee) -> None:
    """Looked at, then ended with what it started, and only that: with a helper more since the look, or words in its own box or waiting here,
    nothing ends. What waits stays and starts nobody. A lead hears whose doing it was."""
    helper, late, other = m.agent("work", name="pears"), m.agent("work", name="late"), m.agent("Count the plums")
    tagged = lambda pane, key, value: mux(m.home, "set-option", "-p", "-t", pane, "@mallee_" + key, value)
    switching(m, "claude")   # (this one has a box that shows what is typed)
    lead = m.agent()
    cid = next(row[1] for row in launched(m) if row[0] == lead)
    tagged(lead, "session", cid)
    mux(m.home, "send-keys", "-t", lead, "-l", "Paint the gate, quick")
    time.sleep(.5)
    mux(m.home, "send-keys", "-t", lead, "Enter")
    tagged(helper, "parent", lead)
    thread = "claude:" + cid
    with tab(m) as w:
        w.lists(thread)
        until("its helper isn't seen", lambda: [h["name"] for h in asked(w, "thread_ends", thread=thread)["helpers"]] == ["pears"], 20)
        # (it rests before it takes them too)
        until("it never had its words", lambda: "Paint the gate, quick" in " ".join(f.read_text() for f in (m.home / ".claude/projects").rglob(f"{cid}.jsonl")), 10)
        until("it never rests", lambda: asked(w, "thread_ends", thread=thread)["agent"]["does"] == "rests", 20)
        look = asked(w, "thread_ends", thread=thread)
        assert look["end"] is True and look["helpers"][0]["works"] and look["delete"] is not True, look
        # a second helper since
        tagged(late, "parent", lead)
        refused(w, "thread_end", "changed", thread=thread, stamp=look["stamp"])
        assert {lead, helper, late, other} <= set(panes(m)), "something ended all the same"
        look = asked(w, "thread_ends", thread=thread)
        assert len(look["helpers"]) == 2 and "own_box" not in look, look
        # words in its own box since
        mux(m.home, "send-keys", "-t", lead, "-l", "And the")
        until("words in its own box aren't seen", lambda: asked(w, "thread_ends", thread=thread).get("own_box"), 10)   # (named, and lost with it)
        refused(w, "thread_end", "changed", thread=thread, stamp=look["stamp"])
        look = asked(w, "thread_ends", thread=thread)
        # a message that waits, written since
        asked(w, "queue", thread=thread, text="And the fence", target=w.open(thread)["target"])
        refused(w, "thread_end", "changed", thread=thread, stamp=look["stamp"])
        assert asked(w, "thread_ends", thread=thread)["waiting"] == 1 and {lead, helper, late} <= set(panes(m))
        waits = subprocess.Popen([tui_terminal.BIN, "sub", "wait", "pears", "--timeout", "40"], cwd=m.repo, env={**m.env, "TMUX_PANE": lead}, text=True, stdout=subprocess.PIPE)
        time.sleep(2)
        shown = asked(w, "thread_ends", thread=thread)["stamp"]
        assert asked(w, "thread_end", thread=thread, stamp=shown)["ended"] == 3
        assert not {lead, helper, late} & set(panes(m)) and other in panes(m), panes(m)
        heard = waits.communicate(timeout=50)[0]
        assert "the person stopped it" in heard, heard
        assert w.ask("thread_end", {"thread": thread, "stamp": shown}).get("error") == "Nothing runs in it."
        look = asked(w, "thread_ends", thread=thread)
        assert "agent" not in look and look["end"] is not True and look["delete"] is True and look["waiting"] == 1, look
        time.sleep(5)
        assert [one["text"] for one in asked(w, "kept", thread=thread)["queue"]] == ["And the fence"], "what waited is gone"
        assert len(launched(m)) == 1, f"what waited started an agent: {launched(m)}"


def ended_at_work(browser: Browser, m: Mallee) -> None:
    """Ended while it works: that is no failure, neither in the thread's state nor in the list, in this window or another."""
    pane = m.agent("work")
    other = m.agent("Count the plums")
    thread = "claude:" + str(mux(m.home, "display", "-pt", pane, "#{@mallee_session}"))
    with tab(m) as w, tab(m) as beside:
        for one in (w, beside): one.lists(thread)
        w.open(thread)
        until("it never worked", lambda: asked(w, "thread_ends", thread=thread)["agent"]["does"] == "works", 20)
        before = {one: len(one.events) for one in (w, beside)}
        asked(w, "thread_end", thread=thread, stamp=asked(w, "thread_ends", thread=thread)["stamp"])
        w.told("state", lambda e: not e.get("target"), 15)
        row = lambda e: next((r for r in e.get("threads", []) if r["thread"] == thread), None) if e.get("event") == "home" else None
        rests = lambda e: bool(row(e)) and row(e)["state"] in ("idle", "unread")
        for one in (w, beside):
            if not any(rests(e) for e in one.events[before[one]:]): one.until(rests, 15)
        time.sleep(4)   # (two more rounds of the list)
        for one in (w, beside):
            one.told("home")
            since = one.events[before[one]:]
            assert not any(e.get("event") == "state" and e.get("failed") for e in since), "its state says that it failed"
            assert not any((row(e) or {}).get("state") == "failed" for e in since), "the list says that it failed"
        assert beside.open(thread, take=True, runs=False).get("failed") is not True, "opened in the other window, it failed"
        assert pane not in panes(m) and other in panes(m)


def in_shell(browser: Browser, m: Mallee, how: str) -> None:
    """Begun by hand in a shell of the person's own: ended from the browser, it ends alone, and the shell takes a command again. One that
    doesn't end when told to ("deaf") runs on, and that is said with its name. One at work ("busy") didn't fail by it."""
    session, deaf, busy = how.split("_")[0], how.endswith("_deaf"), how.endswith("_busy")
    other = m.agent("Count the plums")
    switching(m, "claude")
    if deaf: (m.home / "deaf").touch()
    s = Shell(m, session, "claude", LONG if busy else WORDS)
    thread = f"claude:{s.conv}"
    with tab(m) as w:
        w.lists(thread)
        until("it can't be ended", lambda: (look := asked(w, "thread_ends", thread=thread))["end"] is True and look["agent"]["does"] == ("works" if busy else "rests"), 20)
        w.open(thread)
        before = len(w.events)
        said = w.ask("thread_end", {"thread": thread, "stamp": asked(w, "thread_ends", thread=thread)["stamp"]})
        if deaf:
            assert "result" not in said and said.get("code") == "maybe" and "claude still runs" in said["error"], said
            s.stays("after an end that it didn't hear")
            assert runs(s.pid) and asked(w, "thread_ends", thread=thread)["agent"]["name"] == "claude", "it was killed, or let go"
            return
        assert said.get("result") == {"ended": 1}, said
        until("the agent runs on", lambda: not runs(s.pid) and not runs(s.its), 5)
        time.sleep(2)   # (what goes with it goes in that time)
        s.stays("after its end")
        s.answers()
        until("its thread still has an agent", lambda: "agent" not in asked(w, "thread_ends", thread=thread), 10)
        w.told("state", lambda e: not e.get("target"), 15)
        time.sleep(4)   # (two more rounds of the list)
        w.told("home")
        for e in w.events[before:]:
            assert not (e.get("event") == "state" and e.get("failed")), "its state says that it failed"
            assert not (e.get("event") == "home" and any(r["thread"] == thread and r["state"] == "failed" for r in e["threads"])), "the list says that it failed"
    s.let_go()
    assert other in panes(m)


if __name__ == "__main__":
    ends_cleanly()
    main({play.__name__: with_mallee(play) for play in (older, found, beside, goes_on, deleted, silent, ended, ended_at_work)} | each(in_shell, "mallee-own", "work", "mallee-own_deaf", "work_deaf", "mallee-own_busy", "work_busy"))
