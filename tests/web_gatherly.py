"""Cross-client workflows. Live provider calls require explicit opt-in per scene."""
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import time

from playwright.sync_api import Browser, expect
from tui_terminal import BIN, Terminal
from web_harness import Mallee, ROOT, main, window
from web_pages import with_mallee

SOURCE = ROOT / "examples/apps/gatherly/mallee.toml"


def provider(m: Mallee, name: str, live: bool) -> None:
    # Only route this test's tool-free turns to the real CLI, never other harness calls.
    script = m.home / "bin" / name
    if live:
        program = shutil.which(name)
        assert program
        guard = ('[ "$1" = -p ] && [ "$2" = --safe-mode ] && [ "$3" = --tools ] && [ -z "$4" ]'
                 if name == "claude" else '[ "$1" = exec ] && [ "$2" = --ignore-user-config ]')
        script.write_text(f"""#!/bin/sh
{guard} || exit 1
export HOME={shlex.quote(str(Path.home()))}
export PATH={shlex.quote(os.environ["PATH"])}
export USER={shlex.quote(os.environ["USER"])} LOGNAME={shlex.quote(os.environ["LOGNAME"])}
export TMPDIR={shlex.quote(os.environ.get("TMPDIR","/tmp"))}
unset XDG_DATA_HOME CLAUDE_CONFIG_DIR TMUX TMUX_PANE
exec {shlex.quote(program)} "$@"
""")
    else:
        script.write_text('''#!/usr/bin/env python3
import json, sys
codex = sys.argv[1] == "exec"
if codex:
    assert sys.argv[5:7] == ["--sandbox", "read-only"] and "shell_tool" in sys.argv
else:
    assert sys.argv[1:5] == ["-p", "--safe-mode", "--tools", ""]
prompt = sys.stdin.read()
data = json.loads(prompt.splitlines()[-1])
if prompt.startswith("Act as Editor"):
    assert data["previous"].startswith("Event:")
text = "Event: " + data["title"] + " — " + data["input"].splitlines()[-1]
if data["feedback"]:
    text += " Join us at the garden!"
print(text if codex else json.dumps(dict(is_error=False, result=text)))
''')
    script.chmod(0o755)


