"""Install through the CLI, use the same registry in the browser."""
import json
import subprocess
from playwright.sync_api import Browser, expect
from web_harness import Mallee, ROOT, main, window
from web_pages import with_mallee, inbox
from tui_terminal import BIN

def notebook(browser: Browser, m: Mallee) -> None:
    subprocess.run([BIN, "apps", "install", ROOT / "examples/apps/notebook", "--grant"],
                   cwd=m.repo, env=m.env, check=True, stdout=subprocess.PIPE)
    with window(browser, m) as w:
        page = w.page
        page.get_by_role("link", name="Apps", exact=True).click()
        page.get_by_role("link", name="Notebook").click()
        page.get_by_role("link", name="Reports").click()
        expect(page.get_by_role("heading", name="Reports")).to_be_visible()
        page.reload()
        expect(page.get_by_role("heading", name="Reports")).to_be_visible()

def decision(browser: Browser, m: Mallee) -> None:
    def cli(*args: str):
        return json.loads(subprocess.check_output([BIN, "apps", *args], cwd=m.repo, env=m.env))
    def act(**fields):
        return cli("act", "brief", json.dumps(fields))["records"][0]
    cli("install", str(ROOT / "examples/apps/brief"), "--grant")
    act(op="create", id="a", title="Meeting", fields={"notes": "Monday"})
    preview = cli("preview", "brief", "a", "summarize")
    record = act(op="start", id="a", factory="summarize", stamp=preview["stamp"], request="one")
    act(op="submit", id="a", revision=1, run=record["runs"][0]["run"]["id"], output="Source: minutes")
    with window(browser, m) as w:
        region = inbox(w)
        region.locator(".in-factory summary").click()
        expect(region).to_contain_text("Source: minutes")
        region.get_by_role("radio", name="Approve Brief", exact=False).check()
        region.get_by_role("button", name="Confirm Approve Brief").click()
        expect(region.locator(".in-factory")).to_have_count(0, timeout=8000)
    run = cli("read", "brief")["records"][0]["runs"][0]["run"]
    assert run["state"]["kind"] == "finished" and run["answered"][0]["from"] == "browser"


def records(browser: Browser, m: Mallee) -> None:
    subprocess.check_output([BIN, "apps", "install", ROOT / "examples/apps/brief", "--grant"], cwd=m.repo, env=m.env)
    with window(browser, m, "/apps/brief/topics") as w:
        page = w.page
        page.get_by_role("button", name="New record").click()
        page.get_by_label("Title", exact=True).fill("Meeting")
        page.get_by_label("notes", exact=True).fill("Monday")
        page.get_by_role("button", name="Save", exact=True).click()
        page.get_by_role("searchbox", name="Search records").fill("Monday")
        page.get_by_role("button", name="Meeting New").click()
        page.get_by_role("button", name="Preview Prepare a brief").click()
        page.get_by_role("button", name="Start run").click()
        expect(page.get_by_role("button", name="Meeting Waiting for Writer")).to_be_visible()
        page.get_by_role("button", name="Edit", exact=True).click()
        page.get_by_label("Title", exact=True).fill("Unsaved")
        def cli(*args: str):
            return json.loads(subprocess.check_output([BIN, "apps", *args], cwd=m.repo, env=m.env))
        record = cli("read", "brief")["records"][0]
        job = record["runs"][0]
        cli("act", "brief", json.dumps(dict(op="stop", id=record["id"], run=job["run"]["id"])))
        expect(page.get_by_role("button", name="Meeting Stopped")).to_be_visible()
        expect(page.get_by_label("Title", exact=True)).to_have_value("Unsaved")


if __name__ == "__main__":
    main({"records": with_mallee(records), "decision": with_mallee(decision), "notebook": with_mallee(notebook)})
