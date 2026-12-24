import { test } from "node:test";
import assert from "node:assert/strict";
import { firstWords, thinned } from "./ticks.ts";

test("a long talk's marks are thinned evenly, and the ends stay", () => {
  assert.deepEqual(thinned([1, 2, 3], 5), [1, 2, 3]);
  assert.deepEqual(thinned([0, 1, 2, 3, 4, 5, 6, 7, 8], 5), [0, 2, 4, 6, 8]);
});

test("a mark says a message's first words", () => {
  assert.equal(firstWords("\nCount the shelf.\nThen the bread."), "Count the shelf.");
  assert.equal(firstWords("word ".repeat(30)), `${"word ".repeat(12).trim()}…`);
});
