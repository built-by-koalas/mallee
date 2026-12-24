// Folding a part of the document: what stands under a message of yours, up to your next (CANVAS-2 12).
import type { Block } from "../words.ts";

/** The blocks that a folded part hides. Your messages and the lines between turns stay. */
export function folded(all: readonly Block[], shut: ReadonlySet<string>): Set<string> {
  const hidden = new Set<string>();
  let inside = false;
  for (const b of all) {
    if (b.kind === "person") inside = shut.has(b.id);
    else if (inside && b.kind !== "marker") hidden.add(b.id);
  }
  return hidden;
}
