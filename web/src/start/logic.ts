// Pure helpers and state for the first-start page, folder chooser, and new-thread page.
import type { Agent, AgentName, Code, Folder, FolderId, Places } from "../wire.ts";
import type { Start } from "../desk.ts";

export interface AgentMeta {
  by: string;
  site?: string;
}

/** Hardcoded info and safe https links for known agents; never trusts server URLs. */
const KNOWN_AGENTS: Record<string, AgentMeta> = {
  claude: { by: "Claude Code, from Anthropic", site: "https://claude.com/claude-code" },
  codex: { by: "Codex, from OpenAI", site: "https://openai.com/codex" },
  agy: { by: "Antigravity, from Google", site: "https://antigravity.google" },
  grok: { by: "Grok, from xAI" },
  opencode: { by: "OpenCode" },
  pi: { by: "Pi" },
};

/** Agents shown on the "no agent installed" page when the server sends an empty list. */
export const DEFAULT_AGENT_NAMES: readonly AgentName[] = ["claude", "codex", "agy"];

export function agentMeta(name: AgentName): AgentMeta {
  return KNOWN_AGENTS[name] ?? { by: name };
}

/** Plain English list: "claude", "claude and codex", "claude, codex and agy". */
export function joinList(items: readonly string[]): string {
  if (items.length <= 1) return items[0] ?? "";
  if (items.length === 2) return `${items[0]} and ${items[1]}`;
  return `${items.slice(0, -1).join(", ")} and ${items.at(-1)}`;
}

export interface StartSummary {
  kind: "loading" | "noagent" | "signin" | "ready";
  readyAgents: Agent[];
  /** When `kind === "signin"`, the installed agent to help sign into first. */
  signInAgent?: Agent;
}

/** Decides which step-1 state the first-start page should show. */
export function summarizeStart(agents: readonly Agent[] | undefined): StartSummary {
  if (agents === undefined) {
    return { kind: "loading", readyAgents: [] };
  }
  const installed = agents.filter((a) => a.installed);
  if (installed.length === 0) {
    return { kind: "noagent", readyAgents: [] };
  }
  // Unknown sign-in stays usable so we never block someone needlessly (e.g. claude on Mac).
  const ready = installed.filter((a) => a.signed_in !== false);
  if (ready.length === 0) {
    const signInAgent = installed.find((a) => a.name === "claude") ?? installed[0];
    return {
      kind: "signin",
      readyAgents: [],
      ...(signInAgent !== undefined && { signInAgent }),
    };
  }
  return { kind: "ready", readyAgents: ready };
}

export function formatReadyHeading(ready: readonly Agent[]): string {
  if (ready.length === 0) return "";
  const names = joinList(ready.map((a) => a.name));
  return `${names} ${ready.length === 1 ? "is" : "are"} ready`;
}

/** C2: singular and plural grammar for agents not yet installed. */
export function formatMissingNote(missing: readonly Agent[]): string {
  if (missing.length === 0) return "";
  const names = joinList(missing.map((a) => a.name));
  return missing.length === 1
    ? `${names} works too, once it’s on this computer.`
    : `${names} work too, once they’re on this computer.`;
}

/** Agents to list when none are installed. */
export function installChoices(agents: readonly Agent[] | undefined): AgentName[] {
  const fromServer = (agents ?? []).map((a) => a.name);
  if (fromServer.length > 0) return fromServer;
  return [...DEFAULT_AGENT_NAMES];
}

/** Display-only label for an agent's current model. Never sent as an override when starting. */
export function modelLabel(agent: Agent): string {
  if (!agent.model) return "";
  const match = agent.models.find((m) => m.id === agent.model);
  return match?.label || agent.model;
}

/** Host OS from the server when given; otherwise a gentle browser fallback. */
export function resolveOs(os: "mac" | "linux" | undefined): "mac" | "linux" {
  if (os !== undefined) return os;
  if (typeof navigator !== "undefined" && /Mac|iPhone|iPad/i.test(navigator.userAgent)) return "mac";
  return "linux";
}

