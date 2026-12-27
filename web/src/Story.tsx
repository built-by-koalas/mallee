import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import {InlineRun} from "./Runs.tsx";
import { DocumentCard } from "./docs/Documents.tsx";
import { Go } from "./Go.tsx";
import { Added } from "./Added.tsx";
import { Icon, Logo } from "./Marks.tsx";
import { Markdown } from "./Markdown.tsx";
import { opensThoughts, opensTools, useRules } from "./talk/Mode.tsx";
import type { Link } from "./link.ts";
import type { Calls, StoryBody, StoryItem, StoryPart } from "./wire.ts";
import type { Open } from "./world.ts";
import { storyKey } from "./world.ts";

type Page = Calls["story"]["result"];
const pageSize = 60;

export function useStory(open:Open,ask:Link["ask"],enabled:boolean,up:boolean) {
  const source = enabled ? storyKey(open) : undefined;
  const id = JSON.stringify(source);
  const [page,setPage]=useState<{id:string;data:Page}>();
  const [error,fail]=useState<string>();
  const refresh=useRef<(older?:boolean)=>void>(()=>{});
  const hasStream=useRef(false);
  hasStream.current=!!open.entries?.length;
  useEffect(()=>{
    fail(undefined);
    if(!source||!id||!up||open.state?.folder_gone)return;
    let done=false, busy=false, dirty=false, older=false;
    let timer:number|undefined;
    let data:Page|undefined;
    const openingUntil=performance.now()+8000;
    const schedule=(back=false)=>{
      if(back)older=true;else dirty=true;
      if(busy||timer!==undefined)return;
      timer=window.setTimeout(async()=>{
        timer=undefined;
        busy=true;
        const before=older&&data?.more ? data.items[0]?.id : undefined;
        older=false;
        if(!before)dirty=false;
        const size=data?.items.length??positions.get(open.thread)?.size??0;
        const limit=before?pageSize:Math.max(pageSize,size);
        const told=await ask("story",{of:{kind:"thread",...source},limit,...(before?{before}:{})});
        if(done)return;
        busy=false;
        if("error" in told){
          if(!data&&told.kind==="gone"&&(hasStream.current||performance.now()<openingUntil)){
            // Keep the visible stream usable while its saved transcript is unavailable.
            fail(undefined);
            if(performance.now()<openingUntil)timer=window.setTimeout(()=>{timer=undefined;schedule()},450);
            return;
          }
          fail(told.error);
        }
        else {
          fail(undefined);
          data=before&&data ? {...told.result,items:[...told.result.items,...data.items]} : told.result;
          setPage({id,data});
        }
        if(older||dirty)schedule(older);
      },data?60:0);
    };
    const started=()=>schedule();
    window.addEventListener("mallee-run-started",started);
    refresh.current=schedule;
    schedule();
    return ()=>{window.removeEventListener("mallee-run-started",started);done=true;clearTimeout(timer);refresh.current=()=>{}};
  },[id,up,open.state?.folder_gone]);
  useEffect(()=>refresh.current(),[open.entries,open.state?.busy,open.state?.asks]);
  const saved = page?.id === id ? page?.data : undefined;
  // A live protocol conversation can have replies before the saved transcript exists.
  const shown = saved && (!open.entries?.length || saved.items.length > 0) ? saved : undefined;
  return {loading:!!source && !open.entries?.length && up && !error && page?.id!==id && !open.state?.folder_gone,page:shown,error,earlier:()=>refresh.current(true)};
}

function Detail({part}:{part:StoryPart}) {
  if(part.kind==="text")return <Markdown text={part.data}/>;
  if(part.kind==="thought")return <details class="story-thought" open={opensThoughts()}><summary>Thinking</summary><Markdown text={part.data}/></details>;
  if(part.kind!=="did")return null;
  const {what,target,added,removed,detail}=part.data;
  return <details class="story-tool" open={opensTools()}><summary>{what} {target}
    {!!added&&<ins> +{added}</ins>}{!!removed&&<del> −{removed}</del>}</summary>
    {detail&&<pre>{detail}</pre>}</details>;
}

