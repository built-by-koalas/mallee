import type { ComponentChildren, JSX } from "preact";
import { Go } from "../Go.tsx";
import { nameOf } from "../list.ts";
import type { Row } from "../wire.ts";
import { answerable, glance, inboxHeadline, longest, opensHere } from "./inbox.ts";
import { Text, When } from "./Inbox.tsx";
import "./glance.css";

/** The start page: what waits, who works and what was finished, each leading there. `answer` is drawn under each that waits. */
export function Glance({ threads, nowMs, host, answer }: { threads: readonly Row[]; nowMs: number; host: string | undefined; answer?: (row: Row) => ComponentChildren }): JSX.Element {
  const { waiting, more, working, unread } = glance(threads);
  // (the row over the card is one thing with it: it names the thread, the card asks)
  const carded = answer && longest(threads, host)?.thread;
  const part = (title: string, rows: Row[], { quiet, head = inboxHeadline, meta, after, under }: { under?: ((row: Row) => ComponentChildren) | undefined; quiet?: boolean; head?: (row: Row) => string; meta?: (row: Row) => string; after?: JSX.Element | false } = {}) => rows.length > 0 && (
    <section class={quiet ? "in-section gl-quiet" : "in-section"} aria-label={title}>
      <h2>{title}</h2>
      <ul class="in-list">
        {rows.map((row) => (
          <li key={row.thread} class="in-item">
            <Go class="in-link" to={{ at: opensHere(row, host) ? "inbox" : "thread", thread: row.thread }}>
              <Text row={row} all={threads} headline={row.thread === carded ? nameOf(row) : head(row)} {...(row.thread === carded ? { meta: [row.agent, row.project].filter(Boolean).join(" · ") } : meta && { meta: meta(row) })} />
              <When row={row} nowMs={nowMs} />
            </Go>
            {under?.(row)}
          </li>
        ))}
      </ul>
      {after}
    </section>
  );
  if (waiting.length + working.length + unread.length === 0) {
    return <div class="gl-calm"><p>Nothing waits for you, and nobody is working.</p></div>;
  }
  return (
    <>
      {part("Waits for you", answerable(waiting, threads, host), { under: answer, after: more > 0 && <Go class="link gl-more" to={{ at: "inbox" }}>{more} more in the Inbox</Go> })}
      {/* (its name is the headline already) */}
      {part("Working", working, { quiet: true, meta: (row) => [row.agent, row.project].filter(Boolean).join(" · ") })}
      {/* (its title first: what it said last can be the same words for two) */}
      {part("Done, not looked at yet", unread, { quiet: true, head: (row) => (row.koala ? "koala" : nameOf(row)), meta: (row) => row.doing.trim() || [row.agent, row.project].filter(Boolean).join(" · ") })}
    </>
  );
}
