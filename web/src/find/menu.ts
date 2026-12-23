// What can be done with a thread from its row, and what the page does with keys that are only letters.
import type { Row } from "../wire.ts";
import type { Mark } from "./calls.ts";

export type Act = "rename" | "pin" | "mute" | "hide" | "archive";
export interface Item { act: Act; key: string; label: string; /** why not now: it can be read, not pressed */ why?: string; /** what to know before it is pressed */ says?: string }

/** Names, pins and hiding are kept on this computer, for the person's own threads. A helper's name stands on its pane. */
export function itemsOf(row: Row, host: string | undefined): Item[] {
  if (row.koala || row.machine !== host) return [];
  if (row.parent !== undefined) return row.live ? [{ act: "rename", key: "r", label: "Rename" }] : [];
  return [
    { act: "rename", key: "r", label: "Rename" },
    { act: "pin", key: "p", label: row.pinned ? "Unpin" : "Pin to the top" },
    { act: "mute", key: "m", label: row.muted ? "Unmute" : "Mute" },
    { act: "hide", key: "h", label: "Hide until it replies", ...(row.state === "asks" && { why: "it waits for you" }) },
    { act: "archive", key: "a", label: "Archive", ...(row.state === "working" && { says: `${row.agent} goes on working; it stands under Archived.` }), ...(row.state === "asks" && { says: `${row.agent} is asking you something. It stays in the Inbox until you answer.` }) },
  ];
}

/** `was`: as the menu showed it, so that a press does what it said. */
export const markOf = (act: Exclude<Act, "rename">, was: Row): Mark =>
  act === "pin" ? { pinned: !was.pinned } : act === "mute" ? { muted: !was.muted } : act === "archive" ? { archived: true } : { hidden: true };

/** Who waits after the open one, the longest first, then round again. */
export function nextWaits(rows: readonly Row[], open: string | undefined): string | undefined {
  const waits = rows.filter((r) => r.state === "asks").sort((a, b) => (a.since ?? a.active) - (b.since ?? b.active) || (a.thread < b.thread ? -1 : 1));
  const next = waits[waits.findIndex((r) => r.thread === open) + 1] ?? waits[0];
  return next?.thread === open ? undefined : next?.thread;
}

export type Goes = "find" | "keys" | "menu" | "inbox" | "changes" | "waits";
export interface Pressed {
  key: string; ctrl: boolean; meta: boolean; alt: boolean;
  /** held down, or a part of a word that is put together from several keys */
  no: boolean;
  /** the keyboard is where words are written */
  writes: boolean;
}
const AFTER_G: Record<string, Goes> = { i: "inbox", r: "changes", n: "waits" };

/** `after`: whether a "g" was pressed just before. `mac`: the computer the browser is on; there Ctrl+K is the field's own. `letters`: off
 *  for somebody who speaks to the computer, for words would set them off. */
export function heard({ key, ctrl, meta, alt, no, writes }: Pressed, after: boolean, mac: boolean, letters: boolean): Goes | "g" | undefined {
  if (no || alt) return undefined;
  if (key.toLowerCase() === "k" && (mac ? meta && !ctrl : ctrl && !meta)) return "find";
  if (!letters || ctrl || meta || writes) return undefined;
  if (after) return AFTER_G[key];
  return key === "g" ? "g" : key === "." ? "menu" : key === "?" ? "keys" : undefined;
}
