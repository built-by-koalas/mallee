import { Go, Going } from "./Go.tsx";
import type { Status } from "./link.ts";
import { nameOf } from "./list.ts";
import { Icon, Logo } from "./Marks.tsx";
import { Empty } from "./pieces/Empty.tsx";
import type { Route } from "./route.ts";
import { Sidebar } from "./Sidebar.tsx";
import { Thread } from "./Thread.tsx";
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
  const project = route.at === "list" ? route.project : row?.project;
  return (
    <Going.Provider value={does.go}>
      <div class="frame" data-at={world.threads?.length === 0 ? "none" : route.at}>
        <button class="skip" onClick={() => document.querySelector<HTMLElement>(".main .scroll, .main h1")?.focus()}>Skip the list</button>
        <Sidebar threads={world.threads} project={project} open={open?.thread} host={world.host} now={new Date(now)} />
        <main class="main">
          {route.at === "thread" ? <Page {...{ world, now, does }} thread={route.thread} /> : <Choose world={world} />}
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
      {world.threads?.length === 0 && <Empty title="No threads yet">Start an agent in a project with <code>mallee</code> in a terminal. Its thread shows here at once.</Empty>}
    </>
  );
}

function Page({ world, now, does, thread }: { world: World; now: number; does: Does; thread: ThreadId }) {
  const open: Open = world.open ?? { thread, by: thread, asked: true };
  const row = find(world.threads, thread);
  const state = open.state;
  const koala = row?.koala === true;
  const title = koala ? "koala" : row ? nameOf(row) : (state?.title ?? "");
  const agent = state?.agent ?? row?.agent;
  const total = state?.files?.reduce((sum, f) => ({ added: sum.added + (f.added ?? 0), removed: sum.removed + (f.removed ?? 0) }), { added: 0, removed: 0 });
  return (
    <>
      <header class="top">
        <Go class="back" to={{ at: "list", ...(row && !koala && { project: row.project }) }} label="All threads"><Icon of="back" /></Go>
        <h1 tabIndex={-1}>{title}</h1>
        {agent && <span class="count">· {agent}</span>}
      </header>
      {open.refused && !open.entries ? <Refused open={open} does={does} whole /> : <Thread key={open.thread} open={open} koala={koala} now={now} />}
      {open.refused && open.entries && <Refused open={open} does={does} />}
      <footer class="bar">
        {row && !koala && (
          <span class="place"><Icon of="folder" /> <span>{[row.project, row.worktree].filter(Boolean).join(" / ")}</span></span>
        )}
        {total && total.added + total.removed > 0 && <span class="nums"><ins>+{total.added}</ins> <del>−{total.removed}</del></span>}
        <span class="space" />
        {agent && <span class="place"><Logo agent={agent} /> {[agent, state?.model ?? row?.model].filter(Boolean).join(" · ")}</span>}
      </footer>
    </>
  );
}

function Refused({ open, does, whole = false }: { open: Open; does: Does; whole?: boolean }) {
  const code = open.refused?.code;
  const [title, why, button] =
    code === "gone" ? ["This thread is no longer here", "Its conversation or its folder was removed, or it moved. Your other threads are in the list.", undefined]
    : code === "occupied" ? ["This thread is open in another window", "Or on your phone. Only one of them can follow it at a time.", "Use it here"]
    : ["This thread can’t be shown now", open.refused?.error, "Try again"];
  const act = button && <button class="plain" onClick={() => does.open(open.thread, code === "occupied")}>{button}</button>;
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
  const row = route.at === "thread" ? find(world.threads, route.thread) : undefined;
  return row ? `${row.koala ? "koala" : nameOf(row)} · mallee` : "mallee";
}
