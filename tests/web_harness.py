"""mallee in a real browser, for the web_*.py suites: a real `mallee web` with a home, a tmux and agents of the test's own
(phone_home.py's stand-ins), or the page alone with its made-up data. Needs Playwright: tests/web.Containerfile has it."""
from __future__ import annotations

from contextlib import contextmanager, suppress
from dataclasses import dataclass, field
import json
import os
from pathlib import Path
import re
import select
import shutil
import signal
import socket
import subprocess
from concurrent.futures import ThreadPoolExecutor
import sys
import tempfile
import threading
import traceback
import time
from typing import Callable, Iterator, Literal, Optional
from urllib.parse import urlsplit
import urllib.request

from playwright.sync_api import Browser, Error, Locator, Page, Response, Route, expect, sync_playwright

import phone_home
import tui_terminal

Engine = Literal["chromium", "firefox", "webkit"]
Theme = Literal["dark", "light"]
WIDE, ZOOMED, PHONE = (1440, 900), (720, 450), (390, 844)   # (a page at 200 % has half the room)
WAIT = float(os.environ.get("MALLEE_TEST_WAIT", "15"))  # seconds; a loaded machine wants more
ROOT = Path(__file__).resolve().parent.parent

expect.set_options(timeout=WAIT * 1000)


def until(what: str, test: Callable[[], object], wait: float = WAIT, pause: Callable[[float], None] = time.sleep) -> None:
    end = time.monotonic() + wait
    while not test():
        if time.monotonic() > end: raise AssertionError(what)
        pause(.05)


@dataclass
class Server:
    """What serves the page. `enter`: what an address needs at its end for a browser that wasn't here before, new for each:
    "?sample=shop", or "#c=…" with a code that is good once."""
    host: str
    enter: Callable[[], str] = lambda: ""

    def url(self, path: str = "/") -> str:
        end = self.enter()   # (first: a mallee started again can have another port)
        return f"http://{self.host}{path}{end}"


# The view this run is for: "canvas" (where nobody chose) or "chat" (tui.toml says so). Unset: not looked at.
MODE = os.environ.get("MALLEE_TEST_MODE", "")
MODES_SEEN: list[str] = []


class Mallee(Server):
    """`mallee web` in a home of its own. Its agents end by their own tmux socket."""

    def __init__(self, root: Path, env: Optional[dict[str, str]] = None):
        """`env`: over what the terminal suites have. MALLEE_START="" is a mallee in a window host of its own."""
        self.root = root
        self.home, self.repo, self.box = phone_home.prepare(root)
        self.env = {**tui_terminal.environment(self.home), **(env or {})}
        if MODE == "chat":   # (the key stands before the first table)
            layout = self.home / "config/mallee/tui.toml"
            layout.parent.mkdir(parents=True, exist_ok=True)
            layout.write_text('mode = "chat"\n' + (layout.read_text() if layout.exists() else ""))
        super().__init__("", self.code)
        self.start()

    def start(self) -> None:
        self.child = subprocess.Popen([tui_terminal.BIN, "web", "--serve"], cwd=self.repo, env=self.env, stdout=subprocess.PIPE, text=True, start_new_session=True)
        assert self.child.stdout
        said = self.child.stdout.readline()
        assert said == "ready\n", f"mallee web did not start: {said!r}"
        self.code()

    def run(self, *args: str) -> str:
        return subprocess.run([tui_terminal.BIN, "web", *args], cwd=self.repo, env=self.env, text=True, stdout=subprocess.PIPE, timeout=60, check=True).stdout

    def code(self) -> str:
        said = self.run("--no-open")
        found = re.search(r"http://(127\.0\.0\.1:\d+)/(#c=[\w-]+)", said)
        assert found, f"mallee web said no address: {said!r}"
        self.host = found[1]
        return found[2]

    def kill(self) -> None:
        """As when it crashes, by its pid."""
        self.child.kill()
        self.child.wait()

    def close(self) -> None:
        try:
            if self.child.poll() is None:
                self.child.send_signal(signal.SIGCONT)
                self.run("stop")
                self.child.wait(timeout=35)
        finally:
            if self.child.poll() is None: self.kill()
            tui_terminal.end_servers(self.root)

    def agent(self, *said: str, program: str = "claude", cwd: Optional[Path] = None, **tags: str) -> str:
        """A stand-in at work in the shop's folder. Its pane."""
        return str(phone_home.agent(self.home, cwd or self.repo, *said, program=program, **tags))

    def log(self, pane: str, kind: Literal["input", "keys"]) -> bytes:
        """Every word, or every key at a question, that this stand-in was sent."""
        file = self.home / f"chat-{self.home.name}-{pane[1:]}.{kind}"
        return file.read_bytes() if file.exists() else b""

    def words(self, pane: str) -> list[str]:
        return self.log(pane, "input").decode().splitlines()


