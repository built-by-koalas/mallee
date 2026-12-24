import assert from "node:assert/strict";
import { test } from "node:test";
import type { Row } from "../wire.ts";
import type { Ends, FindAsk, Listed } from "./calls.ts";
import { Deleting } from "./deleting.ts";
import { bits, Laid, LIES, lately, look, tidy, titled, when, type Sought } from "./find.ts";
import { finds, type Lists } from "./made-up.ts";
import { heard, heldWords, helpersWords, itemsOf, markOf, nextWaits, unheard, type Pressed } from "./menu.ts";

const row = (thread: string, more: Partial<Row> = {}): Row => ({
  thread, title: thread, name: "", machine: "laptop", project: "shop", worktree: "", branch: "", agent: "claude", model: "", effort: "",
  state: "idle", doing: "", active: 100, koala: false, current: false, live: false, helpers: 0, ...more,
});
const LISTS: Lists = { rename: () => {}, mark: () => {}, out: () => undefined, back: () => {}, runs: () => ({ helpers: [] }), ends: () => {} };
const listed = (thread: string): Listed => ({ thread, title: thread, agent: "claude", project: "shop", active: 1 });

test("what was found is marked, whatever its letters, and the text stays whole", () => {
  assert.deepEqual(bits("Two Kettles, one picture", "kettle"), [{ text: "Two ", hit: false }, { text: "Kettle", hit: true }, { text: "s, one picture", hit: false }]);
  assert.deepEqual(bits("a kettles b", "kettle kettles").filter((b) => b.hit).map((b) => b.text), ["kettles"]);
  for (const words of ["total(", ".*", "[a", "\\", "$1", "a|b", "", "  "]) assert.equal(bits("total(rows) [a .* \\ $1 a|b", words).map((b) => b.text).join(""), "total(rows) [a .* \\ $1 a|b");
  assert.equal(tidy("  two   cups "), "two cups");
});

test("when it was goes by the calendar", () => {
  const now = new Date(2026, 11, 23, 9, 0);
  const at = (...d: [number, number, number, number, number]): string => when(new Date(...d).getTime() / 1000, now);
  assert.deepEqual([at(2026, 11, 23, 8, 59), at(2026, 11, 23, 0, 1), at(2026, 11, 22, 23, 59), at(2026, 11, 10, 9, 0), at(2026, 11, 9, 9, 0), at(2026, 10, 18, 9, 0), at(2025, 10, 18, 9, 0)],
    ["today", "today", "yesterday", "13 days ago", "2 weeks ago", "November", "November 2025"]);
  assert.equal(when(now.getTime() / 1000 - 20, now), "now");
  assert.equal(when(0, now), "");
});

test("lately: who waits stands first, and neither koala nor a helper stands there", () => {
  const rows = [row("old", { active: 1 }), row("new", { active: 9 }), row("waits", { active: 2, state: "asks" }), row("k", { koala: true }), row("h", { parent: "new" })];
  assert.deepEqual(lately(rows).map((r) => r.thread), ["waits", "new", "old"]);
  assert.deepEqual(titled([row("a", { title: "Two Kettles" }), row("b", { title: "Kettle" })], "kettle two").map((r) => r.thread), ["a"]);
  assert.deepEqual(titled(rows, ""), []);
});

test("the search asks on until all was looked through, and what stands there keeps its place", async () => {
  const told: Sought[] = [];
  await look(finds(LISTS, 0), "kettle", () => true, (s) => told.push(s), 0, "kettles");
  assert.deepEqual(told.map((s) => [s.at, s.looked]), [["looks", 0], ["looks", 60], ["looks", 140], ["looks", 200], ["done", 243]]);
  assert.deepEqual(told.at(-1)?.files, ["src/kettle.ts"]);
  const noThread: Sought[] = [];
  await look(finds(LISTS, 0), "kettle", () => true, (s) => noThread.push(s), 0);
  assert.deepEqual(noThread.at(-1)?.files, []);
  const last = told.at(-1)?.said.map((s) => s.thread) ?? [];
  assert.equal(new Set(last).size, 12);
  for (const s of told) assert.deepEqual(s.said.map((x) => x.thread), last.slice(0, s.said.length));
});

