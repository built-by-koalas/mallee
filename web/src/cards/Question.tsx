// A question, a permission, or an agent's approval of its plan, at the end of the conversation. Picking only picks, and
// only a press of Send sends: once all of the question was in view and stood still, and never by a key held down.
import { useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } from "preact/hooks";
import { lettersOn } from "../letters.ts";
import type { ComponentChildren } from "preact";
import type { Link } from "../link.ts";
import { Logo } from "../Marks.tsx";
import { IN_OUT, move, useOpening } from "../motion.ts";
import { allows, blanks, changeOf, drawable, mayBePlan, offer, ONLY_BLANKS, onlyBlanks } from "../question.ts";
import type { OpenState, Question, ThreadId } from "../wire.ts";
import { answeredAt, flies, folds, leaves, meets, open, params, pick, reply, settles, stands, told, touched, write, type Draft, type Note } from "./answer.ts";
import { ours, spoken, title, who } from "./aloud.ts";
import { begun, comments, going, keep, linesOf, MOST, named, onto, renamed, went, type Comments } from "./comments.ts";
import { Exact } from "./Exact.tsx";
import { Lines } from "./Lines.tsx";
import { planFor, type Given } from "./plan.ts";
import { MOVED, useSeen } from "./seen.ts";
import { change, draft, listen, moved, settle } from "./drafts.ts";
import "./question.css";

export interface QuestionProps {
  thread: ThreadId;
  /** which plan's words the card shows whole now: none once it is answered */
  onPlan?: (shown: string | undefined) => void;
  /** `state.asks` is `question`; `target` and the rest of what an answer needs. */
  state: OpenState;
  /** Missing: nothing is asked. What became of an answer begun before is said here still. */
  question: Question | undefined;
  ask: Link["ask"];
  /** Without a connection nothing can be sent; what was picked stays. */
  up: boolean;
  /** In the inbox, under a row that says who asks and what. `more`: another question opens after this one. `there`: the way to its
   *  thread. `sent`: an answer was given, `last` where no other part of the question comes after it */
  inbox?: { more: boolean; there: ComponentChildren; sent: (says: string, last: boolean) => void };
}

if (import.meta.env.DEV && new URLSearchParams(location.search).has("tall")) allows.tall = true;
/** So long a new question takes no choice: a click meant for what stood there before must not land on an answer. */
const OPENS = 300;
/** What answers: a choice, one's own words, a Send. Only this is held so long: what shows or leads somewhere is taken at once. */
const ANSWERS = ".q-option, .q-send button";
/** A plan can come after its question: so often it is asked for until it is there. */
const AGAIN = 2000;
/** So long the line for a screen reader is empty before the next question comes into it. */
const EMPTY = 100;
/** An agent that draws its screen again can be without its question for a moment. */
const REDRAWN = 500;
/** So long it is said that a question closed which nobody was at. */
const READ = 10_000;
/** So long after an answer was given the agent may still show its question. */
const GOES_ON = 6000;
/** So long a question that can't be told from another one may still become answerable here. After it the card says where to answer. */
const UNNAMED = 5000;

// The next card can replace this one under a still pointer, even after the old card is gone.
let sentAt: { x: number; y: number; send: symbol } | undefined;
function rememberSend(e: MouseEvent, send: symbol): void {
  if (e.detail === 0) return;
  sentAt = { x: e.clientX, y: e.clientY, send };
  document.addEventListener("pointermove", away, true);
  document.addEventListener("pointerdown", away, true);
}

function away(e: PointerEvent): void {
  if (!sentAt || Math.hypot(e.clientX - sentAt.x, e.clientY - sentAt.y) <= 4) return;
  sentAt = undefined;
  document.removeEventListener("pointermove", away, true);
  document.removeEventListener("pointerdown", away, true);
}

