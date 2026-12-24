import { Fragment, toChildArray, type ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { Go } from "../Go.tsx";
import { nameOf } from "../list.ts";
import { Glyph, Icon, Logo } from "../Marks.tsx";
import type { Row, RowState, ThreadId } from "../wire.ts";
import type { FindAsk, Listed, Shelf } from "./calls.ts";
import { bits, lately, look, tidy, titled, when, type Sought } from "./find.ts";
import { Over, step } from "./Over.tsx";
import { StopLines } from "../stop/Stop.tsx";
import "./find.css";

/** So many older ones, and places where something was said, stand there at first. */
const [OLDER, PLACES] = [4, 3];
const NAMES = { archived: "Archived threads", hidden: "Hidden threads" } as const;
/** With each press so many more. */
const MORE = 40;

interface Shelved { threads: Listed[]; total: number; next?: string }

/** One of the lists the page doesn't have, a part at a time. */
function useShelf(ask: FindAsk, up: boolean, of: Shelf, first: number) {
  const [its, setIts] = useState<Shelved>();
  const [some, setSome] = useState(first);
  const [error, setError] = useState<string>();
  const asked = useRef(false);
  const load = (after?: string): void => {
    if (asked.current) return;
    asked.current = true;
    setError(undefined);
    void ask("older", { of, ...(after !== undefined && { next: after }) }).then((told) => {
      asked.current = false;
      if ("error" in told) return setError(told.error);
      const { threads, total, next } = told.result;
      // (one that was written to between two answers can come twice)
      setIts((was) => ({ total, threads: [...(was?.threads ?? []), ...threads.filter((t) => !was?.threads.some((w) => w.thread === t.thread))], ...(next !== undefined && { next }) }));
    });
  };
  useEffect(() => { if (up && !its) load(); }, [up]);
  const shown = its?.threads.slice(0, some) ?? [];
  const left = its ? (its.next === undefined ? its.threads.length : Math.max(its.total, its.threads.length)) - shown.length : 0;
  return {
    shown, left, error, total: its?.total ?? 0,
    more: (): void => {
      // (after an answer that failed the same part is asked for again)
      const to = error === undefined ? some + MORE : some;
      setSome(to);
      if (!its) load();
      else if (its.next !== undefined && its.threads.length < to) load(its.next);
    },
    drop: (thread: ThreadId): void => setIts((was) => was?.threads.some((t) => t.thread === thread) ? { ...was, total: was.total - 1, threads: was.threads.filter((t) => t.thread !== thread) } : was),
  };
}

export interface FindProps {
  /** those of the list */
  rows: readonly Row[];
  /** the page knows of other computers, and they aren't looked through */
  others: boolean;
  open: ThreadId | undefined;
  ask: FindAsk;
  up: boolean;
  onClose: () => void;
}

export function Find({ rows, others, open, ask, up, onClose }: FindProps) {
  const field = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const went = useRef(false);
  const [typed, setTyped] = useState("");
  const [shelf, setShelf] = useState<"archived" | "hidden">();
  const [sought, setSought] = useState<Sought>();
  const [places, setPlaces] = useState(PLACES);
  const [failed, setFailed] = useState<string>();
  const older = useShelf(ask, up, "older", OLDER);
  const away = { archived: useShelf(ask, up, "archived", MORE), hidden: useShelf(ask, up, "hidden", MORE) };
  const words = tidy(typed);
  const now = new Date();

  useLayoutEffect(() => field.current?.focus(), []);
  useEffect(() => {
    setPlaces(PLACES);
    if (words.length < 2 || !up) return;
    let wanted = true;
    const timer = setTimeout(() => void look(ask, words, () => wanted, setSought, undefined, open), 150);
    return () => {
      wanted = false;
      clearTimeout(timer);
    };
  }, [words, up, open]);

  // As they stood when it was opened or typed: a list that comes anew must not put another one where Enter or a press goes.
  const [late, had] = useMemo(() => [lately(rows), titled(rows, words)], [words, rows.length === 0]);
  const its = sought?.words === words ? sought : undefined;
  const rest = its?.threads.filter((t) => !had.some((h) => h.thread === t.thread)) ?? [];
  const hasFiles = open !== undefined && its?.files !== undefined;
  const files = hasFiles ? its.files! : [];
  const none = its?.at === "done" && had.length + rest.length + files.length + its.said.length === 0;

  // Enter in the field is for the first of all.
  useLayoutEffect(() => {
    list.current?.querySelector("[data-first]")?.removeAttribute("data-first");
    list.current?.querySelector(".fd-row")?.setAttribute("data-first", "");
  });
  // What had the keyboard can be gone, as one that was taken out.
  useLayoutEffect(() => { if (document.activeElement === document.body) field.current?.focus(); });

  const stateOf = (t: Listed): RowState => rows.find((r) => r.thread === t.thread)?.state ?? "idle";
  const says = (t: { project: string; active: number }, more?: string): string => [t.project, more ?? when(t.active, now)].filter(Boolean).join(" · ");
  const row = (r: Row) => <Line key={r.thread} to={r.thread} agent={r.agent} state={r.state} says={says(r, r.state === "asks" ? "waits for you" : r.thread === open || r.state === "working" ? "now" : undefined)}><Hits of={nameOf(r)} words={words} /></Line>;
  const line = (t: Listed) => <Line key={t.thread} to={t.thread} agent={t.agent} state={stateOf(t)} says={says(t, t.away)}><Hits of={t.title || "New thread"} words={words} /></Line>;
  const more = (from: ReturnType<typeof useShelf>, what: string) => (
    <>
      {from.error !== undefined && <p class="fd-none" role="alert">{what} can’t be shown now. {from.error}</p>}
      {(from.left > 0 || from.error !== undefined) && <button type="button" class="fd-row" onClick={from.more}><span class="cut">{from.error !== undefined ? "Try again" : `Show ${Math.min(MORE, from.left)} more`}</span>{from.total > 0 && <span class="says">{from.total} in all</span>}</button>}
    </>
  );
  const takeOut = (t: Listed, from: "archived" | "hidden"): void => {
    setFailed(undefined);
    void ask("mark", { thread: t.thread, ...(from === "archived" ? { archived: false as const } : { hidden: false }) }, crypto.randomUUID()).then((told) => {
      if ("error" in told) setFailed(`“${t.title}” wasn’t taken out. ${told.error}`);
      else away[from].drop(t.thread);
    });
  };

  return (
    <Over
      class="fd"
      label="Find a thread or file"
      onClose={onClose}
      went={went}
      onKey={(e) => {
        // The first one is marked while the field has the keyboard: down goes on to the second.
        const [first, second] = list.current?.querySelectorAll<HTMLElement>(".fd-row") ?? [];
        if (e.key === "ArrowDown" && e.target === field.current) { e.preventDefault(); (second ?? first)?.focus(); }
        else step(e, ".fd-field, .fd-row");
        // Whoever types on while a row has the keyboard writes in the field.
        if (e.key.length === 1 && e.key !== " " && !e.ctrlKey && !e.metaKey && !e.altKey && e.target !== field.current) field.current?.focus();
      }}
    >
      <form onSubmit={(e) => { e.preventDefault(); list.current?.querySelector<HTMLElement>(".fd-row")?.click(); }}>
        <input class="fd-field" ref={field} type="text" autocomplete="off" spellcheck={false} maxLength={256} enterkeyhint="go" aria-label="Find a thread, a file, or words said in one" placeholder="Find a thread, a file, or words said in one" value={typed} onInput={(e) => { setTyped(e.currentTarget.value); setShelf(undefined); }} />
        <button type="button" class="link fd-close" onClick={onClose}>Close</button>
      </form>
      {/* (a link that was followed inside the page takes this away; one that opens another tab doesn't) */}
      <div class="fd-list" ref={list} onClick={(e) => { if (e.defaultPrevented) { went.current = true; onClose(); } }}>
        {failed !== undefined && <p class="fd-none" role="alert">{failed}</p>}
        {words !== "" ? (
          <>
            <StopLines words={words} />
            <Part title="Threads">{had.map(row)}{rest.map(line)}</Part>
            {hasFiles && (
              <Part title="Files">
                {files.map((path) => (
                  <Go key={`file:${path}`} class="fd-row" to={{ at: "changes", thread: open, file: path }}>
                    <Icon of="files" /><span class="cut"><Hits of={path} words={words} /></span><span class="says">File</span>
                  </Go>
                ))}
              </Part>
            )}
            <Part title="Said in">
              {its?.said.slice(0, places).map((s) => (
                <Line key={s.thread} to={s.thread} agent={s.agent} state={stateOf(s)} says={says(s, s.away)} text={<>{s.who === "person" && "You: "}<Hits of={s.text} words={words} /></>}>{s.title || "New thread"}</Line>
              ))}
            </Part>
            {its && its.said.length > places && <button type="button" class="fd-row" onClick={() => setPlaces(places + MORE)}><span class="cut">Show {Math.min(MORE, its.said.length - places)} more {its.said.length - places === 1 ? "place" : "places"}</span></button>}
            <p class="fd-none" role="status">
              {words.length < 2 ? "Type one more letter to look through what was said."
                : !up ? "Not connected. Only the threads in the list were looked through."
                : its?.at === "failed" ? `What was said can’t be looked through now. ${its.error}`
                : its?.at === "enough" ? "Only the first 100 places. Type more words to find it sooner."
                : none ? <>No thread {others && "on this computer "}is called that{hasFiles && ", no file matches"}, and nobody said it in one.<br /><small>Archived and hidden threads were looked through as well.</small></>
                : its?.at === "done" ? ""
                : "Looking through what was said…"}
              {/* (seen, and not read aloud with each part) */}
              {up && its?.at === "looks" && its.of > 0 && <span aria-hidden="true"> {its.looked} of {its.of} threads</span>}
            </p>
          </>
        ) : shelf ? (
          <Part title={shelf === "archived" ? NAMES.archived : "Hidden until they reply"} none={up && away[shelf].total === 0 && away[shelf].error === undefined ? "None any more." : undefined}>
            {away[shelf].shown.map((t) => <div key={t.thread} class="fd-away">{line(t)}<button type="button" class="link" aria-label={`Take “${t.title}” out again`} onClick={() => takeOut(t, shelf)}>Take it out again</button></div>)}
            {more(away[shelf], NAMES[shelf])}
          </Part>
        ) : (
          <>
            <Part title="Lately">{late.map(row)}</Part>
            {(older.shown.length > 0 || older.error !== undefined) && <Part title="Older">{older.shown.map(line)}{more(older, "Older threads")}</Part>}
            {[away.archived, away.hidden].some((a) => a.total > 0 || a.error !== undefined) && (
              <Part title="Put away">
                {(["archived", "hidden"] as const).map((of) => away[of].total === 0 ? <Fragment key={of}>{away[of].error !== undefined && more(away[of], NAMES[of])}</Fragment> : (
                  <button key={of} type="button" class="fd-row" onClick={() => { setShelf(of); field.current?.focus(); }}><Icon of={of === "archived" ? "box" : "unseen"} /><span class="cut">{of === "archived" ? "Archived threads" : "Hidden until they reply"}</span><span class="says">{away[of].total}</span></button>
                ))}
              </Part>
            )}
          </>
        )}
      </div>
      <div class="fd-foot" aria-hidden="true"><span><kbd>↑↓</kbd>choose</span><span><kbd>Enter</kbd>open</span><span><kbd>Esc</kbd>close</span></div>
    </Over>
  );
}

function Part({ title, none, children }: { title: string; none?: string | undefined; children: ComponentChildren }) {
  if (none === undefined && toChildArray(children).length === 0) return null;
  return <section aria-label={title}><h3>{title}</h3>{children}{none !== undefined && <p class="fd-none">{none}</p>}</section>;
}

function Line(props: { to: ThreadId; agent: string; state: RowState; says: string; text?: ComponentChildren; children: ComponentChildren }) {
  return (
    <Go class={props.text === undefined ? "fd-row" : "fd-row fd-said"} to={{ at: "thread", thread: props.to }}>
      <Logo agent={props.agent} />{props.state !== "idle" && <Glyph state={props.state} />}<span class="cut">{props.children}</span><span class="says">{props.says}</span>
      {props.text !== undefined && <p>{props.text}</p>}
    </Go>
  );
}

/** Text, never HTML, with what was looked for in colour. */
const Hits = ({ of, words }: { of: string; words: string }) => <>{bits(of, words).map((b, i) => (b.hit ? <em key={i}>{b.text}</em> : b.text))}</>;
