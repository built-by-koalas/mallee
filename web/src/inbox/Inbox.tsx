import type { ComponentChildren, JSX } from "preact";
import { useEffect, useLayoutEffect, useReducer, useRef, useState } from "preact/hooks";
import { ours, title, who } from "../cards/aloud.ts";
import { draft, listen } from "../cards/drafts.ts";
import { Exact } from "../cards/Exact.tsx";
import { QuestionCard } from "../cards/Question.tsx";
import { Go } from "../Go.tsx";
import type { Link } from "../link.ts";
import { nameOf } from "../list.ts";
import { Glyph, Icon, Koala, Logo } from "../Marks.tsx";
import { Empty, Rows } from "../pieces/Empty.tsx";
import { Tip } from "../ui/Tip.tsx";
import { Top } from "../Top.tsx";
import { drawable } from "../question.ts";
import type { Route } from "../route.ts";
import type { Row, ThreadId } from "../wire.ts";
import { find, type Open } from "../world.ts";
import { lettersOn } from "../letters.ts";
import { groupInbox, inboxAgo, inboxHeadline, inboxMeta, nextHere, opensHere } from "./inbox.ts";
import { Factory } from "./Factory.tsx";
import "./inbox.css";

export interface InboxProps {
  runs: readonly import("../wire.ts").FactoryRun[];
  /** All rows of all projects; missing until the first list. */
  threads: readonly Row[] | undefined;
  now: Date;
  /** This computer: only its threads are answered here. */
  host: string | undefined;
  /** The one whose question is open here, as the address says it, and what is known of it. */
  thread: ThreadId | undefined;
  open: Open | undefined;
  /** Why it can't be shown, with a way on. */
  refused: ComponentChildren;
  ask: Link["ask"];
  up: boolean;
  go: (to: Route, instead?: boolean) => void;
  goOn: (thread: ThreadId) => void;
}

/** So long the row of a question that was answered stays away: its agent goes on in that time, or is seen to ask still. */
const TAKES = 8000;

/** What was answered last. The rest is how its row stood then. */
interface Done { thread: ThreadId; agent: string; name: string; says: string; asks: string | undefined; since: number | undefined; late: boolean }

export function Text({ row, all, headline, meta = inboxMeta(row, all) }: { row: Row; all: readonly Row[]; headline: ComponentChildren; meta?: string }) {
  return (
    <>
      {row.koala ? <Koala thinks={false} /> : <Logo agent={row.agent} />}
      <Glyph state={row.state} />
      <span class="in-text">
        <span class="in-headline">{headline}</span>
        <span class="in-meta">{meta}</span>
      </span>
    </>
  );
}

export function When({ row, nowMs }: { row: Row; nowMs: number }) {
  const ago = inboxAgo(row, nowMs);
  const at = row.since ?? row.active;
  return ago === "" ? null : <time class="in-time" dateTime={at > 0 ? new Date(at * 1000).toISOString() : undefined}>{ago}</time>;
}

/** The question that is open here: its row, and the same card under it as in its thread. */
function Here({ row, all, nowMs, more, comes, sent, open, refused, ask, up }: { row: Row; all: readonly Row[]; nowMs: number; more: boolean; sent: (row: Row, says: string) => void; /** another one was open here just before */ comes: boolean } & Pick<InboxProps, "open" | "refused" | "ask" | "up">) {
  const head = useRef<HTMLDivElement>(null);
  // The link that was pressed, or the answer that was sent, is gone: the keyboard goes on here.
  useLayoutEffect(() => {
    if (comes && document.activeElement === document.body) head.current?.focus();
  }, []);
  const its = open?.thread === row.thread || open?.by === row.thread ? open : undefined;
  const state = its && !its.asked && !its.refused ? its.state : undefined;
  const q = state?.asks && drawable(state.asks, state.agent);
  const to: Route = { at: "thread", thread: row.thread };
  const there = <Go class="link in-there" to={to}>Open the thread</Go>;
  return (
    <li class="in-item in-op">
      <div class="in-link" ref={head} tabIndex={-1}>
        <Text row={row} all={all} headline={q ? <Exact of={ours(q) ? title(q) : `${who(q)} asks`} /> : inboxHeadline(row)} />
        <When row={row} nowMs={nowMs} />
      </div>
      <div class="in-open">
        {state ? <QuestionCard thread={its?.thread ?? row.thread} state={state} question={state.asks} ask={ask} up={up} inbox={{ more, there, sent: (says, last) => last && sent(row, says) }} />
          : its?.refused ? <>{refused}{there}</> : <Rows count={2} label="Reading the thread" />}
      </div>
    </li>
  );
}

