// A conversation as the page shows it: turns gathered into blocks, and what a folded block says.
// The same rules as src/transcript.rs.
import { pieces, type Inline } from "./markdown.ts";
import { totals } from "./pieces/patch.ts";
import type { AgentName, OpenState, Turn, Row } from "./wire.ts";
import type { Entry } from "./world.ts";

export type Kind = "person" | "prose" | "tools" | "edit" | "command" | "thought" | "helpers" | "news" | "question" | "marker" | "work";

export interface Block {
  /** Its first turn's. */
  id: string;
  kind: Kind;
  turns: readonly Turn[];
  /** of a block of work: the blocks it gathers (talk/work.ts) */
  of?: readonly Block[];
  /** work of Canvas's line: opened, its cards stand in it, not behind a second line */
  flat?: boolean;
}

const isTool = (t: Turn): boolean => t.kind === "tool" || t.kind === "did";

/** The whole command, where the turn is one. */
export function command(t: Turn): string | undefined {
  if (!isTool(t) || !t.text.startsWith("Ran ")) return undefined;
  return t.note === "" ? t.text.slice(4) : t.note;
}

function isEdit(t: Turn): boolean {
  return isTool(t) && (Boolean(t.patch) || Boolean(t.wrote?.length) || t.text.startsWith("Edited ") || t.text.startsWith("Wrote "));
}

function kindOf(t: Turn): Kind | undefined {
  switch (t.kind) {
    case "asked":
      if (t.text.trim() === "" && !t.added) return undefined;
      if (t.text.startsWith("[Request interrupted")) return "marker";
      return t.text.startsWith("[mallee] ") ? "news" : "person";
    case "said":
      return "prose";
    case "tool":
    case "did":
      if (t.text.includes("mallee/handoffs/")) return undefined;
      return command(t) !== undefined ? "command" : isEdit(t) ? "edit" : "tools";
    case "command":
      return "command";
    case "thought":
      return "thought";
    case "sub":
      return "helpers";
    case "question":
      return "question";
    case "image":
      return "tools";
    case "answer":
      return t.question ? undefined : "marker"; // the question it answers says it
    case "took":
      return undefined;
    default:
      return "marker";
  }
}

/** Of these helpers, the ones that mallee's news names: each line of it begins "[<tag>] <name> <agent> ". */
export const toldOf = (news: string, helpers: readonly Row[]): Row[] =>
  helpers.filter((h) => h.name !== "" && news.split("\n").some((line) => line.startsWith("[") && line.includes(`] ${h.name} ${h.agent} `)));

/** All that was said in answer to one message, under the id of its last part. `open`: the last reply is still being written. */
export function replies(all: readonly Block[], open: boolean): Map<string, string> {
  const told = new Map<string, string>();
  let parts: string[] = [], last: string | undefined;
  const end = (): void => { if (last !== undefined) told.set(last, parts.join("\n\n")); parts = []; last = undefined; };
  for (const b of all) {
    if (b.kind === "person" || b.kind === "news") end();
    else if (b.kind === "prose" && b.turns[0]) { parts.push(b.turns[0].text); last = b.id; }
  }
  if (!open) end();
  return told;
}