class Between(Server):
    """Stands before a mallee and hears all that reaches it. One take-back it can hold: its answer, after mallee had it, or
    the take-back itself. (What Playwright's `route` holds goes to mallee once more as it is let go.)"""

    def __init__(self, m: Mallee):
        self.m = m
        self.holds: Optional[Literal["answer", "request"]] = None
        self.held: list[socket.socket] = []
        # what is held of each take-back, by its words and how many came before it. With their connections and answers
        self.rule: Optional[Callable[[str, int], Optional[Literal["answer", "request"]]]] = None
        self.ruled: list[tuple[Optional[Literal["answer", "request"]], socket.socket, bytes]] = []
        # each take-back that reached mallee, by its thread and number, and what mallee said
        self.arrived: list[tuple[str, int, str]] = []
        self.drafts: list[str] = []   # the words of each draft that came
        self.saved: list[str] = []    # of these, those that weren't held before mallee had them
        self.says: list[str] = []     # and of each message
        # as the next message comes the line breaks, before mallee has it: at once, or without a word to either side
        self.breaks: Optional[Literal["cut", "silent"]] = None
        self.broken: Optional[Literal["cut", "silent"]] = None
        self.back = threading.Event()
        self.fell: list[str] = []     # what went wrong in a connection's thread, where no scene would hear of it
        self.refuses = False          # each message after that names another process, and mallee says that its agent is gone
        self.door = socket.create_server(("127.0.0.1", 0))
        super().__init__(f"127.0.0.1:{self.door.getsockname()[1]}", m.code)
        threading.Thread(target=self.serve, daemon=True).start()

    def ends(self, how: Literal["killed", "stopped"] = "killed") -> None:
        """mallee ends, without a word or by its own `stop`, and nobody answers at the page's address. (Its own port can be another scene's mallee's at once.)"""
        self.door.shutdown(socket.SHUT_RDWR)
        if how == "killed": self.m.kill()
        else: self.m.run("stop")

    def hold(self, what: Optional[Literal["answer", "request"]]) -> None:
        """The next take-back. What was held before is let go: a browser has six connections to one address, no more."""
        for page in self.held:
            with suppress(OSError): page.shutdown(socket.SHUT_RDWR)
        self.arrived, self.held, self.holds = [], [], what

    def answers(self) -> None:
        """The answers that `rule` held come now, late: each to the one who asked."""
        for what, page, answer in self.ruled:
            if what != "answer": continue
            with suppress(OSError):   # (gone meanwhile)
                page.sendall(answer)
                page.shutdown(socket.SHUT_WR)

    def mend(self) -> None:
        self.broken = None
        self.back.set()

    def gone(self) -> bool:
        """Whether this connection is lost. On a silent line nobody hears of it before the line is back."""
        how = self.broken
        if how == "silent": self.back.wait()
        return how is not None

    def serve(self) -> None:
        while True:
            try: page, _ = self.door.accept()
            except OSError: return
            threading.Thread(target=self.told, args=(page,), daemon=True).start()

    def told(self, page: socket.socket) -> None:
        try: self.one(page)
        except Exception: self.fell.append(traceback.format_exc())

    def one(self, page: socket.socket) -> None:
        """One connection, which has one request."""
        with page, suppress(OSError):
            asked = b""
            while b"\r\n\r\n" not in asked:
                more = page.recv(65536)
                if not more: return
                asked += more
            head, body = asked.split(b"\r\n\r\n", 1)
            length = re.search(rb"(?i)\r\ncontent-length: *(\d+)", head)
            while length and len(body) < int(length[1]):
                more = page.recv(65536)
                if not more: return
                body += more
            said = json.loads(body) if head.startswith(b"POST /api/do ") else {}
            p = said.get("params", {})
            back = said.get("method") == "draft" and bool(p.get("unqueue"))
            if said.get("method") == "say" and self.breaks:
                self.back.clear()
                self.broken, self.breaks = self.breaks, None
            if self.gone(): return
            if said.get("method") == "draft": self.drafts.append(p["text"])
            if said.get("method") == "say": self.says.append(p.get("text", ""))   # (one that waited goes by its id)
            if said.get("method") == "say" and self.refuses:   # (as long as before, for the head says how long)
                body, changed = re.subn(rb'("pid": ?)(\d)', lambda d: d[1] + (b"2" if d[2] == b"1" else b"1"), body)
                if changed != 1: self.says.clear()   # (it names no agent: the scene hears that nothing was said)
            hold, self.holds = (self.holds, None) if back else (None, self.holds)
            if back and self.rule: hold = self.rule(p["text"], len(self.ruled))
            answer = b""
            if hold != "request":
                if said.get("method") == "draft": self.saved.append(p["text"])
                with socket.create_connection(("127.0.0.1", int(self.m.host.split(":")[1]))) as there:
                    there.sendall(head.replace(self.host.encode(), self.m.host.encode()) + b"\r\n\r\n" + body)
                    if back:
                        answer = b"".join(iter(lambda: there.recv(65536), b""))
                        self.arrived.append((p["thread"], p["n"], answer.split(b"\r\n\r\n", 1)[-1].decode()))
                        if not hold: page.sendall(answer)
                    else:
                        while True:
                            ready = select.select([there, page], [], [], .1)[0]
                            if self.gone(): return
                            if page in ready and not page.recv(65536): break   # (gone, and mallee is to know)
                            if there not in ready: continue
                            more = there.recv(65536)
                            if not more: break
                            page.sendall(more)
            if back and self.rule: self.ruled.append((hold, page, answer))
            if hold:
                self.held.append(page)
                while page.recv(65536): pass   # until `hold` is called again: a browser can keep it longer than its tab


