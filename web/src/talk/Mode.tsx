// Canvas or Chat, as in the terminal. It is one mark on the page's root and the rest is talk.css: nothing is drawn anew at
// the change, so the one box keeps its words, files, caret and the keyboard.
import { useEffect, useState } from "preact/hooks";
import type { ThreadId } from "../wire.ts";
import { local } from "../store.ts";
import { goesToLine, turns, type Pressed } from "./keys.ts";

const root = document.documentElement;
const hears = new Set<() => void>();
const canvas = (): boolean => root.hasAttribute("data-canvas");

// ponytail: what tui.toml says for `mode` isn't asked yet; it takes a new call, which b-review reads.
root.toggleAttribute("data-canvas", local.get("mallee-mode") === "canvas");

function turnTo(on: boolean): void {
  root.toggleAttribute("data-canvas", on);
  local.set("mallee-mode", on ? "canvas" : "chat");
  for (const hear of hears) hear();
}

/** The writing line, where it has the keyboard of itself: in Canvas, and not on a touch screen. */
export function toLine(): void {
  if (canvas() && !matchMedia("(pointer: coarse)").matches) document.querySelector<HTMLElement>(".dock textarea")?.focus({ preventScroll: true });
}

const mac = /Mac|iP(hone|ad)/.test(navigator.platform);
const pressed = (e: KeyboardEvent): Pressed => ({ code: e.code, key: e.key, ctrl: e.ctrlKey, alt: e.altKey, meta: e.metaKey, shift: e.shiftKey, composing: e.isComposing });

addEventListener("keydown", (e) => {
  if (e.defaultPrevented || !document.querySelector(".log")) return;
  if (turns(pressed(e), mac)) {
    e.preventDefault();
    turnTo(!canvas());
  } else if (canvas() && goesToLine(pressed(e)) && (e.target === document.body || (e.target instanceof Element && e.target.matches(".log .scroll")))) {
    e.preventDefault();
    document.querySelector<HTMLElement>(".dock textarea")?.focus();
  }
});
addEventListener("click", (e) => {
  if (e.target instanceof Element && e.target.matches(".log .scroll, .log .column") && getSelection()?.isCollapsed) toLine();
});
// Words written while reading further up bring you to the line.
addEventListener("input", (e) => {
  if (canvas() && e.target instanceof Element && e.target.matches(".dock textarea")) document.querySelector<HTMLElement>(".log .end")?.click();
});

/** The two layouts in the head of a thread. */
export function Mode(_: { thread: ThreadId }) {
  const [on, setOn] = useState(canvas);
  useEffect(() => {
    const hear = (): void => setOn(canvas());
    hears.add(hear);
    return () => void hears.delete(hear);
  }, []);
  const choice = (name: string, is: boolean) => (
    // (the keyboard stays where it is at a press of the mouse)
    <button type="button" aria-pressed={on === is} onPointerDown={(e) => e.preventDefault()} onClick={() => turnTo(is)}>{name}</button>
  );
  return <span class="layouts" role="group" aria-label="Layout">{choice("Canvas", true)}{choice("Chat", false)}</span>;
}