export function QuestionCard(props: QuestionProps) {
  const { thread, state, question } = props;
  const [, again] = useReducer((n: number) => n + 1, 0);
  const was = draft(thread) ?? (state.was === undefined ? undefined : draft(state.was));
  const now = question ? meets(was, state, question) : was && leaves(was);
  useEffect(() => listen(() => again(undefined)), []);
  useLayoutEffect(() => {
    if (state.was !== undefined) {
      moved(state.was, thread);
      renamed(state.was, thread);
    }
    change(thread, () => now);
  });
  // The keyboard was in the card: it goes on in the conversation, not at the top of the page.
  const place = useRef<HTMLDivElement>(null);
  const inside = useRef(false);
  const last = useRef<Opened | undefined>(undefined);
  useLayoutEffect(() => {
    if (question || !inside.current) return;
    inside.current = false;
    if (document.activeElement === document.body) place.current?.closest<HTMLElement>(".scroll")?.focus({ preventScroll: true });
  }, [question]);
  return (
    <div
      ref={place}
      onFocusIn={() => { inside.current = true; }}
      onFocusOut={(e) => {
        if (e.relatedTarget instanceof Node) inside.current = e.currentTarget.contains(e.relatedTarget);
        // To nowhere: it left where someone clicked beside it, not where what had it was taken away or the window left.
        else {
          const { target } = e;
          setTimeout(() => {
            if (target instanceof Element && target.isConnected && !target.matches(":disabled") && document.hasFocus() && document.activeElement === document.body) inside.current = false;
          });
        }
      }}
    >
      {question && now && <Card {...props} question={question} now={now} inside={inside} last={last} />}
      {!question && now?.over && <Over key={thread} now={now} at={answeredAt(now, state)} close={() => change(thread, () => undefined)} />}
      <Says request={question?.request} text={question && now ? spoken(drawable(question, state.agent), now, state.target !== undefined && question.request !== undefined && !question.held && !mayBePlan(question)) : ""} />
    </div>
  );
}

/** For a screen reader. Its place is there first: what comes into it later is read out. The same words again are no change to
 *  it, so for another question (`request`; one that comes late is none) the line is emptied first. */
function Says({ request, text }: { request: string | undefined; text: string }) {
  const [said, say] = useState("");
  const last = useRef(request);
  useEffect(() => {
    const another = request !== undefined && last.current !== undefined && request !== last.current;
    last.current = request ?? last.current;
    if (!another) return say(text);
    say("");
    const timer = setTimeout(() => say(text), EMPTY);
    return () => clearTimeout(timer);
  }, [request, text]);
  return <p class="hidden" role="status">{said}</p>;
}

/** The question whose card opened last, kept outside of the card: it can be gone for a moment as its agent draws again. */
interface Opened { request: string | undefined; words: string; n: number }
const NOWHERE = { current: null };

/** Opens the card for each question once: not for the same one drawn again, nor where its `request` comes late. */
function useOpens(card: { current: HTMLElement | null }, last: { current: Opened | undefined }, d: Draft, q: Question): void {
  const was = last.current;
  const words = JSON.stringify([q.tab, q.text]);
  const same = was !== undefined && was.words === words && (was.request === undefined || was.request === d.request);
  const n = was === undefined ? 0 : same ? was.n : was.n + 1;
  last.current = { request: d.request, words, n };
  const opened = useRef(same ? n : undefined);
  useOpening(opened.current === n ? NOWHERE : card, `${n}`);
}

/** What an edit takes out or puts in. A line's end that nothing follows can't be seen: it is said. */
function Part({ name, text }: { name: string; text: string }) {
  return (
    <>
      <p class="q-part">{name}</p>
      {text === "" ? <p class="q-nothing">Nothing</p>
        : <pre role="group" tabIndex={0} aria-label={name}><bdo dir="ltr">{blanks(text).map((p) => ("text" in p ? <Exact of={p.text} /> : <span class="q-blank">{p.blank === "tab" ? "→\t" : "·"}</span>))}</bdo>{text.endsWith("\n") && <span class="q-sign">ends with a new line</span>}</pre>}
    </>
  );
}

