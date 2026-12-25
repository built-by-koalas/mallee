"""Install through the CLI, use the same registry in the browser."""
import subprocess
from playwright.sync_api import Browser, expect
from web_harness import Mallee, ROOT, main, window
from web_pages import with_mallee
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

if __name__ == "__main__":
    main({"notebook": with_mallee(notebook)})
