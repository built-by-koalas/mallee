import assert from "node:assert/strict";
import { test } from "node:test";
import type { Changes } from "../wire.ts";
import {
  across,
  between,
  changedWords,
  byFile,
  hashOf,
  diffRowNumber,
  diffRowSign,
  fileEntries,
  fileList,
  findingsNote,
  byFolder,
  nextAt,
  stepOf,
  treeRows,
  inPlace,
  fileParts,
  openFindings,
  scrollDelta,
  showNote,
  toldOf, sameFile, isPicture, fitWidth, beginOpenedFile, applyOpenedFile } from "./changes.ts";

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
    { id: "ch-file-src_2f_till_2e_ts", path: "src/till.ts", base: "till.ts", dir: "src", added: 3, removed: 1, told: "" },
    { id: "ch-file-src_2f_till__a_2e_ts", path: "src/till_a.ts", base: "till_a.ts", dir: "src", added: 2, removed: 0, told: "" },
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

test("read again: each file stays, a new one comes below, one that is gone leaves its row, and one that comes back is itself", () => {
  const read = (...files: string[]) => fileEntries({ added: 0, removed: 0, files: files.length, cut: false, stops: files.map((file) => ({ title: "", why: "", file, added: 1, removed: 0, cut: false, rows: [] })) });
  const rows = (entries: ReturnType<typeof read>) => entries.map((e) => `${e.path}${e.gone ? " gone" : ""}`);
  const first = inPlace([], read("m", "z", "z"));
  assert.deepEqual(rows(first), ["m", "z", "z"]);
  const second = inPlace(first, read("a", "z"));
  assert.deepEqual(rows(second), ["m gone", "z", "a"]);
  assert.deepEqual(fileList(second).map((f) => f.told), ["no longer changed", "", ""]);
  assert.deepEqual(rows(inPlace(second, read("a", "b", "m", "z"))), ["m", "z", "a", "b"]);
  assert.deepEqual(rows(inPlace(second, [])), ["m gone", "z gone", "a gone"]);
});

test("a file without counted lines says what is known of it, never +0", () => {
  const part = (rows: Changes["stops"][number]["rows"], added = 0) => ({ added, removed: 0, rows });
  assert.equal(toldOf([part([{ kind: "skip", text: "binary: not shown" }])]), "changed");
  assert.equal(toldOf([part([])]), "changed");
  assert.equal(toldOf([part([{ kind: "same", old: 1, new: 1, text: "x" }, { kind: "skip", old: 2, new: 2, text: "9 unchanged lines" }])]), "unchanged");
  assert.equal(toldOf([part([]), part([], 2)]), "");
});

test("counts only open findings across all stops, including The whole change", () => {
  const f = (id: string, state: "open" | "addressed" | "resolved") => ({ id, state });
  const changes: Changes = {
    added: 1,
    removed: 0,
    files: 1,
    cut: false,
    stops: [
      { title: "The whole change", why: "", file: "", added: 0, removed: 0, cut: false, rows: [], findings: [f("t1", "open"), f("t2", "resolved")] },
      { title: "till.ts", why: "", file: "src/till.ts", added: 1, removed: 0, cut: false, rows: [], findings: [f("t3", "open"), f("t4", "addressed"), f("t5", "open"), f("t3", "open")] },
    ],
  };
  assert.equal(openFindings(changes), 3);
  assert.equal(findingsNote(openFindings(changes)), "3 findings, in the terminal’s Review");
  const wholeOnly: Changes = {
    added: 0,
    removed: 0,
    files: 0,
    cut: false,
    stops: [{ title: "The whole change", why: "", file: "", added: 0, removed: 0, cut: false, rows: [], findings: [f("t1", "open")] }],
  };
  assert.equal(openFindings(wholeOnly), 1);
  assert.equal(findingsNote(openFindings(wholeOnly)), "1 finding, in the terminal’s Review");
  const settled: Changes = {
    added: 1,
    removed: 0,
    files: 1,
    cut: false,
    stops: [{ title: "till.ts", why: "", file: "src/till.ts", added: 1, removed: 0, cut: false, rows: [], findings: [f("t2", "resolved"), f("t4", "addressed")] }],
  };
  assert.equal(openFindings(settled), 0);
  assert.equal(findingsNote(openFindings(settled)), "");
});

test("a name in the thread is its file, as a whole path too, and not another that ends alike", () => {
  assert.ok(sameFile("src/till.ts", "src/till.ts"));
  assert.ok(sameFile("/home/k/shop/src/till.ts", "src/till.ts"));
  assert.ok(!sameFile("src/untill.ts", "till.ts"));
});

test("files by folder, and the terminal review's keys", () => {
  const files = [{ dir: "src", n: 1 }, { dir: "docs", n: 2 }, { dir: "src", n: 3 }];
  assert.deepEqual(byFolder(files).map(([dir, its]) => [dir, its.map((f) => f.n)]), [["src", [1]], ["docs", [2]], ["src", [3]]]);
  assert.deepEqual(stepOf("", "n"), { to: "finding", way: 1 });
  assert.deepEqual(stepOf("[", "h"), { to: "change", way: -1 });
  assert.deepEqual(stepOf("]", "f"), { to: "file", way: 1 });
  assert.equal(stepOf("", "h"), undefined);
  assert.equal(stepOf("]", "n"), undefined);
  assert.deepEqual([nextAt([0, 100, 200], 100, 1), nextAt([0, 100, 200], 100, -1), nextAt([0], 0, 1)], [2, 0, undefined]);
});

