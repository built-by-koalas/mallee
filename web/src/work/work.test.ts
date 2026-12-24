import assert from "node:assert/strict";
import { test } from "node:test";
import type { Turn } from "../wire.ts";
import type { Entry } from "../world.ts";
import { CLOSED, hold, lastCommand, lastPlan, stands, toggle } from "./work.ts";

const turn = (n: number, of: Partial<Turn>): Entry => ({
  id: String(n), before: false,
  turn: { n, kind: "tool", at: "", text: "", status: "ok", options: [], from: "", to: "", note: "", output: "", lines: 0, took: 0, ...of },
});

test("the last command and the last plan of a conversation", () => {
  const entries = [turn(1, { text: "Ran ls" }), turn(2, { plan: "1. Dig" }), turn(3, { text: "Ran npm t…", note: "npm test" }), turn(4, { text: "Read a.ts" })];
  assert.equal(lastCommand(entries)?.command, "npm test");
  assert.equal(lastPlan(entries), "1. Dig");
  assert.equal(lastCommand([]), undefined);
  assert.equal(lastPlan([]), undefined);
});

test("closed at first, one thread's until held", () => {
  assert.equal(stands(CLOSED, "claude:a"), false);
  const open = toggle(CLOSED, "claude:a");
  assert.deepEqual([stands(open, "claude:a"), stands(open, "claude:b")], [true, false]);
  const held = hold(open, "claude:a");
  assert.equal(stands(held, "claude:b"), true);
  assert.equal(stands(toggle(held, "claude:b"), "claude:b"), false);
  assert.deepEqual(stands(hold(held, "claude:b"), "claude:b"), true);
});
