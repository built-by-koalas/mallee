// The list: each project with its threads, helpers under them, and what is finished folded away.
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

export interface Worktree {
  name: string;
  /** Where it differs from the name. */
  branch: string;
  nodes: Node[];
}

/** A project's threads by where they work, as in the terminal. The order of the threads is kept, so what asks stands first. */
export function byWorktree(nodes: readonly Node[]): Worktree[] {
  return [...Map.groupBy(nodes, (n) => n.row.worktree)].map(([worktree, its]) => {
    const branch = its.find((n) => n.row.branch !== "")?.row.branch ?? "";
    const name = worktree || branch || "this folder";
    return { name, branch: branch === name ? "" : branch, nodes: its };
  });
}
