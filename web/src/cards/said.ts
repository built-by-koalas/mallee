// What was answered to a question, off its turn.
import type { Turn } from "../wire.ts";

export interface Said {
  picked: string[];
  /** In the person's own words. */
  own?: string;
}

export function saidTo(turn: Turn): Said | undefined {
  const { answer, asking, options } = turn;
  const picked = (asking?.picked ?? []).map((n) => options[n - 1]).filter((o) => o !== undefined);
  if (picked.length > 0 || asking?.own) return { picked, ...(asking?.own && { own: asking.own }) };
  if (!answer) return undefined;
  if (options.includes(answer)) return { picked: [answer] };
  const parts = answer.split(",").map((p) => p.trim());
  return parts.every((p) => options.includes(p)) ? { picked: parts } : { picked: [], own: answer };
}
