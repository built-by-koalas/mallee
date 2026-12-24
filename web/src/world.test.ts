import assert from "node:assert/strict";
import { test } from "node:test";
import { read, type FromServer } from "./wire.ts";
import { apply, ask, close, endedEarly, find, refuse, type World, unasked, whyWaits } from "./world.ts";

const after = (world: World, ...lines: object[]): World => lines.reduce<World>((w, line) => apply(w, read<FromServer>(JSON.stringify(line))), world);
const turn = (n: number, text: string, before = false): object => ({ event: "turn", turn: { n, kind: "said", text }, ...(before && { before }) });
const home = (threads: object[], more: object = {}): object => ({ event: "home", host: "macbook", threads, ...more });
const stateOf = (thread: string, more: object = {}): object => ({ event: "state", thread, agent: "claude", asks: null, ...more });
const texts = (w: World): string[] | undefined => w.open?.entries?.map((e) => e.turn.text);
const opened = (thread: string): World => after(ask({}, thread), { event: "opened", thread });

test("a thread is shown once all of it is here, and then changes by number", () => {
  let w = after(opened("a"), { event: "reset", count: 3 }, turn(1, "old", true), turn(1, "a"));
  assert.equal(texts(w), undefined);
  w = after(w, turn(2, "b"));
  assert.deepEqual(texts(w), ["old", "a", "b"]);
  w = after(w, turn(1, "A"), turn(3, "c"));
  assert.deepEqual(texts(w), ["old", "A", "b", "c"]);
  // Told anew: what is shown stays until the new one is whole.
  w = after(w, { event: "reset", count: 2 }, turn(1, "x"));
  assert.deepEqual(texts(w), ["old", "A", "b", "c"]);
  assert.deepEqual(texts(after(w, turn(2, "y"))), ["x", "y"]);
  assert.deepEqual(texts(after(w, { event: "reset", count: 0 })), []);
});

// A thread shown from its stream is told afresh when a step goes: what is read, and a card open over it, stay.
test("many steps told afresh: what is shown and what it asks stay until the new is whole", () => {
  const n = 40;
  const all = (from: number, word: string) => Array.from({ length: n }, (_, i) => turn(from + i, `${word} ${i}`));
  const before = after(opened("a"), { event: "reset", count: n }, ...all(0, "step"), stateOf("a", { asks: { text: "Run it?" } }));
  const half = after(before, { event: "reset", count: n }, ...all(0, "step").slice(0, n - 1));
  assert.deepEqual([half.open?.entries, half.open?.state], [before.open?.entries, before.open?.state]);
  const whole = after(half, turn(n - 1, `step ${n - 1}`));
  assert.deepEqual([texts(whole), whole.open?.state], [texts(before), before.open?.state]);
});

test("until a thread is open, what comes is of the one before it", () => {
  const first = after(opened("a"), { event: "reset", count: 1 }, turn(1, "first"), stateOf("a"));
  let w = after(ask(first, "b"), turn(2, "late"), stateOf("a"), { event: "taken", thread: "a" }, { event: "opened", thread: "a" }, turn(3, "later"));
  assert.deepEqual(w.open, { thread: "b", by: "b", view: 2, asked: true }, "nothing of the first under the second's name");
  w = after(w, { event: "opened", thread: "b" }, { event: "reset", count: 1 }, turn(1, "second"), stateOf("b"));
  assert.deepEqual([texts(w), w.open?.state?.agent, "asks" in (w.open?.state ?? {})], [["second"], "claude", false]);
  assert.deepEqual(texts(ask(w, "b")), ["second"], "after a lost connection it stays");
  assert.equal(after(w, { event: "taken", thread: "b" }).open?.refused?.code, "occupied");
});

test("a state is of the open thread or changes nothing, also once its agent has named it", () => {
  const w = after(opened("b"), stateOf("b", { doing: "mine" }));
  for (const other of [stateOf("a"), stateOf("named", { was: "c" }), { event: "state" }]) assert.equal(after(w, other).open?.state?.doing, "mine");
  const named = after(w, stateOf("named", { was: "b" }));
  assert.equal(named.open?.thread, "named");
  assert.equal(after(named, stateOf("named", { was: "b", doing: "on" })).open?.state?.doing, "on");
});

test("refused, a thread shows nothing of the one that stays open", () => {
  const a = after(opened("a"), { event: "reset", count: 1 }, turn(1, "of a"), stateOf("a"));
  let w = ask(a, "b");
  w = after(refuse(w, w.asks, { error: "open elsewhere", code: "occupied" }), turn(2, "more of a"), stateOf("a", { asks: { text: "a's question" } }));
  assert.deepEqual([w.open?.thread, w.open?.refused?.code, w.open?.entries, w.open?.state], ["b", "occupied", undefined, undefined]);
});

test("only the last asking's answer counts, also where it was the same thread", () => {
  const one = ask({}, "a");
  const three = ask(ask(one, "b"), "a");
  assert.equal(refuse(three, one.asks, { error: "Another thread was opened." }), three);
  assert.equal(refuse(three, three.asks, { error: "gone", code: "gone" }).open?.refused?.code, "gone");
});

