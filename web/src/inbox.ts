// Grouping and display text for the Inbox view across all projects.
import { nameOf } from "./list.ts";
import type { Row } from "./wire.ts";

export interface InboxGroups {
  waiting: Row[];
  failed: Row[];
  unread: Row[];
}

const stamp = (row: Row): number => row.since ?? row.active;

const newest = (a: Row, b: Row): number => stamp(b) - stamp(a) || (a.thread < b.thread ? -1 : 1);

/** Threads that need the person's attention, newest first in each group. */
export function groupInbox(rows: readonly Row[]): InboxGroups {
  const waiting: Row[] = [];
  const failed: Row[] = [];
  const unread: Row[] = [];
  for (const row of rows) {
    if (row.state === "asks") waiting.push(row);
    else if (row.state === "failed") failed.push(row);
    else if (row.state === "unread") unread.push(row);
  }
  waiting.sort(newest);
  failed.sort(newest);
  unread.sort(newest);
  return { waiting, failed, unread };
}

/** How many threads currently wait for an answer. */
export function inboxCount(rows: readonly Row[] | undefined): number {
  if (rows === undefined) return 0;
  let count = 0;
  for (const row of rows) {
    if (row.state === "asks") count += 1;
  }
  return count;
}

/** Main line of an Inbox item, falling back to plain words when the agent sent none. */
export function inboxHeadline(row: Row): string {
  if (row.state === "asks") return row.asks?.trim() || "Waiting for your answer";
  if (row.state === "failed") return row.doing.trim() || "Ended before it was done.";
  if (row.state === "unread") return row.doing.trim() || "Done. Have a look at the changes.";
  return row.koala ? "koala" : nameOf(row);
}

/** Secondary line: which thread (with parent for helpers), which agent, and which project. */
export function inboxMeta(row: Row, rows: readonly Row[]): string {
  let thread = row.koala ? "koala" : nameOf(row);
  if (row.parent !== undefined && !row.koala) {
    const parent = rows.find((r) => r.thread === row.parent || r.was === row.parent);
    if (parent !== undefined) {
      const parentName = parent.koala ? "koala" : nameOf(parent);
      thread = `${parentName} \u203a ${thread}`;
    }
  }
  return [thread, row.agent, row.project].filter((part) => part !== "").join(" \u00b7 ");
}

/** Short elapsed time since the row reached its current state. */
export function inboxAgo(row: Row, nowMs: number): string {
  const at = stamp(row);
  if (at <= 0) return "";
  const seconds = Math.max(0, Math.floor(nowMs / 1000 - at));
  if (seconds < 60) return "now";
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h`;
  return `${Math.floor(hours / 24)} d`;
}
