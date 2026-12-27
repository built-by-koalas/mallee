// All the page knows, and how each line from the server changes it. Pure: the same lines give the same page.
import type { Agent, Code, FromServer, OpenState, Row, ThreadId, Turn } from "./wire.ts";
import type { Halt } from "./stop/calls.ts";
import { isStopNote } from "./words.ts";

/** A turn with a name of its own: an earlier conversation's turns can have the numbers of this one's. */
export interface Entry {
  id: string;
  before: boolean;
  turn: Turn;
}

/** The thread on the page. */
export interface Open {
  source?: import("./wire.ts").ThreadKey;
  thread: ThreadId;
  /** The id it was asked for by: its agent can name the conversation later, and `thread` is then that name. */
  by: ThreadId;
  /** The same as long as it is the same thread, whatever its agent names it. */
  view: number;
  /** Asked for. Until the server says it is open, what comes is still of the thread before it: also after a refusal. */
  asked: boolean;
  /** Why it can't be shown, or no longer is followed. */
  refused?: { error: string; code?: Code; /** Taken from the other windows already: it is a phone, or an app, that has it. */ taken?: true };
  state?: OpenState;
  /** Missing until its conversation has come once. */
  entries?: Entry[];
  /** Its conversation being told anew: shown once it is all here, so that nothing flickers. */
  coming?: { left: number; entries: Entry[] };
  note?: string;
}

export interface World {
  newLayout?: boolean;
  vimKeys?: boolean;
  noticesOut?:boolean;
  /** How many times a thread was asked for: only the last one's answer counts. */
  asks?: number;
  host?: string;
  os?: "mac" | "linux";
  threads?: Row[];
  machines?: Extract<FromServer, { event: "home" }>["machines"];
  /** The stops of all agents that stand. */
  stopped?: Halt[];
  agents?: Agent[];
  open?: Open;
}

export function apply(world: World, line: FromServer): World {
  switch (line.event) {
    case "layout": return {...world,noticesOut:!!line.layout.notices?.out,...(world.newLayout&&line.layout.new_layout&&{vimKeys:!!line.layout.vim_keys})};
    case "hello": {
      const { newLayout: _, vimKeys: __, ...rest } = world;
      return { ...rest, os: line.os, ...(line.layout?.new_layout && { newLayout: true, noticesOut:!!line.layout.notices?.out, vimKeys: !!line.layout.vim_keys }) };
    }
    case "home": {
      const { machines: _, stopped: __, ...rest } = world;
      return {
        ...rest,
        host: line.host,
        threads: listed(world.threads, line),
        ...(line.machines !== undefined && { machines: line.machines }),
        ...(line.stopped !== undefined && { stopped: line.stopped }),
      };
    }
    case "agents":
      return { ...world, agents: line.agents };
    case "opened":
    case "taken":
    case "reset":
    case "turn":
    case "state":
    case "note":
      return world.open ? { ...world, open: told(world.open, line) } : world;
    default:
      return world;
  }
}

function listed(was: Row[] | undefined, line: Extract<FromServer, { event: "home" }>): Row[] {
  if (!line.changes) return line.threads;
  const replaced = new Set([...line.threads.map((t) => t.thread), ...(line.gone ?? [])]);
  return [...(was ?? []).filter((t) => !replaced.has(t.thread)), ...line.threads];
}

