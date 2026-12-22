import type { Link } from "../link.ts";
import { Empty } from "../pieces/Empty.tsx";
import { Top } from "../Top.tsx";
import type { ThreadId } from "../wire.ts";

export interface ChangesProps {
  /** It is the open thread: `ask("review", { thread })` answers for it. */
  thread: ThreadId;
  title: string;
  ask: Link["ask"];
  up: boolean;
  /** It becomes another one whenever its agent changed files: read them again then, and keep the reader's place. */
  mark: string;
}

// answers-card's piece: what a thread changed, read only.
export function Changes({ thread, title }: ChangesProps) {
  return (
    <>
      <Top title="Changes" who={title} back={{ at: "thread", thread }} />
      <Empty title="No changes yet" />
    </>
  );
}