/** `inside`: the keyboard is in the card, or was as what had it was taken away. */
function Card({ thread, state, question, ask, up, inbox, onPlan, now: d, inside, last }: QuestionProps & { question: Question; now: Draft; inside: { current: boolean }; last: { current: Opened | undefined } }) {
  const q = drawable(question, state.agent);
  const card = useRef<HTMLElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  /** Where the keyboard goes on at the beginning of the question. (in the inbox its row says what is asked, not the heading) */
  const lands = (): HTMLElement | null | undefined => (inbox ? card.current?.closest("li")?.querySelector<HTMLElement>(".in-link") : heading.current ?? card.current);
  const held = useRef(false);
  const born = useRef(0);

  /** The plan it asks about, of this version and no other. `text` missing: it can't be shown. */
  const [read, setRead] = useState<{ version: string; text: string | undefined; steps: Given["steps"] }>();
  const version = q.plan ? q.plan_version : undefined;
  const plan = read !== undefined && read.version === version ? read.text : undefined;
  useEffect(() => {
    if (version === undefined || !up || plan !== undefined) return;
    let left = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const get = async (): Promise<void> => {
      const given = await ask("plan", { thread });
      const text = planFor(question, given);
      if (left) return;
      setRead({ version, text, steps: "result" in given ? given.result.steps : [] });
      if (text === undefined) timer = setTimeout(() => void get(), AGAIN);
    };
    void get();
    return () => { left = true; clearTimeout(timer); };
  }, [version, up, d.round]);

  // What is said to the lines of the plan. While there is any, it goes instead of an answer.
  const lines = useMemo(() => (plan === undefined ? [] : linesOf(plan, read?.steps ?? [])), [plan, read]);
  const [, anew] = useReducer((n: number) => n + 1, 0);
  const on = version === undefined || plan === undefined ? undefined : onto(comments(thread), version, lines);
  const say = (to: (was: Comments) => Comments): void => {
    if (version === undefined || plan === undefined) return;
    keep(thread, to(onto(comments(thread), version, lines)));
    anew(undefined);
  };
  const goes = on ? going(on, lines) : [];
  /** The line that is written on, in this version of the plan. */
  const [writes, setWrites] = useState<{ version: string; at: number } | undefined>(undefined);
  const line = writes?.version === version ? writes?.at : undefined;
  /** What stands in the open box isn't in yet: it, or what it changes, would be left out. */
  const [unsaid, setUnsaid] = useState(false);
  const says = goes.length > 0;
  // Only a retry of this same Send may count without moving away first.
  const thisSend = useMemo(() => Symbol(), [thread, d.asked, says]);
  const [blocked, setBlocked] = useState<symbol>();
  const moveAway = sentAt && blocked === thisSend && up && !d.flies ? "Send was here. Tap another part of the button or choice." : undefined;

  /** What is asked, and how much of it is shown: opened, a command has to be read on. */
  const shown = `${d.id} ${d.opened} ${d.round} ${plan !== undefined} ${says}`;

  const { body, send, seen, early, still, counts } = useSeen(shown, up, d.sent === undefined);
  useLayoutEffect(() => {
    born.current = performance.now();
    // Another question in the place of the one before, or the same after an answer that didn't go through: who was in it begins at its beginning.
    if (inside.current) lands()?.focus({ preventScroll: true });
  }, [d.asked, d.round, d.sent === undefined]);
  useEffect(() => {
    if (d.sent === undefined) return;
    const timer = setTimeout(() => change(thread, (was) => was && stands(was)), GOES_ON);
    return () => clearTimeout(timer);
  }, [d.sent, thread]);

  useLayoutEffect(() => {
    onPlan?.(d.sent === undefined ? plan : undefined);
    return () => onPlan?.(undefined);
  }, [plan, d.sent === undefined]);
  useOpens(card, last, d, q);
  // An answer folds: from the row that was picked to where "You answered" stands. Both are measured within the card.
  const row = useRef<number | undefined>(undefined);
  useLayoutEffect(() => {
    const top = card.current?.getBoundingClientRect().top ?? 0;
    if (d.flies) {
      const picked = card.current?.querySelector(".q-option:has(input:checked)");
      row.current = picked ? picked.getBoundingClientRect().top - top : undefined;
      return;
    }
    const line = card.current?.querySelector(".q-sent");
    if (line && row.current !== undefined) move(line, { transform: `translateY(${row.current - (line.getBoundingClientRect().top - top)}px)` }, 220, IN_OUT);
    row.current = undefined;
  }, [d.flies, d.sent]);

  const alter = (to: (was: Draft) => Draft): void => change(thread, (was) => (was?.id === d.id ? to(was) : was));
  const answerable = state.target !== undefined && (q.plan !== true || Boolean(plan));
  const may = open(question, d, answerable);
  const whole = offer(question);
  const none = !answerable || (whole.choices.length === 0 && !whole.words);
  // Shut for a moment (drawn again, held), and what had the keyboard with it: it goes back to the choice.
  useLayoutEffect(() => {
    if (none || !inside.current || document.activeElement !== document.body) return;
    (body.current?.querySelector<HTMLElement>("input:checked:enabled") ?? lands())?.focus({ preventScroll: true });
  }, [none]);
  const edit = q.kind === "permission" ? changeOf(question) : undefined;
  // A change that comes or goes can shut or take away what had the keyboard.
  useLayoutEffect(() => {
    const at = document.activeElement;
    if (inside.current && (at === document.body || at?.matches(":disabled"))) lands()?.focus({ preventScroll: true });
  }, [edit?.id]);
  // "Show the whole…" is gone once it was pressed: the keyboard goes on at what it opened.
  useLayoutEffect(() => {
    if (d.opened && inside.current && document.activeElement === document.body) body.current?.querySelector<HTMLElement>(".q-command pre")?.focus({ preventScroll: true });
  }, [d.opened]);
  const folded = folds(q) && !d.opened;
  const ready = up && reply(question, d, answerable) !== undefined;

  const press = (e: MouseEvent): void => {
    // (detail 0: a key, not a pointer)
    const repeat = e.detail === 0 && held.current;
    held.current = false;
    const mine = draft(thread);
    if (!mine || mine.id !== d.id) return;
    const what = params(thread, state, question, mine, up && answerable);
    if (!what) return;
    if (!counts(repeat)) return;
    rememberSend(e, thisSend);
    const key = crypto.randomUUID();
    const says = told(q, mine);
    change(thread, () => flies(mine, key));
    void ask("answer", what, key).then((was) => {
      settle(key, (then) => settles(then, key, was, says));
      if (!("error" in was)) inbox?.sent(says, q.tab + 1 >= q.tabs.length);
    });
  };

  const comment = (e: MouseEvent): void => {
    const repeat = e.detail === 0 && held.current;
    held.current = false;
    const mine = draft(thread);
    if (!up || !state.target || version === undefined || !on || !mine || mine.id !== d.id || mine.flies || !counts(repeat, false)) return;
    if (line !== undefined && begun(on, line).trim() !== (on.made.find((m) => m.at === line)?.words ?? "")) return setUnsaid(true);
    rememberSend(e, thisSend);
    const key = crypto.randomUUID();
    change(thread, () => flies(mine, key, false));
    void ask("plan_comment", { thread, target: state.target, version, comments: goes }, key).then((was) => {
      const now = comments(named(thread));
      if (!("error" in was) && now) keep(named(thread), went(now, goes));
      const says = goes.map((c) => c.words).join(" · ");
      settle(key, (then) => settles(then, key, was, says));
      if (!("error" in was)) inbox?.sent(says, true);
      anew(undefined);
    });
  };

  if (d.sent !== undefined) return <section class="q" ref={card} tabIndex={-1} aria-label="Your answer"><p class="q-sent"><span aria-hidden="true">✓</span> You answered: <b><Exact of={d.sent} /></b></p>{kept(d)}</section>;

  const [, ...more] = q.text.split("\n");
  const under = q.kind === "permission" || q.plan ? q.text : more.join("\n").trim();
  const kind = q.multi ? "checkbox" : "radio";
  const mark = (n: number, on: boolean) => (q.multi ? <span class="q-tick" aria-hidden="true">{on ? "✓" : ""}</span> : <span class="q-num" aria-hidden="true">{n}</span>);
  return (
    <section class="q" ref={card} aria-labelledby="q-title">
      {d.note && <Noted note={d.note} agent={who(q)} text={d.text} />}
      {(!whole.words || says) && kept(d)}
      <div
        onClickCapture={(e) => {
          const control = (e.target as Element).closest(ANSWERS);
          if (!control) return;
          const repeat = sentAt && e.detail > 0 && (sentAt.send !== thisSend || control.matches(".q-option"));
          if (repeat) setBlocked(thisSend);
          if (!repeat && performance.now() - born.current >= OPENS) return;
          e.preventDefault();
          e.stopPropagation();
        }}
      >
        <div class="q-body" ref={body}>
          {/* one line: where the heading under it says who, this one isn't drawn */}
          <p class={q.tabs.length <= 1 && (inbox ? q.asked_by.name === "" : title(q).startsWith(`${who(q)} `)) ? "q-by hidden" : "q-by"}>
            <Logo agent={q.asked_by.agent} /><span class="glyph asks" aria-hidden="true">◆</span><b><Exact of={who(q)} /> asks</b>
            {q.tabs.length > 1 && <span class="q-step">Question {q.tab + 1} of {q.tabs.length}</span>}
          </p>
          {/* (in the inbox our own words stand in the row; the agent's stay here, where it is measured that all was seen) */}
          <h2 id="q-title" class={inbox && ours(q) ? "hidden" : undefined} ref={heading} tabIndex={-1}><Exact of={title(q)} /></h2>
          {under !== "" && <p class="q-text">{under.split("\n").map((line, i) => {
            // (a line set in stays set in as it wraps: what begins at the edge reads as a field of the question)
            const inset = line.length - line.replace(/^ +/, "").length;
            return <span key={i} style={{ paddingLeft: `min(${inset}ch, 25%)` }}><Exact of={line.slice(inset) || " "} /></span>;
          })}</p>}
          {q.full !== undefined && <details class="q-command"><summary>Show all of it</summary><pre tabIndex={0} aria-label="The whole request"><bdo dir="ltr"><Exact of={q.full} /></bdo></pre></details>}
          {q.kind === "permission" && <p class="q-where">On <Exact of={q.machine} />{q.folder_said !== true && <>, in <bdo dir="ltr"><Exact of={q.cwd} /></bdo></>}{q.elsewhere && ", not this thread’s folder"}</p>}
          {q.why !== undefined && <p class="q-where"><Exact of={q.why} /></p>}
          {q.plan && plan && on && <Lines key={version} lines={lines} of={on} can={!none && !d.flies} at={line} setAt={(at) => { setUnsaid(false); setWrites(at === undefined || version === undefined ? undefined : { version, at }); }} change={say} />}
          {q.command !== undefined && (
            <div class={folded ? "q-command q-folded" : "q-command"}>
              <pre role="group" tabIndex={0} aria-label="The command"><bdo dir="ltr"><Exact of={q.command} /></bdo></pre>
              {folded && <button type="button" onClick={() => alter((was) => ({ ...was, opened: true }))}>Show the whole command</button>}
            </div>
          )}
          {edit && (
            <div class={folded ? "q-command q-change q-folded" : "q-command q-change"}>
              <p class="q-file"><bdo dir="ltr"><Exact of={edit.path} /></bdo></p>
              {edit.tool === "Edit" ? (
                <>
                  {onlyBlanks(edit) && <p class="q-part q-only">{ONLY_BLANKS}</p>}
                  {edit.all && <p class="q-part">In every place of the file that reads so</p>}
                  <Part name="Takes out" text={edit.old} />
                  <Part name="Puts in" text={edit.new} />
                </>
              ) : <Part name={edit.replaces ? "Writes the whole file anew. All that is in it now goes. It will read" : "Writes a new file. It will read"} text={edit.new} />}
              {folded && <button type="button" onClick={() => alter((was) => ({ ...was, opened: true }))}>Show the whole change</button>}
            </div>
          )}
          {!says && <fieldset class="q-options" aria-labelledby="q-title">
            {q.options.map((o, i) => {
              const n = i + 1;
              if (whole.words && n === q.write_in) return undefined;
              const on = d.picks.includes(n);
              const shut = !may.choices.includes(n);
              return (
                <label key={n} class={shut && !d.flies ? "q-option q-shut" : "q-option"}>
                  <input type={kind} name="q-option" checked={on} disabled={shut} onChange={() => alter((was) => pick(was, q, n))} />
                  {mark(n, on)}
                  <span class="q-label"><Exact of={o} /></span>
                  {q.notes[i] && <span class="q-note"><Exact of={q.notes[i]} /></span>}
                </label>
              );
            })}
            {whole.words && (
              <div class={may.words || d.flies ? "q-option" : "q-option q-shut"}>
                <label class="q-pick">
                  <input type={kind} name="q-option" checked={d.own} disabled={!may.words} aria-label="In your own words" onChange={() => alter((was) => pick(was, q, "own"))} />
                  {mark(q.write_in ?? q.options.length + 1, d.own)}
                </label>
                <textarea
                  class="q-own" rows={1} placeholder="Something else…" aria-label="Your own words" value={d.text} readOnly={!may.words}
                  onInput={(e) => { const { value } = e.currentTarget; alter((was) => write(was, q, value)); }}
                />
              </div>
            )}
          </fieldset>}
        </div>
        {none ? <><Elsewhere key={q.request ?? q.text} agent={who(q)} why={q.held ? "held" : q.request === undefined ? "drawn" : mayBePlan(q) ? "unsure" : q.plan ? (version !== undefined && read?.version !== version ? "reading" : "plan") : undefined} />{inbox?.there}</> : says ? (
          <div class="q-send">
            <button type="button" key="comments" ref={send} class="q-comments" aria-disabled={!up || d.flies !== undefined || !still} aria-describedby="q-hint" onKeyDown={(e) => { held.current = e.repeat; }} onClick={comment}>
              {d.flies ? "Sending…" : goes.length === 1 ? "Send 1 comment" : `Send ${goes.length} comments`}
            </button>
            <span id="q-hint" role={moveAway || unsaid || early ? "alert" : undefined}>{moveAway ? moveAway : d.flies ? "" : !up ? "Not connected. Nothing is sent by itself."
              : early ? MOVED
              : unsaid ? "Nothing was sent: a comment is still being written. Press Comment, or put it aside."
              : goes.length >= MOST ? `At most ${MOST} comments go at once.` : <><Exact of={who(q)} /> makes the plan again.<span class="q-wide"> Take your comments out to answer it instead.</span></>}</span>
            {inbox?.there}
          </div>
        ) : (
          <>
            {folded && (!edit || allows.tall || q.whole === true) ? <p class="q-why">Read all of the {edit ? "change" : "command"} first. {q.deny !== undefined ? "Until then you can only say no." : ""}</p>
              : mayBePlan(q) ? <p class="q-why">This may approve a plan, so here you can only say no. That can change within a few seconds. If it stays so, open this thread in mallee in the terminal.</p>
              : edit && q.whole !== true && whole.choices.length > 1 ? <p class="q-why">Here you can allow this one edit, or say no. For another choice, open this thread in mallee in the terminal.</p>
              : edit && q.whole !== true ? <p class="q-why">To this edit you can only say no here. To allow it, open this thread in mallee in the terminal.</p>
              : q.kind === "permission" && q.whole !== true && !(q.only_no && q.text.includes("can only be refused")) && <p class="q-why">{q.only_no ? "This request can only be refused." : "mallee can’t show all of this request here, so you can only say no. To allow it, open this thread in mallee in the terminal."}</p>}
            <div class="q-send">
              <button
                type="button" ref={send} aria-disabled={!ready} aria-describedby="q-hint"
                onKeyDown={(e) => { held.current = e.repeat; }} onClick={press}
              >
                {d.flies ? "Sending…" : "Send answer"}
              </button>
              <span id="q-hint" role={moveAway || early ? "alert" : undefined}>{moveAway ? moveAway : q.plan && lines.some((l) => l.takes) && up && !early && !d.flies && d.picks.length === 0 && !d.own
                ? <><span class="q-wide">Press a line of the plan to comment on it, or {lettersOn() ? <><kbd>↑↓</kbd> and <kbd>c</kbd></> : <>choose it with <kbd>↑↓</kbd> and press <kbd>Enter</kbd></>}.</span><span class="q-narrow">Tap a line of the plan to comment on it.</span></>
                : inbox && up && !early && !d.flies && d.picks.length === 0 && !d.own ? `Pick an answer first.${inbox.more ? " Then the next one opens." : ""}`
                : hint(q, d, { up, ready, seen, early })}</span>
              {inbox?.there}
            </div>
          </>
        )}
      </div>
    </section>
  );
}

