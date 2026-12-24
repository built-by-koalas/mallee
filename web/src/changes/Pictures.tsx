import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import type { Link } from "../link.ts";
import type { Calls, ThreadId } from "../wire.ts";
import { sizeOf } from "../words.ts";

type Told = Calls["picture"]["result"];
/** One side as it is drawn. No `picture`: `why` says what stands there instead. */
interface Side { size: number | undefined; width: number | undefined; height: number | undefined; why: string | undefined; picture: ImageBitmap | undefined }
/** A side is undefined where the change has nothing of the file there. */
type Sides = { before: Side | undefined; after: Side | undefined } | { error: string };

/** A picture is kept no wider than this: two of them never take more of the window. */
const WIDEST = 1600;

// one at a time, over all cards: one answer can be 7 MB, and the other connections are for a No or a Stop
let asked: Promise<unknown> = Promise.resolve();

/** Its bytes are drawn on a canvas: the page's policy lets no picture come from data or blob addresses. */
async function sideOf(told: Told): Promise<Side | undefined> {
  const { size, width, height, type, data } = told;
  let { why } = told;
  if (size === undefined && why === undefined) return undefined;
  let picture: ImageBitmap | undefined;
  if (data !== undefined) {
    try {
      const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
      picture = await createImageBitmap(new Blob([bytes], { type: type ?? "" }), (width ?? 0) > WIDEST ? { resizeWidth: WIDEST } : {});
    } catch {
      why = "This picture can’t be read.";
    }
  }
  return { size, width, height, why, picture };
}

function One({ of, words, path }: { of: Side; words: string; path: string }): JSX.Element {
  const { picture } = of;
  const facts = [words, of.width !== undefined && of.height !== undefined && `${of.width} × ${of.height}`, of.size !== undefined && sizeOf(of.size)];
  return (
    <figure class="ch-pic">
      <figcaption>{facts.filter(Boolean).join(" · ")}</figcaption>
      {picture ? (
        // (its size is set anew each time, which clears it: nothing see-through is drawn twice over itself)
        <canvas role="img" aria-label={`${words}: ${path}`} ref={(c) => {
          if (!c) return;
          c.width = picture.width;
          c.height = picture.height;
          c.getContext("2d")?.drawImage(picture, 0, 0);
        }} />
      ) : <p>{of.why}</p>}
    </figure>
  );
}

/** A picture with one side only. */
export type Alone = "new" | "deleted" | undefined;

/** A changed picture, as it was beside as it is. Asked for once it comes near the view, and again when `mark` changes;
 *  what is shown stays until the new one is there. */
export function Pictures({ thread, path, ask, mark, onAlone }: { thread: ThreadId; path: string; ask: Link["ask"]; mark: string; onAlone: (alone: Alone) => void }): JSX.Element {
  const box = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState(false);
  const [sides, setSides] = useState<Sides>();
  const [again, setAgain] = useState(0);
  useEffect(() => {
    const watch = new IntersectionObserver((seen) => { if (seen.some((s) => s.isIntersecting)) setNear(true); }, { rootMargin: "300px" });
    watch.observe(box.current!);
    return () => watch.disconnect();
  }, []);
  useEffect(() => {
    if (!near) return;
    let on = true;
    const one = async (before: boolean): Promise<Side | undefined | { error: string }> => {
      const told = await ask("picture", { thread, path, before });
      return "error" in told ? { error: told.error } : sideOf(told.result);
    };
    asked = asked.then(async () => {
      if (!on) return;
      const before = await one(true);
      if (!on) return;
      if (before && "error" in before) return setSides(before);
      const after = await one(false);
      if (!on) return;
      if (after && "error" in after) return setSides(after);
      setSides({ before, after });
      onAlone(before && !after ? "deleted" : after && !before ? "new" : undefined);
    }).catch(() => {});
    return () => void (on = false);
  }, [near, thread, path, ask, mark, again]);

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
