"""Offline CLI regression. Run python3 tests/update.py target/debug/mallee."""
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile

with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    system = root / "system"
    system.mkdir()
    other = system / "mallee"
    other.write_text("#!/bin/sh\nexit 1\n")
    other.chmod(0o755)
    exe = root / "mallee"
    shutil.copy(sys.argv[1], exe)
    (root / "alias").symlink_to(system)
    env = dict(os.environ, PATH=f"{root}:{system}:{root}/alias:/usr/bin:/bin")
    gh = root / "curl"
    gh.write_text("""#!/bin/sh
case "$2" in
  https://api.github.com/repos/built-by-koalas/mallee/releases/latest) cat release ;;
  https://api.github.com/repos/built-by-koalas/mallee/releases/assets/42) cat download ;;
  *) exit 1 ;;
esac
""")
    gh.chmod(0o755)
    def run(*args):
        return subprocess.run([exe, *args], cwd=root, env=env, capture_output=True, text=True, timeout=10)
    result = run("--version")
    assert result.returncode == 0 and str(exe.resolve()) in result.stdout
    assert result.stderr.count(str(other.resolve())) == 1, result.stderr
    payload = b"#!/bin/sh\necho updated\n"
    os_name = "macos" if sys.platform == "darwin" else "linux"
    arch = platform.machine().replace("arm64", "aarch64")
    asset = dict(name=f"mallee-{os_name}-{arch}", id=42, digest="sha256:" + hashlib.sha256(payload).hexdigest())
    (root / "release").write_text(json.dumps(dict(tag_name="v99.0.0", assets=[asset])))
    assert run("update", "--check").returncode == 0
    before = exe.stat().st_ino
    (root / "download").write_bytes(b"corrupt")
    assert "SHA-256" in run("update").stderr and exe.stat().st_ino == before
    (root / "download").write_bytes(payload)
    result = run("update")
    assert result.returncode == 0 and exe.stat().st_ino != before, result.stderr
    assert run().stdout == "updated\n" and other.read_text().endswith("exit 1\n")
    print("PASS duplicate PATH, dry run, corrupt asset, atomic update")
