import assert from "node:assert/strict";
import { test } from "node:test";
import { actsOf, butKnow, find, keepOf, keeps, lastDid, modelsOf, offered, planOf, rowsOf, toAgent, toModel, whyNot, whyNotNamed, type AgentOf, type Choice, type Cut, type Now, type Side, ranked, leftSays } from "./logic.ts";
import { AGENTS } from "./made-up.ts";

const today = new Date(2026, 11, 23, 9, 0);
const runs: Choice = { agent: "claude", model: "opus", effort: "high" };
const now = (more: Partial<Now> = {}): Now => ({ runs, at: "rests", may: "ask", background: 0, terminal: 0, ...more });
const plan = (more: Partial<Now>, to: Partial<Choice>) => planOf(now(more), { ...(more.runs ?? runs), ...to }, AGENTS, today);
const agent = (name: string) => AGENTS.find((a) => a.name === name)!;

test("a new thread names each effort of an agy model as a model of its own, and those a rule forbids can't be chosen", () => {
  const of = (name: string, models: object[]) => offered([{ name, installed: true, switches: "restart", model: "", efforts: [], models: models as never }])[0];
  const claude = of("claude", [{ id: "opus", label: "Opus" }, { id: "fable", label: "Fable", usable: false, why: "your rule: never" }]);
  const agy = of("agy", [{ id: "helium", label: "Helium", efforts: ["high"] }, { id: "neon", label: "Neon", efforts: [], usable: false, why: "your rule: never" }]);
  const said = (agent: typeof agy, ...ids: string[]) => ids.map((id) => whyNotNamed(agent, id, new Date()));
  assert.deepEqual(said(claude, "opus", "fable", "opus-high", ""), [undefined, "your rule: never", undefined, undefined]);
  assert.deepEqual(said(agy, "helium", "helium-high", "helium-low", "neon-high", "argon-high"), [undefined, undefined, "your rule: never", "your rule: never", undefined]);
  assert.equal(whyNotNamed(undefined, "opus", new Date()), undefined);
});

test("a switch never cuts a turn off, and nothing is switched under a question", () => {
  assert.equal(plan({}, { model: "sonnet" }).does, "now");
  assert.deepEqual([plan({ at: "works" }, { model: "sonnet" }).does, plan({ at: "works" }, { model: "sonnet" }).says], ["waits", "claude works to the end of this turn, then goes on with Sonnet · high."]);
  assert.deepEqual(plan({ at: "asks" }, { model: "sonnet" }), { does: "refused", says: "Answer the question first, then switch the agent or model.", also: [] });
  assert.equal(plan({ at: "starting" }, { model: "sonnet" }).does, "refused");
  assert.equal(plan({ at: "works" }, { agent: "agy", model: "helium" }).says, "Stop claude first.");
  assert.equal(plan({ at: "works" }, {}).does, "nothing", "what runs already");
});

test("what runs now, chosen again, takes back what was chosen before, also while a question is open", () => {
  const sonnet = { ...runs, model: "sonnet" };
  const again = (at: Now["at"], to: Choice) => planOf(now({ at }), to, AGENTS, today, sonnet);
  for (const at of ["works", "asks", "rests", "sleeps"] as const) assert.deepEqual([again(at, runs).does, again(at, runs).says], ["back", "Takes your choice back: claude stays with Opus · high."]);
  assert.deepEqual([again("works", sonnet).does, again("works", sonnet).says, again("rests", sonnet).says], ["nothing", "Switches to Sonnet · high when claude is done, or stopped.", "Chosen already."]);
  assert.equal(again("works", { ...runs, model: "haiku" }).does, "waits", "it takes the place of the other");
});

