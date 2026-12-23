// Keys of one letter (g, ., ?, the review's). They can be turned off, for whoever speaks to their computer or slips on a
// key. Then only those with Ctrl or Cmd, and Esc, Enter, Tab and the arrows count. This is the one place that decides it.
import { local } from "./store.ts";

const NAME = "mallee-letters";
let on = local.get(NAME) !== "off";

/** Whether a key pressed outside a field counts. */
export const counts = (e: Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey">): boolean => on || e.ctrlKey || e.metaKey || e.key.length > 1;
export const lettersOn = (): boolean => on;
/** Kept by this browser. */
export function setLetters(to: boolean): void {
  on = to;
  local.set(NAME, to ? "" : "off");
}
