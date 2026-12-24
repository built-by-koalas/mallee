import { test } from "node:test";
import assert from "node:assert/strict";
import { results } from "./results.ts";

test("cargo's binaries are summed and the failed are named", () => {
  const output = "test a::b ... FAILED\ntest result: FAILED. 4 passed; 1 failed; 0 ignored\ntest result: ok. 2 passed; 0 failed; 0 ignored";
  assert.deepEqual(results("cargo test", output, true), { passed: 6, failed: 1, names: ["a::b"] });
});

test("pytest's and node's own summaries", () => {
  assert.deepEqual(results("pytest -q", "FAILED tests/a.py::t - x\n==== 1 failed, 418 passed in 3.20s ====", true), { passed: 418, failed: 1, names: ["tests/a.py::t"] });
  assert.deepEqual(results("npm test", "✖ adds up (1.5ms)\n# pass 3\n# fail 1", true), { passed: 3, failed: 1, names: ["adds up"] });
});

test("nothing is claimed where it isn't sure", () => {
  assert.equal(results("echo 'test result: ok. 9 passed; 0 failed;'", "test result: ok. 9 passed; 0 failed;", true), undefined);
  assert.equal(results("cargo test | tail -1", "test result: ok. 9 passed; 0 failed;", true), undefined);
  assert.equal(results("cargo test && ./fake", "test result: ok. 9 passed; 0 failed;", true), undefined);
  assert.equal(results("npm test", "all 12 tests passed", true), undefined);
  // (cargo's earlier binaries would be missing from the last lines)
  assert.equal(results("cargo test", "test result: ok. 9 passed; 0 failed;", false), undefined);
});
