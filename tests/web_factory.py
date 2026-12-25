"""Exercise the built-in factory card on the local test web server."""
import json
import subprocess
from playwright.sync_api import Browser, expect
from web_harness import Mallee, main, window
from web_pages import inbox, with_mallee


def current_question(browser: Browser, m: Mallee) -> None:
    subprocess.run(["git", "init", "-q"], cwd=m.repo, env=m.env, check=True)
    config = m.home / "config/mallee"
    config.mkdir(exist_ok=True, parents=True)
    (config / "projects").write_text(str(m.repo) + "\n")
    ident = "0a1b2c3d"
    folder = m.repo / ".git/mallee/factory" / ident
    folder.mkdir(parents=True)
    step = dict(id="accept", title="Accept", owner="starter", done="Read it", optional=False)
    workflow = dict(id="bug_fix", title="Bug fix", origin="built_in", machine="local", steps=[step], roles={}, checks={},
                    limits=dict(active_minutes=1, automatic_returns=2))
    setup = dict(workflow=workflow, input=dict(goal="Mend the tank", provided=True, change="worktree"),
                 base=dict(name="main", commit="a"), host=dict(name="local", label="here"), steps=[], commands=[],
                 leaves=[], stops=[], ends="Ready for PR", gaps=[])
    ask = dict(key=dict(run=ident, step="accept", attempt=1, inputs="old"), kind="approve", title="Accept asks you",
               question="Approve the repair?", why="Tests passed", bound=["head abc"], options=[
                   dict(pick="send_back", label="Send back", consequence="Fix again", needs_reason=True)])
    run = dict(id=ident, thread="factory:"+ident, revision=1, rules="", mallee="0", root=str(m.repo), state=dict(kind="needs_you"),
               active_seconds=0, limit_seconds=60, returns_used=0, returns_allowed=2, at="accept", prepared=[], answered=[],
               fixed=[], path=[], steps=[dict(id="accept", passed=False, attempts=[])], started=0, changed=0, stop=False,
               launched=0, setup=setup, ask=ask)
    file = folder / "run.json"
    file.write_text(json.dumps(run))
    with window(browser, m) as w:
        region = inbox(w)
        region.locator(".in-factory summary").click()
        expect(region).to_contain_text("Approve the repair?")
        region.get_by_role("radio").check()
        confirm = region.get_by_role("button", name="Confirm Send back")
        expect(confirm).to_be_disabled()
        region.get_by_role("textbox", name="Reason").fill("Check the seal")
        expect(confirm).to_be_enabled()
        ask["key"]["inputs"] = "new"
        ask["question"] = "Review the new repair?"
        file.write_text(json.dumps(run))
        confirm.click(timeout=1500)
        expect(region.locator(".in-factory")).to_contain_text("Review the new repair?", timeout=7000)
        region.locator(".in-factory summary").click()
        expect(region.get_by_role("radio")).not_to_be_checked()
        assert json.loads(file.read_text())["answered"] == []


if __name__ == "__main__":
    main({"current_question": with_mallee(current_question)})
