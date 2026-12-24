import type { JSX } from "preact";
import { memo } from "preact/compat";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { Go } from "../Go.tsx";
import { Icon } from "../Marks.tsx";
import { local } from "../store.ts";
import { Tip } from "../ui/Tip.tsx";
import type { Link } from "../link.ts";
import { DiffGap, DiffLine, extOf, FileIcon, useScrollable } from "../pieces/Cards.tsx";
import { Empty, Rows } from "../pieces/Empty.tsx";
import { Pictures, One, sideOf, type Side as PictureSide } from "./Pictures.tsx";
import { Top } from "../Top.tsx";
import type { Calls, Changes as ChangesData, DiffRow, ThreadId } from "../wire.ts";
import {
  diffRowNumber,
  diffRowSign,
  fileEntries,
  fileParts,
  across,
  between,
  byFile,
  changedWords,
  byFolder,
  fileList,
  hashOf,
  nextAt,
  sameFile,
  stepOf,
  TREE_FROM,
  treeRows,
  findingsNote,
  inPlace,
  isPicture,
  openFindings,
  scrollDelta,
  showNote,
  toldOf,
  applyOpenedFile,
  beginOpenedFile,
  type FileEntry,
  type FileListItem,
  type OpenedFileState,
  type Range,
} from "./changes.ts";
import "./changes.css";

export interface ChangesProps {
  /** It is the open thread: `ask("review", { thread })` answers for it. */
  thread: ThreadId;
  title: string;
  ask: Link["ask"];
  up: boolean;
  /** puts words at the end of the message being written to this thread; none: nothing can be written to it */
  onSay?: ((words: string) => void) | undefined;
  /** in the work pane, which has the head: the list of files drops down from the line that says where one is */
  pane?: true;
  /** It becomes another one whenever its agent changed files: read them again then, and keep the reader's place. */
  mark: string;
  /** A file opened from Find or a link: scrolled to in Changes if changed, else shown read-only here. */
  file?: string | undefined;
}

const FILES_PAGE = 40;
/** Two columns only where the changes have this much room. */
const TWO_FROM = 900;
const NONE: readonly FileEntry[] = [];

interface ScrollAnchor {
  id: string;
  offset: number;
}

function Counts(props: { added: number; removed: number; told?: string }): JSX.Element {
  if (props.added + props.removed === 0) return <span class="ch-told">{props.told}</span>;
  return (
    <span class="ch-counts">
      <span class="ch-addt">+{props.added}</span>
      {props.removed > 0 && (
        <>
          {" "}
          <span class="ch-delt">{"\u2212"}{props.removed}</span>
        </>
      )}
    </span>
  );
}

/** What is being written about: the file, or lines of it, under the last of which the field stands. */
interface About { at: string; lines?: { all: ReadonlySet<string>; last: string } }

/** A line's name in its file: a removed one has the number it had, any other the number it has. */
const lineKey = (row: DiffRow): string => `${row.kind === "del" ? "d" : "n"}${diffRowNumber(row)}`;

function Say({ at, onAdd, onClose }: { at: string; onAdd: (words: string) => void; onClose: () => void }): JSX.Element {
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => field.current?.focus(), []);
  return (
    <form class="ch-say" onSubmit={(e) => {
      e.preventDefault();
      const words = field.current?.value.trim();
      if (words) onAdd(`${at} ${words}`);
    }} onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); onClose(); } }}>
      <label>
        <span>{at}</span>
        <input ref={field} autocomplete="off" />
      </label>
      <button type="submit" class="plain">Add to your message</button>
      <Tip words="Close">
        <button type="button" class="sign ch-sign" onClick={onClose}><Icon of="close" /></button>
      </Tip>
    </form>
  );
}

