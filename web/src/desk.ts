// What the person writes, on its way: the message box of each thread, what was sent, and what waits for its agent.
// The rule under all of it: words are never lost, and never sent twice. The terminal can write to the same agent.
import { refreshRemarks } from "./changes/remarks.ts";
import type { Link } from "./link.ts";
import type { Added, StoryAbout, Choice, OpenState, Calls, Code, Sent as Said, Target, ThreadId, Turn, Waiting } from "./wire.ts";
import { storyKey, type Open } from "./world.ts";

type WaitingComments = {source:NonNullable<ReturnType<typeof storyKey>>;remarks:string[]};

/** Words that left the box, until a turn of the conversation has them. */
export interface Sent {
  remarks?: string[];
  about?: StoryAbout;
  key: string;
  text: string;
  /** `waits`: not on its way yet. `failed`: surely nothing was sent. `maybe`: nobody knows, or it is half typed. None of
   *  the last two goes again by itself. */
  at: "waits" | "sending" | "sent" | "failed" | "maybe";
  error?: string;
  /** Turns up to this number were there before. */
  through: number;
  /** Sent a while ago, and no sign of them. */
  late?: true;
  /** Its agent was seen at work since. */
  ran?: true;
  /** What went with them. */
  files?: readonly Added[];
  /** Sent again, in the place of this one. `unsure`: of which nobody knew. */
  instead?: string;
  unsure?: true;
  /** Not sent, and mallee has it as that. */
  there?: true;
  /** When its words were first sent, in ms: did that surely fail, the terminal can have sent the same ones since. */
  left?: number;
  /** "Go on": the time of the turn it goes on from. Nobody wrote these words, so no draft gets them. */
  from?: string;
  /** It went by itself as its agent was done: nobody has to be taken to it. */
  alone?: true;
  /** Its agent was to be started on this model for it. */
  with?: Choice;
}

/** Words that were to start their agent on a chosen model, sent again: is it there by now with another one, the person says
 *  whether they go to that. */
export function meantFor({ with: to }: Sent, { state }: Open): { meant: string; runs: string } | undefined {
  if (!to || !state?.target || (state.agent === to.agent && state.model === to.model && (to.effort === "" || state.effort === to.effort))) return undefined;
  const name = ({ agent, model, effort }: { agent: string; model: string; effort: string }): string => [to.agent !== state.agent && agent, model || "a model nobody knows", effort].filter(Boolean).join(" · ");
  return { meant: name(to), runs: name(state) };
}

/** Another agent, or for one at rest another model, that these words are to go to. It stands with them, and goes with them. */
export interface Chosen {
  to: Choice;
  /** the yes to an agent that never asks, given while the one before was in this `mode` */
  never_asks?: true;
  mode?: string;
  /** it was said that what the one before left running can end */
  ends_programs?: true;
}

/** Why what was chosen can't go as it was chosen any more: something the person was told, or not told, is another by now. */
export function outdated({ to, mode, ends_programs }: Chosen, state: OpenState): string | undefined {
  if (to.agent === state.agent) return state.target ? `${state.agent} runs again. Choose its model anew.` : undefined;
  if (mode !== undefined && mode !== state.mode) return `What ${state.agent} may do has changed. Choose ${to.agent} anew.`;
  if (state.background > 0 && !ends_programs) return `${state.agent} left something running that may end. Choose ${to.agent} anew.`;
  return undefined;
}

export const ANSWER_FIRST = "Answer the question first, then add the picture.";
export const NO_FILES = "Files can't be added to this thread.";

/** A file that waits for its thread to take it. */
export interface Waits { id: string; name: string; size: number; file: File }

export interface Box {
  text: string;
  chosen?: Chosen | undefined;
  /** a helper is being started with the words in the box: until it runs they stay there, and go nowhere else */
  forks?: true | undefined;
  /** where these words went on: the thread of the agent that took over, or of the helper that has them */
  moved?: ThreadId;
  sent: readonly Sent[];
  queue: readonly Waiting[];
  /** The pictures and files that mallee has in this box. */
  files?: readonly Added[] | undefined;
  /** Pasted or dropped before the thread could take them: they wait here, in this window alone. */
  waits?: readonly Waits[] | undefined;
  /** How many are on their way into it: nothing is sent meanwhile, for it would go without them. */
  adding?: number | undefined;
  /** Stop was pressed, and not answered yet. */
  stops?: true | undefined;
  /** Why what waits doesn't go by itself now: a Stop, here or in the terminal, holds it, or it isn't sure that its agent is
   *  done. The person can still send it. */
  holds?: string | undefined;
  /** Words went to an agent that had ended, and the list still says that it did: "Go on from here" would send more behind
   *  them. The keys of those that surely weren't refused. */
  goes?: readonly string[] | undefined;
  /** Why something here could not be done. */
  error?: string | undefined;
  /** Those the person takes back, until mallee has said what became of each: they may still go. */
  takes: readonly Take[];
  /** What became of one of them, where it isn't in the box: until the person has seen it. */
  before?: {card:NonNullable<Calls["say"]["result"]["before"]>;key:string;text:string} | undefined;
  told?: string | undefined;
}

/** `out`: mallee answered, and its words aren't in the draft. `off`: not connected, so mallee was never asked.
 *  `due`: pressed, and something before it is still on its way; or what is kept isn't read yet.
 *  `sends`: it was to be sent now, and not to be taken back. */
interface Take {
  id: string;
  text: string;
  out?: true;
  off?: true;
  due?: true;
  sends?: true;
}

/** `back`: words in it that came out of the queue with it, and aren't in the box yet. */
interface Asked {
  text: string;
  back?: readonly string[];
  /** Those that came out of the queue: it was done only if they aren't there any more. */
  ids?: readonly string[];
}

export interface Held {
  text: string;
  maybe: boolean;
  /** Sent, or to wait there, and no answer yet: never said to be not sent. */
  going?: true;
}

interface Kept extends Box {
  /** What mallee has as the draft; missing until it said. */
  saved?: string | undefined;
  /** Drafts it was asked to have since, and nobody knows whether it has. */
  asked: readonly Asked[];
  /** Its agent was seen at work since it was opened: only then does what waits go by itself. */
  worked: boolean;
  /** The turn of what was sent from here last, until it has a reply: a short one can be over before it is seen at work. */
  began?: number | undefined;
  /** Waiting ones on their way back into the box: mallee moves them, and only then they are there. */
  taking: readonly string[];
  /** Those that weren't taken back and wait on: said as long as it is so. */
  stays: readonly Take[];
  /** Keys mallee needn't keep any more: a turn has the words, or they are in the draft again. Told with the next one. */
  done: readonly string[];
  /** What mallee has can be another than this knows: nothing is saved or sent until it is read. */
  stale: boolean;
  /** The last mark mallee told of the thread's file: another one, and what was saved there is gone. */
  lost?: string | undefined;
}

/** Where what may have been sent is remembered over a reload: only this window needs it. */
export interface Memory {
  read(): string | undefined;
  write(text: string): void;
}

/** Words of a `say` until its answer is here. After a reload mallee tells what became of it. */
interface Note {
  key: string;
  text: string;
  /** Sent in the place of one of which nobody knew: if this one never arrived, that one still stands there. */
  unsure?: true;
  /** Said by "Go on": no draft gets it. */
  from?: string;
}

/** A draft until mallee surely has it. `over`: those that can be there in its place. `done`: keys it has the words of, or
 *  a turn. */
interface Typed {
  text: string;
  over: readonly Asked[];
  done: readonly string[];
  /** Those that were to be taken back, and it isn't known what became of them. */
  takes?: readonly Take[];
}

interface Remembered {
  typed: Record<ThreadId, Typed>;
  chose: Record<ThreadId, Chosen>;
  forked: Record<ThreadId, Forked>;
  notes: Record<ThreadId, Note[]>;
  start?: StartPress;
  starts?: Record<ThreadId, StartPress>;
  gives: Record<string, string[]>;
}

export const NEW = "new";
export const newDraft = (project: string): ThreadId => `new:${project}`;
const BIG = 20 << 20;
const COMPACT = "/compact";
interface Forked { key: string; asked: string }
const LOOK = "Nobody knows whether the helper started. Look for it in the list first.";
/** The thread a new conversation begins beside: its place, agent and model are what the page for new threads shows first. */
export interface Beside extends Choice { thread: ThreadId; project: string; worktree: string }
export type Start = Calls["start"]["params"] & { draftBox?: ThreadId };
type StartPress = { key: string; params: Start };
export type Begin = { at: "idle" | "starting" } | { at: "failed" | "maybe"; error: string };
const EMPTY: Kept = { text: "", sent: [], queue: [], worked: false, taking: [], takes: [], stays: [], done: [], asked: [], stale: false };
const UNREAD = "Mallee can’t read what is kept for this thread now. Nothing was sent.";
/** After a key, until the draft is saved, also while somebody types on: no more than this goes with a page that is left. */
const PAUSE = 500;
/** An answer after so long can be to words that `link` sent a second time. */
const TWICE = 500;
/** Until words with no sign of them are said to have none. */
const LATE = 4000;
/** Until one that waits is tried again where its agent was busy after all, or perhaps isn't done. */
const BUSY = 5000;
const UNSURE = 30_000;

const has = (draft: string, text: string): boolean => text !== "" && `\n\n${draft}\n\n`.includes(`\n\n${text}\n\n`);

/** Which of these mallee's draft is. One that took words out of the queue can read the same as an older one: it counts first. */
function which(all: readonly Asked[], draft: string, queue: readonly Waiting[]): Asked | undefined {
  const same = all.filter((a) => a.text === draft);
  return same.find((a) => a.back !== undefined && !queue.some((w) => a.ids?.includes(w.id))) ?? same.find((a) => a.back === undefined);
}

/** A text with these words in the place of those that stand there in one piece. */
function around(text: string, was: string, is: string): string | undefined {
  const all = `\n\n${text}\n\n`;
  const at = was === "" ? -1 : all.lastIndexOf(`\n\n${was}\n\n`);
  return at < 0 ? undefined : words(...[all.slice(0, at), is, all.slice(at + was.length + 4)].map((p) => p.replace(/^\n+|\n+$/g, "")));
}

/** What this window noted, over the draft mallee has: that is one it knows of, or has the same words from here. */
function noted(draft: string, typed: Typed | undefined, queue: readonly Waiting[]): string {
  if (!typed) return draft;
  const was = which(typed.over, draft, queue);
  return was ? words(typed.text, ...(was.back ?? [])) : both(draft, typed.text);
}

/** What is kept, with what stands in the box now in the place of what was said. */
const puts = (draft: string, said: string, now: string): string | undefined => (said === "" ? words(draft, now) : around(draft, said, now));

/** What is left of a text after what it begins with and one of these has already. */
function without(text: string, others: readonly string[]): string {
  const all = text.split("\n\n");
  const same = all.findLastIndex((_, i) => others.some((o) => has(o, all.slice(0, i + 1).join("\n\n")))) + 1;
  return all.slice(same).join("\n\n");
}

/** Two texts for one box: what the second begins with stands there once, and so does all of it where the first has it. */
function both(theirs: string, own: string): string {
  const rest = without(own, [theirs]);
  return rest === "" || has(theirs, rest) ? theirs : words(theirs, rest);
}

/** A draft with these words, which never went: it can have them already, or half of them at its end. */
function restored(draft: string, text: string): string {
  if (has(draft, text)) return draft;
  const parts = draft.split("\n\n");
  const at = parts.findIndex((_, i) => text.startsWith(parts.slice(i).join("\n\n")));
  return at < 0 ? words(draft, text) : words(...parts.slice(0, at), text);
}

