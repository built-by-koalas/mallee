"""The offer after a restart: two agents of the shop's at work when tmux went. Mallee asks before its screen: words
typed as the question opens don't answer it, `n` starts nothing, and `y` starts them, leads first, with nothing sent.
Scripted agents, a private tmux: python3 tests/back_terminal.py <mallee> [picture.txt]"""
import json, os, subprocess, sys, tempfile, time
from pathlib import Path

BIN = str(Path(sys.argv[1]).resolve())
ASK = "Go on? [y/N]"
CONVS = {"lead": "01a291a1-72c3-47f2-afca-e0f880ee42d9", "painter": "01a291a1-72c3-47f2-afca-e0f880ee42d8"}

with tempfile.TemporaryDirectory(prefix="mb-", dir="/tmp") as temp:
    home = Path(temp).resolve()
    shop, bin = home / "code/shop", home / "bin"
    for d in (shop, bin, home / ".cache/mallee/driver"): d.mkdir(parents=True)
    for p in ("pi", "opencode", "agy", "grok"): (home / f".cache/mallee/driver/models-{p}.json").write_text("[]")
    subprocess.run(["git", "init", "-q", "-b", "main"], cwd=shop, check=True)
    (bin / "claude").write_text(f"#!/bin/sh\necho \"project=$MALLEE_KOALA_PROJECT $*\" >> {home}/started\nprintf '────────────\\n❯ \\n────────────\\n  ⏸ manual mode on\\n'\nexec cat >> {home}/typed\n")
    (bin / "claude").chmod(0o755)
    had = home / ".claude/projects" / "".join(c if c.isalnum() else "-" for c in str(shop))
    had.mkdir(parents=True)
    for name, conv in CONVS.items():
        (had / f"{conv}.jsonl").write_text(json.dumps({"type": "user", "uuid": name, "sessionId": conv, "cwd": str(shop), "timestamp": "2026-12-01T10:00:00.000Z",
                                                       "message": {"role": "user", "content": "Mind the shop"}}) + "\n")
    env = {"HOME": str(home), "XDG_CONFIG_HOME": str(home / "config"), "XDG_DATA_HOME": str(home / "data"), "TMUX_TMPDIR": str(home), "TERM": "xterm-256color",
           "PATH": f"{bin}:{os.environ['PATH']}", "MALLEE_START": "here", "MALLEE_MUX_TMUX_SOCKET": str(home / "agents.sock"), "LANG": "C.UTF-8"}

    def tmux(sock, *args, check=True):
        return subprocess.run(["tmux", "-u", "-S", str(home / sock), "-f", "/dev/null", *args], env=env, cwd=shop, text=True, capture_output=True, timeout=20, check=check).stdout.strip()

    def until(why, check, seconds=30):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if (got := check()): return got
            time.sleep(.1)
        raise AssertionError(f"{why}\n{screen()}")

    def screen(): return tmux("person.sock", "capture-pane", "-pt", "t", check=False)

    def end_all():
        """Every tmux server under the home: a mallee left running would go on noting."""
        for sock in [p for p in home.rglob("*") if p.is_socket()] + [Path(f) for f in Path(str(home)).glob("tmux-*/*")]:
            subprocess.run(["tmux", "-S", str(sock), "kill-server"], capture_output=True, check=False)

    def mallee():
        tmux("person.sock", "kill-server", check=False)
        tmux("person.sock", "new-session", "-d", "-s", "t", "-x", "100", "-y", "30", "-c", str(shop), "env", *(f"{k}={v}" for k, v in env.items()), "sh", "-c", f"{BIN}; sleep 60")

    def working():
        try: return {c["conv"] for c in json.loads((home / "config/mallee/working.json").read_text())["agents"]}
        except (OSError, ValueError): return set()

    def start_pair(state):
        """Both at work, noted by mallee's own list, and then tmux is gone. `agy`: one is open beside them."""
        tmux("person.sock", "kill-server", check=False)
        tmux("agents.sock", "kill-server", check=False)
        panes = {}
        for name, conv in CONVS.items():
            panes[name] = pane = tmux("agents.sock", "new-session", "-d", "-s", name, "-x", "100", "-y", "20", "-c", str(shop), "-P", "-F", "#{pane_id}", "claude")
            tags = {"mallee": "1", "agent": "claude", "started": "1", "conv": conv, "state": state}
            if name == "painter": tags.update(parent=panes["lead"], name="painter", task="Paint the shelf")
            for k, v in tags.items(): tmux("agents.sock", "set-option", "-p", "-t", pane, "@mallee_" + k, v)
        return panes

    def restart(agy=False):
        start_pair("busy")
        if agy:
            pane = tmux("agents.sock", "new-session", "-d", "-s", "agy", "-c", str(shop), "-P", "-F", "#{pane_id}", "sleep 600")
            for k, v in {"mallee": "1", "agent": "agy", "started": "1"}.items(): tmux("agents.sock", "set-option", "-p", "-t", pane, "@mallee_" + k, v)
        mallee()
        until("mallee noted nobody at work", lambda: working() == set(CONVS.values()))
        tmux("person.sock", "kill-server")
        tmux("agents.sock", "kill-server")
        (home / "started").write_text("")

    def resumed(): return [line for line in (home / "started").read_text().splitlines() if "--resume" in line]

    try:
        restart(agy=True)
        mallee()
        until("no question", lambda: "Go on? [y/N]" in screen())
        assert "agy and grok aren't in this list." in screen(), screen()
        assert any(row.split()[:4] == ["Mind", "the", "shop", "claude"] for row in screen().splitlines()), screen()
        assert screen().count("Go on?") == 1 and "These were working:" in screen(), screen()
        # words being typed as it opens
        tmux("person.sock", "send-keys", "-t", "t", "-l", "why not y")
        time.sleep(1.2)
        assert not resumed() and screen().rstrip().endswith("[y/N]"), f"typed words answered it\n{screen()}"
        if sys.argv[2:]: Path(sys.argv[2]).write_text(screen())
        tmux("person.sock", "send-keys", "-t", "t", "n")
        time.sleep(3)
        assert not resumed() and not working(), f"No started something: {resumed()}"
        restart()
        mallee()
        until("no question the second time", lambda: "Go on? [y/N]" in screen())
        time.sleep(1.2)
        assert "aren't in this list" not in screen(), screen()
        tmux("person.sock", "send-keys", "-t", "t", "y")
        rows = until("y didn't start both", lambda: len(resumed()) == 2 and resumed(), 60)
        assert CONVS["lead"] in rows[0] and CONVS["painter"] in rows[1], rows
        assert not (home / "typed").read_text().strip(), f"something was sent: {(home / 'typed').read_text()!r}"
        print("PASS the offer after a restart: typed words, No, then y")

        # A top-level lead has no sub name. Closing by thread id must keep its helper and task.
        end_all()
        pane = start_pair("done")["painter"]
        until("helper not ready", lambda: "manual mode" in tmux("agents.sock", "capture-pane", "-pt", pane))
        def helpers(*flags):
            return json.loads(subprocess.check_output([BIN, "sub", "list", "--all", "--json", *flags], env=env, cwd=shop, timeout=30))

        [unknown] = helpers()
        assert unknown["tokens"] is None and unknown["speed"] is None, unknown
        conv = CONVS["painter"]
        with (had / f"{conv}.jsonl").open("a") as transcript:
            message = {"id": "reply", "role": "assistant", "model": "opus", "usage": {"speed": "standard", "input_tokens": 15, "output_tokens": 5}}
            entry = {"type": "assistant", "sessionId": conv, "cwd": str(shop), "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "message": message}
            print(json.dumps(entry, separators=(",", ":")), file=transcript)
        [live] = helpers()
        assert (live["tokens"], live["week_tokens"], live["speed"]) == (20, 20, "standard"), live
        for verb in ("close", "resume"):
            subprocess.run([BIN, "sub", verb, CONVS["lead"], "--with-helpers"], env=env, cwd=shop, check=True, timeout=60)
            summary = helpers("--week")
            assert summary["week"]["tokens"] == 20 and summary["week"]["unknown"] == 0, summary
            assert len(summary["helpers"]) == (0 if verb == "close" else 1), summary
        rows = tmux("agents.sock", "list-panes", "-a", "-F", "#{pane_id}|#{@mallee_conv}|#{@mallee_parent}|#{@mallee_task}").splitlines()
        lead = next(row.split("|")[0] for row in rows if CONVS["lead"] in row)
        assert any(row.endswith(f"|{lead}|Paint the shelf") for row in rows), rows
        print("PASS close and resume a top-level lead with its helper")

        # koala's own: started by mallee itself, from a word said to it
        end_all()
        (home / "config/mallee/working.json").unlink(missing_ok=True)
        (home / "started").write_text("")
        env["MALLEE_START"] = "koala"
        mallee()
        time.sleep(4)
        tmux("person.sock", "send-keys", "-t", "t", "-l", "hello")
        time.sleep(1)
        tmux("person.sock", "send-keys", "-t", "t", "Enter")
        def koala():
            rows = tmux("agents.sock", "list-panes", "-a", "-F", "#{pane_id}|#{session_name}|#{@mallee_koala_project}|#{pane_current_path}", check=False).splitlines()
            return next((row.split("|") for row in rows if row.split("|")[2]), None)
        pane, session, project, cwd = until("mallee started no koala", koala)
        time.sleep(2)
        talk = home / ".claude/projects" / "".join(c if c.isalnum() else "-" for c in cwd)
        talk.mkdir(parents=True, exist_ok=True)
        conv = "01a291a1-72c3-47f2-afca-e0f880ee42da"
        (talk / f"{conv}.jsonl").write_text(json.dumps({"type": "user", "uuid": "k", "sessionId": conv, "cwd": cwd, "timestamp": "2026-12-01T10:00:00.000Z",
                                                          "message": {"role": "user", "content": "hello"}}) + "\n")
        for k, v in {"conv": conv, "state": "busy"}.items(): tmux("agents.sock", "set-option", "-p", "-t", pane, "@mallee_" + k, v)
        painter = tmux("agents.sock", "new-session", "-d", "-s", "painter", "-x", "100", "-y", "20", "-c", str(shop), "-P", "-F", "#{pane_id}", "claude")
        for k, v in {"mallee": "1", "agent": "claude", "started": "1", "conv": CONVS["painter"], "state": "busy", "parent": pane, "name": "painter", "task": "Paint the shelf"}.items():
            tmux("agents.sock", "set-option", "-p", "-t", painter, "@mallee_" + k, v)
        until("koala and its helper weren't noted", lambda: working() == {conv, CONVS["painter"]})
        end_all()
        (home / "started").write_text("")
        mallee()
        until("no question for koala", lambda: ASK in screen())
        assert [row.split()[0] for row in screen().splitlines() if "claude" in row] == ["koala", "painter"], screen()
        if sys.argv[2:]: Path(sys.argv[2]).write_text(Path(sys.argv[2]).read_text() + "\n---\n" + screen())
        time.sleep(1.2)
        tmux("person.sock", "send-keys", "-t", "t", "y")
        back = until("koala didn't come back", koala, 60)
        until("its helper didn't come back", lambda: len((home / "started").read_text().splitlines()) == 2, 60)
        time.sleep(5)
        assert back[1:] == [session, project, cwd], f"it came back elsewhere: {back} was {[session, project, cwd]}"
        rows = (home / "started").read_text().splitlines()
        assert len(rows) == 2 and f"--resume {conv}" in rows[0] and rows[0].startswith(f"project={project} ") and CONVS["painter"] in rows[1], rows
        parent = tmux("agents.sock", "list-panes", "-a", "-F", "#{@mallee_parent}|#{@mallee_name}").splitlines()
        assert f"{back[0]}|painter" in parent, parent
        print("PASS koala comes back as koala")
    finally:
        end_all()
