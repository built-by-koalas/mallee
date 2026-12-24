// The line at the foot of a turn, as the terminal's (src/view.rs `close`): time · model · tokens · steps, each only where
// it is known. A turn still being written has none, or it would read as finished.
import type { Entry } from "../world.ts";

const ENDS = new Set(["asked", "switch", "command"]);
const TOLD = new Set(["said", "tool", "did", "thought", "question"]);
const STEP = new Set(["tool", "did", "sub"]);

const took = (secs: number): string => (secs < 60 ? `${secs}s` : `${Math.floor(secs / 60)}m ${secs % 60}s`);
const short = (n: number): string => (n < 1_000 ? `${n}` : n < 10_000 ? `${(n / 1e3).toFixed(1)}k` : n < 1_000_000 ? `${Math.floor(n / 1_000)}k` : `${(n / 1e6).toFixed(1)}M`);

/** "claude-opus-5-5" is "opus 5.5" (src/session.rs `model_name`). */
export function modelName(model: string): string {
  const parts = (model.split("/").at(-1) ?? model).replace(/^claude-/, "").split("-");
  let from = parts.length;
  while (from > 0 && /^\d+$/.test(parts[from - 1] ?? "")) from--;
  return from === parts.length || from === 0 ? parts.join("-") : `${parts.slice(0, from).join("-")} ${parts.slice(from).join(".")}`;
}

/** The foot of each finished turn, by the `n` of the last turn drawn in it. `busy`: the last one is being written. */
export function feet(entries: readonly Entry[], busy: boolean): Map<number, string> {
  const out = new Map<number, string>();
  let asked = NaN, at = NaN, time: number | undefined, model = "", steps = 0, last: number | undefined;
  let spent = new Map<string, number>();
  const close = (): void => {
    const secs = time ?? Math.floor((at - asked) / 1000);
    let tokens = 0;
    for (const n of spent.values()) tokens += n;
    const said = [secs > 0 && took(secs), model && modelName(model), tokens > 0 && `${short(tokens)} tokens`, steps > 0 && `${steps} step${steps === 1 ? "" : "s"}`].filter(Boolean).join("  ·  ");
    if (last !== undefined && said) out.set(last, said);
    at = NaN; time = undefined; model = ""; steps = 0; last = undefined; spent = new Map();
  };
  for (const { turn } of entries) {
    if (ENDS.has(turn.kind)) { close(); asked = Date.parse(turn.at); continue; }
    if (turn.kind === "took") {
      if (/^\d+$/.test(turn.text)) time = Math.floor(Number(turn.text) / 1000);
      continue;
    }
    if (turn.at) at = Date.parse(turn.at);
    if (STEP.has(turn.kind)) steps++;
    // (what claude says itself of an error names no model: <synthetic>)
    if (turn.usage && !turn.usage.model.startsWith("<")) {
      model = turn.usage.model;
      spent.set(turn.usage.message || `${turn.n}`, turn.usage.out);
    }
    if (TOLD.has(turn.kind)) last = turn.n;
  }
  if (!busy) close();
  return out;
}
