import { Opening } from "./ui/Pane.tsx";
import {Machines} from "./ui/Machines.tsx";
import type { VNode } from "preact";
import { Added } from "./Added.tsx";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { Day, Dots, Named } from "./find/Day.tsx";
import { Go, Going } from "./Go.tsx";
import { sameFile } from "./changes/changes.ts";
import { FileLeads } from "./pieces/Cards.tsx";
import { useFactories } from "./inbox/Factory.tsx";
import { Inbox } from "./inbox/Inbox.tsx";
import { opensHere } from "./inbox/inbox.ts";
import { Builder } from "./Builder.tsx";
import { Frame } from "./Frame.tsx";
import { Shell } from "./Shell.tsx";
import { Apps } from "./Apps.tsx";
import { Usage } from "./usage/Usage.tsx";
import type { Hears, Link, Status } from "./link.ts";
import { mayWrite, NEW, Desk, type Held, type Start as Params } from "./desk.ts";
import { nameOf, type Came } from "./list.ts";
import { Glyph, Icon, Live, Logo } from "./Marks.tsx";
import { New } from "./New.tsx";
import { Empty } from "./pieces/Empty.tsx";
import { threadOf, type Route } from "./route.ts";
import { placeOf, Sidebar } from "./Sidebar.tsx";
import { FolderDialog } from "./start/FolderDialog.tsx";
import { Start } from "./start/Start.tsx";
import { resolveOs, terminalSteps } from "./start/logic.ts";
import { Top } from "./Top.tsx";
import { Answer } from "./answer/Answer.tsx";
import { Back } from "./back/Back.tsx";
import { Glance } from "./inbox/Glance.tsx";
import { Box, Talk } from "./talk/Talk.tsx";
import { useStory } from "./Story.tsx";
import { Mode } from "./talk/Mode.tsx";
import { Work } from "./work/Work.tsx";
import { CLOSED, stands, toggle, type Side } from "./work/work.ts";
import { Split } from "./ui/Split.tsx";
import { Tip } from "./ui/Tip.tsx";
import { Copy, Unsaid } from "./Unsaid.tsx";
import { offered } from "./switch/logic.ts";
import type { Switcher } from "./switch/Panel.tsx";
import type { Row, ThreadId, ThreadKey } from "./wire.ts";
import { session } from "./store.ts";
import { apply, ask, refuse, endedEarly, find, type Open, type World, unasked } from "./world.ts";

export interface Shown {
  world: World;
  status: Status;
  route: Route;
  /** Those of this computer, also without a thread. */
  projects: readonly string[];
  /** The threads, once the list can be drawn. */
  listed: readonly Row[] | undefined;
  came: Came;
  now: number;
}

export interface Does {
  shells?:Link["shells"];
  pane?(hears:Hears,signal:AbortSignal):Link|undefined;
  /** `instead`: Back doesn't come to the page that is left. */
  go(to: Route, instead?: boolean): void;
  /** "Go on" for one that ended early, from the inbox. */
  goOn(thread: ThreadId): void;
  retry(): void;
  ask: Link["ask"];
  desk: Desk;
  /** Missing where agent and model can't be switched from here. */
  switcher?: (open: Open, row: Row | undefined) => Switcher | undefined;
  start(params: Params, began?: (thread:string)=>void): void;
  /** Opens the thread again. `take`: also where another window has it. */
  open(thread: ThreadId, take: boolean): void;
  /** On the start page: opens this one thread for its question alone, not marked read; undefined lets it go. */
  glance(thread: ThreadId | undefined): void;
}

