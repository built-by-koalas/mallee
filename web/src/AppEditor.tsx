import {useEffect,useLayoutEffect,useRef,useState} from "preact/hooks";
import type {AppDraft,AppHistory,Calls,DraftEdit,Graph,LocalApp,PaneTab,StepEdit,StepSpot} from "./wire.ts";
import type {Link} from "./link.ts";
import {useEditing} from "./editing.ts";
import {Icon,Logo} from "./Marks.tsx";
import {diagram,useGround} from "./Runs.tsx";
import {move} from "./motion.ts";
import "./app-editor.css";

type Open=(tab:PaneTab)=>void;
type Kind=Extract<StepEdit,{op:"add_step"}>["kind"];
type Proposal=Calls["suggest"]["result"];
const kinds: [Kind,string,string][]=[
  ["agent","Agent","Gives an agent its instructions"],
  ["command","Command","Runs a command and reads the result"],
  ["decision","Your decision","Stops and waits for your answer"],
];
const page=(app:string):PaneTab=>({kind:"page",page:{app}});

export function AppList({ask,open,checkout}:{ask:Link["ask"];open:Open;checkout:string}){
  const [list,set]=useState<LocalApp[]>();
  const [drafts,restore]=useState<string[]>([]);
  useEffect(()=>{void ask("app_draft",{}).then(r=>"error" in r?tell(r.error):restore(r.result.uninstalled??[]))},[ask]);
  const [app,pick]=useState<LocalApp>();
  const [history,past]=useState<AppHistory[]>([]);
  const [error,tell]=useState("");
  const [words,type]=useState("");
  const [card,show]=useState<Graph>();
  const [busy,wait]=useState(false);
  useEffect(()=>{void ask("apps",{}).then(r=>"error" in r?tell(r.error):set(r.result))},[]);
  useLayoutEffect(()=>{
    past([]);show(undefined);type("");tell("");
    if(!app)return;
    let gone=false;
    void ask("app_read",{app:app.id}).then(r=>{if(!gone)"error" in r?tell(r.error):past(r.result.rows.flatMap(row=>row.history))});
    return ()=>{gone=true};
  },[app]);
  const manifest=useRef<HTMLInputElement>(null);
  async function create(file?:File){
    if(busy)return;
    wait(true);tell("");
    let edit:DraftEdit={op:"blank"};
    if(file){
      if(file.name!=="mallee.toml"||file.size>1048576){tell("Choose the app’s mallee.toml file, up to 1 MiB.");wait(false);return}
      try{
        edit={op:"import",source:new TextDecoder("utf-8",{fatal:true}).decode(await file.arrayBuffer())};
      }catch{tell("Couldn’t read mallee.toml as UTF-8.");wait(false);return}
    }
    const d=await ask("app_draft",{});
    if("error" in d){tell(d.error);wait(false);return}
    const r=await ask("app_edit",{revision:d.result.revision,edit},crypto.randomUUID());
    wait(false);
    if("error" in r)tell(r.error);else open(page(r.result.preview.id));
  }
  async function run(){
    if(!app)return;
    const of={before:{app:app.id,project:checkout,words}};
    const request=crypto.randomUUID();
    wait(true);
    const r=card?await ask("graph_start",{of,revision:card.revision,request},request):await ask("graph",{of});
    wait(false);
    if("error" in r){tell(r.error);show(undefined)}
    else if(card)open({kind:"run",run:r.result.id});
    else show(r.result);
  }
  return <section class="app-sheet" aria-label="Apps">
    {error&&<p role="alert">{error}</p>}
    {app?<><button onClick={()=>pick(undefined)}>‹ Apps</button><h2>{app.name}</h2>
      <p>{app.pages.find(p=>p.id===app.entry)?.text||app.factories.map(f=>f.title).join(", ")}</p>
      <p>May use {app.permissions.join(", ")}</p>
      <button class="b" onClick={()=>open(page(app.id))}>Edit</button>
      <label>Task<input value={words} onInput={e=>{type(e.currentTarget.value);show(undefined)}}/></label>
      {card?.about.map(([label,line])=><p><strong>{label}</strong> {line||"None"}</p>)}
      {card?.gaps.map(g=><p role="alert">{g}</p>)}
      <button class="b pri" disabled={busy||!words.trim()||!!card?.gaps.length} onClick={run}>{card?"Start":"Run"}</button>
      {history.length>0&&<h3>Last runs</h3>}
      {history.map(h=><button class="app-choice" onClick={()=>open({kind:"run",run:h.id})}>{h.title}<small>{h.status}</small></button>)}
    </>:<>
      <h2>{list?.length===0&&!drafts.length?"No apps yet":"Apps"}</h2>
      {drafts.map(id=><button key={id} class="app-choice" onClick={()=>open(page(id))}>{id}<small>Draft · Edit</small></button>)}
      {!list&&!error&&<p>Loading apps…</p>}
      {list?.length===0&&<p>An app is a set of steps your agents follow.</p>}
      {list?.map(m=><button class="app-choice" onClick={()=>pick(m)}><Icon of="box"/><span>{m.name}
        <small>{m.pages.find(p=>p.id===m.entry)?.text||m.factories.map(f=>f.title).join(", ")}</small></span>
        <small>{m.factories.flatMap(f=>f.steps).length} steps</small></button>)}
      <footer>
        <button class="b" disabled={busy} onClick={()=>create()}>New app</button>
        <button disabled={busy} title="Choose mallee.toml in the app folder" onClick={()=>manifest.current?.click()}>Add from a folder</button>
        <input ref={manifest} type="file" accept=".toml" style={{display:"none"}} aria-label="Choose mallee.toml"
          onChange={e=>{const file=e.currentTarget.files?.[0];e.currentTarget.value="";if(file)void create(file)}}/>
      </footer>
    </>}
  </section>;
}

