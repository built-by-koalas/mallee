"""Every view's drawn cells against the one grid (src/grid.rs), in each scene of design/screens.py at four sizes.

  python3 tests/grid.py target/debug/mallee [scene …]

The numbers are written out here, not read from the code: moving a column in src/grid.rs must fail this.
"""
from __future__ import annotations

import os, re, subprocess, sys, tempfile, unicodedata
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = str(Path(sys.argv[1]).resolve())
SIZES = [(160, 48), (100, 30), (96, 30), (80, 24)]
SCENES = sys.argv[2:] or ["home", "koala", "conversation", "sidebar", "tabs", "terminals", "right-sidebar", "review", "thread-ask", "thread-command", "thread-subs", "thread-compare", "thread-stop",
    # and every scene of design/scenes_*.py, a page's each
    *(name.replace("_", "-") for file in sorted((ROOT / "design").glob("scenes_*.py")) for name in re.findall(r"^@scene\ndef (\w+)", file.read_text(), re.M))]
SIDEBAR = 32            # its columns are 0 to 31, the rule after it at 32
MARGIN = 2              # clear columns at each side of the main area
RULE = 1                # the row of the rule under the tabs
LOGO = "\U0010EEEE"     # a cell of a drawn logo (kitty's placeholder)
STATES = "●◆✓✕○◇ "


def cells(line: str, cols: int) -> list[str]:
    """One string a column: a wide character's second column is empty, a combining mark belongs to its cell."""
    out: list[str] = []
    for ch in line.replace("\u00a0", " "):
        if out and (unicodedata.combining(ch) or ch == "\ufe0f"): out[-1] += ch
        else: out += [ch, ""] if unicodedata.east_asian_width(ch) in "WF" else [ch]
    return out + [" "] * (cols - len(out))


