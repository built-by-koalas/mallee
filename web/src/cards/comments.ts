// Comments on the lines of a plan, before they are sent. By thread, kept in this window over a reload.
import { session } from "../store.ts";
import type { Calls, ThreadId } from "../wire.ts";

/** `at`: which line of the plan, from 0. Missing: that line is gone, in the plan that is there now. */
export interface Comment { at?: number; line: string; words: string }
export interface Comments {
  /** of the plan the lines are in */
  version: string;
  made: readonly Comment[];
  /** begun, and put aside or being written */
  half: readonly Comment[];
}
export interface Line {
  text: string;
  /** its number among the plan's steps, by which mallee tells two of the same words apart. (Any other line that stands twice has
   *  none, and its comment goes with its words alone) */
  n?: number;
  heading: boolean;
  /** a comment can stand on it */
  takes: boolean;
  /** in a block of code, or its edge: shown as it is */
  fenced?: true;
}
type Steps = Calls["plan"]["result"]["steps"];

/** As mallee reads them: what stands behind a fence is no step. */
export function linesOf(plan: string, steps: Steps): Line[] {
  let code = false;
  let next = 0;
  return plan.split(/\r?\n/).map((text) => {
    const fence = text.startsWith("```") || text.startsWith("~~~");
    if (fence) code = !code;
    const step = !fence && !code && steps[next]?.line === text ? steps[next++] : undefined;
    const heading = !fence && !code && /^#{1,6} /.test(text);
    return { text, heading, takes: text.trim() !== "" && !fence && (!heading || step !== undefined), ...(step && { n: step.n }), ...((fence || code) && { fenced: true as const }) };
  });
}

/** A line's words and its code words, without the backticks. The line itself stays as it is: a comment is sent with it. */
export const spans = (line: string): { code: boolean; text: string }[] =>
  line.split(/(`[^`]+`)/).filter(Boolean).map((text) => (/^`[^`]+`$/.test(text) ? { code: true, text: text.slice(1, -1) } : { code: false, text }));

