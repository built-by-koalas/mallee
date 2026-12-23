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
  const parts = listed(answer, options);
  return parts ? { picked: parts } : { picked: [], own: answer };
}

/** "A, B" as the options it is made of, which can have commas of their own. */
function listed(answer: string, options: readonly string[]): string[] | undefined {
  for (const o of options) {
    if (o === "") continue;
    if (answer === o) return [o];
    const rest = answer.startsWith(`${o},`) ? listed(answer.slice(o.length + 1).trimStart(), options.filter((other) => other !== o)) : undefined;
    if (rest) return [o, ...rest];
  }
  return undefined;
}
