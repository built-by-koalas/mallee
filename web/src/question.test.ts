import assert from "node:assert/strict";
import { test } from "node:test";
import { allows, blanks, changeOf, drawable, identity, offer, onlyBlanks, signs, Steady, STILL, understood } from "./question.ts";
import type { Question } from "./wire.ts";

const asks = (more: Partial<Question> = {}): Question => ({
  request: "r1", kind: "permission", text: "Bash command", options: ["Yes", "Yes, always", "No"], notes: [], selected: 1, multi: false, ticked: [],
  tabs: [], tab: 0, custom: false, asked_by: { name: "", agent: "claude" }, machine: "here", cwd: "~/shop", command: "npm test", whole: true, once: 1, deny: 3, ...more,
});
const without = (key: keyof Question): Question => { const q = asks(); delete q[key]; return q; };

test("what may approve a plan gets no yes, as the server has it", () => {
  const none = { choices: [], words: false };
  const question = { ...without("deny"), kind: "question" as const, custom: true };
  assert.deepEqual(offer(question), none, "an older mallee doesn't say it");
  assert.deepEqual(offer({ ...question, no_plan: false }), none);
  assert.deepEqual(offer({ ...question, no_plan: true }), { choices: [1, 2, 3], words: true });
  assert.deepEqual(offer(asks({ no_plan: false })), { choices: [3], words: false });
  assert.deepEqual(offer(asks({ no_plan: true })), { choices: [1, 2, 3], words: false });
  assert.deepEqual(offer({ ...question, no_plan: "yes" } as unknown as Question), none);
});

const tall = (change: unknown): Question => ({ ...without("command"), whole: false, change } as unknown as Question);
const edit = { id: "c1", tool: "Edit", path: "till.ts", old: "a", new: "b", all: false };

test("an edit that isn't whole on its screen gets a yes for this once, only with a change that is known in all its parts", (t) => {
  assert.deepEqual(offer(tall(edit)), { choices: [3], words: false }, "until it is let out: only a no");
  allows.tall = true;
  t.after(() => (allows.tall = false));
  assert.deepEqual(offer(tall(edit)), { choices: [1, 3], words: false });
  assert.deepEqual(offer(tall({ id: "c1", tool: "Write", path: "till.ts", new: "b", replaces: true })), { choices: [1, 3], words: false });
  const no = { choices: [3], words: false };
  for (const wrong of [undefined, null, "c1", { ...edit, id: "" }, { ...edit, id: undefined }, { ...edit, path: 7 }, { ...edit, old: undefined }, { ...edit, all: "no" }, { ...edit, tool: "MultiEdit" },
    { ...edit, also: "something nobody is shown" }, { ...edit, tool: "Write" }, { id: "c1", tool: "Write", path: "till.ts", new: "b" }]) assert.deepEqual(offer(tall(wrong)), no, JSON.stringify(wrong));
  assert.deepEqual(offer({ ...tall(edit), command: "npm test" }), no, "a command that isn't whole stands beside it");
  assert.deepEqual(offer({ ...tall(edit), no_plan: false }), no);
  const { once: _, ...never } = tall(edit);
  assert.deepEqual(offer(never), no);
  const { deny: __, ...unsure } = tall(edit);
  assert.deepEqual(offer(unsure), { choices: [], words: false });
  assert.equal(changeOf(tall(edit))?.path, "till.ts");
  assert.notEqual(identity({}, tall(edit)), identity({}, tall({ ...edit, id: "c2" })));
});

test("a question that is held takes nothing, not even a no, and is the same one before and after", () => {
  assert.deepEqual(offer(asks({ held: true })), { choices: [], words: false });
  assert.deepEqual(offer(asks({ kind: "question", no_plan: true, custom: true, held: true })), { choices: [], words: false });
  assert.equal(identity({}, asks({ held: true })), identity({}, asks()));
});

test("each tab and each blank at a line's end is marked, and none is lost", () => {
  const [tab, space] = [{ blank: "tab" }, { blank: "space" }];
  assert.deepEqual(blanks("\ta b\tc \\ \n \t\r\nend"), [tab, { text: "a b" }, tab, { text: "c \\" }, space, { text: "\n" }, space, tab, { text: "\r" }, { text: "\n" }, { text: "end" }]);
  assert.deepEqual(blanks("a b\nc"), [{ text: "a b" }, { text: "\n" }, { text: "c" }]);
  const change = { id: "c1", tool: "Edit" as const, path: "p", all: false };
  assert.equal(onlyBlanks({ ...change, old: "\ta\r\n", new: "    a \n" }), true);
  assert.equal(onlyBlanks({ ...change, old: "\ta", new: "  b" }), false);
  assert.equal(onlyBlanks({ id: "c1", tool: "Write", path: "p", new: " ", replaces: true }), false);
});

