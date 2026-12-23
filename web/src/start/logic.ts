// Pure helpers and folder-chooser state for the first-start page.
import type { Agent, AgentName, Code, Folder, FolderId } from "../wire.ts";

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
  /** Where nobody surely signed in to any: the installed agent to help sign into first. */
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
  if (ready.some((a) => a.signed_in)) return { kind: "ready", readyAgents: ready };
  const signInAgent = installed.find((a) => a.name === "claude") ?? installed[0];
  return { kind: ready.length === 0 ? "signin" : "ready", readyAgents: ready.length === 0 ? [] : installed, ...(signInAgent !== undefined && { signInAgent }) };
}

export function formatReadyHeading(ready: readonly Agent[]): string {
  if (ready.length === 0) return "";
  // (ready is said only of those somebody surely signed in to)
  const sure = ready.filter((a) => a.signed_in);
  const some = sure.length > 0 ? sure : ready;
  return `${joinList(some.map((a) => a.name))} ${some.length === 1 ? "is" : "are"} ${sure.length > 0 ? "ready" : "on this computer"}`;
}

/** Of those where it isn't known whether somebody signed in. Undefined: there is none. */
export function unsureLine(ready: readonly Agent[]): string | undefined {
  const unsure = ready.filter((a) => !a.signed_in);
  if (unsure.length === 0) return undefined;
  const one = unsure.length === 1;
  const too = unsure.length < ready.length ? `${joinList(unsure.map((a) => a.name))} ${one ? "is" : "are"} on this computer too. ` : "";
  // (the steps stand below where nobody surely signed in to any)
  return `${too}If ${one ? "it" : "one of them"} asks you to sign in, do that in its own terminal${too === "" ? ":" : "."}`;
}

/** Agents to list when none are installed. */
export function installChoices(agents: readonly Agent[] | undefined): AgentName[] {
  const fromServer = (agents ?? []).map((a) => a.name);
  if (fromServer.length > 0) return fromServer;
  return [...DEFAULT_AGENT_NAMES];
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

/** Losing the connection mid-add is uncertain, just like `maybe`: never claim nothing changed. */
export function addErrorText(error: string, code?: Code): string {
  if (code === "maybe" || code === "stream") {
    return "This folder may or may not have been added. Check your projects before you try again.";
  }
  return error;
}

export function isUncertainAdd(code?: Code): boolean {
  return code === "maybe" || code === "stream";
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
  /** Set when mallee added an enclosing project different from the folder picked (e.g. `src` -> `/home/me/src/shop`). */
  addedProject?: { picked: string; id: string; name: string };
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
  | { type: "reset" }
  | { type: "load_start"; folderId?: FolderId }
  | { type: "load_ok"; folderId?: FolderId; path: string; up?: FolderId; folders: Folder[] }
  | { type: "load_err"; error: string }
  | { type: "pick"; folder: Folder }
  | { type: "add_start" }
  | { type: "add_err"; error: string; code?: Code }
  | { type: "add_other"; picked: string; id: string; name: string }
  | { type: "add_reset" };

export function reduceFolder(state: FolderState, event: FolderEvent): FolderState {
  switch (event.type) {
    case "reset":
      return INITIAL_FOLDER_STATE;
    case "load_start": {
      const { listError: _, addError: __, selected: ___, requestedId: ____, addedProject: _____, ...rest } = state;
      return {
        ...rest,
        ...(event.folderId !== undefined && { requestedId: event.folderId }),
        loading: true,
        addUncertain: false,
      };
    }
    case "load_ok": {
      const { listError: _, addError: __, selected: ___, currentId: ____, parentId: _____, addedProject: ______, ...rest } = state;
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
      const { addError: _, addedProject: __, ...rest } = state;
      return {
        ...rest,
        selected: event.folder,
        addUncertain: false,
      };
    }
    case "add_start": {
      const { addError: _, addedProject: __, ...rest } = state;
      return { ...rest, adding: true, addUncertain: false };
    }
    case "add_err":
      return {
        ...state,
        adding: false,
        addError: addErrorText(event.error, event.code),
        addUncertain: isUncertainAdd(event.code),
      };
    case "add_other":
      return {
        ...state,
        adding: false,
        addedProject: { picked: event.picked, id: event.id, name: event.name },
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
  if (state.addedProject !== undefined) return true;
  if (!up || state.loading || state.adding) return false;
  if (state.listError !== undefined) return false;
  if (state.selected?.closed !== undefined) return false;
  return targetFolderId(state) !== undefined;
}

/** Name the project only when we know it (a git repo root, or after `add` returned it). */
export function folderUseLabel(state: FolderState): string {
  if (state.addedProject !== undefined) return `Open “${state.addedProject.name}”`;
  if (state.adding) return "Adding…";
  if (state.addError !== undefined && state.selected?.closed === undefined) {
    return state.addUncertain ? "Check again" : "Try again";
  }
  if (state.selected?.git === true) return `Use “${state.selected.name}”`;
  return "Use this folder";
}
