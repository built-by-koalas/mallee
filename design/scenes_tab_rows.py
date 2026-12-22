# Scenes for the two rows of tabs (piece 4b).
# Runs inside design/screens.py: Screen, Thread, HOME, SHOP, time are defined there.

@scene
def tab_rows():
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty")
    s.wait("Both tests pass")
    s.wait("Thread")
    s.shot("tab-rows-one")
    s.keys("C-q", "C")
    s.wait("$")
    s.keys("C-q", "p")
    s.wait("Thread")
    s.shot("tab-rows-multi")
    return s
