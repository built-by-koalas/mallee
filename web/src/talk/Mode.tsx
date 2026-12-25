// Canvas or Chat, as in the terminal. It is one mark on the page's root and the rest is talk.css: nothing is drawn anew at
// the change, so the one box keeps its words, files, caret and the keyboard.
import { useEffect, useState } from "preact/hooks";
import type { LayoutTold, ThreadId } from "../wire.ts";
import { local } from "../store.ts";
import { Icon } from "../Marks.tsx";
import { Tip } from "../ui/Tip.tsx";
import { goesToLine, turns, type Pressed } from "./keys.ts";
import type { Rules } from "./work.ts";

const root = document.documentElement;
const hears = new Set<() => void>();
const canvas = (): boolean => root.hasAttribute("data-canvas");

/** What tui.toml says, once the server has told it. */
let told: LayoutTold | undefined;
const look = () => told?.[canvas() ? "canvas" : "chat"];
export const opensTools = (): boolean => look()?.tools === "expanded";
export const opensThoughts = (): boolean => look()?.thoughts === "expanded";

/** The layout, and what it hides: marks on the root, for talk.css. */
function mark(on: boolean): void {
  root.toggleAttribute("data-canvas", on);
  root.toggleAttribute("data-no-tools", look()?.tools === "hidden");
  root.toggleAttribute("data-no-thoughts", look()?.thoughts === "hidden");
  root.toggleAttribute("data-no-stats", look()?.turn_stats === false);
  for (const hear of hears) hear();
}
// (Canvas from the first frame, unless Chat was chosen here)
mark(local.get("mallee-mode") !== "chat");

// The room a scrollbar is kept here (none where it floats over the words), asked as the talk asks for it: the writing
// line leaves the same. It changes while the page is open: a Mac shows its bars once a mouse is plugged in.
const probe = document.body.appendChild(document.createElement("div"));
probe.style.cssText = "position:fixed;visibility:hidden;overflow:auto;scrollbar-width:thin;scrollbar-gutter:stable;width:50px;height:50px";
const room = (): void => root.style.setProperty("--sb", `${probe.offsetWidth - probe.clientWidth}px`);
room();
new ResizeObserver(room).observe(probe);

/** At each connection. What was chosen in this browser wins over tui.toml's `mode`. */
export function laid(now: LayoutTold | undefined): void {
  if (!now) return;
  told = now;
  mark(!now.new_layout && local.get("mallee-mode") ? canvas() : now.mode === "canvas");
}

export function sharedMode(mode: "canvas"|"chat"): void {
  mark(mode === "canvas");
}

export function turnTo(on: boolean): void {
  if (told?.new_layout) {
    if (on !== canvas()) window.dispatchEvent(new Event("mallee-mode-change"));
    return;
  }
  local.set("mallee-mode", on ? "canvas" : "chat");
  mark(on);
}

/** The writing line, where it has the keyboard of itself: in Canvas, and not on a touch screen. */
function reading(target:EventTarget|null) {
  return (target instanceof Element && target.closest(".frame-pane")) || document.querySelector("main .frame-pane[data-current=true]") || document;
}

export function toLine(target:EventTarget|null=document.activeElement): void {
  if (canvas() && !matchMedia("(pointer: coarse)").matches) reading(target).querySelector<HTMLElement>(".dock textarea")?.focus({ preventScroll: true });
}

export const mac = /Mac|iP(hone|ad)/.test(navigator.platform);
const pressed = (e: KeyboardEvent): Pressed => ({ code: e.code, key: e.key, ctrl: e.ctrlKey, alt: e.altKey, meta: e.metaKey, shift: e.shiftKey, composing: e.isComposing });

addEventListener("keydown", (e) => {
  if (e.defaultPrevented || !document.querySelector(".log, [data-new-layout] .first")) return;
  if (turns(pressed(e), mac)) {
    e.preventDefault();
    turnTo(!canvas());
  } else if (canvas() && goesToLine(pressed(e)) && (e.target === document.body || (e.target instanceof Element && e.target.matches(".log .scroll")))) {
    e.preventDefault();
    reading(e.target).querySelector<HTMLElement>(".dock textarea")?.focus();
  }
});
addEventListener("click", (e) => {
  if (e.target instanceof Element && e.target.matches(".log .scroll, .log .column, .dock, .dock .box") && getSelection()?.isCollapsed) toLine(e.target);
});
// Words written while reading further up bring you to the line.
addEventListener("input", (e) => {
  if (canvas() && e.target instanceof Element && e.target.matches(".dock textarea")) reading(e.target).querySelector<HTMLElement>(".log .end")?.click();
});

/** Draws again at a change of layout, or of what tui.toml says of it. */
function useHears(): void {
  const [, again] = useState(0);
  useEffect(() => {
    const hear = (): void => again((n) => n + 1);
    hears.add(hear);
    return () => void hears.delete(hear);
  }, []);
}

/** In Canvas, the rules by which the work folds; nothing in Chat. */
export function useRules(): Rules | undefined {
  useHears();
  return canvas() ? { tools: look()?.tools ?? "folded", thoughts: look()?.thoughts ?? "folded" } : undefined;
}

/** The two layouts in the head of a thread. */
export function Mode(_: { thread: ThreadId }) {
  useHears();
  const on = canvas();
  const choice = (name: "Canvas" | "Chat", is: boolean) => (
    // (the keyboard stays where it is at a press of the mouse)
    <Tip words={name} side="bottom"><button type="button" class="sign" aria-pressed={on === is} onPointerDown={(e) => e.preventDefault()} onClick={() => turnTo(is)}><Icon of={is ? "canvas" : "chat"} /></button></Tip>
  );
  return <span class="layouts" role="group" aria-label="Layout">{choice("Canvas", true)}{choice("Chat", false)}</span>;
}

/** The same switch as a row of the thread's … menu, for a phone. */
export function LayoutRow({ onDone }: { onDone: () => void }) {
  // (on a phone nothing hovers: the last reply's Copy is pressed from here, and then shows what it says)
  const last = [...document.querySelectorAll<HTMLButtonElement>(".log .turn-end button")].at(-1);
  // (there is no + by the line: paste is enough, and a phone picks a photo from here)
  const photo = document.querySelector<HTMLInputElement>(".dock .attach input:not(:disabled)");
  return (
    <>
      {photo && <button type="button" role="menuitem" class="mn-row layout-row" onClick={() => { photo.click(); onDone(); }}><span class="cut">Add a photo</span></button>}
      {last && <button type="button" role="menuitem" class="mn-row layout-row" onClick={() => { last.click(); onDone(); }}><span class="cut">Copy last reply</span></button>}
      {canvas() && <button type="button" role="menuitem" class="mn-row layout-row" onClick={() => { onDone(); root.toggleAttribute("data-feet"); }}><span class="cut">{root.hasAttribute("data-feet") ? "Hide" : "Show"} times and tokens</span></button>}
      <button type="button" role="menuitem" class="mn-row layout-row" onClick={() => { onDone(); turnTo(!canvas()); }}><span class="cut">Switch to {canvas() ? "Chat" : "Canvas"}</span></button>
    </>
  );
}
