import assert from "node:assert/strict";
import { test } from "node:test";
import { diffRowNumber, extOfPath, fileEntries, fileParts, locationNote } from "./changes.ts";
import type { Changes } from "./wire.ts";

test("splits file paths into name, folder and extension", () => {
  assert.deepEqual(fileParts("src/pages/BasketRow.jsx"), { base: "BasketRow.jsx", dir: "src/pages" });
  assert.deepEqual(fileParts("README.md"), { base: "README.md", dir: "" });
  assert.equal(extOfPath("src/till.TS"), "ts");
  assert.equal(extOfPath("Makefile"), "");
});

test("maps review stops to stable entries and picks diff line numbers", () => {
  const changes: Changes = {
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
  const [entry] = fileEntries(changes);
  assert.equal(entry?.id, "changes-file-0");
  assert.equal(entry?.base, "till.ts");
  assert.equal(entry?.dir, "src");
  assert.deepEqual(entry?.rows.map(diffRowNumber), [9, 10, 10, undefined]);
});

test("location notes reflect own copy vs checkout folder", () => {
  assert.equal(
    locationNote("shop", "claude", true),
    "They are in this thread\u2019s own copy, your shop folder is as it was. Tell claude when you want them there.",
  );
  assert.equal(locationNote(undefined, undefined, true), "They are in this thread\u2019s own copy.");
  assert.equal(locationNote("shop", "claude", false), "They are in your shop folder already.");
  assert.equal(locationNote("shop", "claude", undefined), undefined);
});
