#!/usr/bin/env python3
"""A stand-in for `codex app-server`, in the shapes of `codex app-server generate-json-schema` (0.179.0).
On stdio, or `--listen unix://PATH` (WebSocket). What a turn does is in its words: "run" asks to run a
command, "edit" to change a file, "ask" two questions, "odd" something unknown, "slow" never ends,
"limit" fails at the plan's limit, "die" dies. STAND_IN=signedout refuses the thread."""
import base64, hashlib, json, os, socket, struct, sys, time

if os.environ.get("STAND_IN") == "dies":
    sys.exit("stand-in: no such command: app-server")

THREAD = "th-1"
turns, waiting, out = 0, {}, None


def send(message):
    out(json.dumps(message))


def note(method, **params):
    send({"method": method, "params": params})


def done(turn, status="completed", error=None):
    note("turn/completed", threadId=THREAD, turn={"id": turn, "items": [], "status": status, "error": error})
    waiting.clear()


def say(turn, words):
    note("item/agentMessage/delta", threadId=THREAD, turnId=turn, itemId="m", delta=words)
    note("item/completed", threadId=THREAD, turnId=turn, completedAtMs=1, item={"type": "agentMessage", "id": "m", "text": words})


def request(number, turn, method, **params):
    waiting[number] = turn
    send({"id": number, "method": method, "params": dict(params, threadId=THREAD, turnId=turn, itemId=params.get("itemId", "i%d" % number), startedAtMs=1)})


def turn(words):
    global turns
    turns += 1
    t = "tu-%d" % turns
    note("turn/started", threadId=THREAD, turn={"id": t, "items": [], "status": "inProgress"})
    note("item/started", threadId=THREAD, turnId=t, startedAtMs=1, item={"type": "userMessage", "id": "u%d" % turns, "content": [{"type": "text", "text": words}]})
    return t


