import { allows } from "../question.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import type { OpenState, Question } from "../wire.ts";
import { answeredAt, flies, folds, leaves, meets, params, pick, reply, settles, Sight, stands, touched, write, type Draft } from "./answer.ts";
import { change, draft, moved, settle } from "./drafts.ts";

const target = { pane: "%1", pid: 7, agent: "claude", conv: "c1", machine: "here" };
const at: OpenState = {
  event: "state", thread: "claude:c1", target, agent: "claude", model: "", effort: "", mode: "", busy: true, stopping: false, interrupted: false,
  starting: false, sign_in: false, background: 0, writing: "", doing: "", unconfirmed: false,
};
const asks = (more: Partial<Question> = {}): Question => ({
  request: "r1", kind: "question", text: "Which bed?", options: ["Long", "Round", "Type something."], notes: [], selected: 1, multi: false, ticked: [],
  tabs: [], tab: 0, custom: true, write_in: 3, no_plan: true, asked_by: { name: "", agent: "claude" }, machine: "here", cwd: "~/shop", ...more,
});
const leave = (more: Partial<Question> = {}): Question =>
  asks({ kind: "permission", text: "Bash command", options: ["Yes", "Always", "No"], custom: false, command: "npm test", whole: true, once: 1, deny: 3, ...more });
const many = asks({ multi: true, ticked: [true, false, false] });
const fresh = (q: Question): Draft => meets(undefined, at, q);
const closed = { error: "The question changed or closed. Nothing was sent.", code: "changed" as const };

test("nothing is picked at first, wherever the agent's cursor and ticks are", () => {
  assert.equal(reply(asks({ selected: 2 }), fresh(asks()), true), undefined);
  assert.equal(reply(many, fresh(many), true), undefined);
});

test("one choice, several, own words, and several with own words", () => {
  const q = asks();
  const two = pick(pick(fresh(q), q, 1), q, 2);
  assert.deepEqual(reply(q, two, true), { n: [2] });
  assert.deepEqual(reply(q, write(two, q, " by the wall "), true), { text: "by the wall" });
  assert.equal(reply(q, write(two, q, "  "), true), undefined);
  assert.deepEqual(reply(q, pick(write(two, q, "by the wall"), q, 1), true), { n: [1] }, "words that aren't picked don't go");
  const both = pick(pick(fresh(many), many, 2), many, 1);
  assert.deepEqual(reply(many, both, true), { n: [1, 2] });
  assert.deepEqual(reply(many, pick(both, many, 1), true), { n: [2] });
  assert.deepEqual(reply(many, write(both, many, "herbs"), true), { text: "herbs", ticked: [true, true, false] });
  const { write_in: _, ...stream } = many;
  assert.deepEqual(reply(stream, write(both, stream, "herbs"), true), { text: "Long, Round, herbs" });
});

test("a permission not known whole, or folded, takes only its No", () => {
  for (const q of [leave({ whole: false }), leave({ command: "a\n".repeat(20) })]) {
    assert.equal(reply(q, pick(fresh(q), q, 1), true), undefined);
    assert.equal(reply(q, pick(fresh(q), q, 2), true), undefined);
    assert.deepEqual(reply(q, pick(fresh(q), q, 3), true), { n: [3] });
  }
  const long = leave({ command: "x".repeat(900) });
  assert.ok(folds(long) && !folds(leave()));
  assert.deepEqual(reply(long, { ...pick(fresh(long), long, 1), opened: true }, true), { n: [1] });
});