/** One part's lines, in one column or as it was beside as it is, the words that changed marked in both. */
function PartLines({ rows, lang, two, about, said, form }: {
  rows: FileEntry["rows"];
  lang: string;
  two: boolean;
  /** lines being written about, and ones something was said of */
  about: About["lines"] | undefined;
  said: ReadonlySet<string>;
  form: JSX.Element | undefined;
}): JSX.Element {
  const beside = useMemo(() => across(rows), [rows]);
  const marks = useMemo(() => {
    const of = new Map<DiffRow, readonly Range[]>();
    for (const { left, right } of beside) {
      if (left?.kind !== "del" || right?.kind !== "add") continue;
      const [was, is] = changedWords(left.text, right.text);
      of.set(left, was);
      of.set(right, is);
    }
    return of;
  }, [beside]);
  const line = (row: DiffRow | undefined, key: number | string, side?: "old" | "new"): JSX.Element => {
    if (row === undefined) return <div key={key} class="mc-row ch-nothing" />;
    if (row.kind === "skip") return <DiffGap key={key} text={row.text} />;
    const n = side === undefined ? diffRowNumber(row) : row[side];
    const at = lineKey(row);
    const mark = about?.all.has(at) ? "ch-about" : said.has(at) ? "ch-said" : undefined;
    return <DiffLine key={key} at={at} mark={mark} sign={diffRowSign(row)} text={row.text} lang={lang} marks={marks.get(row)} {...(n !== undefined && { n })} />;
  };
  /** the field, where one of these is the line it stands under */
  const under = (...here: (DiffRow | undefined)[]): JSX.Element | false =>
    about !== undefined && here.some((row) => row !== undefined && row.kind !== "skip" && lineKey(row) === about.last) && <div key="say" class="ch-under">{form}</div>;
  if (!two) return <>{rows.flatMap((row, i) => [line(row, i), under(row)])}</>;
  return (
    <div class="ch-two">
      {beside.flatMap(({ left, right }, i) => (left?.kind === "skip" ? [<div key={i} class="ch-across">{line(left, "skip")}</div>] : [line(left, `l${i}`, "old"), line(right, `r${i}`, "new"), under(left, right)]))}
    </div>
  );
}

/** "since": it was looked at, and has changed after that. */
type Looked = "yes" | "no" | "since";

const lookedKey = (thread: ThreadId): string => `mallee.looked.${thread}`;

/** What this browser keeps of the files looked at: each one's path, and what it was then. */
function readLooked(thread: ThreadId): ReadonlyMap<string, string> {
  try {
    const kept: unknown = JSON.parse(local.get(lookedKey(thread)) ?? "{}");
    if (typeof kept !== "object" || kept === null) return new Map();
    return new Map(Object.entries(kept).filter((e): e is [string, string] => typeof e[1] === "string"));
  } catch {
    return new Map();
  }
}