@contextmanager
def between(m: Mallee) -> Iterator[Between]:
    b = Between(m)
    try: yield b
    finally:
        b.door.close()
        b.mend()
        b.hold(None)
    assert not b.fell, "the proxy dropped a call:\n" + b.fell[0]


@contextmanager
def mallee(env: Optional[dict[str, str]] = None) -> Iterator[Mallee]:
    # /tmp: a tmux socket's path must be short
    with tempfile.TemporaryDirectory(prefix="web-", dir="/tmp") as temp:
        m = Mallee(Path(temp).resolve(), env)
        try: yield m
        finally: m.close()


@contextmanager
def sample() -> Iterator[Server]:
    """The page alone, from its source, with the made-up data of web/src/sample.ts. In a folder of its own, for vite takes
    one server for a project, and several of these can play side by side."""
    with tempfile.TemporaryDirectory(prefix=".sample-", dir=ROOT) as own:   # (there, so that links do for a copy)
        for part in ("web", "src/icons"):
            shutil.copytree(ROOT / part, Path(own) / part, symlinks=True, copy_function=os.link, ignore=shutil.ignore_patterns(".vite"))
        yield from served(Path(own) / "web")


def served(web: Path) -> Iterator[Server]:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port: int = s.getsockname()[1]
    vite = subprocess.Popen(["node", "node_modules/vite/bin/vite.js", "--port", str(port), "--strictPort"], cwd=web, stdout=subprocess.DEVNULL)
    server = Server(f"127.0.0.1:{port}")
    def up() -> bool:
        assert vite.poll() is None, "vite ended"
        try: return bool(urllib.request.urlopen(server.url(), timeout=2).status == 200)
        except OSError: return False
    try:
        until("vite does not answer", up, 60)
        yield server
    finally:
        vite.terminate()
        vite.wait(timeout=10)


def body(r: Response) -> str:
    try: return r.text()
    except Error: return "(no answer)"   # its page was loaded again since


