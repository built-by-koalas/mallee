import assert from "node:assert/strict";
import { test } from "node:test";
import { list, type Node } from "../list.ts";
import type { Row } from "../wire.ts";
import { byWorktree, grow, longest } from "./tree.ts";

const NOW = new Date(2026, 11, 23, 12);
const hours = (n: number): number => NOW.getTime() / 1000 - n * 3600;
const row = (thread: string, more: Partial<Row> = {}): Row => ({
  thread, name: "", machine: "macbook", project: "shop", worktree: "", branch: "", agent: "claude", model: "", effort: "", title: thread,
  state: "idle", doing: "", active: hours(1), koala: false, current: false, live: false, helpers: 0, ...more,
});
const ids = (nodes: Node[]): string[] => nodes.map((n) => [n.row.thread, ...(n.subs.length > 0 ? [`(${ids(n.subs).join(" ")})`] : [])].join(""));
const shop = (rows: Row[], open?: string) => {
  const [trunk] = grow(list(rows, NOW).projects, open);
  assert.ok(trunk);
  return { branches: ids(trunk.branches), done: ids(trunk.done), earlier: ids(trunk.earlier) };
};

test("what is finished folds into its trunk, helpers too, and what waits stands first", () => {
  const rows = [row("runs", { state: "working" }), row("helps", { parent: "runs", state: "working" }), row("helped", { parent: "runs" }), row("rests"), row("old", { active: hours(80) }), row("asks", { state: "asks", active: hours(90) }), row("kept", { pinned: true }), row("muted", { state: "unread", muted: true })];
  assert.deepEqual(shop(rows), { branches: ["asks", "kept", "runs(helps)"], done: ["muted", "rests", "helped"], earlier: ["old"] });
});

test("the open thread is never folded, nor a parent whose helper wants something", () => {
  const rows = [row("rests"), row("lead"), row("deep", { parent: "lead" }), row("asks", { parent: "deep", state: "asks" })];
  assert.deepEqual(shop(rows, "rests").branches, ["lead(deep(asks))", "rests"]);
});

test("the question that has waited longest, of those that can be answered here", () => {
  const rows = [row("new", { state: "asks", since: hours(1) }), row("long", { state: "asks", since: hours(3) }), row("helper", { state: "asks", since: hours(9), parent: "new" }), row("far", { state: "asks", since: hours(9), machine: "fedora" })];
  assert.equal(longest(rows, "macbook")?.thread, "long");
});

test("threads stand under their worktree, what asks first, the folder itself by its branch", () => {
  const rows = [row("a", { state: "working", branch: "main" }), row("b", { state: "working", worktree: "till", branch: "till-fix" }), row("c", { state: "asks", worktree: "seeds", branch: "seeds" })];
  const [trunk] = grow(list(rows, NOW).projects, undefined);
  assert.deepEqual(byWorktree(trunk?.branches ?? []).map((w) => [w.name, w.branch, ids(w.nodes)]), [["seeds", "", ["c"]], ["main", "", ["a"]], ["till", "till-fix", ["b"]]]);
});
