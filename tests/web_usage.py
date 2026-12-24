"""The usage page with the real program, in a real browser: `web_usage.py <mallee> [as web_pages.py]`. What it shows is what `mallee usage`
says, nobody is asked for limits before the press, and a broken prices.toml stops no agent. The page alone: web/src/usage/check.mjs."""
from __future__ import annotations

import json
import re
import subprocess
from datetime import datetime, timedelta, timezone
from pathlib import Path

from playwright.sync_api import Browser, Locator, expect

import tui_terminal
from web_harness import Mallee, Window, main, window
from web_pages import sign_in, started, with_mallee


def usage(m: Mallee, *args: str) -> str:
    """What `mallee usage` prints in this home."""
    return subprocess.run([tui_terminal.BIN, "usage", *args], cwd=m.repo, env=m.env, text=True, stdout=subprocess.PIPE, timeout=60, check=True).stdout


def lines(file: Path, *entries: object) -> None:
    """Without blanks, as the agents write them: mallee looks for a line by its marks."""
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_text("".join(json.dumps(e, separators=(",", ":")) + "\n" for e in entries))


def prices(m: Mallee, text: str) -> None: (m.home / "config/mallee/prices.toml").write_text(text)
def limits(w: Window) -> Locator: return w.page.get_by_role("region", name="Limits", exact=True).locator(".us-lim")
def table(w: Window) -> list[list[str]]:
    """Its rows as they are read: a name, tokens in, read/write, out, at API rates."""
    return [[cell.strip() for cell in row.locator("td").all_inner_texts()] for row in w.page.locator(".us-table tbody tr, .us-table tfoot tr").all()]
def printed(text: str) -> list[list[str]]:
    """The same rows of `mallee usage`, between its head and the empty line after them."""
    rows = text.split("at API rates\n", 1)[1].split("\n\n", 1)[0].splitlines()
    return [re.split(r"\s{2,}", row.strip()) for row in rows]


def a_day_as_the_command_says_it(browser: Browser, m: Mallee) -> None:
    """The sums of a made-up day and of 30 days, and codex's two limits: counted by the page's own server, and word for word the command's."""
    now = datetime.now(timezone.utc)
    def at(ago: timedelta) -> str: return (now - ago).strftime("%Y-%m-%dT%H:%M:%SZ")
    # prices of their own for models nobody makes: a sum that no maker's new price changes
    prices(m, '[prices.shop-sol]\ninput = 4\ncached = 0.5\ncache_write = 5\noutput = 20\n[prices.shop-luna]\ninput = 2\ncached = 0.2\noutput = 10\n')
    def claude(id: str, ago: timedelta, out: int) -> object:
        return dict(type="assistant", timestamp=at(ago), cwd=str(m.repo), message=dict(id=id, model="shop-sol", content=[], usage=dict(
            input_tokens=100_000, cache_read_input_tokens=1_000_000, cache_creation_input_tokens=40_000, output_tokens=out)))
    today, before = timedelta(seconds=1), timedelta(days=3)
    # (the first reply stands there twice, as claude writes one with two blocks: counted once)
    lines(m.home / ".claude/projects/shop/till.jsonl", claude("m1", today, 50_000), claude("m1", today, 50_000), claude("m0", before, 10_000))
    ends = [int((now + timedelta(hours=2)).timestamp()), int((now + timedelta(days=3)).timestamp())]
    lines(m.home / ".codex/sessions/2026/12/23/rollout-shop.jsonl",
          dict(timestamp=at(today), type="session_meta", payload=dict(id="shop", cwd=str(m.repo))),
          dict(timestamp=at(today), type="token_usage_record", payload=dict(response_id="r1", model="shop-luna", usage=dict(input_tokens=90_000, cached_input_tokens=60_000, output_tokens=10_000))),
          dict(timestamp=at(today), type="event_msg", payload=dict(type="token_count", rate_limits=dict(limit_id="codex", plan_type="plus",
               primary=dict(used_percent=12.0, window_minutes=300, resets_at=ends[0]), secondary=dict(used_percent=85.0, window_minutes=10080, resets_at=ends[1])))))
    with window(browser, m, "/usage") as w:
        total = w.page.locator(".us-sum")
        # claude 0.40 + 0.50 + 0.20 + 1.00, three days ago 0.80 less; codex 0.06 + 0.012 + 0.10
        for button, days, sums in (("30 days", "30", ["$3.40", "$0.17", "$3.57"]), ("Today", "1", ["$2.10", "$0.17", "$2.27"])):
            w.button(button).click()
            expect(total).to_contain_text(sums[-1])
            said = usage(m, "--days", days)
            share = next(line for line in said.splitlines() if "input tokens served from cache" in line)
            expect(w.page.get_by_text(share, exact=True)).to_be_visible()
            rows = table(w)
            assert [row[-1] for row in rows] == sums, rows
            assert [[row[0].lower(), *row[1:]] for row in rows] == printed(said), f"{rows}\n{said}"
        told = re.search(r"^codex +Plus: 5 hours 12%, (resets .+) · week 85%, (resets .+)$", said, re.M)
        assert told, said
        codex = limits(w).filter(has_text="%")
        expect(codex).to_have_count(2)
        for row, name, percent, resets in zip(codex.all(), ("5 hours", "week"), ("12%", "85%"), told.groups()):
            for words in (name, percent, resets): expect(row).to_contain_text(words)
        expect(codex.first).to_contain_text("Plus")
        w.page.get_by_text("Efficiency decisions", exact=True).click()
        expect(w.page.get_by_text("Global · on (default)", exact=True)).to_be_visible()
        w.picture("usage-as-the-command")