test("it is the same question before and after it is known to be no plan", () => {
  const is = (q: Question): string => identity({}, q);
  assert.equal(is(asks({ no_plan: false })), is(asks({ no_plan: true })));
  assert.equal(is(asks()), is(asks({ no_plan: true })));
  assert.notEqual(is(asks({ plan: true })), is(asks()));
  assert.equal(is(asks({ whole: false })), is(asks()));
  assert.notEqual(is(without("command")), is(asks()), "what it shows is another");
});

test("a yes is offered only where all of what it allows is known", () => {
  assert.deepEqual(offer(asks()), { choices: [1, 2, 3], words: false });
  assert.deepEqual(offer(asks({ whole: false })), { choices: [3], words: false });
  assert.deepEqual(offer(without("whole")), { choices: [3], words: false });
  const cut = without("deny");
  assert.deepEqual(offer({ ...cut, whole: false }), { choices: [], words: false });
  assert.deepEqual(offer(without("request")), { choices: [], words: false });
});

test("the option that stands for words of one's own is not a choice", () => {
  assert.deepEqual(offer(asks({ kind: "question", no_plan: true, custom: true, write_in: 3 })), { choices: [1, 2], words: true });
});

test("a question that isn't fully understood offers nothing", () => {
  for (const wrong of [{ kind: "wish" }, { options: "Yes" }, { options: ["Yes", 2] }, { deny: 4 }, { once: 0 }, { whole: "yes" }, { command: 7 }, { multi: true, ticked: [true] }, { tabs: undefined }, { asked_by: undefined }, { notes: undefined }]) {
    const q = { ...asks(), ...wrong } as unknown as Question;
    assert.equal(understood(q), false, JSON.stringify(wrong));
    assert.deepEqual(offer(q), { choices: [], words: false });
    const drawn = drawable(q, "claude");
    assert.ok(Array.isArray(drawn.options) && Array.isArray(drawn.notes) && Array.isArray(drawn.tabs) && drawn.asked_by.agent !== "");
  }
});

test("the agent's cursor moves in the same question; all else makes it another", () => {
  const at = { target: { pane: "%1", pid: 7, agent: "claude", conv: "c1" } };
  const id = identity(at, asks());
  assert.equal(identity(at, asks({ selected: 2, ticked: [true] })), id);
  for (const other of [asks({ request: "r2" }), asks({ command: "npm start" }), without("command")]) assert.notEqual(identity(at, other), id);
  assert.notEqual(identity({ ...at, target: { ...at.target, pid: 8 } }, asks()), id);
  assert.equal(identity({ ...at, target: { ...at.target, conv: "" } }, asks()), id, "it got its name while it asked");
});

test("what can't be seen in a command is said", () => {
  assert.deepEqual(signs("npm test\n\t--all"), [{ text: "npm test\n\t--all" }]);
  assert.deepEqual(signs("ls \u202ebuild\u200b"), [{ text: "ls " }, { sign: "U+202E" }, { text: "build" }, { sign: "U+200B" }]);
  assert.deepEqual(signs("a\u00a0b\u001b\u{e0041}\u3164").filter((p) => "sign" in p), [{ sign: "U+00A0" }, { sign: "U+001B" }, { sign: "U+E0041" }, { sign: "U+3164" }]);
  // words can be hidden in the marks that choose how the letter before them is drawn
  assert.deepEqual(signs("ls\u{e0100}\u2800\ufe0f\u034f\u180b").slice(1), ["U+E0100", "U+2800", "U+FE0F", "U+034F", "U+180B"].map((sign) => ({ sign })));
  assert.deepEqual(signs("grüße 日本 🐨"), [{ text: "grüße 日本 🐨" }]);
});

test("a press counts once the question was seen and all stood still", () => {
  const send = new Steady();
  assert.equal(send.shows("one", 0), true);
  assert.equal(send.counts("one", 5000), false, "its end was never in view");
  assert.deepEqual([send.still("one", STILL - 1), send.still("one", STILL), send.still("one", STILL, true), send.still("two", STILL)], [false, true, false, false], "a comment asks only that all stands still");
  send.seen(5000);
  assert.equal(send.counts("one", 5000 + STILL - 1), false);
  assert.equal(send.counts("one", 5000 + STILL), true);
  assert.deepEqual([send.left("one", 5000 + STILL - 1), send.left("one", 5000 + 2 * STILL), send.left("two", 9999)], [1, 0, STILL], "how long until it stands");
  assert.equal(send.counts("one", 5000 + STILL, true), false, "a key held down");
  send.moved(6000);
  assert.equal(send.counts("one", 6100), false);
  assert.equal(send.shows("one", 7000), false);
  assert.equal(send.counts("one", 7000), true);
  assert.equal(send.shows("two", 7001), true);
  assert.equal(send.counts("one", 9000), false, "meant for the one before");
  assert.equal(send.counts("two", 9000), false);
});
