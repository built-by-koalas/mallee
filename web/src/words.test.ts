import assert from "node:assert/strict";
import { test } from "node:test";
import type { OpenState, Turn } from "./wire.ts";
import type { Entry } from "./world.ts";
import { blocks, plainWords, stopNote, summary, writingOf } from "./words.ts";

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

const entry = (n: number, kind: string, text: string, before = false): Entry => ({ id: `${before ? "b" : ""}${n}`, before, turn: turn(n, kind, text) });
const liveState = (more: Partial<OpenState> = {}): OpenState => ({
  event: "state", thread: "t1", agent: "claude", model: "", effort: "", mode: "",
  busy: true, stopping: false, interrupted: false, starting: false, sign_in: false,
  background: 0, writing: "", doing: "", unconfirmed: false, ...more,
});

test("plainWords strips Markdown marks and collapses wrapped lines", () => {
  assert.equal(plainWords("**Done.** See `till.ts`"), "Done. See till.ts");
  assert.equal(plainWords("Done. See\ntill.ts"), "Done. See till.ts");
  assert.equal(plainWords("### Title\n\n- **One** [link](https://shop.example/a)\n> quote"), "Title One link quote");
  assert.equal(plainWords("```ts\nconst x = 1;\n```"), "const x = 1;");
  assert.equal(plainWords("| A | B |\n|---|---|\n| 1 | 2 |"), "A B 1 2");
});

test("writingOf keeps a reply until its turn arrives, matches plain words, and avoids stale hiding", () => {
  const emptyEntries: Entry[] = [];

  // empty / whitespace / signing in
  assert.equal(writingOf(liveState({ writing: "" }), emptyEntries), undefined);
  assert.equal(writingOf(liveState({ writing: "   \n\n  " }), emptyEntries), undefined);
  assert.equal(writingOf(liveState({ sign_in: true, writing: "Three left." }), emptyEntries), undefined);

  // still writing
  assert.equal(writingOf(liveState({ writing: "Three left." }), emptyEntries), "Three left.");

  // not busy arrived BEFORE the turn: keep writing so the reply never vanishes
  assert.equal(writingOf(liveState({ busy: false, writing: "Three left." }), [entry(1, "asked", "How many?")]), "Three left.");

  // turn arrived BEFORE not busy: hide writing in the same frame even while still busy
  assert.equal(
    writingOf(liveState({ busy: true, writing: "Three left." }), [entry(1, "asked", "How many?"), entry(2, "said", "Three left.")]),
    undefined,
  );

  // writing still sent after BOTH not busy and the said turn
  assert.equal(
    writingOf(liveState({ busy: false, writing: "Three left." }), [entry(1, "asked", "How many?"), entry(2, "said", "Three left.")]),
    undefined,
  );

  // Markdown in the turn and line wrapping on the screen still match
  const mdSaid = [entry(1, "asked", "Status?"), entry(2, "said", "**Done.** See `till.ts`\n\nAll tests pass.")];
  assert.equal(writingOf(liveState({ busy: false, writing: "Done. See\ntill.ts" }), mdSaid), undefined);
  assert.equal(writingOf(liveState({ busy: false, writing: "Done. See\ntill.ts\nAll tests pass." }), mdSaid), undefined);
  assert.equal(writingOf(liveState({ busy: false, writing: "Different start." }), mdSaid), "Different start.");

  // new reply that starts like the previous turn's reply is NOT hidden
  const prevTurn = [entry(1, "asked", "First"), entry(2, "said", "Done."), entry(3, "asked", "Second")];
  assert.equal(writingOf(liveState({ busy: true, writing: "Done." }), prevTurn), "Done.");

  // earlier before:true turns do not hide the current reply
  const withBefore = [entry(1, "said", "Done.", true), entry(2, "asked", "Now?")];
  assert.equal(writingOf(liveState({ busy: true, writing: "Done." }), withBefore), "Done.");

  // interrupted reply with no said turn after the last asked is kept (never vanishes unseen)
  assert.equal(
    writingOf(liveState({ busy: false, interrupted: true, writing: "Halfway through the" }), [entry(1, "asked", "Explain")]),
    "Halfway through the",
  );

  // same turn: earlier said before a tool does not hide a longer new reply starting the same way
  const afterTool = [entry(1, "asked", "Check"), entry(2, "said", "Done."), entry(3, "tool", "Read b.ts")];
  assert.equal(writingOf(liveState({ busy: true, writing: "Done. One more thing." }), afterTool), "Done. One more thing.");

  // echo of what was just sent (last asked, pending, or extraSent)
  const asked = [entry(1, "asked", "Please check the stock count now")];
  assert.equal(writingOf(liveState({ writing: "Please check the stock count now" }), asked), undefined);
  assert.equal(writingOf(liveState({ writing: "Please check the stock count now\n\nThree left." }), asked), "Three left.");
  assert.equal(writingOf(liveState({ pending: "Run the shop tests today", writing: "Run the shop tests today" }), emptyEntries), undefined);
  assert.equal(writingOf(liveState({ writing: "Run the basket checks" }), emptyEntries, "Run the basket checks"), undefined);

  // short line (< 8 chars) is kept even if it appeared in what was sent
  assert.equal(writingOf(liveState({ writing: "Done." }), [entry(1, "asked", "Say Done. when finished")]), "Done.");
});
