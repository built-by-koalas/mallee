import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import type { Link } from "../link.ts";
import type { Offer } from "./calls.ts";
import "./back.css";

/** So long the block stands before a click counts, as in the terminal: a click meant for what stood there before is none. */
const STANDS = 700;
/** While it is shown it is looked whether it was answered elsewhere. */
const AGAIN = 2000;

/** A key held down is no press. */
const held = (e: KeyboardEvent) => { if (e.repeat) e.preventDefault(); };

/** A click leaves the keyboard where it was: after one that came too early, an Enter is no answer. */
const unfocused = (e: MouseEvent) => e.preventDefault();

/** After a restart, over the start page: what was working, to go on with or not. Nothing is chosen for the person, and
 *  nothing is drawn where nothing is offered. */
export function Back({ ask, up }: { ask: Link["ask"]; up: boolean }): JSX.Element | null {
  const [offer, setOffer] = useState<Offer>();
  const [said, setSaid] = useState<string[]>([]);
  const [going, setGoing] = useState(false);
  const drawn = useRef({ stamp: "", at: 0 });
  const look = async () => {
    const told = await ask("back_look", {});
    if ("result" in told) setOffer(told.result.offer);
  };
  useEffect(() => { if (up) void look(); }, [up]);
  useEffect(() => {
    if (!up || !offer || going) return;
    const timer = setInterval(() => void look(), AGAIN);
    return () => clearInterval(timer);
  }, [up, offer?.stamp, going]);
  if (offer && drawn.current.stamp !== offer.stamp) drawn.current = { stamp: offer.stamp, at: performance.now() };

  const answer = async (yes: boolean) => {
    if (!offer || going || !up || performance.now() - drawn.current.at < STANDS) return;
    setGoing(true);
    const told = await ask("back_answer", { stamp: offer.stamp, yes }, crypto.randomUUID());
    setGoing(false);
    if ("result" in told) {
      setOffer(undefined);
      // (only what didn't come back is worth a line: the others are in the list)
      setSaid(told.result.said.filter((line) => line.includes("not resumed")));
    } else {
      setSaid([told.error]);
      await look();
    }
  };

  if (!offer && said.length === 0) return null;
  return (
    <section class="bk" aria-label="These were working">
      {offer && <>
        <h2>These were working</h2>
        <ul class="bk-rows">
          {offer.rows.map((row, i) => (
            <li key={i}><b>{row.name}</b><span>{row.agent}</span><span>{row.task}</span><small>{row.folder}</small></li>
          ))}
        </ul>
        {offer.notes.map((note) => <p key={note}>{note}</p>)}
        <div class="bk-go">
          <button type="button" class="b" aria-disabled={going || !up} onKeyDown={held} onMouseDown={unfocused} onClick={() => void answer(true)}>Go on</button>
          <button type="button" class="b" aria-disabled={going || !up} onKeyDown={held} onMouseDown={unfocused} onClick={() => void answer(false)}>Not now</button>
        </div>
      </>}
      {said.map((line) => <p key={line} role="status">{line}</p>)}
    </section>
  );
}