export function App({ world, status, route, projects, listed, came, now, does }: Shown & { does: Does }) {
  const [adds, setAdds] = useState(false);
  const [side, setSide] = useState<Side>(CLOSED);
  const narrow = useMedia("(max-width: 720px)");
  /** room for the thread and its changes side by side */
  const wide = useMedia("(min-width: 1200px)");
  if (status.at === "key") {
    const terminal = terminalSteps(resolveOs(world.os));
    return (
      <main class="whole sheet">
        <Lands><h1 tabIndex={-1}>Go on in the new page</h1></Lands>
        <p class="lead">{status.why ?? "mallee was started again, or this address was already used. This page can’t reach it any more."}</p>
        {[...new Set([threadOf(route) ?? (route.at === "new" ? NEW : ""), ...does.desk.unsaved()])].map((thread) => <Unsaid key={thread} of={does.desk.unsaid(thread)} />)}
        <p class="lead">To open the new page:</p>
        <ol class="ways">
          <li><span>{terminal.lead}<b>{terminal.app}</b>. <small>{terminal.detail}</small></span></li>
          <li><span>Paste this into it and press Return.</span><code>mallee web</code><Copy text="mallee web" says="Copy" /></li>
          <li><span>Your browser opens it. <small>You can close this one.</small></span></li>
        </ol>
      </main>
    );
  }
  const open = world.open;
  const row = open && find(world.threads, open.thread);
  // (in the inbox and on the start page only its question is: a thread looked into there is not the open one)
  const here = route.at === "inbox" || route.at === "list" ? undefined : open;
  /** What is said from the changes joins the message being written to that thread. */
  const onSay = open && mayWrite(open) ? (words: string): void => {
    const { text } = does.desk.box(open.thread);
    does.desk.type(open.thread, text === "" ? words : `${text}\n${words}`);
  } : undefined;
  const up = status.at === "up";
  const builder = route.at === "build" && <Builder ask={does.ask} up={up} threads={(world.threads ?? []).map(t=>({id:t.thread,title:nameOf(t)}))} add={onSay} />;
  const runs = useFactories(does.ask, up, route.at === "inbox" || (!!world.newLayout && route.at==="changes"));
  const none = world.threads?.length === 0;
  // (also before the list is there, and without a connection: each page has its heading)
  const head = !narrow && <div class="top"><h1 class="hidden" tabIndex={-1}>mallee</h1></div>;
  const home = route.at === "list" && world.threads !== undefined && world.threads.length > 0 && (
    <>
      {head}
      <div class={narrow ? "gl-scroll" : "gl-scroll scroll"}>
        <New key={`home ${route.project}`} project={route.project} rows={world.threads} agents={world.agents} host={world.host} ask={does.ask} up={up} desk={does.desk} onStart={does.start}
          over={<Back ask={does.ask} up={up} />}
          // (no card in a narrow window: there the list scrolls this, and a card counts as seen only inside what really scrolls)
          under={<Glance threads={world.threads} nowMs={now} host={world.host} {...(!narrow && { answer: (row: Row) => <Answer thread={row.thread} world={world} does={does} up={up} now={now} /> })} />} />
      </div>
    </>
  );
  const remoteNew = route.at === "new" && route.machine !== undefined && (
    <div class="pane-state">
      <h2>New thread on {route.machine}</h2>
      <p>{route.project}</p>
      {!world.newLayout && <p>Open this project in Mallee’s terminal on {route.machine} to start a thread.</p>}
      {world.newLayout && route.project && <New key={`@${route.machine}/${route.project}`} remote={route.machine}
        project={`@${route.machine}/${route.project}`} rows={world.threads?.filter(r=>r.machine===route.machine)} agents={undefined} host={route.machine}
        ask={does.ask} up={up} desk={does.desk} onStart={does.start} />}
      {world.newLayout && <button class="b" onClick={()=>does.go({at:"machines"})}>Back to Machines</button>}
    </div>
  );
  return (
    <Going.Provider value={does.go}>
      <Live.Provider value={up}>
      <Day frame={!!world.newLayout} ask={does.ask} rows={world.threads} stopped={world.stopped} host={world.host} open={here?.thread} switches={does.switcher !== undefined || offered(world.agents ?? []).length > 0} up={up} go={does.go}>
      {world.newLayout ? <>
        <Frame {...{world, route, does, up, narrow, runs}} conversation={(id,second,source) => second
          ? <SecondConversation source={source} key={id} parent={does} thread={id} now={now}/>
          : <Page {...{world,now,does,up,source}} thread={id} />}
          begin={(draft,began) => <New key={draft.id} project={draft.project??undefined} {...(draft.provider&&{provider:draft.provider})} rows={world.threads} agents={world.agents} host={world.host} ask={does.ask} up={up} desk={does.desk} onStart={params=>does.start(params,began)} />}
          content={page => page === "remote-new" ? remoteNew : page === "unlisted" && open ? <Page {...{world, now, does, up}} thread={open.thread} />
            : page === "empty" && none && listed && projects.length===0 ?
            <div class="pane-state"><h2>No projects yet</h2>
              <p>A project is a folder your agents work in. It doesn't need git.</p>
              <button class="b" disabled={!up} onClick={()=>setAdds(true)}>Open a folder</button>
            </div>
            : page === "empty" && none && world.agents && !offered(world.agents).length ?
            <div class="pane-state"><h2>No agents here yet</h2>
              <p>Mallee works with claude, codex, agy, grok, opencode and pi.</p>
              <button class="b" onClick={()=>does.go({at:"start"})}>How to install one</button>
            </div>
            : page === "inbox" ? <Inbox runs={runs} threads={world.threads} now={new Date(now)} host={world.host} thread={route.at === "inbox" ? route.thread : undefined} open={open} refused={open?.refused && <Refused open={open} does={does} />} ask={does.ask} up={up} go={does.go} goOn={does.goOn} />
            : page === "usage" ? <Usage ask={does.ask} up={up} now={new Date(now)} />
            : page === "apps" ? <Apps route={route.at==="apps" ? route : {at:"apps"}} ask={does.ask} up={up} />
            : page === "build" ? <Builder ask={does.ask} up={up} threads={(world.threads ?? []).map(t=>({id:t.thread,title:nameOf(t)}))} add={onSay} />
            : page === "machines" ? <Machines world={world} does={does} up={up} add={()=>setAdds(true)}/>
            : page === "start" ? <Start {...(world.os && {os:world.os})} agents={world.agents} ask={does.ask} up={up} go={does.go} /> : undefined} />
        <FolderDialog open={adds} ask={does.ask} up={up} onClose={() => setAdds(false)} onAdded={(project) => { setAdds(false); does.go({ at: "new", project }); }} />
        {status.at==="updated"&&<div class="lost" role="alert" style={{left:0,top:0,zIndex:10}}>Mallee was updated. Reload to go on. <button class="b" onClick={()=>location.reload()}>Reload</button></div>}
        {status.at==="full"&&<Lost status={status} known={world.threads !== undefined} os={world.os} retry={does.retry} />}
      </> : <div class="frame" data-at={none && (route.at === "list" || route.at === "start") ? "none" : route.at} data-lost={status.at === "lost" || status.at === "full" || undefined}>
        <button class="skip" onClick={() => document.querySelector<HTMLElement>(".main .scroll, .main h1, .main")?.focus()}>Skip the list</button>
        <Sidebar runs={runs} agents={world.agents} ask={does.ask} over={narrow && !none ? home : undefined} threads={listed} projects={projects} machines={world.machines} came={came} open={here?.thread} host={world.host} now={new Date(now)} route={route} onAdd={() => setAdds(true)} />
        <main class="main" tabIndex={-1}>
          {route.at === "thread" || (route.at === "changes" && wide) ? <Beside
              talk={wide || route.at === "changes" || !stands(side, route.thread) ? <Page {...{ world, now, does, up }} thread={route.thread} works={{ open: stands(side, route.thread), turn: () => setSide(toggle(side, route.thread)) }} /> : undefined}
              files={route.at === "changes" || stands(side, route.thread) ? <Work {...(onSay && { onSay })} thread={open?.thread ?? route.thread} title={row ? nameOf(row) : (open?.state?.title ?? "")} ask={does.ask} up={up && open?.asked === false} mark={JSON.stringify(open?.state?.files ?? [])}
                {...(route.at === "changes" && route.file !== undefined && { file: route.file })}
                {...(route.at === "thread" && { side, onSide: setSide, agents: row ? [row, ...(open?.state?.helpers ?? [])] : [], entries: open?.entries ?? [], live: up && open?.state?.busy === true })} /> : undefined} />
            : route.at === "changes" ? <Work {...(onSay && { onSay })} thread={open?.thread ?? route.thread} title={row ? nameOf(row) : (open?.state?.title ?? "")} ask={does.ask} up={up && open?.asked === false} mark={JSON.stringify(open?.state?.files ?? [])} {...(route.file !== undefined && { file: route.file })} />
            : route.at === "inbox" ? <Inbox runs={runs} threads={world.threads} now={new Date(now)} host={world.host} thread={route.thread} open={open} refused={open?.refused && <Refused open={open} does={does} />} ask={does.ask} up={up} go={does.go} goOn={does.goOn} />
            : route.at === "build" ? route.thread && builder ? <Beside talk={<Page {...{world,now,does,up}} thread={route.thread} />} files={builder} /> : builder
            : route.at === "apps" ? <Apps route={route} ask={does.ask} up={up} />
            : route.at === "usage" ? <Usage ask={does.ask} up={up} now={new Date(now)} />
            : route.at === "new" ? remoteNew || <New key={`new ${route.project}`} project={route.project} rows={world.threads} agents={world.agents} host={world.host} ask={does.ask} up={up} desk={does.desk} onStart={does.start} />
            : route.at === "start" || (none && route.at === "list") ? <Start {...(world.os && { os: world.os })} agents={world.agents} ask={does.ask} up={up} go={does.go} />
            : route.at === "list" ? !narrow && (home || head) : null}
          {(route.at === "thread" || route.at === "changes") && up && open && !open.asked && !open.refused &&
            open.state?.cwd && open.state.machine === world.host && open.thread === route.thread &&
            <Shell key={open.thread} thread={open.thread} cwd={open.state.cwd} ask={does.ask} />}
        </main>
        <FolderDialog open={adds} ask={does.ask} up={up} onClose={() => setAdds(false)} onAdded={(project) => { setAdds(false); does.go({ at: "new", project }); }} />
        <Lost status={status} known={world.threads !== undefined} os={world.os} retry={does.retry} />
        <p class="hidden" role="status">{up && here && !here.refused ? hears(here, row) : ""}</p>
      </div>}
      </Day>
      </Live.Provider>
    </Going.Provider>
  );
}

