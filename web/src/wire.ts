/** What mallee's server and this page say to each other. The server passes on the stream it gives a phone (`mallee
 *  connect --koala --sessions`, docs/commands.md), so a name here is the name there. Nothing else in the page reads JSON. */

import type { FindCalls } from "./find/calls.ts";
import type { BackCalls } from "./back/calls.ts";
import type { Halt, StopCalls } from "./stop/calls.ts";

export type ThreadId = string;
export type AgentName = "claude" | "codex" | "agy" | "grok" | "opencode" | "pi" | (string & {});
export type ThreadKey = { agent: string; id: string; cwd: string };
export type PanePage = "new" | "changes" | "tasks" | "docs" | "files" | "usage" | "machines" | "inbox" | "apps" | {app:string} | "notes" | "designs" | "agents" | "jobs" | "worktrees";
export type PaneTab =
  | ({kind:"thread"} & ThreadKey)
  | {kind:"chooser"}
  | {kind:"begin"; id:string; project:string|null; provider?:string}
  | {kind:"step"; run:string; step:string; kept:boolean}
  | {kind:"setup"; app:string}
  | {kind:"run"; run:string}
  | {kind:"design"|"note"; name:string}
  | {kind:"terminal"; tab:string}
  | {kind:"file"; path:string}
  | {kind:"page"; page:PanePage};
export type Opens = {kind:"tab";tab:PaneTab} | {kind:"agent";provider:string} | {kind:"run";argv:string[]} | {kind:"shell";command:string} | {kind:"remote";machine:string;tool:"shell"|"editor"|"workspace";route:string};
export type Offer = {group:string;icon:string;name:string;note:string;opens:Opens};
export type EditorPlace = {file:string;line:number;unsaved:boolean};
export type Pane = { tabs:PaneTab[]; current:number };
export type PaneSide = { panes:Pane[]; split:"beside"|"below"; front:number };
export type Panes = { revision:number; left:PaneSide; right:PaneSide; right_open:boolean };
export type PaneReply = { panes:Panes; stale:boolean };
export type PaneRoom = {unit:"cells"|"pixels";width:number;height:number};
export type ActionWhere = {checkout:string; thread?:ThreadKey;tab?:PaneTab;sides:1|2;room?:PaneRoom};
export type FocusChoice = {mode:"everything"|"prompt"|"code"|"review";name:string;note:string};
export type FrameAction = {choices?:FocusChoice[];id:string;name:string;group:string;menu:"space"|"q"|"none";key:string;leader:string;aliases:string[];blocked:string|null;screen:boolean;target:string|null};
export type SideGroup = "project" | "state";
export type DiffFile = {
  file:string; change?:string; from?:string; blob?:string; was?:string;
  size?:number; old_size?:number; added:number; removed:number; folded:boolean; cut:boolean;
  folds:[number,number][]; rows:{kind:string;new?:number;old?:number;text:string;threads:string[]}[];
};
export type CheckoutFinding = {
  id:string; file:string; line:number; state:string; outdated?:string; kind:string; first:string; by:string;
  replies:[string,string][]; suggest:string; severity:string; for_who:string; remote:boolean;
  sender:string; to:string; tray:string; has_evidence:boolean;
};
export type Remark = StoryComment & {id:string;finding?:string;outdated:boolean};
export type RemarkAction =
  | {op:"add";key:string;file:string;line:number;text:string}
  | {op:"edit";id:string;text:string}
  | {op:"fix";finding:string}
  | {op:"remove";id:string}
  | {op:"clear"};
export type StorySay = {
  step?:{app:string;record:string;target:{thread:string;run:string;step:string;attempt:number;revision:number}};
  thread:ThreadKey;key:string;text:string;how:"now"|"steer"|"after_turn";
  about?:StoryAbout;comments?:StoryComment[];remarks?:string[];pictures?:string[];target?:Target;
  from?:Choice;model?:Choice;never_asks?:true;ends_programs?:true;goes_on?:string;again?:number;
  draft?:string;over?:string[];seen?:number;done?:string[];n?:number;
};
export type StoryOf = ({kind:"thread"} & ThreadKey) | {kind:"step";run:string;step:string;attempt:number};
export type StoryComment = {file:string;line:number;was:string;text:string};
export type StoryPicture = {id:string;name:string;width:number;height:number;bytes:number};
export type StoryAbout = {kind:"line";file:string;line:number} | {kind:"design";name:string;version:number;mark:string} | {kind:"note";name:string;line:number};
export type StoryPart = {kind:"text"|"thought";data:string} | {kind:"did";data:{what:string;target:string;added:number;removed:number;detail:string;todos?:{text:string;status:"pending"|"in_progress"|"completed"|"cancelled"}[]}};
export type StoryBody =
  | {kind:"you";text:string;about:StoryAbout|null;comments:StoryComment[];pictures:StoryPicture[]}
  | {kind:"agent";by:string;parts:StoryPart[];state:SideState;why:string|null}
  | {kind:"note";text:string}
  | {kind:"app";name:string;text:string}
  | {kind:"run";run:string;title:string}
  | {kind:"design"|"doc";name:string;version:number}
  | {kind:"ask";id:string;text:string;options:string[];answer:string;asking:{call?:string;place:number;of:number;notes?:string[];many?:boolean;picked?:number[];own?:string}|null};
export type StoryItem = {id:string;at:number;body:StoryBody};
export type SideState = "asks" | "working" | "failed" | "stopped" | "done" | "idle";
export type FrameNews = {id:string; what:"asks"|"failed"|"done"; who:string; title:string; project:string; opens:PaneTab; at:number};
export type PopupEntry = { name:string; hint:string; from:"built_in"|"project"|"yours"; trusted:boolean; open:string|null };
export type PopupOpen = {kind:"confirm";question:string;sha256:string}|{kind:"terminal";tab:TerminalTab};
export type InboxWaiting = {
  id:string;kind:"question"|"decision"|"permission";from:string;title:string;thread:ThreadKey|null;
  run:string|null;step:string|null;checkout:string;asked_at:number;
};
export type BoardTask = {
  n:number;what:string;by:string;name:string;pid:number;agent:string;done:boolean;came_to:string;
  attempts?:{agent:string;thread:string|null;started:number;ended:number|null}[];
  group:"Waiting on you"|"Working"|"To do"|"Done";thread:ThreadKey|null;run:string|null;
};
export type BoardEdit = {op:"add_task";what:string}|{op:"done";n:number;result:string}|{op:"reopen_task";n:number}|
  {op:"take_task";n:number;target:{pane:string;pid:number;provider:string;thread:string;cwd:string}};
