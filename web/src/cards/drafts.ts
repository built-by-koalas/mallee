// What was picked and written for a question, by thread: it stays while the person looks at another thread, and an answer
// on its way finds its card there.
import type { ThreadId } from "../wire.ts";
import type { Draft } from "./answer.ts";

const all = new Map<ThreadId, Draft>();
const hear = new Set<() => void>();

export const draft = (thread: ThreadId): Draft | undefined => all.get(thread);

export function change(thread: ThreadId, to: (was: Draft | undefined) => Draft | undefined): void {
  const was = all.get(thread);
  const now = to(was);
  if (now === was) return;
  if (now) all.set(thread, now);
  else all.delete(thread);
  for (const h of hear) h();
}

export function listen(changed: () => void): () => void {
  hear.add(changed);
  return () => void hear.delete(changed);
}

/** Its agent named the conversation. */
export function moved(was: ThreadId, thread: ThreadId): void {
  const old = all.get(was);
  if (!old || was === thread) return;
  all.delete(was);
  if (!all.has(thread)) all.set(thread, old);
}

/** Wherever the answer with this key is by now. */
export function settle(key: string, to: (was: Draft) => Draft | undefined): void {
  for (const [thread, d] of all) if (d.flies?.key === key) change(thread, (was) => was && to(was));
}
