"""Find's files on a real mallee web: a file of the open thread's checkout is found by its name and opened, and nothing
kept shut is named or told. Scripted agents: python3 tests/web_find_files.py <mallee> --browser=chromium [scene ...]"""
from __future__ import annotations

import json
import os
import time
from typing import Any, Callable

from playwright.sync_api import Browser, expect

from phone_home import Phone, git
from switch_ends import Tab, tab
from web_find import asked
from web_harness import Mallee, Window, main, window
from web_pages import with_mallee

SHUT = "PASSWORD=seed-potatoes"
TILL, CART = "src/till.rs", "src/sub/cart.rs"


def checkout(m: Mallee) -> None:
    """The shop's folder, with a file at the top and one of the same name lower down, and things that are kept shut."""
    for path, words in {"till.rs": "top till\n", TILL: "fn till() {}\n", CART: "fn cart() {}\n", ".env": f"{SHUT}\nSHED=behind\n",
                        ".gitignore": "takings.log\n", "takings.log": "seven\n"}.items():
        (m.repo / path).parent.mkdir(parents=True, exist_ok=True)
        (m.repo / path).write_text(words)
    (m.root / "outside.txt").write_text("not the shop's\n")
    (m.repo / "way_out.txt").symlink_to(m.root / "outside.txt")
    git("add", ".", cwd=m.repo)
    git("commit", "-qm", "the shop", cwd=m.repo)


def thread(m: Mallee) -> str:
    """A thread at rest that ran in the checkout."""
    cid, at = "00000000-0000-4000-8000-000000000001", time.time() - 3600
    cwd = str(m.repo)
    folder = m.home / ".claude/projects" / "".join(c if c.isascii() and c.isalnum() else "-" for c in cwd)
    folder.mkdir(parents=True, exist_ok=True)
    stamp = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(at))
    rows = [{"type": "user", "message": {"role": "user", "content": "Mind the till"}},
            {"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": "Minded."}]}}]
    file = folder / f"{cid}.jsonl"
    file.write_text("".join(json.dumps({**row, "sessionId": cid, "cwd": cwd, "uuid": str(i), "timestamp": stamp}) + "\n" for i, row in enumerate(rows)))
    os.utime(file, (at, at))
    return f"claude:{cid}"


def listed(it: str) -> Callable[[dict[str, Any]], object]: return lambda e: any(row["thread"] == it for row in e["threads"])


def opened(w: Tab, it: str) -> Tab:
    w.told("home", listed(it))
    asked(w, "open", thread=it)
    return w


def named(w: Tab, it: str, words: str) -> list[str]: return asked(w, "search", words=words, thread=it)["files"]


def lines(w: Tab, it: str, path: str) -> list[str]: return [row["text"] for row in asked(w, "file", thread=it, path=path)["rows"]]


def no(w: Tab | Phone, it: str, path: str) -> None:
    said = w.ask("file", {"thread": it, "path": path}) if isinstance(w, Tab) else w.ask("file", thread=it, path=path)
    assert "result" not in said and said.get("error") and SHUT not in json.dumps(said), f"{path}: {said}"


def picks(w: Window, words: str, path: str) -> None:
    """As a person does: Find, a few letters of the name, the file's row."""
    expect(w.conversation).to_contain_text("Minded.")
    w.page.keyboard.press("Control+k")
    w.page.get_by_role("textbox", name="Find a thread, a file, or words said in one").fill(words)
    w.page.locator("a.fd-row", has_text=path).click()


def opens_a_file(browser: Browser, m: Mallee) -> None:
    """One that nothing changed is shown to read, with the way back."""
    checkout(m)
    it = thread(m)
    with window(browser, m, f"/t/{it}") as w:
        picks(w, "cart", CART)
        expect(w.page.get_by_role("region", name=CART)).to_contain_text("fn cart() {}")
        w.page.get_by_role("link", name="Back to the thread").first.click()   # (in the head, and over the file)
        expect(w.conversation).to_contain_text("Minded.")


def opens_a_changed_file(browser: Browser, m: Mallee) -> None:
    """One that was changed is shown among the changes, not alone."""
    checkout(m)
    (m.repo / TILL).write_text("fn till() {}\nfn count_the_coins() {}\n")
    it = thread(m)
    with window(browser, m, f"/t/{it}") as w:
        picks(w, "till", TILL)
        expect(w.page.locator("body")).to_contain_text("count_the_coins")
        expect(w.page.get_by_role("button", name="Looked at").first).to_be_visible()   # (the changes' own card)
        assert w.page.url.endswith("/changes/src%2Ftill.rs"), w.page.url


def from_a_sub_folder(browser: Browser, m: Mallee) -> None:
    """Its agent works lower down: names are the checkout's, and the one at the top is not the one below."""
    checkout(m)
    m.agent("Mind the till", cwd=m.repo / "src")
    with tab(m) as w:
        mine = lambda e: [row["thread"] for row in e["threads"] if row["title"] == "Mind the till"]
        [it] = mine(w.told("home", mine))
        opened(w, it)
        assert named(w, it, "till") == [TILL, "till.rs"], named(w, it, "till")
        assert lines(w, it, "till.rs") == ["top till"] and lines(w, it, TILL) == ["fn till() {}"]


def keeps_shut(browser: Browser, m: Mallee) -> None:
    """The .env under a new name, an ignored file, a link that leads out: not told, and the .env is never named."""
    checkout(m)
    (m.repo / ".env").rename(m.repo / "env.bak")
    it = thread(m)
    with tab(m) as w:
        opened(w, it)
        assert lines(w, it, TILL) == ["fn till() {}"]   # (files are told, so a refusal below says something)
        assert ".env" not in named(w, it, ".env"), named(w, it, ".env")
        for path in (".env", "env.bak", "takings.log", "way_out.txt", "../outside.txt", str(m.root / "outside.txt"), ".git/config"):
            no(w, it, path)


def not_for_a_phone(browser: Browser, m: Mallee) -> None:
    """The phone is told no file, by name or by its lines."""
    checkout(m)
    it = thread(m)
    phone = Phone(m.home)
    try:
        assert phone.ask("watch")["result"] is True
        phone.home(listed(it))
        assert phone.ask("open", thread=it).get("result") is True, phone.events[-3:]
        found = phone.ask("search", words="till", thread=it)
        assert not found.get("result", {}).get("files"), found
        no(phone, it, TILL)
    finally: phone.close()


if __name__ == "__main__":
    main({s.__name__: with_mallee(s) for s in (opens_a_file, opens_a_changed_file, from_a_sub_folder, keeps_shut, not_for_a_phone)})
