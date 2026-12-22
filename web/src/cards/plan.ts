// The plan an agent's approval is about, and what became of one.
import { signs } from "../question.ts";
import type { Calls, Question, Told, Turn } from "../wire.ts";

/** The text of the plan this question asks about, for an approval: each character that can't be seen has its sign. Missing
 *  where mallee gives the plan in another version, or none: then nobody can have read what would be approved. */
export function planFor(q: Question, told: Told<"plan">): string | undefined {
  if (q.plan !== true || q.plan_version === undefined || "error" in told) return undefined;
  const { version, started, markdown } = told.result;
  if (version !== q.plan_version || started || markdown.trim() === "") return undefined;
  return signs(markdown).map((p) => ("sign" in p ? `‹${p.sign}›` : p.text)).join("");
}

export type Given = Calls["plan"]["result"];

/** claude gives its plan in a call, whose result is the person's word. In a reply (codex) the words after it say it. */
export function became(turn: Turn): "approved" | "not approved" | undefined {
  if (turn.name !== "ExitPlanMode" || turn.status === "" || turn.status === "running") return undefined;
  return turn.status === "ok" ? "approved" : "not approved";
}