export type SideRow = {
  kind: "heading" | "project" | "worktree" | "more" | "thread" | "run" | "design" | "note" | "new";
  depth: number; id: string; name: string; note: string; project: string; count: number;
  agent: string | null; machine: string | null; thread: ThreadKey | null;
  remote?: {address?:string|null;offline:boolean;target:string;pane:string};
  hidden:boolean; address:string|null; pinned: boolean; folded: boolean; state: SideState | null;
  /** Previous thread address for a confirmed move. Its source row stays visible while it has unsent words. */
  moved_from?: ThreadId; unsent?: true;
  /** A local project in the saved recent list, not just discovered from history. */
  saved?: true;
};
export type RowState = "asks" | "working" | "unread" | "failed" | "idle";

/** A thread in the list. `title` is display text, the name given in the terminal where there is one; `thread` alone identifies it. */
export interface Row {
  /** a stop of all agents is over it, and it wasn't written to since */
  held?: true;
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
  /** pinned, here or in the terminal: it stands first in its project */
  pinned?: true;
  /** muted, here or in the terminal: it is never `unread`, and nothing calls for the person on its account but a question */
  muted?: true;
}

/** What is left of a plan window, as last read: `percent` left, `window` "week", "5 hours"…, `as_of` RFC 3339. */
export interface Left { percent: number; window: string; as_of: string }
export interface Model { id: string; label: string; /** where a reading names this model: it wins over the agent's */ left?: Left }
export interface Agent {
  name: AgentName;
  installed: boolean;
  /** missing: not known, so nothing is said of it */
  signed_in?: boolean;
  /** why it can't be chosen */
  missing?: string;
  /** Pictures and files can go with a new thread's first words to it. Words: why not. Missing: not said, so no button */
  adds?: true | string;
  /** missing: not known, and nothing is said */
  left?: Left;
  model: string;
  /** What an unnamed start would use, where known. Omission leaves the choice to the agent. */
  default_model?: string;
  default_effort?: string;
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
  /** the patch is only its beginning: the lines added and removed in all */
  cut?: [number, number];
  /** what the person added to these words. A sent message with files is known again by their ids, not by its words; and as with
   *  words only by a turn after its own `through`, each turn for one message: the same picture can be sent twice */
  added?: { id: string; name: string }[];
  /** of a thought */
  seconds?: number;
  /** Markdown */
  plan?: string;
  /** what the reply took, on its last turns, where the agent says: several of one `message` each say it so far */
  usage?: { message: string; model: string; out: number };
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
  project?: string;
  worktree?: string;
  /** what would run */
  command?: string;
  /** all of what would run is known. Without it only `deny` may be offered, and beside a `change` shown whole `once` too */
  whole?: boolean;
  /** no screen of mallee can say yes to it: over a protocol of its own, the request offers only no */
  only_no?: boolean;
  /** why it asks, in its agent's words */
  why?: string;
  /** `cwd` is where the request itself says it would run, and that is not the thread's folder */
  elsewhere?: boolean;
  folder_said?: boolean;
  /** all of a request of which `text` has only the start; no yes is offered then */
  full?: string;
  /** an edit whose box is taller than its window: the change it asks leave for, from the agent's transcript. `once` may be
   *  offered only with all of this on the page, and no other yes. A Write that `replaces` writes a file anew that is there.
   *  Another `id` is another question */
  change?: { id: string; path: string } & (
    | { tool: "Edit"; old: string; new: string; /** each place in the file that reads `old` */ all: boolean }
    | { tool: "Write"; new: string; replaces: boolean });
  /** one like it was answered here, and its agent hasn't shown to have taken that: a press now is refused as `answered`, and
   *  its own terminal can answer it. Also of the question one has just answered, until it is gone. It comes and goes while the
   *  question is the same: no part of which one it is, and not compared */
  held?: true;
  /** the option, from 1, that allows this one time, and the one that refuses: missing where mallee isn't sure */
  once?: number;
  deny?: number;
  /** the agent's approval of the plan it gave */
  plan?: boolean;
  /** which plan that is: a choice may be offered only beside the text `plan` gives with this same `version`. Missing: not
   *  known, and it can only be answered in its own terminal */
  plan_version?: string;
  /** known by the agent's tool to approve no plan. Where neither this nor `plan` is true, a question gets no answer here, and
   *  of what has it false only `deny` goes: the server refuses the rest as `unsupported`, for its own terminal */
  no_plan?: boolean;
}

export interface ChangedFile { path: string; added?: number; removed?: number }

/** An agent with a model of its list and one of its efforts, "" for none named */
export interface Choice { agent: AgentName; model: string; effort: string }

/** One of two agents on the same conversation. `model` and `effort` are "" where they aren't known */
export interface Side extends Choice {
  pane: string;
  pid: number;
  works: boolean;
  /** a hand-over to it was cut off: it has been told nothing of the conversation yet */
  untold?: true;
  /** last active, milliseconds since 1970. Missing: not known */
  acted?: number;
}

/** `does`: what it is for, in a few words. `free`: it does things there before it asks */
export interface ModeOf { id: string; does: string; free: boolean }

/** The open thread, besides its turns. Whole each time. */
export interface OpenState {
  agent_terminal?: boolean;
  event: "state";
  /** Pictures and files can go with words to this thread's agent. Words: why not. Missing: not said, so no button. */
  adds?: true | string;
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
  /** the modes it can be put into from here. Missing: only in its own terminal */
  modes?: ModeOf[];
  /** why none of them can be chosen just now, for as long as it is there */
  mode_why?: string;
  busy: boolean;
  /** a stop is on its way */
  stopping: boolean;
  interrupted: boolean;
  starting: boolean;
  /** what it may do without the person, by `may` in crates/driver/src/commands.rs; "": all. Missing: not known */
  may?: "ask" | "plan" | "edits" | "auto" | "";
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
  /** the question answered last, by the `request` it had, also while the next is asked: `terminal` in mallee's window there,
   *  `elsewhere` through mallee but not there (a phone, a command, this page or another). Missing where nobody knows: on the
   *  agent's own screen, taken back, or its agent ended. It can be of a question long gone: go by `request` */
  answered?: { request: string; where: "terminal" | "elsewhere" };
  /** a switch to another model that isn't done yet, by whichever window or terminal it was chosen. While it is there no waiting
   *  message goes by itself; `failed` stays until it is put away. Never beside `cut` */
  switch?: { id: string; to: Choice; at: "waits" | "going" | "failed"; error?: string };
  /** a switch was cut off in the middle, and two agents have this conversation: the one that was there, then the one that was
   *  to take over. Neither gets a word until a person chose which one stays */
  cut?: { id: string; sides: [Side, Side] };
  /** missing at rest: a message then starts its agent again on this conversation */
  target?: Target;
  /** a stop of all agents holds this one: it wasn't written to since. What waits for it waits on */
  held?: Halt;
  /** its agent gave a plan that isn't started: `plan` has it */
  plan?: boolean;
  helpers?: Row[];
  files?: ChangedFile[];
  /** when this turn began, seconds since 1970 */
  since?: number;
  /** its agent ended before it was done, told in the same line as that it isn't `busy` any more: go by this, not by the
   *  list, which comes later and doesn't have every thread. Missing: not known */
  failed?: boolean;
  /** Its last turn was refused at its limit: that, and until when, in words, or that it is over. */
  limit?: { says: string; over: boolean };
  /** its agent ended before it was done, and why, as far as it is known */
  ended?: string;
  final_screen?: string;
  /** its folder isn't there any more: nothing can be said to it */
  folder_gone?: boolean;
  missing_project?: string;
  /** there are changes to read (`review`) */
  review?: boolean;
  /** false: its conversation is kept on another machine */
  transcript?: boolean;
}

