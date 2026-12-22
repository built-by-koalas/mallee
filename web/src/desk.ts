// What the person writes, on its way: the message box of each thread, what was sent, and what waits for its agent.
// The rule under all of it: words are never lost, and never sent twice.
import type { Link } from "./link.ts";
import type { Calls, Target, ThreadId, Told, Turn, Waiting } from "./wire.ts";
import type { Open } from "./world.ts";

/** Words that left the box, until a turn of the conversation has them. */
export interface Sent {
  key: string;
  text: string;
  /** `failed`: nothing was sent. `maybe`: nobody knows. Neither goes again by itself. */
  at: "sending" | "sent" | "failed" | "maybe";
  error?: string;
  /** Its agent was at rest: they can still come back, and mallee keeps them as the draft until then. */
  rest: boolean;
  /** Turns up to this number were there before. */
  through?: number;
  /** Sent a while ago, and no sign of them. */
  late?: true;
}

export interface Box {
  text: string;
  sent: readonly Sent[];
  queue: readonly Waiting[];
  /** Stop was pressed, and not answered yet. */
  stops?: true;
  /** Why something here could not be done. */
  error?: string;
}

interface Kept extends Box {
  /** What mallee has as the draft; missing until it said. */
  saved?: string;
  /** Its agent was seen at work since it was opened: only then does what waits go by itself. */
  worked: boolean;
  /** The last turn that was taken for words of ours. */
  matched: number;
}

export const NEW = "new";
export type Start = Calls["start"]["params"];
export type Begin = { at: "idle" | "starting" } | { at: "failed" | "maybe"; error: string };
const EMPTY: Kept = { text: "", sent: [], queue: [], worked: false, matched: 0 };
const PAUSE = 500;
const LATE = 4000;

const words = (...parts: string[]): string => parts.filter((p) => p.trim() !== "").join("\n\n");
const plain = (text: string): string => text.replace(/\s+/g, " ").trim();

/** At rest and nothing in the way: what waits can go. */
function rests(open: Open): Target | undefined {
  const s = open.state;
  if (!s || open.asked || open.refused || s.busy || s.stopping || s.interrupted || s.starting || s.sign_in || s.asks || s.pending !== undefined) return undefined;
  return s.target;
}

export class Desk {
  private boxes = new Map<ThreadId, Kept>();
  private timers = new Map<ThreadId, ReturnType<typeof setTimeout>>();
  private saving = new Map<ThreadId, Promise<void>>();
  /** What is said just now: no draft of its thread is saved until it is answered, or words that went could come back as one. */
  private out = new Set<string>();
  private start: { key: string; what: string } | undefined;
  /** The thread being started, or why it was not. */
  begin: Begin = { at: "idle" };
  private readonly ask: Link["ask"];
  private readonly changed: () => void;

  constructor(ask: Link["ask"], changed: () => void) {
    this.ask = ask;
    this.changed = changed;
  }

  box(thread: ThreadId): Box {
    return this.kept(thread);
  }

  private kept(thread: ThreadId): Kept {
    return this.boxes.get(thread) ?? EMPTY;
  }

  private set(thread: ThreadId, more: Partial<Kept>): void {
    this.boxes.set(thread, { ...this.kept(thread), ...more });
    this.changed();
  }

  /** It was opened, again after a lost connection too: what mallee keeps for it. `named` just now: a draft that isn't
   *  under that name yet is no reason to drop it here. */
  async load(thread: ThreadId, named = false): Promise<void> {
    this.set(thread, { worked: false });
    const told = await this.ask("kept", { thread });
    if ("error" in told) return;
    const box = this.kept(thread);
    const { draft, queue } = told.result;
    const mine = this.unsent(box);
    // Written here since, or not saved yet: that stays, after what was there before this window knew of it.
    const text = mine === (box.saved ?? "") ? (box.sent.length === 0 && !(named && draft === "") ? draft : box.text) : box.saved === undefined ? words(draft, box.text) : box.text;
    this.set(thread, { text, queue, saved: draft });
    this.save(thread, 0);
  }

  /** Its agent named the conversation: what is here goes on under that name, as what mallee keeps already does. */
  rename(was: ThreadId, thread: ThreadId): void {
    const box = this.boxes.get(was);
    if (!box || was === thread) return;
    clearTimeout(this.timers.get(was));
    this.boxes.delete(was);
    this.boxes.set(thread, box);
    void this.load(thread, true).then(() => this.set(thread, { worked: box.worked || this.kept(thread).worked }));
  }

  type(thread: ThreadId, text: string): void {
    const { error: _, ...box } = this.kept(thread);
    this.boxes.set(thread, { ...box, text });
    this.changed();
    this.save(thread, PAUSE);
  }

  /** What has to outlast this window: the box, and before it all that may still come back to it. */
  private unsent(box: Kept): string {
    return words(...box.sent.filter((s) => s.rest || s.at !== "sent").map((s) => s.text), box.text);
  }

