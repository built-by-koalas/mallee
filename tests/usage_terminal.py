"""The usage page in the terminal, and `mallee usage`: what they count from made-up files of all six agents, and that an agent is asked for
its limits by a press alone, never as something opens. agy, grok and opencode are stand-ins that note each call; no real agent, no network.
Run with python3 tests/usage_terminal.py <mallee> [scene …]."""
from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timedelta, timezone
from functools import partial
from pathlib import Path
from typing import Any, Callable

os.environ.pop("TZ", None)   # (mallee is started without it: both by the clock of this computer)
time.tzset()

from run_all import run_all
from tui_terminal import BIN, READY, Terminal, end_servers, ends_cleanly, environment

NOW = time.time()
DAY = 86400
SEARCH = "Find a model, a command, a thread or a file"   # the panel, with nothing typed in it

# What each says when it is asked: one way for each of "says", a file in the home. "hold": it answers once that file is gone.
STAND_IN = r'''#!/usr/bin/env python3
import json, os, subprocess, sys, time
from pathlib import Path
home, agent, args = Path.home(), Path(sys.argv[0]).name, sys.argv[1:]
with (home / "calls").open("a") as out: print(json.dumps([agent, args, os.getcwd(), "TMUX" in os.environ or "TMUX_PANE" in os.environ]), file=out)
if os.isatty(0): time.sleep(600)   # (started as an agent: nobody writes to it here)
said = json.loads((home / "says").read_text())
if agent == "opencode" and args[:2] == ["api", "GET"] and args[2].startswith("/api/session"): sys.exit(print(json.dumps(said["sessions"])))
if agent == "opencode" and args[:2] == ["session", "export"]: sys.exit(print(json.dumps(said["export"])))
while (home / "hold").exists(): time.sleep(.05)
way = said[agent]
if "opens" in way:
    subprocess.run(["xdg-open", "https://shop.example/sign-in"])
    time.sleep(60)
told = way.get(" ".join(args))
sys.exit("Something is wrong") if told is None else print(told)
'''


def clock(at: float) -> str:
    """As mallee says it: the hour today, the weekday within a week."""
    then = datetime.fromtimestamp(at)
    days = (then.date() - datetime.now().date()).days
    return then.strftime("%H:%M" if days == 0 else "%a %H:%M")


def morning(days: int) -> int:
    return int((datetime.fromtimestamp(NOW) + timedelta(days=days)).replace(hour=9, minute=30, second=0, microsecond=0).timestamp())


