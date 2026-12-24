// What the panel offers, and what it says before anything is pressed. The server decides again at the press.
import type { Agent, AgentName, Calls, Choice, Left, Model, OpenState, Side } from "../wire.ts";

export type { Choice, Side };

/** Why one can't be chosen now, in mallee's words; `until` as RFC 3339 where the end is known. Usable with a `why`: at a
 *  limit whose end nobody knows, so it can be tried. */
export interface Usable { usable: boolean; why?: string; until?: string }
export interface ModelOf extends Usable {
  id: string;
  label: string;
  /** none: it has none, or nobody knows them */
  efforts: string[];
  /** its own default */
  effort?: string;
  default?: true;
  about?: string;
  /** the person's own words for it, from models.toml */
  rule?: string;
  left?: Left;
}
export interface AgentOf extends Usable {
  name: AgentName;
  /** a restart closes the one that runs, and what it left running can end with it */
  switches: "typed" | "restart";
  models: ModelOf[];
  /** how many more it has than are here */
  more: number;
  left?: Left;
}

/** An agent as the `agents` event tells it (`catalog_agents` in src/serve.rs): what isn't known is left out, and a mallee from
 *  before the list has none of it. */
type Told = Omit<Agent, "models"> & Partial<Omit<AgentOf, "name" | "models">> & { models: (Model & Partial<Omit<ModelOf, "id" | "label">>)[] };

const SIGN_IN = "needs a sign-in";

/** What the panel can offer of them. None before the list says how each is switched: then there is no panel. */
export function offered(agents: readonly Told[]): AgentOf[] {
  return agents.flatMap(({ name, installed, signed_in, switches, usable = true, why, until, more = 0, models, efforts, left }) => {
    if (!installed || !switches) return [];
    const its = signed_in === false ? { usable: false, why: SIGN_IN } : { usable, ...(why !== undefined && { why }), ...(until !== undefined && { until }) };
    // (a model that says nothing of its efforts has its agent's; one that says [] has none)
    return [{ name, switches, more, ...(left && { left }), ...its, models: models.map((m) => ({ ...m, efforts: m.efforts ?? efforts, usable: m.usable ?? true })) }];
  });
}

export interface Now {
  runs: Choice;
  /** `rests` also where it was stopped. `sleeps`: no agent runs, a message starts it (the state has no `target`).
   *  `two`: two agents have the conversation, until a person chose one (right.md 18) */
  at: "rests" | "works" | "asks" | "starting" | "stops" | "signs" | "sleeps" | "two";
  /** what the one that runs may do without the person, as the server has it (`may` in crates/driver/src/commands.rs): "auto"
   *  checks itself before what is risky, "" is held by nothing. The server demands the second yes by the same. Missing: not known, and pi always needs it */
  may?: "ask" | "plan" | "edits" | "auto" | "";
  background: number;
  /** messages that wait in the terminal: a switch from here can't go before them */
  terminal: number;
  /** why nothing can be switched in this thread from here */
  closed?: string;
  /** a message is on its way to it */
  sending?: true;
  /** its thread is on this other computer. A new one can't begin there from here, and never begins on this one instead: a
   *  project of the same name has other files */
  away?: string;
  /** nothing stands in the message box: a helper has to be told what to do */
  empty?: true;
  /** a new conversation or a fork was asked for, and no answer is there yet: a second press would make a second one */
  doing?: "fresh" | "fork";
}

/** The pick of one agent, where another was in hand: its default if it may be used, else the first that may. */
export function toAgent(agent: AgentOf, runs: Choice, today: Date): Choice {
  if (agent.name === runs.agent) return runs;
  const free = agent.models.filter((m) => whyNot(m, today) === undefined);
  const model = free.find((m) => m.default) ?? free[0];
  return { agent: agent.name, model: model?.id ?? "", effort: model?.effort ?? "" };
}

/** The effort stays where the model has it too, else it is the model's own. "": not known which one runs, or none was chosen.
 *  It stays so: the server types an effort that is another one, and nobody chose that. */
