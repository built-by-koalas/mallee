import { Opening } from "../ui/Pane.tsx";
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { Logo, Icon } from "../Marks.tsx";
import { FocusQuestion } from "../Focus.tsx";
import type { Route } from "../route.ts";
import type { Link } from "../link.ts";
import type { Calls, CheckoutFinding, DiffFile, FactoryRun, Remark, ThreadKey } from "../wire.ts";
import { drafts, useRemarks } from "./remarks.ts";
import { local } from "../store.ts";
import { across, fileParts, treeRows, stepOf } from "./changes.ts";
import { Pictures } from "./Pictures.tsx";
import "./diff.css";

type Props = {
  ask:Link["ask"]; checkout:string; thread:ThreadKey|undefined; up:boolean;
  run:FactoryRun|undefined; multiple:boolean; mark:string; to:Extract<Route,{at:"changes"}>|undefined;
  leave:()=>void; edit:(file:string)=>void; files:()=>void; counts:(label:string)=>void;
};
type Writing = {file:string;line:number;id?:string;draft:string;key:string};
type Diff = Calls["checkout_diff"]["result"];
const kb=(size:number)=>Math.ceil(size/1024).toLocaleString()+" KB";
const point=(file:string,line:number)=>JSON.stringify([file,line]);

// Keep each visible file whole so Chrome can search it, including lines below the fold.
function Nearby({height,keep,children}:{height:number;keep:boolean;children:ComponentChildren}) {
  const node=useRef<HTMLDivElement>(null);
  const measured=useRef(0);
  const [visible,show]=useState(false);
  useLayoutEffect(()=>{
    const el=node.current;
    if(!el)return;
    const observer=new IntersectionObserver(entries=>{
      const last=entries.at(-1);
      if(!last)return;
      if(!last.isIntersecting&&el.contains(document.activeElement))return;
      if(el.childElementCount)measured.current=last.boundingClientRect.height;
      show(last.isIntersecting);
    },{root:el.closest(".checkout-diff"),rootMargin:"900px 0px"});
    observer.observe(el);
    return ()=>observer.disconnect();
  },[]);
  return <div ref={node} style={visible||keep?undefined:{height:measured.current||height}}>{(visible||keep)&&children}</div>;
}

function Index({files,filter,leave}:{files:DiffFile[];filter:boolean;leave:(file?:string)=>void}){
  const [text,type]=useState("");
  const [closed,fold]=useState(new Set<string>());
  const root=useRef<HTMLDivElement>(null);
  const names=files.filter(f=>f.file.toLowerCase().includes(text.toLowerCase())).map(f=>({...fileParts(f.file),path:f.file}));
  const tree=treeRows(names,closed);
  useLayoutEffect(()=>{root.current?.querySelector<HTMLElement>(filter?"input":"button")?.focus()},[filter]);
  function flip(path:string){
    const next=new Set(closed);
    if(!next.delete(path))next.add(path);
    fold(next);
  }
  return <div ref={root} class="diff-index" onKeyDown={e=>{
    e.stopPropagation();
    const el=e.target;
    if(e.key==="Escape"||e.key==="Tab"){e.preventDefault();leave();return}
    const input=el instanceof HTMLInputElement;
    const rows=[...e.currentTarget.querySelectorAll("button")];
    if(!input&&(e.key==="t"||e.key==="q"))return leave();
    if(!input&&e.key==="/"){e.preventDefault();root.current?.querySelector("input")?.focus();return}
    if(!input&&e.key==="z")return fold(closed.size?new Set():new Set(tree.flatMap(r=>"folder" in r?[r.path]:[])));
    if(el instanceof HTMLButtonElement){
      if(e.key==="ArrowLeft"&&el.ariaExpanded==="true"||e.key==="ArrowRight"&&el.ariaExpanded==="false"||e.key==="l")el.click();
    }
    if(e.key==="ArrowDown"||e.key==="ArrowUp"||(!input&&(e.key==="j"||e.key==="k"))){
      e.preventDefault();
      const i=rows.findIndex(r=>r===el);
      rows[i+(e.key==="k"||e.key==="ArrowUp"?-1:1)]?.focus();
    }
  }}>
    <input aria-label="Filter files" placeholder="Filter files" value={text} onInput={e=>type(e.currentTarget.value)}/>
    {tree.map(row=>"file" in row
      ?<button key={row.file.path} title={row.file.path} style={{paddingLeft:12+row.depth*14}} onClick={()=>leave(row.file.path)}>{row.file.base}</button>
      :<button key={row.path} aria-expanded={row.open} style={{paddingLeft:12+row.depth*14}} onClick={()=>flip(row.path)}>{row.open?"▾":"▸"} {row.folder}</button>)}
  </div>;
}

