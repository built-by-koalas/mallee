// What the person does with a question before and after Send: picked, written, sent, and what became of it. Pure.
import { changeOf, identity, offer } from "../question.ts";
import type { Calls, OpenState, Question, ThreadId, Told } from "../wire.ts";

export type Reply = { n: number[] } | { text: string; ticked?: boolean[] };

/** What stands in the card besides the question. */
export interface Draft {
  /** `identity` of its question: with another one the choice goes. */
  id: string;
  /** `id` as it was first asked: it stays where only its change comes or goes. */
  asked: string;
  /** The server's id of it, or of the one before while it has none. */
  request: string | undefined;
  /** An answer left from here to that `request`: it was given, or nobody knows. It holds however the question is drawn again. */
  went?: "given" | "maybe";
  /** The write-in the agent received, until the person edits it. */
  gave?: string;
  /** What that question says, for one that only is asked again. */
  says: string;
  /** Of a permission: apart from what it says, as a redraw can be without it. */
  command: string | undefined;
  /** The id of the change it asks leave for: apart as well. */
  change: string | undefined;
  /** Options from 1, in no order. */
  picks: readonly number[];
  /** Words of one's own are picked. What is written stays also where they aren't. */
  own: boolean;
  text: string;
  /** All of a folded command was shown. */
  opened: boolean;
  /** An answer on its way: to this question, or still to the one before. */
  flies?: { key: string; id: string; request: string | undefined; text: string | undefined };
  /** mallee gave it to the agent. */
  sent?: string;
  /** How many answers to it may have arrived, and it is asked still. After each it is as if it was asked anew: a second press, or a key
   *  still held, could land on the question after it. */
  round: number;
  /** Its question is not asked any more, and the person had begun to answer it. */
  over?: true;
  note?: Note;
}

export type Note =
  /** Another question than the one the person looked at. */
  | { of: "new" }
  /** `sure`: nothing was sent. Else mallee only says what went wrong, and a key may have reached the agent.
   *  `before`: that was the answer to the question before this one. */
  | { of: "failed"; error: string; sure: boolean; before?: true }
  /** Nobody knows whether it arrived. */
  | { of: "maybe"; before?: true }
  /** Nothing was sent: an answer from before may have reached the agent. `error` says it all, for as long as the question stands. */
  | { of: "answered"; error: string; before?: true }
  /** It was given to the agent, which still asks. */
  | { of: "still" }
  /** The change that a yes stood on is shown differently now, or not at all. */
  | { of: "taken" };

const saysOf = (q: Question): string => JSON.stringify([q.kind, q.text, q.options, q.cwd, q.plan_version]);
const begun = (d: Draft): boolean => d.picks.length > 0 || d.text.trim() !== "";

/** The question that is asked now. A choice belongs to one question, whose plan is in it by its version: another one begins with none. */
export function meets(was: Draft | undefined, state: Pick<OpenState, "target">, q: Question): Draft {
  const id = identity(state, q);
  const says = saysOf(q);
  if (was && (was.id === id || (q.request === undefined && was.says === says && (q.command === undefined || q.command === was.command) && (q.change === undefined || q.change.id === was.change)))) {
    // (without a request it is being drawn again: nothing can be sent until it is the same one, and then it is as it was)
    if (!was.over) return was;
    const { over: _, ...back } = was;
    return back;
  }
  // Only its change came or went: mallee isn't always sure of it. A no and what was sent stay; a yes stood on what was there.
  if (was && q.request !== undefined && was.request === q.request && was.says === says && was.command === q.command
    && (q.change === undefined ? was.change !== undefined : was.change === undefined || was.change === q.change.id)) {
    const { over: _, ...same } = was;
    const picks = was.sent !== undefined || was.flies ? was.picks : was.picks.filter((n) => n === q.deny);
    return {
      ...same, id, change: q.change?.id ?? was.change, opened: was.opened && (q.change === undefined || q.change.id === was.change),
      picks, ...(picks.length < was.picks.length && (!was.note || was.note.of === "new") && { note: { of: "taken" as const } }),
      ...(was.flies && { flies: was.flies.id === was.id ? { ...was.flies, id } : was.flies }),
    };
  }
  // (one without a request can be the same one, drawn again)
  const request = q.request ?? was?.request;
  const went = was?.went !== undefined && was.request === request ? { went: was.went } : {};
  const text = was && was.text !== was.gave ? was.text : "";
  const fresh: Draft = { id, asked: id, request, ...went, says, command: q.command, change: q.change?.id, picks: [], own: false, text, opened: false, round: 0 };
  if (!was) return fresh;
  const flies = was.flies && { flies: was.flies };
  if (was.sent !== undefined || was.flies) return { ...fresh, ...flies };
  // What was written stays, picked by nobody.
  // (seen first as it was being drawn, without a request, it is the same one)
  if (begun(was) || was.says !== says || (was.request !== undefined && (was.command !== q.command || was.change !== q.change?.id))) return { ...fresh, note: { of: "new" } };
  return fresh;
}

