import {useEffect,useLayoutEffect,useRef,useState} from "preact/hooks";
import type {Link} from "../link.ts";
import type {ActionWhere,FindResult,Setting,Settings,StoryItem} from "../wire.ts";
import {Over} from "./Over.tsx";
import {failureText} from "../words.ts";
import {Icon} from "../Marks.tsx";
import {Opening} from "../ui/Pane.tsx";
import "./panels.css";

type PanelProps={ask:Link["ask"];close:()=>void};
function useSelection(length:number){
  const [index,select]=useState(0);
  const selected=useRef<HTMLButtonElement>(null);
  const follow=useRef(false);
  useLayoutEffect(()=>{
    selected.current?.scrollIntoView({block:"nearest"});
    if(follow.current)selected.current?.focus({preventScroll:true});
    follow.current=false;
  },[index,length]);
  function move(e:KeyboardEvent){
    if(e.key!=="ArrowDown"&&e.key!=="ArrowUp")return false;
    e.preventDefault();
    const next=Math.max(0,Math.min(length-1,index+(e.key==="ArrowUp"?-1:1)));
    follow.current=next!==index&&e.target instanceof HTMLButtonElement;
    select(next);
    return true;
  }
  return {index,select,selected,move};
}

export function SearchPanel({ask,place,close,open,available}:PanelProps&{available:(row:FindResult)=>boolean;place:ActionWhere;open:(result:FindResult)=>void}){
  const [words,type]=useState("");
  const [rows,list]=useState<FindResult[]>([]);
  const [pending,wait]=useState(true);
  const [error,fail]=useState("");
  const [retry,again]=useState(0);
  const {index,select,selected,move}=useSelection(rows.length);
  const context=JSON.stringify(place);
  const [preview,read]=useState<FindResult>();
  const [messages,show]=useState<StoryItem[]>();
  const [problem,report]=useState("");
  useEffect(()=>{
    if(preview?.opens.kind!=="tab"||preview.opens.tab.kind!=="thread")return;
    let current=true;
    show(undefined);report("");
    void ask("story",{of:preview.opens.tab,limit:100}).then(reply=>{
      if(current)"error" in reply?report(reply.error):show(reply.result.items);
    });
    return ()=>{current=false};
  },[preview,ask]);
  useEffect(()=>{
    let done=false,timer=0;
    async function load(){
      const reply=await ask("find",{words,place,limit:150});
      if(done)return;
      if("error" in reply){fail(reply.error);wait(false);return}
      list(reply.result.rows);
      wait(reply.result.pending);
      if(reply.result.pending)timer=window.setTimeout(load,100);
    }
    fail("");wait(true);list([]);select(0);
    timer=window.setTimeout(load,words?60:0);
    return ()=>{done=true;clearTimeout(timer)};
  },[context,words,retry,ask]);
  function choose(row?:FindResult){
    if(!row||row.blocked)return;
    if(!available(row)){read(row);return}
    // The native dialog restores the previous pane on close. Navigate after that focus event.
    close();
    requestAnimationFrame(()=>open(row));
  }
  if(preview?.opens.kind==="tab"&&preview.opens.tab.kind==="thread"){
    const t=preview.opens.tab;
    return <Over class="frame-find" label="Read only" onClose={()=>read(undefined)}>
      <div class="panel-line"><button onClick={()=>read(undefined)}>‹ Results</button> Read only · {t.agent} · {t.cwd}</div>
      <div class="panel-list"><strong>{preview.name}</strong>
        <p role="status">This thread has no matching tab in the workspace. Your current tab is unchanged.</p>
        {available(preview)?<button onClick={()=>choose(preview)}>Open thread</button>:<button onClick={()=>{read(undefined);again(retry+1)}}>Search again</button>}
        {problem?<p role="alert">{problem}</p>:!messages?<Opening text="Reading messages…"/>:messages.map(({id,body})=>
          body.kind==="you"?<p key={id}><strong>You</strong> {body.text}</p>:body.kind==="agent"?<p key={id}><strong>{body.by}</strong> {body.parts.map(p=>p.kind==="text"?p.data:"").join(" ")}</p>:null)}
      </div>
    </Over>
  }
  return <Over class="frame-find" label="Search" onClose={close} onKey={e=>{
    if(move(e))return;
    if(e.key==="Enter"&&e.target instanceof HTMLInputElement){e.preventDefault();choose(rows[index])}
  }}>
    <label class="panel-line"><Icon of="find"/><input autoFocus aria-label="Search" placeholder="Search" value={words}
      onInput={e=>type(e.currentTarget.value)} autoComplete="off" spellcheck={false}/><kbd>Esc</kbd></label>
    <div class="panel-list">
      {error?<p role="alert">{error} <button onClick={()=>again(retry+1)}>Try again</button></p>:
       !rows.length?(pending?<Opening text="Searching…"/>:<p role="status">Nothing matches.</p>):rows.map((row,i)=>
       <button key={JSON.stringify(row.opens)} class="panel-result" data-selected={index===i} ref={index===i?selected:null}
          aria-disabled={!!row.blocked} onFocus={()=>select(i)} onClick={()=>choose(row)} title={row.blocked||row.note||row.name}>
         <span aria-hidden="true">{row.icon}</span><span class="cut">{row.name}</span>
         <kbd class="cut">{row.blocked||row.key.trim()}</kbd><small>{row.group}</small>
       </button>)}
    </div>
  </Over>
}

