// Telling the person outside the page, through the browser's own notifications: when, and in which words. As src/notify.rs has it.
import { nameOf } from "../list.ts";
import type { Row, RowState, ThreadId } from "../wire.ts";

export type News = "asks" | "failed" | "done";
export const NEWS: readonly News[] = ["asks", "failed", "done"];

/** What a thread's change says, if anything. `was`: missing for one that wasn't in the list. A helper that ends is news to who
 *  started it, not to the person; its question is. */
export function news(was: RowState | undefined, { state, muted, parent }: Row): News | undefined {
  if (muted) return undefined;
  if (state === "asks") return was === "asks" ? undefined : "asks";
  if (parent !== undefined || (was !== "working" && was !== "asks")) return undefined;
  return state === "failed" ? "failed" : state === "unread" ? "done" : undefined;
}

/** It can stand on a locked screen: which thread, and that it asks, but never what it asks or said. */
export function wordsOf(row: Row, of: News): { title: string; body: string } {
  const name = row.koala ? "koala" : row.agent;
  return {
    title: of === "asks" ? `${name} asks you something` : of === "failed" ? `${name} ended before it was done` : `${name} is done`,
    body: [row.koala ? "" : nameOf(row), row.project].filter((part) => part !== "").join(" · "),
  };
}

/** What was kept as chosen; missing: never turned on in this browser. */
export const chosen = (kept: string | undefined): News[] | undefined => (kept === undefined ? undefined : NEWS.filter((n) => kept.split(" ").includes(n)));

/** What a window needs around it. */
export interface Outside {
  /** what the person wants to hear of, read anew each time: another window can have changed it */
  wants: () => readonly News[];
  /** somebody looks at this thread in this window now */
  looks: (thread: ThreadId) => boolean;
  /** asks the other windows whether somebody looks at it there: one that says so has it `quiet` here */
  asks: (thread: ThreadId) => void;
  /** shows it, and gives back what takes it away */
  show: (row: Row, of: News) => () => void;
  later: (then: () => void) => void;
}

/** What is shown, or about to be. */
interface Out { thread: ThreadId; state: RowState; close: () => void }

export class Tells {
  private was: Map<ThreadId, Row> | undefined;
  private readonly out = new Map<ThreadId, Out>();
  private readonly outside: Outside;

  constructor(outside: Outside) {
    this.outside = outside;
  }

  /** Each list as it comes. The first one is no news, it stands on the page; nor are the first threads of another machine,
   *  which come later than this computer's (`host`). */
  hears(rows: readonly Row[], host: string | undefined): void {
    const { was, out, outside } = this;
    this.was = new Map(rows.map((r) => [r.thread, r]));
    // An agent that asks can get its conversation's name meanwhile: it still asks.
    for (const { thread, was: before } of rows) {
      const its = before === undefined ? undefined : out.get(before);
      if (before === undefined || !its) continue;
      out.delete(before);
      its.thread = thread;
      out.set(thread, its);
    }
    // One that was answered or looked at since, here or elsewhere, calls for nobody any more.
    for (const [thread, { state }] of out) if (this.was.get(thread)?.state !== state) this.quiet(thread);
    if (!was) return;
    const known = new Set([host, ...[...was.values()].map((r) => r.machine)]);
    for (const row of rows) {
      const { thread, state } = row;
      if (!known.has(row.machine)) continue;
      const of = news((was.get(thread) ?? (row.was === undefined ? undefined : was.get(row.was)))?.state, row);
      if (of === undefined || !outside.wants().includes(of) || outside.looks(thread)) continue;
      const its: Out = { thread, state, close: () => {} };
      out.set(thread, its);
      // Each window hears of it by a clock of its own, up to two seconds apart: so they are asked, and have a moment to answer.
      outside.asks(thread);
      outside.later(() => {
        if (out.get(its.thread) === its && !outside.looks(its.thread)) its.close = outside.show(row, of);
      });
    }
  }

  /** Somebody looks at it, in this window or in another. */
  quiet(thread: ThreadId): void {
    this.out.get(thread)?.close();
    this.out.delete(thread);
  }
}
