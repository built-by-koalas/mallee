"""Run with PW=/path/to/playwright-core python3 tests/runs_web.py target/debug/mallee."""
import fcntl
import json
import os
import re
import subprocess
import time
from frame_terminal import ui
from words_terminal import CLAUDE

REPAIR = """version=2
id="repair"
name="Repair"
entry="tasks"
permissions=["records","factories","pi"]
pages=[{id="tasks",title="Tasks",fields=["goal"],actions=["work"]}]
[[factories]]
id="work"
title="Repair"
retries=2
steps=[
{id="fix",title="Fix",owner="Writer",action="pi",text="Repair empty search",route={after=[]}},
{id="approve",title="Approve the change",owner="You",action="review",text="Keep this change?",back="fix",route={after=["fix"],input="fix"}}
]"""


def long_run():
    steps = []
    for n in range(30):
        after = [] if not n else [0] if n <= 4 else [1,2,3,4] if n == 5 else [n-1]
        deps = json.dumps([f"part{i}" for i in after])
        action = "compose" if not n else "worker"
        steps.append(f'{{id="part{n}",title="Part {n}",owner="Writer",action="{action}",text="Read the plan",route={{after={deps}}}}}')
    return REPAIR.split("steps=")[0]+"steps=["+",\n".join(steps)+"]"


def empty_home(no_agents=False):
    config=ui.HOME/"config/mallee"
    config.mkdir(parents=True)
    ui.frame_settings_file()
    (ui.HOME/"bin").mkdir()
    folder=ui.HOME/"Library demo"
    folder.mkdir()
    if no_agents:
        import shutil
        for program in ("tmux","node"):
            (ui.HOME/"bin"/program).symlink_to(shutil.which(program))
        (config/"projects").write_text(str(folder)+"\n")
        initial=ui.env()
        ui.env=lambda: {**initial,"PATH":str(ui.HOME/"bin")+":/usr/bin:/bin"}
        return ui.HOME
    # Publish the pretend process's session id as the real Claude CLI does.
    fake=CLAUDE.replace("def told(words):", """sessions=home/".claude/sessions"
sessions.mkdir(parents=True,exist_ok=True)
(sessions/f"{os.getpid()}.json").write_text(json.dumps(dict(sessionId=sid)))
def told(words):""")
    compile(fake,"pretend-claude","exec")
    for name in ("claude","opencode","pi","codex","grok","agy"):
        exe=ui.HOME/"bin"/name
        exe.write_text(fake if name=="claude" else "#!/bin/sh\nexit 1\n")
        exe.chmod(0o700)
    return ui.HOME


