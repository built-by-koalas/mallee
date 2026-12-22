// What an agent's mode lets it do without asking. The words of the terminal app (crates/driver/src/live.rs).
import type { AgentName } from "./wire.ts";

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
