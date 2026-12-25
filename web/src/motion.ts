// What moves, and how: transform, opacity and clip-path, over in at most 260 ms, nothing with reduced motion. A move ends
// where the page has the thing anyway, so cutting one short is harmless, and none takes a click away. No View
// Transitions: the browser swallows clicks while one runs. The drawing with all of it: motion.html.
import type { RefObject } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";

export const OUT = "cubic-bezier(0.23, 1, 0.32, 1)";
export const IN_OUT = "cubic-bezier(0.77, 0, 0.175, 1)";

const less = typeof matchMedia === "function" ? matchMedia("(prefers-reduced-motion: reduce)") : undefined;
const still = (): boolean => less?.matches === true;

const moving = new WeakMap<Element, Animation>();
/** Only the new frame opts into reversible, pointer-initiated transitions. */
export function move(el: Element | null | undefined, from: Keyframe | Keyframe[], duration: number, easing = OUT, opening?: boolean): Animation | undefined {
  if (!el) return undefined;
  if (opening !== undefined) {
    const prior=moving.get(el);
    const rate=opening ? 1 : -1.25;
    if(prior?.playState==="running"){
      prior.updatePlaybackRate(rate);
      return prior;
    }
    const frames=still()?[{opacity:0}]:Array.isArray(from)?from:[from];
    const anim=el.animate([...frames,{}],{duration,easing});
    if(!opening){anim.currentTime=duration;anim.playbackRate=rate}
    moving.set(el,anim);
    return anim;
  }
  if(still())return undefined;
  return el.animate([...(Array.isArray(from) ? from : [from]), {}], { duration, easing });
}

const glides = new WeakMap<Element, Animation>();
/** From where it is seen now to where it belongs, `by` pixels away, also in the middle of a move. */
function glide(el: Element, by: number, duration: number): void {
  const before = glides.get(el);
  const left = before?.playState === "running" ? new DOMMatrix(getComputedStyle(el).transform).m42 : 0;
  before?.cancel();
  if (Math.abs(by + left) < 1) return;
  const next = move(el, { transform: `translateY(${by + left}px)` }, duration);
  if (next) glides.set(el, next);
}

interface Line { el: Element; top: number; sign: string }
function lines(): Map<string, Line> {
  const all = new Map<string, Line>();
  for (const a of document.querySelectorAll(".side a.row")) {
    const el = a.closest(".line") ?? a;
    all.set(a.getAttribute("href") ?? "", { el, top: el.getBoundingClientRect().top, sign: a.querySelector(".glyph")?.className ?? "" });
  }
  return all;
}

/** Draws, and moves what really changed: rows that make room, a sign. `went`: to another page. */
export function drawn(draw: () => void, went: boolean): void {
  if (still()) return draw();
  const old = lines();

  draw();

  const now = lines();
  // Choosing another thread only opens it. The list moves when a row came, went or changed its place.
  if (old.size > 0 && [...old.keys()].join("\n") !== [...now.keys()].join("\n")) {
    const seen = (top: number): boolean => top > -40 && top < innerHeight;
    for (const [key, { el, top }] of now) {
      const was = old.get(key);
      if (was && (seen(was.top) || seen(top))) glide(el, was.top - top, 220);
      // Its place is made first: never two rows of words over each other.
      else if (!was && seen(top)) {
        const above: Keyframe = { opacity: 0, transform: "translateY(-8px)" };
        move(el, [above, { ...above, offset: 0.4 }], 260, "ease");
      }
    }
  }
  for (const [key, { el, sign }] of now) {
    const was = old.get(key);
    if (was && was.sign !== sign) move(el.querySelector(".glyph"), { opacity: 0 }, 200);
  }
  if (went) move(document.querySelector(".main .column, .main .me-empty-inner"), { opacity: 0 }, 140);
}

/** How far down the end of the conversation is. Not scrollHeight: a column under way reaches further down than it will
 *  stand. With what stands over the column: Canvas keeps air there. */
export const endOf = (box: HTMLElement, column: HTMLElement): number =>
  column.offsetTop + column.clientHeight - box.clientHeight;

/** To the end of the conversation, without a jump. Not further than the beginning of a reply that is being written
 *  (`[data-writing]`): nobody loses the line they read. False when it stopped there. `whole`: the end itself is wanted. */
export function follow(box: HTMLElement, column: HTMLElement, first: boolean, whole: boolean): boolean {
  const before = box.scrollTop;
  const end = endOf(box, column);
  const reply = whole ? undefined : column.querySelector(".rest:not([hidden]) [data-writing]"); // (one in a hidden part has no place to stop at)
  const begins = reply ? before + reply.getBoundingClientRect().top - box.getBoundingClientRect().top - shiftOf(column) - 16 : end;
  const to = Math.max(before, Math.min(end, begins));
  box.scrollTop = to;
  if (!first && to - before < box.clientHeight) glide(column, to - before, 160);
  return to >= end - 1;
}
/** How far it still is from where it belongs, in the middle of a move. */
export const shiftOf = (el: Element): number => (glides.get(el)?.playState === "running" ? new DOMMatrix(getComputedStyle(el).transform).m42 : 0);

/** The move it is in the middle of, if it is in one. */
export const gliding = (el: Element): Animation | undefined => {
  const move = glides.get(el);
  return move?.playState === "running" ? move : undefined;
};

/** What of `whole` to show `ms` after `shown`: whole words, and what is waiting is used up in about 400 ms. */
export function paced(shown: string, whole: string, ms: number): string {
  let same = 0;
  while (same < shown.length && shown[same] === whole[same]) same++;
  const at = same + Math.max(1, Math.ceil(((whole.length - same) * ms) / 400));
  const gap = whole.slice(at).search(/\s/);
  return gap < 0 ? whole : whole.slice(0, at + gap);
}

/** A reply comes in bursts and is shown evenly. What is there at first is shown at once. */
export function usePaced(whole: string): string {
  const [shown, show] = useState(whole);
  const latest = useRef(whole);
  latest.current = whole;
  const behind = shown !== whole;
  useEffect(() => {
    if (!behind || still()) return undefined;
    let last = performance.now();
    const timer = setInterval(() => {
      const now = performance.now();
      const ms = now - last;
      last = now;
      show((s) => paced(s, latest.current, ms));
    }, 40);
    return () => clearInterval(timer);
  }, [behind]);
  return still() ? whole : shown;
}

/** A question opens out of the thread, from its top line down. `question`: what makes it another. That a click meant for
 *  what stood there before lands on no answer is the card's own care. */
export function useOpening(card: RefObject<HTMLElement | null>, question: string): void {
  useLayoutEffect(() => {
    // (its end is said: to `none` a clip can't move, it jumps halfway)
    const opens = move(card.current, [{ opacity: 0, clipPath: "inset(0 0 100% 0)" }, { clipPath: "inset(0)", offset: 1 }], 220);
    return () => opens?.cancel();
  }, [question]);
}
