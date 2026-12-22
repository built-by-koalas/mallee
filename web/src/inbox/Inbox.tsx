import type { JSX } from "preact";
import { Go } from "../Go.tsx";
import { Glyph, Icon, Koala, Logo } from "../Marks.tsx";
import { Empty, Rows } from "../pieces/Empty.tsx";
import { Top } from "../Top.tsx";
import type { Row } from "../wire.ts";
import { groupInbox, inboxAgo, inboxHeadline, inboxMeta } from "./inbox.ts";
import "./inbox.css";

export interface InboxProps {
  /** All rows of all projects; missing until the first list. */
  threads: readonly Row[] | undefined;
  now: Date;
}

function Section(props: {
  id: string;
  title: string;
  items: readonly Row[];
  all: readonly Row[];
  nowMs: number;
}): JSX.Element | undefined {
  if (props.items.length === 0) return undefined;
  return (
    <section class="in-section" aria-labelledby={props.id}>
      <h2 id={props.id}>{props.title}</h2>
      <ul class="in-list">
        {props.items.map((row) => {
          const ago = inboxAgo(row, props.nowMs);
          const at = row.since ?? row.active;
          return (
            <li key={row.thread} class="in-item">
              <Go class="in-link" to={{ at: "thread", thread: row.thread }}>
                {row.koala ? <Koala thinks={false} /> : <Logo agent={row.agent} />}
                <Glyph state={row.state} />
                <span class="in-text">
                  <span class="in-headline">{inboxHeadline(row)}</span>
                  <span class="in-meta">{inboxMeta(row, props.all)}</span>
                </span>
                {ago !== "" && (
                  <time class="in-time" dateTime={at > 0 ? new Date(at * 1000).toISOString() : undefined}>
                    {ago}
                  </time>
                )}
                <span class="in-chev" aria-hidden="true">
                  <Icon of="right" />
                </span>
              </Go>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** Across all projects: what waits, ended early, and finished unread. Each links to its thread. */
export function Inbox({ threads, now }: InboxProps): JSX.Element {
  const nowMs = now.getTime();
  const groups = threads ? groupInbox(threads) : undefined;
  const waitingCount = groups?.waiting.length ?? 0;
  const empty = groups !== undefined && waitingCount + groups.failed.length + groups.unread.length === 0;

  return (
    <>
      <Top title="Inbox" who={waitingCount > 0 ? `${waitingCount} waiting` : undefined} />
      <div class="scroll" tabIndex={0} role="region" aria-label="Inbox">
        <div class="in-col">
          {groups === undefined && <Rows count={5} label="The inbox is loading" />}
          {empty && (
            <div class="in-empty">
              <div class="in-empty-koala">
                <Koala thinks={false} />
              </div>
              <Empty title="Nothing waits for you">
                When an agent asks you something or is done, it shows here. The number in the list and in this page’s title tells you too.
              </Empty>
            </div>
          )}
          {groups !== undefined && !empty && (
            <>
              <Section id="inbox-waiting" title="Waits for you" items={groups.waiting} all={threads ?? []} nowMs={nowMs} />
              <Section id="inbox-failed" title="Ended early" items={groups.failed} all={threads ?? []} nowMs={nowMs} />
              <Section id="inbox-unread" title="Done, not looked at yet" items={groups.unread} all={threads ?? []} nowMs={nowMs} />
            </>
          )}
        </div>
      </div>
    </>
  );
}