const words = (...parts: string[]): string => parts.filter((p) => p.trim() !== "").join("\n\n");

/** Whether nothing was sent, for sure. All of them stand here: a new one has to be thought about. */
const SURE: Record<Code, boolean> = {
  gone: true, changed: true, occupied: true, busy: true, own_screen: true, draft: true, unsaved: true, another_turn: true, held: true, unsure: true, went_on: true, command: true, not_started: true, unsupported: true, stream: true,
  asks: true, failed: true, cut: true, rule: true, limit: true, not_offered: true, never_asks: true,
  key: false, maybe: false, answered: false,
};
/** Refused before mallee had the words at all. With the others it has them as not sent, for any window. */
const UNKEPT: readonly Code[] = ["changed", "unsaved", "stream"];
/** An error without a code can be half typed. */
const nothingSent = (code: Code | undefined): boolean => code !== undefined && SURE[code];

const WENT = "It was already sent, so it couldn’t be taken back.";
const STAYS = "It wasn’t taken back, and still waits to be sent.";
const SENT = "It wasn’t taken back, and was sent.";
const WAITS = "It wasn’t sent now, and still waits.";
const MAYBE = "It doesn’t wait any more, and may have been sent. Look above before you send it again.";

/** How often these words stand there, each time in one piece, also right after one another. */
const times = (text: string, words: string): number => {
  const [all, one] = [text, words].map((t) => `\n\n${t.replaceAll("\n\n", "\n\n\n\n")}\n\n`);
  return one === undefined || words === "" ? 0 : (all ?? "").split(one).length - 1;
};

/** The saved transcript may arrive before the live turn. Keep tracking delivery in either order. */
export function shownInStory(sent: Sent, first?: string): boolean {
  return sent.through === -1 && sent.at === "sent" && !sent.files?.length && first !== undefined && holds(first, sent.text);
}

/** Whether a turn holds these words: as they are, or as whole lines, for an agent can put two messages into one turn. */
function holds(turn: string, text: string): boolean {
  const lines = (t: string): string => `\n${t.trim().split("\n").map((l) => l.replace(/\s+/g, " ").trim()).filter(Boolean).join("\n")}\n`;
  return text.trim() !== "" && lines(turn).includes(lines(text));
}

const lastOf = (open: Open): number => open.entries?.findLast((e) => !e.before)?.turn.n ?? 0;

/** At rest and nothing in the way: what waits can go. After a stop, its own or one of all agents, only where the person `pressed`. */
function rests(open: Open, pressed = false): Target | undefined {
  const s = open.state;
  if (!s || open.asked || open.refused || s.busy || s.stopping || ((s.interrupted || s.held) && !pressed) || s.starting || s.sign_in || s.asks || s.pending !== undefined) return undefined;
  // (the switch goes first. One that failed holds what waited, till the person sends it to the agent as it is)
  if (s.cut || (s.switch && !(pressed && s.switch.at === "failed"))) return undefined;
  return s.target;
}

export class Desk {
  newLayout = false;
  private boxes = new Map<ThreadId, Kept>();
  /** Ids that became others: what was asked under one is answered under the other. */
  private names = new Map<ThreadId, ThreadId>();
  private timers = new Map<ThreadId, { timer: ReturnType<typeof setTimeout>; due: number }>();
  private saving = new Map<ThreadId, Promise<void>>();
  /** Where a take-back is asked for a second time. */
  private twice = new Set<ThreadId>();
  /** What mallee said as it couldn't read what is kept. */
  private unread = new Map<ThreadId, string>();
  /** What is said or put in the queue, until it is known whether mallee has it: before that no draft of its thread is
   *  saved, for the one it has can be the only place with these words. */
  private out = new Set<string>();
  /** Those that waited and were sent, or are being sent: a list that was asked for before that has them still. */
  private went = new Set<string>();
  /** Not on their way yet: until then they belong to the draft. */
  private soon = new Set<string>();
  /** For each thread the last that is said or queued: one after another, for each brings the draft without its own words. */
  private line = new Map<ThreadId, Promise<void>>();
  private n = 0;
  /** Threads this window has: only those does it save, or an old window would write over newer words. */
  private mine = new Set<ThreadId>([NEW]);
  /** Those of which mallee can't know, as the thread's file was lost: it hasn't their words until they are named to it. */
  private doubtful = new Set<string>();
  /** Threads whose first waiting one is tried again later. */
  private pausing = new Set<ThreadId>();
  private last: { open: Open; failed: boolean | undefined } | undefined;
  private notes: Record<ThreadId, Note[]>;
  private typed: Record<ThreadId, Typed>;
  /** What is chosen for the words in a box: over a reload it belongs to them still. */
  private chose: Record<ThreadId, Chosen>;
  /** Forks of which nobody knows whether they began, over a reload too: the same press again asks for the same one. */
  private forked: Record<ThreadId, Forked>;
  /** For the page of a new thread, once. */
  startsBeside: Beside | undefined;
  /** What a window before this one noted, until it is compared with what mallee has. */
  private prior: Record<ThreadId, Typed>;
  /** The keys among them that wait for no answer any more: their window is gone, or it was lost. */
  private former: Set<string>;
  /** Taken back though they may be there: the person saw that. */
  private anyway = new Set<string>();
  private loading = new Map<ThreadId, Promise<void>>();
  /** The last start, until it is known that it began. */
  private startPresses = new Map<ThreadId, StartPress>();
  /** The thread being started, or why it was not. */
  private beginnings = new Map<ThreadId, Begin>();
  beginAt(thread: ThreadId): Begin {
    return this.beginnings.get(thread) ?? { at: "idle" };
  }
  get begin(): Begin { return this.beginAt(NEW); }
  private readonly ask: Link["ask"];
  /** `now`: a box was changed by this and not by the person. Shown in the same moment, no key can fall between: a field
   *  gives all that it shows, and would undo it. */
  private readonly changed: (now: boolean) => void;
  private readonly memory: Memory;

  /** Ids of files that left the box with words that aren't answered: not shown there, whatever is read meanwhile. */
  private flying = new Set<string>();
  /** By the key of words that came back into the box: the files that went with them. Each draft that lets mallee forget the
   *  key names them, else they would be gone with it. */
  private gives: Record<string, string[]> = {};

  private readonly upload: Link["add"] | undefined;

  constructor(ask: Link["ask"], changed: (now: boolean) => void, memory: Memory, upload?: Link["add"]) {
    this.upload = upload;
    this.ask = ask;
    this.changed = changed;
    this.memory = memory;
    const { notes, typed, chose, forked, start, starts, gives } = this.remembered();
    this.gives = gives;
    this.chose = chose;
    this.forked = forked;
    this.notes = notes;
    this.typed = typed;
    this.prior = typed;
    this.former = new Set(Object.values(notes).flat().map((n) => n.key));
    for (const [box, press] of Object.entries({ ...(start && { [NEW]: start }), ...starts })) {
      this.startPresses.set(box, press);
      this.beginnings.set(box, { at: "maybe", error: "" });
    }
  }

  /** The start of which nobody knows whether it was done: only the very same is done once. */
  get undecided(): Start | undefined {
    return this.undecidedAt(NEW);
  }

  undecidedAt(thread: ThreadId): Start | undefined {
    return this.beginAt(thread).at === "maybe" ? this.startPresses.get(thread)?.params : undefined;
  }

  box(thread: ThreadId): Box {
    const { taking, done, asked, stale, lost, stays, told, began, ...box } = this.kept(thread);
    const waits = stays.filter((t) => !t.due && box.queue.some((w) => w.id === t.id && w.held === undefined));
    const says = [told, waits.some((t) => !t.sends) && STAYS, waits.some((t) => t.sends) && WAITS].filter(Boolean).join(" ");
    return { ...box, ...(says !== "" && { told: says }) };
  }

  /** The words here that mallee isn't known to have, for a window that has lost its thread: another one can't show them.
   *  `maybe`: they were on their way, and no answer came. `alone`: nothing else of the thread is shown, so with those sent. */
  held(thread: ThreadId, alone = false): Held[] {
    const box = this.kept(thread);
    const { saved = "", asked } = box;
    // (over a reload, and not compared yet with what mallee has)
    const noted = box.saved === undefined ? (this.prior[this.at(thread)]?.text ?? "") : "";
    const going = [...box.sent.filter((s) => alone && s.at !== "waits" && s.at !== "failed"), ...box.queue].filter((w) => this.out.has("key" in w ? w.key : w.id));
    const own = [...box.sent.filter((s) => s.from === undefined && (s.at === "waits" || s.at === "failed")), ...box.queue.filter((w) => this.soon.has(w.id)), { text: box.text }];
    return [
      ...going.map(({ text }) => ({ text, maybe: true, going: true as const })),
      ...(noted.trim() === "" ? [] : [{ text: noted, maybe: true }]),
      ...own.filter(({ text }) => text.trim() !== "" && text !== saved && !has(saved, text)).map((w) => ({ text: w.text, maybe: ("there" in w && w.there === true) || asked.some((a) => has(a.text, w.text)) })),
    ];
  }

  private at(thread: ThreadId): ThreadId {
    const name = this.names.get(thread);
    return name === undefined ? thread : this.at(name);
  }

  private kept(thread: ThreadId): Kept {
    const at = this.at(thread);
    const chosen = this.chose[at];
    return this.boxes.get(at) ?? (chosen || this.forked[at] ? { ...EMPTY, ...(chosen && { chosen }), ...(this.forked[at] && { error: LOOK }) } : EMPTY);
  }

  private set(thread: ThreadId, more: Partial<Kept>, typed = false): void {
    const before = this.kept(thread);
    const box = { ...before, ...more };
    this.boxes.set(this.at(thread), box);
    if (box.chosen !== before.chosen) {
      const { [this.at(thread)]: _, ...others } = this.chose;
      this.chose = box.chosen ? { ...others, [this.at(thread)]: box.chosen } : others;
      this.remember();
    }
    // (the words are gone from the box: there is nothing to press again)
    if (before.text !== "" && box.text === "" && !box.forks) this.forks(this.at(thread), undefined);
    this.typing(this.at(thread), box);
    this.changed(!typed && box.text !== before.text);
  }

  private forks(at: ThreadId, forked: Forked | undefined): void {
    const { [at]: was, ...others } = this.forked;
    if (!was && !forked) return;
    this.forked = forked ? { ...others, [at]: forked } : others;
    this.remember();
  }

  // --- What outlasts this window

  private remember(): void {
    this.memory.write(JSON.stringify({ notes: this.notes, typed: this.typed, chose: this.chose, forked: this.forked, gives: this.gives, starts: Object.fromEntries([...this.startPresses].filter(([box]) => this.beginAt(box).at !== "failed")) } satisfies Remembered));
  }

  private remembered(): Remembered {
    try {
      const { notes = {}, typed = {}, chose = {}, forked = {}, start, starts, gives = {} } = JSON.parse(this.memory.read() ?? "{}") as Partial<Remembered>;
      return { notes, typed, chose, forked, gives, ...(start && { start }), ...(starts && { starts }) };
    } catch {
      return { notes: {}, typed: {}, chose: {}, forked: {}, gives: {} };
    }
  }

  private forget(keys: readonly string[]): void {
    if (!Object.values(this.notes).flat().some((n) => keys.includes(n.key))) return;
    this.notes = Object.fromEntries(Object.entries(this.notes).map(([t, all]) => [t, all.filter((n) => !keys.includes(n.key))] as const).filter(([, all]) => all.length > 0));
    this.remember();
  }

