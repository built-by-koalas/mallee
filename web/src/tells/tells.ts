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
  /** says to the other windows that somebody looks at it here */
  seen: (thread: ThreadId) => void;
  /** shows it, and gives back what takes it away */
  show: (row: Row, of: News) => () => void;
  later: (then: () => void) => void;
}

export class Tells {
  private was: Map<ThreadId, RowState> | undefined;
  /** What is shown, or about to be. */
  private readonly out = new Map<ThreadId, { state: RowState; close: () => void }>();
  private readonly outside: Outside;

  constructor(outside: Outside) {
    this.outside = outside;
  }

  /** Each list as it comes. The first one is no news: it stands on the page. */
  hears(rows: readonly Row[]): void {
    const { was, outside } = this;
    this.was = new Map(rows.map((r) => [r.thread, r.state]));
    // One that was answered or looked at since, here or elsewhere, calls for nobody any more.
    for (const [thread, { state }] of this.out) if (this.was.get(thread) !== state) this.quiet(thread);
    if (!was) return;
    for (const row of rows) {
      const { thread, state } = row;
      const of = news(was.get(thread) ?? (row.was === undefined ? undefined : was.get(row.was)), row);
      if (of === undefined) continue;
      if (outside.looks(thread)) {
        outside.seen(thread);
        continue;
      }
      if (!outside.wants().includes(of)) continue;
      const its = { state, close: () => {} };
      this.out.set(thread, its);
      // Another window has a moment to say that somebody looks at it there.
      outside.later(() => {
        if (this.out.get(thread) === its && !outside.looks(thread)) its.close = outside.show(row, of);
      });
    }
  }

  /** Somebody looks at it, in this window or in another. */
  quiet(thread: ThreadId): void {
    this.out.get(thread)?.close();
    this.out.delete(thread);
  }
}
