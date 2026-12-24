// Whether a press on what is asked counts: only where all of it was in view, and it stood still for a moment.
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { gliding } from "../motion.ts";
import { Steady } from "../question.ts";
import { Sight } from "./answer.ts";

/** `shown`: what is asked, and how much of it is shown. Another one begins anew. `there`: whether it is drawn now. */
export function useSeen(shown: string, up: boolean, there: boolean) {
  /** all that has to be seen */
  const body = useRef<HTMLDivElement>(null);
  /** the button */
  const send = useRef<HTMLButtonElement>(null);
  const [steady] = useState(() => new Steady());
  const sight = useRef(new Sight());
  const at = useRef("");
  /** The glide whose end is waited for. */
  const awaited = useRef<Animation | undefined>(undefined);
  const [seen, setSeen] = useState(false);
  /** Why the last press did nothing. */
  const [early, setEarly] = useState(false);
  /** All has stood still: a press that asks no more than that counts. */
  const [still, setStill] = useState(false);

  /** Where all stands now. */
  const look = (): void => {
    const [b, s, box] = [body.current, send.current, body.current?.closest(".scroll")];
    if (!b || !box || document.hidden) return;
    // What covers the conversation is a modal dialog. After it all begins again, as after a move.
    if (document.querySelector("dialog:modal")) {
      // (not drawn pale for it: that and the wait below would undo each other without end; after it, the place counts as new)
      at.current = "";
      return;
    }
    const time = performance.now();
    if (s) {
      const r = s.getBoundingClientRect();
      const place = [r.x, r.y, r.width, r.height].map(Math.round).join(" ");
      if (place !== at.current) {
        steady.moved(time);
        setStill(false);
      }
      at.current = place;
    }
    const [r, v] = [b.getBoundingClientRect(), box.getBoundingClientRect()];
    if (sight.current.sees(Math.max(v.top, 0) - r.top, Math.min(v.bottom, innerHeight) - r.top, r.height)) {
      steady.seen(time);
      setSeen(true);
    }
    // A glide of the conversation moves it and tells nobody. Meanwhile nothing stands, and the wait begins where it ends.
    const column = body.current?.closest(".column");
    const glide = column ? gliding(column) : undefined;
    if (glide) {
      steady.moved(time);
      setStill(false);
      // (once for each, however often it is looked at while it goes: a reply that streams cuts one short for the next
      // without end. One cut short is looked at too, and with it the one that took its place.)
      if (glide !== awaited.current) {
        awaited.current = glide;
        const ended = (): void => { steady.moved(performance.now()); looks.current(); };
        void glide.finished.then(ended, ended);
      }
    }
  };
  const looks = useRef(look);
  looks.current = look;

  useLayoutEffect(() => {
    if (steady.shows(shown, performance.now())) {
      sight.current = new Sight();
      setSeen(false);
      setEarly(false);
    }
    look();
  });
  useEffect(() => {
    steady.moved(performance.now());
    setStill(false);
  }, [up]);
  useEffect(() => {
    let timer = 0;
    const wait = (): void => {
      // (what an animation moved told nobody: it is found here, and the wait begins anew)
      looks.current();
      const left = steady.left(shown, performance.now());
      setStill(left === 0);
      if (left > 0) timer = window.setTimeout(wait, left);
    };
    if (there) wait();
    return () => clearTimeout(timer);
  });
  useEffect(() => {
    const box = body.current?.closest(".scroll");
    const looked = (): void => looks.current();
    // The window lay behind another, and what lay over it isn't known.
    const front = (): void => {
      if (document.hidden) return;
      steady.moved(performance.now());
      setStill(false);
      looks.current();
    };
    const sizes = new ResizeObserver(looked);
    for (const el of [box, box?.firstElementChild, body.current]) if (el) sizes.observe(el);
    box?.addEventListener("scroll", looked, { passive: true });
    addEventListener("focus", front);
    document.addEventListener("visibilitychange", front);
    document.addEventListener("close", looked, true);
    return () => {
      sizes.disconnect();
      box?.removeEventListener("scroll", looked);
      removeEventListener("focus", front);
      document.removeEventListener("visibilitychange", front);
      document.removeEventListener("close", looked, true);
    };
  }, [there]);
  useEffect(() => {
    if (!early) return;
    const timer = setTimeout(() => setEarly(false), 4000);
    return () => clearTimeout(timer);
  }, [early]);

  /** Whether a press now is one; else it is said why not. `repeat`: by a key that is held. `whole`: only once all was seen, as for a
   *  yes; comments ask only that all stood still. */
  const counts = (repeat: boolean, whole = true): boolean => {
    look();
    const does = whole ? steady.counts(shown, performance.now(), repeat) : steady.still(shown, performance.now(), repeat);
    // (what waits only for stillness is pale until then, and says nothing)
    if (!does && whole) setEarly(true);
    return does;
  };
  return { body, send, seen, early, still, counts };
}

export const MOVED = "Nothing was sent: this had just moved or changed. Look, then press again.";
