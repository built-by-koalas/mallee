import { useEffect, useLayoutEffect, useState } from "preact/hooks";
import type { Link } from "./link.ts";
import type { AgentName, Calls, ThreadId } from "./wire.ts";
import { slashed } from "./words.ts";

type Listed = NonNullable<Calls["commands"]["result"]["commands"]>;

/** What a `/` can go on with, over the box. Picking one only puts it into the box: nothing is sent, and Enter is as before. */
export function Slash({ thread, agent, typed, ask, onPick }: { thread: ThreadId; agent: AgentName; typed: string; ask: Link["ask"]; onPick: (text: string) => void }) {
  const [all, setAll] = useState<Listed>();
  const [shut, setShut] = useState(false);
  useEffect(() => {
    let here = true;
    void ask("commands", { thread, agent }).then((told) => { if (here && "result" in told) setAll(told.result.commands ?? []); });
    return () => { here = false; };
  }, [thread, agent]);
  const found = shut ? [] : slashed(typed, all ?? []);
  const first = found.find((c) => c.text !== undefined)?.text;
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
    <div class="onbox modes slash" role="group" aria-label={`${agent}’s commands and skills`}>
      {found.map((c) => (
        <button key={c.name} type="button" class="modes-row" aria-disabled={c.text === undefined} onClick={() => c.text !== undefined && onPick(c.text)}>
          <b>{c.name}</b><small>{c.text === undefined ? "Only in the terminal" : c.about}</small>
        </button>
      ))}
      <div class="modes-foot"><span aria-hidden="true"><kbd>Tab</kbd>takes the first</span></div>
    </div>
  );
}