export interface Look { tools: "folded" | "expanded" | "hidden"; thoughts: "folded" | "expanded" | "hidden"; turn_stats: boolean }
export interface LayoutTold { new_layout?: boolean; notices?:{asks:boolean; failed:boolean; done:boolean; out:boolean}; vim_keys?:boolean; mode: "canvas" | "chat"; canvas: Look; chat: Look }

/** One line of the stream. An event with another name is passed over. */
export type FromServer =
  /** first, on each connection: `stream` goes with everything the page sends */
  | { event: "hello"; checked_start?: boolean; task_start?: boolean; stacks?: boolean; stack_action?: boolean; stack_diff?: boolean; worktree_name?: boolean; forget_project?: boolean; stream: string; host: string; version: string; os: "mac" | "linux"; /** of tui.toml, what the page follows too */ layout?: LayoutTold }
  /** the list: whole, or with `changes` only new and different rows, and in `gone` those no longer in it: that says nothing
   *  of the thread, which can be open here. `machines`, whole each time and this computer first, says how many aren't in it,
   *  whose addresses open all the same: `more` at rest and older, for they are too many, and `away` that were archived or
   *  hidden in the terminal, helpers not counted. Missing: none. One that asks, itself or a helper,
   *  is in the list for as long as it does and not in `away`; a hidden one is back as it replies too */
  | { event: "home"; host: string; threads: Row[]; machines?: { name: string; state?: "ok" | "connecting" | "offline" | "old"; more?: number; away?: number }[]; /** the stops of all agents that stand, whole each time. Missing: none */ stopped?: Halt[]; changes?: true; gone?: ThreadId[] }
  /** all of them, and again when one was installed, signed in or out */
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
  /** words were taken for an agent that had to be started, and it wasn't told them. `key`: of the `say` or `start` they came
   *  with. `typed`: they may stand there, or half of them, so they are not surely unsent. `thread` missing: the open one */
  | { event: "send_failed"; thread?: ThreadId; key?: string; error: string; disconnected: boolean; typed?: boolean; startup?: Target }
  /** another window opened this window's thread: nothing more comes of it here until it is opened again */
  | { event: "taken"; thread: ThreadId }
  /** nothing; at least every 5 s. After 12 s without a line the connection counts as lost */
  | { event: "layout"; layout: LayoutTold }
  | { event: "still" }
  /** the last line: why this stream ends. The page connects again by itself, also where a new mallee takes the old one's
   *  place (the key stays good). `windows`: too many are open, so only when pressed. `stopped`: mallee in the browser was
   *  stopped, here or elsewhere, or updated; it has to be opened from mallee again, with a new address. `let_go`: let go
   *  for another window, or this tab was copied and goes on in the copy: not again by itself, but where the person presses
   *  "Use this window", with `x-mallee-opens: 1` */
  | { event: "over"; error: string; code?: "windows" | "stopped" | "let_go" };

/** `GET /api/stream` has these headers beside the key: `x-mallee-tab`, a name of its own that a tab keeps in sessionStorage,
 *  so that after a reload its past gives way; and `x-mallee-opens: 1` where a person opened this window or pressed "Use this
 *  window", not where it connects again by itself: then the one that was hidden for longest makes room, but none with something on its way or a message that waits. If none can, the
 *  new one is told `windows`. */

/** The address `/#c=<code>` has a code that is good once and for a few minutes: `POST /api/enter` with it, as JSON and
 *  without a key, gives the key. The page takes the code from the address first, keeps the key, and goes to `thread`. */
export interface Enter { code: string }
export type Entered = { key: string; thread?: ThreadId } | { error: string; code: "key" };

/** A folder of this computer, by an id the server gave out: the page never names a path. */
export type FolderId = string & {};
export interface Folder {
  id: FolderId;
  name: string;
  /** a repository, and whether it is a project already */
  git: boolean;
  project: boolean;
  /** why it can't be opened */
  closed?: string;
}

export interface DiffRow { kind: "same" | "add" | "del" | "skip"; old?: number; new?: number; text: string }
export interface Finding {
  id: string;
  state: "open" | "addressed" | "resolved";
}
export interface Changes {
  added: number;
  removed: number;
  files: number;
  /** more lines were left out than its `skip` rows say */
  cut: boolean;
  stops: {
    title: string;
    why: string;
    file: string;
    added: number;
    removed: number;
    rows: DiffRow[];
    /** some of its lines, or all, aren't in `rows` */
    cut: boolean;
    /** what became of the file, as git says; none where it is as it was */
    change?: "new" | "deleted" | "renamed" | "changed";
    /** its old name, where it was renamed: `picture` of the old side is asked by it */
    from?: string;
    /** of a picture file: git's id of its new side, another whenever its bytes are */
    blob?: string;
    /** of a picture file: git's id of its old side, in the change's base; none for a new one */
    was?: string;
    findings?: Finding[];
  }[];
}
export type WorkPlace = "own"|"folder"|{worktree:string};
export interface Places {
  choices?: {place:WorkPlace;name:string;explanation:string;blocked:string|null}[];
  last?: {place:WorkPlace;agent:string;model:string}|null;
  machines: {
    name: string;
    state: "ok" | "connecting" | "offline" | "old";
    offline_since?: number;
    /** `id` is opaque; a worktree's name is "" for the main checkout */
    projects: { id: string; name: string; worktrees: { name: string; branch: string; tip?: string }[] }[];
    agents: Agent[];
  }[];
}

/** A picture or a file that was added to a message: `POST /api/file` answers `{ result: Added }`, or an error with its code.
 *  The body is its bytes, as `application/octet-stream`, 1 byte to 20 MB. Beside the key it has `x-mallee-stream`, the window's, and
 *  `x-mallee-thread` and `x-mallee-name`, each by `encodeURIComponent`; the thread is the open one, or "new". Once it is answered it
 *  stands in that thread's box: `kept` has it, and a `draft` needn't name it. Two at once in all, else `busy`: try that one
 *  again. `big`: over 20 MB. `full`: no room */
