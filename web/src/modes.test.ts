import assert from "node:assert/strict";
import { test } from "node:test";
import { freest, ranked, strayed } from "./modes.ts";

const claude = [
  { id: "auto", does: "edits and safe commands go ahead", free: true },
  { id: "manual", does: "asks before each change and command", free: false },
  { id: "accept edits", does: "edits go ahead, commands ask", free: true },
  { id: "plan", does: "reads and plans, changes nothing", free: false },
];

test("the modes stand from the one that changes nothing to the one that asks least", () => {
  assert.deepEqual(ranked(claude).map((m) => m.id), ["plan", "manual", "accept edits", "auto"]);
  assert.deepEqual(claude.filter(freest).map((m) => m.id), ["auto"]);
});

test("another mode than the chosen one is said, with what it does unasked", () => {
  assert.equal(strayed("claude", claude, "plan", "plan"), undefined);
  assert.equal(strayed("claude", claude, "plan", "manual"), "claude is in Manual now, not in Plan.");
  assert.equal(strayed("claude", claude, "plan", "auto"), "claude is in Auto now, not in Plan: edits and safe commands go ahead.");
  // (one that can't be chosen here, and isn't in the list)
  assert.equal(strayed("claude", claude, "plan", "bypass permissions"), "claude is in Bypass permissions now, not in Plan: everything goes ahead.");
});