  /** It was opened, again after a lost connection too: what mallee keeps for it. */
  load(thread: ThreadId): Promise<void> {
    this.names.delete(thread); // it is really this one now
    return this.reads(thread);
  }

  /** `named` just now: a draft that isn't under that name yet is no reason to drop it here. */
  private reads(thread: ThreadId, named = false): Promise<void> {
    if (!named) this.names.delete(thread);
    this.mine.add(thread);
    this.set(thread, { worked: false, began: undefined, ...(!named && { stale: true }) });
    const loading = this.loads(thread, named).finally(() => this.loading.get(thread) === loading && this.loading.delete(thread));
    this.loading.set(thread, loading);
    return loading;
  }

  /** Whether it is known what was sent to it, once that was read. */
  async reached(thread: ThreadId): Promise<boolean> {
    await this.loaded(thread);
    return this.known(thread);
  }

  /** Until it is known, or can't be now, what mallee keeps for it. */
  private async loaded(thread: ThreadId): Promise<void> {
    for (let going = this.loading.get(this.at(thread)); going; going = this.loading.get(this.at(thread))) await going;
  }

  private async loads(thread: ThreadId, named: boolean): Promise<void> {
    await this.saving.get(thread);
    if (this.at(thread) !== thread) return; // (named meanwhile, it is read under that name)
    const before = this.kept(thread).saved;
    const former = (this.notes[thread] ?? []).filter((n) => this.former.has(n.key));
    const { n } = this;
    const start = this.startPresses.get(thread);
    const mine = [...former.map((f) => f.key), ...(start && this.beginAt(thread).at === "maybe" ? [start.key] : [])];
    const told = await this.ask("kept", { thread, ...(mine.length > 0 && { mine }) });
    // Something was written meanwhile: what was read can be older than that.
    if (n !== this.n || this.saving.has(thread) || this.at(thread) !== thread) return this.loads(thread, named);
    if ("error" in told) {
      if (told.code === "unsaved") {
        this.unread.set(thread, told.error);
        this.set(thread, { error: told.error });
      }
      // (else it is asked for as the thread is opened again)
      if (told.code === "unsaved" || told.code === "maybe") this.save(thread, BUSY);
      return;
    }
    // (what was said of not reading it is no longer so)
    if ([this.unread.get(thread), UNREAD].includes(this.kept(thread).error)) this.set(thread, { error: undefined });
    this.unread.delete(thread);
    this.stands(thread, told.result.files);
    const box = this.kept(thread);
    const typed = before === undefined ? this.prior[thread] : undefined;
    const { draft, queue, never = [] } = told.result;
    const takes = [...(typed?.takes ?? []).filter((t) => !box.takes.some((b) => b.id === t.id)).map(({ due, ...t }) => t), ...box.takes];
    if (takes.length > box.takes.length) this.set(thread, { takes });
    // (a "Go on" that was refused in another window is nobody's words)
    const idle = told.result.sent.filter((s) => s.failed !== undefined && s.from !== undefined && !box.sent.some((b) => b.key === s.key)).map((s) => s.key);
    const sent = told.result.sent.filter((s) => !typed?.done.includes(s.key) && !idle.includes(s.key));
    // (failed ones are let go of with the next draft, which has to name their files)
    for (const s of sent) if (s.failed !== undefined && s.files) this.gives[s.key] = s.files.map((f) => f.id);
    const none = (key: string): boolean => never.includes(key);
    for (const { key } of former) this.out.delete(key);
    const gone = box.queue.filter((w) => none(w.id));
    const back = gone.map((w) => w.text);
    // (the words of these are only here: beside the box, and named with the next draft)
    const doubt = former.filter((f) => f.from === undefined && told.result.doubt?.includes(f.key));
    for (const { key } of doubt) this.doubtful.add(key);
    const beside = doubt.filter((f) => !box.sent.some((s) => s.key === f.key)).map(({ key, text }): Sent => ({ key, text, at: "maybe", through: 0 }));
    this.set(thread, { queue: this.withMine(box, queue), sent: [...beside, ...this.withTheirs(thread, box, sent, none)], taking: box.taking.filter((id) => queue.some((w) => w.id === id)), done: [...box.done, ...(typed?.done ?? []), ...never, ...idle, ...sent.filter((s) => s.failed !== undefined && !this.out.has(s.key)).map((s) => s.key)] });
    if (this.others(thread, told.result, gone)) {
      this.set(thread, { text: words(...back, this.kept(thread).text) });
      let again = false;
      await this.saves(thread, this.joins(thread, told.result, former, gone).then((done) => void (again = done)));
      return again ? this.loads(this.at(thread), named) : undefined;
    }
    // (saved meanwhile: what was read is older than that)
    // (and with one on its way it is what that made of it)
    if (box.saved === before && !((this.notes[this.at(thread)] ?? []).some((w) => this.out.has(w.key)) && before !== undefined)) {
      // Mallee has neither to say of these, so another window is done with them, and put them back: that draft looks like the
      // one there was here before they went, and is the newest.
      const given = former.filter((n) => n.from === undefined && !none(n.key) && !told.result.sent.some((s) => s.key === n.key) && !queue.some((w) => w.id === n.key) && has(draft, n.text)).map((n) => n.key);
      // Those that never went are in the draft, unless their window was gone before it was saved.
      const lost = former.filter((n) => n.from === undefined && none(n.key) && !n.unsure && !box.sent.some((s) => s.key === n.key) && !box.queue.some((w) => w.id === n.key)).reduce((d, n) => restored(d, n.text), given.length > 0 ? both(draft, typed?.text ?? "") : noted(draft, typed, queue));
      const { [thread]: _, ...prior } = this.prior;
      this.prior = prior;
      this.set(thread, { saved: draft, asked: [], stale: false, lost: told.result.lost, ...this.joined(thread, box, lost, named, given, queue, before !== undefined && told.result.lost !== box.lost) });
    }
    // (another window put them back: they have come with its draft)
    const now = this.kept(thread).text;
    const missing = back.filter((b) => has(box.text, b) || !has(now, b));
    if (missing.length > 0) this.set(thread, { text: words(...missing, now) });
    this.forget(former.filter((n) => !doubt.includes(n)).map((n) => n.key));
    // (a start that nobody knows of can have begun: then it is in no draft, and mallee has no more word of it here)
    const its = this.kept(thread);
    if (start && this.startPresses.get(thread) === start && none(start.key)) {
      // It surely didn't: the next press is another one.
      this.startPresses.delete(thread);
      this.beginnings.delete(thread);
      this.remember();
    } else if (start && this.beginAt(thread).at === "maybe" && its.text !== start.params.text && !its.sent.some((s) => s.key === start.key)) {
      this.set(thread, { sent: [...its.sent, { key: start.key, text: start.params.text, at: "maybe", through: 0 }] });
    }
    this.tells(thread, told.result);
    this.save(thread, 0);
    // The turns may be here already, and an agent at rest says nothing more.
    this.looksAgain(thread);
  }

  /** What became of those that were to be taken back, by what mallee keeps. That it went is said only where mallee took the
   *  take-back and had nothing to give back: one that somebody else took out stands in `sent`, and says itself that it is doubtful. */
  private tells(thread: ThreadId, { draft, queue, sent }: Calls["kept"]["result"]): void {
    const { takes, taking, stays, text } = this.kept(thread);
    const known = [...takes.filter((t) => !t.due && !taking.includes(t.id)), ...stays];
    if (known.length === 0) return;
    const says = known.flatMap(({ id, text: words, out }) => {
      if (queue.some((w) => w.id === id) || sent.some((s) => s.key === id)) return [];
      if (out) return [WENT];
      return has(draft, words) || has(text, words) ? [] : [MAYBE];
    });
    this.set(thread, { takes: takes.filter((t) => !known.includes(t)), stays: known.filter((t) => queue.some((w) => w.id === t.id)).map(({ due, ...t }) => t), ...(says.length > 0 && { told: [...new Set(says)].join(" ") }) });
  }

  /** The answer to a take-back. `own`: what was in the box beside them. */
  private answers(thread: ThreadId, ids: readonly string[], own: string, told: true | { draft: string }): void {
    const { takes } = this.kept(thread);
    if (takes.length === 0) return;
    this.set(thread, { takes: takes.flatMap((t) => (!ids.includes(t.id) ? [t] : told === true ? [] : [times(told.draft, t.text) > times(own, t.text) ? t : { ...t, out: true as const }])) });
  }

  /** What was told of a take-back was seen. */
  seen(thread: ThreadId): void {
    this.set(thread, { told: undefined, stays: [] });
  }

  /** Whether another window wrote there, and something is new here too. */
  private others(thread: ThreadId, { draft, queue, lost }: Calls["kept"]["result"], gone: readonly Waiting[]): boolean {
    const box = this.kept(thread);
    const prior = box.saved === undefined ? this.prior[thread] : undefined;
    const known = [...(prior?.over ?? []), ...box.asked];
    const own = words(prior?.text ?? "", ...gone.map((w) => w.text), this.unsent(box));
    if (draft === "" || draft === box.saved || draft === own || which(known, draft, queue)) return false;
    // (all that is here stands there too)
    const back = this.all(thread, box).back;
    const said = words(own, ...[...back].flatMap(([id, text]) => ([...queue, ...gone].some((w) => w.id === id) ? [] : [text])));
    if (said !== "" && both(draft, said) === draft) return false;
    // (words of this window that somebody copied over there stand there once: mallee can't know that they are the same)
    if (!this.over(thread, box).some((o) => has(draft, o)) && without(own, [draft]) !== own) return false;
    return prior !== undefined || box.asked.length > 0 || own !== (box.saved ?? "") || (box.saved !== undefined && lost !== box.lost);
  }

  /** Mallee joins the two, as it does with each draft: what was read is none this window knows of. */
  private async joins(thread: ThreadId, { draft, queue, never = [] }: Calls["kept"]["result"], former: readonly Note[], gone: readonly Waiting[]): Promise<boolean> {
    const box = this.kept(thread);
    // (on their way as this window was loaded again, and never there: only its note has them)
    const lost = former.filter((f) => never.includes(f.key) && !box.sent.some((s) => s.key === f.key) && !box.queue.some((w) => w.id === f.key));
    const over = this.over(thread, box);
    // (one that stands there as it is stays there, where mallee takes nothing of this window's out)
    const stands = (text: string): boolean => has(draft, text) && !over.some((o) => o.trim() !== "" && has(draft, o));
    const typed = box.saved === undefined ? (this.prior[thread]?.text ?? "") : "";
    // (one that was not on its way yet is in what was typed as well)
    const noted = words(...lost.filter((f) => !f.unsure && f.from === undefined && !gone.some((w) => w.id === f.key) && !stands(f.text) && !has(typed, f.text)).map((f) => f.text), typed);
    const { back, done } = this.all(thread, box);
    // (it waits still; or never got there, and is in the box again, or noted)
    for (const id of back.keys()) if ([...queue, ...gone].some((w) => w.id === id) || lost.some((f) => f.key === id)) back.delete(id);
    const own = words(noted, this.unsent(box));
    const said = words(own, ...back.values());
    const asked: Asked = { text: said, ...(back.size > 0 && { back: [...back.values()], ids: [...back.keys()] }) };
    this.set(thread, { asked: [...box.asked, asked] });
    const ask = (more: { unqueue?: string[] }) => this.ask("draft", { thread, text: said, over, ...(done.length > 0 && { done }), ...this.named(done), ...more, n: ++this.n });
    let told = await ask(back.size > 0 ? { unqueue: [...back.keys()] } : {});
    // (mallee was started again since, and knows nothing of a take-back before)
    if ("error" in told && told.code === "changed" && back.size > 0) told = await ask({});
    if ("error" in told) {
      const at = this.at(thread);
      if (nothingSent(told.code)) this.set(at, { asked: this.kept(at).asked.filter((a) => a !== asked) });
      this.save(at, BUSY);
      return false;
    }
    const now = told.result === true ? said : told.result.draft;
    const at = this.at(thread);
    this.answers(at, [...back.keys()], own, told.result);
    const its = this.kept(at);
    const mine = words(noted, its.text);
    const { [at]: _, ...prior } = this.prior;
    this.prior = prior;
    this.set(at, { saved: now, asked: [], taking: [], done: its.done.filter((k) => !done.includes(k)), text: puts(now, said, words(mine, ...back.values())) ?? puts(now, own, mine) ?? both(now, mine) });
    for (const { key } of lost) this.out.delete(key);
    this.forget(lost.map((f) => f.key));
    return true;
  }

