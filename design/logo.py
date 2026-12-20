# Mallee logo: a circuit tree. Every branch is a trace at 0/45/90 degrees.
import pathlib

# Three cells per favicon pixel. Keep fine details on the middle cell of each group.
W = H = 96
Point = tuple[int, int]
g: dict[Point, str] = {}

def put(x: int, y: int, c: str) -> None:
    assert 0 <= x < W and 0 <= y < H, (x, y)
    g[x, y] = c

def trace(pts: list[Point], c: str) -> None:
    for (x0, y0), (x1, y1) in zip(pts, pts[1:]):
        dx, dy = (x1 > x0) - (x1 < x0), (y1 > y0) - (y1 < y0)
        assert x0 == x1 or y0 == y1 or abs(x1 - x0) == abs(y1 - y0), "0/45/90 only"
        x, y = x0, y0
        while True:
            for i, j in ((0, 0), (1, 0), (0, 1), (1, 1)):
                put(x + i, y + j, c)
            if (x, y) == (x1, y1): break
            x, y = x + dx, y + dy

def stamp(x: int, y: int, rows: tuple[str, ...], colors: dict[str, str], dx: int = 1, dy: int = 1) -> None:
    for r, row in enumerate(rows):
        for col, ch in enumerate(row):
            if ch != ".":
                put(x + col * dx, y + r * dy, colors[ch])

LIMB, BARK, JADE, TIP, CYAN = "#28886e", "#185f53", "#20755e", "#28b787", "#45dcca"
SUN = {"h": "#38ce95", "m": "#22af7f", "v": "#157253"}
SHADE = {"h": "#319b79", "m": "#227c65", "v": "#114d44"}
CROWN = ("hh", "hhhhh", ".hhhhhh", ".hhvhhhh", "..hmvhhhh", "..mmmvhhhh",
         "...mmmvhhhh", "...mmmmvhhh", "....mmmmvhh", ".....mmmmvh", ".......mmvh", ".........mv")
LANCE = ("hh", "hhhhh", ".hhhhhh", ".hhvhhhh", "..hmvhhhh",
         "...mmvhhh", "...mmmvhhh", "....mmmvhh", ".....mmmvh", "........mv")
UP = ("h", "hh", "hhh", "hhhh", "hhvhh", "hhvhh", ".hhvhh", ".hmvhh", ".mmvhh", "..mmvh", "...mvh", "...mvh", "....v")
OUT = ("hh", "hhhhhh", ".hhhhhhhhh", "..hhhvvhhhhh", "...mmmmvvhhh", "....mmmmmvvhh", ".....mmmmmmvvh", "........mmmmmv")
DROP = ("h", "hhhh", "hhhhhhh", ".hhhhhhhh", ".hhhvvhhhhh", "..mmmmvvhhhh", "...mmmmmvvhhh", ".....mmmmmvhh", "........mmmvhh", "...........mmv")

# Only the main forks are mirrored. Each trace covers two columns.
def fork(pts: list[Point], color: str = LIMB) -> None:
    trace(pts, color)
    trace([(W - 2 - x, y) for x, y in pts], color)

fork([(30, 56), (45, 71)], BARK)
fork([(6, 51), (26, 51), (44, 69)])
fork([(30, 25), (30, 55)], JADE)
fork([(16, 47), (20, 51)])
fork([(19, 54), (22, 51)])
fork([(25, 47), (30, 52)])
trace([(25, 24), (30, 29)], LIMB)
trace([(70, 23), (64, 29)], LIMB)
trace([(46, 5), (46, 28), (52, 34)], TIP)
trace([(44, 16), (46, 18)], LIMB)
trace([(47, 18), (51, 14)], LIMB)
trace([(55, 25), (55, 34)], LIMB)
trace([(22, 35), (30, 43)], TIP)
trace([(19, 63), (38, 63)], JADE)
trace([(25, 69), (31, 63)], JADE)
trace([(64, 39), (64, 46)], BARK)
trace([(56, 51), (80, 27)], TIP)
trace([(73, 34), (82, 34)], CYAN)

