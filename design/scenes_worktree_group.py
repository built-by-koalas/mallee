# Scenes for the sidebar grouped by worktree, and in focus.
# Runs inside design/screens.py: Screen, Thread, HOME, SHOP, agent, git, mallee, pane_of, private, time are defined there.

@scene
def sidebar_worktrees():
    perth = HOME / "code/perth"
    hobart = HOME / "code/hobart"
    if not perth.exists():
        git("worktree", "add", "-q", "-b", "ana/fix-empty-carts", str(perth), "main")
    if not hobart.exists():
        git("worktree", "add", "-q", "-b", "gift-card-balance", str(hobart), "main")
    (Thread(perth, "w1-empty-cart", "Empty cart shows a price")
        .you("Check the empty cart").says("Checking the empty cart.").write())
    (Thread(hobart, "w2-gift-card", "Gift card balance page")
        .you("Build the balance page").says("Ready for review.").write())
    (Thread(SHOP, "w3-setup", "Project setup")
        .you("How is the project set up?").says("Node with npm test.").write())
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty")
    s.wait("Both tests pass")
    host, main = pane_of("a1b2c3d4")
    agent(host, main, "search-review", "codex", "busy", worktree=str(perth), branch="ana/fix-empty-carts")
    s.keys("C-z", "e")
    s.row("sydney")
    s.wait("search-review")  # once it is read, sydney works and stands first
    s.shot("sidebar-worktrees")
    s.to("sydney")
    s.keys("Left")
    s.row("sydney", "▸")
    s.shot("sidebar-worktrees-folded")
    s.keys("o")
    s.wait("By worktree")
    s.shot("sidebar-worktrees-options")
    return s

@scene
def sidebar_focus():
    """Focus: the menu on a worktree's head, then sydney alone with the thread in hand."""
    hobart = HOME / "code/hobart"
    if not hobart.exists():
        git("worktree", "add", "-q", "-b", "gift-card-balance", str(hobart), "main")
    (Thread(hobart, "w2-gift-card", "Gift card balance page")
        .you("Build the balance page").says("Ready for review.").write())
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty")
    s.wait("Both tests pass")
    s.keys("C-z", "e")
    s.row("sydney")
    s.to("sydney")
    s.keys(".")
    s.wait("New worktree from it")
    s.shot("sidebar-focus-menu")
    s.keys("f")
    s.wait("New thread in sydney")
    s.shot("sidebar-focus")
    return s
