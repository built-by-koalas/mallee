import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import type { Does } from "./App.tsx";
import { move } from "./motion.ts";
import { Icon } from "./Marks.tsx";
import type { Route } from "./route.ts";
import { Projects } from "./Sidebar.tsx";
import { local } from "./store.ts";
import { owner, TabRow, title } from "./TabRow.tsx";
import type { Calls, Panes, PaneTab, SideGroup, SideRow } from "./wire.ts";
import type { World } from "./world.ts";
import "./frame.css";

type Action = Calls["pane_action"]["params"]["action"];
type Props = {
  world:World; route:Route; does:Does; up:boolean; narrow:boolean;
  conversation:(thread:string)=>ComponentChildren;begin:(project:string|undefined)=>ComponentChildren;
  content:(name:string)=>ComponentChildren;
};

export function Frame({world,route,does,up,narrow,conversation,begin,content}:Props) {
  const [sidebar,show]=useState(()=>!narrow && local.get("frame-side")!=="hidden");
  const [catalog,setRows]=useState<SideRow[]>();
  const rows=catalog??[];
  const [error,fail]=useState("");
  const [state,display]=useState<{checkout:string;panes:Panes}>();
  const [right,focusRight]=useState(false);
  const [wide,resize]=useState(innerWidth);
  const [chooser,choosePage]=useState(false);
  const [reload,refresh]=useState(0);
  const [focus,focusMode]=useState(false);
  const leader=useRef("");
  const group=rows[0]?.kind==="heading"?"state":"project";
  const panes=state?.panes;
  const left=panes?.left.panes[panes.left.front], other=panes?.right.panes[panes.right.front];
  const active=left?.tabs[left.current], current=other?.tabs[other.current];
  const selected=owner(active,rows);
  const requested=route.at==="thread" || route.at==="changes" ? route.thread : world.open?.thread;
  const address=selected?.address ?? requested;
  const visible=sidebar&&!focus;
  const single=narrow || wide-(visible?288:0)<860;
  const opened=!!panes?.right_open&&!focus;
  const showRight=opened && (!single || right);
  const showLeft=!single || !showRight;
  const root=useRef<HTMLDivElement>(null);
  const ask=does.ask;

  useEffect(()=>{
    const change=()=>resize(innerWidth);
    addEventListener("resize",change);
    return ()=>removeEventListener("resize",change);
  },[]);
  useEffect(()=>{
    if(!up)return;
    let done=false, timer:number;
    async function load(){
      const reply=await ask("side",{});
      if(done)return;
      if("error" in reply)fail(reply.error);
      else setRows(reply.result);
      timer=window.setTimeout(load,3000);
    }
    void load();
    return ()=>{done=true;clearTimeout(timer)};
  },[up,reload,world.threads]);

  const order=useRef(Promise.resolve());
  const change=(checkout:string,action?:Action,after?:(p:Panes)=>void)=>{
    order.current=order.current.then(async()=>{
      const reply=action?await ask("pane_action",{checkout,action}):await ask("panes",{checkout});
      if("error" in reply){fail(reply.error);return}
      fail("");
      const p=reply.result.panes;
      display({checkout,panes:p});
      local.set("frame-checkout",checkout);
      after?.(p);
    }).catch(()=>fail("Couldn’t load tabs. Try again."));
  };
  const loaded=catalog!==undefined;
  const row=rows.find(r=>r.address===requested);
  const key=row?.thread;
  const project=route.at==="new"||route.at==="list"?route.project:undefined;
  const checkout=rows.find(r=>project && (r.name===project||r.project===project))?.project ?? key?.cwd ??
    state?.checkout ?? rows.find(r=>r.thread?.cwd===local.get("frame-checkout"))?.thread?.cwd ??
    rows.find(r=>r.project)?.project ?? "koala";
  const restore=(p:Panes)=>{
    const pane=p.left.panes[p.left.front];
    const id=owner(pane?.tabs[pane.current],rows)?.address;
    if(id && id!==world.open?.thread)does.open(id,false);
  };
  useEffect(()=>{
    if(!up || !loaded)return;
    if(narrow)show(false);
    if(route.at==="new"){
      change(checkout,{action:"open",tab:{kind:"begin",id:crypto.randomUUID(),project:route.project??null}});
      focusRight(false);
      return;
    }
    if(key && (route.at==="thread" || route.at==="changes")){
      change(checkout,{action:"open",tab:{kind:"thread",...key}});
      focusRight(false);
    } else if(route.at==="list")change(checkout,undefined,restore);
    if(route.at==="changes"||route.at==="usage"||route.at==="apps"||route.at==="inbox"||route.at==="machines"){
      change(checkout,{action:"open",tab:{kind:"page",page:route.at}},restore);
      choosePage(false); focusRight(true);
    } else if(route.at==="build"||route.at==="start"){
      change(checkout,{action:"right",open:true},restore);focusRight(true);
    }
  },[route,up,loaded,route.at==="thread"||route.at==="changes"?key?.id:undefined]);
  function toggleSide(value:boolean){
    focusMode(false);
    show(value);
    if(!narrow)local.set("frame-side",value?"shown":"hidden");
  }
  function toggleRight(value:boolean){
    focusMode(false);
    focusRight(value);
    change(checkout,{action:"right",open:value});
  }
  function choose(tab:PaneTab){
    choosePage(false);
    const id=owner(tab,rows)?.address;
    if(id){does.go({at:"thread",thread:id});return}
    if(tab.kind==="page"){
      const at=tab.page;
      if(at==="changes" && address){does.go({at,thread:address});return}
      if(at==="usage"||at==="apps"||at==="inbox"||at==="machines"){does.go({at});return}
    }
    change(checkout,{action:"open",tab});
    focusRight(tab.kind!=="begin" && tab.kind!=="thread" && tab.kind!=="step" && tab.kind!=="setup");
  }
  function close(tab:PaneTab){
    change(checkout,{action:"close",tab},p=>{
      const side=p.right_open && right?p.right:p.left;
      const pane=side.panes[side.front];
      const next=pane?.tabs[pane.current];
      const id=owner(next,rows)?.address;
      if(id)does.go({at:"thread",thread:id},true);
      else if(next?.kind==="page" && (next.page==="usage"||next.page==="inbox"||next.page==="apps"||next.page==="machines"))does.go({at:next.page},true);
      else if(!p.right_open && address)does.go({at:"thread",thread:address},true);
      requestAnimationFrame(()=>root.current?.querySelector<HTMLElement>((side===p.right?"aside":"main")+" [aria-selected=true]")?.focus());
    });
  }
  async function set(params:Calls["side_set"]["params"]){
    const answer=await ask("side_set",params);
    if("error" in answer)fail(answer.error);else refresh(i=>i+1);
  }
  function groupBy(by:SideGroup){toggleSide(true);void set({group:by})}
  function visit(name:string){
    if(narrow)show(false);
    focusMode(false);
    switch(name){
      case "inbox":case "apps":case "usage":case "machines":case "build":does.go({at:name});break;
      case "koala":{
        const k=world.threads?.find(t=>t.koala);
        does.go(k?{at:"thread",thread:k.thread}:{at:"new"});break;
      }
      case "notes":case "designs":choose({kind:"page",page:name});break;
      case "settings":root.current?.querySelector("dialog")?.showModal();break;
    }
  }
  function select(r:SideRow){
    if(narrow)show(false);
    if(r.kind==="new")does.go({at:"new",project:rows.find(p=>p.kind==="project"&&p.project===r.project)?.name??r.project});
    else if(r.kind==="thread"&&r.address)does.go({at:"thread",thread:r.address});
    else if(r.kind==="run")choose({kind:"run",run:r.id.slice(4)});
    else if(r.kind==="note"||r.kind==="design")choose({kind:r.kind,name:r.name});
  }
  useLayoutEffect(()=>{
    function keydown(e:KeyboardEvent){
      if(document.querySelector("dialog[open]"))return;
      const k=e.key.toLowerCase();
      if(e.ctrlKey && (k==="z"||k==="q") && !e.repeat){e.preventDefault();leader.current=k;return}
      const prefix=leader.current;leader.current="";
      if(prefix){
        if(k==="b")toggleSide(!visible);
        else if(k==="e"){
          toggleSide(true);
          requestAnimationFrame(()=>root.current?.querySelector<HTMLElement>("nav [aria-current=true],nav .frame-tree button")?.focus());
        }else if(prefix==="z"&&k==="i")toggleRight(single?!showRight:!opened);
        else if(prefix==="z"&&(k==="l"||k==="p"))groupBy(k==="l"?"state":"project");
        else return;
      }else if(k==="escape"){
        if(narrow&&visible)show(false);
        else if(focus)focusMode(false);
        else if(single&&showRight)focusRight(false);
        else if(document.activeElement?.closest(".frame-side"))root.current?.querySelector<HTMLElement>("main textarea, main [role=tab]")?.focus();
        else return;
      }else return;
      e.preventDefault();e.stopPropagation();
    }
    addEventListener("keydown",keydown,true);
    return ()=>removeEventListener("keydown",keydown,true);
  });
  useLayoutEffect(()=>{
    if(!selected?.address)return;
    root.current?.querySelector(".frame-tree [aria-current=true]")?.scrollIntoView({block:"nearest"});
  },[selected?.address,group,visible]);
  const pointer=useRef(false);
  useLayoutEffect(()=>{
    const fromPointer=()=>{pointer.current=true};
    const fromKey=()=>{pointer.current=false};
    addEventListener("pointerdown",fromPointer,true);
    addEventListener("keydown",fromKey,true);
    return ()=>{removeEventListener("pointerdown",fromPointer,true);removeEventListener("keydown",fromKey,true)};
  },[]);
  useLayoutEffect(()=>{
    if(pointer.current && visible)move(root.current?.querySelector("nav"),{transform:"translateX(-100%)"},220,"cubic-bezier(0.32,0.72,0,1)",true);
  },[visible]);
  useLayoutEffect(()=>{
    if(pointer.current && showRight)move(root.current?.querySelector("aside"),{transform:single?"translateX(24px)":"translateX(100%)",opacity:0},single?200:220,single?undefined:"cubic-bezier(0.32,0.72,0,1)",true);
  },[showRight]);
  const sideButton=<button class="frame-icon" aria-label={visible?"Hide sidebar":"Show sidebar"} onClick={()=>toggleSide(!visible)}><Icon of="sidebar"/></button>;
  const end=<button class="frame-icon" aria-label={showRight?"Close the right side":"Open the right side"} onClick={()=>toggleRight(!showRight)}><Icon of="work"/></button>;
  const page=route.at==="build"||route.at==="start"?route.at:current?.kind==="page"&&typeof current.page==="string"?current.page:current?.kind;
  return <div ref={root} data-new-layout="" data-single={single} data-focus={right?"right":"left"}>
    {visible && <Projects rows={rows} active={address} group={group} groupBy={groupBy} fold={r=>void set({fold:[r.id,!r.folded]})}
      select={select} visit={visit} hide={narrow?()=>show(false):undefined}/>}
    <main hidden={!showLeft||narrow&&visible} class="main" aria-label={selected?.name||"Conversation"} onFocusIn={()=>focusRight(false)}>
      <TabRow label="Conversations" first={sideButton} pane={left} rows={rows} choose={choose} close={close}
        add={()=>does.go({at:"new",...(selected?.project&&{project:selected.project})})}
        last={<><button class="frame-icon" aria-label="Focus" aria-pressed={focus} onClick={()=>focusMode(!focus)}><Icon of="expand"/></button>{!showRight&&end}</>}/>
      {active?.kind==="begin" ? begin(active.project??undefined) : address && world.open?.thread===address ? conversation(address) : !address && <button class="frame-new" onClick={()=>does.go({at:"new"})}>New thread</button>}
    </main>
    {opened && <aside hidden={!showRight||narrow&&visible} class="main" aria-label={title(current,rows)} onFocusIn={()=>focusRight(true)}>
      <TabRow label="Tools" first={single&&<><button class="frame-icon" aria-label="Back to the agent" onClick={()=>focusRight(false)}><Icon of="back"/></button>{sideButton}</>}
        pane={other} rows={rows} choose={choose} close={close} add={()=>choosePage(true)} last={end}/>
      {chooser||!page ? <div class="frame-pages">
        {address&&<button onClick={()=>does.go({at:"changes",thread:address})}>Changes</button>}
        {["Inbox","Apps","Usage","Machines","Notes","Designs"].map(name=><button key={name} onClick={()=>visit(name.toLowerCase())}>{name}</button>)}
      </div> : content(page) ?? <p class="frame-new">{title(current,rows)} isn’t available in this view yet.</p>}
    </aside>}
    {error&&<div role="alert"><button class="frame-error" onClick={()=>fail("")}>{error}</button></div>}
    <dialog><h2>Settings</h2><p>New layout is on.</p><form method="dialog"><button>Close</button></form></dialog>
  </div>
}
