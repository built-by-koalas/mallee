// What the right side shows of the open thread, and whether it stands open. Pure.
import { command } from "../words.ts";
import type { ThreadId, Turn } from "../wire.ts";
import type { Entry } from "../world.ts";

export const PANES = ["agents", "command", "changes", "plan"] as const;
export type Pane = (typeof PANES)[number];

/** The last command of the conversation. */
export function lastCommand(entries: readonly Entry[]): { turn: Turn; command: string } | undefined {
  for (let i = entries.length - 1; i >= 0; i--) {
    const turn = entries[i]!.turn;
    const said = command(turn);
    if (said !== undefined) return { turn, command: said };
  }
  return undefined;
}

/** The last plan of the conversation. To read: what is said to it stands in the thread. */
export function lastPlan(entries: readonly Entry[]): string | undefined {
  return entries.findLast((e) => Boolean(e.turn.plan))?.turn.plan;
}

/** Closed at first. Asked for, it is one thread's; held, it stays beside whichever thread is read. */
export interface Side {
  of: ThreadId | undefined;
  held: boolean;
  pane: Pane;
}

export const CLOSED: Side = { of: undefined, held: false, pane: "agents" };

export const stands = (side: Side, thread: ThreadId): boolean => side.held || side.of === thread;

/** "Show the work" and "Close the work". Unless held, it opens at the agents again, as the terminal's right panel. */
export function toggle(side: Side, thread: ThreadId): Side {
  return stands(side, thread) ? { ...CLOSED, pane: side.pane } : { of: thread, held: false, pane: "agents" };
}

/** "Hold", and letting go: let go, it stays with the thread it stands beside. */
export const hold = (side: Side, thread: ThreadId): Side => ({ ...side, of: thread, held: !side.held });
