import assert from "node:assert/strict";
import { test } from "node:test";
import { allows, askHint, freest, loosens, ranked, strayed } from "./modes.ts";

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

test("a mode asks for a yes where more goes ahead than before, and none on the way back", () => {
  const [auto, manual, edits, plan] = claude;
  assert.ok(auto && manual && edits && plan);
  const asks = (from: string): string[] => claude.filter((m) => m.id !== from && loosens(claude, from, m)).map((m) => m.id);
  assert.deepEqual([asks("plan"), asks("manual"), asks("accept edits"), asks("auto")], [["auto", "accept edits"], ["auto", "accept edits"], ["auto"], []]);
  // (nobody can tell what goes ahead in the one it is in)
  assert.deepEqual(asks("bypass permissions"), ["auto", "accept edits"]);
  assert.deepEqual([allows(edits), allows(auto)], ["edits go ahead without asking.", "edits and safe commands go ahead."]);
});

test("another mode than the chosen one is said, with what it does unasked", () => {
  assert.equal(strayed("claude", claude, "plan", "plan"), undefined);
  assert.equal(strayed("claude", claude, "plan", "manual"), "claude is in Manual now, not in Plan.");
  assert.equal(strayed("claude", claude, "plan", "auto"), "claude is in Auto now, not in Plan: edits and safe commands go ahead.");
  // (one that can't be chosen here, and isn't in the list)
  assert.equal(strayed("claude", claude, "plan", "bypass permissions"), "claude is in Bypass permissions now, not in Plan: everything goes ahead.");
});

test("grok's default may act without asking: going into it from auto-review needs a yes", () => {
  const grok = [{ id: "auto-review", does: "reviews", free: true }, { id: "default", does: "grok decides by its own settings what it asks", free: false }, { id: "plan", does: "plans", free: false }];
  assert.equal(loosens(grok, "auto-review", grok[1]!), true);
  assert.equal(loosens(grok, "plan", grok[1]!), false);
});

test("opencode's ask says what it covers, and no other mode or agent is said to", () => {
  assert.equal(askHint("opencode", "ask"), "Asks before commands and edits");
  assert.equal(askHint("grok", "ask"), "grok decides by its own settings what it asks");
  assert.deepEqual([askHint("opencode", "auto"), askHint("opencode", ""), askHint("opencode", undefined), askHint("claude", "ask")], [undefined, undefined, undefined, undefined]);
});