export function useAppEditor(ask:Link["ask"],open:Open,id:string|undefined,single:boolean){
  const [draft,set]=useState<AppDraft>();
  const [graph,draw]=useState<Graph>();
  const [chosen,select]=useState("");
  const [message,tell]=useState("");
  const [busy,wait]=useState(false);
  const [proposal,propose]=useState<Proposal>();
  const [install,review]=useState<Calls["installing"]["result"]>();
  const [sample,simulate]=useState<AppHistory>();
  const [which,workflow]=useState("");
  const factory=draft?.preview.factories.find(f=>f.id===which)??draft?.preview.factories[0];
  const flow=factory?.id??"work";
  const step=factory?.steps.find(s=>s.id===chosen);
  const [spot,menu]=useState<StepSpot>();
  const left=()=>{if(id)open({kind:"setup",app:id})};
  const right=()=>{if(id)open(page(id))};
  const rev=useRef(-1);
  const dirty=useRef(false);
  useEditing(()=>dirty.current||busy);
  function receive(d:AppDraft){
    if(d.revision<rev.current)return;
    rev.current=d.revision;set(d);review(undefined);propose(undefined);simulate(undefined);
    tell(d.notes?.join(" ")??"");
  }
  useEffect(()=>{
    let done=false,timer:number;
    set(undefined);select("");draw(undefined);workflow("");menu(undefined);propose(undefined);review(undefined);tell("");
    dirty.current=false;rev.current=-1;
    if(!id)return;
    const app=id;
    async function load(first:boolean){
      let r=await ask("app_draft",{});
      if(done)return;
      if(first&&"result" in r&&r.result.preview.id!==app){
        r=await ask("app_edit",{revision:r.result.revision,edit:{op:"open",id:app}},crypto.randomUUID());
      }
      if(done)return;
      if("error" in r)tell(r.error);
      else if(r.result.preview.id!==app)tell("Another app is open. Reopen this tab to edit it.");
      else if(r.result.revision>rev.current){
        if(dirty.current)tell("Draft changed elsewhere. Keep your text before reloading.");
        else { receive(r.result);if(first&&!single)left() }
      }
      timer=window.setTimeout(()=>void load(false),1600);
    }
    void load(true);
    return ()=>{done=true;clearTimeout(timer)};
  },[id]);
  useEffect(()=>{
    if(!draft||!factory||!id){draw(undefined);return}
    let gone=false;
    void ask("graph",{of:{draft:{app:id,factory:flow}}}).then(r=>{
      if(gone)return;
      if("error" in r)tell(r.error);
      else if(r.result.revision===String(draft.revision))draw(r.result);
    });
    return ()=>{gone=true};
  },[draft,flow,id]);
  async function edit(edit:DraftEdit){
    if(!draft||busy)return;
    wait(true);
    const r=await ask("app_edit",{revision:draft.revision,edit},crypto.randomUUID());
    wait(false);
    if("error" in r){tell(r.error);return}
    dirty.current=false;receive(r.result);
    if(edit.op==="add_step"){
      const added=r.result.preview.factories.find(f=>f.id===flow)?.steps.find(s=>!factory?.steps.some(t=>t.id===s.id));
      select(added?.id??"");left();
    }
    if(edit.op==="remove_step")select("");
    menu(undefined);
  }
  async function suggest(words:string){
    if(!draft||busy)return;
    wait(true);
    const r=await ask("suggest",{revision:draft.revision,words},crypto.randomUUID());
    wait(false);
    if("error" in r)tell(r.error);else propose(r.result);
  }
  async function apply(){
    if(!proposal||busy)return;
    wait(true);
    const r=await ask("apply",{id:proposal.id});
    if("error" in r)tell(r.error);
    else {
      const d=await ask("app_draft",{});
      if("result" in d)receive(d.result);else tell(d.error);
    }
    wait(false);
  }
  async function preview(){
    if(!draft)return;
    const r=await ask("installing",{revision:draft.revision});
    if("error" in r)tell(r.error);else review(r.result);
  }
  async function trial(){
    const r=await ask("app_draft",{failure:false});
    if("error" in r)tell(r.error);else simulate(r.result.simulation?.rows[0]?.history[0]);
  }
  function inspect(id:string){select(id);menu(undefined);left()}
  function add(kind:Kind,at:StepSpot){return edit({op:"add_step",factory:flow,kind,at})}
  function drag(e:PointerEvent,source:{kind:Kind}|{step:string}){
    if(single||e.button!==0||busy)return;
    const el=e.currentTarget;
    if(!(el instanceof HTMLElement))return;
    const x=e.clientX,y=e.clientY;
    let ghost:HTMLElement|undefined,drop:HTMLElement|undefined;
    function moveTo(p:PointerEvent){
      if(!ghost&&Math.hypot(x-p.clientX,y-p.clientY)<6)return;
      if(!ghost){
        ghost=document.createElement("div");ghost.className="app-ghost";ghost.textContent=el instanceof HTMLElement?el.innerText:"";
        document.body.append(ghost);document.body.classList.add("app-drag");
      }
      ghost.style.transform="translate("+p.clientX+"px,"+p.clientY+"px)";
      drop?.removeAttribute("data-over");
      drop=document.elementFromPoint(p.clientX,p.clientY)?.closest<HTMLElement>("[data-drop]")??undefined;
      drop?.setAttribute("data-over","");
    }
    function end(p?:PointerEvent){
      window.removeEventListener("pointermove",moveTo);window.removeEventListener("pointerup",end);
      window.removeEventListener("pointercancel",cancel);window.removeEventListener("keydown",escape,true);
      document.body.classList.remove("app-drag");ghost?.remove();drop?.removeAttribute("data-over");
      if(!ghost)return;
      document.addEventListener("click",block,true);
      window.setTimeout(()=>document.removeEventListener("click",block,true),50);
      if(!p||!drop)return;
      const anchor=drop.dataset.drop;
      const at:StepSpot=anchor?drop.dataset.side?{beside:anchor}:{before:anchor}:"end";
      if("kind" in source)void add(source.kind,at);
      else if(source.step!==anchor)void edit({op:"move_step",step:source.step,factory:flow,at});
    }
    function block(e:Event){e.preventDefault();e.stopImmediatePropagation()}
    function cancel(){end()}
    function escape(e:KeyboardEvent){if(e.key==="Escape"){e.stopImmediatePropagation();cancel()}}
    window.addEventListener("pointermove",moveTo);window.addEventListener("pointerup",end);
    window.addEventListener("pointercancel",cancel);window.addEventListener("keydown",escape,true);
  }
  return {id,draft,graph,step,chosen,inspect,spot,menu,edit,drag,add,proposal,propose,apply,suggest,preview,install,review,trial,sample,simulate,
    busy,message,single,left,right,flow,factory,workflow,dirty};
}
type Editor=ReturnType<typeof useAppEditor>;

