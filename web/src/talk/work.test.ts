import { test } from "node:test";
import assert from "node:assert/strict";
import { gathered, line } from "./work.ts";
import { blocks } from "../words.ts";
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
  assert.deepEqual(line(all[1]!, "").parts.map((p) => p.text), ["Worked 2 min · 1 file"]);
  assert.equal(told(turn(1, "tool", "Read a.ts"), turn(2, "tool", "Edited b.ts", { plan: "1. edit" })).length, 2);
});

test("the turn at work and the one before it stay as they were", () => {
  const kinds = all(turn(0, "asked", "a"), turn(1, "tool", "Read a.ts"), turn(2, "asked", "b"), turn(3, "tool", "Read b.ts"), turn(4, "asked", "c"), turn(5, "tool", "Read c.ts")).map((b) => b.kind);
  assert.deepEqual(kinds, ["person", "work", "person", "tools", "person", "tools"]);
  assert.equal(all(turn(1, "tool", "Read a.ts"))[0]?.kind, "tools");
});

test("one look says what it was, and a failure is still counted", () => {
  assert.equal(line(told(turn(1, "tool", "Read a.ts"))[0]!, "").parts.map((p) => p.text).join(""), "Read a.ts");
  assert.equal(line(told(turn(1, "tool", "Ran npm test", { status: "error" }), turn(2, "tool", "Read a.ts"))[0]!, "").failed, 1);
});
