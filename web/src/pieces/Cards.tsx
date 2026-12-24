import { createContext } from "preact";
import type { JSX } from "preact";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, useContext } from "preact/hooks";
import type { Turn } from "../wire.ts";
import { tokens, type Token } from "./code.ts";
import { patchRows, totals, splitLines } from "./patch.ts";
import { stateOf } from "../talk/state.ts";
import { State } from "../talk/Tool.tsx";
import { results } from "../talk/results.ts";
import { folded } from "../talk/trace.ts";
import { ansiLines, plain, type Run } from "./ansi.ts";
import { Copy } from "../Unsaid.tsx";
import "./cards.css";

const DIFF_PREVIEW = 24;
const TERM_PREVIEW = 8;

export const extOf = (path: string): string => {
  const base = path.split("/").at(-1) ?? path;
  const dot = base.lastIndexOf(".");
  return dot >= 0 ? base.slice(dot + 1).toLowerCase() : "";
};

const tokenClass = (token: Token): string | undefined => {
  switch (token) {
    case "keyword":
      return "mc-kw";
    case "string":
      return "mc-str";
    case "call":
      return "mc-call";
    case "comment":
      return "mc-cmt";
    case "plain":
      return undefined;
  }
};

export function FileIcon(): JSX.Element {
  return (
    <svg class="mc-icon" width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true">
      <path
        d="M2.5 1.5h4.5l2.5 2.5v6.5h-7z"
        stroke="currentColor"
        stroke-width="1"
        stroke-linejoin="round"
      />
      <path d="M7 1.5v2.5h2.5" stroke="currentColor" stroke-width="1" stroke-linejoin="round" />
    </svg>
  );
}

function TermIcon(): JSX.Element {
  return (
    <svg class="mc-icon" width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true">
      <rect x="1" y="2" width="10" height="8" rx="1.5" stroke="currentColor" stroke-width="1" />
      <path d="M3.25 4.5 5 6l-1.75 1.5M6.25 7.5h2.25" stroke="currentColor" stroke-width="1" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
  );
}

/** Makes a scroll box a Tab stop only when its lines actually overflow horizontally. */
export function useScrollable(): { ref: (node: HTMLDivElement | null) => void; scrollable: boolean } {
  const [el, setEl] = useState<HTMLDivElement | undefined>(undefined);
  const [scrollable, setScrollable] = useState(false);
  const ref = useCallback((node: HTMLDivElement | null): void => {
    setEl(node ?? undefined);
  }, []);
  useEffect(() => {
    if (!el) {
      setScrollable(false);
      return;
    }
    const check = (): void => setScrollable(el.scrollWidth > el.clientWidth);
    check();
    const watch = new ResizeObserver(check);
    watch.observe(el);
    const inner = el.firstElementChild;
    if (inner) watch.observe(inner);
    return () => watch.disconnect();
  }, [el]);
  return { ref, scrollable };
}

/** Keeps a box that scrolls at its end as `now` grows, until somebody scrolls up; and again once they are back at the end. */
function useFollowsEnd(now: string): { ref: { current: HTMLDivElement | null }; onScroll(): void } {
  const ref = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);
  useLayoutEffect(() => {
    const box = ref.current;
    if (box && atEnd.current) box.scrollTop = box.scrollHeight;
  }, [now]);
  return {
    ref,
    onScroll: () => {
      const box = ref.current;
      if (box) atEnd.current = box.scrollHeight - box.scrollTop - box.clientHeight < 4;
    },
  };
}

/** `marks`: places in the line, from and to, to be marked stronger. */
export function CodeLine(props: { text: string; lang: string; marks?: readonly (readonly [number, number])[] | undefined }): JSX.Element {
  const marks = props.marks ?? [];
  let at = 0;
  return (
    <>
      {tokens(props.text, props.lang).flatMap((part, i) => {
        const from = at;
        at += part.text.length;
        const cuts = [from, ...marks.flat().filter((c) => c > from && c < at), at];
        return cuts.slice(1).map((to, k) => {
          const start = cuts[k]!;
          const marked = marks.some(([a, b]) => start >= a && to <= b);
          const kind = tokenClass(part.token);
          return (
            <span key={`${i}.${k}`} class={marked ? `mc-word${kind ? ` ${kind}` : ""}` : kind}>
              {part.text.slice(start - from, to - from)}
            </span>
          );
        });
      })}
    </>
  );
}