/** No question is asked any more. */
export function leaves(was: Draft): Draft | undefined {
  if (was.flies) return was.over ? was : { ...was, over: true };
  // A numbered answer leaves any write-in behind.
  if (was.went === "given" && (was.text.trim() === "" || was.text === was.gave)) return undefined;
  return was.over ? was : { ...was, over: true };
}

/** Where the question of this draft was answered, as far as mallee knows. An answer from here can be meant by `elsewhere`, never by `terminal`. */
export const answeredAt = (d: Draft, state: Pick<OpenState, "answered">): "terminal" | "elsewhere" | undefined =>
  d.request !== undefined && state.answered?.request === d.request && (d.went === undefined || (d.went === "maybe" && state.answered.where === "terminal")) ? state.answered.where : undefined;

/** Whether someone was at it, or something is to be read of it: then the line that it closed stays until it is closed. */
export const touched = (d: Draft): boolean => begun(d) || d.note !== undefined || d.went !== undefined;

/** A long command is folded at first: about so many lines of it are seen. */
const LINES = 7;
export function folds(q: Question): boolean {
  if (q.kind !== "permission") return false;
  const change = changeOf(q);
  const all = [q.command, change?.tool === "Edit" ? change.old : undefined, change?.new].filter((text) => text !== undefined);
  return all.join("\n").split("\n").reduce((sum, line) => sum + Math.max(1, Math.ceil(line.length / 80)), 0) > LINES;
}

/** The options, from 1, that can be picked now, and whether own words can. A folded command takes nothing but its No. */
export function open(q: Question, d: Draft, answerable: boolean): { choices: number[]; words: boolean } {
  if (!answerable || d.flies || d.sent !== undefined) return { choices: [], words: false };
  const may = offer(q);
  return folds(q) && !d.opened ? { choices: may.choices.filter((n) => n === q.deny), words: false } : may;
}

/** Picks one, where there are several to pick picks it or lets it go. `"own"`: words of one's own. */
export function pick(d: Draft, q: Question, n: number | "own"): Draft {
  if (n === "own") return q.multi ? { ...d, own: !d.own } : { ...d, own: true, picks: [] };
  if (!q.multi) {
    // (said once for each: a second time it has to come anew to be noticed)
    const { note, ...rest } = d;
    return { ...rest, ...(note && note.of !== "taken" && { note }), picks: [n], own: false };
  }
  return { ...d, picks: d.picks.includes(n) ? d.picks.filter((p) => p !== n) : [...d.picks, n] };
}

/** Writing is picking it. */
export function write(d: Draft, q: Question, text: string): Draft {
  const { gave: _, ...rest } = d;
  return { ...rest, text, own: true, picks: q.multi ? d.picks : [] };
}

