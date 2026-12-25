import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { lettersOn } from "./letters.ts";
import { resolveOs } from "./start/logic.ts";
import type { FrameAction } from "./wire.ts";

export type Menu = "space" | "q" | "all";
interface Bindings {
  actions:FrameAction[];
  vim:boolean;
  run:(id:string,n?:number)=>void;
  fail:(why:string)=>void;
  escape:()=>boolean;
  pointer:{current:boolean};
}

function keyName(e:KeyboardEvent):string {
  const name=({ArrowUp:"↑",ArrowDown:"↓",ArrowLeft:"←",ArrowRight:"→"," ":"Space"} as Record<string,string>)[e.key]??e.key;
  if(!e.ctrlKey&&!e.metaKey&&!e.altKey)return name;
  return (e.ctrlKey?"⌃":"")+(e.altKey?"⌥":"")+(e.metaKey?"⌘":"")+(e.shiftKey?"⇧":"")+name.toUpperCase();
}

export function useLeader(bindings:Bindings) {
  const [menu,render]=useState<Menu>();
  const [normal,mode]=useState(false);
  const open=useRef<Menu|undefined>(undefined);
  const reading=useRef(false);
  const read=(value:boolean)=>{reading.current=value;mode(value)};
  const latest=useRef(bindings);
  latest.current=bindings;
  const show=(next?:Menu)=>{open.current=next;render(next)};
  const choose=(action:FrameAction,n?:number)=>{
    show();
    if(action.blocked)latest.current.fail(action.blocked);
    else if(action.id==="workspace.shortcuts"||action.id==="pane.shortcuts")show("all");
    else latest.current.run(action.id,n);
  };
  useLayoutEffect(()=>{
    const mac=resolveOs(undefined)==="mac";
    let g=0, escape=-Infinity;
    const carets=new WeakMap<HTMLTextAreaElement,[number,number]>();
    function key(e:KeyboardEvent){
      const b=latest.current;
      b.pointer.current=false;
      if(e.isComposing||e.keyCode===229||["Dead","Process","Alt","Shift","Control","Meta","AltGraph"].includes(e.key))return;
      if(document.querySelector("dialog[open]"))return;
      const el=e.target instanceof HTMLElement?e.target:undefined;
      const pane=el?.closest(".frame-pane")??document.querySelector("main .frame-pane[data-current=true]")??document;
      const field=el?.closest("textarea,input,select,[contenteditable]");
      const shell=el?.closest(".xterm");
      const name=keyName(e);
      const take=()=>{e.preventDefault();e.stopImmediatePropagation()};
      const byId=(id:string,n?:number)=>{
        const action=b.actions.find(a=>a.id===id);
        if(action)choose(action,n);
        else b.fail("The keys are still loading. Try again.");
      };
      const q=b.actions.find(a=>a.menu==="q")?.leader??"⌃Q";
      const z=b.actions.find(a=>a.menu==="space")?.leader??"⌃Z";
      const isQ=name===q||(!mac&&name==="⌥Q");
      if(open.current){
        if(shell && isQ && open.current==="q"){show();return}
        take();
        if(name==="Escape"){show();return}
        if(open.current==="all"){
          const items=[...document.querySelectorAll<HTMLButtonElement>(".leader button")];
          const i=items.findIndex(item=>item===el);
          if(name==="ArrowDown"||name==="↓"||name==="Tab")items[(i+1)%items.length]?.focus();
          else if(name==="↑")items[(i+items.length-1)%items.length]?.focus();
          else if(name==="Enter")items[i]?.click();
          return;
        }
        const prefix=open.current;
        const leader=prefix==="q"?q:z;
        const n=prefix==="q"&&/^[1-9]$/.test(name)?Number(name):undefined;
        const action=b.actions.find(a=>(a.menu===prefix&&[a.key,...a.aliases].includes(n?"1–9":name))||
          (a.menu==="none"&&[a.key,...a.aliases].includes(leader+" "+name)));
        if(action)choose(action,n);
        else {show();b.fail("Nothing on "+name+". Ctrl+Z then ? lists the keys.")}
        return;
      }
      if(shell&&!isQ)return;
      if(e.code==="Backquote" && e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey){
        take();if(!e.repeat)byId("workspace.shell");return;
      }
      if(isQ || (name===z && (mac||!field||z!=="⌃Z"))){
        take();if(!e.repeat)show(isQ?"q":"space");return;
      }
      if((mac&&name==="⌘K")||(!shell&&name==="⌃K")){
        take();
        if(b.actions.length)byId("workspace.find");
        else window.dispatchEvent(new Event("mallee-find"));
        return;
      }
      if(name==="⌃R"&&!shell){take();byId("workspace.review");return}
      if(name==="F1"){take();show("all");return}
      if(el?.closest(".checkout-diff,.around-sheet,.frame-news"))return;
      if(name==="Escape"&&el?.closest(".pane-menu,.offers,.app-menu"))return;
      if(name==="Escape"&&b.escape()){take();return}
      if(name==="Tab" && el?.closest("aside") && !field && !el.closest("[role=tablist]")){
        take();byId(e.shiftKey?"pane.previous_tab":"pane.next_tab");return
      }
      if(!b.vim||!lettersOn())return;
      if(name==="Escape" && !e.repeat && el instanceof HTMLTextAreaElement && el.closest("main .dock")){
        carets.set(el,[el.selectionStart,el.selectionEnd]);
        escape=e.timeStamp;
        read(true);
        const log=pane.querySelector<HTMLElement>(".log,.scroll");
        if(log){log.tabIndex=-1;log.focus({preventScroll:true})}else el.blur();
        // Composer must still see the first Escape for its double-Escape stop.
        return;
      }
      if(!reading.current||field||el?.closest("aside,nav"))return;
      if(name==="Escape" && e.timeStamp-escape<1000)return;
      const box=pane.querySelector<HTMLTextAreaElement>(".dock textarea");
      const caret=box&&carets.get(box);
      if(name==="i"||name==="a"){
        take();read(false);box?.focus({preventScroll:true});if(caret)box?.setSelectionRange(...caret);return;
      }
      if(name==="Space"){take();show("space");return}
      if(name==="?"){take();show("all");return}
      if(name==="/"){take();byId("workspace.find");return}
      if(name==="q"){take();byId("pane.close_document");return}
      const twice=e.timeStamp-g<1100&&g>0;
      g=name==="g"&&!twice?e.timeStamp:0;
      if(twice&&(name==="t"||name==="T")){take();byId(name==="t"?"pane.next_tab":"pane.previous_tab");return}
      if(name==="⌃D"||name==="⌃U"){
        take();const log=pane.querySelector<HTMLElement>(".scroll");
        if(log)log.scrollBy(0,log.clientHeight*(name==="⌃D"?0.5:-0.5));return
      }
      if(!["j","k","g","G","h","l","Enter"].includes(name))return;
      take();
      if(name==="g"&&!twice)return;
      const parts=[...pane.querySelectorAll<HTMLElement>(".column .person,.column .prose:not(.person .prose)")].filter(p=>p.checkVisibility());
      const i=parts.findIndex(p=>p===el);
      if(name==="Enter"||name==="l"||name==="h"){
        parts[i]?.querySelector<HTMLButtonElement>(name==="h"?"button[aria-expanded=true]":"button")?.click();return;
      }
      const item=parts[name==="g"?0:name==="G"?parts.length-1:Math.max(0,Math.min(parts.length-1,i+(name==="j"?1:-1)))];
      if(item){item.tabIndex=-1;item.focus({preventScroll:true});item.scrollIntoView({block:"nearest"})}
    }
    function outside(e:PointerEvent){
      latest.current.pointer.current=true;
      if(e.target instanceof Element && !e.target.closest(".leader")){
        show();if(e.target.closest(".dock"))read(false);
      }
    }
    document.addEventListener("keydown",key,true);
    document.addEventListener("pointerdown",outside,true);
    return ()=>{document.removeEventListener("keydown",key,true);document.removeEventListener("pointerdown",outside,true)};
  },[]);
  return {menu,normal,choose,show};
}
