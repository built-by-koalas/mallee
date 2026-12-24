#!/usr/bin/env python3
"""Stand-in ACP v1 agent for tests. Python 3, no packages.

JSON-RPC 2.0, one JSON a line, on stdio. Plays grok, opencode or agy with the
capabilities ACP-FACTS measured. On order it plays every fault of HANDOFF
"Checks that must exist".

  python3 tests/acp_stand.py --play grok|opencode|agy [--fault NAME] [--home DIR]
  grok agent --no-leader stdio     (when this file is named grok)
  opencode acp                     (when named opencode)
  agy acp                          (when named agy)

Play: --play, ACP_STAND_PLAY, or argv[0]. Fault: --fault, ACP_STAND_FAULT, or a
prompt whose text is stand:<fault>. Sessions live under --home or ACP_STAND_HOME.
Asked protocolVersion 2, it answers 1.
"""
from __future__ import annotations

import argparse
import json
import os
import sys
import threading
import time
import uuid
from pathlib import Path
from queue import Empty, Queue
from typing import Any

PLAYS = ("grok", "opencode", "agy")
FAULTS = (
    "kill-turn",
    "kill-answer",
    "kill-permission",
    "cancel-while-press",
    "two-permissions",
    "same-id-twice",
    "half-line",
    "huge-line",
    "bad-json",
    "control-chars",
    "not-signed-in",
    "too-old",
    "limit",
    "dies-on-start",
    "no-image",
    "model-gone",
)
VERSIONS = {"grok": "2.0.25", "opencode": "2.5.1", "agy": "1.6.4"}
HUGE = 20 * 1024 * 1024

# Modes and config options were not measured (ACP-FACTS). These are schema-shaped
# stand-in defaults so a client can set model, effort and mode.
MODES = {
    "grok": [("ask", "Ask"), ("plan", "Plan"), ("auto-review", "Auto-review")],
    "opencode": [
        ("build", "Build", "The default agent. Executes tools based on configured permissions."),
        ("plan", "Plan", "Read-only agent for exploring the codebase and planning work before implementation."),
    ],
    "agy": [("auto", "Auto"), ("plan", "Plan"), ("default", "Default"), ("accept-edits", "Accept edits")],
}
START_MODE = {"grok": "ask", "opencode": "build", "agy": "default"}
MODELS = {
    "grok": [("grok-4.7", "Grok 4.7"), ("Auto", "Auto")],
    "opencode": [("kimi-k3.1-pro", "Kimi K3.1 Pro"), ("shop-zero", "Shop Zero")],
    "agy": [("gemini-4-neon", "Gemini 4 Neon"), ("shop-zero", "Shop Zero")],
}
EFFORTS = [("low", "Low"), ("medium", "Medium"), ("high", "High")]
OPENCODE_EFFORTS = [("low", "Low"), ("medium", "Medium"), ("high", "High"), ("xhigh", "Xhigh"), ("default", "Default")]
START_MODEL = {"grok": "grok-4.7", "opencode": "kimi-k3.1-pro", "agy": "gemini-4-neon"}
START_EFFORT = {"grok": "high", "opencode": "default", "agy": "low"}


def opencode_policy_asks() -> bool:
    raw = os.environ.get("OPENCODE_CONFIG_CONTENT", "").strip()
    if not raw:
        return False
    try:
        doc = json.loads(raw)
    except json.JSONDecodeError:
        return False
    if not isinstance(doc, dict):
        return False
    policies = doc.get("policies")
    if not isinstance(policies, list):
        return False
    return any(
        isinstance(p, dict)
        and p.get("action") == "experimental.tool.auto"
        and p.get("effect") == "deny"
        for p in policies
    )


def play_of(argv0: str, flag: str | None) -> str:
    if flag:
        return flag
    env = os.environ.get("ACP_STAND_PLAY", "")
    if env:
        return env
    name = Path(argv0).name
    if name in PLAYS:
        return name
    return ""


def parse_args(argv: list[str]) -> argparse.Namespace:
    p = argparse.ArgumentParser(add_help=False)
    p.add_argument("--play", choices=PLAYS)
    p.add_argument("--fault", choices=FAULTS)
    p.add_argument("--home")
    p.add_argument("--help", action="store_true")
    p.add_argument("--version", action="store_true")
    p.add_argument("-v", action="store_true")
    known, rest = p.parse_known_args(argv)
    known.rest = rest
    return known


