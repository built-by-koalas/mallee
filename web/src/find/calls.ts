// What finding and keeping threads asks of mallee. ponytail: beside wire.ts until the server has them (CALLS-2.md, 2.1), then they are lines of its `Calls`.
import type { AgentName, ThreadId } from "../wire.ts";

/** A thread that needn't be in the list. */
export interface Listed { thread: ThreadId; agent: AgentName; project: string; title: string; /** seconds since 1970 */ active: number; /** put away; can be missing also where it is */ away?: "archived" | "hidden" }
/** `text`: plain text, a piece around what was found. */
export interface Said extends Listed { who: "person" | "agent"; text: string }
export type Shelf = "older" | "archived" | "hidden";
export type Mark = { pinned: boolean } | { muted: boolean } | { hidden: boolean } | /** stops nobody, as in the terminal */ { archived: boolean };

export interface FindCalls {
  /** Threads the list doesn't have, the latest first. `next` goes back as it came; missing: that was all */
  older: { params: { of: Shelf; next?: string }; result: { threads: Listed[]; total: number; next?: string } };
  /** `words`: 2 to 256 letters. All threads of this computer, a part of them with each answer: asked again with `next` until there is none */
  search: { params: { words: string; next?: string }; result: { threads: Listed[]; said: Said[]; looked: number; of: number; next?: string } };
  /** With a key, as `mark`. "": it has its own title again */
  rename: { params: { thread: ThreadId; name: string }; result: true };
  mark: { params: { thread: ThreadId } & Mark; result: true };
}
export type FindAsk = <M extends keyof FindCalls>(method: M, params: FindCalls[M]["params"], key?: string) => Promise<{ result: FindCalls[M]["result"] } | { error: string }>;