const FileCard = memo(function FileCard(props: {
  /** the file's parts, one or more */
  parts: readonly FileEntry[];
  looked: Looked;
  folded: boolean;
  two: boolean;
  onFold: (path: string, folded: boolean) => void;
  onLook?: ((path: string, hash: string | undefined) => void) | undefined;
  /** words for the message being written; none: nothing can be written to this thread */
  onSay?: ((words: string) => void) | undefined;
  ask: Link["ask"];
  /** a changed picture's card alone has these two: no other is drawn again for them */
  thread?: ThreadId | undefined;
  mark?: string | undefined;
  picture?: PictureSide | undefined;
  readOnly?: true;
}): JSX.Element {
  const { parts, looked, folded } = props;
  const entry = parts[0]!;
  const { ref: scrollRef, scrollable } = useScrollable();
  const card = useRef<HTMLDivElement>(null);
  const [copied, setCopied] = useState(false);
  /** what is being said about: the file, or a line or lines of it */
  const [about, setAbout] = useState<About>();
  const [told, setTold] = useState(false);
  // ponytail: kept while the card stands; words taken out of the message again leave their sign
  const [said, setSaid] = useState<ReadonlySet<string>>(new Set());
  /** the line the pointer went down on, by its number */
  const from = useRef<HTMLElement | undefined>(undefined);
  const rowAt = (at: EventTarget | null): HTMLElement | undefined => (at instanceof Element ? at.closest<HTMLElement>(".mc-row[data-at]") ?? undefined : undefined);
  const say = (next: About): void => { setAbout(next); setTold(false); };
  const pointed = (a: HTMLElement, b: HTMLElement): void => {
    const all = [...card.current!.querySelectorAll<HTMLElement>(".mc-row[data-at]")];
    const span = all.slice(...[all.indexOf(a), all.indexOf(b)].sort((i, j) => i - j).map((i, end) => i + end));
    const numbers = [a, b].map((row) => Number(row.dataset["at"]!.slice(1))).sort((i, j) => i - j);
    const at = numbers[0] === numbers[1] ? `${numbers[0]}` : `${numbers[0]}-${numbers[1]}`;
    say({ at: `${entry.path}:${at}`, lines: { all: new Set(span.map((row) => row.dataset["at"]!)), last: span.at(-1)!.dataset["at"]! } });
  };
  const form = about !== undefined && props.onSay ? (
    <Say key={about.at} at={about.at} onClose={() => setAbout(undefined)} onAdd={(words) => {
      props.onSay?.(words);
      setSaid((was) => new Set([...was, ...(about.lines?.all ?? [])]));
      setAbout(undefined);
      setTold(true);
    }} />
  ) : undefined;
  const lang = extOf(entry.path);
  const added = parts.reduce((n, p) => n + p.added, 0);
  const removed = parts.reduce((n, p) => n + p.removed, 0);
  const open = parts.reduce((n, p) => n + (p.open ?? 0), 0);
  const lines = parts.some((p) => p.rows.length > 0);
  // (folded from far down it, its head stays in sight)
  const stay = (): void => void requestAnimationFrame(() => card.current?.scrollIntoView({ block: "nearest" }));

  return (
    <div class="ch-card" ref={card} id={entry.id} role="group" aria-label={entry.path} data-open={open || undefined}>
      <header class="ch-card-head">
        <Tip words={folded ? "Open" : "Fold"}>
          <button type="button" class="sign ch-sign" aria-expanded={!folded} onClick={() => { props.onFold(entry.path, !folded); stay(); }}>
            <Icon of="right" />
          </button>
        </Tip>
        <FileIcon />
        <h2 class="ch-card-title" tabIndex={-1}>
          {entry.dir !== "" && <span class="ch-path-dir">{entry.dir}/</span>}
          <span class="ch-path-base">{entry.base}</span>
        </h2>
        {open > 0 && <span class="ch-open">{open} finding{open === 1 ? "" : "s"}</span>}
        {props.onSay && (
          <Tip words="Add to your message">
            <button type="button" class="sign ch-sign ch-does ch-says-file" onClick={() => say({ at: entry.path })}>
              <Icon of="chat" />
            </button>
          </Tip>
        )}
        <Tip words={copied ? "Copied" : "Copy path"}>
          <button type="button" class="sign ch-sign ch-does" onClick={() => void navigator.clipboard.writeText(entry.path).then(() => setCopied(true), () => {})} onBlur={() => setCopied(false)}>
            <Icon of="copy" />
          </button>
        </Tip>
        <Counts added={added} removed={removed} told={props.readOnly ? "" : toldOf(parts)} />
        {props.onLook && (
          <Tip words="Looked at">
            <button type="button" class="sign ch-sign ch-look" aria-pressed={looked === "yes"} onClick={() => { props.onLook!(entry.path, looked === "yes" ? undefined : hashOf(parts)); stay(); }}>
              <Icon of={looked === "yes" ? "tick" : "ring"} />
            </button>
          </Tip>
        )}
      </header>
      {about !== undefined && about.lines === undefined && form}
      {looked === "since" && <p class="ch-card-why">Changed since you looked at it.</p>}
      {!folded && props.picture !== undefined && <One of={props.picture} words="File" path={entry.path} />}
      {!folded && props.picture === undefined && props.thread !== undefined && !entry.gone && <Pictures thread={props.thread} mark={props.mark ?? ""} ask={props.ask} path={entry.path} from={entry.from} blob={entry.blob} was={entry.was} deleted={entry.change === "deleted"} />}
      {!folded && props.picture === undefined && (props.thread === undefined || entry.gone) && (
        <>
          {!lines && <p class="ch-card-empty">{entry.gone ? "It is as it was before the changes." : parts.some((p) => p.cut) ? "Its lines aren’t shown here." : "No lines of it changed."}</p>}
          <div
            onPointerDown={(e) => { from.current = props.onSay && e.target instanceof Element && e.target.closest(".mc-num") ? rowAt(e.target) : undefined; }}
            onPointerUp={(e) => {
              const [a, b] = [from.current, rowAt(e.target)];
              from.current = undefined;
              if (a && b) pointed(a, b);
            }}
            class={props.onSay ? "ch-scroll ch-says" : "ch-scroll"}
            hidden={!lines}
            ref={scrollRef}
            tabIndex={scrollable ? 0 : undefined}
            role={scrollable ? "group" : undefined}
            aria-label={scrollable ? `Lines in ${entry.path}` : undefined}
          >
            <div class="ch-rows">
              {parts.map((part, at) => {
                const gap = at > 0 ? between(parts[at - 1]!.rows, part.rows) : undefined;
                return (
                  <div key={part.id} class="ch-part">
                    {gap !== undefined && <DiffGap text={`${gap} line${gap === 1 ? "" : "s"} without a change`} />}
                    {showNote(part) && (
                      <p class="ch-card-why">
                        <span class="ch-card-stop">{part.title}</span>
                        {part.why !== "" && ` \u2014 ${part.why}`}
                      </p>
                    )}
                    <PartLines rows={part.rows} lang={lang} two={props.two} about={about?.lines} said={said} form={form} />
                    {part.cut && part.rows.length > 0 && <p class="ch-card-cut">Not all of its lines are shown.</p>}
                  </div>
                );
              })}
            </div>
          </div>
        </>
      )}
      <p class="hidden" role="status">{told ? "Added to your message." : ""}</p>
    </div>
  );
});