def prepare():
    if os.getenv("BUILD_MODE") in ("first","ended","missing-folder","signed-out","no-agents"):
        return empty_home(os.getenv("BUILD_MODE")=="no-agents")
    ui.make_home()
    if os.getenv("BUILD_MODE")=="large-search":
        for i in range(5000):
            name=f"Catalogue entry {i:04}"
            answer={1:"The blue narwhal is in stock.",4998:"The red kite is back in stock."}.get(i,"Recorded")
            ui.Thread(ui.SHOP,f"12345678-0000-4000-8000-{i:012}",name).you(name).says(answer).write()
    if os.getenv("BUILD_MODE")=="peer-tabs":
        import peer_tabs
        peer_tabs.prepare(ui.HOME,ui.HOME/"code/sydney",ui.BIN)
    if os.getenv("BUILD_MODE")=="peer-sidebar":
        ssh=ui.HOME/"bin/ssh"
        ssh.write_text("""#!/bin/sh
case "$*" in
  *fast.invalid*worktrees*) echo '[{"name":"demo","path":"/shop","branch":"feature/long-remote-branch-for-the-catalogue","windows":[{"pane":"%1","agent":"claude","name":"Sample"}]}]' ;;
  *) exit 255 ;;
esac
""")
        ssh.chmod(0o700)
        (ui.HOME/"config/mallee/runtimes.json").write_text('[{"name":"fast","ssh":"fast.invalid"}]')
    if os.getenv("BUILD_MODE")=="states":
        ssh=ui.HOME/"bin/ssh"
        assert " " not in str(ssh)
        ssh.write_text("#!/bin/sh\nexit 255\n")
        ssh.chmod(0o700)
        (ui.HOME/"config/mallee/runtimes.json").write_text('[{"name":"attic","ssh":"attic.invalid"}]')
    (ui.HOME/"bin/claude").write_text(CLAUDE)
    pi = ui.HOME/"bin/pi"
    pi.write_text("""#!/bin/sh
[ "$1" = "-p" ] || exit 1
if grep -q 'Check spaces too'; then sleep 1; echo 'Spaces handled'; else sleep 12; echo 'First result'; fi
""")
    pi.chmod(0o755)
    root = ui.HOME/"code/sydney"
    source = REPAIR
    if os.getenv("BUILD_MODE")=="frame":
        ui.Thread(root, "b2345678-other", "Check inventory").you("Count products").says("Twelve products").write()
    if os.getenv("BUILD_MODE") in ("around","game"):
        popup = root/".mallee/popups/probe"
        popup.parent.mkdir(parents=True,exist_ok=True)
        popup.write_text('#!/bin/sh\necho ready > "$MALLEE_ROOT/popup-result"\nwhile read -r line; do echo "$line" >> "$MALLEE_ROOT/popup-result"; done\n')
        popup.chmod(0o755)
        source = REPAIR.replace('action="pi"', 'action="worker"')
    if os.getenv("RUN_LONG"):
        (root/".git").rename(root/".git-fixture")
        ui.SHOP = root
        source = long_run()
    for n, edit in enumerate([dict(op="save",source=source),dict(op="install")]):
        command=dict(op="edit",revision=n,edit=edit)
        request=json.dumps(dict(id=1,version=1,command=command))+"\n"
        result=subprocess.run([ui.BIN,"api"],env=ui.env(),cwd=root,input=request,text=True,check=True,capture_output=True)
        assert "result" in json.loads(result.stdout),result.stdout
    return root


