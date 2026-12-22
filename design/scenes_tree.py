"""Screenshots of the folder tree in a 100-file review in deep folders, at 160x48, 100x30 and 80x24.

  python3 design/scenes_tree.py target/debug/mallee

Captures for each size:
  - tree-alone-<COLSxROWS>: the review alone in a tab
  - tree-beside-<COLSxROWS>: the review beside the thread
  - tree-over-80x24: at 80x24 with the file list laid over the diff via `t`

Uses the same made-up home, private tmux and renderer as design/screens.py.
Set MALLEE_SCREENS_TEXT=1 for plain text dumps, MALLEE_SCREENS_OUT for output folder.
"""
from __future__ import annotations

import os
import subprocess
import sys
import time
from pathlib import Path

SIZES = [(160, 48), (100, 30), (80, 24)]
DELETED = "src/cart/checkout/sections/LegacyDiscountBanner.tsx"
FINDING_FILE = "src/cart/checkout/sections/ProductDetailsPanelWithTotalsThatWraps.tsx"


def run_all_sizes() -> None:
    if os.getenv("MALLEE_SCREENS_SIZE"):
        run_one_size()
        return
    for cols, rows in SIZES:
        env = {**os.environ, "MALLEE_SCREENS_SIZE": f"{cols}x{rows}"}
        subprocess.run([sys.executable, __file__, *sys.argv[1:]], env=env, check=True)


def make_files(repo: Path) -> tuple[list[str], str]:
    groups = [
        "src/cart/checkout/sections",
        "src/cart/checkout/summary",
        "src/catalog/products/cards",
        "src/catalog/products/filters",
        "src/catalog/categories/tree",
        "src/orders/history/details",
        "src/pricing/discounts/rules",
        "src/shipping/rates/calculators",
    ]
    long_names = [
        "ProductDetailsPanelWithTotalsThatWraps.tsx",
        "CheckoutShippingAddressSummaryController.tsx",
        "CatalogSearchFacetFilterChipsContainer.tsx",
        "OrderHistoryTimelinePaginationHelpers.ts",
        "SeasonalDiscountRuleEvaluationSection.tsx",
    ]
    created: list[str] = []
    # Exactly 100 files changed in the review (99 added/modified + 1 deleted).
    for i in range(99):
        folder = groups[i % len(groups)]
        name = long_names[i] if i < len(long_names) else f"ComponentItem{i:02d}.tsx"
        rel = f"{folder}/{name}"
        if rel == DELETED:
            continue
        path = repo / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(f"// {name}\nexport const value{i} = {i};\n")
        created.append(rel)
    # Ensure the deleted file is committed on base then removed in the review branch.
    del_path = repo / DELETED
    del_path.parent.mkdir(parents=True, exist_ok=True)
    del_path.write_text("// legacy discount banner removed in this change\nexport const legacy = true;\n")
    return created, DELETED


def run_one_size() -> None:
    import screens  # imported after MALLEE_SCREENS_SIZE is set

    screens.OUT.mkdir(parents=True, exist_ok=True)
    if screens.LOGOS:
        screens.make_kitty()
    with screens.TEMP:
        try:
            screens.make_home()
            repo = screens.HOME / "code/sydney"
            changed, deleted = make_files(repo)
            screens.git("add", "-A", cwd=repo)
            screens.git("commit", "-m", "base files before deep folder change", cwd=repo)

            # Modify all 99 kept files and delete the 1 legacy file so the working-tree review has 100 files.
            for i, rel in enumerate(changed):
                p = repo / rel
                extra = "\n".join(f"export const line{j} = {i + j};" for j in range(12))
                p.write_text(f"// updated {rel}\nexport const value{i} = {i + 1000};\n{extra}\n")
            (repo / deleted).unlink()

            screens.mallee("review", "open", cwd=repo)
            screens.mallee(
                "review",
                "add",
                "-f",
                FINDING_FILE,
                "-l",
                "2",
                "--type",
                "issue",
                "--severity",
                "major",
                "Split total formatting out of the product details header",
                cwd=repo,
            )

            tag = f"{screens.COLS}x{screens.ROWS}"
            s = screens.Screen(repo, "claude", "--thread", "a1b2c3d4-fix-empty")
            try:
                s.wait("Both tests pass")
                # (b) review beside the thread
                s.keys("C-r")
                s.wait("FILES")
                s.keys("t")
                # At 160x48 the review beside the thread is >= 88 cols so the side tree shows at once;
                # at 100x30 and 80x24 it is narrower so `t` opens the overlay first.
                if screens.COLS >= 160:
                    s.wait("t hide files")
                    time.sleep(0.8)
                    s.shot(f"tree-beside-{tag}")
                    s.keys("Enter")
                else:
                    s.wait("←→ fold")
                    if (screens.COLS, screens.ROWS) == (80, 24):
                        time.sleep(0.6)
                        s.shot("tree-over-80x24")
                    s.keys("t")
                    s.wait("t files")
                    time.sleep(0.8)
                    s.shot(f"tree-beside-{tag}")
                    s.keys("t")
                    s.wait("←→ fold")
                    s.keys("Enter")
                # (a) review alone in its tab
                time.sleep(0.8)
                s.shot(f"tree-alone-{tag}")
                # Parts by folder
                if screens.COLS >= 160:
                    s.wait("Reading order")
                    s.shot(f"tree-parts-folder-{tag}")
                # Write an agent-named path and reopen the review to show agent parts.
                agent_stops = [
                    {"file": FINDING_FILE, "line": 2, "part": "Totals first", "why": "Product details totals header"},
                    {"file": DELETED, "line": 1, "part": "Removed banner", "why": "Legacy discount banner removed"},
                ]
                import json
                subprocess.run(
                    [screens.BIN, "review", "path", "set"],
                    input=json.dumps(agent_stops),
                    cwd=repo,
                    env=screens.env(),
                    text=True,
                    check=True,
                )
                s.close()
                s = screens.Screen(repo, "claude", "--thread", "a1b2c3d4-fix-empty")
                s.wait("Both tests pass")
                s.keys("C-r")
                s.wait("FILES")
                s.keys("t")
                time.sleep(0.8)
                s.shot(f"tree-parts-agent-{tag}")
            finally:
                s.close()
        finally:
            for sock in [*screens.ROOT.glob("tmux-*/mallee-ui-*"), screens.SOCK, screens.HOME / "private.sock"]:
                if sock.is_socket():
                    subprocess.run(["tmux", "-S", str(sock), "kill-server"], capture_output=True)


if __name__ == "__main__":
    import signal

    for stop in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(stop, lambda signum, _: sys.exit(128 + signum))
    run_all_sizes()
