"""Draws site/assets/mallee-mark.svg, 48 x 48 pixels: a mallee, several slender pale stems from one swollen
root (the lignotuber), an open grey-green canopy of hanging leaves, and a small koala holding one stem.

Drawn at the size the terminal shows it, pixel for pixel; the site scales it up.
Run from the repository root: python3 design/mark.py && python3 design/tui-mark.py
"""
import pathlib, random

W = H = 48
g = {}
def put(x, y, c):
    if 0 <= x < W and 0 <= y < H: g[(x, y)] = c

BARK_HI, BARK, BARK_SH, RIBBON = "#efe9dd", "#cfc5b2", "#968b78", "#b07d62"
ROOT, ROOT_SH, GROUND = "#86745f", "#5f5246", "#34403b"
LEAF_HI, LEAF, LEAF_DK, LEAF_UNDER = "#a3cfa9", "#6fa886", "#467a63", "#2f5648"
NODE = "#6fe6cf"

# the lignotuber, a lumpy swollen root, and the ground
for y, (a, b) in zip(range(40, 45), [(20, 27), (19, 28), (18, 29), (18, 29), (19, 28)]):
    for x in range(a, b + 1):
        put(x, y, ROOT_SH if y == 44 or x in (a, b) or (x * 3 + y) % 5 == 0 else ROOT)
for x in range(13, 35): put(x, 45, GROUND)
for x in (16, 31): put(x, 44, ROOT_SH)

# the stems: quadratic curves from the root, flaring like a vase; pale bark, a shaded side, ribbon bark low down
def stem(p0, p1, p2):
    for k in range(41):
        t = k / 40
        x = round((1 - t) ** 2 * p0[0] + 2 * (1 - t) * t * p1[0] + t * t * p2[0])
        y = round((1 - t) ** 2 * p0[1] + 2 * (1 - t) * t * p1[1] + t * t * p2[1])
        put(x, y, RIBBON if (t < 0.3 and k % 7 == 3) else BARK)
        put(x + 1, y, BARK_SH)
STEMS = [((21, 41), (17, 30), (9, 18)), ((22, 41), (21, 28), (16, 13)), ((24, 41), (25, 26), (24, 8)),
         ((26, 41), (28, 28), (32, 12)), ((27, 41), (31, 30), (39, 17))]
for s in STEMS: stem(*s)

# the canopy: open clumps of hanging leaves at the stem tops; light above, a dark underside, sky between
random.seed(3)
CLUMPS = [(9, 16, 6, 3.6), (16, 11, 6, 3.6), (24, 7, 6, 3.4), (32, 10, 6, 3.6), (39, 15, 6, 3.6), (20, 15, 3, 2.2), (28, 13, 3, 2.2)]
for cx, cy, rx, ry in CLUMPS:
    for y in range(int(cy - ry) - 1, int(cy + ry) + 3):
        for x in range(cx - rx - 1, cx + rx + 2):
            d = ((x - cx) / rx) ** 2 + ((y - cy) / ry) ** 2
            if d > 1 + random.uniform(-0.3, 0.05) or (d > 0.5 and random.random() < 0.15): continue
            t = (y - cy) / ry
            put(x, y, LEAF_HI if t < -0.5 else LEAF if t < 0.1 else LEAF_DK if t < 0.7 else LEAF_UNDER)
    for x in range(cx - rx + 1, cx + rx, 3):              # leaves hanging below the clump
        if random.random() < 0.6: put(x, int(cy + ry) + 1, LEAF_DK); put(x, int(cy + ry) + 2, LEAF_UNDER)
put(24, 3, NODE); put(25, 3, NODE)                         # one commit, lit at the top

# koala, small, holding the middle-left stem from its left side; its arm goes over the stem
# Big fluffy round ears and a big dark nose make it a koala, not a mouse.
KOALA = [
    ".kkk.....kkk.",
    "klppkgggkpplk",
    "kllpgggggpllk",
    ".kkgggggggkk.",
    "..ggegggegg..",
    "..gggnnnggg..",
    "..gggnnnggg..",
    "...gggngggaa.",
    "..dgwwwwgdda.",
    "..dgwwwwgg.a.",
    "..dggggggga..",
    "...dgggggd...",
    "...dd...dd...",
]
INK = {"k": "#5e636b", "p": "#e7c3b0", "l": "#d4d6d8", "g": "#a8abb0", "d": "#7d8189", "e": "#121418",
       "n": "#1c1e24", "w": "#ecebe6", "a": "#9da0a6"}
for r, row in enumerate(KOALA):
    for c, ch in enumerate(row):
        if ch in INK: put(10 + c, 19 + r, INK[ch])

rects = "".join(f'<rect x="{x}" y="{y}" width="1" height="1" fill="{c}"/>' for (x, y), c in sorted(g.items(), key=lambda k: (k[0][1], k[0][0])))
pathlib.Path("site/assets/mallee-mark.svg").write_text(
    f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" shape-rendering="crispEdges">{rects}</svg>')
