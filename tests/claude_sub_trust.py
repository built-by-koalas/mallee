"""Exercise a simulated Claude refusal with an isolated home and private terminal."""
import json
import os
import pty
import subprocess as sp
import sys
import tempfile
from pathlib import Path

with tempfile.TemporaryDirectory() as home:
    base = Path(home)
    repo = base / "project"
    repo.mkdir()
    binary = str(Path(sys.argv[1]).resolve())
    env = dict(os.environ, HOME=home, XDG_CONFIG_HOME=home+"/config", XDG_CACHE_HOME=home+"/cache", XDG_DATA_HOME=home+"/data", TMUX_TMPDIR=home, MALLEE_MUX_TMUX_SOCKET=home+"/agents", PATH=home+":"+os.environ["PATH"])
    for key in ("TMUX", "TMUX_PANE", "MALLEE_MUX", "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"):
        env.pop(key, None)
    env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
    (base/"config/mallee").mkdir(parents=True)
    (base/"config/mallee/hooks-off").touch()
    stub=base/"claude"
    stub.write_text("""#!/bin/sh
if test "$1" = "--version"; then echo '2.1.0 (Claude Code)'; exit; fi
stty raw -echo
printf '─────────────────\\r\\n Trust this folder?\\r\\n %s\\r\\n Files here can run code without asking. Learn more\\r\\n ❯ No, exit\\r\\n   Yes, I trust this folder\\r\\n enter to confirm · esc to cancel\\r\\n' "$PWD"
dd bs=1 count=1 of="$HOME/declined" 2>/dev/null
""")
    stub.chmod(0o700)
    def run(*args):
        return sp.run(args,cwd=repo,env=env,timeout=20,text=True,capture_output=True)
    try:
        run("git","init","-q","-b","main")
        run("git","-c","user.name=t","-c","user.email=t@example.invalid","commit","-q","--allow-empty","-m","base")
        start=run(binary,"sub","start","claude","--terminal","--name","declineqa","Never deliver this")
        assert "Trust this folder?" in start.stdout,(start.stdout,start.stderr)
        row=json.loads(run(binary,"sub","list","--json").stdout)[0]
        denied=run(binary,"sub","answer","declineqa","--ask",row["asks"]["prompt"],"2")
        assert denied.returncode and not (base/"declined").stat().st_size,denied
        m,s=pty.openpty()
        p=sp.Popen([binary,"sub","trust","declineqa"],cwd=repo,env=env,stdin=s,stdout=s,stderr=s)
        os.write(m,b"1\n")
        p.wait(timeout=20)
        receipt = os.read(m,4096).decode()
        assert "Trust declined" in receipt, receipt
        assert (base/"declined").read_bytes()==b"\r"
        assert p.returncode == 0
        print("Refused non-interactive approval and declined without sending a task")
    finally:
        run("tmux","-S",home+"/agents","kill-server")
