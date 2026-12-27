// Where a new thread starts, of all that mallee offers: what was picked, else what fits best.
import type { Beside, Memory } from "./desk.ts";
import type { Link } from "./link.ts";
import { lastNameOf } from "./start/logic.ts";
import { splitOf, whyNot } from "./switch/logic.ts";
import type { Agent, Calls, Method, Places, Row, Told } from "./wire.ts";

/** In place of a project: none, so a koala starts. No folder's id has a colon at its end. */
export const KOALA = "koala:";

export interface Where {
  project: string;
  agent: string;
  model: string;
  effort: string;
  /** In a copy of its own, not in the folder itself. */
  own: boolean;
  /** In this copy, which is there already: before `own`, where the project has it. */
  worktree?: string;
}

/** Another project was picked: a copy of the same name there is another one. */
export const inProject = (picked: Partial<Where>, project: string): Partial<Where> => ({ ...picked, project, worktree: "" });

type Machine = Places["machines"][number];

export interface Chosen {
  machine: string;
  projects: Machine["projects"];
  /** Those that are there. */
  agents: Agent[];
  missing: string[];
  project?: Machine["projects"][number];
  agent?: Agent;
  /** The one that was picked or shown, which can't be started any more: no other takes its place. */
  gone?: string;
  model: string;
  effort: string;
  /** Missing: a copy of its own. "": the folder itself. Else the copy of that name. */
  where?: string;
  missingWorktree?: string;
}

/** What `add` answered counts as a project until `places` has it too: that list is read anew only every few seconds.
 *  `memory`: over a reload of this window. */
export function withAdded(ask: Link["ask"], host: () => string | undefined, memory: Memory): Link["ask"] {
  const added = (): string[] => (memory.read() ?? "").split("\n").filter((id) => id !== "");
  return async (method, params, key) => {
    const told = await ask(method, params, key);
    const add = resultOf("add", method, told);
    if (add) memory.write([...new Set([...added(), add.project])].join("\n"));
    const places = resultOf("places", method, told);
    if (method === "places" && "result" in told &&
        (!Array.isArray(places?.machines) || places.machines.some(m => !m || !Array.isArray(m.projects)))) {
      return {error:"Mallee couldn't read the machine list.",kind:"broken"};
    }
    if (places) {
      const here = hereOf(places, host());
      const left = added().filter((id) => !here?.projects.some((p) => p.id === id));
      memory.write(left.join("\n"));
      here?.projects.push(...left.map((id) => ({ id, name: lastNameOf(id), worktrees: [] })));
    }
    return told;
  };
}
/** (the method says which result it is) */
const resultOf = <M extends Method>(asked: M, method: Method, told: Told<Method>): Calls[M]["result"] | undefined =>
  method === asked && "result" in told ? (told.result as Calls[M]["result"]) : undefined;

/** (only this computer: another one is refused) */
const hereOf = (told: Places, host: string | undefined): Machine | undefined => told.machines.find((m) => m.name === host) ?? told.machines[0];

/** The one an address names: by its id, as for one that was just added, or by its name. Two can have one name. */
const called = (projects: Machine["projects"], name: string | undefined): Machine["projects"][number] | undefined =>
  projects.find((p) => p.id === name) ?? (projects.filter((p) => p.name === name).length === 1 ? projects.find((p) => p.name === name) : undefined);

/** Whether a start nobody knows of was in the project this address names, or it names none. */
export function repeats(told: Places, host: string | undefined, name: string | undefined, project: string | undefined): boolean {
  const { projects } = places(told, host, undefined, [], {});
  const its = projects.find((p) => p.id === project);
  return its !== undefined && (name === undefined || called(projects, name) === its);
}

/** Two agents in the same files: said where the thread before is in the middle of its turn, working or asking, in the very place that is chosen. */
export function bothIn(beside: Beside | undefined, { project, where }: Pick<Chosen, "project" | "where">, rows: readonly Row[]): string | undefined {
  const row = beside && rows.find((r) => r.thread === beside.thread || r.was === beside.thread);
  if ((row?.state !== "working" && row?.state !== "asks") || project?.name !== beside?.project || where !== beside?.worktree) return undefined;
  return `${row.agent} isn’t done in ${where || project?.name} yet. Both would change the same files.`;
}

