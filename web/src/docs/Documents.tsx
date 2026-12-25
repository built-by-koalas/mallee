import { Opening } from "../ui/Pane.tsx";
import { createContext } from "preact";
import { useContext, useEffect, useRef, useState } from "preact/hooks";
import type { Link } from "../link.ts";
import type { DocumentSummary, StoryAbout, ThreadKey } from "../wire.ts";
import { Canvas, Preview } from "./Design.tsx";
import { Note } from "./Note.tsx";
import "./documents.css";

type Document = {kind:"design"|"note";name:string};
export type Selection = {about:StoryAbout;label:string;edit?:()=>void};
export type Place = {
  checkout:string; ask:Link["ask"]; thread:ThreadKey|undefined;
  open:(doc:Document)=>void; build:(name:string,version:number)=>string;
  builder:{current:Place["build"]|undefined};
  selected:Selection|undefined; select:(item?:Selection)=>void;
};
export const Documents=createContext<Place|undefined>(undefined);

export function DocumentTab({tab}:{tab:Document|"docs"|"notes"|"designs"}) {
  const place=useContext(Documents)!;
  if(typeof tab==="string")return <Index key={tab} page={tab} place={place}/>;
  return tab.kind==="design"?<Canvas name={tab.name} place={place}/>:<Note name={tab.name} place={place}/>;
}

const empty={
  docs:["No notes or designs yet","Ask an agent to write or draw one."],
  notes:["No notes yet","Ask an agent to write one."],
  designs:["No designs yet","Ask an agent to draw one."],
} as const;

const clock=new Intl.DateTimeFormat(undefined,{hour:"numeric",minute:"2-digit"});
function Index({page,place}:{page:"docs"|"notes"|"designs";place:Place}){
  const {checkout,thread,ask}=place;
  const [items,set]=useState<DocumentSummary[]>();
  const [error,fail]=useState("");
  useEffect(()=>{
    let done=false,timer=0;
    async function read(){
      const reply=await ask("documents",{checkout,...(thread&&{thread})});
      if(done)return;
      fail("error" in reply?reply.error:"");
      if("result" in reply)set(reply.result.filter(item=>page==="docs"||page===item.kind+"s"));
      timer=window.setTimeout(read,3000);
    }
    void read();
    return ()=>{done=true;clearTimeout(timer)};
  },[checkout,thread?.agent,thread?.id,page,ask]);
  return <div class="docs-index">
    {error?<p role="alert">{error}</p>:!items?<Opening text="Opening documents…"/>:!items.length?
      <div class="docs-empty"><h2>{empty[page][0]}</h2><p>{empty[page][1]}</p></div>:
      [true,false].map(here=>{
        const list=items.filter(i=>i.here===here);
        return list.length>0&&<section key={String(here)}>
          <h2>{here?"From this thread":"Elsewhere in "+(checkout.split("/").at(-1)||checkout)}</h2>
          {list.map(d=><button key={d.kind+d.name} onClick={()=>place.open({kind:d.kind,name:d.name})}>
            <span aria-hidden="true">{d.kind==="note"?"≡":"⧉"}</span>
            <strong>{d.title||d.name}</strong>
            <small>{d.kind==="note"?"Note · "+d.by:"Design · version "+d.version}, {clock.format(d.at*1000)}</small>
          </button>)}
        </section>;
      })}
  </div>;
}

export function DocumentCard({kind,name,version,latest}:{kind:"doc"|"design";name:string;version:number;latest:boolean}){
  const place=useContext(Documents);
  const ref=useRef<HTMLButtonElement>(null);
  const [show,display]=useState(false);
  useEffect(()=>{
    const el=ref.current;
    if(!el||!latest||kind!=="design")return;
    const observer=new IntersectionObserver(entries=>{if(entries.some(e=>e.isIntersecting)){display(true);observer.disconnect()}});
    observer.observe(el);
    return ()=>observer.disconnect();
  },[latest,kind]);
  if(!place)return <p>{name} · v{version}</p>;
  return <button ref={ref} class={latest?"docs-card":"docs-older"} onClick={()=>place.open({kind:kind==="doc"?"note":"design",name})}>
    <span><strong>{name}</strong> · version {version}<b>Open</b></span>
    {latest&&kind==="design"&&show&&<Preview place={place} name={name} version={version}/>}
  </button>;
}

export function Versions({version,history,choose,restore,disabled=false}:{
  version:number;history:[number,string,number][]|[number,string,number,string][];
  choose:(n:number)=>void;restore:(()=>void)|undefined;disabled?:boolean;
}){
  const latest=history[0]?.[0]??version;
  return <>
    <select disabled={disabled} aria-label="Version" value={version} onChange={e=>choose(Number(e.currentTarget.value))}>
      {history.map(([n,by])=><option key={n} value={n}>Version {n} · {by}</option>)}
    </select>
    {version<latest&&<>
      <button disabled={disabled} onClick={()=>choose(latest)}>Version {latest} is newer</button>
      <button disabled={disabled||!restore} onClick={restore}>Use this one</button>
    </>}
  </>;
}
