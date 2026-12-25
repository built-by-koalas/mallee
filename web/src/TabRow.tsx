import { useLayoutEffect, useRef, useState } from "preact/hooks";
import type { ComponentChildren } from "preact";
import { Icon, Logo } from "./Marks.tsx";
import type { Pane, PaneTab, SideRow, SideState, TerminalTab } from "./wire.ts";

export function Mark({state}:{state:SideState|null|undefined}) {
  if (!state || state==="idle") return null;
  const [sign,label] = {asks:["◆","Waiting on you"], working:["●","Working"], done:["✓","Done"], failed:["✕","Failed"], stopped:["■","Stopped"]}[state];
  return <span class={"frame-mark "+state} role="img" aria-label={label}>{sign}</span>;
}

export function owner(tab:PaneTab|undefined, rows:SideRow[]) {
  if (tab?.kind==="thread") return rows.find(r=>r.thread?.id===tab.id && r.thread.agent===tab.agent && r.thread.cwd===tab.cwd);
}

export function title(tab:PaneTab|undefined, rows:SideRow[]):string {
  switch(tab?.kind){
    case "thread": return owner(tab,rows)?.name || tab.id;
    case "chooser":return "New tab";
    case "begin": return "New thread";
    case "page": return typeof tab.page==="string" ? tab.page==="new" ? "New tab" : tab.page[0]!.toUpperCase()+tab.page.slice(1) : tab.page.app;
    case "terminal": return "Terminal";
    case "setup": return tab.app;
    case "step": return tab.step;
    case "file": return tab.path;
    case "run": return rows.find(r=>r.id==="run:"+tab.run)?.name ?? tab.run;
    case "note": case "design": return tab.name;
    default: return "New tab";
  }
}

export function TabRow({setupName,changeCounts,pane,rows,shells,first,last,choose,close,add,label,split}:{
  setupName?:string; changeCounts:string; pane:Pane|undefined;rows:SideRow[];shells:(TerminalTab & {unsaved:boolean})[];first?:ComponentChildren;last?:ComponentChildren;
  choose:(t:PaneTab)=>void;close:(t:PaneTab)=>void;add:()=>void;label:string;split:(tab:PaneTab,dir:"beside"|"below")=>void;
}) {
  const [menu,show]=useState<PaneTab>();
  const popup=useRef<HTMLDivElement>(null);
  useLayoutEffect(()=>{
    if(!menu)return;
    popup.current?.querySelector("button")?.focus();
    const out=(e:PointerEvent)=>{if(e.target instanceof Node&&!popup.current?.contains(e.target))show(undefined)};
    document.addEventListener("pointerdown",out,true);
    return ()=>document.removeEventListener("pointerdown",out,true);
  },[menu]);
  const list=useRef<HTMLDivElement>(null);
  useLayoutEffect(()=>{
    const strip=list.current;
    const selected=strip?.querySelector<HTMLElement>('[aria-selected=true]')?.parentElement;
    if(!strip||!selected)return;
    const reveal=()=>selected.scrollIntoView({inline:"nearest",block:"nearest"});
    reveal();
    const resize=new ResizeObserver(reveal);
    resize.observe(strip);
    resize.observe(selected);
    return ()=>resize.disconnect();
  },[pane?.current,pane?.tabs.length,JSON.stringify(pane?.tabs[pane.current])]);
  return <div class="tab-bar">{first}
    <div class="tab-strip" ref={list} role="tablist" aria-label={label}>
      {pane?.tabs.map((tab,i)=>{
        const shell=tab.kind==="terminal"?shells.find(t=>t.id===tab.tab):undefined;
        const name=(shell?.machine?shell.machine+" · ":"")+(tab.kind==="setup"&&setupName||shell?.running||title(tab,rows))+(shell?.unsaved?" +":""), active=i===pane.current;
        return <div class="frame-tab" key={JSON.stringify(tab)}>
          <button role="tab" title={name} aria-selected={active} tabIndex={active?0:-1} onClick={()=>choose(tab)} onContextMenu={e=>{e.preventDefault();show(tab)}}
            onKeyDown={e=>{
              if(e.key==="Delete"){e.preventDefault();close(tab);return}
              if(e.key!=="ArrowLeft" && e.key!=="ArrowRight")return;
              e.preventDefault();
              const n=pane.tabs.length;
              list.current?.querySelectorAll<HTMLButtonElement>('[role=tab]')[(i+(e.key==="ArrowLeft"?-1:1)+n)%n]?.focus();
            }}>
            {tab.kind==="thread"?<Logo agent={tab.agent}/>:<Icon of={tab.kind==="page" && tab.page==="inbox"?"inbox":tab.kind==="page"&&tab.page==="changes"?"changes":tab.kind==="terminal"?"command":"box"}/>}
            <span class="frame-name">{name}{tab.kind==="page"&&tab.page==="changes"&&changeCounts&&" · "+changeCounts}</span><Mark state={shell?.running?"working":owner(tab,rows)?.state}/>
          </button>
          {active&&<button aria-label={"Options for "+name} aria-expanded={!!menu} onClick={()=>show(tab)}>⋯</button>}
          <button aria-label={"Close "+name} tabIndex={-1} onClick={()=>close(tab)}><Icon of="close"/></button>
        </div>
      })}
      <button class="frame-icon" aria-label={"Add to "+label} onClick={add}><Icon of="plus"/></button>
    </div>{last}
    {menu&&<div ref={popup} class="pane-menu" role="group" aria-label="Split tab" onKeyDown={e=>{
      if(e.key==="Escape"){e.stopPropagation();show(undefined);list.current?.querySelector<HTMLElement>("[aria-selected=true]")?.focus()}
    }}>
      {(["beside","below"] as const).map(dir=><button onClick={()=>{split(menu,dir);show(undefined)}}>Split {dir}</button>)}
    </div>}
  </div>
}