  /** What was sent, with what mallee has of it from another window. Compared with the turns first: said to be doubtful
   *  only if none has it after a while. */
  private withTheirs(thread: ThreadId, box: Kept, theirs: readonly Said[], never: (key: string) => boolean): Sent[] {
    const mine = box.sent.flatMap((s): Sent[] => {
      // (the one it was sent in place of is still there, and as doubtful as it was)
      if (never(s.key)) return s.unsure && theirs.some((t) => t.key === s.instead) ? [] : [{ ...s, at: "failed", error: "It didn’t reach Mallee." }];
      const its = theirs.find((t) => t.key === s.key);
      if (!its || this.out.has(s.key) || s.at === "failed") return [s];
      if (its.failed !== undefined) return [{ ...s, at: "failed", there: true, error: its.failed }];
      return [its.through !== undefined && s.at === "maybe" ? { ...s, at: "sent", through: its.through, late: true } : s];
    });
    // (this window's own start is still in the box: pressed again it is the same one)
    const news = theirs.filter((s) => !(this.own(s.key) && box.text === s.text && (s.text !== "" || box.files?.length)) && !box.done.includes(s.key) && !mine.some((m) => m.key === s.key || m.instead === s.key));
    for (const s of news) {
      if (s.failed !== undefined) continue;
      setTimeout(() => void this.doubts(thread, s), LATE);
    }
    return [...news.map(({ key, text, files, seen, through, failed, from, age, with: to }): Sent => ({ key, text, ...(files && { files }), through: through ?? seen, ...(to && { with: to }), ...(age !== undefined && { left: Date.now() - age }), ...(from !== undefined && { from }), ...(failed === undefined ? { at: "sent" } : { at: "failed", there: true, error: failed }) })), ...mine];
  }

  /** One from another window that no turn has yet. That window heard no answer, but mallee may know by now. */
  private async doubts(thread: ThreadId, { key, through }: Said): Promise<void> {
    const stands = (): boolean => this.kept(thread).sent.some((s) => s.key === key && s.at === "sent");
    if (!stands()) return;
    if (through !== undefined) return this.mark(key, { late: true });
    this.mark(key, { at: "maybe" });
    await this.reads(this.at(thread));
  }

  /** What waits, with what is on its way there. */
  private withMine(box: Kept, theirs: readonly Waiting[]): Waiting[] {
    return [...theirs.filter((w) => !this.went.has(w.id)), ...box.queue.filter((w) => (this.out.has(w.id) || this.soon.has(w.id)) && !theirs.some((t) => t.id === w.id))];
  }

  /** The box, once mallee's draft is known. */
  private joined(thread: ThreadId, box: Kept, draft: string, named: boolean, given: readonly string[], queue: readonly Waiting[], gone: boolean): Partial<Kept> {
    const mine = this.unsent(box);
    if (given.length === 0) {
      if (draft === mine) return {};
      const was = which(box.asked, draft, queue);
      if (was?.back !== undefined) return { text: words(box.text, ...was.back) };
      if (was || draft === box.saved || (named && draft === "")) return {};
    }
    // (its file was lost: what is here is the only copy, and is saved again)
    if (gone && draft === "") return {};
    // Written in both places since: both stay.
    if (draft === "" && mine !== (box.saved ?? "")) return {};
    // (one that wasn't sent can have been copied over there)
    const sent = this.kept(thread).sent.filter((s) => !given.includes(s.key) && (s.at !== "failed" || !has(draft, s.text)));
    // (nor does the box have again what one that is still to go, or that didn't, takes along)
    const go = [...sent.filter((s) => s.at === "waits" || s.at === "failed"), ...box.queue.filter((w) => this.soon.has(w.id))].map((w) => w.text);
    const theirs = without(go.reduce((d, w) => around(d, w, "") ?? d, draft), go);
    return { sent, text: !gone && mine === (box.saved ?? "") ? theirs : both(theirs, box.text) };
  }

  /** Its agent named the conversation: what is here goes on under that name, as what mallee keeps already does. */
  rename(was: ThreadId, thread: ThreadId): void {
    const from = this.at(was);
    const box = this.boxes.get(from);
    if (from === thread) return;
    this.names.delete(thread);
    this.names.set(from, thread);
    const line = this.line.get(from);
    if (line) this.line.set(thread, line);
    const saving = this.saving.get(from);
    if (saving) void this.saves(thread, saving);
    this.wasCalled(from, thread);
    if (!box) return;
    clearTimeout(this.timers.get(from)?.timer);
    this.timers.delete(from);
    this.boxes.delete(from);
    this.set(thread, box);
    void this.reads(thread, true).then(() => box.worked && this.set(thread, { worked: true }));
  }

  /** What a window before this one noted under the older name is this thread's. */
  wasCalled(was: ThreadId, thread: ThreadId): void {
    if (was === thread) return;
    const { [was]: notes, ...others } = this.notes;
    if (notes) this.notes = { ...others, [thread]: [...(others[thread] ?? []), ...notes] };
    const moved = <T,>(all: Record<ThreadId, T>): Record<ThreadId, T> => {
      const { [was]: old, ...rest } = all;
      return old ? { [thread]: old, ...rest } : all;
    };
    this.typed = moved(this.typed);
    this.prior = moved(this.prior);
    this.chose = moved(this.chose);
    this.forked = moved(this.forked);
    this.remember();
  }

  /** The draft: what surely wasn't sent, and nothing else. */
  private unsent(box: Kept): string {
    return words(...box.sent.filter((s) => s.from === undefined && (s.at === "waits" || s.at === "failed")).map((s) => s.text), ...box.queue.filter((w) => this.soon.has(w.id)).map((w) => w.text), box.text);
  }

  private save(thread: ThreadId, wait: number): void {
    const at = this.at(thread);
    const was = this.timers.get(at);
    const due = Date.now() + wait;
    if (was && was.due <= due) return;
    clearTimeout(was?.timer);
    const timer = setTimeout(() => {
      this.timers.delete(at);
      const now = this.at(at);
      if (this.going(now)) return wait < PAUSE || this.saving.has(now) ? this.save(now, PAUSE) : void this.saves(now, this.meanwhile(now));
      if (this.saving.has(now) && this.kept(now).taking.length > 0) return wait < PAUSE || this.twice.has(now) ? this.save(now, PAUSE) : void this.beside(now);
      if (!this.known(now) && this.mine.has(now) && !this.loading.has(now)) void this.reads(now);
      else void this.write(at);
    }, wait);
    this.timers.set(at, { timer, due });
  }

  /** One at a time: an older draft must not arrive after a newer one. */
  private write(thread: ThreadId): Promise<void> {
    const at = this.at(thread);
    const now = this.saving.get(at);
    return now ?? this.saves(at, this.writeAll(at));
  }

  /** What was typed since doesn't wait for the answer to the words on their way. They are named: those that aren't there by now
   *  are the draft's again and never go, and that is what they are answered. */
  private async meanwhile(thread: ThreadId): Promise<void> {
    const box = this.kept(thread);
    const text = this.unsent(box);
    const left = this.unanswered(thread);
    if (!this.known(thread) || !this.mine.has(thread) || box.taking.length > 0 || left.length === 0 || text === (box.asked.at(-1)?.text ?? box.saved)) return;
    const given = words(...left.map((l) => l.text), text);
    const asked: Asked[] = [{ text }, { text: given }];
    const over = this.over(thread, box);
    const done = this.replaced(box, left);
    this.set(thread, { asked: [...box.asked, ...asked] });
    const told = await this.ask("draft", { thread, text, over, ...(done.length > 0 && { done }), ...this.named(done), left, n: ++this.n });
    const at = this.at(thread);
    if ("error" in told) {
      if (nothingSent(told.code)) this.set(at, { asked: this.kept(at).asked.filter((a) => !asked.includes(a)) });
      if (told.code !== "stream" && told.code !== "changed") this.save(at, BUSY);
      return;
    }
    // (another window's words are in it: they come into the box with the next one, which has them in no `over`)
    const now = told.result === true ? text : told.result.draft;
    if (now === text || now === given) this.set(at, { saved: now, asked: [] });
    if (!this.going(at)) this.save(at, 0);
  }

  /** Those that failed and are sent again: named in `left` with their new key, and nowhere else. */
  private replaced(box: Kept, left: readonly { key: string }[]): string[] {
    return box.sent.flatMap((s) => (s.instead !== undefined && left.some((l) => l.key === s.key) ? [s.instead] : []));
  }

  private saves(at: ThreadId, going: Promise<void>): Promise<void> {
    const now = going.finally(() => this.saving.get(at) === now && this.saving.delete(at));
    this.saving.set(at, now);
    return now;
  }

  /** A take-back that has no answer yet keeps nothing else waiting: all goes once more, with what was typed since, and mallee
   *  does it once. One at a time. */
  private async beside(thread: ThreadId): Promise<void> {
    this.twice.add(thread);
    // (what comes after waits for this one, and no more for the first)
    await this.saves(thread, this.writeAll(thread)).finally(() => this.twice.delete(thread));
  }

  private named(done: readonly string[]): { files?: string[] } {
    const files = done.flatMap((key) => this.gives[key] ?? []);
    return files.length > 0 ? { files } : {};
  }

  /** What mallee lets go of as it saves a draft. */
  private leaves({ done, taking }: Kept): { done?: string[]; files?: string[]; unqueue?: string[]; anyway?: true } {
    // (the list said that it may be there, and the person takes it back all the same)
    const anyway = taking.length > 0 && taking.every((id) => this.anyway.has(id));
    return { ...(done.length > 0 && { done: [...done] }), ...this.named(done), ...(taking.length > 0 && { unqueue: [...taking] }), ...(anyway && { anyway }) };
  }

  /** Whether it is known what mallee has. Not before that was read, nor after a take-back without an answer: written over,
   *  the only copy of those words could go. */
  private known(thread: ThreadId): boolean {
    const { saved, asked, taking, stale } = this.kept(thread);
    return saved !== undefined && !stale && (taking.length > 0 || !asked.some((a) => a.back !== undefined));
  }

  /** Whether a `say` or `queue` is on its way. */
  private going(thread: ThreadId): boolean {
    const box = this.kept(thread);
    return box.sent.some((s) => this.out.has(s.key)) || box.queue.some((w) => this.out.has(w.id));
  }