test("the search ends: as other words are typed, as it fails, and where it would never end", async () => {
  let asked = 0;
  const ask = (next: () => string | undefined): FindAsk => async (method) => {
    asked++;
    assert.equal(method, "search");
    const more = next();
    return { result: { threads: [listed("a")], said: [], looked: 1, of: 9, ...(more !== undefined && { next: more }) } } as never;
  };
  const told: Sought[] = [];
  await look(ask(() => `${asked}`), "cup", () => asked < 3, (s) => told.push(s));
  assert.deepEqual([asked, told.length], [3, 3]);
  asked = 0;
  await look(ask(() => "same"), "cup", () => true, (s) => told.push(s));
  assert.deepEqual([asked, told.at(-1)?.at, told.at(-1)?.threads.length], [2, "done", 1]);
  await look(finds(LISTS, 0), "fail", () => true, (s) => told.push(s));
  assert.deepEqual([told.at(-1)?.at, told.at(-1)?.error], ["failed", "The threads can’t be read now."]);
});

test("the menu offers only what mallee keeps, and a press does what it said", () => {
  const acts = (r: Row): string => itemsOf(r, "laptop").map((i) => i.key).join("");
  assert.deepEqual([acts(row("a")), acts(row("h", { parent: "a", live: true })), acts(row("h", { parent: "a" })), acts(row("k", { koala: true })), acts(row("b", { machine: "box" }))], ["rpmhad", "rx", "", "", ""]);
  assert.equal(acts(row("a", { live: true })), "rpmhax", "one whose agent runs is ended, never deleted");
  assert.equal(itemsOf(row("a", { state: "asks" }), "laptop").find((i) => i.act === "hide")?.why, "it waits for you");
  const says = (more: Partial<Row>): string | undefined => itemsOf(row("a", more), "laptop").find((i) => i.act === "archive")?.says;
  assert.deepEqual([says({ state: "working" }), says({ state: "asks" }), says({})], ["claude goes on working; it stands under Archived.", "claude is asking you something. It stays in the Inbox until you answer.", undefined]);
  assert.deepEqual(markOf("archive", row("a")), { archived: true });
  assert.deepEqual([markOf("pin", row("a")), markOf("pin", row("a", { pinned: true })), markOf("mute", row("a")), markOf("hide", row("a"))], [{ pinned: true }, { pinned: false }, { muted: true }, { hidden: true }]);
});

test("the next one that waits: the longest first, round again, and never the open one", () => {
  const rows = [row("a", { state: "asks", since: 5 }), row("b", { state: "asks", since: 3 }), row("c")];
  assert.deepEqual([nextWaits(rows, "c"), nextWaits(rows, "b"), nextWaits(rows, "a"), nextWaits([row("a", { state: "asks" })], "a"), nextWaits([], "c")], ["b", "a", "b", undefined, undefined]);
});

test("keys: letters do nothing while somebody writes, and finding works everywhere", () => {
  const key = (key: string, more: Partial<Pressed> = {}): Pressed => ({ key, ctrl: false, meta: false, alt: false, no: false, writes: false, ...more });
  // the terminal's two, also while something is written
  assert.deepEqual([heard(key("l", { ctrl: true, writes: true }), false, true, true), heard(key("F1", { writes: true }), false, false, true)], [heard(key("i"), true, false, true), "keys"]);
  assert.deepEqual([heard(key("k", { meta: true, writes: true }), false, true, true), heard(key("k", { ctrl: true, writes: true }), false, false, true)], ["find", "find"]);
  // (there it takes away the rest of the line)
  assert.equal(heard(key("k", { ctrl: true, writes: true }), false, true, true), undefined);
  assert.deepEqual([".", "?", "g", "o"].map((k) => heard(key(k), false, true, true)), ["menu", "keys", "g", "read"]);
  assert.deepEqual(["i", "u", "r", "n", "x"].map((k) => heard(key(k), true, true, true)), ["inbox", "usage", "changes", "waits", undefined]);
  for (const k of ["i", "u"]) assert.equal(heard(key(k), false, true, true), undefined);
  for (const k of [".", "?", "g", "i", "o"]) for (const more of [{ writes: true }, { no: true }, { ctrl: true }, { meta: true }, { alt: true }]) assert.equal(heard(key(k, more), true, false, true), undefined);
  // turned off
  for (const k of [".", "?", "g", "i", "o"]) assert.equal(heard(key(k), true, true, false), undefined);
  assert.equal(heard(key("k", { meta: true }), false, true, false), "find");
});