/** What stands in the margin beside a line: every sign of it stays, for the plan is approved as it was written. */
export function margin(line: string): [string, string] {
  const mark = /^(?:#{1,6}|[-*+]|\d{1,3}[.)]) /.exec(line)?.[0] ?? "";
  return [mark, line.slice(mark.length)];
}

const none = (version: string): Comments => ({ version, made: [], half: [] });

/** On the plan that is there now: a comment stays on its line, where that is still in it and there is no doubt which. */
export function onto(was: Comments | undefined, version: string, lines: readonly Line[]): Comments {
  if (!was) return none(version);
  if (was.version === version) return was;
  // (what is begun on a line can stand beside the one that is made there)
  const place = (taken: Set<number>) => ({ at, line, words }: Comment): Comment => {
    const same = lines.flatMap((l, i) => (l.takes && l.text === line ? [i] : []));
    const to = same.length === 1 ? same[0] : same.find((i) => i === at);
    if (to === undefined || taken.has(to)) return { line, words };
    taken.add(to);
    return { at: to, line, words };
  };
  return { version, made: was.made.map(place(new Set())), half: was.half.map(place(new Set())) };
}

export const begun = (c: Comments, at: number): string => (c.half.find((h) => h.at === at) ?? c.made.find((m) => m.at === at))?.words ?? "";

export const types = (c: Comments, at: number, line: string, words: string): Comments => ({ ...c, half: [...c.half.filter((h) => h.at !== at), { at, line, words }] });

/** One for each line: written anew it takes the place of the one before. Nothing written is none. */
export function makes(c: Comments, at: number): Comments {
  const now = c.half.find((h) => h.at === at);
  const half = c.half.filter((h) => h !== now);
  if (!now) return c;
  const words = now.words.trim();
  const made = c.made.filter((m) => m.at !== at);
  return { ...c, half, made: words === "" ? made : [...made, { ...now, words }] };
}

/** Put aside: what is no change of the one that stands there isn't kept apart. */
export const aside = (c: Comments, at: number): Comments =>
  ({ ...c, half: c.half.filter((h) => h.at !== at || (h.words.trim() !== "" && h.words !== c.made.find((m) => m.at === at)?.words)) });

/** (told by what it says: on another plan each is made anew) */
export function takesOut(c: Comments, which: Comment): Comments {
  const other = (o: Comment): boolean => o.at !== which.at || o.line !== which.line || o.words !== which.words;
  return { ...c, made: c.made.filter(other), half: c.half.filter(other) };
}

/** So many go in one message. (`COMMENTS` in src/open.rs) */
export const MOST = 20;
/** Whether this line can take one: always the one it has. */
export const room = (c: Comments, at: number): boolean => c.made.some((m) => m.at === at) || c.made.filter((m) => m.at !== undefined).length < MOST;

type OnPlan = Calls["plan_comment"]["params"]["comments"];
/** Those that go, in the order of the plan. */
export function going(c: Comments, lines: readonly Line[]): OnPlan {
  return c.made
    .flatMap(({ at, line, words }) => (at === undefined ? [] : [{ at, line, words }]))
    .toSorted((a, b) => a.at - b.at)
    .map(({ at, line, words }) => { const n = lines[at]?.n; return { ...(n !== undefined && { n }), line, words }; });
}

/** They were sent. What was written since, and those whose line is gone, stay. */
export const went = (c: Comments, sent: OnPlan): Comments => ({ ...c, made: c.made.filter((m) => m.at === undefined || !sent.some((s) => s.line === m.line && s.words === m.words)) });

// ---- kept ----

const NAME = "mallee-plan-comments";
const isComment = (v: unknown): v is Comment =>
  typeof v === "object" && v !== null && "line" in v && typeof v.line === "string" && "words" in v && typeof v.words === "string" && (!("at" in v) || typeof v.at === "number");
const isComments = (v: unknown): v is Comments =>
  typeof v === "object" && v !== null && "version" in v && typeof v.version === "string" && "made" in v && Array.isArray(v.made) && v.made.every(isComment) && "half" in v && Array.isArray(v.half) && v.half.every(isComment);

export function readKept(text: string | undefined): Map<ThreadId, Comments> {
  try {
    const all: unknown = JSON.parse(text ?? "[]");
    return new Map(Array.isArray(all) ? all.flatMap((e: unknown): [ThreadId, Comments][] => (Array.isArray(e) && typeof e[0] === "string" && isComments(e[1]) ? [[e[0], e[1]]] : [])) : []);
  } catch {
    return new Map();
  }
}

const all = readKept(session.get(NAME));
const save = (): void => session.set(NAME, JSON.stringify([...all]));

export const comments = (thread: ThreadId): Comments | undefined => all.get(thread);
export function keep(thread: ThreadId, c: Comments): void {
  if (c.made.length + c.half.length > 0) all.set(thread, c);
  else all.delete(thread);
  save();
}

/** What was pressed at a plan at rest without a word of what became of it: which version, what is said, and by which press. It outlives
 *  the box, and a reload, so that nothing offers the same press once more as if it had never been. */
export interface Doubt { version: string; says: string; key?: string }
const DOUBTS = "mallee-plan-doubts";
const isDoubt = (v: unknown): v is Doubt => typeof v === "object" && v !== null && "version" in v && typeof v.version === "string" && "says" in v && typeof v.says === "string";
export function readDoubts(text: string | undefined): Map<ThreadId, Doubt> {
  try {
    const all: unknown = JSON.parse(text ?? "[]");
    return new Map(Array.isArray(all) ? all.flatMap((e: unknown): [ThreadId, Doubt][] => (Array.isArray(e) && typeof e[0] === "string" && isDoubt(e[1]) ? [[e[0], e[1]]] : [])) : []);
  } catch {
    return new Map();
  }
}
const doubts = readDoubts(session.get(DOUBTS));
/** The presses this window still waits for: one of them is no doubt yet. */
const flying = new Set<string>();
export const flies = (its: Doubt | undefined): boolean => its?.key !== undefined && flying.has(its.key);
const ears = new Set<() => void>();
/** Told whenever something of a press at a plan at rest is known, wherever it was made. */
export function hears(ear: () => void): () => void {
  ears.add(ear);
  return () => void ears.delete(ear);
}
export const doubt = (thread: ThreadId, version: string): Doubt | undefined => { const its = doubts.get(thread); return its?.version === version ? its : undefined; };
function put(thread: ThreadId, its?: Doubt): void {
  if (its) doubts.set(thread, its);
  else doubts.delete(thread);
  session.set(DOUBTS, JSON.stringify([...doubts]));
  for (const ear of [...ears]) ear();
}
/** It is pressed, and goes. */
export function pressed(thread: ThreadId, its: Doubt & { key: string }): void {
  flying.add(its.key);
  refusals.delete(thread);
  put(thread, its);
}
/** The person looked again: at `its`, and at no press made since, nor at one that is still on its way. */
export function looked(thread: ThreadId, its: Doubt): void {
  const now = doubts.get(thread);
  if (now && now.version === its.version && now.key === its.key && !flies(now)) put(thread);
}
/** Why a press was refused, until a box of its thread has said it: the person can have left the one it was made in. */
const refusals = new Map<ThreadId, string>();
export function refusal(thread: ThreadId): string | undefined {
  const why = refusals.get(thread);
  refusals.delete(thread);
  return why;
}
/** What became of a press, under the name its thread has now: `says` where nobody knows, `went` where it did, `no` where it was refused. */
export function answered(key: string, of: { says: string } | { went: true } | { no: string }): void {
  flying.delete(key);
  const [thread, its] = [...doubts].find(([, d]) => d.key === key) ?? [];
  if (thread === undefined || !its) return;
  if ("no" in of) refusals.set(thread, of.no);
  if ("went" in of) taken.set(thread, { version: its.version, until: Date.now() + TAKES });
  put(thread, "says" in of ? { ...its, says: of.says } : undefined);
}
/** Its agent takes it up: so long the same plan isn't offered again, also to who comes back before that is seen. */
const TAKES = 4000;
const taken = new Map<ThreadId, { version: string; until: number }>();
export const takesUp = (thread: ThreadId, version: string): boolean => { const its = taken.get(thread); return its?.version === version && Date.now() < its.until; };

const names = new Map<ThreadId, ThreadId>();
/** What a thread is called by now, for an answer that comes after its agent named it. */
export const named = (thread: ThreadId): ThreadId => names.get(thread) ?? thread;

/** Its agent named the conversation. */
export function renamed(was: ThreadId, thread: ThreadId): void {
  if (was !== thread) names.set(was, thread);
  const its = doubts.get(was);
  if (its && was !== thread) {
    put(was);
    put(thread, its);
  }
  // (this comes at every drawing: what is taken along goes from the old name, or it would come over a newer one)
  const up = taken.get(was);
  if (up && was !== thread) {
    taken.delete(was);
    taken.set(thread, up);
  }
  const why = refusals.get(was);
  if (why !== undefined && was !== thread) {
    refusals.delete(was);
    refusals.set(thread, why);
  }
  const old = all.get(was);
  if (!old || was === thread) return;
  all.delete(was);
  if (!all.has(thread)) all.set(thread, old);
  save();
}
