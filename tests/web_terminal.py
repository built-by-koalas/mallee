"""Run python3 tests/web_terminal.py target/debug/mallee --browser=chromium."""
import os
from playwright.sync_api import Browser, expect
from web_harness import Mallee, main, window, until
from web_pages import with_mallee


def local_shell(browser: Browser, m: Mallee) -> None:
    pane = m.agent("Check the harvest")
    with window(browser, m, size=(1360, 860)) as w:
        w.open("Check the harvest")
        initial = m.words(pane)
        p = w.page
        toggle = p.get_by_role("button", name="Terminal", exact=True)
        toggle.click()
        screen = p.locator(".xterm-rows")
        expect(p.locator(".xterm-helper-textarea")).to_be_focused()

        def command(text: str) -> None:
            p.keyboard.insert_text(text)
            p.keyboard.press("Enter")

        command("printf 'Working in %s\\n' \"$PWD\"")
        expect(screen).to_contain_text("Working in " + str(m.repo))
        command("export FRUIT=pears")
        p.keyboard.press("Control+Backquote")
        expect(screen).not_to_be_visible()
        toggle.click()
        expect(p.locator(".xterm-helper-textarea")).to_be_focused()
        command('echo "Harvest of $FRUIT"')
        expect(screen).to_contain_text("Harvest of pears")
        p.get_by_role("button", name="Expand", exact=True).click()
        expect(p.locator(".xterm-helper-textarea")).to_be_focused()
        command("sh -c 'echo running-$FRUIT; exec sleep 60'")
        expect(screen).to_contain_text("running-pears")
        p.keyboard.press("Control+c")
        expect(screen).to_contain_text("^C")
        command("echo answer-$((6 * 7))")
        expect(screen).to_contain_text("answer-42")
        assert m.words(pane) == initial, m.words(pane)
        command("echo starting-$FRUIT; sleep 2; echo finished-$FRUIT > finished")
        expect(screen).to_contain_text("starting-pears")
        p.get_by_role("button", name="New terminal").click()
        tabs = p.get_by_role("group", name="Terminal tabs").get_by_role("button")
        expect(tabs).to_have_count(2)
        expect(tabs.nth(1)).to_have_attribute("aria-pressed", "true")
        expect(p.locator(".xterm-helper-textarea")).to_be_focused()
        command('echo "Fruit is ${FRUIT:-unset}"')
        expect(screen).to_contain_text("Fruit is unset")
        tabs.first.click()
        expect(tabs.first).to_have_attribute("aria-pressed", "true")
        expect(screen).to_contain_text("starting-pears")
        tabs.last.click()
        expect(tabs.last).to_have_attribute("aria-pressed", "true")
        expect(screen).to_contain_text("Fruit is unset")
        command("echo $$ > shell.pid")
        pid_file = m.repo / "shell.pid"
        w.until("shell wrote its pid in the checkout", lambda: pid_file.exists() and pid_file.read_text().strip())
        pid = int(pid_file.read_text())
        p.get_by_role("button", name="End terminal").click()
        p.get_by_role("button", name="End shell", exact=True).click()
        expect(tabs).to_have_count(1)

        def ended() -> bool:
            try:
                os.kill(pid, 0)
            except ProcessLookupError:
                return True
            return False

        w.until("the terminal process was reaped", ended)
        m.agent("Review the harvest")
        w.open("Review the harvest")
        toggle.click()
        expect(tabs).to_have_count(1)
        expect(p.locator(".xterm-helper-textarea")).to_be_focused()
        command('echo "Another thread $FRUIT"')
        expect(screen).to_contain_text("Another thread pears")
        p.reload()
        toggle.click()
        expect(tabs).to_have_count(1)
        expect(p.locator(".xterm-helper-textarea")).to_be_focused()
        command('echo "After reload $FRUIT"')
        expect(screen).to_contain_text("After reload pears")
        command('echo detached-$FRUIT; while [ ! -f resume ]; do sleep .1; done; echo "Still here $FRUIT" > persisted')
        expect(screen).to_contain_text("detached-pears")

    m.run("stop")
    m.child.wait(timeout=35)
    assert not (m.repo / "persisted").exists()
    (m.repo / "resume").touch()
    until("detached job finished", lambda: (m.repo / "persisted").is_file(), wait=8)
    assert (m.repo / "persisted").read_text().strip() == "Still here pears"
    m.start()
    with window(browser, m) as w:
        w.open("Check the harvest")
        p = w.page
        p.get_by_role("button", name="Terminal", exact=True).click()
        expect(p.locator(".xterm-helper-textarea")).to_be_focused()
        command('cat persisted; echo "Restarted $FRUIT"')
        expect(p.locator(".xterm-rows")).to_contain_text("Restarted pears")
        assert (m.repo / "finished").read_text().strip() == "finished-pears"
        command("exit")
        expect(p.locator(".xterm-rows")).to_have_count(0)


if __name__ == "__main__":
    main({"local_shell": with_mallee(local_shell)})
