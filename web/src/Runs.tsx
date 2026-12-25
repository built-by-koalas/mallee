import {createContext} from "preact";
import {useContext,useEffect,useLayoutEffect,useRef,useState} from "preact/hooks";
import type {Calls,Graph,PaneTab,StepView,ThreadKey,Told} from "./wire.ts";
import type {Link} from "./link.ts";
import {Logo} from "./Marks.tsx";
import {Message} from "./Story.tsx";
import "./runs.css";

type Space={ask:Link["ask"];open:(tab:PaneTab)=>void;single:boolean;back:()=>void};
export const Runs=createContext<Space|undefined>(undefined);
type Card=NonNullable<Calls["say"]["result"]["before"]>;
type Control=Calls["graph_control"]["params"]["action"];
type Command=Extract<Control,{op:"step"}>["command"];
const sign={working:"●",asks:"◆",done:"✓",failed:"✕",stopped:"Ⅱ",idle:"○"};
const progress=(g:Graph)=>g.done+" of "+g.total+" steps done";
const tries=(s:StepView)=>{
  const n=s.attempts.at(-1)?.number??0;
  return n<2?"":n+({one:"st",two:"nd",few:"rd",other:"th",many:"th",zero:"th"}[new Intl.PluralRules("en",{type:"ordinal"}).select(n)])+" try";
};
function useRun(run:string){
  const space=useContext(Runs)!;
  const {ask}=space;
  const [graph,draw]=useState<Graph>();
  const [error,fail]=useState("");
  const [busy,wait]=useState(false);
  const pending=useRef(false);
  const generation=useRef(0);
  const [refresh,reload]=useState(0);
  useEffect(()=>{
    let gone=false,timer:number;
    async function read(){
      if(!pending.current&&!document.hidden){
        const n=generation.current;
        const reply=await ask("graph",{of:{run}});
        if(gone)return;
        if(n===generation.current){
          if("result" in reply){
            draw(reply.result);
            if(reply.result.ends)return;
          }
          else fail(reply.error);
        }
      }
      if(!gone)timer=window.setTimeout(read,900);
    }
    void read();
    return ()=>{gone=true;clearTimeout(timer)};
  },[run,refresh,ask]);
  async function act(send:()=>Promise<Told<"graph">>){
    if(pending.current)return false;
    generation.current++;pending.current=true;wait(true);fail("");
    try{
      const reply=await send();
      if("error" in reply){fail(reply.error);reload(n=>n+1);return false}
      draw(reply.result);return true;
    }finally{pending.current=false;wait(false)}
  }
  function control(action:Control){
    if(!graph)return Promise.resolve(false);
    return act(()=>ask("graph_control",{run,revision:graph.revision,action},crypto.randomUUID()));
  }
  function step(s:StepView,command:Command){
    const attempt=s.attempts.at(-1)?.number;
    return attempt?control({op:"step",step:s.id,attempt,command}):Promise.resolve(false);
  }
  return {...space,graph,step,control,busy,act,status:error?<p role="alert">{error} <button onClick={()=>{fail("");reload(n=>n+1)}}>Look again</button></p>:!graph?<p role="status">Loading run…</p>:null};
}
type Session=ReturnType<typeof useRun>;

