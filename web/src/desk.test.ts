import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { Desk, filesGo, NO_FILES, goesFrom, shownInStory, type Memory } from "./desk.ts";
import { Keeps } from "./keeps.ts";
import type { Link } from "./link.ts";
import { read, type Calls, type FromServer, type OpenState, type Target, type Waiting } from "./wire.ts";
import { apply, ask, endedEarly, find, type Open, type World } from "./world.ts";

/** A mallee that writes down what it was asked, and answers as it is told to. */
class Mallee {
  asked: { method: string; params: Record<string, unknown>; key?: string }[] = [];
  /** By the rules of the real one. */
  keeps = new Keeps();
  said: object | Promise<object> = { result: { through: 3 } };
  /** Answers instead of the usual ones. */
  told: Record<string, object | Promise<object>> = {};
  ask: Link["ask"] = async (method, params, key) => {
    const p = params as unknown as Record<string, unknown>;
    this.asked.push({ method, params: p, ...(key !== undefined && { key }) });
    // (without it mallee writes over what is there, whoever wrote it)
    if (method === "draft") assert.ok(Array.isArray(p["over"]), "a draft without `over`");
    let told: object = { result: true };
    const instead = await this.told[method];
    if (instead) return read(JSON.stringify(instead));
    const gives = (result: object | true): object => (typeof result === "object" && "error" in result ? result : { result });
    if (method === "kept") told = gives(this.keeps.kept(p["mine"] as string[] | undefined));
    if (method === "draft") told = gives(this.keeps.save(params as Calls["draft"]["params"]));
    if (method === "queue") told = gives(this.keeps.wait(params as Calls["queue"]["params"], key ?? ""));
    if (method === "unadd") this.keeps.files = this.keeps.files.filter((f) => f.id !== p["id"]);
    if (method === "say") {
      const says = params as Calls["say"]["params"];
      const kept = "text" in says ? this.keeps.say(says, key ?? "") : true;
      told = kept === true ? await this.said : kept;
      if ("result" in told && "queued" in says) this.queue = this.queue.filter((w) => w.id !== says.queued);
    }
    return read(JSON.stringify(told));
  };
  get draft(): string {
    return this.keeps.draft;
  }
  set draft(text: string) {
    this.keeps.draft = text;
  }
  get queue(): Waiting[] {
    return this.keeps.queue;
  }
  set queue(all: Waiting[]) {
    this.keeps.queue = all;
  }
  of(method: string): Record<string, unknown>[] {
    return this.asked.filter((a) => a.method === method).map((a) => a.params);
  }
}

const target = { pane: "%1", pid: 1, agent: "claude", conv: "c" };
const open = (state: Partial<OpenState> = {}, asked: [n: number, text: string, kind?: string][] = []): Open => ({
  thread: "a", by: "a", view: 1, asked: false,
  state: { event: "state", thread: "a", agent: "claude", busy: false, stopping: false, interrupted: false, starting: false, sign_in: false, unconfirmed: false, ...state } as OpenState,
  entries: asked.map(([n, text, kind = "asked"]) => ({ id: `${n}`, before: false, turn: read(JSON.stringify({ n, kind, text, at: `t${n}` })) })),
});

const withFiles = (of: Open, added: { id: string; name: string }[]): Open => ({ ...of, entries: (of.entries ?? []).map((e) => ({ ...e, turn: { ...e.turn, added } })) });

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
  assert.deepEqual([mallee.of("draft")[0]?.["text"], mallee.draft, mallee.keeps.sent.map((s) => s.text)], ["Count the till", "", ["Count the till"]], "a window that closes at any moment has it still, and once");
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

/** A window whose words on their way (`method`) reach mallee when `arrive` is called, and are answered with `answer`. */
async function slowly(t: TestContext, method: "say" | "queue"): Promise<Awaited<ReturnType<typeof setup>> & { arrive: () => Promise<void>; answer: () => void }> {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = new Mallee();
  const [there, told] = [later(), later()];
  const ask: Link["ask"] = async (m, params, key) => {
    if (m !== method) return mallee.ask(m, params, key);
    await there.answer;
    const its = await mallee.ask(m, params, key);
    await told.answer;
    return its;
  };
  const desk = new Desk(ask, () => {}, memory());
  const pass = async (ms = 0): Promise<void> => {
    for (let i = 0; i < 20; i++) {
      await new Promise(setImmediate);
      t.mock.timers.tick(ms / 20);
    }
    await new Promise(setImmediate);
  };
  await desk.load("a");
  desk.type("a", "Sent");
  if (method === "say") desk.send(open());
  else desk.wait(open({ busy: true, target }));
  await pass(20);
  return { desk, mallee, pass, arrive: async () => (there.give({}), pass()), answer: () => told.give({}) };
}

/** All that mallee has, wherever it stands. */
const has = (mallee: Mallee): string[] => [mallee.draft, ...mallee.queue.map((w) => w.text), ...mallee.keeps.sent.map((s) => s.text)].join("\n\n").split("\n\n").filter((p) => p !== "").sort();

for (const method of ["say", "queue"] as const) {
  for (const when of ["answered late", "arrived, never answered", "never arrived", "overtaken"]) test(`typed as a ${method} is on its way, which is ${when}: saved before the window closes, each once`, async (t) => {
    const { desk, mallee, pass, arrive, answer } = await slowly(t, method);
    if (when.startsWith("a")) await arrive();
    desk.type("a", "Later");
    await pass(400);
    assert.equal(mallee.of("draft").length, 1, "not at once: a draft that overtakes the message stops it");
    await pass(150);
    // (a window that closes now, and whose last save is lost)
    assert.deepEqual(has(mallee), ["Later", "Sent"]);
    if (when.startsWith("never") || when.startsWith("arrived")) return;
    await arrive();
    answer();
    await pass(1000);
    const box = desk.box("a");
    assert.deepEqual([has(mallee), box.text, mallee.draft], [["Later", "Sent"], when === "overtaken" && method === "queue" ? "Sent\n\nLater" : "Later", when === "overtaken" ? "Sent\n\nLater" : "Later"]);
    desk.type("a", box.text.replace(/(\n\n)?Later/, ""));
    await pass(1500);
    assert.deepEqual(has(mallee), ["Sent"], "what is deleted since doesn't come back");
  });
}

test("the window goes out of sight right after 'Send': no draft overtakes the message", async (t) => {
  const { desk, mallee, pass, arrive, answer } = await slowly(t, "say");
  desk.flush();
  desk.type("a", "L");
  desk.flush();
  await pass(100);
  assert.equal(mallee.of("draft").length, 1);
  await arrive();
  answer();
  await pass(1500);
  assert.deepEqual([mallee.draft, mallee.keeps.sent.map((s) => s.text), mallee.of("say").length], ["L", ["Sent"], 1]);
});

test("another window wrote as a message was on its way: its words are kept, and come into the box", async (t) => {
  const { desk, mallee, pass, arrive, answer } = await slowly(t, "say");
  await arrive();
  mallee.draft = "Theirs";
  desk.type("a", "Later");
  await pass(800);
  assert.deepEqual(has(mallee), ["Later", "Sent", "Theirs"]);
  answer();
  await pass(1500);
  assert.deepEqual([has(mallee), desk.box("a").text.split("\n\n").sort()], [["Later", "Sent", "Theirs"], ["Later", "Theirs"]]);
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

test("what waits lets a switch go first, by a press too; where that failed or two agents are left it goes only by a press, or not at all", async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }] });
  const to = { agent: "claude", model: "opus", effort: "" };
  const at = (at: "waits" | "going" | "failed"): Partial<OpenState> => ({ switch: { id: "s1", to, at } });
  const side = { ...to, pane: "%1", pid: 1, works: false };
  const states: Partial<OpenState>[] = [at("waits"), at("going"), at("failed"), { cut: { id: "s1", sides: [side, side] } }];
  for (const state of states) {
    desk.look(open({ target, busy: true }));
    desk.look(open({ target, ...state }));
    await pass(1000);
    if (state.switch?.at !== "failed") await desk.next(open({ target, ...state }));
  }
  assert.deepEqual([mallee.of("say").length, desk.box("a").queue.length], [0, 1]);
  await desk.next(open({ target, ...at("failed") }));
  assert.equal(mallee.of("say").length, 1);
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
  const desk2 = new Desk(async (method, params, key) => (await ask(method, params, key), read(JSON.stringify(method === "start" ? told : { result: method === "kept" ? { draft: "", queue: [], sent: [] } : true }))), () => {}, memory());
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
  assert.deepEqual([desk.box("t1").text, desk.box("t1").sent.map((s) => s.text), mallee.draft], ["", ["Begin"], ""]);
  desk.rename("t1", "named");
  await pass(1000);
  desk.look({ ...open({ thread: "named", busy: true, target }, [[1, "Begin"]]), thread: "named", by: "t1" });
  await pass(1000);
  assert.deepEqual([desk.box("named").text, desk.box("named").sent.length, mallee.draft], ["", 0, ""]);
});

test("A1: a protocol thread can start at turn zero on either machine", async (t) => {
  const { desk, mallee } = await setup(t);
  for (const thread of ["codex:a", "@box/codex:a"]) {
    mallee.told["start"] = { result: { thread } };
    await desk.starts({ machine: thread.startsWith("@") ? "box" : "macbook", project: "p1", agent: "codex", model: "", effort: "", text: "Begin" });
    const first = desk.box(thread).sent[0]!;
    assert.ok(shownInStory(first, "Begin"));
    assert.ok(!shownInStory({ ...first, through: 0 }, "Begin"));
    assert.ok(!shownInStory({ ...first, at: "failed" }, "Begin"));
    desk.look({ ...open({ thread }, [[0, "Begin"]]), thread, by: thread });
    assert.equal(desk.box(thread).sent.length, 0);
  }
});

test("A2: only where mallee surely sent nothing is it said so", async (t) => {
  for (const [code, at] of [[undefined, "maybe"], ["maybe", "maybe"], ["busy", "failed"], ["draft", "failed"], ["held", "failed"], ["own_screen", "failed"], ["asks", "failed"], ["failed", "failed"], ["cut", "failed"], ["changed", "failed"], ["stream", "failed"]] as const) {
    const { desk, pass } = await setup(t, { said: { error: "The prompt changed after paste.", ...(code && { code }) } });
    desk.type("a", "one");
    desk.send(open({ target }));
    await pass(1000);
    assert.equal(desk.box("a").sent[0]?.at, at, `${code}`);
    t.mock.timers.reset();
  }
});

test("words refused and pressed again say how long ago they first left; those that may have arrived don't, and are typed", async (t) => {
  let clock = 1_000_000;
  t.mock.method(Date, "now", () => clock);
  const { desk, mallee, pass } = await setup(t, { said: { error: "pi is working.", code: "busy" } });
  desk.type("a", "one");
  desk.send(open({ target }));
  await pass(1000);
  const again = async (): Promise<unknown> => {
    desk.again(open({ target }), desk.box("a").sent[0]?.key ?? "");
    await pass(1000);
    return mallee.of("say").at(-1)?.["again"];
  };
  assert.equal(mallee.of("say")[0]?.["again"], undefined);
  clock += 60_000;
  assert.equal(await again(), 60_000);
  // refused once more: still since the first time
  clock += 30_000;
  mallee.said = { result: { through: 0 } };
  assert.equal(await again(), 90_000);
  // the terminal's went, and no turn ever had them: the person looked, and these are to be typed
  desk.look(open({ target, busy: true }));
  desk.look(open({ target }));
  assert.deepEqual(desk.box("a").sent.map((s) => [s.text, s.at]), [["one", "maybe"]]);
  assert.equal(await again(), undefined);
  assert.equal(mallee.of("say").length, 4);
  desk.look(open({ target }, [[4, "one"]]));
  assert.equal(desk.box("a").sent.length, 0);
});

for (const [how, since] of [["never reached mallee", 0], ["refused, and the answer lost", 0], ["refused in another window", 60_000]] as const) test(`not sent (${how}) and pressed again: it says how long ago the words first left`, async (t) => {
  let clock = 1_000_000;
  t.mock.method(Date, "now", () => clock);
  const { mallee, pass, line, window } = await windows(t);
  const failed = "pi is working.";
  if (since > 0) mallee.keeps.sent = [{ key: "theirs", text: "one", seen: 0, failed, age: since }];
  const desk = window();
  await desk.load("a");
  if (since === 0) {
    const refusal = later();
    mallee.said = refusal.answer;
    line["say"] = how === "never reached mallee" ? "never" : "lost";
    desk.type("a", "one");
    desk.send(open({ target }));
    await pass();
    for (const s of mallee.keeps.sent) mallee.keeps.told(s.key, { failed });
    refusal.give({ error: failed, code: "busy" });
    await pass(1000);
  }
  assert.deepEqual(desk.box("a").sent.map((s) => [s.text, s.at]), [["one", "failed"]]);
  line["say"] = undefined;
  mallee.said = { result: { through: 0 } };
  clock += 30_000;
  desk.again(open({ target }), desk.box("a").sent[0]?.key ?? "");
  await pass(1000);
  assert.equal(mallee.of("say").at(-1)?.["again"], since + 30_000);
});

test("words that were to start their agent on a chosen model keep it when they are sent again, and never go to another one unasked", async (t) => {
  const to = { agent: "claude", model: "sonnet", effort: "high" };
  const runs = (model: string, effort: string, target?: Target): Open => open({ agent: "claude", model, effort, ...(target && { target }) });
  const again = async (state: Open, meant = to, anyway?: true) => {
    t.mock.timers.reset();
    const { desk, mallee, pass } = await setup(t, { keeps: Object.assign(new Keeps(), { sent: [{ key: "k1", text: "one", seen: 0, failed: "claude did not start.", with: meant }] }) });
    desk.look(state);
    await pass(1000);
    desk.again(state, "k1", anyway);
    await pass(1000);
    const said = mallee.of("say").at(-1);
    return said && [said["with"], said["from"], said["target"]];
  };
  // 1. Its agent rests: on that model again, from what the state says now.
  assert.deepEqual(await again(runs("opus", "")), [to, { agent: "claude", model: "opus", effort: "" }, undefined]);
  // 2. It came up on that model, and only the words didn't go.
  assert.deepEqual(await again(runs("sonnet", "high", target)), [undefined, undefined, target]);
  assert.deepEqual(await again(runs("sonnet", "low", target), { ...to, effort: "" }), [undefined, undefined, target], "no effort was named");
  // 3. It runs another one: nothing goes before the person said so.
  for (const state of [runs("opus", "high", target), runs("sonnet", "low", target), runs("", "", target)]) {
    assert.equal(await again(state), undefined);
    assert.deepEqual(await again(state, to, true), [undefined, undefined, target]);
  }
});

test("words for another agent go with the choice and both yeses; refused, both are in the box again; taken, they leave the old thread", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  const pi = { agent: "pi", model: "kimi-k2", effort: "" };
  const state = open({ agent: "claude", model: "opus", effort: "high", mode: "auto", background: 1, target });
  const press = async (at = state): Promise<number> => { desk.send(at); await pass(1000); return mallee.of("say").length; };
  desk.look(state);
  desk.type("a", "Go on with the till");
  // Something is another by now than it was as the person chose: nothing goes, and the choice is off.
  for (const chosen of [{ to: pi, never_asks: true, mode: "ask", ends_programs: true }, { to: pi, never_asks: true, mode: "auto" }] as const) {
    desk.choose("a", chosen);
    assert.equal(await press(), 0);
    assert.deepEqual([desk.box("a").chosen, desk.box("a").text, desk.box("a").error !== undefined], [undefined, "Go on with the till", true]);
  }
  const chosen = { to: pi, never_asks: true, mode: "auto", ends_programs: true } as const;
  desk.choose("a", chosen);
  // It takes over at rest alone.
  assert.equal(await press(open({ agent: "claude", model: "opus", effort: "high", mode: "auto", background: 1, target, busy: true })), 0);
  mallee.said = { error: "Words stand in claude’s own box.", code: "draft" };
  assert.equal(await press(), 1);
  assert.deepEqual([desk.box("a").text, desk.box("a").chosen, desk.box("a").sent.length, desk.box("a").error], ["Go on with the till", chosen, 0, "Words stand in claude’s own box."]);
  mallee.said = { result: { through: 0, thread: "pane:9" } };
  assert.equal(await press(), 2);
  const said = mallee.of("say").at(-1);
  assert.deepEqual([said?.["with"], said?.["from"], said?.["target"], said?.["never_asks"], said?.["ends_programs"]], [pi, { agent: "claude", model: "opus", effort: "high" }, target, true, true]);
  assert.deepEqual([desk.box("a").text, desk.box("a").chosen, desk.box("a").sent.length, desk.box("a").moved], ["", undefined, 0, "pane:9"]);
  // The next words are claude's again.
  desk.type("a", "And you?");
  mallee.said = { result: { through: 0 } };
  assert.equal(await press(), 3);
  assert.equal(mallee.of("say").at(-1)?.["with"], undefined);
});

