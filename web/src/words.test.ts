import assert from "node:assert/strict";
import { test } from "node:test";
import type { Turn } from "./wire.ts";
import { blocks, stopNote, summary } from "./words.ts";

const turn = (n: number, kind: string, text: string, more: Partial<Turn> = {}): Turn => ({
  n, kind, text, at: "", status: "ok", options: [], from: "", to: "", note: "", output: "", lines: 0, took: 0, ...more,
});
const says = (...turns: Turn[]): string => summary(turns, "/shop").parts.map((p) => p.text).join("");

test("steps in a row are one block, and what the person says parts them", () => {
  const turns = [
    turn(1, "asked", "Fix the till"), turn(2, "tool", "Read till.ts"), turn(3, "tool", "Searched for total"), turn(4, "took", ""),
    turn(5, "said", "Found it."), turn(6, "tool", "Ran npm test", { note: "npm test -- till" }), turn(7, "asked", " "),
    turn(8, "asked", "[Request interrupted by user]"), turn(9, "asked", "[mallee] news\n[s1] tests codex replied: done"),
  ];
  const got = blocks(turns.map((t) => ({ id: `${t.n}`, before: false, turn: t })));
  assert.deepEqual(got.map((b) => [b.id, b.kind, b.turns.length]), [
    ["1", "person", 1], ["2", "tools", 2], ["5", "prose", 1], ["6", "command", 1], ["8", "marker", 1], ["9", "news", 1],
  ]);
});

test("a fold says what was done, with names", () => {
  assert.equal(says(turn(1, "tool", "Read a", { file: "/shop/src/a.ts" })), "Read src/a.ts");
  assert.equal(says(turn(1, "tool", "Read a.ts"), turn(2, "tool", "Read b.ts"), turn(3, "tool", "Searched for total"), turn(4, "tool", "Searched for total")), "Read a.ts and b.ts, searched for total twice");
  assert.equal(says(turn(1, "tool", "Read a.ts"), turn(2, "tool", "Read b.ts"), turn(3, "tool", "Read c.ts"), turn(4, "tool", "Listed src")), "Read 3 files, listed 1 folder");
  assert.equal(says(turn(1, "tool", "Wrote a.ts +4 −0")), "Wrote a.ts");
  assert.equal(says(turn(1, "tool", "Used the skill craft"), turn(2, "tool", "Used x of tracker")), "Used the craft skill, used tracker");
  assert.equal(says(turn(1, "tool", "Used exec")), "Ran 1 command");
  assert.equal(summary([turn(1, "tool", "Read a", { status: "error" })], "").failed, 1);
  assert.equal(says(turn(1, "tool", "Read a", { status: "rejected" })), "1 rejected");
});

test("stopNote explains an unconfirmed Stop while busy and ignores other notes", () => {
  assert.equal(stopNote(undefined, "claude"), undefined);
  assert.equal(stopNote("", "claude"), undefined);
  assert.equal(stopNote("Interrupted", "claude"), undefined);
  assert.equal(stopNote("Couldn't stop codex · a menu was open, and is closed", "codex"), undefined);
  assert.equal(
    stopNote("Stop not confirmed · check the agent's screen or try again", "claude"),
    "claude hasn’t stopped yet. Press Stop again, or open this thread in mallee in the terminal.",
  );
});
