import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { Desk, type Memory } from "./desk.ts";
import type { Link } from "./link.ts";
import { read, type OpenState } from "./wire.ts";
import type { Open } from "./world.ts";

/** A mallee that writes down what it was asked, and answers as it is told to. */
class Mallee {
  asked: { method: string; params: Record<string, unknown>; key?: string }[] = [];
  draft = "";
  queue: { id: string; text: string; held?: string }[] = [];
  said: object | Promise<object> = { result: { through: 3 } };
  /** Answers instead of the usual ones. */
  told: Record<string, object | Promise<object>> = {};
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
    return read(JSON.stringify((await this.told[method]) ?? told));
  };
  of(method: string): Record<string, unknown>[] {
    return this.asked.filter((a) => a.method === method).map((a) => a.params);
  }
}

const target = { pane: "%1", pid: 1, agent: "claude", conv: "c" };
const open = (state: Partial<OpenState> = {}, asked: [n: number, text: string][] = []): Open => ({
  thread: "a", by: "a", view: 1, asked: false,
  state: { event: "state", thread: "a", agent: "claude", busy: false, stopping: false, interrupted: false, starting: false, sign_in: false, unconfirmed: false, ...state } as OpenState,
  entries: asked.map(([n, text]) => ({ id: `${n}`, before: false, turn: read(JSON.stringify({ n, kind: "asked", text })) })),
});

const memory = (): Memory => {
  let kept: string | undefined;
  return { read: () => kept, write: (text) => (kept = text) };
};

/** An answer that comes when it is told to. */
function later(): { answer: Promise<object>; give: (told: object) => void } {
  let give = (_: object): void => {};
  const answer = new Promise<object>((done) => (give = done));
  return { answer, give: (told) => give(told) };
}

async function setup(t: TestContext, more: Partial<Mallee> = {}): Promise<{ desk: Desk; mallee: Mallee; pass: (ms?: number) => Promise<void> }> {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = Object.assign(new Mallee(), more);
  const desk = new Desk(mallee.ask, () => {}, memory());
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
  assert.equal(desk.box("b").text, desk.box("named").text, "the old id is the same thread");
});

test("a start pressed again after nobody knew is the same start; another one is not", async (t) => {
  const { mallee, pass } = await setup(t);
  const start = { machine: "macbook", project: "p1", agent: "claude", model: "", effort: "", text: "Begin" };
  const { ask } = mallee;
  let told: object = { error: "lost", code: "maybe" };
  const desk2 = new Desk(async (method, params, key) => (await ask(method, params, key), read(JSON.stringify(method === "start" ? told : { result: true }))), () => {}, memory());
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

test("A1: a name given while words are half written doubles nothing", async (t) => {
  const { desk, pass } = await setup(t);
  desk.type("a", "half wri");
  await pass(1000);
  desk.rename("a", "named");
  await pass(1000);
  assert.equal(desk.box("named").text, "half wri");
});

test("A1: the first words of a new thread don't come back into the box once they arrived", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.told["start"] = { result: { thread: "t1" } };
  await desk.starts({ machine: "macbook", project: "p1", agent: "claude", model: "", effort: "", text: "Begin" });
  await desk.load("t1");
  await pass(1000);
  assert.equal(mallee.draft, "Begin");
  desk.rename("t1", "named");
  await pass(1000);
  desk.look({ ...open({ thread: "named", busy: true, target }, [[1, "Begin"]]), thread: "named", by: "t1" });
  await pass(1000);
  assert.deepEqual([desk.box("named").text, desk.box("named").sent.length, mallee.draft], ["", 0, ""]);
});

test("A2: only where mallee surely sent nothing is it said so", async (t) => {
  for (const [code, at] of [[undefined, "maybe"], ["maybe", "maybe"], ["busy", "failed"], ["draft", "failed"], ["held", "failed"], ["own_screen", "failed"], ["changed", "failed"], ["stream", "failed"]] as const) {
    const { desk, pass } = await setup(t, { said: { error: "The prompt changed after paste.", ...(code && { code }) } });
    desk.type("a", "one");
    desk.send(open({ target }));
    await pass(1000);
    assert.equal(desk.box("a").sent[0]?.at, at, `${code}`);
    t.mock.timers.reset();
  }
});

test("A3: one taken back is saved in the box before it leaves the queue", async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }, { id: "q2", text: "second" }] });
  await desk.takeBack("a", "q1");
  await pass(1000);
  assert.deepEqual(mallee.asked.map((a) => a.method), ["draft", "unqueue"]);
  assert.deepEqual([desk.box("a").text, desk.box("a").queue.map((w) => w.id)], ["first", ["q2"]]);
});

