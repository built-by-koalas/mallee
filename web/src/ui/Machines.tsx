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
  if(!places)return up ? <Opening text="Reading machines…"/> : <p role="status">Disconnected. Reconnect to read machines.</p>;
  return <div class="machine-list scroll">
    <h2>Machines</h2>
    {!up && <p role="status">Disconnected. Showing the last machine list.</p>}
    <details><summary>Add or check a machine</summary>
      <p>First verify the host key and sign in with SSH in Terminal. Then run <code>mallee machine add NAME USER@HOST</code>.</p>
      <p>Check a saved connection with <code>mallee machine check NAME</code>.</p>
    </details>
    {places.machines.map((machine,index)=>{
      const open=selected===machine.name;
      const here=index===0;
      const online=up&&machine.state==="ok";
      const threads=world.threads?.filter(t=>t.machine===machine.name||here&&t.machine===world.host)??[];
      const groups=new Map<string,Map<string,typeof threads>>();
      const projectsByName = new Map<string, typeof machine.projects>();
      for (const project of machine.projects) {
        projectsByName.set(project.name, [...projectsByName.get(project.name) ?? [], project]);
        groups.set(project.id, new Map(project.worktrees.map(tree => [checkoutName(tree.name, tree.branch), []])));
      }
      for (const thread of threads) {
        const matches = projectsByName.get(thread.project);
        const group = matches?.length === 1 ? matches[0]!.id : thread.project;
        const trees = groups.get(group) ?? new Map<string, typeof threads>();
        const tree = checkoutName(thread.worktree, thread.branch);
        trees.set(tree, [...trees.get(tree) ?? [], thread]);
        groups.set(group, trees);
      }
      const name=here&&["localhost","127.0.0.1"].includes(location.hostname)?"This Mac":machine.name;
      return <section key={machine.name}>
        <button class="machine-row" aria-expanded={open} onClick={()=>select(open?"":machine.name)}>
          <span aria-hidden="true">{online?"●":"○"}</span>
          <strong>{name}</strong>
          <span class="machine-folders">{machine.projects.map(p=>p.name).join(", ")}</span>
          <span>{online?threads.length+(threads.length===1?" thread":" threads"):machine.state==="connecting"?"Connecting…":machine.state==="old"?"Older Mallee · open on this machine":machine.offline_since!==undefined?"No answer since "+clock(machine.offline_since*1000):"No answer"}</span>
        </button>
        {open&&<div class="machine-detail">
          {[...groups].map(([id,trees])=>{
            const project=machine.projects.find(p=>p.id===id);
            const duplicate=project && (projectsByName.get(project.name)?.length ?? 0)>1;
            return <div key={id}>
              {project?<button disabled={here&&!online} onClick={()=>does.go({at:"new",project:project.id,...(!here&&{machine:machine.name})})}><strong>{project.name}</strong>{duplicate&&` · ${project.id}`} + New thread</button>
                :<strong>{id ? `${id} · project path unavailable` : "Other threads"}</strong>}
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

const checkoutName = (name: string, branch: string): string => [name || "Main checkout", branch].filter(Boolean).join(" · ");
