import type { JSX } from "preact";
import { Go } from "../Go.tsx";
import type { Row } from "../wire.ts";
import { glance, inboxHeadline, inboxMeta, opensHere } from "./inbox.ts";
import { Text, When } from "./Inbox.tsx";
import "./glance.css";

/** The start page: what waits, who works and what was finished, each leading there. Nothing is answered here. */
export function Glance({ threads, nowMs, host }: { threads: readonly Row[]; nowMs: number; host: string | undefined }): JSX.Element {
  const { waiting, more, working, unread } = glance(threads);
  const part = (title: string, rows: Row[], meta?: (row: Row) => string, after?: JSX.Element | false) => rows.length > 0 && (
    <section class="in-section" aria-label={title}>
      <h2>{title}</h2>
      <ul class="in-list">
        {rows.map((row) => (
          <li key={row.thread} class="in-item">
            <Go class="in-link" to={{ at: opensHere(row, host) ? "inbox" : "thread", thread: row.thread }}>
              <Text row={row} all={threads} headline={inboxHeadline(row)} {...(meta && { meta: meta(row) })} />
              <When row={row} nowMs={nowMs} />
            </Go>
          </li>
        ))}
      </ul>
      {after}
    </section>
  );
  if (waiting.length + working.length + unread.length === 0) {
    return <div class="gl-calm"><p>Nothing waits for you, and nobody is working.</p><Go class="b" to={{ at: "new" }}>New thread</Go></div>;
  }
  return (
    <>
      {part("Waits for you", waiting, undefined, more > 0 && <Go class="link gl-more" to={{ at: "inbox" }}>{more} more in the Inbox</Go>)}
      {/* (its name is the headline already) */}
      {part("Working", working, (row) => inboxMeta({ ...row, title: "", name: "" }, []).replace(/^New thread( · )?/, ""))}
      {part("Done, not looked at yet", unread)}
    </>
  );
}
