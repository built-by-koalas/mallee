import assert from "node:assert/strict";
import { test } from "node:test";
import type { Question } from "../wire.ts";
import { spoken } from "./aloud.ts";
import type { Draft } from "./answer.ts";

const leave = (command?: string): Question => ({
  request: "r1", kind: "permission", text: "Do you want to proceed?", options: ["Yes", "No"], notes: [], selected: 1, multi: false, ticked: [], tabs: [], tab: 0,
  custom: false, asked_by: { name: "", agent: "claude" }, machine: "here", cwd: "~/shop", whole: true, no_plan: true, ...(command !== undefined && { command }),
});
const d: Draft = { id: "a", asked: "", request: "r1", says: "", command: undefined, change: undefined, picks: [], own: false, text: "", opened: false, round: 0 };

test("a permission is read out with its command", () => {
  assert.equal(spoken(leave("npm test"), d, true), "claude wants to run a command: npm test");
  assert.equal(spoken(leave("rm \u202eshop"), d, true), "claude wants to run a command: rm  U+202E shop");
  assert.equal(spoken(leave(), d, true), "claude asks for your permission: Do you want to proceed?");
  assert.equal(spoken(leave("npm test"), d, false), "claude wants to run a command: npm test (It can’t be answered here yet.)");
});

test("an edit is read out with its file, what it takes out and what it puts in", () => {
  const change = { id: "c1", path: "till.ts", old: "a", new: "b", all: true, tool: "Edit" as const };
  assert.equal(spoken({ ...leave(), whole: false, change }, d, true), "claude wants to change a file: till.ts. Takes out, in every place: a Puts in: b");
  assert.equal(spoken({ ...leave(), whole: false, change: { id: "c1", path: "till.ts", tool: "Write", new: "b", replaces: true } }, d, true), "claude wants to write anew a file: till.ts. Puts in: b");
  assert.match(spoken({ ...leave(), whole: false, change: { ...change, new: "a " } }, d, true), /till\.ts\. Only spaces, tabs or line ends change\. That can still change what it does\. Takes out/);
  assert.equal(spoken({ ...leave(), whole: false, change: { ...change, path: "till\u200b.ts", old: "a\u2066", new: "b\u202e" } }, d, true),
    "claude wants to change a file: till U+200B .ts. Takes out, in every place: a U+2066  Puts in: b U+202E ");
});

test("of a very long command its start is read out, and that more follows", () => {
  const says = spoken(leave("x".repeat(350)), d, true);
  assert.ok(says.includes(`${"x".repeat(300)} … That is only its start: 50 more characters follow.`));
  assert.ok(!spoken(leave("x".repeat(300)), d, true).includes("only its start"));
});
