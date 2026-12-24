import { Fragment, type ComponentChildren } from "preact";
import { list, olderOn, parts, type Came, type Node } from "./list.ts";
import { FindRow, KeysButton, TellButton } from "./find/Day.tsx";
import { StopRow } from "./stop/Stop.tsx";
import { turnList, turnTheme } from "./looks.ts";
import { Glyph, Icon } from "./Marks.tsx";
import { Branch, Project } from "./tree/Branch.tsx";
import { grow } from "./tree/tree.ts";
import { Rows } from "./pieces/Empty.tsx";
import { Go } from "./Go.tsx";
import type { Route } from "./route.ts";
import type { Row, ThreadId } from "./wire.ts";
import type { World } from "./world.ts";

export function Sidebar(props: { threads: readonly Row[] | undefined; projects: readonly string[]; machines: World["machines"]; came: Came; open: ThreadId | undefined; host: string | undefined; now: Date; route: Route; onAdd: () => void; /** the start page of a narrow window, which has no room beside the list */ over?: ComponentChildren }) {
  const { threads, open, host, now, route } = props;
  const waits = threads?.filter((t) => t.state === "asks").length ?? 0;
  const some = threads !== undefined && threads.length > 0;
  const all = threads && list(threads, now, props.projects);
  const [first, ...later] = all ? parts(all, props.came) : [];
  const older = all && olderOn(props.machines, host);
  const look = { open, host };
  const koalas = (of: Node[]) => of.map((n) => <Branch key={n.row.thread} node={n} look={look} koala />);
  const its = (of: Parameters<typeof grow>[0]) => grow(of, open).map((t) => <Project key={t.name} trunk={t} look={look} />);
  // (New thread once: in the project of the open thread, else where New thread stands already)
  const here = threads?.find((t) => t.thread === open)?.project ?? (route.at === "new" ? route.project : undefined);
  return (
    <nav class="side" aria-label="Threads">
      <div class="head">
        <b class="name">mallee</b>
        <button type="button" class="tic hide" aria-label="Hide the list" title="Hide the list" onClick={turnList}><Icon of="sidebar" /></button>
      </div>
      <div class={props.over ? "list scroll" : "list"}>
        {!all && <Rows count={8} label="Reading your threads" />}
        {all && (
          <div class="part">
            {/* (a narrow window: the start page's box first, then what waits, and these in one row) */}
            {props.over}
            <div class={props.over ? "gl-nav" : undefined}>
            {some && <Go class="row" to={{ at: "inbox" }} current={route.at === "inbox" && "page"}>
              <Icon of="inbox" /><span class="name">Inbox</span>
              {waits > 0 && <><span class="count">{waits}</span><Glyph state="asks" /></>}
            </Go>}
            {/* (limits and what was used are there without a thread too) */}
            <Go class="row" to={{ at: "usage" }} current={route.at === "usage" && "page"}>
              <Icon of="usage" /><span class="name">Usage</span>
            </Go>
            {some && <FindRow />}
            </div>
            <Go class="row" to={{ at: "new", ...(here !== undefined && here !== "" && { project: here }) }} current={route.at === "new" && "page"}>
              <Icon of="plus" /><span class="name">New thread</span>
            </Go>
            {some && <StopRow />}
            {first && koalas(first.koalas)}
          </div>
        )}
        {all && (
          <>
            <h2>Projects</h2>
            {first && its(first.projects)}
            <button type="button" class="row quiet" aria-haspopup="dialog" onClick={props.onAdd}><Icon of="plus" /><span class="name">Add a folder…</span></button>
            {later.map((l, i) => <Fragment key={i}>{koalas(l.koalas)}{its(l.projects)}</Fragment>)}
            {older !== undefined && <p class="elsewhere">{older}</p>}
          </>
        )}
      </div>
      <div class="foot">
        <KeysButton />
        <TellButton />
        <button type="button" class="tic" aria-label="Light or dark" title="Light or dark" onClick={turnTheme}><Icon of="sun" /></button>
      </div>
    </nav>
  );
}

export { placeOf } from "./tree/Branch.tsx";
