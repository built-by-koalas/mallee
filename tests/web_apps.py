"""Install through the CLI, use the same registry in the browser."""
import json
import subprocess
from playwright.sync_api import Browser, expect
from web_harness import Mallee, ROOT, main, window
from web_pages import with_mallee, inbox
from tui_terminal import BIN, Terminal

def notebook(browser: Browser, m: Mallee) -> None:
    subprocess.run([BIN, "apps", "install", ROOT / "examples/apps/notebook", "--grant"],
                   cwd=m.repo, env=m.env, check=True, stdout=subprocess.PIPE)
    guide = m.home / "guide"
    guide.mkdir()
    (guide / "mallee.toml").write_text(
        'version=1\nid="guide"\nname="Member guide"\nentry="home"\npermissions=[]\nfactories=[]\n'
        '[[pages]]\nid="home"\ntitle="Welcome"\ntext="Bring your library card."')
    subprocess.check_output([BIN, "apps", "install", guide, "--grant"], cwd=m.repo, env=m.env)
    (m.home / "config/mallee/tui.toml").write_text("sidebar-open = true\n")
    t = Terminal(m.home, "guide", cwd=m.repo)
    t.click("Apps")
    t.expect("Bring your library card.", absent="No records")
    with window(browser, m) as w:
        page = w.page
        page.get_by_role("link", name="Apps", exact=True).click()
        page.get_by_role("link", name="Member guide").click()
        expect(page.get_by_text("Bring your library card.")).to_be_visible()
        expect(page.get_by_role("button",name="New record")).to_have_count(0)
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
        page.get_by_label("notes", exact=True).fill("Tuesday")
        page.get_by_role("button", name="Save", exact=True).click()
        expect(page.get_by_role("heading", name="Unsaved", exact=True)).to_be_visible()
        expect(page.get_by_role("searchbox")).to_have_value("")
        page.get_by_role("searchbox").fill("Missing")
        page.get_by_role("button", name="Clear search").click()
        expect(page.get_by_role("article")).to_contain_text("Tuesday")


def builder(browser: Browser, m: Mallee) -> None:
    def cli(*args: str):
        return json.loads(subprocess.check_output([BIN, "apps", *args], cwd=m.repo, env=m.env))
    with window(browser, m, "/build") as w:
        page = w.page
        page.get_by_role("button", name="Briefs starter").click()
        expect(page.get_by_role("heading", name="Briefs · Sample preview")).to_be_visible()
        page.get_by_label("notes", exact=True).fill("Sample meeting at noon")
        page.get_by_role("button", name="Simulate failure").click()
        expect(page.get_by_role("heading", name="Prepare a brief · Needs you")).to_be_visible()
        page.get_by_role("button", name="Simulate success").click()
        expect(page.get_by_role("heading", name="Prepare a brief · Completed")).to_be_visible()
        expect(page.get_by_text("Workflow · 3 of 3")).to_be_visible()
        expect(page.locator(".app-copy").first).to_contain_text("Sample meeting at noon")
        assert cli("list") == []
        # Scripted agent reads and edits the same draft while the preview is open.
        d = cli("draft")
        source = d["source"].replace('name = "Briefs"', 'name = "Lab"')
        subprocess.run([BIN,"apps","save",str(d["revision"])],input=source,text=True,
                       env=m.env,cwd=m.repo,check=True,stdout=subprocess.PIPE)
        expect(page.get_by_role("heading", name="Lab · Sample preview")).to_be_visible()
        unsaved = source + "\n# Keep this edit"
        page.get_by_label("App source").fill(unsaved)
        page.get_by_role("button", name="Reload draft").click()
        page.get_by_role("button", name="Keep editing").click()
        expect(page.get_by_label("App source")).to_have_value(unsaved)
        page.get_by_role("button", name="Reload draft").click()
        page.get_by_role("button", name="Discard and reload").click()
        expect(page.get_by_label("App source")).to_have_value(source)
        page.get_by_label("App source").fill(source.replace('actions = ["summarize"]','actions = ["missing"]'))
        page.get_by_role("button", name="Save draft").click()
        expect(page.get_by_text("Showing last valid preview", exact=False)).to_be_visible()
        page.get_by_role("button", name="Undo edit").click()
        expect(page.get_by_label("App source")).to_have_value(source)
        assert cli("list")==[]
        page.get_by_role("button",name="Review install").click()
        page.get_by_role("button",name="Confirm install brief").click()
        page.get_by_role("link",name="Open installed app").click()
        expect(page.get_by_role("heading",name="Lab",exact=True)).to_be_visible()
        assert cli("read","brief")["records"]==[]


def restart(m: Mallee) -> None:
    m.run("stop")
    m.child.wait(timeout=35)
    m.start()