test("another question begins with no choice, says so, and keeps what was written, unpicked", () => {
  const q = asks();
  const next = asks({ request: "r2", text: "Which herbs?" });
  const was = write(fresh(q), q, "by the wall");
  const now = meets(was, at, next);
  assert.deepEqual([now.picks, now.own, now.text, now.note], [[], false, "by the wall", { of: "new" }]);
  assert.equal(reply(next, now, true), undefined);
  // asked again in the same words, under another request
  const again = meets(pick(fresh(leave()), leave(), 1), at, leave({ request: "r2" }));
  assert.deepEqual([again.picks, again.note], [[], { of: "new" }]);
  assert.equal(meets(fresh(q), at, asks({ request: "r2" })).note, undefined, "nothing was picked, and it says the same");
  // another agent process in the same place
  assert.deepEqual(meets(pick(fresh(q), q, 1), { ...at, target: { ...target, pid: 8 } }, q).picks, []);
});

test("a choice belongs to the version of the plan it was made for", () => {
  const q = asks({ plan: true, plan_version: "v1", custom: false });
  const yes = pick(fresh(q), q, 1);
  const now = meets(yes, at, { ...q, plan_version: "v2" });
  assert.deepEqual([now.picks, now.note], [[], { of: "new" }]);
});

test("drawn again without a request nothing can be sent, and with the same one the choice is still there", () => {
  const q = asks();
  const picked = pick(fresh(q), q, 1);
  const { request: _, ...drawn } = q;
  const now = meets(picked, at, drawn);
  assert.equal(reply(drawn, now, true), undefined);
  assert.deepEqual(reply(q, meets(now, at, q), true), { n: [1] });
  assert.deepEqual(meets(now, at, asks({ request: "r2" })).picks, []);
});

test("answered here, the next of several questions comes without a word; answered elsewhere it is said", () => {
  const q = asks();
  const sent = settles(flies(pick(fresh(q), q, 1), "k"), "k", { result: true }, "Long");
  assert.equal(sent?.sent, "Long");
  assert.equal(sent && reply(q, sent, true), undefined, "not a second time");
  assert.equal(sent && meets(sent, at, asks({ request: "r2", text: "And then?" })).note, undefined);
  assert.equal(sent && leaves(sent), undefined);
  assert.deepEqual(sent && stands(sent).note, { of: "still" });
  assert.deepEqual(sent && stands(sent).picks, []);
  assert.equal(leaves(fresh(q))?.over, true, "also to one who only looked at it");
  assert.equal(touched(fresh(q)), false);
  assert.equal(leaves(pick(fresh(q), q, 1))?.over, true);
});

test("what became of an answer is said, also where the next question stands already", () => {
  const q = asks();
  const gone = flies(pick(fresh(q), q, 1), "k");
  assert.equal(reply(q, gone, true), undefined, "one at a time");
  assert.deepEqual(settles(gone, "k", closed, "Long")?.note, { of: "failed", error: closed.error, sure: true });
  assert.deepEqual(settles(gone, "k", { error: "claude still asks this." }, "Long")?.note, { of: "failed", error: "claude still asks this.", sure: false });
  assert.deepEqual(settles(gone, "k", { error: "", code: "maybe" }, "Long")?.note, { of: "maybe" });
  assert.equal(settles(gone, "other", closed, "Long"), gone);
  const next = meets(gone, at, asks({ request: "r2", text: "And then?" }));
  assert.deepEqual([next.picks, next.note], [[], undefined]);
  assert.deepEqual(settles(next, "k", closed, "Long")?.note, { of: "failed", error: closed.error, sure: true, before: true });
  assert.equal(settles(next, "k", { result: true }, "Long")?.sent, undefined, "the next one isn't answered");
  const over = leaves(gone);
  assert.equal(over && settles(over, "k", { result: true }, "Long"), undefined);
  assert.equal(over && settles(over, "k", closed, "Long")?.over, true);
});