  private async writeAll(called: ThreadId): Promise<void> {
    for (;;) {
      await undefined; // (so that `write` has it before it ends)
      const thread = this.at(called);
      const box = this.boxes.get(thread);
      if (!box || !this.known(thread) || !this.mine.has(thread) || this.going(thread)) return;
      const { done, taking } = box;
      const goes = box.queue.filter((w) => taking.includes(w.id));
      const own = this.unsent(box);
      const text = words(own, ...goes.map((w) => w.text));
      const left = this.unanswered(thread);
      if (text === box.saved && box.asked.length === 0 && done.length === 0 && taking.length === 0 && left.length === 0) return;
      const asked: Asked = { text, ...(goes.length > 0 && { back: goes.map((w) => w.text), ids: goes.map((w) => w.id) }) };
      const over = this.over(thread, box);
      this.set(thread, { asked: [...box.asked, asked] });
      const told = await this.ask("draft", { thread, text, over, ...this.leaves(box), ...(left.length > 0 && { left }), n: ++this.n });
      const its = this.boxes.get(this.at(thread));
      if (its && taking.length > 0 && its.asked.at(-1) !== asked) {
        // (asked for again since: that one says how it stands. But that these are out of the queue is known)
        const out = its.taking.filter((id) => taking.includes(id));
        if ("error" in told || told.result !== true || out.length === 0) return;
        const now = its.queue.filter((w) => out.includes(w.id));
        // (nor do they go into the box once more with what has no answer yet)
        const less = ({ text, back = [], ids = [] }: Asked): Asked => {
          const rest = ids.flatMap((id, i) => (out.includes(id) ? [] : [{ id, words: back[i] ?? "" }]));
          return { text, ...(rest.length > 0 && { back: rest.map((r) => r.words), ids: rest.map((r) => r.id) }) };
        };
        this.answers(thread, out, own, true);
        this.set(thread, { taking: its.taking.filter((id) => !out.includes(id)), text: words(its.text, ...now.map((w) => w.text)), queue: its.queue.filter((w) => !now.includes(w)), asked: its.asked.map(less) });
        // The later one may never be answered: what is typed from here on doesn't wait for it, and mallee refuses it after a newer one.
        this.saving.delete(this.at(thread));
        this.twice.delete(this.at(thread));
        this.save(thread, 0);
        return;
      }
      if ("error" in told) {
        const at = this.at(thread);
        if (nothingSent(told.code)) this.set(at, { asked: this.kept(at).asked.filter((a) => a !== asked) });
        if (taking.length > 0) {
          // It still waits, or went, or it was done and only the answer was lost: mallee knows.
          // (the words of this error can be untrue of it: its row says that nobody knows yet, and `tells` what is read now)
          // (this one never left, but one before it can have: then nobody knows)
          const before = this.kept(at).asked.flatMap((a) => a.ids ?? []);
          this.set(at, { taking: [], ...(told.code === "stream" && { takes: this.kept(at).takes.map((t) => (taking.includes(t.id) && !before.includes(t.id) ? { ...t, off: true as const } : t)) }) });
          return void this.reads(at);
        }
        if (told.code === "maybe") return this.save(at, BUSY);
        // (not connected, or another window has the thread: joined with what is kept once this one has it, by `load`)
        if (told.code !== "stream" && told.code !== "changed") this.set(thread, { error: told.error });
        return;
      }
      for (const { key } of left) this.doubtful.delete(key);
      this.forget(left.map((l) => l.key));
      // (files that came back into the box with their words, here or out of the queue)
      if (this.named(done).files || goes.some((w) => w.files)) void this.counts(this.at(thread));
      this.answers(this.at(thread), taking, own, told.result);
      const now = this.boxes.get(this.at(thread));
      // (the answer to the one before can have put them into the box already)
      const back = goes.filter((w) => now?.taking.includes(w.id)).map((w) => w.text);
      const rest = (all: readonly string[], these: readonly string[]): string[] => all.filter((k) => !these.includes(k));
      if (now && told.result !== true) {
        // Another window wrote meanwhile, or one that was to be taken back went: this is what is kept.
        const { draft } = told.result;
        this.set(thread, { saved: draft, asked: [], done: rest(now.done, done), taking: rest(now.taking, taking), text: puts(draft, text, words(now.text, ...back)) ?? puts(draft, own, now.text) ?? both(draft, now.text) });
        this.forget(done);
        if (taking.length > 0) return void this.reads(this.at(thread));
        continue;
      }
      if (now) this.set(thread, { saved: text, asked: [], done: rest(now.done, done), taking: rest(now.taking, taking), text: words(now.text, ...back), queue: now.queue.filter((w) => !taking.includes(w.id)) });
      this.forget(done);
    }
  }

  /** It goes to another thread, or out of sight. */
  flush(): void {
    for (const thread of this.boxes.keys()) void this.write(thread);
  }

  /** The window closes. Nobody will hear an answer, so this goes past all that is on its way: with the words of each that has
   *  none yet, which are the draft's again if they never arrive. */
  closes(): void {
    for (const [thread, box] of this.boxes) {
      if (!this.mine.has(thread)) continue;
      const { text, back, done: had } = this.all(thread, box);
      const left = this.unanswered(thread);
      const start = this.startPresses.get(thread);
      if (start && this.beginAt(thread).at === "starting") left.push({ key: start.key, text: start.params.text });
      const ids = [...back.keys()];
      const done = [...had, ...this.replaced(box, left)];
      if (left.length === 0 && text === (box.saved ?? "") && box.asked.length === 0 && done.length === 0 && ids.length === 0) continue;
      const over = this.over(thread, box);
      const taken = ids.length > 0 && { back: [...back.values()], ids };
      this.set(thread, { asked: [...box.asked, { text, ...taken }, ...(left.length > 0 ? [{ text: words(...left.map((l) => l.text), text), ...taken }] : [])] });
      const { anyway } = this.leaves({ ...box, taking: ids });
      void this.ask("draft", { thread, text, over, ...(done.length > 0 && { done }), ...this.named(done), ...(ids.length > 0 && { unqueue: ids }), ...(anyway && { anyway }), ...(left.length > 0 && { left }), n: ++this.n });
    }
  }

  /** All of the box, with what a window before this one noted and mallee wasn't told of yet. `back`: asked back with no answer,
   *  it is asked back once more. (One whose `queue` has none yet is named in `left`, and nowhere else.) */
  private all(thread: ThreadId, box: Kept): { text: string; back: Map<string, string>; done: string[] } {
    const prior = box.saved === undefined ? this.prior[thread] : undefined;
    const own = this.beginAt(thread).at === "starting" && box.text === this.startPresses.get(thread)?.params.text ? "" : this.unsent(box);
    const back = new Map([...(prior?.over ?? []), ...box.asked].flatMap(({ ids = [], back = [] }) => ids.map((id, i) => [id, back[i] ?? ""] as const)));
    for (const w of box.queue) if (box.taking.includes(w.id) && !this.out.has(w.id)) back.set(w.id, w.text);
    return { text: words(prior?.text ?? "", own, ...back.values()), back, done: [...(prior?.done ?? []), ...box.done] };
  }

  /** Every text mallee can have here, as far as this window knows. With none of them there another one wrote, and mallee
   *  joins the two. So it goes with each draft, also where nothing was read yet. */
  private over(thread: ThreadId, { saved, asked }: Kept): string[] {
    const known = saved !== undefined ? [saved] : (this.prior[thread]?.over ?? []).map((o) => o.text);
    return [...new Set([...known, ...asked.map((a) => a.text)])];
  }

  // --- Sending

  type(thread: ThreadId, text: string, typed = true): void {
    // (before it is heard that it is open too: mallee refuses its draft where another window has it)
    if (!(this.last?.open.refused && this.at(this.last.open.thread) === this.at(thread))) this.mine.add(this.at(thread));
    this.set(thread, { text, error: undefined }, typed);
    this.save(thread, PAUSE);
  }

  /** Noted at every key, for a window can be gone before its draft is saved, or its save may not arrive. */
  private typing(thread: ThreadId, box: Kept): void {
    const { [thread]: was, ...others } = this.typed;
    // (before it is known what mallee has, it stands behind what a window before this one noted)
    const { text, over, done, takes = [] }: Typed = box.saved !== undefined ? { text: "", over: [{ text: box.saved }], done: [] } : (this.prior[thread] ?? { text: "", over: [], done: [] });
    const now: Typed = { text: words(text, this.unsent(box)), over: [...over, ...box.asked], done: [...done, ...box.done], ...(takes.length + box.takes.length > 0 && { takes: [...takes, ...box.takes] }) };
    const saved = now.done.length === 0 && now.takes === undefined && (box.saved === undefined ? now.text === "" && over.length === 0 : now.text === box.saved && box.asked.length === 0);
    if (saved && !was) return;
    this.typed = saved ? others : { ...others, [thread]: now };
    this.remember();
  }

  /** Sends what is in the box. False where nothing can go now. */
  send(open: Open, about?: StoryAbout, remarks?: string[]): boolean {
    const { text, chosen, queue, forks, adding } = this.kept(open.thread);
    if (!mayWrite(open) || (text.trim() === "" && !this.kept(open.thread).files?.length && !remarks?.length) || forks || adding || this.kept(open.thread).waits) return false;
    if (chosen && open.state) {
      const why = outdated(chosen, open.state);
      if (why !== undefined) return this.set(open.thread, { chosen: undefined, error: why }), false;
      // (it takes over at rest alone, and what waits is for the one before)
      if (chosen.to.agent !== open.state.agent && (open.state.busy || queue.length > 0)) return false;
    }
    this.set(open.thread, { text: "", error: undefined, told: undefined, stays: [], chosen: undefined });
    void this.say(open, text, undefined, undefined, chosen, this.takes(open.thread), about, remarks);
    return true;
  }

  private stands(thread: ThreadId, files: readonly Added[] = []): void {
    this.set(thread, { files: files.filter((f) => !this.flying.has(f.id)) });
  }

  // ponytail: in this window alone, a reload loses them; mallee's box takes a file only of an open thread
  private waited = 0;
  hold(thread: ThreadId, files: readonly File[]): void {
    const more = files.map((file) => ({ id: `waits-${++this.waited}`, name: file.name, size: file.size, file }));
    this.set(thread, { error: undefined, waits: [...(this.kept(thread).waits ?? []), ...more] });
  }

  /** Gives back what waits, all of it or the one, and lets go of it. */
  unhold(thread: ThreadId, id?: string): File[] {
    const all = this.kept(thread).waits ?? [];
    const out = all.filter((w) => id === undefined || w.id === id);
    if (out.length === 0) return [];
    this.set(thread, { waits: out.length === all.length ? undefined : all.filter((w) => !out.includes(w)) });
    return out.map((w) => w.file);
  }

  /** Files were pasted, dropped or chosen in this thread's box. */
  came(open: Open, up: boolean, files: readonly File[]): void {
    const { thread } = open;
    if (files.length === 0) return;
    const goes = filesGo(open, up);
    if (goes === "question") return this.refuse(thread, ANSWER_FIRST);
    if (goes === "cannot" || goes === "hold") this.hold(thread, files);
    if (goes === "cannot") this.refuse(thread, NO_FILES);
    if (goes === "cannot" || goes === "hold") return;
    const adds = open.state?.adds;
    if (adds === true) void this.add(thread, files);
    else this.refuse(thread, adds ?? NO_FILES);
  }

  /** How its thread stands is other than it was: what came too early goes once it can. Until then it is kept. */
  freed(open: Open, up: boolean): void {
    const goes = filesGo(open, up);
    if (!this.kept(open.thread).waits) return;
    if (goes === "cannot") this.refuse(open.thread, NO_FILES);
    if (goes === "add") this.came(open, up, this.unhold(open.thread));
  }