function hint(q: Question, d: Draft, is: { up: boolean; ready: boolean; seen: boolean; early: boolean }): string {
  if (d.flies) return "";
  if (!is.up) return "Not connected. Your choice is kept, and nothing is sent by itself.";
  if (is.early) return is.seen ? MOVED : "Nothing was sent. Scroll through the whole question first.";
  if (d.picks.length === 0 && !d.own) return "Nothing picked yet.";
  if (!is.ready) return d.own && d.text.trim() === "" ? "Write your answer first." : "This can’t be sent yet.";
  if (!is.seen) return "Scroll through the whole question first.";
  const many = d.picks.length + (d.own ? 1 : 0);
  if (q.multi) return `${many} picked, not sent yet.`;
  return q.tab + 1 < q.tabs.length ? "The next question comes after this one." : "Not sent yet.";
}

function Noted({ note, agent, text }: { note: Note; agent: string; text: string }) {
  const answer = "before" in note && note.before ? "Your answer to the question before" : "Your answer";
  const says =
    note.of === "new" ? `This is a new question. The one before is gone, and nothing was sent.${text.trim() === "" ? "" : " What you wrote is still here."}`
    : note.of === "maybe" ? `The connection was lost on the way. Nobody knows whether ${answer.toLowerCase()} arrived. Look at the thread before you answer again.`
    : note.of === "answered" ? (note.before ? "Nobody knows whether your answer to the question before arrived. Look at the thread before you answer this one." : note.error)
    : note.of === "taken" ? "What can be shown of this change is different now, so your choice was taken back. Read it before you choose again."
    : note.of === "still" ? `Your answer was given to ${agent}, but it still asks this, or asks it again. Read it before you answer again.`
    : note.sure ? `${answer} was not sent. ${note.error}${note.before ? "" : " Read the question as it stands now, then press Send again."}` : `${answer} may have arrived. ${note.error} Look in the thread before you answer again.`;
  return <p class="q-noted" role={note.of === "failed" || note.of === "maybe" || note.of === "answered" || note.of === "taken" ? "alert" : undefined}><span class="glyph asks" aria-hidden="true">◆</span><span><Exact of={says} /></span></p>;
}

