"""Takes the docs' screenshots from the real mallee, in a private tmux with a made-up home:
a demo project (shop), worktrees, a stack, and a scripted claude whose conversations are written as
claude writes them. Nothing of yours is read or shown.

  python3 design/screens.py target/debug/mallee [scene …]    # all scenes, or the ones named

Writes docs/screens/<scene>.png. Needs tmux, git, python3 with Pillow.
Set MALLEE_SCREENS_DIR to a short parent path for each run's temporary folder (default /tmp),
MALLEE_SCREENS_SIZE to COLSxROWS (default 116x44) and MALLEE_SCREENS_OUT to another folder for the PNGs.
MALLEE_SCREENS_TEXT=1 writes each scene's cells as <scene>.txt instead, and needs no Pillow or fonts (tests/grid.py).
"""
from __future__ import annotations

import json, os, re, shlex, shutil, subprocess, sys, tempfile, time, unicodedata
from pathlib import Path

TEXT = os.getenv("MALLEE_SCREENS_TEXT") == "1"
if not TEXT:
    from fontTools.ttLib import TTFont
    from PIL import Image, ImageDraw, ImageFont

BIN = str(Path(sys.argv[1]).resolve())
ONLY = sys.argv[2:]
OUT = Path(os.getenv("MALLEE_SCREENS_OUT") or "docs/screens").resolve()
TEMP = tempfile.TemporaryDirectory(prefix="mallee-screens-", dir=os.getenv("MALLEE_SCREENS_DIR") or "/tmp")
ROOT = Path(TEMP.name).resolve()
HOME = ROOT / "home"
SHOP = HOME / "code/shop"
COLS, ROWS = map(int, (os.getenv("MALLEE_SCREENS_SIZE") or "116x44").split("x"))

# ---------------------------------------------------------------- the made-up home

def sh(*args, cwd=None, env=None, check=True):
    return subprocess.run(args, cwd=cwd, env=env, text=True, capture_output=True, check=check).stdout

def git(*args, cwd=SHOP):
    env = {**os.environ, "GIT_AUTHOR_NAME": "Sam", "GIT_AUTHOR_EMAIL": "sam@example.com", "GIT_COMMITTER_NAME": "Sam",
           "GIT_COMMITTER_EMAIL": "sam@example.com", "HOME": str(HOME), "GIT_CONFIG_GLOBAL": "/dev/null"}
    return sh("git", *args, cwd=cwd, env=env)

FILES = {
    "README.md": "# shop\n\nA small online shop: products, search and a cart.\n\n    npm install\n    npm test\n",
    "package.json": '{\n  "name": "shop",\n  "type": "module",\n  "scripts": { "dev": "node src/server.js", "test": "node --test" }\n}\n',
    "src/server.js": "import { createServer } from 'node:http';\nimport { search } from './search.js';\n\ncreateServer((req, res) => {\n  const url = new URL(req.url, 'http://x');\n  res.end(JSON.stringify(search(url.searchParams.get('q') ?? '')));\n}).listen(3000, () => console.log('listening on :3000'));\n",
    "src/search.js": "import { products } from './products.js';\n\nexport function search(query) {\n  return products.filter((p) => p.name.includes(query));\n}\n",
    "src/products.js": "export const products = [\n  { id: 1, name: 'Teapot', price: 24 },\n  { id: 2, name: 'Tea cups', price: 18 },\n  { id: 3, name: 'Kettle', price: 39 },\n];\n",
    "src/cart.js": "export function total(items) {\n  return items.reduce((sum, i) => sum + i.price * i.qty, 0);\n}\n",
    "test/search.test.js": "import { test } from 'node:test';\nimport assert from 'node:assert';\nimport { search } from '../src/search.js';\n\ntest('finds by name', () => {\n  assert.equal(search('Kettle').length, 1);\n});\n",
}

def mallee(*args, cwd=SHOP, check=True):
    return sh(BIN, *args, cwd=cwd, check=check, env={**env(), "GIT_AUTHOR_NAME": "Sam", "GIT_AUTHOR_EMAIL": "sam@example.com", "GIT_COMMITTER_NAME": "Sam", "GIT_COMMITTER_EMAIL": "sam@example.com", "GIT_CONFIG_GLOBAL": "/dev/null"})

def make_kitty():
    """A description of kitty's terminal of its own: few machines have one, and tmux takes no client without."""
    like = subprocess.run(["infocmp", "-x", "xterm-256color"], text=True, capture_output=True, check=True).stdout
    names = next(line for line in like.splitlines() if line.startswith("xterm-256color|"))
    subprocess.run(["tic", "-x", "-o", str(ROOT / "terminfo"), "-"], input=like.replace(names, "xterm-kitty|KovIdTTY,"), text=True, capture_output=True, check=True)

def make_home():
    (HOME / "bin").mkdir(parents=True)
    (HOME / "config/mallee").mkdir(parents=True)
    (HOME / ".profile").write_text("PS1='$ '\n")   # a shell tab's prompt names no real machine or person
    # tests/grid.py's numbers are Chat's: it chooses Chat, whatever a new home opens in
    if os.environ.get("MALLEE_SCREENS_CHAT"): (HOME / "config/mallee/tui.toml").write_text('mode = "chat"\n')
    (HOME / "config/mallee/places.toml").write_text('names = ["sydney", "perth", "hobart", "darwin"]\n')
    cache = HOME / ".cache/mallee/driver"; cache.mkdir(parents=True)
    for p in ("pi", "opencode", "agy", "grok"):
        (cache / f"models-{p}.json").write_text("[]")
    SHOP.mkdir(parents=True)
    for name, body in FILES.items():
        (SHOP / name).parent.mkdir(parents=True, exist_ok=True)
        (SHOP / name).write_text(body)
    git("init", "-q", "-b", "main")
    git("add", "-A"); git("commit", "-qm", "A shop: products, search, a cart")
    (SHOP / "src/cart.js").write_text(FILES["src/cart.js"] + "\nexport function count(items) {\n  return items.reduce((n, i) => n + i.qty, 0);\n}\n")
    git("commit", "-qam", "Count the items in a cart")
    # a stack, made as mallee makes one: search-api on main, search-ui on it
    mallee("stack", "new", "search-api")
    (SHOP / "src/search.js").write_text("import { products } from './products.js';\n\nexport function search(query) {\n  const q = query.trim().toLowerCase();\n  return products.filter((p) => p.name.toLowerCase().includes(q));\n}\n")
    git("commit", "-qam", "Search ignores case and spaces")
    mallee("stack", "new", "search-ui")
    (SHOP / "src/results.js").write_text("export function render(results) {\n  return results.map((p) => `${p.name} · $${p.price}`).join('\\n');\n}\n")
    git("add", "-A"); git("commit", "-qm", "Show search results")
    # a worktree with an agent's work in it, not yet committed: what review shows
    git("worktree", "add", "-q", "-b", "fix-empty-search", str(HOME / "code/sydney"), "main")
    (HOME / "code/sydney/src/search.js").write_text("import { products } from './products.js';\n\nexport function search(query) {\n  const q = query.trim().toLowerCase();\n  if (!q) return [];\n  return products.filter((p) => p.name.toLowerCase().includes(q));\n}\n")
    (HOME / "code/sydney/test/search.test.js").write_text(FILES["test/search.test.js"] + "\ntest('an empty query finds nothing', () => {\n  assert.deepEqual(search('  '), []);\n});\n")
    agents()

# ---------------------------------------------------------------- a scripted claude, and what it said

def mangle(folder: Path) -> str:
    return re.sub(r"[^a-zA-Z0-9]", "-", str(folder))

