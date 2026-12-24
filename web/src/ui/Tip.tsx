// The words of a button that shows only a sign: on hover, on keyboard focus, on a long press. One UI SDK tooltip for the
// whole page, moved to whichever button is asked about, and loaded when the first one is: a page opens without paying for
// words nobody has asked for.
import { cloneElement, Fragment, h, render, type VNode } from "preact";
import { useEffect, useRef } from "preact/hooks";
import "./tip.css";

const SOON = 400;
/** Going from one button to the next one, the words come at once. */
const WARM = 300;
const LONG = 500;
const STAYS = 1500;

type Side = "top" | "bottom" | "left" | "right";
interface Said { words: string; keys: string | undefined; also: readonly [words: string, keys: string] | undefined; side: Side }
type Tooltip = HTMLElement & { open?: boolean };

let one: { tip: Tooltip; box: HTMLElement } | undefined;
/** The button that the words are asked for, and since when nobody's are. */
let asked: Element | undefined;
let left = -WARM;

function draw(box: HTMLElement, { words, keys, also, side }: Said): void {
  box.setAttribute("side", side);
  render(h(Fragment, null, words, keys && h("kbd", null, keys), also && h("div", { class: "tip-also" }, also[0], h("kbd", null, also[1]))), box);
}

async function show(at: Element, said: Said): Promise<void> {
  hide(asked); // (the button it was at no longer points at its words)
  asked = at;
  await import("@ui-sdk/web/tooltip");
  if (asked !== at || !at.isConnected) return;
  if (!one) {
    const tip = document.createElement("ui-tooltip") as Tooltip;
    const box = document.createElement("ui-tooltip-content");
    tip.className = "tip";
    box.id = "tip-words";
    tip.append(box);
    document.body.append(tip);
    one = { tip, box };
  }
  one.tip.open = false; // (it takes its place as it opens)
  draw(one.box, said);
  // (the element itself, not its id: an id in the attribute is not looked up. The library's type knows only the string.)
  Object.assign(one.box, { anchor: at });
  at.setAttribute("aria-describedby", one.box.id);
  one.tip.open = true;
}

function hide(at: Element | null | undefined): void {
  if (!at || asked !== at) return;
  asked = undefined;
  if (at.getAttribute("aria-describedby") !== "tip-words") return;
  left = performance.now();
  at.removeAttribute("aria-describedby");
  if (one) one.tip.open = false;
}

/** `words` also become the button's accessible name, so what is shown and what is read out can't differ. No `title` beside
 *  it: two would show. `keys`: the key that does the same, as it is printed. `also`: a second, quiet line with its
 *  own key, for what no button does. */
export function Tip({ words, keys, also, side = "top", children }: { words: string; keys?: string | undefined; also?: readonly [words: string, keys: string]; side?: Side; children: VNode<{ "aria-label"?: string }> }) {
  const here = useRef<HTMLElement>(null);
  const timer = useRef<number | undefined>(undefined);
  /** a long press showed the words: the click that ends it presses nothing */
  const read = useRef(false);
  const button = (): Element | null | undefined => here.current?.firstElementChild;
  const said: Said = { words, keys, also, side };
  const now = useRef(said);
  now.current = said;
  const open = (after: number): void => {
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      const at = button();
      if (at) void show(at, now.current);
    }, after);
  };
  const close = (): void => {
    clearTimeout(timer.current);
    hide(button());
  };
  // (words that change while they are read, and a button that goes)
  useEffect(() => { if (one && asked && asked === button()) draw(one.box, said); }, [words, keys]);
  useEffect(() => {
    const at = button();
    return () => { clearTimeout(timer.current); hide(at); };
  }, []);
  return h("tip-at", {
    ref: here, class: "tip",
    onPointerEnter: (e: PointerEvent) => { if (e.pointerType !== "touch") open(performance.now() - left < WARM ? 0 : SOON); },
    onPointerLeave: (e: PointerEvent) => { if (e.pointerType !== "touch") close(); },
    onFocusIn: (e: FocusEvent) => { if (e.target instanceof Element && e.target.matches(":focus-visible")) open(0); },
    onFocusOut: close,
    onKeyDown: (e: KeyboardEvent) => { if (e.key === "Escape") close(); },
    onPointerDown: (e: PointerEvent) => {
      read.current = false;
      close();
      if (e.pointerType !== "touch") return;
      timer.current = window.setTimeout(() => {
        const at = button();
        read.current = true;
        if (at) void show(at, now.current);
      }, LONG);
    },
    onPointerUp: (e: PointerEvent) => {
      if (e.pointerType !== "touch") return;
      clearTimeout(timer.current);
      if (read.current) timer.current = window.setTimeout(() => hide(button()), STAYS);
    },
    onPointerCancel: () => clearTimeout(timer.current),
    onClickCapture: (e: Event) => {
      if (read.current) { read.current = false; e.preventDefault(); e.stopPropagation(); } else close();
    },
    onContextMenu: (e: Event) => { if (read.current) e.preventDefault(); },
  }, cloneElement(children, { "aria-label": words }));
}