test("files as a tree, a lone folder named with its folder, nothing under a closed one", () => {
  const files = ["", "src", "src/a/b", "src/a/b", "docs"].map((dir, n) => ({ dir, n }));
  const said = (closed: string[]) => treeRows(files, new Set(closed)).map((r) => `${r.depth} ${"file" in r ? r.file.n : `${r.folder}${r.open ? "/" : " closed"}`}`);
  assert.deepEqual(said([]), ["0 0", "0 src/", "1 1", "1 a/b/", "2 2", "2 3", "0 docs/", "1 4"]);
  assert.deepEqual(said(["src"]), ["0 0", "0 src closed", "0 docs/", "1 4"]);
  assert.equal(treeRows(files, new Set(["src/a/b"])).length, 6);
});

test("a file's parts are one card's, in the order they came", () => {
  const e = (id: string, path: string) => ({ id, path, base: path, dir: "", added: 1, removed: 0, title: "", why: "", rows: [], cut: false });
  assert.deepEqual(byFile([e("1", "a"), e("2", "b"), e("3", "a")]).map((parts) => parts.map((p) => p.id)), [["1", "3"], ["2"]]);
});

test("the lines between two parts are counted, unless a part says them", () => {
  const line = (n: number) => ({ kind: "same" as const, old: n, new: n, text: "" });
  assert.equal(between([line(14)], [line(41)]), 26);
  assert.equal(between([line(14)], [line(15)]), undefined);
  assert.equal(between([line(14), { kind: "skip", text: "25 lines without a change" }], [line(41)]), undefined);
});

test("a changed line makes another hash", () => {
  const part = (text: string) => [{ added: 1, removed: 0, rows: [{ kind: "add" as const, new: 1, text }] }];
  assert.equal(hashOf(part("a")), hashOf(part("a")));
  assert.notEqual(hashOf(part("a")), hashOf(part("b")));
});

test("a removed line stands beside the one that took its place", () => {
  const rows = ["same", "del", "del", "add", "same"].map((kind, i) => ({ kind: kind as "same" | "add" | "del", text: String(i) }));
  assert.deepEqual(across(rows).map((a) => [a.left?.text, a.right?.text]), [["0", "0"], ["1", "3"], ["2", undefined], ["4", "4"]]);
});

test("only the words that changed are marked", () => {
  assert.deepEqual(changedWords("return round(a);", "return floor(a);"), [[[7, 12]], [[7, 12]]]);
  assert.deepEqual(changedWords("alpha", "beta"), [[], []]);
});

test("a picture is known by its name, and an svg is none", () => {
  assert.deepEqual(["a/shelf.PNG", "b.jpeg", "c.webp", "d.gif", "e.svg", "png", "f.png.txt"].map(isPicture), [true, true, true, true, false, false, false]);
});

test("a picture whose bytes changed isn't the one that was looked at", () => {
  const part = { added: 0, removed: 0, rows: [] };
  assert.notEqual(hashOf([{ ...part, blob: "a1" }]), hashOf([{ ...part, blob: "b2" }]));
  assert.notEqual(hashOf([{ ...part, blob: "a1" }]), hashOf([part]));
});

test("a file with no lines to count is told in the server's word", () => {
  const part = { added: 0, removed: 0, rows: [] };
  assert.deepEqual((["new", "deleted", "renamed", "changed", undefined] as const).map((change) => toldOf([{ ...part, ...(change && { change }) }])), ["new", "deleted", "renamed", "changed", "changed"]);
  assert.equal(toldOf([{ ...part, added: 1, change: "new" }]), "");
});

test("a picture is decoded no larger than 1600 either way: a tall one too", () => {
  assert.deepEqual([fitWidth(800, 600), fitWidth(3200, 1000), fitWidth(1600, 25000), fitWidth(400, 3200)], [undefined, 1600, 102, 200]);
});

test("opened file keeps its shown result while refreshing on mark, and clears stale content on error", () => {
  type FileRes = { file: string; rows: unknown[]; cut: boolean };
  const first = beginOpenedFile<FileRes, undefined>(undefined, "t1", "src/a.ts");
  assert.deepEqual(first, { state: { thread: "t1", path: "src/a.ts" }, fresh: true });
  const loaded = applyOpenedFile(first.state, "t1", "src/a.ts", { result: { file: "src/a.ts", rows: [], cut: false } });
  assert.equal(loaded.jump, true);
  assert.deepEqual(loaded.state.result, { file: "src/a.ts", rows: [], cut: false });

  // Refreshing the same thread+path when mark changes keeps the existing result in place and does not steal focus
  const refreshing = beginOpenedFile(loaded.state, "t1", "src/a.ts");
  assert.equal(refreshing.fresh, false);
  assert.deepEqual(refreshing.state.result, { file: "src/a.ts", rows: [], cut: false });
  const updated = applyOpenedFile(refreshing.state, "t1", "src/a.ts", { result: { file: "src/a.ts", rows: [], cut: true } });
  assert.equal(updated.jump, false);
  assert.equal(updated.state.result?.cut, true);

  // If refresh returns an error (e.g. file became shut or removed), stale content is not kept
  const errored = applyOpenedFile(updated.state, "t1", "src/a.ts", { error: "This file can’t be shown here." });
  assert.equal(errored.jump, false);
  assert.equal(errored.state.result, undefined);
  assert.equal(errored.state.error, "This file can’t be shown here.");

  // Switching to another file starts fresh
  const next = beginOpenedFile(updated.state, "t1", "src/b.ts");
  assert.deepEqual(next, { state: { thread: "t1", path: "src/b.ts" }, fresh: true });
});
