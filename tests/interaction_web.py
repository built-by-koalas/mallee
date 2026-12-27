"""Chrome and the TUI against two disposable Mallee homes and provider stand-ins.

Run with PW pointing to playwright-core, and pass the Mallee executable.
Run with TEST_HANDOFF=1 or TEST_HANDOFF=remote for local or remote Codex to Claude.
"""
import json
import os
import re
import shutil
import signal
import subprocess
import tempfile
import time
from pathlib import Path

import phone_home
import tui_terminal as tui

BROWSER = r'''
const assert = require("node:assert/strict");
const {chromium} = require(process.env.PW);
const target = process.env.MALLEE_TEST_URL;
const address = name => new URL(name, target).href.split("#")[0];
const local = "/new/" + encodeURIComponent(process.env.LOCAL_PROJECT);
const second = "/new/" + encodeURIComponent(process.env.SECOND_PROJECT);
const remote = "/new/" + encodeURIComponent(process.env.REMOTE_PROJECT) + "/box";
const box = p => p.getByRole("textbox", {name:"What should be done"});
const save = async (p, value) => {
  const receipt = p.waitForResponse(r => {
    try { const call = r.request().postDataJSON(); return call.method === "draft" && call.params.text === value; }
    catch { return false; }
  });
  await box(p).fill(value);
  assert((await (await receipt).json()).result !== undefined, "draft was not saved");
};

const submit = async (p, keyboard = false) => {
  const button = p.getByRole("button",{name:"Send answer",exact:true});
  await p.locator("section.q").last().scrollIntoViewIfNeeded();
  await button.scrollIntoViewIfNeeded();
  await p.waitForTimeout(1000); // Selecting an answer can move the confirmation control.
  const answer = p.waitForResponse(r => {
    try { return r.request().postDataJSON().method === "answer"; }
    catch { return false; }
  }, {timeout:10000});
  if (keyboard) await button.press("Enter");
  else await button.click();
  const result = await (await answer.catch(async error => {
    console.error("Question waiting after Send", (await p.locator("section.q").last().innerText()).slice(0,1100));
    throw error;
  })).json();
  assert.equal(result.result,true,JSON.stringify(result));
};

(async () => {
  const browser = await chromium.launch({channel:"chrome"});
  try {
    const context = await browser.newContext({viewport:{width:1440,height:950}});
    const page = await context.newPage();
    await page.goto(target);
    if (process.env.TEST_HANDOFF) {
      const far = process.env.TEST_HANDOFF === "remote";
      if (far) {
        await page.goto(address("/machines"));
        await page.getByRole("button", {name:/box.*garden.*thread/}).click();
        await page.getByRole("button", {name:"garden + New thread",exact:true}).waitFor();
      }
      await page.goto(address("/t/" + encodeURIComponent((far ? "@box/" : "") + "codex:th-1")));
      await page.getByText("done: garden source",{exact:true}).last().waitFor();
      await page.keyboard.press("Control+p");
      const panel = page.getByRole("dialog",{name:"Switch"});
      await panel.getByRole("radio",{name:"claude",exact:true}).check();
      await panel.getByRole("radio",{name:"Haiku",exact:true}).check();
      await panel.getByRole("button",{name:"Choose claude"}).click();
      const draft = page.locator("main textarea").last();
      await draft.fill("garden handoff");
      const sent = page.waitForResponse(r => r.request().postData()?.includes('"method":"say"'),{timeout:60000});
      await draft.press("Enter");
      const reply = await (await sent).json();
      assert.match(reply.result?.thread ?? "", far ? /^@box\/claude:/ : /^claude:/, JSON.stringify(reply));
      await page.getByText("Reply to garden handoff",{exact:true}).last().waitFor();
      return;
    }
    await page.goto(address(local));
    await page.getByLabel("Where it works").getByText("In the folder itself").waitFor({state:"attached"});
    await save(page, "Local project draft");
    await page.goto(address(second));
    await page.getByLabel("Where it works").getByText("In the folder itself").waitFor({state:"attached"});
    assert.equal(await box(page).inputValue(), "");
    await save(page, "Second project draft");

    await page.goto(address("/machines"));
    await page.getByRole("button", {name:/box.*garden.*thread/}).click();
    await page.getByRole("button", {name:"garden + New thread",exact:true}).click();
    assert.equal(page.url(), address(remote));
    await page.getByRole("heading", {name:"New thread on box",exact:true}).waitFor();
    await page.getByText(process.env.REMOTE_PROJECT,{exact:true}).waitFor();
    await page.getByLabel("Where it works").getByText("In the folder itself").waitFor({state:"attached"});
    assert.equal(await box(page).inputValue(), "");
    await save(page, "Remote project draft");
    await page.reload();
    await page.waitForFunction(() => document.querySelector('textarea[aria-label="What should be done"]')?.value === "Remote project draft");

    const compact = await context.newPage({viewport:{width:390,height:844}});
    await compact.setViewportSize({width:390,height:844});
    await compact.goto(address(remote));
    await compact.getByRole("heading", {name:"New thread on box"}).waitFor();
    await compact.getByRole("button", {name:"Back to Machines"}).press("Enter");
    await compact.getByRole("heading", {name:"Machines",exact:true}).waitFor();
    await compact.goto(address(local));
    await compact.waitForFunction(() => document.querySelector('textarea[aria-label="What should be done"]')?.value === "Local project draft");
    await page.goto(address(second));
    await page.waitForFunction(() => document.querySelector('textarea[aria-label="What should be done"]')?.value === "Second project draft");
    await compact.close();
    console.log("PASS Chrome project drafts, second window, compact keyboard navigation and exact SSH handoff");

    await page.bringToFront();
    await page.goto(address("/inbox"));
    await page.getByText("Questions are unavailable on away.",{exact:false}).waitFor();
    const rows = page.locator(".around-row").filter({hasText:"Pick fruit"});
    const remoteQuestion = rows.filter({hasText:process.env.REMOTE_PROJECT});
    await remoteQuestion.waitFor();
    await rows.filter({hasText:process.env.LOCAL_PROJECT}).click();
    const choice = page.getByRole("radio",{name:"Plum",exact:true});
    await choice.waitFor();
    await page.getByText(process.env.LOCAL_PROJECT,{exact:false}).first().waitFor({state:"attached"});
    await page.reload();
    await choice.waitFor();
    assert.equal(await page.getByRole("button",{name:"Send answer",exact:true}).isDisabled(), true);
    await page.waitForTimeout(900); // The card deliberately rejects input while it settles.
    await choice.check();
    await submit(page);
    await page.getByText("done: Plum",{exact:true}).waitFor({timeout:10000}).catch(async error => {
      console.error("Conversation after accepted answer",new URL(page.url()).pathname,(await page.locator("main").innerText()).slice(0,1600));
      throw error;
    });
    await page.reload();
    await page.getByText("done: Plum",{exact:true}).waitFor();
    assert.equal(await choice.count(),0);
    console.log("PASS Chrome Inbox to conversation, explicit async choice, automatic reply and reload");
    await page.goto(address("/inbox"));
    await remoteQuestion.click();
    await page.getByRole("radio",{name:"Pear",exact:true}).waitFor();
    await page.locator(".q-where").filter({hasText:"On box"}).waitFor();
    await page.waitForTimeout(900);
    await page.getByRole("radio",{name:"Pear",exact:true}).check();
    await submit(page);
    await page.getByText("done: Pear",{exact:true}).waitFor();
    const follow = page.getByRole("textbox",{name:"Message to codex",exact:true});
    await follow.fill("remote-follow-up");
    await page.keyboard.press("Control+p");
    const panel = page.getByRole("dialog",{name:"Switch"});
    await panel.getByRole("radio",{name:"Shop 2",exact:true}).check();
    await panel.getByRole("button",{name:"Switch",exact:true}).click();
    await page.getByText(/codex is on shop-2/).waitFor();
    assert.equal(await follow.inputValue(),"remote-follow-up");
    await follow.press("Enter");
    await page.getByText("done: remote-follow-up",{exact:true}).waitFor();
    console.log("PASS Chrome remote question and follow-up reached the owning simulated SSH host");

    await page.goto(address("/t/" + encodeURIComponent("codex:th-1")));
    const message = page.getByRole("textbox",{name:"Message to codex",exact:true});
    await message.fill("ask");
    await message.press("Enter");
    const apple = page.getByRole("radio",{name:/^Apple/});
    await apple.waitFor();
    await page.waitForTimeout(900);
    await apple.check();
    await submit(page);
    const own = page.getByRole("textbox",{name:"Your own words",exact:true});
    await own.waitFor();
    await page.waitForTimeout(900);
    await own.fill("Fixture write-in");
    // The next card protects the old Send button's pointer position.
    await submit(page, true);
    await page.getByText(/answered:.*Fixture write-in/).waitFor();
    console.log("PASS Chrome Codex blocking choice and write-in reached one provider request");
  } finally {
    await browser.close();
  }
})().catch(error => { console.error(error); process.exitCode = 1; });
'''

