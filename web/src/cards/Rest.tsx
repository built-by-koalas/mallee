// A plan whose agent rests: it waits for a word, and nobody asks. (Where its agent asks about it, it stands in Question.tsx)
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { lettersOn } from "../letters.ts";
import type { Link } from "../link.ts";
import { Steady } from "../question.ts";
import type { OpenState, Target, ThreadId } from "../wire.ts";
import { begun, comments, going, keep, linesOf, MOST, onto, went, type Comments } from "./comments.ts";
import { Exact } from "./Exact.tsx";
import { Lines } from "./Lines.tsx";
import { waits, type Given } from "./plan.ts";
import "./question.css";

const NAME = "plan-rests";

/** The same box as where it is asked about, at the end of the conversation, and one button: Start, or the comments. */
export function RestPlan({ thread, state, target, ask, up }: { thread: ThreadId; state: OpenState; target: Target; ask: Link["ask"]; up: boolean }) {
  const [read, setRead] = useState<Given | undefined>(undefined);
  const [round, again] = useState(0);
  const [flies, setFlies] = useState(false);
  /** Something went for this version: its agent takes it up. */
  const [gone, setGone] = useState<string | undefined>(undefined);
  /** `unsure`: something may have gone. Then it isn't offered again before the person looked. */
  const [note, setNote] = useState<{ says: string; unsure?: true } | undefined>(undefined);
  const [writes, setWrites] = useState<{ version: string; at: number } | undefined>(undefined);
  const held = useRef(false);
  const [steady] = useState(() => new Steady());

  // Each change of its state can be one of the plan.
  useEffect(() => {
    if (!up) return;
    let left = false;
    void ask("plan", { thread }).then((told) => { if (!left && "result" in told) setRead(told.result); });
    return () => { left = true; };
  }, [thread, state, up, round]);

  const plan = read && waits(read) && read.version !== gone ? read : undefined;
  const lines = useMemo(() => (plan ? linesOf(plan.markdown, plan.steps) : []), [plan]);
  const on = plan && onto(comments(thread), plan.version, lines);
  const goes = on ? going(on, lines) : [];
  const says = goes.length > 0;
  const shown = `${plan?.version} ${says}`;
  // What stands under the pointer now was there for a moment: a press meant for something else is none.
  useLayoutEffect(() => { if (steady.shows(shown, performance.now())) steady.seen(performance.now()); });
  if (!plan || !on) return null;

  const { version } = plan;
  const line = writes?.version === version ? writes.at : undefined;
  const change = (to: (was: Comments) => Comments): void => {
    keep(thread, to(onto(comments(thread), version, lines)));
    again((n) => n + 1);
  };
  const press = async (e: MouseEvent): Promise<void> => {
    // (detail 0: a key, not a pointer)
    const repeat = e.detail === 0 && held.current;
    held.current = false;
    if (flies || !up) return;
    if (!steady.counts(shown, performance.now(), repeat)) return setNote({ says: "Nothing was sent: this had just moved or changed. Look, then press again." });
    if (line !== undefined && begun(on, line).trim() !== (on.made.find((m) => m.at === line)?.words ?? "")) return setNote({ says: "Nothing was sent: a comment is still being written. Press Comment, or put it aside." });
    setFlies(true);
    setNote(undefined);
    const key = crypto.randomUUID();
    const told = says ? await ask("plan_comment", { thread, target, version, comments: goes }, key) : await ask("plan_start", { thread, target, version }, key);
    setFlies(false);
    if ("error" in told) {
      setNote(told.code === "maybe" ? { says: `Nobody knows whether that was done. ${told.error}`, unsure: true } : { says: told.error });
      return again((n) => n + 1);
    }
    const now = comments(thread);
    if (says && now) keep(thread, went(now, goes));
    setGone(version);
    // The button is gone, and the keyboard with it.
    document.querySelector<HTMLElement>(".main h1")?.focus();
  };
  return (
    <section class="q" aria-labelledby={NAME}>
      {note && <p class="q-noted" role="alert"><span class="glyph asks" aria-hidden="true">◆</span><span><Exact of={note.says} /></span></p>}
      <h2 id={NAME}><Exact of={state.agent} />’s plan</h2>
      <Lines key={version} lines={lines} of={on} can={!flies} at={line} setAt={(at) => { setNote((was) => (was?.unsure ? was : undefined)); setWrites(at === undefined ? undefined : { version, at }); }} change={change} />
      <div class="q-send">
        {note?.unsure
          ? <button type="button" class="q-comments" onClick={() => { setNote(undefined); again((n) => n + 1); }}>Look again</button>
          : <button type="button" key={says ? "comments" : "start"} class="q-comments" aria-disabled={!up || flies} aria-describedby={`${NAME}-hint`} onKeyDown={(e) => { held.current = e.repeat; }} onClick={(e) => void press(e)}>
            {flies ? "Sending…" : !says ? "Start the plan" : goes.length === 1 ? "Send 1 comment" : `Send ${goes.length} comments`}
          </button>}
        <span id={`${NAME}-hint`}>{flies ? "" : !up ? "Not connected. Nothing is sent by itself."
          : goes.length >= MOST ? `At most ${MOST} comments go at once.`
          : says ? <><Exact of={state.agent} /> makes the plan again.<span class="q-wide"> Take your comments out to start it instead.</span></>
          : <>
            {/* (its Plan agent changes nothing: mallee takes it out of that first) */}
            {state.agent === "opencode" && state.mode !== "build" && <span>It goes into Build then: makes changes. </span>}
            <span class="q-wide">Press a line of the plan to comment on it, or {lettersOn() ? <><kbd>↑↓</kbd> and <kbd>c</kbd></> : <>choose it with <kbd>↑↓</kbd> and press <kbd>Enter</kbd></>}.</span><span class="q-narrow">Tap a line of the plan to comment on it.</span>
          </>}</span>
      </div>
    </section>
  );
}