/** For a screen reader, in a place that is always there: what the open thread's agent does. A question is read by its card. */
function hears(open: Open, row: Row | undefined): string {
  const { state, asked } = open;
  if (!state || asked || state.asks) return "";
  const name = row?.koala ? "koala" : state.agent;
  if (state.busy) return `${name} is working`;
  if (state.interrupted) return `${name} was stopped`;
  // Where nobody knows how it ended, nothing is claimed.
  const early = endedEarly(open, row);
  if (early === undefined) return "";
  return early ? `${name} ended before it was done` : row?.state === "asks" ? "" : `${name} is done`;
}

function useMedia(query: string): boolean {
  const [is, set] = useState(() => matchMedia(query).matches);
  useEffect(() => {
    const at = matchMedia(query);
    const to = (): void => set(at.matches);
    to();
    at.addEventListener("change", to);
    return () => at.removeEventListener("change", to);
  }, [query]);
  return is;
}

/** The thread at the left, what it changed at the right. A file's name in the thread leads to it. */
function Beside({ talk, files }: { /** undefined: a narrow window, where the work stands in its place */ talk: VNode | undefined; files: VNode | undefined }) {
  const right = useRef<HTMLDivElement>(null);
  const to = (said: string): void => {
    const card = [...right.current?.querySelectorAll<HTMLElement>(".ch-card") ?? []].find((c) => sameFile(said, c.getAttribute("aria-label") ?? ""));
    card?.scrollIntoView({ block: "start" });
    card?.querySelector<HTMLElement>("h2")?.focus({ preventScroll: true });
  };
  return (
    <Split
      left={talk && (
        // (a name in the agent's own words is code)
        <div class="beside-in" onClick={(e) => { const code = files && e.target instanceof Element && e.target.closest("code"); if (code) to(code.textContent ?? ""); }}>
          <FileLeads.Provider value={files && to}>{talk}</FileLeads.Provider>
        </div>
      )}
      right={files && <div class="beside-in" ref={right}>{files}</div>} />
  );
}