class Shot:
    def __init__(self, scene: str, text: str, cols: int, rows: int):
        self.scene, self.cols, self.rows, self.wrong = scene, cols, rows, []
        lines = text.split("\n")[:rows]
        self.grid = [cells(l, cols) for l in lines + [""] * (rows - len(lines))]
        # standalone, mallee's own window bar is the first row, a clear one under it, and all else stands two lower
        self.bar = ""
        if re.search(r"\+ (New tab )?▾", self.words(0)):
            self.bar = self.words(0)
            self.want(self.first(0) in (2, 4), "the first window's sign not at 2, or its name not at 4", 0)
            self.want("× " in self.bar and len(self.bar.rstrip()) == cols - MARGIN, "no × on the window in front, or + ▾ not at the right end", 0)
            self.want(not self.words(1).strip(), "no blank row under the window bar", 1)
            self.grid = self.grid[2:]; self.rows -= 2

    def words(self, y: int, a: int = 0, b: int | None = None) -> str:
        return "".join((c or " ")[:1] for c in self.grid[y][a:b])

    def first(self, y: int, a: int = 0, b: int | None = None) -> int | None:
        return next((x for x, c in enumerate(self.grid[y][a:b], a) if c.strip()), None)

    def want(self, ok: bool, why: str, y: int) -> None:
        if not ok: self.wrong.append(f"{self.scene} {self.cols}x{self.rows} row {y}: {why}\n      {self.words(y).rstrip()}")

    # ---- the left sidebar, `w` columns of it
    def sidebar(self, w: int) -> None:
        self.want(set(self.words(RULE, 0, w)) <= {"─"}, "the sidebar's rule is broken", RULE)
        seen, koala, levels, only = set(), True, set(), None
        folded = self.scene in ("sidebar-worktrees-folded", "sidebar-worktrees-options")    # every worktree in it
        foot = next(y for y in range(self.rows - 1, RULE, -1) if set(self.words(y, 0, w)) == {"─"})
        end = max(y for y in range(foot) if self.words(y, 0, w).strip())    # under the list all is empty
        for y in [*range(RULE + 1, end + 1), *range(foot + 1, self.rows - 1)]:
            row = self.words(y, 0, w)
            self.want(row[w - 1] == " ", "a right-hand mark past the last but one column", y)
            words = row.strip()
            if not words: self.want(self.words(y - 1, 0, w).strip() != "", "two blank rows", y); continue
            # drawn, or with no kitty in front its sign and a blank
            logo = [x for x in range(w) if self.grid[y][x].startswith(LOGO)] or [at for x in range(3, 11) if row[x] in "✳◎▲π" and row[x + 2] in STATES for at in (x, x + 1)]
            if words.startswith(("PROJECTS", "ONE WORKTREE")):
                koala = False; seen.add("projects")
                self.want(self.first(y, 0, w) == 1 and row[w - 2] == "≡", "PROJECTS not at column 1, or no ≡ at the right", y)
                self.want(not self.words(y - 1, 0, w).strip(), "no blank row over PROJECTS", y)
            elif re.match(r"(● \d+ at work|■ .+ is stopped|■ All stopped) ", words):    # over the projects
                self.want((row[2], row[3] != " ") == (" ", True) and row[1] in "●■", "the stop's mark not at 1 and its words at 3", y)
                self.want(words.endswith(("stop all", "lift")), "no stop all or lift at the right", y)
                self.want("projects" not in seen, "the stop's row under the projects", y)
            elif logo:
                at = logo[0]; seen.add("logo")
                self.want(at in ((4, 7) if koala else (4, 7, 10)) and logo == [at, at + 1], f"a logo at {logo}", y)
                levels.add(at)
                self.want(row[at + 2] in STATES, "no state right beside the logo", y)
                self.want(row[at + 3] == " " and row[at + 4] != " ", "the title not two columns after the state", y)
                if koala or at > 4: self.want(row[at - 2] in "│▾▸", "a sub hangs from no rail two columns before its logo", y)
                else: self.want(row[2] in " ▾▸", "a sub level with the thread it hangs from", y)
            elif re.search(r"\b(Search|Inbox|koala|Notes|Designs|Machines)\b", words) and row[1] != " " and y != 0:
                seen.add("name"); self.want(row[2] == " " and row[3].isalpha(), "an icon at 1 and its name at 3 wanted", y)
            elif row[1] in "▾▸":
                seen.add("project"); self.want(row[2] == " " and row[3] != " ", "a project's name not at 3", y)
            elif row[2] in "▾▸":    # a worktree's heading, its threads under it
                seen.add("worktree"); self.want(row[1] == " " and row[3] == " " and row[4] != " ", "a worktree's name not at 4", y)
            elif re.match(r"(Pinned|Today|Yesterday|Release 0\.3|Earlier|Hidden|New thread|No threads|\d+ in other|\d+ more worktree|Open from|\d+ waiting)", words.lstrip("›▌ ")):
                seen.add("quiet"); self.want(self.first(y, 1, w) == 4, "a quiet row not at column 4", y)
                self.want("+" not in row, "a quiet row with a plus", y)
            elif "⑂" in row:    # the worktree in focus, its branch under its name
                self.want((row[1], row[2]) == ("⑂", " ") and row[3] != " " and row[w - 2] == "×", "the worktree not at 1 and 3, or its × not at the right", y)
                only = y
            elif only == y - 1: self.want(self.first(y, 1, w) == 3, "a worktree's branch not under its name", y)
            else:   # a selected thread's second row
                self.want(self.first(y, 1, w) == 8, "a second row not under its title", y)
            if folded and row[2] == "▸":    # what is in it is counted at the right instead
                self.want(bool(re.search(r"[●◆✓✕○]\d+ $", row)), "a folded worktree without its counts at the right", y)
        agents = set() if folded or self.scene in ("home", "koala", "jobs") else {"logo"}
        if folded: self.want("logo" not in seen, "a thread under a folded worktree", 2)
        # a list longer than the window goes on under its foot, and its quiet rows with it
        quiet = set() if end >= foot - 2 else {"quiet"}
        self.want({"name", "projects"} | quiet | ({"project"} if only is None else set()) | agents <= seen, f"only saw {seen}", 2)
        if self.scene == "sidebar":
            self.want(levels == {4, 7, 10}, f"threads and subs of subs at {levels}", 2)
            self.want("worktree" in seen, "no worktree's heading over the threads", 2)

    # ---- the main area: its columns are x to w
    def main(self, x: int, w: int, marks: bool = False) -> None:
        self.want(set(self.words(RULE, x, w)) <= {"─", "━"}, "the tab rule is broken", RULE)
        self.want(self.first(0, x, w) == x + MARGIN, "the first tab not at the margin", 0)
        self.want(self.grid[0][w - MARGIN - 1] == "◨", "no ◨ at the right end", 0)
        plus = self.words(0, x, w).find(" + ")
        self.want(plus > 0 and self.words(0, x + plus - 2, x + plus + 1) == "   " and self.words(0)[x + plus - 3] != " ", "+ not three columns after the last tab", 0)
        for y in range(RULE + 1, self.rows):
            lead, tail = self.words(y, x, x + MARGIN), self.words(y, w - MARGIN, w)
            self.want(not lead.strip() or marks and set(lead) <= set("▌▎ "), "something in the left margin", y)
            self.want(not tail.strip(), "something in the right margin", y)
        self.want(not self.words(RULE + 1, x, w).replace("│", " ").strip(), "no blank row under the tab rule", RULE + 1)
        self.want(bool(self.words(RULE + 2, x, w).strip()) or not marks, "two blank rows under the tab rule", RULE + 2)

    def foot(self, x: int, w: int) -> None:
        """The message box, one blank row, the status line on the last row."""
        last = self.rows - 1
        self.want(self.first(last, x, w) == x + MARGIN, "the status line not at the margin", last)
        self.want(not self.words(last - 1, x, w).strip(), "no blank row over the status line", last - 1)
        box = [y for y in range(self.rows) if "Enter Send" in self.words(y, x, w)]
        self.want(box == [last - 3], f"the message box is on rows {box}", last)

    def box(self, l: int, top: int) -> tuple[int, int]:
        """A box from its upper left corner: closed all round, a clear column inside each edge. Its right column and last row."""
        r = self.words(top).index("╮", l)
        end = next((y for y in range(top + 1, self.rows) if self.grid[y][l] == "╰"), self.rows - 1)
        self.want(self.grid[end][l] == "╰" and self.grid[end][r] == "╯" and set(self.words(end, l + 1, r)) == {"─"}, "the box is not closed at the bottom", end)
        for y in range(top + 1, end):
            self.want(self.grid[y][l] == self.grid[y][r] == "│", "an edge of the box is broken", y)
            inside = self.words(y, l + 1, r)
            self.want(set(inside) == {"─"} or inside[0] == inside[-1] == " ", "something on the box's edge", y)
        return r, end

    def menu(self, l: int, top: int) -> None:
        """A menu of the sidebar's: its headings and marks at one column, its keys at the other end."""
        r, end = self.box(l, top)
        rows = [y for y in range(top + 1, end) if set(self.words(y, l + 1, r)) != {"─"}]
        for y in rows: self.want(self.first(y, l + 1, r) in (l + 2, l + 4), "a menu's row neither at its headings' column nor at its marked rows'", y)
        self.want(any(self.first(y, l + 1, r) == l + 2 for y in rows), "nothing at the menu's first column", top)

    def settings(self) -> None:
        """The settings' box, in the middle of the window over whatever is there."""
        top = next(y for y in range(self.rows) if "╭ Layout ─" in self.words(y))
        l = self.words(top).index("╭ Layout ─")
        r, end = self.box(l, top)
        self.want(abs(l - (self.cols - 1 - r)) <= 1 and abs(top - (self.rows - 1 - end)) <= 1, "the box not in the middle", top)
        self.want(self.words(top, l, r + 1).endswith(" × ─╮"), "no × in the box's upper right corner", top)
        self.want(all(word in self.words(top + 1, l, r) for word in ("Window", "Canvas", "Chat", "Questions")), "not all its pages on its first row", top + 1)
        self.want(not self.words(top + 2, l + 1, r).strip() and not self.words(top + 4, l + 1, r).strip(), "the search without a blank row over and under it", top + 3)
        self.want(self.words(top + 3, l + 2, l + 4) == "/ ", "the search not at the box's margin", top + 3)
        for y in range(top + 5, end - 3):    # the setting in hand has its mark two columns before the names
            at = self.first(y, l + 1, r)
            self.want(at == l + 4 or at == l + 2 and self.grid[y][at] == "›", "a setting's name not at its column", y)
        # on a wide screen two boxes stand beside the settings, one under the other, and close right over the keys
        beside = [(self.words(y).index(title), y) for y in range(top + 5, end) for title in ("╭ Live preview ─", "╭ Adding and moving ─") if title in self.words(y)]
        self.want(len(beside) == (2 if self.cols >= 96 else 0), f"{len(beside)} boxes beside the settings", top + 5)
        shut = [self.box(x, y) for x, y in beside]
        if len(beside) == 2:
            self.want(beside[0][0] == beside[1][0] and shut[0][0] == shut[1][0] == r - 2 and beside[1][1] == shut[0][1] + 2, "the two boxes not under each other, a row between them, two columns from the edge", beside[1][1])
            self.want(beside[0][1] == top + 5 and shut[1][1] == end - 3, "they don't stand from the first setting to the row over the keys", end - 3)
        self.want(not self.words(end - 3, l + 1, beside[0][0] if beside else r).strip(), "no blank row over its keys", end - 3)
        self.want("select" in self.words(end - 2, l + 2, r) and "Esc" in self.words(end - 1, l + 2, r) and self.first(end - 2, l + 1, r) == self.first(end - 1, l + 1, r) == l + 2, "its keys not on its last two rows, at its margin", end - 1)
        # what is not under it stands as ever
        left = SIDEBAR + 1 if top > 0 and self.grid[0][SIDEBAR] == "│" else 0
        if top > 0: self.want(self.first(0, left) == left + MARGIN and self.grid[0][self.cols - MARGIN - 1] == "◨", "the tabs over the box not at their margins", 0)
        if end < self.rows - 1: self.want(self.first(self.rows - 1, left) == left + MARGIN, "the status line under the box not at the margin", self.rows - 1)

    def under(self, x: int, w: int) -> None:
        """The thread under a sidebar that has no room beside it: its left is covered, its right end as ever."""
        self.want(w - x < 50, "the sidebar over a thread that has its 50 columns beside it", 2)
        self.want(self.words(2, w + 1).strip().startswith("agents"), "no agents beside it, that take the room", 2)
        self.want(set(self.words(RULE, x, w)) <= {"─", "━"}, "the tab rule is broken", RULE)
        self.want(self.grid[0][w - MARGIN - 1] == "◨", "no ◨ at the right end", 0)
        self.want(not self.words(RULE + 1, x, w).strip(), "no blank row under the tab rule", RULE + 1)
        last = self.rows - 1
        for y in range(RULE + 1, last): self.want(not self.words(y, w - MARGIN, w).strip(), "something in the right margin", y)
        self.want([y for y in range(self.rows) if "Enter Send" in self.words(y, x, w)] == [last - 3], "the message box not three rows over the last", last)
        # the sidebar's keys have the whole last row
        self.want(self.first(last) == 1 and "Esc close" in self.words(last), "the last row not the sidebar's keys, from its column 1", last)

    def right(self, x: int) -> None:
        """The right sidebar, its rule at x (or the whole screen, x = 0)."""
        self.want(set(self.words(RULE, x + 1)) <= {"─", "━"}, "the right sidebar's rule is broken", RULE)
        self.want(self.first(0, x + 1) == x + 2 and self.first(2, x + 1) == x + 2, "its tabs and title not at one column", 2)
        blank = 0
        for y in range(2, self.rows - 1):
            at = self.first(y, x + 1)
            # the row in hand has its bar in the column before the title's, its words where they always are
            if at == x + 1 and self.grid[y][at] == "▌": at = self.first(y, x + 2)
            if at is not None and blank: self.want(at == x + 2, "a block not at the title's column", y)
            blank = 0 if at is not None else blank + 1
            head = re.match(r"(Not committed|Committed|READ NEXT|NEEDS YOU|FILES)", self.words(y, x + 2))
            if head:
                self.want(not self.words(y - 1, x + 1).strip() and self.words(y - 2, x + 1).strip() != "", "not one blank row over a heading", y)
                self.want(self.first(y + 1, x + 1) is not None, "a blank row under a heading", y)
            self.want(at is None or at >= x + 2 or self.grid[y][at] == "▎", "a row left of the title's column", y)
        self.want(all(not self.words(y, self.cols - 1).strip() for y in range(RULE + 1, self.rows)), "something in the last column", 2)


