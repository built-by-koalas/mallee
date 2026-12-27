import {useEffect,useState} from "preact/hooks";
import type {Does} from "../App.tsx";
import type {World} from "../world.ts";
import type {Places} from "../wire.ts";
import {nameOf} from "../list.ts";
import {failureText} from "../words.ts";
import {clock} from "../stop/words.ts";
import {Opening} from "./Pane.tsx";

export function Machines({world,does,add,up}:{world:World;does:Does;add:()=>void;up:boolean}){
  const [places,show]=useState<Places>();
  const [error,fail]=useState<string|Error>("");
  const [selected,select]=useState("");
  const [reload,retry]=useState(0);
  useEffect(()=>{
    if(!up)return;
    let done=false,timer=0;
    async function load(){
      const reply=await does.ask("places",{});
      if(done)return;
      if("error" in reply)fail(reply.kind==="broken"?new Error(failureText(reply)):failureText(reply));
      else{fail("");show(reply.result)}
      timer=window.setTimeout(load,4000);
    }
    void load();
    return ()=>{done=true;clearTimeout(timer)};
  },[does.ask,up,reload]);
  if(error instanceof Error)throw error;
  if(error)return <div role="alert" class="pane-state">{error} <button class="b" onClick={()=>retry(reload+1)}>Try again</button></div>;
  if(!places)return <Opening text="Reading machines…"/>;
  return <div class="machine-list scroll">
    <h2>Machines</h2>
    <details><summary>Add or check a machine</summary>
      <p>First verify the host key and sign in with SSH in Terminal. Then run <code>mallee machine add NAME USER@HOST</code>.</p>
      <p>Check a saved connection with <code>mallee machine check NAME</code>.</p>
    </details>
    {places.machines.map((machine,index)=>{
      const open=selected===machine.name;
      const here=index===0;
      const online=machine.state==="ok";
      const threads=world.threads?.filter(t=>t.machine===machine.name||here&&t.machine===world.host)??[];
      const groups=new Map<string,Map<string,typeof threads>>();
      for(const p of machine.projects)groups.set(p.name,new Map());
      for(const t of threads){
        const project=t.project||"Other threads";
        const trees=groups.get(project)??new Map<string,typeof threads>();
        const tree=[t.worktree||"Main checkout",t.branch].filter(Boolean).join(" · ");
        trees.set(tree,[...trees.get(tree)??[],t]);
        groups.set(project,trees);
      }
      const name=here&&["localhost","127.0.0.1"].includes(location.hostname)?"This Mac":machine.name;
      return <section key={machine.name}>
        <button class="machine-row" aria-expanded={open} onClick={()=>select(open?"":machine.name)}>
          <span aria-hidden="true">{online?"●":"○"}</span>
          <strong>{name}</strong>
          <span class="machine-folders">{machine.projects.map(p=>p.name).join(", ")}</span>
          <span>{online?threads.length+(threads.length===1?" thread":" threads"):machine.state==="connecting"?"Connecting…":machine.offline_since!==undefined?"No answer since "+clock(machine.offline_since*1000):"No answer"}</span>
        </button>
        {open&&<div class="machine-detail">
          {[...groups].map(([name,trees])=>{
            const project=machine.projects.find(p=>p.name===name);
            return <div key={name}>
              {project?<button disabled={!online} onClick={()=>does.go({at:"new",project:project.id})}><strong>{name}</strong> + New thread</button>:<strong>{name}</strong>}
              {[...trees].map(([tree,items])=><details key={tree}>
                <summary>{tree} ({items.length})</summary>
                {items.map(t=><button key={t.thread} onClick={()=>does.go({at:"thread",thread:t.thread})}>{nameOf(t)}</button>)}
              </details>)}
            </div>
          })}
          {here&&<button class="b" onClick={add}>Add a project</button>}
        </div>}
      </section>
    })}
  </div>;
}