function Elsewhere({ agent, why }: { agent: string; why: "drawn" | "held" | "unsure" | "plan" | "reading" | undefined }) {
  const [late, setLate] = useState(false);
  useEffect(() => {
    setLate(false);
    if (why !== "drawn") return;
    const timer = setTimeout(() => setLate(true), UNNAMED);
    return () => clearTimeout(timer);
  }, [why]);
  if (why === "reading") return <p class="q-why">Reading the plan…</p>;
  if (why === "held") return <p class="q-why">One like this was answered already, and <Exact of={agent} /> hasn’t shown yet that it took the answer. Until then nothing can be sent from here. If it stays so, open this thread in mallee in the terminal.</p>;
  return (
    <div class="q-why">
      <p aria-live="polite">{late ? <>Answer this one in <Exact of={agent} />’s own terminal. It can’t be answered here.</> : why === "unsure" ? <>This may approve a plan, so it can’t be answered here yet. That can change within a few seconds. If it stays so, open this thread in mallee in the terminal.</> : <>{why === "drawn" ? "This can’t be answered here yet. That can change within a few seconds. If it stays so, it" : why === "plan" ? "Its plan can’t be shown here, so this" : "This"} can only be answered in <Exact of={agent} />’s own terminal.</>}</p>
      <details open={late}>
        <summary>How to get there</summary>
        <p>Open a terminal and run <code>mallee</code>. Choose this thread in its list, then “Answer in Terminal”.</p>
      </details>
    </div>
  );
}