export function terminalSteps(os: "mac" | "linux"): { lead: string; app: string; detail: string } {
  if (os === "mac") {
    return {
      lead: "Open the app called ",
      app: "Terminal",
      detail: "Press ⌘ and Space, type “Terminal”, press Return.",
    };
  }
  return {
    lead: "Open a ",
    app: "terminal",
    detail: "Use the terminal app on this computer.",
  };
}

/** Last readable folder name from the server's display path. Never sent back to the server. */
export function lastNameOf(path: string): string {
  const parts = path.split(/[\\/]+/).map((p) => p.trim()).filter(Boolean);
  return parts.at(-1) ?? path.trim();
}

export function footerLabel(path: string, selected: Folder | undefined): string {
  if (selected) return path ? `${path} / ${selected.name}` : selected.name;
  return path;
}

export function addErrorText(error: string, code?: Code): string {
  if (code === "maybe") {
    return "This folder may or may not have been added. Check your projects before you try again.";
  }
  if (code === "stream") {
    return "Connection lost while adding this folder. Nothing was changed.";
  }
  return error;
}

export interface FolderState {
  loaded: boolean;
  currentId?: FolderId;
  requestedId?: FolderId;
  path: string;
  parentId?: FolderId;
  folders: Folder[];
  selected?: Folder;
  loading: boolean;
  listError?: string;
  addError?: string;
  addUncertain: boolean;
  adding: boolean;
  loads: number;
}

export const INITIAL_FOLDER_STATE: FolderState = {
  loaded: false,
  path: "",
  folders: [],
  loading: false,
  addUncertain: false,
  adding: false,
  loads: 0,
};

export type FolderEvent =
  | { type: "load_start"; folderId?: FolderId }
  | { type: "load_ok"; folderId?: FolderId; path: string; up?: FolderId; folders: Folder[] }
  | { type: "load_err"; error: string }
  | { type: "pick"; folder: Folder }
  | { type: "add_start" }
  | { type: "add_err"; error: string; code?: Code }
  | { type: "add_reset" };

export function reduceFolder(state: FolderState, event: FolderEvent): FolderState {
  switch (event.type) {
    case "load_start": {
      const { listError: _, addError: __, selected: ___, requestedId: ____, ...rest } = state;
      return {
        ...rest,
        ...(event.folderId !== undefined && { requestedId: event.folderId }),
        loading: true,
        addUncertain: false,
      };
    }
    case "load_ok": {
      const { listError: _, addError: __, selected: ___, currentId: ____, parentId: _____, ...rest } = state;
      return {
        ...rest,
        loaded: true,
        ...(event.folderId !== undefined && { currentId: event.folderId }),
        ...(event.up !== undefined && { parentId: event.up }),
        path: event.path,
        folders: event.folders,
        loading: false,
        addUncertain: false,
        loads: state.loads + 1,
      };
    }
    case "load_err": {
      const { selected: _, ...rest } = state;
      return {
        ...rest,
        loading: false,
        listError: event.error,
      };
    }
    case "pick": {
      const changed = event.folder.id !== state.selected?.id;
      if (!changed) return state;
      const { addError: _, ...rest } = state;
      return {
        ...rest,
        selected: event.folder,
        addUncertain: false,
      };
    }
    case "add_start": {
      const { addError: _, ...rest } = state;
      return { ...rest, adding: true, addUncertain: false };
    }
    case "add_err":
      return {
        ...state,
        adding: false,
        addError: addErrorText(event.error, event.code),
        addUncertain: event.code === "maybe",
      };
    case "add_reset":
      return { ...state, adding: false };
  }
}

export function targetFolderId(state: FolderState): FolderId | undefined {
  return state.selected?.id ?? state.currentId;
}

export function targetFolderName(state: FolderState): string {
  return state.selected?.name ?? lastNameOf(state.path);
}

export function canUseFolder(state: FolderState, up: boolean): boolean {
  if (!up || state.loading || state.adding) return false;
  if (state.listError !== undefined) return false;
  if (state.selected?.closed !== undefined) return false;
  return targetFolderId(state) !== undefined;
}