/** A model with what only the live list says of it. */
type Named = Agent["models"][number] & { efforts?: string[]; effort?: string };

/** `shown`: what stood there last. It holds in that project, whatever other threads do meanwhile. */
export function places(told: Places, host: string | undefined, name: string | undefined, rows: readonly Row[], picked: Partial<Where>, shown?: { project: string | undefined; agent: string }, now?: readonly Agent[]): Chosen {
  const here = hereOf(told, host);
  const projects = here?.projects ?? [];
  // (`places` is asked once; `now` is the list the panel has, which comes late and changes: where there is one, it alone says the models)
  const agents = (here?.agents ?? []).filter((a) => a.installed).map((a): Agent => {
    if (!now) return a;
    const its = now.find((n) => n.name === a.name);
    return { ...a, model: its?.model ?? "", models: its?.models ?? [], efforts: its?.efforts ?? [] };
  });
  // (where it isn't known whether somebody is signed in, it can be tried: after one that surely is, before one that surely isn't)
  const usable = agents.filter((a) => a.signed_in !== false);
  const project = picked.project === KOALA ? undefined : picked.project !== undefined ? projects.find((p) => p.id === picked.project) : called(projects, name) ?? (name === undefined ? projects[0] : undefined);
  // (one asked for that isn't there is none: the words must not go to work in another folder)
  // The agent that was started last in this project, by the person: a helper's was somebody else's choice.
  const last = rows.filter((r) => r.project === project?.name && r.parent === undefined && !r.koala).toSorted((a, b) => b.active - a.active)[0];
  const wanted = picked.agent ?? (shown && shown.project === project?.id ? shown.agent : undefined);
  const found = wanted ? agents.find((a) => a.name === wanted) : usable.find((a) => a.name === last?.agent) ?? usable.find((a) => a.signed_in) ?? usable[0] ?? agents[0];
  // (the live list names an agy model once, with its efforts: a full id from a thread or from before is split)
  const models = (found?.models ?? []) as readonly Named[];
  const named = models.find((m) => m.id === picked.model);
  const split = named ? undefined : splitOf(found?.name, models, picked.model ?? "");
  // (an effort it doesn't have is not the model it was)
  const its = named ?? (split?.model.efforts?.includes(split.effort) ? split.model : undefined);
  const model = its && whyNot({ usable: true, ...its }, new Date()) === undefined ? its.id : "";
  const agent = found && { ...found, efforts: (model !== "" && its?.efforts) || found.efforts };
  const asked = picked.effort || (model !== "" ? split?.effort : "") || "";
  // (agy wants one named with a model, else the start is refused: the thread's own, else the model's usual)
  const usual = agent?.name === "agy" && model !== "" ? (its?.effort ?? agent.efforts[0] ?? "") : "";
  const effort = agent?.efforts.includes(asked) ? asked : usual;
  const worktree = picked.worktree || undefined;
  const listedWorktree = project?.worktrees.find((w) => worktree !== undefined && w.name === worktree);
  return {
    machine: here?.name ?? "", projects, agents, missing: (here?.agents ?? []).filter((a) => !a.installed).map((a) => a.name),
    ...(project && { project }), ...(agent && { agent }), ...(wanted && !agent && { gone: wanted }),
    model, effort,
    ...(listedWorktree ? { where: listedWorktree.name } : picked.own === false && { where: "" }),
    ...(worktree && !listedWorktree && { missingWorktree: worktree }),
  };
}

/** What is said of a picked model that was let go. */
export function lost(picked: string | undefined, { agent, model }: Chosen, now: Date): string | undefined {
  if (!picked || !agent || model === picked) return undefined;
  const its = agent.models.find((m) => m.id === picked);
  const why = (its && whyNot({ usable: true, ...its }, now)) ?? "it isn’t offered any more";
  return `${its?.label || picked} can’t be chosen now: ${why}. It starts with ${agent.name}’s own model.`;
}
