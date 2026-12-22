// What mallee keeps of the words of one thread, by the rules `kept`, `draft`, `queue` and `say` have in wire.ts: for the
// made-up shop, and for tests of the page.
import type { Calls, Sent as Said, Waiting } from "./wire.ts";

type Refused = { error: string; code: "changed" };
type Says = Extract<Calls["say"]["params"], { text: string }>;

export class Keeps {
  draft = "";
  queue: Waiting[] = [];
  sent: Said[] = [];
  /** Keys that were taken, or will never be. */
  private past = new Set<string>();
  private none = new Set<string>();
  private n = 0;

  /** A window has it anew: what one before still had on its way comes too late. */
  opened(): void {
    this.n = 0;
  }

  kept(mine: readonly string[] = []): Calls["kept"]["result"] {
    const never = mine.filter((k) => !this.past.has(k));
    for (const k of never) this.none.add(k);
    return { draft: this.draft, queue: [...this.queue], sent: [...this.sent], ...(never.length > 0 && { never }) };
  }

  save({ text, done = [], unqueue = [], left = [], anyway, n = 0 }: Calls["draft"]["params"]): true | Refused {
    if (n < this.n || unqueue.some((id) => !this.queue.some((w) => w.id === id && (anyway || !w.maybe)))) return { error: "It doesn’t wait any more.", code: "changed" };
    this.n = n;
    const lost = left.filter((l) => !this.past.has(l.key));
    for (const { key } of lost) this.none.add(key);
    this.draft = [...lost.map((l) => l.text), text].filter((t) => t !== "").join("\n\n");
    this.queue = this.queue.filter((w) => !unqueue.includes(w.id));
    this.sent = this.sent.filter((s) => !done.includes(s.key));
    return true;
  }

  /** What is left in the box; one that was overtaken, or doesn't know, leaves it as it is. */
  private left(draft: string | undefined, n: number): void {
    if (n < this.n) return;
    this.n = n;
    if (draft !== undefined) this.draft = draft;
  }

  wait({ text, draft, n = 0 }: Calls["queue"]["params"], id: string): { id: string } | Refused {
    if (this.none.has(id)) return { error: "Its window is gone.", code: "changed" };
    this.past.add(id);
    this.queue = [...this.queue, { id, text }];
    this.left(draft, n);
    return { id };
  }

  /** Before anything is typed. */
  say({ text, draft, seen = 0, done = [], n = 0 }: Says, key: string): true | Refused {
    if (this.none.has(key)) return { error: "Its window is gone.", code: "changed" };
    this.past.add(key);
    this.sent = [...this.sent.filter((s) => !done.includes(s.key)), { key, text, seen }];
    this.left(draft ?? (this.draft.trim() === text.trim() ? "" : undefined), n);
    return true;
  }

  told(key: string, more: Partial<Said>): void {
    this.sent = this.sent.map((s) => (s.key === key ? { ...s, ...more } : s));
  }
}
