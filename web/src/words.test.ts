import assert from "node:assert/strict";
import { test } from "node:test";
import type { OpenState, Row, Turn } from "./wire.ts";
import type { Entry } from "./world.ts";
import { atOf, blocks, plainWords, sizeOf, replies, slashed, stopNote, summary, toldOf, writingOf, sentWith } from "./words.ts";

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

test("writingOf keeps a reply until its turn arrives and matches letters and digits across marks and turns", () => {
  const emptyEntries: Entry[] = [];

  // empty / whitespace / signing in
  assert.equal(writingOf(liveState({ writing: "" }), emptyEntries), undefined);
  assert.equal(writingOf(liveState({ writing: "   \n\n  " }), emptyEntries), undefined);
  assert.equal(writingOf(liveState({ sign_in: true, writing: "Three left." }), emptyEntries), undefined);

  // still writing
  assert.equal(writingOf(liveState({ writing: "Three left." }), emptyEntries), "Three left.");

  // not busy arrived BEFORE the turn: last turn is asked, so keep writing so the reply never vanishes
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

  // Markdown in the turn (bold, inline code, italic, struck, escaped mark, table, quote) and wrapped/box-drawn screen text
  const mdSaid = [entry(1, "asked", "Status?"), entry(2, "said", "**Done.** See `till.ts`\n\nAll tests pass.")];
  assert.equal(writingOf(liveState({ busy: true, writing: "Done. See\ntill.ts" }), mdSaid), undefined);
  assert.equal(writingOf(liveState({ busy: true, writing: "Different start." }), mdSaid), "Different start.");
  assert.equal(writingOf(liveState({ busy: true, writing: "italic and both and struck and *" }), [entry(1, "said", "*italic* and ***both*** and ~~struck~~ and \\*")]), undefined);
  assert.equal(writingOf(liveState({ busy: true, writing: "plain italic" }), [entry(1, "said", "plain _italic_")]), undefined);
  assert.equal(writingOf(liveState({ busy: true, writing: "┌───┬───┐\n│ A │ B │\n├───┼───┤\n│ 1 │ 2 │\n└───┴───┘" }), [entry(1, "said", "| A | B |\n|---|---|\n| 1 | 2 |")]), undefined);
  assert.equal(writingOf(liveState({ busy: true, writing: "▎ Quoted line" }), [entry(1, "said", "> Quoted line")]), undefined);

  // link drawn with its address: hidden both at rest and if still on screen when a new turn begins
  const linkSaid = [entry(1, "asked", "Docs?"), entry(2, "said", "See [the handbook](https://shop.example/handbook).")];
  assert.equal(writingOf(liveState({ busy: false, writing: "See the handbook (https://shop.example/handbook)." }), linkSaid), undefined);
  assert.equal(writingOf(liveState({ busy: true, writing: "See the handbook (https://shop.example/handbook)." }), [...linkSaid, entry(3, "asked", "Next")]), undefined);

  // claude emits a trailing `took` turn after each reply; look at the last turn that isn't `took`
  assert.equal(
    writingOf(
      liveState({ busy: false, writing: "See a (https://shop.example/a) and b." }),
      [entry(1, "asked", "Docs?"), entry(2, "said", "See [a](https://shop.example/a) and [b](https://shop.example/b)."), entry(3, "took", "")],
    ),
    undefined,
  );
  assert.equal(
    writingOf(
      liveState({ busy: false, writing: "Q & A notes" }),
      [entry(1, "asked", "Notes?"), entry(2, "said", "Q &amp; A notes"), entry(3, "took", "")],
    ),
    undefined,
  );
  assert.equal(
    writingOf(
      liveState({ busy: false, writing: "Please check the till totals\nTwo cents off." }),
      [entry(1, "asked", "Please check the till totals"), entry(2, "said", "Two cents off."), entry(3, "took", "")],
    ),
    undefined,
  );
  // trailing `took` after an `asked` turn does not hide live writing
  assert.equal(
    writingOf(liveState({ busy: false, writing: "Still coming." }), [entry(1, "said", "Old."), entry(2, "asked", "Next?"), entry(3, "took", "")]),
    "Still coming.",
  );

  // only the first 60 letters and digits of the screen are compared
  const sixty = "abcdefghijklmnopqrstuvwxyz0123456789abcdefghijklmnopqrstuvwx";
  assert.equal(
    writingOf(liveState({ busy: true, writing: `${sixty}extra-screen-tail` }), [entry(1, "said", `${sixty}different-turn-tail`)]),
    undefined,
  );

  // old reply still in writing after a new asked turn, or among the last three said turns (including before:true)
  assert.equal(writingOf(liveState({ busy: true, writing: "Done." }), [entry(1, "asked", "First"), entry(2, "said", "Done."), entry(3, "asked", "Second")]), undefined);
  assert.equal(writingOf(liveState({ busy: true, writing: "Done." }), [entry(1, "said", "Done.", true), entry(2, "asked", "Now?")]), undefined);

  // two said turns in one turn, screen still holds the first one
  assert.equal(
    writingOf(liveState({ busy: true, writing: "First note." }), [entry(1, "asked", "Check"), entry(2, "said", "First note."), entry(3, "said", "Second note.")]),
    undefined,
  );

  // older than the last three said turns does not hide while busy
  const fourSaid = [entry(1, "said", "Oldest one."), entry(2, "said", "Two."), entry(3, "said", "Three."), entry(4, "said", "Four."), entry(5, "asked", "Again")];
  assert.equal(writingOf(liveState({ busy: true, writing: "Oldest one." }), fourSaid), "Oldest one.");

  // interrupted reply with no said turn is kept (never vanishes unseen)
  assert.equal(
    writingOf(liveState({ busy: false, interrupted: true, writing: "Halfway through the" }), [entry(1, "asked", "Explain")]),
    "Halfway through the",
  );

  // echo of what was just sent (last asked, pending, or extraSent)
  const asked = [entry(1, "asked", "Please check the stock count now")];
  assert.equal(writingOf(liveState({ writing: "Please check the stock count now" }), asked), undefined);
  assert.equal(writingOf(liveState({ writing: "Please check the stock count now\n\nThree left." }), asked), "Three left.");
  assert.equal(writingOf(liveState({ pending: "Run the shop tests today", writing: "Run the shop tests today" }), emptyEntries), undefined);
  assert.equal(writingOf(liveState({ writing: "Run the basket checks" }), emptyEntries, "Run the basket checks"), undefined);

  // short line (< 8 chars) is kept even if it appeared in what was sent
  assert.equal(writingOf(liveState({ writing: "Done." }), [entry(1, "asked", "Say Done. when finished")]), "Done.");
});

