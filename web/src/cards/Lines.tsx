// A plan line by line, with what the person says to its lines: /tmp/mac-design/web-full, "day-plan" and "day-plannote".
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { Field } from "../Composer.tsx";
import { counts } from "../letters.ts";
import { Icon } from "../Marks.tsx";
import { aside, begun, makes, margin, room, takesOut, types, type Comment, type Comments, type Line, spans } from "./comments.ts";
import { Exact } from "./Exact.tsx";
import "./lines.css";

const Words = ({ of }: { of: string }) => <>{spans(of).map((s, i) => (s.code ? <code key={i}><Exact of={s.text} /></code> : <Exact key={i} of={s.text} />))}</>;

/** `can`: comments can be written. `at`: the line whose box is open. All of the plan stands there as it was written, not as Markdown: that leaves out where a
 *  link leads, or what stands behind a fence. */

export function Lines({ lines, of, can, at, setAt, change }: { lines: readonly Line[]; of: Comments; can: boolean; at: number | undefined; setAt: (at: number | undefined) => void; change: (to: (was: Comments) => Comments) => void }) {
  const all = useRef<HTMLDivElement>(null);
  // One stop for the Tab key: the arrows go on from there.
  const [stop, setStop] = useState<number | undefined>(undefined);
  const first = lines.findIndex((l) => l.takes);
  const tab = stop !== undefined && lines[stop]?.takes ? stop : first;
  const line = (i: number): HTMLElement | null | undefined => all.current?.querySelector<HTMLElement>(`[data-line="${i}"]`);
  // The box is gone: the keyboard goes on at its line.
  const back = useRef<number | undefined>(undefined);
  useLayoutEffect(() => {
    if (back.current !== undefined) line(back.current)?.focus({ preventScroll: true });
    back.current = undefined;
  });
  const opens = (i: number): void => {
    if (!can || !lines[i]?.takes || !room(of, i)) return;
    if (at !== undefined && at !== i) change((was) => aside(was, at));
    setStop(i);
    setAt(i);
  };
  const shuts = (to: (was: Comments) => Comments, i: number): void => {
    back.current = i;
    setAt(undefined);
    change(to);
  };
  const steps = (e: KeyboardEvent, i: number): void => {
    // (a key that is held was pressed for something else)
    if (e.target !== e.currentTarget || e.repeat && !e.key.startsWith("Arrow")) return;
    if (e.key === "Enter" || e.key === " " || (e.key === "c" && !e.ctrlKey && !e.metaKey && !e.altKey && counts(e))) {
      e.preventDefault();
      return opens(i);
    }
    const by = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (by === 0 || e.shiftKey || e.ctrlKey || e.metaKey || e.altKey) return;
    let to = i + by;
    while (lines[to] && !lines[to]?.takes) to += by;
    if (!lines[to]) return;
    e.preventDefault();
    setStop(to);
    line(to)?.focus();
  };
  const chip = (c: Comment, i?: number) => (
    <div class="pl-note pl-made">
      <span class="cut" title={c.words}><Exact of={c.words} /></span>
      {i !== undefined && can && <button type="button" class="link" aria-label={`Change: ${margin(c.line)[1]}`} onClick={() => opens(i)}>Change</button>}
      {can && <button type="button" class="tic" aria-label={`Take it out: ${margin(c.line)[1]}`} title="Take it out" onClick={() => shuts((was) => takesOut(was, c), i ?? tab)}><Icon of="close" /></button>}
    </div>
  );
  const gone = [...of.made, ...of.half].filter((c) => c.at === undefined);
  return (
    <>
      <div class="q-plan" ref={all} role="group" aria-label="The plan">
        {lines.map((l, i) => {
          const [mark, rest] = margin(l.text);
          const says = <bdo dir="ltr">{mark !== "" && !l.heading && <span class="pl-mark">{mark}</span>}{l.fenced ? <Exact of={rest} /> : <Words of={rest} />}{"\n"}</bdo>;
          const kind = `${l.heading ? "pl pl-head" : l.text.trim() === "" ? "pl pl-blank" : "pl"}${at === i ? " pl-on" : of.half.some((h) => h.at === i) ? " pl-half" : ""}`;
          const made = of.made.find((c) => c.at === i);
          return (
            <div key={i}>
              {l.takes && can
                ? <div class={`${kind} pl-takes`} data-line={i} role="button" tabIndex={i === tab ? 0 : -1} aria-expanded={at === i} onKeyDown={(e) => steps(e, i)} onFocus={() => setStop(i)}
                    // (words were marked, not a line pressed)
                    onClick={() => { if (getSelection()?.isCollapsed !== false) opens(i); }}>{says}</div>
                : <div class={kind}>{says}</div>}
              {at === i && can ? (
                <div class="pl-note pl-write" onKeyDown={(e) => {
                  if (e.key !== "Escape" || e.isComposing) return;
                  e.preventDefault();
                  e.stopPropagation();
                  shuts((was) => aside(was, i), i);
                }}>
                  <p>On “<Words of={rest.trim()} />”</p>
                  <div class="box">
                    <Field text={begun(of, i)} label="Your comment on this line" hint="" rows={2} focus onType={(words) => change((was) => types(was, i, l.text, words))} onEnter={() => shuts((was) => makes(was, i), i)} />
                    <div class="under">
                      <span class="hint">Esc puts it aside</span>
                      <button type="button" class="b pl-cancel" onClick={() => shuts((was) => aside(was, i), i)}>Cancel</button>
                      <button type="button" class="b pri" onClick={() => shuts((was) => makes(was, i), i)}>Comment<kbd aria-hidden="true">↵</kbd></button>
                    </div>
                  </div>
                </div>
              ) : made && chip(made, i)}
            </div>
          );
        })}
      </div>
      {gone.map((c, i) => <div key={i} class="pl-gone"><p>This line is gone: “<Exact of={c.line} />”</p>{chip(c)}</div>)}
    </>
  );
}