# Blades grow from a pointed tip to the end of a trace.
for x, dx in [(0, 1), (W - 1, -1)]:
    stamp(x + dx * 34, 13, UP, SHADE, -dx)
    stamp(x + dx * 3, 40, OUT, SHADE, dx)
    stamp(x + dx * 16, 38, LANCE, SHADE, dx)
    stamp(x + dx * 6, 63, DROP, SHADE, dx, -1)
stamp(16, 15, LANCE, SUN)
stamp(80, 14, LANCE, SUN, -1)
stamp(34, 5, CROWN, SUN)
stamp(61, 3, CROWN, SUN, -1)

# Commits and paired angle brackets.
RING = ("..ooo", ".ooooo", "oo...oo", "oo...oo", "oo...oo", ".ooooo", "..ooo")
for x, y, color in [(55, 22, TIP), (82, 25, CYAN), (85, 34, CYAN)]:
    stamp(x - 3, y - 3, RING, {"o": color})
    assert (x, y) not in g, "trace covers the center of a commit ring"
for x, y in [(6, 51), (88, 51), (19, 63), (25, 69), (22, 34), (46, 4)]:
    stamp(x - 1, y - 1, ("mmmm", "mwwm", "mwwm", "mmmm"), {"m": LIMB, "w": "#a0ffd9" if y == 4 else "#4ee5b5"})
ANGLE = ("....#", "...##", "..##", ".##", "##", ".##", "..##", "...##", "....#")
for x, y in [(7, 24), (67, 63)]:
    stamp(x, y, ANGLE, {"#": LIMB})
    stamp(x + 12, y, ANGLE, {"#": LIMB}, -1)
for x, y in [(24, 13), (39, 22)]:
    stamp(x - 1, y - 1, (".h", "hhh", ".h"), SUN)
for x, y in [(8, 36), (68, 14)]:
    stamp(x, y, ("hh", "hh"), SUN)

# A single stem runs between the paws, twists across the fork and fans into roots.
stamp(24, 42, (
    "...............................msdd",
    "...............................hmmsd",
    "...............................hmmsd",
    "..............................hhmmsd",
    "..............................hmmssd",
    "..............................hmmsd",
    ".............................hhmmsd",
    ".............................hmmssd",
    ".............................hmmssd",
    "............................hhmmsd",
    "............................hmmssd",
    "...........................hhmmssd",
    "...........................hmmmssd",
    "..........................hhmmmssd",
    "..........................hhmmssd",
    "..........................hmmmssd",
    "..........................hmmssdd",
    "..........................hmmssd",
    "...........................hmmsd",
    "...........................hmmsd",
    "..........................hhmmsd",
    ".........................hhmmsd",
    ".........................hmmssd",
    "........................hhmssd",
    "........................hmmssd",
    ".......................hhmssd",
    ".................mhms..hhmssdms",
    "..................mhms.hhmmsdms",
    "..................mhhmshhmmsdms",
    "..................mhhhhhmmsdhms",
    "..................mhhhhhmssdhms",
    "..................mhhhhmmssdhms",
    "..................mhhhhmssdhmss",
    "..................mhhhmmsdhhmss",
    "..................mhhmmssdhmmss",
    "..................mshmmsdhhmmss",
    "..................mshmmdhhmmsss",
    "..................mshmmdhmmssds",
    "..................mshmdhhmssdds",
    ".................hmshmdhhmssddss",
    "................hmmshdhmmssddsss",
    "...............hmmsddhmmmssddsms",
    ".............hhmmsddhmmmsssddsmsss",
    "..........hhhmmmsddhmmmsdssddhmmssss",
    ".......hhhhmmmsssddhmmssdmssdddhmmsssss",
    "....hhhmmmmss...hhmmssdsmmmsdd...hmmsssss",
    "..hmmmmss.....hhmmssdd...dsmmss...hhmmmsssss",
    "hhmmss.......hhmmss..ds..dssmmsdd...hmmmssssss",
    "mmss........hhmmss...ds..sd..smmsdd...ssmmmsssss",
    "...........hmms......ss..ss....smmsss",
    "..........hms.........ssss.......ssss",
), {"h": "#329b7a", "m": "#258065", "s": "#195c4e", "d": "#103f39"})

