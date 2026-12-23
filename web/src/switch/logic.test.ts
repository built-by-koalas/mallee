import assert from "node:assert/strict";
import { test } from "node:test";
import { find, modelsOf, planOf, toAgent, toModel, whyNot, type Choice, type Now } from "./logic.ts";
import { AGENTS } from "./made-up.ts";

const today = new Date(2026, 11, 23, 9, 0);
const runs: Choice = { agent: "claude", model: "opus", effort: "high" };
const now = (more: Partial<Now> = {}): Now => ({ runs, at: "rests", mode: "default", background: 0, terminal: 0, ...more });
const plan = (more: Partial<Now>, to: Partial<Choice>) => planOf(now(more), { ...(more.runs ?? runs), ...to }, AGENTS, today);
const agent = (name: string) => AGENTS.find((a) => a.name === name)!;

test("a switch never cuts a turn off, and nothing is switched under a question", () => {
  assert.equal(plan({}, { model: "sonnet" }).does, "now");
  assert.deepEqual([plan({ at: "works" }, { model: "sonnet" }).does, plan({ at: "works" }, { model: "sonnet" }).says], ["waits", "Switches when claude is done."]);
  assert.deepEqual(plan({ at: "asks" }, { model: "sonnet" }), { does: "refused", says: "Answer the question first.", also: [] });
  assert.equal(plan({ at: "starting" }, { model: "sonnet" }).does, "refused");
  assert.equal(plan({ at: "works" }, { agent: "agy", model: "helium" }).says, "Stop claude first.");
  assert.equal(plan({ at: "works" }, {}).does, "nothing", "what runs already");
});

test("a rule and a reached limit hold for the model and for its agent", () => {
  assert.deepEqual([plan({}, { model: "fable" }).does, plan({}, { model: "fable" }).says], ["refused", "Fable can’t be chosen (your rule: never)."]);
  assert.match(plan({}, { agent: "codex", model: "gpt-6.2-sol" }).says, /^codex can’t be chosen \(limit reached until /);
  assert.equal(plan({}, { model: "nobody-knows" }).does, "refused");
  assert.equal(plan({ closed: "Only in the terminal." }, { model: "sonnet" }).says, "Only in the terminal.");
});

test("what a restart ends, and what goes to another company, is said before the press", () => {
  const agy: Partial<Now> = { runs: { agent: "agy", model: "carbon", effort: "high" } };
  assert.deepEqual(plan(agy, { model: "helium" }), { does: "now", says: "Starts agy again on this conversation.", also: [] });
  assert.deepEqual(plan({ ...agy, background: 1 }, { model: "helium" }).also, ["The program it left running may end."]);
  const over = plan({}, { agent: "agy", model: "helium" });
  assert.deepEqual([over.does, over.says], ["message", "agy takes over with this message."]);
  assert.match(over.also.join(" "), /gets this conversation.*usage/);
  assert.match(plan({ at: "works", terminal: 2 }, { effort: "low" }).also.join(" "), /in the terminal can go before it/);
});

test("pi wants a second yes from every agent that asks, also from one whose mode nobody knows", () => {
  const pi = { agent: "pi", model: "kimi-k2", effort: "" };
  for (const mode of ["default", "accept edits", "", "something new"]) assert.ok(plan({ mode }, pi).yes, mode);
  assert.equal(plan({ mode: "bypass permissions" }, pi).yes, undefined);
  assert.equal(plan({}, { agent: "agy", model: "helium" }).yes, undefined);
});

test("another agent begins with a model that may be used, and an effort stays where the model has it", () => {
  assert.deepEqual(toAgent(agent("agy"), runs), { agent: "agy", model: "neon", effort: "" });
  assert.equal(toAgent(agent("claude"), runs), runs);
  const [opus, , haiku] = agent("claude").models;
  assert.equal(toModel(opus!, { ...runs, effort: "low" }).effort, "low");
  assert.equal(toModel(haiku!, { ...runs, effort: "max" }).effort, "", "haiku has no max");
  assert.equal(modelsOf(agent("claude"), { ...runs, model: "claude-opus-4" })[0]?.id, "claude-opus-4");
});

test("the end of a limit is told with its day where that isn't plain, and one that is past not at all", () => {
  const until = (at: Date) => whyNot({ usable: false, why: "limit reached", until: at.toISOString() }, today);
  assert.equal(until(new Date(2026, 11, 23, 13, 0)), "limit reached until 13:00");
  assert.equal(until(new Date(2026, 11, 26, 13, 0)), "limit reached until Sat 26 Dec, 13:00");
  assert.equal(until(new Date(2026, 11, 23, 8, 0)), "limit reached");
  assert.equal(whyNot({ usable: true, until: "x" }, today), undefined);
});

test("typing finds every word, what can be chosen first, and says how many more there are", () => {
  const rows = [{ thread: "a", title: "Show what is sold out", agent: "codex", project: "shop" }];
  const so = find("SO", AGENTS, [{ name: "/resolve-comments", about: "claude’s skill" }], rows, today);
  assert.deepEqual(so?.models.map((m) => [m.model.id, m.why !== undefined]).slice(0, 2), [["sonnet", false], ["some-model-1", false]]);
  assert.deepEqual(find("codex", AGENTS, [], [], today)?.models.map((m) => m.why !== undefined), [true, true], "shown, with why not");
  assert.deepEqual([so?.commands.length, so?.threads.length], [1, 1]);
  assert.equal(find("  ", AGENTS, [], rows, today), undefined);
  assert.equal(find("sold claude", AGENTS, [], rows, today)?.threads.length, 0);
  assert.ok((find("model", AGENTS, [], [], today)?.more.models ?? 0) > 0);
});
