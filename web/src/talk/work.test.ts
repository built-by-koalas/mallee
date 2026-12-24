import { test } from "node:test";
import assert from "node:assert/strict";
import { gathered, line } from "./work.ts";
import { blocks } from "../words.ts";
import type { Turn } from "../wire.ts";

const turn = (n: number, kind: string, text: string, more: Partial<Turn> = {}): Turn =>
  ({ n, kind, at: `2026-01-01T10:0${n}:00Z`, text, status: "", options: [], from: "", to: "", note: "", output: "", lines: 0, took: 0, ...more });
const told = (...turns: Turn[]) => gathered(blocks(turns.map((t) => ({ id: String(t.n), turn: t, before: false }))));

test("work between words is one line; words and plans stand by themselves", () => {
  const all = told(turn(0, "said", "Looking."), turn(1, "tool", "Read a.ts"), turn(2, "tool", "Edited a.ts"), turn(3, "tool", "Ran npm test"), turn(4, "said", "Done."));
  assert.deepEqual(all.map((b) => b.kind), ["prose", "work", "prose"]);
  assert.equal(all[1]?.of?.length, 3);
  assert.deepEqual(line(all[1]!, "").parts.map((p) => p.text), ["Worked 2 min · 1 file"]);
  assert.equal(told(turn(1, "tool", "Read a.ts"), turn(2, "tool", "Edited b.ts", { plan: "1. edit" })).length, 2);
});

test("one look says what it was, and a failure is still counted", () => {
  assert.equal(line(told(turn(1, "tool", "Read a.ts"))[0]!, "").parts.map((p) => p.text).join(""), "Read a.ts");
  assert.equal(line(told(turn(1, "tool", "Ran npm test", { status: "error" }), turn(2, "tool", "Read a.ts"))[0]!, "").failed, 1);
});
