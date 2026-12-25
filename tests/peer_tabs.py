"""An isolated SSH stand-in runs the real peer binary in a second checkout."""
import base64
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def prepare(home, root, binary):
    peer = home / "peer"
    dest = peer / "remote project's files"
    tools = peer / ".local/bin"
    tools.mkdir(parents=True)
    (tools / "mallee").symlink_to(binary)
    for provider in ("claude","codex","pi","opencode","agy","grok","gh"):
        path=tools/provider
        path.write_text("#!/bin/sh\nexit 1\n")
        path.chmod(0o700)
    (peer / "config/mallee").mkdir(parents=True)
    (peer / "config/mallee/tui.toml").write_text("new-layout=true\n")
    subprocess.run(["git", "clone", "-q", "--local", str(root), str(dest)], check=True)
    config = home / "config/mallee"
    (config / "runtimes.json").write_text('[{"name":"studio","ssh":"studio.invalid"}]')
    (config / "machine-roots.json").write_text(json.dumps({str(root): {"studio": str(dest)}}))
    ssh = home / "bin/ssh"
    ssh.write_text("""#!/bin/sh
set -eu
while [ "$#" -gt 2 ]; do shift; done
[ "$1" = studio.invalid ] || exit 2
case "$2" in *"exec mallee api --peer-tab "*) ;; *) exit 1;; esac
unset TMUX TMUX_PANE
export HOME="$HOME/peer"
export TMUX_TMPDIR="$HOME" MALLEE_MUX_TMUX_SOCKET="$HOME/private"
export XDG_CONFIG_HOME="$HOME/config" XDG_DATA_HOME="$HOME/data" XDG_CACHE_HOME="$HOME/cache"
export SHELL=/bin/sh EDITOR="$HOME/.local/bin/edit" VISUAL="$HOME/.local/bin/edit"
exec /bin/sh -c "$2"
""")
    ssh.chmod(0o700)
    editor = tools / "edit"
    editor.write_text("#!/bin/sh\necho editor-ready\nread -r text && echo \"$text\" > edited\n")
    editor.chmod(0o700)
    return dest


def check(home, binary):
    root = home / "local"
    root.mkdir()
    (home / "bin").mkdir()
    (home / "config/mallee").mkdir(parents=True)
    (home / "config/mallee/tui.toml").write_text("new-layout=true\n")
    for args in [["init","-q"], ["-c","user.name=Test","-c","user.email=test@example.invalid","commit","-qm","init","--allow-empty"]]:
        subprocess.run(["git",*args],check=True,cwd=root)
    dest = prepare(home,root,binary)
    with subprocess.Popen([binary,"api"],cwd=root,text=True,stdin=subprocess.PIPE,stdout=subprocess.PIPE) as api:
        def call(op,**args):
            data = dict(version=1,id=1,command=dict(op=op,**args))
            print(json.dumps(data),file=api.stdin,flush=True)
            reply=json.loads(api.stdout.readline())
            assert "result" in reply,reply
            return reply["result"].get("data")

        def term(op,**args):
            return call("terminal",action=dict(op=op,**args))

        def until(test):
            for _ in range(120):
                if test():
                    return
                time.sleep(.1)
            raise AssertionError(term("screen",tab=tab))

        offers=call("offers",checkout=str(root),side="right",words="studio")
        tabs={o["opens"]["tool"]:o["opens"] for o in offers if o["opens"]["kind"]=="remote"}
        assert set(tabs)=={"shell","editor","workspace"},offers
        for tool in ("editor","shell"):
            tab=call("open_offer",checkout=str(root),opens=tabs[tool])["tab"]
            until(lambda:any((home/"peer").rglob("pty-*")))
            def send(text):
                conn=term("attach",tab=tab,cols=100,rows=30)["connection"]
                until(lambda:bool(term("read",connection=conn,wait_ms=100)["data"]))
                term("write",connection=conn,seq=0,data=base64.b64encode((text+"\r").encode()).decode())
                return conn
            if tool=="editor":
                until(lambda:"editor-ready" in term("screen",tab=tab))
                assert any(t["id"]==tab and t["title"]=="Editor" for t in call("sync")["workspace"]["terminals"])
                conn=send("changed there")
                until(lambda:(dest/"edited").exists())
                assert (dest/"edited").read_text().strip()=="changed there"
                until(lambda:any(t["id"]==tab and t["ended"] is not None for t in call("sync")["workspace"]["terminals"]))
            else:
                until(lambda:"$" in term("screen",tab=tab))
                conn=send("echo $$ > first")
                until(lambda:(dest/"first").exists())
                term("detach",connection=conn)
                socket=next((home/"peer").rglob("pty-*"))
                subprocess.run(["tmux","-S",socket,"detach-client","-s","=tab-"+tab],check=True)
                until(lambda:any(t["id"]==tab and t["machine"]=="studio" and t["ended"] is not None for t in call("sync")["workspace"]["terminals"]))
                targets=home/"config/mallee/runtimes.json"
                original=targets.read_text()
                targets.write_text(original.replace("studio.invalid","replacement.invalid"))
                request=dict(version=1,id=2,command=dict(op="terminal",action=dict(op="restart",tab=tab)))
                print(json.dumps(request),file=api.stdin,flush=True)
                assert "error" in json.loads(api.stdout.readline())
                targets.write_text(original)
                term("restart",tab=tab)
                until(lambda:"$" in term("screen",tab=tab))
                conn=send("echo $$ > second")
                until(lambda:(dest/"second").exists())
                assert (dest/"first").read_text()==(dest/"second").read_text()
            term("detach",connection=conn)
            term("close",tab=tab,sure=True)
        tab=call("open_offer",checkout=str(root),opens=tabs["workspace"])["tab"]
        until(lambda:"Search" in term("screen",tab=tab) or "New thread" in term("screen",tab=tab))
        term("close",tab=tab,sure=True)
        assert not any((root/n).exists() for n in ["edited","first","second"])
        print("Remote editor and shell, same process after reconnect, local checkout untouched")


if __name__=="__main__":
    with tempfile.TemporaryDirectory(dir="/tmp",prefix="mp-") as tmp:
        home=Path(tmp).resolve()
        for name in ("TMUX","TMUX_PANE","CODEX_HOME","CLAUDE_CONFIG_DIR"):
            os.environ.pop(name,None)
        os.environ.update(HOME=str(home),PATH=str(home/"bin")+":"+os.environ["PATH"],TMUX_TMPDIR=str(home),
                          MALLEE_MUX_TMUX_SOCKET=str(home/"private"),XDG_CONFIG_HOME=str(home/"config"),
                          XDG_DATA_HOME=str(home/"data"),XDG_CACHE_HOME=str(home/"cache"))
        try:
            check(home,Path(sys.argv[1]).resolve())
        finally:
            for socket in [*home.rglob("pty-*"), home/"peer/private"]:
                if socket.is_socket():
                    subprocess.run(["tmux","-S",socket,"kill-server"],check=False,stderr=subprocess.DEVNULL)