export function Before({card,thread,close}:{card:Card;thread:ThreadKey;close:(started:boolean)=>void}){
  const {ask,open}=useContext(Runs)!;
  const {app,factory,project,words}=card;
  const of={before:{app,project,words,...(factory&&{factory})}};
  const [graph,set]=useState<Graph>();
  const [error,fail]=useState("");
  const [busy,wait]=useState(false);
  const [expanded,expand]=useState(false);
  const [request]=useState(()=>crypto.randomUUID());
  const start=useRef<HTMLButtonElement>(null);
  useEffect(()=>{
    let gone=false;
    void ask("graph",{of}).then(r=>{if(!gone)"result" in r?set(r.result):fail(r.error)});
    return ()=>{gone=true};
  },[card]);
  useLayoutEffect(()=>{if(graph)start.current?.focus()},[graph]);
  async function begin(){
    if(!graph||busy)return;
    wait(true);
    const reply=await ask("graph_start",{of,request,revision:graph.revision,origin_thread:thread},request);
    wait(false);
    if("error" in reply)return fail(reply.error);
    close(true);
    window.dispatchEvent(new Event("mallee-run-started"));
    open({kind:"run",run:reply.result.id});
  }
  return <section class="run-card" aria-label={"Start "+card.title} onKeyDown={e=>{if(e.key==="Escape"&&!busy){e.stopPropagation();close(false)}}}>
    <strong>▦ {card.title}</strong><p>{words}</p>
    {graph?<><dl>{graph.about.map(([k,v])=><div key={k}><dt>{k}</dt><dd>{v||"None"}</dd></div>)}</dl>
      {graph.gaps.map(g=><p role="alert">{g}</p>)}
      {expanded&&<ol>{graph.rows.map(row=><li>{row.map(s=>s.name).join(" + ")}</li>)}</ol>}</>:!error&&<p>Checking the steps…</p>}
    {error&&<p role="alert">{error}</p>}
    <footer><button class="b pri" ref={start} disabled={!graph||!!graph.gaps.length||busy} onClick={begin}>Start</button>
      <button aria-expanded={expanded} onClick={()=>expand(!expanded)}>{expanded?"Hide steps":"See the steps"}</button>
      <button disabled={busy} onClick={()=>close(false)}>Cancel</button></footer>
  </section>;
}

function Decision({session}:{session:Session}){
  const {graph:g,ask,busy,act}=session;
  const q=g?.waits;
  const [pick,choose]=useState("");
  const [reason,type]=useState("");
  const last=g?.answers.at(-1);
  if(!q||!g){
    if(!last)return null;
    const where=last.from==="terminal"?" in the terminal":last.from==="browser"?" in the browser":"";
    const action=last.pick.replaceAll("_"," ");
    return <p class="run-decision">Answered{where} · {action[0]?.toUpperCase()}{action.slice(1)}{last.reason&&" · "+last.reason}</p>;
  }
  const choice=q.choices.find(c=>c.id===pick);
  function answer(){
    if(!choice||!g||!q||busy||(choice.needs_words&&!reason.trim()))return;
    void act(()=>ask("graph_answer",{run:g.id,key:q.key,seen:q.seen,pick:choice.id,reason:choice.needs_words?reason:""},crypto.randomUUID()));
  }
  return <section class="run-question" onKeyDown={e=>{
    if(e.target instanceof HTMLTextAreaElement)return;
    const c=q.choices[Number(e.key)-1];
    if(c){e.preventDefault();e.stopPropagation();choose(c.id);const root=e.currentTarget;requestAnimationFrame(()=>root.querySelector<HTMLElement>("textarea,.pri")?.focus())}
  }}>
    <strong role="status">{q.words}</strong>
    {q.about.map(a=><p>{a}</p>)}
    {q.choices.map((c,i)=><button key={c.id} aria-pressed={pick===c.id} disabled={busy} onClick={()=>choose(c.id)}>
      <span>{i+1}</span><strong>{c.name}</strong><small>{c.note}</small></button>)}
    {choice?.needs_words&&<textarea placeholder="What should change?" aria-label="What should change?" value={reason} onInput={e=>type(e.currentTarget.value)}/>}
    <button class="b pri" disabled={!choice||busy||(choice.needs_words&&!reason.trim())} onClick={answer}>Send answer</button>
  </section>;
}

function Controls({s,session}:{s:StepView;session:Session}){
  return <>{(["stop","go_on","start_over"] as const).map(c=>s.can.includes(c)&&
    <button disabled={session.busy} onClick={()=>void session.step(s,c)}>{{stop:"Stop",go_on:"Continue",start_over:"Start over"}[c]}</button>)}</>;
}

