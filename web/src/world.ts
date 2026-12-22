// All the page knows, and how each line from the server changes it. Pure: the same lines give the same page.
import type { Agent, Code, FromServer, OpenState, Row, ThreadId, Turn } from "./wire.ts";

/** A turn with a name of its own: an earlier conversation's turns can have the numbers of this one's. */
export interface Entry {
  id: string;
  before: boolean;
  turn: Turn;
}

/** The thread on the page. */
export interface Open {
  thread: ThreadId;
  /** Asked for. Until the server says it is open, what comes is still of the thread before it. */
  asked: boolean;
  /** Why it can't be shown, or no longer is followed. */
  refused?: { error: string; code?: Code };
  state?: OpenState;
  /** Missing until its conversation has come once. */
  entries?: Entry[];
  /** Its conversation being told anew: shown once it is all here, so that nothing flickers. */
  coming?: { left: number; entries: Entry[] };
  note?: string;
}

export interface World {
  host?: string;
  threads?: Row[];
  agents?: Agent[];
  open?: Open;
}

export function apply(world: World, line: FromServer): World {
  switch (line.event) {
    case "home":
      return { ...world, host: line.host, threads: listed(world.threads, line) };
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
  if (line.event === "opened") return { ...open, asked: line.thread !== open.thread };
  if (open.asked) return open;
  switch (line.event) {
    case "taken":
      return { ...open, refused: { error: "This thread was opened in another window.", code: "occupied" } };
    case "note":
      return { ...open, note: line.text };
    case "state":
      // Its agent named the conversation: it has another id from now on.
      return { ...open, thread: line.thread && line.was === open.thread ? line.thread : open.thread, state: line };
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

/** A thread is asked for. After a lost connection it is the same one: what was there stays until it is told anew. */
export function ask(world: World, thread: ThreadId): World {
  const was = world.open?.thread === thread ? world.open : undefined;
  return {
    ...world,
    open: { thread, asked: true, ...(was?.state && { state: was.state }), ...(was?.entries && { entries: was.entries }) },
  };
}

export function refuse(world: World, thread: ThreadId, refused: NonNullable<Open["refused"]>): World {
  return world.open?.asked && world.open.thread === thread ? { ...world, open: { ...world.open, asked: false, refused } } : world;
}

export function close(world: World): World {
  const { open: _, ...rest } = world;
  return rest;
}

export function find(threads: readonly Row[] | undefined, id: ThreadId): Row | undefined {
  return threads?.find((t) => t.thread === id || t.was === id);
}
