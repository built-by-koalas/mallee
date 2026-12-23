import assert from "node:assert/strict";
import { test } from "node:test";
import type { Turn } from "../wire.ts";
import { CARDS, said } from "./made-up.ts";
import { saidTo } from "./said.ts";

const asked = (more: Partial<Turn>): Turn => ({ ...said(1, "Which?"), kind: "question", options: ["Edit", "Review", "Wait, then go"], ...more });

test("an answer is what was picked, or words of one's own", () => {
  assert.equal(saidTo(asked({})), undefined);
  assert.deepEqual(saidTo(asked({ answer: "Wait, then go" })), { picked: ["Wait, then go"] });
  assert.deepEqual(saidTo(asked({ answer: "Edit, Review" })), { picked: ["Edit", "Review"] });
  assert.deepEqual(saidTo(asked({ answer: "Edit, Wait, then go" })), { picked: ["Edit", "Wait, then go"] });
  assert.deepEqual(saidTo(asked({ answer: "Edit, but later" })), { picked: [], own: "Edit, but later" });
  assert.deepEqual(saidTo(asked({ answer: "Edit, later", asking: { place: 1, of: 1, picked: [1], own: "later" } })), { picked: ["Edit"], own: "later" });
});

test("each made-up thread has an id of its own", () => {
  assert.equal(new Set(CARDS.map((c) => c.thread)).size, CARDS.length);
});