export function InlineRun({run}:{run:string}){
  const session=useRun(run);
  const {graph:g,open,status}=session;
  const [show,toggle]=useState(false);
  if(!g)return status;
  return <section class="run-card">{status}
    <header><strong>▦ {g.title}</strong><span>{progress(g)}</span>
      <button onClick={()=>open({kind:"run",run})}>Open graph</button></header>
    {g.ends&&<p>{g.ends} <button aria-expanded={show} onClick={()=>toggle(!show)}>{show?"Hide steps":"Show the steps"}</button></p>}
    {(!g.ends||show)&&g.rows.map(row=><div class="run-pair">{row.map(s=><div key={s.id} data-state={s.state}>
      {g.back.some(b=>b.taken&&b.to===s.id)&&<p>↩ Back to {s.name}</p>}
      <div class="run-line"><span>{sign[s.state]}</span> <b>{s.state==="idle"?"Then ":""}{s.name} {tries(s)}</b> {s.line}</div>
      {["working","stopped"].includes(s.state)&&<footer>
        <button onClick={()=>open({kind:"step",run,step:s.id,kept:false})}>{s.can.includes("message")?"Reply":"Open"}</button>
        <Controls s={s} session={session}/></footer>}
    </div>)}</div>)}
    <Decision key={g.waits?.key} session={session}/>
  </section>;
}

export function StepThread({run,id}:{run:string;id:string}){
  const session=useRun(run);
  const {graph:g,status,ask,open}=session;
  const s=g?.rows.flat().find(s=>s.id===id);
  const [older,pick]=useState<number>();
  const latest=s?.attempts.at(-1)?.number;
  const attempt=older??latest;
  const [items,set]=useState<Calls["story"]["result"]["items"]>([]);
  const [text,type]=useState("");
  const [target,aim]=useState<number>();
  const [error,fail]=useState("");
  useEffect(()=>{
    if(!attempt)return;
    let gone=false,timer:number;
    set([]);
    async function read(n:number){
      const reply=await ask("story",{of:{kind:"step",run,step:id,attempt:n},limit:100});
      if(gone)return;
      if("error" in reply)fail(reply.error);else {fail("");set(reply.result.items)}
      if(s?.state==="working"&&latest===n)timer=window.setTimeout(()=>void read(n),650);
    }
    void read(attempt);
    return ()=>{gone=true;clearTimeout(timer)};
  },[run,id,attempt,g?.revision]);
  if(!g||!s)return status;
  async function send(){
    if(!s||!text.trim())return;
    if(await session.step(s,{message:{text}})){type("");aim(undefined)}
  }
  const changed=text&&target!==latest;
  return <div class="run-step">
    <header><button onClick={()=>open({kind:"run",run})}>‹ A step of {g.title}</button>
      {s.attempts.length>1&&<select aria-label="Attempt" value={attempt} onChange={e=>pick(+e.currentTarget.value===latest?undefined:+e.currentTarget.value)}>
        {s.attempts.map(a=><option value={a.number}>Try {a.number}</option>)}</select>}
    </header>
    {status}{error&&<p role="alert">{error}</p>}
    <div class="story">{!attempt&&<p>{s.line}</p>}{items.map(i=><Message key={i.id} body={i.body} at={i.at} thread={run} latest/>)}</div>
    {g.waits?.step===id&&<Decision key={g.waits.key} session={session}/>}
    {s.state==="stopped"&&!g.ends&&<p>Stopped. The run waits here.</p>}
    {attempt===latest&&<footer><Controls s={s} session={session}/>
      {s.can.includes("message")&&<>
        <textarea aria-label={"Message "+s.by} placeholder={"Message "+s.by} value={text} disabled={session.busy}
          onInput={e=>{if(!text)aim(latest);type(e.currentTarget.value)}}
          onKeyDown={e=>{if(e.key==="Enter"&&!e.shiftKey&&!changed){e.preventDefault();void send()}}}/>
        {changed&&<>That try is over. Send it to the new one? <button onClick={()=>type("")}>Cancel</button></>}
        <button class="b pri" disabled={!text.trim()||session.busy} onClick={send}>Send</button>
      </>}
    </footer>}
  </div>;
}

