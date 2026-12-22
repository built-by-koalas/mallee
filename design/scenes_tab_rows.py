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
    s.wait("⏎ open")
    s.keys("t")
    s.wait("Terminal", gone="Both tests pass")
    s.keys("C-q", "p")
    s.wait("Both tests pass")
    s.shot("tab-rows-multi")
    return s
