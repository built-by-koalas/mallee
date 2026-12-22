import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { Desk } from "./desk.ts";
import type { Link } from "./link.ts";
import { read, type OpenState } from "./wire.ts";
import type { Open } from "./world.ts";

/** A mallee that writes down what it was asked, and answers as it is told to. */
class Mallee {
  asked: { method: string; params: Record<string, unknown>; key?: string }[] = [];
  draft = "";
  queue: { id: string; text: string; held?: string }[] = [];
  said: object | Promise<object> = { result: { through: 3 } };
  ask: Link["ask"] = async (method, params, key) => {
    const p = params as unknown as Record<string, unknown>;
    this.asked.push({ method, params: p, ...(key !== undefined && { key }) });
    let told: object = { result: true };
    if (method === "kept") told = { result: { draft: this.draft, queue: this.queue } };
    if (method === "draft") this.draft = String(p["text"]);
    if (method === "say") {
      told = await this.said;
      if ("result" in told && p["queued"] !== undefined) this.queue = this.queue.filter((w) => w.id !== p["queued"]);
    }
    return read(JSON.stringify(told));
  };
  of(method: string): Record<string, unknown>[] {
    return this.asked.filter((a) => a.method === method).map((a) => a.params);
  }
}

const target = { pane: "%1", pid: 1, agent: "claude", conv: "c" };
const open = (state: Partial<OpenState> = {}, asked: [n: number, text: string][] = []): Open => ({
  thread: "a", by: "a", asked: false,
  state: { event: "state", thread: "a", agent: "claude", busy: false, stopping: false, interrupted: false, starting: false, sign_in: false, unconfirmed: false, ...state } as OpenState,
  entries: asked.map(([n, text]) => ({ id: `${n}`, before: false, turn: read(JSON.stringify({ n, kind: "asked", text })) })),
});

async function setup(t: TestContext, more: Partial<Mallee> = {}): Promise<{ desk: Desk; mallee: Mallee; pass: (ms?: number) => Promise<void> }> {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = Object.assign(new Mallee(), more);
  const desk = new Desk(mallee.ask, () => {});
  const pass = async (ms = 0): Promise<void> => {
    for (let i = 0; i < 4; i++) {
      await new Promise(setImmediate);
      t.mock.timers.tick(ms / 4);
    }
    await new Promise(setImmediate);
  };
  await desk.load("a");
  mallee.asked = [];
  return { desk, mallee, pass };
}

test("to one at rest: kept until its turn is there, and given back if it could not be typed", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  desk.type("a", "Count the till");
  assert.ok(desk.send(open()));
  assert.equal(desk.box("a").text, "");
  await pass(1000);
  assert.deepEqual(mallee.asked.map((a) => a.method), ["draft", "say"], "kept first, then said");
  assert.equal(mallee.draft, "Count the till", "a window that closes now has it still");
  desk.look(open({}, [[3, "before"]]));
  assert.equal(desk.box("a").sent.length, 1, "an older turn is not it");
  desk.failed("a", "It did not start.");
  assert.deepEqual([desk.box("a").sent[0]?.at, mallee.of("say").length], ["failed", 1]);
  desk.again(open(), desk.box("a").sent[0]?.key ?? "");
  await pass(1000);
  desk.look(open({}, [[3, "before"], [4, "Count the till"]]));
  await pass(1000);
  assert.deepEqual([desk.box("a").sent.length, mallee.draft], [0, ""]);
  const keys = mallee.asked.filter((a) => a.method === "say").map((a) => a.key);
  assert.equal(new Set(keys).size, 2, "a new press has a new key");
});

