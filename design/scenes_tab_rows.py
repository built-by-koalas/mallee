# Scenes for the two rows of tabs (piece 4b).
# Runs inside design/screens.py: Screen, Thread, HOME, SHOP, time are defined there.

@scene
def tab_rows():
    # (with the window bar of its own, which it has where nothing says "here")
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty", start="koala")
    s.wait("Both tests pass")
    s.wait("Empty search")
    s.shot("tab-rows-one")
    s.keys("C-q", "C")
    # a shell in the thread's own row of tabs; a narrow screen shows it whole at first
    s.wait("‹ Back  F12" if COLS >= 96 else "Back to Mallee")
    if COLS < 96: s.keys("F12"); s.wait("shell · ")
    s.keys("F12" if COLS >= 96 else "Escape")
    s.wait("Both tests pass"); s.wait("$ shell")
    s.shot("tab-rows-multi")
    return s