const time = new Intl.DateTimeFormat(undefined,{hour:"numeric",minute:"2-digit",hourCycle:"h23"});
export function Message({body:b,at,thread,latest}:{latest:boolean;thread:string;body:StoryBody;at:number}) {
  switch(b.kind) {
    case "you":return <div class="person">
      <span class="avatar" aria-hidden="true"><Icon of="person"/></span>
      {b.about&&<div class="story-note">About {b.about.kind==="line"?b.about.file:b.about.name}{b.about.kind!=="design"&&`, line ${b.about.line}`}</div>}
      <Added files={b.pictures.map(p=>({...p,size:p.bytes}))} label="Sent with it"/>
      {b.text&&<Markdown text={b.text}/>}
      {b.comments.map(c=><Go class="story-comment" to={{at:"changes",thread,file:c.file,line:c.line}}><span>{c.file.split("/").pop()}, line {c.line}</span>{c.text}</Go>)}
    </div>;
    case "agent":return <article class="story-agent">
      <header><Logo agent={b.by}/><strong>{b.by}</strong>{at>0&&<time>{time.format(at*1000)}</time>}</header>
      {b.parts.map((part,i)=><Detail key={i} part={part}/>)}
      {b.why&&<p>{b.why}</p>}
    </article>;
    case "ask":return <div class="story-ask"><strong>{b.text}</strong><p>{b.answer}</p></div>;
    case "note":return <p class="story-note">{b.text}</p>;
    case "app":return <div><strong>{b.name}</strong><Markdown text={b.text}/></div>;
    case "doc":case "design":return <DocumentCard {...b} latest={latest}/>;
    case "run":return <InlineRun key={b.run} run={b.run}/>;
  }
}

type Place={top:number;end:boolean;size:number};
const positions=new Map<string,Place>();

export function Story({open,page,earlier,children}:{open:Open;page:Page;earlier:()=>void;children:ComponentChildren}) {
  useRules();
  const id=open.thread;
  const root=useRef<HTMLDivElement>(null);
  const scroll=useRef<HTMLElement|null>(null);
  const end=useRef(positions.get(id)?.end??true);
  const [below,show]=useState(false);
  const load=useRef(earlier);load.current=earlier;
  const size=useRef(0);size.current=page.items.length;
  const previous=useRef<StoryItem|undefined>(undefined);
  const jump=()=>{
    const el=scroll.current;
    if(el)el.scrollTop=el.scrollHeight;
    end.current=true;
    show(false);
  };
  useLayoutEffect(()=>{
    const el=root.current!.closest<HTMLElement>(".story-page")!;
    scroll.current=el;
    if(end.current)jump();else el.scrollTop=positions.get(id)?.top??0;
    const observer=new ResizeObserver(()=>{if(end.current)jump()});
    observer.observe(root.current!);
    const moved=()=>{
      end.current=el.scrollHeight-el.scrollTop-el.clientHeight<=4;
      if(end.current)show(false);
      if(el.scrollTop<160&&!end.current)load.current();
    };
    el.addEventListener("scroll",moved);

    return ()=>{observer.disconnect();el.removeEventListener("scroll",moved);positions.set(id,{top:el.scrollTop,end:end.current,size:end.current?pageSize:size.current})};
  },[id]);
  useLayoutEffect(()=>{
    const last=page.items.at(-1);
    if(end.current)jump();
    else if(previous.current&&JSON.stringify(previous.current)!==JSON.stringify(last))show(true);
    previous.current=last;
  },[page]);
  const newest=new Map<string,number>();
  for(const {body:b} of page.items)if(b.kind==="doc"||b.kind==="design")newest.set(b.kind+b.name,Math.max(b.version,newest.get(b.kind+b.name)??0));
  let lastTime=0;
  return <div ref={root} class="log story">
    <div class="scroll" tabIndex={0} aria-label="Thread" role="log" aria-live="polite" aria-relevant="additions">
      <div class="column">
        {page.more&&<button class="more" onClick={earlier}>Show earlier messages</button>}
        {page.items.map((item,i)=>{
          const b=item.body;
          if(b.kind==="ask"&&!b.answer&&open.state?.asks&&i===page.items.length-1)return null;
          const stamp=(!lastTime||item.at-lastTime>=300)?item.at:0;
          if(b.kind==="agent")lastTime=item.at;
          return <Message latest={(b.kind==="doc"||b.kind==="design")&&newest.get(b.kind+b.name)===b.version} thread={id} key={item.id} body={b} at={stamp}/>;
        })}
        <div class="rest">{children}</div>
      </div>
    </div>
    {below&&<button type="button" class="end" onClick={jump}>New below</button>}
  </div>;
}