function kept(d: Draft) {
  if (d.text.trim() !== "" && d.text !== d.gave) return <p class="q-kept">Your draft “<bdi>{d.text}</bdi>”</p>;
}

/** The question went away. */
function Over({ now: d, at, close }: { now: Draft; at: "terminal" | "elsewhere" | undefined; close: () => void }) {
  const [there, show] = useState(false);
  const stays = touched(d) || d.flies !== undefined;
  useEffect(() => {
    const timer = setTimeout(() => show(true), REDRAWN);
    return () => clearTimeout(timer);
  }, []);
  useEffect(() => {
    if (stays) return;
    // (its time begins again each time the window is looked at)
    let timer: ReturnType<typeof setTimeout> | undefined;
    const looked = (): void => {
      clearTimeout(timer);
      if (!document.hidden) timer = setTimeout(close, READ);
    };
    looked();
    document.addEventListener("visibilitychange", looked);
    return () => {
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", looked);
    };
  }, [stays]);
  const words = kept(d);
  if (d.flies) return <><p class="q-sent">Sending your answer…</p>{words}</>;
  const says =
    at === "terminal" && d.went === "maybe" && d.note?.of !== "failed" ? "This was answered in the terminal."
    : d.note?.of === "maybe" ? "The connection was lost on the way. Nobody knows whether your answer arrived, but the question is closed now."
    : d.note?.of === "failed" ? `${d.note.sure ? "Your answer was not sent." : "Your answer may have arrived."} ${d.note.error}`
    : d.went === "maybe" ? "Nobody knows whether your answer arrived, but the question is closed now."
    : d.went === "given" ? "This question has closed."
    : at === "terminal" ? "This was answered in the terminal. Nothing was sent from here."
    : at === "elsewhere" ? "This was answered somewhere else, such as another window or a phone. Nothing was sent from here."
    : "This question has closed: it was answered somewhere else, or taken back. Nothing was sent from here.";
  return (
    <div role="status">
      {there ? (
        <div class="q-over">
          <p>{says}</p>
          {words}
          <button type="button" class="plain" onClick={close}>{words ? "Discard draft" : "Close"}</button>
        </div>
      ) : words}
    </div>
  );
}