def starter(browser: Browser, m: Mallee, name: str) -> None:
    def cli(*args: str):
        return json.loads(subprocess.check_output([BIN, "apps", *args], cwd=m.repo, env=m.env))
    if name == "research":
        m.repo = m.home
        assert not (m.repo / ".git").exists()
    cli("install", str(ROOT / "examples/apps" / name), "--grant")
    (m.home / "config/mallee/tui.toml").write_text("sidebar-open = true\n")
    t = Terminal(m.home, "apps", cwd=m.repo)
    t.click("Apps")
    t.expect("No records")
    t.keys("n", "Example", "Tab", "Source A", "Tab", "Details", "Enter")
    t.expect("Preview")
    t.keys("1")
    t.expect("Enter to start")
    t.keys("Enter")

    def record():
        return cli("read",name)["records"][0]

    def submit(text: str):
        r=record()
        run=r["runs"][-1]["run"]
        cli("act",name,json.dumps(dict(op="submit",id=r["id"],run=run["id"],revision=run["revision"],output=text)))

    def approve(label: str):
        with window(browser,m) as w:
            region=inbox(w)
            region.locator(".in-factory summary").click()
            region.get_by_role("radio",name=label).check()
            region.get_by_role("button",name="Confirm "+label).click()
            expect(region.locator(".in-factory")).to_have_count(0,timeout=8000)

    if name=="engineering":
        t.expect("Needs you")
        approve("Approve Plan")
        t.expect("Waiting for Builder")
        submit("Tests: failed")
        submit("Tests: passed")
        t.expect("Waiting for Reviewer")
        submit("Independent review complete")
        approve("Approve Review findings")
        assert record()["runs"][0]["run"]["returns_used"]==1
    else:
        t.expect("Needs you")
        approve("Approve Sources")
        t.expect("Completed")
        t.keys("2")
        t.expect("Enter to start")
        t.keys("Enter")
        t.expect("Waiting for Researcher")
        submit("Source: first draft")
        with window(browser,m) as w:
            region=inbox(w)
            region.locator(".in-factory summary").click()
            region.get_by_role("radio",name="Send back").check()
            region.get_by_role("textbox",name="Reason").fill("Cite the minutes")
            region.get_by_role("button",name="Confirm Send back").click()
            expect(region.locator(".in-factory")).to_have_count(0,timeout=8000)
        t.expect("Cite the minutes")
        submit("Source: minutes")
        pending = record()
        restart(m)
        assert record() == pending
        approve("Approve Report")
        sources, report = record()["runs"]
        assert len(sources["run"]["answered"]) == 1
        assert len(report["run"]["answered"]) == 2
        assert len(report["artifacts"]) == 2
    t.expect("Completed")
    before = record()
    restart(m)
    assert record() == before
    with window(browser,m,"/apps/"+name) as w:
        w.page.get_by_role("button",name="Example Completed").click()
        w.page.reload()
        expect(w.page.get_by_role("article")).to_contain_text("Completed")
        if name == "engineering":
            for title in ("Timeline", "Evidence"):
                w.page.get_by_role("link", name=title, exact=True).click()
                expect(w.page.get_by_role("heading", name=title, exact=True)).to_be_visible()
                expect(w.page.get_by_role("article")).to_contain_text("Review findings")
            expect(w.page.get_by_role("article")).to_contain_text("Independent review complete")
        else:
            expect(w.page.get_by_role("article")).to_contain_text("Cite the minutes")
    assert all(job["run"]["state"]["kind"] == "finished" for job in before["runs"])


def remix(browser: Browser, m: Mallee) -> None:
    def cli(*args: str):
        return json.loads(subprocess.check_output([BIN, "apps", *args], cwd=m.repo, env=m.env))

    cli("install", str(ROOT / "examples/apps/research"), "--grant")
    cli("act", "research", json.dumps(dict(op="create", id="one", title="Original", fields={})))
    with window(browser, m, "/build") as w:
        page = w.page
        page.get_by_label("Edit installed app").select_option("research")
        expect(page.get_by_role("heading", name="Research · Sample preview")).to_be_visible()
        source = cli("draft")["source"].replace('id = "research"', 'id = "field-notes"')
        source = source.replace('name = "Research"', 'name = "Field notes"')
        source = source.replace("Do these documents cover the question?", "Are all dates verified?")
        source += '\n[[pages]]\nid = "extra"\ntitle = "Extra"\n'
        page.get_by_label("App source").fill(source)
        page.get_by_role("button", name="Save draft").click()
        expect(page.get_by_role("button", name="Extra")).to_be_visible()
        page.get_by_role("button", name="Review install").click()
        page.get_by_role("button", name="Confirm install field-notes").click()
        expect(page.get_by_role("link", name="Open installed app")).to_be_visible()

    restart(m)
    assert cli("read", "research")["records"][0]["title"] == "Original"
    assert cli("read", "field-notes")["records"] == []
    with window(browser, m, "/apps/field-notes") as w:
        w.page.get_by_role("link", name="Extra").click()
        expect(w.page.get_by_role("heading", name="Extra")).to_be_visible()


if __name__ == "__main__":
    main({"remix": with_mallee(remix), "engineering":with_mallee(lambda b,m:starter(b,m,"engineering")),
          "research":with_mallee(lambda b,m:starter(b,m,"research")), "builder": with_mallee(builder), "records": with_mallee(records), "decision": with_mallee(decision), "notebook": with_mallee(notebook)})