def gatherly(browser: Browser, m: Mallee, mixed: bool = False) -> None:
    live = os.environ.get("MALLEE_LIVE_PAIRING" if mixed else "MALLEE_LIVE_CLAUDE") == "1"
    provider(m, "claude", live)
    m.repo = m.home

    def cli(*args: str, source: str = ""):
        return json.loads(subprocess.check_output([BIN, "apps", *args], cwd=m.repo, env=m.env,
                                                 input=source, text=True))

    def ready(title: str, count: int):
        end = time.monotonic() + (240 if live else 25)
        while time.monotonic() < end:
            rows = cli("read", "gatherly")["records"]
            row = next(r for r in rows if r["title"] == title)
            if row["runs"]:
                job = row["runs"][0]
                if job["events"][-1].startswith("Agent failed"):
                    raise AssertionError(job["events"])
                if len(job["artifacts"]) == count and job["run"]["ask"]:
                    print(title, job["events"], job["artifacts"][-1], flush=True)
                    assert all(title in text and "May 17" in text and "Fern Hall" in text
                               for text in job["artifacts"])
                    return job
            time.sleep(.5)
        raise AssertionError(row)

    (m.home / "config/mallee/tui.toml").write_text("sidebar-open = true\n")
    with window(browser, m, "/build") as w:
        page = w.page
        cli("save", "0", source=SOURCE.read_text())
        expect(page.get_by_role("heading", name="Gatherly · Sample preview")).to_be_visible()
        if mixed:
            provider(m, "codex", live)
            t = Terminal(m.home, "pairing", cwd=m.repo)
            t.click("Apps")
            t.keys("b")
            t.expect("F2")
            t.keys("a")
            t.expect("Assign agents")
            t.keys("Down", "3")
            picker = page.get_by_label("Agent for Announce / Edit invitation")
            expect(picker).to_have_value("pi")
            picker.select_option("codex")
            expect(picker).to_have_value("codex")
            t.expect("codex")
        page.get_by_role("button", name="Simulate success").click()
        expect(page.get_by_role("heading", name="Announce · Completed")).to_be_visible()
        page.get_by_role("button", name="Review install").click()
        page.get_by_role("button", name="Confirm install gatherly").click()
        page.get_by_role("link", name="Open installed app").click()
        expect(page.get_by_role("heading", name="Events")).to_be_visible()
        t = Terminal(m.home, "gatherly", cwd=m.repo)
        t.click("Apps")
        t.expect("No records")
        title = "Lantern Walk" if mixed else "Seed Swap"
        facts = "May 17 at Fern Hall"
        t.keys("n", title, "Tab", facts, "Tab", "Neighbors" if mixed else "Gardeners", "Enter")
        t.expect("Preview Announce")
        t.keys("1")
        t.expect("Sends input")
        t.keys("Enter")
        first = ready(title, 2)
        page.get_by_role("button", name=title + " Needs you").click()
        article = page.get_by_role("article")
        expect(article).to_contain_text("Fern Hall")
        expect(article.get_by_text("Latest output · v2 · Editor")).to_be_visible()
        expect(article.get_by_text("Workflow · 3 of 4")).to_be_visible()
        expect(article.get_by_text("Previous versions (1)")).to_be_visible()
        article.get_by_text("Previous versions (1)").click()
        expect(article.get_by_text("v1 Writer")).to_be_visible()
        t.expect("Latest output")
        t.keys("v")
        t.expect("Earlier output")
        t.keys("v")
        if mixed:
            expect(article).to_contain_text("Writer · claude")
            expect(article).to_contain_text("Editor · codex")
            assert any("Claude · Writer" in e for e in first["events"])
            assert any("Codex · Editor" in e for e in first["events"])
            t.expect("codex")
            return
        page.get_by_role("link", name="Review in Inbox").click()
        region = page.locator(".in-factory")
        region.locator("summary").click()
        region.get_by_role("radio", name="Send back").check()
        region.get_by_role("textbox", name="Reason").fill("Include the exact phrase Join us")
        region.get_by_role("button", name="Confirm Send back").click()
        revised = ready(title, 4)
        assert revised["artifacts"][:2] == first["artifacts"]
        assert "Join us" in revised["artifacts"][-1]
        t.expect("Needs you")
        expect(region.locator("blockquote")).to_contain_text("Join us")
        region.locator("summary").click()
        region.get_by_role("radio", name="Approve Announcement").check()
        region.get_by_role("button", name="Confirm Approve Announcement").click()
        expect(region).to_have_count(0)
        t.expect("Completed")
    with window(browser, m, "/apps/gatherly/events") as w:
        page = w.page
        page.get_by_role("button", name="New record").click()
        page.get_by_label("Title", exact=True).fill("Plant Fair")
        page.get_by_label("facts", exact=True).fill(facts)
        page.get_by_label("audience", exact=True).fill("Families")
        page.get_by_role("button", name="Save", exact=True).click()
        page.get_by_role("button", name="Preview Announce").click()
        page.get_by_role("button", name="Start run").click()
        ready("Plant Fair", 2)
        t.tmux("resize-window", "-t", t.target, "-x", "155", "-y", "56")
        t.keys("i")
        t.expect("Open the run")
        t.keys("o")
        t.expect("Approve Announcement")
        time.sleep(1)
        t.keys("1")
        time.sleep(.6)
        t.keys("Enter")
        expect(page.get_by_role("button", name="Plant Fair Completed")).to_be_visible(timeout=9000)
        page.get_by_role("link", name="Copy history").click()
        article = page.get_by_role("article")
        expect(article).to_contain_text("Fern Hall")
        expect(article.get_by_text("Latest output · v2 · Editor")).to_be_visible()
        expect(article.get_by_text("v1 Writer")).to_be_visible()
        records = cli("read", "gatherly")["records"]
        assert [[a["from"] for a in r["runs"][0]["run"]["answered"]] for r in records] == [
            ["browser", "browser"], ["terminal"]]


if __name__ == "__main__":
    main({"gatherly": with_mallee(gatherly),
          "pairing": with_mallee(lambda b, m: gatherly(b, m, mixed=True))})