class Thread:
    """A conversation written as claude writes its transcript."""
    def __init__(self, folder: Path, sid: str, title: str):
        self.folder, self.sid, self.lines, self.n = folder, sid, [], 0
        self.lines.append({"type": "ai-title", "aiTitle": title, "sessionId": sid})
        self.t = 1797000000

    def _base(self, kind):
        self.n += 1; self.t += 7
        return {"type": kind, "cwd": str(self.folder), "sessionId": self.sid, "uuid": f"{self.sid}-{self.n}",
                "timestamp": time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(self.t))}

    def you(self, text):
        self.lines.append({**self._base("user"), "message": {"role": "user", "content": text}}); return self

    def says(self, text):
        self.lines.append({**self._base("assistant"), "message": {"id": f"m{self.n}", "role": "assistant", "model": "claude-opus-5-5",
                           "content": [{"type": "text", "text": text}], "usage": {"input_tokens": 18200, "output_tokens": 640}}}); return self

    def tool(self, name, args, out="", patch=None, create=None):
        tid = f"toolu_{self.sid}_{self.n}"
        self.lines.append({**self._base("assistant"), "message": {"id": f"m{self.n}", "role": "assistant", "model": "claude-opus-5-5",
                           "content": [{"type": "tool_use", "id": tid, "name": name, "input": args}]}})
        result = {}
        if patch: result = {"filePath": args.get("file_path", ""), "structuredPatch": patch}
        if create is not None: result = {"type": "create", "filePath": args.get("file_path", ""), "content": create}
        self.lines.append({**self._base("user"), "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tid, "content": out}]},
                           "toolUseResult": result}); return self

    def took(self, ms):
        self.lines.append({**self._base("system"), "subtype": "turn_duration", "durationMs": ms}); return self

    def write(self):
        d = HOME / ".claude/projects" / mangle(self.folder); d.mkdir(parents=True, exist_ok=True)
        (d / f"{self.sid}.jsonl").write_text("".join(json.dumps(l) + "\n" for l in self.lines))

def hunk(old_start, lines):
    o = sum(1 for l in lines if not l.startswith("+")); n = sum(1 for l in lines if not l.startswith("-"))
    return [{"oldStart": old_start, "oldLines": o, "newStart": old_start, "newLines": n, "lines": lines}]

def agents():
    # claude, as mallee starts it: it names its session, shows a screen like claude's, and waits
    (HOME / "bin/claude").write_text(r'''#!/bin/sh
sid=""
while [ $# -gt 0 ]; do case "$1" in --session-id|--resume|-r) sid="$2"; shift;; esac; shift; done
[ -n "$sid" ] && tmux -S "$MALLEE_MUX_TMUX_SOCKET" set -p -t "$TMUX_PANE" @mallee_session "$sid"
printf '\n \033[38;5;173m✻\033[0m Welcome to \033[1mClaude Code\033[0m\n\n   /help for help, /status for your current setup\n\n   cwd: ~%s\n\n' "${PWD#$HOME}"
printf ' \033[38;5;246m> \033[0mmake an empty search return nothing, and test it\n\n'
printf ' \033[38;5;173m●\033[0m Update(src/search.js)\n   └  Updated src/search.js with 2 additions\n\n'
printf ' \033[38;5;173m●\033[0m Bash(npm test)\n   └  ✔ finds by name\n      ✔ an empty query finds nothing\n\n'
printf ' \033[38;5;173m●\033[0m Done: an empty or blank query now returns no results.\n\n'
printf '\033[38;5;240m╭──────────────────────────────────────────────────╮\033[0m\n\033[38;5;240m│\033[0m > \033[38;5;240m                                               │\033[0m\n\033[38;5;240m╰──────────────────────────────────────────────────╯\033[0m\n  ? for shortcuts\n'
if [ -e "$HOME/tab-questions" ]; then
    read -r line
    [ -s "$HOME/tab-questions" ] && { printf '\033[2J\033[H'; cat "$HOME/tab-questions"; exec sleep 100000; }
    printf '\033[2J\033[HWhich cases?\n❯ 1. Blank queries\n  2. All filters\nEnter to select · ↑/↓ to navigate · Esc to cancel\n'
fi
exec sleep 100000
''')
    (HOME / "bin/claude").chmod(0o755)
    sydney = HOME / "code/sydney"
    (Thread(sydney, "a1b2c3d4-fix-empty", "Empty search returns everything")
        .you("make an empty search return nothing, and test it")
        .says("I'll look at how search handles the query first.")
        .tool("Read", {"file_path": str(sydney / "src/search.js")}, FILES["src/search.js"])
        .says("`search('')` matches every product, because every name includes the empty string. I'll trim the query and return nothing when it's empty.")
        .tool("Edit", {"file_path": str(sydney / "src/search.js"), "old_string": "x", "new_string": "y"}, "updated",
              patch=hunk(3, [" export function search(query) {", "-  return products.filter((p) => p.name.includes(query));", "+  const q = query.trim().toLowerCase();", "+  if (!q) return [];", "+  return products.filter((p) => p.name.toLowerCase().includes(q));", " }"]))
        .tool("Edit", {"file_path": str(sydney / "test/search.test.js"), "old_string": "x", "new_string": "y"}, "updated",
              patch=hunk(6, ["   assert.equal(search('Kettle').length, 1);", " });", "+", "+test('an empty query finds nothing', () => {", "+  assert.deepEqual(search('  '), []);", "+});"]))
        .tool("Bash", {"command": "npm test", "description": "Run the tests"}, "✔ finds by name (0.4ms)\n✔ an empty query finds nothing (0.1ms)\nℹ tests 2\nℹ pass 2\nℹ fail 0")
        .says("Done. An empty or blank query now returns no results, and search ignores case.\n\n- `src/search.js`: trims and lowercases the query; returns `[]` when it's empty\n- `test/search.test.js`: a test for the empty query\n\nBoth tests pass. Press Ctrl+R to review the change.")
        .took(48000).write())
    koala = HOME / "config/mallee/agent"
    koala.mkdir(parents=True, exist_ok=True)
    (Thread(koala, "k0a1a000-orchestrate", "Search: fix empty results, then add a results page")
        .you("in ~/code/shop: fix the empty search bug, and in parallel have codex draft the results page")
        .says("Two independent tasks, so two worktrees and two agents:")
        .tool("Bash", {"command": "mallee worktree new fix-empty-search --with claude --say 'make an empty search return nothing, and test it'", "description": "A worktree for the fix"}, str(HOME / "code/sydney"))
        .tool("Bash", {"command": "mallee sub start codex --worktree results-page 'add src/results.js that renders search results as text, with a test'", "description": "Codex drafts the results page"}, "s2 · codex · ~/code/perth")
        .tool("Bash", {"command": "mallee sub wait s2 --timeout 540", "description": "Wait for codex"}, "s2 codex replied: Added src/results.js and test/results.test.js; npm test passes (3 tests).")
        .tool("Agent", {"description": "Check how the cart counts items", "subagent_type": "Explore", "prompt": "Read src/cart.js and say how items are counted."},
              "count() sums each item's qty; total() multiplies price by qty. Neither checks for a negative qty.")
        .you("[mallee] what your subs came to, while you were at rest:\n\n[s2] results-page codex replied:\nAdded src/results.js and test/results.test.js; npm test passes (3 tests).\n\n[s3] search-docs agy asks:\nShould the README show the empty-query rule?\nanswer it (about its task): mallee sub answer s3 <number>\n\n[s4] cart-check grok ended: it stopped before finishing")
        .says("Both are done:\n\n- **sydney** (`fix-empty-search`): claude made an empty query return nothing and added a test. 2 tests pass.\n- **perth** (`results-page`): codex added `src/results.js` and its test. 3 tests pass.\n\nReview each with **Ctrl+Z W**, open the worktree, then **Ctrl+R**. Nothing is pushed.")
        .took(212000).write())

# ---------------------------------------------------------------- driving it

SOCK = ROOT / "outer.sock"

def env():
    node = os.path.dirname(shutil.which("node") or "/usr/bin/node")
    return {**({"NO_COLOR":"1"} if os.getenv("MALLEE_SCREENS_THEME")=="mono" else {}), "PATH": f"{HOME / 'bin'}:/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin:{node}", "HOME": str(HOME), "TERM": "xterm-256color",
            "XDG_CONFIG_HOME": str(HOME / "config"), "XDG_DATA_HOME": str(HOME / "data"), "XDG_CACHE_HOME": str(HOME / ".cache"),
            "MALLEE_MUX_TMUX_SOCKET": str(HOME / "private.sock"), "TMUX_TMPDIR": str(ROOT), "SHELL": "/bin/sh", "LANG": "en_US.UTF-8"}