export function Diff({ask,checkout,thread,up,run,multiple,mark,to,edit,files,counts,leave}:Props) {
  const {file,line}=to??{};
  const openEditor=useRef(edit);
  openEditor.current=edit;
  const [index,browse]=useState<"files"|"filter">();
  const [split,divide]=useState(()=>local.get("changes-split")==="true");
  const [data,set]=useState<Diff>();
  const [findings,report]=useState<CheckoutFinding[]>([]);
  const [error,fail]=useState("");
  const [retry,again]=useState(0);
  const [writing,write]=useState<Writing>();
  const [answer,show]=useState(false);
  const [expanded,expand]=useState(new Set<string>());
  const [busy,save]=useState(false);
  const list=useRef<HTMLDivElement>(null);
  const field=useRef<HTMLTextAreaElement>(null);
  const prefix=useRef("");
  const waiting=useRemarks(ask,thread,up);
  const focus=(file:string,line:number)=>list.current?.querySelector<HTMLElement>('[data-point="'+CSS.escape(point(file,line))+'"]');
  const anchor=useRef<{point:string;top:number}|undefined>(undefined);
  useEffect(()=>{
    if(!up)return;
    let gone=false,timer:number;
    async function read(){
      const [diff,notes]=await Promise.all([ask("checkout_diff",{checkout}),ask("findings",{checkout})]);
      if(gone)return;
      if("error" in diff || "error" in notes){
        fail("error" in diff?diff.error:"error" in notes?notes.error:"");
        return;
      }
      const current=list.current;
      if(current){
        const rect=current.getBoundingClientRect();
        const row=document.elementFromPoint(rect.x+30,rect.y+48)?.closest<HTMLElement>("[data-point]");
        if(row?.dataset["point"] && current.contains(row))anchor.current={point:row.dataset["point"],top:row.getBoundingClientRect().top};
      }
      set(prev=>JSON.stringify(prev)===JSON.stringify(diff.result)?prev:diff.result);
      const open=notes.result.filter(f=>f.state==="open");
      report(prev=>JSON.stringify(prev)===JSON.stringify(open)?prev:open);
      const n=diff.result.files.length;
      counts(n+" file"+(n===1?"":"s")+(open.length?", "+open.length+" finding"+(open.length===1?"":"s"):""));
      timer=window.setTimeout(read,6000);
    }
    void read();
    return ()=>{gone=true;clearTimeout(timer)};
  },[checkout,up,mark,retry]);
  useLayoutEffect(()=>{
    const a=anchor.current;
    anchor.current=undefined;
    if(!a||!list.current)return;
    const row=list.current.querySelector<HTMLElement>('[data-point="'+CSS.escape(a.point)+'"]');
    if(row)list.current.scrollTop+=row.getBoundingClientRect().top-a.top;
  },[data,findings]);
  useLayoutEffect(()=>{
    if(!file||!data)return;
    const row=line?focus(file,line):list.current?.querySelector<HTMLElement>('[data-file="'+CSS.escape(file)+'"]');
    row?.focus();row?.scrollIntoView({block:"center"});
  },[to,!!data]);
  useLayoutEffect(()=>{
    if(list.current?.closest("[data-current=true]")&&!file)list.current.focus({preventScroll:true});
  },[]);
  useLayoutEffect(()=>{if(writing)field.current?.focus()},[writing]);
  useEffect(()=>{show(false)},[run?.id,run?.ask?.key.step]);
  function start(file:string,line:number,remark?:Remark){
    if(!thread){fail("Choose a conversation first.");return}
    const draft=JSON.stringify([thread.cwd,thread.agent,thread.id,file,line,remark?.id]);
    if(remark && !drafts.has(draft))drafts.set(draft,remark.text);
    write({file,line,draft,key:crypto.randomUUID(),...(remark&&{id:remark.id})});
    fail("");
  }
  async function finish(w:Writing,add:boolean){
    if(busy)return;
    if(add){
      const text=drafts.get(w.draft);
      if(!text?.trim()){field.current?.focus();return}
      save(true);
      const ok=await waiting.change(w.id?{op:"edit",id:w.id,text}:{op:"add",key:w.key,file:w.file,line:w.line,text});
      save(false);
      if(!ok)return;
      drafts.delete(w.draft);
    }
    write(undefined);
    focus(w.file,w.line)?.focus({preventScroll:true});
  }
  function box(w:Writing){
    return <div class="diff-note writing" key={w.draft}>
      <textarea ref={field} disabled={busy} rows={2} aria-label="What about this line?" placeholder="What about this line?"
        defaultValue={drafts.get(w.draft)??""} onInput={e=>drafts.set(w.draft,e.currentTarget.value)}
        onKeyDown={e=>{
          if(e.isComposing)return;
          if(e.key==="Escape" || (e.key==="Enter"&&!e.shiftKey)){e.preventDefault();void finish(w,e.key==="Enter")}
        }}/>
      <footer><span>Goes with your next message{multiple?" to "+thread?.agent:""}</span>
        <button disabled={busy} onClick={()=>void finish(w,false)}>Cancel</button>
        <button disabled={busy||!up} onClick={()=>void finish(w,true)}>{w.id?"Save":"Add comment"}</button></footer>
    </div>;
  }
  async function resolve(id:string){
    const reply=await ask("resolve_finding",{checkout,id});
    if("error" in reply)fail(reply.error);
    else {report(reply.result.filter(f=>f.state==="open"));again(n=>n+1)}
  }
  function note(r:Remark){
    return <div class="diff-note" key={r.id} data-remark={r.id}>
      <span class="diff-avatar"><Icon of="person"/></span>
      {r.outdated&&<><span>The line has changed since.</span><pre>{r.was}</pre></>}
      <p>{r.text}</p>
      <footer><span>In your next message</span>
        <button onClick={()=>start(r.file,r.line,r)}>Edit</button>
        <button onClick={()=>void waiting.change({op:"remove",id:r.id})}>Remove</button></footer>
    </div>;
  }
  function finding(f:CheckoutFinding){
    const added=waiting.items.some(r=>r.finding===f.id);
    return <div class="diff-note" key={f.id} data-finding={f.id}>
      <span class="diff-avatar">{!f.by||f.by==="unknown"?<Icon of="person"/>:<Logo agent={f.sender||f.by}/>}</span>
      <p>{f.by&&f.by!=="unknown"&&<strong>{f.by} </strong>}{f.first}</p>
      <footer>{added?<span>In your next message</span>:<button disabled={!thread} onClick={()=>void waiting.change({op:"fix",finding:f.id})}>Have it fixed</button>}
        <button onClick={()=>void resolve(f.id)}>Resolve</button></footer>
    </div>;
  }
  function keys(e:KeyboardEvent & {currentTarget:HTMLDivElement}){
    if(e.isComposing||e.metaKey||e.altKey||e.ctrlKey||e.target instanceof HTMLTextAreaElement)return;
    const el=e.target instanceof HTMLElement?e.target:undefined;
    const row=el?.closest<HTMLElement>("[data-point]");
    const key=e.key,prev=prefix.current;
    prefix.current="";
    if(key==="["||key==="]"){prefix.current=key;return}
    if((key==="q"||key==="Escape")&&writing){e.preventDefault();void finish(writing,false);return}
    if(key==="Escape"||key==="q"){e.preventDefault();leave();return}
    if(key==="s"){e.preventDefault();divide(!split);local.set("changes-split",String(!split));return}
    if(key==="t"||key==="/"||key==="Tab"&&el===e.currentTarget){
      e.preventDefault();browse(key==="/"?"filter":"files");return;
    }
    const jump=stepOf(prev,key==="c"?"h":key);
    if(jump||["j","k","ArrowUp","ArrowDown"].includes(key)){
      e.preventDefault();
      const query=jump?{file:"[data-file]",change:"[data-hunk]",finding:"[data-finding] button"}[jump.to]:"[data-point]";
      const rows=Array.from(e.currentTarget.querySelectorAll<HTMLElement>(query));
      const forward=jump?jump.way===1:key==="j"||key==="ArrowDown";
      if(!forward)rows.reverse();
      const from=row??el;
      const next=rows.find(r=>!from||from===e.currentTarget||(from.compareDocumentPosition(r)&(forward?4:2)));
      next?.focus({preventScroll:true});next?.scrollIntoView({block:"nearest"});
    }else if(key==="h"&&row){
      e.preventDefault();row.closest("section")?.querySelector<HTMLElement>("[data-file]")?.focus();
    }else if(key==="l"&&el?.matches("[data-file]")){
      e.preventDefault();el.click();
    }else if(key==="c"){
      e.preventDefault();
      if(row)row.click();else fail("Choose a line first.");
    }else if(key==="x"){
      const block=el?.closest<HTMLElement>("[data-remark],[data-finding]")??row?.parentElement?.querySelector<HTMLElement>("[data-remark],[data-finding]");
      const id=block?.dataset["remark"],f=block?.dataset["finding"];
      if(id)void waiting.change({op:"remove",id});
      else if(f)void waiting.change({op:"fix",finding:f});
    }
  }
  const used=new Set<string>();
  function under(path:string,n:number){
    const id=point(path,n);
    used.add(id);
    return <>
      {findings.filter(f=>f.file===path&&f.line===n).map(finding)}
      {waiting.items.filter(r=>r.file===path&&r.line===n&&writing?.id!==r.id).map(note)}
      {writing?.file===path&&writing.line===n&&box(writing)}
    </>;
  }
  function reveal(id:string){expand(prev=>new Set(prev).add(id))}
  function body(f:DiffFile){
    const path=f.file, rows=f.rows;
    if(f.folded&&!expanded.has(path)&&file!==path&&writing?.file!==path)
      return <button class="diff-gap" onClick={()=>reveal(path)}>{(f.added+f.removed).toLocaleString()} lines. Show</button>;
    if((f.blob||f.was)&&thread)return <Pictures thread={thread.agent+":"+thread.id} ask={ask} path={path} from={f.from??undefined}
      blob={f.blob??undefined} was={f.was??undefined} deleted={f.change==="deleted"} mark={mark}/>;
    if(f.size!==undefined||f.old_size!==undefined)return <p class="diff-gap">Not text. {f.size!==undefined&&kb(f.size)}{f.old_size!==undefined&&(f.size!==undefined?", was ":"Was ")+kb(f.old_size)}.</p>;
    const folds=new Map(f.folds);
    let lines:ComponentChildren[]=[];
    const pairs:{kind:string;old:ComponentChildren;at:number}[]=[];
    for(let i=0;i<rows.length;i++){
      const r=rows[i]!;
      const end=folds.get(i);
      const gap=point(path,-i-1);
      if(end&&!expanded.has(gap)&&!rows.slice(i,end).some(r=>r.new&&(
        (file===path&&line===r.new)||(writing?.file===path&&writing.line===r.new)||waiting.items.some(c=>c.file===path&&c.line===r.new)))){
        if(split)pairs.push({kind:"gap",old:undefined,at:lines.length});
        lines.push(<button class="diff-gap" key={gap} onClick={()=>reveal(gap)}>{end-i} unchanged lines</button>);
        i=end-1;continue;
      }
      const n=r.new;
      const cells=<><span>{n}</span><span>{r.kind==="add"?"+":r.kind==="del"?"−":""}</span><code>{r.text}</code></>;
      if(split)pairs.push({kind:r.kind,at:lines.length,old:<div class="diff-row"><span>{r.old}</span><span/><code>{r.text}</code></div>});
      if(!n){lines.push(<div key={"old"+i} class="diff-row" data-kind={r.kind}>{cells}</div>);continue}
      const hunk=r.kind==="add"&&rows[i-1]?.kind!=="add";
      lines.push(<div key={n}>
        <button class="diff-row" data-kind={r.kind} data-point={point(path,n)} data-hunk={hunk?"":undefined}
          aria-label={"Line "+n+": "+r.text+". Comment"} onClick={()=>start(path,n)}>{cells}</button>
        {under(path,n)}
      </div>);
    }
    if(split)lines=across(pairs).map(({left,right})=>left?.kind==="gap"?lines[left.at]:
      <div class="diff-pair" key={right?.at??left?.at}>
        <div>{left?.kind==="del"?lines[left.at]:left?.old}</div><div>{right&&lines[right.at]}</div>
      </div>);
    if(!large)return lines;
    const groups:ComponentChildren[]=[];
    for(let i=0;i<lines.length;i+=50)groups.push(<div key={i} class="diff-chunk" style={{containIntrinsicHeight:"auto "+Math.min(50,lines.length-i)*20+"px"}}>{lines.slice(i,i+50)}</div>);
    return groups;
  }
  const large=(data?.files.reduce((n,f)=>n+f.rows.length,0)??0)>1500;
  // Keep a long diff out of unrelated frame and conversation updates.
  const content=useMemo(()=><>
    {data?.files.map(f=>{
      const slash=f.file.lastIndexOf("/")+1;
      return <section key={f.file}>
        <button class="diff-file" data-file={f.file} title={f.file} onClick={()=>openEditor.current(f.file)}>
          <strong>{f.file.slice(slash)}</strong><span>{f.from?"from "+f.from:f.file.slice(0,slash)}</span>
          {f.change&&f.change!=="changed"&&<small>{f.change}</small>}
          <ins>+{f.added}</ins><del>−{f.removed}</del>
        </button>
        {large && f.rows.length>0 && !f.folded
          ? <Nearby height={20*(f.rows.length-f.folds.reduce((n,[a,b])=>n+b-a-1,0))}
              keep={file===f.file||writing?.file===f.file||findings.some(c=>c.file===f.file)||waiting.items.some(c=>c.file===f.file)}>
              {body(f)}
            </Nearby>
          : body(f)}
        {f.cut&&<p>Some lines couldn’t be shown.</p>}
      </section>;
    })}
    {writing&&!used.has(point(writing.file,writing.line))&&box(writing)}
    {waiting.items.filter(r=>!used.has(point(r.file,r.line))&&writing?.id!==r.id).map(r=><div key={r.id}><small>{r.file}, line {r.line}</small>{note(r)}</div>)}
    {findings.filter(f=>!used.has(point(f.file,f.line))).map(finding)}
  </>,[data,findings,waiting.items,writing,expanded,up,busy,multiple,mark,file,line,split]);
  return <div class="checkout-diff scroll" tabIndex={0} ref={list} onKeyDown={keys} aria-label="Changed files">
    {index&&data&&<Index files={data.files} filter={index==="filter"} leave={path=>{
      browse(undefined);
      const head=path&&list.current?.querySelector<HTMLElement>('[data-file="'+CSS.escape(path)+'"]');
      if(head){head.scrollIntoView({block:"start"});head.focus()}else list.current?.focus();
    }}/>}
    {run?.ask&&(answer?<FocusQuestion question={run.ask} ask={ask} up={up} project={run.project}/>:
      <button class="diff-question" onClick={()=>show(true)}>◆ Keep this change?<span>Answer</span></button>)}
    {(error||waiting.error)&&<p role="alert">{error||waiting.error} <button onClick={()=>{fail("");again(n=>n+1)}}>Retry</button></p>}
    {!data&&!error&&(up?<Opening text="Reading the changes…"/>:<p role="status">Offline</p>)}
    {data&&!data.git?<div class="diff-empty"><strong>Changes need git</strong><p>Without it, Mallee can’t tell what was there before.</p><button onClick={files}>Open Files</button></div>:
      data&&!data.files.length&&<div class="diff-empty"><strong>No changes yet</strong><p>Files show up here once an agent edits them.</p></div>}
    {content}
  </div>;
}