/** What a thread changed, read only. Refreshes one request at a time when `mark` changes, keeping the reader's place. */
export const Changes = memo(function Changes({ thread, title, ask, up, mark, pane, file, onSay }: ChangesProps): JSX.Element {
  const [view, setView] = useState<{ thread: ThreadId; changes?: ChangesData; entries?: readonly FileEntry[]; error?: string }>({ thread });
  const [openedFile, setOpenedFile] = useState<OpenedFileState<Calls["file"]["result"], PictureSide>>();
  const [fileRetry, setFileRetry] = useState(0);
  const openedJumpedFor = useRef<string | undefined>(undefined);
  const [limit, setLimit] = useState(FILES_PAGE);
  /** the list of files, where it is folded away */
  const [folded, setListed] = useState(false);
  /** in the pane: the list is down over the files */
  const [down, setDown] = useState(false);
  const listed = pane ? down : folded;
  /** folders of the tree that were closed */
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  /** the files that were there as the thread's changes were opened: the tree is theirs, so that no row moves as more come */
  const opened = useRef<{ thread: ThreadId; paths: ReadonlySet<string> } | undefined>(undefined);
  const inFlight = useRef(false);
  /** Try again was pressed, and hasn't helped yet. */
  const pressed = useRef(false);
  const dirty = useRef(false);
  const gen = useRef(0);
  const upRef = useRef(up);
  const hasChangesRef = useRef(false);
  const splitRef = useRef<HTMLDivElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const anchor = useRef<ScrollAnchor | undefined>(undefined);
  upRef.current = up;

  const activeScroller = (): HTMLDivElement | null => {
    const inner = scrollRef.current;
    const outer = splitRef.current;
    if (inner && getComputedStyle(inner).overflowY !== "visible") return inner;
    return outer ?? inner;
  };

  const captureAnchor = (): void => {
    const scroller = activeScroller();
    anchor.current = undefined;
    if (!scroller) return;
    const top = scroller.getBoundingClientRect().top;
    // (who looks at the list sees no row move: what is new comes below it)
    const list = scroller.querySelector(".ch-files");
    if (list && list.getBoundingClientRect().bottom > top) return;
    // (one that begins in the upper half is being read; else the one that fills the view)
    const cards = [...scroller.querySelectorAll<HTMLElement>(".ch-card[id]")].map((card) => ({ id: card.id, ...card.getBoundingClientRect().toJSON() as DOMRect }));
    const held = cards.find((c) => c.top >= top && c.top < top + scroller.clientHeight / 2) ?? cards.find((c) => c.bottom > top);
    if (held) anchor.current = { id: held.id, offset: held.top - top };
  };

  const load = useCallback((): void => {
    if (inFlight.current) {
      dirty.current = true;
      return;
    }
    const currentGen = gen.current;
    inFlight.current = true;
    dirty.current = false;
    void ask("review", { thread }).then((told) => {
      if (gen.current !== currentGen) return;
      inFlight.current = false;
      if ("error" in told) {
        setView((prev) => ({
          thread,
          ...(prev.thread === thread && prev.changes !== undefined && { changes: prev.changes, entries: prev.entries ?? [] }),
          error: told.error,
        }));
      } else {
        if (hasChangesRef.current) captureAnchor();
        hasChangesRef.current = true;
        setView((prev) => ({ thread, changes: told.result, entries: inPlace(prev.thread === thread ? (prev.entries ?? []) : [], fileEntries(told.result)) }));
      }
      if (dirty.current && upRef.current) load();
    });
  }, [ask, thread]);

  useEffect(() => {
    gen.current += 1;
    inFlight.current = false;
    dirty.current = false;
    hasChangesRef.current = false;
    anchor.current = undefined;
    setView((prev) => (prev.thread === thread ? prev : { thread }));
    setLimit(FILES_PAGE);
    setReading(undefined);
    return () => {
      gen.current += 1;
      inFlight.current = false;
      dirty.current = false;
    };
  }, [thread]);

  useEffect(() => {
    if (!up) return;
    load();
  }, [load, up, mark]);

  const again = (): void => {
    pressed.current = true;
    load();
  };

  const current: typeof view = view.thread === thread ? view : { thread };
  const changes = current.changes;

  useLayoutEffect(() => {
    const saved = anchor.current;
    anchor.current = undefined;
    const scroller = activeScroller();
    if (!saved || !scroller) return;
    const el = document.getElementById(saved.id);
    if (!el) return;
    const top = scroller.getBoundingClientRect().top;
    const delta = scrollDelta(el.getBoundingClientRect().top, top, saved.offset);
    if (delta !== 0) scroller.scrollTop += delta;
  }, [view]);

  useLayoutEffect(() => {
    if (!pressed.current || current.error !== undefined) return;
    pressed.current = false;
    // (the button that had it is gone)
    if (document.activeElement === document.body) (scrollRef.current ?? document.querySelector<HTMLElement>(".main h1"))?.focus({ preventScroll: true });
  }, [view]);

  const entries = current.entries ?? NONE;
  const files = useMemo(() => fileList(entries), [entries]);
  const cards = useMemo(() => byFile(entries), [entries]);

  const [wraps, setWraps] = useState(() => local.get("mallee.wrap") === "on");
  const [two, setTwo] = useState(() => local.get("mallee.two") === "on");
  const [wide, setWide] = useState(false);
  /** the file at the top of what is read */
  const [reading, setReading] = useState<string>();
  const readingNow = (): void => {
    const scroller = activeScroller();
    if (!scroller) return;
    const under = scroller.getBoundingClientRect().top + (scroller.querySelector<HTMLElement>(".ch-stays")?.offsetHeight ?? 0) + 60;
    const cards = [...scroller.querySelectorAll<HTMLElement>(".ch-card")];
    const at = cards.findLast((card) => card.getBoundingClientRect().top <= under) ?? cards[0];
    setReading(at?.getAttribute("aria-label") ?? undefined);
  };
  useEffect(() => {
    // (either of the two may be the one that scrolls, and a scroll isn't heard further up)
    const moved = (e: Event): void => { if (e.target === scrollRef.current || e.target === splitRef.current) readingNow(); };
    addEventListener("scroll", moved, true);
    return () => removeEventListener("scroll", moved, true);
  }, []);
  useEffect(() => {
    // (the whole of the changes, a list beside the lines counted in)
    const all = splitRef.current;
    if (!all) return;
    const watch = new ResizeObserver(() => setWide(all.clientWidth >= TWO_FROM));
    watch.observe(all);
    return () => watch.disconnect();
  }, [view]);
  const set = (name: string, on: boolean, keep: (on: boolean) => void): void => {
    local.set(name, on ? "on" : "off");
    keep(on);
  };

  // (one and the same for as long as the page stands, so that no card is drawn again for it)
  const sayNow = useRef(onSay);
  sayNow.current = onSay;
  const said = useCallback((words: string) => sayNow.current?.(words), []);

  const [looks, setLooks] = useState(() => ({ thread, of: readLooked(thread) }));
  /** folded or opened by hand; else a file that was looked at is folded */
  const [folds, setFolds] = useState<ReadonlyMap<string, boolean>>(new Map());
  if (looks.thread !== thread) {
    setLooks({ thread, of: readLooked(thread) });
    setFolds(new Map());
  }
  const onFold = useCallback((path: string, folded: boolean) => setFolds((was) => new Map(was).set(path, folded)), []);
  const onLook = useCallback((path: string, hash: string | undefined) => {
    setFolds((was) => { const now = new Map(was); now.delete(path); return now; });
    setLooks((was) => {
      const of = new Map(was.of);
      if (hash === undefined) of.delete(path);
      else of.set(path, hash);
      local.set(lookedKey(was.thread), JSON.stringify(Object.fromEntries(of)));
      return { thread: was.thread, of };
    });
  }, []);
  if (current.changes !== undefined && opened.current?.thread !== thread) opened.current = { thread, paths: new Set(files.map((f) => f.path)) };
  const first = opened.current?.thread === thread ? opened.current.paths : undefined;
  const tree = first !== undefined && first.size >= TREE_FROM;

  // the terminal review's keys, wherever the keyboard is but in a field
  const key = useRef("");
  useEffect(() => {
    const press = (e: KeyboardEvent): void => {
      const scroller = activeScroller();
      if (!scroller || e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || e.key === "Shift" || document.querySelector("dialog[open]")
        || (e.target instanceof Element && e.target.closest("textarea, select, input, [contenteditable]"))) return;
      // c on a file's head: something about the file, for the message
      const head = e.key === "c" && e.target instanceof Element ? e.target.closest(".ch-card-head") : null;
      const note = head?.querySelector<HTMLButtonElement>(".ch-says-file");
      if (note) {
        e.preventDefault();
        note.click();
        return;
      }
      const step = stepOf(key.current, e.key);
      key.current = e.key;
      if (!step) return;
      const at = [...scroller.querySelectorAll<HTMLElement>(step.to === "file" ? ".ch-card" : step.to === "finding" ? ".ch-card[data-open]" : ".mc-add, .mc-del")]
        // (of a change, its first line)
        // (in two columns, the line over it is two back)
        .filter((el) => step.to !== "change" || !(el.closest(".ch-two") ? el.previousElementSibling?.previousElementSibling : el.previousElementSibling)?.matches(".mc-add, .mc-del"));
      // (under what stays at the top, and for a change a little more, so that what stands over it is seen)
      const under = (scroller.querySelector<HTMLElement>(".ch-stays")?.offsetHeight ?? 0) + (step.to === "change" ? 60 : 0);
      const top = scroller.getBoundingClientRect().top + under;
      const i = nextAt(at.map((el) => el.getBoundingClientRect().top), top, step.way);
      if (i === undefined) return;
      e.preventDefault();
      scroller.scrollTop += at[i]!.getBoundingClientRect().top - top;
    };
    addEventListener("keydown", press);
    return () => removeEventListener("keydown", press);
  }, []);

  const jumpTo = (id: string): void => {
    const card = document.getElementById(id);
    if (!card) return;
    card.scrollIntoView({ block: "start" });
    card.querySelector<HTMLElement>("h2")?.focus({ preventScroll: true });
  };

  const matchedIdx = file !== undefined ? cards.findIndex((parts) => sameFile(file, parts[0]!.path)) : -1;
  const matchedCardId = matchedIdx >= 0 ? cards[matchedIdx]![0]!.id : undefined;
  const matchedPath = matchedIdx >= 0 ? cards[matchedIdx]![0]!.path : undefined;
  const jumpedFor = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (file === undefined) { jumpedFor.current = undefined; return; }
    if (matchedCardId === undefined || matchedPath === undefined) return;
    if (matchedIdx >= limit) setLimit(matchedIdx + 1);
    const key = `${thread}:${file}`;
    if (jumpedFor.current === key) return;
    jumpedFor.current = key;
    setFolds((was) => (was.get(matchedPath) === false ? was : new Map(was).set(matchedPath, false)));
    requestAnimationFrame(() => jumpTo(matchedCardId));
  }, [thread, file, matchedIdx, matchedCardId, matchedPath, limit]);

  const reviewReady = changes !== undefined || current.error !== undefined;
  useEffect(() => {
    if (file === undefined || !reviewReady || matchedIdx >= 0) {
      openedJumpedFor.current = undefined;
      setOpenedFile(undefined);
      return;
    }
    if (!up) return;
    let on = true;
    setOpenedFile((prev) => beginOpenedFile(prev, thread, file).state);
    void ask("file", { thread, path: file }).then(async (told) => {
      if (!on) return;
      if ("error" in told) {
        setOpenedFile((prev) => applyOpenedFile(prev, thread, file, { error: told.error }).state);
        return;
      }
      const pic = told.result.picture ? await sideOf(told.result.picture) : undefined;
      if (!on) return;
      setOpenedFile((prev) => applyOpenedFile(prev, thread, file, { result: told.result, ...(pic !== undefined && { picture: pic }) }).state);
      const key = `${thread}:${file}`;
      if (openedJumpedFor.current !== key) {
        openedJumpedFor.current = key;
        requestAnimationFrame(() => jumpTo("ch-file-open"));
      }
    });
    return () => { on = false; };
  }, [ask, thread, file, reviewReady, matchedIdx >= 0, up, fileRetry, mark]);

  const fileRow = (file: FileListItem, depth?: number): JSX.Element => (
    <li key={file.path} style={depth === undefined ? undefined : { paddingLeft: `${depth * 16}px` }}>
      <button
        type="button"
        class="ch-file-btn"
        aria-current={file.path === marked ? "true" : undefined}
        onClick={() => {
          setDown(false);
          setListed(false);
          const idx = cards.findIndex((parts) => parts[0]!.id === file.id);
          if (idx >= limit) setLimit(idx + 1);
          requestAnimationFrame(() => jumpTo(file.id));
        }}
      >
        <FileIcon />
        <span class="ch-file-label">
          <span class="ch-file-base">{file.base}</span>{" "}
          {file.dir !== "" && <span class="hidden">{file.dir}</span>}
        </span>{" "}
        <Counts added={file.added} removed={file.removed} told={file.told} />
      </button>
    </li>
  );

  const head = !pane && (
    <Top title="Changes" who={title !== "" ? title : undefined} back={{ at: "thread", thread }}>
      <button type="button" class="b ch-fold" aria-pressed={listed} onClick={() => setListed(!listed)}>Files</button>
      <Tip words="Close" side="bottom">
        <Go class="sign ch-close" to={{ at: "thread", thread }} label="Close the changes, back to the thread"><Icon of="close" /></Go>
      </Tip>
    </Top>
  );

  if (changes === undefined && !(file !== undefined && current.error !== undefined)) {
    if (current.error !== undefined) {
      return (
        <>
          {head}
          <Empty title="The changes can’t be read right now">
            <p>{current.error || "mallee didn’t get an answer about the files."}</p>
            <p class="ch-err-detail">The files are as the agent left them.</p>
            <p class="ch-empty-act">
              <button type="button" class="plain" onClick={again}>Try again</button>
            </p>
          </Empty>
        </>
      );
    }
    return (
      <>
        {head}
        <div class="scroll" aria-busy="true">
          <div class="ch-wide">
            <Rows count={6} label="The changes are loading" />
          </div>
        </div>
      </>
    );
  }

  const note = changes ? findingsNote(openFindings(changes)) : "";
  const findingsLine = note !== "" ? <p class="ch-findings">{note}</p> : undefined;

  if (file !== undefined && reviewReady && matchedIdx < 0) {
    const shown = openedFile?.thread === thread && openedFile.path === file ? openedFile : undefined;
    const parts = fileParts(file);
    const back = entries.length > 0 ? <Go class="plain" to={{ at: "changes", thread }}>Back to changes</Go> : <Go class="plain" to={{ at: "thread", thread }}>Back to the thread</Go>;
    return (
      <>
        {head}
        <div class="scroll" ref={scrollRef} tabIndex={0} role="region" aria-label={file}>
          <div class={wraps ? "ch-wide ch-wrap" : "ch-wide"}>
            <div class={pane ? "ch-bar ch-stays" : "ch-bar"}>
              <span>{back}</span>
              <Tip words="Wrap long lines">
                <button type="button" class="sign ch-sign" aria-pressed={wraps} onClick={() => set("mallee.wrap", !wraps, setWraps)}><Icon of="wrap" /></button>
              </Tip>
            </div>
            {shown?.error !== undefined ? (
              <Empty title="This file can’t be shown here">
                <p>{shown.error}</p>
                <p class="ch-empty-act">
                  <button type="button" class="plain" onClick={() => setFileRetry((n) => n + 1)}>Try again</button>{" "}
                  {back}
                </p>
              </Empty>
            ) : shown?.result === undefined ? (
              <Rows count={6} label={`Loading ${file}`} />
            ) : (
              <FileCard
                parts={[{ id: "ch-file-open", path: shown.result.file, base: parts.base, dir: parts.dir, added: 0, removed: 0, title: "", why: "", rows: shown.result.rows, cut: shown.result.cut }]}
                looked="no"
                folded={folds.get(shown.result.file) ?? false}
                two={false}
                onFold={onFold}
                onSay={onSay && said}
                ask={ask}
                picture={shown.picture}
                readOnly
              />
            )}
          </div>
        </div>
      </>
    );
  }

  if (changes === undefined || (entries.length === 0 && changes.files === 0)) {
    return (
      <>
        {head}
        <Empty title="No changes to show">
          <p>Nothing to show: no changes that aren’t committed.</p>
          <p class="ch-empty-act">
            <Go class="plain" to={{ at: "thread", thread }}>Back to the thread</Go>
          </p>
        </Empty>
        <div role="status">{findingsLine}</div>
      </>
    );
  }

  const there = cards.filter((parts) => !parts[0]!.gone);
  const lookedAt = there.filter((parts) => looks.of.get(parts[0]!.path) === hashOf(parts)).length;
  const marked = reading ?? cards[0]?.[0]?.path;
  const visible = cards.slice(0, limit);
  const remaining = cards.length - visible.length;
  const fileCount = changes.files > 0 ? changes.files : files.filter((f) => entries.some((e) => e.path === f.path && !e.gone)).length;

  const list = (
    <nav class="ch-files" aria-label="Changed files">
      <p class="ch-files-head">
        {fileCount === 0 ? "No changes any more" : <>{`${fileCount} file${fileCount === 1 ? "" : "s"}`}{changes.added + changes.removed > 0 && <>{" \u00b7 "}<Counts added={changes.added} removed={changes.removed} /></>}</>}
      </p>
      <ul class="ch-files-list">
        {tree && treeRows(files.filter((f) => first.has(f.path)), closed).map((row) => ("file" in row ? fileRow(row.file, row.depth) : (
          <li key={`${row.path}/`}>
            <button type="button" class="ch-file-btn ch-dir" aria-expanded={row.open} style={{ marginLeft: `${row.depth * 16}px` }}
              onClick={() => setClosed((was) => { const now = new Set(was); if (!now.delete(row.path)) now.add(row.path); return now; })}>
              <span aria-hidden="true">{row.open ? "▾" : "▸"}</span> {row.folder}/
            </button>
          </li>
        )))}
        {byFolder(tree ? files.filter((f) => !first.has(f.path)) : files).flatMap(([dir, its], run) => [
          dir !== "" && <li key={`${run} ${dir}/`} class="ch-folder" aria-hidden="true">{dir}/</li>,
          ...its.map((file) => fileRow(file)),
        ])}
      </ul>
    </nav>
  );
  const lookedLine = `${lookedAt} of ${there.length} looked at`;

  return (
    <>
      {head}
      <div class="ch-split" data-files={listed || undefined} ref={splitRef}>
        {!pane && list}
        <div class="scroll" ref={scrollRef} tabIndex={0} role="region" aria-label="Changed lines">
          <div class={wraps ? "ch-wide ch-wrap" : "ch-wide"}>
            <div class={pane ? "ch-bar ch-stays" : "ch-bar"} onKeyDown={(e) => { if (down && e.key === "Escape") { e.preventDefault(); setDown(false); } }}>
              {pane ? (
                <button type="button" class="ch-where" aria-expanded={down} onClick={() => setDown(!down)}>
                  <span>{lookedLine}</span>
                  <strong>{files.find((f) => f.path === marked)?.base}</strong>
                  <Icon of="right" />
                </button>
              ) : <span>{lookedLine}</span>}
              {/* (it comes once the width is known: what is after it stands where it stood) */}
              {wide && (
                <Tip words="Two columns">
                  <button type="button" class="sign ch-sign" aria-pressed={two} onClick={() => set("mallee.two", !two, setTwo)}><Icon of="columns" /></button>
                </Tip>
              )}
              <Tip words="Wrap long lines">
                <button type="button" class="sign ch-sign" aria-pressed={wraps} onClick={() => set("mallee.wrap", !wraps, setWraps)}><Icon of="wrap" /></button>
              </Tip>
              {pane && down && list}
            </div>
            {visible.map((parts) => {
              const { path } = parts[0]!;
              const was = looks.of.get(path);
              const looked: Looked = was === undefined ? "no" : was === hashOf(parts) ? "yes" : "since";
              return <FileCard key={path} parts={parts} looked={looked} folded={folds.get(path) ?? looked === "yes"} two={two && wide} onFold={onFold} onLook={onLook} onSay={onSay && said} ask={ask} {...(isPicture(path) && { thread, mark })} />;
            })}
            {remaining > 0 && (
              <p class="ch-more">
                <button
                  type="button"
                  class="plain"
                  onClick={() => setLimit((n) => n + FILES_PAGE)}
                >
                  {`Show ${Math.min(remaining, FILES_PAGE)} more file${Math.min(remaining, FILES_PAGE) === 1 ? "" : "s"}`}
                </button>
              </p>
            )}
            {changes.cut && !entries.some((e) => e.cut) && (
              <p class="ch-note">More lines were left out to keep this page quick.</p>
            )}
          </div>
        </div>
      </div>
      {/* (at the lower edge: in sight wherever somebody reads, and nothing above it moves) */}
      <div role="status">
        {findingsLine}
        {current.error !== undefined && (
          <div class="ch-band">
            <span>Could not refresh changes. Showing the previous list. </span>
            <button type="button" class="plain" onClick={again}>Try again</button>
          </div>
        )}
      </div>
    </>
  );
});