/** The commands a box that holds only "/…" can go on with: those that begin so first, then those that have it. */
export function slashed<C extends { name: string }>(box: string, all: readonly C[]): C[] {
  const typed = /^\/(\S*)$/.exec(box)?.[1]?.toLowerCase();
  if (typed === undefined) return [];
  const at = (c: C): number => c.name.replace(/^\//, "").toLowerCase().indexOf(typed);
  return all.filter((c) => at(c) >= 0).sort((a, b) => Math.min(at(a), 1) - Math.min(at(b), 1));
}

/** An `@` and what follows it, where the box ends with them: after a space or at its start, so an address isn't one. */
export function atOf(box: string): { from: number; typed: string } | undefined {
  const found = /(?:^|\s)@(\S*)$/.exec(box);
  return found ? { from: box.length - (found[1]?.length ?? 0) - 1, typed: found[1] ?? "" } : undefined;
}

/** A file's size as it is said: whole bytes and kB, a tenth of a MB. */
export const sizeOf = (bytes: number): string => (bytes < 1000 ? `${bytes} B` : bytes < 999_500 ? `${Math.round(bytes / 1000)} kB` : `${(bytes / 1_000_000).toFixed(1)} MB`);

export function blocks(entries: readonly Entry[]): Block[] {
  const all: { id: string; kind: Kind; turns: Turn[] }[] = [];
  for (const { id, turn } of entries) {
    const kind = kindOf(turn);
    if (kind === undefined) continue;
    const last = all.at(-1);
    // (a plan stands by itself: gathered with others nobody would see it)
    if (last?.kind === kind && (kind === "tools" || kind === "helpers") && !turn.plan && !last.turns[0]?.plan) last.turns.push(turn);
    else all.push({ id, kind, turns: [turn] });
  }
  return all;
}

export function sameBlock(a: Block, b: Block): boolean {
  return a.id === b.id && a.kind === b.kind && a.flat === b.flat && a.turns.length === b.turns.length && a.turns.every((t, i) => t === b.turns[i]);
}

/** A folded block's one line, in parts: names stand out. */
export interface Summary {
  parts: { text: string; name: boolean }[];
  failed: number;
}

const SKIPPED = new Set(["rejected", "interrupted"]);
const WRAPPED = new Set(["Used exec", "Used exec_command", "Used shell_command"]);

/** What a tool did, in its own words. */
export function label(t: Turn): string {
  if (isEdit(t) && t.status !== "ok") return `Proposed change to ${fileOf(t, "")}`;
  return WRAPPED.has(t.text) ? "Ran a command" : t.text;
}

/** The file a turn is about, inside the folder it works in where it is there. */
export function fileOf(t: Turn, folder: string): string {
  if (t.file) {
    // The folder comes with "~", a file mostly from the root.
    const file = folder.startsWith("~") ? t.file.replace(/^\/(?:(?:home|Users)\/[^/]+|root)(?=\/)/, "~") : t.file;
    return folder !== "" && file.startsWith(`${folder}/`) ? file.slice(folder.length + 1) : t.file;
  }
  const rest = t.text.slice(t.text.indexOf(" ") + 1);
  return rest.split(" +")[0] ?? rest;
}

function countKey(t: Turn): string {
  if (t.kind === "image") return "showed";
  if (t.kind === "thought") return "thought";
  if (SKIPPED.has(t.status)) return t.status;
  if (isEdit(t) && t.status !== "ok") return t.status === "error" ? "failed edit" : "proposed edit";
  const verb = label(t).split(" ")[0] ?? "";
  switch (verb) {
    case "Read":
      return "read";
    case "Edited":
    case "Wrote":
    case "Updated":
    case "Created":
      return "edited";
    case "Ran":
      return "ran";
    case "Searched":
    case "Grep":
    case "Glob":
      return "searched";
    case "Listed":
      return "listed";
    case "Fetched":
      return "fetched";
    default: {
      const skill = t.text.startsWith("Used the skill ") ? t.text.slice(15).trim() : undefined;
      if (skill) return `used the ${skill} skill`;
      if (verb !== "Used") return `used ${verb}`;
      return `used ${t.text.includes(" of ") ? t.text.split(" of ").at(-1) : t.text.split(" ")[1]}`;
    }
  }
}

const many = (n: number, one: string, more = `${one}s`): string => `${n} ${n === 1 ? one : more}`;
const times = (n: number): string => (n === 1 ? "" : n === 2 ? " twice" : ` ${n} times`);

export function summary(turns: readonly Turn[], folder: string): Summary {
  const parts: Summary["parts"] = [];
  const say = (text: string, name = false): void => void parts.push({ text, name });
  const first = turns[0];
  if (!first) return { parts, failed: 0 };
  if (turns.length === 1 && first.kind === "thought") {
    say(first.seconds ? `Thought for ${first.seconds}s` : "Thought");
    return { parts, failed: 0 };
  }
  const kinds = Map.groupBy(turns, countKey);
  let start = true;
  for (const [key, of] of kinds) {
    // Its first letter is a capital where the line begins.
    const verb = (text: string): void => say(start ? text.charAt(0).toUpperCase() + text.slice(1) : `, ${text}`);
    const n = of.length;
    const files = [...new Set(of.map((t) => fileOf(t, folder)))];
    if ((key === "read" || key === "edited") && files.length <= 2) {
      verb(key === "edited" && of.every((t) => t.text.startsWith("Wrote ")) ? "wrote " : `${key} `);
      files.forEach((file, i) => {
        if (i > 0) say(" and ");
        say(file, true);
      });
    } else if (key === "read" || key === "edited") verb(`${key} ${files.length} files`);
    else if (key === "thought") verb(`thought${times(n)}`);
    else if (key === "searched") {
      const terms = new Set(of.map((t) => (t.text.startsWith("Searched for ") ? t.text.slice(13) : "")));
      const [term] = terms;
      if (terms.size === 1 && term) {
        verb("searched for ");
        say(term, true);
        say(times(n));
      } else verb(`searched${times(n)}`);
    } else if (key === "ran") verb(`ran ${many(n, "command")}`);
    else if (key === "listed") verb(`listed ${many(n, "folder")}`);
    else if (key === "fetched") verb(`fetched ${many(n, "page")}`);
    else if (key === "showed") verb(`showed ${many(n, "picture")}`);
    else if (SKIPPED.has(key)) verb(`${n} ${key}`);
    else verb(n > 1 ? `${key} ×${n}` : key);
    // (a file only written has no lines changed to speak of)
    if (key === "edited" && !of.every((t) => t.text.startsWith("Wrote "))) {
      const lines = of.map(totals).reduce((a, b) => ({ added: a.added + b.added, removed: a.removed + b.removed }));
      if (lines.added + lines.removed > 0) say(` +${lines.added} −${lines.removed}`);
    }
    start = false;
  }
  return { parts, failed: turns.filter((t) => t.status === "error").length };
}

/** A line of its own between turns. */
export function marker(t: Turn): string {
  switch (t.kind) {
    case "commit":
      return `Committed ${t.hash ?? ""} ${t.subject || t.text}`.replaceAll(/ +/g, " ").trim();
    case "compacted":
      return "Compacted";
    case "switch":
      return `${t.from} → ${t.to}`;
    case "answer":
      return `Answered · ${t.text}`;
    case "asked":
      return "Stopped";
    default:
      return t.text;
  }
}

/** Whether a server note is an unconfirmed Stop from the current turn. */
export function isStopNote(note: string | undefined): boolean {
  return note !== undefined && note.startsWith("Stop not confirmed");
}

/** Shown while the agent is still busy after an unconfirmed Stop, offering its own terminal. */
export function stopNote(note: string | undefined, agent: AgentName): string | undefined {
  if (!isStopNote(note)) return undefined;
  return `${agent} hasn’t stopped yet. Press Stop again, or open this thread in mallee in the terminal.`;
}

const normWords = (text: string): string => text.trim().split(/\s+/).filter(Boolean).join(" ");

const inlineText = (parts: readonly Inline[]): string => parts.map((p) => p.text).join("");

/** Plain words without Markdown marks or line breaks, so screen text matches a Markdown turn. */
export function plainWords(text: string): string {
  const out: string[] = [];
  for (const piece of pieces(text)) {
    switch (piece.kind) {
      case "text":
      case "heading":
      case "item":
      case "quote":
        out.push(inlineText(piece.of));
        break;
      case "code":
        out.push(piece.text);
        break;
      case "table":
        out.push(piece.head.map(inlineText).join(" "));
        for (const row of piece.rows) out.push(row.map(inlineText).join(" "));
        break;
      case "gap":
        break;
    }
  }
  return normWords(out.join(" "));
}

/** Letters and digits only, lower-cased, so marks like *italic*, ~~struck~~, quotes and box borders compare equal. */
const lettersAndDigits = (text: string): string => text.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "");