@dataclass
class Window:
    """One tab, by the names a person or a screen reader has for what is in it."""
    page: Page
    server: Server
    wrong: list[str] = field(default_factory=list)
    asked: list[Response] = field(default_factory=list)

    @property
    def threads(self) -> Locator: return self.page.get_by_role("navigation", name="Threads")
    @property
    def title(self) -> Locator: return self.page.get_by_role("main").get_by_role("heading", level=1)
    @property
    def conversation(self) -> Locator: return self.page.get_by_role("region", name="Thread")
    @property
    def box(self) -> Locator: return self.page.get_by_role("textbox", name=re.compile("^Message to"))
    @property
    def card(self) -> Locator: return self.page.locator("section.q")   # (its name is what is asked)

    def picture(self, name: str) -> None:
        """Playwright lays a stylesheet of its own over the page for it, which WebKit refuses and tells: not the page's fault."""
        before = len(self.wrong)
        self.page.screenshot(path=pictures() / f"{name}-{self.page.context.browser.browser_type.name if self.page.context.browser else ''}.png")
        self.wait(.3)
        self.wrong[before:] = [w for w in self.wrong[before:] if "Refused to apply a stylesheet" not in w]

    # time.sleep would hold up what the page asks for as well
    def wait(self, seconds: float) -> None: self.page.wait_for_timeout(seconds * 1000)
    def breaks(self, meanwhile: Callable[[], object] = lambda: None) -> None:
        """The line to mallee breaks for 2 s. Offline alone only keeps new requests back: the open stream is cut by itself.
        (Its window is one that `breaks`.)"""
        self.page.context.set_offline(True)
        assert self.page.evaluate("window.cutLine()") > 0, "there was no line to cut"
        meanwhile()
        self.wait(2)
        self.page.context.set_offline(False)
    def until(self, what: str, test: Callable[[], object], wait: float = WAIT) -> None: until(what, test, wait, self.wait)

    def thread(self, name: str) -> Locator:
        """By its name alone: what it does is told too, before the name or behind it."""
        return self.threads.get_by_role("link").filter(has=self.page.locator(".name", has_text=re.compile("^" + re.escape(name))))
    def button(self, name: str) -> Locator: return self.page.get_by_role("button", name=name, exact=True)
    def choice(self, name: str | re.Pattern[str]) -> Locator: return self.card.get_by_role("radio", name=name)

    def traffic(self) -> list[str]:
        """What the page asked for last, and what it was told."""
        said = []
        for r in self.asked[-12:]:
            ask = json.loads(r.request.post_data or "{}")
            said.append(f"{ask.get('method')} {json.dumps(ask.get('params'))[:300]} -> {body(r)[:300]}")
        return said

    def told(self, method: str) -> list[str]:
        """The answers to all it asked by this method."""
        return [body(r) for r in self.asked if json.loads(r.request.post_data or "{}").get("method") == method]

    def open(self, name: str) -> None:
        self.thread(name).click()
        expect(self.title).to_have_text(name)

    def say(self, words: str) -> None:
        self.box.fill(words)
        self.box.press("Enter")

    def pick(self, name: str | re.Pattern[str]) -> Locator:
        """As a person: a card that came just now takes no choice yet."""
        expect(self.choice(name)).to_be_enabled()
        self.wait(.5)
        self.choice(name).check()
        return self.choice(name)

    def answer(self, name: str | re.Pattern[str]) -> None:
        self.pick(name)
        # (and Send counts once the card has stood still: brought into view first, as a click that scrolls to it moves the card)
        send = self.card.get_by_role("button", name="Send answer")
        send.scroll_into_view_if_needed()
        self.wait(1)
        send.click()


def loads(page: Page, server: Server, url: str) -> None:
    """A browser has six connections to one address, and one that waits for the answer to a `keepalive` request stays taken
    after its tab has closed (WebKit, Chromium): with six taken no page loads. So what is taken is told when one doesn't."""
    try: page.goto(url)
    except Error as e:
        if "Timeout" not in str(e): raise
        port, began = int(server.host.split(":")[1]), time.monotonic()
        try: answer = f"{urllib.request.urlopen(f'http://{server.host}/', timeout=5).status} after {time.monotonic() - began:.2f} s"
        except OSError as no: answer = repr(no)
        lines = [line.split() for line in Path("/proc/net/tcp").read_text().splitlines()[1:]]
        held = [line[3] for line in lines if line[2].endswith(f":{port:04X}")]   # (01: open, 08: the other end closed it)
        raise AssertionError(f"{e}\nasked beside it, the server answers {answer}; connections to it, by state: { {state: held.count(state) for state in set(held)} }; held by the proxy: {len(server.held) if isinstance(server, Between) else 'none here'}; the page: {page.url}, load {os.getloadavg()[0]:.0f}") from e