  /** A thread that waits for its files can be named anew while another one is looked at. */
  follow(rows: readonly { thread: ThreadId; was?: ThreadId }[]): void {
    for (const { thread, was } of rows) if (was !== undefined && this.kept(was).waits) this.rename(was, thread);
  }

  refuse(thread: ThreadId, why: string): void {
    this.set(thread, { error: why });
  }

  /** A line that no longer holds goes, if it is still the one that stands. */
  unsay(thread: ThreadId, why: string): void {
    if (this.kept(thread).error === why) this.set(thread, { error: undefined });
  }

  /** One after another, as mallee takes no more than two at once. */
  async add(thread: ThreadId, files: readonly File[]): Promise<void> {
    if (!this.upload || files.length === 0) return;
    const more = (by: number): void => this.set(thread, { adding: (this.kept(thread).adding ?? 0) + by || undefined });
    more(files.length);
    this.set(thread, { error: undefined });
    for (const file of files) {
      // (mallee's own limit, said before the bytes go)
      const told = file.size > BIG
        ? { error: this.newLayout ? "That picture is over 20 MB." : `${file.name} is too big: at most 20 MB. It wasn’t added.` }
        : this.newLayout && !/^image\/(png|jpeg|gif|webp)$/.test(file.type)
          ? {error:"That isn't a picture Mallee can send."}
          : await this.upload(this.at(thread), file);
      if ("error" in told) this.set(thread, { error: told.error });
      else this.set(thread, { files: [...(this.kept(thread).files ?? []).filter((f) => f.id !== told.result.id), told.result] });
      more(-1);
    }
  }

  /** What goes with the words that are sent now: it leaves the box at the press, so that a second press can't take it too. */
  private takes(thread: ThreadId, files: readonly Added[] = this.kept(thread).files ?? []): readonly Added[] {
    for (const f of files) this.flying.add(f.id);
    if (files.length > 0) this.set(thread, { files: (this.kept(thread).files ?? []).filter((f) => !this.flying.has(f.id)) });
    return files;
  }

  /** The files of words that surely didn't go are the box's again. Mallee has them there from the next draft on, which
   *  lets go of the words. */
  private returns(thread: ThreadId, key: string, files: readonly Added[] = []): void {
    if (files.length === 0) return;
    this.gives[key] = files.map((f) => f.id);
    this.remember();
    for (const f of files) this.flying.delete(f.id);
    this.set(thread, { files: [...(this.kept(thread).files ?? []).filter((f) => !files.some((o) => o.id === f.id)), ...files] });
  }

  /** After its words were answered, or weren't: mallee says what is in the box. */
  private async unflies(thread: ThreadId, files: readonly Added[]): Promise<void> {
    if (files.length === 0) return;
    // (those that came back are shown already, and mallee has them there only once the draft that names them is taken)
    if (files.filter((f) => this.flying.delete(f.id)).length > 0) await this.counts(thread);
  }

  /** Mallee says what is in the box. */
  private async counts(thread: ThreadId): Promise<void> {
    const told = await this.ask("kept", { thread: this.at(thread) });
    if ("result" in told) this.stands(thread, told.result.files);
  }

  /** Takes one out of the box. It stays there until mallee has said so. */
  async unadd(thread: ThreadId, id: string): Promise<void> {
    const told = await this.ask("unadd", { thread: this.at(thread), id });
    if ("error" in told) return this.set(thread, { error: told.error });
    // (taken out: no draft brings it back)
    for (const [key, ids] of Object.entries(this.gives)) this.gives[key] = ids.filter((i) => i !== id);
    this.remember();
    this.set(thread, { files: this.kept(thread).files?.filter((f) => f.id !== id) });
  }

  /** What the words in the box are to go to, or nothing else any more. */
  choose(thread: ThreadId, chosen: Chosen | undefined): void {
    this.set(thread, { chosen, error: undefined });
  }

  /** A helper goes on with the conversation in the same folder, and with the words in the box. Mallee keeps none of them for
   *  it, so they leave the box only once it runs. */
  async fork(open: Open): Promise<void> {
    const { thread, state } = open;
    const { text, forks } = this.kept(thread);
    if (!state?.target || !mayWrite(open) || state.busy || text.trim() === "" || forks || this.kept(thread).waits) return;
    const params: Calls["fork"]["params"] = { thread: this.at(thread), target: state.target, text, from: { agent: state.agent, model: state.model, effort: state.effort } };
    const asked = JSON.stringify(params);
    const before = this.forked[params.thread];
    const key = before?.asked === asked ? before.key : crypto.randomUUID();
    this.set(thread, { forks: true, error: undefined });
    this.forks(params.thread, { key, asked }); // (the page can be loaded again before it is answered)
    const told = await this.ask("fork", params, key);
    if ("error" in told) {
      if (told.code !== "maybe") this.forks(this.at(thread), undefined);
      return this.set(thread, { forks: undefined, error: told.code === "maybe" ? LOOK : told.error });
    }
    this.forks(this.at(thread), undefined);
    const now = this.kept(thread).text;
    this.type(thread, now === text ? "" : without(now, [text]), false); // (what was written since stays)
    this.set(thread, { forks: undefined, moved: told.result.thread });
  }

  /** The agent's own command, sent as a message: at work it waits like one. What stands in the box stays there. */
  compact(open: Open): void {
    const { text, forks } = this.kept(open.thread);
    if (!open.state?.target || !mayWrite(open) || forks) return;
    if (open.state.busy) void this.waits(open.thread, open.state.target, COMPACT, text, "");
    else void this.say(open, COMPACT);
  }

  /** Its agent ended before it was done: these words start it again where it was. */
  goOn(open: Open): void {
    const { sent, goes } = this.kept(open.thread);
    const from = goesFrom(open);
    if (from !== undefined && mayWrite(open) && sent.length === 0 && !goes?.length) void this.say(open, "Go on from where you stopped.", undefined, from);
  }

  /** What the person wrote in it that no agent is known to have, for where it can't be sent from any more. `sure`: none of
   *  it was sent. Else it says so, or the person sends it twice. */
  unsaid(thread: ThreadId): { text: string; sure: boolean } {
    const at = this.at(thread);
    const { sent, queue, text, saved } = this.kept(thread);
    const left = sent.filter((s) => s.from === undefined);
    // (over a reload, and not compared yet with what mallee has)
    const noted = saved === undefined ? (this.prior[at]?.text ?? "") : "";
    // (on their way as this window was loaded again: only the note has them)
    const former = (this.notes[at] ?? []).filter((n) => n.from === undefined && !sent.some((s) => s.key === n.key) && !queue.some((w) => w.id === n.key));
    // (a start keeps its words in the box, and can have begun)
    const start = this.beginAt(at).at !== "failed" ? this.startPresses.get(at) : undefined;
    const begun = start && !sent.some((s) => s.key === start.key) && !has(words(noted, text), start.params.text) ? [start.params.text] : [];
    return {
      text: words(...former.filter((n) => !has(noted, n.text)).map((n) => n.text), ...begun, noted, ...left.map((s) => s.text), ...queue.map((w) => w.text), text),
      sure: start === undefined && former.length === 0 && noted.trim() === "" && left.every((s) => s.at === "waits" || s.at === "failed") && queue.every((w) => w.held === undefined && !this.out.has(w.id)),
    };
  }

  /** Threads with words that mallee isn't known to have: gone with this window. */
  unsaved(): ThreadId[] {
    return [...new Set([...Object.keys(this.typed), ...Object.keys(this.notes), ...this.startPresses.keys()])];
  }

  private goes(thread: ThreadId, key: string): Pick<Kept, "goes"> {
    return this.last?.failed && this.at(this.last.open.thread) === this.at(thread) ? { goes: [...(this.kept(thread).goes ?? []), key] } : {};
  }

  /** `old`: the one these words were sent as before, which goes in the same write as they are sent. */
  private async say(open: Open, text: string, old?: Sent, from = old?.from, chosen?: Chosen, files: readonly Added[] = old?.files ?? [], about = old?.about, remarks = old?.remarks): Promise<void> {
    const { thread } = open;
    this.takes(thread, files); // (sent again, they can stand in the box meanwhile)
    const sent: Sent = { ...(remarks?.length && {remarks}), ...(about&&{about}), key: crypto.randomUUID(), text, at: old?.at === "maybe" ? "sending" : "waits", through: lastOf(open), ...(old && { instead: old.key }), ...(old?.at === "maybe" && { unsure: true as const }), left: (old?.at === "failed" ? old.left : undefined) ?? Date.now(), ...(from !== undefined && { from }), ...(old?.with && { with: old.with }), ...(chosen && { with: chosen.to }), ...(files.length > 0 && { files: [...files] }) };
    this.note(thread, sent.key, text, sent.unsure, from);
    this.set(thread, { sent: [...this.kept(thread).sent, sent], ...this.goes(thread, sent.key) });
    await this.inLine(thread, () => this.says(open, sent, old, chosen));
    await this.unflies(thread, files);
  }

  private async says(open: Open, sent: Sent, old: Sent | undefined, chosen?: Chosen): Promise<void> {
    const { state, thread } = open;
    const { text } = sent;
    const target = state?.target;
    // Words and choice are in the box together again: the next press is the same one.
    const returns = (error: string): void => {
      this.out.delete(sent.key);
      this.back(thread, sent.key);
      this.set(thread, { error, chosen: this.kept(thread).chosen ?? chosen });
    };
    // First where a lost window finds them, then on their way.
    if (!(await this.ready(thread))) return chosen ? returns(UNREAD) : this.mark(sent.key, { at: sent.unsure ? "maybe" : "failed", error: UNREAD });
    this.out.add(sent.key);
    this.mark(sent.key, { at: "sending" });
    const box = this.kept(thread);
    // (before its own words are out of it: another window's stay in the box)
    const over = this.over(thread, box);
    const draft = this.leavesDraft(thread);
    const asked = Date.now();
    // (a key whose files don't go with these words waits for the next draft, which names them)
    const done = [...box.done, ...(old ? [old.key] : [])].filter((key) => this.gives[key]?.every((id) => sent.files?.some((f) => f.id === id)) ?? true);
    const source=storyKey(open);
    const params = { thread: this.at(thread), text, ...(sent.files && { files: sent.files.map((f) => f.id) }), draft: draft.text, over, seen: sent.through, ...(done.length > 0 && { done }), ...(target && { target }), ...((!target || chosen) && state && sent.with && { with: sent.with, ...(chosen?.never_asks && { never_asks: true as const }), ...(chosen?.ends_programs && { ends_programs: true as const }), from: { agent: state.agent, model: state.model, effort: state.effort } }), ...(state?.busy && { steer: true as const }), ...(old?.at === "failed" && old.left !== undefined && { again: Date.now() - old.left }), ...(sent.from !== undefined && { goes_on: sent.from }), n: ++this.n };
    const {files,with:choice,steer,...base}=params;
    const told = await this.ask("say", source ? {...base,...(sent.remarks && {remarks:sent.remarks}),...(sent.about&&{about:sent.about}),thread:source,key:sent.key,how:steer?"steer":"now",
      ...(files&&{pictures:files}),...(choice&&{model:choice})} : params,sent.key);
    if("result" in told && told.result.before){
      const card=told.result.before;
      this.back(thread,sent.key);
      if(this.newLayout)this.set(thread,{before:{card,key:sent.key,text:sent.text}});
      else this.set(thread,{told:[card.title,...card.steps].join(" · ")});
      this.out.delete(sent.key);
      return;
    }
    if(source && sent.remarks)refreshRemarks(source);
    // (refused before it was kept as sent, the draft is still the one before)
    if ("result" in told) this.set(thread, { ...this.drafted(thread, draft), done: this.kept(thread).done.filter((k) => !done.includes(k)) });
    if (chosen && "error" in told && nothingSent(told.code)) returns(told.error);
    else this.settle(thread, sent, told);
    if ("result" in told && told.result.thread !== undefined) {
      // They stand in the thread of the one that took over: this conversation never shows them.
      const box = this.kept(thread);
      this.set(thread, { moved: told.result.thread, sent: box.sent.filter((s) => s.key !== sent.key), done: [...box.done, sent.key] });
    }
    this.save(thread, 0); // (none was saved while it was on its way)
    if ("result" in told) this.late(thread, asked);
  }