test("a fork takes the words in the box along only once it runs, and pressed again it is the same one", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  const from = { agent: "claude", model: "opus", effort: "high" };
  const state = open({ ...from, background: 0, target });
  desk.look(state);
  await desk.fork(state);
  assert.equal(mallee.of("fork").length, 0, "nobody told it what to do");
  desk.type("a", "Count the bags");
  const slow = later();
  mallee.told = { fork: slow.answer };
  const first = desk.fork(state);
  void desk.fork(state);
  assert.deepEqual([desk.send(state), desk.box("a").forks, desk.box("a").text], [false, true, "Count the bags"], "and they go nowhere else meanwhile");
  slow.give({ error: "The connection was lost on the way.", code: "maybe" });
  await first;
  assert.deepEqual([desk.box("a").forks, desk.box("a").text, desk.box("a").moved], [undefined, "Count the bags", undefined]);
  assert.match(desk.box("a").error ?? "", /Look for it in the list first/);
  const again = later();
  mallee.told = { fork: again.answer };
  const second = desk.fork(state);
  desk.type("a", "Count the bags\n\nAnd then this");
  again.give({ result: { thread: "pane:9" } });
  await second;
  await pass(1000);
  assert.deepEqual([desk.box("a").text, desk.box("a").moved, mallee.draft], ["And then this", "pane:9", "And then this"]);
  const keys = mallee.asked.filter((a) => a.method === "fork").map((a) => a.key);
  assert.deepEqual([keys.length, new Set(keys).size, mallee.of("say").length], [2, 1, 0]);
  assert.deepEqual(mallee.of("fork")[0], { thread: "a", target, text: "Count the bags", from });
});

test("a fork is the same one also after a reload that came before its answer, and the page says to look first", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const [mallee, kept] = [new Mallee(), memory()];
  const state = open({ agent: "claude", model: "opus", effort: "high", background: 0, target });
  const before = new Desk(mallee.ask, () => {}, kept);
  await before.load("a");
  before.type("a", "Count the bags");
  mallee.told = { fork: new Promise<object>(() => {}) };
  void before.fork(state);
  const desk = new Desk(mallee.ask, () => {}, kept);
  await desk.load("a");
  assert.equal(desk.box("a").text, "Count the bags");
  assert.match(desk.box("a").error ?? "", /Look for it in the list first/);
  mallee.told = { fork: { result: { thread: "pane:9" } } };
  await desk.fork(state);
  const keys = mallee.asked.filter((a) => a.method === "fork").map((a) => a.key);
  assert.deepEqual([keys.length, new Set(keys).size, desk.box("a").text, desk.box("a").moved], [2, 1, "", "pane:9"]);
  assert.equal(new Desk(mallee.ask, () => {}, kept).box("a").error, undefined, "known now");
});

test("compact goes as a message, leaves the box alone, and is done as its agent rests, though no turn shows it", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  const at = (busy: boolean) => open({ agent: "codex", model: "gpt", effort: "", background: 0, busy, target });
  desk.look(at(false));
  desk.type("a", "Half a message");
  desk.compact(at(false));
  await pass(1000);
  assert.deepEqual([mallee.of("say").map((s) => s["text"]), desk.box("a").text, desk.box("a").sent.length], [["/compact"], "Half a message", 1]);
  desk.look(at(true));
  desk.look(at(false));
  assert.deepEqual(desk.box("a").sent, []);
  desk.look(at(true));
  desk.compact(at(true));
  await pass(1000);
  assert.deepEqual([mallee.queue.map((w) => w.text), desk.box("a").text, mallee.of("say").length], [["/compact"], "Half a message", 1]);
});

test("an agent chosen for the words in the box is still chosen after a reload, and not once they went", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = new Mallee();
  const kept = memory();
  const chosen = { to: { agent: "agy", model: "neon", effort: "high" } };
  const state = open({ agent: "claude", model: "opus", effort: "high", background: 0, target });
  const pass = async (): Promise<void> => { for (let i = 0; i < 8; i++) { await new Promise(setImmediate); t.mock.timers.tick(1000); } };
  const before = new Desk(mallee.ask, () => {}, kept);
  await before.load("a");
  before.type("a", "one");
  before.choose("a", chosen);
  await pass();
  const desk = new Desk(mallee.ask, () => {}, kept);
  assert.deepEqual(desk.box("a").chosen, chosen, "also before the words are read");
  await desk.load("a"); // (as the page does once the thread is open)
  desk.look(state);
  assert.deepEqual([desk.box("a").text, desk.box("a").chosen], ["one", chosen]);
  mallee.said = { result: { through: 0, thread: "pane:9" } };
  desk.send(state);
  await pass();
  assert.deepEqual(mallee.of("say").at(-1)?.["with"], chosen.to);
  assert.equal(new Desk(mallee.ask, () => {}, kept).box("a").chosen, undefined);
});

test("a choice isn't lost with words that couldn't leave, for what mallee has couldn't be read", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = Object.assign(new Mallee(), { told: { kept: { error: "Not connected.", code: "stream" } } });
  const desk = new Desk(mallee.ask, () => {}, memory());
  const chosen = { to: { agent: "agy", model: "neon", effort: "high" } };
  desk.type("a", "one");
  desk.choose("a", chosen);
  desk.send(open({ agent: "claude", model: "opus", effort: "high", background: 0, target }));
  for (let i = 0; i < 8; i++) {
    await new Promise(setImmediate);
    t.mock.timers.tick(5000);
  }
  assert.deepEqual([mallee.of("say").length, desk.box("a").text, desk.box("a").chosen, desk.box("a").sent.length], [0, "one", chosen, 0]);
});

test("A3: one taken back is saved in the box as it leaves the queue", async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }, { id: "q2", text: "second" }] });
  await desk.takeBack("a", "q1");
  await pass(1000);
  assert.deepEqual(mallee.asked.map((a) => a.method), ["draft"]);
  assert.deepEqual([mallee.draft, mallee.queue.map((w) => w.id)], ["first", ["q2"]]);
  assert.deepEqual([desk.box("a").text, desk.box("a").queue.map((w) => w.id)], ["first", ["q2"]]);
});

test("A3: not saved, it stays in the queue; the answer lost, it is still in the box", async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }] });
  mallee.told["draft"] = { error: "lost", code: "stream" };
  await desk.takeBack("a", "q1");
  await pass(1000);
  assert.deepEqual([desk.box("a").text, desk.box("a").queue.length], ["", 1]);
  const lost = later();
  mallee.told["draft"] = lost.answer;
  void desk.takeBack("a", "q1");
  await pass();
  [mallee.draft, mallee.queue] = ["first", []]; // it had arrived
  lost.give({ error: "lost", code: "stream" });
  mallee.told = {};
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
  assert.deepEqual([desk.box("a").sent.length, mallee.draft], [1, ""]);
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
  mallee.told = {};
  old.give({ result: { draft: "", queue: [], sent: [] } });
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
  assert.equal(mallee.draft, "two");
  const after = new Desk(mallee.ask, () => {}, kept);
  await after.load("a");
  assert.equal(after.box("a").sent[0]?.at, "sent", "first it is compared with the turns");
  await pass(5000);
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

test("B8: of two on their way only one that is named is said to have failed, and one whose turn is there after all is not offered again", async (t) => {
  const { desk, pass } = await setup(t);
  for (const text of ["one", "two"]) {
    desk.type("a", text);
    desk.send(open({ target }));
    await pass(1000);
  }
  desk.failed("a", "It could not be typed.");
  assert.deepEqual([desk.box("a").sent.map((s) => s.at), desk.box("a").error], [["sent", "sent"], "It could not be typed."]);
  desk.failed("a", "It could not be typed.", desk.box("a").sent[1]?.key);
  assert.deepEqual(desk.box("a").sent.map((s) => [s.text, s.at]), [["one", "sent"], ["two", "failed"]]);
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
  assert.deepEqual([mallee.of("say").length, mallee.of("say")[0]?.["pressed"], desk.box("a").holds, desk.box("a").sent.length], [1, undefined, "A Stop holds it.", 0]);
  assert.deepEqual(desk.box("a").queue.map((w) => [w.id, w.held]), [["q1", undefined]], "still first, and it can be sent");
  mallee.said = { result: { through: 3 } };
  await desk.next(open({ target, interrupted: true }));
  assert.deepEqual([mallee.of("say").length, mallee.of("say")[1]?.["pressed"], desk.box("a").holds], [2, true, undefined]);
});

test("a key noted under a thread's older name is asked for under the new one", async (t) => {
  const { mallee, pass } = await setup(t);
  const kept = memory();
  const before = new Desk(mallee.ask, () => {}, kept);
  await before.load("pane:1");
  mallee.told["say"] = new Promise(() => {}); // the window goes before it arrives
  before.type("pane:1", "one");
  before.send({ ...open({ target }), thread: "pane:1" });
  await pass();
  mallee.draft = ""; // nor did its draft
  mallee.told = {};
  const after = new Desk(mallee.ask, () => {}, kept);
  after.wasCalled("pane:1", "named");
  await after.load("named");
  await pass(1000);
  assert.deepEqual([after.box("named").text, mallee.draft], ["one", "one"]);
});

test("sent again where nobody knew, a sure refusal doesn't make it surely unsent", async (t) => {
  const { desk, mallee, pass } = await setup(t, { said: { error: "lost", code: "maybe" } });
  desk.type("a", "one");
  desk.send(open({ target }));
  await pass(1000);
  mallee.said = { error: "It works on something.", code: "busy" };
  desk.again(open({ target }), desk.box("a").sent[0]?.key ?? "");
  await pass(1000);
  assert.deepEqual([desk.box("a").sent.map((s) => s.at), desk.box("a").text, mallee.draft, mallee.keeps.sent.length], [["maybe"], "", "", 1]);
  desk.failed("a", "It ended.", desk.box("a").sent[0]?.key);
  assert.equal(desk.box("a").sent[0]?.at, "maybe");
});

test("a start nobody knows of stands beside the box, and this window's own can be asked for again as the same one", async (t) => {
  const { mallee, pass } = await setup(t);
  mallee.keeps.sent = [{ key: "theirs", text: "Begin there", seen: 0 }];
  const desk = new Desk(mallee.ask, () => {}, memory());
  await desk.load("new");
  await pass(5000);
  assert.deepEqual([desk.box("new").text, desk.box("new").sent.map((s) => [s.text, s.at])], ["", [["Begin there", "maybe"]]]);
  const kept = memory();
  mallee.told["start"] = { error: "lost", code: "maybe" };
  await new Desk(mallee.ask, () => {}, kept).starts({ machine: "macbook", project: "p1", agent: "claude", model: "", effort: "", text: "Begin here" });
  const key = mallee.asked.find((a) => a.method === "start")?.key ?? "";
  mallee.keeps.say({ thread: "new", text: "Begin here" }, key);
  const after = new Desk(mallee.ask, () => {}, kept);
  await after.load("new");
  assert.deepEqual([after.box("new").text, after.box("new").sent.filter((s) => after.own(s.key)).length, after.undecided?.text], ["", 1, "Begin here"]);
  assert.deepEqual([after.own(key), after.own("theirs")], [true, false]);
});

test("what was typed just before the window went is there again, over the draft it was typed over", async (t) => {
  const { mallee, pass } = await setup(t);
  const kept = memory();
  const before = new Desk(async (method, params, key) => (method === "draft" && mallee.draft !== "" ? new Promise(() => {}) : mallee.ask(method, params, key)), () => {}, kept);
  await before.load("a");
  before.type("a", "Count");
  await pass(1000);
  before.type("a", "Count the plums");
  before.flush();
  const after = new Desk(mallee.ask, () => {}, kept);
  await after.load("a");
  await pass(1000);
  assert.deepEqual([after.box("a").text, mallee.draft], ["Count the plums", "Count the plums"]);
  after.type("a", "");
  await pass(1000);
  const last = new Desk(mallee.ask, () => {}, kept);
  await last.load("a");
  assert.equal(last.box("a").text, "");
});

for (const [method, last] of [["queue", true], ["queue", false], ["say", true], ["say", false], ["start", true], ["start", false]] as const) test(`${method} never arrives${last ? "" : ", nor what the window saves as it closes"}: its words are in one place`, async (t) => {
  const { mallee, pass } = await setup(t);
  const kept = memory();
  let gone = false;
  const before = new Desk(async (m, params, key) => (m === method || gone ? new Promise(() => {}) : mallee.ask(m, params, key)), () => {}, kept);
  const at = method === "start" ? "new" : "a";
  await before.load(at);
  before.type(at, "Count the plums");
  if (method === "queue") void before.wait(open({ target, busy: true }));
  else if (method === "say") before.send(open({ target }));
  else void before.starts({ machine: "macbook", project: "p1", agent: "claude", model: "", effort: "", text: "Count the plums" });
  await pass(1000);
  before.flush();
  await pass(1000);
  assert.equal(mallee.draft, "Count the plums", "the only copy stays");
  if (last) before.closes();
  gone = true;
  await pass();
  const after = new Desk(mallee.ask, () => {}, kept);
  await after.load(at);
  await pass(1000);
  const box = after.box(at);
  assert.deepEqual([box.text, box.sent.length, box.queue.length, mallee.draft, after.begin.at], ["Count the plums", 0, 0, "Count the plums", "idle"]);
});

test("a start that began while its answer was lost stands beside the box, not in it", async (t) => {
  const { mallee, pass } = await setup(t);
  const kept = memory();
  const before = new Desk(async (m, params, key) => (m === "start" ? ((mallee.draft = ""), mallee.keeps.say({ thread: "new", text: "Begin" }, key ?? ""), (mallee.keeps.sent = []), new Promise(() => {})) : mallee.ask(m, params, key)), () => {}, kept);
  await before.load("new");
  before.type("new", "Begin");
  void before.starts({ machine: "macbook", project: "p1", agent: "claude", model: "", effort: "", text: "Begin" });
  await pass(1000);
  const after = new Desk(mallee.ask, () => {}, kept);
  await after.load("new");
  await pass(1000);
  assert.deepEqual([after.box("new").text, after.box("new").sent.map((s) => [s.text, s.at]), mallee.draft], ["", [["Begin", "maybe"]], ""]);
  after.type("new", "Another");
  mallee.told["start"] = { result: { thread: "t1" } };
  assert.ok(after.undecided);
  assert.equal(await after.starts(after.undecided), "t1");
  assert.deepEqual([after.box("new").text, after.box("new").sent.length, after.box("t1").sent.length], ["Another", 0, 1]);
});

test("typed over a draft that another window wrote meanwhile: both are there", async (t) => {
  const { mallee, pass } = await setup(t);
  const kept = memory();
  const before = new Desk(async (m, params, key) => (m === "draft" ? new Promise(() => {}) : mallee.ask(m, params, key)), () => {}, kept);
  await before.load("a");
  before.type("a", "here");
  before.flush();
  mallee.draft = "there";
  const after = new Desk(mallee.ask, () => {}, kept);
  await after.load("a");
  await pass(1000);
  assert.deepEqual([after.box("a").text, mallee.draft], ["there\n\nhere", "there\n\nhere"]);
});

