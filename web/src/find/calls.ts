// What finding and keeping threads asks of mallee: a part of wire.ts's `Calls`.
import type { AgentName, Calls, ThreadId, Told } from "../wire.ts";

/** A thread that needn't be in the list. */
export interface Listed { thread: ThreadId; agent: AgentName; project: string; title: string; /** seconds since 1970 */ active: number; /** put away; can be missing also where it is */ away?: "archived" | "hidden" }
/** `text`: plain text, a piece around what was found. */
export interface Said extends Listed { who: "person" | "agent"; text: string }
export type Shelf = "older" | "archived" | "hidden";
export type Mark = { pinned: boolean } | { muted: boolean } | { hidden: boolean } | /** stops nobody, as in the terminal */ { archived: boolean };

export interface Ends {
  /** missing: none runs */
  agent?: { name: AgentName; does: "works" | "asks" | "rests" };
  /** what it started and what those started, all that run */
  helpers: { name: string; agent: AgentName; works: boolean }[];
  /** words may stand in the agent's OWN box: they are lost with it. Also where that box can't be read */
  own_box?: true;
  /** messages kept for it that nobody was told, and whether words stand in its box here. Both stay kept, and nobody hears them */
  waiting: number;
  draft?: true;
  /** what may be done now; a sentence: why not */
  end: true | string;
  delete: true | string;
  stamp: string;
}

export interface FindCalls {
  /** Threads the list doesn't have, the latest first. `next` goes back as it came; missing: that was all */
  older: { params: { of: Shelf; next?: string }; result: { threads: Listed[]; total: number; next?: string } };
  /** `words`: 2 to 256 letters. All threads of this computer, a part of them with each answer: asked again with `next` until there is none */
  search: { params: { words: string; next?: string; thread?: ThreadId }; result: { threads: Listed[]; files?: string[]; said: Said[]; looked: number; of: number; next?: string } };
  /** With a key, as `mark`. "": it has its own title again */
  rename: { params: { thread: ThreadId; name: string }; result: true };
  mark: { params: { thread: ThreadId } & Mark; result: true };
  /** Only a look: what runs in it, and what may be done with it now */
  thread_ends: { params: { thread: ThreadId }; result: Ends };
  /** With a key. Ends its agent and all that it started; every checkout stays. `ended`: how many. `stamp`: as below. `maybe`: a part of them may still run */
  thread_end: { params: { thread: ThreadId; stamp: string }; result: { ended: number } };
  /** With a key. Its file goes into mallee's own bin; `kept`: where it lies there. `stamp`: of the look that was shown. Something else by now: `changed`, and nothing was done */
  thread_delete: { params: { thread: ThreadId; stamp: string }; result: { kept: string } };
}
export type FindAsk = <M extends keyof FindCalls>(method: M, params: Calls[M]["params"], key?: string) => Promise<Told<M>>;
