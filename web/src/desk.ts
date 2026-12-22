// What the person writes, on its way: the message box of each thread, what was sent, and what waits for its agent.
// The rule under all of it: words are never lost, and never sent twice. The terminal can write to the same agent.
import type { Link } from "./link.ts";
import type { Calls, Code, Target, ThreadId, Turn, Waiting } from "./wire.ts";
import type { Open } from "./world.ts";

/** Words that left the box, until a turn of the conversation has them. */
export interface Sent {
  key: string;
  text: string;
  /** `failed`: surely nothing was sent. `maybe`: nobody knows, or it is half typed. Neither goes again by itself. */
  at: "sending" | "sent" | "failed" | "maybe";
  error?: string;
  /** Its agent was at rest: they can still come back, and mallee keeps them as the draft until then. */
  rest: boolean;
  /** Turns up to this number were there before. */
  through: number;
  /** Sent a while ago, and no sign of them. */
  late?: true;
  /** Its agent was seen at work since. */
  ran?: true;
}

export interface Box {
  text: string;
  sent: readonly Sent[];
  queue: readonly Waiting[];
  /** Stop was pressed, and not answered yet. */
  stops?: true | undefined;
  /** A Stop, here or in the terminal, holds what waits until the person sends something. */
  holds?: true | undefined;
  /** Why something here could not be done. */
  error?: string | undefined;
}

interface Kept extends Box {
  /** What mallee has as the draft; missing until it said. */
  saved?: string;
  /** Its agent was seen at work since it was opened: only then does what waits go by itself. */
  worked: boolean;
  /** Waiting ones on their way back into the box: already there, and not surely gone from the queue. */
  taking: readonly string[];
}

/** Where what may have been sent is remembered over a reload: only this window needs it. */
export interface Memory {
  read(): string | undefined;
  write(text: string): void;
}

interface Remembered {
  sent: Record<ThreadId, Sent[]>;
  start?: { key: string; params: Start };
}

export const NEW = "new";
export type Start = Calls["start"]["params"];
export type Begin = { at: "idle" | "starting" } | { at: "failed" | "maybe"; error: string };
const EMPTY: Kept = { text: "", sent: [], queue: [], worked: false, taking: [] };
/** After the last key, until the draft is saved. */
const PAUSE = 500;
/** Until words with no sign of them are said to have none. */
const LATE = 4000;
/** Until one that waits is tried again where its agent was busy after all. */
const BUSY = 5000;

const words = (...parts: string[]): string => parts.filter((p) => p.trim() !== "").join("\n\n");

/** Whether nothing was sent, for sure. All of them stand here: a new one has to be thought about. */
const SURE: Record<Code, boolean> = {
  gone: true, changed: true, occupied: true, busy: true, own_screen: true, draft: true, another_turn: true, held: true, unsure: true, not_started: true, unsupported: true, stream: true,
  key: false, maybe: false, answered: false,
};
/** An error without a code can be half typed. */
const nothingSent = (code: Code | undefined): boolean => code !== undefined && SURE[code];

/** Whether a turn holds these words: as they are, or as whole lines, for an agent can put two messages into one turn. */
function holds(turn: string, text: string): boolean {
  const lines = (t: string): string => `\n${t.trim().split("\n").map((l) => l.replace(/\s+/g, " ").trim()).filter(Boolean).join("\n")}\n`;
  return text.trim() !== "" && lines(turn).includes(lines(text));
}

const lastOf = (open: Open): number => open.entries?.findLast((e) => !e.before)?.turn.n ?? 0;

/** At rest and nothing in the way: what waits can go. After a stop only where the person `pressed`. */
function rests(open: Open, pressed = false): Target | undefined {
  const s = open.state;
  if (!s || open.asked || open.refused || s.busy || s.stopping || (s.interrupted && !pressed) || s.starting || s.sign_in || s.asks || s.pending !== undefined) return undefined;
  return s.target;
}