export function DiffLine(props: {
  n?: number;
  sign: "" | " " | "-" | "+";
  text: string;
  lang: string;
  marks?: readonly (readonly [number, number])[] | undefined;
  /** a name to find the line by, and a class of the caller's for it */
  at?: string | undefined;
  mark?: string | undefined;
}): JSX.Element {
  const addedRow = props.sign === "+";
  const removedRow = props.sign === "-";
  const marker = props.n === undefined && props.sign === "" && props.text.startsWith("\\ ");
  const rowClass = addedRow ? "mc-row mc-add" : removedRow ? "mc-row mc-del" : "mc-row";
  const signClass = addedRow ? "mc-sign mc-addt" : removedRow ? "mc-sign mc-delt" : "mc-sign";
  return (
    <div class={props.mark === undefined ? rowClass : `${rowClass} ${props.mark}`} data-at={props.at}>
      <span class="mc-num" aria-hidden="true">
        {props.n === undefined ? "" : String(props.n)}
      </span>
      <span class={signClass} aria-hidden="true">
        {removedRow ? "\u2212" : props.sign}
      </span>
      {addedRow && <span class="mc-sr">Added: </span>}
      {removedRow && <span class="mc-sr">Removed: </span>}
      <span class="mc-code">
        {marker ? <span class="mc-cmt">{props.text}</span> : <CodeLine text={props.text} lang={props.lang} marks={props.marks} />}
      </span>
    </div>
  );
}

export function DiffGap(props: { text?: string }): JSX.Element {
  return (
    <div class="mc-row mc-gap" aria-hidden={props.text === undefined ? true : undefined}>
      <span class="mc-num" aria-hidden="true">{"\u22ee"}</span>
      {props.text !== undefined && <span class="mc-skip-text">{props.text}</span>}
    </div>
  );
}

/** Where the changes stand beside the thread: a file's name leads to it there. */
export const FileLeads = createContext<((path: string) => void) | undefined>(undefined);

export function Diff(props: { turn: Turn; file: string }): JSX.Element | undefined {
  const leads = useContext(FileLeads);
  const [open, setOpen] = useState(false);
  const { ref: scrollRef, scrollable } = useScrollable();
  const rows = patchRows(props.turn);
  if (rows.length === 0) return undefined;

  const { added, removed } = totals(props.turn);
  const hasPatch = Boolean(props.turn.patch);
  const failed = stateOf(props.turn.status, false);
  const shown = open ? rows : rows.slice(0, DIFF_PREVIEW);
  let lang = extOf(props.file);

  return (
    <div class="mc-card" role="group" aria-label={`Changes in ${props.file}`}>
      <header class="mc-head">
        <FileIcon />
        {leads ? <button type="button" class="mc-title mc-leads" title={`Show ${props.file} in the changes`} onClick={() => leads(props.file)}>{props.file}</button>
          : <span class="mc-title" title={props.file}>{props.file}</span>}
        {!hasPatch && <span class="mc-muted">additions only</span>}
        {failed && <span class="mc-fail">{failed}</span>}
        <span class="mc-counts">
          <span class="mc-addt">+{added}</span>{" "}
          <span class="mc-delt">{"\u2212"}{removed}</span>
        </span>
      </header>
      <div class="mc-body">
        <div
          class="mc-scroll"
          ref={scrollRef}
          tabIndex={scrollable ? 0 : undefined}
          role={scrollable ? "group" : undefined}
          aria-label={scrollable ? `Lines in ${props.file}` : undefined}
        >
          <div class="mc-rows">
            {shown.map((row, i) => {
              if (row.kind === "file") {
                lang = extOf(row.text);
                return (
                  <div key={i} class="mc-row mc-file">
                    {row.text}
                  </div>
                );
              }
              if (row.kind === "gap") {
                return <DiffGap key={i} />;
              }
              return <DiffLine key={i} sign={row.sign} text={row.text} lang={lang} {...(row.n !== undefined && { n: row.n })} />;
            })}
          </div>
        </div>
        {rows.length > DIFF_PREVIEW && (
          <button
            type="button"
            class="mc-toggle"
            aria-expanded={open}
            onClick={() => setOpen((was) => !was)}
          >
            {open ? "Show less" : `\u2026 ${DIFF_PREVIEW} of ${rows.length} \u00b7 Show all`}
          </button>
        )}
      </div>
    </div>
  );
}

/** A line of output in its colours, or a folded run of lines from other people's code. */
type Row = Run[] | { theirs: Run[][] };

