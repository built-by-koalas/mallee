// Grouping and display text for the Inbox view across all projects.
import { nameOf } from "../list.ts";
import type { Row } from "../wire.ts";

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
    else if (row.muted) continue;
    else if (row.state === "failed") failed.push(row);
    else if (row.state === "unread") unread.push(row);
  }
  waiting.sort(newest);
  failed.sort(newest);
  unread.sort(newest);
  return { waiting, failed, unread };
}

/** What the start page shows: the first of what waits and how many more do, who works, and the newest of what nobody looked at. */
export function glance(rows: readonly Row[]): { waiting: Row[]; more: number; working: Row[]; unread: Row[] } {
  const groups = groupInbox(rows);
  const { unread } = groups;
  const waiting = [...groups.waiting, ...groups.failed]; // (what ended early waits for the person too)
  const working = rows.filter((r) => r.state === "working").sort(newest);
  return { waiting: waiting.slice(0, 3), more: Math.max(0, waiting.length - 3), working, unread: unread.slice(0, 5) };
}

/** The question that has waited longest of those that can be answered from this page: the start page has its card. */
export function longest(rows: readonly Row[], host: string | undefined): Row | undefined {
  const since = (r: Row) => r.since ?? r.active;
  return rows.filter((r) => r.state === "asks" && opensHere(r, host)).sort((a, b) => since(a) - since(b) || a.thread.localeCompare(b.thread))[0];
}

/** What waits as the start page shows it, with the one that can be answered never cut off behind ones that can't. */
export function answerable(shown: readonly Row[], rows: readonly Row[], host: string | undefined): Row[] {
  const first = longest(rows, host);
  return !first || shown.some((r) => r.thread === first.thread) ? [...shown] : [first, ...shown.slice(0, -1)];
}

/** Only the owning host can validate an answer to a forwarded question. */
export const opensHere = (row: Row, host: string | undefined): boolean =>
  row.state === "asks" && row.parent === undefined && host !== undefined &&
  (row.machine === host || (row.live && row.thread.startsWith(`@${row.machine}/`)));

/** What opens once `thread` was answered: the one after it, else the first of the others. */
export function nextHere(waiting: readonly Row[], thread: string, host: string | undefined): Row | undefined {
  const at = waiting.findIndex((r) => r.thread === thread);
  return [...waiting.slice(at + 1), ...waiting.slice(0, Math.max(at, 0))].find((r) => opensHere(r, host));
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