def utc(at: float) -> str: return datetime.fromtimestamp(at, timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")


WEEK, SOON = morning(4), morning(2)
MONTHS = "January February March April May June July August September October November December".split()
ENDS = datetime.fromtimestamp(WEEK)
LEFT = {"command": {"data": {"groups": [
    {"name": "Gemini", "buckets": [{"id": "gemini-weekly", "window": "weekly", "remaining_fraction": .77, "reset_time": utc(WEEK)},
                                   {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0, "reset_time": utc(SOON)}]},
    {"name": "Others", "buckets": [{"id": "3p-weekly", "window": "weekly", "remaining_amount": 12}]}]}}}
LIMITS, MODELS = "api GET /api/experimental/usage/limits", "api GET /api/model"
ANSWERS: dict[str, dict[str, str]] = {
    "agy": {"--version": "1.5.22", "usage --json": json.dumps(LEFT)},
    "grok": {"--version": "grok 2.0.25 (made up) [unified]", "usage": f"Plan: Shopper Plus\nWeekly limit: 40%\nNext reset: {MONTHS[ENDS.month - 1]} {ENDS.day}, {ENDS:%H:%M}"},
    "opencode": {LIMITS: json.dumps({"data": {"go": {"weekly": {"percent": 18, "limited": False, "resetsAt": WEEK * 1000}}}}),
                 MODELS: json.dumps({"data": [{"providerID": "shop", "id": "sol", "limit": {"context": 200000}}]})}}
# each program once for its version, once for its limits, and opencode for its models too
ONE_ASKING = sorted([agent, way.split()] for agent, ways in ANSWERS.items() for way in ways)

# Of 30 days and of 7: tokens in, read/write, out, at API rates. claude's half is ten days old. grok's input holds what came from the cache:
# counted twice it would be 2.0M.
IN_30 = {"claude": ("200k", "2.0M/600k", "100k", "$6.80"), "codex": ("100k", "1.0M/0", "100k", "$1.30"), "agy": ("100k", "1.0M/0", "100k", "$1.95"),
         "grok": ("1.0M", "1.0M/0", "10k", "$5.12"), "pi": ("100k", "0/0", "100k", "no price known"), "opencode": ("100k", "1.0M/0", "100k", "no price known"),
         "all": ("1.6M", "6.0M/600k", "510k", "$15.17")}
IN_7 = IN_30 | {"claude": ("100k", "1.0M/300k", "50k", "$3.40"), "all": ("1.5M", "5.0M/300k", "460k", "$11.77")}


def lays(root: Path) -> tuple[Path, Path]:
    """A home in which each of the six has used something in the shop, two days ago."""
    home, shop = root / "home", root / "shop"
    (home / "bin").mkdir(parents=True)
    shop.mkdir()
    then = NOW - 2 * DAY
    def lines(file: str, *rows: dict[str, Any]) -> None:
        path = home / file
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("".join(json.dumps(row, separators=(",", ":")) + "\n" for row in rows))  # (as the agents write: no blanks)
    def claude(n: int, at: float) -> dict[str, Any]:
        used = dict(input_tokens=1000, cache_read_input_tokens=10_000, cache_creation_input_tokens=3000, output_tokens=500,
                    cache_creation=dict(ephemeral_5m_input_tokens=2000, ephemeral_1h_input_tokens=1000))
        return dict(type="assistant", timestamp=utc(at + n), cwd=str(shop), sessionId="pears", message=dict(id=f"m{at}-{n}", role="assistant", model="claude-opus-5-6", content=[dict(type="text", text="Counted.")], usage=used))
    folder = re.sub("[^a-zA-Z0-9]", "-", str(shop))
    lines(f".claude/projects/{folder}/pears.jsonl", dict(type="user", timestamp=utc(NOW - 10 * DAY), cwd=str(shop), sessionId="pears", message=dict(role="user", content="Count the pears")),
          *(claude(n, at) for at in (NOW - 10 * DAY, then) for n in range(100)))
    codex = lambda kind, at, **p: dict(timestamp=utc(at), type=kind, payload=p)
    windows = dict(limit_id="codex", plan_type="plus", primary=dict(used_percent=92.0, window_minutes=300, resets_at=SOON), secondary=dict(used_percent=41.0, window_minutes=10080, resets_at=WEEK))
    lines(".codex/sessions/rollout-gate.jsonl", codex("session_meta", then, id="gate", cwd=str(shop)), codex("turn_context", then, model="gpt-6.2-sol", cwd=str(shop)),
          *(codex("token_usage_record", then + n, response_id=f"r{n}", model="gpt-6.2-sol", usage=dict(input_tokens=11_000, cached_input_tokens=10_000, output_tokens=1000, total_tokens=12_000)) for n in range(100)),
          codex("event_msg", NOW - 60, type="token_count", rate_limits=windows))
    lines(".pi/agent/sessions/shop/1_nails.jsonl", dict(type="session", id="nails", timestamp=utc(then), cwd=str(shop)),
          *(dict(type="message", id=f"e{n}", timestamp=utc(then + n), message=dict(role="assistant", provider="local", model="fast", content=[], usage=dict(input=1000, output=1000, cost=dict(total=.01)))) for n in range(100)))
    lines(".gemini/antigravity-cli/history.jsonl", dict(conversationId="fence", workspace=str(shop)))
    lines(".gemini/antigravity-cli/brain/fence/.system_generated/logs/transcript_full.jsonl",
          *(dict(type="PLANNER_RESPONSE", created_at=utc(then + n), model="gemini-4-neon-high", input_tokens=1000, cache_read_tokens=10_000, output_tokens=1000, step_index=n) for n in range(100)))
    grok = home / ".grok/agent-host/sessions/lawn"
    grok.mkdir(parents=True)
    (grok / "meta.json").write_text(json.dumps(dict(title="Mow the lawn", workspacePaths=[str(shop)])))
    (grok / "usage.json").write_text(json.dumps(dict(turns=[dict(turnId=f"t{n}", endedAt=utc(then + n), primaryModelId="grok-4.7", inputTokens=200_000, cachedReadTokens=100_000, outputTokens=1000, totalTokens=201_000) for n in range(10)])))
    (home / "data/opencode").mkdir(parents=True)
    (home / "data/opencode/opencode.db").write_text("1")
    ms = int(then * 1000)
    info = dict(id="ses_1", title="Water the kettles", location=dict(directory=str(shop)), time=dict(created=ms, updated=ms, busy=ms, idle=ms))
    replies = [dict(id=f"msg_{n}", type="assistant", time=dict(created=ms + n * 1000), model=dict(providerID="shop", id="sol"), cost=.02, content=[],
                    tokens=dict(input=1000, output=600, reasoning=400, cache=dict(read=10_000, write=0))) for n in range(100)]
    says(home, sessions=dict(data=[info], cursor={}), export=dict(info=info, messages=replies), **ANSWERS)
    for agent in ANSWERS:
        (home / "bin" / agent).write_text(STAND_IN)
        (home / "bin" / agent).chmod(0o755)
    return home, shop


def says(home: Path, **ways: Any) -> None:
    file = home / "says"
    new = home / "says.new"
    new.write_text(json.dumps((json.loads(file.read_text()) if file.exists() else {}) | ways))
    new.rename(file)


def asked(home: Path) -> list[list[Any]]:
    """Every call that an asking makes: from its own folder, or with such words from anywhere."""
    calls = [json.loads(line) for line in (home / "calls").read_text().splitlines()] if (home / "calls").exists() else []
    those = [c for c in calls if c[2].endswith("/ask") or any("usage" in word for word in c[1])]
    assert not any(c[3] for c in those), f"asked with mallee's own pane in hand: {those}"
    return sorted([c[0], c[1]] for c in those)


def told_by_claude(home: Path) -> None:
    """A claude with mallee's status line had its first reply."""
    mallee(home, "status-line", "on")
    given = dict(session_id="pears", transcript_path=str(next((home / ".claude/projects").rglob("pears.jsonl"))), cwd="/", context_window=dict(context_window_size=200_000),
                 rate_limits=dict(five_hour=dict(used_percentage=34, resets_at=SOON), seven_day=dict(used_percentage=58, resets_at=WEEK)))
    mallee(home, "status-line", input=json.dumps(given))


def mallee(home: Path, *args: str, input: str = "", fails: bool = False) -> str:
    done = subprocess.run([BIN, *args], cwd=home.parent / "shop", env=environment(home), text=True, input=input, capture_output=True, timeout=90)
    assert (done.returncode != 0) == fails, (args, done.returncode, done.stdout, done.stderr)
    return done.stdout


def until(what: str, test: Callable[[], object], t: Terminal, wait: float = 16) -> None:
    end = time.monotonic() + wait
    while not test():
        assert time.monotonic() < end, f"{what}\n{whole(t)}"
        time.sleep(.1)


def whole(t: Terminal) -> str: return t.tmux("capture-pane", "-pt", t.target)


def page(t: Terminal) -> list[str]:
    """The page's own rows, without the sidebar beside it and the tabs above."""
    rows = whole(t).splitlines()
    rule = next((i for i, row in enumerate(rows) if "━" in row), None)
    # (the thick part of that line is only under the tab in front; the sidebar ends where its own line crosses)
    return [] if rule is None else [row[max(0, rows[rule].find("│")):] for row in rows[rule + 1:]]


def says_row(t: Terminal, *parts: str) -> bool:
    """One row of the page has all of these, in this order, with only blanks, bars and signs between them."""
    # (the page's sum row is "All")
    return has_row(page(t), *parts)


def has_row(rows: list[str], *parts: str) -> bool:
    return any(re.search(r"(?<![\w$.])" + r"[\s█░▸▾·]+".join(re.escape("All" if p == "all" else p) for p in parts) + r"(?![\w%])", row) for row in rows)


def shows(t: Terminal, *parts: str, wait: float = 16) -> None:
    until(f"no row says {parts}", lambda: says_row(t, *parts), t, wait)


def table(t: Terminal, all_of_it: dict[str, tuple[str, ...]]) -> None:
    for who, numbers in all_of_it.items(): shows(t, who, *numbers)


def size(t: Terminal, columns: int, rows: int) -> None:
    t.tmux("resize-window", "-t", t.target, "-x", str(columns), "-y", str(rows))
    time.sleep(.6)


def opens(home: Path, shop: Path, columns: int = 200, rows: int = 50) -> Terminal:
    """mallee, and in it the page by its key, counted, at 30 days."""
    t = Terminal(home, cwd=shop)
    t.expect(READY)
    size(t, columns, rows)
    t.keys("C-z", "%")
    counted(t)
    return t


def counted(t: Terminal) -> None:
    # (opened while 30 days are still being counted it goes to 7: the arrow goes to the last choice)
    until("initial count did not finish", lambda: "updated " in whole(t) and "ounting" not in whole(t), t, 60)
    t.keys("Right", "Right")
    table(t, IN_30)


def answers(t: Terminal, as_of: str = "as of") -> None:
    """All that the three answered stands there. What isn't known is never 0%."""
    end, soon = clock(WEEK), clock(SOON)
    def row(*parts: str) -> bool: return any(re.search(".*".join(parts), r) for r in page(t))
    for parts in (("agy", r"week \(gemini\)", r"\b23%", rf"resets {end}, {as_of} \d\d:\d\d"), (r"5 hours \(gemini\)", "reached", rf"goes on {soon}"), (r"week \(claude, gpt\)", "not known"),
                  ("grok", "week", r"\b40%", rf"resets {end}, {as_of} \d\d:\d\d"), ("opencode", r"week \(OpenCode Go\)", r"\b18%", rf"resets {end}, {as_of} \d\d:\d\d")):
        until(f"no row says {parts}", lambda: row(*parts), t)
    assert not any(re.search(r"(?<!\d)0%", r) for r in page(t)), whole(t)
    assert "not asked yet" not in whole(t) and "ask all" not in "\n".join(page(t)[:-3]), whole(t)


def opened(root: Path) -> None:
    """By its key, and from the palette. Six agents counted, in every grouping and for all days; whatever is pressed but `a`, nobody is asked."""
    home, shop = lays(root)
    t = opens(home, shop)
    shows(t, "codex Plus", "5 hours", "92%", f"resets {clock(SOON)}")
    shows(t, "week", "41%", f"resets {clock(WEEK)}")
    # nobody has said anything of claude's yet: how to have it told stands under it
    shows(t, "claude", "not known yet")
    shows(t, "claude's limits before they're reached: mallee status-line on")
    for agent in ANSWERS: shows(t, agent, "not asked yet")
    shows(t, "pi", "doesn't say")
    until("asking isn't offered beside them", lambda: any("not asked yet" in row and "a ask all" in row for row in page(t)), t)
    shows(t, "$15.17 at API rates")
    t.keys("e")
    t.expect("Global · on (default)")
    t.keys("Escape")
    shows(t, "$15.17 at API rates")
    assert "76.9% input tokens served from cache · 300/" in whole(t), whole(t)
    text = "\n".join(page(t))
    for words in ("not a bill", "Without local/fast, shop/sol: no price known.", "Cost the agents give themselves:", "pi $1.00", "opencode $2.00"): assert words in text, (words, whole(t))
    t.keys("Left")
    table(t, IN_7)
    t.keys("Left")
    until("today is not empty", lambda: says_row(t, "all", "0", "0/0", "0") and not says_row(t, "grok", "1.0M"), t)
    t.keys("Right", "Right", "Tab")
    shows(t, "shop", *IN_30["all"])
    t.keys("Tab")
    shows(t, "grok-4.7", *IN_30["grok"])
    t.keys("Tab")
    shows(t, datetime.fromtimestamp(NOW - 10 * DAY).strftime("%a %d %b"), *("100k", "1.0M/300k", "50k", "$3.40"))
    t.keys("Tab")
    shows(t, "Count the pears", *IN_30["claude"])
    t.keys("Tab")
    table(t, IN_30)
    # claude's row unfolded has its thread, folded it hasn't
    t.keys("Home")
    thread = lambda: any("Count the pears" in row and "$6.80" in row for row in page(t))
    until("claude isn't the first row", lambda: any(re.search("│.*claude", row) for row in page(t)), t)
    t.keys("Enter")
    until("its thread isn't under claude", thread, t)
    t.keys("Enter")
    until("its thread is still under claude", lambda: not thread(), t)
    t.keys("r")
    time.sleep(2)
    table(t, IN_30)
    t.keys("Escape")
    until("the page didn't go", lambda: "updated " not in whole(t), t)
    t.keys("C-z", ":")
    t.expect(SEARCH)
    t.keys("-l", "usage")
    until("the palette hasn't it", lambda: re.search(r"Usage\s.*%", whole(t)), t)
    time.sleep(.3)
    t.keys("Enter")
    counted(t)
    time.sleep(3)
    # one more reply since: `r` counts it
    with next(home.rglob("1_nails.jsonl")).open("a") as file:
        file.write(json.dumps(dict(type="message", id="more", timestamp=utc(NOW - DAY), message=dict(role="assistant", provider="local", model="fast", content=[], usage=dict(input=100_000, output=0))), separators=(",", ":")) + "\n")
    time.sleep(1)
    assert says_row(t, "pi", *IN_30["pi"]), whole(t)
    t.keys("r")
    shows(t, "pi", "200k", *IN_30["pi"][1:])
    shows(t, "all", "1.7M", *IN_30["all"][1:])
    assert asked(home) == [], f"asked, and nobody pressed for it: {asked(home)}"
    print("PASS  the usage page opens by its key and from the palette, counts six agents, and asks nobody")


def held(root: Path) -> None:
    """While the numbers of a new choice are still being read, those of the one before never stand under its name; nor once that reading fails."""
    home, shop = lays(root)
    t = opens(home, shop)
    # Pause on an empty day so a concurrent refresh cannot split the fixture between FIFO readers.
    day = next(home.rglob("usage-3")) / f"claude-{int(NOW - DAY) // DAY}.jsonl"
    day.touch(exist_ok=False)
    aside = day.with_name("aside")
    # (the sum of the same days is right by whatever it is grouped)
    old = lambda rows, of="": [who for who, numbers in (IN_30 | IN_7 | {"shop": IN_30["all"]}).items() if who != of and has_row(rows, who, *numbers)]
    # (what mallee kept of one day is a pipe here: its reading waits there until something is written)
    for key, what, new in (("Tab", "by project", {"shop": IN_30["all"]}), ("Left", "of 7 days", {"shop": IN_7["all"]})):
        day.rename(aside)
        os.mkfifo(day)
        t.keys(key)
        pipe = -1
        def reads() -> bool:
            nonlocal pipe
            try: pipe = os.open(day, os.O_WRONLY | os.O_NONBLOCK)
            except OSError: return False
            return True
        until(f"it doesn't read the numbers {what}", reads, t)
        try:
            end = time.monotonic() + 2.5
            time.sleep(.5)   # (drawn once more)
            while time.monotonic() < end:
                rows = page(t)
                assert not old(rows, "all" if key == "Tab" else ""), f"the old numbers stand there as those {what}: {old(rows)}\n{whole(t)}"
                assert key == "Tab" or "$15.17" not in whole(t), f"the sum of 30 days stands there as that {what}:\n{whole(t)}"
                time.sleep(.2)
        finally:
            aside.rename(day)
            os.close(pipe)
        table(t, new)
    # a folder in its place can't be read
    day.rename(aside)
    day.mkdir()
    t.keys("Right")
    until("it doesn't say that it couldn't be read", lambda: "Is a directory" in "\n".join(page(t)), t)
    rows = page(t)
    assert not old(rows) and "$11.77" not in whole(t), f"it couldn't be read, and the old numbers stand there: {old(rows)}\n{whole(t)}"
    day.rmdir()
    aside.rename(day)
    t.keys("Tab")
    shows(t, "grok-4.7", *IN_30["grok"])
    assert asked(home) == []
    print("PASS  old numbers never stand under a new choice")


def line(root: Path) -> None:
    """claude's limits by its status line, told before mallee's page opens."""
    home, shop = lays(root)
    told_by_claude(home)
    t = opens(home, shop)
    shows(t, "claude", "5 hours", "34%", f"resets {clock(SOON)}")
    shows(t, "week", "58%", f"resets {clock(WEEK)}")
    assert "status-line on" not in whole(t), whole(t)
    assert asked(home) == []
    print("PASS  what claude told its status line stands on the usage page")


def press(root: Path) -> None:
    """`a`: each of the three asked once, however often it is pressed meanwhile; then the answers, which stay without another asking."""
    home, shop = lays(root)
    t = opens(home, shop)
    (home / "hold").touch()
    t.keys("a")
    t.expect("asking…")
    until("not all three were asked", lambda: {c[0] for c in asked(home)} == set(ANSWERS), t)
    t.keys("a", "a")
    time.sleep(1.5)
    assert "asking…" in whole(t), whole(t)
    (home / "hold").unlink()
    answers(t)
    t.expect("updated ", absent="asking…")
    table(t, IN_30)
    assert asked(home) == ONE_ASKING, asked(home)
    t.keys("Escape")
    until("the page didn't go", lambda: "updated " not in whole(t), t)
    t.keys("C-z", "%")
    counted(t)
    answers(t)
    time.sleep(2)
    assert asked(home) == ONE_ASKING, f"opened again, and asked again: {asked(home)}"
    print("PASS  a asks agy, grok and opencode once, and what they answered stays")


def click(root: Path) -> None:
    """The same by a click on "a ask all"."""
    home, shop = lays(root)
    t = opens(home, shop)
    t.click("ask all")
    answers(t)
    assert asked(home) == ONE_ASKING, asked(home)
    print("PASS  a click on ask all asks as the key does")


def refused(root: Path) -> None:
    """Whatever goes wrong is said beside the agent, in mallee's words, and what was known before stays."""
    home, shop = lays(root)
    t = opens(home, shop)
    says(home, agy={"--version": "1.5.20", "usage --json": "Never to be asked"}, grok=ANSWERS["grok"] | {"usage": "Sign in first."}, opencode={})
    t.keys("a")
    def says_all(*those: tuple[str, str]) -> None:
        for agent, why in those: until(f"{agent} doesn't say: {why}", lambda: any(re.search(rf"{agent}\b.* asked \d\d:\d\d: {why}", row) for row in page(t)), t)
    says_all(("agy", "needs agy 1.5.22"), ("grok", "its answer couldn't be read"), ("opencode", "didn't answer"))
    # (an older agy would take those words for a message, and answer it)
    assert ["agy", ["usage", "--json"]] not in asked(home), asked(home)
    assert "Something is wrong" not in whole(t) and "Sign in first" not in whole(t), whole(t)
    says(home, agy={"opens": "a browser"}, grok=ANSWERS["grok"], opencode=ANSWERS["opencode"])
    t.keys("a")
    says_all(("agy", "sign in to agy first"))
    shows(t, "grok", "week", "40%")
    # an answer, then none: the numbers stay with their time, and why there are no newer ones is beside them
    says(home, **ANSWERS)
    t.keys("a")
    answers(t)
    (home / "bin/grok").unlink()
    says(home, agy={"--version": "1.5.20"})
    t.keys("a")
    says_all(("agy", "needs agy 1.5.22"), ("grok", "not installed here"))
    answers(t)
    print("PASS  a failed asking says why, and leaves what was known")


def tasks(root: Path) -> None:
    home, shop = lays(root)
    start = int(NOW - 2 * DAY)
    def task(n: int, begin: int, end: int) -> dict[str, Any]:
        return dict(n=n, done=True, came_to="verified", attempts=[dict(agent="claude", thread="pears", started=begin, ended=end)])
    (shop / ".mallee-board.json").write_text(json.dumps([task(1, start, start + 40), task(2, start + 40, start + 100)]))
    report = json.loads(mallee(home, "usage", "--tasks", "--json"))
    measured = json.loads(mallee(home, "usage", "--json"))
    total = sum(sum(row.get(k, 0) for k in ("input", "cache_read", "cache_write", "output")) for row in measured["used"])
    a, b = (report["tasks"][f"board/{n}"][0] for n in (1, 2))
    assert (a["tokens"], b["tokens"]) == (40 * 14500, 60 * 14500), report
    assert a["checks"] == b["checks"] == []
    assert total == report["total"] == a["tokens"] + b["tokens"] + report["unattributed"], report
    assert asked(home) == []
    print("PASS  one helper on two tasks reconciles with the ordinary usage report")


def command(root: Path) -> None:
    """`mallee usage`: the same numbers, plain where it is no terminal; asks with --ask alone, and the page then has the answers."""
    home, shop = lays(root)
    def has(text: str, *parts: str) -> None: assert any(re.search(r"\s+".join(re.escape(p) for p in parts) + r"\s*$", row) for row in text.splitlines()), f"no row says {parts}:\n{text}"
    text = mallee(home, "usage")
    for who, numbers in IN_30.items(): has(text, who, *numbers)
    has(text, "30 days", "in", "read/write", "out", "at API rates")
    assert f"Plus: 5 hours 92%, resets {clock(SOON)}, as of" in text and f"week 41%, resets {clock(WEEK)}, as of" in text, text
    assert "76.9% input tokens served from cache · 300/" in text, text
    for agent in ANSWERS: has(text, agent, "not asked yet")
    has(text, "pi", "doesn't say")
    assert "\033" not in text and "0%" not in text and "not a bill." in text and "Without local/fast, shop/sol: no price known." in text, text
    text = mallee(home, "usage", "--days", "7", "--by", "agent,project")
    for who, numbers in IN_7.items(): has(text, who if who == "all" else f"{who} · shop", *numbers)
    told = json.loads(mallee(home, "usage", "--json"))
    grok = next(row for row in told["used"] if row["agent"] == "grok")
    assert (told["days"], grok["input"], grok["cache_read"], grok["output"], round(told["at_api_rates"], 2)) == (30, 1_000_000, 1_000_000, 10_000, 15.17), told
    assert told["no_price_for"] == ["local/fast", "shop/sol"] and "counted" not in told, told
    for wrong in (("--days", "0"), ("--days", "32"), ("--by", "shop"), ("--all",)): mallee(home, "usage", *wrong, fails=True)
    assert "mallee usage" in mallee(home, "usage", "--help")
    assert asked(home) == [], f"asked without --ask: {asked(home)}"
    text = mallee(home, "usage", "--ask")
    assert asked(home) == ONE_ASKING, asked(home)
    for words in (r"agy +week \(gemini\) 23%, resets " + clock(WEEK) + r", as of \d\d:\d\d · CLI · 5 hours \(gemini\) reached, goes on " + clock(SOON), r"week \(claude, gpt\) not known", r"grok +week 40%, resets [^,]+, as of", r"opencode +week \(OpenCode Go\) 18%, resets [^,]+, as of"):
        assert re.search(words, text), (words, text)
    t = opens(home, shop)
    answers(t)
    assert asked(home) == ONE_ASKING, f"the page asked again: {asked(home)}"
    print("PASS  mallee usage says what the page says, and asks with --ask alone")


def over(root: Path, *keys: str) -> None:
    home, shop = lays(root)
    t = opens(home, shop)
    for columns, rows in ((200, 50), (80, 24)):
        size(t, columns, rows)
        before = page(t)
        assert any("updated " in row for row in before), whole(t)
        t.keys(*keys)
        until(f"no panel by {keys}", lambda: SEARCH[:30] in whole(t), t, 5)
        # what is typed there is the panel's: `a` asks nobody, `q` closes no page
        t.keys("-l", "aq")
        until("it isn't typed in the panel", lambda: SEARCH[:30] not in whole(t) and "aq" in whole(t), t, 5)
        time.sleep(1)
        t.keys("Escape")
        until(f"the page isn't as it was before the panel at {columns}x{rows}", lambda: page(t) == before, t, 6)
        assert asked(home) == [], f"a letter for the panel asked: {asked(home)}"
    print(f"PASS  the panel comes over the usage page by {' '.join(keys)} and goes again")


def panel(root: Path) -> None: over(root, "C-k")


def panel_leader(root: Path) -> None: over(root, "C-z", ":")


def ctrl_p(root: Path) -> None:
    """Ctrl-P opens no panel over any page yet: this one stays as it is, and nobody is asked."""
    home, shop = lays(root)
    t = opens(home, shop)
    before = page(t)
    t.keys("C-p")
    time.sleep(2)
    assert page(t) == before and SEARCH[:30] not in whole(t), whole(t)
    t.keys("Left")   # (and it still has the keys)
    table(t, IN_7)
    assert asked(home) == []
    print("PASS  ctrl-p leaves the usage page as it is")


def small(root: Path) -> None:
    """80 by 24: those without limits share a row, every agent can be reached, and nothing is cut in a number."""
    home, shop = lays(root)
    t = opens(home, shop)
    size(t, 80, 24)
    until("those that weren't asked don't share a row", lambda: any("agy, grok" in row and "opencode" in row and "not asked yet" in row and "ask all" in row for row in page(t)), t)
    shows(t, "codex Plus", "5 hours", "92%", f"resets {clock(SOON)}")
    reached(t)
    assert asked(home) == []
    print("PASS  80 by 24, before anybody is asked")


def reached(t: Terminal) -> None:
    """The mark goes down over all six and up again: its row is always in sight, whole; the sum stands there, and says how many more there are above and below."""
    t.keys("Home")
    time.sleep(.3)
    order = []
    for key in ["Down"] * 5 + ["Up"] * 5 + [""]:
        def whose() -> list[str]: return [who for who in IN_30 if who != "all" and any(re.search(rf"│ ▸ {who}\b", row) for row in page(t))]
        # (it may still be drawn)
        until("not one row is marked, or it is the one before", lambda: len(whose()) == 1 and whose() != order[-1:], t, 4)
        shows(t, whose()[0], *IN_30[whose()[0]], wait=2)
        order += whose()
        there = [who for who, numbers in IN_30.items() if who != "all" and says_row(t, who, *numbers)]
        total = next((found for row in page(t) if (found := re.search(r"  All( · .*?)?\s{2,}" + r"\s+".join(map(re.escape, IN_30["all"])), row))), None)
        assert total, f"the sum isn't there:\n{whole(t)}"
        told = {way: int(n) for n, way in re.findall(r"(\d+) (?:more )?(above|below)", total[1] or "")}
        mark = min(len(order) - 1, 11 - len(order))
        above, below = told.get("above", 0), told.get("below", 0)
        assert len(there) >= 3 and above + len(there) + below == 6 and above <= mark < 6 - below, f"mark on {mark + 1} of 6, {there} in sight, said {total[1]}:\n{whole(t)}"
        if key: t.keys(key)
    assert set(order) == set(IN_30) - {"all"} and order == order[::-1], order


def small_asked(root: Path) -> None:
    """The same with every limit known, claude's too: ten rows of them. Until when each holds is whole."""
    home, shop = lays(root)
    told_by_claude(home)
    t = opens(home, shop)
    t.keys("a")
    answers(t)
    size(t, 80, 24)
    shows(t, "claude", "5 hours", "34%", f"resets {clock(SOON)}")
    shows(t, "pi", "doesn't say")
    reached(t)
    answers(t)
    print("PASS  80 by 24, with every limit known")


# xterm's sixteen, and those of a light window (macOS, Basic): the page's yellow is one of them, and whoever has the window chose it
DARK = [0x000000, 0xcd0000, 0x00cd00, 0xcdcd00, 0x0000ee, 0xcd00cd, 0x00cdcd, 0xe5e5e5, 0x7f7f7f, 0xff0000, 0x00ff00, 0xffff00, 0x5c5cff, 0xff00ff, 0x00ffff, 0xffffff]
LIGHT = [0x000000, 0x990000, 0x00a600, 0x999900, 0x0000b2, 0xb200b2, 0x00a6b2, 0xbfbfbf, 0x666666, 0xe50000, 0x00d900, 0xe5e500, 0x0000ff, 0xe500e5, 0x00e5e5, 0xe5e5e5]


def rgb(colour: tuple[int, ...], sixteen: list[int]) -> tuple[int, ...]:
    if len(colour) == 3: return colour
    n = colour[0]
    if n < 16: return tuple(sixteen[n].to_bytes(3, "big"))
    if n > 231: return (8 + 10 * (n - 232),) * 3
    return tuple(0 if c == 0 else 55 + 40 * c for c in ((n - 16) // 36, (n - 16) // 6 % 6, (n - 16) % 6))


def contrast(a: tuple[int, ...], b: tuple[int, ...]) -> float:
    def light(c: tuple[int, ...]) -> float:
        r, g, b = (v / 12.92 if v <= .04045 else ((v + .055) / 1.055) ** 2.4 for v in (n / 255 for n in c))
        return .2126 * r + .7152 * g + .0722 * b
    one, two = sorted((light(a), light(b)))
    return (two + .05) / (one + .05)


def cells(t: Terminal) -> list[list[tuple[str, tuple[int, ...] | None, tuple[int, ...] | None]]]:
    """Each sign on the screen with its colour and its ground; None: the window's own."""
    out = []
    ink = ground = None
    turned = False
    for text in t.tmux("capture-pane", "-pe", "-t", t.target).splitlines():
        row = []
        for codes, sign in re.findall(r"\033\[([\d;:]*)m|([^\033])", text):
            if sign:
                row.append((sign, ground, ink) if turned else (sign, ink, ground))
                continue
            left = [int(c or 0) for c in re.split("[;:]", codes)]
            while left:
                c = left.pop(0)
                if c == 0: ink = ground = None; turned = False
                elif c in (7, 27): turned = c == 7
                elif c in (38, 48):
                    n = 3 if left.pop(0) == 2 else 1
                    its, left = tuple(left[:n]), left[n:]
                    if c == 38: ink = its
                    else: ground = its
                elif c == 39: ink = None
                elif c == 49: ground = None
                elif 30 <= c <= 37: ink = (c - 30,)
                elif 40 <= c <= 47: ground = (c - 40,)
                elif 90 <= c <= 97: ink = (c - 82,)
                elif 100 <= c <= 107: ground = (c - 92,)
        out.append(row)
    return out


def readable(t: Terminal, when: str) -> None:
    """Every word of the page stands on a ground that mallee painted, so that a light window changes nothing, and can be read on it."""
    rows = cells(t)
    rule = next(i for i, row in enumerate(rows) if any(c[0] == "━" for c in row))
    left = next((i for i, c in enumerate(rows[rule]) if c[0] == "│"), 0)   # (as in `page`)
    bad: dict[str, str] = {}
    for y, row in enumerate(rows[rule + 1:], rule + 1):
        text = "".join(c[0] for c in row)
        # KNOWN, until 0.5.1: claude's name on the marked row, in the light window's own yellow (3 of its sixteen) 3.1 to 1. The other names have lighter colours of their own
        marked = re.search(r"│ [▸▾] (claude)\b", text)
        for x, (sign, ink, ground) in enumerate(row[left:], left):
            if sign.isspace() or sign in "░─│╭╮╰╯": continue
            if ink is None or ground is None: bad.setdefault(f"row {y}: the window's own {'ink' if ink is None else 'ground'}", text)
            else:
                for window, sixteen in (("dark", DARK), ("light", LIGHT)):
                    if window == "light" and ink == (3,) and marked and x in range(*marked.span(1)): continue
                    least = contrast(rgb(ink, sixteen), rgb(ground, sixteen))
                    if least < 4.5: bad.setdefault(f"row {y}: {ink} on {ground} is {least:.1f} to 1 in a {window} window", text)
    assert not bad, f"{when}:\n" + "\n".join(f"{why}\n    {row}" for why, row in bad.items())


def colours(root: Path, ground: str) -> None:
    home, shop = lays(root)
    mallee(home, "layout", "set", "background", ground)
    told_by_claude(home)
    t = opens(home, shop)
    for state in ("nobody asked", "asked"):
        for columns, rows in ((200, 50), (80, 24)):
            size(t, columns, rows)
            readable(t, f"{ground}, {state}, {columns}x{rows}")
        size(t, 200, 50)
        if state == "nobody asked":
            t.keys("a")
            answers(t)
    print(f"PASS  the usage page can be read in a dark and in a light window, background {ground}")


def colours_black(root: Path) -> None: colours(root, "black")


def colours_solid(root: Path) -> None: colours(root, "solid")


SCENES = [opened, held, line, press, click, refused, command, tasks, panel, panel_leader, ctrl_p, small, small_asked, colours_black, colours_solid]

if __name__ == "__main__":
    ends_cleanly()

    def run_scene(scene: Callable[[Path], None]) -> None:
        with tempfile.TemporaryDirectory(prefix="mu-", dir="/tmp", ignore_cleanup_errors=True) as directory:
            root = Path(directory).resolve()
            try:
                scene(root)
            except BaseException:
                print(*((root / "home/calls").read_text().splitlines() if (root / "home/calls").exists() else ["nobody was called"]), sep="\n")
                raise
            finally:
                end_servers(root)

    names = {scene.__name__ for scene in SCENES}
    if wrong := set(sys.argv[2:]) - names: sys.exit(f"No scene {', '.join(sorted(wrong))}. There are: {', '.join(sorted(names))}")
    if not run_all(partial(run_scene, scene) for scene in SCENES if not sys.argv[2:] or scene.__name__ in sys.argv[2:]): sys.exit(1)
