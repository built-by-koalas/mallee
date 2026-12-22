/** What mallee's server and this page say to each other. The server passes on the stream it gives a phone (`mallee
 *  connect --koala --sessions`, docs/commands.md), so a name here is the name there. Nothing else in the page reads JSON. */

export type ThreadId = string;
export type AgentName = "claude" | "codex" | "agy" | "grok" | "opencode" | "pi" | (string & {});
export type RowState = "asks" | "working" | "unread" | "failed" | "idle";

/** A thread in the list. `title` is display text; `thread` alone identifies it. */
export interface Row {
  thread: ThreadId;
  /** the id it was listed under until its agent named the conversation: what was kept under that moves here */
  was?: ThreadId;
  /** of a helper: who started it, and its name */
  parent?: ThreadId;
  name: string;
  machine: string;
  project: string;
  /** "" in the main checkout */
  worktree: string;
  branch: string;
  agent: AgentName;
  model: string;
  effort: string;
  title: string;
  state: RowState;
  /** what it does, or at rest what it said last */
  doing: string;
  /** its question, on one line */
  asks?: string;
  /** seconds since 1970 */
  since?: number;
  active: number;
  koala: boolean;
  /** the koala that is open in the terminal */
  current: boolean;
  /** its agent runs */
  live: boolean;
  helpers: number;
}

export interface Model { id: string; label: string }
export interface Agent {
  name: AgentName;
  installed: boolean;
  /** why it can't be chosen */
  missing?: string;
  model: string;
  models: Model[];
  efforts: string[];
}

export type TurnKind =
  | "asked" | "said" | "thought" | "tool" | "did" | "command" | "sub" | "question" | "answer" | "commit"
  | "image" | "compacted" | "switch" | "took" | (string & {});

/** One entry of a conversation, by its number: one that comes again under the same `n` replaces it. A string that says
 *  nothing is "" or missing. All of it is text an agent or a program wrote: never HTML. */
export interface Turn {
  n: number;
  kind: TurnKind;
  /** RFC 3339, "" where not known */
  at: string;
  text: string;
  status: string;
  options: string[];
  from: string;
  to: string;
  /** the whole command, or what a command in the agent answered */
  note: string;
  /** the last lines of what a tool gave back; it had `lines` in all */
  output: string;
  lines: number;
  /** milliseconds, 0 where not known */
  took: number;
  name?: string;
  file?: string;
  files?: string[];
  answer?: string;
  /** of an answer: the `n` of its question */
  question?: number;
  asking?: { call?: string; place: number; of: number; notes?: string[]; many?: boolean; picked?: number[]; own?: string };
  hash?: string;
  subject?: string;
  wrote?: string[];
  /** "@@ -1,5 +1,5 @@", then lines that begin with " ", "-" or "+" */
  patch?: string;
  /** of a thought */
  seconds?: number;
  /** Markdown */
  plan?: string;
}

/** Which running agent was looked at. Opaque: what is sent goes to exactly this one, or nowhere. */
export interface Target { pane: string; pid: number; agent: string; conv: string; machine?: string }

/** What an agent asks now. To answer, the whole of it goes back as it came: if it has changed since, nothing is sent. */
export interface Question {
  /** missing: it is still being drawn, or only its own terminal can answer it. No answer is possible then */
  request?: string;
  prompt?: string;
  /** a permission lets something run. Everything that isn't surely a question is one */
  kind: "permission" | "question";
  text: string;
  options: string[];
  /** what each option means, by its place; can be empty */
  notes: string[];
  /** the agent's own cursor, from 1. Never the person's choice: the card begins with none */
  selected: number;
  multi: boolean;
  ticked: boolean[];
  tabs: { name: string; done: boolean }[];
  tab: number;
  /** it takes words of one's own */
  custom: boolean;
  /** the option, from 1, that stands for those words */
  write_in?: number;
  asked_by: { name: string; agent: AgentName };
  machine: string;
  cwd: string;
  /** what would run */
  command?: string;
  /** all of what would run is known. Without it only `deny` may be offered */
  whole?: boolean;
  /** the option, from 1, that allows this one time, and the one that refuses: missing where mallee isn't sure */
  once?: number;
  deny?: number;
  /** the agent's approval of the plan it gave */
  plan?: boolean;
}

export interface ChangedFile { path: string; added?: number; removed?: number }

/** The open thread, besides its turns. Whole each time. */
export interface OpenState {
  event: "state";
  /** missing while none is open */
  thread?: ThreadId;
  was?: ThreadId;
  title?: string;
  machine?: string;
  project?: string;
  worktree?: string;
  cwd?: string;
  agent: AgentName;
  model: string;
  effort: string;
  mode: string;
  busy: boolean;
  /** a stop is on its way */
  stopping: boolean;
  interrupted: boolean;
  starting: boolean;
  /** it asks the person to sign in, in its own terminal */
  sign_in: boolean;
  /** programs it left running */
  background: number;
  /** the reply as it is being written, and what it does, off its screen */
  writing: string;
  doing: string;
  /** words on their way, not a turn yet */
  pending?: string;
  /** they were sent, and no sign of them has come */
  unconfirmed: boolean;
  asks?: Question;
  /** missing at rest: a message then starts its agent again on this conversation */
  target?: Target;
  helpers?: Row[];
  files?: ChangedFile[];
  /** when this turn began, seconds since 1970 */
  since?: number;
  /** there are changes to read (`review`) */
  review?: boolean;
  /** false: its conversation is kept on another machine */
  transcript?: boolean;
}

