import assert from "node:assert/strict";
import { test } from "node:test";
import { list, wants } from "./list.ts";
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

test("B21: a project without a thread is in the list too, and one with threads only once", () => {
  const got = list([row("a")], NOW, ["shop", "bakery"]);
  assert.deepEqual(got.projects.map((p) => [p.name, p.days.length]), [["bakery", 0], ["shop", 1]]);
});
