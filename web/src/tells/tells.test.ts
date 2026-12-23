import assert from "node:assert/strict";
import { test } from "node:test";
import type { Row, RowState } from "../wire.ts";
import { chosen, news, Tells, wordsOf, type News } from "./tells.ts";

const row = (thread: string, state: RowState, more: Partial<Row> = {}): Row => ({
  thread, title: `About ${thread}`, name: "", machine: "laptop", project: "shop", worktree: "", branch: "", agent: "codex", model: "", effort: "",
  state, doing: "Secret words", asks: "May I run rm -r shelf?", active: 1, koala: false, current: false, live: true, helpers: 0, ...more,
});

/** A window: what it showed and took away, and what it waits to do. */
function win(wants: News[] = ["asks", "failed", "done"]) {
  const its = { looks: "", said: [] as string[], seen: [] as string[], waits: [] as (() => void)[] };
  const tells = new Tells({
    wants: () => wants,
    looks: (thread) => its.looks === thread,
    seen: (thread) => its.seen.push(thread),
    show: (r, of) => { its.said.push(`${r.thread} ${of}`); return () => its.said.push(`${r.thread} gone`); },
    later: (then) => its.waits.push(then),
  });
  return { ...its, its, tells, passes: () => its.waits.splice(0).forEach((then) => then()) };
}

test("what is news, as src/notify.rs has it", () => {
  assert.equal(news("working", row("a", "asks")), "asks");
  assert.equal(news(undefined, row("a", "asks")), "asks");
  assert.equal(news("asks", row("a", "asks")), undefined);
  assert.equal(news("working", row("a", "unread")), "done");
  assert.equal(news("asks", row("a", "failed")), "failed");
  for (const was of [undefined, "idle", "unread"] as const) assert.equal(news(was, row("a", "unread")), undefined);
  assert.equal(news("working", row("a", "idle")), undefined, "looked at, or stopped by the person");
  assert.equal(news("working", row("h", "unread", { parent: "a" })), undefined);
  assert.equal(news("working", row("h", "asks", { parent: "a" })), "asks");
  assert.equal(news("working", row("a", "asks", { muted: true })), undefined);
});

test("what stands on a locked screen names the thread, never what is asked or said", () => {
  assert.deepEqual(wordsOf(row("a", "asks"), "asks"), { title: "codex asks you something", body: "About a · shop" });
  assert.deepEqual(wordsOf(row("k", "failed", { koala: true, project: "" }), "failed"), { title: "koala ended before it was done", body: "" });
  for (const kind of ["asks", "failed", "done"] as const) assert.doesNotMatch(JSON.stringify(wordsOf(row("a", "asks"), kind)), /Secret|rm -r/);
});

test("the first list is no news, what changes then is told once, and goes as it is answered", () => {
  const w = win();
  w.tells.hears([row("a", "asks"), row("b", "working")]);
  w.passes();
  assert.deepEqual(w.said, []);
  w.tells.hears([row("a", "asks"), row("b", "asks")]);
  w.tells.hears([row("a", "asks"), row("b", "asks")]);
  w.passes();
  assert.deepEqual(w.said, ["b asks"]);
  w.tells.hears([row("a", "asks"), row("b", "working")]);
  assert.deepEqual(w.said, ["b asks", "b gone"]);
});

test("nothing is told of a thread somebody looks at, in this window or in another", () => {
  const [here, there] = [win(), win()];
  for (const w of [here, there]) w.tells.hears([row("a", "working")]);
  here.its.looks = "a";
  for (const w of [here, there]) w.tells.hears([row("a", "asks")]);
  assert.deepEqual(here.seen, ["a"]);
  for (const thread of here.seen) there.tells.quiet(thread);
  for (const w of [here, there]) w.passes();
  assert.deepEqual([here.said, there.said], [[], []]);
});

test("only what was chosen, and nothing of one that was answered before it could be told", () => {
  const w = win(["failed"]);
  w.tells.hears([row("a", "working"), row("b", "working")]);
  w.tells.hears([row("a", "asks"), row("b", "failed")]);
  w.tells.hears([row("a", "asks"), row("b", "working")]);
  w.passes();
  assert.deepEqual(w.said, []);
  assert.deepEqual([chosen(undefined), chosen(""), chosen("done asks x")], [undefined, [], ["asks", "done"]]);
});

test("a thread its agent gave a new name is the same one", () => {
  const w = win();
  w.tells.hears([row("new", "asks")]);
  w.tells.hears([row("claude:a", "asks", { was: "new" })]);
  w.passes();
  assert.deepEqual(w.said, []);
});