test("closed while a waiting one goes, or an unsure one is sent again, or one is taken back: each is in one place", async (t) => {
  const { mallee, pass } = await setup(t);
  const kept = memory();
  let never: string | undefined;
  const window = (): Desk => new Desk(async (m, params, key) => (m === never && !("left" in params) ? new Promise(() => {}) : mallee.ask(m, params, key)), () => {}, kept);
  const places = async (): Promise<unknown> => {
    never = undefined;
    const after = window();
    await after.load("a");
    await pass(5000);
    const box = after.box("a");
    return [box.text, box.sent.map((s) => [s.text, s.at]), box.queue.map((w) => w.text), mallee.draft];
  };
  mallee.queue = [{ id: "q1", text: "one" }];
  let desk = window();
  await desk.load("a");
  never = "say";
  void desk.next(open({ target }));
  await pass();
  desk.closes();
  await pass();
  assert.deepEqual(await places(), ["", [], ["one"], ""], "it waits still");

  mallee.queue = [];
  mallee.keeps.sent = [{ key: "older-one", text: "two", seen: 0 }];
  desk = window();
  await desk.load("a");
  await pass(5000);
  never = "say";
  desk.again(open({ target }), "older-one");
  await pass();
  desk.closes();
  await pass();
  assert.deepEqual(await places(), ["", [["two", "maybe"]], [], ""], "as unsure as before");

  mallee.keeps.sent = [];
  mallee.queue = [{ id: "q3", text: "three" }];
  desk = window();
  await desk.load("a");
  never = "draft";
  void desk.takeBack("a", "q3");
  await pass();
  never = undefined;
  desk.closes();
  await pass();
  assert.deepEqual(await places(), ["three", [], [], "three"], "taken back all the same");
});

/** A window that can be closed and opened again on what it remembers, and whose line does as it is told to: `never`: the
 *  call doesn't arrive. `lost`: it does, and its answer doesn't. */
async function windows(t: TestContext) {
  const { mallee, pass } = await setup(t);
  const kept = memory();
  const line: Record<string, "never" | "lost" | "stream" | "unsaved" | "hangs" | undefined> = {};
  let here: object;
  const window = (): Desk => {
    const me = (here = {}); // (the one before is closed: it does nothing more)
    return new Desk(async (method, params, key) => {
      const how = line[method];
      if (how === "hangs" || here !== me) return new Promise(() => {});
      if (how !== undefined && how !== "lost") return read(JSON.stringify({ error: "It broke.", code: how === "never" ? "maybe" : how }));
      const told = await mallee.ask(method, params, key);
      return how === "lost" ? read(JSON.stringify({ error: "It broke.", code: "maybe" })) : told;
    }, () => {}, { read: kept.read, write: (text) => void (here === me && kept.write(text)) });
  };
  const anew = async (thread = "a"): Promise<Desk> => {
    for (const method of Object.keys(line)) line[method] = undefined;
    const desk = window();
    await desk.load(thread);
    await pass(6000);
    return desk;
  };
  return { mallee, pass, line, window, anew, kept };
}

for (const thread of ["a", "new"]) for (const how of ["hangs", "unsaved", "stream"] as const) test(`typed in ${thread} before it is known what is kept (${how}): a reload has it, with what was there`, async (t) => {
  const { mallee, pass, line, window, anew } = await windows(t);
  mallee.draft = "Old draft";
  line["kept"] = how;
  const desk = window();
  void desk.load(thread);
  desk.type(thread, "Typed while loading");
  await pass(1000);
  desk.closes();
  // And once more, on top of what the first one noted.
  const second = window();
  void second.load(thread);
  second.type(thread, "And this");
  second.closes();
  assert.equal(mallee.draft, "Old draft");
  assert.equal((await anew(thread)).box(thread).text, "Old draft\n\nTyped while loading\n\nAnd this");
  assert.equal(mallee.draft, "Old draft\n\nTyped while loading\n\nAnd this");
});

test("a reload that finds what was typed over a draft keeps the newer one: a paragraph taken out stays out", async (t) => {
  const { mallee, window, anew } = await windows(t);
  mallee.draft = "One\n\nTwo";
  const desk = window();
  await desk.load("a");
  desk.type("a", "One");
  assert.equal((await anew()).box("a").text, "One");
});

const OWN = { error: "That is a command of the terminal app.", code: "command" };

for (const typed of ["", "Typed on"]) test(`one of mallee's own commands is back in the box, and says why${typed && ", before what was typed meanwhile"}: also after a reload, once`, async (t) => {
  const { mallee, pass, window, anew } = await windows(t);
  const say = later();
  mallee.told["say"] = say.answer;
  const desk = window();
  await desk.load("a");
  desk.type("a", "/inbox now");
  await pass(1000);
  desk.send(open({ target }));
  await pass(1000);
  if (typed) desk.type("a", typed);
  say.give(OWN);
  await pass(1000);
  const all = ["/inbox now", typed].filter(Boolean).join("\n\n");
  const is = (d: Desk): unknown[] => [d.box("a").text, d.box("a").sent, d.box("a").queue, mallee.draft];
  assert.deepEqual([...is(desk), desk.box("a").error], [all, [], [], all, OWN.error]);
  assert.deepEqual(is(await anew()), [all, [], [], all]);
  assert.equal(mallee.of("say").length, 1);
});

for (const how of ["no answer yet", "its answer lost", "refused, not saved yet"] as const) test(`one of mallee's own commands, and the window loaded again (${how}): it is in the box once`, async (t) => {
  const { mallee, pass, line, window, anew } = await windows(t);
  mallee.told["say"] = OWN;
  const desk = window();
  await desk.load("a");
  desk.type("a", "/clear");
  if (how === "no answer yet") line["say"] = "hangs";
  if (how === "its answer lost") line["say"] = "lost";
  if (how === "refused, not saved yet") line["draft"] = "hangs";
  desk.send(open({ target }));
  await pass(how === "refused, not saved yet" ? 0 : 1000);
  const after = await anew();
  assert.deepEqual([after.box("a").text, after.box("a").sent, mallee.draft], ["/clear", [], "/clear"]);
});

for (const how of ["lost", "never", "stream"] as const) test(`taken back while the line breaks (${how}): the words are in one place, and what is typed on is kept`, async (t) => {
  const { mallee, pass, line, window, anew } = await windows(t);
  mallee.draft = "Own words";
  mallee.queue = [{ id: "q1", text: "Waiting words" }];
  const desk = window();
  await desk.load("a");
  line["draft"] = how;
  void desk.takeBack("a", "q1");
  await pass(100);
  const places = (d: Desk): string => [d.box("a").text, ...d.box("a").queue.map((w) => w.text)].join("\n\n");
  assert.equal(places(desk), "Own words\n\nWaiting words");
  desk.type("a", `${desk.box("a").text}\n\nTyped on`);
  assert.deepEqual(places(await anew()).split("\n\n").sort(), ["Own words", "Typed on", "Waiting words"]);
  assert.deepEqual([mallee.draft, ...mallee.queue.map((w) => w.text)].join("\n\n").split("\n\n").sort(), ["Own words", "Typed on", "Waiting words"]);
});

for (const method of ["say", "queue"] as const) test(`${method} while what is kept can't be read: nothing goes, and the older draft stays`, async (t) => {
  const { mallee, pass, line, window, anew } = await windows(t);
  mallee.draft = "Old draft";
  line["kept"] = "unsaved";
  const desk = window();
  await desk.load("a");
  desk.type("a", "New words");
  if (method === "say") desk.send(open({ target }));
  else void desk.wait(open({ target, busy: true }));
  await pass(100);
  assert.deepEqual([mallee.of(method).length, mallee.draft], [0, "Old draft"]);
  assert.deepEqual(method === "say" ? desk.box("a").sent.map((s) => [s.text, s.at]) : desk.box("a").text, method === "say" ? [["New words", "failed"]] : "New words");
  // Read again after a while, both are there, and it can go.
  line["kept"] = undefined;
  await pass(6000);
  await pass(10);
  assert.deepEqual(mallee.draft.split("\n\n").sort(), ["New words", "Old draft"]);
  assert.deepEqual((await anew()).box("a").text.split("\n\n").sort(), ["New words", "Old draft"]);
});

test("a name given while what is kept is read: what was begun under the old one goes on under the new one", async (t) => {
  const { mallee, pass } = await setup(t);
  const kept = later();
  mallee.told["kept"] = kept.answer;
  const desk = new Desk(mallee.ask, () => {}, memory());
  void desk.load("a");
  desk.type("a", "Send this");
  desk.send(open({ target }));
  desk.type("a", "Typed after");
  desk.rename("a", "b");
  await pass();
  delete mallee.told["kept"];
  kept.give({ result: { draft: "", queue: [], sent: [] } });
  await pass(1000);
  const said = mallee.of("say");
  assert.deepEqual([said.length, said[0]?.["thread"], said[0]?.["draft"], desk.box("b").text], [1, "b", "Typed after", "Typed after"]);
  assert.equal(desk.box("a").text, "Typed after", "the old name is the same box");
});

test("one that waits goes by itself, once, though its agent comes to rest while the draft is still being saved", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  await desk.load("a");
  desk.look(open({ target, busy: true }));
  desk.type("a", "half");
  const saving = later();
  mallee.told["draft"] = saving.answer;
  await pass(600);
  desk.type("a", "Count them");
  void desk.wait(open({ target, busy: true }));
  await pass();
  desk.look(open({ target }));
  await pass();
  assert.equal(mallee.of("say").length, 0, "mallee doesn't know of it yet");
  delete mallee.told["draft"];
  saving.give({ result: true });
  await pass(100);
  assert.deepEqual([mallee.of("say").length, desk.box("a").queue.length, desk.box("a").error], [1, 0, undefined]);
});

test("the same words sent twice are two: one turn is of the first only, however often it is looked at", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  await desk.load("a");
  mallee.said = { result: { through: 0 } };
  for (let i = 0; i < 2; i++) {
    desk.type("a", "go on");
    desk.send(open({ target }));
    await pass(50);
  }
  for (let i = 0; i < 3; i++) desk.look(open({ target }, [[1, "go on"]]));
  assert.equal(desk.box("a").sent.length, 1);
  desk.look(open({ target }, [[1, "go on"], [2, "go on"]]));
  assert.equal(desk.box("a").sent.length, 0);
});

test("typed on while not connected, what is noted doesn't grow with each pause", async (t) => {
  const { pass, line, window, kept } = await windows(t);
  const desk = window();
  await desk.load("a");
  line["draft"] = "stream";
  for (let i = 1; i <= 10; i++) {
    desk.type("a", "x".repeat(100 * i));
    await pass(600);
  }
  assert.ok((kept.read() ?? "").length < 1500, kept.read());
});

test("one is lost on the way, and the next is sent before that is known: it doesn't go, and the first one's words stay in mallee's draft", async (t) => {
  const { mallee, pass, line, window, anew } = await windows(t);
  const desk = window();
  await desk.load("a");
  desk.type("a", "First");
  await pass(600);
  line["say"] = "never";
  line["kept"] = "unsaved";
  desk.send(open({ target }));
  await pass();
  line["say"] = undefined;
  desk.type("a", "Second");
  desk.send(open({ target }));
  await pass(100);
  assert.deepEqual([mallee.of("say").length, mallee.draft], [0, "First"]);
  assert.deepEqual((await anew()).box("a").text.split("\n\n").sort(), ["First", "Second"]);
});

const lost = (more: object = {}): Open => ({ ...open({ target }), refused: { error: "Another window has it.", code: "occupied", ...more } }) as Open;
const refuses = { error: "Another window has it.", code: "changed" };

for (const taken of [undefined, true]) test(`taken by ${taken ? "a phone or another app" : "another window"} before the draft was saved: it is shown here, and in the box once when it is back`, async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.draft = "Before";
  await desk.load("a");
  assert.deepEqual(desk.held("a"), [], "mallee has it: nothing to show");
  desk.type("a", "Before\n\nAnd more");
  mallee.told["draft"] = refuses;
  desk.look(lost({ taken }));
  await pass(1000);
  assert.deepEqual(desk.held("a"), [{ text: "Before\n\nAnd more", maybe: false }]);
  delete mallee.told["draft"];
  await desk.load("a");
  await pass(1000);
  assert.deepEqual([desk.box("a").text, mallee.draft, desk.held("a")], ["Before\n\nAnd more", "Before\n\nAnd more", []]);
});

for (const theirs of ["Before\n\nAnd more", "Before\n\nTheirs\n\nAnd more", "Before\n\nTheirs"]) test(`back here after the other window wrote ${JSON.stringify(theirs)}: each paragraph once`, async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.draft = "Before";
  await desk.load("a");
  desk.type("a", "Before\n\nAnd more");
  desk.look(lost());
  await pass(1000);
  mallee.draft = theirs;
  await desk.load("a");
  await pass(1000);
  assert.deepEqual(desk.box("a").text.split("\n\n").sort(), theirs === "Before\n\nAnd more" ? ["And more", "Before"] : ["And more", "Before", "Theirs"]);
  assert.equal(mallee.draft, desk.box("a").text);
});

test("one that wasn't sent, copied over to the other window: back here it stands once", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  await desk.load("a");
  mallee.said = refuses;
  desk.type("a", "Count them");
  desk.send(open({ target }));
  desk.look(lost());
  await pass(1000);
  assert.deepEqual(desk.held("a").map((h) => h.text), ["Count them"]);
  mallee.keeps.sent = [];
  mallee.draft = "Count them\n\nAnd more";
  await desk.load("a");
  await pass(1000);
  assert.deepEqual([desk.box("a").text, desk.box("a").sent.length], ["Count them\n\nAnd more", 0]);
});

test("a draft, or one that is to wait, still on its way as the thread is taken: it may be in the other window already", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  await desk.load("a");
  const saving = later();
  mallee.told["draft"] = saving.answer;
  desk.type("a", "On its way");
  await pass(600);
  desk.look(lost());
  assert.deepEqual(desk.held("a"), [{ text: "On its way", maybe: true }]);
  saving.give({ result: true });
  await pass();
  assert.deepEqual(desk.held("a"), [], "it did arrive");

  delete mallee.told["draft"];
  mallee.draft = "On its way";
  await desk.load("a");
  await pass(1000);
  mallee.told["queue"] = later().answer;
  void desk.wait(open({ target, busy: true }));
  await pass(50);
  assert.equal(mallee.of("queue").length, 1);
  desk.look(lost());
  assert.deepEqual(desk.held("a"), [{ text: "On its way", maybe: true, going: true }]);
});

test("nothing goes by itself from a window that lost its thread, nor as it is used there again", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  await desk.load("a");
  desk.look(open({ target, busy: true }));
  desk.type("a", "Later");
  void desk.wait(open({ target, busy: true }));
  await pass(100);
  desk.look(lost());
  desk.look({ ...lost(), state: open({ target }).state } as Open);
  await pass(10000);
  await desk.load("a");
  desk.look(open({ target }));
  await pass(10000);
  assert.deepEqual([mallee.of("say").length, desk.box("a").queue.map((w) => w.text)], [0, ["Later"]]);
});

test("one its agent refused is with mallee as not sent, and so in the other window: here it isn't said to be only here", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  await desk.load("a");
  mallee.said = { error: "It works on something.", code: "busy" };
  mallee.told["draft"] = refuses;
  desk.type("a", "Count them");
  desk.send(open({ target }));
  await pass();
  desk.look(lost());
  await pass(1000);
  assert.deepEqual(desk.held("a"), [{ text: "Count them", maybe: true }]);
});

test("closed as it takes one back whose sending has no answer: the words are in one place", async (t) => {
  const { pass, line, window, anew } = await windows(t);
  const desk = window();
  await desk.load("a");
  desk.type("a", "Count them");
  await pass(1000);
  line["queue"] = "lost";
  line["kept"] = "never";
  void desk.wait(open({ target, busy: true }));
  await pass(50);
  void desk.takeBack("a", desk.box("a").queue[0]?.id ?? "");
  await pass();
  desk.closes();
  await pass();
  const { text, queue } = (await anew()).box("a");
  assert.deepEqual([text, ...queue.map((w) => w.text)].filter(Boolean), ["Count them"]);
});

