// Which plan an agent's approval is about, and what became of one.
import type { Turn } from "../wire.ts";
import type { Entry } from "../world.ts";

/** The plan that waits for the person's word: the last one given, not decided, and nothing said by the person since. Missing where
 *  that isn't sure. An approval of a plan that isn't shown would be one of something nobody read. */
export function planOf(entries: readonly Entry[] | undefined): string | undefined {
  const last = entries?.findLast((e) => !e.before && (Boolean(e.turn.plan) || (e.turn.kind === "asked" && !e.turn.text.startsWith("[mallee] "))));
  return last && last.turn.plan && became(last.turn) === undefined ? last.turn.plan : undefined;
}

/** claude gives its plan in a call, whose result is the person's word. In a reply (codex) the words after it say it. */
export function became(turn: Turn): "approved" | "not approved" | undefined {
  if (turn.name !== "ExitPlanMode" || turn.status === "" || turn.status === "running") return undefined;
  return turn.status === "ok" ? "approved" : "not approved";
}