/** What Send would send. Nothing where not all that is picked may be sent. */
export function reply(q: Question, d: Draft, answerable: boolean): Reply | undefined {
  const may = open(q, d, answerable);
  if (!d.picks.every((n) => may.choices.includes(n))) return undefined;
  const n = d.picks.toSorted((a, b) => a - b);
  if (!d.own) return n.length === 0 || (!q.multi && n.length > 1) ? undefined : { n };
  const text = d.text.trim();
  if (!may.words || text === "") return undefined;
  if (!q.multi) return { text };
  if (q.write_in !== undefined) return { text, ticked: q.options.map((_, i) => n.includes(i + 1)) };
  // It takes one text: what is picked, then the words.
  return { text: [...n.map((i) => q.options[i - 1] ?? ""), text].join(", ") };
}

/** The same in words, for the line that stays. */
export function told(q: Question, d: Draft): string {
  const picked = d.picks.toSorted((a, b) => a - b).map((n) => q.options[n - 1] ?? "");
  return [...picked, ...(d.own ? [d.text.trim()] : [])].join(", ");
}

export function flies(d: Draft, key: string, own = d.own): Draft {
  const { note: _, ...rest } = d;
  return { ...rest, flies: { key, id: d.id, request: d.request, text: own ? d.text : undefined } };
}

/** The choice is gone, and what was written is picked by nobody. */
const anew = (d: Draft): Draft => ({ ...d, picks: [], own: false, round: d.round + 1 });

/** What became of the answer with this key. Where nobody is sure that nothing was sent, it has to be chosen again on the
 *  question as it stands then. */
export function settles(d: Draft, key: string, was: Told<"answer">, says: string): Draft | undefined {
  if (d.flies?.key !== key) return d;
  const { flies: { id, request, text }, ...left } = d;
  const same = id === d.id;
  // A surely refused one never left.
  const went = !("error" in was) ? "given" : was.code === undefined || was.code === "maybe" || was.code === "answered" ? "maybe" : undefined;
  const rest: Draft = went !== undefined && request === d.request ? { ...left, went } : left;
  if (!("error" in was)) {
    if (text === rest.text) {
      if (same) rest.gave = text;
      else rest.text = "";
    }
    if (d.over) return leaves(rest);
    return same ? { ...rest, sent: says } : rest;
  }
  const before = same ? {} : { before: true as const };
  if (was.code === "maybe") return { ...anew(rest), note: { of: "maybe", ...before } };
  if (was.code === "answered") return { ...anew(rest), note: { of: "answered", error: was.error, ...before } };
  return { ...(was.code === undefined ? anew(rest) : rest), note: { of: "failed", error: was.error, sure: was.code !== undefined, ...before } };
}

/** The agent had time to go on, and still asks the same. */
export function stands(d: Draft): Draft {
  if (d.sent === undefined) return d;
  const { sent: _, ...rest } = d;
  return { ...anew(rest), note: { of: "still" } };
}

/** Which part of a question was in view, from its top, in pixels: one taller than the window is scrolled through. */
export class Sight {
  #height = 0;
  #part: [number, number] | undefined;
  /** True once all of it was. */
  sees(from: number, to: number, height: number): boolean {
    if (Math.abs(height - this.#height) > 1) this.#part = undefined;
    this.#height = height;
    const [a, b] = [Math.max(0, from), Math.min(height, to)];
    if (b > a) {
      const p = this.#part;
      this.#part = p && a <= p[1] && p[0] <= b ? [Math.min(a, p[0]), Math.max(b, p[1])] : [a, b];
    }
    return height > 0 && this.#part !== undefined && this.#part[0] <= 1 && this.#part[1] >= height - 1;
  }
}

export type Params = Calls["answer"]["params"];

/** What goes to mallee: the question whole, as it came. */
export function params(thread: ThreadId, state: OpenState, question: Question, d: Draft, up: boolean): Params | undefined {
  const { target } = state;
  const answer = reply(question, d, up && target !== undefined);
  return answer && target && { thread, target, question, ...answer };
}