test("no row can be pressed that the agent can't take now, and a fork says where both work", () => {
  const rows = (more: Partial<Now>) => Object.fromEntries(rowsOf(now(more)).map((r) => [r.act, `${r.off ? "off: " : ""}${r.says ?? ""}`]));
  const three = (more: Partial<Now>) => { const { compact, fresh, fork } = rows(more); return [compact, fresh, fork]; };
  assert.deepEqual(three({}), ["", "a new thread beside this one", "both work in the same folder"]);
  assert.deepEqual(three({ at: "works" }), ["when claude is done", "a new thread beside this one", "off: stop claude first"]);
  assert.deepEqual([three({ at: "works", sending: true })[1], three({ at: "two" })[1]], ["off: a message is on its way", "off: choose first which agent stays"]);
  assert.deepEqual(three({ at: "asks" }), Array(3).fill("off: answer the question first"));
  assert.deepEqual(three({ at: "starting" }), Array(3).fill("off: claude is starting"));
  assert.deepEqual([three({ at: "stops" })[0], three({ at: "signs" })[0]], ["off: claude is stopping", "off: sign in to claude first"]);
  assert.deepEqual([plan({ at: "stops" }, { model: "sonnet" }).says, plan({ at: "signs" }, { model: "sonnet" }).says], ["claude is stopping. Wait a moment.", "Sign in to claude first."]);
  assert.deepEqual(three({ at: "sleeps" }), ["off: claude doesn’t run now", "a new thread beside this one", "off: claude doesn’t run now"]);
  assert.deepEqual(three({ at: "works", closed: "By hand." }), Array(3).fill("off: only in the terminal"));
  assert.deepEqual([rows({}).stop, rows({ at: "works" }).stop, rows({ at: "works", closed: "By hand." }).stop], ["off: claude isn’t working", "", "off: only in the terminal"]);
  for (const at of ["rests", "works"] as const) assert.equal(rows({ at, sending: true }).compact, "off: a message is on its way");
  assert.deepEqual([rows({ sending: true }).fresh, rows({ doing: "fresh" }).fresh, rows({ doing: "fork" }).fork], ["off: a message is on its way", "off: on its way", "off: on its way"]);
  const with_pi = rowsOf(now(), undefined, { agent: "pi", model: "kimi-k2", effort: "" });
  assert.deepEqual(with_pi.filter((r) => r.off).map((r) => r.act), ["stop", "compact", "fresh", "fork"]);
  assert.deepEqual([rows({ empty: true }).fork, rows({ at: "stops" }).stop, rows({ at: "asks" }).stop], ["off: Write its task in the message box first. Both work in the same folder.", "off: claude is stopping", "off: answer the question first"]);
  const names = (at: Now["at"]) => rowsOf(now({ at })).map((r) => r.act);
  for (const at of ["works", "asks", "starting", "sleeps"] as const) assert.deepEqual(names(at), names("rests"), "no row comes or goes");
});

test("from a thread of another computer nothing begins on this one: the rows name where it is", () => {
  for (const at of ["rests", "works", "asks", "sleeps", "starting"] as const) {
    const off = rowsOf(now({ at, away: "box" })).filter((r) => r.act === "fresh" || r.act === "fork").map((r) => [r.off, r.says]);
    assert.deepEqual(off, Array(2).fill([true, "only on box, where this thread is"]));
  }
  assert.deepEqual([actsOf("claude", false), actsOf("claude", true), actsOf("agy", false)], [["stop", "compact", "fresh", "fork", "review"], ["stop", "compact", "review"], ["stop", "fresh", "fork", "review"]]);
});

test("of two agents none is kept while the other works, and the press names both as they were shown", () => {
  const side = (pane: string, pid: number, works: boolean, acted?: number): Side => ({ ...runs, pane, pid, works, ...(acted !== undefined && { acted }) });
  const cut = (a: boolean, b: boolean): Cut => ({ id: "s1", sides: [side("%1", 7, a), side("%2", 9, b)] });
  const may = (c: Cut) => c.sides.map((s) => keeps(s, c) === undefined);
  assert.deepEqual([may(cut(false, false)), may(cut(false, true)), may(cut(true, true))], [[true, true], [false, true], [false, false]]);
  const c = cut(false, false);
  assert.deepEqual(keepOf(c, c.sides[1]), { pane: "%2", id: "s1", sides: [{ pane: "%1", pid: 7 }, { pane: "%2", pid: 9 }] });
  assert.deepEqual([plan({ at: "two" }, { model: "sonnet" }).does, rowsOf(now({ at: "two" })).filter((r) => r.off).map((r) => r.act)], ["refused", ["stop", "compact", "fresh", "fork"]]);
  assert.equal(lastDid(side("%1", 7, false, new Date(2026, 11, 23, 8, 5).getTime()), today), "last did something at 08:05");
  assert.equal(lastDid(side("%1", 7, false, new Date(2026, 11, 20, 8, 5).getTime()), today), "last did something at Sun 20 Dec, 08:05");
  assert.match(lastDid(side("%1", 7, false), today), /not known/);
});