export function toModel(model: ModelOf, was: Choice): Choice {
  return { ...was, model: model.id, effort: was.effort === "" || model.efforts.includes(was.effort) ? was.effort : (model.effort ?? "") };
}

/** Those of the panel's row: the first six, for the list has the person's own first and the forbidden last, and those in use
 *  (what runs, and what is picked), also where the list doesn't have them. The finder has them all. */
export function modelsOf(agent: AgentOf | undefined, ...inUse: readonly Choice[]): ModelOf[] {
  const all = agent?.models ?? [];
  const models = all.slice(0, 6);
  for (const { agent: its, model: id, effort } of inUse) {
    if (id === "" || (agent && its !== agent.name) || models.some((m) => m.id === id)) continue;
    const listed = all.find((m) => m.id === id);
    if (listed) models.push(listed);
    else models.unshift({ id, label: id, efforts: effort === "" ? [] : [effort], usable: true });
  }
  return models;
}

export const same = (a: Choice, b: Choice): boolean => a.agent === b.agent && a.model === b.model && a.effort === b.effort;
export const nameOf = ({ model, effort }: Choice, models: readonly ModelOf[] = []): string =>
  [models.find((m) => m.id === model)?.label ?? model, effort].filter(Boolean).join(" · ");

/** "13:00", with the day where it is another and not close, in the time of who reads it. */
function clock(at: Date, now: Date): string {
  const time = at.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  if (at.toDateString() === now.toDateString() || Math.abs(at.getTime() - now.getTime()) < 12 * 3600_000) return time;
  // (some browsers put a comma after the weekday)
  return `${at.toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short" }).replace(",", "")}, ${time}`;
}

/** The list comes once, as the page opens: a limit that ended since holds nothing any more. The server decides at the press. */
const over = ({ until }: Usable, now: Date): boolean => until !== undefined && new Date(until) <= now;

/** "62% of the week left, as of 00:30": the terminal's words. */
export const leftSays = (left: Left | undefined, today: Date): string | undefined =>
  left && `${left.percent}% of the ${left.window} left, as of ${clock(new Date(left.as_of), today)}`;

/** "limit reached: goes on 01:00" */
export function whyNot(it: Usable, now: Date): string | undefined {
  return it.usable || over(it, now) ? undefined : (it.why ?? "can’t be used now");
}

/** The same by the id a new thread names it with. There each effort of an agy model is a model of its own, "helium-high":
 *  those a rule forbids are left out of its efforts. Undefined also where the list doesn't have it: the server decides. */
/** agy's full id (`…-neon-high`) as the model the list names once, and the effort. */
export function splitOf<M extends { id: string; efforts?: string[] }>(agent: string | undefined, models: readonly M[], id: string): { model: M; effort: string } | undefined {
  const cut = id.lastIndexOf("-");
  const model = agent === "agy" ? models.find((m) => m.id === id.slice(0, cut)) : undefined;
  return model && { model, effort: id.slice(cut + 1) };
}
export function whyNotNamed(agent: AgentOf | undefined, id: string, now: Date): string | undefined {
  const its = agent?.models.find((m) => m.id === id);
  if (its) return whyNot(its, now);
  const split = splitOf(agent?.name, agent?.models ?? [], id);
  return split && (whyNot(split.model, now) ?? (split.model.efforts?.includes(split.effort) ? undefined : "your rule: never"));
}

/** What to know of one that can be chosen all the same: "limit reached, end not known" */
export function butKnow(it: Usable, now: Date): string | undefined {
  return it.usable && !over(it, now) ? it.why : undefined;
}

/** Why its agent takes nothing for a moment. */
function holdsUp({ at, runs: { agent } }: Now): string | undefined {
  return at === "starting" ? `${agent} is starting` : at === "stops" ? `${agent} is stopping` : at === "signs" ? `sign in to ${agent} first` : undefined;
}

export interface Plan {
  /** `message`: it goes with the message in this box, in one call; one from the terminal goes to the agent that is there.
   *  `back`: what runs now was chosen again, so what was chosen before is taken back */
  does: "nothing" | "now" | "waits" | "message" | "back" | "refused";
  says: string;
  /** what else to know before the press */
  also: string[];
  /** a second yes, without which nothing goes: the new one asks for nothing, and the old one does */
  yes?: string;
  /** it was said that programs may end */
  ends?: true;
}