  private save(thread: ThreadId, wait: number): void {
    clearTimeout(this.timers.get(thread));
    this.timers.set(thread, setTimeout(() => void this.write(thread), wait));
  }

  /** One at a time: an older draft must not arrive after a newer one. */
  private write(thread: ThreadId): Promise<void> {
    const now = this.saving.get(thread) ?? this.writeAll(thread).finally(() => this.saving.delete(thread));
    this.saving.set(thread, now);
    return now;
  }

  private async writeAll(thread: ThreadId): Promise<void> {
    for (;;) {
      await undefined; // (so that `write` has it before it ends)
      const box = this.boxes.get(thread);
      const text = box && this.unsent(box);
      if (box?.saved === undefined || text === box.saved || text === undefined || box.sent.some((s) => this.out.has(s.key))) return;
      const told = await this.ask("draft", { thread, text });
      // (written again once the connection is back, by `load`)
      if ("error" in told) return;
      if (this.boxes.has(thread)) this.boxes.set(thread, { ...this.kept(thread), saved: text });
    }
  }

  /** The window may be closing. */
  flush(): void {
    for (const thread of this.boxes.keys()) void this.write(thread);
  }

  /** Sends what is in the box. False where nothing can go now. */
  send(open: Open): boolean {
    const text = this.kept(open.thread).text;
    if (!mayWrite(open) || text.trim() === "") return false;
    this.set(open.thread, { text: "" });
    void this.say(open, text);
    return true;
  }

  private async say(open: Open, text: string): Promise<void> {
    const { state } = open;
    const target = state?.target;
    const sent: Sent = { key: crypto.randomUUID(), text, at: "sending", rest: target === undefined };
    const { error: _, ...box } = this.kept(open.thread);
    this.boxes.set(open.thread, { ...box, sent: [...box.sent, sent] });
    this.changed();
    // First where a lost window finds them, then on their way.
    await this.write(open.thread);
    this.out.add(sent.key);
    const told = await this.ask("say", { thread: open.thread, text, ...(target && { target }), ...(state?.busy && { steer: true as const }) }, sent.key);
    this.settle(sent.key, told);
  }

  private settle(key: string, told: Told<"say">): void {
    this.out.delete(key);
    if ("error" in told) return this.mark(key, { at: told.code === "maybe" ? "maybe" : "failed", error: told.error });
    this.mark(key, { at: "sent", through: told.result.through });
    setTimeout(() => this.mark(key, { late: true }), LATE);
  }

  private mark(key: string, more: Partial<Sent>): void {
    for (const [thread, box] of this.boxes) {
      if (!box.sent.some((s) => s.key === key)) continue;
      this.set(thread, { sent: box.sent.map((s) => (s.key === key ? { ...s, ...more } : s)) });
      this.save(thread, 0);
    }
  }

  /** Words that did not go, sent again: a new press. */
  again(open: Open, key: string): void {
    const box = this.kept(open.thread);
    const sent = box.sent.find((s) => s.key === key);
    if (!sent || !mayWrite(open)) return;
    this.set(open.thread, { sent: box.sent.filter((s) => s !== sent) });
    void this.say(open, sent.text);
  }

  /** Words that did not go, back in the box, before what is written there. */
  back(thread: ThreadId, key: string): void {
    const box = this.kept(thread);
    const sent = box.sent.find((s) => s.key === key);
    if (!sent) return;
    this.set(thread, { sent: box.sent.filter((s) => s !== sent), text: words(sent.text, box.text) });
    this.save(thread, 0);
  }

  /** mallee took the words, and could not type them. */
  failed(thread: ThreadId, error: string): void {
    const sent = this.kept(thread).sent.findLast((s) => s.at === "sent" || s.at === "sending");
    if (sent) this.mark(sent.key, { at: "failed", error });
    else this.set(thread, { error });
  }

  /** What is in the box waits until its agent is done. */
  async wait(open: Open): Promise<void> {
    const { thread } = open;
    const target = open.state?.target;
    const box = this.kept(thread);
    const { text } = box;
    if (!target || text.trim() === "") return;
    const id = crypto.randomUUID();
    this.set(thread, { text: "", queue: [...box.queue, { id, text }] });
    const told = await this.ask("queue", { thread, target, text }, id);
    if ("error" in told) {
      const now = this.kept(thread);
      this.set(thread, { queue: now.queue.filter((w) => w.id !== id), text: words(text, now.text), error: told.code === "maybe" ? `${told.error} Look whether it waits already.` : told.error });
    }
    this.save(thread, 0);
  }

  /** One that waits, back in the box. It is there and saved before it goes from the queue. */
  async takeBack(thread: ThreadId, id: string): Promise<void> {
    const box = this.kept(thread);
    const one = box.queue.find((w) => w.id === id);
    if (!one) return;
    this.set(thread, { queue: box.queue.filter((w) => w !== one) });
    const told = await this.ask("unqueue", { thread, id });
    const now = this.kept(thread);
    if ("error" in told) this.set(thread, { queue: box.queue, error: told.error });
    else this.set(thread, { text: words(now.text, one.text) });
    this.save(thread, 0);
  }