test("the list is offered as models-list tells it, and not at all by a mallee that doesn't say how an agent is switched", () => {
  const today_ = { name: "claude", installed: true, model: "opus", models: [{ id: "opus", label: "Opus" }], efforts: ["low", "high"] };
  assert.deepEqual(offered([today_]), []);
  const listed = { ...today_, switches: "typed" as const, usable: true, more: 2, models: [{ id: "opus", label: "Opus", usable: true, efforts: ["high"] }, { id: "fable", label: "Fable", usable: false, why: "your rule: never" }, { id: "haiku", label: "Haiku", usable: true, efforts: [] }] };
  const [claude] = offered([listed]);
  assert.deepEqual([claude?.usable, claude?.more, claude?.models.map((m) => [m.id, m.usable, m.efforts])], [true, 2, [["opus", true, ["high"]], ["fable", false, ["low", "high"]], ["haiku", true, []]]], "a model's own, else its agent's");
  assert.deepEqual([offered([{ ...listed, installed: false }]), offered([{ ...listed, signed_in: false }])[0]?.why], [[], "needs a sign-in"]);
});

test("what a restart or another agent may end is said, and goes along as said; pi needs its yes where nobody knows what was allowed", () => {
  const to = { agent: "pi", model: "kimi-k2", effort: "" };
  const one = planOf(now({ background: 1 }), to, AGENTS, today);
  assert.deepEqual([one.ends, one.also.includes("The program it left running may end.")], [true, true]);
  assert.equal(planOf(now({ background: 0 }), to, AGENTS, today).ends, undefined);
  const { may: _, ...unknown } = now();
  assert.match(planOf(unknown, to, AGENTS, today).yes ?? "", /^pi never asks/);
});

test("of a long list the row has six and the one in hand, and the finder all", () => {
  const many = { ...agent("pi"), more: 0, models: Array.from({ length: 500 }, (_, i) => ({ id: `m-${i}`, label: `m-${i}`, efforts: [], usable: true })) };
  const ids = (model: string) => modelsOf(many, { agent: "pi", model, effort: "" }).map((m) => m.id);
  const six = ["m-0", "m-1", "m-2", "m-3", "m-4", "m-5"];
  assert.deepEqual([ids(""), ids("m-3"), ids("m-432"), ids("own")], [six, six, [...six, "m-432"], ["own", ...six]]);
  const pi = (model: string): Choice => ({ agent: "pi", model, effort: "" });
  assert.deepEqual(modelsOf(many, pi("m-99"), pi("m-2")).map((m) => m.id), [...six, "m-99"], "what runs can be chosen again");
  assert.deepEqual(modelsOf(many, runs, pi("m-2")).map((m) => m.id), six, "but not among another agent's");
  assert.deepEqual(find("m-432", [many], [], [], today)?.models.map((m) => m.model.id), ["m-432"]);
});

test("a rule and a reached limit hold for the model and for its agent", () => {
  assert.deepEqual([plan({}, { model: "fable" }).does, plan({}, { model: "fable" }).says], ["refused", "Fable can’t be chosen (your rule: never)."]);
  assert.match(plan({}, { agent: "codex", model: "gpt-6.2-sol" }).says, /^codex can’t be chosen \(limit reached: goes on 01:00\)\.$/);
  assert.equal(plan({}, { model: "nobody-knows" }).does, "refused");
  assert.equal(plan({ closed: "Only in the terminal." }, { model: "sonnet" }).says, "Only in the terminal.");
});

