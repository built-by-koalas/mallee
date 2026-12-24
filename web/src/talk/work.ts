// In earlier turns all the agent did between two of its words is one line that opens. The turn at work and the one before
// it stay as they are (BUILD-D2.md).
import type { Block } from "../words.ts";

const WORK = new Set(["tools", "edit", "command", "thought"]);

/** How many of the person's turns stay open, the last ones. Also at rest: nothing folds as the agent ends. */
const OPEN = 2;

/** Each earlier run of work as one block; `of` holds what it was, drawn when it is opened. A plan stands by itself. */
export function gathered(all: readonly Block[]): Block[] {
  const out: Block[] = [];
  // (added to in place: a copy at each step would be slow over thousands of them)
  let run: { turns: Block["turns"][number][]; of: Block[] } | undefined;
  let from = all.length, turns = 0;
  while (from > 0 && turns < OPEN) if (all[--from]?.kind === "person") turns++;
  if (turns < OPEN) from = 0;
  for (const [i, block] of all.entries()) {
    if (i >= from || !WORK.has(block.kind) || block.turns[0]?.plan) { out.push(block); run = undefined; continue; }
    if (!run) out.push({ id: block.id, kind: "work", ...(run = { turns: [], of: [] }) });
    run.of.push(block);
    for (const turn of block.turns) run.turns.push(turn);
  }
  return out;
}
