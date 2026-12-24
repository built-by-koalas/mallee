// What an agent's mode lets it do without asking. The words of the terminal app (crates/driver/src/live.rs).
import type { AgentName, ModeOf } from "./wire.ts";

/** Those that act before they ask. A mode with a name nobody here knows is said as it is. */
const FREE: Record<string, string> = {
  auto: "edits and safe commands go ahead",
  build: "makes changes without asking",
  "accept edits": "edits go ahead, commands ask",
  "auto-review": "asks only about what is risky",
  "always-approve": "everything goes ahead",
};

export function modeOf(agent: AgentName, mode: string): { name: string; free?: string } | undefined {
  // pi has none, and never asks: what it calls its mode is how long it thinks.
  if (agent === "pi") return { name: "never asks", free: "everything goes ahead" };
  if (mode === "") return undefined;
  const free = FREE[mode] ?? (/bypass|yolo|full.access|don.?t.ask/i.test(mode) ? "everything goes ahead" : undefined);
  return { name: mode, ...(free !== undefined && { free }) };
}

/** Its name as it stands on a button. */
export const titled = (mode: string): string => mode.charAt(0).toUpperCase() + mode.slice(1);

/** Whether commands go ahead in it as well, not edits alone. */
export const freest = (m: ModeOf): boolean => m.free && m.id !== "accept edits";

const rank = (m: ModeOf): number => (m.id === "plan" ? 0 : !m.free ? 1 : !freest(m) ? 2 : modeOf("claude", m.id)?.free !== "everything goes ahead" ? 3 : 4);

/** The one that changes nothing first, and those that do the most unasked last. */
export const ranked = (modes: readonly ModeOf[]): ModeOf[] => modes.toSorted((a, b) => rank(a) - rank(b));

/** What opencode's "ask" covers, in the page's words; grok is never said to ask first. */
export const askHint = (agent: AgentName, may: string | undefined): string | undefined =>
  may !== "ask" ? undefined : agent === "opencode" ? "Asks before commands and edits" : agent === "grok" ? "grok decides by its own settings what it asks" : undefined;

/** Whether it needs a yes of its own: it lets more go ahead unasked than the one it is in. Where nobody can tell, it does. */
export function loosens(modes: readonly ModeOf[], from: string, to: ModeOf): boolean {
  // grok's "default" asks what its own settings say: more may go ahead there than what was reviewed (ids of grok's alone)
  if (from === "auto-review" && to.id === "default") return true;
  const was = modes.find((m) => m.id === from);
  return to.free && (!was || rank(to) >= rank(was));
}

/** What that yes is to. */
export const allows = (m: ModeOf): string => `${m.id === "accept edits" ? "edits go ahead without asking" : m.does}.`;

/** What is to be said where it is in another mode after than the one that was chosen. */
export function strayed(agent: AgentName, modes: readonly ModeOf[], to: string, is: string): string | undefined {
  if (is === to) return undefined;
  const known = modes.find((m) => m.id === is);
  const free = known ? (known.free ? known.does : undefined) : modeOf(agent, is)?.free;
  return `${agent} is in ${titled(is)} now, not in ${titled(to)}${free === undefined ? "" : `: ${free}`}.`;
}
