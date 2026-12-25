// What mallee keeps of the words of one thread, by the rules `kept`, `draft`, `queue` and `say` have in wire.ts: for the
// made-up shop, and for tests of the page.
import type { Added, Calls, Sent as Said, Waiting } from "./wire.ts";

type Refused = { error: string; code: "changed" };
type Says = Extract<Calls["say"]["params"], { text: string }>;

const holds = (text: string, words: string): boolean => words.trim() !== "" && `\n\n${text}\n\n`.includes(`\n\n${words}\n\n`);
const trimmed = (part: string): string => part.replace(/^\n+|\n+$/g, "");
/** What stands before and after these words, where they stand in one piece. */
function around(text: string, words: string, last = false): [before: string, after: string] | undefined {
  const all = `\n\n${text}\n\n`;
  const at = last ? all.lastIndexOf(`\n\n${words}\n\n`) : all.indexOf(`\n\n${words}\n\n`);
  return at < 0 ? undefined : [trimmed(all.slice(0, at)), trimmed(all.slice(at + words.length + 4))];
}

/** Where they stand there in one piece, the last time: gone. */
const without = (text: string, words: string): string => around(text, words, true)?.filter((p) => p !== "").join("\n\n") ?? text;

/** As `joined` in words.rs: what is in the box once a window has written `said` over one of `over`. */
export function joined(now: string, over: readonly string[], said: string): string {
  if (over.includes(now)) return said;
  if (holds(now, said)) return now;
  const own = over.filter((o) => holds(now, o)).reduce((a, b) => (b.length >= a.length ? b : a), "");
  const [before, after] = (own !== "" && around(now, own)) || [now, ""];
  const mine = said.split("\n\n").filter((p) => over.some((o) => holds(o, p)));
  const rest = (part: string): string => part.split("\n\n").filter((p) => {
    const at = mine.indexOf(p);
    if (at >= 0) mine.splice(at, 1);
    return at < 0;
  }).join("\n\n");
  return [rest(before), said, rest(after)].filter((p) => p.trim() !== "").join("\n\n");
}

export class Keeps {
  draft = "";
  queue: Waiting[] = [];
  sent: Said[] = [];
  files: Added[] = [];
  /** Keys that were taken, or will never be. */
  private past = new Set<string>();
  private none = new Set<string>();
  private n = 0;
  /** The words of each that ever waited; `back`: taken back, and not sent. */
  private left = new Map<string, { words: string; back: boolean }>();
  private mark: string | undefined;
  private times = 0;

  /** A window has it anew: what one before still had on its way comes too late. */
  opened(): void {
    this.n = 0;
  }

  kept(mine: readonly string[] = []): Calls["kept"]["result"] {
    for (const w of this.queue) if (!this.left.has(w.id)) this.left.set(w.id, { words: w.text, back: false }); // (put there by a test)
    const doubt = this.mark === undefined ? [] : mine.filter((k) => !this.past.has(k));
    const never = this.mark === undefined ? mine.filter((k) => !this.past.has(k)) : [];
    for (const k of never) this.none.add(k);
    return { draft: this.draft, queue: [...this.queue], sent: [...this.sent], ...(this.files.length > 0 && { files: [...this.files] }), ...(never.length > 0 && { never }), ...(doubt.length > 0 && { doubt }), ...(this.mark !== undefined && { lost: this.mark }) };
  }