test("after an answer that may have arrived the choice is gone, and the words stay unpicked", () => {
  const q = asks();
  for (const told of [{ error: "claude still asks this, or asks it again." }, { error: "", code: "maybe" as const }, { error: "It may have your answer already.", code: "answered" as const }]) {
    const now = settles(flies(write(fresh(q), q, "by the wall"), "k"), "k", told, "");
    assert.deepEqual([now?.picks, now?.own, now?.text, now?.round], [[], false, "by the wall", 1]);
    assert.equal(now && reply(q, now, true), undefined);
    assert.deepEqual(settles(flies(pick(fresh(q), q, 2), "k"), "k", told, "")?.picks, []);
  }
  assert.deepEqual(settles(flies(pick(fresh(q), q, 2), "k"), "k", closed, "")?.picks, [2], "surely nothing was sent");
  const sent = settles(flies(pick(fresh(q), q, 1), "k"), "k", { result: true }, "Long");
  assert.deepEqual(sent && [stands(sent).picks, stands(sent).round], [[], 1]);
});

test("a pick stays but isn't sent while nobody knows whether it is no plan, and an answer stays given", () => {
  const q = asks();
  const picked = pick(fresh(q), q, 1);
  const unsure = { ...q, no_plan: false };
  assert.equal(reply(unsure, meets(picked, at, unsure), true), undefined);
  assert.deepEqual(reply(q, meets(meets(picked, at, unsure), at, q), true), { n: [1] });
  const sent = settles(flies(picked, "k"), "k", { result: true }, "Long");
  assert.equal(sent && meets(sent, at, unsure).sent, "Long");
});

test("a yes that was picked isn't sent once not all of the request is known, and its answer stays given", () => {
  const q = leave();
  const yes = pick(fresh(q), q, 1);
  const cut = leave({ whole: false });
  assert.equal(reply(cut, meets(yes, at, cut), true), undefined);
  assert.deepEqual(reply(cut, pick(meets(yes, at, cut), cut, 3), true), { n: [3] });
  const sent = settles(flies(yes, "k"), "k", { result: true }, "Yes");
  assert.equal(sent && meets(sent, at, cut).sent, "Yes");
});

test("a question that was drawn once more without its command, and then went, is said to have closed", () => {
  const q = leave();
  const { command: _, ...redrawn } = q;
  const last = leaves(meets(pick(fresh(q), q, 3), at, redrawn));
  assert.deepEqual([last?.over, last && touched(last)], [true, true]);
  // the answer from here was given, and the agent took it late: nothing closed by itself
  const sent = settles(flies(pick(fresh(q), q, 3), "k"), "k", { result: true }, "No");
  assert.equal(sent && leaves(stands(sent)), undefined);
});

test("after an answer that left, no redraw of its question makes the card say that nothing was sent", () => {
  const q = leave();
  const { command: _, ...redrawn } = q;
  const { request: __, ...unnamed } = redrawn;
  const lost = { error: "", code: "maybe" as const };
  const untold = { error: "claude still asks this." };
  const sending = flies(pick(fresh(q), q, 3), "k");
  for (const other of [redrawn, unnamed]) {
    const settled = (told: Parameters<typeof settles>[2]) => settles(sending, "k", told, "No") as Draft;
    // 1. given, then drawn again
    assert.equal(leaves(meets(settled({ result: true }), at, other)), undefined);
    // 2. given, still asked, something picked again
    const still = stands(settled({ result: true }));
    assert.equal(leaves(pick(still, q, 1)), undefined);
    assert.equal(leaves(meets(pick(still, q, 1), at, other)), undefined);
    // 3. nobody knows
    for (const told of [lost, untold]) assert.equal(leaves(meets(settled(told), at, other))?.went, "maybe");
    // drawn again while it was on its way, gone before or after it was told
    const going = meets(sending, at, other);
    assert.equal(leaves(settles(going, "k", { result: true }, "No") as Draft), undefined);
    assert.equal(settles(leaves(going) as Draft, "k", { result: true }, "No"), undefined);
    assert.equal(settles(leaves(going) as Draft, "k", untold, "No")?.went, "maybe");
    // one surely refused never left
    assert.equal(leaves(meets(settled({ error: "It changed.", code: "changed" }), at, other))?.went, undefined);
  }
  // another question knows nothing of it
  const next = meets(settles(sending, "k", { result: true }, "No"), at, { ...q, request: "r2" });
  assert.deepEqual([next.went, leaves(next)?.over], [undefined, true]);
  assert.equal(settles(meets(sending, at, { ...q, request: "r2" }), "k", { result: true }, "No")?.went, undefined);
});