def check(shot: Shot) -> None:
    name, cols = shot.scene, shot.cols
    if name == "tab-settings": return shot.settings()
    if name.startswith("tab-rows"):
        shot.want(bool(shot.bar), "no window bar of mallee's own", 0)
        if name == "tab-rows-multi":    # its tabs in the row under it, the thread's in hand
            thread, shell = shot.words(0).find("Thread"), shot.words(0).find("   $ shell")
            shot.want(0 < thread < shell and shot.grid[RULE][thread] == "━" and shot.grid[RULE][shell + 3] == "─", "the thread's tab not in hand, or the shell's not after it", 0)
    left = SIDEBAR + 1 if all(shot.grid[y][SIDEBAR] == "│" for y in range(3, shot.rows - 3)) and "Machines" in shot.words(shot.rows - 2)[:SIDEBAR] else 0
    if left: shot.sidebar(SIDEBAR)
    if name in ("sidebar-menu", "sidebar-options", "sidebar-worktree-pick", "sidebar-worktrees-options", "sidebar-focus-menu"):
        tops = [shot.words(y).index("╭") for y in range(shot.rows) if "╭" in shot.words(y)]
        shot.want(bool(left) and bool(tops) and min(tops) == left, "the menu not right beside the sidebar", 3)
        if name in ("sidebar-options", "sidebar-worktrees-options", "sidebar-focus-menu"):
            shot.menu(left, next(y for y in range(shot.rows) if shot.grid[y][left] == "╭"))
        return
    # focused on a narrow screen it lies over the thread, as wide as ever
    if cols < 100 and name.startswith("sidebar"): return shot.want(bool(left), "no sidebar over the thread", 3)
    rules = [x for x in range(left + 20, cols) if all(shot.grid[y][x] == "│" for y in range(3, shot.rows - 3))]
    if name.startswith("right-") and cols < 100: shot.right(0)
    elif name.startswith("right-"):
        shot.right(rules[-1]); shot.main(left, rules[-1]); shot.foot(left, rules[-1])
    elif name == "review" and cols < 112:   # beside the thread only where 72 columns are left for it, else the whole width
        shot.want(shot.first(0) == MARGIN and shot.first(RULE) == MARGIN, "the review not at the margin", 0)
        shot.want(not shot.words(0, cols - MARGIN).strip(), "the review runs into the right margin", 0)
    elif name == "review":
        edge = rules[0]     # beside it, from 88 columns on, the review has a rule of its own before its files
        shot.main(left, edge); shot.foot(left, edge)
        shot.want(shot.first(0, edge + 1) == edge + 1 + MARGIN, "the review's head not at its margin", 0)
    elif name in ("tabs", "tabs-diff"):
        shot.main(left, cols, marks=True)
        end = rules[-1] if cols >= 140 else cols
        if name == "tabs": shot.want([bool(shot.words(y, left, end).strip()) for y in (3, 4, 5)] == [True, False, True], "not one blank row under the file's header", 4)
        if cols >= 140:     # the review's own list of files, at the right
            files = [shot.first(y, end + 1) for y in (3, 4, 5)]
            shot.want(files == [end + 2, end + 2, None], "not the count, the filter and a blank row over the files", 4)
            # a letter in the title's column, or a folder's arrow after it (the bar of the row in hand is before both)
            shot.want(shot.first(6, end + 2) in (end + 2, end + 4), "the files not in their title's columns", 6)
    elif name == "tabs-list":
        shot.want("╭" in shot.words(RULE + 1) and "7 tabs" in shot.words(RULE + 2), "the tab list not just under the rule", RULE + 1)
    elif name in ("terminal-tab", "terminal-job", "terminal-split-fallback"): shot.main(left, cols, marks=True)
    elif name == "terminal-split":
        shot.main(left, cols); shot.foot(left, rules[-1])
        shot.want(shot.first(3, rules[-1] + 1) == rules[-1] + 2, "the terminal's header not one column off its rule", 3)
    elif name == "statusbar-jobs":
        shot.main(left, cols)
        top = next(y for y in range(shot.rows) if "Jobs · mallee run" in shot.words(y))
        end = next(y for y in range(top, shot.rows) if "╯" in shot.words(y))
        shot.want(end == shot.rows - 3, "the jobs popup not one blank row over the status line", end)
        shot.want(shot.words(end).rindex("╯") == cols - MARGIN - 1, "the jobs popup not at the right margin", end)
        shot.want(shot.words(end).index("╰") >= left, "the jobs popup over the sidebar", end)
    # a page has no message box; what it has in the thread's place starts one blank row under the rule
    elif name.startswith("page-"):
        last = shot.rows - 1
        # the agents can stand beside a page too: it ends at their rule
        if rules and shot.words(2, rules[-1] + 1).strip().startswith("agents"): cols = rules[-1]
        shot.want(shot.first(last, left, cols) == left + MARGIN and not shot.words(last - 1, left, cols).strip(), "the page's hint line not at the margin, one blank row over it", last)
        # a page that draws its own top line, or none (Page::top): it still says how to get back
        if name.startswith("page-own-"):
            for y in range(RULE + 1, shot.rows):
                shot.want(not shot.words(y, left, left + MARGIN).strip(" ▌▎") and not shot.words(y, cols - MARGIN).strip(), "something in a margin", y)
            shot.want(any("esc" in shot.words(y, left).lower() for y in range(shot.rows)), "nothing says that Esc goes back", 0)
        else:
            shot.main(left, cols, marks=True)
            shot.want("× " in shot.words(0, left, cols), "no tab of the page's own, with its ×", 0)
    elif name == "tabs-waiting":
        shot.main(left, cols)
        end = max(y for y in range(shot.rows) if shot.words(y)[left + MARGIN] == "▌")
        shot.want(end == shot.rows - 3, "the question not one blank row over its keys", end)
    elif name.startswith("thread-"):
        end = rules[-1] if rules else cols
        shot.main(left, end)
        last = shot.rows - 1
        shot.want(shot.first(last, left, end) == left + MARGIN and not shot.words(last - 1, left, end).strip(), "the status line not at the margin, one blank row over it", last)
        # from the first words to the last over the message box (or the menu over it), one blank row between blocks
        box = next((y for y in range(last, RULE, -1) if re.match(r"  (  )?[❯❮]", shot.words(y, left, end))), last)
        rows = [y for y in range(RULE + 2, box - 2) if shot.words(y, left, end).strip()]
        for a, b in zip(rows, rows[1:]): shot.want(b - a <= 2, "two blank rows between blocks", b)
        if name.startswith("thread-command"):
            says = [y for y in range(shot.rows) if re.search(r"more lines? · .+ shows all|lines shown · ", shot.words(y, left, end))]
            shot.want(len(says) == 1, "a cut question doesn't say so once", last)
            if says: shot.want(all(re.search(rf"\b{n}  (Yes|No)", shot.words(says[0] + n, left, end)) for n in (1, 2, 3)), "its choices not right under that", says[0])
    elif name.startswith("panel"):    # its frame in line with the text, or a box in the middle; under it the person's words, with no Send, for the keys are the panel's
        shot.main(left, cols)
        last = shot.rows - 1
        shot.want(shot.first(last, left, cols) == left + MARGIN and not shot.words(last - 1, left, cols).strip(), "the status line not at the margin, one blank row over it", last)
        end = next(y for y in range(last, RULE, -1) if "╰" in shot.words(y, left, cols))
        l, r = shot.words(end).index("╰", left), shot.words(end).rindex("╯")
        if cols - left - 2 * MARGIN >= 120:   # as the approved picture has it: a box in the middle, the conversation behind it
            shot.want(end < last - 4 and r - l == 95 and abs((l - left) - (cols - 1 - r)) <= 1, f"the panel's box not in the middle: {l} to {r}", end)
        else:
            shot.want((l, r, end) == (left + MARGIN, cols - MARGIN - 1, last - 4), "the panel's frame not in line with the text, or not right on the person's words", end)
        shot.want(shot.grid[last - 3][left + MARGIN] == "❯", "the person's words not where the message box has them", last - 3)
    elif name.startswith("sidebar") and cols < 140 and rules: shot.under(left, rules[-1])
    elif not (name.startswith("sidebar") and cols >= 140): shot.main(left, cols); shot.foot(left, cols)
    else:       # the agents beside the thread, where it has some
        end = rules[-1] if rules else cols
        shot.main(left, end); shot.foot(left, end)