KOALA = (
    "...lllll...........lllll",
    ".slhhhhhls.lllll.slhhhhhls",
    ".lhmsssmlllhhhhhlllmsssmhl",
    "shmsssssmllhhhhhhhlmssssmhs",
    "shmspppmlhhhhhhhhhhhmpppshs",
    "shmpcpplhhhhhhhhhhhhhpppmms",
    "smmpcclhhhhhhhhhhhhhhlccmms",
    ".smccllhhhhhhhhhhhhhhlccms",
    "..sssmhhhelhhhmmhhelhmssd",
    ".....shhheehlnbnnheehs",
    ".....smhhhhllnnnnhhhms",
    ".....dmmhhhlnnnnnlhhms",
    "......smhhlccnnnnclhms..sll",
    ".......smhhlccnncclms...shm",
    "......slhmmmlcccclmsd...hms",
    ".....slhhhmsmmllmms.....ssd",
    "....slhhhhmmsscccsd..sss",
    "....lhhhhhhmhllllllllhlls",
    "...slhhhmmhhhllhhhhhhmlms",
    "...lhhhhsmmhhhhhhhhhmmsd",
    "...mhhhhhssmmsssssssssd",
    "..smhhhhhmmssssssdddd",
    "..smhhhmsssmmlccld",
    "..smhmmmhhhhmmcld.....sm",
    "..smmhhhhhhhhmcld.....ms",
    "..smmhhhhhhhhhms.....sms",
    "..dmmhhhhhhhhhmsd....ms",
    "...dmmhhhhhhhhhmmslls",
    "....smmhhhhhhhhhhhlms",
    ".....ssmmhhhhhhmmmmsd",
    ".......ssmmmmmmmsssd",
    ".........dssssssssd",
)
stamp(34, 32, KOALA, {
    "d": "#30323d", "s": "#54545f", "m": "#88858a", "h": "#adaaa8", "l": "#d7d6cc",
    "p": "#ecd1b2", "c": "#fff1d7", "n": "#1d202a", "b": "#545967", "e": "#121520",
})

def svg(cells: dict[Point, str], w: int, h: int) -> str:
    rects = "".join(f'<rect x="{x}" y="{y}" width="1" height="1" fill="{c}"/>' for (x, y), c in sorted(cells.items(), key=lambda k: (k[0][1], k[0][0])))
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" shape-rendering="crispEdges">{rects}</svg>'

# The wordmark uses wider vertical strokes than horizontal ones.
GL = {
    "m": ("", "", "###.####.#####..", "#####..###...###", "###....###...###", "###....###...###",
          "###....###...###", "###....###...###", "###....###...###"),
    "a": ("", "", "..########...", "###.....###..", "........###..", "..#########..",
          "###.....###..", "###.....###..", "..######..###"),
    "l": ("#####..", "..###..", "..###..", "..###..", "..###..", "..###..", "..###..", "..###..", "....###"),
    "e": ("", "", "..########..", "###......###", "###......###", "############",
          "###.........", "###......###", "..########.."),
}
wm: dict[Point, str] = {}
cursor = 0
for ch in "mallee":
    for r, row in enumerate(GL[ch]):
        for c, px in enumerate(row):
            if px == "#":
                wm[cursor + c, r * 2] = wm[cursor + c, r * 2 + 1] = "#e8ecef"
    cursor += max(map(len, GL[ch])) + 2

out = pathlib.Path(__file__).parent
mark = svg(g, W, H)
word = svg(wm, cursor - 2, 18)
(out / "mallee-mark.svg").write_text(mark)
(out / "mallee-word.svg").write_text(word)
(out / "logo.html").write_text(f'''<body style="margin:0;background:#0d1117;display:flex;gap:56px;align-items:center;justify-content:center;height:100vh;font-family:monospace">
<div style="text-align:center"><div style="width:384px">{mark}</div><div style="width:346px;margin:12px auto 10px">{word}</div>
</div>
<div style="display:flex;flex-direction:column;gap:24px;align-items:center"><div style="width:128px">{mark}</div><div style="width:64px">{mark}</div><div style="width:32px">{mark}</div></div></body>''')
