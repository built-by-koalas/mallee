#!/usr/bin/env python3
"""The ACP v1 stand-in: real schema shapes, grok / opencode / agy capabilities, and every HANDOFF fault.
Run: python3 tests/acp_stand_test.py"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent
STAND = ROOT / "acp_stand.py"
PYTHON = sys.executable


class Client:
    def __init__(
        self,
        play: str = "grok",
        fault: str = "",
        home: str | None = None,
        extra: list[str] | None = None,
        env_extra: dict[str, str] | None = None,
    ) -> None:
        cmd = [PYTHON, str(STAND), "--play", play]
        if fault:
            cmd += ["--fault", fault]
        if home:
            cmd += ["--home", home]
        if extra:
            cmd += extra
        env = os.environ.copy()
        env.pop("ACP_STAND_PLAY", None)
        env.pop("ACP_STAND_FAULT", None)
        env.pop("OPENCODE_CONFIG_CONTENT", None)
        if env_extra:
            env.update(env_extra)
        self.proc = subprocess.Popen(
            cmd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=env,
        )
        self.nid = 0
        self.buf = b""

    def close(self) -> None:
        if self.proc.stdin:
            try:
                self.proc.stdin.close()
            except OSError:
                pass
        if self.proc.poll() is None:
            self.proc.kill()
            self.proc.wait(timeout=5)
        for pipe in (self.proc.stdout, self.proc.stderr):
            if pipe:
                pipe.close()

    def send(self, obj: dict) -> None:
        assert self.proc.stdin
        self.proc.stdin.write((json.dumps(obj) + "\n").encode())
        self.proc.stdin.flush()

    def request(self, method: str, params: dict | None = None) -> int:
        self.nid += 1
        msg: dict = {"jsonrpc": "2.0", "id": self.nid, "method": method}
        if params is not None:
            msg["params"] = params
        self.send(msg)
        return self.nid

    def notify(self, method: str, params: dict) -> None:
        self.send({"jsonrpc": "2.0", "method": method, "params": params})

    def read_raw(self, n: int, timeout: float = 5) -> bytes:
        assert self.proc.stdout
        end = time.time() + timeout
        fd = self.proc.stdout.fileno()
        out = self.buf
        self.buf = b""
        os.set_blocking(fd, False)
        try:
            while len(out) < n and time.time() < end:
                try:
                    chunk = os.read(fd, n - len(out))
                except BlockingIOError:
                    time.sleep(0.01)
                    continue
                if not chunk:
                    break
                out += chunk
        finally:
            os.set_blocking(fd, True)
        return out

    def read_msg(self, timeout: float = 5) -> dict:
        assert self.proc.stdout
        end = time.time() + timeout
        fd = self.proc.stdout.fileno()
        os.set_blocking(fd, False)
        try:
            while b"\n" not in self.buf:
                if time.time() > end:
                    raise TimeoutError(f"no line: {self.buf!r}")
                try:
                    chunk = os.read(fd, 65536)
                except BlockingIOError:
                    time.sleep(0.01)
                    continue
                if not chunk:
                    raise EOFError(f"eof: {self.buf!r}")
                self.buf += chunk
        finally:
            os.set_blocking(fd, True)
        line, self.buf = self.buf.split(b"\n", 1)
        return json.loads(line)

    def read_until(self, pred, timeout: float = 5) -> tuple[list[dict], dict]:
        seen: list[dict] = []
        end = time.time() + timeout
        while time.time() < end:
            msg = self.read_msg(timeout=max(0.1, end - time.time()))
            seen.append(msg)
            if pred(msg):
                return seen, msg
        raise TimeoutError(seen)

    def initialize(self, version: int = 1) -> dict:
        rid = self.request("initialize", {
            "protocolVersion": version,
            "clientCapabilities": {
                "fs": {"readTextFile": False, "writeTextFile": False},
                "terminal": False,
            },
            "clientInfo": {"name": "test", "version": "0"},
        })
        seen, msg = self.read_until(lambda m: m.get("id") == rid)
        self.init_seen = seen
        return msg

    def new_session(self, cwd: str) -> dict:
        rid = self.request("session/new", {"cwd": cwd, "mcpServers": []})
        _, msg = self.read_until(lambda m: m.get("id") == rid)
        return msg

    def prompt(self, sid: str, text: str, extra: list | None = None) -> int:
        blocks = [{"type": "text", "text": text}]
        if extra:
            blocks.extend(extra)
        return self.request("session/prompt", {"sessionId": sid, "prompt": blocks})


class StandTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.cwd = str(Path(self.tmp.name).resolve())
        self.clients: list[Client] = []

    def tearDown(self) -> None:
        for c in self.clients:
            c.close()
        self.tmp.cleanup()

    def client(self, **kw) -> Client:
        kw.setdefault("home", self.tmp.name)
        c = Client(**kw)
        self.clients.append(c)
        return c

    def ready(self, play: str = "grok", fault: str = "") -> tuple[Client, str]:
        c = self.client(play=play, fault=fault)
        init = c.initialize()
        self.assertEqual(init["result"]["protocolVersion"], 1)
        created = c.new_session(self.cwd)
        self.assertIn("sessionId", created["result"])
        return c, created["result"]["sessionId"]

    def test_help_and_version(self) -> None:
        out = subprocess.check_output([PYTHON, str(STAND), "--play", "grok", "--version"], text=True)
        self.assertEqual(out.strip(), "2.0.25")
        old = subprocess.check_output(
            [PYTHON, str(STAND), "--play", "agy", "--fault", "too-old", "--version"], text=True
        )
        self.assertEqual(old.strip(), "0.0.1")

    def test_asked_v2_answers_1(self) -> None:
        for play in ("grok", "opencode", "agy"):
            c = self.client(play=play)
            msg = c.initialize(2)
            self.assertEqual(msg["result"]["protocolVersion"], 1, play)

    def test_grok_capabilities(self) -> None:
        c = self.client(play="grok")
        cap = c.initialize()["result"]
        ac = cap["agentCapabilities"]
        self.assertTrue(ac["loadSession"])
        self.assertEqual(set(ac["sessionCapabilities"]), {"list", "resume", "close"})
        self.assertNotIn("fork", ac["sessionCapabilities"])
        self.assertTrue(ac["promptCapabilities"]["image"])
        self.assertFalse(ac["promptCapabilities"]["audio"])
        self.assertEqual(cap["authMethods"][0]["id"], "grok.com")
        self.assertIn("always-approve", json.dumps(cap["_meta"]))
        self.assertEqual(cap["agentInfo"]["version"], "2.0.25")

    def test_opencode_capabilities(self) -> None:
        c = self.client(play="opencode")
        cap = c.initialize()["result"]["agentCapabilities"]
        self.assertEqual(
            set(cap["sessionCapabilities"]),
            {"list", "resume", "close", "delete", "fork", "additionalDirectories"},
        )
        self.assertTrue(cap["promptCapabilities"]["image"])
        self.assertFalse(cap["promptCapabilities"]["audio"])

    def test_agy_capabilities(self) -> None:
        c = self.client(play="agy")
        init = c.initialize()["result"]
        cap = init["agentCapabilities"]
        self.assertEqual(
            set(cap["sessionCapabilities"]),
            {"list", "resume", "close", "load", "fork", "additionalDirectories"},
        )
        self.assertTrue(cap["promptCapabilities"]["image"])
        self.assertTrue(cap["promptCapabilities"]["audio"])
        ids = [m["id"] for m in init["authMethods"]]
        self.assertEqual(ids, ["oauth-personal", "gemini-api-key", "agent-platform"])

    def test_happy_turn_words_plan_usage(self) -> None:
        c, sid = self.ready("grok")
        rid = c.prompt(sid, "stand:plan")
        seen, end = c.read_until(lambda m: m.get("id") == rid)
        kinds = [m["params"]["update"]["sessionUpdate"] for m in seen if m.get("method") == "session/update"]
        self.assertIn("plan", kinds)
        self.assertIn("agent_message_chunk", kinds)
        self.assertIn("usage_update", kinds)
        self.assertEqual(end["result"]["stopReason"], "end_turn")
        words = [
            m["params"]["update"]["content"]["text"]
            for m in seen
            if m.get("method") == "session/update"
            and m["params"]["update"].get("sessionUpdate") == "agent_message_chunk"
        ]
        self.assertTrue(any("stand-in" in w for w in words))

    def test_session_new_has_modes_and_config(self) -> None:
        c = self.client(play="grok")
        c.initialize()
        created = c.new_session(self.cwd)
        result = created["result"]
        self.assertEqual(result["modes"]["currentModeId"], "ask")
        ids = [o["id"] for o in result["configOptions"]]
        self.assertIn("model", ids)
        self.assertIn("reasoning_effort", ids)
        self.assertEqual(result["configOptions"][0]["category"], "model")

    def test_set_config_schema_shape(self) -> None:
        c, sid = self.ready("opencode")
        rid = c.request("session/set_config_option", {
            "sessionId": sid, "configId": "model", "value": "shop-zero",
        })
        _, msg = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(msg["result"]["configOptions"][0]["currentValue"], "shop-zero")

    def test_set_mode(self) -> None:
        c, sid = self.ready("agy")
        rid = c.request("session/set_mode", {"sessionId": sid, "modeId": "plan"})
        seen, msg = c.read_until(lambda m: m.get("id") == rid)
        self.assertIn("result", msg)
        kinds = [m["params"]["update"]["sessionUpdate"] for m in seen if m.get("method") == "session/update"]
        self.assertIn("current_mode_update", kinds)

    def test_permission_allow(self) -> None:
        c, sid = self.ready()
        rid = c.prompt(sid, "stand:ask")
        _, ask = c.read_until(lambda m: m.get("method") == "session/request_permission")
        self.assertEqual(ask["params"]["options"][0]["kind"], "allow_once")
        self.assertIn("toolCall", ask["params"])
        c.send({"jsonrpc": "2.0", "id": ask["id"], "result": {"outcome": {"outcome": "selected", "optionId": "allow-once"}}})
        _, end = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(end["result"]["stopReason"], "end_turn")

    def test_cancel_turn(self) -> None:
        c, sid = self.ready()
        rid = c.prompt(sid, "stand:hold")
        c.read_until(lambda m: m.get("method") == "session/update")
        c.notify("session/cancel", {"sessionId": sid})
        _, end = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(end["result"]["stopReason"], "cancelled")

    def test_cancel_permission(self) -> None:
        c, sid = self.ready()
        rid = c.prompt(sid, "stand:ask")
        _, ask = c.read_until(lambda m: m.get("method") == "session/request_permission")
        c.notify("session/cancel", {"sessionId": sid})
        c.send({"jsonrpc": "2.0", "id": ask["id"], "result": {"outcome": {"outcome": "cancelled"}}})
        _, end = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(end["result"]["stopReason"], "cancelled")

    def test_two_permissions(self) -> None:
        c, sid = self.ready(fault="two-permissions")
        rid = c.prompt(sid, "hello")
        asks = []
        end = time.time() + 5
        while len(asks) < 2 and time.time() < end:
            msg = c.read_msg()
            if msg.get("method") == "session/request_permission":
                asks.append(msg)
        self.assertEqual(len(asks), 2)
        self.assertNotEqual(asks[0]["id"], asks[1]["id"])
        for ask in asks:
            c.send({"jsonrpc": "2.0", "id": ask["id"], "result": {"outcome": {"outcome": "selected", "optionId": "reject-once"}}})
        _, done = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(done["result"]["stopReason"], "end_turn")

    def test_same_id_twice(self) -> None:
        c = self.client(fault="same-id-twice")
        rid = c.request("initialize", {"protocolVersion": 1, "clientCapabilities": {}})
        first = c.read_msg()
        second = c.read_msg()
        self.assertEqual(first["id"], rid)
        self.assertEqual(second["id"], rid)

    def test_half_line(self) -> None:
        c = self.client(fault="half-line")
        c.initialize()
        raw = c.read_raw(20, timeout=3)
        self.assertTrue(raw)
        self.assertNotIn(b"\n", raw)
        self.assertTrue(raw.startswith(b"{"))

    def test_huge_line(self) -> None:
        c = self.client(fault="huge-line")
        c.initialize()
        assert c.proc.stdout
        buf = c.buf
        c.buf = b""
        end = time.time() + 15
        fd = c.proc.stdout.fileno()
        os.set_blocking(fd, False)
        try:
            while b"\n" not in buf and time.time() < end:
                try:
                    chunk = os.read(fd, 1024 * 1024)
                except BlockingIOError:
                    time.sleep(0.01)
                    continue
                if not chunk:
                    break
                buf += chunk
        finally:
            os.set_blocking(fd, True)
        self.assertIn(b"\n", buf)
        line = buf.split(b"\n", 1)[0]
        self.assertGreaterEqual(len(line), 20 * 1024 * 1024)

    def test_bad_json(self) -> None:
        c = self.client(fault="bad-json")
        c.initialize()
        raw = c.read_raw(20, timeout=3)
        self.assertIn(b"{not json", raw)

    def test_control_chars(self) -> None:
        c = self.client(fault="control-chars")
        c.initialize()
        raw = c.read_raw(200, timeout=3)
        self.assertIn(b"\x01", raw)

    def test_not_signed_in(self) -> None:
        c = self.client(fault="not-signed-in")
        c.initialize()
        msg = c.new_session(self.cwd)
        self.assertEqual(msg["error"]["code"], -32000)

    def test_too_old_initialize(self) -> None:
        c = self.client(play="opencode", fault="too-old")
        msg = c.initialize()
        self.assertEqual(msg["result"]["agentInfo"]["version"], "0.0.1")

    def test_limit(self) -> None:
        c, sid = self.ready(fault="limit")
        rid = c.prompt(sid, "hello")
        _, end = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(end["error"]["message"], "limit reached")

    def test_dies_on_start(self) -> None:
        proc = subprocess.run(
            [PYTHON, str(STAND), "--play", "grok", "--fault", "dies-on-start"],
            input=b"",
            capture_output=True,
            timeout=5,
        )
        self.assertNotEqual(proc.returncode, 0)

    def test_kill_turn(self) -> None:
        c, sid = self.ready(fault="kill-turn")
        c.prompt(sid, "hello")
        c.proc.wait(timeout=5)
        self.assertIsNotNone(c.proc.returncode)

    def test_kill_answer(self) -> None:
        c, sid = self.ready(fault="kill-answer")
        c.prompt(sid, "hello there")
        c.read_until(lambda m: m.get("method") == "session/update" and m["params"]["update"].get("sessionUpdate") == "agent_message_chunk")
        c.proc.wait(timeout=5)
        self.assertIsNotNone(c.proc.returncode)

    def test_kill_permission(self) -> None:
        c, sid = self.ready(fault="kill-permission")
        c.prompt(sid, "hello")
        c.read_until(lambda m: m.get("method") == "session/request_permission")
        c.proc.wait(timeout=5)
        self.assertIsNotNone(c.proc.returncode)

    def test_cancel_while_press(self) -> None:
        c, sid = self.ready(fault="cancel-while-press")
        rid = c.prompt(sid, "hello")
        _, ask = c.read_until(lambda m: m.get("method") == "session/request_permission")
        c.notify("session/cancel", {"sessionId": sid})
        c.send({"jsonrpc": "2.0", "id": ask["id"], "result": {"outcome": {"outcome": "cancelled"}}})
        _, end = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(end["result"]["stopReason"], "cancelled")

    def test_no_image(self) -> None:
        c = self.client(fault="no-image")
        init = c.initialize()
        self.assertFalse(init["result"]["agentCapabilities"]["promptCapabilities"]["image"])
        created = c.new_session(self.cwd)
        sid = created["result"]["sessionId"]
        rid = c.prompt(sid, "look", extra=[{"type": "image", "data": "aaaa", "mimeType": "image/png"}])
        _, end = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(end["error"]["code"], -32602)

    def test_image_when_offered(self) -> None:
        c, sid = self.ready("agy")
        rid = c.prompt(sid, "look", extra=[{"type": "image", "data": "aaaa", "mimeType": "image/png"}])
        seen, end = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(end["result"]["stopReason"], "end_turn")
        words = json.dumps(seen)
        self.assertIn("picture", words)

    def test_model_gone(self) -> None:
        c = self.client(fault="model-gone")
        c.initialize()
        created = c.new_session(self.cwd)
        model = created["result"]["configOptions"][0]
        values = [o["value"] for o in model["options"]]
        self.assertNotIn(model["currentValue"], values)
        sid = created["result"]["sessionId"]
        rid = c.request("session/set_config_option", {
            "sessionId": sid, "configId": "model", "value": "no-such",
        })
        _, msg = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(msg["error"]["message"], "model gone")

    def test_resume_after_restart(self) -> None:
        home = self.tmp.name
        c = self.client(play="grok", home=home)
        c.initialize()
        created = c.new_session(self.cwd)
        sid = created["result"]["sessionId"]
        rid = c.prompt(sid, "remember this")
        c.read_until(lambda m: m.get("id") == rid)
        c.close()
        self.clients.remove(c)
        c2 = self.client(play="grok", home=home)
        c2.initialize()
        rid = c2.request("session/resume", {"sessionId": sid, "cwd": self.cwd, "mcpServers": []})
        _, msg = c2.read_until(lambda m: m.get("id") == rid)
        self.assertIn("result", msg)
        listed = c2.request("session/list", {})
        _, listing = c2.read_until(lambda m: m.get("id") == listed)
        ids = [s["sessionId"] for s in listing["result"]["sessions"]]
        self.assertIn(sid, ids)

    def test_load_replays(self) -> None:
        c, sid = self.ready()
        rid = c.prompt(sid, "remember this")
        c.read_until(lambda m: m.get("id") == rid)
        load = c.request("session/load", {"sessionId": sid, "cwd": self.cwd, "mcpServers": []})
        seen, msg = c.read_until(lambda m: m.get("id") == load)
        self.assertIn("result", msg)
        texts = json.dumps(seen)
        self.assertIn("remember this", texts)

    def test_grok_fork_only_extension(self) -> None:
        c, sid = self.ready("grok")
        rid = c.request("session/fork", {"sessionId": sid, "cwd": self.cwd})
        _, msg = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(msg["error"]["code"], -32601)
        rid = c.request("x.ai/session/fork", {"sessionId": sid, "cwd": self.cwd})
        _, msg = c.read_until(lambda m: m.get("id") == rid)
        self.assertIn("sessionId", msg["result"])
        self.assertNotEqual(msg["result"]["sessionId"], sid)

    def test_opencode_fork(self) -> None:
        c, sid = self.ready("opencode")
        rid = c.request("session/fork", {"sessionId": sid, "cwd": self.cwd})
        _, msg = c.read_until(lambda m: m.get("id") == rid)
        self.assertIn("sessionId", msg["result"])

    def test_opencode_measured_shapes(self) -> None:
        # 1. session/new returns configOptions only (model, effort, mode) and no legacy modes object.
        c = self.client(play="opencode")
        init = c.initialize()["result"]
        self.assertEqual(init["_meta"], {"steering": {"supported": True}})
        self.assertTrue(init["agentCapabilities"]["promptCapabilities"]["embeddedContext"])
        created = c.new_session(self.cwd)["result"]
        self.assertNotIn("modes", created)
        by_id = {o["id"]: o for o in created["configOptions"]}
        self.assertEqual(set(by_id), {"model", "effort", "mode"})
        self.assertEqual(by_id["mode"]["category"], "mode")
        self.assertEqual(by_id["mode"]["currentValue"], "build")
        self.assertEqual(by_id["effort"]["currentValue"], "default")
        sid = created["sessionId"]

        # 2. session/set_config_option switches mode to plan.
        rid = c.request("session/set_config_option", {"sessionId": sid, "configId": "mode", "value": "plan"})
        _, resp = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual({o["id"]: o["currentValue"] for o in resp["result"]["configOptions"]}["mode"], "plan")

        # 3. Normal turn emits usage_update and end-turn usage on session/prompt result.
        rid = c.prompt(sid, "hello")
        seen, end = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(end["result"]["stopReason"], "end_turn")
        self.assertEqual(end["result"]["usage"]["totalTokens"], 12)
        self.assertTrue(any(
            m.get("method") == "session/update" and m["params"]["update"].get("sessionUpdate") == "usage_update"
            for m in seen
        ))

        # 4. Under OPENCODE_CONFIG_CONTENT experimental.tool.auto deny: permission offers only once + reject,
        #    and rejecting fails the tool call, emits usage_update, and ends with stopReason=cancelled.
        cfg = json.dumps({"policies": [
            {"action": "experimental.tool.auto", "resource": "shell:*", "effect": "deny"},
            {"action": "experimental.tool.auto", "resource": "edit:*", "effect": "deny"},
        ]})
        c2 = self.client(play="opencode", env_extra={"OPENCODE_CONFIG_CONTENT": cfg})
        c2.initialize()
        sid2 = c2.new_session(self.cwd)["result"]["sessionId"]
        rid = c2.prompt(sid2, "stand:ask")
        _, ask = c2.read_until(lambda m: m.get("method") == "session/request_permission")
        opts = ask["params"]["options"]
        self.assertEqual([o["optionId"] for o in opts], ["once", "reject"])
        self.assertEqual([o["kind"] for o in opts], ["allow_once", "reject_once"])
        c2.send({"jsonrpc": "2.0", "id": ask["id"], "result": {"outcome": {"outcome": "selected", "optionId": "reject"}}})
        seen, end = c2.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(end["result"]["stopReason"], "cancelled")
        self.assertIn("usage", end["result"])
        updates = [m["params"]["update"] for m in seen if m.get("method") == "session/update"]
        self.assertTrue(any(u.get("sessionUpdate") == "tool_call_update" and u.get("status") == "failed" for u in updates))
        self.assertTrue(any(u.get("sessionUpdate") == "usage_update" for u in updates))

    def test_prompt_order_overrides(self) -> None:
        c, sid = self.ready()
        rid = c.prompt(sid, "stand:limit")
        _, end = c.read_until(lambda m: m.get("id") == rid)
        self.assertEqual(end["error"]["message"], "limit reached")

    def test_named_as_grok(self) -> None:
        grok = Path(self.tmp.name) / "grok"
        grok.write_text(STAND.read_text())
        grok.chmod(0o755)
        out = subprocess.check_output([str(grok), "--version"], text=True)
        self.assertEqual(out.strip(), "2.0.25")


if __name__ == "__main__":
    unittest.main(verbosity=2)