/** One line of the stream. An event with another name is passed over. */
export type FromServer =
  /** first, on each connection: `stream` goes with everything the page sends */
  | { event: "hello"; stream: string; host: string; version: string }
  /** the list: whole, or with `changes` only new and different rows, and in `gone` those no longer there */
  | { event: "home"; host: string; threads: Row[]; changes?: true; gone?: ThreadId[] }
  | { event: "agents"; agents: Agent[] }
  /** `open` or `home` was done, here in the stream: all from here on is of this thread (missing: of none), all before it
   *  of the one before. Refused, it doesn't come */
  | { event: "opened"; thread?: ThreadId }
  /** the open thread's turns begin again: the next `count` are all of them */
  | { event: "reset"; count: number }
  /** `before`: of the conversation this one was carried on from. Those have numbers of their own */
  | { event: "turn"; turn: Turn; before?: true }
  | OpenState
  /** a word for the person about the open thread; "" takes it away */
  | { event: "note"; text: string }
  /** words were taken and could not be typed: they go back to the person. `thread` missing: the open one */
  | { event: "send_failed"; thread?: ThreadId; error: string; disconnected: boolean }
  /** another window opened this window's thread: nothing more comes of it here until it is opened again */
  | { event: "taken"; thread: ThreadId }
  /** nothing; at least every 5 s. After 12 s without a line the connection counts as lost */
  | { event: "still" }
  /** the last line: why this stream ends. The page connects again, but with `windows` (too many are open) only when pressed */
  | { event: "over"; error: string; code?: "windows" };

export interface DiffRow { kind: "same" | "add" | "del" | "skip"; old?: number; new?: number; text: string }
export interface Changes {
  added: number;
  removed: number;
  files: number;
  /** more lines were left out than its `skip` rows say */
  cut: boolean;
  stops: { title: string; why: string; file: string; added: number; removed: number; rows: DiffRow[] }[];
}
export interface Places {
  machines: {
    name: string;
    state: "ok" | "connecting" | "offline" | "old";
    /** `id` is opaque; a worktree's name is "" for the main checkout */
    projects: { id: string; name: string; worktrees: { name: string; branch: string }[] }[];
    agents: Agent[];
  }[];
}

/** What the page can ask for: `POST /api/do`. The layer that brings each is beside it; before that it is refused. */
export interface Calls {
  /** 1. Follows this thread, in place of the one open. Its reset, turns and state come after the answer. `take`: also
   *  where another window has it, which lets it go */
  open: { params: { thread: ThreadId; take?: true }; result: true };
  /** 1. Follows none */
  home: { params: Record<string, never>; result: true };
  /** 1. Where a thread can start, and with which agents */
  places: { params: Record<string, never>; result: Places };
  /** 2. It was looked at: its unread mark goes, here and in the terminal */
  read: { params: { thread: ThreadId }; result: true };
  /** 3. `target` as in the state, left out at rest. While it works only with `steer`. `queued`: the
   *  page sends it by itself, with nobody pressing anything. `through`: turns up to this number
   *  were there before */
  say: { params: { thread: ThreadId; target?: Target; text: string; steer?: true; queued?: true }; result: { through: number } };
  /** 3. */
  interrupt: { params: { thread: ThreadId; target: Target }; result: true | { withdrawn: true } };
  /** 3. No `project`: a koala. No `worktree`: a new one, on `branch` or one named after the words */
  start: {
    params: { machine: string; project?: string; worktree?: string; branch?: string; agent: AgentName; model: string; effort: string; text: string };
    result: { thread: ThreadId };
  };
  /** 6. The changes of the open thread's checkout */
  review: { params: { thread: ThreadId }; result: Changes };
  /** 4. Choices from 1 (several only where `multi`), or words of one's own where `custom` */
  answer: { params: { thread: ThreadId; target: Target; question: Question } & ({ n: number[] } | { text: string; ticked?: boolean[] }); result: true };
}
export type Method = keyof Calls;

/** `key`: 8 to 64 letters, digits or "-", new for each thing the person does and the same when that is tried again. The
 *  server does it once and gives the same answer again. Needed for say, interrupt, start and answer. */
export interface Ask<M extends Method> { stream: string; method: M; params: Calls[M]["params"]; key?: string }

export type Code =
  /** the thread or its agent isn't what it was: nothing was sent */
  | "gone"
  /** the question isn't the one shown any more: nothing was sent */
  | "changed"
  /** another window or a phone has it open */
  | "occupied"
  | "unsupported"
  /** nobody knows whether it was done: never tried again by itself, the person looks first */
  | "maybe"
  /** this stream is over: connect again. Nothing was sent */
  | "stream"
  /** mallee was started again, or this window never had its key: the address it printed has to be opened */
  | "key";
export type Told<M extends Method> = { result: Calls[M]["result"] } | { error: string; code?: Code };

/** The one place JSON comes in: the server's null is a missing field here. */
export function read<T>(json: string): T {
  return JSON.parse(json, (_, value: unknown) => (value === null ? undefined : value)) as T;
}
