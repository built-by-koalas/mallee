import assert from "node:assert/strict";
import { test } from "node:test";
import type { Changes } from "../wire.ts";
import {
  diffRowNumber,
  diffRowSign,
  fileEntries,
  fileList,
  fileParts,
  scrollDelta,
  showNote,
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
      cut: false,
      rows: [
        { kind: "same", old: 9, new: 9, text: "export function total() {" },
        { kind: "del", old: 10, text: "  return sum;" },
        { kind: "add", new: 10, text: "  return Math.round(sum);" },
        { kind: "skip", text: "11 lines without a change" },
      ],
    },
  ],
};

test("splits file paths into name and folder", () => {
  assert.deepEqual(fileParts("src/pages/BasketRow.jsx"), { base: "BasketRow.jsx", dir: "src/pages" });
  assert.deepEqual(fileParts("README.md"), { base: "README.md", dir: "" });
});

test("maps review stops to file-based ids, line numbers and signs", () => {
  const [entry] = fileEntries(sampleChanges);
  assert.equal(entry?.id, "ch-file-src_2f_till_2e_ts");
  assert.equal(entry?.base, "till.ts");
  assert.equal(entry?.dir, "src");
  assert.deepEqual(entry?.rows.map(diffRowNumber), [9, 10, 10, undefined]);
  assert.deepEqual(entry?.rows.map(diffRowSign), [" ", "-", "+", ""]);
});

test("skips non-file stops and groups multiple stops for the same file", () => {
  const changes: Changes = {
    added: 5,
    removed: 1,
    files: 2,
    cut: false,
    stops: [
      { title: "The whole change", why: "General remarks", file: "", added: 0, removed: 0, cut: false, rows: [] },
      { title: "First edit", why: "", file: "src/till.ts", added: 2, removed: 1, cut: false, rows: [] },
      { title: "Second edit", why: "", file: "src/till.ts", added: 1, removed: 0, cut: false, rows: [] },
      { title: "till_a.ts", why: "", file: "src/till_a.ts", added: 2, removed: 0, cut: false, rows: [] },
    ],
  };
  const entries = fileEntries(changes);
  assert.deepEqual(entries.map((e) => e.id), [
    "ch-file-src_2f_till_2e_ts",
    "ch-file-src_2f_till_2e_ts--2",
    "ch-file-src_2f_till__a_2e_ts",
  ]);
  assert.equal(entries[0]?.id === entries[2]?.id, false);
  const list = fileList(entries);
  assert.deepEqual(list, [
    { id: "ch-file-src_2f_till_2e_ts", path: "src/till.ts", base: "till.ts", dir: "src", added: 3, removed: 1 },
    { id: "ch-file-src_2f_till__a_2e_ts", path: "src/till_a.ts", base: "till_a.ts", dir: "src", added: 2, removed: 0 },
  ]);
});

test("hides stop notes that only repeat the filename or path", () => {
  assert.equal(showNote({ title: "till.ts", path: "src/shop/till.ts", base: "till.ts" }), false);
  assert.equal(showNote({ title: "src/shop/till.ts", path: "src/shop/till.ts", base: "till.ts" }), false);
  assert.equal(showNote({ title: "", path: "src/shop/till.ts", base: "till.ts" }), false);
  assert.equal(showNote({ title: "Round till totals", path: "src/shop/till.ts", base: "till.ts" }), true);
});

test("computes scroll adjustment to keep the anchored card in place", () => {
  assert.equal(scrollDelta(693, 40, 0), 653);
  assert.equal(scrollDelta(52, 40, 12), 0);
});