def run(out: Path, size: tuple[int, int], scene: str) -> str:
    """One scene in its own made-up home and tmux; what went wrong taking it."""
    env = {**os.environ, "MALLEE_SCREENS_TEXT": "1", "MALLEE_SCREENS_LOGOS": "1", "MALLEE_SCREENS_CHAT": "1", "MALLEE_SCREENS_SIZE": "%dx%d" % size,
           "MALLEE_SCREENS_OUT": str(out / ("%dx%d" % size))}
    p = subprocess.run([sys.executable, str(ROOT / "design/screens.py"), BIN, scene], env=env, text=True, capture_output=True, timeout=240)
    return "" if p.returncode == 0 else f"{scene} {size}: could not be taken\n{p.stdout}{p.stderr}"


with tempfile.TemporaryDirectory(prefix="mallee-grid-") as tmp:
    out = Path(tmp)
    with ThreadPoolExecutor(min(4, os.cpu_count() or 2)) as pool:
        wrong = [w for w in pool.map(lambda job: run(out, *job), [(s, c) for s in SIZES for c in SCENES]) if w]
    taken = 0
    for cols, rows in SIZES:
        for file in sorted((out / f"{cols}x{rows}").glob("*.txt")):
            shot = Shot(file.stem, file.read_text(), cols, rows); taken += 1
            try: check(shot)
            except (StopIteration, IndexError, ValueError) as e: shot.want(False, f"a part the check looks for is missing ({e!r})", 0)
            wrong += shot.wrong
print("\n".join(wrong) or f"PASS grid: {taken} screens")
sys.exit(bool(wrong))