export class Desk {
  private boxes = new Map<ThreadId, Kept>();
  /** Ids that became others: what was asked under one is answered under the other. */
  private names = new Map<ThreadId, ThreadId>();
  private timers = new Map<ThreadId, ReturnType<typeof setTimeout>>();
  private saving = new Map<ThreadId, Promise<void>>();
  /** What is said just now: no draft of its thread is saved until it is answered, or words that went could come back as one. */
  private out = new Set<string>();
  /** Threads this window has: only those does it save, or an old window would write over newer words. */
  private mine = new Set<ThreadId>([NEW]);
  /** Threads whose first waiting one is tried again later. */
  private pausing = new Set<ThreadId>();
  private last: { open: Open; failed: boolean } | undefined;
  /** The last start, until it is known that it began. */
  private start: { key: string; params: Start } | undefined;
  /** The thread being started, or why it was not. */
  begin: Begin = { at: "idle" };
  private readonly ask: Link["ask"];
  private readonly changed: () => void;
  private readonly memory: Memory;

  constructor(ask: Link["ask"], changed: () => void, memory: Memory) {
    this.ask = ask;
    this.changed = changed;
    this.memory = memory;
    this.start = this.remembered().start;
    if (this.start) this.begin = { at: "maybe", error: "" };
  }

  /** The start of which nobody knows whether it was done: only the very same is done once. */
  get undecided(): Start | undefined {
    return this.begin.at === "maybe" ? this.start?.params : undefined;
  }

  box(thread: ThreadId): Box {
    const { taking, ...box } = this.kept(thread);
    return taking.length === 0 ? box : { ...box, queue: box.queue.filter((w) => !taking.includes(w.id)) };
  }

  private at(thread: ThreadId): ThreadId {
    const name = this.names.get(thread);
    return name === undefined ? thread : this.at(name);
  }

  private kept(thread: ThreadId): Kept {
    return this.boxes.get(this.at(thread)) ?? EMPTY;
  }

  private set(thread: ThreadId, more: Partial<Kept>): void {
    this.boxes.set(this.at(thread), { ...this.kept(thread), ...more });
    if ("sent" in more) this.remember();
    this.changed();
  }

  // --- What outlasts this window

  /** What may have been sent: after a reload it comes back from mallee as a draft like any other. */
  private remember(): void {
    const doubtful = [...this.boxes].flatMap(([thread, box]): [ThreadId, Sent[]][] => {
      const sent = box.sent.filter((s) => s.at !== "failed" && (s.rest || s.at !== "sent"));
      return sent.length > 0 ? [[thread, sent]] : [];
    });
    const others = Object.entries(this.remembered().sent).filter(([thread]) => this.boxes.get(thread)?.saved === undefined && !this.boxes.get(thread)?.sent.length && !this.names.has(thread));
    this.memory.write(JSON.stringify({ sent: Object.fromEntries([...others, ...doubtful]), ...(this.start && this.begin.at !== "failed" && { start: this.start }) } satisfies Remembered));
  }

  private remembered(): Remembered {
    try {
      return JSON.parse(this.memory.read() ?? `{"sent":{}}`) as Remembered;
    } catch {
      return { sent: {} };
    }
  }

  /** It was opened, again after a lost connection too: what mallee keeps for it. `named` just now: a draft that isn't
   *  under that name yet is no reason to drop it here. */
  async load(thread: ThreadId, named = false): Promise<void> {
    if (!named) this.names.delete(thread); // it is really this one now
    this.mine.add(thread);
    this.set(thread, { worked: false });
    await this.saving.get(thread);
    const before = this.kept(thread).saved;
    const told = await this.ask("kept", { thread });
    if ("error" in told) return;
    const box = this.kept(thread);
    const { draft, queue } = told.result;
    this.set(thread, { queue });
    // (saved meanwhile: what was read is older than that)
    if (box.saved === before) this.set(thread, { saved: draft, ...this.joined(this.at(thread), box, draft, named) });
    this.save(thread, 0);
  }

