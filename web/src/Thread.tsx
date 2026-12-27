import { Opening } from "./ui/Pane.tsx";
import type { ComponentChildren } from "preact";
import {Before} from "./Runs.tsx";
import {storyKey as runSource} from "./world.ts";
import { Story, type useStory } from "./Story.tsx";
import { Added } from "./Added.tsx";
import { memo } from "preact/compat";
import { createContext, Fragment } from "preact";
import { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { Icon, Koala, Logo } from "./Marks.tsx";
import { Markdown } from "./Markdown.tsx";
import { gathered } from "./talk/work.ts";
import { feet } from "./talk/foot.ts";
import { ToolCard } from "./talk/Tool.tsx";
import { long } from "./talk/long.ts";
import { folded } from "./talk/parts.ts";
import { Ticks } from "./talk/Ticks.tsx";
import { firstWords } from "./talk/ticks.ts";
import { Tip } from "./ui/Tip.tsx";
import { patchRows } from "./pieces/patch.ts";
import { opensThoughts, opensTools, useRules } from "./talk/Mode.tsx";
import { endOf, follow, shiftOf, usePaced } from "./motion.ts";
import { Diff, Terminal } from "./pieces/Cards.tsx";
import { Empty, Rows } from "./pieces/Empty.tsx";
import type { Desk, Sent } from "./desk.ts";
import { goesFrom, mayWrite, meantFor, shownInStory } from "./desk.ts";
import { Answered } from "./cards/Answered.tsx";
import { Plan } from "./cards/Plan.tsx";
import { above } from "./cards/plan.ts";
import { QuestionCard } from "./cards/Question.tsx";
import { RestPlan } from "./cards/Rest.tsx";
import type { Link } from "./link.ts";
import { Go, Going as Navigation } from "./Go.tsx";
import { FolderDialog } from "./start/FolderDialog.tsx";
import { clock } from "./stop/words.ts";
import type { AgentName, Row, Turn } from "./wire.ts";
import { blocks, command, fileOf, marker, sameBlock, signedOut, stopNote, replies, summary, toldOf, writingOf, type Block } from "./words.ts";
import type { Open } from "./world.ts";

/** How many blocks are drawn at first, and how many more each time the top comes near. */
const PAGE = 60;
/** As many are drawn at most, around what is read: a long thread read back to its beginning stays light. */
const MOST = 4 * PAGE;

export function Thread({ story, open, koala, now, ask, up, desk, failed }: { story?:ReturnType<typeof useStory>; open: Open; koala: boolean; now: number; ask: Link["ask"]; up: boolean; desk: Desk; /** its agent ended before it was done */ failed: boolean }) {
  const { entries, state } = open;
  const go = useContext(Navigation);
  const [finding, setFinding] = useState(false);
  const rules = useRules();
  const told = useMemo(() => gathered(blocks(entries ?? []), rules), [entries, rules?.tools, rules?.thoughts]);
  const { sent, goes, before } = desk.box(open.thread);
  const origin=runSource(open);
  // What is asked now stands in its card, not twice.
  const all = state?.asks && told.at(-1)?.kind === "question" && !told.at(-1)?.turns[0]?.answer ? told.slice(0, -1) : told;
  /** The plan that the question's card shows whole. */
  const [asked, setAsked] = useState<string>();
  // Canvas: a part is folded at its heading's sign.
  const [shut, setShut] = useState<ReadonlySet<string>>(new Set<string>());
  const fold = useCallback((id: string) => setShut((was) => {
    const now = new Set(was);
    if (!now.delete(id)) now.add(id);
    return now;
  }), []);
  const first = story?.page?.items.find(item => item.body.kind === "you")?.body;
  const going = sent.filter(s => !shownInStory(s, first?.kind === "you" ? first.text : undefined)).map((s) => <Going key={s.key} sent={s} open={open} up={up} desk={desk} />);
  if (!entries && !story?.page && !state?.asks) {
    if (story?.error) return <p role="alert" class="story-note">{story.error}</p>;
    if (story?.loading && !sent.length) return <Opening text="Loading conversation…"/>;
    // Its state without a conversation: nothing was said in it yet. A moment is left for the conversation to come.
    if (!open.asked && !open.coming && state && sent.length === 0) return <div class="scroll late"><Nothing kept={state.transcript !== false} /></div>;
    return <div class="scroll"><div class="column">{sent.length > 0 && !open.coming ? going : desk.newLayout ? <Opening key={open.thread} text="Opening the thread…"/> : <><Rows count={7} label="Reading the thread" /><p class="now late">Still opening. Words sent just before may still be on their way there.</p></>}</div></div>;
  }
  const last = all.at(-1);
  const whole = replies(all, state?.busy === true);
  const twice = above(all, asked);
  const foot = useMemo(() => feet(entries ?? [], state?.busy === true), [entries, state?.busy]);
  const footOf = (b: Block) => foot.get(b.turns.find((t) => foot.has(t.n))?.n ?? -1);
  // (a reply's foot stands in one line with its Copy; only a turn that ends in no reply has a line of its own)
  // (Canvas says it at the end of the part's heading, where it takes no room)
  const heads = useMemo(() => {
    const out = new Map<string, string>();
    let head: string | undefined;
    for (const b of all) {
      if (b.kind === "person") head = b.id;
      const said = footOf(b);
      if (head !== undefined && said !== undefined) out.set(head, said);
    }
    return out;
  }, [all, foot]);
  const lone = (b: Block) => { const said = rules ? undefined : footOf(b); return said !== undefined && !(b.kind === "prose" && whole.has(b.id)) && <p class="turn-foot">{said}</p>; };
  const folder = state?.cwd ?? "";
  const hidden = rules ? folded(all, shut) : undefined;
  const writing = state && !open.asked && !open.refused ? writingOf(state, entries ?? [], sent.map((s) => s.text).join(" ")) : undefined;
  const tail=<>
    {before&&origin&&story&&<Before key={before.key} card={before.card} thread={origin} close={started=>desk.closePreview(open.thread,before.key,started)}/>}
      {story?.error && <p role="alert" class="story-note">{story.error}</p>}
      {(story?.page?.items.length ?? all.length) === 0 && sent.length === 0 && !state?.asks && !story?.error && state?.pending === undefined &&
        (story?.loading || open.coming ? <Opening text="Loading conversation…"/> : <Nothing kept={state?.transcript !== false} />)}
      {going}
      {sent.length === 0 && state?.pending !== undefined && <Person text={state.pending} note={state.unconfirmed ? "Sent, but no sign of it yet" : "Sending…"} />}
      {writing !== undefined && <Writing text={writing} />}
      {state && !open.asked && !open.refused && <QuestionCard onPlan={setAsked} thread={open.thread} state={state} question={state.asks} ask={ask} up={up} />}
      {state?.plan && state.target && !open.asked && !open.refused && !state.asks && !state.busy && !state.starting && !state.stopping && state.pending === undefined && sent.length === 0
        && <RestPlan thread={open.thread} state={state} target={state.target} ask={ask} up={up} />}
      {desk.newLayout && state?.folder_gone && state.cwd ?
        <div class="ending">
          <p role="status">The folder {state.cwd} is gone.</p>
          <p>Your draft stays here. Choosing a folder opens a new project.</p>
          <button class="b" disabled={!up} onClick={() => setFinding(true)}>Find it</button>
          <ForgetProject key={open.thread} path={state.missing_project} ask={ask} up={up}/>
          {finding && <FolderDialog open ask={ask} up={up} onClose={() => setFinding(false)}
            onAdded={project => { setFinding(false); go({at:"new",project}); }} />}
        </div>
        : story?.page && state?.busy && !state.asks && !state.sign_in && up
        ? <span class="story-busy" role="status" aria-label={state.agent+" is working"}>●</span>
        : desk.newLayout && state?.sign_in ? <SignIn key={open.thread} agent={state.agent} />
        : desk.newLayout && state?.interrupted && !state.busy && !state.held && !state.asks && !state.sign_in && !open.refused ?
          <div class="ending" role="status">
            {state.ended === undefined ? <p>■ Stopped.</p> : <>
              <p><b>✕ {state.agent} ended before it was done.</b></p>
              {state.ended && <p>It said: {state.ended}</p>}
              <p>The files it changed are kept.</p>
              {state.final_screen && <details><summary>Show its terminal</summary><pre>{state.final_screen}</pre></details>}
            </>}
            {sent.length===0&&!goes?.length&&state.pending===undefined&&goesFrom(open)!==undefined&&
              <button class="b" disabled={!up||!mayWrite(open)} onClick={()=>desk.goOn(open)}>{state.ended === undefined ? "Continue" : "Go on"}</button>}
          </div>
        : state && <Now open={open} koala={koala} now={now} live={up && !open.refused} />}
      {failed && !(desk.newLayout && state?.interrupted) && state?.busy === false && !open.refused && (
        <div class="ending">
          <p><b><span class="failed" aria-hidden="true">✕</span> {state.agent} ended before it was done</b></p>
          <p>The files it changed are kept.</p>
          {sent.length === 0 && !goes?.length && state.pending === undefined && goesFrom(open) !== undefined && <button class="b pri" disabled={!up || !mayWrite(open)} onClick={() => desk.goOn(open)}>{desk.newLayout?"Go on":"Go on from here"}</button>}
        </div>
      )}
  </>;
  return (
    <Helpers.Provider value={state?.helpers ?? []}>
    {story?.page ? <Story open={open} page={story.page} earlier={story.earlier}>{tail}</Story> : <Log view={open.view} all={all} own={sent.findLast((s) => !s.alone)?.key} asks={state?.asks && !open.asked && !open.refused ? state.agent : undefined} draw={(b) => hidden?.has(b.id) ? null : <Fragment key={b.id}><BlockView block={b} inQuestion={b.id === twice} {...(b.kind === "person" && { shut: shut.has(b.id), onFold: fold })} reply={whole.get(b.id)} stats={rules ? heads.get(b.id) : footOf(b)} folder={folder} live={b === last && state?.busy === true} agent={state?.agent ?? ""} />{lone(b)}</Fragment>}>
      {tail}
    </Log>}
    </Helpers.Provider>
  );
}

/** The open thread's helpers, which have threads of their own. */
const Helpers = createContext<readonly Row[]>([]);

function News({ text }: { text: string }) {
  const told = toldOf(text, useContext(Helpers));
  return (
    <>
      <Fold says={{ parts: [{ text: "News from a helper", name: false }], failed: 0 }}><Markdown text={text.split("\n").slice(1).join("\n") || text} /></Fold>
      {told.length > 0 && <p class="leads">{told.map((h) => <Go key={h.thread} class="more" to={{ at: "thread", thread: h.thread }}>Open {h.name}</Go>)}</p>}
    </>
  );
}

const Writing = ({ text }: { text: string }) => <div data-writing><Markdown text={usePaced(text)} /></div>;

const Nothing = ({ kept }: { kept: boolean }) =>
  kept ? <Empty title="Nothing said yet" /> : <Empty title="This thread is on another machine">Open it there to read it. This window shows only what its agent does.</Empty>;

function ForgetProject({path,ask,up}: {path:string|undefined;ask:Link["ask"];up:boolean}) {
  const [step,setStep] = useState<"ready"|"confirm"|"saving"|"done">("ready");
  const [error,fail] = useState("");
  async function forget() {
    if(!path)return;
    setStep("saving");
    fail("");
    const reply=await ask("side_set",{forget_missing:path},crypto.randomUUID());
    if ("error" in reply) {
      fail(reply.error);
      setStep("confirm");
    } else setStep("done");
  }
  if (step==="done") return <p role="status">Removed from recent projects. Your files and threads are kept.</p>;
  if (!path)return null;
  if (step==="ready") return <> <button class="b" disabled={!up} onClick={()=>setStep("confirm")}>Forget this project</button></>;
  return <div>
    <p>Remove this folder from recent projects? Your files and threads will stay.</p>
    {error && <p role="alert">{error}</p>}
    <button class="b" disabled={step==="saving"} onClick={()=>{fail("");setStep("ready");}}>Cancel</button>{" "}
    <button class="b" disabled={!up||step==="saving"} onClick={forget}>Remove from recent projects</button>
  </div>;
}

function SignIn({agent}: {agent: AgentName}) {
  const [show, setShow] = useState(false);
  return <div class="ending">
    <p role="status">{signedOut(agent)}</p>
    <button class="b" aria-expanded={show} onClick={() => setShow(!show)}>Sign in</button>
    {show && <p>Open this thread in Mallee on the computer running {agent}. Switch to the agent’s terminal (default <kbd>Ctrl+\</kbd>) and follow its sign-in instructions. Your draft stays here.</p>}
  </div>;
}

/** What the agent does now, under the conversation. */
function Now({ open, koala, now, live }: { open: Open; koala: boolean; now: number; live: boolean }) {
  const s = open.state;
  if (!s) return null;
  if (s.sign_in) return <p class="now wait">◆ {s.agent} asks you to sign in. Do that in its own terminal.</p>;
  if (s.asks) return null;
  if (!s.busy && !s.starting) {
    const says = open.note || (s.interrupted ? `You stopped ${s.held ? `all agents${s.held.at > 0 ? ` at ${clock(s.held.at)}` : ""}` : s.agent}. What ${s.held ? s.agent : "it"} changed so far is kept.` : "");
    return says ? <p class="now">{says}</p> : null;
  }
  if (!live) return <p class="now">{koala ? <Koala thinks={false} /> : <Logo agent={s.agent} />}Was working when this was last heard of</p>;
  const minutes = s.since ? Math.floor((now / 1000 - s.since) / 60) : 0;
  const parts = [minutes > 0 && `${minutes} min`, s.doing].filter(Boolean);
  const stuck = !s.stopping ? stopNote(open.note, s.agent) : undefined;
  return (
    <>
      <p class="now">
        {koala ? <Koala thinks={true} /> : <Logo agent={s.agent} />}
        <span>{s.stopping ? "Stopping" : s.starting ? "Starting" : "Working"}</span>
        {parts.length > 0 && <span class="doing" title={parts.join(" · ")}>· {parts.join(" · ")}</span>}
      </p>
      <p class={stuck ? "now wait" : "hidden"} role="status">{stuck ?? ""}</p>
    </>
  );
}

/** Where the reader of a thread was. Only of the last one: another view of it begins at its end. */
let left: { view: number; first: number; top: number; follows: boolean } | undefined;

/** The conversation, at its end as long as nobody scrolls away from it. The earlier part is drawn as it is come to. */
function Log({ view, all, own, asks, draw, children }: {
  view: number;
  all: Block[];
  /** The words that the person sent last, as long as they are on their way. */
  own: string | undefined;
  /** The agent that asks something now. */
  asks: string | undefined;
  draw: (block: Block) => ComponentChildren;
  children: ComponentChildren;
}) {
  // (the same thread again, after its changes or the inbox: where it was left)
  const kept = left?.view === view ? left : undefined;
  const box = useRef<HTMLDivElement>(null);
  const column = useRef<HTMLDivElement>(null);
  const follows = useRef(kept?.follows ?? true);
  const was = useRef(0);
  /** Where the page last knew it to stand, its upper and lower edge: seen in a scroll, or put there. */
  const stood = useRef({ top: 0, bottom: 0 });
  const stands = (e: Element): void => {
    // (Safari lets it be pulled past its end for a moment)
    const top = e.scrollTop + Math.min(0, gap());
    stood.current = { top, bottom: top + e.clientHeight };
  };
  /** Somebody scrolled up since: both edges did. As the message box gets lower the browser moves only the upper one, and as
   *  that grows only the lower one goes up. */
  const rose = (e: Element): boolean => e.scrollTop < stood.current.top && e.scrollTop + e.clientHeight < stood.current.bottom && gap() > 1;
  /** Somebody turned upwards: nothing the page does itself makes it follow again, only that they come to the end. */
  const up = useRef(false);
  /** At once, and not as the scroll is heard of: the follow would have put the thread back at its end by then. */
  const turns = useRef((_: Event, _way: "up" | "down"): void => {});
  turns.current = (e, way) => {
    if (!box.current || box.current.scrollTop <= 0) return;
    // At the end nothing scrolls any more, so nothing else would tell that they came down again.
    if (way === "down" ? !up.current || gap() > 1 || to < all.length : up.current) return;
    // (something in the thread that scrolls itself)
    if (way === "up") for (let at = e.target; at instanceof Element && at !== box.current; at = at.parentElement) if (at.scrollTop > 0) return;
    up.current = way === "up";
    if (up.current) whole.current = false;
    follows.current = !up.current;
    setAway(up.current);
  };
  /** What is read, and where it stood, before others are drawn above it. */
  const place = useRef<{ at: Element; top: number } | undefined>(undefined);
  const [away, setAway] = useState(!follows.current);
  const drawnOnce = useRef(false);
  /** The end was asked for: it is followed until somebody scrolls up, also past the beginning of a reply. */
  const whole = useRef(false);
  const shown = useRef(own);
  /** The end was asked for by a press, and the keyboard goes there with it. */
  const lands = useRef(false);
  const [first, setFirst] = useState(() => kept?.first ?? Math.max(0, all.length - PAGE));

  // A conversation told anew can be shorter than it was.
  const from = Math.min(first, Math.max(0, all.length - PAGE));

  // Canvas's marks at the right edge.
  const canvas = useRules() !== undefined;
  const marks = useMemo(() => all.flatMap((b, at) => (b.kind === "person" && b.turns[0] ? [{ at, words: firstWords(b.turns[0].text) }] : [])), [all]);
  const [reading, setReading] = useState(all.length);
  const sought = useRef<number | undefined>(undefined);
  /** The message at this place, once it is drawn. */
  const drawnAt = (at: number): Element | undefined => column.current?.querySelectorAll(":scope > .person")[all.slice(from, at).filter((b) => b.kind === "person").length];
  const seen = (): void => {
    if (!box.current) return;
    const line = box.current.getBoundingClientRect().top + 80;
    const past = [...(column.current?.querySelectorAll(":scope > .person") ?? [])].filter((e) => e.getBoundingClientRect().top <= line).length;
    const drawn = marks.filter((m) => m.at >= from);
    setReading((drawn[Math.max(0, past - 1)] ?? marks.at(-1))?.at ?? 0);
  };

  // Work folds as a turn becomes an earlier one: whoever reads further up keeps their place, by words, which never fold.
  const was_told = useRef(all);
  if (was_told.current !== all && !follows.current && !place.current && box.current) {
    const top = box.current.getBoundingClientRect().top;
    const at = [...(column.current?.children ?? [])].find((e) => e.matches(".person, .prose") && e.getBoundingClientRect().bottom > top);
    place.current = at && { at, top: at.getBoundingClientRect().top };
  }
  was_told.current = all;

  const to = Math.min(all.length, from + MOST);

  const draws = (next: number): void => {
    if (!box.current || next === from) return;
    const top = box.current.getBoundingClientRect().top;
    const at = [...(column.current?.children ?? [])].find((e) => !e.matches(".more, .rest") && e.getBoundingClientRect().bottom > top);
    place.current = at && { at, top: at.getBoundingClientRect().top };
    setFirst(next);
  };
  const earlier = (): void => draws(Math.max(0, from - PAGE));
  const toEnd = (): void => {
    follows.current = true;
    whole.current = true;
    up.current = false;
    lands.current = true;
    setAway(false);
    setFirst(Math.max(0, all.length - PAGE));
    box.current?.scrollTo({ top: box.current.scrollHeight });
  };

  const go = (at: number): void => {
    sought.current = at;
    follows.current = false;
    whole.current = false;
    up.current = true;
    setAway(true);
    setReading(at);
    if (at < from || at >= to) setFirst(Math.max(0, at - PAGE / 2));
  };
  const goOn = (): void => {
    if (!box.current || !column.current) return;
    // Somebody scrolled up, and the word of it is still to come: what is drawn in between must not take them back.
    const risen = rose(box.current);
    if (risen) whole.current = false;
    const ends = !risen && follow(box.current, column.current, !drawnOnce.current, whole.current);
    stands(box.current);
    if (ends) return;
    follows.current = false;
    setAway(true);
  };
  const gap = (): number => (box.current && column.current ? endOf(box.current, column.current) - box.current.scrollTop : 0);
  /** Something was pressed: it stays where it is, and what it opens is below it. */
  const pressed = (e: MouseEvent): void => {
    if (!(e.target instanceof Element) || !e.target.closest("button")) return;
    follows.current = false;
    requestAnimationFrame(() => {
      follows.current ||= !up.current && to === all.length && gap() <= 1;
      setAway(!follows.current);
    });
  };

  useLayoutEffect(() => {
    if (!box.current || own === shown.current) return;
    // What the person just sent is in sight, wherever they were, and what is written after it as far as there is room.
    if (own !== undefined && to < all.length) return setFirst(Math.max(0, all.length - PAGE));
    shown.current = own;
    const words = own === undefined ? undefined : [...box.current.querySelectorAll(".rest > .person")].at(-1);
    if (!words) return;
    place.current = undefined;
    whole.current = false;
    up.current = false;
    const top = box.current.scrollTop + words.getBoundingClientRect().top - box.current.getBoundingClientRect().top - (column.current ? shiftOf(column.current) : 0) - 16;
    const end = box.current.scrollHeight - box.current.clientHeight;
    box.current.scrollTop = Math.min(top, end);
    follows.current = top >= end;
    setAway(!follows.current);
  });
  useLayoutEffect(() => {
    if (!lands.current || to < all.length) return;
    lands.current = false;
    // (the button that had it is gone)
    if (document.activeElement === document.body) (box.current?.querySelector<HTMLElement>(asks === undefined ? ":scope" : "#q-title") ?? box.current)?.focus({ preventScroll: true });
  });
  useLayoutEffect(() => {
    if (!box.current) return;
    const goes = sought.current;
    const there = goes !== undefined && goes >= from && goes < to ? drawnAt(goes) : undefined;
    if (there) {
      sought.current = undefined;
      place.current = undefined;
      box.current.scrollTop += there.getBoundingClientRect().top - box.current.getBoundingClientRect().top - 16;
      stands(box.current);
      return seen();
    }
    if (place.current) {
      box.current.scrollTop += place.current.at.getBoundingClientRect().top - place.current.top;
      stands(box.current);
    } else if (follows.current) {
      goOn();
      // A window left open at the end lets go of what has long gone by.
      if (follows.current && all.length - from > 2 * PAGE) setFirst(all.length - PAGE);
    }
    place.current = undefined;
    drawnOnce.current = true;
  });
  useEffect(() => {
    // The window's size changes, or a card opens: the end stays the end.
    const watch = new ResizeObserver(() => {
      if (follows.current) goOn();
    });
    if (box.current) watch.observe(box.current);
    if (column.current) watch.observe(column.current);
    if (kept && !kept.follows) box.current?.scrollTo({ top: kept.top });
    const ends = new AbortController();
    const hears = { passive: true, signal: ends.signal };
    // More up or down than sideways: a swipe over wide code has a pixel of both in it.
    const turned = (e: Event, x: number, y: number): boolean => {
      if (Math.abs(y) <= Math.abs(x)) return false;
      turns.current(e, y < 0 ? "up" : "down");
      return true;
    };
    let finger: Touch | undefined;
    box.current?.addEventListener("wheel", (e) => !e.ctrlKey && turned(e, e.deltaX, e.deltaY), hears);
    box.current?.addEventListener("touchstart", (e) => { finger = e.touches[0]; }, hears);
    box.current?.addEventListener("touchmove", (e) => {
      const now = e.touches[0];
      if (!now || !finger || Math.abs(now.clientY - finger.clientY) < 4) return;
      if (turned(e, now.clientX - finger.clientX, finger.clientY - now.clientY)) finger = now;
    }, hears);
    box.current?.addEventListener("keydown", (e) => {
      const way = wayOf(e);
      if (way) turns.current(e, way);
    }, hears);
    return () => {
      watch.disconnect();
      ends.abort();
    };
  }, []);

  return (
    <div class="log">
      <div
        class="scroll"
        ref={box}
        tabIndex={0}
        role="region"
        aria-label="Thread"
        onScroll={(e) => {
          const { scrollTop, clientHeight } = e.currentTarget;
          // Up is always somebody's wish, however little; down to near the end is one to follow it again.
          const risen = rose(e.currentTarget);
          if (risen) whole.current = false;
          // (one that follows goes on: this can be the page's own scroll, heard of as more has come already)
          follows.current = to === all.length && (up.current ? scrollTop > stood.current.top && gap() < 40 : whole.current || (follows.current && !risen) || gap() <= 1 || (gap() < 40 && scrollTop > was.current));
          if (follows.current) up.current = false;
          const down = scrollTop > was.current;
          was.current = scrollTop;
          stands(e.currentTarget);
          setAway(!follows.current);
          if (canvas) seen();
          left = { view, first: from, top: scrollTop, follows: follows.current };
          if (down && to < all.length && gap() < clientHeight) draws(from + PAGE);
          else if (!down && scrollTop < clientHeight) earlier();
        }}
      >
        <div class="column" ref={column} onClick={pressed}>
          {from > 0 && <button class="more" onClick={earlier}>Show earlier messages</button>}
          {all.slice(from, to).map(draw)}
          <div class="rest" hidden={to < all.length}>{children}</div>
        </div>
      </div>
      {canvas && <Ticks marks={marks} reading={away ? reading : all.length} onGo={go} />}
      {away && (canvas && asks === undefined
        ? <Tip words="To the latest" side="left"><button type="button" class="end sign down" onClick={toEnd}><Icon of="send" /></button></Tip>
        : <button class="end" onClick={toEnd}>{asks === undefined ? "↓ To the latest" : `◆ ${asks} asks you something`}</button>)}
      {/* Its card says so itself, but not while the end isn't drawn. */}
      <p class="hidden" role="status">{asks !== undefined && to < all.length ? `${asks} asks you something, at the end of the thread.` : ""}</p>
    </div>
  );
}

/** Where a key scrolls the thread to. With Shift the arrows and their like mark text. */
function wayOf(e: KeyboardEvent): "up" | "down" | undefined {
  if (e.target instanceof Element && e.target.matches("input, textarea, select")) return undefined;
  if (e.key === " ") return e.target instanceof Element && e.target.matches("button, summary") ? undefined : e.shiftKey ? "up" : "down";
  if (e.shiftKey) return undefined;
  return ["PageUp", "ArrowUp", "Home"].includes(e.key) ? "up" : ["PageDown", "ArrowDown", "End"].includes(e.key) ? "down" : undefined;
}

interface BlockProps {
  block: Block;
  folder: string;
  live: boolean;
  agent: AgentName;
  /** the whole reply that ends here */
  reply: string | undefined;
  /** time · model · tokens · steps, in one line with its Copy */
  stats?: string | undefined;
  /** of a message of yours: its part is folded, and how to fold it */
  shut?: boolean;
  onFold?: (id: string) => void;
  /** its plan stands whole in the question below */
  inQuestion?: boolean;
}

const BlockView = memo(
  function BlockView({ block, folder, live, agent, reply, stats, shut, onFold, inQuestion }: BlockProps) {
    const t = block.turns[0];
    if (!t) return null;
    if (t.plan) return <>{block.kind === "prose" && <Markdown text={t.text} reply={reply} stats={stats} />}{!inQuestion && <Plan turn={t} agent={agent} />}</>;
    switch (block.kind) {
      case "person":
        return <Person text={t.text} files={t.added} stats={stats} {...(onFold && { shut, fold: () => onFold(block.id) })} />;
      case "prose":
        return <Markdown text={t.text} reply={reply} stats={stats} />;
      case "edit":
        return <><Steps block={block} folder={folder} /><Diff turn={t} file={fileOf(t, folder)} /></>;
      case "command":
        return <Terminal turn={t} command={command(t) ?? t.text} running={t.status === "running" || (live && t.status === "")} />;
      case "thought":
        return <Fold kind="thought" open={opensThoughts()} says={summary(block.turns, folder)}><Markdown text={t.text} /></Fold>;
      case "news":
        return <News text={t.text} />;
      case "helpers":
        return <ul class="helpers">{block.turns.map((h) => <Helper key={h.n} turn={h} live={live} />)}</ul>;
      case "question":
        return <Answered turn={t} agent={agent} />;
      case "tools":
        return <Steps block={block} folder={folder} />;
      case "marker":
        // (where another agent goes on, its sign stands in Canvas's margin)
        return <p class="marker">{t.kind === "switch" && <span class="margin-sign" aria-hidden="true"><Logo agent={t.to as AgentName} /></span>}{marker(t)}</p>;
      case "work":
        return <Work block={block} folder={folder} live={live} agent={agent} />;
    }
  },
  (a, b) => sameBlock(a.block, b.block) && a.folder === b.folder && a.live === b.live && a.agent === b.agent && a.reply === b.reply && a.stats === b.stats && a.shut === b.shut && a.inQuestion === b.inQuestion,
);

/** The work between two of the agent's words: one line, and what it was when opened. */
function Work({ block, folder, live, agent }: Omit<BlockProps, "reply">) {
  return (
    <Fold mark={block.flat ? "✗ " : ""} says={summary(block.turns, folder)}>
      {block.of?.map((b, i) => {
        const t = b.turns[0];
        // (Canvas: the line opens to the cards themselves)
        if (block.flat && t) {
          if (b.kind === "thought") return <div key={b.id} class="thought"><Markdown text={t.text} /></div>;
          if (b.kind === "tools") return <Fragment key={b.id}>{b.turns.map((t) => <ToolCard key={t.n} turn={t} />)}</Fragment>;
          if (b.kind === "edit") return patchRows(t).length > 0 ? <Diff key={b.id} turn={t} file={fileOf(t, folder)} /> : <ToolCard key={b.id} turn={t} />;
        }
        return <BlockView key={b.id} block={b} folder={folder} live={live && i === block.of!.length - 1} agent={agent} reply={undefined} />;
      })}
    </Fold>
  );
}

/** Words of this window that no turn has yet, and what became of them. */
function Going({ sent, open, up, desk }: { sent: Sent; open: Open; up: boolean; desk: Desk }) {
  const agent = open.state?.agent ?? "The agent";
  const other = meantFor(sent, open);
  const again = (says: string) => (
    <>
      {other && `It was meant for ${other.meant}, and ${agent} runs ${other.runs} now. `}
      <button disabled={!up || !mayWrite(open)} onClick={() => desk.again(open, sent.key, other !== undefined)}>{other ? `Send it to ${other.runs}` : says}</button>
    </>
  );
  const back = (says: string) => <button onClick={() => desk.back(open.thread, sent.key)}>{says}</button>;
  return (
    <Person
      text={sent.text}
      files={sent.files}
      bad={sent.at === "failed" || sent.at === "maybe"}
      note={
        sent.at === "failed" ? <>Not sent. {sent.error} {again("Try again")} {back("Change it")}</>
        : sent.at === "maybe" ? <>This may or may not have arrived. Look above before you send it again. {again("Send it again")} {back("Put it back in the box")}</>
        : sent.at !== "sent" || !sent.late ? "Sending…"
        : open.state?.busy ? `Sent. ${agent} takes it up when it can.`
        : <>Sent, but {agent} hasn’t taken it up yet. Look above before you send it again. {back("Put it back in the box")}</>
      }
    />
  );
}

function Person({ text, files, note, bad = false, stats, shut = false, fold }: { /** Canvas: what its part took */ stats?: string | undefined; shut?: boolean | undefined; fold?: () => void; text: string; files?: readonly { id: string; name: string; size?: number }[] | undefined; note?: ComponentChildren; bad?: boolean }) {
  // (Canvas shows the beginning of a long one only)
  const folds = long(text);
  const [whole, setWhole] = useState(false);
  const canvas = useRules() !== undefined;
  return (
    <div class={folds && !whole ? "person folded" : "person"}>
      {canvas && fold
        ? <button type="button" class="avatar" aria-expanded={!shut} aria-label={shut ? "Open this part" : "Fold this part"} onClick={fold}><Icon of="person" /><Icon of="right" /></button>
        : <span class="avatar" aria-hidden="true"><Icon of="person" /></span>}
      <span class="hidden">You:</span>
      <Added files={files} label="Sent with it" />
      {text !== "" && <Markdown text={text} />}
      {stats !== undefined && <span class="turn-foot">{stats}</span>}
      {folds && <button type="button" class="more unfold" aria-expanded={whole} onClick={() => setWhole(!whole)}>{whole ? "less" : "more"}</button>}
      {note && <p class={bad ? "note bad" : "note"} role={bad ? "alert" : "status"}>{note}</p>}
    </div>
  );
}

function Fold({ says, children, kind, open: first = false, mark = "" }: { /** before the count of failed ones */ mark?: string; says: ReturnType<typeof summary>; children: ComponentChildren; kind?: "thought"; open?: boolean }) {
  const [open, setOpen] = useState(first);
  return (
    <div class="steps" data-kind={kind}>
      <button aria-expanded={open} onClick={() => setOpen(!open)}>
        <span class="says" title={says.parts.map((p) => p.text).join("")}>{says.parts.map((p, i) => (p.name ? <b key={i}>{p.text}</b> : p.text))}</span>
        {says.failed > 0 && <span class="failed">· {mark}{says.failed} failed</span>}
        <span class="arrow fold-sign" aria-hidden="true"><Icon of="right" /></span>
      </button>
      {open && <div class="inside">{children}</div>}
    </div>
  );
}

function Steps({ block, folder }: { block: Block; folder: string }) {
  return (
    <Fold open={opensTools()} says={summary(block.turns, folder)}>
      {block.turns.map((t) => <ToolCard key={t.n} turn={t} />)}
    </Fold>
  );
}

function helperState(t: Turn, live: boolean): [sign: string, kind: string, says: string] {
  if (t.status === "error") return ["✕", "failed", "ended"];
  if (t.status === "rejected" || t.status === "interrupted") return ["○", "idle", "stopped"];
  if (t.status === "running" || (live && t.status === "")) return ["●", "working", "working"];
  return ["✓", "idle", "done"];
}

function Helper({ turn, live }: { turn: Turn; live: boolean }) {
  const [sign, kind, says] = helperState(turn, live);
  const agent = turn.from;
  return (
    <li>
      <Logo agent={agent} />
      <span class="name">{turn.name || agent || "helper"}</span>
      <span class="task" title={turn.text}>{turn.text}</span>
      <span class={`glyph ${kind}`} aria-hidden="true">{sign}</span>
      <span class="count">{says}</span>
    </li>
  );
}
