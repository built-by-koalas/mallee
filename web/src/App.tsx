import { useState } from "preact/hooks";
import { Changes } from "./changes/Changes.tsx";
import { Go, Going } from "./Go.tsx";
import { Inbox } from "./inbox/Inbox.tsx";
import type { Link, Status } from "./link.ts";
import { Composer } from "./Composer.tsx";
import type { Desk, Held, Start as Params } from "./desk.ts";
import { nameOf } from "./list.ts";
import { Live, Logo } from "./Marks.tsx";
import { New } from "./New.tsx";
import { Empty } from "./pieces/Empty.tsx";
import { threadOf, type Route } from "./route.ts";
import { Sidebar } from "./Sidebar.tsx";
import { Start } from "./start/Start.tsx";
import { Thread } from "./Thread.tsx";
import { Top } from "./Top.tsx";
import type { Row, ThreadId } from "./wire.ts";
import { find, type Open, type World } from "./world.ts";

export interface Shown {
  world: World;
  status: Status;
  route: Route;
  now: number;
}

export interface Does {
  go(to: Route): void;
  retry(): void;
  ask: Link["ask"];
  desk: Desk;
  start(params: Params): void;
  /** Opens the thread again. `take`: also where another window has it. */
  open(thread: ThreadId, take: boolean): void;
}

export function App({ world, status, route, now, does }: Shown & { does: Does }) {
  if (status.at === "key") {
    return (
      <main class="whole">
        <h1 class="hidden">mallee</h1>
        <Empty title="Open mallee again">
          {status.why ?? "mallee in the browser was stopped or started again since, or this address was already used."} Open it from mallee again: that opens the right one. Your threads and agents go on.
        </Empty>
      </main>
    );
  }
  const open = world.open;
  const row = open && find(world.threads, open.thread);
  const project = route.at === "list" || route.at === "new" ? route.project : row?.project;
  const up = status.at === "up";
  const none = world.threads?.length === 0;
  return (
    <Going.Provider value={does.go}>
      <Live.Provider value={up}>
      <div class="frame" data-at={none && route.at === "list" ? "none" : route.at}>
        <button class="skip" onClick={() => document.querySelector<HTMLElement>(".main .scroll, .main h1, .main")?.focus()}>Skip the list</button>
        <Sidebar threads={world.threads} project={project} open={open?.thread} host={world.host} now={new Date(now)} at={route.at} />
        <main class="main" tabIndex={-1}>
          {route.at === "thread" ? <Page {...{ world, now, does, up }} thread={route.thread} />
            : route.at === "changes" ? <Changes thread={open?.thread ?? route.thread} title={row ? nameOf(row) : ""} ask={does.ask} up={up && open?.asked === false} mark={JSON.stringify(open?.state?.files ?? [])} />
            : route.at === "inbox" ? <Inbox threads={world.threads} now={new Date(now)} />
            : route.at === "new" ? <New key={`new ${route.project}`} project={route.project} rows={world.threads ?? []} host={world.host} ask={does.ask} up={up} desk={does.desk} onStart={does.start} />
            : route.at === "start" || (none && route.at === "list") ? <Start {...(world.os && { os: world.os })} agents={world.agents} ask={does.ask} up={up} go={does.go} />
            : <Choose world={world} />}
        </main>
        <Lost status={status} known={world.threads !== undefined} retry={does.retry} />
        <p class="hidden" role="status">{up && open && !open.refused ? hears(open, row) : ""}</p>
      </div>
      </Live.Provider>
    </Going.Provider>
  );
}

/** For a screen reader, in a place that is always there: what the open thread's agent does. A question is read by its card. */
function hears({ state, asked }: Open, row: Row | undefined): string {
  if (!state || asked || state.asks) return "";
  const name = row?.koala ? "koala" : state.agent;
  if (state.busy) return `${name} is working`;
  return state.interrupted ? `${name} was stopped` : row?.state === "failed" ? `${name} ended before it was done` : row?.state === "asks" ? "" : `${name} is done`;
}

function Choose({ world }: { world: World }) {
  return (
    <>
      <div class="top"><h1 class="hidden" tabIndex={-1}>mallee</h1></div>
      {world.threads && world.threads.length > 0 && <Empty title="Choose a thread">Your threads stand on the left. What one says there shows here as it comes.</Empty>}
    </>
  );
}