  /** Whether words may go: only where it is known what mallee has, for they take a draft with them that replaces it. Where
   *  that can't be read, twice, the words wouldn't be kept there either. */
  private async ready(thread: ThreadId): Promise<boolean> {
    await this.loaded(thread);
    if (!this.known(thread)) await this.reads(this.at(thread));
    await this.loaded(thread);
    await this.write(thread);
    return this.known(thread);
  }

  /** It can have been sent twice, the second time long after: another window can have written before it came. */
  private late(thread: ThreadId, asked: number): void {
    // (another window that took the thread meanwhile keeps it: to read makes it this one's)
    if (Date.now() - asked < TWICE || !this.mine.has(this.at(thread))) return;
    const { worked } = this.kept(thread);
    void this.reads(this.at(thread), true).then(() => {
      if (!worked) return;
      this.set(thread, { worked });
      this.looksAgain(thread);
    });
  }

  /** Words went, and their draft with them: mallee has it, but where one was saved since. */
  private drafted(thread: ThreadId, draft: Asked): Partial<Kept> {
    return this.kept(thread).asked.at(-1) === draft ? { saved: draft.text, asked: [] } : {};
  }

  /** The draft that goes with a `say` or `queue`: what is left. */
  private leavesDraft(thread: ThreadId): Asked {
    const box = this.kept(thread);
    const draft: Asked = { text: this.unsent(box) };
    this.set(thread, { asked: [...box.asked, draft] });
    this.due(thread);
    return draft;
  }

  /** All of the box goes with what is asked now. A save due from before would be there right after it, or before it, and stop it. */
  private due(thread: ThreadId): void {
    const at = this.at(thread);
    clearTimeout(this.timers.get(at)?.timer);
    this.timers.delete(at);
  }

  /** Each `say` and `queue` on its way, but for one in the place of another that still stands there. */
  private unanswered(thread: ThreadId): { key: string; text: string }[] {
    const at = this.at(thread);
    // (before `kept` was read, those of the window before this one too, but for one that is still in what was typed)
    const former = (n: Note): boolean => this.kept(at).saved === undefined && this.former.has(n.key) && !has(this.prior[at]?.text ?? "", n.text);
    return (this.notes[at] ?? []).filter((n) => (((this.out.has(n.key) || former(n)) && !n.unsure) || this.doubtful.has(n.key)) && n.from === undefined).map(({ key, text }) => ({ key, text }));
  }

  private inLine(thread: ThreadId, work: () => Promise<void>): Promise<void> {
    const at = this.at(thread);
    const now = (this.line.get(at) ?? Promise.resolve()).then(work);
    this.line.set(at, now);
    return now;
  }

  private note(thread: ThreadId, key: string, text: string, unsure?: true, from?: string): void {
    const at = this.at(thread);
    this.notes = { ...this.notes, [at]: [...(this.notes[at] ?? []), { key, text, ...(unsure && { unsure }), ...(from !== undefined && { from }) }] };
    this.remember();
  }

  private settle(thread: ThreadId, { key, unsure, from }: Sent, told: { result: { through: number } } | { error: string; code?: Code }): void {
    if ("error" in told) {
      const why = told.code !== "maybe" && { error: told.error };
      if (told.code === "command" && !unsure) {
        // No agent is to have it: to try again makes no sense. It is the draft's again, and mallee never had it.
        this.out.delete(key);
        this.back(thread, key);
        return this.set(thread, { error: told.error, goes: this.kept(thread).goes?.filter((k) => k !== key) });
      }
      if (nothingSent(told.code) && !unsure) {
        this.out.delete(key);
        if (from !== undefined) {
          // Said by the button: it goes, and comes back where nobody has gone on from there.
          this.forget([key]);
          const { sent, done, goes } = this.kept(thread);
          return this.set(thread, { sent: sent.filter((s) => s.key !== key), done: [...done, key], error: told.error, ...(told.code !== "went_on" && { goes: goes?.filter((k) => k !== key) }) });
        }
        return this.mark(key, { at: "failed", ...(told.code !== undefined && !UNKEPT.includes(told.code) && { there: true }), ...why });
      }
      // Nobody knows, or not of the one before. Whether mallee has the words at all it says itself.
      this.mark(key, { at: "maybe", ...why });
      return this.lost(thread, key);
    }
    this.out.delete(key);
    const { through = 0 } = this.kept(thread).sent.find((s) => s.key === key) ?? {};
    this.mark(key, { at: "sent", through: Math.max(through, told.result.through) });
    this.forget([key]);
    setTimeout(() => this.mark(key, { late: true }), LATE);
  }

  /** No answer came: mallee is asked what became of it, now or once it is there again. */
  private lost(thread: ThreadId, key: string): void {
    this.former.add(key);
    void this.reads(this.at(thread));
  }

  private mark(key: string, more: Partial<Sent>): void {
    for (const [thread, box] of this.boxes) {
      if (!box.sent.some((s) => s.key === key)) continue;
      if (more.at === "failed") this.returns(thread, key, box.sent.find((s) => s.key === key)?.files);
      this.set(thread, { sent: box.sent.map((s) => (s.key === key ? { ...s, ...more } : s)), ...(more.at === "failed" && { done: [...box.done, key], goes: box.goes?.filter((k) => k !== key) }) });
      if (more.at === "failed") this.forget([key]); // (its words are the draft's again, and noted with it)
      this.save(thread, 0);
    }
  }

  /** Words that did not go, sent again: a new press. */
  again(open: Open, key: string, anyway = false): void {
    const box = this.kept(open.thread);
    const sent = box.sent.find((s) => s.key === key);
    if (!sent || !mayWrite(open)) return;
    const other = meantFor(sent, open);
    if (other && !anyway) return;
    this.set(open.thread, { sent: box.sent.filter((s) => s !== sent) });
    const { with: _, ...words } = sent;
    void this.say(open, sent.text, other ? words : sent);
  }

  /** Words that did not go, back in the box, before what is written there. */
  closePreview(thread:ThreadId,key:string,started:boolean){
    const box=this.kept(thread);
    if(box.before?.key!==key)return;
    this.set(thread,{before:undefined});
    if(started&&box.text===box.before.text)this.type(thread,"");
  }

  back(thread: ThreadId, key: string): void {
    const box = this.kept(thread);
    const sent = box.sent.find((s) => s.key === key);
    if (!sent) return;
    this.returns(thread, key, sent.files);
    this.set(thread, { sent: box.sent.filter((s) => s !== sent), text: words(sent.text, box.text), done: [...box.done, key] });
    this.forget([key]);
    this.save(thread, 0);
  }

  /** mallee took the words, and could not type them. Without a key only where no other can be meant: those of another
   *  would go twice. `typed`: they may stand there all the same. */
  failed(thread: ThreadId, error: string, key?: string, typed = false): void {
    const { sent: all } = this.kept(thread);
    const going = all.filter((s) => s.at === "sent" || s.at === "sending");
    const [one, ...more] = key !== undefined ? all.filter((s) => s.key === key) : going.length > 0 ? going : all.filter((s) => s.at === "maybe");
    if (one && more.length === 0) this.mark(one.key, { at: typed || one.unsure ? "maybe" : "failed", error });
    else this.set(thread, { error });
  }

  // --- What waits

  /** What is in the box waits until its agent is done. */
  async wait(open: Open, remarks?: string[]): Promise<void> {
    const { thread } = open;
    const target = open.state?.target;
    const { text, forks, adding } = this.kept(thread);
    if (!target || (text.trim() === "" && !this.kept(thread).files?.length && !remarks?.length) || forks || adding || this.kept(thread).waits) return;
    const source=storyKey(open);
    await this.waits(thread, target, text, "", text, this.takes(thread), source && remarks?.length ? {source,remarks} : undefined);
  }

  /** `left`: what stands in the box then. `back`: what comes back into it where these can't wait. */
  private async waits(thread: ThreadId, target: Target, text: string, left: string, back: string, files: readonly Added[] = [], comments?: WaitingComments): Promise<void> {
    const id = crypto.randomUUID();
    this.note(thread, id, text);
    this.set(thread, { text: left, queue: [...this.kept(thread).queue, { id, text, ...(files.length > 0 && { files: [...files] }) }], error: undefined });
    this.soon.add(id);
    await this.inLine(thread, () => this.queues(thread, target, id, text, back, files, comments));
    await this.unflies(thread, files);
  }

  private async queues(thread: ThreadId, target: Target, id: string, text: string, back: string, files: readonly Added[], comments?: WaitingComments): Promise<void> {
    const ready = await this.ready(thread);
    this.soon.delete(id);
    if (!ready) {
      const now = this.kept(thread);
      this.set(thread, { queue: now.queue.filter((w) => w.id !== id), text: words(back, now.text), error: UNREAD });
      return this.forget([id]);
    }
    this.out.add(id);
    const over = this.over(thread, this.kept(thread));
    const draft = this.leavesDraft(thread);
    const asked = Date.now();
    const base = {target,text,draft:draft.text,over,n:++this.n};
    const told = comments
      ? await this.ask("say",{...base,thread:comments.source,key:id,how:"after_turn",remarks:comments.remarks,pictures:files.map(f=>f.id)},id)
      : await this.ask("queue", { ...base, thread: this.at(thread), ...(files.length > 0 && { files: files.map((f) => f.id) }) }, id);
    if(comments)refreshRemarks(comments.source);
    if ("error" in told && !nothingSent(told.code)) return this.lost(thread, id);
    this.out.delete(id);
    const now = this.kept(thread);
    if ("error" in told) this.set(thread, { queue: now.queue.filter((w) => w.id !== id), text: words(back, now.text), done: [...now.done, id], error: told.error });
    else this.set(thread, this.drafted(thread, draft));
    this.forget([id]);
    this.save(thread, 0);
    this.looksAgain(thread); // (its agent can have come to rest meanwhile)
    if ("result" in told) this.late(thread, asked);
  }

  /** One that waits, back in the box: mallee takes it from the queue as it saves the draft. */
  takeBack(thread: ThreadId, id: string): Promise<void> {
    // (as the list says now: it can be told as doubtful before its turn comes)
    if (this.kept(thread).queue.some((w) => w.id === id && w.maybe)) this.anyway.add(id);
    const { queue, takes, stays } = this.kept(thread);
    const one = queue.find((w) => w.id === id);
    if (!one || takes.some((t) => t.id === id && !t.off)) return Promise.resolve();
    this.set(thread, { takes: [...takes.filter((t) => t.id !== id), { id, text: one.text, due: true }], stays: stays.filter((t) => t.id !== id), told: undefined });
    // (it can still be on its way there)
    return this.inLine(thread, async () => {
      const box = this.kept(thread);
      this.set(thread, { takes: box.takes.map(({ due, ...t }) => (due && t.id !== id ? { ...t, due } : t)) });
      if (!box.queue.some((w) => w.id === id)) {
        // (it never got there, and is in the box again; else what is kept says why it doesn't wait any more)
        if (!has(box.text, one.text)) return this.reads(this.at(thread));
        return this.set(thread, { takes: this.kept(thread).takes.filter((t) => t.id !== id) });
      }
      this.set(thread, { taking: [...box.taking, id] });
      this.due(thread);
      this.save(thread, PAUSE);
      await this.write(thread);
    });
  }

