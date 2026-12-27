import assert from "node:assert/strict";
import { test } from "node:test";
import { connect, lines, type Status } from "./link.ts";

test("lines come whole, however the stream was cut", async () => {
  const bytes = new TextEncoder().encode(`{"a":"ü"}\n\n{"b":1}\nhalf`);
  for (const size of [1, 2, 7, 100]) {
    const body = new ReadableStream<Uint8Array>({
      start(to) {
        for (let i = 0; i < bytes.length; i += size) to.enqueue(bytes.slice(i, i + size));
        to.close();
      },
    });
    const got: string[] = [];
    for await (const line of lines(body)) got.push(line);
    assert.deepEqual(got, [`{"a":"ü"}`, "", `{"b":1}`], `${size} at a time`);
  }
});

test("a stream that says hello and ends is asked for less and less often, and the key that was good before still counts", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  const asked: string[] = [];
  const good: string[] = [];
  const said: Status["at"][] = [];
  Object.assign(globalThis, { addEventListener: () => {}, document: { hidden: false, addEventListener: () => {} } });
  t.mock.method(globalThis, "fetch", async (_: string, init: RequestInit) => {
    const key = new Headers(init.headers).get("x-mallee-key") ?? "";
    asked.push(key);
    return key === "made-up" ? new Response("{}", { status: 401 }) : new Response(`{"event":"hello","stream":"s","host":"h","version":"0"}\n`);
  });
  connect(["made-up", "kept"], () => "tab", (key) => good.push(key))({ line: () => {}, status: (s) => said.push(s.at) });
  for (let ms = 0; ms < 20_000; ms += 100) {
    for (let i = 0; i < 5; i++) await new Promise(setImmediate);
    t.mock.timers.tick(100);
  }
  assert.deepEqual(asked.slice(0, 2), ["made-up", "kept"]);
  assert.ok(good.every((key) => key === "kept"));
  assert.ok(asked.length >= 5 && asked.length <= 8, `${asked.length} in 20 s`);
  assert.ok(!said.includes("key"));
});

test("a press goes again with the same key after a lost connection, but a Stop never does", async (t) => {
  const asked: { method: string; key?: string; params?: { again?: number } }[] = [];
  Object.assign(globalThis, { addEventListener: () => {}, document: { hidden: false, addEventListener: () => {} } });
  t.mock.method(globalThis, "fetch", async (path: string, init: RequestInit) => {
    if (path === "/api/stream") return new Response(new ReadableStream({ start: (to) => to.enqueue(new TextEncoder().encode(`{"event":"hello","stream":"s","host":"h","version":"0","os":"mac"}\n`)) }));
    asked.push(JSON.parse(String(init.body)));
    if (asked.length % 2 === 1) throw new TypeError("lost");
    return new Response(`{"result":{"through":1}}`);
  });
  let up = (): void => {};
  const stands = new Promise<void>((done) => (up = done));
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const link = connect(["k"], () => "tab", () => {})({ line: () => {}, status: (s) => s.at === "up" && up() });
  await stands;
  t.mock.timers.reset();
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  const said = link.ask("say", { thread: "a", text: "one", draft: "", seen: 0, n: 1 }, "press-1");
  for (let i = 0; i < 5; i++) await new Promise(setImmediate);
  t.mock.timers.tick(500);
  assert.deepEqual(await said, { result: { through: 1 } });
  assert.deepEqual(asked.map((a) => a.key), ["press-1", "press-1"]);
  assert.deepEqual(asked.map((a) => a.params?.again), [undefined, 500], "the terminal can have sent the same words meanwhile");
  const stop = await link.ask("interrupt", { thread: "a", target: { pane: "%1", pid: 1, agent: "claude", conv: "c" } }, "press-2");
  assert.deepEqual(["code" in stop && stop.code, asked.length], ["maybe", 3]);
  // (lost on the way, and not "nothing is connected": so the desk asks for it again)
  asked.push({ method: "" });
  const kept = await link.ask("kept", { thread: "a" });
  assert.equal("code" in kept && kept.code, "maybe");
});

