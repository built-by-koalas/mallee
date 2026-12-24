import type { Calls } from "../wire.ts";

type Told = Calls["picture"]["result"];

/** What a side's answer is held by: the same while its bytes are. `was` and `blob`: git's ids of the old side and of
 *  the new one. A deleted file has no new one and changes no more; where the server says neither, `mark` stands for it. */
export function keyOf(of: { thread: string; path: string; before: boolean; blob: string | undefined; was?: string | undefined; deleted: boolean; mark: string }): string {
  return [of.thread, of.before, of.path, (of.before ? of.was : of.blob) ?? (of.deleted ? "" : of.mark)].join("\0");
}

/** Answers kept so that a picture that comes into view again isn't asked for again: the latest used, up to `most` bytes. */
export function holder(most: number): { get: (key: string) => Told | undefined; put: (key: string, told: Told) => void } {
  const held = new Map<string, Told>();
  let bytes = 0;
  const weight = (told: Told): number => told.data?.length ?? 0;
  const drop = (key: string): Told | undefined => {
    const told = held.get(key);
    if (told) bytes -= weight(told);
    held.delete(key);
    return told;
  };
  const put = (key: string, told: Told): void => {
    drop(key);
    if (weight(told) > most) return;
    held.set(key, told);
    bytes += weight(told);
    for (const old of held.keys()) {
      if (bytes <= most) break;
      drop(old);
    }
  };
  // (got, it is the latest used)
  return { get: (key) => { const told = drop(key); if (told) put(key, told); return told; }, put };
}
