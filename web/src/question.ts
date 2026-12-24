// What may be done with a question: what is offered, what must be seen in it, and when a press counts.
import type { OpenState, Question } from "./wire.ts";

const isText = (v: unknown): v is string => typeof v === "string";
const isTexts = (v: unknown): v is string[] => Array.isArray(v) && v.every(isText);
const isPlace = (v: unknown, of: number): v is number => Number.isInteger(v) && (v as number) >= 1 && (v as number) <= of;

/** Whether all that the card relies on is there and of its kind. One that isn't is shown as nothing but its text, and
 *  answered in the terminal. */
export function understood(q: Question): boolean {
  const n = isTexts(q.options) ? q.options.length : 0;
  const place = (v: unknown): boolean => v === undefined || isPlace(v, n);
  return isText(q.text) && isText(q.asked_by?.name) && isText(q.asked_by?.agent) && isTexts(q.options) && isTexts(q.notes) && isText(q.machine) && isText(q.cwd)
    && (q.kind === "permission" || q.kind === "question")
    && typeof q.multi === "boolean" && typeof q.custom === "boolean"
    && Array.isArray(q.ticked) && q.ticked.every((t) => typeof t === "boolean") && (!q.multi || q.ticked.length === n)
    && Array.isArray(q.tabs) && (q.command === undefined || isText(q.command)) && (q.whole === undefined || typeof q.whole === "boolean")
    && (q.no_plan === undefined || typeof q.no_plan === "boolean")
    && place(q.once) && place(q.deny) && (q.write_in === undefined || Number.isInteger(q.write_in));
}

/** For the screen: what is missing in one that isn't understood is empty. Never what is sent. */
export function drawable(q: Question, agent: string): Question {
  if (understood(q)) return q;
  const { command, ...rest } = q;
  const { cwd, machine } = rest;
  return {
    ...rest, text: isText(q.text) ? q.text : "", options: isTexts(q.options) ? q.options : [], notes: isTexts(q.notes) ? q.notes : [], tabs: [],
    asked_by: { name: "", agent }, machine: isText(machine) ? machine : "", cwd: isText(cwd) ? cwd : "", ...(isText(command) && { command }),
  };
}

export interface Offer {
  /** the options that can be chosen, from 1 */
  choices: number[];
  words: boolean;
}

/** It may approve a plan, and nothing says so: the server takes only its no. The same rule as `may_be_a_plan` in src/web.rs,
 *  but for what is known to be a plan (`plan`), which the card shows or refuses by itself. */
export const mayBePlan = (q: Question): boolean => q.plan !== true && (q.no_plan === false || (q.kind === "question" && q.no_plan !== true));

/** The change an edit asks leave for, where the card can show all of it. One with anything in it that isn't known here is none:
 *  nobody would have read that. */
export function changeOf(q: Question): Question["change"] {
  const c = q.change;
  if (!c || !isText(c.id) || c.id === "" || !isText(c.path) || !isText(c.new)) return undefined;
  const known = c.tool === "Edit" ? isText(c.old) && typeof c.all === "boolean" && Object.keys(c).length === 6
    : c.tool === "Write" && typeof c.replaces === "boolean" && Object.keys(c).length === 5;
  return known ? c : undefined;
}

/** `tall`: a yes to an edit taller than its window. Off until somebody has seen a real claude's tall box beside the card
 *  (/web/src/cards/Question.tsx turns it on for `npm run dev` with `?tall`). To let it out: true here, and `TALL_YES` in /src/serve.rs. */
export const allows = { tall: false };

/** What can be answered from here. Nothing at all: "Answer in its terminal". */
export function offer(q: Question): Offer {
  // (held: whatever is pressed now would be refused)
  if (!isText(q.request) || !understood(q) || q.held) return { choices: [], words: false };
  // An edit taller than its window: with its change beside it, a yes for this one time and no other.
  if (allows.tall && !mayBePlan(q) && q.kind === "permission" && q.whole !== true && q.command === undefined && q.once !== undefined && q.deny !== undefined && changeOf(q)) {
    return { choices: [q.once, q.deny], words: false };
  }
  if (mayBePlan(q) || (q.kind === "permission" && q.whole !== true)) return { choices: q.deny === undefined ? [] : [q.deny], words: false };
  return { choices: q.options.map((_, i) => i + 1).filter((n) => !(q.custom && n === q.write_in)), words: q.custom };
}