  /** The box and what was sent, once mallee's draft is known. */
  private joined(thread: ThreadId, box: Kept, draft: string, named: boolean): Partial<Kept> {
    if (box.saved === undefined && box.sent.length === 0) {
      const sent = this.remembered().sent[thread] ?? [];
      const first = words(...sent.map((s) => s.text));
      if (first !== "" && (draft === first || draft.startsWith(`${first}\n\n`))) {
        const back = sent.map((s): Sent => ({ ...s, at: "maybe" }));
        return { sent: back, text: words(draft.slice(first.length).replace(/^\n\n/, ""), box.text) };
      }
    }
    const mine = this.unsent(box);
    if (draft === mine) return {};
    if (mine === (box.saved ?? "")) return box.sent.length > 0 || (named && draft === "") ? {} : { text: draft };
    // Written in both places since: both stay.
    return draft === box.saved || draft === "" ? {} : { text: words(draft, box.text) };
  }

  /** Its agent named the conversation: what is here goes on under that name, as what mallee keeps already does. */
  rename(was: ThreadId, thread: ThreadId): void {
    const from = this.at(was);
    const box = this.boxes.get(from);
    if (from === thread) return;
    this.names.delete(thread);
    this.names.set(from, thread);
    if (!box) return;
    clearTimeout(this.timers.get(from));
    this.boxes.delete(from);
    this.set(thread, { ...box, sent: box.sent });
    void this.load(thread, true).then(() => box.worked && this.set(thread, { worked: true }));
  }

  /** What has to outlast this window: the box, and before it all that may still come back to it. */
  private unsent(box: Kept): string {
    return words(...box.sent.filter((s) => s.rest || s.at !== "sent").map((s) => s.text), box.text);
  }

  private save(thread: ThreadId, wait: number): void {
    const at = this.at(thread);
    clearTimeout(this.timers.get(at));
    this.timers.set(at, setTimeout(() => void this.write(at), wait));
  }

  /** One at a time: an older draft must not arrive after a newer one. */
  private write(thread: ThreadId): Promise<void> {
    const at = this.at(thread);
    const now = this.saving.get(at) ?? this.writeAll(at).finally(() => this.saving.delete(at));
    this.saving.set(at, now);
    return now;
  }

  private async writeAll(thread: ThreadId): Promise<void> {
    for (;;) {
      await undefined; // (so that `write` has it before it ends)
      const box = this.boxes.get(thread);
      if (box?.saved === undefined || !this.mine.has(thread) || box.sent.some((s) => this.out.has(s.key))) return;
      const text = this.unsent(box);
      if (text === box.saved) {
        if (box.taking.length === 0) return;
        for (const id of box.taking) await this.unqueue(thread, id);
        // (what was written meanwhile is saved too)
        if (this.kept(thread).taking.length > 0) return;
        continue;
      }
      const told = await this.ask("draft", { thread, text });
      if ("error" in told) {
        // (not connected, or another window has the thread: joined with what is kept once this one has it, by `load`)
        if (told.code !== "stream" && told.code !== "changed") this.set(thread, { error: told.error });
        return;
      }
      if (this.boxes.has(thread)) this.set(thread, { saved: text });
    }
  }

  /** The window may be closing, or goes to another thread. */
  flush(): void {
    for (const thread of this.boxes.keys()) void this.write(thread);
  }

  // --- Sending

  type(thread: ThreadId, text: string): void {
    this.set(thread, { text, error: undefined });
    this.save(thread, PAUSE);
  }

  /** Sends what is in the box. False where nothing can go now. */
  send(open: Open): boolean {
    const { text } = this.kept(open.thread);
    if (!mayWrite(open) || text.trim() === "") return false;
    this.set(open.thread, { text: "", error: undefined });
    void this.say(open, text);
    return true;
  }

  private async say(open: Open, text: string): Promise<void> {
    const { state, thread } = open;
    const target = state?.target;
    const sent: Sent = { key: crypto.randomUUID(), text, at: "sending", rest: target === undefined, through: lastOf(open) };
    this.set(thread, { sent: [...this.kept(thread).sent, sent] });
    // First where a lost window finds them, then on their way.
    await this.write(thread);
    this.out.add(sent.key);
    const told = await this.ask("say", { thread: this.at(thread), text, ...(target && { target }), ...(state?.busy && { steer: true as const }) }, sent.key);
    this.settle(sent.key, told);
  }

