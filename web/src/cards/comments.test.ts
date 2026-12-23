import assert from "node:assert/strict";
import { test } from "node:test";
import { answered, aside, begun, doubt, flies, going, hears, linesOf, looked, makes, margin, MOST, named, onto, pressed, readDoubts, readKept, refusal, renamed, room, spans, takesOut, takesUp, types, went, type Comments } from "./comments.ts";

const step = (n: number, line: string) => ({ n, line, text: line.slice(3) });
const PLAN = "## Beds\n\n1. Dig\n2. Water\n```\n1. Dig\n```\n- By hand\n2. Water";
const lines = linesOf(PLAN, [step(1, "1. Dig"), step(2, "2. Water"), step(3, "2. Water")]);
const empty: Comments = { version: "v1", made: [], half: [] };
const on = (c: Comments, at: number, words: string): Comments => makes(types(c, at, lines[at]?.text ?? "", words), at);

test("a line has the number mallee gives it, and a heading, a blank line and a fence take no comment", () => {
  assert.deepEqual(lines.map((l) => l.n), [undefined, undefined, 1, 2, undefined, undefined, undefined, undefined, 3]);
  assert.deepEqual(lines.map((l) => l.takes), [false, false, true, true, false, true, false, true, true]);
  // (a step can be a heading)
  assert.equal(linesOf("## 1. Dig", [step(1, "## 1. Dig")])[0]?.takes, true);
});

test("nothing of a line is left out beside its margin", () => {
  for (const text of ["## Beds", "1. Dig", "- By hand", "  - in", "#1", "```sh rm", ""]) assert.equal(margin(text).join(""), text);
  assert.deepEqual(margin("12. Dig"), ["12. ", "Dig"]);
});

test("comments go in the order of the plan, each with its line whole and its number", () => {
  const c = on(on(on(empty, 8, "Less"), 7, " By spade "), 2, "Deeper");
  assert.deepEqual(going(c, lines), [{ n: 1, line: "1. Dig", words: "Deeper" }, { line: "- By hand", words: "By spade" }, { n: 3, line: "2. Water", words: "Less" }]);
  assert.deepEqual(going(on(c, 2, "Not so deep"), lines).length, 3, "one for each line");
  assert.deepEqual(going(on(c, 2, "  "), lines).length, 2, "nothing written is none");
  assert.deepEqual(went(c, going(c, lines)).made, []);
});

test("put aside, what was begun is there again, and the one before stays as it was", () => {
  const c = aside(types(on(empty, 2, "Deeper"), 2, "1. Dig", "Deeper and wi"), 2);
  assert.equal(begun(c, 2), "Deeper and wi");
  assert.equal(going(c, lines)[0]?.words, "Deeper");
  assert.deepEqual(aside(types(empty, 2, "1. Dig", " "), 2).half, []);
  assert.deepEqual(aside(types(on(empty, 2, "Deeper"), 2, "1. Dig", "Deeper"), 2).half, []);
});

test("on another plan a comment stays with its line, or says that it is gone, and is not sent then", () => {
  const c = on(on(on(empty, 2, "Deeper"), 3, "Less"), 7, "By spade");
  const next = linesOf("# Beds\n1. Dig\n2. Water\n2. Water", []);
  const now = onto(c, "v2", next);
  // (two lines say "2. Water" now, and which one was meant is known only by its old place)
  assert.deepEqual(now.made.map((m) => m.at), [1, 3, undefined]);
  assert.deepEqual(going(now, next).map((g) => g.words), ["Deeper", "Less"]);
  assert.deepEqual(went(now, going(now, next)).made.map((m) => m.words), ["By spade"]);
  const gone = now.made[2];
  assert.ok(gone);
  assert.equal(takesOut(now, gone).made.length, 2);
  assert.equal(takesOut(onto(c, "v2", next), gone).made.length, 2, "also where they were put on the new plan once more");
  assert.equal(onto(c, "v1", next), c, "the same plan");
  const both = onto(types(on(empty, 2, "Deeper"), 2, "1. Dig", "Deeper and wi"), "v2", next);
  assert.deepEqual([both.made[0]?.at, both.half[0]?.at], [1, 1]);
});

