import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import type { Link } from "../link.ts";
import type { Calls, ThreadId } from "../wire.ts";
import { sizeOf } from "../words.ts";
import { fitWidth } from "./changes.ts";
import { holder, keyOf } from "./held.ts";

type Told = Calls["picture"]["result"];
/** One side as it is drawn. No `picture`: `why` says what stands there instead. */
export interface Side { size: number | undefined; width: number | undefined; height: number | undefined; why: string | undefined; picture: ImageBitmap | undefined }
/** A side is undefined where the change has nothing of the file there. */
type Sides = { before: Side | undefined; after: Side | undefined } | { error: string };

// one at a time, over all cards: one answer can be 7 MB, and the other connections are for a No or a Stop
let asked: Promise<unknown> = Promise.resolve();
// ponytail: one ceiling for the page, about six of the largest sides; a picture dropped from it is asked for again
const held = holder(40 << 20);

/** Its bytes are drawn on a canvas: the page's policy lets no picture come from data or blob addresses. */
export async function sideOf(told: Told): Promise<Side | undefined> {
  const { size, width, height, type, data } = told;
  let { why } = told;
  if (size === undefined && why === undefined) return undefined;
  let picture: ImageBitmap | undefined;
  if (data !== undefined) {
    try {
      const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
      const fit = fitWidth(width ?? 0, height ?? 0);
      picture = await createImageBitmap(new Blob([bytes], { type: type ?? "" }), fit === undefined ? {} : { resizeWidth: fit });
    } catch {
      why = "This picture can’t be read.";
    }
  }
  return { size, width, height, why, picture };
}

export function One({ of, words, path }: { of: Side; words: string; path: string }): JSX.Element {
  const { picture } = of;
  const canvas = useRef<HTMLCanvasElement>(null);
  // drawn once, and the decoded copy given back at once: the canvas keeps its own
  useLayoutEffect(() => {
    const to = canvas.current;
    if (!to || !picture) return;
    to.width = picture.width;
    to.height = picture.height;
    to.getContext("2d")?.drawImage(picture, 0, 0);
    picture.close();
    // (gone, its memory goes at once)
    return () => void (to.width = 0);
  }, [picture]);
  const facts = [words, of.width !== undefined && of.height !== undefined && `${of.width} × ${of.height}`, of.size !== undefined && sizeOf(of.size)];
  return (
    <figure class="ch-pic">
      <figcaption>{facts.filter(Boolean).join(" · ")}</figcaption>
      {picture ? (
        <canvas ref={canvas} role="img" aria-label={`${words}: ${path}`} />
      ) : <p>{of.why}</p>}
    </figure>
  );
}

/** A changed picture, as it was beside as it is. Drawn only while it is near the view; asked for again only when its
 *  bytes are others, and what is shown stays until the new one is there. `from`: a renamed one's old name, where its old
 *  side is. */
export function Pictures({ thread, path, from, blob, was, deleted, ask, mark }: { thread: ThreadId; path: string; from: string | undefined; blob: string | undefined; was: string | undefined; deleted: boolean; ask: Link["ask"]; mark: string }): JSX.Element {
  const box = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState(false);
  const [sides, setSides] = useState<Sides>();
  const [again, setAgain] = useState(0);
  useEffect(() => {
    const watch = new IntersectionObserver((seen) => { setNear(seen.at(-1)!.isIntersecting); }, { rootMargin: "300px" });
    watch.observe(box.current!);
    return () => watch.disconnect();
  }, []);
  const keys = [true, false].map((before) => keyOf({ thread, path: before ? (from ?? path) : path, before, blob, was, deleted, mark }));
  useEffect(() => {
    const it = box.current!;
    if (!near) {
      // (its place is kept, so that nothing moves under the reader)
      if (it.offsetHeight > 0) it.style.minHeight = `${it.offsetHeight}px`;
      return setSides(undefined);
    }
    let on = true;
    const one = async (before: boolean): Promise<Side | undefined | { error: string }> => {
      const key = keys[before ? 0 : 1]!;
      const kept = held.get(key);
      if (kept) return sideOf(kept);
      const told = await ask("picture", { thread, path: before ? (from ?? path) : path, before });
      if ("error" in told) return { error: told.error };
      held.put(key, told.result);
      return sideOf(told.result);
    };
    asked = asked.then(async () => {
      if (!on) return;
      const before = await one(true);
      if (!on) return void (before && !("error" in before) && before.picture?.close());
      if (before && "error" in before) return setSides(before);
      const after = await one(false);
      if (!on) {
        for (const side of [before, after]) if (side && !("error" in side)) side.picture?.close();
        return;
      }
      it.style.minHeight = "";
      setSides(after && "error" in after ? after : { before, after });
    }).catch(() => {});
    return () => void (on = false);
  }, [near, ...keys, ask, again]);

  return (
    <div class="ch-pics" ref={box} aria-busy={sides === undefined}>
      {sides === undefined ? null : "error" in sides ? (
        <p>
          {sides.error || "This picture can’t be read right now."} <button type="button" class="plain" onClick={() => { setSides(undefined); setAgain((n) => n + 1); }}>Try again</button>
        </p>
      ) : (
        <>
          {sides.before && <One of={sides.before} words={sides.after ? "Before" : "Deleted"} path={path} />}
          {sides.after && <One of={sides.after} words={sides.before ? "After" : "New"} path={path} />}
        </>
      )}
    </div>
  );
}
