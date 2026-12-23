// Whether a press on what is asked counts: only where all of it was in view, and it stood still for a moment.
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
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
  const [seen, setSeen] = useState(false);
  /** Why the last press did nothing. */
  const [early, setEarly] = useState(false);

  /** Where all stands now. */
  const look = (): void => {
    const [b, s, box] = [body.current, send.current, body.current?.closest(".scroll")];
    if (!b || !box || document.hidden) return;
    // What covers the conversation is a modal dialog. After it all begins again, as after a move.
    if (document.querySelector("dialog:modal")) {
      at.current = "";
      return;
    }
    const time = performance.now();
    if (s) {
      const r = s.getBoundingClientRect();
      const place = [r.x, r.y, r.width, r.height].map(Math.round).join(" ");
      if (place !== at.current) steady.moved(time);
      at.current = place;
    }
    const [r, v] = [b.getBoundingClientRect(), box.getBoundingClientRect()];
    if (sight.current.sees(Math.max(v.top, 0) - r.top, Math.min(v.bottom, innerHeight) - r.top, r.height)) {
      steady.seen(time);
      setSeen(true);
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
  useEffect(() => steady.moved(performance.now()), [up]);
  useEffect(() => {
    const box = body.current?.closest(".scroll");
    const looked = (): void => looks.current();
    // The window lay behind another, and what lay over it isn't known.
    const front = (): void => {
      if (document.hidden) return;
      steady.moved(performance.now());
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
    if (!does) setEarly(true);
    return does;
  };
  return { body, send, seen, early, counts };
}

export const MOVED = "Nothing was sent: this had just moved or changed. Look, then press again.";