test("used here again: nothing is saved over what the other window wrote before that is read", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  await desk.load("a");
  mallee.said = { result: { through: 0 } };
  desk.type("a", "Count them");
  desk.send(open({ target }));
  await pass(100);
  desk.look(lost());
  mallee.draft = "Theirs";
  const reading = later();
  mallee.told["kept"] = reading.answer;
  void desk.load("a");
  desk.look(open({ target }, [[1, "Count them"]]));
  await pass(1000);
  assert.equal(mallee.draft, "Theirs");
  delete mallee.told["kept"];
  reading.give({ result: { draft: "Theirs", queue: [], sent: [] } });
  await pass(1000);
  assert.deepEqual([desk.box("a").text, mallee.draft], ["Theirs", "Theirs"]);
});

test("taken back while it waits, and told as doubtful before that goes: it stays where it is", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.queue = [{ id: "q1", text: "Later" }];
  await desk.load("a");
  const saving = later();
  mallee.told["draft"] = saving.answer;
  desk.type("a", "Mine");
  await pass(600);
  const back = desk.takeBack("a", "q1");
  await pass();
  mallee.queue = [{ id: "q1", text: "Later", held: "It may be there.", maybe: true }];
  delete mallee.told["draft"];
  mallee.draft = "Mine";
  saving.give({ result: true });
  await back;
  await pass(1000);
  assert.ok(mallee.of("draft").every((d) => d["anyway"] === undefined));
  assert.deepEqual([desk.box("a").text, desk.box("a").queue.map((w) => w.maybe)], ["Mine", [true]]);
});

test("sent as it is used here again, before the draft that was copied over is read: its words don't come into the box as well", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  await desk.load("a");
  desk.type("a", "One");
  desk.look(lost());
  mallee.draft = "One";
  const reading = later();
  mallee.told["kept"] = reading.answer;
  void desk.load("a");
  desk.type("a", "One\n\nTwo");
  desk.send(open({ target }));
  delete mallee.told["kept"];
  reading.give({ result: { draft: "One", queue: [], sent: [] } });
  await pass(1000);
  assert.deepEqual([desk.box("a").text, mallee.draft, mallee.of("say").map((s) => s["text"])], ["", "", ["One\n\nTwo"]]);
});

for (const reload of [false, true]) test(`refused, its answer lost, and put back into the draft by the other window: ${reload ? "after a reload" : "used here again"} it is in the box`, async (t) => {
  const { mallee, pass, line, window, anew } = await windows(t);
  let desk = window();
  await desk.load("a");
  desk.type("a", "Count them");
  await pass(600);
  line["say"] = "lost";
  line["kept"] = "stream";
  mallee.said = { error: "It works on something.", code: "busy" };
  desk.send(open({ target }));
  await pass(50);
  desk.look(lost());
  // The other window has it as not sent: back into its box, and mallee needn't keep it.
  mallee.keeps.sent = [];
  mallee.draft = "Count them";
  line["kept"] = undefined;
  if (reload) desk = await anew();
  else await desk.load("a");
  await pass(1000);
  assert.deepEqual([desk.box("a").text, desk.box("a").sent.length, mallee.draft], ["Count them", 0, "Count them"]);
});

for (const arrives of [false, true]) test(`closed as one is taken back whose \`queue\` ${arrives ? "arrived without an answer" : "never arrived"}: all words are in one place`, async (t) => {
  const { mallee, pass, line, window, anew } = await windows(t);
  const desk = window();
  await desk.load("a");
  desk.type("a", "Count them");
  await pass(600);
  if (arrives) mallee.told["queue"] = later().answer;
  else line["queue"] = "hangs";
  void desk.wait(open({ target, busy: true }));
  await pass(50);
  const [waits] = desk.box("a").queue;
  if (arrives) mallee.keeps.wait({ thread: "a", target, text: "Count them", draft: "", n: 2 }, waits?.id ?? "");
  void desk.takeBack("a", waits?.id ?? "");
  desk.type("a", "And this");
  await pass();
  desk.closes();
  await pass();
  delete mallee.told["queue"];
  // As mallee has it, for a window that remembers nothing.
  assert.deepEqual([...mallee.draft.split("\n\n"), ...mallee.queue.map((w) => w.text)].sort(), ["And this", "Count them"]);
  const { text, queue } = (await anew()).box("a");
  assert.deepEqual([...text.split("\n\n"), ...queue.map((w) => w.text)].sort(), ["And this", "Count them"]);
});

for (const how of ["lost", "closed"] as const) test(`taken back into a draft that reads as an older one (${how}): the words are not wiped as that one`, async (t) => {
  const { mallee, pass, line, window, anew } = await windows(t);
  const desk = window();
  await desk.load("a");
  desk.type("a", "Count them");
  await pass(600);
  void desk.wait(open({ target, busy: true }));
  await pass(50);
  // (a draft that read the same and had no answer)
  line["draft"] = "never";
  desk.type("a", "Count them");
  await pass(600);
  desk.type("a", "");
  await pass(600);
  line["draft"] = "lost";
  if (how === "lost") line["kept"] = "stream";
  void desk.takeBack("a", desk.box("a").queue[0]?.id ?? "");
  if (how === "closed") {
    await Promise.resolve();
    desk.closes();
  }
  await pass(50);
  assert.deepEqual([mallee.draft, mallee.queue.length], ["Count them", 0]);
  assert.equal((await anew()).box("a").text, "Count them");
  assert.equal(mallee.draft, "Count them");
});

test("closed as one is to be taken back that has just gone: what was typed beside it is saved all the same", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.queue = [{ id: "q1", text: "Now" }, { id: "q2", text: "Later" }];
  await desk.load("a");
  mallee.told["say"] = later().answer;
  void desk.next(open({ target }));
  desk.type("a", "And this");
  void desk.takeBack("a", "q2");
  await pass(100);
  assert.equal(mallee.of("draft").length, 0, "nothing is saved while one is on its way");
  mallee.queue = [];
  desk.closes();
  await pass();
  assert.equal(mallee.draft, "And this");
});

test("taken back, and gone meanwhile: what was typed beside it is saved all the same, before that is refused", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.queue = [{ id: "q1", text: "Later" }];
  await desk.load("a");
  mallee.queue = [];
  mallee.told["kept"] = later().answer;
  desk.type("a", "And this");
  void desk.takeBack("a", "q1");
  await pass(100);
  assert.equal(mallee.draft, "And this");
});

test("sent, and no answer yet as the thread is taken: where its thread isn't shown it may have been sent, not 'Not sent'", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  await desk.load("a");
  mallee.said = later().answer;
  desk.type("a", "Count them");
  desk.send(open({ target }));
  await pass(100);
  desk.look(lost());
  assert.deepEqual([desk.held("a"), desk.held("a", true)], [[], [{ text: "Count them", maybe: true, going: true }]]);
});

for (const own of ["", "Own words"]) for (const how of ["not sent yet", "never arrives", "arrived, no answer", "arrives after the closing save"] as const) for (const closing of ["never", undefined] as const) test(`typed after a take-back (${how}${own && ", beside own words"}), then a reload${closing ? " whose last save is lost" : ""}: nothing of it is lost`, async (t) => {
  const { mallee, pass, line, window, anew } = await windows(t);
  mallee.draft = own;
  mallee.queue = [{ id: "q1", text: "Taken back" }];
  const desk = window();
  await desk.load("a");
  const more = own === "" ? "Typed after" : `${own}\n\nTyped after`;
  line["draft"] = how === "arrived, no answer" ? "lost" : "hangs";
  if (how === "arrived, no answer") line["kept"] = "hangs";
  void desk.takeBack("a", "q1");
  if (how !== "not sent yet") await pass(100);
  desk.type("a", more);
  line["draft"] = closing;
  desk.closes();
  await pass();
  // (what left before the closing save comes behind it, and is refused as older)
  if (how === "arrives after the closing save") mallee.keeps.save({ thread: "a", text: own === "" ? "Taken back" : `${own}\n\nTaken back`, unqueue: ["q1"], n: 1 });
  const { text, queue } = (await anew()).box("a");
  const all = [...text.split("\n\n"), ...queue.map((w) => w.text)].filter((p) => p !== "").sort();
  assert.deepEqual(all, [...(own === "" ? [] : [own]), "Taken back", "Typed after"]);
});

/** What a window that remembers nothing finds after this one was closed for good. */
async function found(mallee: Mallee, pass: (ms?: number) => Promise<void>): Promise<string[]> {
  const next = new Desk(mallee.ask, () => {}, memory());
  await next.load("a");
  await pass(50);
  const { text, sent, queue } = next.box("a");
  return [...text.split("\n\n"), ...sent.map((s) => s.text), ...queue.map((w) => w.text)].filter((t) => t !== "").sort();
}

for (const first of ["lost", "never"] as const) for (const reads of ["never", "unsaved", "stream", "hangs"] as const) test(`sent (${first}), what is kept not read since (${reads}), typed on and closed for good: nothing is lost`, async (t) => {
  const { mallee, pass, line, window } = await windows(t);
  const desk = window();
  await desk.load("a");
  mallee.said = { result: { through: 0 } };
  desk.type("a", "First");
  await pass(600);
  line["say"] = first;
  line["kept"] = reads;
  desk.send(open({ target }));
  await pass(50);
  desk.type("a", "Typed since");
  await pass(2000);
  desk.closes();
  await pass(50);
  assert.deepEqual(await found(mallee, pass), ["First", "Typed since"]);
});

// (Not where the take-back's answer is lost and nothing was read since, or where it arrived and has no answer yet: what
// was typed after it is then in this tab's memory alone.)
for (const [how, reads] of [["lost", undefined], ["never", undefined], ["hangs", undefined], ["hangs", "never"]] as const) test(`taken back (${how})${reads ? ", what is kept can't be read" : ""}, typed on and closed for good: nothing is lost`, async (t) => {
  const { mallee, pass, line, window } = await windows(t);
  const desk = window();
  await desk.load("a");
  desk.type("a", "Waiting");
  void desk.wait(open({ target, busy: true }));
  await pass(100);
  line["kept"] = reads;
  line["draft"] = how;
  void desk.takeBack("a", desk.box("a").queue[0]?.id ?? "");
  await pass(20);
  line["draft"] = undefined;
  desk.type("a", [desk.box("a").text, "Typed since"].filter(Boolean).join("\n\n"));
  await pass(50);
  desk.closes();
  await pass(50);
  assert.deepEqual(await found(mallee, pass), ["Typed since", "Waiting"]);
});

for (const how of ["sent", "to wait"] as const) for (const reads of ["never", "hangs"] as const) test(`one waits, a second is ${how} and never arrives, what is kept ${reads === "never" ? "can't be read" : "has no answer"}, typed on and closed for good: nothing is lost`, async (t) => {
  const { mallee, pass, line, window } = await windows(t);
  mallee.queue = [{ id: "q1", text: "First waits" }];
  const desk = window();
  await desk.load("a");
  desk.type("a", "Second");
  await pass(600);
  line[how === "sent" ? "say" : "queue"] = "never";
  line["kept"] = reads;
  if (how === "sent") desk.send(open({ target }));
  else void desk.wait(open({ target, busy: true }));
  await pass(50);
  desk.type("a", "Typed on");
  await pass(2000);
  desk.closes();
  await pass(50);
  assert.deepEqual(await found(mallee, pass), ["First waits", "Second", "Typed on"]);
});

/** A field as in the page: a change is drawn 16 ms later, or at once where the desk says so, and a key gives all that it
 *  shows with that key. */
async function field(t: TestContext, more: Partial<Mallee> = {}, thread = "a") {
  const { mallee, pass } = await setup(t, more);
  let at = thread;
  let shown = "";
  let still = false;
  let draws = 0;
  const shows = (): void => void (([shown, still] = [desk.box(at).text, at === "new" && desk.begin.at === "starting"]), draws++);
  const desk: Desk = new Desk(mallee.ask, (now) => void (now ? shows() : setTimeout(shows, 16)), memory());
  const key = (typed: string): void => void (still || ((shown += typed), desk.type(at, shown)));
  await desk.load(at);
  await pass(100);
  return { desk, mallee, pass, key, all: () => desk.box(at).text, goes: (to: string) => void (at = to), draws: () => draws };
}

type Way = Awaited<ReturnType<typeof field>>;
/** All that the page itself puts into the box or takes out of it: up to the very moment before a key. */
const WAYS: Record<string, [does: (way: Way) => Promise<void>, box: string]> = {
  "taken back": [async ({ desk, mallee, key, pass }) => {
    mallee.queue = [{ id: "q1", text: "X" }];
    await desk.load("a");
    key("Own");
    await pass(1000);
    await desk.takeBack("a", "q1");
  }, "Own\n\nXk"],
  "the draft that is kept arrives": [async ({ desk, mallee }) => {
    mallee.draft = "X";
    await desk.load("a");
  }, "Xk"],
  "the draft that is kept arrives as somebody types": [async ({ desk, mallee, key }) => {
    const kept = later();
    mallee.draft = "X";
    mallee.told["kept"] = kept.answer;
    const loads = desk.load("a");
    key("Own");
    delete mallee.told["kept"];
    kept.give({ result: { draft: "X", queue: [], sent: [] } });
    await loads;
  }, "X\n\nOwnk"],
  "used here again, with another draft": [async ({ desk, mallee, key, pass }) => {
    key("Own");
    await pass(1000);
    desk.look(lost());
    mallee.draft = "Own\n\nX";
    await desk.load("a");
  }, "Own\n\nXk"],
  "one that failed is put back": [async ({ desk, mallee, key, pass }) => {
    mallee.said = { error: "It is busy.", code: "busy" };
    key("X");
    desk.send(open({ target }));
    await pass(100);
    key("Own");
    await pass(100);
    desk.back("a", desk.box("a").sent[0]?.key ?? "");
  }, "X\n\nOwnk"],
  "back after a refusal": [async ({ desk, mallee, key }) => {
    mallee.told["queue"] = { error: "Not kept.", code: "unsaved" };
    key("X");
    await desk.wait(open({ target, busy: true }));
  }, "Xk"],
  "stopped before it began with these": [async ({ desk, mallee }) => {
    mallee.told["interrupt"] = { result: { taken: true } };
    await desk.stop(open({ target, busy: true, pending: "X" }));
  }, "Xk"],
  "sent": [async ({ desk, key, pass }) => {
    key("X");
    await pass(1000);
    desk.send(open({ target }));
  }, "k"],
  "to wait": [async ({ desk, key, pass }) => {
    key("X");
    await pass(1000);
    void desk.wait(open({ target, busy: true }));
  }, "k"],
  "named": [async ({ desk, key, pass, goes }) => {
    key("X");
    await pass(1000);
    goes("b");
    desk.rename("a", "b");
  }, "Xk"],
};
for (const [way, [does, box]] of Object.entries(WAYS)) test(`a key in the moment before the page draws again (${way}) undoes nothing`, async (t) => {
  const all = await field(t);
  await does(all);
  all.key("k");
  assert.equal(all.all(), box);
});

test("a key as a new thread starts, and as it began, brings none of its words back", async (t) => {
  const start = later();
  const { desk, mallee, pass, key, all } = await field(t, {}, "new");
  mallee.told["start"] = start.answer;
  key("X");
  await pass(1000);
  const starts = desk.starts({ machine: "macbook", project: "p1", agent: "claude", model: "", effort: "", text: "X" });
  key("k");
  assert.equal(all(), "X");
  await pass(100);
  start.give({ result: { thread: "t1" } });
  await starts;
  key("k");
  assert.equal(all(), "k");
});

test("what the person types is not drawn key by key", async (t) => {
  const { key, draws } = await field(t);
  const before = draws();
  for (const k of "Count") key(k);
  assert.equal(draws(), before);
});

