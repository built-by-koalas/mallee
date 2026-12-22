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
  connect(["made-up", "kept"], (key) => good.push(key))({ line: () => {}, status: (s) => said.push(s.at) });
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
  const asked: { method: string; key?: string }[] = [];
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
  const link = connect(["k"], () => {})({ line: () => {}, status: (s) => s.at === "up" && up() });
  await stands;
  const said = link.ask("say", { thread: "a", text: "one" }, "press-1");
  for (let i = 0; i < 5; i++) await new Promise(setImmediate);
  t.mock.timers.tick(500);
  assert.deepEqual(await said, { result: { through: 1 } });
  assert.deepEqual(asked.map((a) => a.key), ["press-1", "press-1"]);
  const stop = await link.ask("interrupt", { thread: "a", target: { pane: "%1", pid: 1, agent: "claude", conv: "c" } }, "press-2");
  assert.deepEqual(["code" in stop && stop.code, asked.length], ["maybe", 3]);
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
  connect(["k", "k"], () => {})({ line: () => {}, status: (s) => said.push(s) });
  for (let ms = 0; ms < 30_000; ms += 100) {
    for (let i = 0; i < 5; i++) await new Promise(setImmediate);
    t.mock.timers.tick(100);
  }
  assert.equal(asked, 1);
  assert.deepEqual(said.at(-1), { at: "key", why: "It was stopped." });
});