/** What is lost with pi, in place of this one: a yes to a sentence that is always the same is given unread. */
const LOSES: Record<Exclude<Now["may"], "" | undefined>, (agent: string) => string> = {
  ask: (agent) => `${agent} asks you before changes and commands,`,
  edits: (agent) => `${agent} asks you before commands,`,
  plan: (agent) => `${agent} only plans now and asks before it changes anything,`,
  auto: (agent) => `${agent} stops before what is risky,`,
};

const GROK_DECIDES = "Grok decides by its own settings what it asks.";

const programs = (n: number): string[] => (n === 0 ? [] : [n === 1 ? "The program it left running may end." : `The ${n} programs it left running may end.`]);

const refused = (says: string): Plan => ({ does: "refused", says, also: [] });

export function planOf(now: Now, to: Choice, agents: readonly AgentOf[], today: Date, chosen?: Choice): Plan {
  const { runs } = now;
  if (now.closed !== undefined) return refused(now.closed);
  const agent = agents.find((a) => a.name === to.agent);
  if (same(runs, to)) return chosen ? { does: "back", says: `Takes your choice back: ${runs.agent} stays with ${nameOf(runs, agent?.models)}.`, also: [] } : { does: "nothing", says: "", also: [] };
  if (chosen && same(chosen, to)) return { does: "nothing", says: chosen.agent === runs.agent && (now.at === "works" || now.at === "asks") ? `Switches to ${nameOf(to, agent?.models)} when ${runs.agent} is done, or stopped.` : "Chosen already.", also: [] };
  const model = agent?.models.find((m) => m.id === to.model);
  const other = to.agent !== runs.agent;
  if (!agent) return refused(`${to.agent} isn’t on this computer.`);
  // (one the list doesn't have is only the one that runs: its effort alone can't be judged here)
  const agentNot = whyNot(agent, today);
  if (agentNot === SIGN_IN) return refused(`${agent.name} needs a sign-in: open its terminal.`);
  if (agentNot !== undefined) return refused(`${agent.name} can’t be chosen (${agentNot}).`);
  if (!model && (other || to.model !== runs.model)) return refused("Choose a model.");
  const modelNot = model && whyNot(model, today);
  if (modelNot !== undefined) return refused(`${model?.label} can’t be chosen (${modelNot}).`);
  if (now.at === "two") return refused("Choose first which of the two agents stays.");
  if (now.at === "asks") return refused("Answer the question first, then switch the agent or model.");
  if (now.at === "signs") return refused(`Sign in to ${runs.agent} first.`);
  const held = holdsUp(now);
  if (held !== undefined) return refused(`${held}. Wait a moment.`);
  if (other) {
    if (now.at === "works") return refused(`Stop ${runs.agent} first.`);
    const sleeps = now.at === "sleeps";
    return {
      does: "message", ...(now.background > 0 && { ends: true }),
      says: `${agent.name} takes over with this message.`,
      also: [
        // (nobody knows any more what the one before was allowed)
        ...(sleeps && agent.name !== "pi" && agent.name !== "grok" ? [`It asks you before ${agent.name === "opencode" ? "commands and edits" : "changes and commands"}, whatever ${runs.agent} was allowed.`] : []),
        `${agent.name} gets this thread. A model sums it up first, which counts as usage. Thoughts and tool output stay with ${runs.agent}.`,
        ...programs(now.background),
      ],
      // (pi never asks, and grok by its own settings: a yes of its own where the one before asked, or nobody knows)
      ...((agent.name === "pi" || agent.name === "grok") && (sleeps || now.may === undefined ? { yes: agent.name === "grok" ? GROK_DECIDES : "pi never asks before it does something. Go on with pi all the same." }
        : now.may !== "" && { yes: agent.name === "grok" ? GROK_DECIDES : runs.agent === "grok" ? "grok decides by its own settings what it asks, pi never asks. Go on with pi all the same." : `${now.may === "ask" && runs.agent === "opencode" ? "opencode asks you before commands and edits," : LOSES[now.may](runs.agent)} pi never does. Go on with pi all the same.` })),
    };
  }
  // Nothing runs that a switch could wait for or be typed into: it goes with the message that starts the agent.
  if (now.at === "sleeps") return { does: "message", says: `${agent.name} goes on with ${nameOf(to, agent.models)} from this message.`, also: [] };
  const also: string[] = [];
  const ends = agent.switches === "restart" && now.background > 0 && { ends: true as const };
  if (ends) also.push(...programs(now.background));
  // ponytail: until somebody has tried it with a real claude (right.md, "Not known"); then this line goes or says it for sure
  if (agent.name === "claude" && to.model !== runs.model) also.push("It may also become claude’s default for new threads.");
  if (now.at === "works" && now.terminal > 0) also.push(now.terminal === 1 ? "A message that waits in the terminal can go before it." : "Messages that wait in the terminal can go before it.");
  if (now.at === "works") return { does: "waits", says: `${runs.agent} works to the end of this turn, then goes on with ${nameOf(to, agent.models)}.`, also, ...ends };
  return { does: "now", says: agent.switches === "restart" ? `Starts ${agent.name} again on this thread, with ${nameOf(to, agent.models)}.` : `${agent.name} goes on with ${nameOf(to, agent.models)} from your next message.`, also, ...ends };
}

