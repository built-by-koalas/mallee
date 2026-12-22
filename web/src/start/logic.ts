// Pure helpers for the first-start page and folder chooser.
import type { Agent, AgentName, Folder, FolderId } from "../wire.ts";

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

export function targetFolderId(currentId: FolderId | undefined, selected: Folder | undefined): FolderId | undefined {
  return selected?.id ?? currentId;
}

export function targetFolderName(path: string, selected: Folder | undefined): string {
  return selected?.name ?? lastNameOf(path);
}

export function canUseFolder(
  currentId: FolderId | undefined,
  selected: Folder | undefined,
  error: string | undefined,
  blocked: boolean,
): boolean {
  if (blocked || error !== undefined) return false;
  if (selected?.closed !== undefined) return false;
  return targetFolderId(currentId, selected) !== undefined;
}
