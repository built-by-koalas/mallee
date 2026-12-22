import { Changes } from "./changes/Changes.tsx";
import { Go, Going } from "./Go.tsx";
import { Inbox } from "./inbox/Inbox.tsx";
import type { Link, Status } from "./link.ts";
import { Composer } from "./Composer.tsx";
import type { Desk, Start as Params } from "./desk.ts";
import { nameOf } from "./list.ts";
import { Logo } from "./Marks.tsx";
import { New } from "./New.tsx";
import { Empty } from "./pieces/Empty.tsx";
import { threadOf, type Route } from "./route.ts";
import { Sidebar } from "./Sidebar.tsx";
import { Start } from "./start/Start.tsx";
import { Thread } from "./Thread.tsx";
import { Top } from "./Top.tsx";
import type { ThreadId } from "./wire.ts";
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
        <Empty title="Open mallee again">
          This window’s address no longer fits: mallee was started again since, or the address was opened without its key. Run <code>mallee web</code> in a terminal. It opens the right one.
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
      <div class="frame" data-at={none && route.at === "list" ? "none" : route.at}>
        <button class="skip" onClick={() => document.querySelector<HTMLElement>(".main .scroll, .main h1")?.focus()}>Skip the list</button>
        <Sidebar threads={world.threads} project={project} open={open?.thread} host={world.host} now={new Date(now)} at={route.at} />
        <main class="main">
          {route.at === "thread" ? <Page {...{ world, now, does, up }} thread={route.thread} />
            : route.at === "changes" ? <Changes thread={open?.thread ?? route.thread} title={row ? nameOf(row) : ""} ask={does.ask} up={up && open?.asked === false} mark={JSON.stringify(open?.state?.files ?? [])} />
            : route.at === "inbox" ? <Inbox threads={world.threads} now={new Date(now)} />
            : route.at === "new" ? <New project={route.project} rows={world.threads ?? []} host={world.host} ask={does.ask} up={up} desk={does.desk} onStart={does.start} />
            : route.at === "start" || (none && route.at === "list") ? <Start agents={world.agents} ask={does.ask} up={up} go={does.go} />
            : <Choose world={world} />}
        </main>
        <Lost status={status} known={world.threads !== undefined} retry={does.retry} />
      </div>
    </Going.Provider>
  );
}

function Choose({ world }: { world: World }) {
  return (
    <>
      <div class="top" />
      {world.threads && world.threads.length > 0 && <Empty title="Choose a thread">Your threads stand on the left. What one says there shows here as it comes.</Empty>}
    </>
  );
}

function Page({ world, now, does, thread, up }: { world: World; now: number; does: Does; thread: ThreadId; up: boolean }) {
  const open: Open = world.open ?? { thread, by: thread, asked: true };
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
      {open.refused && !open.entries ? <Refused open={open} does={does} whole /> : <Thread key={open.thread} open={open} koala={koala} now={now} ask={does.ask} up={up} desk={does.desk} />}
      {open.refused && open.entries && <Refused open={open} does={does} />}
      {row?.state === "failed" && state?.busy === false && !open.refused && <p class="band"><b>✕ {agent} ended before it was done.</b> What it wrote is kept. A message starts it again from here.</p>}
      {shut(open) === undefined && <Composer key={`box ${open.thread}`} open={open} box={does.desk.box(open.thread)} desk={does.desk} up={up} name={koala ? "koala" : (agent ?? "the agent")} />}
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
  return whole ? <Empty title={title ?? ""}><p>{why}</p>{act}</Empty> : <div class="band" role="status"><b>{title}.</b> {why} {act}</div>;
}

function Lost({ status, known, retry }: { status: Status; known: boolean; retry: () => void }) {
  if (status.at === "full") return <div class="notice" role="status">{status.why} <button class="plain" onClick={retry}>Use this window</button></div>;
  if (status.at !== "lost") return null;
  const since = new Date(status.since).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return (
    <div class={known ? "notice late" : "notice"} role="status">
      {known ? <><b>Connection lost.</b> What you see is from {since}. </> : <b>Not connected. </b>}
      {status.why ?? <>Is <code>mallee web</code> still running in its terminal? It comes back by itself.</>}{" "}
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