  save({ text, files = [], done = [], unqueue = [], left = [], anyway, over, n = 0 }: Calls["draft"]["params"]): true | { draft: string } | Refused {
    if (n < this.n) return { error: "Something was written after this.", code: "changed" };
    this.n = n;
    const waits = (id: string): boolean => this.queue.some((w) => w.id === id && (anyway || !w.maybe));
    if (unqueue.some((id) => !waits(id) && (over === undefined || !this.left.has(id)))) return { error: "It doesn’t wait any more.", code: "changed" };
    const asked = text;
    for (const id of unqueue) {
      const { words, back } = this.left.get(id) ?? { words: "", back: false };
      if (waits(id)) this.left.set(id, { words, back: true });
      else if (!back || !holds(this.draft, words)) {
        // (it went, or can have: its words are no more the box's)
        text = without(text, words);
        if (back && !this.sent.some((s) => s.key === id)) this.sent = [...this.sent, { key: id, text: words, seen: 0 }];
      }
    }
    // (after a loss nobody knows of a key that isn't known: named, its words stand beside the box)
    if (this.mark !== undefined) for (const l of left) if (!this.past.has(l.key) && !this.none.has(l.key)) {
      this.past.add(l.key);
      this.sent = [...this.sent, { key: l.key, text: l.text, seen: 0 }];
    }
    const lost = left.filter((l) => !this.past.has(l.key));
    for (const { key } of lost) this.none.add(key);
    // (they went, and stand only in the box: another window put them back there)
    const back = left.filter((l) => !lost.includes(l) && !this.none.has(l.key) && ![...this.sent.map((s) => s.key), ...this.queue.map((w) => w.id)].includes(l.key) && holds(this.draft, l.text) && !holds(text, l.text));
    const said = [...left.filter((l) => lost.includes(l) || back.includes(l)).map((l) => l.text), text].filter((t) => t !== "").join("\n\n");
    this.draft = over ? joined(this.draft, over, said) : said;
    this.files.push(...this.queue.filter((w) => unqueue.includes(w.id) && waits(w.id)).flatMap((w) => w.files ?? []));
    this.queue = this.queue.filter((w) => !(unqueue.includes(w.id) && waits(w.id)));
    // (before what they were sent with is let go of)
    const came = [...this.sent.flatMap((s) => s.files ?? []), ...this.files].filter((f, i, all) => files.includes(f.id) && all.findIndex((o) => o.id === f.id) === i);
    this.files = [...this.files.filter((f) => !files.includes(f.id)), ...came];
    this.sent = this.sent.filter((s) => !done.includes(s.key));
    return this.draft === asked ? true : { draft: this.draft };
  }

  /** The thread's file could not be read, and is begun anew. */
  loses(): void {
    this.mark = `lost ${++this.times}`;
    [this.draft, this.queue, this.sent] = ["", [], []];
    this.past.clear();
  }

  /** What is left in the box; one that was overtaken, or doesn't know, leaves it as it is. */
  private leaves(text: string, draft: string | undefined, n: number, over?: readonly string[]): void {
    if (n < this.n) return;
    this.n = n;
    if (draft === undefined) return;
    const now = over ? joined(this.draft, over, draft) : draft;
    const stays = over !== undefined && now === this.draft && !holds(draft, text) && over.some((o) => holds(o, text));
    this.draft = stays ? without(now, text) : now;
  }

  private goes(ids: readonly string[] = []): { files?: Added[] } {
    const files = this.files.filter((f) => ids.includes(f.id));
    this.files = this.files.filter((f) => !ids.includes(f.id));
    return files.length > 0 ? { files } : {};
  }

  wait({ text, files, draft, over, n = 0 }: Calls["queue"]["params"], id: string): { id: string } | Refused {
    if (this.none.has(id)) return { error: "Its window is gone.", code: "changed" };
    this.past.add(id);
    this.queue = [...this.queue, { id, text, ...this.goes(files) }];
    this.left.set(id, { words: text, back: false });
    this.leaves(text, draft, n, over);
    return { id };
  }

  /** Before anything is typed. */
  say(message: Says, key: string): true | Refused {
    const { text, draft, over, seen = 0, done = [], goes_on, n = 0 } = message;
    const files = "how" in message ? message.pictures : message.files;
    if (this.none.has(key)) return { error: "Its window is gone.", code: "changed" };
    this.past.add(key);
    this.sent = [...this.sent.filter((s) => !done.includes(s.key)), { key, text, seen, ...this.goes(files), ...(goes_on !== undefined && { from: goes_on }) }];
    this.leaves(text, draft ?? (this.draft.trim() === text.trim() ? "" : undefined), n, over);
    return true;
  }

  told(key: string, more: Partial<Said>): void {
    this.sent = this.sent.map((s) => (s.key === key ? { ...s, ...more } : s));
  }
}