function Kinds({editor:e,at}:{editor:Editor;at:StepSpot}){
  return <div class="app-kinds">{kinds.map(([kind,label,description])=>
    <button class="app-choice" onPointerDown={p=>e.drag(p,{kind})} onClick={()=>e.add(kind,at)}>
      <Icon of={kind==="agent"?"box":kind==="command"?"command":"person"}/><span>{label}<small>{description}</small></span>
    </button>)}</div>;
}
function Field({title,value,save,editor:e,long=false}:{title:string;value:string;save:(v:string)=>void;editor:Editor;long?:boolean}){
  const [v,write]=useState(value);
  const timer=useRef<number|undefined>(undefined);
  const last=useRef(value);
  useLayoutEffect(()=>{if(last.current===v){write(value);last.current=value}},[value]);
  useEffect(()=>()=>clearTimeout(timer.current),[]);
  function send(text:string){
    clearTimeout(timer.current);
    if(text===last.current)return;
    last.current=text;save(text);
  }
  function input(text:string){
    write(text);e.dirty.current=text!==last.current;
    clearTimeout(timer.current);timer.current=window.setTimeout(()=>send(text),1000);
  }
  return <label>{title}{long?<textarea rows={6} value={v} onInput={p=>input(p.currentTarget.value)} onBlur={p=>send(p.currentTarget.value)}/>:
    <input value={v} onInput={p=>input(p.currentTarget.value)} onBlur={p=>send(p.currentTarget.value)}/>}</label>;
}
export function StepSettings({editor:e}:{editor:Editor}){
  const {step:s,flow:factory}=e;
  const back=<button onClick={e.right}>‹ Back</button>;
  if(!s)return <section class="app-sheet">{e.single&&back}<h2>Add a step</h2>
    <p>Drag it onto the graph, or press + between two steps</p><Kinds editor={e} at={e.spot??"end"}/></section>;
  const save=(field:"name"|"text"|"back")=>(value:string)=>void e.edit({op:"set_step",factory,step:s.id,field,value});
  const decision=s.action==="review",command=s.action==="command";
  return <section key={s.id} class="app-sheet" aria-label="Step settings">{e.single?back:<button class="app-close" aria-label="Add a step" onClick={()=>e.inspect("")}>×</button>}
    <h2>{s.title}</h2><Field title="Name" editor={e} value={s.title} save={save("name")}/>
    {["claude","codex","pi","worker"].includes(s.action)&&<label>Agent<select value={s.action} onChange={p=>{
      const agent=p.currentTarget.value;
      if(agent==="worker"||agent==="claude"||agent==="codex"||agent==="pi")void e.edit({op:"assign",factory,step:s.id,agent});
    }}>{["worker","claude","codex","pi"].map(a=><option value={a}>{a==="worker"?"External worker":a}</option>)}</select></label>}
    {s.action==="worker"&&<p>Run waits for an external worker to submit its result. Choose an installed agent to run this step automatically.</p>}
    <Field title={decision?"Question":command?"Command":s.action==="require"?"Required text":"Instructions"} editor={e} value={s.text} long={!command} save={save("text")}/>
    {(decision||command||s.action==="require")&&<label>{decision?"Send back to":"If it fails, go back to"}
      <select value={s.back??""} onChange={p=>save("back")(p.currentTarget.value)}><option value="">None</option>
        {e.factory?.steps.slice(0,e.factory.steps.indexOf(s)).map(t=><option value={t.id}>{t.title}</option>)}</select></label>}
    {e.draft?.problems?.filter(p=>p.step===s.id).map(p=><p role="alert">{p.words}</p>)}
    {e.message&&<p role="status">{e.message}</p>}
    <footer><button class="b" onClick={e.trial}>Try with a sample</button>
      <button onClick={()=>e.edit({op:"remove_step",factory,step:s.id})}>Remove step</button></footer>
  </section>;
}

