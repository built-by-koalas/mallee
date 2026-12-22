// Pure helpers and folder-chooser / new-thread state for the first-start pages.
import type { Agent, AgentName, Code, Folder, FolderId, ThreadId } from "../wire.ts";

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
  // Unknown sign-in stays usable so we never block someone needlessly.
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

/** B1: prefer an agent known to be signed in, then unknown (e.g. claude on Mac), then any installed. */
export function pickDefaultAgent(agents: readonly Agent[]): Agent | undefined {
  const installed = agents.filter((a) => a.installed);
  return (
    installed.find((a) => a.signed_in === true) ??
    installed.find((a) => a.signed_in !== false) ??
    installed[0] ??
    agents[0]
  );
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
  /** Whether at least one folder listing has succeeded for this dialog session. */
  loaded: boolean;
  /** Which folder id is shown (`undefined` = home). */
  currentId?: FolderId;
  /** Which folder id we are trying to load right now, if retrying. */
  requestedId?: FolderId;
  path: string;
  parentId?: FolderId;
  folders: Folder[];
  selected?: Folder;
  loading: boolean;
  /** Error from `ask("folders", …)`. Disables `Use` because the listing isn't trusted. */
  listError?: string;
  /** Error from `ask("add", …)`. Keeps `Try again` enabled unless the folder itself is closed. */
  addError?: string;
  addUncertain: boolean;
  adding: boolean;
  /** Increments on each successful load so focus can move cleanly. */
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

/* New thread helpers (A1-A4, B1, B2) */

export type WorkPlace = "own" | "in";

export interface StartRequest {
  machine: string;
  project?: string;
  where: WorkPlace;
  agent: AgentName;
  /** "" lets the agent's own settings decide (A4). */
  model: string;
  /** "" lets the agent's own settings decide (A4). */
  effort: string;
  text: string;
  /** Fresh idempotency key per new request; reused verbatim on retry/check (A1, A2). */
  key: string;
}

export type StartResult =
  | { ok: true; thread: ThreadId }
  | { ok: false; error: string; code?: Code };

export interface PendingStart {
  req: StartRequest;
  inFlight: boolean;
  error?: string;
  uncertain: boolean;
  code?: Code;
}

/** A1: stable map key per destination so leaving `/new` and coming back preserves the pending start. */
export function startPlaceKey(machine: string, projectId: string | undefined, project: string): string {
  return JSON.stringify([machine, projectId ?? project]);
}

/** A4: build a new StartRequest leaving model and effort empty so the agent's own settings decide. */
export function buildStartRequest(args: {
  machine: string;
  projectId?: string;
  where: WorkPlace;
  agent: AgentName;
  text: string;
  key: string;
}): StartRequest {
  return {
    machine: args.machine,
    ...(args.projectId !== undefined && { project: args.projectId }),
    where: args.where,
    agent: args.agent,
    model: "",
    effort: "",
    text: args.text,
    key: args.key,
  };
}

/** A1 & A2: choose which request to send — always reuse the stored request verbatim for the same text/choice. */
export function requestForSubmit(
  pending: PendingStart | undefined,
  draft: string,
  agent: AgentName,
  where: WorkPlace,
  machine: string,
  projectId: string | undefined,
  newKey: () => string,
): StartRequest {
  const trimmed = draft.trim();
  if (pending !== undefined && pending.req.text === trimmed && pending.req.agent === agent && pending.req.where === where) {
    return pending.req;
  }
  return buildStartRequest({
    machine,
    ...(projectId !== undefined && { project: projectId }),
    where,
    agent,
    text: trimmed,
    key: newKey(),
  });
}

/** A3: only clear the draft when it still holds the exact words that were started. */
export function shouldClearDraft(currentDraft: string, sentText: string): boolean {
  return currentDraft.trim() === sentText;
}

/** B2: never combine "did not start" with "may have started" in one line. */
export function isUncertainStart(error: string, code?: Code): boolean {
  return code === "maybe" || /may have started/i.test(error);
}

export function startErrorText(agent: AgentName, error: string, code?: Code): { text: string; uncertain: boolean } {
  if (isUncertainStart(error, code)) {
    return {
      text: `${agent} may or may not have started. Check the list before you try again.`,
      uncertain: true,
    };
  }
  if (code === "stream") {
    return {
      text: "Not connected. Your words are kept.",
      uncertain: false,
    };
  }
  return {
    text: error ? `${agent} did not start. Your words are kept. (${error})` : `${agent} did not start. Your words are kept.`,
    uncertain: false,
  };
}

/** Makes a short opaque idempotency key (8..64 letters, digits or "-"). */
export function makeStartKey(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return `st-${crypto.randomUUID()}`;
  }
  const time = Date.now().toString(36);
  const rand = Math.random().toString(36).slice(2, 12);
  return `st-${time}-${rand}`;
}

export const STARTER_IDEAS: readonly string[] = [
  "Explain to me what is in this folder",
  "Find something that doesn’t work, and tell me before you change it",
  "Start it, so I can look at it",
];