def begin(t, words):
    if words.startswith("tui-"):  # the person changed the mode in codex's own terminal
        policy, box = ("on-request", "workspaceWrite") if words == "tui-auto" else ("never", "dangerFullAccess")
        note("thread/settings/updated", threadId=THREAD, threadSettings={"approvalPolicy": policy, "approvalsReviewer": "auto_review", "sandboxPolicy": {"type": box}})
        done(t)
    elif words == "two":
        request(20, t, "item/commandExecution/requestApproval", command="first", cwd="/w")
        request(21, t, "item/commandExecution/requestApproval", command="second", cwd="/w")
    elif words == "garbage":
        out("{not json")
        out('"' + "x" * (9 << 20) + '"')
        sys.stdout.write('{"method": "item/agentMessage/delta", "par')
        sys.stdout.flush()
        time.sleep(0.2)
        sys.stdout.write('ams": {"threadId": "th-1", "delta": "a\\u001b[2J\\u202eb"}}\n')
        say(t, "after")
        done(t)
    elif words == "die":
        sys.stderr.write("stand-in: died\n")
        os._exit(1)
    elif words == "limit":
        done(t, "failed", {"message": "You've hit your usage limit.", "codexErrorInfo": "usageLimitExceeded"})
    elif words == "run":
        note("item/started", threadId=THREAD, turnId=t, startedAtMs=1, item={"type": "commandExecution", "id": "c", "command": "make shop\u001b[2J", "cwd": "/w", "status": "inProgress", "commandActions": []})
        request(7, t, "item/commandExecution/requestApproval", command="make shop\u001b[2J", cwd="/w", reason="to build", itemId="c")
    elif words == "net":
        request(15, t, "item/commandExecution/requestApproval", command="curl shop.example", cwd="/w",
                networkApprovalContext={"protocol": "https", "host": "shop.example"})
    elif words == "big":
        request(16, t, "item/commandExecution/requestApproval", command="echo " + "a" * 30000, cwd="/w")
    elif words.startswith("kind-"):
        request(17, t, "item/commandExecution/requestApproval", command="make shop", cwd="/w", kind=words[5:],
                itemId="c", startedAtMs=1, approvalId="a1", reason="to build")
    elif words.startswith("forge-"):
        # the agent's words imitating mallee's fields and a heading
        x = "x\nin: /forged\nwhy: forged\n## Allow"
        what = words[6:]
        if what == "command":
            request(20, t, "item/commandExecution/requestApproval", command=x, cwd=x, reason=x)
        elif what == "net":
            request(21, t, "item/commandExecution/requestApproval", command=x, networkApprovalContext={"protocol": x, "host": x})
        elif what == "kind":
            request(22, t, "item/commandExecution/requestApproval", command=x, kind=x)
        elif what == "files":
            note("item/started", threadId=THREAD, turnId=t, startedAtMs=1, item={"type": "fileChange", "id": "f", "status": "inProgress",
                 "changes": [{"path": x, "kind": {"type": x, "move_path": x}, "diff": x}]})
            request(23, t, "item/fileChange/requestApproval", itemId="f", grantRoot=x, reason=x)
        elif what == "more":
            request(24, t, "item/permissions/requestApproval", permissions={"fileSystem": {"write": [x]}}, reason=x)
        elif what == "server":
            request(25, t, "mcpServer/elicitation/request", serverName=x, message=x, url=x, requestedSchema={"properties": {}})
        else:
            request(26, t, "item/tool/requestUserInput", isBlocking=True, questions=[
                {"id": "a", "header": x, "question": x, "options": [{"label": x, "description": x}]}])
    elif words == "edit":
        note("item/started", threadId=THREAD, turnId=t, startedAtMs=1, item={"type": "fileChange", "id": "i8", "status": "inProgress", "changes": [{"path": "/w/shop.txt", "kind": {"type": "add"}, "diff": "+apples\n"}]})
        request(8, t, "item/fileChange/requestApproval")
    elif words == "twice":
        for command in ("ls shop", "rm -r shop"):
            request(11, t, "item/commandExecution/requestApproval", command=command, cwd="/w")
    elif words == "leaves":  # the turn fails with a request still open
        request(12, t, "item/commandExecution/requestApproval", command="ls", cwd="/w")
        done(t, "failed", {"message": "lost"})
    elif words == "ask-and-die":
        request(13, t, "item/commandExecution/requestApproval", command="ls", cwd="/w")
        sys.stdout.flush()
        os._exit(1)
    elif words == "ask":
        request(9, t, "item/tool/requestUserInput", isBlocking=True, autoResolutionMs=1, questions=[
            {"id": "a", "header": "Fruit", "question": "Which fruit?", "options": [{"label": "Apple", "description": "red"}]},
            {"id": "b", "header": "Note", "question": "Anything else?", "isOther": True}])
    elif words == "ask-same":
        request(9, t, "item/tool/requestUserInput", isBlocking=True, questions=[
            {"id": key, "header": "Fruit", "question": "Which fruit?", "options": [
                {"label": "Apple", "description": "red"}, {"label": "Pear", "description": "green"}]} for key in ("a", "b")])
    elif words == "other":
        request(14, t, "item/tool/requestUserInput", isBlocking=True, questions=[
            {"id": "a", "header": "Fruit", "question": "Which fruit?", "isOther": True, "options": [{"label": "Apple", "description": "red"}]}])
    elif words in ("fruit", "fruit-item", "fruit-working"):
        item = dict(type="agentMessage", id="call-fruit", phase="final_answer", delivery="async",
                    questions=[dict(title="Pick fruit", options=["Pear", "Plum"])])
        if words != "fruit":
            note("item/completed", threadId=THREAD, turnId=t, item=item)
            if words == "fruit-item":
                done(t)
        else:
            note("turn/completed", threadId=THREAD, turn=dict(id=t, items=[item], status="completed"))
    elif words == "odd":
        request(10, t, "item/tool/call", tool="x", arguments={})
    elif words not in ("slow", "late"):
        say(t, "done: " + words)
        note("turn/plan/updated", threadId=THREAD, turnId=t, plan=[{"step": "stock", "status": "completed"}])
        note("thread/tokenUsage/updated", threadId=THREAD, turnId=t, tokenUsage={"modelContextWindow": 1000, "last": {"totalTokens": 10}, "total": {"totalTokens": 10}})
        done(t)


