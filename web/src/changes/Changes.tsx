import type { JSX } from "preact";
import { useCallback, useEffect, useRef, useState } from "preact/hooks";
import { Go } from "../Go.tsx";
import type { Link } from "../link.ts";
import { DiffGap, DiffLine, useScrollable } from "../pieces/Cards.tsx";
import { Empty, Rows } from "../pieces/Empty.tsx";
import { Top } from "../Top.tsx";
import type { ThreadId } from "../wire.ts";
import {
  beginChanges,
  diffRowNumber,
  diffRowSign,
  extOfPath,
  failChanges,
  fileEntries,
  finishChanges,
  type ChangesState,
  type FileEntry,
} from "./changes.ts";
import "./changes.css";

export interface ChangesProps {
  /** It is the open thread: `ask("review", { thread })` answers for it. */
  thread: ThreadId;
  title: string;
  ask: Link["ask"];
  up: boolean;
  /** It becomes another one whenever its agent changed files: read them again then, and keep the reader's place. */
  mark: string;
}

const FILES_PAGE = 40;

function FileIcon(): JSX.Element {
  return (
    <svg class="ch-icon" width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true">
      <path d="M2.5 1.5h4.5l2.5 2.5v6.5h-7z" stroke="currentColor" stroke-width="1" stroke-linejoin="round" />
      <path d="M7 1.5v2.5h2.5" stroke="currentColor" stroke-width="1" stroke-linejoin="round" />
    </svg>
  );
}

function CloseIcon(): JSX.Element {
  return (
    <svg class="ch-close-icon" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M6 6l12 12M18 6L6 18" />
    </svg>
  );
}

function Counts(props: { added: number; removed: number }): JSX.Element {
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

function FileCard(props: { entry: FileEntry }): JSX.Element {
  const { entry } = props;
  const { ref: scrollRef, scrollable } = useScrollable();
  const lang = extOfPath(entry.path);
  const hasNote = entry.title !== "" && entry.title !== entry.path;

  return (
    <div class="ch-card" id={entry.id} role="group" aria-label={entry.path}>
      <header class="ch-card-head">
        <FileIcon />
        <h2 class="ch-card-title" tabIndex={-1}>{entry.path}</h2>
        <Counts added={entry.added} removed={entry.removed} />
      </header>
      {hasNote && (
        <p class="ch-card-why">
          <span class="ch-card-stop">{entry.title}</span>
          {entry.why !== "" && ` \u2014 ${entry.why}`}
        </p>
      )}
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
    </div>
  );
}

/** What a thread changed, read only. Refreshes when `mark` changes while keeping the reader's scroll place. */
export function Changes({ thread, title, ask, up, mark }: ChangesProps): JSX.Element {
  const [state, setState] = useState<ChangesState>(() => ({ thread, loading: true }));
  const [limit, setLimit] = useState(FILES_PAGE);
  const seq = useRef(0);
  const lastThread = useRef(thread);

  const load = useCallback((): void => {
    const id = seq.current + 1;
    seq.current = id;
    setState((prev) => beginChanges(prev, thread));
    void ask("review", { thread }).then((told) => {
      if (seq.current !== id) return;
      if ("error" in told) {
        setState((prev) => failChanges(prev, thread, told.error));
      } else {
        setState((prev) => finishChanges(prev, thread, told.result));
      }
    });
  }, [ask, thread]);

  useEffect(() => {
    if (lastThread.current !== thread) {
      lastThread.current = thread;
      setLimit(FILES_PAGE);
    }
    if (!up) return;
    load();
  }, [load, thread, up, mark]);

  const jumpTo = (id: string): void => {
    const section = document.getElementById(id);
    if (!section) return;
    section.scrollIntoView({ block: "start" });
    section.querySelector<HTMLElement>("h2")?.focus({ preventScroll: true });
  };

  const head = (
    <Top title="Changes" who={title !== "" ? title : undefined} back={{ at: "thread", thread }}>
      <Go class="ch-close" to={{ at: "thread", thread }}>
        <CloseIcon />
        <span class="ch-close-word">Close</span>
        <span class="ch-sr"> the changes, back to the thread</span>
      </Go>
    </Top>
  );

  const current = state.thread === thread ? state : { thread, loading: true };
  if (current.changes === undefined) {
    if (current.error !== undefined) {
      return (
        <>
          {head}
          <Empty title="The changes can’t be read right now">
            <p>mallee didn’t get an answer about the files. Nothing is lost, they are as the agent left them.</p>
            {current.error !== "" && <p class="ch-err-detail">{current.error}</p>}
            <p class="ch-empty-act">
              <button type="button" class="plain" onClick={load}>Try again</button>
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

  const { changes } = current;
  const entries = fileEntries(changes);
  if (entries.length === 0 && changes.files === 0) {
    return (
      <>
        {head}
        <Empty title="No changes yet">
          <p>No file has been changed in this thread yet. When it does, you see each line here.</p>
          <p class="ch-empty-act">
            <Go class="plain" to={{ at: "thread", thread }}>Back to the thread</Go>
          </p>
        </Empty>
      </>
    );
  }

  const visible = entries.slice(0, limit);
  const remaining = entries.length - visible.length;
  const fileCount = changes.files > 0 ? changes.files : entries.length;

  return (
    <>
      {head}
      <div class="ch-split">
        <div class="scroll" tabIndex={0} role="region" aria-label="Changed lines">
          <div class="ch-wide">
            {current.error !== undefined && (
              <div class="ch-band" role="status">
                <span>Could not refresh changes. Showing the previous list. </span>
                <button type="button" class="plain" onClick={load}>Try again</button>
              </div>
            )}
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
        <nav class="ch-files" aria-label="Changed files">
          <p class="ch-files-head">
            {`${fileCount} file${fileCount === 1 ? "" : "s"} \u00b7 `}
            <Counts added={changes.added} removed={changes.removed} />
          </p>
          <ul class="ch-files-list">
            {entries.map((entry, i) => (
              <li key={entry.id}>
                <button
                  type="button"
                  class="ch-file-btn"
                  onClick={() => {
                    if (i >= limit) setLimit(i + 1);
                    requestAnimationFrame(() => jumpTo(entry.id));
                  }}
                >
                  <FileIcon />
                  <span class="ch-file-label">
                    <span class="ch-file-base">{entry.base}</span>
                    {entry.dir !== "" && <span class="ch-file-dir">{entry.dir}</span>}
                  </span>
                  <Counts added={entry.added} removed={entry.removed} />
                </button>
              </li>
            ))}
          </ul>
        </nav>
      </div>
    </>
  );
}
