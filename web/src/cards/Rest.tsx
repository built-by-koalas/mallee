// A plan whose agent rests: it waits for a word, and nobody asks. (Where its agent asks about it, it stands in Question.tsx)
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { lettersOn } from "../letters.ts";
import type { Link } from "../link.ts";
import type { OpenState, Target, ThreadId } from "../wire.ts";
import { answered, begun, comments, doubt, flies as goesNow, going, hears, keep, linesOf, looked, MOST, named, onto, pressed, refusal, takesUp, went, type Comments } from "./comments.ts";
import { Exact } from "./Exact.tsx";
import { Lines } from "./Lines.tsx";
import { waits, type Given } from "./plan.ts";
import { MOVED, useSeen } from "./seen.ts";
import "./question.css";

const NAME = "plan-rests";
const READ = "Read to the end of the plan first, then Start.";
const UNSURE = "Nobody knows whether that was done.";

/** The same box as where it is asked about, at the end of the conversation, and one button: Start, or the comments. */
export function RestPlan({ thread, state, target, ask, up }: { thread: ThreadId; state: OpenState; target: Target; ask: Link["ask"]; up: boolean }) {
  const [read, setRead] = useState<Given | undefined>(undefined);
  /** Asked for once more, and only drawn once more. */
  const [round, setRound] = useState(0);
  const [, setDrawn] = useState(0);
  const again = (): void => setRound((n) => n + 1);
  /** Something went for this version: its agent takes it up. */
  const [gone, setGone] = useState<string | undefined>(undefined);
  /** Why nothing went. */
  const [note, setNote] = useState<string | undefined>(undefined);
  const [writes, setWrites] = useState<{ version: string; at: number } | undefined>(undefined);
  const held = useRef(false);
  const card = useRef<HTMLElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  /** Look again was pressed: it is read. Then its button goes. */
  const reads = useRef(false);
  const looks = useRef(false);
  useEffect(() => hears(() => setDrawn((n) => n + 1)), []);

  // Each change of its state can be one of the plan.
  useEffect(() => {
    if (!up) return;
    let left = false;
    void ask("plan", { thread }).then((told) => { if (!left && "result" in told) setRead(told.result); });
    return () => { left = true; };
  }, [thread, state, up, round]);

  const plan = read && waits(read) && read.version !== gone && !takesUp(thread, read.version) ? read : undefined;
  const lines = useMemo(() => (plan ? linesOf(plan.markdown, plan.steps) : []), [plan]);
  const on = plan && onto(comments(thread), plan.version, lines);
  const goes = on ? going(on, lines) : [];
  const says = goes.length > 0;
  /** Something may have gone. Then it isn't offered again before the person looked. */
  const its = plan && doubt(thread, plan.version);
  const flies = goesNow(its);
  const unsure = flies ? undefined : its;
  // Its Start is the Yes to a plan: the same rule as where it is asked about.
  const { body, send, seen, early, still, counts } = useSeen(`${plan?.version} ${says} ${unsure !== undefined}`, up, plan !== undefined);
  // The button that was pressed to look goes: the keyboard goes on at the plan's beginning, or where the plan was.
  useLayoutEffect(() => {
    if (!looks.current || unsure !== undefined) return;
    looks.current = false;
    if (document.activeElement === document.body) (heading.current ?? document.querySelector<HTMLElement>(".main h1"))?.focus({ preventScroll: true });
  });
  // Also of a press that was made before the person looked at another thread.
  useEffect(() => {
    const why = plan && refusal(thread);
    if (why !== undefined) setNote(why);
  });
  if (!plan || !on) return null;

  const { version } = plan;
  const line = writes?.version === version ? writes.at : undefined;
  const change = (to: (was: Comments) => Comments): void => {
    keep(thread, to(onto(comments(thread), version, lines)));
    setDrawn((n) => n + 1);
  };
  const press = async (e: MouseEvent): Promise<void> => {
    // (detail 0: a key, not a pointer)
    const repeat = e.detail === 0 && held.current;
    held.current = false;
    if (flies || !up || !counts(repeat, !says)) return;
    if (line !== undefined && begun(on, line).trim() !== (on.made.find((m) => m.at === line)?.words ?? "")) return setNote("Nothing was sent: a comment is still being written. Press Comment, or put it aside.");
    setNote(undefined);
    // (until its answer is there, also for who looks at another thread meanwhile, or loads the page again)
    const key = crypto.randomUUID();
    pressed(thread, { version, says: UNSURE, key });
    const told = says ? await ask("plan_comment", { thread, target, version, comments: goes }, key) : await ask("plan_start", { thread, target, version }, key);
    if ("error" in told) {
      answered(key, told.code === "maybe" ? { says: `${UNSURE} ${told.error}` } : { no: told.error });
      return again();
    }
    setGone(version);
    answered(key, { went: true });
    const now = comments(named(thread));
    if (says && now) keep(named(thread), went(now, goes));
    // The button goes, and the keyboard with it, where it is still there. Who writes somewhere else by now keeps it.
    const has = document.activeElement;
    if (card.current && (has === document.body || card.current.contains(has))) document.querySelector<HTMLElement>(".main h1")?.focus();
  };
  // The plan that was looked at stands until it is known how it is now.
  const looksAgain = async (): Promise<void> => {
    if (!unsure || reads.current) return;
    reads.current = true;
    const told = await ask("plan", { thread });
    reads.current = false;
    if ("error" in told) return;
    looks.current = true;
    looked(thread, unsure);
    setNote(undefined);
    setRead(told.result);
  };
  return (
    <section class="q" ref={card} aria-labelledby={NAME}>
      {(unsure?.says ?? note) !== undefined && <p class="q-noted" role="alert"><span class="glyph asks" aria-hidden="true">◆</span><span><Exact of={unsure?.says ?? note ?? ""} /></span></p>}
      <div class="q-body" ref={body}>
        <h2 id={NAME} ref={heading} tabIndex={-1}><Exact of={state.agent} />’s plan</h2>
        <Lines key={version} lines={lines} of={on} can={!flies} at={line} setAt={(at) => { setNote(undefined); setWrites(at === undefined ? undefined : { version, at }); }} change={change} />
      </div>
      <div class="q-send">
        {unsure !== undefined
          ? <button type="button" class="q-comments" disabled={!up} onClick={() => void looksAgain()}>Look again</button>
          : <button type="button" key={says ? "comments" : "start"} ref={send} class="q-comments" aria-disabled={!up || flies || (says && !still)} aria-describedby={`${NAME}-hint`} onKeyDown={(e) => { held.current = e.repeat; }} onClick={(e) => void press(e)}>
            {flies ? "Sending…" : !says ? "Start the plan" : goes.length === 1 ? "Send 1 comment" : `Send ${goes.length} comments`}
          </button>}
        <span id={`${NAME}-hint`} role={early ? "alert" : undefined}>{flies || unsure !== undefined ? "" : !up ? "Not connected. Nothing is sent by itself."
          : early && says ? MOVED
          : goes.length >= MOST ? `At most ${MOST} comments go at once.`
          : says ? <><Exact of={state.agent} /> makes the plan again.<span class="q-wide"> Take your comments out to start it instead.</span></>
          : early ? (seen ? MOVED : `Nothing was sent. ${READ}`)
          : <>
            {!seen && <span>{READ} </span>}
            {/* (its Plan agent changes nothing: mallee takes it out of that first) */}
            {state.agent === "opencode" && state.mode !== "build" && <span>It goes into Build then: makes changes. </span>}
            <span class="q-wide">Press a line of the plan to comment on it, or {lettersOn() ? <><kbd>↑↓</kbd> and <kbd>c</kbd></> : <>choose it with <kbd>↑↓</kbd> and press <kbd>Enter</kbd></>}.</span><span class="q-narrow">Tap a line of the plan to comment on it.</span>
          </>}</span>
      </div>
    </section>
  );
}