test("A3: not saved, it stays in the queue; the answer lost, it is still in the box", async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }] });
  mallee.told["draft"] = { error: "lost", code: "stream" };
  await desk.takeBack("a", "q1");
  await pass(1000);
  assert.equal(mallee.of("unqueue").length, 0);
  mallee.told = { unqueue: { error: "lost", code: "stream" } };
  await desk.load("a");
  await pass(1000);
  mallee.told = {};
  mallee.queue = []; // it had arrived
  await desk.load("a");
  await pass(1000);
  assert.deepEqual([desk.box("a").text, mallee.draft, desk.box("a").queue.length], ["first", "first", 0]);
});

test("A4: named while something is asked, the answer finds the thread", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  const [queue, stop] = [later(), later()];
  mallee.told = { queue: queue.answer, interrupt: stop.answer };
  desk.type("a", "wait for it");
  void desk.wait(open({ target, busy: true }));
  void desk.stop(open({ target, busy: true }));
  await pass();
  desk.rename("a", "named");
  await pass(1000);
  queue.give({ error: "No.", code: "gone" });
  stop.give({ result: true });
  await pass(1000);
  assert.equal(desk.box("named").text, "wait for it");
  assert.equal(desk.box("named").stops, undefined, "Stop can be pressed again");
  assert.equal(mallee.draft, "wait for it");
});

test("A5: a turn from the terminal isn't the person's words from here", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  desk.type("a", "ok");
  desk.send(open());
  await pass(1000);
  desk.look(open({ busy: true, target }, [[4, "look at the till"]]));
  await pass(1000);
  assert.deepEqual([desk.box("a").sent.length, mallee.draft], [1, "ok"]);
  desk.look(open({ target }, [[4, "look at the till"]]));
  assert.equal(desk.box("a").sent[0]?.at, "maybe", "its turn is over: the person looks");
  desk.failed("a", "It could not be typed.");
  await pass(1000);
  assert.deepEqual([desk.box("a").sent[0]?.at, mallee.draft], ["failed", "ok"]);
  desk.again(open({ target }, [[4, "look at the till"]]), desk.box("a").sent[0]?.key ?? "");
  await pass(1000);
  desk.look(open({ busy: true, target }, [[4, "look at the till"], [5, "ok"]]));
  assert.equal(desk.box("a").sent.length, 0);
});

test("B1: a draft read before the newest was saved doesn't come over it", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  const old = later();
  mallee.told["kept"] = old.answer;
  const loading = desk.load("a");
  desk.type("a", "newest");
  await pass(1000);
  old.give({ result: { draft: "", queue: [] } });
  await loading;
  await pass(1000);
  assert.deepEqual([desk.box("a").text, mallee.draft], ["newest", "newest"]);
});

test("B2: words written in two windows are both kept, and one that lost the thread saves none", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  desk.look({ ...open(), refused: { error: "Taken.", code: "occupied" } } as Open);
  desk.type("a", "here");
  await pass(1000);
  assert.equal(mallee.of("draft").length, 0);
  mallee.draft = "there";
  await desk.load("a");
  await pass(1000);
  assert.deepEqual([desk.box("a").text, mallee.draft], ["there\n\nhere", "there\n\nhere"]);
});

test("C1: a draft that can't be saved is said", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.told["draft"] = { error: "Your words could not be saved." };
  desk.type("a", "one");
  await pass(1000);
  assert.equal(desk.box("a").error, "Your words could not be saved.");
});

test("one that waits is tried again where its agent was busy after all, and goes at a press after a stop", async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }], said: { error: "At work.", code: "busy" } });
  desk.look(open({ target, busy: true }));
  desk.look(open({ target }));
  await pass(1000);
  assert.deepEqual([mallee.of("say").length, desk.box("a").queue.length, desk.box("a").error], [1, 1, undefined]);
  mallee.said = { result: { through: 3 } };
  await pass(6000);
  assert.deepEqual([mallee.of("say").length, desk.box("a").queue.length], [2, 0]);
  mallee.queue = [{ id: "q2", text: "second" }];
  await desk.load("a");
  desk.look(open({ target, interrupted: true }, [[4, "first"]]));
  await pass(1000);
  assert.equal(mallee.of("say").length, 2, "not by itself");
  await desk.next(open({ target, interrupted: true }, [[4, "first"]]));
  assert.equal(mallee.of("say").length, 3);
});