export interface Added {
  id: string;
  /** made harmless: this is what the agent reads */
  name: string;
  size: number;
  /** of a picture */
  type?: "image/png" | "image/jpeg" | "image/gif" | "image/webp";
  width?: number;
  height?: number;
}

/** A message that waits for its agent. The server keeps it, so another window and the next start have it too. */
export interface Waiting {
  id: string;
  text: string;
  files?: Added[];
  /** why neither it nor any after it goes by itself: it may be there already, or half typed. Never sent again: the person
   *  looks, then takes it out (`unqueue`) or says it anew */
  held?: string;
  /** it may be there already, or half typed: it goes back into the box only with `anyway` */
  maybe?: true;
}

/** Words that left the box. Kept by the server from before any of them is typed until the page says `done`: once a turn has
 *  them, or the person took them back. Neither `through` nor `failed`: nobody knows whether they are there */
export interface Sent {
  startup?: Target;
  /** of the `say` or `start` they went with */
  key: string;
  text: string;
  files?: Added[];
  /** the last turn the page had then */
  seen: number;
  /** sent for sure. Never told of words an agent was started for */
  through?: number;
  /** surely not sent, and why. The same key tries it again */
  failed?: string;
  /** with `failed`: how long ago these words first left a box, in ms */
  age?: number;
  /** a "Go on", with the `goes_on` it was sent with: nobody wrote these words. Missing too on one that mallee kept before it noted this */
  from?: string;
  /** the model they were to wake their agent on: to be sent with them again */
  with?: Choice;
}

/** What the page can ask for: `POST /api/do`. The layer that brings each is beside it; before that it is refused. */
export type DraftProblem = { step:string; field:string; words:string };
export type AppDraft = {uninstalled?:string[];notes?:string[];problems?:DraftProblem[];undo_count?:number;source: string; original: string; revision: number; guide: string; preview: LocalApp; error?: string; simulation?: AppView};
export type AppAgent = "worker"|"claude"|"codex"|"pi";
export type StepSpot = {before:string}|{after:string}|{beside:string}|"end";
export type StepEdit =
  | {op:"add_step";factory:string;kind:"agent"|"command"|"decision";at:StepSpot}
  | {op:"move_step";factory:string;step:string;at:StepSpot}
  | {op:"remove_step";factory:string;step:string}
  | {op:"set_step";factory:string;step:string;field:"name"|"owner"|"text"|"back";value:string};
export type DraftEdit = StepEdit | {op:"assign";factory:string;step:string;agent:AppAgent} | {op: "blank"|"starter"|"undo"|"install"} | {op:"open";id:string} | {op:"save"|"import";source:string};
export type AppPage = { id: string; title: string; text: string; layout: "board" | "list" | "timeline" | "evidence"; fields: string[]; actions: string[] };
export type AppFactory = { id: string; title: string; retries: number; steps: { id: string; title: string; action: AppAgent|"command"|"compose"|"review"|"require"; text: string; owner: string; back?: string | null }[] };
export type LocalApp = { id: string; name: string; entry: string; permissions: string[]; pages: AppPage[]; factories: AppFactory[] };
export type AppAction =
  | { op: "create"; id: string; title: string; fields: Record<string,string> }
  | { op: "update"; id: string; version: number; title: string; fields: Record<string,string> }
  | { op: "start"; origin_thread?: ThreadKey; id: string; factory: string; stamp: string; request: string }
  | { op: "stop"; id: string; run: string };
export type AppWork = {id:string; title:string; state:string; branch:string; checkout:string; steps:string[]; evidence:string[]; decisions:string[];
  agents:{ name:string; conversation?:string; choice:{agent:string} }[]};
export type AppRow = { work:AppWork[]; unavailable:string[]; id: string; version: number; title: string; fields: Record<string,string>; status: string; previews: Record<string,string>;
  history: AppHistory[] };
export type AppHistory = {
  live: string | null;
  id: string; title: string; active: boolean; status: string; question: string | null;
  stages: (AppFactory["steps"][number] & {provider: string | null; attempts: number; passed: boolean; current: boolean})[];
  producers: Record<number,string>; events: string[]; artifacts: string[]; decisions: string[];
};
export type AppView = { revision: number; rows: AppRow[] };

export type TerminalTab = { id: string; n: number; title: string; machine?:string; provider?:string; cwd:string; running:string|null; ended:number|null; ours:boolean };

type Revision = {version:number;by:string;at:number};
export type GraphOf = {run:string} | {draft:{app:string;factory?:string}}
  | {before:{app:string;project:string;words:string;factory?:string;record?:string;branch?:string;choice?:{agent:string;model?:string;effort?:string}}};
export type AttemptView = {
  number:number;state:SideState;line:string;started:number;ended:number|null;
  added:number;removed:number;thread:ThreadKey|null;
};
export type StepView = {
  id:string;name:string;kind:"agent"|"question"|"command"|"transform";by:string;
  line:string;state:SideState;attempts:AttemptView[];
  can:("message"|"stop"|"go_on"|"start_over"|"terminal")[];
};
export type Graph = {
  id:string;app:string;factory:string;record:string|null;title:string;icon:string;revision:string;
  state:SideState;done:number;total:number;rows:StepView[][];
  back:{from:string;to:string;why:string;taken:boolean}[];
  answers:{key:FactoryKey;title:string;pick:string;reason:string;at:number;from:"browser"|"terminal"|"api"|null;bound:string[]}[];
  waits:{key:string;step:string;words:string;seen:string;about:string[];
    choices:{id:string;name:string;note:string;needs_words:boolean}[]}|null;
  ends:string|null;about:[string,string][];gaps:string[];
};
export type DocumentSummary = Revision & {kind:"note"|"design";name:string;title:string;here:boolean};
export type DesignFrame = {name:string;width:number;height:number;x:number;y:number;src?:string};
export type DesignRevision = Revision & {slug:string;frames:DesignFrame[];history?:[number,string,number][]};
export type NoteRevision = Revision & {title:string;summary:string;body:string;history?:[number,string,number,string][]};
type ReadRevision = {op:"read";slug:string} | {op:"version";slug:string;version:number}
  | {op:"revert";slug:string;version:number;base:number};
export type TextEdit = {op:"text";slug:string;base:number;frame:string;path:number[];tags:string[];seen:string;text:string};