test("once mallee was stopped nothing more is asked, whatever keys there are", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  let asked = 0;
  const said: Status[] = [];
  Object.assign(globalThis, { addEventListener: () => {}, document: { hidden: false, addEventListener: () => {} } });
  t.mock.method(globalThis, "fetch", async () => {
    asked++;
    return new Response(`{"event":"hello","stream":"s","host":"h","version":"0","os":"mac"}\n{"event":"over","code":"stopped","error":"It was stopped."}\n`);
  });
  connect(["k", "k"], () => "tab", () => {})({ line: () => {}, status: (s) => said.push(s) });
  for (let ms = 0; ms < 30_000; ms += 100) {
    for (let i = 0; i < 5; i++) await new Promise(setImmediate);
    t.mock.timers.tick(100);
  }
  assert.equal(asked, 1);
  assert.deepEqual(said.at(-1), { at: "key", why: "It was stopped." });
});

test("a window let go comes back only at a press, and only then may another make room for it", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  const opens: (string | null)[] = [];
  const said: Status[] = [];
  const on: (() => void)[] = [];
  Object.assign(globalThis, { addEventListener: (_: string, f: () => void) => on.push(f), document: { hidden: false, addEventListener: (_: string, f: () => void) => on.push(f) } });
  const ends = [``, `{"event":"over","code":"let_go","error":"Let go."}\n`, ``];
  t.mock.method(globalThis, "fetch", async (_: string, init: RequestInit) => {
    const headers = new Headers(init.headers);
    assert.equal(headers.get("x-mallee-tab"), opens.length < 2 ? "tab" : "other", "two copies of a tab would push each other out");
    opens.push(headers.get("x-mallee-opens"));
    return new Response(`{"event":"hello","stream":"s","host":"h","version":"0","os":"mac"}\n${ends[opens.length - 1] ?? ""}`);
  });
  const pass = async (ms: number): Promise<void> => {
    for (let at = 0; at < ms; at += 100) {
      for (let i = 0; i < 5; i++) await new Promise(setImmediate);
      t.mock.timers.tick(100);
    }
  };
  const link = connect(["k"], (anew) => (anew ? "other" : "tab"), () => {})({ line: () => {}, status: (s) => said.push(s) });
  await pass(20_000);
  for (const wakes of on) wakes();
  await pass(5000);
  assert.deepEqual(opens, ["1", null], "not again by itself, however it is looked at");
  assert.deepEqual(said.at(-1), { at: "full", why: "Let go." });
  link.retry();
  await pass(100);
  assert.equal(opens[2], "1");
});

test("a window whose key is no longer good goes on with the one another tab was given", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  const asked: (string | null)[] = [];
  const said: Status["at"][] = [];
  Object.assign(globalThis, { addEventListener: () => {}, document: { hidden: false, addEventListener: () => {} } });
  t.mock.method(globalThis, "fetch", async (_: string, init: RequestInit) => {
    const key = new Headers(init.headers).get("x-mallee-key");
    asked.push(key);
    return key === "new" ? new Response(new ReadableStream({ start: (to) => to.enqueue(new TextEncoder().encode(`{"event":"hello","stream":"s","host":"h","version":"0","os":"mac"}\n`)) })) : new Response("{}", { status: 401 });
  });
  const link = connect(["old"], () => "tab", () => {})({ line: () => {}, status: (s) => said.push(s.at) });
  for (let i = 0; i < 9; i++) await new Promise(setImmediate);
  assert.deepEqual([asked, said.at(-1)], [["old"], "key"]);
  link.retry("new");
  for (let i = 0; i < 9; i++) await new Promise(setImmediate);
  assert.deepEqual([asked, said.at(-1)], [["old", "new"], "up"]);
});

test("a long text still goes as the window closes, counted in bytes with all that is on its way", async (t) => {
  Object.assign(globalThis, { addEventListener: () => {}, document: { hidden: false, addEventListener: () => {} } });
  const kept: (boolean | undefined)[] = [];
  const ends: (() => void)[] = [];
  t.mock.method(globalThis, "fetch", async (path: string, init: RequestInit) => {
    if (path !== "/api/do") return new Response(new ReadableStream({ start: (to) => to.enqueue(new TextEncoder().encode(`{"event":"hello","stream":"s","host":"h","version":"0","os":"mac"}\n`)) }));
    kept.push(init.keepalive);
    await new Promise<void>((done) => ends.push(done));
    return new Response(`{"result":true}`);
  });
  const link = connect(["key"], () => "tab", () => {})({ line: () => {}, status: () => {} });
  const rests = async (): Promise<void> => { for (let i = 0; i < 9; i++) await new Promise(setImmediate); };
  await rests();
  const saves = (text: string) => void link.ask("draft", { thread: "a", text });
  saves("x".repeat(40_000)); // long, and room for it
  saves("x".repeat(40_000)); // no more room beside it: refused by the browser if it asked for it
  await rests();
  for (const end of ends.splice(0)) end();
  await rests();
  saves("한".repeat(21_000)); // 63,000 bytes
  saves("한".repeat(15_000)); // the room is there again
  await rests();
  assert.deepEqual(kept, [true, false, false, true]);
  for (const end of ends) end();
});

