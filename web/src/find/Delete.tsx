import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { nameOf } from "../list.ts";
import type { Row } from "../wire.ts";
import type { Ends, FindAsk } from "./calls.ts";
import { unheard } from "./menu.ts";
import { Over } from "./Over.tsx";
import "./find.css";

/** Looks first, then asks: what is pressed goes for what was shown, and for nothing else. */
export function Delete({ row, ask, onArchive, onDeleted, onLate, onClose }: { row: Row; ask: FindAsk; onArchive: () => void; onDeleted: (kept: string) => void; /** an answer that came once this was closed */ onLate: (says: string) => void; onClose: () => void }) {
  const [ends, setEnds] = useState<Ends>();
  const [says, setSays] = useState<string>();
  const [at, setAt] = useState<"looks" | "asks" | "deletes" | "long" | "stuck">("looks");
  const cancel = useRef<HTMLButtonElement>(null);
  const here = useRef(true);
  const look = async (): Promise<void> => {
    setAt("looks");
    const told = await ask("thread_ends", { thread: row.thread });
    if ("error" in told) {
      setSays(told.error);
      return setAt("stuck");
    }
    setEnds(told.result);
    setAt("asks");
  };
  useLayoutEffect(() => {
    cancel.current?.focus();
    return () => { here.current = false; };
  }, []);
  useEffect(() => void look(), []);

  const press = async (): Promise<void> => {
    if (!ends || at !== "asks") return;
    setSays(undefined);
    setAt("deletes");
    // What had the keyboard can't be pressed meanwhile.
    cancel.current?.focus();
    const long = setTimeout(() => setAt("long"), 3000);
    const told = await ask("thread_delete", { thread: row.thread, stamp: ends.stamp }, crypto.randomUUID());
    clearTimeout(long);
    if (!("error" in told)) return onDeleted(told.result.kept);
    const why = told.code === "maybe" ? `Nobody knows whether it was deleted. ${told.error}` : `Not deleted. ${told.error}`;
    if (!here.current) return onLate(`“${nameOf(row)}”: ${why}`);
    setSays(why);
    // As it is now, for the next press.
    await look();
  };
  const may = ends?.delete === true;
  const loses = ends && unheard(ends);
  return (
    <Over class="dl" label={`Delete “${nameOf(row)}”?`} onClose={onClose}>
      <h2>Delete “{nameOf(row)}”?</h2>
      {typeof ends?.delete === "string" ? <p>{ends.delete}</p> : (
        <>
          <p>Its file moves to mallee’s own bin on this computer, and search forgets it. The files {row.agent} changed stay as they are.</p>
          {loses !== undefined && <p class="dl-loses">{loses}</p>}
        </>
      )}
      <p>Archiving only puts it away: you can still find the thread, and go on with it.</p>
      <p role="status">{at === "looks" ? "Looking whether something runs in it…" : at === "deletes" ? "Deleting…" : at === "long" ? "Still deleting. No other agent can be started until it is done." : ""}</p>
      {says !== undefined && <p class="dl-why" role="alert">{says}</p>}
      <div class="dl-go">
        <button type="button" class="b" ref={cancel} onClick={onClose}>{at === "deletes" || at === "long" ? "Close" : "Cancel"}</button>
        {at !== "deletes" && at !== "long" && <button type="button" class="b" onClick={onArchive}>Archive</button>}
        {at === "stuck" ? <button type="button" class="b" onClick={() => { setSays(undefined); void look(); }}>Look again</button>
          : (ends === undefined || may) && <button type="button" class="b risk" disabled={at !== "asks"} onClick={() => void press()}>Delete</button>}
      </div>
    </Over>
  );
}
