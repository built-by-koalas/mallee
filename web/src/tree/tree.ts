// The tree: a project is a trunk, its threads and their helpers grow from it, and what is finished folds into it.
import { wants, holds, type Node, type Project } from "../list.ts";
import { opensHere } from "../inbox/inbox.ts";
import type { Row, ThreadId } from "../wire.ts";

export interface Trunk {
  name: string;
  again?: true;
  branches: Node[];
  /** At rest since today: behind "N done today". */
  done: Node[];
  /** At rest since before: behind "Earlier". */
  earlier: Node[];
}

/** What a trunk shows and what folds into it. A thread stays while it or a helper of it wants something, is pinned or is open. */
export function grow(projects: readonly Project[], open: ThreadId | undefined): Trunk[] {
  return projects.map(({ name, again, days }) => {
    const trunk: Trunk = { name, ...(again && { again }), branches: [], done: [], earlier: [] };
    const stays = (node: Node): boolean => node.row.pinned === true || wants(node) !== "idle" || holds(node, open);
    for (const day of days) {
      const fold = day.name === "Today" ? trunk.done : trunk.earlier;
      // (a helper that is finished folds like a thread, wherever it hangs)
      const pruned = (node: Node): Node => ({ row: node.row, subs: node.subs.flatMap((sub) => (stays(sub) ? [pruned(sub)] : (fold.push(sub), []))) });
      for (const node of day.threads) {
        if (stays(node)) trunk.branches.push(pruned(node));
        else fold.push(node);
      }
    }
    // (what waits for the person stands first)
    trunk.branches.sort((a, b) => Number(wants(b) === "asks") - Number(wants(a) === "asks"));
    return trunk;
  });
}

const stamp = (row: Row): number => row.since ?? row.active;

/** The question that has waited longest, of those that can be answered here: the koala sits on it. */
export function longest(rows: readonly Row[], host: string | undefined): Row | undefined {
  return rows.filter((r) => opensHere(r, host)).sort((a, b) => stamp(a) - stamp(b) || (a.thread < b.thread ? -1 : 1))[0];
}

/** The line under a title on the start page. */
export const news = (row: Row): string => (row.state === "asks" ? row.asks?.trim() || "Waiting for your answer" : row.doing.trim());

/** "1 needs you · 3 working", nothing when nobody does. */
export function counts(rows: readonly Row[]): string {
  const asks = rows.filter((r) => r.state === "asks").length;
  const working = rows.filter((r) => r.state === "working").length;
  return [asks > 0 && `${asks} need${asks === 1 ? "s" : ""} you`, working > 0 && `${working} working`].filter(Boolean).join(" · ");
}

