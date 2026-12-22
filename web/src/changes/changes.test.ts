import assert from "node:assert/strict";
import { test } from "node:test";
import type { Changes } from "../wire.ts";
import {
  beginChanges,
  diffRowNumber,
  diffRowSign,
  extOfPath,
  failChanges,
  fileEntries,
  fileParts,
  finishChanges,
} from "./changes.ts";

const sampleChanges: Changes = {
  added: 3,
  removed: 1,
  files: 1,
  cut: false,
  stops: [
    {
      title: "Round till totals",
      why: "Avoids half-cent drift",
      file: "src/till.ts",
      added: 3,
      removed: 1,
      rows: [
        { kind: "same", old: 9, new: 9, text: "export function total() {" },
        { kind: "del", old: 10, text: "  return sum;" },
        { kind: "add", new: 10, text: "  return Math.round(sum);" },
        { kind: "skip", text: "11 lines without a change" },
      ],
    },
  ],
};

test("splits file paths into name, folder and extension", () => {
  assert.deepEqual(fileParts("src/pages/BasketRow.jsx"), { base: "BasketRow.jsx", dir: "src/pages" });
  assert.deepEqual(fileParts("README.md"), { base: "README.md", dir: "" });
  assert.equal(extOfPath("src/till.TS"), "ts");
  assert.equal(extOfPath("Makefile"), "");
});

test("maps review stops to stable entries, line numbers and signs", () => {
  const [entry] = fileEntries(sampleChanges);
  assert.equal(entry?.id, "ch-file-0");
  assert.equal(entry?.base, "till.ts");
  assert.equal(entry?.dir, "src");
  assert.deepEqual(entry?.rows.map(diffRowNumber), [9, 10, 10, undefined]);
  assert.deepEqual(entry?.rows.map(diffRowSign), [" ", "-", "+", ""]);
});

test("keeps previous changes when refreshing the same thread and clears them on another", () => {
  const loaded = finishChanges(beginChanges(undefined, "a"), "a", sampleChanges);
  const refreshing = beginChanges(loaded, "a");
  assert.equal(refreshing.loading, true);
  assert.equal(refreshing.changes, sampleChanges);

  const failedRefresh = failChanges(refreshing, "a", "Lost connection");
  assert.equal(failedRefresh.changes, sampleChanges);
  assert.equal(failedRefresh.error, "Lost connection");
  assert.equal(failedRefresh.loading, false);

  const switched = beginChanges(failedRefresh, "b");
  assert.equal(switched.thread, "b");
  assert.equal(switched.changes, undefined);
  assert.equal(switched.error, undefined);

  assert.equal(finishChanges(switched, "a", sampleChanges), switched);
  assert.equal(failChanges(switched, "a", "Old error"), switched);
});