// Each stream can have one open conversation. Never send from pane two on pane one's link.
function SecondConversation({parent,thread,now,source}:{source:ThreadKey;parent:Does;thread:string;now:number}){
  const [view,set]=useState<{world:World;does:Does;up:boolean}>();
  const [error,fail]=useState("");
  useEffect(()=>{
    const controller=new AbortController();
    let world:World={}, up=false, ready=false;
    const draw=()=>{if(ready&&!controller.signal.aborted)set({world,does,up})};
    const open=(id:string,take:boolean)=>{
      if(controller.signal.aborted || !link)return;
      world=ask(world,id);
      const ticket=world.asks;
      draw();
      void link.ask("open",{thread:id,...(take&&{take:true})}).then(result=>{
        if("error" in result){world=refuse(world,ticket,result);draw()}
      });
    };
    const link=parent.pane?.({
      status(status){
        if(controller.signal.aborted)return;
        up=status.at==="up";
        if(up)open(thread,false);
        draw();
      },
      line(line){
        if(controller.signal.aborted)return;
        world=apply(world,line);
        desk.newLayout=!!world.newLayout;
        const current=world.open;
        if(line.event==="opened"&&current&&!current.asked)void desk.load(current.thread);
        if(line.event==="send_failed")desk.failed(line.thread??thread,line.error,line.key,line.typed);
        if(current)desk.look(current,endedEarly(current,find(world.threads,current.thread)));
        draw();
      }
    },controller.signal);
    if(!link){fail("A second conversation needs a live connection.");return}
    const key="mallee-pane-"+thread;
    const desk=new Desk(link.ask,draw,{read:()=>session.get(key),write:text=>session.set(key,text)},link.add);
    const does:Does={ask:link.ask,desk,open,retry:()=>link.retry(),go:parent.go,goOn:parent.goOn,start:parent.start,glance:parent.glance};
    ready=true;
    draw();
    return ()=>{desk.flush();controller.abort()};
  },[parent,thread]);
  if(error)return <p role="alert">{error}</p>;
  if(!view?.world.open)return <Opening key={thread} text="Opening the thread…"/>;
  return <Page {...view} source={source} now={now} thread={thread}/>;
}