export function folderUseLabel(state: FolderState): string {
  if (state.adding) return "Adding…";
  if (state.addError !== undefined && state.selected?.closed === undefined) {
    return state.addUncertain ? "Check again" : "Try again";
  }
  const name = targetFolderName(state);
  return name ? `Use “${name}”` : "Use this folder";
}

/* New thread helpers (aligned with desk.ts + READ-3 A4, A6, B1, B2, B7, C2) */

export interface NewChoice {
  project: string;
  agent: string;
  model: string;
  effort: string;
  /** True: own copy (worktree omitted). False: in the folder itself (worktree: ""). */
  own: boolean;
}

export type Machine = Places["machines"][number];
export type PlaceProject = Machine["projects"][number];

export interface ResolvedPlace {
  machine: string;
  projects: PlaceProject[];
  agents: Agent[];
  missingAgents: Agent[];
  project?: PlaceProject;
  agent?: Agent;
  /** "" means the agent's own default model (A4). */
  model: string;
  /** "" means the agent's own default effort (A4). */
  effort: string;
  /** Missing: own copy. "": in the folder itself. */
  worktree?: "";
}

/** B7: preserve the exact Start choices after `maybe`. */
export function choiceFromStart(s: Start): NewChoice {
  return {
    project: s.project ?? "",
    agent: s.agent,
    model: s.model,
    effort: s.effort,
    own: s.worktree === undefined,
  };
}

/** Resolves machine, project, agent, model, effort and worktree from `places`.
 *  - A6: when `requestedProject` is named and isn't in `places`, leaves `project` undefined (never picks another folder).
 *  - B1: prefers signed-in agents, then unknown sign-in (e.g. claude on Mac), then the project's last-used agent, then first installed.
 *  - A4: leaves `model` and `effort` as "" unless explicitly chosen so the agent's own settings decide. */
export function resolvePlace(
  told: Places,
  host: string | undefined,
  requestedProject: string | undefined,
  rows: readonly { project: string; parent?: string; koala: boolean; agent: string; active: number }[],
  picked: Partial<NewChoice>,
): ResolvedPlace {
  const here = told.machines.find((m) => m.name === host) ?? told.machines[0];
  const projects = here?.projects ?? [];
  const allAgents = here?.agents ?? [];
  const agents = allAgents.filter((a) => a.installed);
  const missingAgents = allAgents.filter((a) => !a.installed);

  const project =
    projects.find((p) => p.id === picked.project) ??
    (requestedProject !== undefined ? projects.find((p) => p.name === requestedProject) : projects[0]);

  const last = rows
    .filter((r) => r.project === project?.name && r.parent === undefined && !r.koala)
    .toSorted((a, b) => b.active - a.active)[0];
  const lastAgent = last !== undefined ? agents.find((a) => a.name === last.agent) : undefined;
  const usable = agents.filter((a) => a.signed_in !== false);

  const agent =
    agents.find((a) => a.name === picked.agent) ??
    (lastAgent !== undefined && lastAgent.signed_in !== false ? lastAgent : undefined) ??
    usable.find((a) => a.signed_in === true) ??
    usable[0] ??
    agents[0];

  return {
    machine: here?.name ?? "",
    projects,
    agents,
    missingAgents,
    ...(project !== undefined && { project }),
    ...(agent !== undefined && { agent }),
    model: agent?.models.some((m) => m.id === picked.model) ? (picked.model ?? "") : "",
    effort: agent?.efforts.includes(picked.effort ?? "") ? (picked.effort ?? "") : "",
    ...(picked.own === false && { worktree: "" as const }),
  };
}

/** B2: plain message for a failed or uncertain start; never mixes "did not start" with "may have started". */
export function beginErrorText(begin: { at: "failed" | "maybe"; error: string }): string {
  if (begin.at === "maybe" || /may have started/i.test(begin.error)) {
    return "Nobody knows yet whether it began. Press Start again: mallee begins the same one only once.";
  }
  return begin.error ? `It did not start. Your words are kept. (${begin.error})` : "It did not start. Your words are kept.";
}

export const STARTER_IDEAS: readonly string[] = [
  "Explain to me what is in this folder",
  "Find something that doesn’t work, and tell me before you change it",
  "Start it, so I can look at it",
];