function told(open: Open, line: Extract<FromServer, { event: "opened" | "taken" | "reset" | "turn" | "state" | "note" }>): Open {
  // Another one's: this thread was left and come back to, and its own word is still on its way.
  if (line.event === "opened") {
    if (line.thread !== open.by) return { ...open, asked: true };
    // (an answer that came too late said it couldn't be opened)
    const { refused: _, ...rest } = open;
    return { ...rest, asked: false };
  }
  if (open.asked) return open;
  switch (line.event) {
    case "taken":
      return { ...open, refused: { error: "This thread was opened in another window.", code: "occupied" } };
    case "note":
      // C32: ignore a Stop note arriving right after the agent came to rest so it never leaks into the next turn.
      if (isStopNote(line.text) && open.state !== undefined && !open.state.busy && !open.state.starting) return open;
      return { ...open, note: line.text };
    case "state": {
      // Of this one, or it says nothing here: one thread's question must never stand under another's name.
      if (line.thread === undefined || ![line.thread, line.was].some((id) => id === open.thread || id === open.by)) return open;
      // Clear a Stop note once the turn ends or a new turn begins so it never follows into the next turn.
      const turnEnded = !line.busy && !line.starting;
      const newTurn = line.since !== undefined && open.state?.since !== undefined && line.since !== open.state.since;
      if ((turnEnded || newTurn) && isStopNote(open.note)) {
        const { note: _, ...rest } = open;
        return { ...rest, thread: line.thread, state: line };
      }
      return { ...open, thread: line.thread, state: line };
    }
    case "reset": {
      const { coming: _, ...rest } = open;
      return line.count === 0 ? { ...rest, entries: [] } : { ...rest, coming: { left: line.count, entries: [] } };
    }
    case "turn":
      return turned(open, line.turn, line.before === true);
  }
}

function turned(open: Open, turn: Turn, before: boolean): Open {
  if (open.coming) {
    const { coming, ...rest } = open;
    // Its own list, seen by nobody yet: filled in place, for a long one comes a turn at a time.
    coming.entries.push(entry(turn, before, coming.entries.length));
    return coming.left > 1 ? { ...open, coming: { left: coming.left - 1, entries: coming.entries } } : { ...rest, entries: coming.entries };
  }
  const old = open.entries ?? [];
  const i = before ? -1 : old.findLastIndex((e) => !e.before && e.turn.n === turn.n);
  return { ...open, entries: i < 0 ? [...old, entry(turn, before, old.length)] : old.with(i, entry(turn, before, i)) };
}

function entry(turn: Turn, before: boolean, at: number): Entry {
  return { id: before ? `before-${at}` : `${turn.n}`, before, turn };
}

/** A thread that is shown and not asked for yet: with the number `ask` gives it then, so that the box somebody already types
 *  in stays the same one. */
export function unasked(world: World, thread: ThreadId): Open {
  return { thread, by: thread, view: (world.asks ?? 0) + 1, asked: true };
}

/** A thread is asked for. After a lost connection it is the same one: what was there stays until it is told anew. */
export function ask(world: World, thread: ThreadId): World {
  const was = world.open?.thread === thread ? world.open : undefined;
  const asks = (world.asks ?? 0) + 1;
  return {
    ...world,
    asks,
    open: { thread, by: thread, view: was?.view ?? asks, asked: true, ...(was?.state && { state: was.state }), ...(was?.entries && { entries: was.entries }) },
  };
}

/** `asks` as it was once this was asked. The server goes on telling of the thread before, so `asked` stays. */
export function refuse(world: World, asks: number | undefined, refused: NonNullable<Open["refused"]>): World {
  return world.open?.asked && world.asks === asks ? { ...world, open: { ...world.open, refused } } : world;
}

export function close(world: World): World {
  const { open: _, ...rest } = world;
  return rest;
}

/** Whether the open thread's agent ended before it was done: as its state says, and by its row in the list only where that
 *  doesn't know. Missing: nobody knows. */
export const endedEarly = (open: Open, row: Row | undefined): boolean | undefined => open.state?.failed ?? (row && row.state === "failed");

/** What stands at the first that waits, its agent at rest: `holds`, mallee's own reason, where it said one. `failed`: `endedEarly`. */
export function whyWaits({ state }: Open, failed: boolean, holds: string | undefined): string {
  const to = state?.switch?.at === "failed" ? state.switch.to : undefined;
  return holds ?? (state?.interrupted ? "Stopped: it waits until you send something"
    : to ? `The switch to ${to.agent === state?.agent ? to.model : to.agent} didn’t happen: it waits until you send something`
    : failed ? "Its last turn failed: it waits until you send something" : "Waits for you");
}

export function find(threads: readonly Row[] | undefined, id: ThreadId): Row | undefined {
  return threads?.find((t) => t.thread === id || t.was === id);
}

/** The open state's cwd may be abbreviated for display. Use the canonical sidebar key. */
export function storyKey(open: Open) {
  const source=open.source;
  if(open.asked||open.refused||!source||open.thread!==source.agent+":"+source.id)return undefined;
  return source;
}
