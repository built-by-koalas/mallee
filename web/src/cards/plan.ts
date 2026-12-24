// The plan an agent's approval is about, and what became of one.
import type { Calls, Question, Told, Turn } from "../wire.ts";

/** The text of the plan this question asks about, for an approval, as it came. Missing where mallee gives the plan in another version, or none: then nobody can have read what would be approved. */
export function planFor(q: Question, told: Told<"plan">): string | undefined {
  if (q.plan !== true || q.plan_version === undefined || "error" in told) return undefined;
  const { version, started, markdown } = told.result;
  if (version !== q.plan_version || started || markdown.trim() === "") return undefined;
  return markdown;
}

export type Given = Calls["plan"]["result"];

/** The block whose plan the question below shows whole, so that it isn't read twice. Another version's words stay. */
export function above(all: readonly { id: string; turns: readonly { plan?: string }[] }[], shown: string | undefined): string | undefined {
  if (shown === undefined) return undefined;
  return all.findLast((b) => b.turns[0]?.plan?.trim() === shown.trim())?.id;
}

/** Whether it can be started: not one that was, and none without words. */
export const waits = (given: Given): boolean => !given.started && given.markdown.trim() !== "";

/** claude gives its plan in a call, whose result is the person's word. In a reply (codex) the words after it say it. */
export function became(turn: Turn): "approved" | "not approved" | undefined {
  if (turn.name !== "ExitPlanMode" || turn.status === "" || turn.status === "running") return undefined;
  return turn.status === "ok" ? "approved" : "not approved";
}