  private settle(key: string, told: { result: { through: number } } | { error: string; code?: Code }): void {
    this.out.delete(key);
    if ("error" in told) return this.mark(key, { at: nothingSent(told.code) ? "failed" : "maybe", ...(told.code !== "maybe" && { error: told.error }) });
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
    // It doesn't say which: they go in their order, so the first that is still on its way.
    const { sent: all } = this.kept(thread);
    const sent = all.find((s) => s.at === "sent" || s.at === "sending") ?? all.find((s) => s.at === "maybe");
    if (sent) this.mark(sent.key, { at: "failed", error });
    else this.set(thread, { error });
  }

  // --- What waits

  /** What is in the box waits until its agent is done. */
  async wait(open: Open): Promise<void> {
    const { thread } = open;
    const target = open.state?.target;
    const { text, queue } = this.kept(thread);
    if (!target || text.trim() === "") return;
    const id = crypto.randomUUID();
    this.set(thread, { text: "", queue: [...queue, { id, text }], error: undefined });
    const told = await this.ask("queue", { thread: this.at(thread), target, text }, id);
    if ("error" in told) {
      const now = this.kept(thread);
      const error = nothingSent(told.code) ? told.error : `${told.error} Look whether it waits already.`;
      this.set(thread, { queue: now.queue.filter((w) => w.id !== id), text: words(text, now.text), error });
    }
    this.save(thread, 0);
  }

  /** One that waits, back in the box: saved there first, and only then taken from the queue. */
  async takeBack(thread: ThreadId, id: string): Promise<void> {
    const box = this.kept(thread);
    const one = box.queue.find((w) => w.id === id);
    if (!one || box.taking.includes(id)) return;
    // (not saved now: it stays in mallee's queue, out of sight here, until it is)
    this.set(thread, { text: words(box.text, one.text), taking: [...box.taking, id] });
    await this.write(thread);
  }

  private async unqueue(thread: ThreadId, id: string): Promise<void> {
    const told = await this.ask("unqueue", { thread: this.at(thread), id });
    if ("error" in told) return;
    const now = this.kept(thread);
    this.set(thread, { queue: now.queue.filter((w) => w.id !== id), taking: now.taking.filter((t) => t !== id) });
  }

  /** The first that waits, now: its agent came to rest just now, or the person `pressed` Send. */
  async next(open: Open, pressed = true): Promise<void> {
    const { thread } = open;
    const target = rests(open, pressed);
    const box = this.kept(thread);
    const [first] = box.queue;
    if (!target || !first || first.held !== undefined || box.taking.includes(first.id) || box.sent.some((s) => s.at === "sending" || (s.at === "sent" && !s.late))) return;
    const sent: Sent = { key: crypto.randomUUID(), text: first.text, at: "sending", rest: false, through: lastOf(open) };
    this.set(thread, { worked: false, queue: box.queue.slice(1), sent: [...box.sent, sent] });
    this.out.add(sent.key);
    const told = await this.ask("say", { thread: this.at(thread), target, queued: first.id, ...(pressed && { pressed: true as const }) }, sent.key);
    if ("result" in told) {
      this.settle(sent.key, told);
      this.set(thread, { holds: undefined });
      return this.read(thread); // (loaded while it was on its way, the list has it still)
    }
    this.out.delete(sent.key);
    // It is still mallee's: held there with its reason, or waiting as before.
    const busy = told.code === "busy";
    const now = this.kept(thread);
    this.set(thread, { sent: now.sent.filter((s) => s.key !== sent.key), queue: [{ ...first, ...(!nothingSent(told.code) && { held: told.error }) }, ...now.queue], ...(busy ? { worked: true } : told.code === "held" ? { holds: true } : { error: told.error }) });
    this.save(thread, 0); // (none was saved while it was on its way)
    if (busy) {
      this.pausing.add(this.at(thread));
      setTimeout(() => {
        this.pausing.delete(this.at(thread));
        if (this.last && this.at(this.last.open.thread) === this.at(thread)) this.look(this.last.open, this.last.failed);
      }, BUSY);
      return;
    }
    return this.read(thread);
  }

  private async read(thread: ThreadId): Promise<void> {
    const kept = await this.ask("kept", { thread: this.at(thread) });
    if ("result" in kept) this.set(thread, { queue: kept.result.queue });
  }

