// Finding a thread by its title or by what was said in it. Pure, but for `look`, which asks.
import { nameOf } from "../list.ts";
import type { Calls, Method, Row, ThreadId } from "../wire.ts";
import type { FindAsk, FindCalls, Listed, Said } from "./calls.ts";

/** So many of those in the list stand there before anything is typed. */
const LATELY = 8;
/** With so many places found the search ends: more words find it sooner. */
const ENOUGH = 100;

const wordsOf = (words: string): string[] => words.split(/\s+/).filter((w) => w !== "");
export const tidy = (words: string): string => wordsOf(words).join(" ");

/** The text in pieces: what was looked for, and what stands between. */
export function bits(text: string, words: string): { text: string; hit: boolean }[] {
  // (the longest first: "kettles" is not "kettle" and an "s")
  const all = wordsOf(words).sort((a, b) => b.length - a.length).map((w) => w.replace(/[\\^$.*+?()[\]{}|/]/g, "\\$&"));
  if (all.length === 0) return [{ text, hit: false }];
  // What was looked for stands at each other place, for it is caught.
  return text.split(new RegExp(`(${all.join("|")})`, "gi")).map((t, i) => ({ text: t, hit: i % 2 === 1 })).filter((b) => b.text !== "");
}

/** When something was last said there: "now", "today", "3 weeks ago", "November". */
export function when(active: number, now: Date): string {
  if (active <= 0) return "";
  const at = new Date(active * 1000);
  if (now.getTime() - at.getTime() < 60_000) return "now";
  // (by the calendar, whatever hour it is and whether a clock was changed)
  const day = (d: Date): number => Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 86_400_000;
  const days = day(now) - day(at);
  if (days <= 0) return "today";
  if (days === 1) return "yesterday";
  if (days < 14) return `${days} days ago`;
  if (days < 35) return `${Math.floor(days / 7)} weeks ago`;
  return at.toLocaleString("en", { month: "long", ...(at.getFullYear() !== now.getFullYear() && { year: "numeric" }) });
}

const own = (rows: readonly Row[]): Row[] => rows.filter((r) => !r.koala && r.parent === undefined);

/** Before anything is typed: who waits first, then the latest. */
export const lately = (rows: readonly Row[]): Row[] =>
  own(rows).sort((a, b) => Number(b.state === "asks") - Number(a.state === "asks") || b.active - a.active).slice(0, LATELY);

/** Those of the list whose title has all the words. They are there at once, before anything was asked. */
export function titled(rows: readonly Row[], words: string): Row[] {
  const all = wordsOf(words.toLowerCase());
  return all.length === 0 ? [] : own(rows).filter((r) => all.every((w) => nameOf(r).toLowerCase().includes(w))).sort((a, b) => b.active - a.active);
}

export interface Sought {
  /** what it was looked for: an answer never stands under other words */
  words: string;
  threads: Listed[];
  files: string[];
  said: Said[];
  looked: number;
  of: number;
  at: "looks" | "done" | "enough" | "failed";
  error?: string;
}

/** Looks through all threads, part after part, and tells each. Nothing is asked any more once `wanted` says no. */
export async function look(ask: FindAsk, words: string, wanted: () => boolean, tell: (sought: Sought) => void, wait = 500, thread?: ThreadId): Promise<void> {
  let sought: Sought = { words, threads: [], files: [], said: [], looked: 0, of: 0, at: "looks" };
  let next: string | undefined;
  let busy = 0;
  tell(sought);
  do {
    const told = await ask("search", { words, ...(next !== undefined && { next }), ...(thread !== undefined && { thread }) });
    if (!wanted()) return;
    // Two others look at this moment: a little later it is this one's turn.
    if ("error" in told && told.code === "busy" && ++busy < 20) {
      await new Promise((done) => setTimeout(done, wait));
      if (!wanted()) return;
      continue;
    }
    if ("error" in told) return tell({ ...sought, at: "failed", error: told.error });
    const { result } = told;
    busy = 0;
    // What stands there keeps its place: somebody may be pressing it.
    const adds = <T extends Listed>(had: T[], its: T[]): T[] => [...had, ...its.filter((t) => !had.some((h) => h.thread === t.thread))];
    const said = adds(sought.said, result.said);
    // (a part that ends where it began would be asked for for ever)
    const more = result.next !== undefined && result.next !== next;
    next = result.next;
    sought = { words, threads: adds(sought.threads, result.threads), files: result.files ?? sought.files, said, looked: result.looked, of: result.of, at: !more ? "done" : said.length >= ENOUGH ? "enough" : "looks" };
    tell(sought);
  } while (sought.at === "looks");
}

/** What mallee said yes to lies over its list for so long: it looks only every two seconds, tells only what changed for it, and a line can be slow. */
export const LIES = 5000;

export class Laid {
  /** By thread and what of it: Undo takes the place of what it undoes. */
  private readonly its = new Map<string, { to: (rows: Row[]) => Row[]; until: number }>();

  /** Whether anything lies there now that didn't. */
  lays<M extends Method>(method: M, params: Calls[M]["params"], now: number): boolean {
    const lay = (thread: ThreadId, what: string, to: (rows: Row[]) => Row[]): true => {
      this.its.set(`${what} ${thread}`, { to, until: now + LIES });
      return true;
    };
    const change = (thread: ThreadId, to: (r: Row) => Row) => (rows: Row[]): Row[] => rows.map((r) => (r.thread === thread ? to(r) : r));
    if (method === "rename") {
      const { thread, name } = params as FindCalls["rename"]["params"];
      // (its own title only mallee knows)
      return lay(thread, "name", name === "" ? (rows) => rows : change(thread, (r) => ({ ...r, ...(r.parent === undefined ? { title: name } : { name }) })));
    }
    if (method === "thread_delete") {
      const { thread } = params as FindCalls["thread_delete"]["params"];
      return lay(thread, "deleted", (rows) => rows.filter((r) => r.thread !== thread));
    }
    if (method !== "mark") return false;
    const mark = params as FindCalls["mark"]["params"];
    const { thread } = mark;
    if ("pinned" in mark) return lay(thread, "pinned", change(thread, ({ pinned: _, ...r }) => ({ ...r, ...(mark.pinned && { pinned: true as const }) })));
    if ("muted" in mark) return lay(thread, "muted", change(thread, ({ muted: _, ...r }) => ({ ...r, ...(mark.muted && { muted: true as const }) })));
    const [what, away] = "archived" in mark ? ["archived", mark.archived] : ["hidden", mark.hidden];
    return lay(thread, what, away ? (rows) => without(rows, thread) : (rows) => rows);
  }

  over(rows: Row[], now: number): Row[] {
    for (const [key, { until }] of this.its) if (until <= now) this.its.delete(key);
    return [...this.its.values()].reduce((all, { to }) => to(all), rows);
  }
}

/** Put away with all it started, but not while one of them asks: src/home.rs. */
function without(rows: Row[], thread: ThreadId): Row[] {
  const its = new Set([thread]);
  for (let had = 0; had !== its.size;) {
    had = its.size;
    for (const r of rows) if (r.parent !== undefined && its.has(r.parent)) its.add(r.thread);
  }
  return rows.some((r) => its.has(r.thread) && r.state === "asks") ? rows : rows.filter((r) => !its.has(r.thread));
}
