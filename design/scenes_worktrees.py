# Scenes for the Worktrees page (W5).

def _seed_worktrees():
    for name, branch in [("alpha", "feat/alpha"), ("beta", "feat/beta"), ("gamma", "feat/gamma")]:
        wt = HOME / f"code/{name}"
        if not wt.exists():
            git("worktree", "add", "-q", "-b", branch, str(wt), "main")

@scene
def page_worktrees_full():
    _seed_worktrees()
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty")
    s.wait("Both tests pass")
    s.keys("C-z", "e")
    s.to("more worktree")
    s.keys("Enter")
    s.wait("Worktrees")
    s.shot("page-worktrees-full")
    return s

@scene
def page_worktrees_find():
    _seed_worktrees()
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty")
    s.wait("Both tests pass")
    s.keys("C-z", "e")
    s.to("more worktree")
    s.keys("Enter")
    s.wait("Worktrees")
    s.keys("/", "lit:alpha")
    s.wait("alpha")
    s.shot("page-worktrees-find")
    return s