  /** The first that waits, now: its agent came to rest just now, or the person `pressed` Send. */
  async next(open: Open, pressed = true): Promise<void> {
    const { thread } = open;
    const target = rests(open, pressed);
    const box = this.kept(thread);
    const [first] = box.queue;
    if (!target || !first || first.held !== undefined || box.takes.some((t) => t.id === first.id) || this.soon.has(first.id) || this.out.has(first.id) || box.sent.some((s) => s.at === "waits" || s.at === "sending" || (s.at === "sent" && !s.late))) return;
    const sent: Sent = { key: crypto.randomUUID(), text: first.text, at: "sending", through: lastOf(open), ...(!pressed && { alone: true as const }) };
    // (said of it that it wasn't taken back and waits: no more so from here on)
    const stayed = box.stays.filter((t) => t.id === first.id);
    this.set(thread, { worked: false, began: undefined, queue: box.queue.slice(1), stays: box.stays.filter((t) => t.id !== first.id), sent: [...box.sent, sent], ...this.goes(thread, sent.key) });
    this.out.add(sent.key);
    this.went.add(first.id);
    const told = await this.ask("say", { thread: this.at(thread), target, queued: first.id, ...(pressed && { pressed: true as const }) }, sent.key);
    if ("result" in told) {
      this.settle(thread, sent, told);
      this.set(thread, { holds: undefined, ...(stayed.some((t) => !t.sends) && { told: SENT }) });
      return this.read(thread);
    }
    this.out.delete(sent.key);
    this.went.delete(first.id);
    // It is still mallee's: held there with its reason, or waiting as before.
    const later = told.code === "busy" ? BUSY : told.code === "unsure" ? UNSURE : undefined;
    // (who pressed is told in the box's own line; what went by itself says at its row why it was refused)
    const refused = !pressed && later === undefined && told.code !== "changed" && told.code !== "stream" && nothingSent(told.code);
    const holds = told.code === "held" || told.code === "unsure" || refused ? told.error : undefined;
    // Another window was quicker, or the same call before, whose answer was lost: "Nothing was sent" can be untrue. What is
    // kept says where it is, and that is told only to somebody who pressed. What goes by itself never says that it was refused
    const lost = told.code === "changed" && this.mine.has(this.at(thread));
    const asks: Take[] = pressed && lost && stayed.length === 0 ? [{ id: first.id, text: first.text, sends: true }] : stayed;
    const now = this.kept(thread);
    this.set(thread, { stays: [...asks.map((t) => (lost ? { ...t, due: true as const } : t)), ...now.stays], sent: now.sent.filter((s) => s.key !== sent.key), queue: [{ ...first, ...(!nothingSent(told.code) && { held: told.error, maybe: true as const }) }, ...now.queue.filter((w) => w.id !== first.id)], holds, ...(nothingSent(told.code) && { goes: now.goes?.filter((k) => k !== sent.key) }), ...(later !== undefined && { worked: true }), ...(later === undefined && holds === undefined && pressed && told.code !== "changed" && { error: told.error }) });
    this.save(thread, 0); // (none was saved while it was on its way)
    if (later !== undefined) {
      this.pausing.add(this.at(thread));
      setTimeout(() => {
        this.pausing.delete(this.at(thread));
        this.looksAgain(thread);
      }, later);
      return;
    }
    return lost ? this.reads(this.at(thread)) : this.read(thread);
  }

  private async read(thread: ThreadId): Promise<void> {
    const kept = await this.ask("kept", { thread: this.at(thread) });
    if ("result" in kept) this.set(thread, { queue: this.withMine(this.kept(thread), kept.result.queue) });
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
    else if (pending !== undefined) this.type(thread, words(pending, box.text), false);
  }

  /** Whether this is the key of the start of which nobody knows. */
  own(key: string): boolean {
    return [...this.startPresses.values()].some((press) => press.key === key);
  }

  /** Begins a thread. Pressed again it is the same start until it began: mallee goes on with it where it failed, and gives
   *  the thread where it had begun after all. */
  async starts(params: Start): Promise<ThreadId | undefined> {
    const box = params.draftBox ?? NEW;
    if (this.beginAt(box).at === "starting" || this.kept(box).adding) return undefined;
    if (params.draftBox && !(await this.ready(box))) {
      this.refuse(box, UNREAD);
      return undefined;
    }
    if (this.beginAt(box).at === "starting") return undefined;
    // What is in the box goes with the words. One that is asked for again names its own.
    const held = params.files ? [] : (this.kept(box).files ?? []);
    const whole = held.length > 0 ? { ...params, files: held.map((f) => f.id) } : params;
    const previous = this.startPresses.get(box);
    const start = previous && JSON.stringify(previous.params) === JSON.stringify(whole) ? previous : { key: crypto.randomUUID(), params: whole };
    const { done } = this.kept(box);
    if (previous && previous !== start) this.set(box, { done: [...done, previous.key] });
    this.startPresses.set(box, start);
    this.beginnings.set(box, { at: "starting" });
    this.remember();
    this.changed(true);
    this.takes(box, held);
    await this.write(box); // (mallee takes them out of the draft as it begins)
    const {project,worktree,agent,model,effort,text,files} = start.params;
    const told = this.newLayout && project && !start.params.branch
      ? await this.ask("begin", {key:start.key,project,...(params.draftBox && {scoped:true}),agent,model,effort,text,...(files && {pictures:files}),
        place:worktree===undefined?"own":worktree===""?"folder":{worktree}}, start.key)
      : await this.ask("start", { ...start.params, n: ++this.n }, start.key);
    if ("error" in told) {
      // (surely not begun, they are the box's again; else mallee says whose they are)
      if (told.code !== "maybe") this.returns(box, start.key, held);
      await this.unflies(box, held);
      this.beginnings.set(box, { at: told.code === "maybe" ? "maybe" : "failed", error: told.error });
      this.remember();
      this.changed(false);
      return undefined;
    }
    this.startPresses.delete(box);
    this.beginnings.delete(box);
    // (asked for again, it named none: they are with its words)
    this.began(box, told.result.thread, params.text, start.key, held.length > 0 ? held : this.kept(box).sent.find((s) => s.key === start.key)?.files);
    await this.unflies(box, held);
    return told.result.thread;
  }

  /** A thread began with these words: mallee keeps them as sent, until its first turn is there. */
  private began(source: ThreadId, thread: ThreadId, text: string, key: string, files: readonly Added[] = []): void {
    // (with no words its files alone say which turn is theirs)
    // No prior turn. Protocol transcripts can number the first prompt zero.
    const sent: Sent = { key, text, at: "sent", through: -1, ...(files.length > 0 && { files: [...files] }) };
    this.mine.add(thread);
    this.set(thread, { sent: [sent] });
    const box = this.kept(source);
    this.set(source, { sent: box.sent.filter((s) => s.key !== key) });
    if (box.text === text) this.type(source, "", false);
    this.save(source, 0);
    setTimeout(() => this.mark(sent.key, { late: true }), LATE * 5);
  }

  // --- What the open thread says of it

  /** After each change of the open thread: which words have arrived, and whether the next can go. Not by itself after a
   *  stop, nor where the last turn `failed`: then the person looks first. `failed`: whether its
   *  agent ended before it was done (`endedEarly`). Missing: neither its state nor the list says. */
  look(open: Open, failed?: boolean): void {
    this.last = { open, failed };
    const { thread, state } = open;
    // (seen in the list, not in the agent at work: that can come and go before the list says anything else)
    if (failed === false && this.kept(thread).goes) this.set(thread, { goes: undefined });
    if (open.refused) this.mine.delete(this.at(thread));
    if (open.asked || open.refused) return;
    if (this.kept(thread).sent.length > 0) this.arrived(open);
    const { began, queue } = this.kept(thread);
    // (mallee looks at its agent itself before it types one that waits. The Stop before it can still be told, its reply come: that
    // counts once it is told no more, which takes something sent or its agent at work)
    if (began !== undefined && !state?.interrupted && open.entries?.some((e) => !e.before && e.turn.n > began && e.turn.kind === "said")) this.set(thread, { worked: true, began: undefined });
    const { worked } = this.kept(thread);
    if (failed || state?.interrupted) (worked || (failed && began !== undefined)) && this.set(thread, { worked: false, ...(failed && { began: undefined }) });
    else if (state?.busy && !worked) this.set(thread, { worked: true });
    else if (worked && queue.length > 0 && !this.pausing.has(this.at(thread)) && rests(open)) void this.next(open, false);
  }

  private looksAgain(thread: ThreadId): void {
    if (this.last && !this.last.open.refused && this.at(this.last.open.thread) === this.at(thread)) this.look(this.last.open, this.last.failed);
  }

  private arrived(open: Open): void {
    const { state } = open;
    const { sent } = this.kept(open.thread);
    const theirs = (open.entries ?? []).filter((e) => !e.before && (e.turn.kind === "asked" || e.turn.kind === "command")).map((e) => e.turn);
    const used = new Set<Turn>();
    const still = !state?.busy && !state?.asks && state?.pending === undefined && !state?.starting;
    const left = sent.flatMap((s): Sent[] => {
      const own = theirs.find((t) => t.n > s.through && (s.files?.[0] ? t.added?.some((f) => f.id === s.files?.[0]?.id) === true : holds(t.text, s.text)) && !(used.has(t) && t.text.trim() === s.text.trim()));
      if (own) {
        used.add(own);
        return [];
      }
      if (s.at !== "sent") return [s];
      // It worked since and is done, but on what? With no turns to compare that was it; else the person looks.
      // (only claude shows this one as a turn)
      if (s.ran && still) return state?.transcript === false || s.text.trim() === COMPACT ? [] : [{ ...s, at: "maybe" }];
      return [state?.busy && !s.ran ? { ...s, ran: true } : s];
    });
    // (a turn is of one of them: the same words sent again wait for their own)
    for (const [i, s] of left.entries()) for (const t of used) if (t.n > s.through && t.text.trim() === s.text.trim()) left[i] = { ...s, through: t.n };
    if (left.length === sent.length && left.every((s, i) => s === sent[i])) return;
    const gone = sent.filter((s) => !left.some((l) => l.key === s.key)).map((s) => s.key);
    this.set(open.thread, { sent: left, done: [...this.kept(open.thread).done, ...gone], ...(used.size > 0 && { began: Math.max(...[...used].map((t) => t.n)) }) });
    this.save(open.thread, 0);
  }
}

/** From where "Go on" would go on: the last that was asked, by its time. Missing where that isn't known. */
export const goesFrom = (open: Open): string | undefined => open.entries?.findLast((e) => e.turn.kind === "asked")?.turn.at || undefined;

/** Whether words can go to it now. */
export function mayWrite(open: Open): boolean {
  const s = open.state;
  return s !== undefined && !open.asked && !open.refused && !s.asks && !s.sign_in && !s.starting && !s.stopping && s.folder_gone !== true;
}

/** What becomes of files that are pasted or dropped now. */
export function filesGo(open: Open, up: boolean): "add" | "hold" | "cannot" | "question" {
  if (open.refused || open.state?.sign_in || open.state?.folder_gone === true) return "cannot";
  if (open.state?.asks) return "question";
  // (opening, starting, stopping, or not connected: it passes)
  return up && mayWrite(open) ? "add" : "hold";
}