/** Two are the same question of a thread while this is: a change of it clears the choice. The agent's cursor and ticks may
 *  move, and its conversation can get its name while it asks: it is the same process that asks the same.
 *  `no_plan` comes a moment after the question, and goes as its answer is written down; `whole` comes and goes with the
 *  height of its window; `held` until its agent has shown that it took an answer: `offer` looks at the newest. */
export function identity(state: Pick<OpenState, "target">, q: Question): string {
  const { selected: _, ticked: __, no_plan: ___, whole: ____, held: _____, ...rest } = q;
  const { pane, pid, agent, machine } = state.target ?? {};
  return JSON.stringify([pane, pid, agent, machine, Object.entries(rest).sort(([a], [b]) => (a < b ? -1 : 1))]);
}

export type Piece = { text: string } | { sign: string };

// What can't be seen, or turns the direction of what stands around it: a command could read as another one.
// A blank that is drawn as one (U+2800) counts as well.
const HIDDEN = /[\p{Default_Ignorable_Code_Point}\u2800\p{Cf}\p{Zl}\p{Zp}\p{Co}\p{Cn}\p{Cs}]|(?![\n\t])\p{Cc}|(?! )\p{Zs}/gu;

/** Text of an agent for an approval, each hidden character as a sign of its own: "U+202E". */
export function signs(text: string): Piece[] {
  const pieces: Piece[] = [];
  let from = 0;
  for (const found of text.matchAll(HIDDEN)) {
    if (found.index > from) pieces.push({ text: text.slice(from, found.index) });
    pieces.push({ sign: `U+${(found[0].codePointAt(0) ?? 0).toString(16).toUpperCase().padStart(4, "0")}` });
    from = found.index + found[0].length;
  }
  if (from < text.length) pieces.push({ text: text.slice(from) });
  return pieces;
}

/** The blanks of an edit that can be all it changes and can't be seen: each tab, and what stands at a line's end. */
export function blanks(text: string): ({ text: string } | { blank: "tab" | "space" })[] {
  return text.split("\n").flatMap((line, i, all) => {
    let end = line.length;
    while (end > 0 && " \t\r".includes(line[end - 1] ?? "")) end--;
    const parts = line.slice(0, end).split("\t").flatMap((part, k) => [...(k > 0 ? [{ blank: "tab" as const }] : []), { text: part }]);
    const last = [...line.slice(end)].map((c) => (c === "\t" ? { blank: "tab" as const } : c === " " ? { blank: "space" as const } : { text: c }));
    return [...parts, ...last, ...(i < all.length - 1 ? [{ text: "\n" }] : [])].filter((p) => !("text" in p) || p.text !== "");
  });
}

/** Whether an edit changes nothing but these: both parts can look alike. */
export const onlyBlanks = (change: NonNullable<Question["change"]>): boolean =>
  change.tool === "Edit" && change.old !== change.new && change.old.replace(/[ \t\r\n]/g, "") === change.new.replace(/[ \t\r\n]/g, "");
export const ONLY_BLANKS = "Only spaces, tabs or line ends change. That can still change what it does.";

/** As in the terminal: this long after the question came, or Send appeared, moved or grew, a press does nothing. */
export const STILL = 700;

/** When a press of Send counts. `moved` is told whenever Send stands elsewhere or has another size; `seen` whether all of the question has been in view. */
export class Steady {
  #since: number | undefined;
  #question: string | undefined;
  #seen = false;
  /** Also when the window gets the focus and when the page can be seen again: what lay over it can have taken the first
   *  click of two, and gone. */
  moved(now: number): void { this.#since = now; }
  /** True where it is another question: its choice must go. */
  shows(question: string, now: number): boolean {
    if (question === this.#question) return false;
    this.#question = question;
    this.#seen = false;
    this.#since = now;
    return true;
  }
  /** Its end was in view; the clock begins there. */
  seen(now: number): void {
    if (this.#seen) return;
    this.#seen = true;
    this.#since = now;
  }
  /** How long until `still` holds; 0: it does. */
  left(question: string, now: number): number {
    return question !== this.#question || this.#since === undefined ? STILL : Math.max(0, STILL - (now - this.#since));
  }
  /** `repeat`: a key that is held down. */
  counts(question: string, now: number, repeat = false): boolean {
    return this.#seen && this.still(question, now, repeat);
  }
  /** For what is no yes: all stands still, whatever of it was in view. */
  still(question: string, now: number, repeat = false): boolean {
    return !repeat && question === this.#question && this.#since !== undefined && now - this.#since >= STILL;
  }
}
