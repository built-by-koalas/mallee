import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { nameOf } from "../list.ts";
import type { Row } from "../wire.ts";
import type { FindAsk } from "./calls.ts";
import { Deleting } from "./deleting.ts";
import { unheard } from "./menu.ts";
import { Over } from "./Over.tsx";
import "./find.css";

export function Delete({ row, ask, onArchive, onDeleted, onLate, onClose }: { row: Row; ask: FindAsk; onArchive: () => void; onDeleted: (kept: string) => void; /** an answer that came once this was closed */ onLate: (says: string) => void; onClose: () => void }) {
  const cancel = useRef<HTMLButtonElement>(null);
  const here = useRef(true);
  const pressed = useRef(-Infinity);
  const [{ at, ends, says }, setStands] = useState<Deleting["stands"]>({ at: "looks" });
  const [its] = useState(() => new Deleting(row.thread, ask, setStands));
  useLayoutEffect(() => {
    cancel.current?.focus();
    return () => { here.current = false; };
  }, []);
  useEffect(() => void its.look(), []);

  const press = async (): Promise<void> => {
    pressed.current = performance.now();
    // What had the keyboard can't be pressed meanwhile.
    cancel.current?.focus();
    const told = await its.press();
    if (!told) return;
    if ("kept" in told) return onDeleted(told.kept);
    if (!here.current) return onLate(`“${nameOf(row)}”: ${told.why}`);
    // As it is now, for the next press.
    await its.look(told.why);
  };
  const loses = ends && unheard(ends);
  const [goes, asks] = [at === "deletes" || at === "long", at === "asks"];
  return (
    <Over class="dl" label={`Delete “${nameOf(row)}”?`} says="dl-says" onClose={onClose}>
      <h2>Delete “{nameOf(row)}”?</h2>
      <div id="dl-says">
        {typeof ends?.delete === "string" ? <p>{ends.delete}</p> : (
          <>
            <p>Its file moves to mallee’s own bin on this computer, and search forgets it. The files {row.agent} changed stay as they are.</p>
            {loses !== undefined && <p class="dl-loses">{loses}</p>}
          </>
        )}
        <p>Archiving only puts it away: you can still find the thread, and go on with it.</p>
      </div>
      <p role="status">{at === "looks" ? "Looking whether something runs in it…" : at === "deletes" ? "Deleting…" : at === "long" ? "Still deleting. No other agent can be started until it is done." : ""}</p>
      {says !== undefined && <p class="dl-why" role="alert">{says}</p>}
      <div class="dl-go">
        {/* (alone, it stands where Delete was: the second press of a double click isn't for it) */}
        <button type="button" class="b" ref={cancel} onClick={() => { if (performance.now() - pressed.current > 1000) onClose(); }}>{goes ? "Close" : "Cancel"}</button>
        {/* (it can come to stand where Delete was pressed) */}
        {!goes && <button type="button" class="b" disabled={!asks && at !== "stuck"} onClick={onArchive}>Archive</button>}
        {at === "stuck" ? <button type="button" class="b" onClick={() => { cancel.current?.focus(); void its.look(); }}>Look again</button>
          : (ends === undefined || ends.delete === true) && <button type="button" class="b risk" aria-describedby="dl-says" disabled={!asks} onClick={() => void press()}>Delete</button>}
      </div>
    </Over>
  );
}
