import { useEffect, useId, useLayoutEffect, useRef, useState } from "preact/hooks";
import type { Link } from "./link.ts";
import type { Offer, PaneTab, ThreadKey } from "./wire.ts";
import { Icon, Logo } from "./Marks.tsx";
import "./offers.css";

type Props = {
  ask: Link["ask"]; checkout:string; thread:ThreadKey|undefined; side:"left"|"right";
  open:(tab:PaneTab)=>void; cancel:()=>void;
};

function sign(row:Offer) {
  if(row.opens.kind==="agent")return <Logo agent={row.opens.provider}/>;
  switch(row.icon){
    case "±":return <Icon of="changes"/>;
    case "○":return <Icon of="ring"/>;
    case "≡":return <Icon of="files"/>;
    case "▦":return <Icon of="box"/>;
    case "▸":return <Icon of="folder"/>;
    default:return <Icon of="command"/>;
  }
}

export function Offers({ask,checkout,thread,side,open,cancel}:Props) {
  const dialog=useRef<HTMLDialogElement>(null);
  const input=useRef<HTMLInputElement>(null);
  const left=side==="left";
  const id=useId();
  const [words,type]=useState("");
  const [rows,list]=useState<Offer[]>([]);
  const [index,select]=useState(0);
  const [error,fail]=useState("");
  const [loading,wait]=useState(true);
  const sending=useRef(false);
  useLayoutEffect(()=>{
    const element=dialog.current;
    element?.showModal();
    input.current?.focus();
    return ()=>element?.close();
  },[]);
  useEffect(()=>{
    let current=true;
    wait(true);
    fail("");
    void ask("offers",{checkout,side,words,...(thread&&{thread})}).then(answer=>{
      if(!current)return;
      if("error" in answer){fail(answer.error);list([])}
      else list(answer.result);
      select(0);
      wait(false);
    });
    return ()=>{current=false};
  },[checkout,side,words,thread?.agent,thread?.cwd,thread?.id]);
  useLayoutEffect(()=>{
    document.getElementById(id+"-"+index)?.scrollIntoView({block:"nearest"});
  },[index,rows]);
  async function pick(row:Offer|undefined) {
    if(!row||loading||sending.current)return;
    sending.current=true;
    const result=await ask("open_offer",{checkout,opens:row.opens},crypto.randomUUID());
    if("error" in result){sending.current=false;fail(result.error);return}
    open(result.result);
  }
  const placeholder=left?"Start an agent, or run anything, like nvim":"Open something, or run a command";
  const picker=<div class="offers">
    <input ref={input} role="combobox" aria-expanded="true" aria-controls={id} aria-label={placeholder} autoComplete="off"
      aria-activedescendant={!loading&&rows[index]?id+"-"+index:undefined} placeholder={placeholder} value={words}
      onInput={e=>{wait(true);type(e.currentTarget.value)}}
      onKeyDown={e=>{
        if(e.isComposing)return;
        if(e.key==="Escape"){e.preventDefault();cancel()}
        if(e.key==="Enter"){e.preventDefault();if(!e.repeat)void pick(rows[index])}
        if(rows.length&&(e.key==="ArrowUp"||e.key==="ArrowDown")){
          e.preventDefault();
          select((index+(e.key==="ArrowUp"?-1:1)+rows.length)%rows.length);
        }
      }}/>
    {error&&<p role="alert">{error}</p>}
    <div role="listbox" aria-label="New tab" aria-busy={loading} id={id}>
      {rows.map((row,i)=><div role="presentation" key={i}>
        {!left&&rows[i-1]?.group!==row.group&&<h2>{row.group}</h2>}
        <button role="option" tabIndex={-1} aria-selected={index===i} id={id+"-"+i}
          onMouseDown={e=>e.preventDefault()} onClick={()=>void pick(row)}>
          {sign(row)}<span>{row.name}</span><small>{row.note}</small>
        </button>
      </div>)}
    </div>
  </div>;
  return left?<dialog ref={dialog} class="offer-dialog" aria-label="New tab" onCancel={cancel}
    onClick={e=>{if(e.target===e.currentTarget)cancel()}}>{picker}</dialog>:picker;
}
