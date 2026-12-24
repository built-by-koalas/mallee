import { test } from "node:test";
import assert from "node:assert/strict";
import { feet, modelName } from "./foot.ts";
import type { Turn } from "../wire.ts";

const turn = (n: number, kind: string, more: Partial<Turn> = {}) =>
  ({ id: String(n), before: false, turn: { n, kind, at: `2026-01-01T10:00:${String(n).padStart(2, "0")}Z`, text: "", status: "", options: [], from: "", to: "", note: "", output: "", lines: 0, took: 0, ...more } });
const used = (message: string, out: number) => ({ usage: { message, model: "claude-opus-5-5", out } });

test("a turn ends with what it took, on what, what it wrote and how much it did", () => {
  const entries = [turn(1, "asked"), turn(2, "tool", used("a", 900)), turn(3, "said", used("a", 1000)), turn(4, "said", used("b", 900)), turn(5, "took", { text: "48000" })];
  assert.deepEqual([...feet(entries, false)], [[4, "48s  ·  opus 5.5  ·  1.9k tokens  ·  1 step"]]);
});

test("only what is known is said, and nothing while it is written", () => {
  assert.deepEqual([...feet([turn(1, "asked"), turn(9, "said")], false)], [[9, "8s"]]);
  assert.deepEqual([...feet([turn(1, "asked"), turn(9, "said")], true)], []);
  assert.deepEqual([...feet([turn(1, "said", { at: "" })], false)], []);
  assert.equal(modelName("anthropic/claude-haiku-5-5"), "haiku 5.5");
  assert.equal(modelName("gpt-6"), "gpt 6");
});
