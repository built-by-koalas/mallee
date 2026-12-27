import {Opening,SafePane} from "./ui/Pane.tsx";
import {hasEdits} from "./editing.ts";
import {failureText} from "./words.ts";
import {SearchPanel,SettingsPanel} from "./find/Panels.tsx";
import {Popup} from "./tells/Popup.tsx";
import {Plan} from "./usage/Plan.tsx";
import {Tasks} from "./inbox/Tasks.tsx";
import {Waiting} from "./inbox/Waiting.tsx";
import {useNews} from "./tells/News.tsx";
import {AppList,AppBoard,StepSettings,useAppEditor} from "./AppEditor.tsx";
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import type { Does } from "./App.tsx";
import { layout } from "./panes.ts";
import { useLeader } from "./lead.ts";
import { move } from "./motion.ts";
import { Icon } from "./Marks.tsx";
import type { Route } from "./route.ts";
import { TerminalPane } from "./Shell.tsx";
import { FocusMenu, FocusQuestion, EditorContext } from "./Focus.tsx";
import { Documents, DocumentTab, type Selection, type Place } from "./docs/Documents.tsx";
import {Runs,RunGraph,StepThread} from "./Runs.tsx";
import { Diff } from "./changes/Diff.tsx";
import { Offers } from "./Offers.tsx";
import { Projects } from "./Sidebar.tsx";
import { local } from "./store.ts";
import { owner, TabRow, title } from "./TabRow.tsx";
import type { ActionWhere, FrameAction, FactoryRun, FocusChoice, EditorPlace, Offer, Calls, Panes, PaneTab, SideGroup, SideRow, TerminalTab } from "./wire.ts";
import type { World } from "./world.ts";
import { sharedMode } from "./talk/Mode.tsx";
import "./frame.css";
import "./conversation.css";

type Action = Calls["pane_action"]["params"]["action"];
type Props = {
  runs:FactoryRun[]; world:World; route:Route; does:Does; up:boolean; narrow:boolean;
  conversation:(thread:string,second:boolean,source:Extract<PaneTab,{kind:"thread"}>)=>ComponentChildren;begin:(draft:Extract<PaneTab,{kind:"begin"}>,began:(thread:string)=>void)=>ComponentChildren;
  content:(name:string)=>ComponentChildren;
};