export function SettingsPanel({ask,close}:PanelProps){
  const [words,type]=useState("");
  const [data,show]=useState<Settings>();
  const [page,turn]=useState("Window");
  const [readError,readFailed]=useState("");
  const [failed,fail]=useState<{message:string;edit?:{row:Setting;value:string}}>();
  const [busy,lock]=useState(false);
  const [choices,pick]=useState<string>();
  const [retry,again]=useState(0);
  const filter=words.trim();
  const rows=data?.pages.flatMap(p=>filter||p.name===page?p.rows.map(row=>({row,page:p.name})):[])??[];
  const {index,select,selected,move}=useSelection(rows.length);
  useEffect(()=>{
    if(busy)return;
    let done=false,timer=0;
    async function load(){
      const reply=await ask("settings",{words:filter});
      if(done)return;
      if("error" in reply)readFailed(failureText(reply));
      else {readFailed("");show(reply.result)}
      timer=window.setTimeout(load,650);
    }
    void load();
    return ()=>{done=true;clearTimeout(timer)};
  },[filter,busy,retry,ask]);
  async function save(row?:Setting,value?:string){
    if(busy)return;
    lock(true);pick(undefined);
    try{
      const reply=row&&value!==undefined?await ask("set",{id:row.id,value}):await ask("undo_setting",{});
      if("error" in reply){
        fail({message:failureText(reply),...(row&&value!==undefined&&{edit:{row,value}})});
        return;
      }
      fail(undefined);
      if(!filter)show(reply.result);
    }finally{lock(false)}
  }
  function change(row:Setting,step:number){
    const at=row.choices.findIndex(([value])=>value===row.value);
    const next=row.choices[(at+step+row.choices.length)%row.choices.length];
    if(next)void save(row,next[0]);
  }
  function toggle(row:Setting){
    if(row.kind==="many")pick(choices===row.id?undefined:row.id);
    else change(row,1);
  }
  const active=rows[index]?.row;
  return <Over class="frame-settings" label="Settings" onClose={close} onKey={e=>{
    if(choices&&e.key==="Escape"){e.preventDefault();pick(undefined);return}
    if(move(e)){pick(undefined);return}
    if(!active)return;
    if(e.key==="ArrowLeft"||e.key==="ArrowRight"){e.preventDefault();change(active,e.key==="ArrowLeft"?-1:1)}
    if(e.key==="Enter"&&e.target instanceof HTMLInputElement){e.preventDefault();toggle(active)}
  }}>
    <div class="settings-pages">
    <div class="settings-sections">
    <label class="panel-line"><input autoFocus aria-label="Search settings" placeholder="Search settings" value={words}
      onInput={e=>{type(e.currentTarget.value);select(0);pick(undefined);show(undefined)}}/></label>
      {!filter&&<div class="settings-tabs" aria-label="Settings pages">
        {data?.pages.map(p=><button key={p.name} aria-current={page===p.name} onClick={()=>{turn(p.name);select(0);pick(undefined)}}>{p.name}</button>)}
      </div>}
    </div>
    <div class="settings-body">
      <header><h2>{filter?"Settings":page}</h2><button aria-label="Close Settings" onClick={close}><Icon of="close"/></button></header>
      <div class="panel-list" key={page}>
        {!data&&!readError&&!failed&&<Opening text="Loading settings…"/>}
        {data?.problem&&<p role="alert">{data.problem}</p>}
        {failed?<p role="alert">{failed.message} {failed.edit?
          <button disabled={busy} onClick={()=>{if(failed.edit)void save(failed.edit.row,failed.edit.value)}}>Try again</button>:
          <button onClick={()=>{fail(undefined);again(retry+1)}}>Refresh settings</button>}</p>:
          readError&&<p role="alert">{readError} <button onClick={()=>again(retry+1)}>Try again</button></p>}
        {data&&!rows.length&&<p>Nothing matches.</p>}
        {rows.map(({row,page},i)=>{
          const name=<span class="setting-name">{row.name}{filter&&<small>{page}</small>}{row.only==="terminal"&&<small>In the terminal</small>}</span>;
          const label=row.choices.find(([v])=>v===row.value)?.[1]??row.value;
          const active=i===index;
          return <div class="setting" key={row.id} data-selected={active} onFocusIn={()=>select(i)}>
            {row.kind==="few"?<div class="setting-row">{name}<div class="setting-values">{row.choices.map(([v,label])=>
              <button key={v} ref={active&&v===row.value?selected:null} aria-pressed={v===row.value} onClick={()=>void save(row,v)}>{label}</button>)}</div></div>:
              <button class="setting-row" ref={active?selected:null} aria-label={row.name}
                {...(row.kind==="switch"?{role:"switch","aria-checked":row.value==="true"}:{"aria-expanded":choices===row.id})}
                onClick={()=>{select(i);toggle(row)}}>{name}
                {row.kind==="switch"?<span class="setting-switch"/>:<span>{label} ▾</span>}
              </button>}
            {choices===row.id&&<div class="setting-values">{row.choices.map(([v,label])=>
              <button key={v} aria-pressed={v===row.value} onClick={()=>void save(row,v)}>{label}</button>)}</div>}
          </div>
        })}
        {data?.can_undo&&!filter&&<button class="setting-row" onClick={()=>void save()}>Undo last change</button>}
      </div>
    </div></div>
  </Over>
}