export type Act = "stop" | "compact" | "fresh" | "fork" | "review" | "usage" | "commands";
/** Those that take "/compact" as a message. */
const COMPACTS: readonly string[] = ["claude", "codex", "opencode", "pi"];

/** The rows of a real thread. A koala has no project that a new thread or a helper could begin in. */
export const actsOf = (agent: AgentName, koala: boolean): Act[] =>
  ["stop", ...(COMPACTS.includes(agent) ? ["compact" as const] : []), ...(koala ? [] : ["fresh" as const, "fork" as const]), "review"];

export interface RowOf { act: Act; label: string; says?: string; off?: true }

/** What can be done with the conversation, and beside it why not now. Always the same rows: a turn that ends or begins as
 *  somebody presses must not put another one under the pointer. */
export function rowsOf(now: Now, usage?: string, chosen?: Choice): RowOf[] {
  const { runs: { agent }, at, closed, sending, doing, empty, away } = now;
  const first =
    closed !== undefined ? "only in the terminal"
    : at === "works" ? `stop ${agent} first`
    : at === "two" ? "choose first which agent stays"
    : at === "asks" ? "answer the question first"
    : holdsUp(now);
  const not = first === undefined ? undefined : { says: first, off: true as const };
  const said = sending ? "a message is on its way" : chosen && chosen.agent !== agent ? `${chosen.agent} is chosen for this message` : undefined;
  const its = at === "sleeps" ? `${agent} doesn’t run now` : said;
  const none = its === undefined ? undefined : { says: its, off: true as const };
  const there = away === undefined ? undefined : { says: `only on ${away}, where this thread is`, off: true as const };
  // (a new conversation is a thread of its own here, and stops nobody: it needs no agent at rest. In the terminal it takes the
  // place of the one that runs, so there it does)
  const free = closed === undefined && (at === "works" || at === "sleeps");
  const waits = free ? (said === undefined ? undefined : { says: said, off: true as const }) : (not ?? none);
  const goes = { says: "on its way", off: true as const };
  return [
    { act: "stop", label: "Stop", ...(closed !== undefined || at === "two" || at === "asks" ? not : at !== "works" && { says: at === "stops" ? `${agent} is stopping` : `${agent} isn’t working`, off: true as const }) },
    { act: "compact", label: "Compact", ...(at === "works" && closed === undefined ? (none ?? { says: `when ${agent} is done` }) : (not ?? none)) },
    { act: "fresh", label: "New thread", ...(doing === "fresh" ? goes : (there ?? waits ?? { says: "a new thread beside this one" })) },
    { act: "fork", label: "Fork to a helper", ...(doing === "fork" ? goes : (there ?? not ?? none ?? { ...(empty ? { says: "Write its task in the message box first. Both work in the same folder.", off: true as const } : { says: "both work in the same folder" }) })) },
    { act: "review", label: "Review changes" },
    { act: "usage", label: "Usage", ...(usage !== undefined && { says: usage }) },
    { act: "commands", label: `${agent}’s commands and skills`, says: "/" },
  ];
}

