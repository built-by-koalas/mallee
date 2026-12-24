// All the agent did between two of its words as one line that opens.
// Chat: in earlier turns only; the turn at work and the one before it stay as they are (BUILD-D2.md).
// Canvas: everywhere, once something has followed (CANVAS-2.md 5).
import type { Block } from "../words.ts";

const WORK = new Set(["tools", "edit", "command", "thought"]);

/** How many of the person's turns stay open in Chat, the last ones. Also at rest: nothing folds as the agent ends. */
const OPEN = 2;

/** Canvas's rules from tui.toml, which win over the fold. */
export interface Rules { tools: "expanded" | "folded" | "hidden"; thoughts: "expanded" | "folded" | "hidden" }

/** Where the folding stops: before this block. */
function until(all: readonly Block[], canvas: Rules | undefined): number {
  // (what nothing has followed yet is what is being done: it stays as its cards until the agent's next words)
  if (canvas) return canvas.tools === "expanded" ? 0 : all.findLastIndex((b) => !WORK.has(b.kind)) + 1;
  let from = all.length, turns = 0;
  while (from > 0 && turns < OPEN) if (all[--from]?.kind === "person") turns++;
  return turns < OPEN ? 0 : from;
}

/** Each run of work as one block; `of` holds what it was, drawn when it is opened. A plan stands by itself. */
export function gathered(all: readonly Block[], canvas?: Rules): Block[] {
  const out: Block[] = [];
  // (added to in place: a copy at each step would be slow over thousands of them)
  let run: { turns: Block["turns"][number][]; of: Block[] } | undefined;
  const from = until(all, canvas);
  for (const [i, block] of all.entries()) {
    const thought = block.kind === "thought";
    // (a hidden thought is neither counted nor a break in the run)
    if (thought && canvas?.thoughts === "hidden") continue;
    const stays = i >= from || !WORK.has(block.kind) || block.turns[0]?.plan
      || (canvas !== undefined && ((thought && canvas.thoughts === "expanded") || block.turns.some((t) => t.status === "running")));
    if (stays) { out.push(block); run = undefined; continue; }
    if (!run) out.push({ id: block.id, kind: "work", ...(canvas && { flat: true }), ...(run = { turns: [], of: [] }) });
    run.of.push(block);
    for (const turn of block.turns) run.turns.push(turn);
  }
  return out;
}
