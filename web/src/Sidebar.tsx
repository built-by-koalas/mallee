import type { Link } from "./link.ts";
import { Panel } from "./switch/Panel.tsx";
import { offered, type Choice } from "./switch/logic.ts";
import { createContext, Fragment, type ComponentChildren } from "preact";
import { useContext, useEffect, useState } from "preact/hooks";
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

const Marking = createContext<((row: Row) => ComponentChildren) | undefined>(undefined);

export function Sidebar(props: { runs: readonly import("./wire.ts").FactoryRun[]; agents: World["agents"]; ask: Link["ask"]; threads: readonly Row[] | undefined; projects: readonly string[]; machines: World["machines"]; came: Came; open: ThreadId | undefined; host: string | undefined; now: Date; route: Route; onAdd: () => void; /** the start page of a narrow window, which has no room beside the list */ over?: ComponentChildren }) {
  const { threads, open, host, now, route } = props;
  const [marked, mark] = useState<Row[]>();
  const [panel, show] = useState(false);
  const [report, tell] = useState<string[]>([]);
  const [busy, working] = useState(false);
  const agents = offered(props.agents ?? []);
  const selected = marked ?? [];
  useEffect(() => {
    if (!selected.length) return;
    const key = (e: KeyboardEvent) => {
      if (e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey && e.key.toLowerCase() === "p" && !document.querySelector("dialog[open]")) {
        e.preventDefault();
        e.stopImmediatePropagation();
        show(true);
      }
    };
    addEventListener("keydown", key, true);
    return () => removeEventListener("keydown", key, true);
  }, [marked]);
  const change = async (to: Choice) => {
    show(false);
    mark(undefined);
    working(true);
    tell([]);
    try {
      for (const row of selected) {
        const { thread, agent, model, effort } = row;
        const answer = await props.ask("switch_marked", { thread, from: { agent, model, effort }, agent: to.agent, model: to.model }, crypto.randomUUID());
        tell((lines) => [...lines, `${nameOf(row)}: ${"error" in answer ? answer.error : answer.result.said}`]);
      }
    } finally { working(false); }
  };
  const check = (row: Row) => marked && row.live && row.machine === host && (
    <input type="checkbox" aria-label={`Mark ${nameOf(row)}`} checked={marked.some((r) => r.thread === row.thread)}
      onChange={(e) => mark(e.currentTarget.checked ? [...marked, row] : marked.filter((r) => r.thread !== row.thread))} />
  );
  const waits = (threads?.filter((t) => t.state === "asks").length ?? 0) + props.runs.filter(r => r.ask).length;
  const some = threads !== undefined && threads.length > 0;
  const all = threads && list(threads, now, props.projects);
  const [first, ...later] = all ? parts(all, props.came) : [];
  const older = all && olderOn(props.machines, host);
  const koalas = (of: Node[]) => of.map((n) => <ThreadRow key={n.row.thread} node={n} open={open} host={host} depth={0} koala />);
  const its = (of: Project[]) => of.map((p) => <Its key={p.name} project={p} open={open} host={host} anew={route.at === "new" && route.project === p.name} />);
  return (
    <Marking.Provider value={check}>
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
            {(some || props.runs.length > 0) && <Go class="row" to={{ at: "inbox" }} current={route.at === "inbox" && "page"}>
              <Icon of="inbox" /><span class="name">Inbox</span>
              {waits > 0 && <><span class="count">{waits}</span><Glyph state="asks" /></>}
            </Go>}
            {/* (limits and what was used are there without a thread too) */}
            <Go class="row" to={{ at: "apps" }} current={route.at === "apps" && "page"}><Icon of="stack" /><span class="name">Apps</span></Go>
            <Go class="row" to={{ at: "usage" }} current={route.at === "usage" && "page"}>
              <Icon of="usage" /><span class="name">Usage</span>
            </Go>
            {some && <FindRow />}
            </div>
            {some && <StopRow />}
            {some && agents.length > 0 && <button class="row" disabled={busy} onClick={() => { mark(marked ? undefined : []); tell([]); }}>
              <Icon of={marked ? "close" : "agents"} /><span class="name">{busy ? "Switching…" : marked ? "Cancel selection" : "Switch models…"}</span>
            </button>}
            {selected.length > 0 && <button class="row" onClick={() => show(true)}><Icon of="agents" />Switch {selected.length} marked · Ctrl+P</button>}
            {report.length > 0 && <div role="status">{report.map((line) => <p key={line}>{line}</p>)}</div>}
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
    {panel && selected[0] && <Panel count={selected.length} now={{ runs: {agent: selected[0].agent, model: "", effort: ""}, at: "rests", terminal: 0, background: 0 }}
      agents={agents} commands={[]} threads={[]} acts={[]} onSwitch={(_, to) => void change(to)} onClose={() => show(false)}
      onBack={() => show(false)} onAct={() => show(false)} onCommand={() => show(false)} onThread={() => show(false)} />}
    </Marking.Provider>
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
  const check = useContext(Marking);
  const glyph = <Glyph state={stands} held={row.held} />;
  return (
    <>
      <div class="line" style={{ paddingLeft: `${depth * 16}px` }}>
        {check?.(row)}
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

import type { SideRow, SideGroup } from "./wire.ts";
import { Mark } from "./TabRow.tsx";
import { Opening } from "./ui/Pane.tsx";

export function Projects({rows,problem,retry,waiting,active,group,groupBy,select,fold,visit,hide}:{
  rows:SideRow[]|undefined;problem:string;retry:()=>void;waiting:number;active:string|undefined;group:SideGroup;groupBy:(group:SideGroup)=>void;
  select:(row:SideRow)=>void;fold:(row:SideRow)=>void;visit:(name:string)=>void;hide:(()=>void)|undefined;
}) {

  return <nav class="frame-side" aria-label="Projects" onKeyDown={e=>{
    const buttons=[...e.currentTarget.querySelectorAll<HTMLButtonElement>("button")];
    const i=buttons.indexOf(e.target as HTMLButtonElement);
    const next=({j:i+1,k:i-1,ArrowDown:i+1,ArrowUp:i-1,g:0,G:buttons.length-1} as Record<string,number>)[e.key];
    if(next!==undefined){e.preventDefault();buttons[next]?.focus()}
    if(e.key==="l"){e.preventDefault();buttons[i]?.click()}
  }}>
    <div class="frame-search"><FindRow label="Search"/>{hide && <button class="frame-icon" aria-label="Hide sidebar" onClick={hide}><Icon of="close"/></button>}</div>
    <button onClick={()=>visit("inbox")}><Icon of="inbox"/>Inbox{waiting>0 && <span class="frame-count"><Mark state="asks"/> {waiting}</span>}</button>
    <button onClick={()=>visit("koala")}><Koala thinks={false}/>koala</button>
    <div class="frame-tree">
      <div class="frame-heading">{group==="project"?"Projects":"Threads"}
        <button class="frame-icon" aria-label={group==="project"?"Group by state":"Group by project"} onClick={()=>groupBy(group==="project"?"state":"project")}><Icon of="updown"/></button>
      </div>
      {problem&&<p class="pane-state" role="status">{problem} <button onClick={retry}>Try again</button></p>}
      {!rows?(!problem&&<Opening text="Loading projects…"/>):rows.filter(r=>!r.hidden).map(r=>{
        const branch=["project","worktree","heading","more"].includes(r.kind);
        return <button key={r.id} class={"frame-"+r.kind} style={{paddingInlineStart:8+12*r.depth}}
          aria-current={!!active && active===r.address} title={r.name} aria-expanded={branch?!r.folded:undefined}
          onClick={()=>branch?fold(r):select(r)} onKeyDown={e=>{if(e.key==="h"&&branch&&!r.folded)fold(r)}}>
          {branch?<span aria-hidden="true">{r.folded?"▸":"▾"}</span>:r.agent?<Logo agent={r.agent}/>:<Icon of={r.kind==="new"?"plus":r.kind==="note"?"files":"box"}/>}
          <Mark state={r.state}/><span class="frame-name">{r.name}</span>{r.kind==="new"?<small>Project</small>:r.note && <small>{r.note}</small>}
        </button>
      })}
    </div>
    {(["notes","apps","designs","machines","settings"] as const).map(page=><button key={page} onClick={()=>visit(page)}>
      <Icon of={({notes:"files",apps:"box",designs:"canvas",machines:"laptop",settings:"sun"} as const)[page]}/>{page[0]!.toUpperCase()+page.slice(1)}
    </button>)}
  </nav>
}