function Page({ world, now, does, thread, up, works, source }: { source?:ThreadKey; world: World; now: number; does: Does; thread: ThreadId; up: boolean; works?: { open: boolean; turn(): void } }) {
  // (a narrow head keeps the title half of it: the changes go into "…", the work is its icon)
  const narrow = useMedia("(max-width: 720px)");
  const current = world.open ?? unasked(world, thread);
  const open = source && current.thread===thread ? {...current,source:{agent:source.agent,id:source.id,cwd:source.cwd}} : current;
  const story=useStory(open,does.ask,!!world.newLayout&&open.state?.machine===world.host,up);
  const row = find(world.threads, thread);
  const state = open.state;
  const koala = row?.koala === true;
  const title = koala ? (world.newLayout ? "Koala · "+row.agent : "koala") : row ? nameOf(row) : (state?.title ?? "");
  const agent = state?.agent ?? row?.agent;
  const total = state?.files?.reduce((sum, f) => ({ added: sum.added + (f.added ?? 0), removed: sum.removed + (f.removed ?? 0) }), { added: 0, removed: 0 });
  const project = row ? (koala ? undefined : row.project) : (state?.project || undefined);
  // (as the terminal's head: how many others wait, and a way to one of them)
  const others = (world.threads ?? []).filter((r) => r.state === "asks" && r.thread !== thread && opensHere(r, world.host));
  return (
    <>
      <Top title={title} named={(h1) => <Named row={row} where="top">{h1}</Named>} back={{ at: "list", ...(project !== undefined && { project }) }} pic={<>{row && <Glyph state={row.state} />}{agent && <Logo agent={agent} />}</>} who={koala || !agent ? undefined : <>{agent}{row && row.project !== "" && <span class="wide"> · {placeOf(row)}</span>}{row?.worktree && row.worktree !== row.branch && row.worktree !== row.project && <> · <span title="Worktree">{row.worktree}</span></>}{row?.branch && <> · <span title="Branch">{row.branch}</span></>}{row && world.host !== undefined && row.machine !== world.host && ` · on ${row.machine}`}</>}>
        {state?.review && !(narrow && row) && (total && total.added + total.removed > 0
          ? <Tip words={`Changes, ${total.added} lines added, ${total.removed} removed`} keys="g r" side="bottom"><Go class="sign nums" to={{ at: "changes", thread }} label={`Changes, ${total.added} lines added, ${total.removed} removed`}><Icon of="changes" /><ins>+{total.added}</ins> <del>−{total.removed}</del></Go></Tip>
          : <Tip words="Changes" keys="g r" side="bottom"><Go class="sign nums" to={{ at: "changes", thread }} label="Changes"><Icon of="changes" /></Go></Tip>)}
        {others[0] && <Tip words={`${others.length} waiting`} keys="g n" side="bottom"><Go class="sign link waits" to={{ at: "thread", thread: others[0].thread }} label={`${others.length} waiting`}><span class="glyph asks" aria-hidden="true">◆</span>{others.length}</Go></Tip>}
        <Mode thread={thread} />
        {works && <Tip words={works.open ? "Close the work" : "Show the work"} side="bottom"><button type="button" class="tic sign works" aria-expanded={works.open} onClick={works.turn}><Icon of="work" /></button></Tip>}
        {row && <Dots row={row} changes={narrow && state?.review ? { label: total && total.added + total.removed > 0 ? `Changes +${total.added} −${total.removed}` : "Changes", go: () => does.go({ at: "changes", thread }) } : undefined} />}
      </Top>
      <Reading frame={!!world.newLayout}>
      {open.refused && !open.entries ? <Refused open={open} does={does} whole /> : <Talk story={story} key={open.view} open={open} koala={koala} now={now} ask={does.ask} up={up} desk={does.desk} failed={endedEarly(open, row) === true} />}
      {open.refused && open.entries && <Refused open={open} does={does} />}
      {/* (the box is gone with the thread: what waited for it is still shown, and said) */}
      {shut(open) !== undefined && <Kept files={does.desk.box(open.thread).waits} gone={shut(open) === "gone"} />}
      {shut(open) === undefined && <Box usage={story.page?.usage} key={`box ${open.view}`} open={open} switcher={does.switcher?.(open, row)} desk={does.desk} ask={does.ask} row={row} agents={world.agents} threads={world.threads} host={world.host} up={up} name={koala && !world.newLayout ? "koala" : (agent ?? "the agent")} failed={endedEarly(open, row) === true} />}
      </Reading>
    </>
  );
}