test("news from a helper names the thread it came from", () => {
  const helpers = [{ thread: "a", name: "price-check", agent: "claude" }, { thread: "b", name: "price", agent: "claude" }] as Row[];
  assert.deepEqual(toldOf("[mallee] x\n\n[s2] price-check claude replied:\nAsk price claude ", helpers).map((h) => h.thread), ["a"]);
});

test("a reply is copied whole: all its parts, and not while it is written", () => {
  const all = blocks([turn(1, "asked", "go"), turn(2, "said", "One."), turn(3, "tool", "Ran ls"), turn(4, "said", "Two."), turn(5, "asked", "on"), turn(6, "said", "Three.")].map((t) => ({ id: `e${t.n}`, turn: t, before: false })));
  assert.deepEqual([...replies(all, false).values()], ["One.\n\nTwo.", "Three."]);
  assert.deepEqual([...replies(all, true).values()], ["One.\n\nTwo."]);
});

test("a box with only a slash and part of a name finds commands", () => {
  const all = [{ name: "/compact" }, { name: "/review" }, { name: "/pre" }];
  assert.deepEqual(slashed("/re", all).map((c) => c.name), ["/review", "/pre"]);
  assert.deepEqual([slashed("/review now", all), slashed("re", all)], [[], []]);
});

test("an @ at the end of the box names a file, and an address doesn't", () => {
  assert.deepEqual([atOf("@"), atOf("see @ti"), atOf("jo@shop.example"), atOf("@till now")], [{ from: 0, typed: "" }, { from: 4, typed: "ti" }, undefined, undefined]);
});

test("a file's size is said in bytes, kB or MB", () => {
  assert.deepEqual([612, 48_200, 999_499, 999_500, 20_971_520].map(sizeOf), ["612 B", "48 kB", "999 kB", "1.0 MB", "21.0 MB"]);
});

test("the files a turn's words name at their end are told apart from the words", () => {
  assert.deepEqual(sentWith("Look (here): now\n\na b.png (0123456789ab): '/h/.mallee/web-files/0123456789ab.png'"), { text: "Look (here): now", files: [{ name: "a b.png", id: "0123456789ab" }] });
  assert.deepEqual(sentWith("notes (0123456789ab): elsewhere\n"), { text: "notes (0123456789ab): elsewhere\n", files: [] });
});