test("words that were given aren't shown again as the question goes, only others written since", () => {
  const q = asks();
  const sending = flies(write(fresh(q), q, "Green"), "k");
  const given = settles(sending, "k", { result: true }, "Green") as Draft;
  assert.equal(leaves(given), undefined);
  assert.equal(settles(leaves(sending) as Draft, "k", { result: true }, "Green"), undefined, "gone while it was on its way");
  const still = stands(given);
  assert.deepEqual([still.text, leaves(still)], ["Green", undefined], "the words stay for one who is asked still");
  assert.equal(leaves(write(still, q, "Blue"))?.text, "Blue");
  assert.equal(leaves(write(write(still, q, ""), q, "Green"))?.text, "Green", "written again");
  const picked = pick(write(fresh(q), q, "Green"), q, 1);
  const sent = settles(flies(picked, "k"), "k", { result: true }, "Long");
  assert.equal(sent && leaves(sent)?.text, "Green", "only the number went");
  // nobody knows: they are shown
  assert.equal(leaves(settles(sending, "k", { error: "", code: "maybe" }, "Green") as Draft)?.text, "Green");
});

test("unsent words survive the next permission and its answer", () => {
  const q = asks();
  const next = leave({ request: "r2" });
  const kept = meets(leaves(write(fresh(q), q, "keep blue")), at, next);
  const no = pick(kept, next, 3);
  assert.deepEqual(reply(next, no, true), { n: [3] });
  const sending = flies(no, "k");
  const sent = settles(sending, "k", { result: true }, "No");
  assert.equal(sent && leaves(sent)?.text, "keep blue");
  const over = leaves(sending);
  assert.equal(over && settles(over, "k", { result: true }, "No")?.text, "keep blue");
  for (const was of [sending, sent]) {
    const later = meets(was, at, asks({ request: "r3" }));
    assert.deepEqual([later.text, later.own, later.picks], ["keep blue", false, []]);
  }
});

test("a late reply only clears words that were accepted", () => {
  const q = asks();
  const next = leave({ request: "r2" });
  const waiting = meets(flies(write(fresh(q), q, "keep blue"), "k"), at, next);
  for (const result of [closed, { error: "Lost", code: "maybe" as const }]) {
    const kept = settles(waiting, "k", result, "keep blue");
    assert.deepEqual([kept?.text, kept?.own, kept?.picks], ["keep blue", false, []]);
  }
  assert.equal(settles(waiting, "k", { result: true }, "keep blue")?.text, "");
});

test("drawn again without its command and its request, as claude does it, a question keeps its choice", () => {
  const q = leave();
  const { command: _, request: __, ...bare } = q;
  const redrawn = { ...bare, whole: false };
  const no = pick(fresh(q), q, 3);
  const now = meets(no, at, redrawn);
  assert.deepEqual([now.picks, now.note, reply(redrawn, now, true)], [[3], undefined, undefined], "kept, and nothing can be sent");
  assert.deepEqual(reply(q, meets(now, at, q), true), { n: [3] });
  assert.equal(leaves(now)?.over, true);
  // what comes after it is another one: by its request, or by its command
  for (const other of [{ ...q, request: "r2" }, { ...q, command: "npm publish" }]) assert.deepEqual([meets(now, at, other).picks, meets(now, at, other).note], [[], { of: "new" }]);
  assert.deepEqual(meets(no, at, { ...bare, command: "npm publish" }).picks, []);
});