def play():
    root = prepare()
    if os.getenv("FRAME_BUILDER"):
        edits=[dict(op="add_step",kind="decision",factory="work",at="end")]
        blank=[
            dict(op="add_step",factory="work",kind="agent",at="end"),
            dict(op="assign",factory="work",step="worker-1",agent="pi"),
            dict(op="add_step",factory="work",kind="command",at="end"),
            dict(op="set_step",factory="work",step="command-1",field="text",value="true"),
            *edits,
        ]
        pi = ui.HOME/"bin/pi"
        pi.write_text("#!/bin/sh\ncat >/dev/null\necho 'Sample was written'\n")
        def reply(steps):
            return json.dumps(dict(is_error=False,result=json.dumps(steps)))
        (ui.HOME/"bin/claude").write_text("#!/bin/sh\nif grep -q 'Draft a sample'; then\ncat <<'END'\n"+reply(blank)+"\nEND\nelse\ncat <<'END'\n"+reply(edits)+"\nEND\nfi\n")
    cwd = ui.HOME if os.getenv("BUILD_MODE") in ("first","ended","missing-folder","signed-out","no-agents") else ui.SHOP
    screen = None
    try:
        if os.getenv("BUILD_MODE")=="large-search":
            ui.COLS,ui.ROWS={"390":(80,30),"1180":(120,30)}.get(os.getenv("RUN_WIDTH"),(200,50))
        if os.getenv("BUILD_MODE") not in ("first","ended","missing-folder","signed-out","no-agents"):screen=ui.new_frame()
        url=re.search(r'https?://\S+',ui.mallee("web","--no-open",cwd=cwd)).group()
        env={**ui.env(),"BUILD_MODE":os.getenv("BUILD_MODE",""),"FRAME_BUILDER":os.getenv("FRAME_BUILDER",""),"FRAME_URL":url,"CHANNEL":"chrome","RUN_LONG":os.getenv("RUN_LONG",""),"FRAME_RUNS":os.environ.get("RUN_WIDTH","1440"),
             "PW":os.environ.get("PW","playwright-core"),"OUT":str(ui.OUT),"BIN":ui.BIN,"PROJECT":str(root)}
        if env["BUILD_MODE"]=="states":
            env["FIXTURE_BOARD"]=ui.git("rev-parse","--absolute-git-dir",cwd=root).strip()+"/mallee-board.json"
        if env["BUILD_MODE"]=="first":env["FIXTURE_LIMIT"]=str(ui.HOME/"usage-limit")
        if env["BUILD_MODE"]=="frame":
            env.pop("FRAME_RUNS")
            env.update(FRAME_STORY="1",FRAME_PANES="1",FRAME_SHELL="1")
        play = ["node","web/src/check.mjs"]
        if env["BUILD_MODE"]=="large-search":
            # Screen.keys and Screen.wait include deliberate pauses for pictures.
            start=time.monotonic()
            ui.tmux("send-keys","-t",screen.name,"C-k")
            while "Search anything" not in screen.text():
                assert time.monotonic()-start<3, screen.text()
            elapsed=(time.monotonic()-start)*1000
            print("Search opened in terminal (ms)",round(elapsed,1),flush=True)
            screen.keys("lit:Catalogue entry 4999")
            screen.wait("Thread",secs=6)
            assert any("Catalogue entry 4999" in line and "Thread" in line for line in screen.text().splitlines()),screen.text()
            screen.shot("large-search")
            screen.keys("C-u","lit:narwhal")
            screen.wait("In older threads",secs=15)
            screen.shot("older-match")
            if ui.COLS==120:
                y,line=next((n,line) for n,line in enumerate(screen.text().splitlines(),1) if "In older threads" in line)
                x=line.index("Catalogue entry 0001")+2
                screen.keys(f"lit:\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m")
            else:
                screen.keys("Enter")
            opened=screen.wait("The blue narwhal is in stock.",gone="In older threads",secs=12)
            assert "Catalogue entry 0001" in opened.splitlines()[0],opened
            screen.shot("older-open")
            screen.keys("C-k","lit:Two independent tasks")
            screen.wait("In older threads",secs=15)
            screen.keys("C-r")
            screen.wait("Both are done",secs=8)
            screen.keys("Escape")
            screen.wait("Ctrl+R read only",secs=10)
            screen.keys("Enter")
            screen.wait("Koala · selected thread",secs=15)
            screen.wait("Both are done",gone="Read only · recent messages",secs=15)
            subprocess.run(play,env=env,timeout=90,check=True)
            assert elapsed<100,elapsed
        elif env["BUILD_MODE"]=="all-settings":
            screen.keys("C-z",",")
            screen.wait("Sidebar side",secs=8)
            rows=[r for page in ui.run_api(op="settings")["pages"] for r in page["rows"] if r["id"]!="new-layout"]
            (root/"rows.json").write_text(json.dumps(rows))
            with subprocess.Popen(play,env=env) as browser:
                try:
                    for i,r in enumerate(rows):
                        key=r["id"]
                        choices=dict(r["choices"])
                        pos=list(choices).index(r["value"])
                        old,new=choices[r["value"]],list(choices.values())[(pos+1)%len(choices)]
                        ui.tmux("send-keys","-t",screen.name,"-l",r["name"] if key=="width" else key)
                        def seen(value):
                            return any(r["name"] in line and f"‹ {value} ›" in line for line in screen.text().splitlines())
                        deadline=time.monotonic()+5
                        while not seen(old):
                            assert time.monotonic()<deadline,(key,screen.text())
                            time.sleep(.02)
                        (root/f"ready-{i}").touch()
                        deadline=time.monotonic()+(25 if i==0 else 6)
                        while not seen(new):
                            assert browser.poll() is None and time.monotonic()<deadline,(key,screen.text())
                            time.sleep(.01)
                        elapsed=time.time_ns()//1_000_000-int((root/f"browser-{i}").read_text())
                        print(key,"Chrome to terminal",elapsed,flush=True)
                        assert elapsed<1000,(key,elapsed)
                        (root/f"terminal-{i}").write_text(str(time.time_ns()//1_000_000))
                        # Clear the search in the same input burst as the write.
                        ui.tmux("send-keys","-t",screen.name,"Left","C-u")
                        while not (root/f"done-{i}").exists():
                            assert browser.poll() is None and time.monotonic()<deadline,key
                            time.sleep(.02)
                    assert browser.wait(timeout=10)==0
                finally:
                    if browser.poll() is None: browser.terminate()
        elif env["BUILD_MODE"]=="paired-settings":
            screen.keys("C-z",",")
            screen.wait("Sidebar side",secs=8)
            screen.keys("lit:notices.asks")
            screen.wait("‹ on ›",secs=6)
            with subprocess.Popen(play,env=env) as browser:
                try:
                    deadline=time.monotonic()+22
                    while "‹ off ›" not in screen.text():
                        assert browser.poll() is None and time.monotonic()<deadline,screen.text()
                        time.sleep(.02)
                    elapsed=time.time_ns()//1_000_000-int((root/"browser-time").read_text())
                    print("Chrome to terminal",elapsed,"ms")
                    assert elapsed<1000
                    screen.shot("terminal-off")
                    (root/"terminal-time").write_text(str(time.time_ns()//1_000_000))
                    screen.keys("Right",pause=0)
                    screen.wait("‹ on ›",secs=4)
                    layout=ui.HOME/"config/mallee/tui.toml"
                    good=layout.read_text()
                    try:
                        layout.write_text("# unfinished edit\ntheme = ]\n")
                        screen.wait("Line 2 of tui.toml",secs=5)
                        assert "‹ on ›" in screen.text()
                        screen.shot("terminal-malformed")
                        until=time.monotonic()+8
                        while not (root/"seen-error").exists():
                            assert browser.poll() is None and time.monotonic()<until
                            time.sleep(.05)
                    finally:
                        layout.write_text(good)
                    screen.wait("‹ on ›",gone="Line 2 of tui.toml",secs=5)
                    assert browser.wait(timeout=15)==0
                finally:
                    if browser.poll() is None:
                        browser.terminate()
        elif env["BUILD_MODE"]=="shared":
            screen.keys("C-z","e","G","Up","Up","Up","Enter")
            screen.wait("2 steps",secs=10)
            screen.keys("Enter")
            screen.wait("Same as installed",secs=10)
            with subprocess.Popen(play,env=env) as browser:
                try:
                    screen.wait("Browser edit",secs=22)
                    screen.keys("Down","Enter")
                    screen.wait("t  Question",secs=7)
                    screen.keys("n")
                    screen.wait("Enter save",secs=7)
                    screen.keys("C-u","lit:Terminal edit","Enter")
                    screen.wait("Terminal edit","Enter save",secs=7)
                    assert browser.wait(timeout=20)==0
                    source=ui.run_api(op="draft")["source"]
                    assert "Browser edit" in source and "Terminal edit" in source
                finally:
                    if browser.poll() is None:
                        browser.terminate()
        else:
            subprocess.run(play,env=env,timeout=165,check=True)
    finally:
        ui.mallee("web","stop",cwd=cwd,check=False)
        if screen:
            screen.close()
        for so in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME/"private.sock"]:
            if so.is_socket():
                ui.sh("tmux","-S",str(so),"kill-server",env=ui.env(),check=False)


if __name__ == "__main__":
    with ui.TEMP:
        if os.getenv("BUILD_MODE") == "loading":
            (ui.HOME / "data/opencode").mkdir(parents=True, exist_ok=True)
            cache = ui.HOME / ".cache/mallee-threads"
            cache.mkdir(parents=True, exist_ok=True)
            with (cache / "opencode-1.lock").open("w") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                play()
        else:
            play()
