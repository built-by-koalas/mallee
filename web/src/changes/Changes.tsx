import type { JSX } from "preact";
import { memo } from "preact/compat";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { Go } from "../Go.tsx";
import type { Link } from "../link.ts";
import { DiffGap, DiffLine, extOf, FileIcon, useScrollable } from "../pieces/Cards.tsx";
import { Empty, Rows } from "../pieces/Empty.tsx";
import { Top } from "../Top.tsx";
import type { Changes as ChangesData, ThreadId } from "../wire.ts";
import {
  diffRowNumber,
  diffRowSign,
  fileEntries,
  byFolder,
  fileList,
  nextAt,
  stepOf,
  TREE_FROM,
  treeRows,
  findingsNote,
  inPlace,
  openFindings,
  scrollDelta,
  showNote,
  toldOf,
  type FileEntry,
  type FileListItem,
} from "./changes.ts";
import "./changes.css";

export interface ChangesProps {
  /** It is the open thread: `ask("review", { thread })` answers for it. */
  thread: ThreadId;
  title: string;
  ask: Link["ask"];
  up: boolean;
  /** in the work pane, which has the head: whether the list of files is asked for */
  files?: boolean;
  /** It becomes another one whenever its agent changed files: read them again then, and keep the reader's place. */
  mark: string;
}

const FILES_PAGE = 40;
const NONE: readonly FileEntry[] = [];

interface ScrollAnchor {
  id: string;
  offset: number;
}

function CloseIcon(): JSX.Element {
  return (
    <svg class="ch-close-icon" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M6 6l12 12M18 6L6 18" />
    </svg>
  );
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

const FileCard = memo(function FileCard(props: { entry: FileEntry }): JSX.Element {
  const { entry } = props;
  const { ref: scrollRef, scrollable } = useScrollable();
  const lang = extOf(entry.path);
  const hasNote = showNote(entry);

  return (
    <div class="ch-card" id={entry.id} role="group" aria-label={entry.path} data-open={entry.open}>
      <header class="ch-card-head">
        <FileIcon />
        <h2 class="ch-card-title" tabIndex={-1}>{entry.path}</h2>
        {entry.open !== undefined && <span class="ch-open">{entry.open} finding{entry.open === 1 ? "" : "s"}</span>}
        <Counts added={entry.added} removed={entry.removed} told={toldOf([entry])} />
      </header>
      {hasNote && (
        <p class="ch-card-why">
          <span class="ch-card-stop">{entry.title}</span>
          {entry.why !== "" && ` \u2014 ${entry.why}`}
        </p>
      )}
      {entry.rows.length === 0 ? (
        <p class="ch-card-empty">{entry.gone ? "It is as it was before the changes." : entry.cut ? "Its lines aren’t shown here." : "No lines of it changed."}</p>
      ) : (
        <div
          class="ch-scroll"
          ref={scrollRef}
          tabIndex={scrollable ? 0 : undefined}
          role={scrollable ? "group" : undefined}
          aria-label={scrollable ? `Lines in ${entry.path}` : undefined}
        >
          <div class="ch-rows">
            {entry.rows.map((row, i) => {
              if (row.kind === "skip") {
                return <DiffGap key={i} text={row.text} />;
              }
              const n = diffRowNumber(row);
              return (
                <DiffLine
                  key={i}
                  sign={diffRowSign(row)}
                  text={row.text}
                  lang={lang}
                  {...(n !== undefined && { n })}
                />
              );
            })}
          </div>
        </div>
      )}
      {entry.cut && entry.rows.length > 0 && <p class="ch-card-cut">Not all of its lines are shown.</p>}
    </div>
  );
});

/** What a thread changed, read only. Refreshes one request at a time when `mark` changes, keeping the reader's place. */
export const Changes = memo(function Changes({ thread, title, ask, up, mark, files: shown }: ChangesProps): JSX.Element {
  const [view, setView] = useState<{ thread: ThreadId; changes?: ChangesData; entries?: readonly FileEntry[]; error?: string }>({ thread });
  const [limit, setLimit] = useState(FILES_PAGE);
  /** the list of files, where it is folded away */
  const [folded, setListed] = useState(false);
  const listed = shown ?? folded;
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
      const step = stepOf(key.current, e.key);
      key.current = e.key;
      if (!step) return;
      const at = [...scroller.querySelectorAll<HTMLElement>(step.to === "file" ? ".ch-card" : step.to === "finding" ? ".ch-card[data-open]" : ".mc-add, .mc-del")]
        // (of a change, its first line)
        .filter((el) => step.to !== "change" || !el.previousElementSibling?.matches(".mc-add, .mc-del"));
      // (a little under the upper edge, so that what stands over a change is seen)
      const under = step.to === "change" ? 60 : 0;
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

  const fileRow = (file: FileListItem, depth?: number): JSX.Element => (
    <li key={file.path} style={depth === undefined ? undefined : { paddingLeft: `${depth * 14}px` }}>
      <button
        type="button"
        class="ch-file-btn"
        onClick={() => {
          const idx = entries.findIndex((e) => e.id === file.id);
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

  const head = shown === undefined && (
    <Top title="Changes" who={title !== "" ? title : undefined} back={{ at: "thread", thread }}>
      <button type="button" class="b ch-fold" aria-pressed={listed} onClick={() => setListed(!listed)}>Files</button>
      <Go class="ch-close" to={{ at: "thread", thread }}>
        <CloseIcon />
        <span class="ch-close-word">Close</span>
        <span class="hidden"> the changes, back to the thread</span>
      </Go>
    </Top>
  );

  if (changes === undefined) {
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

  const note = findingsNote(openFindings(changes));
  const findingsLine = note !== "" ? <p class="ch-findings">{note}</p> : undefined;

  if (entries.length === 0 && changes.files === 0) {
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

  const visible = entries.slice(0, limit);
  const remaining = entries.length - visible.length;
  const fileCount = changes.files > 0 ? changes.files : files.filter((f) => entries.some((e) => e.path === f.path && !e.gone)).length;

  return (
    <>
      {head}
      <div class="ch-split" data-files={listed || undefined} ref={splitRef}>
        <nav class="ch-files" aria-label="Changed files">
          <p class="ch-files-head">
            {fileCount === 0 ? "No changes any more" : <>{`${fileCount} file${fileCount === 1 ? "" : "s"} \u00b7 `}<Counts added={changes.added} removed={changes.removed} /></>}
          </p>
          <ul class="ch-files-list">
            {tree && treeRows(files.filter((f) => first.has(f.path)), closed).map((row) => ("file" in row ? fileRow(row.file, row.depth) : (
              <li key={`${row.path}/`}>
                <button type="button" class="ch-file-btn ch-dir" aria-expanded={row.open} style={{ paddingLeft: `${14 + row.depth * 14}px` }}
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
        <div class="scroll" ref={scrollRef} tabIndex={0} role="region" aria-label="Changed lines">
          <div class="ch-wide">
            {visible.map((entry) => (
              <FileCard key={entry.id} entry={entry} />
            ))}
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
            {changes.cut && (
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