export type Setting = {id:string;name:string;value:string;choices:[string,string][];kind:"switch"|"few"|"many"|"text";only:"terminal"|"web"|null};
export type Settings = {pages:{name:string;rows:Setting[]}[];problem:string|null;can_undo:boolean};
export type FindResult = {koala_address?:string;group:string;icon:string;name:string;note:string;key:string;blocked:string|null;opens:{kind:"tab";tab:PaneTab}|{kind:"action";id:string}};
export type FailureKind = "offline"|"signed_out"|"gone"|"limit"|"conflict"|"not_allowed"|"full"|"broken";
export type CodexHookScope = {machine:string;project:string;worktree?:string};
export type CodexHook = {
  key:string;eventName:string;sourcePath:string;handlerType:string;command?:string;matcher?:string;
  timeoutSec:number;statusMessage?:string;additionalContextLimit?:number;async?:boolean;
  enabled:boolean;isManaged:boolean;currentHash:string;trustStatus:string;
};

export interface Calls extends FindCalls, StopCalls, BackCalls {
  stacks: {params:{machine:string;project:string};result:{position:number;branch:string;parent:string;tip?:string;parent_tip?:string;worktree?:string;open_elsewhere?:boolean;behind?:boolean}[][]};
  stack_diff: {params:{machine:string;project:string;layer:{branch:string;parent:string;tip:string;parent_tip:string};summary?:boolean};result:{git:boolean;files:DiffFile[]}};
  worktree_name: {params:{machine:string;project:string;text:string};result:{branch:string;name:string}};
  stack_action: {params:{machine:string;project:string;checkout:string;branch:string;layers:{branch:string;parent:string;tip:string;parent_tip:string}[];action:{op:"switch";target:string}|{op:"restack"}|{op:"new";name:string;insert:boolean}};result:string};
  codex_hooks: {params:CodexHookScope;result:CodexHook[]};
  codex_hook_approve: {params:CodexHookScope & {hook:Pick<CodexHook,"key"|"currentHash">};result:CodexHook[]};
  settings: {params:{words?:string};result:Settings};
  set: {params:{id:string;value:string};result:Settings};
  undo_setting: {params:Record<string,never>;result:Settings};
  find: {params:{words:string;place:ActionWhere;limit:number};result:{rows:FindResult[];pending:boolean}};
  graph: {params:{of:GraphOf};result:Graph};
  graph_answer: {params:{run:string;key:string;seen:string;pick:string;reason?:string};result:Graph};
  graph_control: {params:{run:string;revision:string;action:{op:"stop_run"}|{op:"step";step:string;attempt:number;command:"stop"|"go_on"|"start_over"|{message:{text:string}}}};result:Graph};
  graph_start: {params:{of:Extract<GraphOf,{before:object}>;revision:string;request:string;origin_thread?:ThreadKey};result:Graph};
  documents: {params:{checkout:string;thread?:ThreadKey};result:DocumentSummary[]};
  note: {params:{checkout:string;action:ReadRevision|{op:"write";slug:string;base:number;body:string}};result:NoteRevision};
  design: {params:{checkout:string;action:ReadRevision|TextEdit;preview?:boolean};result:DesignRevision};
  checkout_diff: {params:{checkout:string};result:{git:boolean;files:DiffFile[]}};
  resolve_finding: {params:{checkout:string;id:string};result:CheckoutFinding[]};
  findings: {params:{checkout:string}; result:CheckoutFinding[]};
  remarks: {params:{thread:ThreadKey}; result:Remark[]};
  remark: {params:{thread:ThreadKey; action:RemarkAction}; result:Remark[]};
  offers: {params:{checkout:string;thread?:ThreadKey;side:"left"|"right"|"review";words:string};result:Offer[]};
  open_offer: {params:{checkout:string;opens:Opens};result:PaneTab};
  editor: {params:{checkout?:string;tab:string};result:EditorPlace|null};
  story: {params:{of:StoryOf;before?:string;limit:number};result:{items:StoryItem[];more:boolean;usage:{name:string;used_percent:number}|null}};
  actions: {params:{at:ActionWhere};result:FrameAction[]};
  do: {params:{at:ActionWhere;id:string;target?:string};result:PaneReply|SideRow[]};
  panes: { params: {checkout:string}; result: PaneReply };
  pane_action: { params: {checkout:string; action: {action:"open"|"close"; tab:PaneTab} | {action:"began";id:string;thread:ThreadKey} | {action:"split";tab:PaneTab;split:"beside"|"below";room:PaneRoom} | {action:"right"; open:boolean}}; result:PaneReply };
  save_panes: { params: {checkout:string; expect:number; panes:Panes}; result: PaneReply };
  looks: { params:{thread?:string}; result:true };
  news: { params: Record<string,never>; result:FrameNews[] };
  popups: { params:{checkout:string}; result:PopupEntry[] };
  popup: { params:{checkout:string;name:string;agent:string;trust?:string}; result:PopupOpen };
  inbox: { params: Record<string,never>; result: InboxWaiting[] };
  tasks: { params: { checkout:string }; result: BoardTask[] };
  task: { params: { checkout:string; action:BoardEdit }; result: true };
  side: { params: { group?: SideGroup }; result: SideRow[] };
  side_set: { params: { group?: SideGroup; fold?: [string, boolean] } | { forget_missing: string } | { forget_project: string }; result: true };
  terminals: { params: ({thread:ThreadId}|{checkout:string}) & {op:"list"}; result: TerminalTab[] };
  agent_ready: { params: { thread: ThreadId; target: Target }; result: boolean };
  terminal_tab: { params: ({thread:ThreadId}|{checkout:string}) & ({op:"create"} | {op:"restart";tab:string} | {op:"end"; tab:string} | {op:"close"; tab:string; sure:boolean}); result: TerminalTab[] };
  terminal: { params: { thread: ThreadId; id: string; tab: string; op: "start"; second?: true; rows: number; cols: number }; result: true };
  terminal_io: { params: { thread: ThreadId; id: string } & (
    | { op: "resize"; rows: number; cols: number; seq: number }
    | { op: "write"; data: string; seq: number }
    | { op: "close" }
  ); result: true };
  /** 1. Follows this thread, in place of the one open. Its reset, turns and state come after the answer. `take`: also
   *  where another window has it, which lets it go. It can take up to 30 s, while words from a window that was just closed
   *  or loaded again are still on their way there: after a second the page says "Still sending".
   *  `glance`: only its question is shown, in the inbox: it isn't read by that, and its agent isn't in sight */
  open: { params: { thread: ThreadId; take?: true; glance?: true }; result: true };
  /** 1. Follows none */
  home: { params: Record<string, never>; result: true };
  /** 1. Where a thread can start, and with which agents */
  places: { params: {project?:string}; result: Places };
  /** 2. It was looked at: its unread mark goes, here and in the terminal */
  read: { params: { thread: ThreadId }; result: true };
  /** 3. `target` as in the state, left out at rest: then its agent is started, and `send_failed` can still follow. While
   *  it works only with `steer`. `queued`: the first of those that wait, by its id, which the page sends by itself as the
   *  agent comes to rest: only with `target`. `pressed`: a person pressed Send on it, so it goes after a Stop as well.
   * `through`: turns up to this number were there before.
   *  With `text`, before any of it is typed and in one write: `draft` is what is left in the box, `done` leave `sent`, and
   *  these words are in it under their key, with `seen`. `n` counts say, queue, draft and start of this stream, from 1:
   *  overtaken by a later one to the same thread, it leaves the draft as it is.
   *  `over` as in `draft`, with the texts that still had these words in them: another window's words stay in the box.
   *  Its key again: tried again only where `sent` has it as `failed`.
   *  `goes_on`: "Go on" to what stopped, with `at` of the last turn that was asked, as it came (none there: not to be offered).
   *  One goes from each, whichever window says it, and none once something newer was said: else `went_on`.
   *  `again`: the same words surely didn't go before, and first left the box so long ago (ms; no time, for two clocks differ).
   *  Did the terminal send them since, they are answered as sent, and not typed a second time. Never with words that may have arrived;
   *  but the page's own repeat of a `say`, under its key, has it too: the key alone says whether that one arrived
   *  `with`: without `target` alone: the same agent is started on this model for these words, and `from` is what the state said
   *  as it was chosen. Is that another by now, or runs its agent by now: `gone`, and nothing was sent.
   *  Another agent in `with`, with `target` or at rest: that one takes over with these words. Answered once they are typed, up to
   *  two minutes, with the new `thread` to open; it shows the words as not sent if they weren't. Refused, the old agent is there
   *  as before. `never_asks`: the person said yes to an agent that never asks. `ends_programs`: they were told that some end */
  say: {
    params: StorySay | { thread: ThreadId; target?: Target; startup?: string; text: string; /** ids of what goes with the words, from the box */ files?: string[]; steer?: true; draft?: string; over?: string[]; seen?: number; done?: string[]; n?: number; goes_on?: string; again?: number; from?: Choice; with?: Choice; never_asks?: true; ends_programs?: true } | { thread: ThreadId; target: Target; queued: string; pressed?: true };
    result: { through: number; thread?: ThreadId; id?:string; before?:{app:string;factory?:string;project:string;title:string;words:string;steps:string[]} };
  };
  /** 3. What is in the box, what waits and what was sent; "new" for the thread that isn't there yet. To be asked after `open`
   *  is answered. `mine`: keys of say, queue or start (with "new") from a window that is gone and never heard an answer.
   *  `never`: those of them that were not used, and never will be: surely not sent. `doubt`: those of which nobody can know,
   *  as the file with them could not be read, and whose words mallee doesn't have: the page shows its own as "may have been sent".
   *  `lost`: a mark, another one each time the thread's file could not be read and was begun anew. Is it another than this window
   *  was told before (none counts too), what it had saved is gone from mallee: it keeps its box and saves it */
  kept: { params: { thread: ThreadId | "new"; mine?: string[] }; result: { draft: string; queue: Waiting[]; sent: Sent[]; files?: Added[]; never?: string[]; doubt?: string[]; lost?: string } };
  /** 3. In place of the draft before; "" for none. A moment after the last key is soon enough. In the same write `done` leave
   *  `sent` and `unqueue` leave the queue. Refused as `changed`, with nothing written: overtaken by a later one (`n`), another
   *  window has the thread, or one to unqueue is gone, or `maybe` and not `anyway`. With `over` one that is gone or
   *  `maybe` refuses nothing: its words are taken out of `text`, where they were sent or can have been, and the rest is kept.
   *  `over`: every text mallee can have from this window's view: the one it told or saved last, and those of each save since
   *  with no answer. Is it none of these by now, another window wrote, and the two are joined: then `draft` is what is kept.
   *  Without `over` it is written over.
   *  `left`: only in the last save of a window that closes: the words of each say, queue or start to this thread that has no
   *  answer yet, in their order. Those that didn't arrive are put before `text`, and so are
   *  those another window put back into the box since. The first never go: a later `kept` has their keys as `never`, and their words in `draft`. One to `unqueue` with no answer is named by its id: it still waits, or was
   *  taken back and its words are in `sent`, as doubtful. Not a `say` with `queued`, whose words still wait, nor one whose `done` names the same words */
  draft: { params: { thread: ThreadId | "new"; text: string; left?: { key: string; text: string }[]; done?: string[]; unqueue?: string[]; /** to stay in the box, or come back into it, from words that `done` lets go of */ files?: string[]; anyway?: true; over?: string[]; n?: number }; result: true | { draft: string } };
  /** 3. One more at the end, for the agent that runs now: for another, or after `mallee web` was started again, it is held.
   *  Its `key` is its id. `draft`: what is left in the box, in the same write; `over` and `n` as in `say` */
  begin: { params: {key:string;project:string;scoped?:true;place:WorkPlace;agent:string;model?:string;effort?:string;text:string;pictures?:string[]}; result: {thread:ThreadId;warning?:string} };
  queue: { params: { thread: ThreadId; target: Target; text: string; files?: string[]; draft?: string; over?: string[]; n?: number }; result: { id: string } };
  /** 3. Takes one out. Read its words from `kept` first */
  unqueue: { params: { thread: ThreadId; id: string }; result: true };
  /** 3. With `cut` in the state also the other one of the two, by its pane, pid and agent */
  interrupt: { params: { thread: ThreadId; target: Target }; result: true | { withdrawn: true } };
  /** The same agent goes on with another model or effort, all three as in the list; `from` as the state says them, else
   *  `changed`. `now`: it is being done, `waits`: once its turn ends. How it goes on is in the state's `switch`, by `id`, and only
   *  `model` there says that it is done. What runs already puts one that waits away. `ends_programs`: the page has said that the
   *  programs it left running will end; there are some and it is missing: `changed` */
  switch_marked: { params: { thread: ThreadId; from: Choice; agent: AgentName; model: string }; result: { said: string } };
  switch: { params: { thread: ThreadId; target: Target; from: Choice; to: Choice; ends_programs?: true }; result: { at: "now" | "waits"; id: string } };
  /** A helper of the thread's agent that goes on with the thread in the same folder, with these words; the thread stays as it is.
   *  Only at rest (`busy`, `asks`). `from` as the state says it, else `changed`; no `to`: the same. Answered once it runs, up to
   *  two minutes, with the `thread` to open. The words stay in the box until then: refused, nothing was started and nobody has
   *  them. `maybe`: look in the list first. `never_asks`: the person said yes to an agent that never asks */
  fork: { params: { thread: ThreadId; target: Target; text: string; from: Choice; to?: Choice; never_asks?: true }; result: { thread: ThreadId } };
  /** Puts a waiting switch away, or the word of one that failed: `id` as in the state's `switch`. `changed`: another took its
   *  place, or it was done already. `busy`: it is being done */
  take_back: { params: { thread: ThreadId; target: Target; id: string }; result: true };
  /** After a switch that was cut off: `pane` is the one that STAYS, the other is closed. `id` and `sides` as in the state's
   *  `cut`, in its order; others by now: `changed`. `failed`: `error` says why, and nothing was closed. Sends nothing */
  keep: { params: { thread: ThreadId; id: string; pane: string; sides: [Pick<Side, "pane" | "pid">, Pick<Side, "pane" | "pid">] }; result: true };
  /** Its agent at rest goes into another of its `modes`; `from` as the state says it, else `changed`. `never_asks`: the person said
   *  yes to one that is `free`. Answered with what its screen says after, which can be another than `to` */
  mode: { params: { thread: ThreadId; target: Target; from: string; to: string; never_asks?: true }; result: { mode: string } };
  /** 3. Its words leave the draft of "new", if they are all of it, and are in `sent` of "new" before it begins; in `sent` of the
   *  new thread instead before this is answered. The same key asks again what came of it, and begins it only where surely none began.
   *  In the mode the agent's own settings say, as from the terminal; the state has it. No `project`: a koala. No `worktree`: a new one, on `branch` or one named after the words */
  start: {
    params: { machine: string; project?: string; worktree?: string; branch?: string;
      /** Local checked_start only. Either make a branch from this base, or check out this exact existing layer without making a branch. */
      base?: { branch: string; tip: string }; existing?: { branch: string; tip: string };
      /** Local task_start only. An open number on this project's main checkout, with its exact text. */
      task?: number;
      agent: AgentName; model: string; effort: string; text: string; /** ids of what goes with the first words, from New thread's box */ files?: string[]; n?: number };
    result: { thread: ThreadId };
  };
  /** 5. The folders in one, the home folder first; `up` is the one around it, `path` is only to be read, `more` how many
   *  were left out */
  folders: { params: { folder?: FolderId }; result: { path: string; up?: FolderId; folders: Folder[]; more?: number } };
  /** 5. Makes a project of it: it comes in `places` from then on */
  /** `project` is its id, as in `places`: a whole path, not a name to show */
  add: { params: { folder: FolderId }; result: { project: string } };
  /** After each hello, and as it changes. A window that hasn't said it counts as visible */
  visible: { params: { visible: boolean }; result: true };
  /** 5. Ends mallee in the browser, in every window. The agents go on */
  stop: { params: Record<string, never>; result: true };
  /** 4. The plan the open thread's agent gave last, whole */
  plan: { params: { thread: ThreadId }; result: { version: string; agent: AgentName; started: boolean; title: string; markdown: string; steps: { n: number; line: string; text: string }[] } };
  /** Tells its agent, at rest, to begin with that plan, of the `version` that was shown and no other. `asks`: its agent asks about it, and
   *  is answered instead. `failed`: nothing went. `maybe`: something may have */
  plan_start: { params: { thread: ThreadId; target: Target; version: string }; result: true };
  /** 1 to 20 comments on that plan, as one message: all of them or none. `version` as `plan` gave it, else `changed`. `line` is one of
   *  its lines, whole, and `n` its number where it is one of the `steps`. While its agent asks about the plan, or at rest */
  plan_comment: { params: { thread: ThreadId; target: Target; version: string; comments: { n?: number; line: string; words: string }[] }; result: true };
  /** What a `/` can go on with. `text` goes into the box and nothing is sent; without it, it needs the agent's own screen.
   *  No `commands`: this agent can't be asked for them. `agent`: the one chosen in the box, else the thread's */
  commands: { params: { thread: ThreadId; agent?: AgentName }; result: { agent: AgentName; commands?: { name: string; about: string; kind: "own" | "skill"; text?: string }[] } };
  /** What an `@` can go on with: names of files in the thread's folder. `text` goes in place of the `@` and of `typed`, which is all
   *  after it. One asked while another is on its way: that one is refused as `changed` */
  names: { params: { thread: ThreadId; typed: string }; result: { names: { path: string; text: string; folder?: true; changed?: true }[] } };
  /** Takes one out of the box. It is deleted, unless words that wait or went have it */
  unadd: { params: { thread: ThreadId | "new"; id: string }; result: true };
  /** 6. The changes of the open thread's checkout */
  review: { params: { thread: ThreadId }; result: Changes };
  /** One side of a changed picture, `path` as `review` names the file. `data`: its bytes, base64. Too big, or not a png,
   *  jpeg, webp or gif: `why`. Nothing of it on that side: neither */
  picture: { params: { thread: ThreadId; path: string; before: boolean }; result: { size?: number; type?: string; width?: number; height?: number; data?: string; why?: string } };
  /** One file of the open thread's checkout, read only (never kept shut, ignored or outside the checkout). */
  file: { params: { thread: ThreadId; path: string }; result: { file: string; rows: DiffRow[]; cut: boolean; picture?: Calls["picture"]["result"] } };
  /** Read-only token and limit summary. Starts background counting once if none runs. */
  apps: { params: Record<string, never>; result: LocalApp[] };
  suggest: {params:{revision:number;words:string};result:{id:string;words:string;edits:DraftEdit[];rows:Graph["rows"];back:Graph["back"]}};
  apply: {params:{id:string};result:{revision:number;source:string;original:string;problems:DraftProblem[];undo_count:number}};
  installing: {params:{revision:number};result:{added:string[];removed:string[];changed:string[];reordered:string[];may_run:string[];may_use:string[];new_permissions:string[];running:number}};
  app_draft: { params: {failure?: boolean;fields?: Record<string,string>}; result: AppDraft };
  app_edit: { params: {revision:number;edit:DraftEdit}; result: AppDraft };
  app_read: { params: { app: string }; result: AppView };
  app_act: { params: { app: string; action: AppAction }; result: AppView };
  factory_runs: { params: Record<string, never>; result: FactoryRun[] };
  factory_answer: { params: {project: string; question: FactoryKey; pick: string; reason: string}; result: true };
  usage_decisions: { params: Record<string, never>; result: string[] };
  usage: { params: { days: number; by: UsageBy[] }; result: UsageAnswer };
  used: { params: { thread:ThreadKey }; result:{input:number|null;output:number|null} };
  limits: { params: { agent:AgentName; ask:boolean }; result:UsageAgent };
  /** "Ask all": agy, grok and opencode are asked for their limits, which uses the person's own sign-in there. Only on their press of
   *  the button, never as the page opens or on a timer. Answered at once: `usage` says `asking` until they have told, half a
   *  minute at most */
  usage_ask: { params: Record<string, never>; result: true };
  /** 4. The question as it came, every field: one left out is a difference, and nothing is sent. Choices from 1 (several only where `multi`), or words of one's own where `custom` */
  answer: { params: { thread: ThreadId; target: Target; question: Question } & ({ n: number[] } | { text: string; ticked?: boolean[] }); result: true };
}
export type Method = keyof Calls;