test("before a thread is deleted: the words nobody would hear are named", () => {
  const says = (waiting: number, draft?: true): string | undefined => unheard({ waiting, ...(draft && { draft }) });
  assert.deepEqual([says(0), says(1), says(2), says(0, true), says(1, true)], [
    undefined,
    "1 message still waits. Nobody will be told it.",
    "2 messages still wait. Nobody will be told them.",
    "Words you haven’t sent stand in the message box. Nobody will be told them.",
    "1 message still waits, and words you haven’t sent stand in the message box. Nobody will be told them.",
  ]);
});

test("a delete goes for what was shown, and is refused for anything else", async () => {
  const gone: string[] = [];
  const ask = finds({ ...LISTS, out: (t) => { gone.push(t); return undefined; } }, 0);
  const look = async (thread: string): Promise<string> => { const t = await ask("thread_ends", { thread }); return "result" in t ? t.result.stamp : ""; };
  const old = await look("window");
  const first = await ask("thread_delete", { thread: "window", stamp: old });
  assert.deepEqual(["code" in first && first.code, gone], ["changed", []]);
  await ask("thread_delete", { thread: "window", stamp: await look("window") });
  assert.deepEqual(gone, ["window"]);
});

test("a search that has to wait its turn asks again, and gives up in the end", async () => {
  let asked = 0;
  const busy = (times: number): FindAsk => async () => (++asked <= times ? { error: "Others are looking.", code: "busy" } : { result: { threads: [listed("a")], said: [], looked: 9, of: 9 } }) as never;
  const told: Sought[] = [];
  await look(busy(2), "cup", () => true, (s) => told.push(s), 0);
  assert.deepEqual([asked, told.map((s) => s.at)], [3, ["looks", "done"]]);
  asked = 0;
  await look(busy(99), "cup", () => true, (s) => told.push(s), 0);
  assert.deepEqual([asked, told.at(-1)?.at], [20, "failed"]);
});

test("what mallee said yes to lies over its list, and never stays in it", () => {
  const rows = [row("a", { pinned: true }), row("h", { parent: "a", name: "old" }), row("b")];
  const names = (laid: Laid, of: Row[], now: number): string => laid.over(of, now).map((r) => r.thread).join("");
  const laid = new Laid();
  assert.ok(laid.lays("mark", { thread: "a", archived: true }, 0));
  assert.equal(names(laid, rows, 1), "b", "with what it started");
  assert.equal(names(laid, rows, LIES), "ahb", "mallee knows better by then");
  // Archive and Undo before mallee has looked: it has nothing to tell, and the thread is there.
  laid.lays("mark", { thread: "a", archived: true }, 6000);
  laid.lays("mark", { thread: "a", archived: false }, 6500);
  assert.equal(names(laid, rows, 6600), "ahb");
  // A helper that asks keeps it in the list, also if it asks only now.
  laid.lays("mark", { thread: "a", hidden: true }, 7000);
  assert.equal(names(laid, rows, 7100), "b");
  assert.equal(names(laid, rows.map((r) => (r.thread === "h" ? { ...r, state: "asks" as const } : r)), 7200), "ahb");
});

test("a name and a mark lie there the same way, on that thread alone", () => {
  const rows = [row("a", { pinned: true }), row("h", { parent: "a", name: "old" })];
  const laid = new Laid();
  laid.lays("rename", { thread: "a", name: "New" }, 0);
  laid.lays("rename", { thread: "h", name: "new" }, 0);
  laid.lays("mark", { thread: "a", muted: true }, 0);
  const [a, h] = laid.over(rows, 1);
  assert.deepEqual([a?.title, a?.pinned, a?.muted, h?.name], ["New", true, true, "new"]);
  laid.lays("rename", { thread: "a", name: "" }, 2);
  laid.lays("mark", { thread: "a", pinned: false }, 2);
  const [back] = laid.over(rows, 3);
  assert.deepEqual([back?.title, back && "pinned" in back], [rows[0]?.title, false]);
  laid.lays("thread_delete", { thread: "a", stamp: "" }, 4);
  assert.deepEqual(laid.over(rows, 5).map((r) => r.thread), ["h"]);
  assert.equal(laid.lays("read", { thread: "a" }, 5), false);
});