test("where it was answered is said only of this question, and never of an answer from here", () => {
  const q = asks();
  const terminal = { answered: { request: "r1", where: "terminal" as const } };
  assert.equal(answeredAt(fresh(q), terminal), "terminal");
  assert.equal(answeredAt(fresh(q), { answered: { request: "r1", where: "elsewhere" } }), "elsewhere");
  assert.equal(answeredAt(fresh(q), { answered: { request: "r0", where: "terminal" } }), undefined);
  assert.equal(answeredAt(fresh(q), {}), undefined);
  const { request: _, ...drawn } = q;
  assert.equal(answeredAt(fresh(drawn), terminal), undefined);
  const lost = settles(flies(pick(fresh(q), q, 1), "k"), "k", { error: "", code: "maybe" }, "");
  assert.equal(lost && answeredAt(lost, { answered: { request: "r1", where: "elsewhere" } }), undefined, "it can be the one from here");
  // (only the window in the terminal says so of itself)
  assert.equal(lost && answeredAt(lost, terminal), "terminal");
  const given = settles(flies(pick(fresh(q), q, 1), "k"), "k", { result: true }, "Long");
  assert.equal(given && answeredAt(given, terminal), undefined);
});

test("a yes to an edit goes with its change, once all of it was opened, and another change clears it", (t) => {
  allows.tall = true;
  t.after(() => (allows.tall = false));
  const { command: _, ...rest } = leave({ whole: false });
  const long = { id: "c1", tool: "Edit" as const, path: "till.ts", old: "a\n".repeat(20), new: "b", all: false };
  const q = { ...rest, change: long };
  assert.equal(folds(q), true);
  const yes = pick(fresh(q), q, 1);
  assert.equal(reply(q, yes, true), undefined, "folded");
  const opened = { ...yes, opened: true };
  assert.deepEqual(reply(q, opened, true), { n: [1] });
  assert.equal(reply(q, { ...pick(fresh(q), q, 2), opened: true }, true), undefined, "never for all edits");
  assert.deepEqual((params("claude:c1", at, q, opened, true) as { question: Question }).question.change, long);
  const other = { ...q, change: { ...long, id: "c2" } };
  assert.deepEqual([meets(opened, at, other).picks, meets(opened, at, other).opened, meets(opened, at, other).note], [[], false, { of: "new" }]);
  const { request: __, change: ___, ...bare } = q;
  assert.deepEqual(meets(opened, at, bare).picks, [1], "drawn again without it");
  assert.equal(reply(bare, meets(opened, at, bare), true), undefined);
});

test("while a question is held its choice stays and can't be sent, and an answer just given stays given", () => {
  const q = asks();
  const held = { ...q, held: true as const };
  const picked = pick(fresh(q), q, 1);
  assert.deepEqual([meets(picked, at, held).picks, reply(held, meets(picked, at, held), true)], [[1], undefined]);
  assert.deepEqual(reply(q, meets(meets(picked, at, held), at, q), true), { n: [1] });
  const sent = settles(flies(picked, "k"), "k", { result: true }, "Long");
  assert.equal(sent && meets(sent, at, held).sent, "Long");
});

test("a permission seen first as it is drawn, without its command, is no new question once it is whole", () => {
  const q = leave();
  const { request: _, command: __, ...bare } = q;
  assert.equal(meets(fresh(bare), at, q).note, undefined);
  const other = { ...q, request: "r9", command: "make bread" };
  assert.deepEqual(meets(meets(fresh(q), at, bare), at, other).note, { of: "new" }, "another one, drawn after it");
});