test("a message repeated after the line was lost waits until its thread is open on the new stream, but not for ever", async (t) => {
  for (const opens of [1500, undefined]) {
    t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
    Object.assign(globalThis, { addEventListener: () => {}, document: { hidden: false, addEventListener: () => {} } });
    let streams = 0;
    let cut = (): void => {};
    const known = new Set<string>();
    const asked: string[] = [];
    t.mock.method(globalThis, "fetch", async (path: string, init: RequestInit) => {
      if (path !== "/api/do") {
        const stream = `s${++streams}`;
        return new Response(new ReadableStream({ start: (to) => {
          to.enqueue(new TextEncoder().encode(`{"event":"hello","stream":"${stream}","host":"h","version":"0","os":"mac"}\n`));
          cut = () => to.close();
        } }));
      }
      const { stream, method, key } = JSON.parse(String(init.body)) as { stream: string; method: string; key?: string };
      asked.push(`${stream} ${method} ${key ?? ""}`);
      if (method === "open") known.add(stream);
      if (method === "say" && stream === "s1") {
        cut();
        throw new TypeError("lost");
      }
      return new Response(JSON.stringify(method === "open" || known.has(stream) || method === "start" ? { result: true } : { error: "Its agent is gone.", code: "gone" }));
    });
    const pass = async (ms: number): Promise<void> => {
      for (let at = 0; at < ms; at += 100) {
        for (let i = 0; i < 9; i++) await new Promise(setImmediate);
        t.mock.timers.tick(100);
      }
    };
    const link = connect(["key"], () => "tab", () => {})({ line: () => {}, status: () => {} });
    await pass(100);
    await link.ask("open", { thread: "a" });
    let told: unknown;
    void link.ask("say", { thread: "a", text: "Mine" }, "press").then((its) => (told = its));
    await pass(opens ?? 0);
    if (opens !== undefined) {
      assert.deepEqual([streams, told], [2, undefined], "the stream is there again, and its thread isn't open");
      await link.ask("open", { thread: "a" });
      await pass(600);
      assert.deepEqual(told, { result: true });
    } else {
      // (somebody went elsewhere: said as ever, after ten seconds)
      await pass(11_000);
      assert.deepEqual(told, { error: "Its agent is gone.", code: "gone" });
    }
    assert.deepEqual(asked.filter((a) => a.includes("say")), ["s1 say press", "s2 say press"], "once more, under the same key");
    t.mock.reset();
    t.mock.timers.reset();
  }
});

test("hook inventory waits for the connection, approval never queues", async (t) => {
  Object.assign(globalThis, { addEventListener: () => {}, document: { hidden: false, addEventListener: () => {} } });
  const calls: string[] = [];
  const stop = new AbortController();
  t.mock.method(globalThis, "fetch", async (path: string, init: RequestInit) => {
    if (path === "/api/stream") return new Response(new ReadableStream({
      start(to) {
        to.enqueue(new TextEncoder().encode('{"event":"hello","stream":"ready","host":"h","version":"0"}\n'));
        stop.signal.addEventListener("abort", () => to.close());
      },
    }));
    calls.push(String(init.body));
    return new Response('{"result":[]}');
  });
  const link = connect(["key"], () => "tab", () => {}, stop.signal)({ line() {}, status() {} });
  const scope = { machine: "mac", project: "/tmp/shop" };
  const hooks = link.ask("codex_hooks", scope);
  const approval = link.ask("codex_hook_approve", { ...scope, hook: { key: "k", currentHash: "a" } });
  assert.deepEqual(await approval, { error: "Not connected. Nothing was sent.", code: "stream" });
  assert.deepEqual(await hooks, { result: [] });
  stop.abort();
  assert.equal(calls.length, 1);
  assert.match(calls[0]!, /"stream":"ready","method":"codex_hooks"/);
});
