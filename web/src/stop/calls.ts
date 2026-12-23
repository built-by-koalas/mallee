// What stopping all agents asks of mallee: a part of wire.ts's `Calls`. Who works, who asks and who is told to stop is mallee's alone to say (src/halt.rs).
import type { AgentName, ThreadId } from "../wire.ts";

/** The place that is everything on this computer. None is ever left out: that would be refused. */
export const EVERYWHERE = "everywhere";

/** A stop that stands. `place` is opaque but for `EVERYWHERE`. `name`: the project, as in `Row.project`. `at`: ms since 1970; 0 where nobody knows */
export interface Halt { place: string; name?: string; at: number }
/** Everything on this computer, or a project with an agent or a stop over it. What is missing isn't known. */
export interface Stops {
  place: string; name: string;
  /** these very agents: `stop_close` sends it back */
  stamp: string;
  agents: number; works: number;
  asks: { thread?: ThreadId; name: string }[];
  messages?: number; tasks?: number; runs?: number;
  /** boxes with words that nobody was told */
  drafts?: number;
  /** those that were at work as the stop came, and rest since */
  stopped?: number;
  /** so many of them "Go on" would go to */
  goes_on?: number;
}
export interface Stood { thread?: ThreadId; name: string; agent: AgentName; /** `step`: a factory run's, which finishes its step */ how: "rests" | "asks" | "step" | "works"; why?: string }
/** Another machine. `unsure`: nobody can say whether it was stopped */
export interface Far { name: string; why?: string; unsure?: true; stood?: Stood[] }

export interface StopCalls {
  /** Only a look. `here`: the open thread's project. `machines`: `why` where one can't be stopped from here */
  stop_look: { params: { thread?: ThreadId }; result: { here?: string; /** everything first */ places: Stops[]; machines?: { name: string; works?: number; why?: string }[] } };
  /** With a key. Written down first, then the agents are told; the answer comes after up to 10 s and the other machines' time. Again on the same place: once more */
  stop_work: { params: { place: string }; result: { stood: Stood[]; machines?: Far[] } };
  /** With a key. Ends every agent there, on this computer; the stop stays. `left`: those that weren't, and why. `stamp`: of the place as it was shown. Others by now: `changed`, and nothing was ended */
  stop_close: { params: { place: string; stamp: string }; result: { closed: number; left: Stood[] } };
  /** With a key. `at`: of the stop that was shown. Another one by now: `changed`. `go_on`: those it stopped at work are told to go on */
  lift: { params: { place: string; at: number; go_on?: true }; result: { /** of those that were to go on: how many weren't told, and of how many nobody knows it */ untold?: number; unsure?: number; machines?: { name: string; why: string; unsure?: true }[] } };
}
export type StopAsk = <M extends keyof StopCalls>(method: M, params: StopCalls[M]["params"], key?: string) => Promise<{ result: StopCalls[M]["result"] } | { error: string; code?: string }>;