test("opened under a name that was given to another: the one it was given to is saved as the window closes", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  desk.rename("a", "b");
  await pass(100);
  mallee.told["kept"] = later().answer;
  void desk.load("a");
  mallee.asked = [];
  desk.type("b", "Typed");
  desk.closes();
  await pass();
  assert.deepEqual(mallee.of("draft").map((d) => [d["thread"], d["text"]]), [["b", "Typed"]]);
});

test("typed while what is kept is read, and that is lost on the way: it is read again, and saved", async (t) => {
  const { mallee, pass, line, window } = await windows(t);
  line["kept"] = "never";
  const desk = window();
  void desk.load("a");
  desk.type("a", "Typed");
  await pass(1000);
  line["kept"] = undefined;
  for (let i = 0; i < 20; i++) await pass(1000);
  assert.equal(mallee.draft, "Typed");
});

test("where it isn't sure that the agent is done, what waits says so, can be sent, and is tried now and then", async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }], said: { error: "It isn't sure.", code: "unsure" } });
  desk.look(open({ target, busy: true }));
  desk.look(open({ target }));
  await pass(20_000);
  assert.deepEqual([mallee.of("say").length, desk.box("a").holds, desk.box("a").queue[0]?.held, desk.box("a").error], [1, "It isn't sure.", undefined, undefined]);
  await pass(12_000);
  assert.equal(mallee.of("say").length, 2);
  mallee.said = { result: { through: 3 } };
  await desk.next(open({ target }));
  assert.deepEqual([mallee.of("say").length, mallee.of("say")[2]?.["pressed"], desk.box("a").holds, desk.box("a").queue.length], [3, true, undefined, 0]);
});

test("words given back where a thread is gone are called unsent only if that is sure, and stand there once", async (t) => {
  const { desk, pass } = await setup(t, { queue: [{ id: "q1", text: "Then the prices" }] });
  assert.deepEqual(desk.unsaid("a"), { text: "Then the prices", sure: true });
  void desk.takeBack("a", "q1");
  assert.equal(desk.unsaid("a").text, "Then the prices", "on its way back it is in the box already");
  await pass(1000);
  desk.type("a", "");
  await pass(1000);
  desk.type("a", "Count the till");
  desk.send(open());
  await pass(500);
  desk.type("a", "And the shelves");
  await pass(5000);
  assert.deepEqual(desk.unsaid("a"), { text: "Count the till\n\nAnd the shelves", sure: false }, "sent, and no sign of it");
});

for (const [what, threads, failed, sent] of [
  ["archived, in no list, it fails", [], true, 0],
  ["its row still says that it works", [{ thread: "a", state: "working" }], true, 0],
  ["its state doesn't know, its row does", [{ thread: "a", state: "failed" }], undefined, 0],
  ["new, in no list yet, it is done", [], false, 1],
  ["new, in no list yet, and nobody says that it failed", [], undefined, 1],
] as const) test(`what waits as the open thread comes to rest (${what}): ${sent} sent`, async (t) => {
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "Then the prices" }] });
  let world: World = ask({}, "a");
  const hear = (line: object): void => {
    world = apply(world, read<FromServer>(JSON.stringify(line)));
    if (world.open) desk.look(world.open, endedEarly(world.open, find(world.threads, world.open.thread)));
  };
  hear({ event: "home", host: "macbook", threads });
  hear({ event: "opened", thread: "a" });
  hear({ event: "reset", count: 0 });
  hear({ ...open({ target, busy: true }).state, ...(failed !== undefined && { failed: false }) });
  hear({ ...open({ target }).state, ...(failed !== undefined && { failed }) });
  await pass(1000);
  assert.equal(mallee.of("say").length, sent);
  assert.equal(desk.box("a").queue.length, 1 - sent, "it waits, or it went");
});

test("one that waits and may be half typed isn't called unsent", async (t) => {
  const { desk } = await setup(t, { queue: [{ id: "q1", text: "Then the prices", held: "It may be half typed." }] });
  assert.deepEqual(desk.unsaid("a"), { text: "Then the prices", sure: false });
});

const GO = "Go on from where you stopped.";
const FIRST: [number, string][] = [[2, "Count the till"]];
test("C21: an agent that ended goes on once: the list may still say that it ended as the words are there", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  desk.look(open({}, FIRST), true);
  desk.goOn(open({}, FIRST));
  desk.goOn(open({}, FIRST));
  await pass(1000);
  desk.look(open({}, [[4, GO]]), true);
  assert.deepEqual([desk.box("a").sent.length, desk.box("a").goes?.length], [0, 1]);
  desk.goOn(open({}, FIRST));
  desk.look(open({ target, busy: true }, [[4, GO]]), true); // at work, and the list still lags
  desk.look(open({}, [[4, GO]]), true);
  desk.look(open({}, [[4, GO]])); // not in the list for a moment
  desk.goOn(open({}, FIRST));
  await pass(1000);
  assert.equal(mallee.of("say").length, 1);
  desk.look(open({}, [[4, GO]]), false);
  desk.look(open({}, [[4, GO]]), true);
  desk.goOn(open({}, [[4, GO]]));
  await pass(1000);
  assert.equal(mallee.of("say").length, 2, "seen to go on, and ended once more");
});

test("to go on from elsewhere waits for what was sent before, and isn't sent behind words nobody knows of", async (t) => {
  const mallee = new Mallee();
  mallee.keeps.say({ thread: "a", text: "Then the prices", draft: "", over: [] }, "one-press");
  const { answer, give } = later();
  mallee.told["kept"] = answer;
  const desk = new Desk(mallee.ask, () => {}, memory());
  void desk.load("a");
  const ended = open({}, FIRST);
  desk.look(ended, true);
  const goes = desk.reached("a").then((known) => { if (known) desk.goOn(ended); return known; });
  t.mock.timers.enable({ apis: ["setTimeout"] });
  await new Promise(setImmediate);
  assert.equal(mallee.of("say").length, 0);
  give({ result: mallee.keeps.kept() });
  assert.equal(await goes, true);
  await new Promise(setImmediate);
  assert.deepEqual([desk.box("a").sent.map((s) => s.text), mallee.of("say").length], [["Then the prices"], 0]);
});

test("C21: nor does it go on behind words that were typed; where these surely weren't sent, it can", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  desk.look(open({}, FIRST), true);
  desk.type("a", "Try the other shelf");
  desk.send(open({}, FIRST));
  await pass(1000);
  desk.look(open({}, [[4, "Try the other shelf"]]), true);
  desk.goOn(open({}, FIRST));
  await pass(1000);
  assert.equal(mallee.of("say").length, 1);
  desk.look(open({}, [[4, "Try the other shelf"]]), false);
  desk.look(open({}, [[4, "Try the other shelf"]]), true);
  desk.goOn(open({}, FIRST));
  await pass(1000);
  desk.failed("a", "It did not start.");
  assert.equal(desk.box("a").goes?.length, 0);
  desk.back("a", desk.box("a").sent[0]?.key ?? "");
  desk.goOn(open({}, FIRST));
  await pass(1000);
  assert.equal(mallee.of("say").length, 3);
});

test("C22: words that began a thread are given back at once where it is gone", async (t) => {
  const { desk, pass } = await setup(t);
  desk.type("a", "Count the till");
  desk.send(open());
  await pass(500);
  assert.deepEqual(desk.unsaid("a"), { text: "Count the till", sure: false });
});

test("C21: a second message that was refused doesn't bring the button back while the first one went", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  desk.look(open({}, FIRST), true);
  desk.goOn(open({}, FIRST));
  await pass(1000);
  desk.look(open({}, [[4, GO]]), true);
  mallee.said = { error: "It works.", code: "busy" };
  desk.type("a", "And the lamps");
  desk.send(open({}, FIRST));
  await pass(1000);
  assert.equal(desk.box("a").sent[0]?.at, "failed");
  desk.back("a", desk.box("a").sent[0]?.key ?? "");
  desk.goOn(open({}, FIRST));
  await pass(1000);
  assert.equal(mallee.of("say").length, 2);
});

test("Go on names the turn it goes on from, and isn't offered where that isn't known", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  const begins = open({}, FIRST);
  assert.deepEqual([goesFrom(begins), goesFrom(open())], ["t2", undefined]);
  const bare = open({}, FIRST);
  for (const e of bare.entries ?? []) e.turn.at = "";
  assert.equal(goesFrom(bare), undefined);
  desk.look(bare, true);
  desk.goOn(bare);
  await pass(1000);
  assert.equal(mallee.of("say").length, 0);
  desk.look(begins, true);
  desk.goOn(begins);
  await pass(1000);
  assert.deepEqual(mallee.of("say").map((s) => [s["text"], s["goes_on"]]), [[GO, "t2"]]);
});

test("Go on that is refused leaves none of its words behind; the button stays away only where another was quicker", async (t) => {
  for (const [code, again] of [["busy", 2], ["went_on", 1]] as const) await t.test(code, async (t) => {
    const { desk, mallee, pass } = await setup(t, { said: { error: "No.", code } });
    const begins = open({}, FIRST);
    desk.look(begins, true);
    desk.type("a", "my own");
    desk.goOn(begins);
    await pass(1000);
    assert.deepEqual([desk.box("a").sent, desk.box("a").text, desk.box("a").error, mallee.draft], [[], "my own", "No.", "my own"]);
    desk.goOn(begins);
    await pass(1000);
    assert.equal(mallee.of("say").length, again);
  });
});

test("Go on of which nobody knows, pressed again, names the same turn, and isn't given back as the person's words", async (t) => {
  const { desk, mallee, pass } = await setup(t, { said: { error: "lost", code: "maybe" } });
  const begins = open({}, FIRST);
  desk.goOn(begins);
  await pass(1000);
  assert.deepEqual([desk.box("a").sent[0]?.at, desk.unsaid("a").text], ["maybe", ""]);
  desk.again(begins, desk.box("a").sent[0]?.key ?? "");
  await pass(1000);
  assert.deepEqual(mallee.of("say").map((s) => s["goes_on"]), ["t2", "t2"]);
});

test("opened again as its words are on their way, and closed: what was typed since is saved, with those named", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.said = new Promise(() => {});
  desk.type("a", "Sent");
  desk.send(open());
  await pass(10);
  desk.type("a", "Later");
  void desk.load("a");
  desk.closes();
  await pass(10);
  assert.equal(mallee.draft, "Later");
});

test("closed before anything was read: what was typed is joined with what is there", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = new Mallee();
  mallee.draft = "Theirs";
  mallee.told["kept"] = new Promise(() => {});
  const desk = new Desk(mallee.ask, () => {}, memory());
  void desk.load("a");
  desk.type("a", "Mine");
  desk.closes();
  await new Promise(setImmediate);
  assert.deepEqual([mallee.of("draft")[0]?.["over"], mallee.draft], [[], "Theirs\n\nMine"]);
});

test("another window wrote meanwhile: mallee's joined draft stands in the box, with what was typed until then", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.draft = "Theirs";
  const slow = later();
  desk.type("a", "Mine");
  mallee.told["draft"] = slow.answer;
  await pass(600);
  desk.type("a", "Mine, and more");
  delete mallee.told["draft"];
  slow.give({ result: { draft: "Theirs\n\nMine" } });
  await pass(10);
  assert.equal(desk.box("a").text, "Theirs\n\nMine, and more");
  await pass(1000);
  assert.equal(mallee.of("draft").at(-1)?.["text"], "Theirs\n\nMine, and more");
});

test("the thread's file was lost: the box stays, and is saved again", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  desk.type("a", "The only copy");
  await pass(1000);
  assert.equal(mallee.draft, "The only copy");
  mallee.keeps.loses();
  await desk.load("a");
  assert.equal(desk.box("a").text, "The only copy");
  await pass(1000);
  assert.equal(mallee.draft, "The only copy");
});

test("loaded again with a message that never arrived, where another window wrote: all of it is in one write", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = new Mallee();
  const notes = memory();
  notes.write(JSON.stringify({ notes: { a: [{ key: "k", text: "Before\n\nSent" }] }, typed: { a: { text: "", over: [{ text: "Before" }, { text: "" }], done: [] } } }));
  mallee.draft = "Theirs\n\nBefore";
  const desk = new Desk(mallee.ask, () => {}, notes);
  await desk.load("a");
  for (const { text } of mallee.of("draft") as { text: string }[]) assert.match(text, /Sent/, "no save leaves out what stands only here");
  assert.equal(mallee.draft, "Theirs\n\nBefore\n\nSent");
});

test("a start that can have begun is not called unsent, before its answer and without one", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  const slow = later();
  mallee.told["start"] = slow.answer;
  desk.type("new", "Plan the shop");
  void desk.starts({ machine: "macbook", project: "p1", agent: "claude", model: "", effort: "", text: "Plan the shop" });
  await pass(10);
  assert.deepEqual(desk.unsaid("new"), { text: "Plan the shop", sure: false });
  slow.give({ error: "The connection was lost on the way.", code: "maybe" });
  await pass(10);
  assert.deepEqual(desk.unsaid("new"), { text: "Plan the shop", sure: false });
});

test("on their way as the window was loaded again, and mallee can't be asked: the words are given back, perhaps not sent", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = new Mallee();
  const notes = memory();
  notes.write(JSON.stringify({ notes: { a: [{ key: "k", text: "Count the till" }] }, typed: {} }));
  mallee.told["kept"] = { error: "Not connected.", code: "stream" };
  const desk = new Desk(mallee.ask, () => {}, notes);
  await desk.load("a");
  assert.deepEqual([desk.unsaid("a"), desk.unsaved()], [{ text: "Count the till", sure: false }, ["a"]]);
});

test("typed in one thread with no connection, and another opened: the first is still told as not saved", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.told["draft"] = { error: "Not connected. Nothing was sent.", code: "stream" };
  desk.type("a", "Weigh the pears");
  await desk.load("b");
  await pass(1000);
  assert.deepEqual([desk.unsaved(), desk.unsaid("a").text], [["a"], "Weigh the pears"]);
});

test("'Go on' with no answer: closed or loaded again, its words get into no box and no draft", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = new Mallee();
  const notes = memory();
  const desk = new Desk(mallee.ask, () => {}, notes);
  await desk.load("a");
  const ended = open();
  ended.entries = [{ id: "1", before: false, turn: read(JSON.stringify({ n: 1, kind: "asked", text: "Count", at: "2026-01-01T10:00:00Z" })) }];
  desk.look(ended, true);
  mallee.told["say"] = new Promise(() => {});
  desk.goOn(ended);
  for (let i = 0; i < 9; i++) await new Promise(setImmediate);
  assert.equal(mallee.of("say").length, 1);
  const again = { read: () => kept, write: () => {} };
  const kept = notes.read();
  desk.closes();
  await new Promise(setImmediate);
  assert.equal(mallee.of("draft").some((p) => p["left"] !== undefined), false);
  const anew = new Desk(mallee.ask, () => {}, again);
  await anew.load("a");
  assert.deepEqual([anew.box("a").text, anew.box("a").sent.length, mallee.draft], ["", 0, ""]);
});

test("a 'Go on' that was refused in another window is nobody's words", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.keeps.sent = [{ key: "g", text: "Go on from where you stopped.", seen: 1, failed: "Somebody has gone on.", from: "2026-01-01T10:00:00Z" }];
  await desk.load("a");
  await pass(1000);
  assert.deepEqual([desk.box("a").sent.length, mallee.draft, mallee.keeps.sent.length], [0, "", 0]);
  // (the same sentence, by somebody)
  mallee.keeps.sent = [{ key: "h", text: "Go on from where you stopped.", seen: 1, failed: "It did not start." }];
  await desk.load("a");
  await pass(1000);
  assert.equal(mallee.draft, "Go on from where you stopped.");
});