export function useGround(visible:boolean){
  const [width,size]=useState(0);
  const ground=useRef<HTMLDivElement>(null);
  useLayoutEffect(()=>{
    const el=ground.current;
    if(!el)return;
    const observer=new ResizeObserver(()=>size(el.clientWidth));
    observer.observe(el);return ()=>observer.disconnect();
  },[visible]);
  return {ground,width};
}

export function diagram(width:number,rows:Graph["rows"],back:Graph["back"]){
  const multi=width<440?156:width<700?186:240;
  const panel=Math.max(width,...rows.map(r=>r.length===1?272:r.length*(multi+20)+12));
  const positions=rows.map((row,i)=>row.map((s,j)=>{
    const w=row.length===1?240:multi;
    return {s,w,x:panel/2+(j-(row.length-1)/2)*(w+20),y:20+i*96};
  }));
  const points=positions.flat();
  const lines=<svg aria-hidden="true" width={panel} height={rows.length*96} fill="none" stroke-width="1.5">
          {positions.map((row,i)=>row.map(({s,x,y})=><g key={s.id} stroke={s.state==="done"?"var(--tint-t)":"var(--t3)"}>
            {i>0&&<path d={`M${x} ${y}v-12q0 -8 ${Math.sign(panel/2-x)*8} -8H${panel/2} M${x-3} ${y-5}l3 4 3 -4`}/>}
            {i<rows.length-1&&<path d={`M${x} ${y+56}v12q0 8 ${Math.sign(panel/2-x)*8} 8H${panel/2}`}/>}
          </g>))}
          {back.map((b,i)=>{
            const a=points.find(p=>p.s.id===b.from),z=points.find(p=>p.s.id===b.to);
            if(!a||!z)return null;
            const side=a.x<panel/2?-1:1;
            const edge=panel/2+side*Math.min(panel/2-8,Math.max(...points.map(p=>Math.abs(p.x-panel/2)+p.w/2))+20+i%2*12);
            return <path stroke-dasharray="4 4" stroke={b.taken?"var(--wait)":"var(--t3)"}
              d={`M${a.x+side*a.w/2} ${a.y+28}H${edge}V${z.y+28}H${z.x+side*z.w/2}`}><title>{b.why}</title></path>;
          })}
        </svg>;
  return {panel,points,lines};
}

