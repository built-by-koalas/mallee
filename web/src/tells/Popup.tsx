import {useEffect,useLayoutEffect,useRef,useState} from "preact/hooks";
import type {Does} from "../App.tsx";
import {TerminalPane} from "../Shell.tsx";
import type {PopupEntry,PopupOpen,TerminalTab} from "../wire.ts";
import "./popup.css";

type Props={does:Does;checkout:string;agent:string;hide:()=>void;waiting:string|undefined;visit:()=>void};

export function Popup({does,checkout,agent,hide,waiting,visit}:Props){
  const [rows,list]=useState<PopupEntry[]>([]);
  const [error,fail]=useState("");
  const [busy,wait]=useState(false);
  const [review,confirm]=useState<{name:string;answer:Extract<PopupOpen,{kind:"confirm"}>}>();
  const [tab,attach]=useState<TerminalTab>();
  const dialog=useRef<HTMLDivElement>(null);
  const latest=useRef(hide);
  latest.current=hide;
  useLayoutEffect(()=>{
    const previous=document.activeElement;
    const el=dialog.current;
    const behind=el?.parentElement?.parentElement?.querySelectorAll<HTMLElement>(":scope > main,:scope > aside,:scope > nav");
    behind?.forEach(n=>n.inert=true);
    return ()=>{
      behind?.forEach(n=>n.inert=false);
      if(previous instanceof HTMLElement&&previous.isConnected)previous.focus({preventScroll:true});
    };
  },[]);
  useLayoutEffect(()=>{
    if(!tab)dialog.current?.querySelector<HTMLElement>(review?"[data-cancel]":".popup-list button")?.focus();
  },[rows,review,tab]);
  useEffect(()=>{
    let gone=false,timer:number;
    async function read(){
      const reply=await does.ask("popups",{checkout});
      if(gone)return;
      if("error" in reply)fail(reply.error);
      else if(!tab)list(reply.result);
      else if(!reply.result.some(p=>p.open===tab.id)){latest.current();return}
      if(tab)timer=window.setTimeout(read,1300);
    }
    void read();
    return ()=>{gone=true;clearTimeout(timer)};
  },[checkout,tab]);
  async function launch(name:string,trust?:string){
    if(busy)return;
    wait(true);fail("");
    const r=await does.ask("popup",{name,checkout,agent,...(trust&&{trust})},crypto.randomUUID());
    wait(false);
    if("error" in r){confirm(undefined);fail(r.error);return}
    if(r.result.kind==="confirm")confirm({name,answer:r.result});
    else{confirm(undefined);attach(r.result.tab)}
  }
  async function end(){
    if(!tab){hide();return}
    wait(true);
    const reply=await does.ask("terminal_tab",{checkout,op:"close",tab:tab.id,sure:false},crypto.randomUUID());
    wait(false);
    if("error" in reply)fail(reply.error);else hide();
  }
  return <div class="popup-layer" onPointerDown={e=>{if(e.target===e.currentTarget&&!busy)hide()}}>
    <div class="popup-card" ref={dialog} role="dialog" aria-modal="true" aria-label={tab?.title??"Popups"} data-running={!!tab}
      onKeyDown={e=>{if(!tab&&e.key==="Escape"&&!busy){e.preventDefault();if(review)confirm(undefined);else hide()}}}>
      <header><strong>{tab?.title??"Popups"}</strong>
        {waiting&&<button class="popup-ask" onClick={visit}>◆ {waiting} asks you something　⌃Q A open</button>}
        <button aria-label="Close popup" disabled={busy} onClick={end}>×</button></header>
      {error&&<p role="alert">{error}</p>}
      {tab?<TerminalPane tab={tab.id} checkout={checkout} sockets={does.shells} details={tab} back={hide} restart={hide}/>:
        review?<div class="popup-review"><p>{review.answer.question}</p>
          <button disabled={busy} class="b pri" onClick={()=>launch(review.name,review.answer.sha256)}>Run</button>
          <button data-cancel disabled={busy} onClick={()=>confirm(undefined)}>Not now</button></div>:
        <div class="popup-list">{rows.map(row=><button key={row.name} disabled={busy} onClick={()=>launch(row.name)}>
          <strong>{row.name}</strong><span>{row.hint}</span>{row.open&&<small>open</small>}
          <small>{{built_in:"Built in",project:"This project",yours:"Yours"}[row.from]}</small>
        </button>)}</div>}
    </div>
  </div>
}
