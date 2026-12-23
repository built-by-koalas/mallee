import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { nameOf } from "../list.ts";
import type { Row } from "../wire.ts";
import type { Ends, FindAsk, FindCalls } from "./calls.ts";
import { Deleting, type Last } from "./deleting.ts";
import { heldWords, helpersWords, unheard } from "./menu.ts";
import { Over } from "./Over.tsx";
import "./find.css";

interface Asked<M extends Last> { row: Row; ask: FindAsk; onDone: (done: FindCalls[M]["result"], /** what was shown at the press */ shown: Ends | undefined) => void; /** an answer that came once this was closed */ onLate: (says: string) => void; onClose: () => void }

/** The question before the last thing that can be done with a thread. `may`: whether it may be done, or why not. */
function Question<M extends Last>({ method, title: titled, verb, looks, does, long, may, says: words, beside, row, ask, onDone, onLate, onClose }: Asked<M> & { method: M; title: (ends: Ends | undefined) => string; verb: (ends: Ends | undefined) => string; looks: string; does: string; long: string; may: (ends: Ends) => true | string; says: (ends: Ends | undefined) => ComponentChildren; beside?: (can: boolean) => ComponentChildren }) {
  const cancel = useRef<HTMLButtonElement>(null);
  const here = useRef(true);
  const pressed = useRef(-Infinity);
  const [{ at, ends, says }, setStands] = useState<Deleting<M>["stands"]>({ at: "looks" });
  const [its] = useState(() => new Deleting(method, row.thread, ask, setStands));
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
    if ("done" in told) return onDone(told.done, ends);
    if (!here.current) return onLate(`“${nameOf(row)}”: ${told.why}`);
    // As it is now, for the next press.
    await its.look(told.why);
  };
  const title = titled(ends);
  const [goes, asks] = [at === "does" || at === "long", at === "asks"];
  return (
    <Over class="dl" label={title} says="dl-says" onClose={onClose}>
      <h2>{title}</h2>
      <div id="dl-says">{words(ends)}</div>
      <p role="status">{at === "looks" ? looks : at === "does" ? does : at === "long" ? long : ""}</p>
      {says !== undefined && <p class="dl-why" role="alert">{says}</p>}
      <div class="dl-go">
        {/* (alone, it stands where the other was: the second press of a double click isn't for it) */}
        <button type="button" class="b" ref={cancel} onClick={() => { if (performance.now() - pressed.current > 1000) onClose(); }}>{goes ? "Close" : "Cancel"}</button>
        {!goes && beside?.(asks || at === "stuck")}
        {at === "stuck" ? <button type="button" class="b" onClick={() => { cancel.current?.focus(); void its.look(); }}>Look again</button>
          : (ends === undefined || may(ends) === true) && <button type="button" class="b risk" aria-describedby="dl-says" disabled={!asks} onClick={() => void press()}>{verb(ends)}</button>}
      </div>
    </Over>
  );
}

export function Delete({ onArchive, ...asked }: Asked<"thread_delete"> & { onArchive: () => void }) {
  const { row } = asked;
  return (
    <Question
      {...asked}
      method="thread_delete"
      title={() => `Delete “${nameOf(row)}”?`}
      verb={() => "Delete"}
      looks="Looking whether something runs in it…"
      does="Deleting…"
      long="Still deleting. No other agent can be started until it is done."
      may={(ends) => ends.delete}
      says={(ends) => {
        const loses = ends && unheard(ends);
        return (
          <>
            {typeof ends?.delete === "string" ? <p>{ends.delete}</p> : (
              <>
                <p>Its file moves to mallee’s own bin on this computer, and search forgets it. The files {row.agent} changed stay as they are.</p>
                {loses !== undefined && <p class="dl-loses">{loses}</p>}
              </>
            )}
            <p>Archiving only puts it away: you can still find the thread, and go on with it.</p>
          </>
        );
      }}
      // (it can come to stand where Delete was pressed)
      beside={(can) => <button type="button" class="b" disabled={!can} onClick={onArchive}>Archive</button>}
    />
  );
}

/** Its agent, with all that it started. The thread stays. */
export function End(asked: Asked<"thread_end">) {
  const { row } = asked;
  // (as it was looked at: another can have taken the thread over since its row was told)
  const agent = (ends: Ends | undefined): string => ends?.agent?.name ?? row.agent;
  const says = (ends: Ends | undefined): ComponentChildren => {
    if (typeof ends?.end === "string") return <p>{ends.end}</p>;
    const [helpers, held] = [ends && helpersWords(ends), ends && heldWords(ends)];
    return (
      <>
        {ends?.agent?.does === "works" && <p>It is working right now: that stops.</p>}
        {ends?.agent?.does === "asks" && <p>It is asking you something. The question ends with it.</p>}
        {helpers !== undefined && <p>{helpers}</p>}
        {ends?.own_box && <p class="dl-loses">Words may stand in {agent(ends)}’s own box. They would be lost.</p>}
        {held !== undefined && <p>{held}</p>}
        <p>What it started in the background is asked to end too. Jobs of mallee run go on.</p>
        <p>What it has changed so far stays. The thread stays too, and you can go on with it later.</p>
      </>
    );
  };
  return <Question {...asked} method="thread_end" title={(ends) => `End ${agent(ends)} in “${nameOf(row)}”?`} verb={(ends) => `End ${agent(ends)}`} looks="Looking what runs in it…" does="Ending…" long="Still ending." may={(ends) => ends.end} says={says} />;
}
