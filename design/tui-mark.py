"""Writes the terminal mark in src/view.rs from site/assets/mallee-mark.svg, pixel for pixel, two pixel rows
per cell. The mark is drawn at 48 x 48 for this. Run from the repository root: python3 design/tui-mark.py
"""
import re, string, pathlib

svg = pathlib.Path("site/assets/mallee-mark.svg").read_text()
px = {(int(x), int(y)): c for x, y, c in re.findall(r'<rect x="(\d+)" y="(\d+)" width="1" height="1" fill="(#\w+)"', svg)}
N = int(re.search(r'viewBox="0 0 (\d+)', svg).group(1))
assert N == 48, "draw the mark at 48 x 48: the terminal shows it pixel for pixel"
rows = [[px.get((x, y)) for x in range(N)] for y in range(N)]
while not any(rows[0]): rows.pop(0)
while not any(rows[-1]): rows.pop()
if len(rows) % 2: rows.append([None] * N)
used = [i for i in range(N) if any(r[i] for r in rows)]
rows = [r[used[0]:used[-1] + 1] for r in rows]
ink = sorted({c for r in rows for c in r if c})
keys = string.ascii_letters
assert len(ink) <= len(keys)
code = (f"const MARK: [&str; {len(rows)}] = [\n"
        + "".join('    "' + "".join(keys[ink.index(c)] if c else "." for c in r) + '",\n' for r in rows)
        + f"];\nconst MARK_INK: [u32; {len(ink)}] = [{', '.join('0x' + c[1:] for c in ink)}];\n")
view = pathlib.Path("src/view.rs")
s = view.read_text()
s = re.sub(r"const MARK: \[&str; \d+\] = \[\n.*?\];\nconst MARK_INK: \[u32; \d+\] = \[.*?\];\n", lambda _: code, s, count=1, flags=re.S)
view.write_text(s)
print(f"{len(rows[0])} wide, {len(rows) // 2} rows, {len(ink)} colours")