function Page({ world, now, does, thread, up }: { world: World; now: number; does: Does; thread: ThreadId; up: boolean }) {
  // (not asked for yet: with the number it gets then, so that the box somebody already types in stays the same one)
  const open: Open = world.open ?? { thread, by: thread, view: (world.asks ?? 0) + 1, asked: true };
  const row = find(world.threads, thread);
  const state = open.state;
  const koala = row?.koala === true;
  const title = koala ? "koala" : row ? nameOf(row) : (state?.title ?? "");
  const agent = state?.agent ?? row?.agent;
  const total = state?.files?.reduce((sum, f) => ({ added: sum.added + (f.added ?? 0), removed: sum.removed + (f.removed ?? 0) }), { added: 0, removed: 0 });
  return (
    <>
      <Top title={title} back={{ at: "list", ...(row && !koala && { project: row.project }) }} pic={agent && <Logo agent={agent} />} who={koala ? undefined : [agent, row?.worktree].filter(Boolean).join(" · ") || undefined}>
        {total && total.added + total.removed > 0 && <Go class="nums" to={{ at: "changes", thread }}>Changes <ins>+{total.added}</ins> <del>−{total.removed}</del></Go>}
      </Top>
      {open.refused && !open.entries ? <Refused open={open} does={does} whole /> : <Thread key={open.view} open={open} koala={koala} now={now} ask={does.ask} up={up} desk={does.desk} />}
      {open.refused && open.entries && <Refused open={open} does={does} />}
      {row?.state === "failed" && state?.busy === false && !open.refused && <p class="band"><b>✕ {agent} ended before it was done.</b> What it wrote is kept. A message starts it again from here.</p>}
      {shut(open) === undefined && <Composer key={`box ${open.view}`} open={open} box={does.desk.box(open.thread)} desk={does.desk} up={up} name={koala ? "koala" : (agent ?? "the agent")} />}
    </>
  );
}

/** Why there is nothing here to write to. */
const shut = (open: Open): string | undefined => (open.refused?.code === "gone" || open.refused?.code === "occupied" ? open.refused.code : undefined);

function Refused({ open, does, whole = false }: { open: Open; does: Does; whole?: boolean }) {
  const code = open.refused?.code;
  const [title, why, button] =
    code === "gone" ? ["This thread is no longer here", "Its conversation or its folder was removed, or it moved. Your other threads are in the list.", undefined]
    : open.refused?.taken ? ["This thread is open on your phone or in another app", "Close it there to go on here.", "Try again"]
    : code === "occupied" ? ["This thread is open in another window", "Or on your phone. Only one of them can follow it at a time.", "Use it here"]
    : ["This thread can’t be shown now", open.refused?.error, "Try again"];
  const act = button && <button class="plain" onClick={() => does.open(open.thread, code === "occupied" && !open.refused?.taken)}>{button}</button>;
  const held = does.desk.held(open.thread, whole).map((h) => <Left key={h.text} {...h} />);
  return whole ? <Empty title={title ?? ""}><p>{why}</p>{act}{held}</Empty> : <div class="band"><div role="status"><b>{title}.</b> {why} {act}</div>{held}</div>;
}

/** Words that stand only in this window, to take along: not in a box, for nothing can be written here. */
function Left({ text, maybe, going }: Held) {
  const [copied, setCopied] = useState<boolean>();
  const copy = (): void => void Promise.resolve().then(() => navigator.clipboard.writeText(text)).then(() => setCopied(true), () => setCopied(false));
  return (
    <div class="own">
      <p>
        <b>{going ? "This may have been sent." : "Not sent."}</b> {going ? "Look in the other window before you send it again." : maybe ? "These words may be in the other window already." : "These words are only in this window."}{" "}
        <button class="plain" onClick={copy}>Copy</button> <span role="status">{copied === undefined ? "" : copied ? "Copied" : "This browser doesn’t allow it. Select the words instead."}</span>
      </p>
      <blockquote tabIndex={0} aria-label="Words from this window">{text}</blockquote>
    </div>
  );
}

function Lost({ status, known, retry }: { status: Status; known: boolean; retry: () => void }) {
  if (status.at === "full") return <div class="notice" role="status">{status.why} <button class="plain" onClick={retry}>Use this window</button></div>;
  if (status.at !== "lost") return null;
  const since = new Date(status.since).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return (
    <div class={known ? "notice late" : "notice"} role="status">
      {known ? <><b>Connection lost.</b> What you see is from {since}. </> : <b>Not connected. </b>}
      {status.why ?? <>What you write is kept here. It comes back by itself.</>}{" "}
      <button class="plain" onClick={retry}>Try now</button>
    </div>
  );
}

/** The window's title says who waits, for one that looks at another tab. */
export function titleOf({ world, route }: Shown): string {
  const waits = (world.threads ?? []).filter((t) => t.state === "asks");
  const [one] = waits;
  if (one) return `◆ ${waits.length === 1 ? (one.koala ? "koala" : nameOf(one)) : `${waits.length} threads`} ${waits.length === 1 ? "waits" : "wait"} for you · mallee`;
  const thread = threadOf(route);
  const row = thread === undefined ? undefined : find(world.threads, thread);
  return row ? `${row.koala ? "koala" : nameOf(row)} · mallee` : "mallee";
}