/** What had the keyboard is gone with the message box: it goes on here, at what came instead. */
function Lands({ children }: { children: VNode }) {
  const here = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    if (document.activeElement === document.body) here.current?.querySelector<HTMLElement>("[tabindex]")?.focus();
  }, []);
  return <span class="lands" ref={here}>{children}</span>;
}

function Kept({ files, gone }: { files: Parameters<typeof Added>[0]["files"]; gone: boolean }) {
  if (!files) return null;
  return (
    <>
      <Added files={files} label="Waiting to be added" />
      {gone && <p class="note bad" role="alert">Files can't be added to this thread.</p>}
    </>
  );
}

/** Why there is nothing here to write to. */
const shut = (open: Open): string | undefined => (open.refused?.code === "gone" || open.refused?.code === "occupied" ? open.refused.code : undefined);

function Refused({ open, does, whole = false }: { open: Open; does: Does; whole?: boolean }) {
  const code = open.refused?.code;
  const [title, why, button] =
    code==="gone" && does.desk.newLayout ? ["That isn't here any more.",undefined,"Back"]
    : code === "gone" ? ["This thread can’t be found on this computer any more", undefined, "Try again"]
    : open.refused?.taken ? ["This thread is open on your phone or in another app", "Close it there to go on here.", "Try again"]
    : code === "occupied" ? ["This thread is open in another window", "Only one of them can follow it at a time.", "Use it here"]
    : ["This thread can’t be shown now", open.refused?.error, "Try again"];
  const act = button && <button class="plain" onClick={() => button==="Back"?does.go({at:"list"}):does.open(open.thread, code === "occupied" && !open.refused?.taken)}>{button}</button>;
  // Nothing can be written to it any more: the words come back, and there is a way on.
  if (code === "gone") {
    return (
      <div class={whole ? "scroll sheet" : "band gone"} role="status">
        <Lands><h2 tabIndex={-1}>{title}</h2></Lands>
        {why && <p class="lead">{why}</p>}
        <Unsaid of={does.desk.unsaid(open.thread)} />
        <p>{act} <Go class="b" to={{ at: "new" }}>New thread</Go></p>
      </div>
    );
  }
  const held = does.desk.held(open.thread, whole).map((h) => <Left key={h.text} {...h} />);
  return whole ? <Empty title={title ?? ""}><p>{why}</p>{act}{held}</Empty> : <div class="band"><div role="status"><Lands><b tabIndex={-1}>{title}.</b></Lands> {why} {act}</div>{held}</div>;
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

function Lost({ status, known, os, retry }: { status: Status; known: boolean; os: World["os"]; retry: () => void }) {
  const since = status.at === "lost" ? status.since : undefined;
  // A blink of the connection is nobody's business.
  const [late, setLate] = useState(false);
  const [how, setHow] = useState(false);
  useEffect(() => {
    setLate(false);
    setHow(false);
    if (since === undefined) return;
    const timer = setTimeout(() => setLate(true), 1000);
    return () => clearTimeout(timer);
  }, [since]);
  if (status.at === "full") return <div class="lost" role="status"><span class="tells"><b>This window rests.</b> {status.why}</span><button class="b" onClick={retry}>Use this window</button></div>;
  if (status.at !== "lost" || !late) return null;
  const at = new Date(status.since).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return (
    <div class="lost" role="status">
      <span class="tells">
        <b>{known ? `Connection lost at ${at}.` : "Not connected."}</b> {status.why} Trying again.{" "}
        {how ? <>If it stays so, open {resolveOs(os) === "mac" ? "Terminal" : "a terminal"} and run <code>mallee web</code>. Your agents go on.</> : <button class="link" onClick={() => setHow(true)}>How to start it</button>}
      </span>
      <button class="b" onClick={retry}>Try now</button>
    </div>
  );
}

/** The window's title says who waits, for one that looks at another tab. */
export function titleOf({ world, route }: Shown): string {
  const waits = (world.threads ?? []).filter((t) => t.state === "asks");
  const [one] = waits;
  if (one) return `◆ ${waits.length === 1 ? (one.koala ? "koala" : nameOf(one)) : `${waits.length} threads`} ${waits.length === 1 ? "waits" : "wait"} for you · mallee`;
  if (route.at === "apps") return "Apps · mallee";
  if (route.at === "usage") return "Usage · mallee";
  if (route.at === "inbox") return "Inbox · mallee";
  const thread = threadOf(route);
  const row = thread === undefined ? undefined : find(world.threads, thread);
  const name = row ? (row.koala ? "koala" : nameOf(row)) : (world.open?.thread === thread ? world.open?.state?.title : undefined);
  return name ? `${name} · mallee` : "mallee";
}


function Reading({frame,children}:{frame:boolean;children:import("preact").ComponentChildren}){
  return frame?<div class="story-page">{children}</div>:<>{children}</>;
}