with tempfile.TemporaryDirectory(prefix="mi-", dir="/tmp") as temp:
    root = Path(temp).resolve()
    home, project, peer = phone_home.prepare(root)
    second = root / "second" / project.name
    second.mkdir(parents=True)
    remote = peer/"mapped"/"garden"
    remote.parent.mkdir()
    phone_home.git("clone", "-q", "--local", str(project), str(remote), cwd=peer)
    for h in (home, peer):
        (h/"config/mallee/tui.toml").write_text('new-layout = true\nmode = "chat"\n')
        (h/"bin/codex").unlink()
        stand_in = Path(__file__).resolve().parents[1]/"crates/driver/src/wire/codex/stand_in.py"
        shutil.copyfile(stand_in, h/"bin/codex")
        (h/"bin/codex").chmod(0o700)
        if h == peer:
            (h/".codex").mkdir(exist_ok=True)
            (h/".codex/models_cache.json").write_text(json.dumps({"models":[
                dict(slug=f"shop-{n}", display_name=f"Shop {n}", visibility="list", priority=n) for n in (1,2)]}))
    config = home/"config/mallee"
    (config/"projects").write_text(f"{project}\n{second}\n")
    (config/"runtimes.json").write_text('[{"name":"box","ssh":"box"},{"name":"away","ssh":"away"}]')
    (config/"machine-roots.json").write_text(json.dumps({str(project):{"box":str(remote)}}))
    (peer/"config/mallee/projects").write_text(str(remote)+"\n")
    env = {**os.environ, **tui.environment(home), "STAND_IN":"models"}
    for inherited in ("CODEX_HOME", "CLAUDE_CONFIG_DIR", "PI_CODING_AGENT_DIR", "XDG_CACHE_HOME"):
        env.pop(inherited, None)

    def run(*args, check=True, owner=home, cwd=project):
        return subprocess.run([tui.BIN, *args], cwd=cwd, env={**env, **tui.environment(owner)}, capture_output=True,
                              text=True, timeout=35, check=check)

    def sent_to(owner):
        stream = next((owner/".cache/mallee/streams").glob("w-*/in.jsonl"))
        events = [json.loads(line) for line in stream.read_text().splitlines()]
        return events, [r["params"]["input"][-1]["text"] for r in events if r.get("method") == "turn/start"]

    try:
        if os.environ.get("TEST_HANDOFF"):
            # Codex normally saves its own transcript, read when the next agent takes over.
            owner, folder = (peer, remote) if os.environ["TEST_HANDOFF"] == "remote" else (home, project)
            sessions = owner/".codex/sessions/2026/01/01"
            sessions.mkdir(parents=True)
            rows = [dict(type="session_meta", payload=dict(cwd=str(folder), id="th-1"))]
            for role, text in [("user","garden source"), ("assistant","done: garden source")]:
                rows.append(dict(type="response_item", payload=dict(type="message", role=role, content=[dict(text=text)])))
            (sessions/"rollout-2026-01-01T00-00-00-th-1.jsonl").write_text("".join(json.dumps(r)+"\n" for r in rows))
            (owner/".claude/.credentials.json").write_text("{}")
            run("sub", "start", "codex", "--name", "garden", "garden source", owner=owner, cwd=folder)
            url = re.search(r"http://127\.0\.0\.1:[0-9]+/\S+", run("web", "--no-open").stdout).group()
            subprocess.run(["node","-e",BROWSER], env={**env, "MALLEE_TEST_URL":url}, timeout=100, check=True)
            [started] = (owner/"started").read_text().splitlines()
            args = json.loads(started)[2]
            assert args[args.index("--model")+1] == "haiku", args
            assert next(owner.glob("chat-*.input")).read_text().splitlines().count("garden handoff") == 1
            print("PASS Chrome handed a live protocol Codex thread to Claude Haiku once")
            raise SystemExit(0)

        started = run("sub", "start", "codex", "--name", "async-fruit", "fruit-item")
        assert "started on its task" in started.stdout, started
        started = run("sub", "start", "codex", "--name", "async-fruit", "fruit-item", owner=peer, cwd=remote)
        assert "started on its task" in started.stdout, started
        program = run("web", "--no-open", check=False)
        assert program.returncode == 0, program.stderr
        url = re.search(r"http://127\.0\.0\.1:[0-9]+/\S+", program.stdout).group()
        browser = subprocess.run(["node", "-e", BROWSER], env={
            **env, "MALLEE_TEST_URL":url, "LOCAL_PROJECT":str(project),
            "SECOND_PROJECT":str(second), "REMOTE_PROJECT":str(remote),
        }, timeout=150)
        for owner, picked in ((home, "Plum"), (peer, "Pear")):
            events, turns = sent_to(owner)
            if browser.returncode != 0:
                print("Fixture start messages", owner.name, turns, flush=True)
            else:
                assert turns == ["fruit-item", picked] + (["ask"] if owner == home else ["remote-follow-up"]), turns
                if owner == peer:
                    sent = [r["params"] for r in events if r.get("method") == "turn/start"]
                    assert sent[-1]["model"] == "shop-2", sent
                if owner == home:
                    replies = [r["result"]["answers"] for r in events if r.get("id") == 9 and "result" in r]
                    assert replies == [{"a":{"answers":["Apple"]},"b":{"answers":["Fixture write-in"]}}], replies
        assert browser.returncode == 0, "Chrome regression failed"

        terminal = tui.Terminal(home, cwd=project, args=("codex", "--here", "--thread", "th-1"))
        terminal.tmux("resize-window", "-t", terminal.target, "-x", "160", "-y", "38")
        terminal.expect("Esc back to the agent")
        terminal.keys("Escape")
        terminal.expect("Fixture write-in")
        terminal.paste("fixture follow-up")
        terminal.keys("Enter")
        terminal.expect("done: fixture follow-up")
        print("PASS TUI opened the same conversation and continued it")
        terminal.paste("fruit-item")
        terminal.keys("Enter")
        terminal.expect("Pick fruit")
        terminal.keys("C-l")
        terminal.expect("Waiting on you  1")
        terminal.expect("Pick fruit")
        terminal.expect(str(project))
        terminal.keys("Enter")
        terminal.expect("Pear")
        time.sleep(1)  # The choice cannot take keys from the prior screen.
        terminal.keys("1")
        terminal.expect("done: Pear")
        print("PASS TUI Inbox reopened the async card and delivered the selected answer")
        terminal = tui.Terminal(peer, cwd=remote, args=("codex", "--here", "--thread", "th-1"))
        terminal.expect("done: remote-follow-up")
        terminal.paste("peer fixture follow-up")
        terminal.keys("Enter")
        terminal.expect("done: peer fixture follow-up")
        print("PASS peer TUI opened its own conversation and continued it")
        assert sent_to(home)[1] == ["fruit-item", "Plum", "ask", "fixture follow-up", "fruit-item", "Pear"]
        assert sent_to(peer)[1] == ["fruit-item", "Pear", "remote-follow-up", "peer fixture follow-up"]
    finally:
        run("web", "stop", check=False)
        for socket in (root/"mux", home/"private.sock", peer/"private.sock"):
            if socket.is_socket():
                subprocess.run(["tmux", "-S", str(socket), "kill-server"], check=False, capture_output=True, env=env)
        for pid in root.glob("*/.cache/mallee/streams/w-*/pid"):
            try:
                os.killpg(int(pid.read_text()), signal.SIGTERM)
            except ProcessLookupError:
                pass
