// What can be done with a thread from its row, and what the page does with keys that are only letters.
import type { Row } from "../wire.ts";
import type { Ends, Mark } from "./calls.ts";

export type Act = "rename" | "pin" | "mute" | "hide" | "archive" | "end" | "delete" | "photo";
export interface Item { /** "changes": not an act on the thread, the way to its changes from a narrow head */ act: Act | "changes"; key: string; label: string; /** why not now: it can be read, not pressed */ why?: string; /** what to know before it is pressed */ says?: string; risk?: true }

/** Names, pins and hiding are kept on this computer, for the person's own threads. A helper's name stands on its pane. */
export function itemsOf(row: Row, host: string | undefined): Item[] {
  if (row.koala || row.machine !== host) return [];
  const end: Item = { act: "end", key: "x", label: `End ${row.agent}…` };
  if (row.parent !== undefined) return row.live ? [{ act: "rename", key: "r", label: "Rename" }, end] : [];
  return [
    { act: "rename", key: "r", label: "Rename" },
    { act: "pin", key: "p", label: row.pinned ? "Unpin" : "Pin to the top" },
    { act: "mute", key: "m", label: row.muted ? "Unmute" : "Mute" },
    { act: "hide", key: "h", label: "Hide until it replies", ...(row.state === "asks" && { why: "it waits for you" }) },
    { act: "archive", key: "a", label: "Archive", ...(row.state === "working" && { says: `${row.agent} goes on working; it stands under Archived.` }), ...(row.state === "asks" && { says: `${row.agent} is asking you something. It stays in the Inbox until you answer.` }) },
    // (never one whose agent runs)
    ...(row.live ? [end] : [{ act: "delete", key: "d", label: "Delete…", risk: true } satisfies Item]),
  ];
}

/** A phone has no paste worth the name for a photo: its thread's "…" has this, where the box takes files. */
export const PHOTO: Item = { act: "photo", key: "o", label: "Add a photo" };

/** `was`: as the menu showed it, so that a press does what it said. */
export const markOf = (act: Exclude<Act, "rename" | "end" | "delete" | "photo">, was: Row): Mark =>
  act === "pin" ? { pinned: !was.pinned } : act === "mute" ? { muted: !was.muted } : act === "archive" ? { archived: true } : { hidden: true };

/** Who waits after the open one, the longest first, then round again. */
export function nextWaits(rows: readonly Row[], open: string | undefined): string | undefined {
  const waits = rows.filter((r) => r.state === "asks").sort((a, b) => (a.since ?? a.active) - (b.since ?? b.active) || (a.thread < b.thread ? -1 : 1));
  const next = waits[waits.findIndex((r) => r.thread === open) + 1] ?? waits[0];
  return next?.thread === open ? undefined : next?.thread;
}

export type Goes = "find" | "keys" | "menu" | "inbox" | "usage" | "changes" | "waits" | "read" | "write";
export interface Pressed {
  key: string; ctrl: boolean; meta: boolean; alt: boolean;
  /** held down, or a part of a word that is put together from several keys */
  no: boolean;
  /** the keyboard is where words are written */
  writes: boolean;
}
const AFTER_G: Record<string, Goes> = { i: "inbox", u: "usage", r: "changes", n: "waits" };

/** `after`: whether a "g" was pressed just before. `mac`: the computer the browser is on; there Ctrl+K is the field's own. `letters`: off
 *  for somebody who speaks to the computer, for words would set them off. */
export function heard({ key, ctrl, meta, alt, no, writes }: Pressed, after: boolean, mac: boolean, letters: boolean): Goes | "g" | undefined {
  if (no || alt) return undefined;
  if (key.toLowerCase() === "k" && (mac ? meta && !ctrl : ctrl && !meta)) return "find";
  // (as in the terminal: ^L the Inbox, F1 the keys)
  if (key.toLowerCase() === "l" && ctrl && !meta) return AFTER_G["i"];
  if (key === "F1" && !ctrl && !meta) return "keys";
  if (!letters || ctrl || meta || writes) return undefined;
  if (after) return AFTER_G[key];
  return key === "g" ? "g" : key === "." ? "menu" : key === "?" ? "keys" : key === "o" ? "read" : key === "n" ? "write" : undefined;
}

/** What nobody would hear any more once the thread is deleted. */
export function unheard({ waiting, draft }: Pick<Ends, "waiting" | "draft">): string | undefined {
  const waits = waiting === 0 ? undefined : waiting === 1 ? "1 message still waits" : `${waiting} messages still wait`;
  if (waits === undefined && !draft) return undefined;
  const words = draft && "words you haven’t sent stand in the message box";
  const all = [waits, words].filter(Boolean).join(", and ");
  return `${all[0]?.toUpperCase()}${all.slice(1)}. Nobody will be told ${waiting === 1 && !draft ? "it" : "them"}.`;
}

/** Who ends along with the agent. */
export function helpersWords({ helpers }: Ends): string | undefined {
  if (helpers.length === 0) return undefined;
  const names = helpers.map((h) => (h.name || h.agent) + (h.works ? " (working)" : "")).join(", ");
  return helpers.length === 1 ? `The helper it started ends too: ${names}.` : `The ${helpers.length} helpers it started end too: ${names}.`;
}

/** What waits stays once its agent has ended: it goes to nobody by itself. */
export function heldWords({ waiting }: Ends): string | undefined {
  if (waiting === 0) return undefined;
  return waiting === 1 ? "1 message still waits. It stays here, and isn’t sent until you go on with the thread." : `${waiting} messages still wait. They stay here, and aren’t sent until you go on with the thread.`;
}