/** `key`: 8 to 64 letters, digits or "-", new for each press, and the same only when the page asks again because the
 *  connection was lost. The server does it once and gives the same answer again, until `mallee web` ends; the same key with
 *  other params is refused. Needed for say, queue, interrupt, start, answer,
 *  switch, switch_marked, fork, take_back, keep, mode, plan_start, plan_comment, rename, mark, thread_end, thread_delete, stop_work, stop_close and lift. */
export interface Ask<M extends Method> { stream: string; method: M; params: Calls[M]["params"]; key?: string }

export type Code =
  /** the thread or its agent isn't what it was: nothing was sent */
  | "gone"
  /** the question isn't the one shown any more: nothing was sent */
  | "changed"
  /** another window or a phone has it open */
  | "occupied"
  /** not now: it is at work, or another message is on its way. Nothing was sent. A waiting message waits on */
  | "busy"
  /** its own screen is open in the terminal, and has to be closed there first. Nothing was sent. A waiting message is held */
  | "own_screen"
  /** a question is open: to be answered first. Nothing was sent */
  | "asks"
  /** a switch: surely not done, and `error` says why */
  | "failed"
  /** two agents have this conversation: a person chooses first which one stays (`cut` in the state). Nothing was sent */
  | "cut"
  /** the person's own rules don't allow this model */
  | "rule"
  /** its agent is at a limit */
  | "limit"
  /** no such model, or none it can go on with */
  | "not_offered"
  /** this agent never asks before it does something: that needs a yes of its own */
  | "never_asks"
  /** words stand in the agent's own box in the terminal: to be sent or cleared there first. Nothing was sent. A waiting
   *  message is held */
  | "draft"
  /** a waiting message after a Stop: nothing was sent. It waits on, first in its list, and the page doesn't try it again by
   *  itself: it goes when a person presses it, or as a turn ends that a person's message began */
  | "held"
  /** a message that waited (`waited: true`): nothing shows that the one before it was taken up. Nothing was typed. A person's own Send goes */
  | "unsure"
  /** an answer: one may have reached the agent already, which hasn't shown it yet. Nothing more was sent */
  | "answered"
  /** "Go on": it was gone on from there already, or something newer was said to it. Nothing was sent */
  | "went_on"
  /** One of mallee's own commands, which only the terminal app does: no agent gets it, and mallee doesn't keep it. */
  | "command"
  /** a start: surely none began, and `error` says why. The same key tries it again */
  | "not_started"
  /** what is kept of the thread could not be read or written. Nothing was sent: the page holds the words */
  | "unsaved"
  /** a Stop: another turn began just now, from elsewhere. Nothing was stopped; pressed again it stops that one */
  | "another_turn"
  | "unsupported"
  /** nobody knows whether it was done: never tried again by itself, the person looks first */
  | "maybe"
  /** this stream is over: connect again. Nothing was sent */
  | "stream"
  /** mallee was started again, or this window never had its key: the address it printed has to be opened */
  | "key";