for (const waits of [false, true]) test(`the thread's file was lost with ${waits ? "one that waits" : "one"} on its way: beside the box, never in it, and named to mallee once`, async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = new Mallee();
  const notes = memory();
  notes.write(JSON.stringify({ notes: { a: [{ key: "k", text: "Count the till" }] }, typed: {} }));
  if (waits) mallee.queue = [{ id: "k", text: "Count the till" }];
  mallee.keeps.loses();
  const desk = new Desk(mallee.ask, () => {}, notes);
  // (told twice, and with no answer to the save between)
  mallee.told["draft"] = { error: "The connection was lost on the way.", code: "maybe" };
  for (let i = 0; i < 2; i++) await desk.load("a");
  assert.deepEqual([desk.box("a").text, desk.box("a").sent.map((s) => [s.text, s.at])], ["", [["Count the till", "maybe"]]]);
  assert.match(notes.read() ?? "", /Count the till/, "noted until mallee has it");
  delete mallee.told["draft"];
  await desk.load("a");
  for (let i = 0; i < 40; i++) {
    t.mock.timers.tick(200);
    await new Promise(setImmediate);
  }
  assert.deepEqual([mallee.draft, mallee.keeps.sent.map((s) => s.text), desk.box("a").text, desk.box("a").sent.length], ["", ["Count the till"], "", 1]);
  assert.doesNotMatch(notes.read() ?? "", /Count the till/);
  const other = new Desk(mallee.ask, () => {}, memory());
  await other.load("a");
  assert.deepEqual([other.box("a").text, other.box("a").sent.map((s) => s.text)], ["", ["Count the till"]]);
});

test("not on its way yet as the window is loaded again, and another one wrote: its words stand once, before and after mallee is asked", async (t) => {
  const { mallee } = await setup(t);
  const notes = memory();
  const desk = new Desk(mallee.ask, () => {}, notes);
  await desk.load("a");
  mallee.told["draft"] = new Promise(() => {});
  desk.type("a", "Count the till");
  desk.flush();
  desk.send(open());
  for (let i = 0; i < 9; i++) await new Promise(setImmediate);
  assert.equal(desk.box("a").sent[0]?.at, "waits");
  delete mallee.told["draft"];
  mallee.draft = "Other words";
  const anew = new Desk(mallee.ask, () => {}, notes);
  assert.deepEqual(anew.unsaid("a"), { text: "Count the till", sure: false });
  await anew.load("a");
  assert.deepEqual([anew.box("a").text, mallee.draft], ["Other words\n\nCount the till", "Other words\n\nCount the till"]);
});

test("loaded again and closed before anything was read: what was on its way is named, but not what never went", async () => {
  for (const [typed, left] of [["", ["Sent"]], ["Sent", undefined]] as const) {
    const mallee = new Mallee();
    mallee.told["kept"] = new Promise(() => {});
    mallee.draft = "Before\n\nSent";
    const notes = memory();
    notes.write(JSON.stringify({ notes: { a: [{ key: "k", text: "Sent" }] }, typed: { a: { text: typed, over: [{ text: "Before" }, { text: "Before\n\nSent" }], done: [] } } }));
    const desk = new Desk(mallee.ask, () => {}, notes);
    void desk.load("a");
    desk.type("a", "Later");
    desk.closes();
    await new Promise(setImmediate);
    assert.deepEqual((mallee.of("draft")[0]?.["left"] as { text: string }[] | undefined)?.map((l) => l.text), left);
    assert.equal(mallee.draft, "Sent\n\nLater");
  }
});

test("one on its way and another taken back, loaded again and closed at once: loaded once more, both are there, each once", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = new Mallee();
  mallee.queue = [{ id: "q", text: "Waits" }];
  const notes = memory();
  notes.write(JSON.stringify({ notes: { a: [{ key: "k", text: "Sent" }] }, typed: { a: { text: "", over: [{ text: "" }, { text: "Waits", back: ["Waits"], ids: ["q"] }], done: [] } } }));
  mallee.told["kept"] = new Promise(() => {});
  const first = new Desk(mallee.ask, () => {}, notes);
  void first.load("a");
  first.closes();
  await new Promise(setImmediate);
  assert.deepEqual([mallee.draft, mallee.queue.length], ["Sent\n\nWaits", 0]);
  delete mallee.told["kept"];
  const anew = new Desk(mallee.ask, () => {}, notes);
  await anew.load("a");
  for (let i = 0; i < 20; i++) {
    t.mock.timers.tick(100);
    await new Promise(setImmediate);
  }
  assert.deepEqual([anew.box("a").text.split("\n\n").sort(), mallee.draft.split("\n\n").sort()], [["Sent", "Waits"], ["Sent", "Waits"]]);
});

for (const method of ["say", "queue"] as const) test(`a ${method} that came late, after another window wrote: its words stay, and are shown`, async (t) => {
  const { desk, mallee, pass, arrive, answer } = await slowly(t, method);
  mallee.draft = "Theirs\n\nSent";
  const now = Date.now();
  t.mock.method(Date, "now", () => now + 600);
  await arrive();
  assert.deepEqual(has(mallee), ["Sent", "Theirs"]);
  answer();
  await pass(100);
  assert.deepEqual([desk.box("a").text, has(mallee)], ["Theirs", ["Sent", "Theirs"]]);
});

test("another window's 'Go on' is sent again as one, from the same turn", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.keeps.sent = [{ key: "g", text: "Go on from where you stopped.", seen: 1, from: "2026-01-01T10:00:00Z" }];
  await desk.load("a");
  await pass(6000);
  assert.equal(desk.box("a").sent[0]?.at, "maybe");
  desk.again(open(), "g");
  await pass(100);
  assert.equal(mallee.of("say")[0]?.["goes_on"], "2026-01-01T10:00:00Z");
});

test("one that was to wait never got there, was taken back with no answer, and another window wrote: each once", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  desk.type("a", "Mine");
  mallee.told = { queue: { error: "Lost.", code: "maybe" }, draft: { error: "Not connected.", code: "stream" }, kept: { error: "Not connected.", code: "stream" } };
  void desk.wait(open({ busy: true, target }));
  await pass(100);
  mallee.told["draft"] = { error: "Lost.", code: "maybe" };
  void desk.takeBack("a", desk.box("a").queue[0]?.id ?? "");
  await pass(100);
  mallee.told = {};
  mallee.draft = "Theirs";
  await desk.load("a");
  await pass(1500);
  assert.deepEqual([desk.box("a").text, desk.box("a").queue.length, mallee.draft], ["Theirs\n\nMine", 0, "Theirs\n\nMine"]);
});

for (const sends of [false, true]) test(`somebody types on without a pause${sends ? ", a message on its way" : ""}: never more than the last half second is unsaved`, async (t) => {
  const { desk, mallee, pass } = sends ? await slowly(t, "say") : await setup(t);
  let text = "";
  for (let i = 0; i < 40; i++) {
    text += String.fromCharCode(97 + (i % 26));
    desk.type("a", text);
    await pass(100);
    // (the page is left here, and its last save doesn't arrive)
    const saved = mallee.draft.split("\n\n").at(-1) ?? "";
    if (i > 6) assert.ok(text.startsWith(saved) && text.length - saved.length <= 6, `${text.length - saved.length} keys unsaved`);
  }
});

for (const method of ["say", "queue"] as const) test(`a ${method} just before a save was due, and typed on: no draft follows for half a second`, async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.told[method] = new Promise(() => {});
  await pass(100);
  desk.type("a", "Sent");
  await pass(480);
  if (method === "say") desk.send(open());
  else void desk.wait(open({ busy: true, target }));
  await pass(4);
  desk.type("a", "More");
  await pass(480);
  assert.equal(mallee.asked.at(-1)?.method, method);
  await pass(40);
  assert.deepEqual([mallee.asked.at(-1)?.method, mallee.asked.at(-1)?.params["text"]], ["draft", "More"]);
});

test("a late answer doesn't take the thread back from another window", async (t) => {
  const { desk, mallee, pass, arrive, answer } = await slowly(t, "say");
  const now = Date.now();
  t.mock.method(Date, "now", () => now + 600);
  await arrive();
  desk.look(lost());
  const n = mallee.of("kept").length;
  answer();
  await pass(1000);
  assert.equal(mallee.of("kept").length, n);
});

test("one that was to wait never got there, and another window put its words into the box: they stand there once", async (t) => {
  for (const [theirs, typed, box] of [
    ["Mine\n\nTheirs", "", ["Mine", "Theirs"]],
    ["Theirs\n\nMine", "More", ["Mine", "More", "Theirs"]],
    ["Mine", "Mine", ["Mine", "Mine"]], // the person wrote the same once more
  ] as const) {
    const { desk, mallee, pass } = await setup(t);
    desk.type("a", "Mine");
    await pass(600);
    const told = later();
    mallee.told["queue"] = told.answer;
    void desk.wait(open({ busy: true, target }));
    await pass(20);
    if (typed !== "") desk.type("a", typed);
    mallee.draft = theirs;
    told.give({ error: "Lost.", code: "maybe" });
    await pass(3000);
    assert.deepEqual([desk.box("a").text.split("\n\n").sort(), mallee.draft.split("\n\n").sort()], [box, box]);
    t.mock.timers.reset();
  }
});

test("that it couldn't be read is said only until it is read (C47), and what else is said stays", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.told["kept"] = { error: "Could not be read.", code: "unsaved" };
  await desk.load("a");
  assert.equal(desk.box("a").error, "Could not be read.");
  delete mallee.told["kept"];
  await pass(6000);
  await desk.load("a");
  assert.equal(desk.box("a").error, undefined);
  mallee.told["say"] = { error: "No.", code: "occupied" };
  desk.type("a", "Mine");
  desk.send(open());
  await pass(100);
  const said = [desk.box("a").error, desk.box("a").sent[0]?.error];
  assert.ok(said.includes("No."));
  await desk.load("a");
  assert.deepEqual([desk.box("a").error, desk.box("a").sent[0]?.error], said);
});

test("one taken back, its save at once, late, unheard of or never there: all stands once, also typed since, and with the last save dropped", async (t) => {
  const red: string[] = [];
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const count = (text: string, w: string): number => text.split("\n\n").filter((p) => p === w).length;
  for (const when of ["at once", "answered late", "never answered", "arrives late", "never arrives", "lost"]) for (const closing of ["arrives", "dropped", "no"]) for (const typed of ["no", "soon", "after a second"]) for (const other of [false, true]) for (const went of [false, true]) for (const maybe of [false, true]) {
    if (went && maybe) continue;
    const mallee = new Mallee();
    mallee.queue = [{ id: "q", text: "Waits", ...(maybe && { maybe: true as const, held: "?" }) }, { id: "r", text: "Rests" }];
    const [there, told] = [later(), later()];
    let first = true, shut = false;
    const ask: Link["ask"] = async (m, params, key) => {
      if (shut && closing === "dropped") return new Promise(() => {});
      if (m !== "draft" || !("unqueue" in params) || !first || when === "at once") return mallee.ask(m, params, key);
      first = false;
      if (when === "lost") return { error: "Lost.", code: "maybe" } as never;
      await there.answer;
      const its = await mallee.ask(m, params, key);
      await told.answer;
      return its;
    };
    const desk = new Desk(ask, () => {}, memory());
    const pass = async (ms: number): Promise<void> => { for (let i = 0; i < 10; i++) { await new Promise(setImmediate); t.mock.timers.tick(ms / 10); } await new Promise(setImmediate); };
    const types = (w: string): void => { const now = desk.box("a").text; desk.type("a", now === "" ? w : `${now}\n\n${w}`); };
    await desk.load("a");
    types("Before");
    if (went) mallee.keeps.queue = mallee.keeps.queue.filter((w) => w.id !== "q"); // its agent took it just now
    if (went) mallee.keeps.sent = [{ key: "q", text: "Waits", seen: 1 }];
    void desk.takeBack("a", "q");
    await pass(20);
    if (when === "answered late" || when === "never answered") { there.give({}); await pass(20); }
    if (typed === "soon") types("Typed");
    if (other) mallee.draft = mallee.draft === "" ? "Theirs" : `${mallee.draft}\n\nTheirs`;
    await pass(1000);
    if (typed === "after a second") { types("Typed"); await pass(1000); }
    if (when === "answered late") { told.give({}); await pass(100); }
    if (when === "arrives late" && closing === "no") { there.give({}); told.give({}); await pass(100); }
    if (closing !== "no") { shut = true; desk.closes(); await pass(20); }
    if (when === "arrives late" && closing !== "no") { there.give({}); await pass(20); }
    await pass(closing === "no" ? 6000 : 20);
    const kept = [mallee.draft, ...mallee.queue.map((w) => w.text), ...mallee.keeps.sent.map((s) => s.text)].join("\n\n");
    const box = desk.box("a");
    const seen = [box.text, ...box.queue.map((w) => w.text), ...box.sent.map((s) => s.text)].join("\n\n");
    const all = ["Before", "Waits", "Rests", ...(typed === "no" ? [] : ["Typed"]), ...(other ? ["Theirs"] : [])];
    const lost = all.filter((w) => count(kept, w) === 0 || (closing === "no" && w !== "Theirs" && count(seen, w) === 0)); // (theirs show with the next save)
    const twice = all.filter((w) => count(kept, w) > 1 || (closing === "no" && count(seen, w) > 1));
    const said = closing === "no" && !went && when !== "lost" ? box.error : undefined;
    if (lost.length + twice.length > 0 || said) red.push(JSON.stringify({ when, closing, typed, other, went, maybe, lost, twice, said, kept }));
  }
  assert.deepEqual(red, []);
});

test("a take-back hangs, and another is taken back and a message sent after it: each is once with mallee as the window closes unheard", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = new Mallee();
  mallee.queue = [{ id: "q", text: "First" }, { id: "r", text: "Second" }];
  let hung = false;
  const ask: Link["ask"] = async (m, params, key) => {
    if (hung || m !== "draft") return mallee.ask(m, params, key);
    hung = true;
    return new Promise(() => {});
  };
  const desk = new Desk(ask, () => {}, memory());
  const pass = async (ms: number): Promise<void> => { for (let i = 0; i < 40; i++) { await new Promise(setImmediate); t.mock.timers.tick(ms / 40); } await new Promise(setImmediate); };
  await desk.load("a");
  void desk.takeBack("a", "q");
  await pass(20);
  void desk.takeBack("a", "r");
  await pass(1200);
  assert.deepEqual([mallee.draft, mallee.queue.map((w) => w.text)], ["First", ["Second"]]);
  desk.type("a", `${desk.box("a").text}\n\nTyped`);
  desk.send(open());
  await pass(1200);
  // (no last save)
  assert.deepEqual(has(mallee), ["First", "Second", "Typed"]);
});

test("the first take-back is answered late and the one after it never: what is typed from then on is saved, and nothing stands twice", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const red: string[] = [];
  for (const second of ["never there", "never answered"]) for (const two of [false, true]) for (const closing of ["arrives", "dropped", "no"]) {
    const mallee = new Mallee();
    mallee.queue = [{ id: "q", text: "Waits" }, { id: "r", text: "Rests" }];
    const told = later();
    let [drafts, shut] = [0, false];
    const ask: Link["ask"] = async (m, params, key) => {
      if (shut && closing === "dropped") return new Promise(() => {});
      if (m !== "draft") return mallee.ask(m, params, key);
      const nth = ++drafts;
      if (nth === 2 && second === "never there") return new Promise(() => {});
      const its = await mallee.ask(m, params, key);
      if (nth === 1) await told.answer;
      return nth === 2 ? new Promise(() => {}) : its;
    };
    const desk = new Desk(ask, () => {}, memory());
    const pass = async (ms: number): Promise<void> => { for (let i = 0; i < 20; i++) { await new Promise(setImmediate); t.mock.timers.tick(ms / 20); } await new Promise(setImmediate); };
    await desk.load("a");
    void desk.takeBack("a", "q");
    await pass(20);
    if (two) void desk.takeBack("a", "r");
    await pass(700);
    assert.equal(drafts, 2);
    told.give({});
    await pass(20);
    desk.type("a", `${desk.box("a").text}\n\nTyped`);
    await pass(1200);
    if (closing !== "no") { shut = true; desk.closes(); await pass(20); }
    const box = desk.box("a");
    const kept = [mallee.draft, ...mallee.queue.map((w) => w.text)].join("\n\n").split("\n\n").sort().join();
    const seen = [box.text, ...box.queue.map((w) => w.text)].join("\n\n").split("\n\n").sort().join();
    if (kept !== "Rests,Typed,Waits" || seen !== kept) red.push(JSON.stringify({ second, two, closing, kept, seen }));
  }
  assert.deepEqual(red, []);
});