@contextmanager
def window(browser: Browser, server: Server, path: str = "/", size: tuple[int, int] = WIDE, theme: Theme = "dark", still: bool = False, beside: Optional[Window] = None, breaks: bool = False, visits: str = "data:") -> Iterator[Window]:
    """A new person's browser, at this address, or a second tab `beside` another. An error in the page, or a request to
    anywhere else but `visits`, fails the scene."""
    if beside:
        w = Window(beside.page.context.new_page(), server)   # (what goes wrong in it is told by the first)
        w.page.on("response", lambda r: w.asked.append(r) if r.url.endswith("/api/do") else None)
        try:
            loads(w.page, server, f"http://{server.host}{path}")
            yield w
        finally: w.page.close()
        return
    context = browser.new_context(viewport={"width": size[0], "height": size[1]}, color_scheme=theme, reduced_motion="reduce" if still else "no-preference")
    if breaks: context.add_init_script("""{ const real = window.fetch, lines = new Set();
        window.cutLine = () => { const n = lines.size; for (const line of lines) line.abort(); lines.clear(); return n; };
        window.fetch = (to, how = {}) => { if (!String(to).endsWith("/api/stream")) return real(to, how);
            const line = new AbortController(); lines.add(line);
            how.signal?.addEventListener("abort", () => { lines.delete(line); line.abort(); });
            return real(to, { ...how, signal: line.signal }); }; }""")
    w = Window(context.new_page(), server)
    context.on("weberror", lambda e: w.wrong.append(f"an error in the page: {e.error}"))
    # a refused style, script or address of the content policy is told on the console alone
    context.on("console", lambda m: w.wrong.append(f"console: {m.text}") if m.type == "error" and "Content" in m.text and "Policy" in m.text else None)
    if isinstance(server, (Mallee, Between)) and PAGE: context.route(f"http://{server.host}/**", lay_over)
    context.on("request", lambda r: None if r.url.startswith((f"http://{server.host}/", "data:", "blob:", visits)) else w.wrong.append(f"asked for {r.url}"))
    w.page.on("response", lambda r: w.asked.append(r) if r.url.endswith("/api/do") else None)
    # how each tab came in: whether it had a key (never which), and what it was told
    came: list[str] = []
    context.on("response", lambda r: came.append(f"{time.strftime('%X')} {urlsplit(r.url).path}, {'a' if r.request.headers.get('x-mallee-key') else 'no'} key: {r.status}")
               if r.url.endswith(("/api/enter", "/api/stream")) else None)
    try:
        loads(w.page, server, server.url(path))
        yield w
        if MODE and w.page.url.startswith(f"http://{server.host}/") and w.page.locator("nav, main").count():
            canvas = w.page.evaluate("document.documentElement.hasAttribute('data-canvas')")
            assert canvas == (MODE == "canvas"), f"the page is in {'Canvas' if canvas else 'Chat'}, and the run is for {MODE}"
            MODES_SEEN.append(MODE)
        assert not w.wrong, "\n".join(w.wrong)
    except (AssertionError, Error) as e:
        seen = [*w.wrong, *w.traffic(), *came[-12:]]   # (before the picture: WebKit's own style for it is refused by the content policy)
        shot = pictures() / f"failed-{int(time.time() * 1000)}.png"
        try: context.pages[0].screenshot(path=shot)
        except Error: pass
        for tab in context.pages:
            try: seen.append(f"at {time.strftime('%X')} {urlsplit(tab.url).path} has kept: {tab.evaluate('Object.keys(localStorage)')}")
            except Error as gone: seen.append(f"a tab that tells nothing more: {str(gone)[:100]}")
        raise AssertionError(f"{e}\nseen: {shot}\n" + "\n".join(seen)) from None
    finally:
        w.page.unroute_all(behavior="ignoreErrors")
        context.close()


