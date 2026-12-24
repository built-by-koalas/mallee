import assert from "node:assert/strict";
import { test } from "node:test";
import { holder, keyOf } from "./held.ts";

const side = { thread: "till", path: "art/shelf.png", before: false, blob: "a1", deleted: false, mark: "1" };

test("a picture is asked for again when its bytes are others, not at every change on the thread", () => {
  assert.equal(keyOf(side), keyOf({ ...side, mark: "2" }));
  assert.notEqual(keyOf(side), keyOf({ ...side, blob: "b2" }));
  assert.notEqual(keyOf(side), keyOf({ ...side, before: true }));
  const gone = { ...side, blob: undefined, deleted: true };
  assert.equal(keyOf(gone), keyOf({ ...gone, mark: "2" }));
  assert.notEqual(keyOf({ ...gone, deleted: false }), keyOf({ ...gone, deleted: false, mark: "2" }));
});

test("no more is held than the ceiling, and what was used longest ago goes first", () => {
  const of = (length: number) => ({ size: length, data: "x".repeat(length) });
  const held = holder(10);
  held.put("a", of(4));
  held.put("b", of(4));
  held.get("a");
  held.put("c", of(4));
  assert.deepEqual(["a", "b", "c"].map((k) => held.get(k) !== undefined), [true, false, true]);
  held.put("huge", of(11));
  assert.equal(held.get("huge"), undefined);
});

test("the old side is held by its own id: after a rebase with the same new bytes it is asked for again", () => {
  const old = { ...side, before: true, was: "w1" };
  assert.notEqual(keyOf(old), keyOf({ ...old, was: "w2" }));
  assert.equal(keyOf(old), keyOf({ ...old, blob: "b2", mark: "2" }));
  assert.equal(keyOf(side), keyOf({ ...side, was: "w2" }));
});