const WENT = "It was already sent, so it couldn’t be taken back.";
const STAYS = "It wasn’t taken back, and still waits to be sent.";
const MAYBE = "It doesn’t wait any more, and may have been sent. Look above before you send it again.";

for (const [how, own, told] of [
  ["waits", "", undefined], ["waits", "Own", undefined], ["waits", "Later", undefined],
  ["went", "", WENT], ["went", "Own", WENT], ["went", "Later", WENT],
  ["may be there", "Own", undefined], ["taken out elsewhere", "Own", undefined],
] as const) test(`taken back (${how}, ${own || "nothing"} in the box): until mallee answers it isn't sure, then it says what became of it`, async (t) => {
  const { desk, mallee, pass } = await setup(t);
  mallee.draft = own;
  mallee.queue = [{ id: "q1", text: "Later" }];
  await desk.load("a");
  mallee.keeps.kept();
  if (how === "went") mallee.queue = [];
  if (how === "may be there") mallee.queue = [{ id: "q1", text: "Later", held: "Perhaps typed.", maybe: true }];
  if (how === "taken out elsewhere") mallee.keeps.save({ thread: "a", text: "", unqueue: ["q1"], over: [own] });
  const ask = mallee.ask;
  const line = later();
  mallee.told["draft"] = line.answer;
  const params = (): Calls["draft"]["params"] => mallee.of("draft").at(-1) as unknown as Calls["draft"]["params"];
  void desk.takeBack("a", "q1");
  await pass(20);
  assert.equal(mallee.ask, ask);
  assert.deepEqual([desk.box("a").takes.map((w) => w.id), desk.box("a").queue.map((w) => w.id), desk.box("a").told], [["q1"], ["q1"], undefined]);
  void desk.takeBack("a", "q1");
  await pass(20);
  assert.equal(mallee.of("draft").length, 1, "pressed twice");
  // (nor does it go from here meanwhile)
  void desk.next(open({ target }));
  await pass(20);
  assert.equal(mallee.of("say").length, 0);
  delete mallee.told["draft"];
  const did = mallee.keeps.save(params());
  line.give(did === true || !("error" in did) ? { result: did } : did);
  await pass(100);
  const box = desk.box("a");
  assert.deepEqual([box.takes, box.told, box.error], [[], told, undefined]);
  assert.deepEqual(box.queue.map((w) => w.text), how === "may be there" ? ["Later"] : []);
  assert.equal(box.text, [own, how === "waits" ? "Later" : ""].filter(Boolean).join("\n\n"));
  if (how === "taken out elsewhere") assert.deepEqual(box.sent.map((s) => s.text), ["Later"], "it says itself that it may have arrived");
  // it stays while somebody types on, until it was seen
  desk.type("a", "On");
  await pass(1000);
  assert.equal(desk.box("a").told, told);
  desk.seen("a");
  assert.equal(desk.box("a").told, undefined);
});

for (const again of [false, true]) for (const [how, told] of [["arrived", undefined], ["never arrived", STAYS], ["went before", MAYBE], ["went, and mallee said so unheard", MAYBE], ["refused", MAYBE]] as const) test(`taken back as the line breaks (${how}${again ? ", the page loaded again" : ""}): unsure until mallee is read, then what it knows`, async (t) => {
  const { mallee, pass, line, window, anew } = await windows(t);
  mallee.draft = "Own";
  mallee.queue = [{ id: "q1", text: "Later" }];
  let desk = window();
  await desk.load("a");
  desk.look(open({ target, busy: true }), false);
  mallee.keeps.kept();
  if (how !== "arrived" && how !== "never arrived") mallee.queue = [];
  line["draft"] = how === "arrived" || how === "went, and mallee said so unheard" ? "lost" : "never";
  line["kept"] = "never";
  if (how === "refused") {
    line["draft"] = undefined;
    mallee.told["draft"] = Promise.resolve({ error: "Something was written after this.", code: "changed" });
  }
  void desk.takeBack("a", "q1");
  await pass(100);
  assert.deepEqual([desk.box("a").takes.map((w) => w.id), desk.box("a").told], [["q1"], undefined], "nobody knows yet");
  // its agent comes to rest: what waits goes by itself, but not this one, whose refusal would say "Nothing was sent"
  desk.look(open({ target, busy: true }), false);
  desk.look(open({ target }), false);
  await pass(100);
  assert.deepEqual([mallee.of("say").length, desk.box("a").error], [0, undefined]);
  delete mallee.told["draft"];
  line["draft"] = line["kept"] = undefined;
  if (again) desk = await anew();
  else await desk.load("a");
  await pass(100);
  const box = desk.box("a");
  // (loaded again, the page asks for it once more, and is told)
  assert.ok(box.told === told || (told === MAYBE && box.told === WENT), `${box.told}`);
  assert.deepEqual([box.takes, box.error], [[], undefined]);
  assert.deepEqual([box.text, box.queue.map((w) => w.text)], how === "arrived" ? ["Own\n\nLater", []] : ["Own", how === "never arrived" ? ["Later"] : []]);
});

for (const how of ["stream", "never"] as const) test(`taken back while the line is lost (${how === "stream" ? "never left" : "lost on the way"}), the line is back and it goes by itself: what is said is true all the way`, async (t) => {
  const { mallee, pass, line, window } = await windows(t);
  mallee.queue = [{ id: "q1", text: "Later" }];
  const desk = window();
  const says = (): (string | undefined)[] => [desk.box("a").told, desk.box("a").error];
  await desk.load("a");
  line["draft"] = line["kept"] = line["say"] = how;
  void desk.takeBack("a", "q1");
  await pass(100);
  // (its row says which of the two it is)
  assert.deepEqual([...says(), desk.box("a").takes.map((w) => w.off)], [undefined, undefined, [how === "stream" ? true : undefined]]);
  line["draft"] = line["kept"] = undefined;
  await desk.load("a");
  await pass(100);
  assert.deepEqual([...says(), desk.box("a").queue.length], [STAYS, undefined, 1]);
  // its agent is busy again as it would go: it waits on, and that is said again
  line["say"] = undefined;
  mallee.said = { error: "It works.", code: "busy" };
  desk.look(open({ target, busy: true }), false);
  desk.look(open({ target }), false);
  await pass(100);
  assert.deepEqual([...says(), desk.box("a").queue.length], [STAYS, undefined, 1]);
  const answer = later();
  mallee.said = answer.answer;
  await pass(6000);
  desk.look(open({ target, busy: true }), false);
  desk.look(open({ target }), false);
  await pass(100);
  assert.deepEqual([...says(), desk.box("a").queue.length], [undefined, undefined, 0], "on its way");
  answer.give({ result: { through: 3 } });
  await pass(100);
  assert.deepEqual([...says(), desk.box("a").queue.length], ["It wasn’t taken back, and was sent.", undefined, 0]);
});

test("told that one still waits, and another window sends it, or it is taken back at a second press: that is told no more", async (t) => {
  for (const then of ["sent elsewhere", "sent elsewhere, and tried from here", "pressed again"]) {
    const { mallee, pass, line, window } = await windows(t);
    mallee.queue = [{ id: "q1", text: "Later" }];
    const desk = window();
    await desk.load("a");
    line["draft"] = "never";
    void desk.takeBack("a", "q1");
    await pass(100);
    line["draft"] = undefined;
    await desk.load("a");
    assert.equal(desk.box("a").told, STAYS);
    if (then === "sent elsewhere") {
      mallee.queue = [];
      await desk.load("a");
    } else if (then === "pressed again") void desk.takeBack("a", "q1");
    else {
      mallee.queue = [];
      mallee.said = { error: "This message doesn't wait any more, or not as the first. Nothing was sent.", code: "changed" };
      void desk.next(open({ target }));
    }
    await pass(100);
    assert.deepEqual([desk.box("a").told, desk.box("a").text, desk.box("a").error], then === "pressed again" ? [undefined, "Later", undefined] : [MAYBE, "", undefined]);
    t.mock.timers.reset();
  }
});

test("a take-back arrives and its answer doesn't, and the one asked beside it finds no line: it isn't said that it was not taken back", async (t) => {
  const { mallee, pass, line, window } = await windows(t);
  mallee.queue = [{ id: "q1", text: "Later" }];
  const desk = window();
  await desk.load("a");
  mallee.told["draft"] = new Promise(() => {});
  void desk.takeBack("a", "q1");
  await pass(20);
  delete mallee.told["draft"];
  mallee.keeps.save({ thread: "a", text: "Later", over: [""], unqueue: ["q1"], n: 1 });
  line["draft"] = line["kept"] = "stream";
  await pass(1200);
  assert.deepEqual(desk.box("a").takes, [{ id: "q1", text: "Later" }]);
  line["draft"] = line["kept"] = undefined;
  await desk.load("a");
  await pass(100);
  const box = desk.box("a");
  assert.deepEqual([box.text, box.queue, box.takes, box.told], ["Later", [], [], undefined]);
});

test("a second is pressed while the take-back of the first hangs: its row says so at once, and it isn't judged before it was asked for", async (t) => {
  const { mallee, pass, line, window, anew } = await windows(t);
  mallee.queue = [{ id: "q1", text: "First" }, { id: "q2", text: "Second" }];
  const desk = window();
  await desk.load("a");
  line["draft"] = "hangs";
  void desk.takeBack("a", "q1");
  await pass(20);
  void desk.takeBack("a", "q2");
  assert.deepEqual(desk.box("a").takes.map((w) => w.id), ["q1", "q2"]);
  await pass(1200);
  assert.deepEqual([desk.box("a").takes.map((w) => w.id), desk.box("a").told], [["q1", "q2"], undefined]);
  // (loaded again before it was asked for: it still waits, and that is said)
  const box = (await anew()).box("a");
  assert.deepEqual([box.takes, [box.text, ...box.queue.map((w) => w.text)].filter(Boolean).join()], [[], "First,Second"]);
  assert.equal(box.told, box.queue.length > 0 ? STAYS : undefined);
});

test("taken back while it is still on its way into the queue: said at once, and it comes back once it is there", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  await desk.load("a");
  const there = later();
  mallee.told["queue"] = there.answer;
  desk.type("a", "Later");
  void desk.wait(open({ target, busy: true }));
  await pass(20);
  const id = desk.box("a").queue[0]?.id ?? "";
  void desk.takeBack("a", id);
  await pass(20);
  assert.deepEqual([desk.box("a").takes.map((w) => w.id), desk.box("a").told], [[id], undefined]);
  mallee.keeps.wait({ thread: "a", target, text: "Later", draft: "" }, id);
  there.give({ result: { id } });
  await pass(100);
  const box = desk.box("a");
  assert.deepEqual([box.text, box.queue, box.takes, box.told], ["Later", [], [], undefined]);
});

test("taken back while it is on its way into the queue, which is refused: it is in the box once, with nothing read or said of it", async (t) => {
  const { desk, mallee, pass } = await setup(t);
  await desk.load("a");
  const there = later();
  mallee.told["queue"] = there.answer;
  desk.type("a", "Later");
  void desk.wait(open({ target, busy: true }));
  await pass(20);
  void desk.takeBack("a", desk.box("a").queue[0]?.id ?? "");
  const reads = mallee.of("kept").length;
  there.give({ error: "The disk is full.", code: "unsaved" });
  await pass(100);
  const box = desk.box("a");
  assert.deepEqual([box.text, box.queue, box.takes, box.told, mallee.of("kept").length], ["Later", [], [], undefined, reads]);
});

for (const pressed of [false, true]) for (const [how, told, box, queue] of [
  ["sent by another window", MAYBE, "Own", []],
  ["sent by the same call before, whose answer was lost", MAYBE, "Own", []],
  ["being sent by that call", undefined, "Own", ["Later"]],
  ["taken back by another window", undefined, "Own\n\nLater", []],
  ["not the first any more", "It wasn’t sent now, and still waits.", "Own", ["Before it", "Later"]],
] as const) test(`one that waits is refused as it goes (${how}${pressed ? ", pressed" : ", by itself"}): never that nothing was sent, and only who pressed is told`, async (t) => {
  const { mallee, pass, line, window } = await windows(t);
  mallee.draft = "Own";
  mallee.queue = [{ id: "q1", text: "Later" }];
  const desk = window();
  await desk.load("a");
  mallee.keeps.kept();
  mallee.said = { error: "This message doesn't wait any more, or not as the first. Nothing was sent.", code: "changed" };
  if (how === "taken back by another window") mallee.keeps.save({ thread: "a", text: "Own\n\nLater", unqueue: ["q1"], over: ["Own"] });
  else mallee.queue = how === "being sent by that call" ? [{ id: "q1", text: "Later", held: "It may be there.", maybe: true }] : how === "not the first any more" ? [{ id: "q0", text: "Before it" }, { id: "q1", text: "Later" }] : [];
  // (the line is slow: until what is kept was read nothing is said)
  line["kept"] = "never";
  if (pressed) void desk.next(open({ target }));
  else {
    desk.look(open({ target, busy: true }), false);
    desk.look(open({ target }), false);
  }
  await pass(100);
  assert.equal(mallee.of("say").length, 1);
  assert.deepEqual([desk.box("a").told, desk.box("a").error], [undefined, undefined]);
  line["kept"] = undefined;
  await desk.load("a");
  await pass(6000);
  const now = desk.box("a");
  assert.deepEqual([now.told, now.error, now.text, now.queue.map((w) => w.text), now.sent.length], [pressed ? told : undefined, undefined, box, queue, 0]);
  assert.equal(mallee.of("say").length, 1, "nor does it go again by itself");
});

test("one that waits doesn't go for another reason: who pressed is told, and what went by itself says nothing", async (t) => {
  for (const pressed of [false, true]) {
    const { desk, mallee, pass } = await setup(t);
    mallee.queue = [{ id: "q1", text: "Later" }];
    await desk.load("a");
    mallee.said = { error: "Its agent has ended.", code: "gone" };
    if (pressed) void desk.next(open({ target }));
    else {
      desk.look(open({ target, busy: true }), false);
      desk.look(open({ target }), false);
    }
    await pass(100);
    const box = desk.box("a");
    assert.deepEqual([mallee.of("say").length, box.error, box.queue.map((w) => w.text)], [1, pressed ? "Its agent has ended." : undefined, ["Later"]]);
    t.mock.timers.reset();
  }
});

test("many that wait go one after another, and a list that comes late doesn't make one go again", async (t) => {
  const { mallee, pass } = await setup(t);
  const all = ["One", "Two", "Three", "Four"];
  mallee.queue = all.map((text, i) => ({ id: `q${i}`, text }));
  // each list is read as it is asked for, and comes only after the next one was sent
  const lists: (() => void)[] = [];
  const desk = new Desk(async (method, params, key) => {
    const told = await mallee.ask(method, params, key);
    if (method === "kept" && mallee.of("say").length > 0) await new Promise<void>((done) => lists.push(done));
    return told;
  }, () => {}, memory());
  await desk.load("a");
  mallee.said = { result: { through: 1 } };
  const turns: [number, string][] = [];
  for (let i = 0; i < 8; i++) {
    desk.look(open({ target, busy: true }, turns), false);
    desk.look(open({ target }, turns), false);
    await pass(20);
    const says = mallee.of("say").length;
    if (says > turns.length && turns.length < all.length) turns.push([says + 1, all[turns.length] ?? ""]);
    if (lists.length > 1) lists.shift()?.();
    await pass(20);
  }
  for (const done of lists) done();
  await pass(100);
  assert.deepEqual(mallee.of("say").map((p) => p["queued"]), ["q0", "q1", "q2", "q3"]);
  assert.deepEqual([desk.box("a").queue, desk.box("a").error, desk.box("a").told], [[], undefined, undefined]);
});