function Section(props: {
  id: string;
  title: string;
  items: readonly Row[];
  all: readonly Row[];
  nowMs: number;
  /** stands before them */
  first?: ComponentChildren;
  /** one that is drawn in another way */
  draw?: (row: Row) => JSX.Element | undefined;
  host?: string | undefined;
  /** a button at its end */
  way?: (row: Row) => JSX.Element;
}): JSX.Element | undefined {
  if (props.items.length === 0 && !props.first) return undefined;
  return (
    <section class="in-section" aria-labelledby={props.id}>
      <h2 id={props.id} class={props.items.length === 0 ? "hidden" : undefined}>{props.title}</h2>
      <ul class="in-list">
        {props.first}
        {props.items.map((row) => {
          const here = opensHere(row, props.host);
          return props.draw?.(row) ?? (
            <li key={row.thread} class={props.way ? "in-item in-way" : "in-item"}>
              <Go class="in-link" to={{ at: here ? "inbox" : "thread", thread: row.thread }}>
                <Text row={row} all={props.all} headline={inboxHeadline(row)} />
                <When row={row} nowMs={props.nowMs} />
              </Go>
              {props.way?.(row)}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** Across all projects: what waits, ended early, and finished unread. A question opens here, all else in its thread. */
export function Inbox({ runs, threads, now, host, thread, open, refused, ask, up, go, goOn }: InboxProps): JSX.Element {
  const nowMs = now.getTime();
  const groups = threads ? groupInbox(threads) : undefined;
  const [, again] = useReducer((n: number) => n + 1, 0);
  useEffect(() => listen(() => again(undefined)), []);
  const [done, setDone] = useState<Done | undefined>(undefined);
  const answered = (r: Row): boolean => done !== undefined && !done.late && r.thread === done.thread && r.asks === done.asks && r.since === done.since;
  const waiting = groups?.waiting.filter((r) => !answered(r)) ?? [];
  const row = thread === undefined ? undefined : find(threads, thread);
  // What became of an answer is said here also where nothing is asked any more.
  const its = row && row.state !== "asks" ? draft(row.thread) : undefined;
  const stays = its !== undefined && its.sent === undefined;
  const items = stays && row ? [row, ...waiting] : waiting;
  const others = (r: Row): boolean => !stays || r !== row;

  // Whether another one was open here before this one.
  const last = useRef<{ thread: ThreadId | undefined; comes: boolean }>({ thread, comes: false });
  if (last.current.thread !== thread) last.current = { thread, comes: last.current.thread !== undefined };

  // An answer was given: that is said in one line, and the next question opens. Its row is as it stood when Send was pressed, for
  // the agent can have gone on before this is known; and so can the person, who then stays where they are.
  const said = useRef<HTMLLIElement>(null);
  const lands = useRef(false);
  const takes = useRef<((row: Row, says: string) => void) | undefined>(undefined);
  useLayoutEffect(() => {
    takes.current = (was, says) => {
      setDone({ thread: was.thread, agent: was.koala ? "koala" : was.agent, name: nameOf(was), says, asks: was.asks, since: was.since, late: false });
      if (row?.thread !== (find(threads, was.thread)?.thread ?? was.thread)) return;
      const next = nextHere(waiting, was.thread, host);
      if (next) go({ at: "inbox", thread: next.thread }, true);
      lands.current = !next;
    };
  });
  // It was the last one: its row goes, with the button that had the keyboard.
  useLayoutEffect(() => {
    if (lands.current && document.activeElement === document.body) said.current?.focus();
    lands.current = false;
  }, [done]);
  useEffect(() => () => { takes.current = undefined; }, []);
  useEffect(() => {
    if (!done || done.late) return;
    const timer = setTimeout(() => setDone({ ...done, late: true }), TAKES);
    return () => clearTimeout(timer);
  }, [done]);

  // One after the other, and none that did something more since the press: that nobody saw.
  const latest = useRef(threads);
  latest.current = threads;
  const reads = useRef(false);
  const [unmarked, setUnmarked] = useState("");
  const unread = groups?.unread ?? [];
  const readAll = async (): Promise<void> => {
    if (reads.current) return;
    reads.current = true;
    setUnmarked("");
    for (const r of unread) {
      if (find(latest.current, r.thread)?.active !== r.active) continue;
      const told = await ask("read", { thread: r.thread });
      if ("error" in told) { setUnmarked(told.error); break; }
    }
    reads.current = false;
  };
  // The button is gone, and the keyboard with it.
  const some = unread.length > 0;
  const had = useRef(some);
  useLayoutEffect(() => {
    if (had.current && !some && document.activeElement === document.body) document.querySelector<HTMLElement>(".main h1")?.focus();
    had.current = some;
  }, [some]);

  const waitingCount = waiting.length + runs.filter(r => r.ask).length;
  const empty = !runs.length && groups !== undefined && !done && !stays && waitingCount + groups.failed.length + groups.unread.length === 0;

  return (
    <>
      <Top title="Inbox" who={waitingCount > 0 ? `${waitingCount} waiting` : undefined}>
        {some && <Tip words="Mark all read" keys={lettersOn() ? "o" : undefined} side="bottom"><button type="button" class="plain in-all" data-all-read disabled={!up} onClick={() => void readAll()}>Mark all read</button></Tip>}
      </Top>
      <div class="scroll" tabIndex={0} role="region" aria-label="Inbox">
        <div class="in-col">
          {runs.map(run => <Factory key={JSON.stringify([run.project, run.id, run.ask?.key])} run={run} ask={ask} up={up} />)}
          {unmarked !== "" && <p class="in-unmarked" role="alert">{unmarked}</p>}
          {groups === undefined && <Rows count={5} label="The inbox is loading" />}
          {empty && (
            <div class="in-empty">
              <div class="in-empty-koala">
                <Koala thinks={false} />
              </div>
              <Empty title="Nothing waits for you">
                When an agent asks you something or is done, it shows here. The number in the list and in this page’s title tells you too.
              </Empty>
            </div>
          )}
          {groups !== undefined && !empty && (
            <>
              <Section
                id="inbox-waiting" title="Waits for you" items={items} all={threads ?? []} nowMs={nowMs} host={host}
                first={done && (
                  <li key="done" class="in-done" ref={said} tabIndex={-1}>
                    <Icon of="tick" /><span class="in-said">You said <b><Exact of={done.says} /></b> to {done.agent}{done.agent === "koala" ? "" : ` in ${done.name}`}</span>
                    <Go class="link in-there" to={{ at: "thread", thread: done.thread }}>Open the thread</Go>
                  </li>
                )}
                draw={(r) => (r === row && (stays || opensHere(r, host))
                  ? <Here key={r.thread} row={r} all={threads ?? []} nowMs={nowMs} more={nextHere(waiting, r.thread, host) !== undefined} comes={last.current.comes} sent={(was, says) => takes.current?.(was, says)} open={open} refused={refused} ask={ask} up={up} />
                  : undefined)}
              />
              <p class="hidden" role="status">{done && !done.late ? `You said ${done.says} to ${done.agent}` : ""}</p>
              <Section id="inbox-failed" title="Ended early" items={groups.failed.filter(others)} all={threads ?? []} nowMs={nowMs}
                way={(r) => <button type="button" class="b" aria-label={`Go on: ${inboxMeta(r, threads ?? [])}`} disabled={!up} onClick={() => goOn(r.thread)}>Go on</button>} />
              <Section id="inbox-unread" title="Done, not looked at yet" items={groups.unread.filter(others)} all={threads ?? []} nowMs={nowMs} />
            </>
          )}
        </div>
      </div>
    </>
  );
}