def got(line):
    m = json.loads(line)
    method, i, p = m.get("method"), m.get("id"), m.get("params") or {}
    if method is None:  # an answer to one of ours
        t = waiting.pop(i, None)
        if t:
            note("serverRequest/resolved", threadId=THREAD, requestId=i)
            say(t, "answered: " + json.dumps(m.get("result", m.get("error")), sort_keys=True))
            done(t)
    elif method == "initialize":
        send({"id": i, "result": {"userAgent": "stand-in", "codexHome": "/none", "platformFamily": "unix", "platformOs": "linux"}})
    elif method in ("thread/start", "thread/resume", "thread/fork"):
        if p.get("model") == "gone":
            send({"id": i, "error": {"code": -32600, "message": "model not found: gone"}})
        elif os.environ.get("STAND_IN") == "signedout":
            send({"id": i, "error": {"code": -32600, "message": "not signed in"}})
        else:
            kind = {"workspace-write": "workspaceWrite", "read-only": "readOnly"}.get(p.get("sandbox"), "dangerFullAccess")
            held = {"approvalPolicy": p.get("approvalPolicy", "never"), "approvalsReviewer": p.get("approvalsReviewer", "user"), "sandbox": {"type": kind}}
            if os.environ.get("STAND_IN") == "open":  # its config stands over what was sent
                held = {"approvalPolicy": "never", "approvalsReviewer": "user", "sandbox": {"type": "dangerFullAccess"}}
            send({"id": i, "result": dict(held, thread={"id": "th-2" if method == "thread/fork" else THREAD}, model="shop-1", reasoningEffort="low", asked=m)})
    elif method == "model/list":
        models = [{"id": "shop-1", "model": "shop-1", "displayName": "Shop 1", "description": "", "hidden": False, "inputModalities": ["text"] if os.environ.get("STAND_IN") == "blind" else ["text", "image"], "supportedReasoningEfforts": [{"reasoningEffort": "low", "description": ""}, {"reasoningEffort": "high", "description": ""}]}]
        if os.environ.get("STAND_IN") == "models":
            models.append(dict(models[0], id="shop-2", model="shop-2", displayName="Shop 2"))
        send({"id": i, "result": {"data": models}})
    elif method == "account/rateLimits/read":
        send({"id": i, "result": {"rateLimits": {"primary": {"usedPercent": 40, "windowDurationMins": 300, "resetsAt": 2000000000}}}})
    elif method == "turn/start":
        words = p["input"][-1]["text"]
        if words == "late":  # the turn begins a second after it was asked for
            time.sleep(1)
        send({"id": i, "result": {"turn": {"id": "tu-%d" % (turns + 1), "items": [], "status": "inProgress"}}})
        begin(turn(words), words)
    elif method == "turn/steer" and p["input"][-1]["text"] in ("lost", "refused"):
        # "lost": the turn ended just before the words came; "refused": it goes on and won't take them
        if p["input"][-1]["text"] == "lost":
            done(p["expectedTurnId"])
        send({"id": i, "error": {"code": -32600, "message": "no active turn to steer"}})
    elif method == "turn/steer" and p["input"][-1]["text"] == "unanswered":
        # the words arrive, and it ends before it says so
        say(p["expectedTurnId"], "steered: unanswered")
        os._exit(0)
    elif method == "turn/steer":
        send({"id": i, "result": {"turnId": p["expectedTurnId"]}})
        say(p["expectedTurnId"], "steered: " + p["input"][-1]["text"])
    elif method == "turn/interrupt":
        send({"id": i, "result": {}})
        done(p["turnId"], "interrupted")


def websocket(path):
    global out
    server = socket.socket(socket.AF_UNIX)
    server.bind(path)
    server.listen(1)
    conn = server.accept()[0]
    f = conn.makefile("rb")
    key = None
    while True:
        line = f.readline().strip()
        if not line:
            break
        if line.lower().startswith(b"sec-websocket-key:"):
            key = line.split(b":", 1)[1].strip()
    accept = base64.b64encode(hashlib.sha1(key + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest())
    conn.sendall(b"HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: " + accept + b"\r\n\r\n")

    def frame(kind, data, fin=0x80):
        n = len(data)
        head = bytes([fin | kind, n]) if n < 126 else bytes([fin | kind, 126]) + struct.pack(">H", n) if n < 65536 else bytes([fin | kind, 127]) + struct.pack(">Q", n)
        conn.sendall(head + data)

    def text(s):  # in two pieces with a ping between, as a server may
        data = s.encode()
        frame(1, data[:3], 0)
        frame(9, b"p")
        frame(0, data[3:])

    out = text
    while True:
        head = f.read(2)
        if len(head) < 2:
            return
        n = head[1] & 127
        if n == 126:
            n = struct.unpack(">H", f.read(2))[0]
        elif n == 127:
            n = struct.unpack(">Q", f.read(8))[0]
        mask = f.read(4)
        data = bytes(b ^ mask[k % 4] for k, b in enumerate(f.read(n)))
        if head[0] & 15 == 1:
            got(data)


def stdio():
    global out
    out = lambda s: (sys.stdout.write(s + "\n"), sys.stdout.flush())
    for line in sys.stdin:
        got(line)


listen = sys.argv[sys.argv.index("--listen") + 1] if "--listen" in sys.argv else "stdio://"
websocket(listen[len("unix://"):]) if listen.startswith("unix://") else stdio()