test("what nobody knows of is still marked so after a reload", async (t) => {
  const { mallee, pass } = await setup(t, { said: { error: "lost", code: "maybe" } });
  const kept = memory();
  const before = new Desk(mallee.ask, () => {}, kept);
  await before.load("a");
  before.type("a", "one");
  before.send(open({ target }));
  await pass(1000);
  before.type("a", "two");
  await pass(1000);
  assert.equal(mallee.draft, "one\n\ntwo");
  const after = new Desk(mallee.ask, () => {}, kept);
  await after.load("a");
  assert.deepEqual([after.box("a").sent.map((s) => [s.text, s.at]), after.box("a").text], [[["one", "maybe"]], "two"]);
});

test("a start nobody knows of is the very same one after a reload too, and one that failed goes on under its key, with its reason", async (t) => {
  const { mallee } = await setup(t);
  const start = { machine: "macbook", project: "p1", agent: "codex", model: "", effort: "", text: "Begin" };
  const kept = memory();
  const keys = (): (string | undefined)[] => mallee.asked.filter((a) => a.method === "start").map((a) => a.key);
  mallee.told["start"] = { error: "lost", code: "maybe" };
  await new Desk(mallee.ask, () => {}, kept).starts(start);
  const after = new Desk(mallee.ask, () => {}, kept);
  assert.deepEqual([after.begin.at, after.undecided], ["maybe", start]);
  mallee.told["start"] = { error: "It is not inside a git repository." };
  await after.starts(start);
  assert.deepEqual(after.begin, { at: "failed", error: "It is not inside a git repository." });
  await after.starts(start);
  assert.deepEqual([keys()[0] === keys()[1], keys()[1] === keys()[2]], [true, true]);
  assert.equal(new Desk(mallee.ask, () => {}, kept).begin.at, "idle");
});

test("B8: of two on their way the first is the one that failed, and one whose turn is there after all is not offered again", async (t) => {
  const { desk, pass } = await setup(t);
  for (const text of ["one", "two"]) {
    desk.type("a", text);
    desk.send(open({ target }));
    await pass(1000);
  }
  desk.failed("a", "It could not be typed.");
  assert.deepEqual(desk.box("a").sent.map((s) => [s.text, s.at]), [["one", "failed"], ["two", "sent"]]);
  desk.look(open({ target }, [[4, "one"], [5, "two"]]));
  assert.equal(desk.box("a").sent.length, 0);
});

test("B9: a waiting one that went while the connection came back is out of the list", async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }] });
  const said = later();
  mallee.said = said.answer;
  void desk.next(open({ target }));
  await pass();
  mallee.queue = [{ id: "q1", text: "first", held: "It may be there already." }];
  await desk.load("a");
  said.give({ result: { through: 3 } });
  await pass(1000);
  assert.equal(desk.box("a").queue.length, 0);
});

test("C4: words typed while one is taken back are saved too", async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }] });
  const gone = later();
  mallee.told["unqueue"] = gone.answer;
  void desk.takeBack("a", "q1");
  await pass(400);
  desk.type("a", "first and more");
  await pass(1000);
  gone.give({ result: true });
  await pass();
  assert.equal(mallee.draft, "first and more");
});

test("what a Stop holds is not tried again by the page, only pressed, or after the next turn", async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }], said: { error: "A Stop holds it.", code: "held" } });
  desk.look(open({ target, busy: true }));
  desk.look(open({ target }));
  await pass(20_000);
  desk.look(open({ target }));
  await pass(20_000);
  assert.deepEqual([mallee.of("say").length, mallee.of("say")[0]?.["pressed"], desk.box("a").holds, desk.box("a").sent.length], [1, undefined, true, 0]);
  assert.deepEqual(desk.box("a").queue.map((w) => [w.id, w.held]), [["q1", undefined]], "still first, and it can be sent");
  mallee.said = { result: { through: 3 } };
  await desk.next(open({ target, interrupted: true }));
  assert.deepEqual([mallee.of("say").length, mallee.of("say")[1]?.["pressed"], desk.box("a").holds], [2, true, undefined]);
});