const saidMatches = (turnText: string, head: string): boolean =>
  lettersAndDigits(plainWords(turnText)).startsWith(head) || lettersAndDigits(turnText).startsWith(head);

/** Strip leading lines of `writing` that only echo what was just sent (`src/view.rs` `not_echo`). */
function notEcho(writing: string, sent: string): string {
  const lines = writing.split(/\r?\n/);
  const echoed = (line: string): boolean => {
    const w = normWords(line);
    // A short line like "Done." may appear in what was asked and still be the reply.
    return w === "" || (w.length >= 8 && sent.includes(w));
  };
  const from = lines.findIndex((line) => !echoed(line));
  return from < 0 ? "" : lines.slice(from).join("\n");
}

/** What to show as the live reply being written:
 *  kept until one of the last three `said` turns starts with its first 60 letters and digits
 *  (checked with and without Markdown stripping so links drawn with their address match too,
 *  even when `busy: false` arrives first, after an interruption with no `said` turn, or after a new `asked` turn),
 *  or hidden once the agent is at rest on a `said` turn. */
export function writingOf(state: OpenState, entries: readonly Entry[], extraSent = ""): string | undefined {
  if (state.sign_in || !state.writing) return undefined;
  const lastAsked = entries.findLast((e) => !e.before && e.turn.kind === "asked")?.turn.text ?? "";
  const sent = normWords(`${state.pending ?? ""} ${extraSent} ${lastAsked}`);
  const text = notEcho(state.writing, sent);
  if (text === "") return undefined;
  if (!state.busy && !state.starting && entries.findLast((e) => e.turn.kind !== "took")?.turn.kind === "said") return undefined;
  const head = lettersAndDigits(plainWords(text)).slice(0, 60);
  if (head !== "" && entries.filter((e) => e.turn.kind === "said").slice(-3).some((e) => saidMatches(e.turn.text, head))) return undefined;
  return text;
}

/** Recovery text never claims an operation was rolled back unless the server confirmed it. */
export const signedOut = (agent: AgentName): string => `${agent} isn't signed in.`;
export const disconnected = "Not connected. Your words are kept. Trying again…";
export function failureText(reply:{error:string;kind?:import("./wire.ts").FailureKind;undo?:string}):string {
  const {error,kind,undo}=reply;
  let text=error;
  switch(kind){
    case "offline":text=disconnected;break;
    case "gone":text="That isn’t here any more.";break;
    case "full":text="The disk is full.";break;
    case "conflict":text="Couldn’t save: "+error;break;
    case "broken":break;
    case "signed_out":case "not_allowed":case "limit":break;
  }
  return undo&&!text.includes(undo)?text+" "+undo:text;
}
