"""Run two real captures side by side. python3 tests/screens.py target/debug/mallee"""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile

script = Path("design/screens.py").resolve()
binary = Path(sys.argv[1]).resolve()

with tempfile.TemporaryDirectory(dir="/tmp") as folder:
    os.environ["MALLEE_SCREENS_DIR"] = folder
    # Check before make_home can touch another run's project.
    first, second = (runpy.run_path(str(script)) for _ in range(2))
    assert first["ROOT"] != second["ROOT"], f"shared capture directory: {first['ROOT']}"
    with first["TEMP"], second["TEMP"]:
        assert first["ROOT"].parent == second["ROOT"].parent == Path(folder).resolve()

    def capture(scene: str) -> None:
        subprocess.run([sys.executable, script, binary, scene], cwd=folder, check=True, timeout=60)
        assert (Path(folder) / f"docs/screens/{scene}.png").stat().st_size > 0

    with ThreadPoolExecutor(2) as pool:
        list(pool.map(capture, ["home", "shortcuts"]))
    assert not any(Path(folder).glob("mallee-screens-*"))
    print("PASS  home and shortcuts captured in parallel")
