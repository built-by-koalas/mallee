import assert from "node:assert/strict";
import { test } from "node:test";
import { drawable, identity, offer, signs, Steady, STILL, understood } from "./question.ts";
import type { Question } from "./wire.ts";

const asks = (more: Partial<Question> = {}): Question => ({
  request: "r1", kind: "permission", text: "Bash command", options: ["Yes", "Yes, always", "No"], notes: [], selected: 1, multi: false, ticked: [],
  tabs: [], tab: 0, custom: false, asked_by: { name: "", agent: "claude" }, machine: "here", cwd: "~/shop", command: "npm test", whole: true, once: 1, deny: 3, ...more,
});
const without = (key: keyof Question): Question => { const q = asks(); delete q[key]; return q; };

test("a yes is offered only where all of what it allows is known", () => {
  assert.deepEqual(offer(asks()), { choices: [1, 2, 3], words: false });
  assert.deepEqual(offer(asks({ whole: false })), { choices: [3], words: false });
  assert.deepEqual(offer(without("whole")), { choices: [3], words: false });
  const cut = without("deny");
  assert.deepEqual(offer({ ...cut, whole: false }), { choices: [], words: false });
  assert.deepEqual(offer(without("request")), { choices: [], words: false });
});

test("the option that stands for words of one's own is not a choice", () => {
  assert.deepEqual(offer(asks({ kind: "question", custom: true, write_in: 3 })), { choices: [1, 2], words: true });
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
  for (const other of [asks({ request: "r2" }), asks({ command: "npm start" }), asks({ whole: false }), without("command")]) assert.notEqual(identity(at, other), id);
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
  send.seen(5000);
  assert.equal(send.counts("one", 5000 + STILL - 1), false);
  assert.equal(send.counts("one", 5000 + STILL), true);
  assert.equal(send.counts("one", 5000 + STILL, true), false, "a key held down");
  send.moved(6000);
  assert.equal(send.counts("one", 6100), false);
  assert.equal(send.shows("one", 7000), false);
  assert.equal(send.counts("one", 7000), true);
  assert.equal(send.shows("two", 7001), true);
  assert.equal(send.counts("one", 9000), false, "meant for the one before");
  assert.equal(send.counts("two", 9000), false);
});
