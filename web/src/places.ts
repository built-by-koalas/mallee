// Where a new thread starts, of all that mallee offers: what was picked, else what fits best.
import type { Agent, Places, Row } from "./wire.ts";

export interface Where {
  project: string;
  agent: string;
  model: string;
  effort: string;
  /** In a copy of its own, not in the folder itself. */
  own: boolean;
}

type Machine = Places["machines"][number];

export interface Chosen {
  machine: string;
  projects: Machine["projects"];
  /** Those that are there. */
  agents: Agent[];
  missing: string[];
  project?: Machine["projects"][number];
  agent?: Agent;
  model: string;
  effort: string;
  /** Missing: a copy of its own. "": the folder itself. */
  where?: "";
}

/** The one an address names: by its id, as for one that was just added, or by its name. Two can have one name. */
const called = (projects: Machine["projects"], name: string | undefined): Machine["projects"][number] | undefined =>
  projects.find((p) => p.id === name) ?? projects.find((p) => p.name === name);

/** Whether a start nobody knows of was in the project this address names, or it names none. */
export function repeats(told: Places, host: string | undefined, name: string | undefined, project: string | undefined): boolean {
  const { projects } = places(told, host, undefined, [], {});
  const its = projects.find((p) => p.id === project);
  return its !== undefined && (name === undefined || called(projects, name) === its);
}

export function places(told: Places, host: string | undefined, name: string | undefined, rows: readonly Row[], picked: Partial<Where>): Chosen {
  // (only this computer: another one is refused)
  const here = told.machines.find((m) => m.name === host) ?? told.machines[0];
  const projects = here?.projects ?? [];
  const agents = (here?.agents ?? []).filter((a) => a.installed);
  // (where it isn't known whether somebody is signed in, it can be tried)
  const usable = agents.filter((a) => a.signed_in !== false);
  const project = projects.find((p) => p.id === picked.project) ?? called(projects, name) ?? (name === undefined ? projects[0] : undefined);
  // (one asked for that isn't there is none: the words must not go to work in another folder)
  // The agent that was started last in this project, by the person: a helper's was somebody else's choice.
  const last = rows.filter((r) => r.project === project?.name && r.parent === undefined && !r.koala).toSorted((a, b) => b.active - a.active)[0];
  const agent = agents.find((a) => a.name === picked.agent) ?? usable.find((a) => a.name === last?.agent) ?? usable.find((a) => a.signed_in) ?? usable[0] ?? agents[0];
  return {
    machine: here?.name ?? "", projects, agents, missing: (here?.agents ?? []).filter((a) => !a.installed).map((a) => a.name),
    ...(project && { project }), ...(agent && { agent }),
    model: agent?.models.some((m) => m.id === picked.model) ? (picked.model ?? "") : "",
    effort: agent?.efforts.includes(picked.effort ?? "") ? (picked.effort ?? "") : "",
    ...(picked.own === false && { where: "" as const }),
  };
}
