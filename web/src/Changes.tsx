import type { JSX } from "preact";
import { useState } from "preact/hooks";
import {
  diffRowNumber,
  extOfPath,
  fileEntries,
  locationNote,
  type ChangesState,
  type FileEntry,
} from "./changes.ts";
import { Go } from "./Go.tsx";
import { Icon } from "./Marks.tsx";
import { tokens, type Token } from "./pieces/code.ts";
import { Empty, Rows } from "./pieces/Empty.tsx";
import type { AgentName, ThreadId } from "./wire.ts";
import "./changes.css";

const FILES_PAGE = 40;

const tokenClass = (token: Token): string | undefined => {
  switch (token) {
    case "keyword":
      return "ch-kw";
    case "string":
      return "ch-str";
    case "call":
      return "ch-call";
    case "comment":
      return "ch-cmt";
    case "plain":
      return undefined;
  }
};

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
  const lang = extOfPath(entry.path);
  const hasNote = entry.title !== "" && entry.title !== entry.path;

  return (
    <section class="ch-card" id={entry.id} aria-label={entry.path}>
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
      <div class="ch-scroll" tabIndex={0} role="group" aria-label={`Lines in ${entry.path}`}>
        <div class="ch-rows">
          {entry.rows.map((row, i) => {
            if (row.kind === "skip") {
              return (
                <div key={i} class="ch-row ch-skip">
                  <span class="ch-num" aria-hidden="true" />
                  <span class="ch-sign" aria-hidden="true">{"\u22ee"}</span>
                  <span class="ch-skip-text">{row.text}</span>
                </div>
              );
            }
            const added = row.kind === "add";
            const removed = row.kind === "del";
            const n = diffRowNumber(row);
            const sign = added ? "+" : removed ? "\u2212" : "";
            const rowClass = added ? "ch-row ch-add" : removed ? "ch-row ch-del" : "ch-row";
            const signClass = added ? "ch-sign ch-addt" : removed ? "ch-sign ch-delt" : "ch-sign";
            const expanded = row.text.replaceAll("\t", "    ");
            return (
              <div key={i} class={rowClass}>
                <span class="ch-num" aria-hidden="true">{n === undefined ? "" : String(n)}</span>
                <span class={signClass} aria-hidden="true">{sign}</span>
                {added && <span class="ch-sr">Added: </span>}
                {removed && <span class="ch-sr">Removed: </span>}
                <span class="ch-code">
                  {tokens(expanded, lang).map((part, j) => (
                    <span key={j} class={tokenClass(part.token)}>{part.text}</span>
                  ))}
                </span>
              </div>
            );
          })}
        </div>
      </div>
    </section>
  );
}

/** Read-only diff view of the files changed in a thread's checkout. */
export function ChangesView(props: {
  thread: ThreadId;
  title: string;
  agent?: AgentName;
  project?: string;
  ownCopy?: boolean;
  state: ChangesState;
  onRetry: () => void;
}): JSX.Element {
  const [limit, setLimit] = useState(FILES_PAGE);
  const { thread, title, agent, project, ownCopy, state, onRetry } = props;

  const jumpTo = (id: string): void => {
    const section = document.getElementById(id);
    if (!section) return;
    section.scrollIntoView({ block: "start" });
    section.querySelector<HTMLElement>("h2")?.focus({ preventScroll: true });
  };

  const header = (
    <header class="top ch-top">
      <Go class="back" to={{ at: "thread", thread }} label="Back to the thread">
        <Icon of="back" />
      </Go>
      <span class="ch-head-text">
        <h1 tabIndex={-1}>Changes</h1>
        {title !== "" && (
          <span class="count ch-head-sub">
            <span class="ch-dot" aria-hidden="true">{"\u00b7 "}</span>
            {title}
          </span>
        )}
      </span>
      <span class="space" />
      <Go class="ch-close" to={{ at: "thread", thread }}>
        <CloseIcon />
        <span class="ch-close-word">Close</span>
        <span class="ch-sr"> the changes, back to the thread</span>
      </Go>
    </header>
  );

  if (state.at === "loading") {
    return (
      <>
        {header}
        <div class="scroll" aria-busy="true">
          <div class="ch-wide">
            <Rows count={6} label="The changes are loading" />
          </div>
        </div>
      </>
    );
  }

  if (state.at === "error") {
    return (
      <>
        {header}
        <Empty title="The changes can’t be read right now">
          <p>mallee didn’t get an answer about the files. Nothing is lost, they are as the agent left them.</p>
          {state.error !== "" && <p class="ch-err-detail">{state.error}</p>}
          <p class="ch-empty-act">
            <button type="button" class="plain" onClick={onRetry}>Try again</button>
          </p>
        </Empty>
      </>
    );
  }

  const { changes } = state;
  const entries = fileEntries(changes);
  if (entries.length === 0 && changes.files === 0) {
    const who = agent ? `${agent} hasn\u2019t changed any file in this thread.` : "No file has been changed in this thread yet.";
    return (
      <>
        {header}
        <Empty title="No changes yet">
          <p>{who} When it does, you see each line here.</p>
          <p class="ch-empty-act">
            <Go class="plain" to={{ at: "thread", thread }}>Back to the thread</Go>
          </p>
        </Empty>
      </>
    );
  }

  const visible = entries.slice(0, limit);
  const remaining = entries.length - visible.length;
  const note = locationNote(project, agent, ownCopy);
  const fileCount = changes.files > 0 ? changes.files : entries.length;

  return (
    <>
      {header}
      <div class="ch-split">
        <div class="scroll" tabIndex={0} role="region" aria-label="Changed lines">
          <div class="ch-wide">
            {note !== undefined && <p class="ch-note">{note}</p>}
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