/** What `POST /api/file` answers. */
export type Uploaded = { result: Added } | { error: string; code?: Code;kind?:FailureKind;undo?:string };
export type Told<M extends Method> = { result: Calls[M]["result"] } | { error: string; code?: Code;kind?:FailureKind;undo?:string };

export type UsageBy = "agent" | "project" | "model" | "day" | "thread";
export interface UsageLimit {
  name: string;
  used_percent?: number;
  /** RFC 3339 UTC; missing when not known */
  resets_at?: string;
  reached: boolean;
  models?: string[];
  account?: string;
  from: string;
  as_of: string;
}
export interface UsagePlan { account?: string; name: string }
export interface UsageAgent {
  name: AgentName;
  plans?: UsagePlan[];
  limits: UsageLimit[];
  /** Ready to show when no limits are listed (e.g. `"not asked yet"`). */
  limits_why?: string;
  /** Ready to show when the last asking failed (e.g. `"asked 12:10: didn't answer"`). */
  ask_failed?: string;
}
export interface UsageCost { usd: number; from: string; replies: number }
/** `times`: "about 1.5", before a "×" */
export interface UsagePlanTimes { agent: AgentName; times: string }
export interface UsageUsed {
  agent?: AgentName;
  project?: string;
  model?: string;
  day?: string;
  thread?: string;
  title?: string;
  subs?: number;
  input: number;
  cache_read?: number;
  cache_write?: number;
  output: number;
  replies: number;
  at_api_rates?: number;
  no_price_for?: string[];
  /** Requests without a model name (left out of `at_api_rates`). */
  no_model?: number;
  cost?: UsageCost;
  from?: string;
}
export interface UsageNotCounted {
  /** Another computer, or an agent whose files here couldn't be read. */
  machine: string;
  why: string;
}
export interface UsageAnswer {
  askable?: AgentName[];
  cache_summary?: string;
  as_of: string;
  days: number;
  by: UsageBy[];
  counted?: number;
  agents: UsageAgent[];
  /** "Ask all" is on its way: ask `usage` again until it is false */
  asking?: boolean;
  /** Said under claude's limits, as it is: how to have them before they are reached */
  claude_hint?: string;
  at_api_rates?: number;
  no_price_for?: string[];
  /** Requests without a model name (left out of `at_api_rates`). */
  no_model?: number;
  /** Ready-made line under the API-rates sum; missing when there is nothing to leave out. */
  without?: string;
  prices_of?: string;
  /** Ready-made: that a price of the person's own is in the sum, and for which models */
  own_prices?: string;
  /** Ready-made: what of their own prices and plans can't be read */
  own_wrong?: string;
  /** 30 whole days beside what the person says a month of the plan costs them; missing where they gave no price */
  plan_times?: UsagePlanTimes[];
  own_cost?: UsageCost[];
  used: UsageUsed[];
  not_counted?: UsageNotCounted[];
}

/** The one place JSON comes in: the server's null is a missing field here. */
export function read<T>(json: string): T {
  return JSON.parse(json, (_, value: unknown) => (value === null ? undefined : value)) as T;
}

export type FactoryKey = {run: string; step: string; attempt: number; inputs: string};
export type FactoryRun = {
  origin_thread?:ThreadKey;
  id: string; project: string; title: string; goal: string;
  steps: {title: string; owner: string; passed: boolean; skipped: boolean; current: boolean; back: string | null}[];
  ask: {
    key: FactoryKey; title: string; question: string; why: string; bound: string[]; diff: string | null; cut: boolean;
    pieces: {what: string; text: string}[];
    options: {pick: string; label: string; consequence: string; needs_reason: boolean}[];
  } | null;
};