test("many that wait go one after another also where each turn is so short that nobody sees its agent at work", async (t) => {
  for (const how of ["replied", "no reply yet", "stopped", "failed", "asks"]) {
    const { desk, mallee, pass } = await setup(t);
    const all = ["One", "Two", "Three", "Four"];
    mallee.queue = all.map((text, i) => ({ id: `q${i}`, text }));
    await desk.load("a");
    mallee.said = { result: { through: 1 } };
    desk.look(open({ target, busy: true }), false);
    desk.look(open({ target }), false);
    await pass(50);
    const turns: [number, string, string?][] = [];
    for (const [i, text] of all.entries()) {
      turns.push([2 * i + 2, text]);
      desk.look(open({ target }, turns), false);
      await pass(50);
      assert.equal(mallee.of("say").length, how === "replied" ? i + 1 : 1, "not before its reply");
      if (how === "no reply yet") break;
      turns.push([2 * i + 3, `Done: ${text}`, "said"]);
      const state = how === "stopped" ? { interrupted: true } : how === "asks" ? { asks: read<NonNullable<OpenState["asks"]>>(`{"text":"?"}`) } : {};
      desk.look(open({ target, ...state }, turns), how === "failed");
      await pass(50);
      if (how !== "replied") break;
    }
    await pass(1000);
    assert.deepEqual([how, ...mallee.of("say").map((p) => p["queued"])], [how, ...(how === "replied" ? ["q0", "q1", "q2", "q3"] : ["q0"])]);
    t.mock.timers.reset();
  }
});

test("after a Stop and one sent since, the next goes too, however late mallee takes the Stop back; after another Stop it doesn't", async (t) => {
  type Line = [Partial<OpenState>, [number, string, string?][]];
  const stop = { interrupted: true }, busy = { busy: true };
  const ask: Line[1] = [[4, "One"]], reply: Line[1] = [...ask, [5, "Done", "said"]];
  const plays: Record<string, [string[], Line[]]> = {
    "seen at work": [["q0", "q1"], [[busy, []], [busy, ask], [busy, reply], [{}, reply]]],
    "too fast to be seen": [["q0", "q1"], [[{}, []], [{}, ask], [{}, reply]]],
    "too fast, its turns told first": [["q0", "q1"], [[stop, ask], [stop, reply], [{}, reply]]],
    "no work shown, the old Stop told again": [["q0", "q1"], [[busy, []], [busy, ask], [stop, ask], [stop, reply], [{}, reply]]],
    "stopped again before it replied": [["q0"], [[busy, ask], [{ stopping: true }, ask], [stop, ask]]],
    "stopped again as it replied": [["q0"], [[busy, ask], [busy, reply], [stop, reply]]],
    "stopped again, its reply told after": [["q0"], [[busy, ask], [stop, ask], [stop, reply]]],
    "nothing sent since": [[], [[stop, []], [{}, []]]],
  };
  for (const [how, [goes, lines]] of Object.entries(plays)) for (const again of [false, true]) {
    const { desk, mallee, pass } = await setup(t);
    mallee.queue = ["One", "Two"].map((text, i) => ({ id: `q${i}`, text }));
    await desk.load("a");
    mallee.said = { result: { through: 3 } };
    desk.look(open({ target, busy: true }), false);
    desk.look(open({ target, interrupted: true }), false);
    await pass(100);
    if (goes.length > 0) await desk.next(open({ target, interrupted: true }));
    for (const [state, turns] of lines) {
      desk.look(open({ target, ...state }, turns), false);
      await pass(50);
    }
    // (opened again, its first line can come before its screen was read: no Stop told there)
    if (again && goes.length < 2) {
      await desk.load("a");
      desk.look(open({ target }, lines.at(-1)?.[1]), false);
    }
    await pass(8000);
    assert.deepEqual([how, again, ...mallee.of("say").map((p) => p["queued"])], [how, again, ...goes]);
    t.mock.timers.reset();
  }
});

test("the box has the files mallee keeps, and one is gone only once mallee has said so", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = new Mallee();
  mallee.keeps.files = [{ id: "f1", name: "a.png", size: 3 }, { id: "f2", name: "b.csv", size: 4 }];
  const desk = new Desk(mallee.ask, () => {}, memory());
  await desk.load("a");
  assert.deepEqual(desk.box("a").files?.map((f) => f.id), ["f1", "f2"]);
  mallee.told["unadd"] = { error: "Another window has this thread now.", code: "changed" };
  await desk.unadd("a", "f1");
  assert.deepEqual([desk.box("a").files?.length, desk.box("a").error], [2, "Another window has this thread now."]);
  delete mallee.told["unadd"];
  await desk.unadd("a", "f1");
  assert.deepEqual(desk.box("a").files?.map((f) => f.id), ["f2"]);
});

test("files go with the words that are sent or wait, leave the box at the press, and compact takes none", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = new Mallee();
  mallee.keeps.files = [{ id: "f1", name: "a.png", size: 3 }];
  const desk = new Desk(mallee.ask, () => {}, memory(), async (_, file) => ({ result: { id: "f2", name: file.name, size: file.size } }));
  await desk.load("a");
  const its = open({ target });
  desk.compact(its);
  for (let i = 0; i < 50; i++) await new Promise((done) => setImmediate(done));
  assert.equal(mallee.asked.findLast((a) => a.method === "say")?.params["files"], undefined);
  desk.type("a", "Look");
  assert.equal(desk.send(its), true);
  assert.deepEqual(desk.box("a").files, []);
  for (let i = 0; i < 50; i++) await new Promise((done) => setImmediate(done));
  assert.deepEqual(mallee.asked.findLast((a) => a.method === "say")?.params["files"], ["f1"]);
  assert.deepEqual([desk.box("a").files, mallee.keeps.files], [[], []]);
  const adding = desk.add("a", [new File(["abc"], "b.csv")]);
  assert.equal(desk.box("a").adding, 1);
  desk.type("a", "Too soon");
  assert.equal(desk.send(its), false);
  await adding;
  assert.deepEqual(desk.box("a").files?.map((f) => f.name), ["b.csv"]);
});

test("files come back with words that did not go, and with one taken back, and one taken out stays out", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const idle = async (): Promise<void> => { for (let i = 0; i < 50; i++) await new Promise((done) => setImmediate(done)); t.mock.timers.tick(2000); for (let i = 0; i < 50; i++) await new Promise((done) => setImmediate(done)); };
  const mallee = new Mallee();
  mallee.keeps.files = [{ id: "f1", name: "a.png", size: 3 }, { id: "f2", name: "b.csv", size: 4 }];
  const desk = new Desk(mallee.ask, () => {}, memory());
  await desk.load("a");
  const its = open({ target });
  const ids = (): string[] => (desk.box("a").files ?? []).map((f) => f.id).sort();
  mallee.said = { error: "Its agent is at a limit. Nothing was sent.", code: "limit" };
  desk.type("a", "Look");
  desk.send(its);
  await idle();
  const failed = desk.box("a").sent[0];
  // (at once, with the draft that lets mallee forget the words)
  // (mallee isn't asked what is in the box before it has that draft: it would answer without them)
  const since = mallee.asked.slice(mallee.asked.findLastIndex((x) => x.method === "say")).map((x) => x.method);
  assert.ok(!since.slice(0, since.indexOf("draft")).includes("kept"), since.join());
  assert.deepEqual([failed?.at, ids(), mallee.keeps.files.map((f) => f.id).sort()], ["failed", ["f1", "f2"], ["f1", "f2"]]);
  desk.back("a", failed?.key ?? "");
  await idle();
  assert.deepEqual([desk.box("a").text, ids()], ["Look", ["f1", "f2"]]);
  await desk.wait(open({ target, busy: true }));
  await idle();
  assert.deepEqual(ids(), []);
  const one = desk.box("a").queue[0];
  assert.ok(one);
  await desk.takeBack("a", one.id);
  await idle();
  assert.deepEqual([desk.box("a").text, ids()], ["Look", ["f1", "f2"]]);
  await desk.unadd("a", "f2");
  desk.type("a", "Look again");
  await idle();
  assert.deepEqual([ids(), mallee.keeps.files.map((f) => f.id)], [["f1"], ["f1"]]);
});

test("a file goes without words, is seen as arrived by its id, and one too big never leaves the page", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const idle = async (): Promise<void> => { for (let i = 0; i < 50; i++) await new Promise((done) => setImmediate(done)); };
  const mallee = new Mallee();
  mallee.keeps.files = [{ id: "0123456789ab", name: "a.png", size: 3 }];
  let went = 0;
  const desk = new Desk(mallee.ask, () => {}, memory(), async (_, file) => (went++, { result: { id: "f2", name: file.name, size: file.size } }));
  await desk.load("a");
  await desk.add("a", [{ name: "big.mov", size: (20 << 20) + 1 } as File]);
  assert.deepEqual([went, desk.box("a").error], [0, "big.mov is too big: at most 20 MB. It wasn’t added."]);
  assert.equal(desk.send(open({ target })), true);
  await idle();
  assert.deepEqual(mallee.asked.findLast((a) => a.method === "say")?.params["files"], ["0123456789ab"]);
  assert.equal(desk.box("a").sent.length, 1);
  // (as mallee tells the turn: the file's line taken out of its words, and named beside them)
  desk.look(withFiles(open({ target }, [[99, ""]]), [{ id: "0123456789ab", name: "a.png" }]));
  assert.deepEqual(desk.box("a").sent, []);
});

test("files in New thread's box go with its first words, and are the box's again where surely none began", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const mallee = new Mallee();
  mallee.keeps.files = [{ id: "f1", name: "a.png", size: 3 }];
  const desk = new Desk(mallee.ask, () => {}, memory());
  await desk.load("new");
  const ids = (): string[] => (desk.box("new").files ?? []).map((f) => f.id);
  const params = { machine: "here", agent: "claude" as const, model: "", effort: "", text: "Look" };
  desk.type("new", "Look");
  mallee.told["start"] = { error: "Nothing was started.", code: "not_started" };
  assert.equal(await desk.starts(params), undefined);
  assert.deepEqual(mallee.asked.findLast((a) => a.method === "start")?.params["files"], ["f1"]);
  assert.deepEqual(ids(), ["f1"]);
  mallee.told["start"] = { result: { thread: "t1" } };
  assert.equal(await desk.starts(params), "t1");
  assert.deepEqual(mallee.asked.findLast((a) => a.method === "start")?.params["files"], ["f1"]);
  // with no words the turn is theirs by their files
  mallee.keeps.files = [{ id: "f2", name: "beds.csv", size: 9 }];
  const window = memory();
  const bare = new Desk(mallee.ask, () => {}, window);
  await bare.load("new");
  mallee.told["start"] = { result: { thread: "t2" } };
  assert.equal(await bare.starts({ ...params, text: "" }), "t2");
  assert.equal(bare.box("t2").sent.length, 1);
  // the same window loaded again, before that turn: its own key and no words, and still not "in the box"
  const { key } = bare.box("t2").sent[0]!;
  mallee.keeps.files = [];
  mallee.keeps.sent = [{ key, text: "", files: [{ id: "f2", name: "beds.csv", size: 9 }], seen: 0 }];
  const loaded = new Desk(mallee.ask, () => {}, window);
  await loaded.load("t2");
  assert.deepEqual(loaded.box("t2").sent.map((s) => s.files?.[0]?.name), ["beds.csv"]);
  mallee.keeps.sent = [];
  bare.look({ ...withFiles(open({}, [[1, ""]]), [{ id: "f2", name: "beds.csv" }]), thread: "t2" });
  assert.deepEqual(bare.box("t2").sent, []);
  // loaded again before that turn: what mallee keeps as sent still has its file, and is seen as arrived by it
  mallee.keeps.files = [];
  mallee.keeps.sent = [{ key: "k3", text: "", files: [{ id: "f3", name: "beds.csv", size: 9 }], seen: 0 }];
  const again = new Desk(mallee.ask, () => {}, memory());
  await again.load("t3");
  assert.deepEqual(again.box("t3").sent.map((s) => s.files?.[0]?.name), ["beds.csv"]);
  again.look({ ...withFiles(open({}, [[1, ""]]), [{ id: "f3", name: "beds.csv" }]), thread: "t3" });
  assert.deepEqual(again.box("t3").sent, []);
});

test("files that come before a thread can take them are held, not lost; where it never can, that is said", () => {
  const opening: Open = { thread: "a", by: "a", view: 1, asked: true };
  assert.deepEqual([filesGo(opening, true), filesGo(open({ starting: true }), true), filesGo(open({ stopping: true }), true), filesGo(open(), false)], ["hold", "hold", "hold", "hold"]);
  assert.deepEqual([filesGo(open(), true), filesGo(open({ sign_in: true }), true), filesGo(open({ folder_gone: true }), true)], ["add", "cannot", "cannot"]);
  assert.equal(filesGo({ ...opening, refused: { error: "gone", code: "gone" } }, true), "cannot");
});

test("held files stay with the thread they came to, and nothing is sent without them", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const desk = new Desk(() => new Promise<never>(() => {}), () => {}, memory()); // (no answer is needed here)
  desk.hold("a", [new File(["x"], "shot.png")]);
  assert.deepEqual([desk.box("a").waits?.map((w) => w.name), desk.box("b").waits], [["shot.png"], undefined]);
  desk.type("a", "look at this");
  assert.equal(desk.send(open()), false);
  desk.rename("a", "a2");
  assert.deepEqual(desk.unhold("a2").map((f) => f.name), ["shot.png"]);
  assert.equal(desk.box("a2").waits, undefined);
});

test("words neither wait in line nor go to a helper while a file for them is held", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const asked: string[] = [];
  const desk = new Desk(((method: string) => (asked.push(method), new Promise<never>(() => {}))) as Link["ask"], () => {}, memory());
  desk.type("a", "look at this");
  desk.hold("a", [new File(["x"], "shot.png")]);
  void desk.wait({ ...open({ busy: true }), state: { ...open({ busy: true }).state!, target } });
  void desk.fork({ ...open(), state: { ...open().state!, target } });
  assert.deepEqual([desk.box("a").text, asked.filter((m) => m === "queue" || m === "fork")], ["look at this", []]);
});

test("held files are kept while their thread can't take them for now, said, and added once it can", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const sent: string[] = [];
  const desk = new Desk(() => new Promise<never>(() => {}), () => {}, memory(), ((_: string, file: File) => (sent.push(file.name), new Promise<never>(() => {}))) as Link["add"]);
  desk.came({ thread: "a", by: "a", view: 1, asked: true }, true, [new File(["x"], "shot.png")]);
  desk.freed(open({ sign_in: true }), true);
  assert.deepEqual([desk.box("a").waits?.map((w) => w.name), desk.box("a").error], [["shot.png"], NO_FILES]);
  desk.came(open({ folder_gone: true }), true, [new File(["y"], "two.png")]);
  assert.equal(desk.box("a").waits?.length, 2);
  desk.freed(open({ adds: true }), true);
  assert.deepEqual([desk.box("a").waits, desk.box("a").error, sent], [undefined, undefined, ["shot.png"]]);
});

test("held files move with their thread's new name while another one is looked at, and a later rename keeps them", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const desk = new Desk(() => new Promise<never>(() => {}), () => {}, memory());
  desk.hold("new-1", [new File(["x"], "shot.png")]);
  desk.follow([{ thread: "claude:c1", was: "new-1" }, { thread: "b" }]);
  // (the older id stands for the newer one from here on: one box)
  assert.deepEqual([desk.box("claude:c1").waits?.map((w) => w.name), desk.box("new-1").waits?.length, desk.box("b").waits], [["shot.png"], 1, undefined]);
  desk.rename("new-1", "claude:c1");
  assert.equal(desk.box("claude:c1").waits?.length, 1);
});

test("a waiting message that is refused as it goes by itself says why at its row", async (t) => {
  const why = "opencode isn’t set to ask. Nothing was sent.";
  const { desk, mallee, pass } = await setup(t, { queue: [{ id: "q1", text: "first" }], said: { error: why, code: "unsupported" } });
  await desk.next(open({ target }), false); // (nobody pressed)
  await pass();
  assert.deepEqual([mallee.of("say").length, desk.box("a").holds, desk.box("a").queue.length], [1, why, 1]);
});
