# Scenes for the top tab row settings in the layout editor (piece 7).
# Runs inside design/screens.py: Screen, Thread, HOME, SHOP, time are defined there.

@scene
def tab_settings():
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty")
    s.wait("Both tests pass")
    s.keys("C-z", ",")
    s.wait("Standalone tabs")
    s.shot("tab-settings")
    return s