test("what a restart ends, and what goes to another company, is said before the press", () => {
  const agy: Partial<Now> = { runs: { agent: "agy", model: "carbon", effort: "high" } };
  assert.deepEqual(plan(agy, { model: "helium" }), { does: "now", says: "Starts agy again on this thread, with helium · high.", also: [] });
  assert.deepEqual(plan({ ...agy, background: 1 }, { model: "helium" }).also, ["The program it left running may end."]);
  const over = plan({}, { agent: "agy", model: "helium" });
  assert.deepEqual([over.does, over.says], ["message", "agy takes over with this message."]);
  assert.match(over.also.join(" "), /gets this thread.*usage/);
  assert.match(plan({ at: "works", terminal: 2 }, { effort: "low" }).also.join(" "), /in the terminal can go before it/);
});

test("pi wants a second yes wherever something held the one before, and says what is lost", () => {
  const pi = { agent: "pi", model: "kimi-k2", effort: "" };
  const yes = (["ask", "edits", "plan", "auto"] as const).map((may) => plan({ may }, pi).yes);
  assert.equal(new Set(yes).size, 4);
  assert.equal(yes[3], "claude stops before what is risky, pi never does. Go on with pi all the same.");
  assert.equal(plan({ may: "" }, pi).yes, undefined, "nothing held it");
  assert.equal(plan({}, { agent: "agy", model: "helium" }).yes, undefined);
});

test("where no agent runs all goes with the message, another one asks, and pi wants its yes whatever was allowed", () => {
  assert.deepEqual(plan({ at: "sleeps" }, { model: "sonnet" }), { does: "message", says: "claude goes on with Sonnet · high from this message.", also: [] });
  const over = plan({ at: "sleeps", may: "" }, { agent: "agy", model: "helium" });
  assert.deepEqual([over.does, over.also[0]], ["message", "It asks you before changes and commands, whatever claude was allowed."]);
  assert.ok(plan({ at: "sleeps", may: "" }, { agent: "pi", model: "kimi-k2", effort: "" }).yes);
  assert.equal(plan({ at: "sleeps" }, { model: "fable" }).does, "refused");
});

test("another agent begins with a model that may be used, and an effort stays where the model has it", () => {
  assert.deepEqual(toAgent(agent("agy"), runs, today), { agent: "agy", model: "neon", effort: "" });
  assert.equal(toAgent(agent("claude"), runs, today), runs);
  const [opus, , haiku] = agent("claude").models;
  assert.equal(toModel(opus!, { ...runs, effort: "low" }).effort, "low");
  assert.equal(toModel(haiku!, { ...runs, effort: "max" }).effort, "", "haiku has no max");
  assert.equal(toModel({ ...opus!, efforts: ["low", "high"], effort: "low" }, { ...runs, effort: "" }).effort, "", "nobody chose an effort");
  assert.equal(modelsOf(agent("claude"), { ...runs, model: "claude-opus-4" })[0]?.id, "claude-opus-4");
});