def tmux(*args):
    return subprocess.run(["tmux", "-S", str(SOCK), "-f", "/dev/null", *args], env=env(), text=True, capture_output=True, check=True).stdout

# The agents' logos: mallee draws them (kitty's graphics) only with a kitty in front of its tmux. With
# MALLEE_SCREENS_LOGOS=1 a stand-in kitty client is attached, what mallee sends is kept (pipe-pane), and the
# pictures are painted over their placeholder cells.
LOGOS = os.getenv("MALLEE_SCREENS_LOGOS") == "1"

class Screen:
    def __init__(self, cwd: Path, *args: str, start="here", outside=False):
        self.name = f"s{int(time.time() * 1000) % 10**8}"
        self.stream = ROOT / f"{self.name}.out"
        run = ["env", *(f"{k}={v}" for k, v in env().items()), f"MALLEE_START={start}", BIN, *args]
        if outside: run[1:1] = ["-u", "TMUX", "-u", "TMUX_PANE"]
        # with logos, the stand-in kitty is in front before mallee starts, so its first frame draws them
        tmux("new-session", "-d", "-s", self.name, "-x", str(COLS), "-y", str(ROWS), "-c", str(cwd), *(["sleep", "1000"] if LOGOS else run))
        tmux("set-option", "-s", "escape-time", "0")
        self.client = None
        if LOGOS:
            import pty, threading
            tmux("set-option", "-g", "allow-passthrough", "on")
            # on its window, not for all: with that, tmux 3.4 crashes on the next new session
            tmux("set-option", "-w", "-t", self.name, "window-size", "manual")
            tmux("pipe-pane", "-t", self.name, f"cat >> {shlex.quote(str(self.stream))}")
            master, slave = pty.openpty()
            self.client = subprocess.Popen(["tmux", "-S", str(SOCK), "attach", "-t", self.name], stdin=slave, stdout=slave, stderr=slave,
                                           env={**env(), "TERM": "xterm-kitty", "TERMINFO": str(ROOT / "terminfo")}, start_new_session=True,
                                           preexec_fn=lambda: __import__("fcntl").ioctl(0, __import__("termios").TIOCSCTTY, 0))
            os.close(slave)
            self.master = master
            def drain():
                try:
                    while os.read(master, 65536): pass
                except OSError: pass
            threading.Thread(target=drain, daemon=True).start()
            tmux("resize-window", "-t", self.name, "-x", str(COLS), "-y", str(ROWS))
            time.sleep(.5)
            tmux("respawn-pane", "-k", "-t", self.name, "-c", str(cwd), *run)

    def text(self):
        return tmux("capture-pane", "-pt", self.name).replace("\u00a0", " ")   # the clear cell after a sign

    def wait(self, words, gone=None, secs=60):
        end = time.monotonic() + secs
        while time.monotonic() < end:
            s = self.text()
            if words in s and (gone is None or gone not in s):
                time.sleep(.4)        # let it finish drawing
                return s
            time.sleep(.1)
        raise AssertionError(f"waiting for {words!r}\n{self.text()}")

    def sidebar(self) -> list[str]:
        """Its own 32 columns, without the marks a drawn logo's cells carry."""
        return ["".join(c for c in line if not unicodedata.combining(c))[:32] for line in self.text().splitlines()]

    def row(self, *words, cursor=False, gone=None, secs=60):
        """Wait for a row of the sidebar with all of `words`, the one its cursor is on if said, and none with `gone`."""
        end = time.monotonic() + secs
        while time.monotonic() < end:
            rows = self.sidebar()
            if any(all(w in r for w in words) and (r.startswith("›") or not cursor) for r in rows) and not any(gone and gone in r for r in rows):
                time.sleep(.4)        # let it finish drawing
                return
            time.sleep(.1)
        raise AssertionError(f"waiting for the row {words}, without {gone!r}\n{self.text()}")

    def to(self, words):
        """The cursor onto a row by its name, wherever the list has it: one key, then its move seen."""
        on = lambda: next((r for r in self.sidebar() if r.startswith("›")), "")
        self.keys("g")
        self.row("Search", cursor=True)
        for _ in range(40):
            was = on()
            if words in was: return
            self.keys("j", pause=0)
            end = time.monotonic() + 60
            while on() in ("", was) and time.monotonic() < end: time.sleep(.05)
        raise AssertionError(f"no row {words!r}\n{self.text()}")

    def keys(self, *keys, pause=.5):
        for k in keys:
            tmux("send-keys", "-t", self.name, *([k] if not k.startswith("lit:") else ["-l", k[4:]]))
            time.sleep(.08)
        time.sleep(pause)

    def shot(self, scene):
        # the made-up home as a person's home would read, where mallee prints a whole path
        if TEXT: (OUT / f"{scene}.txt").write_text(self.text()); return print("  ", scene)
        text = tmux("capture-pane", "-eN", "-pt", self.name).replace(str(HOME), "/Users/sam")
        draw(text, OUT / f"{scene}.png", pictures(self.stream) if LOGOS else {})
        print("  ", scene)

    def close(self):
        if self.client:
            self.client.kill(); self.client.wait(); os.close(self.master)
        tmux("kill-session", "-t", self.name)

def pictures(stream: Path) -> dict:
    """The PNGs mallee sent through tmux, by their id: kitty's escapes, each ESC doubled inside tmux's passthrough."""
    import base64, io
    raw = stream.read_bytes().decode("latin-1").replace("\x1b\x1b", "\x1b") if stream.exists() else ""
    out, cur, parts = {}, None, []
    for head, data in re.findall(r"\x1b_G([^;]*);([A-Za-z0-9+/=]*)\x1b\\", raw):
        keys = dict(kv.split("=", 1) for kv in head.split(",") if "=" in kv)
        if keys.get("i", "").isdigit(): cur, parts = int(keys["i"]), []
        parts.append(data)
        if keys.get("m", "0") == "0" and cur is not None:
            try: out[cur] = Image.open(io.BytesIO(base64.b64decode("".join(parts)))).convert("RGBA")
            except Exception: pass
            cur, parts = None, []
    return out

# ---------------------------------------------------------------- drawing a captured screen

BG, FG = (0, 0, 0), (214, 219, 224)   # black, as mallee is by default
PALETTE = [(40, 44, 52), (224, 108, 117), (152, 195, 121), (229, 192, 123), (97, 175, 239), (198, 120, 221), (86, 182, 194), (171, 178, 191),
           (92, 99, 112), (224, 108, 117), (152, 195, 121), (229, 192, 123), (97, 175, 239), (198, 120, 221), (86, 182, 194), (230, 230, 230)]
S = 2                                   # 2x, sharp on a high-density screen
CW, CH = 11 * S, 22 * S
if not TEXT:
    FONTS = Path.home() / "Library/Fonts"
    REG = ImageFont.truetype(str(FONTS / "JetBrainsMonoNerdFont-Regular.ttf"), 17 * S)
    BOLD = ImageFont.truetype(str(FONTS / "JetBrainsMonoNerdFont-Bold.ttf"), 17 * S)
    FALLBACK = ImageFont.truetype("/System/Library/Fonts/Supplemental/Arial Unicode.ttf", 16 * S)
    HAS = set(TTFont(str(FONTS / "JetBrainsMonoNerdFont-Regular.ttf")).getBestCmap())