  // --- Stop, and a new thread

  async stop(open: Open): Promise<void> {
    const target = open.state?.target;
    const { thread } = open;
    if (!target || this.kept(thread).stops) return;
    const pending = open.state?.pending;
    this.set(thread, { stops: true, error: undefined });
    const told = await this.ask("interrupt", { thread: this.at(thread), target }, crypto.randomUUID());
    this.set(thread, { stops: undefined });
    if ("error" in told) return this.set(thread, { error: told.code === "maybe" ? "Nobody knows whether the Stop arrived. If it goes on, press Stop again." : told.error });
    if (told.result === true) return;
    // It had not begun with these words: they are the person's again.
    const box = this.kept(thread);
    const sent = box.sent.findLast((s) => s.at === "sent");
    if (sent) this.back(thread, sent.key);
    else if (pending !== undefined) this.type(thread, words(pending, box.text));
  }

  /** Begins a thread. Pressed again it is the same start until it began: mallee goes on with it where it failed, and gives
   *  the thread where it had begun after all. */
  async starts(params: Start): Promise<ThreadId | undefined> {
    if (this.begin.at === "starting") return undefined;
    const start = this.start && JSON.stringify(this.start.params) === JSON.stringify(params) ? this.start : { key: crypto.randomUUID(), params };
    this.start = start;
    this.begin = { at: "starting" };
    this.remember();
    this.changed();
    const told = await this.ask("start", params, start.key);
    if ("error" in told) {
      this.begin = { at: told.code === "maybe" ? "maybe" : "failed", error: told.error };
      this.remember();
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
    this.mine.add(thread);
    this.set(thread, { sent: [sent], saved: "" });
    this.save(thread, 0);
    this.type(NEW, "");
    this.save(NEW, 0);
    setTimeout(() => this.mark(sent.key, { late: true }), LATE * 5);
  }

  // --- What the open thread says of it

  /** After each change of the open thread: which words have arrived, and whether the next can go. Not by itself after a
   *  stop, nor where the last turn `failed`: then the person looks first. */
  look(open: Open, failed = false): void {
    this.last = { open, failed };
    const { thread, state } = open;
    if (open.refused) this.mine.delete(this.at(thread));
    if (open.asked || open.refused) return;
    if (this.kept(thread).sent.length > 0) this.arrived(open);
    const { worked, queue } = this.kept(thread);
    if (worked && (failed || state?.interrupted)) this.set(thread, { worked: false });
    else if (state?.busy && !worked) this.set(thread, { worked: true });
    else if (worked && queue.length > 0 && !this.pausing.has(this.at(thread)) && rests(open)) void this.next(open, false);
  }

  private arrived(open: Open): void {
    const { state } = open;
    const { sent } = this.kept(open.thread);
    const theirs = (open.entries ?? []).filter((e) => !e.before && (e.turn.kind === "asked" || e.turn.kind === "command")).map((e) => e.turn);
    const used = new Set<Turn>();
    const still = !state?.busy && !state?.asks && state?.pending === undefined && !state?.starting;
    const left = sent.flatMap((s): Sent[] => {
      const own = theirs.find((t) => t.n > s.through && holds(t.text, s.text) && !(used.has(t) && t.text.trim() === s.text.trim()));
      if (own) {
        used.add(own);
        return [];
      }
      if (s.at !== "sent") return [s];
      // It worked since and is done, but on what? With no turns to compare that was it; else the person looks.
      if (s.ran && still) return state?.transcript === false ? [] : [{ ...s, at: "maybe" }];
      return [state?.busy && !s.ran ? { ...s, ran: true } : s];
    });
    if (left.length === sent.length && left.every((s, i) => s === sent[i])) return;
    this.set(open.thread, { sent: left });
    this.save(open.thread, 0);
  }
}

/** Whether words can go to it now. */
export function mayWrite(open: Open): boolean {
  const s = open.state;
  return s !== undefined && !open.asked && !open.refused && !s.asks && !s.sign_in && !s.starting && !s.stopping && s.folder_gone !== true;
}
