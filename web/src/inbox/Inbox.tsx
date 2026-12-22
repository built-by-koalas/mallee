import { Empty } from "../pieces/Empty.tsx";
import { Top } from "../Top.tsx";
import type { Row } from "../wire.ts";

export interface InboxProps {
  /** All rows of all projects; missing until the first list. */
  threads: readonly Row[] | undefined;
  now: Date;
}

// answers-card's piece: what waits, ended early, and is done but not looked at. Each a `Go` to its thread.
export function Inbox(_: InboxProps) {
  return (
    <>
      <Top title="Inbox" />
      <Empty title="Nothing waits for you" />
    </>
  );
}