test("the list changes by the thread, and an unknown line changes nothing", () => {
  const w = after({}, home([{ thread: "a", title: "1" }, { thread: "b" }]), home([{ thread: "a", title: "2" }, { thread: "c", was: "%4" }], { changes: true, gone: ["b"] }));
  assert.deepEqual(w.threads?.map((t) => [t.thread, t.title]), [["a", "2"], ["c", undefined]]);
  assert.equal(find(w.threads, "%4")?.thread, "c");
  assert.equal(after(w, { event: "recap" }), w);
});

test("left and come back to at once, nothing of the other thread shows", () => {
  let w = ask(ask(ask({}, "a"), "b"), "a");
  w = after(w, { event: "opened", thread: "a" }, { event: "opened", thread: "b" }, { event: "reset", count: 1 }, turn(1, "of b"), { event: "opened" });
  assert.equal(w.open?.entries, undefined);
  w = after(w, { event: "opened", thread: "a" }, { event: "reset", count: 1 }, turn(1, "of a"));
  assert.equal(w.open?.entries?.[0]?.turn.text, "of a");
});

test("after Stop not confirmed, once the agent ends by itself, a new turn shows no stale stop note", () => {
  // Working -> Stop not confirmed (stays shown while still busy)
  let w = after(
    opened("a"),
    stateOf("a", { busy: true, stopping: false, since: 100 }),
    { event: "note", text: "Stop not confirmed · check the agent's screen or try again" },
  );
  assert.equal(w.open?.note, "Stop not confirmed · check the agent's screen or try again");

  // Agent ends by itself -> stale stop note is cleared
  w = after(w, stateOf("a", { busy: false, stopping: false, interrupted: false }));
  assert.equal(w.open?.note, undefined);

  // New words sent -> working again, no stale stop note
  w = after(w, stateOf("a", { busy: true, stopping: false, since: 200 }));
  assert.equal(w.open?.note, undefined);

  // Also cleared if a brand-new turn starts without a resting state in between
  w = after(w, { event: "note", text: "Stop not confirmed · check the agent's screen or try again" });
  assert.ok(w.open?.note);
  w = after(w, stateOf("a", { busy: true, stopping: false, since: 300 }));
  assert.equal(w.open?.note, undefined);

  // Non-stop notes are not cleared by a state update
  w = after(w, { event: "note", text: "Cancelled before sending" }, stateOf("a", { busy: false }));
  assert.equal(w.open?.note, "Cancelled before sending");

  // C32: a Stop note arriving right after a resting state is ignored so it never leaks into the next turn
  w = after(w, { event: "note", text: "Stop not confirmed · check the agent's screen or try again" });
  assert.equal(w.open?.note, "Cancelled before sending");
});

test("the box that is shown while the page still connects is the same one once its thread is asked for", () => {
  for (const world of [{}, close(ask({}, "b"))]) assert.equal(unasked(world, "a").view, ask(world, "a").open?.view);
});

test("home keeps machines counts and removing a row from threads leaves the open thread intact", () => {
  let w = after(opened("a"), home([{ thread: "a", title: "Dress the window" }], { machines: [{ name: "macbook", more: 71, away: 3 }] }), stateOf("a", { title: "Dress the window" }));
  assert.deepEqual(w.machines, [{ name: "macbook", more: 71, away: 3 }]);
  w = after(w, home([], { changes: true, gone: ["a"], machines: [{ name: "macbook", more: 71, away: 4 }] }));
  assert.equal(find(w.threads, "a"), undefined);
  assert.deepEqual(w.machines, [{ name: "macbook", more: 71, away: 4 }]);
  assert.equal(w.open?.thread, "a");
  assert.equal(w.open?.refused, undefined);
  assert.equal(w.open?.state?.title, "Dress the window");
  w = after(w, home([], { changes: true }));
  assert.equal(w.machines, undefined);
});

test("what waits says that the last turn failed, also of an archived thread that is in no list", () => {
  const says = (w: World, holds?: string) => w.open && whyWaits(w.open, endedEarly(w.open, find(w.threads, "a")) === true, holds);
  const archived = after(opened("a"), home([]));
  assert.equal(says(after(archived, stateOf("a", { failed: true }))), "Its last turn failed: it waits until you send something");
  assert.equal(says(after(archived, stateOf("a", { failed: true })), "At its limit: resets 4:59pm"), "At its limit: resets 4:59pm");
  assert.equal(says(after(archived, stateOf("a", { failed: false }))), "Waits for you");
  const failed = (to: object, more = {}): string | undefined => says(after(archived, stateOf("a", { switch: { id: "s1", at: "failed", to }, ...more })));
  assert.equal(failed({ agent: "codex", model: "gpt-6", effort: "" }), "The switch to codex didn’t happen: it waits until you send something");
  assert.equal(failed({ agent: "claude", model: "sonnet", effort: "" }, { failed: true }), "The switch to sonnet didn’t happen: it waits until you send something");
  // a mallee whose state doesn't know: the list says it
  assert.equal(says(after(opened("a"), home([{ thread: "a", state: "failed" }]), stateOf("a", {}))), "Its last turn failed: it waits until you send something");
});