export function Frame({runs,world,route,does,up,narrow,conversation,begin,content}:Props) {
  const [sidebar,show]=useState(()=>!narrow && local.get("frame-side")!=="hidden");
  const [catalog,setRows]=useState<SideRow[]>();
  const rows=catalog??[];
  const [projectError,projectFailed]=useState("");
  const [routeError,routeFailed]=useState("");
  const [routeRetry,retryRoute]=useState(0);
  const [notice,announce]=useState("");
  useEffect(()=>{
    if(!notice)return;
    const timer=window.setTimeout(()=>announce(""),4000);
    return ()=>clearTimeout(timer);
  },[notice]);
  useEffect(()=>{
    const changeMode=()=>run("workspace.mode");
    window.addEventListener("mallee-mode-change",changeMode);
    return ()=>window.removeEventListener("mallee-mode-change",changeMode);
  });
  const [error,fail]=useState("");
  const [panel,showPanel]=useState<"settings"|"find">();
  useLayoutEffect(()=>{
    const search=()=>showPanel("find");
    window.addEventListener("mallee-find",search);
    return ()=>window.removeEventListener("mallee-find",search);
  },[]);
  const [state,display]=useState<{checkout:string;panes:Panes}>();
  const [right,focusRight]=useState(false);
  const [{wide,high},resize]=useState({wide:innerWidth,high:innerHeight});
  const [zoom,zoomIn]=useState(false);
  const [finder,find]=useState(false);
  const offered=useRef<Extract<PaneTab,{kind:"begin"}>|undefined>(undefined);
  const [chooser,choosePage]=useState(false);
  const [reload,refresh]=useState(0);
  const [focus,focusMode]=useState<false|"prompt"|"code"|"review">(false);
  const [picking,pick]=useState(false);
  const [choice,mark]=useState<Selection>();
  const builder=useRef<Place["build"]|undefined>(undefined);
  const [changeCounts,counts]=useState("");
  const [files,setFiles]=useState<Offer[]>([]);
  const [fileIndex,selectFile]=useState(0);
  const [showFiles,revealFiles]=useState(false);
  const inCode=focus==="code"||focus==="review";
  const [actions,list]=useState<FrameAction[]>([]);
  const choices=actions.find(a=>a.id==="pane.focus")?.choices??[];
  const group=rows[0]?.kind==="heading"?"state":"project";
  const panes=state?.panes;
  const left=panes?.left.panes[panes.left.front], other=panes?.right.panes[panes.right.front];
  const active=left?.tabs[left.current], current=other?.tabs[other.current];
  const selected=owner(active,rows);
  const source=selected?.thread;
  const waiting=source?runs.find(run=>run.ask&&run.origin_thread?.id===source.id&&
    run.origin_thread.agent===source.agent&&run.origin_thread.cwd===source.cwd):undefined;
  const requested=route.at==="thread" || route.at==="changes" ? route.thread : world.open?.thread;
  const address=selected?.address ?? requested;
  const visible=sidebar&&!focus&&!zoom;
  const room={unit:"pixels" as const,width:Math.max(0,wide-(visible&&!narrow?288:0)),height:high};
  const single=narrow || wide-(visible?288:0)<860;
  const opened=inCode||!!panes?.right_open&&!focus;
  const showRight=inCode||opened && (zoom?right:!single||right);
  const showLeft=focus?true:zoom?!right:!single||!showRight;
  const drawing=layout(panes,room.width,high,!single&&opened,opened);
  const primary=panes?.left.panes[0];
  const primaryId=owner(primary?.tabs[primary.current],rows)?.address;
  const root=useRef<HTMLDivElement>(null);
  useLayoutEffect(()=>{
    const viewport=window.visualViewport;
    const frame=root.current;
    if(!narrow||!viewport||!frame)return;
    const fit=()=>{
      if(viewport.scale!==1)return;
      frame.style.height=viewport.height+"px";
      frame.style.marginTop=viewport.offsetTop+"px";
    };
    fit();
    viewport.addEventListener("resize",fit);
    viewport.addEventListener("scroll",fit);
    return ()=>{
      viewport.removeEventListener("resize",fit);
      viewport.removeEventListener("scroll",fit);
      frame.style.height=frame.style.marginTop="";
    };
  },[narrow]);
  const ask=does.ask;

  useEffect(()=>{
    const change=()=>resize({wide:innerWidth,high:innerHeight});
    addEventListener("resize",change);
    return ()=>removeEventListener("resize",change);
  },[]);
  const refreshProjects=useRef<()=>void>(()=>{});
  const openThread=useRef(world.open?.thread);
  openThread.current=world.open?.thread;
  useEffect(()=>{
    if(!up)return;
    let done=false, loading=false, queued=false, timer:number;
    async function load(){
      clearTimeout(timer);
      if(loading){queued=true;return}
      loading=true;
      const reply=await ask("side",{});
      if(done)return;
      if("error" in reply)projectFailed(failureText(reply));
      else {
        projectFailed("");
        setRows(previous=>{
          // A moved checkout drops out of the sidebar before the thread reports its missing folder.
          const current=previous?.find(r=>r.address===openThread.current);
          return current?.thread&&!reply.result.some(r=>r.address===current.address)
            ? [...reply.result,{...current,hidden:true}] : reply.result;
        });
      }
      loading=false;
      timer=window.setTimeout(load,queued&&!("error" in reply)?0:3000);
      queued=false;
    }
    refreshProjects.current=load;
    return ()=>{done=true;clearTimeout(timer)};
  },[up,ask]);
  // Apply a pending snapshot even when agents update faster than the project scan.
  useEffect(()=>{if(up)refreshProjects.current()},[up,ask,reload,world.threads,world.open?.thread]);

  const order=useRef(Promise.resolve());
  const change=(checkout:string,action?:Action,after?:(p:Panes)=>void,onError=fail)=>{
    order.current=order.current.then(async()=>{
      const reply=action?await ask("pane_action",{checkout,action}):await ask("panes",{checkout});
      if("error" in reply){onError(failureText(reply));return}
      fail("");
      const p=reply.result.panes;
      display({checkout,panes:p});
      local.set("frame-checkout",checkout);
      after?.(p);
    }).catch(()=>onError("Couldn’t load tabs."));
  };
  const loaded=catalog!==undefined;
  const draftId=useMemo(()=>route.at==="new"?crypto.randomUUID():"",[route]);
  const openingDoc=useRef<{address:string;tab:PaneTab}|undefined>(undefined);
  const pending=useRef<{draft:Extract<PaneTab,{kind:"begin"}>;checkout:string;thread:string}|undefined>(undefined);
  const row=rows.find(r=>r.address===requested);
  const key=row?.thread;
  const unlisted=(route.at==="thread"||route.at==="changes")&&!key&&world.open?.thread===route.thread;
  const remoteNew=route.at==="new"&&route.machine!==undefined;
  const project=(route.at==="new"&&!remoteNew)||route.at==="list"?route.project:undefined;
  const checkout=(route.at==="new"||route.at==="list"&&route.design)&&project?.startsWith("/")?project:rows.find(r=>project && (r.name===project||r.project===project))?.project ?? key?.cwd ??
    state?.checkout ?? rows.find(r=>r.thread?.cwd===local.get("frame-checkout"))?.thread?.cwd ??
    rows.find(r=>r.project)?.project ?? "koala";
  const [shells,report]=useState<(TerminalTab & {unsaved:boolean;place?:EditorPlace})[]>([]);
  const watching=opened&&panes?.right.panes.some(p=>p.tabs.some(t=>t.kind==="terminal"));
  useEffect(()=>{
    if(!up||!watching)return;
    let gone=false,timer:number;
    async function read(){
      const reply=await ask("terminals",{checkout,op:"list"});
      if(gone)return;
      if("result" in reply){
        const tabs=await Promise.all(reply.result.map(async t=>{
          const editor=t.running==="nvim"?await ask("editor",{checkout,tab:t.id}):undefined;
          const place=editor&&"result" in editor?editor.result:null;
          return {...t,unsaved:!!place?.unsaved,...(place&&{place})};
        }));
        if(gone)return;
        report(prev=>JSON.stringify(prev)===JSON.stringify(tabs)?prev:tabs);
      }
      timer=window.setTimeout(read,500);
    }
    void read();
    return ()=>{gone=true;clearTimeout(timer)};
  },[checkout,watching,up]);
  const place=inCode&&current?.kind==="terminal"?shells.find(t=>t.id===current.tab)?.place:undefined;
  const opening=useRef(false);
  useEffect(()=>{focusMode(false);counts("");setFiles([]);revealFiles(false)},[checkout]);
  function toggleFocus(){
    if(focus){focusMode(false);revealFiles(false);return}
    if(!choices.length){fail("Focus is still loading.");return}
    pick(true);
  }
  async function reviewFile(changes:Offer[],index:number){
    const file=changes[index];
    if(!file||opening.current)return;
    if(focus==="review"&&place?.unsaved&&place.file!==file.name){
      fail(place.file+" isn’t saved. :w saves it.");return;
    }
    revealFiles(false);
    const existing=shells.find(t=>t.place?.file===file.name&&t.ours&&t.running==="nvim"&&reviewTabs.current.has(t.id));
    if(existing)choose({kind:"terminal",tab:existing.id});
    else {
      opening.current=true;
      const reply=await ask("open_offer",{checkout,opens:file.opens},crypto.randomUUID());
      opening.current=false;
      if("error" in reply){fail(failureText(reply));return}
      if(reply.result.kind!=="terminal")return;
      reviewTabs.current.add(reply.result.tab);
      choose(reply.result);
    }
    await order.current;
    selectFile(index);focusMode("review");
  }
  async function editChanged(path:string){
    const reply=await ask("offers",{checkout,side:"review",words:""});
    if("error" in reply){fail(failureText(reply));return}
    const i=reply.result.findIndex(r=>r.name===path);
    if(i<0){fail("That file is no longer available to edit.");return}
    setFiles(reply.result);
    await reviewFile(reply.result,i);
  }
  const reviewTabs=useRef(new Set<string>());
  async function chooseFocus(mode:FocusChoice["mode"]){
    pick(false);fail("");zoomIn(false);
    if(mode==="everything"){focusMode(false);return}
    if(mode==="prompt"){focusRight(false);focusMode(mode);return}
    if(mode==="review"){
      const reply=await ask("offers",{checkout,side:"review",words:""});
      if("error" in reply){fail(failureText(reply));return}
      if(!reply.result.length){fail("Nothing has changed yet.");return}
      setFiles(reply.result);
      await reviewFile(reply.result,0);return;
    }
    const terminal=current?.kind==="terminal"?current:panes?.right.panes.flatMap(p=>p.tabs).reverse().find(t=>t.kind==="terminal");
    if(terminal&&terminal!==current)choose(terminal);
    else if(terminal)focusRight(true);
    else if(!await shell())return;
    await order.current;
    focusMode(mode);
  }
  useEffect(()=>{
    if(!inCode)return;
    if(current?.kind!=="terminal"){focusMode(false);return}
    root.current?.querySelector<HTMLElement>("aside .frame-pane:not([hidden]) .xterm textarea")?.focus();
  },[inCode,current?.kind]);
  const warned=useRef<{tab:string;until:number}|undefined>(undefined);
  async function endTerminal(tab:Extract<PaneTab,{kind:"terminal"}>){
    const last=warned.current;
    warned.current=undefined;
    const sure=last?.tab===tab.tab&&last.until>performance.now();
    const reply=await ask("terminal_tab",{checkout,op:"close",tab:tab.tab,sure},crypto.randomUUID());
    if("error" in reply){
      if(reply.code==="busy"){
        warned.current={tab:tab.tab,until:performance.now()+5000};
        announce(reply.error);
      }else fail(failureText(reply));
      return;
    }
    announce("");
    removeTab(tab);
  }
  async function restart(tab:string){
    const reply=await ask("terminal_tab",{checkout,op:"restart",tab},crypto.randomUUID());
    if("error" in reply)fail(failureText(reply));
  }
  const restore=(p:Panes)=>{
    const pane=p.left.panes[0];
    const id=owner(pane?.tabs[pane.current],rows)?.address;
    if(id && id!==world.open?.thread)does.open(id,false);
  };
  useLayoutEffect(()=>{if(narrow)show(false)},[narrow,route]);
  const shownRoute=useRef<Route|undefined>(undefined);
  const standalonePage=route.at==="usage"||route.at==="apps"||route.at==="inbox"||route.at==="machines";
  const routeReady=loaded||standalonePage||route.at==="new"&&(!route.project||route.project.startsWith("/"));
  const [drawnRoute,routeDrawn]=useState<Route>();
  const routeOpening=(standalonePage||route.at==="new"&&!remoteNew)&&drawnRoute!==route;
  const routeProblem=routeError||(!routeReady?projectError:"");
  useEffect(()=>{
    routeFailed("");
    if(!up || !routeReady)return;
    // Reconnecting for a layout change must leave the editor's conflict controls in reach.
    if(shownRoute.current===route&&hasEdits())return;
    shownRoute.current=route;
    if(route.at==="new"){
      if(remoteNew){focusRight(false);return}
      const draft=offered.current;
      change(checkout,{action:"open",tab:{...draft,kind:"begin",id:draft?.id??draftId,project:route.project??null}},()=>{
        if(offered.current===draft)offered.current=undefined;
        routeDrawn(route);
      },routeFailed);
      focusRight(false);
      return;
    }
    if(key && (route.at==="thread" || route.at==="changes")){
      const submitted=pending.current;
      const matching=submitted && (submitted.thread===requested || world.threads?.some(r=>r.thread===requested && r.was===submitted.thread));
      if(matching&&submitted.checkout===checkout){
        change(checkout,{action:"began",id:submitted.draft.id,thread:key});
      }else{
        if(matching)change(submitted.checkout,{action:"close",tab:submitted.draft});
        change(checkout,{action:"open",tab:{kind:"thread",...key}});
      }
      if(matching)pending.current=undefined;
      const doc=openingDoc.current;
      openingDoc.current=undefined;
      if(doc&&doc.address===requested)choose(doc.tab);
      else focusRight(false);
    } else if(route.at==="list"&&route.design){
      change(checkout,{action:"open",tab:{kind:"design",name:route.design}},()=>focusRight(true));
    } else if(route.at==="list")change(checkout,undefined,restore);
    if(unlisted){focusRight(false);return}
    if(route.at==="changes"||route.at==="usage"||route.at==="apps"||route.at==="inbox"||route.at==="machines"){
      if(standalonePage)change(checkout,{action:"open",tab:{kind:"page",page:route.at}},p=>{restore(p);routeDrawn(route)},routeFailed);
      else change(checkout,{action:"open",tab:{kind:"page",page:route.at}},restore);
      choosePage(false); focusRight(true);
    } else if(route.at==="build"||route.at==="start"){
      change(checkout,{action:"right",open:true},restore);focusRight(true);
    }
  },[route,up,routeReady,routeRetry,route.at==="thread"||route.at==="changes"?key?.id:undefined]);
  function toggleSide(value:boolean){
    zoomIn(false);focusMode(false);
    show(value);
    if(!narrow)local.set("frame-side",value?"shown":"hidden");
  }
  function toggleRight(value:boolean){
    zoomIn(false);focusMode(false);
    focusRight(value);
    change(checkout,{action:"right",open:value});
  }
  function activate(toRight:boolean,index:number,takeFocus=false){
    if(!panes||phoneDoc&&!toRight&&!takeFocus)return;
    const side=toRight?panes.right:panes.left;
    const p=side.panes[index];
    const t=p?.tabs[p.current];
    if(right!==toRight||side.front!==index)zoomIn(false);
    focusRight(toRight);
    const land=()=>requestAnimationFrame(()=>{
      const side=toRight?"aside":"main";
      root.current?.querySelector<HTMLElement>(side+' section[data-pane="'+index+'"] [aria-selected=true]')?.focus();
    });
    if(t&&side.front!==index){
      // The next key belongs to this pane even while the server saves the selection.
      display({checkout,panes:{...panes,[toRight?"right":"left"]:{...side,front:index}}});
      change(checkout,{action:"open",tab:t});
    }
    if(takeFocus)land();
  }
  function split(tab:PaneTab,split:"beside"|"below"){
    zoomIn(false);
    change(checkout,{action:"split",split,tab,room},p=>{
      focusRight(p.right.panes.length===2 && p.right.panes.some(p=>p.tabs.some(t=>JSON.stringify(t)===JSON.stringify(tab))));
      choosePage(false);
    });
  }
  function choose(tab:PaneTab){
    zoomIn(false);
    choosePage(false);
    const row=owner(tab,rows);
    if(tab.kind==="thread" && tab.cwd.startsWith("@")){
      if(row?.remote?.address && !row.remote.offline){
        does.go({at:"thread",thread:row.remote.address});
      }else{
        const machine=row?.machine ?? tab.cwd.slice(1).split("/",1)[0];
        fail(`Couldn’t open the remote thread. Check Machines or open it in Mallee’s terminal on ${machine}.`);
      }
      return;
    }
    const id=row?.address;
    if(id){
      if(tab.kind==="thread" && tab.cwd===checkout && panes?.left.panes.length===2 && (active?.kind==="chooser" || panes.left.panes[1]?.tabs.some(t=>owner(t,rows)?.address===id))){
        change(checkout,{action:"open",tab});focusRight(false);return;
      }
      does.go({at:"thread",thread:id});return;
    }
    if(tab.kind==="page"){
      const at=tab.page;
      if(at==="changes" && address){does.go({at,thread:address});return}
      if(at==="usage"||at==="apps"||at==="inbox"||at==="machines"){does.go({at});return}
    }
    if(tab.kind==="terminal"&&address&&route.at!=="thread")does.go({at:"thread",thread:address},true);
    change(checkout,{action:"open",tab});
    focusRight(tab.kind!=="chooser" && tab.kind!=="begin" && tab.kind!=="thread" && tab.kind!=="step" && tab.kind!=="setup");
  }
  function addTab(toRight:boolean){
    if(toRight)choose({kind:"page",page:"new"});
    else find(true);
  }
  function openOffer(tab:PaneTab){
    find(false);
    if(tab.kind==="begin"){
      offered.current=tab;
      does.go({at:"new",...(selected?.project&&{project:selected.project})});
    }else choose(tab);
  }
  function close(tab:PaneTab){
    if(tab.kind==="terminal"){void endTerminal(tab);return}
    removeTab(tab);
  }
  function removeTab(tab:PaneTab){
    zoomIn(false);
    change(checkout,{action:"close",tab},p=>{
      const side=p.right_open && right?p.right:p.left;
      const pane=side.panes[side.front];
      const next=pane?.tabs[pane.current];
      const id=owner(next,rows)?.address;
      if(id)restore(p);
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
      case "settings":showPanel("settings");break;
    }
  }
  function select(r:SideRow){
    if(narrow)show(false);
    if(r.remote?.address && !r.remote.offline){
      does.go({at:"thread",thread:r.remote.address});return;
    }
    if(r.kind==="new")does.go({at:"new",project:r.project});
    else if(r.kind==="thread"&&r.thread)choose({kind:"thread",...r.thread});
    else if(r.kind==="run")choose({kind:"run",run:r.id.slice(4)});
    else if(r.kind==="note"||r.kind==="design"){
      const tab={kind:r.kind,name:r.name};
      const thread=r.thread&&owner({kind:"thread",...r.thread},rows)?.address;
      if(thread&&thread!==address){
        openingDoc.current={address:thread,tab};
        does.go({at:"thread",thread});
      }else choose(tab);
    }
  }
  useLayoutEffect(()=>{
    if(!selected?.address)return;
    root.current?.querySelector(".frame-tree [aria-current=true]")?.scrollIntoView({block:"nearest"});
  },[selected?.address,group,visible]);
  const pointer=useRef(false);
  const onRight=right&&showRight;
  const pane=onRight?(drawing.right.length===1?drawing.right[0]:other):(drawing.left.length===1?drawing.left[0]:left);
  const tab=onRight?current:active;
  const [popup,pop]=useState(false);
  const news=useNews(ask,up,popup?undefined:tab,!!world.noticesOut,choose);
  const at:ActionWhere={checkout,room,sides:single?1:2,...(tab&&{tab}),
    ...(selected?.thread?.cwd===checkout&&{thread:selected.thread})};
  useEffect(()=>{
    if(!up||!loaded)return;
    let done=false;
    if(world.open?.state?.folder_gone&&source?.cwd===checkout){list([]);return}
    void ask("actions",{at}).then(reply=>{
      if(done)return;
      if("error" in reply)fail(failureText(reply));else list(reply.result);
    });
    return ()=>{done=true};
  },[up,catalog,checkout,tab,active,single,opened,room.width,high,world.open?.state?.folder_gone]);
  function escape(){
    if(popup)return false;
    if(document.activeElement?.matches(".doc-art textarea.edit"))return false;
    if(zoom)zoomIn(false);
    else if(narrow&&visible)show(false);
    else if(focus)focusMode(false);
    else if(document.activeElement?.closest(".frame-side"))root.current?.querySelector<HTMLElement>("main textarea, main [role=tab]")?.focus();
    else if(single&&showRight)focusRight(false);
    else return false;
    return true;
  }
  async function shell(){
    const id=crypto.randomUUID();
    const reply=await ask("terminal_tab",{op:"create",checkout},id);
    if("error" in reply){fail(failureText(reply));return}
    if(!reply.result.some(t=>t.id===id)){fail("The terminal didn’t open. Check the terminal list.");return}
    choose({kind:"terminal",tab:id});return true;
  }
  function run(id:string,n?:number){
    fail("");
    const action=actions.find(a=>a.id===id);
    if(!action)return;
    if(popup){
      if(id==="pane.left")pop(false);
      if(id==="pane.notice"){pop(false);news.visit()}
      return;
    }
    if(id==="workspace.popups"){pop(true);return}
    if(inCode&&(id==="pane.up"||id==="pane.down")){
      root.current?.querySelector<HTMLElement>(".frame-pane:not([hidden]) "+(id==="pane.up"?".xterm textarea":".focus-reason,main .frame-pane:not([hidden]) .dock textarea"))?.focus();
      return;
    }
    if(id==="pane.close_document"&&tab?.kind==="terminal"){close(tab);return}
    if(id==="pane.zoom"||id==="workspace.zoom"){zoomIn(!zoom);return}
    if(id==="workspace.right_sidebar"){
      if(single&&opened)focusRight(!showRight);else toggleRight(!opened);
      return;
    }
    if(!action.screen){
      order.current=order.current.then(async()=>{
        // The binding may have been drawn before a rapid switch of panes.
        let target=action.target;
        if(id==="workspace.mode" || id==="pane.close_document" || id==="pane.split_right" || id==="pane.split_down"){
          const fresh=await ask("actions",{at});
          if("error" in fresh){fail(fresh.error);return}
          target=fresh.result.find(a=>a.id===id)?.target??null;
        }
        const result=await ask("do",{at,id,...(target&&{target})});
        if("error" in result){fail(result.error);return}
        if(id==="workspace.mode" && (target==="canvas"||target==="chat")){
          sharedMode(target);
          announce(target==="canvas"?"Canvas: your next line is under the last reply.":"Chat: the box stays at the bottom.");
          return;
        }
        if(Array.isArray(result.result)){toggleSide(true);setRows(result.result);return}
        const p=result.result.panes;
        display({checkout,panes:p});
        zoomIn(false);
        if(id==="pane.split_right"||id==="pane.split_down"){
          choosePage(false);focusRight(onRight);
        }else if(id==="pane.close_document"){
          if(!onRight)restore(p);
          if(!p.right_open)focusRight(false);
        }else{
          choosePage(false);focusMode(false);focusRight(p.right_open);
          if(narrow)show(false);
        }
      }).catch(()=>fail("Couldn’t update the layout. Try again."));
      return;
    }
    switch(id){
      case "pane.sidebar":case "workspace.sidebar":toggleSide(!visible);return;
      case "workspace.enter_sidebar":case "pane.enter_sidebar":
        toggleSide(true);
        requestAnimationFrame(()=>root.current?.querySelector<HTMLElement>("nav [aria-current=true],nav .frame-tree button")?.focus());return;
      case "workspace.shell":case "pane.split_terminal":case "pane.new_shell":void shell();return;
      case "workspace.notice":case "pane.notice":news.visit();return;
      case "workspace.layout":visit("settings");return;
      case "pane.focus":case "workspace.focus":toggleFocus();return;
      case "pane.next_tab":case "pane.previous_tab":case "pane.number":case "pane.last_tab":{
        const count=pane?.tabs.length??0;
        const index=n!==undefined?n-1:id==="pane.last_tab"?count-1:((pane?.current??0)+count+(id==="pane.next_tab"?1:-1))%count;
        const next=pane?.tabs[index];
        if(next)choose(next);else fail("There’s no tab there.");
        return;
      }
      case "pane.left":case "pane.up":case "pane.down":case "pane.right":case "pane.next_pane":{
        if(!panes)return;
        const side=onRight?panes.right:panes.left;
        const vertical=id==="pane.up"||id==="pane.down";
        const next=id==="pane.next_pane";
        const forward=id==="pane.right"||id==="pane.down"||next;
        const index=side.front+(forward?1:-1);
        if((next||vertical===(side.split==="below"))&&side.panes[index])activate(onRight,index,true);
        else if(next)activate(opened&&!onRight,0,true);
        else if(!vertical && forward&&!onRight&&opened)activate(true,0,true);
        else if(!vertical&&!forward&&onRight)activate(false,panes.left.panes.length-1,true);
        else if(id==="pane.left"&&!onRight)run("pane.enter_sidebar");
        return;
      }
      case "pane.all_documents":choosePage(true);toggleRight(true);return;
      case "workspace.new_worktree":
        does.go({at:"new",...(selected?.project&&{project:selected.project})});return;
      case "pane.new_tab":
        addTab(onRight);
        return;
      case "workspace.find":case "pane.commands":case "workspace.commands":
        showPanel("find");return;
      case "workspace.agent":{
        const button=root.current?.querySelector<HTMLButtonElement>("main [data-current=true] .dock [data-switch]");
        if(button){button.click();return}
        fail("Open an agent with a model picker first.");return;
      }
      default:fail(action.name+" isn’t available in this view yet.");
    }
  }
  const {menu,normal,choose:press}=useLeader({actions,vim:!!world.vimKeys,run,fail,escape,pointer});
  const normalLabel=normal&&<span class="frame-normal">Normal</span>;
  const groups=new Map<string,FrameAction[]>();
  if(menu)for(const a of actions){
    if(menu!=="all"&&menu!==a.menu)continue;
    const group=menu!=="all"||a.menu==="none"?a.group:a.group==="Go to"?"Move":a.id.endsWith("shortcuts")?"Menus":"Do";
    if(!groups.has(group))groups.set(group,[]);
    groups.get(group)?.push(a);
  }
  const menuTitle=menu==="all"?"All keys":menu==="q"?"Tabs and panes":"Workspace";
  useLayoutEffect(()=>{
    if(pointer.current && visible)move(root.current?.querySelector("nav"),{transform:"translateX(-100%)"},220,"cubic-bezier(0.32,0.72,0,1)",true);
  },[visible]);
  useLayoutEffect(()=>{
    if(pointer.current && showRight)move(root.current?.querySelector("aside"),{transform:single?"translateX(24px)":"translateX(100%)",opacity:0},single?200:220,single?undefined:"cubic-bezier(0.32,0.72,0,1)",true);
  },[showRight]);
  useLayoutEffect(()=>{
    if(!pointer.current)return;
    for(const el of root.current?.querySelectorAll(".frame-pane:nth-child(2)")??[]){
      const below=el.parentElement?.dataset["split"]==="below";
      move(el,{clipPath:below?"inset(0 0 100% 0)":"inset(0 100% 0 0)"},200,undefined,true);
    }
  },[drawing.left.length,drawing.right.length]);
  const sideButton=<button class="frame-icon" aria-label={visible?"Hide sidebar":"Show sidebar"} onClick={()=>toggleSide(!visible)}><Icon of="sidebar"/></button>;
  const end=<button class="frame-icon" aria-label={showRight?"Close the right side":"Open the right side"} onClick={()=>toggleRight(!showRight)}><Icon of="work"/></button>;
  const documentOpen=opened&&(current?.kind==="design"||current?.kind==="note");
  const phoneDoc=single&&documentOpen&&showRight&&!!at.thread;
  const selection=documentOpen&&choice&&choice.about.kind===current.kind&&choice.about.name===current.name?choice:undefined;
  useLayoutEffect(()=>mark(undefined),[checkout,address,current?.kind,documentOpen?current.name:undefined]);
  const docs:Place={ask,checkout,thread:at.thread,open:choose,select:mark,selected:selection,builder,
    build:(name,v)=>builder.current?.(name,v)??"Open a conversation first."};
  const appId=current?.kind==="page"&&typeof current.page==="object"?current.page.app:undefined;
  const editor=useAppEditor(ask,choose,appId,single);
  function tools(current:PaneTab|undefined,front:boolean){
    const page=front&&(route.at==="build"||route.at==="start")?route.at:current?.kind==="page"&&typeof current.page==="string"?current.page:current?.kind;
    return (front&&chooser)||!page||page==="new" ? <Offers key={checkout} side="right" ask={ask} checkout={checkout} thread={at.thread}
      open={openOffer} cancel={()=>{if(chooser)choosePage(false);else if(current)close(current);else toggleRight(false)}}/> : current?.kind==="terminal" ?
        <TerminalPane key={current.tab} tab={current.tab} checkout={checkout} sockets={does.shells}
          details={shells.find(t=>t.id===current.tab)} back={()=>activate(false,0,true)} restart={()=>void restart(current.tab)}/>
      : page==="usage"?<Plan ask={ask}/>
      : page==="tasks"?<Tasks key={checkout} checkout={checkout} does={does} thread={at.thread}
          address={selected?.address===world.open?.thread&&!world.open?.refused?selected?.address??undefined:undefined}
          open={choose} back={()=>{
            zoomIn(false);focusRight(false);
            requestAnimationFrame(()=>root.current?.querySelector<HTMLTextAreaElement>("main .frame-pane[data-current=true] .dock textarea")?.focus());
          }}/>
      : page==="inbox"?<Waiting list={news.waiting} rows={rows} error={news.error} open={choose} up={up} missing={world.machines?.filter(m=>m.state!==undefined&&m.state!=="ok").map(m=>m.name)??[]}/>
      : page==="apps"?<AppList ask={ask} checkout={checkout} open={choose}/>
      : current?.kind==="page"&&typeof current.page==="object"?<AppBoard editor={editor}/>
      : current?.kind==="run"? <RunGraph key={current.run} run={current.run}/>
      : current?.kind==="design"||current?.kind==="note"? <DocumentTab key={JSON.stringify([checkout,current])} tab={current}/>
      : page==="notes"||page==="designs"||page==="docs"? <DocumentTab key={checkout} tab={page}/>
      : page==="changes"?<Diff key={JSON.stringify([checkout,at.thread])} ask={ask} checkout={checkout} thread={at.thread}
          up={up} run={waiting} multiple={rows.filter(r=>r.thread?.cwd===checkout).length>1}
          mark={JSON.stringify(world.open?.state?.files??[])} counts={counts}
          to={route.at==="changes"?route:undefined}
          leave={()=>{toggleRight(false);activate(false,0,true)}} edit={path=>void editChanged(path)} files={()=>choose({kind:"page",page:"files"})}/>
      : content(page) ?? <p class="frame-new">{title(current,rows)} isn’t available in this view yet.</p>;
  }
  function chat(t:PaneTab|undefined){
    const id=owner(t,rows)?.address;
    if(t?.kind==="setup")return t.app===appId?<StepSettings editor={editor}/>:<button onClick={()=>choose({kind:"page",page:{app:t.app}})}>Edit {t.app}</button>;
    if(t?.kind==="step")return <StepThread key={JSON.stringify(t)} run={t.run} id={t.step}/>;
    if(t?.kind==="chooser")return <div class="frame-pages">
      <button onClick={()=>does.go({at:"new",...(selected?.project&&{project:selected.project})})}>New thread</button>
      {rows.filter(r=>r.thread?.cwd===checkout&&r.address!==primaryId).map(r=>
        <button key={r.id} onClick={()=>select(r)}>{r.name}</button>)}
    </div>;
    if(t?.kind==="begin")return begin(t,thread=>{pending.current={draft:t,checkout,thread};refresh(n=>n+1)});
    if(t?.kind==="thread"&&id&&id!==primaryId)return conversation(id,true,t);
    if(t?.kind==="thread"&&id&&id===world.open?.thread)return conversation(id,false,t);
    if(t?.kind==="thread")return <Opening text="Opening the thread…"/>;
    return !t&&(content("empty")??<button class="frame-new" onClick={()=>does.go({at:"new"})}>New thread</button>);
  }
  function sections(toRight:boolean){
    const side=toRight?panes?.right:panes?.left;
    const items=toRight?drawing.right:drawing.left;
    return items.map((p,i)=>{
      const front=items.length===1||i===side?.front;
      const target=items.length===1?side?.front??0:i;
      const t=p.tabs[p.current];
      const focused=front&&toRight===onRight;
      const first=i===0||zoom, last=i===items.length-1||zoom;
      const back=single&&toRight&&<button class="frame-icon" aria-label="Back to the agent" onClick={()=>{zoomIn(false);focusRight(false)}}><Icon of="back"/></button>;
      return <section key={i} data-pane={target} data-current={focused} hidden={(zoom||!!focus)&&!front}
        class="main frame-pane" aria-label={title(t,rows)}
        onFocusIn={()=>activate(toRight,target)} onPointerDown={()=>activate(toRight,target)}>
        <TabRow setupName={editor.step?.title||"Add a step"} changeCounts={changeCounts} shells={shells} label={toRight?"Tools":"Conversations"} first={first&&!zoom&&!focus&&(!toRight?sideButton:single&&<>{back}{sideButton}</>)}
          pane={p} rows={rows} choose={choose} close={close} split={split}
          add={()=>addTab(toRight)}
          last={<>{focused&&normalLabel}
            {focus?<>{focus==="review"&&toRight&&wide<=720&&<button class="frame-unzoom" aria-expanded={showFiles} onClick={()=>revealFiles(!showFiles)}>{files.length} {files.length===1?"file":"files"}</button>}
            <button class="frame-unzoom" onClick={toggleFocus}>{choices.find(c=>c.mode===focus)?.name}</button></>:zoom?focused&&<button class="frame-unzoom" onClick={()=>zoomIn(false)}>Zoomed</button>:last&&<>
              {!toRight&&<button class="frame-icon" aria-label="Focus" aria-haspopup="dialog" onClick={toggleFocus}><Icon of="expand"/></button>}
              {(toRight||!showRight)&&end}
            </>}
          </>}/>
        {!toRight&&front&&inCode&&(waiting?.ask?
          <FocusQuestion key={JSON.stringify(waiting.ask.key)} question={waiting.ask} project={waiting.project} ask={ask} up={up}/>:
          <div class="focus-strip">
          <strong>{selected?.name}</strong><span>{selected?.state}</span>
          {place&&<span>About {place.file}, line {place.line}</span>}
        </div>)}
        <Runs.Provider value={{ask,open:choose,single,back:()=>focusRight(false)}}>
        <Documents.Provider value={front||toRight?docs:undefined}>
        <SafePane body={()=>toRight?tools(t,front):<EditorContext.Provider value={front&&place?{kind:"line",file:place.file,line:place.line}:undefined}>{chat(t)}</EditorContext.Provider>}/>
        </Documents.Provider></Runs.Provider>
      </section>
    });
  }
  return <div ref={root} data-new-layout="" data-doc-mobile={phoneDoc||undefined} data-only={focus||undefined} data-single={single} data-focus={right?"right":"left"}>
    {visible && <Projects rows={catalog} problem={projectError} retry={()=>{projectFailed("");refreshProjects.current()}} waiting={news.waiting?.length??0} active={address} group={group} groupBy={groupBy} fold={r=>void set({fold:[r.id,!r.folded]})}
      select={select} visit={visit} hide={narrow?()=>show(false):undefined}/>}
    <main data-unlisted={unlisted} hidden={!remoteNew&&!showLeft&&!phoneDoc&&!routeOpening||narrow&&visible} class="main" aria-label={selected?.name||"Conversation"}
      onKeyDownCapture={e=>{
        if(focus!=="review"||!(e.target instanceof HTMLTextAreaElement)||!e.target.closest(".dock")||e.target.value||!files.length)return;
        if(e.key!=="ArrowDown"&&e.key!=="ArrowUp")return;
        e.preventDefault();e.stopPropagation();
        void reviewFile(files,(fileIndex+files.length+(e.key==="ArrowDown"?1:-1))%files.length);
      }}
      style={!unlisted&&drawing.across!==undefined&&!zoom&&!focus?{flex:"0 0 "+drawing.across+"px"}:{}} data-split={panes?.left.split}>
      {remoteNew ? content("remote-new") : unlisted && (world.open?.refused || (loaded && world.open?.state)) ? content("unlisted")
        : unlisted && !panes ? <Opening text="Opening the thread…"/> : (panes||!routeOpening)&&sections(false)}
    </main>
    {picking&&<FocusMenu choices={choices} choose={mode=>void chooseFocus(mode)} cancel={()=>pick(false)}/>}
    {focus==="review"&&(wide>720||showFiles)&&<div class="focus-files" role="group" aria-label="Changed files">
      {files.map((file,i)=><button key={file.name} title={file.name} aria-current={i===fileIndex} onClick={()=>void reviewFile(files,i)}>{file.name}</button>)}
    </div>}
    {opened&&!remoteNew&&<aside hidden={!showRight||narrow&&visible} class="main" aria-label={title(current,rows)} data-split={panes?.right.split}>
      {sections(true)}
    </aside>}
    {finder&&<Offers key={checkout} side="left" ask={ask} checkout={checkout} thread={at.thread} open={openOffer} cancel={()=>find(false)}/>}
    {menu&&<div class="leader" role="dialog" aria-label={menuTitle} onMouseDown={e=>e.preventDefault()}>
      <span class="hidden" role="status">{menuTitle} {groups.keys().next().value}</span>
      {[...groups].map(([name,items])=><section key={name}>
        <h2>{name}</h2>
        {items.map(a=><button key={a.id} aria-disabled={!!a.blocked} title={a.blocked??a.name} onClick={()=>press(a)}>
          <kbd>{menu==="all"&&a.menu!=="none"?a.leader+" ":""}{a.key==="Space"?"␣":a.key==="Enter"?"⏎":a.key}</kbd>{a.name}
        </button>)}
      </section>)}
    </div>}
    {popup?<Popup does={does} checkout={checkout} agent={source?.agent??""} hide={()=>pop(false)}
      waiting={news.waiting?.at(-1)?.from} visit={()=>{pop(false);news.visit()}}/>:news.notice}
    {routeOpening&&(routeProblem?<div class="frame-error" role="alert">{routeProblem} <button onClick={()=>{refreshProjects.current();retryRoute(n=>n+1)}}>Try again</button></div>
      : <Opening className="frame-error" text={route.at==="new"?"Opening the composer…":`Opening ${route.at}…`}/>)}
    {notice&&!error&&!routeOpening&&<div role="status" class="frame-error">{notice}</div>}
    {error&&<div role="alert"><button class="frame-error" onClick={()=>fail("")}>{error}</button></div>}
    {panel==="settings"&&<SettingsPanel ask={ask} close={()=>showPanel(undefined)}/>}
    {panel==="find"&&<SearchPanel ask={ask} place={at} close={()=>showPanel(undefined)}
      available={({opens,koala_address})=>opens.kind!=="tab"||opens.tab.kind!=="thread"||
        !!owner(opens.tab,rows)?.address||!!world.threads?.some(t=>t.koala&&t.thread===koala_address)}
      open={({opens,koala_address})=>{
        if(opens.kind==="action")return run(opens.id);
        if(opens.tab.kind==="thread"){
          focusRight(false);
          if(opened&&!koala_address)zoomIn(true);
          if(koala_address)return does.go({at:"thread",thread:koala_address});
        }
        choose(opens.tab);
      }}/>}
  </div>
}