def wants_version(args: argparse.Namespace, rest: list[str]) -> bool:
    return bool(args.version or args.v or "--version" in rest or "-v" in rest)


def wants_help(args: argparse.Namespace, rest: list[str]) -> bool:
    return bool(args.help or "--help" in rest or "-h" in rest)


def is_acp_start(play: str, rest: list[str], argv0: str) -> bool:
    if Path(argv0).name not in PLAYS and "--play" in sys.argv:
        return True
    if play == "grok":
        return "stdio" in rest or rest[:1] == ["agent"] or not rest
    if play in ("opencode", "agy"):
        return "acp" in rest or not rest
    return True


class Wire:
    def __init__(self) -> None:
        self._out = sys.stdout.buffer
        self._lock = threading.Lock()

    def send(self, obj: dict[str, Any]) -> None:
        line = json.dumps(obj, ensure_ascii=False, separators=(",", ":")) + "\n"
        self.raw(line.encode("utf-8"))

    def raw(self, data: bytes) -> None:
        with self._lock:
            self._out.write(data)
            self._out.flush()


class Stand:
    def __init__(self, play: str, fault: str, home: Path | None) -> None:
        self.play = play
        self.fault = fault
        self.home = home
        self.wire = Wire()
        self.inbox: Queue[dict[str, Any] | None] = Queue()
        self.initialized = False
        self.signed_in = fault != "not-signed-in"
        self.sessions: dict[str, dict[str, Any]] = {}
        self.next_agent_id = 1000
        self.open_out: dict[Any, dict[str, Any]] = {}
        self.turn: dict[str, Any] | None = None
        self.log = os.environ.get("ACP_STAND_LOG")
        if home:
            home.mkdir(parents=True, exist_ok=True)
            self._load_disk()

    def version(self) -> str:
        if self.fault == "too-old":
            return "0.0.1"
        return VERSIONS[self.play]

    def image_ok(self) -> bool:
        return self.fault != "no-image"

    def audio_ok(self) -> bool:
        return self.play == "agy" and self.fault != "no-image"

    def capabilities(self) -> dict[str, Any]:
        session: dict[str, Any] = {"list": {}, "resume": {}, "close": {}}
        if self.play == "opencode":
            session.update({"delete": {}, "fork": {}, "additionalDirectories": {}})
        elif self.play == "agy":
            session.update({"load": {}, "fork": {}, "additionalDirectories": {}})
        caps: dict[str, Any] = {
            "loadSession": True,
            "promptCapabilities": {
                "image": self.image_ok(),
                "audio": self.audio_ok(),
                "embeddedContext": self.play == "opencode",
            },
            "mcpCapabilities": {"http": self.play == "opencode", "sse": False},
            "sessionCapabilities": session,
            "auth": {},
        }
        if self.play == "opencode":
            caps["_meta"] = {"opencode/child-session-updates": True}
        return caps

    def auth_methods(self) -> list[dict[str, Any]]:
        if self.play == "grok":
            return [{"id": "grok.com", "name": "Grok"}]
        if self.play == "opencode":
            return [{"id": "opencode-login", "name": "OpenCode"}]
        return [
            {"id": "oauth-personal", "name": "Google"},
            {"id": "gemini-api-key", "name": "Gemini API key"},
            {"id": "agent-platform", "name": "Agent Platform"},
        ]

    def initialize_meta(self) -> dict[str, Any]:
        if self.play == "grok":
            models = [{"modelId": "Auto", "name": "Auto"}]
            if self.signed_in:
                models = [{"modelId": i, "name": n} for i, n in MODELS["grok"]]
            return {
                "modelState": {
                    "currentModelId": "Auto" if not self.signed_in else START_MODEL["grok"],
                    "availableModels": models,
                },
                "availableCommands": [
                    {"name": "always-approve", "description": "Approve tools without asking"},
                ],
                "cancelRewind": True,
                "x.ai/session/fork": True,
            }
        if self.play == "opencode":
            return {"steering": {"supported": True}}
        return {"antigravity": {"turnUsage": True, "autoReview": True}}

    def config_options(self, sess: dict[str, Any]) -> list[dict[str, Any]]:
        model = sess["model"]
        options = [{"value": i, "name": n} for i, n in MODELS[self.play]]
        if self.fault == "model-gone" or sess.get("modelGone"):
            model = "gone-model"
        efforts = OPENCODE_EFFORTS if self.play == "opencode" else EFFORTS
        out: list[dict[str, Any]] = [
            {
                "id": "model",
                "name": "Model",
                "category": "model",
                "type": "select",
                "currentValue": model,
                "options": options,
            },
            {
                "id": "reasoning_effort" if self.play == "grok" else "effort",
                "name": "Effort",
                "category": "thought_level",
                "type": "select",
                "currentValue": sess["effort"],
                "options": [{"value": i, "name": n} for i, n in efforts],
            },
        ]
        if self.play == "opencode":
            out[1]["description"] = "Available effort levels for this model"
            out.append({
                "id": "mode",
                "name": "Session Mode",
                "category": "mode",
                "type": "select",
                "currentValue": sess["mode"],
                "options": [
                    {"value": m[0], "name": m[1], "description": m[2]}
                    for m in MODES["opencode"]
                ],
            })
        return out

    def modes(self, sess: dict[str, Any]) -> dict[str, Any]:
        return {
            "currentModeId": sess["mode"],
            "availableModes": [{"id": m[0], "name": m[1]} for m in MODES[self.play]],
        }

    def setup_result(self, sess: dict[str, Any], with_id: bool) -> dict[str, Any]:
        out: dict[str, Any] = {
            "configOptions": self.config_options(sess),
        }
        # Measured (OC-ACP-FACTS): opencode v2.5.1 returns configOptions only, no legacy modes object.
        if self.play != "opencode":
            out["modes"] = self.modes(sess)
        if with_id:
            out["sessionId"] = sess["id"]
        return out

    def _disk_dir(self) -> Path | None:
        if not self.home:
            return None
        d = self.home / "sessions"
        d.mkdir(parents=True, exist_ok=True)
        return d

    def _load_disk(self) -> None:
        d = self._disk_dir()
        if not d:
            return
        for path in d.glob("*.json"):
            try:
                sess = json.loads(path.read_text())
            except (OSError, json.JSONDecodeError):
                continue
            if isinstance(sess, dict) and "id" in sess:
                self.sessions[sess["id"]] = sess

    def _save(self, sess: dict[str, Any]) -> None:
        d = self._disk_dir()
        if not d:
            return
        path = d / f"{sess['id']}.json"
        path.write_text(json.dumps(sess, ensure_ascii=False))

    def _drop(self, sid: str) -> None:
        self.sessions.pop(sid, None)
        d = self._disk_dir()
        if d:
            path = d / f"{sid}.json"
            if path.exists():
                path.unlink()

    def note(self, line: str) -> None:
        if not self.log:
            return
        with open(self.log, "a", encoding="utf-8") as out:
            out.write(line)
            if not line.endswith("\n"):
                out.write("\n")

    def reply(self, rid: Any, result: Any) -> None:
        self.wire.send({"jsonrpc": "2.0", "id": rid, "result": result})

    def fail(self, rid: Any, code: int, message: str, data: Any = None) -> None:
        err: dict[str, Any] = {"code": code, "message": message}
        if data is not None:
            err["data"] = data
        self.wire.send({"jsonrpc": "2.0", "id": rid, "error": err})

    def notify(self, method: str, params: dict[str, Any]) -> None:
        self.wire.send({"jsonrpc": "2.0", "method": method, "params": params})

    def update(self, sid: str, update: dict[str, Any]) -> None:
        self.notify("session/update", {"sessionId": sid, "update": update})

    def ask(self, method: str, params: dict[str, Any]) -> Any:
        rid = self.next_agent_id
        self.next_agent_id += 1
        self.open_out[rid] = {"method": method, "params": params}
        self.wire.send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
        return rid

    def text_of(self, prompt: list[Any]) -> str:
        bits = []
        for block in prompt:
            if isinstance(block, dict) and block.get("type") == "text":
                bits.append(str(block.get("text", "")))
        return "".join(bits)

    def has_image(self, prompt: list[Any]) -> bool:
        return any(isinstance(b, dict) and b.get("type") == "image" for b in prompt)

    def order_of(self, text: str) -> str:
        t = text.strip()
        if t.startswith("stand:"):
            name = t.split()[0][6:]
            if name in FAULTS or name in ("ask", "hold", "plan", "tool"):
                return name
        return self.fault

    def new_session(self, cwd: str, extra: list[str] | None = None) -> dict[str, Any]:
        sid = uuid.uuid4().hex
        sess = {
            "id": sid,
            "cwd": cwd,
            "additionalDirectories": extra or [],
            "mode": START_MODE[self.play],
            "model": START_MODEL[self.play],
            "effort": START_EFFORT[self.play],
            "title": None,
            "updatedAt": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "history": [],
            "closed": False,
            "modelGone": self.fault == "model-gone",
        }
        self.sessions[sid] = sess
        self._save(sess)
        return sess

    def get_session(self, sid: Any) -> dict[str, Any] | None:
        if not isinstance(sid, str):
            return None
        sess = self.sessions.get(sid)
        if sess and not sess.get("closed"):
            return sess
        return None

    def handle_initialize(self, rid: Any, params: dict[str, Any]) -> None:
        # Measured: grok, opencode and agy each answer 1 when asked for 2.
        result = {
            "protocolVersion": 1,
            "agentCapabilities": self.capabilities(),
            "agentInfo": {"name": self.play, "version": self.version()},
            "authMethods": self.auth_methods(),
            "_meta": self.initialize_meta(),
        }
        self.reply(rid, result)
        self.initialized = True
        if self.fault == "same-id-twice":
            self.reply(rid, result)
        elif self.fault in ("half-line", "huge-line", "bad-json", "control-chars"):
            self.play_wire_fault()

    def play_wire_fault(self) -> None:
        if self.fault == "half-line":
            self.wire.raw(b'{"jsonrpc":"2.0","method":"session/update","params":')
        elif self.fault == "huge-line":
            blob = {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": "fault",
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "x" * HUGE},
                    },
                },
            }
            self.wire.raw((json.dumps(blob, separators=(",", ":")) + "\n").encode("utf-8"))
        elif self.fault == "bad-json":
            self.wire.raw(b"{not json\n")
        elif self.fault == "control-chars":
            self.wire.raw(b'{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"fault","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"\x01\x02"}}}}\n')

    def handle_authenticate(self, rid: Any, params: dict[str, Any]) -> None:
        mid = params.get("methodId")
        ids = {m["id"] for m in self.auth_methods()}
        if mid not in ids:
            self.fail(rid, -32602, "unknown authentication method")
            return
        self.signed_in = True
        self.reply(rid, {})

    def need_session(self, rid: Any, params: dict[str, Any]) -> dict[str, Any] | None:
        sid = params.get("sessionId")
        sess = self.get_session(sid) if isinstance(sid, str) else None
        if sess is None:
            self.fail(rid, -32002, "Resource not found", {"sessionId": sid})
            return None
        return sess

    def handle_new(self, rid: Any, params: dict[str, Any]) -> None:
        if not self.signed_in:
            self.fail(rid, -32000, "Authentication required")
            return
        cwd = params.get("cwd")
        if not isinstance(cwd, str) or not cwd.startswith("/"):
            self.fail(rid, -32602, "cwd must be an absolute path")
            return
        if "mcpServers" not in params:
            self.fail(rid, -32602, "mcpServers is required")
            return
        extra = params.get("additionalDirectories") or []
        sess = self.new_session(cwd, extra if isinstance(extra, list) else [])
        self.reply(rid, self.setup_result(sess, True))
        self.update(sess["id"], {
            "sessionUpdate": "available_commands_update",
            "availableCommands": (
                [{"name": "always-approve", "description": "Approve tools without asking"}]
                if self.play == "grok" else []
            ),
        })

    def handle_load(self, rid: Any, params: dict[str, Any]) -> None:
        sid = params.get("sessionId")
        sess = self.sessions.get(sid) if isinstance(sid, str) else None
        if sess is None:
            self.fail(rid, -32002, "Resource not found", {"sessionId": sid})
            return
        cwd = params.get("cwd")
        if cwd and cwd != sess["cwd"]:
            self.fail(rid, -32602, "cwd does not match the session")
            return
        sess["closed"] = False
        self._save(sess)
        for item in sess.get("history", []):
            kind = "user_message_chunk" if item.get("role") == "user" else "agent_message_chunk"
            self.update(sess["id"], {
                "sessionUpdate": kind,
                "content": {"type": "text", "text": item.get("text", "")},
                "messageId": item.get("messageId"),
            })
        self.reply(rid, self.setup_result(sess, False))

    def handle_resume(self, rid: Any, params: dict[str, Any]) -> None:
        sid = params.get("sessionId")
        sess = self.sessions.get(sid) if isinstance(sid, str) else None
        if sess is None:
            self.fail(rid, -32002, "Resource not found", {"sessionId": sid})
            return
        cwd = params.get("cwd")
        if cwd and cwd != sess["cwd"]:
            self.fail(rid, -32602, "cwd does not match the session")
            return
        sess["closed"] = False
        self._save(sess)
        self.reply(rid, self.setup_result(sess, False))

    def handle_list(self, rid: Any, params: dict[str, Any]) -> None:
        cwd = params.get("cwd")
        rows = []
        for sess in self.sessions.values():
            if cwd and sess.get("cwd") != cwd:
                continue
            rows.append({
                "sessionId": sess["id"],
                "cwd": sess["cwd"],
                "title": sess.get("title"),
                "updatedAt": sess.get("updatedAt"),
            })
        self.reply(rid, {"sessions": rows})

    def handle_close(self, rid: Any, params: dict[str, Any]) -> None:
        sess = self.need_session(rid, params)
        if not sess:
            return
        if self.turn and self.turn["sessionId"] == sess["id"]:
            self.turn["cancelled"] = True
        sess["closed"] = True
        self._save(sess)
        self.reply(rid, {})

    def handle_delete(self, rid: Any, params: dict[str, Any]) -> None:
        if self.play != "opencode":
            self.fail(rid, -32601, "Method not found")
            return
        sid = params.get("sessionId")
        if not isinstance(sid, str) or sid not in self.sessions:
            self.fail(rid, -32002, "Resource not found", {"sessionId": sid})
            return
        self._drop(sid)
        self.reply(rid, {})

    def handle_fork(self, rid: Any, params: dict[str, Any], grok_ext: bool) -> None:
        if grok_ext:
            if self.play != "grok":
                self.fail(rid, -32601, "Method not found")
                return
        elif self.play == "grok":
            self.fail(rid, -32601, "Method not found")
            return
        sid = params.get("sessionId")
        src = self.sessions.get(sid) if isinstance(sid, str) else None
        if src is None:
            self.fail(rid, -32002, "Resource not found", {"sessionId": sid})
            return
        cwd = params.get("cwd") or src["cwd"]
        child = self.new_session(cwd, list(src.get("additionalDirectories") or []))
        child["history"] = list(src.get("history") or [])
        child["mode"] = src["mode"]
        child["model"] = src["model"]
        child["effort"] = src["effort"]
        self._save(child)
        self.reply(rid, self.setup_result(child, True))

    def set_value(self, params: dict[str, Any]) -> str | None:
        if "value" not in params:
            return None
        value = params["value"]
        if isinstance(value, dict) and "value" in value:
            value = value["value"]
        if isinstance(value, str):
            return value
        return None

    def handle_set_config(self, rid: Any, params: dict[str, Any]) -> None:
        sess = self.need_session(rid, params)
        if not sess:
            return
        cid = params.get("configId")
        value = self.set_value(params)
        if cid == "model":
            allowed = {i for i, _ in MODELS[self.play]}
            if value not in allowed:
                self.fail(rid, -32602, "model gone")
                return
            sess["model"] = value
            sess["modelGone"] = False
        elif cid in ("effort", "reasoning_effort"):
            efforts = OPENCODE_EFFORTS if self.play == "opencode" else EFFORTS
            allowed = {i for i, _ in efforts}
            if value not in allowed:
                self.fail(rid, -32602, "unknown effort")
                return
            sess["effort"] = value
        elif cid == "mode" and self.play == "opencode":
            allowed = {m[0] for m in MODES["opencode"]}
            if value not in allowed:
                self.fail(rid, -32602, "unknown mode")
                return
            sess["mode"] = value
        else:
            self.fail(rid, -32602, "unknown config option")
            return
        self._save(sess)
        result = {"configOptions": self.config_options(sess)}
        self.update(sess["id"], {
            "sessionUpdate": "config_option_update",
            "configOptions": result["configOptions"],
        })
        self.reply(rid, result)

    def handle_set_mode(self, rid: Any, params: dict[str, Any]) -> None:
        sess = self.need_session(rid, params)
        if not sess:
            return
        mode = params.get("modeId")
        allowed = {m[0] for m in MODES[self.play]}
        if mode not in allowed:
            self.fail(rid, -32602, "unknown mode")
            return
        sess["mode"] = mode
        self._save(sess)
        if self.play == "opencode":
            self.update(sess["id"], {
                "sessionUpdate": "config_option_update",
                "configOptions": self.config_options(sess),
            })
        else:
            self.update(sess["id"], {"sessionUpdate": "current_mode_update", "currentModeId": mode})
        self.reply(rid, {})

    def permission_params(self, sid: str, n: int) -> dict[str, Any]:
        if self.play == "opencode":
            sess = self.sessions.get(sid) or {}
            cwd = sess.get("cwd", "/")
            opts: list[dict[str, str]] = [
                {"optionId": "once", "kind": "allow_once", "name": "Allow once"},
            ]
            if not opencode_policy_asks():
                opts.append({"optionId": "always", "kind": "allow_always", "name": "Always allow"})
            opts.append({"optionId": "reject", "kind": "reject_once", "name": "Reject"})
            return {
                "sessionId": sid,
                "toolCall": {
                    "toolCallId": f"call-{n}",
                    "name": "shell",
                    "title": f"echo stand-{n}",
                    "kind": "execute",
                    "status": "pending",
                    "locations": [{"path": cwd}],
                    "rawInput": {"command": f"echo stand-{n}", "cwd": cwd},
                },
                "options": opts,
            }
        return {
            "sessionId": sid,
            "toolCall": {
                "toolCallId": f"call-{n}",
                "title": f"Run echo stand-{n}",
                "kind": "execute",
                "status": "pending",
                "rawInput": {"command": f"echo stand-{n}"},
            },
            "options": [
                {"optionId": "allow-once", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "allow-always", "name": "Allow always", "kind": "allow_always"},
                {"optionId": "reject-once", "name": "Reject once", "kind": "reject_once"},
                {"optionId": "reject-always", "name": "Reject always", "kind": "reject_always"},
            ],
        }

    def finish_turn(self, reason: str) -> None:
        turn = self.turn
        if not turn:
            return
        result: dict[str, Any] = {"stopReason": reason}
        if self.play == "opencode":
            result["usage"] = {"inputTokens": 10, "outputTokens": 2, "totalTokens": 12}
            result["_meta"] = {}
        self.reply(turn["id"], result)
        self.turn = None

    def die(self) -> None:
        os._exit(1)

    def run_turn(self, rid: Any, sess: dict[str, Any], prompt: list[Any]) -> None:
        text = self.text_of(prompt)
        order = self.order_of(text)
        sid = sess["id"]
        self.turn = {
            "id": rid,
            "sessionId": sid,
            "cancelled": False,
            "order": order,
            "waiting": {},
        }
        user_id = uuid.uuid4().hex
        agent_id = uuid.uuid4().hex
        sess["history"].append({"role": "user", "text": text, "messageId": user_id})
        sess["updatedAt"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
        self._save(sess)

        if order == "kill-turn":
            self.update(sid, {
                "sessionUpdate": "agent_thought_chunk",
                "content": {"type": "text", "text": "working"},
                "messageId": agent_id,
            })
            self.die()

        if self.has_image(prompt) and not self.image_ok():
            self.fail(rid, -32602, "image is not supported")
            self.turn = None
            return

        if order == "limit":
            self.update(sid, {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "limit reached"},
                "messageId": agent_id,
            })
            self.fail(rid, -32003, "limit reached")
            self.turn = None
            return

        if order == "model-gone" or sess.get("modelGone"):
            self.fail(rid, -32602, "model gone")
            self.turn = None
            return

        if order == "plan":
            self.update(sid, {
                "sessionUpdate": "plan",
                "entries": [
                    {"content": "Read the folder", "priority": "high", "status": "in_progress"},
                    {"content": "Say what is there", "priority": "medium", "status": "pending"},
                ],
            })

        need_ask = order in ("ask", "kill-permission", "cancel-while-press", "two-permissions", "same-id-twice")
        if order == "tool" or need_ask:
            self.update(sid, {
                "sessionUpdate": "tool_call",
                "toolCallId": "call-1",
                "title": "Run echo stand-1",
                "kind": "execute",
                "status": "pending",
                "rawInput": {"command": "echo stand-1"},
            })

        if need_ask:
            if order == "same-id-twice":
                params = self.permission_params(sid, 1)
                self.wire.send({
                    "jsonrpc": "2.0",
                    "id": 1000,
                    "method": "session/request_permission",
                    "params": params,
                })
                self.wire.send({
                    "jsonrpc": "2.0",
                    "id": 1000,
                    "method": "session/request_permission",
                    "params": params,
                })
                self.turn["waiting"][1000] = True
                self.next_agent_id = 1001
            elif order == "two-permissions":
                a = self.ask("session/request_permission", self.permission_params(sid, 1))
                b = self.ask("session/request_permission", self.permission_params(sid, 2))
                self.turn["waiting"][a] = True
                self.turn["waiting"][b] = True
            else:
                a = self.ask("session/request_permission", self.permission_params(sid, 1))
                self.turn["waiting"][a] = True
            if order == "kill-permission":
                self.die()
            self.wait_permissions()
            if self.turn and self.turn.get("rejected") and self.play == "opencode":
                self.update(sid, {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "call-1",
                    "status": "failed",
                    "kind": "execute",
                    "title": "echo stand-1",
                    "rawInput": {"command": "echo stand-1", "cwd": sess["cwd"]},
                    "content": [{"type": "content", "content": {"type": "text", "text": "The user declined this tool call"}}],
                    "rawOutput": {"metadata": {}, "error": "The user declined this tool call"},
                })
                self.update(sid, {
                    "sessionUpdate": "usage_update",
                    "used": 12,
                    "size": 128000,
                    "cost": {"amount": 0.0, "currency": "USD"},
                })
                self.finish_turn("cancelled")
                return
            if self.turn and self.turn["cancelled"]:
                self.finish_turn("cancelled")
                return

        if order == "hold":
            self.update(sid, {
                "sessionUpdate": "agent_thought_chunk",
                "content": {"type": "text", "text": "holding"},
                "messageId": agent_id,
            })
            self.wait_until_cancelled()
            if self.turn and self.turn["cancelled"]:
                self.finish_turn("cancelled")
                return

        words = text if text and not text.startswith("stand:") else f"{self.play} stand-in"
        if self.has_image(prompt):
            words = (words + " saw a picture").strip()
        if order == "kill-answer":
            self.update(sid, {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": words[: max(1, len(words) // 2)]},
                "messageId": agent_id,
            })
            self.die()

        self.update(sid, {
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": words},
            "messageId": agent_id,
        })
        self.update(sid, {
            "sessionUpdate": "usage_update",
            "used": 12,
            "size": 128000,
            "cost": {"amount": 0.0, "currency": "USD"},
        })
        sess["history"].append({"role": "agent", "text": words, "messageId": agent_id})
        self._save(sess)
        if self.turn and self.turn["cancelled"]:
            self.finish_turn("cancelled")
            return
        self.finish_turn("end_turn")

    def wait_permissions(self) -> None:
        while self.turn and self.turn["waiting"] and not self.turn["cancelled"]:
            self.pump(timeout=0.05)
        if self.turn and self.turn["cancelled"]:
            # Client must answer every open permission with cancelled; keep reading.
            deadline = time.time() + 2
            while self.turn and self.turn["waiting"] and time.time() < deadline:
                self.pump(timeout=0.05)

    def wait_until_cancelled(self) -> None:
        while self.turn and not self.turn["cancelled"]:
            self.pump(timeout=0.05)

    def handle_prompt(self, rid: Any, params: dict[str, Any]) -> None:
        if self.turn:
            self.fail(rid, -32600, "a turn is already running")
            return
        sess = self.need_session(rid, params)
        if not sess:
            return
        prompt = params.get("prompt")
        if not isinstance(prompt, list):
            self.fail(rid, -32602, "prompt is required")
            return
        self.run_turn(rid, sess, prompt)

    def handle_cancel(self, params: dict[str, Any]) -> None:
        if self.turn and params.get("sessionId") == self.turn["sessionId"]:
            self.turn["cancelled"] = True

    def handle_client_response(self, msg: dict[str, Any]) -> None:
        rid = msg.get("id")
        if self.turn and rid in self.turn["waiting"]:
            outcome = msg.get("result", {}).get("outcome", {})
            if outcome.get("outcome") == "selected" and outcome.get("optionId") in ("reject", "reject-once", "reject-always"):
                self.turn["rejected"] = True
            self.turn["waiting"].pop(rid, None)
            self.open_out.pop(rid, None)
            return
        self.open_out.pop(rid, None)

    def dispatch(self, msg: dict[str, Any]) -> None:
        if "method" not in msg and "id" in msg:
            self.handle_client_response(msg)
            return
        method = msg.get("method")
        params = msg.get("params") if isinstance(msg.get("params"), dict) else {}
        rid = msg.get("id")
        notification = "id" not in msg
        if method == "session/cancel":
            self.handle_cancel(params)
            return
        if method == "$/cancel_request":
            return
        if notification:
            return
        if method == "initialize":
            self.handle_initialize(rid, params)
            return
        if not self.initialized:
            self.fail(rid, -32600, "initialize first")
            return
        if method == "authenticate":
            self.handle_authenticate(rid, params)
        elif method == "session/new":
            self.handle_new(rid, params)
        elif method == "session/load":
            self.handle_load(rid, params)
        elif method == "session/resume":
            self.handle_resume(rid, params)
        elif method == "session/list":
            self.handle_list(rid, params)
        elif method == "session/close":
            self.handle_close(rid, params)
        elif method == "session/delete":
            self.handle_delete(rid, params)
        elif method == "session/fork":
            self.handle_fork(rid, params, False)
        elif method == "x.ai/session/fork":
            self.handle_fork(rid, params, True)
        elif method == "session/set_config_option":
            self.handle_set_config(rid, params)
        elif method == "session/set_mode":
            self.handle_set_mode(rid, params)
        elif method == "session/prompt":
            self.handle_prompt(rid, params)
        elif method == "session/update":
            self.fail(rid, -32601, "Method not found")
        else:
            self.fail(rid, -32601, "Method not found")

    def pump(self, timeout: float | None = None) -> bool:
        try:
            msg = self.inbox.get(timeout=timeout)
        except Empty:
            return False
        if msg is None:
            return False
        self.dispatch(msg)
        return True

    def reader(self) -> None:
        buf = sys.stdin.buffer
        while True:
            line = buf.readline()
            if not line:
                self.inbox.put(None)
                return
            self.note(line.decode("utf-8", "replace"))
            try:
                msg = json.loads(line)
            except json.JSONDecodeError:
                self.wire.send({
                    "jsonrpc": "2.0",
                    "id": None,
                    "error": {"code": -32700, "message": "Parse error"},
                })
                continue
            if not isinstance(msg, dict):
                self.wire.send({
                    "jsonrpc": "2.0",
                    "id": None,
                    "error": {"code": -32600, "message": "Invalid request"},
                })
                continue
            self.inbox.put(msg)

    def serve(self) -> None:
        t = threading.Thread(target=self.reader, daemon=True)
        t.start()
        while True:
            msg = self.inbox.get()
            if msg is None:
                return
            self.dispatch(msg)