test("while something is said no draft is saved, and what is written meanwhile comes after", async (t) => {
  let answer = (_: object): void => {};
  const { desk, mallee, pass } = await setup(t, { said: new Promise((done) => (answer = done)) });
  desk.type("a", "one");
  desk.send(open({ target }));
  await pass();
  desk.type("a", "two");
  await pass(3000);
  assert.deepEqual(mallee.of("draft").map((p) => p["text"]), ["one"]);
  answer({ result: { through: 3 } });
  await pass(1000);
  assert.deepEqual(mallee.of("draft").map((p) => p["text"]), ["one", "two"]);
});

test("where nobody knows, nothing goes again by itself", async (t) => {
  const { desk, mallee, pass } = await setup(t, { said: { error: "lost", code: "maybe" } });
  desk.type("a", "one");
  desk.send(open({ target }));
  await pass(1000);
  for (const s of [{ busy: true, target }, { target }]) desk.look(open(s));
  await desk.load("a");
  await pass(20_000);
  assert.deepEqual([desk.box("a").sent[0]?.at, desk.box("a").text, mallee.of("say").length], ["maybe", "", 1]);
  desk.back("a", desk.box("a").sent[0]?.key ?? "");
  assert.equal(desk.box("a").text, "one");
});

test("what waits goes as the agent comes to rest, once, and in its turn", async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }, { id: "q2", text: "second" }] });
  desk.look(open({ target }));
  await pass();
  assert.equal(mallee.of("say").length, 0, "at rest since before this window looked: the person decides");
  desk.look(open({ target, busy: true }));
  desk.look(open({ target }));
  desk.look(open({ target }));
  await pass(1000);
  desk.look(open({ target }));
  await pass(1000);
  assert.deepEqual(mallee.of("say").map((p) => p["queued"]), ["q1"]);
  desk.look(open({ target, busy: true }, [[4, "first"]]));
  desk.look(open({ target }, [[4, "first"]]));
  await pass(1000);
  assert.deepEqual(mallee.of("say").map((p) => p["queued"]), ["q1", "q2"]);
});

test("nothing that waits goes by itself after a stop, a failed turn, a question, or while it is held", async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }] });
  const rest = async (state: Partial<OpenState>, failed = false): Promise<void> => {
    desk.look(open({ target, busy: true }));
    desk.look(open({ target, ...state }), failed);
    await pass(1000);
  };
  await rest({ interrupted: true });
  desk.look(open({ target }));
  await rest({}, true);
  await rest({ asks: read(`{"text":"?"}`) });
  mallee.queue = [{ id: "q1", text: "first", held: "It may be there already." }];
  await desk.load("a");
  await rest({});
  assert.equal(mallee.of("say").length, 0);
});

test("a draft from before and words written already are both kept, also under a new name", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.draft = "from yesterday";
  desk.type("b", "just now");
  await desk.load("b");
  await pass(1000);
  assert.equal(desk.box("b").text, "from yesterday\n\njust now");
  desk.rename("b", "named");
  await pass(1000);
  assert.equal(desk.box("named").text, "from yesterday\n\njust now", "not doubled");
  assert.equal(desk.box("b").text, "");
});

test("a start pressed again after nobody knew is the same start; another one is not", async (t) => {
  const { mallee, pass } = await setup(t);
  const start = { machine: "macbook", project: "p1", agent: "claude", model: "", effort: "", text: "Begin" };
  const { ask } = mallee;
  let told: object = { error: "lost", code: "maybe" };
  const desk2 = new Desk(async (method, params, key) => (await ask(method, params, key), read(JSON.stringify(method === "start" ? told : { result: true }))), () => {});
  assert.equal(await desk2.starts(start), undefined);
  assert.equal(desk2.begin.at, "maybe");
  told = { result: { thread: "t1" } };
  assert.equal(await desk2.starts(start), "t1");
  assert.equal(desk2.box("t1").sent[0]?.text, "Begin");
  await desk2.starts({ ...start, text: "Other" });
  const keys = mallee.asked.filter((a) => a.method === "start").map((a) => a.key);
  assert.deepEqual([keys[0] === keys[1], keys[1] === keys[2]], [true, false]);
  await pass();
});