test("the second click of a double click never deletes what nobody has read", async () => {
  const deleted: string[] = [];
  let looks = 0;
  const ask = (async (method: string, params: { stamp?: string }) => {
    if (method === "thread_ends") return { result: { waiting: 0, delete: true, stamp: `${++looks}` } };
    deleted.push(params.stamp ?? "");
    return params.stamp === "1" ? { error: "Look again.", code: "changed" } : { result: { kept: "~/bin" } };
  }) as unknown as FindAsk;
  const passes = (): Promise<void> => new Promise((done) => setTimeout(done, 40));
  const its = new Deleting("thread_delete", "a", ask, () => {}, 20);
  await its.look();
  assert.equal(await its.press(), undefined, "it stands there only just now");
  await passes();
  const [first, second] = [its.press(), its.press()];
  assert.deepEqual([await first, await second], [{ why: "Not deleted. Look again." }, undefined]);
  await its.look("Not deleted.");
  assert.equal(await its.press(), undefined, "what changed was not read yet");
  assert.deepEqual([deleted, its.stands.says], [["1"], "Not deleted."]);
  await passes();
  assert.deepEqual([await its.press(), deleted], [{ done: { kept: "~/bin" } }, ["1", "2"]]);
});

test("a look that fails too leaves standing that nobody knows whether it was deleted", async () => {
  const its = new Deleting("thread_delete", "a", (async () => ({ error: "Not connected." })) as unknown as FindAsk, () => {}, 0);
  await its.look("Nobody knows whether it was deleted.");
  await its.look(); // "Look again"
  assert.deepEqual([its.stands.at, its.stands.says], ["stuck", "Nobody knows whether it was deleted. Not connected."]);
});

test("only what was looked at is ended, and nothing that may not be", async () => {
  const pressed: string[] = [];
  let end: true | string = true;
  const ask = (async (method: string, params: { stamp?: string }) => {
    if (method === "thread_ends") return { result: { helpers: [], waiting: 0, end, delete: "claude is running in it.", stamp: "7c" } };
    pressed.push(`${method} ${params.stamp}`);
    return pressed.length === 1 ? { error: "claude may still run.", code: "maybe" } : { result: { ended: 1 } };
  }) as unknown as FindAsk;
  const passes = (): Promise<void> => new Promise((done) => setTimeout(done, 5));
  const its = new Deleting("thread_end", "a", ask, () => {}, 0);
  await its.look();
  await passes();
  assert.deepEqual(await its.press(), { why: "Nobody knows whether it has ended. claude may still run." });
  await its.look();
  await passes();
  assert.deepEqual([await its.press(), pressed], [{ done: { ended: 1 } }, ["thread_end 7c", "thread_end 7c"]]);
  end = "Two agents have this thread.";
  await its.look();
  await passes();
  assert.deepEqual([await its.press(), pressed.length], [undefined, 2]);
});

test("the question names who ends along with it, and that what waits stays", () => {
  const ends = (waiting: number, ...names: string[]): Ends => ({ helpers: names.map((name, i) => ({ name, agent: "codex", works: i === 0 })), waiting, end: true, delete: "", stamp: "" });
  assert.deepEqual([ends(0), ends(1, "tests"), ends(2, "tests", "")].map((e) => [helpersWords(e), heldWords(e)]), [
    [undefined, undefined],
    ["The helper it started ends too: tests (working).", "1 message still waits. It stays here, and isn’t sent until you go on with the thread."],
    ["The 2 helpers it started end too: tests (working), codex.", "2 messages still wait. They stay here, and aren’t sent until you go on with the thread."],
  ]);
});
