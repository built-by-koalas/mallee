"""Run python3 tests/web_terminal.py target/debug/mallee --browser=chromium."""
import os
from playwright.sync_api import Browser, expect
from web_harness import Mallee, main, window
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
        command("exit")
        expect(p.get_by_text("Shell exited")).to_be_visible()
        p.get_by_role("button", name="Restart terminal").click()
        expect(p.locator(".xterm-helper-textarea")).to_be_focused()
        command('echo "Fruit is ${FRUIT:-unset}"')
        expect(screen).to_contain_text("Fruit is unset")
        command("echo $$ > shell.pid")
        pid_file = m.repo / "shell.pid"
        w.until("shell wrote its pid in the checkout", lambda: pid_file.exists() and pid_file.read_text().strip())
        pid = int(pid_file.read_text())
        p.get_by_role("button", name="End terminal").click()
        expect(screen).to_have_count(0)

        def ended() -> bool:
            try:
                os.kill(pid, 0)
            except ProcessLookupError:
                return True
            return False

        w.until("the terminal process was reaped", ended)


if __name__ == "__main__":
    main({"local_shell": with_mallee(local_shell)})
