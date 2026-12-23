import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { EVERYWHERE, type StopAsk, type Stops } from "./calls.ts";
import { Stopping, type Stands } from "./stopping.ts";
import { atWork, closing, late, lifting, of, sought, stands, stopping, type Looked } from "./words.ts";

const shop: Stops = { place: "p1", name: "shop", stamp: "s1", agents: 5, works: 3, asks: [{ name: "Prices as whole cents" }], messages: 2, tasks: 1, runs: 1, drafts: 1, goes_on: 2, stopped: 3 };
const garden: Stops = { place: "p2", name: "garden", stamp: "s2", agents: 1, works: 1, asks: [] };
const all: Stops = { place: EVERYWHERE, name: "", stamp: "s0", agents: 6, works: 4, asks: shop.asks, messages: 2 };
const looked: Looked = { here: "p1", places: [all, shop, garden], machines: [{ name: "attic", works: 2 }, { name: "barn", why: "It can’t be reached." }] };

test("everything is a place of its own, and the sentences say what waits", () => {
  assert.equal(of(looked, EVERYWHERE)?.agents, 6);
  assert.equal(of(looked, EVERYWHERE)?.messages, 2);
  assert.equal(atWork(looked, EVERYWHERE, ""), "4 agents work in 2 projects: shop 3, garden 1.");
  assert.match(stopping(looked, "p1")[0] ?? "", /by itself until you lift it: 2 messages and 1 task for a helper wait\. 1 factory run finishes the step/);
  assert.match(stopping(looked, "p1")[2] ?? "", /barn can’t be stopped from here/);
});

test("closing all names what is lost", () => {
  const its = closing(looked, "p1", "shop");
  assert.equal(its.title, "Close all 5 agents in shop?");
  assert.equal(its.loses, "Nobody was told these, and they are lost: 2 messages and 1 task for a helper, and words in 1 message box.");
});

test("who goes on is named; a machine nobody knows of is never called not stopped", () => {
  assert.equal(late([{ name: "a", agent: "claude", how: "rests" }]), undefined);
  const its = late([{ name: "a", agent: "claude", how: "rests" }, { name: "b", agent: "codex", how: "works" }], [{ name: "attic", unsure: true }]);
  assert.equal(its?.title, "1 of 2 are stopped");
  assert.deepEqual(its?.far, ["Nobody can say whether attic is stopped."]);
});

test("a lift under a stop of everything says that nothing goes yet", () => {
  assert.match(lifting({ place: "p1", name: "shop", at: 0 }, [{ place: EVERYWHERE, at: 0 }], looked)[1] ?? "", /stays so/);
  assert.equal(stands([{ place: "p1", name: "shop", at: 0 }]), "shop is stopped");
  assert.ok(sought("Stop all agents", "stop ag"));
  assert.ok(!sought("Stop all agents", "s"));
});

/** The calls that went, and the answer each gets. */
function setup(t: TestContext, answers: Partial<Record<string, object>> = {}) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const asked: [string, object, string | undefined][] = [];
  const ask = (async (method: string, params: object, key?: string) => {
    asked.push([method, params, key]);
    return answers[method] ?? { result: method === "stop_look" ? looked : method === "stop_work" ? { stood: [] } : {} };
  }) as StopAsk;
  let now: Stands | undefined;
  const its = new Stopping({ step: "stop" }, "t1", ask, (s) => { now = s; });
  const pass = (): void => t.mock.timers.tick(1000);
  return { its, asked, pass, now: () => now };
}

test("a press counts only a moment after the numbers stand there, and goes once, for the place shown", async (t) => {
  const { its, asked, pass } = setup(t);
  await its.look();
  assert.equal(await its.press("work"), undefined);
  assert.equal(asked.length, 1);
  pass();
  assert.equal(await its.press("work"), true);
  assert.deepEqual(asked[1]?.slice(0, 2), ["stop_work", { place: "p1" }]);
  assert.ok(asked[1]?.[2]);
});

test("closing is asked a second time, with the stamp of what was shown, and no press carries over", async (t) => {
  const { its, asked, pass } = setup(t, { stop_close: { result: { closed: 5, left: [] } } });
  await its.look();
  pass();
  assert.equal(await its.press("close"), undefined);
  its.turn("close");
  assert.equal(await its.press("close"), undefined);
  assert.equal(asked.length, 1);
  pass();
  assert.equal(await its.press("close"), true);
  assert.deepEqual(asked[1]?.slice(0, 2), ["stop_close", { place: "p1", stamp: "s1" }]);
});

test("choosing everything is a new question, and a refused press looks again and does nothing else", async (t) => {
  const { its, asked, pass, now } = setup(t, { stop_work: { error: "Nobody answered.", code: "maybe" } });
  await its.look();
  pass();
  its.choose(EVERYWHERE);
  assert.equal(await its.press("work"), undefined);
  pass();
  await its.press("work");
  assert.deepEqual(asked.map((a) => a[0]), ["stop_look", "stop_work", "stop_look"]);
  assert.match(now()?.says ?? "", /^Nobody knows whether all of them were stopped/);
});