  /** The first that waits, now: its agent rests, and either came to rest just now or the person says so. */
  async next(open: Open): Promise<void> {
    const { thread } = open;
    const target = rests(open);
    const box = this.kept(thread);
    const [first] = box.queue;
    if (!target || !first || first.held !== undefined || box.sent.some((s) => s.at !== "sent" || s.late === undefined)) return;
    const sent: Sent = { key: crypto.randomUUID(), text: first.text, at: "sending", rest: false };
    this.set(thread, { worked: false, queue: box.queue.slice(1), sent: [...box.sent, sent] });
    const told = await this.ask("say", { thread, target, queued: first.id }, sent.key);
    if ("result" in told) return this.settle(sent.key, told);
    // It is still mallee's: held there with its reason, or waiting as before.
    const now = this.kept(thread);
    this.set(thread, { sent: now.sent.filter((s) => s.key !== sent.key), queue: [first, ...now.queue], error: told.error });
    const kept = await this.ask("kept", { thread });
    this.set(thread, { queue: "result" in kept ? kept.result.queue : [{ ...first, held: told.error }, ...now.queue] });
  }

  async stop(open: Open): Promise<void> {
    const target = open.state?.target;
    const { thread } = open;
    if (!target || this.kept(thread).stops) return;
    const pending = open.state?.pending;
    this.set(thread, { stops: true });
    const told = await this.ask("interrupt", { thread, target }, crypto.randomUUID());
    const { stops: _, ...box } = this.kept(thread);
    this.boxes.set(thread, "error" in told ? { ...box, error: told.error } : box);
    if ("result" in told && told.result !== true) {
      // It had not begun with these words: they are the person's again.
      const sent = box.sent.findLast((s) => s.at === "sent");
      if (sent) this.back(thread, sent.key);
      else if (pending !== undefined) this.type(thread, words(pending, box.text));
    }
    this.changed();
  }

  /** Begins a thread. Pressed again after nobody knew, it is the same start, which mallee does once. */
  async starts(params: Start): Promise<ThreadId | undefined> {
    if (this.begin.at === "starting") return undefined;
    const what = JSON.stringify(params);
    if (this.start?.what !== what) this.start = { key: crypto.randomUUID(), what };
    this.begin = { at: "starting" };
    this.changed();
    const told = await this.ask("start", params, this.start.key);
    if ("error" in told) {
      this.begin = { at: told.code === "maybe" ? "maybe" : "failed", error: told.error };
      this.changed();
      return undefined;
    }
    this.start = undefined;
    this.begin = { at: "idle" };
    this.began(told.result.thread, params.text);
    return told.result.thread;
  }

  /** A thread began with these words: until its first turn is there they are its draft. */
  private began(thread: ThreadId, text: string): void {
    const sent: Sent = { key: crypto.randomUUID(), text, at: "sent", rest: true, through: 0 };
    this.boxes.set(thread, { ...this.kept(thread), sent: [sent], saved: "" });
    this.save(thread, 0);
    this.type(NEW, "");
    this.save(NEW, 0);
    setTimeout(() => this.mark(sent.key, { late: true }), LATE * 5);
  }

  /** After each change of the open thread: which words have arrived, and whether the next can go. Not by itself after a
   *  stop, nor where the last turn `failed`: then the person looks first. */
  look(open: Open, failed = false): void {
    if (open.asked || open.refused) return;
    const { thread } = open;
    const box = this.kept(thread);
    if (box.sent.length > 0) this.arrived(open, box);
    if (box.worked && (failed || open.state?.interrupted)) this.set(thread, { worked: false });
    else if (open.state?.busy && !box.worked) this.set(thread, { worked: true });
    else if (this.kept(thread).worked && this.kept(thread).queue.length > 0 && rests(open)) void this.next(open);
  }

  private arrived(open: Open, box: Kept): void {
    const asked = (open.entries ?? []).filter((e) => !e.before && e.turn.kind === "asked" && !e.turn.text.startsWith("[mallee] ")).map((e) => e.turn);
    const later = (s: Sent, t: Turn): boolean => t.n > (s.through ?? Number.POSITIVE_INFINITY);
    let { matched } = box;
    const left = box.sent.filter((s) => {
      if (s.at !== "sent") return true;
      // (an agent can put two messages into one turn)
      const own = asked.find((t) => later(s, t) && plain(t.text).includes(plain(s.text))) ?? asked.find((t) => later(s, t) && t.n > matched);
      if (own) matched = Math.max(matched, own.n);
      return own === undefined && open.state?.transcript !== false;
    });
    if (left.length === box.sent.length) return;
    this.set(open.thread, { sent: left, matched });
    this.save(open.thread, 0);
  }
}

/** Whether words can go to it now. */
export function mayWrite(open: Open): boolean {
  const s = open.state;
  return s !== undefined && !open.asked && !open.refused && !s.asks && !s.sign_in && !s.starting && !s.stopping;
}

