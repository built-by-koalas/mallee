// The sidebar's order: koala, then each project with its threads by their day, helpers under who started them.
import type { Row, RowState, ThreadId } from "./wire.ts";

export interface Node {
  row: Row;
  subs: Node[];
}

export interface Project {
  name: string;
  days: { name: "Today" | "Yesterday" | "Earlier"; threads: Node[] }[];
}

export interface List {
  /** The one that is current first, then every other that runs, wants something, or has helpers that do. */
  koalas: Node[];
  projects: Project[];
}

/** What wants to be looked at first. */
const URGENT: readonly RowState[] = ["asks", "failed", "working", "unread", "idle"];
const most = (states: RowState[]): RowState => URGENT.find((s) => states.includes(s)) ?? "idle";

/** What a row and all under it want. */
export const wants = (node: Node): RowState => most([node.row.state, ...node.subs.map(wants)]);

/** Since when it is where it stands. One that works is written to all the time: by `active` two of them would keep changing places. */
const at = (row: Row): number => (row.state === "working" ? (row.since ?? row.active) : row.active);

export const nameOf = (row: Row): string => (row.parent && row.name) || row.title || "New thread";

/** `names`: projects that are known, also without a thread. */
export function list(rows: readonly Row[], now: Date, names: readonly string[] = []): List {
  const nodes = new Map(rows.map((row): [ThreadId, Node] => [row.thread, { row, subs: [] }]));
  const roots: Node[] = [];
  for (const node of nodes.values()) {
    const above = node.row.parent ? nodes.get(node.row.parent) : undefined;
    (above && above !== node ? above.subs : roots).push(node);
  }
  const latest = (a: Node, b: Node): number => at(b.row) - at(a.row) || (a.row.thread < b.row.thread ? -1 : 1);
  for (const node of nodes.values()) node.subs.sort(latest);
  roots.sort(latest);

  const koalas = roots.filter((n) => n.row.koala);
  const first = koalas.find((n) => n.row.current) ?? koalas[0];
  const own = roots.filter((n) => !n.row.koala);
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime() / 1000;
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1).getTime() / 1000;
  const dayOf = (n: Node): Project["days"][number]["name"] => {
    // What wants something is never put away under an earlier day.
    if (wants(n) !== "idle" || at(n.row) >= today) return "Today";
    return at(n.row) >= yesterday ? "Yesterday" : "Earlier";
  };
  const its = Map.groupBy(own, (n) => n.row.project);
  for (const name of names) if (!its.has(name)) its.set(name, []);
  const projects = [...its]
    .map(([name, of]): Project => {
      const by = Map.groupBy(of, dayOf);
      return { name, days: (["Today", "Yesterday", "Earlier"] as const).flatMap((day) => {
        const threads = by.get(day);
        return threads ? [{ name: day, threads }] : [];
      }) };
    })
    // (the one of no project last)
    .sort((a, b) => Number(a.name === "") - Number(b.name === "") || a.name.localeCompare(b.name));
  return { koalas: koalas.filter((n) => n === first || n.row.live || wants(n) !== "idle").sort((a, b) => Number(b === first) - Number(a === first)), projects };
}

export const holds = (node: Node, thread: ThreadId | undefined): boolean =>
  node.row.thread === thread || node.subs.some((n) => holds(n, thread));