/** A switch that was cut off (switch-state.md): first the agent that was there, second the one that was to follow it. */
export type Cut = NonNullable<OpenState["cut"]>;

/** The press: `pane` stays. Both are named as they were shown; if they aren't those any more, nothing is closed. */
export type Keep = Omit<Calls["keep"]["params"], "thread">;

export const keepOf = ({ id, sides }: Cut, { pane }: Side): Keep => ({ pane, id, sides: [{ pane: sides[0].pane, pid: sides[0].pid }, { pane: sides[1].pane, pid: sides[1].pid }] });

/** Why this one can't be kept now: the other is closed by it, and never at work. (Asking, or with words in its box: the server says so.) */
export const keeps = (one: Side, { sides }: Cut): string | undefined =>
  sides.some((s) => s.pane !== one.pane && s.works) ? "The other one is working: stop it first." : undefined;

export const lastDid = ({ acted }: Side, today: Date): string =>
  acted === undefined ? "not known when it last did something" : `last did something at ${clock(new Date(acted), today)}`;

export interface Command { name: string; about: string }
export interface Listed { thread: string; title: string; agent: AgentName; project: string }
export interface Found {
  models: { agent: AgentOf; model: ModelOf; why?: string }[];
  commands: Command[];
  threads: Listed[];
  /** how many more fit, of each */
  more: { models: number; commands: number; threads: number };
}

const MOST = 6;

/** Every word has to be there, whatever its case. What begins with the first one comes first, then the order they had. */
/** The rows that have every typed word, in the order they are shown: Enter takes the first. */
export function ranked<T>(of: readonly T[], words: string, names: (t: T) => readonly string[], rest: (t: T) => string, off: (t: T) => boolean = () => false): T[] {
  const all = words.toLowerCase().split(/\s+/).filter(Boolean);
  const hits = of.filter((t) => { const text = `${names(t).join(" ")} ${rest(t)}`.toLowerCase(); return all.every((w) => text.includes(w)); });
  const [first = ""] = all;
  // the smaller the sooner: the whole name, one that begins so, one that holds it, a description; among equals what can be chosen
  const rank = (t: T): number => {
    const named = names(t).map((n) => n.toLowerCase());
    const tier = named.includes(all.join(" ")) ? 0 : named.some((n) => n.startsWith(first)) && all.every((w) => named.join(" ").includes(w)) ? 1 : all.every((w) => named.join(" ").includes(w)) ? 2 : 3;
    return tier * 2 + Number(off(t));
  };
  return all.length === 0 ? [...hits.filter((t) => !off(t)), ...hits.filter(off)] : hits.sort((a, b) => rank(a) - rank(b));
}

export function find(words: string, agents: readonly AgentOf[], commands: readonly Command[], threads: readonly Listed[], today: Date): Found | undefined {
  const all = words.toLowerCase().split(/\s+/).filter(Boolean);
  const [first] = all;
  if (first === undefined) return undefined;
  const ordered = ranked(
    agents.flatMap((agent) => agent.models.map((model) => { const why = whyNot(agent, today) ?? whyNot(model, today); return { agent, model, ...(why !== undefined && { why }) }; })),
    words, ({ model }) => [model.label, model.id], ({ agent }) => agent.name, ({ why }) => why !== undefined,
  );
  const its = ranked(commands, words, (c) => [c.name.replace(/^\//, "")], (c) => c.name);
  const rows = ranked(threads, words, (t) => [t.title], (t) => `${t.agent} ${t.project}`);
  const over = (n: number): number => Math.max(0, n - MOST);
  return {
    models: ordered.slice(0, MOST), commands: its.slice(0, MOST), threads: rows.slice(0, MOST),
    more: { models: over(ordered.length), commands: over(its.length), threads: over(rows.length) },
  };
}