export function RunGraph({run}:{run:string}){
  const session=useRun(run);
  const {graph:g,open,single,back,status}=session;
  const [chosen,select]=useState("");
  const [confirm,stop]=useState(false);
  const {ground,width}=useGround(!!g);
  const drag=useRef<{x:number;y:number}|undefined>(undefined);
  const nodes=useRef(new Map<string,HTMLButtonElement>());
  const rows=g?.rows??[];
  const all=rows.flat();
  const current=all.find(s=>s.id===chosen)??all.find(s=>s.state==="asks")??all.find(s=>s.state==="working"||s.state==="stopped")??all.at(-1);
  useLayoutEffect(()=>{
    if(!current||!width)return;
    const el=nodes.current.get(current.id);
    el?.scrollIntoView({block:"nearest",inline:"center"});
  },[current?.id,width]);
  if(!g)return status;
  const {panel,points,lines}=diagram(width,rows,g.back);
  const enter=(s:StepView)=>open({kind:"step",step:s.id,run,kept:false});
  const edit=()=>open({kind:"page",page:{app:g.app}});
  function key(e:KeyboardEvent){
    const focused=all.find(s=>nodes.current.get(s.id)===e.target);
    const target=focused??current;
    if(e.defaultPrevented||!target||e.altKey||e.ctrlKey||e.metaKey||e.target instanceof HTMLTextAreaElement||e.isComposing)return;
    const i=rows.findIndex(r=>r.includes(target)),j=rows[i]?.indexOf(target)??0;
    const row=rows[i+(e.key==="ArrowDown"?1:e.key==="ArrowUp"?-1:0)];
    if(e.key.startsWith("Arrow")){
      const next=row?.[Math.min(row.length-1,j)+(e.key==="ArrowLeft"?-1:e.key==="ArrowRight"?1:0)];
      if(next){select(next.id);nodes.current.get(next.id)?.focus()}
    }else if(e.key==="Escape")confirm?stop(false):back();
    else if(confirm)return;
    else if(e.key==="S"&&!g?.ends)stop(true);
    else if(e.key==="e")edit();
    else if(e.key==="m"&&target.can.includes("message"))enter(target);
    else if(e.key==="x"&&target.can.includes("stop"))void session.step(target,"stop");
    else if(e.key==="c"&&target.can.includes("go_on"))void session.step(target,"go_on");
    else if(e.key==="r"&&target.can.includes("start_over"))void session.step(target,"start_over");
    else if(/^[123]$/.test(e.key)&&g?.waits){
      const choices=ground.current?.parentElement?.querySelectorAll<HTMLButtonElement>(".run-question [aria-pressed]");
      const target=choices?.[Number(e.key)-1];
      target?.click();
      const question=target?.parentElement;
      requestAnimationFrame(()=>question?.querySelector<HTMLElement>("textarea, .pri")?.focus());
    }else return;
    e.preventDefault();e.stopPropagation();
  }
  const count=all.filter(s=>s.state==="working").length;
  return <section class="run-graph" onKeyDown={key}>
    <header><strong>{g.title}</strong><div><button aria-pressed="true" onClick={()=>select("")}>Run</button><button onClick={edit}>Edit</button></div>
      <span title={progress(g)}><span>{g.done} of {g.total}</span><span class="run-count"> steps done</span></span>{chosen&&<button onClick={()=>select("")}>Follow</button>}
      {!g.ends&&<button onClick={()=>stop(true)}>Stop run</button>}</header>
    {status}
    {confirm&&<div role="alertdialog" aria-label={"Stop "+g.title+"?"} class="run-confirm">
      <strong>Stop {g.title}?</strong> {count===2?"Two agents are working. ":count?count+" working. ":""}Their work is kept.
      <button autoFocus onClick={()=>stop(false)}>Keep running</button>
      <button disabled={session.busy} onClick={async()=>{if(await session.control({op:"stop_run"}))stop(false)}}>Stop run</button></div>}
    <div class="run-ground" ref={ground}
      onPointerDown={e=>{
        if(e.button!==0||e.pointerType==="touch"||(e.target as Element).closest("button"))return;
        const el=e.currentTarget;
        el.setPointerCapture(e.pointerId);drag.current={x:e.clientX+el.scrollLeft,y:e.clientY+el.scrollTop};
      }}
      onPointerMove={e=>{if(drag.current)e.currentTarget.scrollTo(drag.current.x-e.clientX,drag.current.y-e.clientY)}}
      onLostPointerCapture={()=>{drag.current=undefined}}>
      <div style={{width:panel,height:rows.length*96}}>
        {lines}
        {points.map(({s,x,y,w})=><button key={s.id} ref={el=>{if(el)nodes.current.set(s.id,el);else nodes.current.delete(s.id)}}
          class="run-node" data-state={s.state} style={{width:w,top:y,left:x-w/2}} aria-current={current===s?"step":undefined}
          tabIndex={current===s?0:-1} aria-label={[s.name,s.by,tries(s),s.state].filter(Boolean).join(", ")}
          onFocus={()=>{if(current!==s)select(s.id)}}
          onClick={()=>{select(s.id);if(single||s.kind==="agent")enter(s)}}>
          {w>=200&&<span>{s.kind==="agent"?<Logo agent={s.by}/>:s.kind==="question"?"❯":"$"}</span>}
          <div><strong>{s.name}</strong><small>{[s.by,tries(s),s.line].filter(Boolean).join(" · ")}</small></div><i>{sign[s.state]}</i>
        </button>)}
      </div>
    </div>
    {current&&current.can.length>0&&<footer><Controls s={current} session={session}/></footer>}
    <Decision key={g.waits?.key} session={session}/>
    {g.ends&&<p>{g.ends}</p>}
  </section>;
}