ASKED = """#!/bin/sh
echo "{name} $*" >> "$HOME/asked"
case "$*" in
  --version) echo '{version}';;
  '{call}') sleep 4; cat "$HOME/{name}-says";;
  *) exit 1;;
esac
"""


def asks_only_on_the_press(browser: Browser, m: Mallee) -> None:
    """agy, grok and opencode ask their makers with the person's sign-in: never by opening, looking about or loading again; by a press, once."""
    ends = datetime.now().astimezone() + timedelta(days=3)
    for name, version, call, says in (
            ("agy", "1.5.22", "usage --json", json.dumps(dict(command=dict(data=dict(groups=[dict(buckets=[dict(id="gemini-weekly", window="weekly", remaining_fraction=.6, reset_time=ends.astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"))])]))))),
            ("grok", "grok 2.0.25 (shop)", "usage", f"Weekly limit: 7%\nNext reset: {ends:%B} {ends.day}, {ends:%H:%M}\n"),
            ("opencode", "", "", "")):
        (m.home / f"{name}-says").write_text(says)
        (m.home / "bin" / name).write_text(ASKED.format(name=name, version=version, call=call))
        (m.home / "bin" / name).chmod(0o700)
    def asked() -> list[str]:
        """(their version alone asks no maker)"""
        file = m.home / "asked"
        return sorted(row for row in file.read_text().splitlines() if "usage" in row) if file.exists() else []
    once = ["agy usage --json", "grok usage", "opencode api GET /api/experimental/usage/limits"]
    with window(browser, m, "/usage") as w:
        for name in ("Today", "Project", "30 days", "Agent"): w.button(name).click()
        w.page.reload()
        expect(w.button("Ask all")).to_be_enabled()
        w.wait(3)   # (longer than any timer of the page)
        assert asked() == [], asked()
        w.button("Ask all").dblclick()
        expect(w.button("Asking…")).to_be_disabled()
        w.page.reload()
        expect(w.button("Asking…")).to_be_disabled()   # (the server still asks: known after a reload too)
        for name, percent in (("agy", "40%"), ("grok", "7%")):
            row = limits(w).filter(has_text=name).filter(has_text="week")
            expect(row).to_contain_text(percent)
            expect(row).to_contain_text("as of")
        expect(limits(w).filter(has_text="didn't answer")).to_have_count(1)   # (opencode, whose stand-in fails)
        expect(w.button("Ask all")).to_be_enabled()
        w.picture("usage-asked")
        w.page.reload()
        expect(limits(w).filter(has_text="40%")).to_have_count(1)
        w.wait(3)
        assert asked() == once, asked()


def broken_prices_stop_no_agent(browser: Browser, m: Mallee) -> None:
    """The page names the file and its line, in the command's words, and an agent starts all the same."""
    prices(m, "[plans]\nclaude = 100\ncodex = = 20\n")
    wrong = "prices.toml can't be read (line 3): your own prices and plans are left out."
    sign_in(m)
    with window(browser, m, "/usage") as w:
        expect(w.page.get_by_text(wrong)).to_be_visible()
        assert wrong in usage(m)
        w.picture("usage-broken-prices")
        before = started(m)
        w.page.goto(m.url("/new/garden"))
        w.page.get_by_role("textbox", name="What should be done").fill("Paint the gate")
        w.button("Start").click()
        expect(w.conversation).to_contain_text("Reply to Paint the gate")
    assert started(m) == before + 1, started(m)


SCENES = (a_day_as_the_command_says_it, asks_only_on_the_press, broken_prices_stop_no_agent)

if __name__ == "__main__": main({s.__name__: with_mallee(s) for s in SCENES})