export function AppBoard({editor:e}:{editor:Editor}){
  const d=e.draft;
  const [words,type]=useState("");
  const [text,source]=useState(false);
  const dialog=useRef<HTMLDialogElement>(null);
  const {ground,width}=useGround(!!d&&!text);
  const picker=useRef<HTMLDivElement>(null);
  useLayoutEffect(()=>{
    if(e.spot)picker.current?.querySelector<HTMLButtonElement>(".app-choice")?.focus();
  },[e.spot]);
  const positions=useRef(new Map<string,number>());
  const [announce,say]=useState("");
  const rows=e.proposal?.rows??e.graph?.rows??[];
  const all=rows.flat();
  useLayoutEffect(()=>{
    if(e.install){dialog.current?.showModal();dialog.current?.querySelector("button")?.focus()}
    else dialog.current?.close();
  },[e.install]);
  useLayoutEffect(()=>{
    const before=positions.current;
    const next=new Map<string,number>();
    ground.current?.querySelectorAll<HTMLElement>("[data-node]").forEach(el=>{
      const id=el.dataset.node!,top=el.offsetTop,old=before.get(id);
      next.set(id,top);
      if(old!==undefined&&old!==top&&document.activeElement!==el)move(el,{transform:"translateY("+(old-top)+"px)"},200);
    });
    positions.current=next;
  },[rows]);
  if(!d)return <p class="app-sheet">{e.message||"Opening draft…"}</p>;
  const {points,lines,panel}=diagram(width,rows,e.proposal?.back??e.graph?.back??[]);
  const problems=d.problems?.length??0;
  const count=d.source===d.original?0:d.undo_count??0;
  const undo=()=>void e.edit({op:"undo"});
  const offer=e.install;
  const add=(at:StepSpot,row:number)=><button style={{top:row*96}} class="app-plus" aria-label="Add here" data-drop={typeof at==="object"&&"before" in at?at.before:""}
    onClick={()=>e.menu(at)}>+</button>;
  function key(p:KeyboardEvent){
    if(p.key==="Escape"){
      if(e.spot){
        (ground.current?.querySelector<HTMLButtonElement>("[aria-current=step]")??ground.current?.querySelector<HTMLButtonElement>(".app-plus"))?.focus();
        p.stopPropagation();
      }
      e.menu(undefined);e.propose(undefined);source(false);return}
    if(e.spot)return;
    if(p.target instanceof HTMLTextAreaElement||p.target instanceof HTMLInputElement||p.target instanceof HTMLSelectElement||p.isComposing)return;
    const button=p.target instanceof HTMLElement?p.target.closest<HTMLElement>("[data-node]"):undefined;
    const index=all.findIndex(s=>s.id===(button?.dataset.node??e.chosen));
    const s=all[index];
    if(p.key==="u"||(p.metaKey&&p.key==="z")){if(count)undo()}
    else if(p.key==="a"||p.key==="A")e.menu(s?p.shiftKey?{beside:s.id}:{after:s.id}:"end");
    else if(s&&p.key==="Delete")void e.edit({op:"remove_step",factory:e.flow,step:s.id});
    else if(s&&p.key.startsWith("Arrow")){
      const dir=p.key==="ArrowUp"||p.key==="ArrowLeft"?-1:1;
      const near=all[index+dir];
      if(near&&p.altKey){
        void e.edit({op:"move_step",factory:e.flow,step:s.id,at:dir===1?{after:near.id}:{before:near.id}});
        say(s.name+" moved "+(dir===1?"after ":"before ")+near.name+".");
      }else if(near)ground.current?.querySelectorAll<HTMLButtonElement>("[data-node]")[index+dir]?.focus();
    }else return;
    p.stopPropagation();p.preventDefault();
  }
  return <section class="run-graph flow-editor" aria-label="Edit app" onKeyDown={key}>
    <header><strong>{d.preview.name}</strong><div><button aria-pressed={!text} onClick={()=>source(false)}>Edit</button>
      <button aria-pressed={text} onClick={()=>source(!text)}>Show as text</button></div>
      <span>{!count?d.source===d.original?"Same as installed":"Not installed":count+" change"+(count===1?"":"s")+", not installed"}</span>
      <button disabled={!count||e.busy} onClick={undo}>Undo</button>
      <button disabled={e.busy||!!problems} title={problems?"Fix "+problems+" problem"+(problems===1?"":"s")+" first.":""} class="b pri" onClick={e.preview}>Install</button>
    </header>
    {d.preview.factories.length>1&&<select value={e.flow} onChange={p=>e.workflow(p.currentTarget.value)}>{d.preview.factories.map(f=><option value={f.id}>{f.title}</option>)}</select>}
    <span class="app-status" aria-live="polite">{announce}</span>
    {text?<div class="app-sheet"><Field title="App source" long value={d.source} editor={e} save={source=>void e.edit({op:"save",source})}/></div>:
    <div ref={ground} class="run-ground app-grid">
      <div style={{width:panel,height:rows.length*96+24}}>
        {lines}
        {points.map(({s,x,y,w})=>
          <button key={s.id} style={{width:w,top:y+12,left:x-w/2}} data-node={s.id} class="run-node" aria-current={e.chosen===s.id?"step":undefined}
            data-drop={s.id} data-side="true" data-state={d.problems?.some(p=>p.step===s.id)?"asks":s.state}
            onPointerDown={p=>e.drag(p,{step:s.id})} onClick={()=>e.inspect(s.id)}>
            <span>{s.kind==="agent"&&s.by!=="Agent"?<Logo agent={s.by}/>:<Icon of={s.kind==="command"?"command":s.kind==="question"?"person":"box"}/>}</span>
            <div><strong>{s.name}</strong><small>{s.kind==="question"?"Waits for your answer":s.kind==="agent"?s.by:s.line}</small></div>
            {e.proposal&&!e.factory?.steps.some(t=>t.id===s.id)&&<i>New</i>}
          </button>)}
        {rows.map((row,i)=>row[0]&&add({before:row[0].id},i))}
        {add("end",rows.length)}
      </div>
      {!all.length&&<p>Add a step or describe a change</p>}
    </div>}
    {e.spot&&<div ref={picker} class="app-menu" role="group" aria-label="Add a step"><button class="app-close" onClick={()=>e.menu(undefined)}>×</button>
      <Kinds editor={e} at={e.spot}/></div>}
    {e.message&&<div role="status">{e.message}</div>}
    {d.problems?.map(p=><div role="alert">{p.words}</div>)}
    {e.sample&&<div class="app-sample"><button class="app-close" onClick={()=>e.simulate(undefined)}>×</button>
      <strong>Try records sample results only. No agent runs, and no command either.</strong>{e.sample.stages.map(s=><p>{s.title} · {s.passed?"Passed":s.text}</p>)}</div>}
    {e.proposal?<footer>{e.proposal.words}<button class="b pri" onClick={e.apply}>Apply</button><button onClick={()=>e.propose(undefined)}>Discard</button></footer>:
      <form onSubmit={p=>{p.preventDefault();void e.suggest(words)}}>
        <input placeholder={e.single?"Describe a change":"Describe a change, like “run the linter before the tests”"} value={words} onInput={p=>type(p.currentTarget.value)}/>
        <button aria-label="Suggest change" disabled={e.busy||!words.trim()}><Icon of="send"/></button>
        <button type="button" disabled={!!problems||!all.length} onClick={e.trial}>Try it</button></form>}
    <dialog ref={dialog} onCancel={()=>e.review(undefined)}>
      {offer&&<><h2>Install these changes?</h2>
        {offer.added.map(s=><p>+ {s}</p>)}{offer.removed.map(s=><p>− {s}</p>)}
        {offer.changed.map(s=><p>Changed · {s}</p>)}{offer.reordered.map(s=><p>Moved · {s}</p>)}
        <p>May run · {offer.may_run.join(", ")||"None"}</p><p>May use · {offer.may_use.join(", ")||"None"}</p>
        {!!offer.new_permissions.length&&<p>New permissions · {offer.new_permissions.join(", ")}</p>}
        <p>New runs use this version.{offer.running>0&&" The run in progress keeps its own."}</p>
        <button onClick={()=>e.review(undefined)}>Not now</button>
        <button class="b pri" disabled={e.busy} onClick={()=>e.edit({op:"install"})}>Install</button></>}
    </dialog>
  </section>;
}