def colour(n):
    if n < 16: return PALETTE[n]
    if n < 232:
        n -= 16; v = [0, 95, 135, 175, 215, 255]; return (v[n // 36], v[n // 6 % 6], v[n % 6])
    g = 8 + (n - 232) * 10; return (g, g, g)

MARKS = "\u0305\u030D\u030E\u0310\u0312\u033D\u033E\u033F"
PLACEHOLDER = "\U0010EEEE"

# The lines of the box characters from the cell's middle: up, down, left, right; 1 light, 2 heavy.
BOX = {"│": (1, 1, 0, 0), "─": (0, 0, 1, 1), "┌": (0, 1, 0, 1), "┐": (0, 1, 1, 0), "└": (1, 0, 0, 1), "┘": (1, 0, 1, 0),
       "├": (1, 1, 0, 1), "┤": (1, 1, 1, 0), "┬": (0, 1, 1, 1), "┴": (1, 0, 1, 1), "┼": (1, 1, 1, 1),
       "╭": (0, 1, 0, 1), "╮": (0, 1, 1, 0), "╰": (1, 0, 0, 1), "╯": (1, 0, 1, 0),
       "━": (0, 0, 2, 2), "┃": (2, 2, 0, 0), "╸": (0, 0, 2, 0), "╺": (0, 0, 0, 2)}
LEFT, LOWER = "▏▎▍▌▋▊▉", "▁▂▃▄▅▆▇"

def drawn(d, ch, X, Y, f):
    """Box and block characters as a terminal draws them: shapes that reach the cell's edges, not the font's."""
    if ch in LEFT: d.rectangle((X, Y, X + CW * (LEFT.index(ch) + 1) // 8 - 1, Y + CH - 1), fill=f); return True
    if ch in LOWER: d.rectangle((X, Y + CH - CH * (LOWER.index(ch) + 1) // 8, X + CW - 1, Y + CH - 1), fill=f); return True
    if ch == "▐": d.rectangle((X + CW // 2, Y, X + CW - 1, Y + CH - 1), fill=f); return True
    if ch not in BOX: return False
    up, down, left, right = BOX[ch]
    mx, my = X + CW // 2, Y + CH // 2
    for arm, box in ((up, lambda h: (mx - h, Y, mx + h - 1, my + h - 1)), (down, lambda h: (mx - h, my - h, mx + h - 1, Y + CH - 1)),
                     (left, lambda h: (X, my - h, mx + h - 1, my + h - 1)), (right, lambda h: (mx - h, my - h, X + CW - 1, my + h - 1))):
        if arm: d.rectangle(box(S * arm // 2), fill=f)
    return True

def draw(text, path, pics=None):
    pics = pics or {}
    lines = text.rstrip("\n").split("\n")[:ROWS]
    img = Image.new("RGB", (COLS * CW, ROWS * CH), BG); d = ImageDraw.Draw(img)
    fg, bg, bold, dim, rev, under = FG, None, False, False, False, False   # tmux carries these from line to line
    for y, line in enumerate(lines):
        x = 0
        for tok in re.split(r"(\x1b\[[0-9;:]*m)", line):
            m = re.fullmatch(r"\x1b\[([0-9;:]*)m", tok)
            if m:
                p = [int(v) if v else 0 for v in re.split("[;:]", m[1])] or [0]; i = 0
                while i < len(p):
                    c = p[i]
                    if c == 0: fg, bg, bold, dim, rev, under = FG, None, False, False, False, False
                    elif c == 1: bold = True
                    elif c == 2: dim = True
                    elif c == 4: under = True
                    elif c == 7: rev = True
                    elif c == 22: bold = dim = False
                    elif c == 24: under = False
                    elif c == 27: rev = False
                    elif 30 <= c <= 37: fg = PALETTE[c - 30]
                    elif 90 <= c <= 97: fg = PALETTE[c - 82]
                    elif 40 <= c <= 47: bg = PALETTE[c - 40]
                    elif 100 <= c <= 107: bg = PALETTE[c - 92]
                    elif c == 39: fg = FG
                    elif c == 49: bg = None
                    elif c in (38, 48) and i + 1 < len(p):
                        if p[i + 1] == 5: col = colour(p[i + 2]); i += 2
                        else: col = tuple(p[i + 2:i + 5]); i += 4
                        if c == 38: fg = col
                        else: bg = col
                    i += 1
                continue
            chars = list(tok); k = 0
            while k < len(chars):
                ch = chars[k]; k += 1
                if ch == PLACEHOLDER:
                    marks = []
                    while k < len(chars) and chars[k] in MARKS: marks.append(MARKS.index(chars[k])); k += 1
                    pid = fg[0] << 16 | fg[1] << 8 | fg[2] if isinstance(fg, tuple) else -1
                    col = marks[1] if len(marks) > 1 else 0
                    pic = pics.get(pid)
                    if bg: d.rectangle((x * CW, y * CH, x * CW + CW - 1, y * CH + CH - 1), fill=bg)
                    # ponytail: agent logos only (2x1 cells, the first 8 columns' marks); a picture of more
                    # rows or columns (a review's screenshot) is left blank, as is a placeholder past col 1
                    if pic and col < 2:
                        half = pic.resize((2 * CW, CH)).crop((col * CW, 0, (col + 1) * CW, CH))
                        img.paste(half, (x * CW, y * CH), half)
                    x += 1
                    continue
                if unicodedata.combining(ch): continue
                f, b = (bg or BG, fg) if rev else (fg, bg)
                if dim: f = tuple((a + c2) // 2 for a, c2 in zip(f, b or BG))
                X, Y = x * CW, y * CH
                if b: d.rectangle((X, Y, X + CW - 1, Y + CH - 1), fill=b)
                if ch == "▀": d.rectangle((X, Y, X + CW - 1, Y + CH // 2 - 1), fill=f)
                elif ch == "▄": d.rectangle((X, Y + CH // 2, X + CW - 1, Y + CH - 1), fill=f)
                elif ch == "█": d.rectangle((X, Y, X + CW - 1, Y + CH - 1), fill=f)
                elif drawn(d, ch, X, Y, f): pass
                elif ch != " ":
                    font = (BOLD if bold else REG) if ord(ch) in HAS else FALLBACK
                    d.text((X, Y), ch, font=font, fill=f)   # the font's own line is the cell: capitals stand in its middle
                if under: d.line((X, Y + CH - 3 * S, X + CW, Y + CH - 3 * S), fill=f, width=S)
                x += 1
    img.save(path, optimize=True)

# ---------------------------------------------------------------- the scenes

SCENES = {}
def scene(fn):
    SCENES[fn.__name__.replace("_", "-")] = fn
    return fn

@scene
def home():
    s = Screen(SHOP, start="koala"); s.wait("Resume thread")
    time.sleep(1)   # the koala, between two blinks
    s.shot("home"); return s

@scene
def new_conversation():
    s = Screen(SHOP); s.wait("work on"); s.shot("new-conversation"); return s

@scene
def shortcuts():
    s = Screen(SHOP); s.wait("work on"); s.keys("F1"); s.wait("Shortcuts"); s.shot("shortcuts"); return s

@scene
def find():
    s = Screen(SHOP); s.wait("work on"); s.keys("C-k"); s.keys("lit:work"); s.shot("find"); return s

@scene
def worktrees():
    s = Screen(SHOP); s.wait("work on"); s.keys("C-z", "w"); s.wait("sydney"); s.shot("worktrees"); return s

@scene
def new_worktree():
    s = Screen(SHOP); s.wait("work on"); s.keys("C-z", "n"); s.wait("Branch"); s.keys("lit:results-page"); s.shot("new-worktree"); return s

@scene
def stack():
    s = Screen(SHOP); s.wait("work on"); s.keys("C-z", "s"); s.wait("search-api"); s.shot("stack"); return s

@scene
def conversation():
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty"); s.wait("Both tests pass"); s.shot("conversation"); return s

@scene
def tabs():
    cwd = HOME / "code/sydney"
    (HOME / "tab-questions").touch()
    # a design, as mallee design keeps one: in the repository's git folder, shared by its worktrees
    (SHOP / ".git/mallee-designs").mkdir(exist_ok=True)
    (SHOP / ".git/mallee-designs/search-page.mled").write_text("<p>Search</p>\n")
    s = Screen(cwd, "claude", "--thread", "a1b2c3d4-fix-empty")
    s.wait("Both tests pass")
    def choose(words, shows):
        s.keys("C-q", ":", "lit:" + words); s.wait(shows); s.keys("Enter")
    s.keys("C-r"); s.wait("FILES"); s.keys("Tab", "j", "k", "Enter"); s.wait(" · diff")
    for path in ("src/search.js", "src/products.js", "src/cart.js", "README.md"):
        choose(path, path)
        s.wait("≡ " + path.rsplit("/", 1)[-1])
    choose("design search", "Design · search-page"); s.wait("⧉ search-page")
    s.keys("C-q", "p", "C-q", "p", "C-q", "p"); s.wait("≡ products.js ×"); s.shot("tabs")
    s.keys("C-q", "Enter"); s.wait("x close tab"); s.shot("tabs-list")
    s.keys("Up", "Up", "Enter"); s.wait(" · diff ×", gone="x close tab"); s.shot("tabs-diff")
    s.keys("q"); s.wait("Both tests pass")
    s.keys("lit:Which edge cases should I test?", "Enter")
    s.wait("Blank queries"); s.shot("tabs-waiting")
    (HOME / "tab-questions").unlink()
    return s

@scene
def terminals():
    cwd = HOME / "code/sydney"
    mallee("run", "save", "--", "sh", "-c", "echo '$ cargo test save'; echo 'running 421 tests'; exec sleep 300", cwd=cwd)
    mallee("run", "web", "--ready", "Local:", "--", "sh", "-c",
           "printf '\\n  VITE v7.1.3  ready in 612 ms\\n\\n  ->  Local:   http://localhost:5173/\\n  ->  Network: use --host to expose\\n'; exec sleep 300", cwd=cwd)
    mux = ["tmux", "-S", str(HOME / "private.sock")]
    for job in json.loads(mallee("jobs", "--json", cwd=cwd)):
        tag = json.loads(sh(*mux, "display-message", "-pt", job["pane"], "#{@mallee_job}"))
        tag["owner"] = f'codex {job["pane"]}' if job["name"] == "save" else "sam"
        sh(*mux, "set-option", "-pt", job["pane"], "@mallee_job", json.dumps(tag))
    s = Screen(cwd, "claude", "--thread", "a1b2c3d4-fix-empty")
    s.wait("Both tests pass"); time.sleep(2)
    s.keys("C-q", ":", "lit:job web", "Enter"); s.wait("web · job · ready"); s.shot("terminal-job")
    if COLS >= 96:
        s.keys("C-q", "T"); s.wait("Both tests pass"); time.sleep(1.5); s.shot("terminal-split")
        s.keys("C-q", "T")
    else:
        # the fallback: too narrow to have it beside the thread, the tab says so and stays a tab
        s.keys("C-q", "T"); s.wait("needs 96 columns"); s.shot("terminal-split-fallback"); s.keys("F12")
    s.keys("C-q", "C"); s.wait("‹ Back  F12" if COLS >= 96 else "Back to Mallee")
    if COLS < 96: s.keys("F12"); s.wait("shell · ")
    time.sleep(1); s.shot("terminal-tab")
    s.keys("F12" if COLS >= 96 else "Escape"); s.wait("Both tests pass")
    s.keys("C-z", "j"); s.wait("Forwarded ports"); s.shot("statusbar-jobs")
    return s

@scene
def agent_terminal():
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty"); s.wait("Both tests pass")
    s.keys("C-q", "v"); s.wait("Welcome to"); s.shot("agent-terminal"); return s

@scene
def review():
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty"); s.wait("Both tests pass")
    s.keys("C-r"); s.wait("FILES"); s.keys("l", "j", "l"); time.sleep(1); s.shot("review"); return s

@scene
def koala():
    s = Screen(HOME / "config/mallee/agent", "claude", "--thread", "k0a1a000-orchestrate"); s.wait("Both are done"); s.shot("koala"); return s

@scene
def chat():
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty"); s.wait("Both tests pass")
    s.keys("C-n"); time.sleep(1); s.shot("chat"); return s

@scene
def conversations():
    s = Screen(SHOP); s.wait("work on"); s.keys("C-z", "l"); s.wait("Empty search"); s.shot("conversations"); return s

@scene
def projects():
    s = Screen(SHOP); s.wait("work on"); s.keys("C-z", "p"); s.wait("shop"); time.sleep(1); s.shot("projects"); return s

@scene
def models():
    s = Screen(SHOP); s.wait("work on"); s.keys("Tab"); time.sleep(1.5); s.shot("models"); return s

@scene
def jobs():
    mallee("run", "web", "--ready", "listening", "--", "node", "src/server.js")
    mallee("run", "test", "--wait", "--", "node", "--test", check=False)
    s = Screen(SHOP); s.wait("work on"); s.keys("C-z", "j"); s.wait("web"); time.sleep(1); s.shot("jobs"); return s

@scene
def layout():
    s = Screen(SHOP); s.wait("work on"); s.keys("C-z", ","); s.wait("Window"); s.shot("layout"); return s

@scene
def machines():
    mallee("machine", "add", "lab", "sam@buildbox", check=False)
    s = Screen(SHOP); s.wait("work on"); s.keys("C-w"); time.sleep(2); s.shot("machines"); return s

@scene
def popups():
    s = Screen(SHOP); s.wait("work on"); s.keys("lit:/popup", "Space"); time.sleep(1); s.shot("popups"); return s

@scene
def finding():
    sydney = HOME / "code/sydney"
    mallee("review", "open", cwd=sydney)
    mallee("review", "add", "-f", "src/search.js", "-l", "5", "--type", "suggestion", "--severity", "minor",
           "A query of only spaces is trimmed to empty here too; worth a line in the README.", cwd=sydney, check=False)
    s = Screen(sydney, "claude", "--thread", "a1b2c3d4-fix-empty"); s.wait("Both tests pass")
    s.keys("C-r"); s.wait("FILES"); s.keys("l", "j", "l"); time.sleep(1); s.shot("finding"); return s


# Both the agents and their hosts live only on a scene's private server.
def private(*args):
    return sh("tmux", "-S", str(HOME / "private.sock"), *args, env=env()).strip()

def agent(host, parent, name, who, state, shows="", **tags):
    pane = private("new-window", "-dP", "-F", "#{pane_id}", "-t", host + ":", "-n", name, "sh", "-c", 'printf "%s" "$0"; exec sleep 3000', shows)
    for key, value in dict(started="1", parent=parent, name=name, agent=who, state=state, **tags).items():
        private("set-option", "-p", "-t", pane, "@mallee_" + key, value)
    return pane

def pane_of(sid):
    panes = private("list-panes", "-a", "-F", "#{session_name} #{pane_id} #{@mallee_session}").splitlines()
    return next(p.split()[:2] for p in panes if sid in p)

@scene
def sidebar():
    old = Thread(SHOP, "b1234567-old", "Rotate staging keys")
    old.t = int(time.time()) - 4 * 86400
    old.you("Rotate staging keys").says("The keys are updated.").write()
    path = HOME / ".claude/projects" / mangle(SHOP) / f"{old.sid}.jsonl"
    os.utime(path, (old.t, old.t))
    # an hour old, so that it always lists under the thread in hand
    cart = Thread(SHOP, "c2345678-cart", "Count items in a cart")
    cart.t = int(time.time()) - 3600
    cart.you("Count items in a cart").says("Done.").write()
    os.utime(HOME / ".claude/projects" / mangle(SHOP) / f"{cart.sid}.jsonl", (cart.t, cart.t))
    k = Screen(HOME / "config/mallee/agent", "claude", "--thread", "k0a1a000-orchestrate")
    k.wait("Both are done")
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty")
    s.wait("Both tests pass")
    panes = private("list-panes", "-a", "-F", "#{session_name} #{pane_id} #{@mallee_session}").splitlines()
    koala, parent, _ = next(p.split() for p in panes if "k0a1a000" in p)
    shop, main, _ = next(p.split() for p in panes if "a1b2c3d4" in p)
    agent(koala, parent, "relay-tests", "codex", "busy")
    agent(koala, parent, "relay-docs", "agy", "asks")
    agent(koala, parent, "threat-model", "claude", "done")
    agent(koala, parent, "audit-review", "codex", "failed")
    review = agent(shop, main, "review-50", "codex", "busy")
    agent(shop, review, "edge-cases", "agy", "done")
    if COLS < 100:
        s.keys("C-z", "e")
    # the agents' panel opens as the subs come, over the sidebar where both don't fit, and names them first
    for _ in range(60):
        lines = s.text().splitlines()
        if any("edge-cases" in line[:32] for line in lines) and any("relay-docs" in line[:32] for line in lines): break
        if COLS >= 100 and "agents  " in "\n".join(lines) and not any(line.startswith(" PROJECTS") for line in lines): s.keys("C-s")
        time.sleep(1)
    s.row("edge-cases")
    s.row("relay-docs")
    if COLS >= 140: s.wait("hides this")    # both fit: the agents' panel is beside the thread, read apart from the sidebar
    s.shot("sidebar")
    if COLS >= 100:
        s.keys("C-z", "e")
    s.to("Empty search")
    s.keys("h")
    s.row("Empty search", cursor=True, gone="review-50")
    s.shot("sidebar-folded")
    s.keys("l")
    s.row("review-50")
    # the old thread is under Earlier in its own worktree, which stands folded while nothing in it works
    s.to("main checkout")
    s.keys("l")
    s.row("main checkout", "▾", cursor=True)
    s.to("Earlier")
    s.keys("Enter")
    s.row("Earlier", "▾", cursor=True)
    if ROWS < 30: s.to("Rotate staging keys")    # it opened on the window's last row: what is in it comes with the cursor
    s.row("Rotate staging keys")
    s.shot("sidebar-revealed")
    s.keys("Escape", "C-l")
    # the Inbox is a page: koala's sub that asks is what waits
    s.wait("relay-docs", gone="Reading the question"); s.wait("Waiting on you")
    s.shot("page-inbox-sub")
    # v4, set as the thread menu sets it: the selected thread pinned, the cart in a section, the old one
    # hidden until it replies. Then the thread menu with Add to section › open, and the list options.
    kept = HOME / "config/mallee"
    (kept / "pinned").write_text("a1b2c3d4-fix-empty\n")
    (kept / "sections").write_text("c2345678-cart\tRelease 0.3\n")
    (kept / "hidden").write_text("b1234567-old\t9999999999\n")
    s.keys("Escape")
    s.wait("Enter Send", gone="Esc back")
    if COLS < 100:
        s.keys("C-z", "e")
    s.row("Pinned")
    s.row("Release 0.3", gone="Rotate staging keys")
    s.shot("sidebar-v4")
    if COLS >= 100:
        s.keys("C-z", "e")
    s.to("Count items in a cart")
    s.keys(".")
    s.wait("Add to section")
    s.keys("s")
    s.wait("New section")
    s.shot("sidebar-menu")
    s.keys("Escape")
    s.wait("Add to section", gone="New section")
    s.keys("Escape")
    s.wait("PROJECTS", gone="Add to section")
    s.keys("o")
    s.wait("Mark all read")
    s.shot("sidebar-options")
    s.keys("o")
    s.wait("PROJECTS", gone="Mark all read")
    s.keys("w")
    s.wait("New worktree…")
    s.wait("No agents")
    s.shot("sidebar-worktree-pick")
    s.keys("lit:sydney")
    s.wait("⌕ sydney", gone="All worktrees")
    s.keys("Enter")
    s.row("⑂ sydney", "×", cursor=True)
    s.shot("sidebar-worktree")
    k.close()
    return s


@scene
def thread_ask():
    (HOME / "tab-questions").write_text("""Which platform should the phone app target first?

❯ 1. iOS (Recommended)
     SwiftUI · simulator proof runs on this Mac
  2. Android
     Jetpack Compose · needs the emulator on box
  3. Both
     Shared Rust core, two thin shells · about twice the work
  4. Type something.

Enter to select · ↑/↓ to navigate · Esc to cancel
""")
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty"); s.wait("Both tests pass")
    s.keys("lit:Build the phone app shell", "Enter")
    s.wait("asks you"); time.sleep(2); s.shot("thread-ask")
    (HOME / "tab-questions").unlink()
    return s

@scene
def thread_command():
    """A command of 40 lines to approve: cut over its choices, all of it shown by PageDown."""
    (HOME / "tab-questions").write_text("─" * 60 + "\n Bash command\n" + "".join(f"   rm -rf build/part-{n:02}\n" for n in range(1, 41))
        + " Do you want to proceed?\n ❯ 1. Yes\n   2. Yes, and don't ask again\n   3. No\n Esc to cancel\n")
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty"); s.wait("Both tests pass")
    s.keys("lit:Clear the old builds", "Enter")
    s.wait("shows all"); s.shot("thread-command")
    for _ in range(12):
        if "lines shown" in s.text(): break
        was = s.text(); s.keys("PageDown")
        end = time.monotonic() + 10
        while s.text() == was and time.monotonic() < end: time.sleep(.1)
    s.wait("lines shown"); s.shot("thread-command-end")
    (HOME / "tab-questions").unlink()
    return s

@scene
def thread_subs():
    folder = HOME / "config/mallee/agent"
    started = lambda name, who: f"{name} {who} started on its task; mallee sub wait {name} for its reply"
    threats = "1. Replay of signed post frames across org groups without audience re-binding.\n2. Malformed sequence gaps stalling the per-thread cursor on reconnect.\n3. Unauthenticated audit log truncation if the append-only flag is left out.\n" + "\n".join(f"{n}. A lower risk, with its test beside it." for n in range(4, 20))
    t = Thread(folder, "d3456789-relay", "Relay security pass"); t.t = int(time.time()) - 160
    t.you("Run a relay security pass across box and this machine: threat model first, pass threats into tests, update docs, check the log.")
    for name, who in (("threat-model", "claude"), ("relay-tests", "codex"), ("relay-docs", "agy"), ("audit-review", "claude")):
        t.tool("Bash", {"command": f"mallee sub start {who} --name {name} 'its part of the pass'", "description": name}, started(name, who))
    t.says("I split the pass four ways. I'll write it up once relay-tests is done and relay-docs has your answer.").write()
    Thread(folder, "f5678901-threats", "Threat model").you("Model the threats").says(threats).write()
    s = Screen(folder, "claude", "--thread", "d3456789-relay"); s.wait("four ways")
    host, main = pane_of("d3456789")
    since = str(t.t)
    threat = agent(host, main, "threat-model", "claude", "done", since=since, conv="f5678901-threats", session="f5678901-threats", reported=":replied:f5678901-threats@1", branch="relay-threats", worktree=str(HOME / "code/sydney"))
    tests = agent(host, main, "relay-tests", "codex", "busy", since=since, machine="box", branch="relay-tests", worktree="/w/relay-tests", **{"from": "s0", "from_name": "threat-model"})
    agent(host, tests, "fuzz-parser", "codex", "busy", since=since, machine="box")
    agent(host, main, "relay-docs", "agy", "asks", since=since, reported=":asks:Document the audit log as strictly append-only?", shows="Document the audit log as strictly append-only?\n> Yes, strictly append-only\n  Allow signed retention checkpoints\n  ↑/↓ Navigate · enter Confirm\n")
    # the news of them, under the ids they run by
    t.you(f"[mallee] what your subs came to, while you were at rest:\n\n[s{threat[1:]}] threat-model claude replied:\n{threats}\n\n[s99] audit-review claude ended: lost connection to mini").says("The threats are in and relay-tests is turning them into tests.").took(41000).write()
    s.wait("turning them", secs=30); time.sleep(5)
    if COLS > 100: s.keys("C-s")
    s.shot("thread-subs")
    s.keys("PageUp"); s.shot("thread-subs-up"); s.keys("PageDown", "PageDown", "PageDown", "PageDown")
    # folded to one line, in reading mode
    s.keys("C-g", "lit:/3 subs", "Enter", "Enter"); s.wait("▸ 3 subs"); s.keys("Escape"); s.shot("thread-subs-folded")
    return s

@scene
def thread_compare():
    folder = HOME / "code/sydney"
    t = Thread(folder, "e4567890-flaky", "Fix the flaky save test"); t.t = int(time.time()) - 90
    t.you("Compare claude and codex on fixing the flaky concurrent save test.")
    t.tool("Bash", {"command": "mallee sub start claude,codex --name save 'Fix the flaky save test'", "description": "Compare two fixes"},
           "save-claude claude started on its task; mallee sub wait save-claude for its reply\nsave-codex codex started on its task; mallee sub wait save-codex for its reply")
    t.write()
    s = Screen(folder, "claude", "--thread", "e4567890-flaky"); s.wait("concurrent save")
    host, main = pane_of("e4567890")
    replies = {"claude": "Replaced the sleep with a barrier inside `TestClock`, so writer A pauses after creating the temporary file and before the rename.\n\n- tests/store_atomic.rs\n- src/store.rs\n\nTrade-off: it adds a test-only hook inside `save_note()`.",
               "codex": "Kept src/store.rs as it was. The test now races readers across 50 parallel atomic writes.\n\n- tests/store_atomic.rs"}
    news = "[mallee] what your subs came to, while you were at rest:"
    for who, words in replies.items():
        name = f"save-{who}"
        Thread(HOME / "code" / name, f"{name}-thread", name).you("Fix the flaky save test").says(words).write()
        tags = dict(conv=f"{name}-thread", session=f"{name}-thread", reported=f":replied:{name}-thread@1") if who == "claude" else dict(reported=":replied:")
        pane = agent(host, main, name, who, "done", since=str(t.t), task="Fix the flaky save test", branch=name, worktree=str(HOME / "code" / name), **tags)
        news += f"\n\n[s{pane[1:]}] {name} {who} replied:\n{words}"
    t.you(news).says("Both are in: codex's leaves the code alone.").took(9000).write()
    s.wait("Both are in", secs=30); time.sleep(5)
    if COLS > 100: s.keys("C-s")
    s.shot("thread-compare")
    return s

@scene
def thread_stop():
    k = Screen(HOME / "config/mallee/agent", "claude", "--thread", "k0a1a000-orchestrate"); k.wait("Both are done")
    Thread(HOME / "code/sydney", "a7890123-save", "Make saving atomic").you("Make saving atomic").says("I'll write to a temporary file and rename it.").write()
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a7890123-save"); s.wait("rename it")
    (shop, main), (other, koala) = pane_of("a7890123"), pane_of("k0a1a000")
    mine = agent(shop, main, "review-50", "codex", "busy")
    deeper = agent(shop, mine, "edge-cases", "agy", "busy")
    theirs = agent(other, koala, "relay-tests", "codex", "busy")
    private("set-option", "-p", "-t", main, "@mallee_state", "busy")
    s.wait("Esc stop"); s.keys("C-x"); s.wait("Stop this turn"); s.shot("thread-stop")
    # over a tall draft it keeps off the message box, and shows its last line
    s.keys("lit:n", "lit:First keep the old file", "C-j", "lit:then rename the new one", "C-j", "lit:and sync the folder", "C-j", "lit:before saying it is saved")
    s.wait("before saying"); s.keys("C-x"); s.wait("End the thread"); s.wait("First keep"); s.shot("thread-stop-draft")
    s.keys("C-x"); s.wait("claude ended")
    left = private("list-panes", "-a", "-F", "#{pane_id}").split()
    assert koala in left and theirs in left and not {main, mine, deeper} & set(left), left
    s.shot("thread-stopped")
    k.close()
    return s

@scene
def right_sidebar():
    repo = HOME / "code/sydney"
    (repo / "src/cart.js").rename(repo / "src/checkout.js")
    git("config", "user.name", "Sam", cwd=repo)
    mallee("review", "open", cwd=repo)
    mallee("review", "add", "-f", "src/search.js", "-l", "5", "--type", "suggestion",
           "--severity", "minor", "Test a query containing only spaces", cwd=repo)
    for slug, title, body in [
        ("plan/search", "Empty searches", "Trim the query before matching. A blank search should show no products."),
        ("plan/results", "Product results", "Show the name and price of each matching product."),
    ]:
        note = HOME / "note.md"
        note.write_text(body)
        mallee("notes", "write", slug, "--title", title, "--file", str(note), cwd=repo)
    s = Screen(repo, "claude", "--thread", "a1b2c3d4-fix-empty")
    s.wait("Both tests pass")
    s.keys("C-z", "i"); s.wait("4 files · +"); s.shot("right-changes")
    s.keys("1"); s.wait("▾ src"); s.shot("right-files")
    s.keys("3"); s.wait("READ NEXT"); s.wait("NEEDS YOU"); s.shot("right-review")
    s.keys("j", "j", "j", "Enter"); s.wait("reply", gone="READ NEXT"); s.shot("right-finding")
    s.keys("4"); s.wait("plan/search"); s.shot("right-notes")
    s.keys("/", "search", "Enter", "Enter"); s.wait("Trim the query"); s.shot("right-note")
    return s


# each page's scenes are in a file of their own beside this one, written as if they stood here
for more in sorted(Path(__file__).resolve().parent.glob("scenes_*.py")):
    exec(compile(more.read_text(), more, "exec"))


def frame_settings_file():
    settings = HOME / "config/mallee/tui.toml"
    settings.write_text("new-layout = true\n" + ('theme = "light"\n' if os.getenv("MALLEE_SCREENS_THEME")=="light" else ""))


def new_frame(*, outside=False):
    frame_settings_file()
    projects = HOME / "config/mallee/projects"
    projects.write_text(f"{SHOP}\n")
    for name in ("codex", "pi", "opencode", "agy", "grok"):
        agent = HOME / "bin" / name
        if not agent.exists():
            agent.write_text("#!/bin/sh\nexit 1\n")
            agent.chmod(0o755)
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty", outside=outside)
    s.wait("Both tests pass", secs=15)
    s.wait("Empty search", secs=10)
    return s

@scene
def frame_agent():
    s = new_frame()
    s.shot("frame-agent")
    return s


REPAIR_APP = """version=2
id="repair"
name="Repair"
entry="tasks"
permissions=["records","factories"]
pages=[{id="tasks",title="Tasks",fields=["goal"],actions=["work"]}]
[[factories]]
id="work"
title="Repair"
retries=2
steps=[
{id="plan",title="Plan",owner="claude",action="compose",text="Trim the query and return nothing when it is empty.",route={after=[]}},
{id="accept",title="Approve the plan",owner="You",action="review",text="Follow this plan?",back="plan",route={after=["plan"],input="plan"}},
{id="fix",title="Fix",owner="claude",action="worker",text="Fix the empty query",route={after=["accept"],input="plan"}},
{id="tests",title="Run the tests",owner="Tests",action="require",text="Trimmed",back="fix",route={after=["fix"],input="fix"}},
{id="review",title="Review the change",owner="codex",action="worker",text="Read the change",route={after=["fix"],input="fix"}},
{id="approve",title="Approve the change",owner="You",action="review",text="Keep this change?",back="fix",route={after=["tests","review"],input="fix"}}
]"""


def run_api(**command):
    raw = json.dumps(dict(version=1,id=1,command=command))+"\n"
    answer = subprocess.run([BIN,"api"],env=env(),cwd=HOME/"code/sydney",input=raw,
                            text=True,capture_output=True,check=True)
    reply = json.loads(answer.stdout)
    assert "result" in reply, reply
    return reply["result"].get("data")


def install_repair():
    run_api(op="edit",revision=0,edit=dict(op="save",source=REPAIR_APP))
    run_api(op="edit",revision=1,edit=dict(op="install"))


def interrupt_repair():
    def act(**action):
        return run_api(op="act",app="repair",action=action)
    act(op="create",id="sample",title="Empty search returns every product",fields={"goal":"Fix search"})
    stamp=run_api(op="preview",app="repair",record="sample",factory="work")["stamp"]
    act(op="start",id="sample",factory="work",request="start-sample",stamp=stamp)


@scene
def frame_settings():
    s=new_frame()
    s.keys("C-z",",")
    s.wait("Sidebar side",secs=10)
    s.shot("frame-settings")
    s.keys("Escape","C-k","lit:Tasks")
    s.wait("Tasks",secs=8)
    s.wait("Enter open",secs=8)
    s.shot("frame-find")
    s.keys("C-u","lit:Machines")
    s.wait("Page",secs=8)
    s.keys("Enter")
    s.wait("This Mac",secs=8)
    s.keys("Enter")
    s.wait("Add a project",secs=8)
    s.shot("frame-machines")
    return s


@scene
def frame_inbox():
    install_repair()
    s=new_frame()
    interrupt_repair()
    s.wait("Repair asks you something",secs=12)
    s.shot("frame-notice")
    s.keys("C-z","x")
    s.wait("Waiting on you  1",secs=10)
    s.shot("frame-inbox")
    return s


def try_repair(s,mouse=False):
    def click(label):
        row, text = next((i,t) for i,t in enumerate(s.wait(label,secs=10).splitlines()) if label in t)
        col = text.rindex(label)+1
        s.keys(f"lit:\x1b[<0;{col};{row+1}M\x1b[<0;{col};{row+1}m")
    s.keys("lit:/repair Empty search returns every product","Enter")
    s.wait("nothing runs until",secs=10)
    assert not run_api(op="sync")["apps"][0]["state"]["records"]
    click("Enter Start") if mouse else s.keys("Enter")
    s.wait("Follow this plan?",secs=10)
    click("1 Approve") if mouse else s.keys("1")
    s.wait("Send answer",secs=10)
    record = run_api(op="sync")["apps"][0]["state"]["records"][0]
    job = record["runs"][0]["run"]
    assert job["ask"]["key"]["step"]=="accept"
    click("Send answer") if mouse else s.keys("Enter")
    s.wait("2 of 6 steps done",secs=10)
    def finish(step,attempt,output):
        run_api(op="act",app="repair",action=dict(op="worker",id=record["id"],run=job["id"],
                                                 step=step,attempt=attempt,command=dict(complete=dict(output=output))))
    finish("fix",1,"Return nothing for the empty string.")
    finish("review",1,"A query of spaces still matches.")
    s.wait("2nd try",secs=10)
    finish("fix",2,"Trimmed the query before checking for an empty string.")
    finish("review",2,"Spaces and empty queries both work.")
    graph = run_api(op="graph",of=dict(run=job["id"]))
    check = next(step for row in graph["rows"] for step in row if step["id"]=="tests")
    assert [a["state"] for a in check["attempts"]]==["failed","done"], check
    s.wait("◆ Keep this change?",secs=10)
    return job["id"]


@scene
def frame_builder():
    (HOME/"config/mallee/tui.toml").write_text("new-layout = true\n")
    install_repair()
    s = new_frame()
    try:
        s.keys("C-z","e","G","Up","Up","Up","Enter")
        s.wait("6 steps",secs=12)
        s.keys("Enter")
        s.wait("Same as installed",secs=12)
        s.keys("Down","Down","Down")
        s.wait("Run the tests")
        s.shot("frame-builder")
        s.keys("a","3")
        s.wait("1 change, not installed",secs=12)
        s.keys("I")
        s.wait("Install these changes?",secs=12)
        s.shot("frame-builder-install")
    finally:
        s.close()


@scene
def frame_runs():
    install_repair()
    s = new_frame()
    try:
        try_repair(s)
        s.shot("frame-runs")
        return s
    except BaseException:
        s.close()
        raise


@scene
def frame_documents():
    cwd = HOME / "code/sydney"
    path = Path(mallee("design", "path", "empty-results", cwd=cwd).strip())
    path.write_text("""<!--
Wide 960x600 at 0,0
Phone 390x600 at 1000,0
-->
<style>main {text-align:center}</style>""" + "".join(
        f'<section data-frame="{name}"><header>shop　　[ zzz ]</header><main><h1>No matches</h1>'
        '<p>Check the spelling or try a shorter word.</p><a>See all products</a></main></section>'
        for name in ["Wide","Phone"]))
    s = new_frame()
    s.keys("C-z", "i")
    s.wait("A shell in", secs=10)
    s.keys("lit:docs", "Enter")
    s.wait("Elsewhere in", secs=10)
    s.keys("Enter")
    s.wait("A sketch in text", secs=10)
    s.keys("Right", "Down")
    s.wait("▌No matches", secs=10)
    s.shot("frame-documents")
    return s

@scene
def frame_changes():
    s = new_frame()
    s.keys("C-r")
    s.wait("± Changes · 2 files", secs=12)
    s.shot("frame-changes")
    s.keys(*(["j"] * 5), "c")
    s.wait("On search.js, line 4", secs=8)
    s.keys("lit:Can we keep the capital letters in the result?")
    s.wait("Can we keep", secs=8)
    s.shot("frame-comment")
    return s

@scene
def frame_conversation():
    s = new_frame()
    s.keys("lit:Check Unicode 漢字 مرحبا 🌱")
    s.wait("Check Unicode", secs=6)
    s.shot("frame-canvas")
    s.keys("C-n")
    s.wait("Check Unicode", secs=6)
    s.shot("frame-chat")
    s.keys("C-n", "C-q", "c")
    s.wait("Another agent", secs=8)
    s.shot("frame-agents")
    s.keys("lit:claude", "Enter")
    s.wait("In the folder itself", secs=8)
    s.shot("frame-new")
    return s


@scene
def frame_terminal():
    s = new_frame()
    s.keys("C-q", "T")
    s.wait("‹ Back", secs=8)
    s.keys("lit:nvim -u NONE -i NONE src/search.js", "Enter")
    s.wait("return products", secs=8)
    s.keys("lit:4G0")
    s.shot("frame-terminal")
    s.keys("C-q", "X")
    s.wait("Close again to stop it.", secs=8)
    s.shot("frame-end")
    s.keys("C-q", "X")
    s.wait("Both tests pass", "‹ Back", secs=8)
    return s


@scene
def frame_jobs():
    mallee("run", "server", "--", "sh", "-c", "echo ready http://localhost:45678; exec sleep 90", cwd=HOME / "code/sydney")
    s = new_frame()
    s.keys("C-z", "j")
    s.wait("Preview :45678", secs=10)
    s.shot("frame-jobs")
    s.keys("Right")
    s.wait("Enter open in browser", secs=8)
    s.shot("frame-preview")
    return s


@scene
def frame_focus():
    s = new_frame()
    s.keys("C-q", "F")
    s.wait("Only the conversation", secs=8)
    s.shot("frame-focus")
    s.keys("Down", "Enter")
    s.wait("Everything", secs=8)
    s.shot("frame-prompt")
    s.keys("C-q", "F", "C-q", "F", "Up", "Enter")
    s.wait("About src/search.js", secs=15)
    s.shot("frame-review")
    s.keys("C-q", "F", "C-q", "F", "Down", "Down", "Enter")
    s.wait("Write to the agent", secs=8)
    s.shot("frame-code")
    return s


@scene
def frame_tools():
    s = new_frame()
    s.keys("C-z", "i")
    s.wait("Esc back to the agent", secs=6)
    s.shot("frame-tools")
    return s


@scene
def frame_split():
    Thread(HOME / "code/sydney", "b2345678-other", "Check inventory").you("Count products").says("Twelve products").write()
    s = new_frame()
    tmux("resize-window", "-t", s.name, "-x", "200", "-y", "50")
    s.keys("C-q", "|")
    s.wait("New tab", secs=8)
    s.keys("Down", "Enter")
    s.wait("Twelve products", "New tab", secs=12)
    tmux("resize-window", "-t", s.name, "-x", str(COLS), "-y", str(ROWS))
    s.wait("Twelve products", secs=8)
    s.shot("frame-split")
    return s


@scene
def frame_keys():
    s = new_frame()
    s.keys("C-z")
    s.wait("Esc close", secs=6)
    s.shot("frame-keys")
    s.keys("Escape", "C-q")
    s.wait("Split beside", secs=6)
    s.shot("frame-panes")
    return s


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    make_home()
    if LOGOS: make_kitty()
    for name, fn in SCENES.items():
        if ONLY and name not in ONLY:
            continue
        s = None
        try:
            s = fn()
        except AssertionError as e:
            print(f"!! {name}: {e}")
            if TEXT: sys.exit(1)
        finally:
            if s: s.close()


if __name__ == "__main__":
    import signal
    for stop in (signal.SIGTERM, signal.SIGHUP):    # a stopped run still ends its servers below
        signal.signal(stop, lambda signum, _: sys.exit(128 + signum))
    with TEMP:
        try:
            main()
        finally:
            for sock in [*ROOT.glob("tmux-*/mallee-ui-*"), *ROOT.rglob("pty-*"), SOCK, HOME / "private.sock"]:
                if sock.is_socket():
                    subprocess.run(["tmux", "-S", str(sock), "kill-server"], capture_output=True)
