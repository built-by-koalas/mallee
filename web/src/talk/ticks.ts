// Canvas's marks at the right edge, one per message of the person's (CANVAS-2 4 and 7).

/** A message: where it stands among the thread's blocks, and its first words. */
export interface Mark { at: number; words: string }

/** At most `most` of them, spread evenly; the first and the last stay. */
export function thinned<T>(all: readonly T[], most: number): T[] {
  if (all.length <= most) return [...all];
  return Array.from({ length: most }, (_, i) => all[Math.round((i * (all.length - 1)) / (most - 1))]!);
}

/** The first words of a message, as a mark says them. */
export function firstWords(text: string): string {
  const line = text.trim().split("\n")[0] ?? "";
  return line.length <= 60 ? line : `${line.slice(0, 60).replace(/\s+\S*$/, "")}…`;
}
