import {useEffect,useRef,useState} from "preact/hooks";
import type {Does} from "../App.tsx";
import {Before} from "../Runs.tsx";
import type {BoardEdit,BoardTask,Calls,LocalApp,PaneTab,ThreadKey} from "../wire.ts";
import {Mark} from "../TabRow.tsx";
import "./tasks.css";

type Draft=NonNullable<Calls["say"]["result"]["before"]>;
type Props={does:Does;checkout:string;thread:ThreadKey|undefined;address:string|undefined;open:(t:PaneTab)=>void;back:()=>void};

export function Tasks({does,checkout,thread,address,open,back}:Props){
  const {ask,desk}=does;
  const [items,set]=useState<BoardTask[]>();
  const [apps,installed]=useState<LocalApp[]>([]);
  const [error,fail]=useState("");
  const [unreadable,problem]=useState("");
  const [retry,again]=useState(0);
  const [busy,wait]=useState(false);
  const [selected,pick]=useState<number>();
  const [form,edit]=useState<"add"|number>();
  const [text,type]=useState("");
  const [preview,review]=useState<{card:Draft;origin:ThreadKey}>();
  const field=useRef<HTMLInputElement>(null);
  useEffect(()=>{
    let gone=false;
    void ask("apps",{}).then(r=>{if(!gone&&"result" in r)installed(r.result)});
    return ()=>{gone=true};
  },[ask]);
  useEffect(()=>{
    if(busy)return;
    let gone=false,timer:number;
    async function read(){
      const reply=await ask("tasks",{checkout});
      if(gone)return;
      if("error" in reply)problem(reply.error);
      else {problem("");set(reply.result)}
      timer=window.setTimeout(read,2000);
    }
    void read();
    return ()=>{gone=true;clearTimeout(timer)};
  },[ask,checkout,busy,retry]);
  useEffect(()=>{if(form!==undefined)field.current?.focus()},[form]);
  function start(which:"add"|number|undefined){edit(which);type("");fail("")}
  async function change(action:BoardEdit){
    if(busy||unreadable)return;
    wait(true);
    const r=await ask("task",{checkout,action},crypto.randomUUID());
    wait(false);
    if("error" in r)return fail(r.error);
    start(undefined);pick(undefined);
  }
  function give(t:BoardTask){
    if(!address||!thread)return;
    const draft=desk.box(address);
    if(draft.text||draft.files?.length||draft.chosen||draft.waits||draft.before)return fail("Send or set aside your message first.");
    desk.type(address,t.what,false);
    back();
  }
  const groups=new Map<BoardTask["group"],BoardTask[]>();
  for(const t of unreadable?[]:items??[]){
    const group=groups.get(t.group)??[];
    group.push(t);groups.set(t.group,group);
  }
  return <div class="around-sheet task-sheet" onKeyDown={e=>{
    if(e.ctrlKey||e.metaKey||e.altKey||busy||preview)return;
    if(e.key==="Escape"){start(undefined);pick(undefined)}
    if(e.key==="a"&&!unreadable&&form===undefined){e.preventDefault();start("add")}
  }}>
    <header><h2>Tasks</h2><button disabled={busy||!!unreadable||form!==undefined} onClick={()=>start("add")}>Add a task</button></header>
    {form!==undefined&&<form onSubmit={e=>{
      e.preventDefault();
      if(text.trim())void change(form==="add"?{op:"add_task",what:text.trim()}:{op:"done",n:form,result:text.trim()});
    }}>
      <input ref={field} value={text} aria-label={form==="add"?"Task":"Result"} placeholder={form==="add"?"What needs doing?":"What was the result?"}
        disabled={busy} onInput={e=>type(e.currentTarget.value)}/>
      <button disabled={busy||!!unreadable||!text.trim()}>{form==="add"?"Add":"Done"}</button>
      <button type="button" disabled={busy} onClick={()=>start(undefined)}>Cancel</button>
    </form>}
    {unreadable?<p role="alert">{unreadable} <button onClick={()=>again(retry+1)}>Try again</button></p>:
      error&&<p role="alert">{error}</p>}
    {preview&&<Before card={preview.card} thread={preview.origin} close={()=>review(undefined)}/>}
    {unreadable?null:!items&&!error?<p role="status">Loading tasks…</p>:!items?.length&&!error&&form===undefined?
      <div class="around-empty"><strong>No tasks yet</strong><p>Write one down, or ask an agent to plan.</p></div>:null}
    {[...groups].map(([name,rows])=><section key={name}>
      <h3>{name} <small>{rows.length}</small></h3>
      {rows.map(t=><div key={t.n}>
        <button class="around-row" disabled={busy||form!==undefined} aria-expanded={selected===t.n}
          onClick={()=>{fail("");pick(selected===t.n?undefined:t.n)}}>
          {t.group==="To do"?<span>○</span>:<Mark state={t.done?"done":t.group==="Working"?"working":"asks"}/>}
          <span>{t.what}{t.done&&<small>{t.came_to}</small>}</span><small>{t.name||t.agent}</small>
        </button>
        {selected===t.n&&form===undefined&&!busy&&<div class="task-actions">
          {t.done?<button onClick={()=>void change({op:"reopen_task",n:t.n})}>Not done</button>:<>
            {t.thread&&<button onClick={()=>t.thread&&open({kind:"thread",...t.thread})}>Open thread</button>}
            {t.run&&<button onClick={()=>t.run&&open({kind:"run",run:t.run})}>Open run</button>}
            {thread&&address&&<button onClick={()=>give(t)}>Give to {thread.agent}</button>}
            {thread&&apps.flatMap(app=>app.factories.map(f=><button key={app.id+"/"+f.id} disabled={!!preview}
              onClick={()=>review({origin:thread,card:{app:app.id,factory:f.id,title:f.title,project:checkout,words:t.what,steps:f.steps.map(s=>s.title)}})}>Run {f.title}</button>))}
            <button onClick={()=>start(t.n)}>Mark done</button>
          </>}
        </div>}
      </div>)}
    </section>)}
  </div>
}