test("a limit is said in mallee's words, and once it is over its model can be chosen, though the list is an old one", () => {
  const why = "limit reached: goes on 13:00";
  const until = (hour: number) => ({ usable: false, why, until: new Date(2026, 11, 23, hour).toISOString() });
  assert.deepEqual([whyNot(until(13), today), whyNot(until(9), today), whyNot(until(8), today)], [why, undefined, undefined]);
  assert.equal(whyNot({ usable: false, why: "your rule: never" }, today), "your rule: never", "without an end it stays");
  assert.equal(whyNot({ usable: false }, today), "can’t be used now");
  const list = (hour: number) => [{ ...agent("agy"), ...until(hour), models: agent("agy").models.map((m) => ({ ...m, ...until(hour) })) }];
  const neon = { agent: "agy", model: "neon", effort: "" };
  assert.deepEqual([13, 8].map((h) => planOf(now(), neon, list(h), today).does), ["refused", "message"]);
  assert.deepEqual([13, 8].map((h) => toAgent(list(h)[0]!, runs, today).model), ["", "neon"]);
  const open = { usable: true, why: "limit reached, end not known" };
  assert.deepEqual([whyNot(open, today), butKnow(open, today), butKnow(until(13), today), butKnow({ usable: true }, today)], [undefined, open.why, undefined, undefined]);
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

test("of opencode it is said that it asks before commands and edits, not before every change", () => {
  const opencode: AgentOf = { name: "opencode", usable: true, switches: "restart", more: 0, models: [{ id: "shop/one", label: "One", usable: true, efforts: [] }] };
  const said = (more: Partial<Now>, to: Choice) => planOf(now(more), to, [...AGENTS, opencode], today);
  const its: Choice = { agent: "opencode", model: "shop/one", effort: "" };
  assert.equal(said({ at: "sleeps" }, its).also[0], "It asks you before commands and edits, whatever claude was allowed.");
  const pi = agent("pi");
  const grok: AgentOf = { ...opencode, name: "grok" };
  const theirs: Choice = { agent: "grok", model: "shop/one", effort: "" };
  const all = [...AGENTS.filter((a) => a.name !== "grok"), grok];
  const warned = "Grok decides by its own settings what it asks.";
  for (const more of [{ at: "sleeps" }, { at: "rests", may: "ask" }] as const) assert.equal(planOf(now(more), theirs, all, today).yes, warned);
  assert.equal(planOf(now({ at: "rests", may: "" }), theirs, all, today).yes, undefined, "nothing held it");
  assert.equal(planOf(now({ runs: theirs, at: "rests" }), { agent: "pi", model: pi.models[0]!.id, effort: "" }, all, today).yes, "grok decides by its own settings what it asks, pi never asks. Go on with pi all the same.");
  assert.equal(said({ runs: its, at: "rests" }, { agent: "pi", model: pi.models[0]!.id, effort: "" }).yes, "opencode asks you before commands and edits, pi never does. Go on with pi all the same.");
});

test("what is left of a plan is said in the terminal's words, and nothing where it isn't known", () => {
  const at = new Date(2026, 11, 24, 0, 30);
  assert.equal(leftSays({ percent: 62, window: "week", as_of: at.toISOString() }, at), "62% of the week left, as of 00:30");
  assert.equal(leftSays(undefined, at), undefined);
});

test("the panel has the server's word on what is left, a model's and its agent's, and reckons nothing of its own", () => {
  const of = (percent: number) => ({ percent, window: "week", as_of: "2026-12-24T05:30:00Z" });
  const [agent] = offered([{ name: "claude", installed: true, switches: "typed", model: "", efforts: [], left: of(20), models: [{ id: "opus", label: "Opus", left: of(90) }] }]);
  assert.deepEqual([agent?.left, agent?.models[0]?.left], [of(20), of(90)]);
});

test("what is typed hits a name before a description, and a name that can't be chosen passes Enter to no other", () => {
  const rows = [{ name: "default", about: "opus 5.6" }, { name: "Opus 5.6 [1m]", about: "" }, { name: "opus", about: "for long work" }, { name: "fable", about: "", off: true }, { name: "haiku", about: "quicker than fable" }, { name: "old opus", about: "" }];
  const typed = (words: string) => ranked(rows, words, (r) => [r.name], (r) => r.about, (r) => r.off === true).map((r) => r.name);
  assert.deepEqual(typed("opus"), ["opus", "Opus 5.6 [1m]", "old opus", "default"]);
  assert.deepEqual(typed("Fable"), ["fable", "haiku"]);
  assert.deepEqual(typed(""), ["default", "Opus 5.6 [1m]", "opus", "haiku", "old opus", "fable"]);
  assert.deepEqual(typed("nothing"), []);
});

test("the whole name, as label or id, then names that begin so, then names that hold it, then descriptions", () => {
  const rows = [{ names: ["Big opus"], about: "" }, { names: ["Opus 5.6 [1m]", "opus[1m]"], about: "" }, { names: ["Opus 5.6", "opus"], about: "", off: true }, { names: ["default"], about: "opus" }];
  assert.deepEqual(ranked(rows, "opus", (r) => r.names, (r) => r.about, (r) => r.off === true).map((r) => r.names[0]), ["Opus 5.6", "Opus 5.6 [1m]", "Big opus", "default"]);
});
