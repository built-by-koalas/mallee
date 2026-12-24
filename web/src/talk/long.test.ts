import { test } from "node:test";
import assert from "node:assert/strict";
import { long } from "./long.ts";

test("over six lines is long, written as lines or as one", () => {
  assert.equal(long("a\n".repeat(5) + "a"), false);
  assert.equal(long("a\n".repeat(6) + "a"), true);
  assert.equal(long("word ".repeat(100)), true);
});
