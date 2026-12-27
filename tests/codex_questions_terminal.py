"""Exercise native Codex questions with the offline app-server stand-in."""
from pathlib import Path
import shutil
import time

import tui_terminal as tui


def questions(root):
    home, repo, _, agent = tui.prepare(root, "codex")
    shutil.copyfile(Path(__file__).resolve().parents[1] / "crates/driver/src/wire/codex/stand_in.py", agent)
    agent.chmod(0o700)
    term = tui.Terminal(home, cwd=repo)
    term.expect(tui.READY)
    term.keys("/agent codex", "Enter")

    def prompts(screen):
        return sum(line.rsplit("│", 1)[-1].strip() == "other" for line in screen.splitlines())

    for count, answer in enumerate(("Kiwi", "Plum"), 1):
        term.keys("other", "Enter")
        term.expect("Which fruit?")
        for width, height in [(112, 32), (80, 30), (40, 18), (80, 30)]:
            term.tmux("resize-window", "-t", term.target, "-x", str(width), "-y", str(height))
            time.sleep(0.3)  # Let the terminal repaint after resizing.
            screen = term.expect("Which fruit?")
            if width == 40:
                assert "codex asks you" in screen and "compute…" not in screen, screen
            if height >= 30 or count == 1:
                assert prompts(screen) == count, screen
        term.keys(answer)
        term.expect("› " + answer)
        term.keys("Enter")
        screen = term.expect(f'["{answer}"]', absent="Which fruit?")
        assert prompts(screen) == count, screen
        assert screen.rfind("   other") < screen.rfind("answered:"), screen


if __name__ == "__main__":
    tui.in_both_layouts()
    tui.ends_cleanly()
    tui.isolated(questions)
