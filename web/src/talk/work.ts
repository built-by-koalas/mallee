// Words first: all the agent did between two of its words is one line that opens. D of 0.6.0.
import { fileOf, summary, type Block, type Summary } from "../words.ts";

const WORK = new Set(["tools", "edit", "command", "thought"]);

/** Each run of work as one block; `of` holds what it was, drawn when it is opened. A plan stands by itself. */
export function gathered(all: readonly Block[]): Block[] {
  const out: Block[] = [];
  // (added to in place: a copy at each step would be slow over thousands of them)
  let run: { turns: Block["turns"][number][]; of: Block[] } | undefined;
  for (const block of all) {
    if (!WORK.has(block.kind) || block.turns[0]?.plan) { out.push(block); run = undefined; continue; }
    if (!run) out.push({ id: block.id, kind: "work", ...(run = { turns: [], of: [] }) });
    run.of.push(block);
    for (const turn of block.turns) run.turns.push(turn);
  }
  return out;
}

/** "Worked 4 min · 2 files". Minutes only where the turns carry times; never that tests passed: mallee doesn't know it. */
export function line(block: Block, folder: string): Summary {
  const { turns } = block;
  const said = summary(turns, folder);
  const changed = new Set(block.of?.filter((b) => b.kind === "edit").flatMap((b) => b.turns.map((t) => fileOf(t, folder))));
  const first = Date.parse(turns[0]?.at ?? ""), last = turns.at(-1);
  const minutes = Math.floor((Date.parse(last?.at ?? "") + (last?.took ?? 0) - first) / 60_000);
  if (turns.length === 1 && changed.size === 0) return said;
  const parts = [minutes > 0 ? `Worked ${minutes} min` : "Worked"];
  if (changed.size > 0) parts.push(`${changed.size} ${changed.size === 1 ? "file" : "files"}`);
  else parts.push(`${turns.length} steps`);
  return { parts: [{ text: parts.join(" · "), name: false }], failed: said.failed };
}