# A page built since the program was: its files in place of those in the program, under the server's own headers.
PAGE = os.environ.get("MALLEE_TEST_PAGE", "")


def lay_over(route: Route) -> None:
    path = urlsplit(route.request.url).path
    if path.startswith("/api/"):
        route.fallback()
        return
    file = Path(PAGE) / path[1:]
    route.fulfill(response=route.fetch(), body=(file if path != "/" and file.is_file() else Path(PAGE) / "index.html").read_bytes())


def pictures() -> Path:
    out = Path(os.environ.get("MALLEE_TEST_PICTURES", tempfile.gettempdir())) / "mallee-web"
    out.mkdir(parents=True, exist_ok=True)
    return out


Scene = Callable[[Browser], None]


NOTHING = 3   # how a run ends in which no scene was played


class NotHere(Exception):
    """This browser can't be driven to it: the scene is told as not played, neither green nor red."""


def main(scenes: dict[str, Scene]) -> None:
    """<mallee | sample> [--browser=chromium,firefox,webkit] [--times=20] [--side=5] [part of a scene's name …]. One line for each, also as JSON."""
    engines: list[str] = ["chromium", "firefox", "webkit"]
    wanted: list[str] = []
    times, side, share = 1, 1, 0
    for arg in sys.argv[2:]:
        if arg.startswith("--browser="): engines = arg.split("=", 1)[1].split(",")
        elif arg.startswith("--times="): times = int(arg.split("=", 1)[1])
        elif arg.startswith("--side="): side = int(arg.split("=", 1)[1])
        elif arg.startswith("--share="): share = int(arg.split("=", 1)[1])
        else: wanted.append(arg)
    picked = {name: scene for name, scene in scenes.items() if not wanted or any(re.search(w, name) for w in wanted)}
    assert picked, f"no scene has {wanted} in its name"
    plays = [one for one in picked.items() for _ in range(times)]
    if share == 0 and side > 1:   # so many of this side by side, each with its share of the plays
        shares = [subprocess.Popen([sys.executable, *sys.argv, f"--share={i}"], stdout=subprocess.PIPE, text=True) for i in range(1, min(side, len(plays)) + 1)]
        def relayed(share: subprocess.Popen[str]) -> int:
            assert share.stdout
            return sum(1 for line in share.stdout if print(line, end="", flush=True) or line.startswith(("PASS  ", "FAIL  ", "NOT PLAYED  ")))
        with ThreadPoolExecutor(len(shares)) as pool: told_of = sum(pool.map(relayed, shares))
        ends = {p.wait() for p in shares}
        # none lost: as many lines as there were plays to make, or it is red whatever the shares say
        due = len(plays) * len(engines)
        print(f"{told_of} of {due} plays counted, in {len(shares)} shares", flush=True)
        if told_of != due: sys.exit(1)
        sys.exit(1 if ends - {0, NOTHING} else 0 if 0 in ends else NOTHING)
    if share: plays = plays[share - 1::side]
    told: list[dict[str, str]] = []
    with sync_playwright() as p:
        for engine in engines:
            browser = p[engine].launch()
            for name, scene in plays:
                began, why = time.monotonic(), ""
                try: scene(browser)
                except NotHere as e:
                    print(f"NOT PLAYED  {engine:<8} {name}: {e}", flush=True)
                    told.append({"browser": engine, "version": browser.version, "scene": name, "why": "", "not_played": str(e)})
                    continue
                except Exception as e: why = f"{type(e).__name__}: {e}"
                seen = f"  [{MODE}]" if MODE and MODES_SEEN else ""
                MODES_SEEN.clear()
                print(f"{'FAIL' if why else 'PASS'}  {engine:<8} {name}  {time.monotonic() - began:.1f} s{seen}{chr(10) + why if why else ''}", flush=True)
                told.append({"browser": engine, "version": browser.version, "scene": name, "why": why})
            browser.close()
    (pictures() / f"told-{time.time_ns()}.json").write_text(json.dumps(told, indent=1))
    failed = sum(1 for t in told if t["why"])
    left = sum(1 for t in told if "not_played" in t)
    print(f"{len(told) - failed - left} passed, {failed} failed, {left} not played")
    sys.exit(1 if failed else NOTHING if left == len(told) else 0)
