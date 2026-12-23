import assert from "node:assert/strict";
import { test } from "node:test";
import { joined, Keeps } from "./keeps.ts";

// The cases of `a_draft_goes_over_what_its_window_knew_and_joins_what_another_wrote` in words.rs.
const CASES: [now: string, over: string[], said: string, is: string, why: string][] = [
  ["One\n\nTwo", ["One\n\nTwo"], "One", "One", "deleted"],
  ["One", ["One"], "", "", "all deleted"],
  ["One tw", ["One", "One tw"], "One two", "One two", "an answer was lost"],
  ["", ["One"], "One two", "One two", "nothing is there"],
  ["Theirs", ["One"], "One two", "Theirs\n\nOne two", "both"],
  ["Theirs", [""], "", "Theirs", "nothing said"],
  ["Theirs", ["One"], "", "Theirs", "all deleted here"],
  ["Theirs\n\nOne two", ["One"], "One two", "Theirs\n\nOne two", "twice"],
  ["One two\n\nTheirs", ["One"], "One two", "One two\n\nTheirs", "twice, in its order"],
  ["Theirs\n\nOne two", ["One two"], "One two three", "Theirs\n\nOne two three", "typed on"],
  ["One\n\nTheirs", ["One"], "", "Theirs", "its own deleted"],
  ["Mine\n\nSaid\n\nMine", ["Mine"], "Said", "Mine\n\nSaid\n\nMine", "twice, and theirs has what was changed here"],
  ["A\n\nOne\n\nTwo\n\nB", ["One", "One\n\nTwo"], "Three", "A\n\nThree\n\nB", "the longest it knew"],
  ["Same\n\nTheirs", ["Same\n\nTwo"], "One\n\nSame\n\nTwo", "Theirs\n\nOne\n\nSame\n\nTwo", "had before"],
  ["Ship today?\n\nNo", [""], "Ship Monday?\n\nNo", "Ship today?\n\nNo\n\nShip Monday?\n\nNo", "each its own"],
  ["One two three", ["One two"], "One two 3", "One two three\n\nOne two 3", "part of a line"],
  ["One\nTheirs", ["One"], "", "One\nTheirs", "part of a paragraph"],
  ["가게\n\n장바구니", ["장바구니"], "장바구니를", "가게\n\n장바구니를", "other letters"],
];
for (const [now, over, said, is, why] of CASES) test(`the made-up mallee joins drafts as the real one does: ${why}`, () => assert.equal(joined(now, over, said), is));

test("the made-up mallee takes back in one write as the real one does: waiting, back already, gone, and unknown", () => {
  for (const [state, draft, queue, sent] of [["waits", "Own\n\nLater\n\nX", 0, 0], ["back", "Own\n\nLater\n\nX", 0, 0], ["back and sent", "Own\n\nLater", 0, 1], ["went", "Own\n\nLater", 0, 0]] as const) {
    const mallee = new Keeps();
    mallee.wait({ thread: "a", target: { pane: "%1", pid: 1, agent: "claude", conv: "c" }, text: "X", draft: "Own" }, "q");
    if (state.startsWith("back")) mallee.save({ thread: "a", text: "Own\n\nX", unqueue: ["q"], over: ["Own"] });
    if (state === "back and sent") mallee.save({ thread: "a", text: "Own", over: [mallee.draft] });
    if (state === "went") mallee.queue = [];
    const last = { thread: "a", text: "Own\n\nLater\n\nX", unqueue: ["q"], over: ["Own", "Own\n\nX"] };
    assert.deepEqual(mallee.save(last), draft === last.text ? true : { draft }, state);
    assert.deepEqual([mallee.draft, mallee.queue.length, mallee.sent.length], [draft, queue, sent], state);
    assert.ok("error" in Object(mallee.save({ ...last, unqueue: ["another"] })));
  }
});
