import assert from "node:assert/strict";
import { test } from "node:test";
import type { Turn } from "../wire.ts";
import { patchRows, totals } from "./patch.ts";

const turn = (more: Partial<Turn> = {}): Turn => ({
  n: 1,
  kind: "tool",
  at: "",
  text: "Edited src/till.ts",
  status: "ok",
  options: [],
  from: "",
  to: "",
  note: "",
  output: "",
  lines: 0,
  took: 0,
  ...more,
});

test("numbers continue across two hunks with a gap between", () => {
  const edit = turn({
    file: "src/till.ts",
    patch: "@@ -12,2 +12,3 @@\n-old\n+new\n+next\n rest\n@@ -33 +34 @@\n-last\n+end\n",
  });
  assert.deepEqual(patchRows(edit), [
    { kind: "line", n: 12, sign: "-", text: "old" },
    { kind: "line", n: 12, sign: "+", text: "new" },
    { kind: "line", n: 13, sign: "+", text: "next" },
    { kind: "line", n: 14, sign: " ", text: "rest" },
    { kind: "gap" },
    { kind: "line", n: 33, sign: "-", text: "last" },
    { kind: "line", n: 34, sign: "+", text: "end" },
  ]);
  assert.deepEqual(totals(edit), { added: 3, removed: 2 });
});

test("codex file markers stay without offsets and drop only for a single-file edit", () => {
  const multi = turn({
    files: ["src/till.ts", "src/garden.ts"],
    patch: "*** Update File: src/till.ts\n@@\n+const open = true;\n*** Update File: src/garden.ts\n@@\n-const open = false;",
  });
  assert.deepEqual(patchRows(multi), [
    { kind: "file", text: "Update File: src/till.ts" },
    { kind: "line", sign: "+", text: "const open = true;" },
    { kind: "file", text: "Update File: src/garden.ts" },
    { kind: "line", sign: "-", text: "const open = false;" },
  ]);
  assert.deepEqual(totals(multi), { added: 1, removed: 1 });

  const single = turn({
    file: "src/till.ts",
    patch: "*** Update File: src/till.ts\n@@\n+const open = true;",
  });
  assert.deepEqual(patchRows(single), [{ kind: "line", sign: "+", text: "const open = true;" }]);
});

test("wrote alone makes unnumbered additions and totals fall back to text counts then wrote", () => {
  const onlyWrote = turn({ wrote: ["line one", "line two"] });
  assert.deepEqual(patchRows(onlyWrote), [
    { kind: "line", sign: "+", text: "line one" },
    { kind: "line", sign: "+", text: "line two" },
  ]);
  assert.deepEqual(totals(onlyWrote), { added: 2, removed: 0 });

  const withCounts = turn({ text: "Edited src/shop.ts +4 \u22122", wrote: ["only one"] });
  assert.deepEqual(totals(withCounts), { added: 4, removed: 2 });
});

test("a no-newline marker is unnumbered and does not advance line numbers", () => {
  const edit = turn({
    file: "src/till.ts",
    patch: "@@ -1,2 +1,2 @@\n-old\n\\ No newline at end of file\n+new\n\\ No newline at end of file\n",
  });
  assert.deepEqual(patchRows(edit), [
    { kind: "line", n: 1, sign: "-", text: "old" },
    { kind: "line", sign: "", text: "\\ No newline at end of file" },
    { kind: "line", n: 1, sign: "+", text: "new" },
    { kind: "line", sign: "", text: "\\ No newline at end of file" },
  ]);
  assert.deepEqual(totals(edit), { added: 1, removed: 1 });
});

test("a rejected or unconfirmed edit shows no rows", () => {
  const patch = "@@ -1 +1 @@\n+x";
  assert.deepEqual(patchRows(turn({ status: "rejected", patch })), []);
  assert.deepEqual(patchRows(turn({ status: "", patch })), []);
  assert.deepEqual(patchRows(turn({ status: "error", wrote: ["x"] })), []);
});