export function Terminal(props: { turn: Turn; command: string; running: boolean }): JSX.Element {
  const [showCommand, setShowCommand] = useState(false);
  const { ref: scrollRef, scrollable } = useScrollable();
  const cmdLines = splitLines(props.command.trimStart());
  const firstLine = cmdLines[0] ?? "";
  const title = firstLine !== "" ? firstLine : props.turn.name || "Terminal";
  const status = stateOf(props.turn.status, props.running);
  const rawOutput = props.turn.kind === "command" ? props.turn.note : props.turn.output;
  const allOutput = splitLines(rawOutput);
  // (from the first line on, so that a colour left open above still holds)
  const painted = ansiLines(allOutput);
  // (what is read by pattern is read without the colours)
  const bare = painted.map((runs) => runs.map((r) => r.text).join(""));
  // (a run of foreign frames is one row, so more of what matters is among the last)
  let at = 0;
  const shownOutput = folded(bare).flatMap((p): Row[] => { const some = painted.slice(at, (at += p.lines.length)); return p.folded ? [{ theirs: some }] : some; }).slice(-TERM_PREVIEW);
  const shownRuns = shownOutput.flatMap((row) => ("theirs" in row ? row.theirs : [row]));
  const follows = useFollowsEnd(rawOutput);
  const shownLines = shownRuns.length;
  const totalLines = Math.max(props.turn.lines, allOutput.length);
  // (a command of one line is said by the head already)
  const displayedCmd = cmdLines.length < 2 ? [] : showCommand ? cmdLines : cmdLines.slice(0, 1);
  const bodied = cmdLines.length > 1 || shownRuns.length > 0 || firstLine === "";
  const tests = props.running ? undefined : results(props.command, bare.join("\n"), totalLines <= allOutput.length);

  return (
    <div class="mc-card" role="group" aria-label={`Command ${title}`}>
      <header class="mc-head">
        <TermIcon />
        <span class="mc-title mc-cmd" title={title}><CodeLine text={title} lang="sh" /></span>
        {status !== undefined && <State of={status} />}
        {shownRuns.length > 0 && <Copy text={plain(shownRuns)} says="Copy" look="mc-copy" named="Copy the output" sign />}
      </header>
      {tests && (
        <div class="tool-tests">
          <p><b class={tests.failed > 0 ? "mc-fail" : "mc-addt"}>{tests.failed > 0 ? `${tests.failed} failed` : `${tests.passed} passed`}</b>{tests.failed > 0 && <span class="mc-muted">, {tests.passed} passed</span>}</p>
          {tests.names.length > 0 && <ul>{tests.names.slice(0, 10).map((n) => <li key={n}>{n}</li>)}</ul>}
        </div>
      )}
      {bodied && <div
        class="mc-body mc-term-body"
        ref={(node) => { follows.ref.current = node; scrollRef(node); }}
        onScroll={follows.onScroll}
        tabIndex={scrollable ? 0 : undefined}
        role={scrollable ? "group" : undefined}
        aria-label={scrollable ? `Output of ${title}` : undefined}
      >
        <div class="mc-rows">
          {displayedCmd.length > 0 ? (
            <div class="mc-cmd">
              {displayedCmd.map((line, i) => (
                <div key={i} class="mc-term-line">
                  <span class="mc-prompt" aria-hidden="true">
                    {i === 0 ? "$ " : "  "}
                  </span>
                  <span>{line}</span>
                </div>
              ))}
            </div>
          ) : (
            shownOutput.length === 0 && firstLine === "" && (
              <div class="mc-term-line mc-muted">Command text unavailable</div>
            )
          )}
          {cmdLines.length > 1 && (
            <button
              type="button"
              class="mc-toggle mc-cmd-toggle"
              aria-expanded={showCommand}
              onClick={() => setShowCommand((was) => !was)}
            >
              {showCommand ? "Show less" : "Show the whole command"}
            </button>
          )}
          {shownOutput.map((row, i) => {
            if ("theirs" in row) {
              return (
                <details key={i} class="mc-term-line mc-muted">
                  <summary>{`\u2026 ${row.theirs.length} lines in other code`}</summary>
                  {row.theirs.map((runs, j) => <div key={j}>{runs.map((r) => r.text).join("")}</div>)}
                </details>
              );
            }
            const line = row.map((r) => r.text).join("");
            // (where the command wrote no colour of its own)
            const passed = !row.some((r) => r.cls) && (line.endsWith("... ok") || line.startsWith("PASS "));
            return (
              <div key={i} class={passed ? "mc-term-line mc-addt" : "mc-term-line"}>
                {row.map((r, n) => (r.cls ? <span key={n} class={r.cls}>{r.text}</span> : r.text))}
              </div>
            );
          })}
          {shownLines < totalLines && (
            <div class="mc-term-line mc-muted">
              {`\u2026 ${shownLines} of ${totalLines}`}
            </div>
          )}
        </div>
      </div>}
    </div>
  );
}
