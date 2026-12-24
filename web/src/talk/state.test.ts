import { test } from "node:test";
import assert from "node:assert/strict";
import { head, stateOf } from "./state.ts";

test("a card says how it stands in the terminal's words, and nothing once done", () => {
  assert.equal(stateOf("error", true), "failed");
  assert.equal(stateOf("rejected", false), "rejected");
  assert.equal(stateOf("interrupted", false), "interrupted");
  assert.equal(stateOf("running", false), "running");
  assert.equal(stateOf("", true, true), "asks");
  assert.equal(stateOf("ok", false), undefined);
});

test("the sign says what was done, and the word stays where the sign doesn't", () => {
  assert.deepEqual(head("Ran npm test"), { sign: "$", what: "npm test" });
  assert.deepEqual(head("Read till.ts"), { sign: "≡", what: "Read till.ts" });
  assert.deepEqual(head("Used claude-in-chrome"), { sign: "◎", what: "Used claude-in-chrome" });
});
