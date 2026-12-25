import {useEditing} from "./editing.ts";
import {Workflow} from "./Workflow.tsx";
import {useEffect, useState} from "preact/hooks";
import type {AppAgent,AppDraft, DraftEdit, LocalApp} from "./wire.ts";
import type {Link} from "./link.ts";
import {Go} from "./Go.tsx";
import {AppRun} from "./AppRun.tsx";
import {Top} from "./Top.tsx";

const agents: AppAgent[]=["claude","codex","pi","worker"];
const names={claude:"Claude",codex:"Codex",pi:"Pi",worker:"External worker"};
type Props = {ask: Link["ask"]; up:boolean; threads:{id:string; title:string}[]; add: ((words:string)=>void) | undefined};

export function Builder({ask,up,threads,add}:Props) {
  const [draft,show]=useState<AppDraft>();
  const [text,type]=useState("");
  const [apps,list]=useState<LocalApp[]>([]);
  const [error,tell]=useState("");
  const [busy,wait]=useState(false);
  const [selected,choose]=useState("");
  const [sample,setSample]=useState<Record<string,string>>({});
  const [review,grant]=useState(false);
  const [discard,askDiscard]=useState(false);
  const dirty=draft && text!==draft.source;
  useEditing(()=>!!dirty||busy);
  function receive(d:AppDraft) {
    if (d.preview.id !== draft?.preview.id) {
      setSample({});
      choose("");
    } else if (d.revision !== draft.revision) {
      const fields = new Set(d.preview.pages.flatMap(p => p.fields));
      setSample(values => Object.fromEntries(Object.entries(values).filter(([key]) => fields.has(key))));
    }
    show(d); type(d.source); grant(false); askDiscard(false); tell("");
  }
  useEffect(()=>{
    if(!up)return;
    let gone=false;
    void ask("apps",{}).then(r=>{if(!gone && "result" in r)list(r.result);});
    async function read(){
      const r=await ask("app_draft",{});
      if(gone)return;
      if("error" in r){tell(r.error);return;}
      if(!draft || r.result.revision>draft.revision){
        if(dirty)tell("Draft changed elsewhere. Copy your edits before reloading.");
        else receive(r.result);
      }
    }
    if(!draft)void read();
    const timer=window.setInterval(()=>{if(!busy)void read();},2000);
    return ()=>{gone=true;clearInterval(timer);};
  },[ask,up,draft,dirty,busy]);
  async function edit(change?:DraftEdit,failure?:boolean){
    if(!draft || busy || !up)return;
    wait(true);
    const r=change ? await ask("app_edit",{revision:draft.revision,edit:change},crypto.randomUUID())
      : await ask("app_draft",failure===undefined?{}:{failure,fields:sample});
    wait(false);
    if("error" in r)tell(r.error);else receive(r.result);
  }
  const m=draft?.preview;
  const page=m?.pages.find(p=>p.id===selected) ?? m?.pages.find(p=>p.id===m.entry);
  const locked=busy || !up || !!dirty;
  return <>
    <Top title="App builder" back={{at:"apps"}}/>
    <div class="scroll" tabIndex={0} role="region" aria-label="App builder"><div class="app-shell app-studio">
      {!up && <p role="status">Offline · Changes paused</p>}
      {!draft && up && !error && <p role="status">Loading draft…</p>}
      {error && <p role="alert">{error}</p>}
      {draft && m && page && <>
        <div class="app-line">
          <h3>Draft {draft.revision} · {dirty ? "Unsaved edits" : draft.error ? "Check source" : "Saved"}</h3>
          <button class="b" disabled={locked} onClick={()=>void edit({op:"blank"})}>Blank</button>
          <button class="b" disabled={locked} onClick={()=>void edit({op:"starter"})}>Briefs starter</button>
          <select aria-label="Edit installed app" disabled={locked} onChange={e=>{const id=e.currentTarget.value;e.currentTarget.value="";if(id)void edit({op:"open",id});}}>
            <option value="">Edit installed app…</option>{apps.map(a=><option key={a.id} value={a.id}>{a.name}</option>)}
          </select>
        </div>
        <div class="app-designer">
          <section class="app-data">
            {add ? <button class="b" onClick={()=>add(draft.guide+"\nEdit page "+page.id+" in draft revision "+draft.revision+". ")}>Add page context to agent message</button>
              : <details><summary>Build with an agent</summary>{threads.map(t=><p key={t.id}><Go to={{at:"build",thread:t.id}}>{t.title}</Go></p>)}<Go class="b" to={{at:"new"}}>New thread</Go></details>}
            <label>App source<textarea rows={17} spellcheck={false} value={text} disabled={busy} onInput={e=>{type(e.currentTarget.value);grant(false);askDiscard(false);}} /></label>
            <div class="app-tools">
              <button class="b pri" disabled={busy||!dirty||!up} onClick={()=>void edit({op:"save",source:text})}>Save draft</button>
              <button class="b" disabled={locked} onClick={()=>void edit({op:"undo"})}>Undo edit</button>
              {!discard && <button class="b" disabled={busy||!up} onClick={()=>dirty ? askDiscard(true) : void edit()}>Reload draft</button>}
            </div>
            {discard && <div class="app-tools" role="group" aria-label="Discard unsaved edits">
              <p>Reloading the saved draft will discard your unsaved edits.</p>
              <button class="b" onClick={()=>askDiscard(false)}>Keep editing</button>
              <button class="b risk" disabled={busy||!up} onClick={()=>void edit()}>Discard and reload</button>
            </div>}
            <details><summary>Source changes</summary><pre>{draft.original.split("\n").filter(l=>l&&!text.split("\n").includes(l)).map(l=>"- "+l+"\n")}{text.split("\n").filter(l=>l&&!draft.original.split("\n").includes(l)).map(l=>"+ "+l+"\n")}</pre></details>
            {draft.error && <p role="alert">Showing last valid preview. {draft.error}</p>}
            <p>Permissions · {m.permissions.join(", ")}. Installation saves the definition. No commands or agents start.</p>
            <div class="app-tools">
              <button class="b" disabled={locked || !!draft.error} onClick={()=>review?void edit({op:"install"}):grant(true)}>{review?"Confirm install "+m.id:"Review install"}</button>
              {draft.original===text && <Go class="b pri" to={{at:"apps",app:m.id}}>Open installed app</Go>}
            </div>
          </section>
          <section class="app-data">
            <h2>{m.name} · Sample preview</h2>
            <nav class="app-tabs" aria-label="Preview pages">{m.pages.map(p=><button key={p.id} aria-pressed={page.id===p.id} onClick={()=>choose(p.id)}>{p.title}</button>)}</nav>
            {page.text && <p>{page.text}</p>}
            <div class="app-fields">{page.fields.map(k=><label key={k}>{k}<input placeholder={"Sample "+k} disabled={busy} value={sample[k]??""} onInput={e=>{setSample({...sample,[k]:e.currentTarget.value});const next={...draft};delete next.simulation;show(next);}} /></label>)}</div>
            {m.factories.map(f=>{
              const workers=f.steps.filter(s=>agents.some(a=>a===s.action));
              return workers.length>0 && <div key={f.id} class="assignments">
                <strong>{f.title} · Agent assignments</strong>
                {workers.map(s=><label key={s.id}>
                  <span>{s.title} · {s.owner}</span>
                  <select disabled={locked||!!draft.error} aria-label={"Agent for "+f.title+" / "+s.title} value={s.action}
                    onChange={e=>{
                      const agent=agents.find(a=>a===e.currentTarget.value);
                      if(agent)void edit({op:"assign",factory:f.id,step:s.id,agent});
                    }}>{agents.map(a=><option key={a} value={a}>{names[a]}</option>)}</select>
                </label>)}
                <small>Changes save to the draft. Install to apply them to future runs.</small>
              </div>;
            })}
            {m.factories.length>0 && <>
              <div class="app-tools">
                <button class="b pri" disabled={locked} onClick={()=>void edit(undefined,false)}>Simulate success</button>
                <button class="b" disabled={locked} onClick={()=>void edit(undefined,true)}>Simulate failure</button>
              </div>
              <small>Sample data only · No agent calls or live decisions</small>
            </>}
            {draft.simulation?.rows.map(r=>r.history.map(h=><AppRun key={h.id} run={h} layout={page.layout}/>))}
            {m.factories.map(f=><details key={f.id} open={!draft.simulation}><summary>{f.title} · {f.steps.length} steps</summary>
              <Workflow steps={f.steps}/></details>)}
          </section>
        </div>
      </>}
    </div></div>
  </>;
}
