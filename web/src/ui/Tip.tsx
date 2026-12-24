// The words of a button that shows only a sign: on hover, on keyboard focus, on a long press. UI SDK's tooltip, loaded
// once the first one is drawn; until it is there the button stands and works as it is, and nothing moves as it comes.
import { cloneElement, h, type VNode } from "preact";
import { useEffect, useRef } from "preact/hooks";
import "./tip.css";

const LONG = 500;
const STAYS = 1500;

/** `words` also become the button's accessible name, so what is shown and what is read out can't differ. No `title` beside
 *  it: two would show. `keys`: the key that does the same, as it is printed. */
export function Tip({ words, keys, side, children }: { words: string; keys?: string | undefined; side?: "top" | "bottom" | "left" | "right"; children: VNode<{ "aria-label"?: string }> }) {
  const tip = useRef<HTMLElement & { open?: boolean }>(null);
  const held = useRef<number | undefined>(undefined);
  /** a long press showed the words: the click that ends it presses nothing */
  const read = useRef(false);
  useEffect(() => {
    void import("@ui-sdk/web/tooltip");
    return () => clearTimeout(held.current);
  }, []);
  const show = (open: boolean): void => { if (tip.current) tip.current.open = open; };
  // (by `h`: a tag of the library's own needs no type of ours this way)
  return h("ui-tooltip", {
    ref: tip, delay: "400", class: "tip",
    onPointerDown: (e: PointerEvent) => {
      read.current = false;
      if (e.pointerType !== "touch") return;
      clearTimeout(held.current);
      held.current = window.setTimeout(() => { read.current = true; show(true); }, LONG);
    },
    onPointerUp: () => {
      clearTimeout(held.current);
      if (read.current) held.current = window.setTimeout(() => show(false), STAYS);
    },
    onPointerCancel: () => clearTimeout(held.current),
    onClickCapture: (e: Event) => { if (read.current) { read.current = false; e.preventDefault(); e.stopPropagation(); } },
    onContextMenu: (e: Event) => { if (held.current !== undefined && read.current) e.preventDefault(); },
  },
    h("ui-tooltip-trigger", null, cloneElement(children, { "aria-label": words })),
    h("ui-tooltip-content", { side: side ?? "top" }, words, keys && h("kbd", null, keys)));
}
