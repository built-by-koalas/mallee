import assert from "node:assert/strict";
import { test } from "node:test";
import type { Row } from "../wire.ts";
import { glance, groupInbox, inboxAgo, inboxHeadline, inboxMeta, nextHere, opensHere, answerable } from "./inbox.ts";

const NOW = 1_766_400_000_000;
const ago = (minutes: number): number => NOW / 1000 - minutes * 60;

const row = (thread: string, more: Partial<Row> = {}): Row => ({
  thread,
  name: "",
  machine: "laptop",
  project: "shop",
  worktree: "",
  branch: "",
  agent: "claude",
  model: "",
  effort: "",
  title: thread,
  state: "idle",
  doing: "",
  active: ago(10),
  koala: false,
  current: false,
  live: true,
  helpers: 0,
  ...more,
});

test("groups waiting, failed and unread threads newest first", () => {
  const rows = [
    row("idle", { state: "idle" }),
    row("work", { state: "working" }),
    row("ask-old", { state: "asks", since: ago(12) }),
    row("ask-new", { state: "asks", since: ago(2) }),
    row("fail", { state: "failed", active: ago(40) }),
    row("done-old", { state: "unread", active: ago(30) }),
    row("done-new", { state: "unread", active: ago(5) }),
    row("helper-ask", { parent: "idle", name: "till-tests", state: "asks", since: ago(1) }),
  ];
  const got = groupInbox(rows);
  assert.deepEqual(got.waiting.map((r) => r.thread), ["helper-ask", "ask-new", "ask-old"]);
  assert.deepEqual(got.failed.map((r) => r.thread), ["fail"]);
  assert.deepEqual(got.unread.map((r) => r.thread), ["done-new", "done-old"]);
});

test("headlines fall back cleanly when text is empty", () => {
  assert.equal(inboxHeadline(row("a", { state: "asks", asks: "May it run npm test?" })), "May it run npm test?");
  assert.equal(inboxHeadline(row("b", { state: "asks", asks: "  " })), "Waiting for your answer");
  assert.equal(inboxHeadline(row("c", { state: "failed", doing: "" })), "Ended before it was done.");
  assert.equal(inboxHeadline(row("d", { state: "unread", doing: "Fixed the till rounding." })), "Fixed the till rounding.");
  assert.equal(inboxHeadline(row("e", { state: "unread", doing: "" })), "Done. Have a look at the changes.");
});

test("meta names helpers under their parent and omits empty project for koala", () => {
  const parent = row("k", { koala: true, project: "", title: "koala" });
  const helper = row("h", { parent: "k", name: "till-tests", agent: "codex", project: "shop", state: "asks" });
  assert.equal(inboxMeta(parent, [parent, helper]), "koala \u00b7 claude");
  assert.equal(inboxMeta(helper, [parent, helper]), "koala \u203a till-tests \u00b7 codex \u00b7 shop");
});

test("elapsed time formats now, minutes, hours and days", () => {
  assert.equal(inboxAgo(row("a", { active: ago(0.5) }), NOW), "now");
  assert.equal(inboxAgo(row("b", { since: ago(6) }), NOW), "6 min");
  assert.equal(inboxAgo(row("c", { active: ago(180) }), NOW), "3 h");
  assert.equal(inboxAgo(row("d", { active: ago(60 * 48) }), NOW), "2 d");
  assert.equal(inboxAgo(row("e", { active: 0 }), NOW), "");
});

test("muted threads only appear in Inbox for a question", () => {
  const got = groupInbox([
    row("m-ask", { state: "asks", muted: true }),
    row("m-fail", { state: "failed", muted: true }),
    row("m-unread", { state: "unread", muted: true }),
  ]);
  assert.deepEqual(got.waiting.map((r) => r.thread), ["m-ask"]);
  assert.deepEqual(got.failed, []);
  assert.deepEqual(got.unread, []);
});

test("after an answer the next question opens that can be answered here, and never the same one", () => {
  const asks = (thread: string, more: Partial<Row> = {}): Row => row(thread, { state: "asks", ...more });
  const remote = asks("@box/claude:abc", { machine:"box", live:true });
  assert.equal(opensHere(remote,"laptop"),true);
  assert.equal(opensHere({...remote, machine:"lab"},"laptop"),false);
  assert.equal(opensHere({...remote, live:false},"laptop"),false);
  const all = [asks("a"), asks("helper", { parent: "a" }), asks("far", { machine: "box" }), asks("b"), asks("c")];
  assert.deepEqual(all.filter((r) => opensHere(r, "laptop")).map((r) => r.thread), ["a", "b", "c"]);
  assert.equal(nextHere(all, "a", "laptop")?.thread, "b");
  assert.equal(nextHere(all, "c", "laptop")?.thread, "a", "round again");
  assert.equal(nextHere([asks("a")], "a", "laptop"), undefined);
  assert.equal(nextHere([asks("b")], "a", "laptop")?.thread, "b", "its row can be gone already");
});

test("the start page shows three that wait and says how many more, everyone at work, and five that are done", () => {
  const rows = (state: string, many: number) => Array.from({ length: many }, (_, i) => ({ thread: `${state}${i}`, state, since: i, active: i }) as Row);
  const its = glance([...rows("asks", 5), ...rows("working", 7), ...rows("unread", 6), ...rows("idle", 2)]);
  assert.deepEqual([its.waiting.length, its.more, its.working.length, its.unread.length], [3, 2, 7, 5]);
  assert.equal(its.waiting[0]?.thread, "asks4");
});

test("what ended early stands with what waits", () => {
  const its = glance([{ thread: "labels", state: "failed", since: 1, active: 1 } as Row]);
  assert.deepEqual(its.waiting.map((r) => r.thread), ["labels"]);
});

test("the question that can be answered is shown, however many others wait that can't", () => {
  const row = (thread: string, more: Partial<Row>) => ({ thread, state: "asks", since: 1, active: 1, ...more }) as Row;
  const far = [1, 2, 3].map((i) => row(`far${i}`, { machine: "fedora" }));
  const here = row("here", { since: 9, machine: "macbook" });
  assert.deepEqual(answerable(far, [...far, here], "macbook").map((r) => r.thread), ["here", "far1", "far2"]);
  assert.deepEqual(answerable([here], [here], "macbook").map((r) => r.thread), ["here"]);
});
