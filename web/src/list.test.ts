import assert from "node:assert/strict";
import { test } from "node:test";
import { comes, list, nothing, olderOn, parts, wants } from "./list.ts";
import type { Row } from "./wire.ts";

const NOW = new Date(2026, 11, 22, 9);
const hours = (n: number): number => NOW.getTime() / 1000 - n * 3600;
const row = (thread: string, more: Partial<Row> = {}): Row => ({
  thread, name: "", machine: "macbook", project: "shop", worktree: "", branch: "", agent: "claude", model: "", effort: "", title: thread,
  state: "idle", doing: "", active: hours(1), koala: false, current: false, live: false, helpers: 0, ...more,
});
const names = (rows: Row[]): object => Object.fromEntries((list(rows, NOW).projects.find((p) => p.name === "shop")?.days ?? []).map((d) => [d.name, d.threads.map((n) => n.row.thread)]));

test("threads stand under their day, and what wants something under today", () => {
  const rows = [row("old", { active: hours(80) }), row("asks", { active: hours(90), state: "asks" }), row("late", { active: hours(12) }), row("new"), row("newest", { active: hours(0) }), row("away", { project: "garden" })];
  assert.deepEqual(names(rows), { Today: ["newest", "new", "asks"], Yesterday: ["late"], Earlier: ["old"] });
});

test("two that work don't change places as they are written to", () => {
  const order = (a: number, b: number): object =>
    names([row("a", { state: "working", since: hours(2), active: a }), row("b", { state: "working", since: hours(3), active: b })]);
  assert.deepEqual(order(hours(0), hours(0.1)), order(hours(0.1), hours(0)));
});

test("helpers stand under who started them, and what they want shows above", () => {
  const got = list([row("k", { koala: true }), row("now", { koala: true, current: true, active: hours(9) }), row("h", { parent: "now", state: "asks" }), row("lost", { parent: "gone" }), row("self", { parent: "self" })], NOW);
  assert.equal(got.koalas[0]?.row.thread, "now");
  assert.ok(got.koalas.length === 1 && got.koalas[0] && wants(got.koalas[0]) === "asks");
  assert.deepEqual(got.projects.map((p) => [p.name, p.days.flatMap((d) => d.threads.map((n) => n.row.thread))]), [["shop", ["lost", "self"]]]);
});

test("another koala that runs or whose helpers want something is in the list too", () => {
  const got = list([row("k", { koala: true, current: true }), row("other", { koala: true }), row("h", { parent: "other", state: "asks" }), row("old", { koala: true })], NOW);
  assert.deepEqual(got.koalas.map((n) => n.row.thread), ["k", "other"]);
});

test("each project has its own threads, and those of no project stand last", () => {
  const got = list([row("a", { project: "" }), row("b"), row("c", { project: "garden" })], NOW);
  assert.deepEqual(got.projects.map((p) => p.name), ["garden", "shop", ""]);
});

test("B33, C56: what comes after the list was drawn stands below it, in the order in which it came", () => {
  const came = nothing();
  const seen = (rows: Row[], names: string[]): string[][] => {
    const all = list(rows, NOW, names);
    comes(came, all);
    return parts(all, came).map((l) => [...l.koalas.map((n) => n.row.thread), ...l.projects.map((p) => `${p.name}: ${p.days.flatMap((d) => d.threads.map((n) => n.row.thread)).join(" ")}`)]);
  };
  // (pane: an agent on box, open in a pane here: B34)
  const here = [row("a"), row("pane", { machine: "box" }), row("k", { koala: true, live: true })];
  const first = ["k", "shop: a pane"];
  assert.deepEqual(seen(here, []), [first]);
  assert.deepEqual(seen(here, ["shop", "garden"]), [first, ["garden: "]]);
  const there = [row("@box/b", { machine: "box" }), row("h", { machine: "box", parent: "a" }), row("@box/c", { machine: "box", project: "attic" }), row("@box/k2", { machine: "box", koala: true, live: true })];
  const then = [first, ["garden: "], ["@box/k2", "attic: @box/c", "shop: @box/b"]];
  assert.deepEqual(seen([...here, ...there], ["shop", "garden"]), then);
  assert.deepEqual(seen([...here, ...there], ["shop", "garden"]), then, "drawn again");
  const none = nothing();
  comes(none, list([], NOW, ["shop"]));
  comes(none, list([row("a")], NOW, ["shop"]));
  assert.equal(none.next, 1, "this computer's first thread stands in its folder");
  // Two latecomers of its folder and its machine: its place is that of the later one.
  assert.deepEqual(seen([...here, ...there, row("@box/g", { machine: "box", project: "garden" })], ["shop", "garden"]), [first, ["garden: "], ["@box/k2", "attic: @box/c", "garden: @box/g", "shop: @box/b"]]);
  assert.deepEqual(parts(list([...here, ...there], NOW, ["shop", "garden"]), came).map((l) => l.projects.map((p) => p.again ?? false)), [[false], [false], [false, true]], "C58");
});

test("B35: this computer's koala stays, also at rest and older than a linked machine's", () => {
  const mine = row("k", { koala: true, active: hours(9) });
  const got = (rows: Row[]) => list(rows, NOW).koalas.map((n) => n.row.thread);
  assert.deepEqual(got([mine]), ["k"]);
  assert.deepEqual(got([mine, row("@box/k", { koala: true, live: true, current: true })]), ["k", "@box/k"]);
});

test("B21: a project without a thread is in the list too, and one with threads only once", () => {
  const got = list([row("a")], NOW, ["shop", "bakery"]);
  assert.deepEqual(got.projects.map((p) => [p.name, p.days.length]), [["bakery", 0], ["shop", 1]]);
});

test("pinned threads stand first in their project even when old", () => {
  const got = list([row("new"), row("pin-old", { pinned: true, active: hours(120) }), row("pin-new", { pinned: true, active: hours(48) })], NOW);
  const shop = got.projects.find((p) => p.name === "shop");
  assert.deepEqual(shop?.days.map((d) => [d.name, d.threads.map((n) => n.row.thread)]), [["Today", ["pin-new", "pin-old", "new"]]]);
});

test("muted clears only unread in wants (matching src/sidebar.rs:724)", () => {
  // In the terminal, mute clears only the unread mark (sidebar.rs:724, home.rs:118):
  // working, failed and asks stay truthful on the row and when folded under a parent.
  assert.equal(wants({ row: row("m1", { muted: true, state: "unread" }), subs: [] }), "idle");
  assert.equal(wants({ row: row("m2", { muted: true, state: "failed" }), subs: [] }), "failed");
  assert.equal(wants({ row: row("m3", { muted: true, state: "working" }), subs: [] }), "working");
  assert.equal(wants({ row: row("m4", { muted: true, state: "asks" }), subs: [] }), "asks");
  assert.equal(wants({ row: row("m5", { muted: true, state: "unread" }), subs: [{ row: row("h", { state: "unread" }), subs: [] }] }), "unread");
});

test("older threads of another computer: said where they are, and only if there are any", () => {
  assert.equal(olderOn([{ name: "laptop", more: 9 }, { name: "box" }], "laptop"), undefined);
  assert.equal(olderOn([{ name: "laptop", more: 9 }, { name: "fedora", more: 2 }], "laptop"), "Older threads on fedora are only in the terminal");
  assert.equal(olderOn([{ name: "box", more: 1 }, { name: "fedora", more: 2 }], "laptop"), "Older threads on box and fedora are only in the terminal");
});
