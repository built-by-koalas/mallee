import type { JSX } from "preact";
import { Go } from "./Go.tsx";
import { groupInbox, inboxAgo, inboxHeadline, inboxMeta } from "./inbox.ts";
import { Glyph, Icon, Koala, Logo } from "./Marks.tsx";
import { Rows } from "./pieces/Empty.tsx";
import type { Row } from "./wire.ts";
import "./inbox.css";

function Chevron(): JSX.Element {
  return (
    <svg class="in-chev" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M9.5 6l6 6-6 6" />
    </svg>
  );
}

function Section(props: {
  id: string;
  title: string;
  items: readonly Row[];
  all: readonly Row[];
  now: number;
}): JSX.Element | undefined {
  if (props.items.length === 0) return undefined;
  return (
    <section class="in-section" aria-labelledby={props.id}>
      <h2 id={props.id}>{props.title}</h2>
      <ul class="in-list">
        {props.items.map((row) => {
          const ago = inboxAgo(row, props.now);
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
                <Chevron />
              </Go>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** Across all projects: what waits for an answer, what ended early, and what finished unread. */
export function Inbox(props: {
  threads: readonly Row[] | undefined;
  now: number;
}): JSX.Element {
  const { threads, now } = props;
  const groups = threads ? groupInbox(threads) : undefined;
  const waitingCount = groups?.waiting.length ?? 0;
  const empty = groups !== undefined && waitingCount + groups.failed.length + groups.unread.length === 0;

  return (
    <>
      <header class="top">
        <Go class="back" to={{ at: "list" }} label="All threads">
          <Icon of="back" />
        </Go>
        <h1 tabIndex={-1}>Inbox</h1>
        {waitingCount > 0 && (
          <span class="count">{`\u00b7 ${waitingCount} waiting`}</span>
        )}
      </header>
      <div class="scroll" tabIndex={0} role="region" aria-label="Inbox">
        <div class="in-col">
          {groups === undefined && <Rows count={5} label="The inbox is loading" />}
          {empty && (
            <div class="in-empty">
              <div class="in-empty-koala">
                <Koala thinks={false} />
              </div>
              <p class="in-empty-title">Nothing waits for you</p>
              <p class="in-empty-body">
                When an agent asks you something or is done, it shows here. The number in the list and in this page’s title tells you too.
              </p>
            </div>
          )}
          {groups !== undefined && !empty && (
            <>
              <Section id="inbox-waiting" title="Waits for you" items={groups.waiting} all={threads ?? []} now={now} />
              <Section id="inbox-failed" title="Ended early" items={groups.failed} all={threads ?? []} now={now} />
              <Section id="inbox-unread" title="Done, not looked at yet" items={groups.unread} all={threads ?? []} now={now} />
            </>
          )}
        </div>
      </div>
    </>
  );
}
