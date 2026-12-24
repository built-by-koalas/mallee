import { useEffect, useLayoutEffect, useState } from "preact/hooks";
import type { Link } from "./link.ts";
import type { AgentName, Calls, ThreadId } from "./wire.ts";
import { atOf, slashed } from "./words.ts";

type Listed = NonNullable<Calls["commands"]["result"]["commands"]>;
type Named = Calls["names"]["result"]["names"];
/** One thing the box can go on with. Without `put` it can't be taken here. */
interface Offer { name: string; about: string; put: string | undefined }

/** A list over the box. Taking one only changes what is in the box: nothing is sent, and Enter is as before. */
function Offers({ label, of, onPick }: { label: string; of: readonly Offer[]; onPick: (put: string) => void }) {
  const [shut, setShut] = useState(false);
  const found = shut ? [] : of;
  const first = found.find((o) => o.put !== undefined)?.put;
  // (a layout effect: the Tab may come with the drawing that shows the list)
  useLayoutEffect(() => {
    if (found.length === 0) return;
    const key = (e: KeyboardEvent): void => {
      if (e.key === "Escape") setShut(true);
      else if (e.key === "Tab" && !e.shiftKey && first !== undefined && e.target instanceof HTMLTextAreaElement) onPick(first);
      else return;
      e.preventDefault();
      e.stopPropagation();
    };
    addEventListener("keydown", key, true);
    return () => removeEventListener("keydown", key, true);
  });
  if (found.length === 0) return null;
  return (
    <div class="onbox modes slash" role="group" aria-label={label}>
      {found.map((o) => (
        <button key={o.name} type="button" class="modes-row" aria-disabled={o.put === undefined} onClick={() => o.put !== undefined && onPick(o.put)}>
          <b>{o.name}</b><small>{o.about}</small>
        </button>
      ))}
      <div class="modes-foot"><span aria-hidden="true"><kbd>Tab</kbd>takes the first</span></div>
    </div>
  );
}

/** What a `/` can go on with. */
export function Slash({ thread, agent, typed, ask, onPick }: { thread: ThreadId; agent: AgentName; typed: string; ask: Link["ask"]; onPick: (text: string) => void }) {
  const [all, setAll] = useState<Listed>();
  useEffect(() => {
    let here = true;
    void ask("commands", { thread, agent }).then((told) => { if (here && "result" in told) setAll(told.result.commands ?? []); });
    return () => { here = false; };
  }, [thread, agent]);
  return <Offers label={`${agent}’s commands and skills`} of={slashed(typed, all ?? []).map((c) => ({ name: c.name, about: c.text === undefined ? "Only in the terminal" : c.about, put: c.text }))} onPick={onPick} />;
}

/** The files an `@` at the end of the box can name. */
export function At({ thread, box, ask, onPick }: { thread: ThreadId; box: string; ask: Link["ask"]; onPick: (text: string) => void }) {
  const at = atOf(box);
  const [told, setTold] = useState<{ typed: string; names: Named }>();
  const [again, ask_again] = useState(0);
  const typed = at?.typed;
  useEffect(() => {
    if (typed === undefined) return;
    let here = true, later: ReturnType<typeof setTimeout> | undefined;
    void ask("names", { thread, typed }).then((t) => {
      if (!here) return;
      if ("result" in t) setTold({ typed, names: t.result.names });
      // (one was still on its way: mallee takes one at a time)
      else if (t.code === "changed") later = setTimeout(() => ask_again(again + 1), 150);
    });
    return () => { here = false; clearTimeout(later); };
  }, [thread, typed, again]);
  // (never a list for other letters than those that stand there)
  if (!at || !told || told.typed !== at.typed) return null;
  // (a list that Esc closed stays closed for that @ alone)
  return <Offers key={at.from} label="Files to name" of={told.names.map((n) => ({ name: n.path, about: n.changed ? "changed" : "", put: box.slice(0, at.from) + n.text }))} onPick={onPick} />;
}
