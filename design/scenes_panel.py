"""The switch panel (Ctrl-P) in its states: panel-rest, -model, -agent, -typed and -work.
With MALLEE_SCREENS_TEXT=1 each one's cells are written with their colours too, as <scene>.ansi: `draw` of screens.py
paints them on a computer that has the fonts."""

LISTS = {"opencode": ["zen/plum", "zen/pear"], "agy": ["gemini-4-neon-low", "gemini-4-neon-high", "gemini-4-carbon-low", "gemini-4-carbon-high"], "grok": ["grok-4.7", "grok-4.7-fast"]}


@scene
def panel():
    draft = "Also show it in the search results"
    s = None

    def still(name):
        time.sleep(.6); s.shot(name)
        if TEXT: (OUT / f"{name}.ansi").write_text(tmux("capture-pane", "-eN", "-pt", s.name).replace(str(HOME), "/Users/sam"))

    try:
        for a, ids in LISTS.items():
            (HOME / "bin" / a).write_text("#!/bin/sh\nexit 1\n"); (HOME / "bin" / a).chmod(0o755)
            (HOME / f".cache/mallee/driver/models-{a}.json").write_text(json.dumps([{"id": m} for m in ids]))
        s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty"); s.wait("Both tests pass")
        s.keys("lit:" + draft); s.wait(draft)
        s.keys("C-p"); s.wait("Find a model"); still("panel-rest")
        s.keys("Right"); s.wait("goes on with"); still("panel-model")
        s.keys("Up", "Right"); s.wait("takes over with this message"); still("panel-agent")
        s.keys("lit:neon"); s.wait("neon-high"); still("panel-typed")
        s.keys("Escape"); s.wait(draft)
        inner = ["tmux", "-S", str(HOME / "private.sock")]
        for pane in subprocess.run([*inner, "list-panes", "-aF", "#{pane_id} #{@mallee_agent}"], env=env(), text=True, capture_output=True, check=True).stdout.splitlines():
            if pane.endswith(" claude"): subprocess.run([*inner, "set", "-p", "-t", pane.split()[0], "@mallee_state", "busy"], env=env(), check=True)
        time.sleep(2)
        s.keys("C-p"); s.wait("Find a model"); s.keys("Right"); s.wait("to the end of this turn"); still("panel-work")
        return s
    except BaseException:
        if s: s.close()
        raise
    finally:
        for a in LISTS:
            (HOME / "bin" / a).unlink(); (HOME / f".cache/mallee/driver/models-{a}.json").write_text("[]")
