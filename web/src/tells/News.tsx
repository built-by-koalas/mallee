import {useEffect,useLayoutEffect,useRef,useState} from "preact/hooks";
import type {Link} from "../link.ts";
import type {FrameNews,InboxWaiting,PaneTab} from "../wire.ts";
import {Mark} from "../TabRow.tsx";
import {show} from "./browser.ts";
import "./news.css";

const words=(n:FrameNews)=>n.who+({asks:" asks you something",failed:" ended before it was done",done:" is done"}[n.what]);

export function useNews(ask:Link["ask"],up:boolean,tab:PaneTab|undefined,outside:boolean,open:(tab:PaneTab)=>void){
  const looking=tab?.kind==="thread"?tab.id:tab?.kind==="step"||tab?.kind==="run"?tab.run:"";
  const [waiting,set]=useState<InboxWaiting[]>();
  const [error,fail]=useState("");
  const [items,put]=useState<FrameNews[]>([]);
  const [hover,over]=useState(false),[focused,focus]=useState(false);
  const latest=useRef({open,outside});
  latest.current={open,outside};
  const order=useRef(Promise.resolve());
  useEffect(()=>{
    if(!up)return;
    const tell=()=>{
      const params=document.hasFocus()&&!document.hidden?{thread:looking}:{};
      order.current=order.current.then(async()=>{await ask("looks",params)});
    };
    tell();
    window.addEventListener("focus",tell);
    window.addEventListener("blur",tell);
    document.addEventListener("visibilitychange",tell);
    return ()=>{
      window.removeEventListener("focus",tell);
      window.removeEventListener("blur",tell);
      document.removeEventListener("visibilitychange",tell);
    };
  },[up,looking,ask]);
  useEffect(()=>{
    if(!up)return;
    let gone=false,timer:number;
    const shown=new Map<string,{close:()=>void;question:boolean}>();
    async function load(){
      const reply=await ask("news",{});
      if(gone)return;
      if("result" in reply && reply.result.length){
        put(old=>[...old,...reply.result]);
        if(latest.current.outside&&!document.hasFocus())for(const n of reply.result){
          const close=show(words(n),"Mallee",n.id,()=>latest.current.open(n.opens));
          shown.set(n.id,{close,question:n.what==="asks"});
          window.setTimeout(()=>{close();shown.delete(n.id)},8000);
        }
      }
      const list=await ask("inbox",{});
      if(gone)return;
      if("error" in list)fail(list.error);
      else{
        fail("");set(list.result);
        const ids=new Set(list.result.map(q=>q.id));
        put(old=>old.some(n=>n.what==="asks"&&!ids.has(n.id))?old.filter(n=>n.what!=="asks"||ids.has(n.id)):old);
        for(const [id,{close,question}] of shown)if(question&&!ids.has(id)){close();shown.delete(id)}
      }
      timer=window.setTimeout(load,1500);
    }
    void load();
    return ()=>{gone=true;clearTimeout(timer);for(const {close} of shown.values())close()};
  },[ask,up]);
  const now=items.at(-1);
  function dismiss(){put([]);over(false);focus(false)}
  function visit(){
    open(items.length===1&&now?now.opens:{kind:"page",page:"inbox"});
    dismiss();
  }
  useEffect(()=>{
    if(!now||hover||focused)return;
    const timer=window.setTimeout(dismiss,8000);
    return ()=>clearTimeout(timer);
  },[now,hover,focused]);
  const panel=useRef<HTMLDivElement>(null);
  useLayoutEffect(()=>{
    const el=panel.current;
    if(!el)return;
    const docks=document.querySelectorAll<HTMLElement>("[data-new-layout] .dock");
    const place=()=>{
      let bottom=16;
      for(const dock of docks){
        const r=dock.getBoundingClientRect();
        if(r.width&&r.right>innerWidth-el.offsetWidth-16&&r.bottom>innerHeight-el.offsetHeight-16){
          bottom=Math.max(bottom,innerHeight-r.top+8);
        }
      }
      el.style.bottom=bottom+"px";
    };
    place();
    const observer=new ResizeObserver(place);
    for(const d of docks)observer.observe(d);
    window.addEventListener("scroll",place,true);
    window.addEventListener("resize",place);
    return ()=>{observer.disconnect();window.removeEventListener("scroll",place,true);window.removeEventListener("resize",place)};
  },[now,looking]);
  const notice=now&&<div ref={panel} class="frame-news" role="status" onMouseEnter={()=>over(true)} onMouseLeave={()=>over(false)}
    onFocusIn={()=>focus(true)} onFocusOut={()=>focus(false)} onKeyDown={e=>{if(e.key==="Escape"){e.stopPropagation();dismiss()}}}>
    <button onClick={visit}><Mark state={now.what}/><span><strong>{words(now)}{items.length>1&&" · "+(items.length-1)+" more"}</strong>
      <small>{now.title||now.project}</small></span></button>
    <button aria-label="Dismiss notice" onClick={dismiss}>×</button>
  </div>;
  return {waiting,error,notice,visit};
}
