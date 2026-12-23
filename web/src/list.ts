// The sidebar's order: koala, then each project with its threads by their day, helpers under who started them.
import type { Row, RowState, ThreadId } from "./wire.ts";
import type { World } from "./world.ts";

export interface Node {
  row: Row;
  subs: Node[];
}

export interface Project {
  name: string;
  /** It stands further up already. */
  again?: true;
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

/** What a row and all under it want. Mute clears only `unread`, matching src/sidebar.rs:724 and src/home.rs:118. */
export const wants = (node: Node): RowState => {
  const own: RowState = node.row.muted && node.row.state === "unread" ? "idle" : node.row.state;
  return most([own, ...node.subs.map(wants)]);
};

/** Since when it is where it stands. One that works is written to all the time: by `active` two of them would keep changing places. */
const at = (row: Row): number => (row.state === "working" ? (row.since ?? row.active) : row.active);

/** Which linked machine tells of it, "" for this computer. Not `machine`: an agent there can be open in a pane here. */
const from = (row: Row): string => /^@([^/]+)\//.exec(row.thread)?.[1] ?? "";

export const nameOf = (row: Row): string => (row.parent && row.name) || row.title || "New thread";

/** `names`: projects that are known, also without a thread. */
export function list(rows: readonly Row[], now: Date, names: readonly string[] = []): List {
  const nodes = new Map(rows.map((row): [ThreadId, Node] => [row.thread, { row, subs: [] }]));
  const roots: Node[] = [];
  for (const node of nodes.values()) {
    const above = node.row.parent ? nodes.get(node.row.parent) : undefined;
    (above && above !== node ? above.subs : roots).push(node);
  }
  const latest = (a: Node, b: Node): number =>
    Number(Boolean(b.row.pinned)) - Number(Boolean(a.row.pinned))
    || at(b.row) - at(a.row)
    || (a.row.thread < b.row.thread ? -1 : 1);
  for (const node of nodes.values()) node.subs.sort(latest);
  roots.sort(latest);

  const koalas = roots.filter((n) => n.row.koala);
  const here = koalas.filter((n) => from(n.row) === "");
  const [first] = [here.find((n) => n.row.current), here[0], koalas.find((n) => n.row.current), koalas[0]].filter((n) => n !== undefined);
  const own = roots.filter((n) => !n.row.koala);
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime() / 1000;
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1).getTime() / 1000;
  const dayOf = (n: Node): Project["days"][number]["name"] => {
    // What is pinned or wants something is never put away under an earlier day.
    if (n.row.pinned || wants(n) !== "idle" || at(n.row) >= today) return "Today";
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

/** When each machine and folder first stood in the list that is drawn: 0 as it was drawn first, then 1, 2 … */
export interface Came {
  machines: Map<string, number>;
  projects: Map<string, number>;
  next: number;
}

/** (this computer's first thread is no latecomer) */
export const nothing = (): Came => ({ machines: new Map([["", 0]]), projects: new Map(), next: 0 });

/** Notes what is new. It gets a place below all that stands there, so nothing moves that somebody may be pressing. */
export function comes(came: Came, { koalas, projects }: List): void {
  const { machines, next } = came;
  const nodes = [...koalas, ...projects.flatMap((p) => p.days.flatMap((d) => d.threads))];
  for (const { row } of nodes) if (!machines.has(from(row))) machines.set(from(row), next);
  for (const { name } of projects) if (!came.projects.has(name)) came.projects.set(name, next);
  if (next === 0 || [...machines.values(), ...came.projects.values()].includes(next)) came.next = next + 1;
}

/** The list in the parts in which it came. A folder that stands there already comes again for the threads of a later machine. */
export function parts({ koalas, projects }: List, came: Came): List[] {
  const of = (n: Node): number => came.machines.get(from(n.row)) ?? 0;
  return Array.from({ length: Math.max(1, came.next) }, (_, i) => ({
    koalas: koalas.filter((n) => of(n) === i),
    projects: projects.flatMap((p): Project[] => {
      const its = came.projects.get(p.name) ?? 0;
      const days = p.days.map((d) => ({ ...d, threads: d.threads.filter((n) => Math.max(its, of(n)) === i) })).filter((d) => d.threads.length > 0);
      return its === i || days.length > 0 ? [{ name: p.name, days, ...(its < i && { again: true as const }) }] : [];
    }),
  }));
}

export const holds = (node: Node, thread: ThreadId | undefined): boolean =>
  node.row.thread === thread || node.subs.some((n) => holds(n, thread));

/** Find looks only on this computer. Where another one has older threads, the list says where they are. */
export function olderOn(machines: World["machines"], host: string | undefined): string | undefined {
  const names = (machines ?? []).filter((m) => m.name !== host && (m.more ?? 0) > 0).map((m) => m.name);
  const last = names.pop();
  return last === undefined ? undefined : `Older threads on ${names.length > 0 ? `${names.join(", ")} and ` : ""}${last} are only in the terminal`;
}