test("no more are written than go in one message", () => {
  const made = Array.from({ length: MOST }, (_, at) => ({ at, line: `${at}`, words: "x" }));
  assert.deepEqual([room({ ...empty, made }, 3), room({ ...empty, made }, MOST), room({ ...empty, made: made.slice(1) }, MOST)], [true, false, true]);
});

test("what is kept of a press nobody knows of is read again, and what is none isn't", () => {
  assert.deepEqual([...readDoubts(JSON.stringify([["a", { version: "v1", says: "Nobody knows" }], ["b", { version: 2 }], "c"]))], [["a", { version: "v1", says: "Nobody knows" }]]);
  for (const none of [undefined, "", "{", "{}"]) assert.equal(readDoubts(none).size, 0);
});

test("what became of a press is known under the name its thread has by then, and the plan isn't offered again at once", () => {
  pressed("was", { version: "v1", says: "Nobody knows", key: "k" });
  renamed("was", "is");
  assert.deepEqual([named("was"), doubt("was", "v1"), doubt("is", "v1")?.says, flies(doubt("is", "v1"))], ["is", undefined, "Nobody knows", true]);
  answered("another", { went: true });
  answered("k", { went: true });
  assert.deepEqual([doubt("is", "v1"), takesUp("is", "v1"), takesUp("is", "v2"), takesUp("was", "v1")], [undefined, true, false, false]);
  pressed("no", { version: "v1", says: "Nobody knows", key: "n" });
  answered("n", { no: "Changed" });
  assert.deepEqual([doubt("no", "v1"), takesUp("no", "v1")], [undefined, false], "a refusal is offered again");
  renamed("no", "yes");
  assert.deepEqual([refusal("no"), refusal("yes"), refusal("yes")], [undefined, "Changed", undefined], "and said once, under the new name");
});

test("a second start isn't offered again either, though the name is told at every drawing", () => {
  const press = (thread: string, version: string): void => {
    pressed(thread, { version, says: "Nobody knows", key: version });
    answered(version, { went: true });
  };
  press("old", "v1");
  renamed("old", "new");
  press("new", "v2");
  renamed("old", "new");
  assert.equal(takesUp("new", "v2"), true);
});

test("to look again clears what was looked at: no press made since, and none that is still on its way", () => {
  const first = { version: "v1", says: "Nobody knows", key: "1" };
  let heard = 0;
  const deaf = hears(() => heard++);
  pressed("a", first);
  looked("a", first);
  assert.equal(flies(doubt("a", "v1")), true, "still on its way");
  answered("1", { says: "Nobody knows whether" });
  assert.deepEqual([doubt("a", "v1")?.says, flies(doubt("a", "v1")), heard], ["Nobody knows whether", false, 2]);
  looked("a", first);
  assert.equal(doubt("a", "v1"), undefined);
  pressed("a", { ...first, key: "2" });
  answered("2", { says: "Nor of this" });
  looked("a", first); // a second read, come late
  assert.equal(doubt("a", "v1")?.says, "Nor of this");
  deaf();
});

test("what the browser kept is taken only where it is comments", () => {
  const c = on(empty, 2, "Deeper");
  assert.deepEqual([...readKept(JSON.stringify([["t", c]]))], [["t", c]]);
  for (const bad of [undefined, "", "{", "null", "{}", '[["t",{"version":1}]]', '[["t",{"version":"v","made":[{"line":1}],"half":[]}]]']) assert.equal(readKept(bad).size, 0);
});

test("code words are shown without their backticks, and the line a comment is sent with keeps them", () => {
  assert.deepEqual(spans("Change `till.ts` and `a b`, not ` alone"), [{ code: false, text: "Change " }, { code: true, text: "till.ts" }, { code: false, text: " and " }, { code: true, text: "a b" }, { code: false, text: ", not ` alone" }]);
  const [line, , inside] = linesOf("Run `npm test`\n```\n`x`\n```", []);
  assert.equal(line?.text, "Run `npm test`");
  assert.equal(inside?.fenced, true);
});
