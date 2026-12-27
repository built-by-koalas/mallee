import { test } from "node:test";
import assert from "node:assert/strict";
import { gathered } from "./work.ts";
import { blocks, summary } from "../words.ts";
import type { Turn } from "../wire.ts";

const turn = (n: number, kind: string, text: string, more: Partial<Turn> = {}): Turn =>
  ({ n, kind, at: `2026-01-01T10:0${n}:00Z`, text, status: "", options: [], from: "", to: "", note: "", output: "", lines: 0, took: 0, ...more });
const all = (...turns: Turn[]) => gathered(blocks(turns.map((t) => ({ id: String(t.n), turn: t, before: false }))));
/** The same with two later turns, so these are earlier ones. */
const told = (...turns: Turn[]) => all(...turns, turn(8, "asked", "And now?"), turn(9, "asked", "Well?")).slice(0, -2);

test("work between words is one line; words and plans stand by themselves", () => {
  const all = told(turn(0, "said", "Looking."), turn(1, "tool", "Read a.ts"), turn(2, "tool", "Edited a.ts"), turn(3, "tool", "Ran npm test"), turn(4, "said", "Done."));
  assert.deepEqual(all.map((b) => b.kind), ["prose", "work", "prose"]);
  assert.equal(all[1]?.of?.length, 3);
  assert.equal(told(turn(1, "tool", "Read a.ts"), turn(2, "tool", "Edited b.ts", { plan: "1. edit" })).length, 2);
});

test("the turn at work and the one before it stay as they were", () => {
  const kinds = all(turn(0, "asked", "a"), turn(1, "tool", "Read a.ts"), turn(2, "asked", "b"), turn(3, "tool", "Read b.ts"), turn(4, "asked", "c"), turn(5, "tool", "Read c.ts")).map((b) => b.kind);
  assert.deepEqual(kinds, ["person", "work", "person", "tools", "person", "tools"]);
  assert.equal(all(turn(1, "tool", "Read a.ts"))[0]?.kind, "tools");
});

test("a failure in folded work is still counted", () => {
  assert.equal(summary(told(turn(1, "tool", "Ran npm test", { status: "error" }), turn(2, "tool", "Read a.ts"))[0]!.turns, "").failed, 1);
});

const FOLDED = { tools: "folded", thoughts: "folded" } as const;
const canvas = (rules: Parameters<typeof gathered>[1], ...turns: Turn[]) => gathered(blocks(turns.map((t) => ({ id: String(t.n), turn: t, before: false }))), rules);
const kinds = (rules: Parameters<typeof gathered>[1], ...turns: Turn[]) => canvas(rules, ...turns).map((b) => b.kind);

test("in Canvas the last turn folds too, but not what nothing has followed or what still runs", () => {
  const did = [turn(0, "asked", "a"), turn(1, "tool", "Read a.ts"), turn(2, "said", "Now the test."), turn(3, "tool", "Ran npm test")];
  assert.deepEqual(kinds(FOLDED, ...did), ["person", "work", "prose", "command"]);
  assert.deepEqual(kinds(FOLDED, ...did, turn(4, "said", "Done.")), ["person", "work", "prose", "work", "prose"]);
  assert.deepEqual(kinds(FOLDED, turn(1, "tool", "Ran npm test", { status: "running" }), turn(2, "said", "Waiting.")), ["command", "prose"]);
});

test("the person's own layout rules win over the fold", () => {
  const did = [turn(1, "thought", "Hm."), turn(2, "tool", "Read a.ts"), turn(3, "said", "Done.")];
  assert.deepEqual(kinds({ tools: "expanded", thoughts: "folded" }, ...did), ["thought", "tools", "prose"]);
  assert.deepEqual(kinds({ tools: "folded", thoughts: "expanded" }, ...did), ["thought", "work", "prose"]);
  assert.equal(canvas({ tools: "folded", thoughts: "hidden" }, ...did)[0]?.turns.length, 1);
});

test("the line counts edits' lines and thoughts", () => {
  const all = canvas(FOLDED, turn(1, "thought", "Hm."), turn(2, "tool", "Edited a.ts +14 −3", { status: "ok" }), turn(3, "thought", "So."), turn(4, "said", "Done."));
  assert.equal(summary(all[0]!.turns, "").parts.map((p) => p.text).join(""), "Thought twice, edited a.ts +14 −3");
});
