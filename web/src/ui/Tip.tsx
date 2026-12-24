// The words of a button that shows only a sign: on hover, on keyboard focus, on a long press. UI SDK's tooltip, loaded
// once the first one is drawn; until it is there the button stands and works as it is, and nothing moves as it comes.
import { cloneElement, h, type VNode } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import "./tip.css";

const LONG = 500;
const STAYS = 1500;

/** `words` also become the button's accessible name, so what is shown and what is read out can't differ. No `title` beside
 *  it: two would show. `keys`: the key that does the same, as it is printed. `also`: a second, quiet line with its
 *  own key, for what no button does. */
export function Tip({ words, keys, also, side, children }: { words: string; keys?: string | undefined; also?: readonly [words: string, keys: string]; side?: "top" | "bottom" | "left" | "right"; children: VNode<{ "aria-label"?: string }> }) {
  const tip = useRef<HTMLElement & { open?: boolean }>(null);
  const held = useRef<number | undefined>(undefined);
  /** a long press showed the words: the click that ends it presses nothing */
  const read = useRef(false);
  /** The words are only in the page once somebody goes for the button. The library hides them a moment after they come:
   *  until then they take room, and whoever measures the page just then (a thread keeping its reader's place) is off by it. */
  const [wanted, setWanted] = useState(false);
  const want = (): void => setWanted(true);
  useEffect(() => {
    void import("@ui-sdk/web/tooltip");
    return () => clearTimeout(held.current);
  }, []);
  const show = (open: boolean): void => { if (tip.current) tip.current.open = open; };
  // (by `h`: a tag of the library's own needs no type of ours this way)
  return h("ui-tooltip", {
    ref: tip, delay: "400", class: "tip",
    onPointerEnter: want,
    onFocusIn: want,
    onPointerDown: (e: PointerEvent) => {
      read.current = false;
      want();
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
    wanted && h("ui-tooltip-content", { side: side ?? "top" }, words, keys && h("kbd", null, keys), also && h("div", { class: "tip-also" }, also[0], h("kbd", null, also[1]))));
}