test("where only its change comes or goes it is the same question: a no and what was sent stay, a yes goes", (t) => {
  allows.tall = true;
  t.after(() => (allows.tall = false));
  const { command: _, ...rest } = leave({ whole: false });
  const c1 = { id: "c1", tool: "Edit" as const, path: "till.ts", old: "a", new: "b", all: false };
  const q = { ...rest, change: c1 };
  for (const [from, to] of [[rest, q], [q, rest], [q, { ...rest, whole: true }]] as const) {
    const no = meets(pick(fresh(from), from, 3), at, to);
    assert.deepEqual([no.picks, no.note, reply(to, no, true)], [[3], undefined, { n: [3] }]);
  }
  const gone = meets(pick(fresh(q), q, 1), at, rest);
  assert.deepEqual([gone.picks, gone.note, meets(gone, at, q).picks], [[], { of: "taken" }, []], "nor does the yes come back");
  const maybe = { ...pick(fresh(q), q, 1), note: { of: "maybe" as const } };
  assert.deepEqual([meets(maybe, at, rest).picks, meets(maybe, at, rest).note], [[], { of: "maybe" }], "what may have arrived is said on");
  assert.deepEqual(meets({ ...maybe, note: { of: "new" } }, at, rest).note, { of: "taken" });
  assert.equal(pick(gone, rest, 3).note, undefined, "said until the next choice");
  assert.deepEqual(pick(maybe, q, 1).note, { of: "maybe" });
  assert.deepEqual(meets(pick(gone, rest, 3), at, { ...q, change: { ...c1, id: "c2" } }).note, { of: "new" }, "another one, after a moment without");

  const on = flies(pick(fresh(q), q, 1), "k");
  const sent = settles(meets(on, at, rest), "k", { result: true }, "Yes");
  assert.equal(sent?.sent, "Yes", "it was still on its way");
  assert.equal(sent && meets(sent, at, q).sent, "Yes");
  assert.equal(sent && meets(sent, at, { ...q, change: { ...c1, id: "c2" } }).sent, undefined);
});

test("the question goes back whole and as it came, and nothing goes without a connection", () => {
  const q = leave();
  const yes = pick(fresh(q), q, 1);
  assert.deepEqual(params("claude:c1", at, q, yes, true), { thread: "claude:c1", target, question: q, n: [1] });
  assert.equal(params("claude:c1", at, q, yes, false), undefined);
  const { target: _, ...rest } = at;
  assert.equal(params("claude:c1", rest, q, yes, true), undefined);
});

test("a question taller than its window was seen once all its parts were", () => {
  const sight = new Sight();
  assert.equal(sight.sees(600, 1000, 1000), false);
  assert.equal(sight.sees(0, 400, 1000), false, "not what lies between");
  assert.equal(sight.sees(300, 700, 1000), false);
  assert.equal(sight.sees(600, 1200, 1000), true);
  assert.equal(new Sight().sees(-50, 900, 800), true);
  assert.equal(new Sight().sees(900, 1000, 800), false);
});

test("a thread that gets its name while it asks: an answered question stays answered, a choice stays picked", () => {
  const q = asks();
  const unnamed = { ...at, thread: "pane:1", target: { ...target, conv: "" } };
  const picked = pick(meets(undefined, unnamed, q), q, 1);
  assert.equal(meets(picked, at, q), picked);
  const sent = settles(flies(picked, "k"), "k", { result: true }, "Long");
  assert.equal(meets(sent, at, q), sent);
  const taken = settles(meets(flies(picked, "k"), at, q), "k", { result: true }, "Long");
  assert.equal(taken?.sent, "Long", "on its way as the name came");
});

test("an answer on its way finds its card under the thread's new name", () => {
  const q = asks();
  change("pane:1", () => flies(pick(fresh(q), q, 1), "k"));
  moved("pane:1", "claude:c1");
  settle("k", (was) => settles(was, "k", { result: true }, "Long"));
  assert.equal(draft("pane:1"), undefined);
  assert.equal(draft("claude:c1")?.sent, "Long");
});

test("that an earlier answer may be there already is still known once the question is gone", () => {
  const q = asks();
  const now = settles(flies(pick(fresh(q), q, 1), "k"), "k", { error: "It may have your answer already.", code: "answered" }, "");
  assert.deepEqual(now && leaves(now)?.note, { of: "answered", error: "It may have your answer already." });
});