def main(argv: list[str] | None = None) -> int:
    argv = list(sys.argv[1:] if argv is None else argv)
    args = parse_args(argv)
    rest = args.rest
    play = play_of(sys.argv[0], args.play)
    if wants_help(args, rest):
        sys.stdout.write(__doc__ or "")
        return 0
    if not play or play not in PLAYS:
        sys.stderr.write("acp_stand: say --play grok, opencode or agy\n")
        return 2
    fault = args.fault or os.environ.get("ACP_STAND_FAULT", "")
    if fault and fault not in FAULTS:
        sys.stderr.write(f"acp_stand: unknown fault {fault}\n")
        return 2
    if wants_version(args, rest):
        ver = "0.0.1" if fault == "too-old" else VERSIONS[play]
        sys.stdout.write(ver + "\n")
        return 0
    if Path(sys.argv[0]).name in PLAYS and not is_acp_start(play, rest, sys.argv[0]):
        sys.stderr.write("acp_stand: start as the agent's ACP line\n")
        return 2
    if fault == "dies-on-start":
        return 1
    home_s = args.home or os.environ.get("ACP_STAND_HOME")
    home = Path(home_s) if home_s else None
    Stand(play, fault, home).serve()
    return 0


if __name__ == "__main__":
    sys.exit(main())
