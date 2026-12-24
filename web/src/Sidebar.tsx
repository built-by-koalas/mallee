import { Fragment, type ComponentChildren } from "preact";
import { useContext, useState } from "preact/hooks";
import { holds, list, nameOf, olderOn, parts, wants, type Came, type Node, type Project } from "./list.ts";
import { Dots, FindRow, KeysButton, Named, TellButton } from "./find/Day.tsx";
import { StopRow } from "./stop/Stop.tsx";
import { turnList, turnTheme } from "./looks.ts";
import { Glyph, Icon, Koala, Live, Logo } from "./Marks.tsx";
import { Rows } from "./pieces/Empty.tsx";
import { Go } from "./Go.tsx";
import type { Route } from "./route.ts";
import type { Row, RowState, ThreadId } from "./wire.ts";
import type { World } from "./world.ts";

/** So many of the earlier threads are drawn at first, and with each press more. */
const SOME = 50;

export function Sidebar(props: { threads: readonly Row[] | undefined; projects: readonly string[]; machines: World["machines"]; came: Came; open: ThreadId | undefined; host: string | undefined; now: Date; route: Route; onAdd: () => void; /** the start page of a narrow window, which has no room beside the list */ over?: ComponentChildren }) {
  const { threads, open, host, now, route } = props;
  const waits = threads?.filter((t) => t.state === "asks").length ?? 0;
  const some = threads !== undefined && threads.length > 0;
  const all = threads && list(threads, now, props.projects);
  const [first, ...later] = all ? parts(all, props.came) : [];
  const older = all && olderOn(props.machines, host);
  const koalas = (of: Node[]) => of.map((n) => <ThreadRow key={n.row.thread} node={n} open={open} host={host} depth={0} koala />);
  const its = (of: Project[]) => of.map((p) => <Its key={p.name} project={p} open={open} host={host} anew={route.at === "new" && route.project === p.name} />);
  return (
    <nav class="side" aria-label="Threads">
      <div class="head">
        <b class="name">mallee</b>
        <button type="button" class="tic hide" aria-label="Hide the list" title="Hide the list" onClick={turnList}><Icon of="sidebar" /></button>
      </div>
      <div class="list">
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

function Its({ project, open, host, anew }: { project: Project; open: ThreadId | undefined; host: string | undefined; anew: boolean }) {
  const name = project.name || "Other folders";
  return (
    <section aria-label={name}>
      <div class="row folder"><Icon of="folder" /><h3 class="name" title={name}>{name}</h3></div>
      {project.days.map((day) => (
        day.name === "Earlier" ? <Earlier key={day.name} threads={day.threads} open={open} host={host} /> : (
          <div key={day.name}>
            <h4>{day.name}</h4>
            <ul>{day.threads.map((n) => <li key={n.row.thread}><ThreadRow node={n} open={open} host={host} depth={0} /></li>)}</ul>
          </div>
        )
      ))}
      {project.name !== "" && !project.again && <Go class="row thread new" to={{ at: "new", project: project.name }} current={anew && "page"}><Icon of="plus" /><span class="name">New thread</span></Go>}
    </section>
  );
}

/** Folded, unless the open thread is one of them. */
function Earlier({ threads, open, host }: { threads: Node[]; open: ThreadId | undefined; host: string | undefined }) {
  const [unfolded, unfold] = useState<boolean>();
  const [some, setSome] = useState(SOME);
  const its = open === undefined ? -1 : threads.findIndex((n) => holds(n, open));
  const shown = unfolded ?? its >= 0;
  const to = Math.max(some, its + 1);
  return (
    <>
      <button type="button" class="row earlier" aria-expanded={shown} onClick={() => unfold(!shown)}>
        <span class="name">Earlier</span><span class="count">{threads.length}</span><Icon of="right" />
      </button>
      {shown && <ul>{threads.slice(0, to).map((n) => <li key={n.row.thread}><ThreadRow node={n} open={open} host={host} depth={0} /></li>)}</ul>}
      {shown && to < threads.length && <button type="button" class="row earlier" onClick={() => setSome(to + SOME)}><span class="name">Show {Math.min(SOME, threads.length - to)} more</span></button>}
    </>
  );
}

/** Where a thread's agent works, as New thread says it. */
export const placeOf = (row: Row): string => (row.worktree === "" ? `In ${row.project} itself` : `Own copy of ${row.project}`);

function ThreadRow({ node, open, host, depth, koala = false }: { node: Node; open: ThreadId | undefined; host: string | undefined; depth: number; koala?: boolean }) {
  const [folded, fold] = useState(false);
  const { row, subs } = node;
  const name = koala ? "koala" : nameOf(row);
  const shown: RowState = row.muted && row.state === "unread" ? "idle" : row.state;
  const stands = folded ? wants(node) : shown;
  const live = useContext(Live);
  const glyph = <Glyph state={stands} held={row.held} />;
  return (
    <>
      <div class="line" style={{ paddingLeft: `${depth * 16}px` }}>
        {subs.length > 0 && (
          <button class="fold" aria-expanded={!folded} aria-label={`Helpers of ${name}`} onClick={() => fold(!folded)}>
            <Icon of="right" />
          </button>
        )}
        <Named row={row} where="list"><Go class={`row thread ${shown}`} to={{ at: "thread", thread: row.thread }} current={row.thread === open && "page"}>
          {koala ? <Koala thinks={row.state === "working"} /> : <><Logo agent={row.agent} />{glyph}</>}
          <span class="name" title={name}>
            {name}{koala && row.project !== "" && <span class="count"> {row.project}</span>}
            {row.thread === open && !koala && row.parent === undefined && row.project !== "" && <small title={row.worktree || undefined}>{placeOf(row)}</small>}
          </span>
          {host !== undefined && row.machine !== host && <span class="count">{row.machine}</span>}
          {row.pinned && <span class="count" title="Pinned to the top">pinned</span>}
          {row.muted && <span class="count" title="Muted: no unread mark">muted</span>}
          {!live && stands === "working" && <span class="count">not connected</span>}
          {koala && glyph}
        </Go></Named>
        <Dots row={row} />
      </div>
      {subs.length > 0 && !folded && (
        <ul class="subs">{subs.map((n) => <li key={n.row.thread}><ThreadRow node={n} open={open} host={host} depth={depth + 1} /></li>)}</ul>
      )}
    </>
  );
}
