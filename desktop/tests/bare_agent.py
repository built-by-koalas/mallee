#!/usr/bin/env python3
"""claude, codex, pi or agy, by the name it is started with, and no hook of mallee's in it: it puts no label and no state on its
pane. What says something are its screen, its transcript (pi writes that only once its first reply is done) and, as the real ones
do, claude's file for its process and agy's lock; codex and pi say nowhere which conversation is theirs. Each turn lasts until
$HOME/finish is there; what is said meanwhile waits. $HOME/told has a line for each message, $HOME/starts one for each start."""
import json, os, re, select, sys, time, tty, uuid
from pathlib import Path

home, cwd, agent = Path(os.environ["HOME"]), os.getcwd(), Path(sys.argv[0]).name
if "--version" in sys.argv: print("2.1.0"); sys.exit()
if not os.isatty(0): sys.exit(1)  # asked for its models or the like
def opt(*names): return next((sys.argv[sys.argv.index(n) + 1] for n in names if n in sys.argv[:-1]), None)
sid, rule = opt("--session-id", "--resume", "-r", "--conversation", "resume", "--session") or str(uuid.uuid4()), "─" * 60
log = {"agy": home / ".gemini/antigravity-cli/brain" / sid / ".system_generated/logs/transcript_full.jsonl",
       "claude": home / ".claude/projects" / "".join(c if c.isascii() and c.isalnum() else "-" for c in cwd) / f"{sid}.jsonl",
       "codex": home / time.strftime(f".codex/sessions/%Y/%m/%d/rollout-%Y-%m-%dT00-00-00-{sid}.jsonl"),
       "pi": home / ".pi/agent/sessions" / ("-" + cwd.replace("/", "-") + "--") / f"stamp_{sid}.jsonl"}[agent]
with (home / "starts").open("a") as out: print(json.dumps(sys.argv[1:]), file=out)
if agent == "claude":
    (home / ".claude/sessions").mkdir(parents=True, exist_ok=True)
    (home / f".claude/sessions/{os.getpid()}.json").write_text(json.dumps(dict(pid=os.getpid(), sessionId=sid, cwd=cwd)))
held, step, unwritten = None, 0, []

def says(role, text):
    global held, step
    now, step = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime()), step + 1
    log.parent.mkdir(parents=True, exist_ok=True)
    if agent == "agy":
        if not held:  # as it is first spoken to
            base = home / ".gemini/antigravity-cli"
            (base / "presence").mkdir(exist_ok=True)
            held = open(base / "presence" / f"{sid}.lock", "w")
            with (base / "history.jsonl").open("a") as out: print(json.dumps(dict(conversationId=sid, workspace=cwd)), file=out)
        row = dict(step_index=step, created_at=now, **(dict(type="USER_INPUT", source="USER_EXPLICIT", content=f"<USER_REQUEST>\n{text}\n</USER_REQUEST>")
                   if role == "user" else dict(type="PLANNER_RESPONSE", source="MODEL", content=text)))
    elif agent == "claude": row = dict(type=role, uuid=str(uuid.uuid4()), message=dict(role=role, content=text), cwd=cwd, sessionId=sid, timestamp=now)
    elif agent == "codex": row = dict(type="response_item", timestamp=now, payload=dict(type="message", role=role, content=[dict(type="input_text" if role == "user" else "output_text", text=text)]))
    else: row = dict(type="message", timestamp=now, message=dict(role=role, content=text))
    if not log.exists() and not unwritten:
        if agent == "codex": unwritten.append(dict(type="session_meta", timestamp=now, payload=dict(id=sid, cwd=cwd)))
        if agent == "pi": unwritten.append(dict(type="session", id=sid, cwd=cwd, timestamp=now))
    unwritten.append(row)
    if agent == "pi" and role == "user" and not log.exists(): return
    with log.open("a") as out:
        for row in unwritten: print(json.dumps(row), file=out)
    unwritten.clear()

def draw(works, box=""):
    rows = {"agy": ["⣻  Running command..." if works else "", rule, ("> " + box).strip(), rule, ("esc to cancel" if works else "? for shortcuts") + "        auto · Gemini 4 Neon · low"],
            "claude": ["✻ Working… (esc to interrupt)", "", "❯ " + box] if works else ["? for shortcuts", "❯ " + box],
            "codex": ["• Working (3s • esc to interrupt)" if works else "", "", "› " + (box or "Ask Codex to do anything")],
            "pi": ["⠧ Working..." if works else "", rule, box, rule, "0.0%/1.0M (auto)              (radius) gemini-4-neon • high"]}[agent]
    os.write(1, ("\033[2J\033[H" + "\r\n".join(rows)).encode())

works, waiting, typed = False, [], b""
tty.setraw(0)
os.write(1, b"\033[?2004h")
draw(False)
while True:
    if works and (home / "finish").exists():
        works = False
        says("assistant", "Done.")
        draw(False)
    if waiting and not works:
        works, words = True, waiting.pop(0)
        with (home / "told").open("a") as out: print(json.dumps(words), file=out)
        says("user", words)
        draw(True)
    if not select.select([0], [], [], .05)[0]: continue
    typed += os.read(0, 65536) or sys.exit()
    while m := re.match(rb"((?:\x1b\[200~.*?\x1b\[201~|\x1b(?!\[200~)|[^\r\x1b])*)\r", typed, re.S):
        typed = typed[m.end():]
        words = re.sub(rb"\x1b\[20[01]~", b"", m[1]).decode().strip("\x15\x1b\r\n ")
        if words: waiting.append(words)
    draw(works, re.sub(rb"\x1b\[20[01]~", b"", typed).decode(errors="replace").strip("\x15\x1b"))
