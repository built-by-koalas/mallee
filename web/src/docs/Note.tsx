import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { edits } from "../editing.ts";
import { failureText } from "../words.ts";
import type { NoteRevision } from "../wire.ts";
import { type Place, Versions } from "./Documents.tsx";

type Draft={base:number;body:string};
const drafts=new Map<string,Draft>();
edits.add(()=>drafts.size>0);
function warn(event:BeforeUnloadEvent){event.preventDefault()}

export function Note({place,name}:{place:Place;name:string}){
  const {ask,checkout}=place;
  const key=JSON.stringify([checkout,name]);
  const [latest,setLatest]=useState<NoteRevision>();
  const [old,view]=useState<NoteRevision>();
  const [draft,change]=useState(()=>drafts.get(key));
  const [readError,readFailed]=useState("");
  const [error,fail]=useState("");
  const [saving,pending]=useState(false);
  const [compare,both]=useState(false);
  const [loaded,ready]=useState(0);
  const [reset,reload]=useState(0);
  const frame=useRef<HTMLIFrameElement>(null);
  const port=useRef<MessagePort|undefined>(undefined);
  const base=useRef(0);
  const busy=useRef(false);
  const chosen=place.selected?.about;
  const note=old??latest;
  const conflict=draft&&latest&&draft.base!==latest.version;
  const actions=useRef(place);
  actions.current=place;
  // A note can leave the pane while its unsaved draft is still in memory.
  function remember(next:Draft|undefined){
    if(next){
      if(!drafts.size)window.addEventListener("beforeunload",warn);
      drafts.set(key,next);
    }else{
      drafts.delete(key);
      if(!drafts.size)window.removeEventListener("beforeunload",warn);
    }
    change(next);
  }
  function data(n:NoteRevision){
    return {body:drafts.get(key)?.body??n.body,title:n.title,old:!!old,
      accent:getComputedStyle(frame.current!).getPropertyValue("--tint")};
  }
  useEffect(()=>{
    let done=false,timer=0;
    async function read(){
      const reply=await ask("note",{checkout,action:{op:"read",slug:name}});
      if(done)return;
      if("error" in reply)readFailed(failureText(reply));
      else {
        readFailed("");
        if(!busy.current)setLatest(n=>!n||reply.result.version>n.version?reply.result:n);
      }
      timer=window.setTimeout(read,2000);
    }
    void read();
    return ()=>{done=true;clearTimeout(timer)};
  },[checkout,ask,name]);
  useLayoutEffect(()=>{
    function listen(event:MessageEvent){
      if(event.source!==frame.current?.contentWindow||event.data!=="note-editor-ready"||!event.ports[0])return;
      port.current?.close();
      base.current=0;
      port.current=event.ports[0];
      ready(n=>n+1);
    }
    window.addEventListener("message",listen);
    return ()=>{window.removeEventListener("message",listen);port.current?.close()};
  },[]);
  useLayoutEffect(()=>{
    const editor=port.current;
    if(!loaded||!editor||!note)return;
    editor.onmessage=({data:message})=>{
      if(typeof message?.body==="string"&&!old){
        const next={body:message.body,base:base.current};
        remember(next);fail("");
      }
      if(Number.isSafeInteger(message?.line)&&message.line>0){
        actions.current.select({about:{kind:"note",name,line:message.line},label:name+", line "+message.line});
      }
    };
    if(base.current===note.version&&!old)return;
    const first=base.current===0;
    base.current=drafts.get(key)?.base??note.version;
    if(first||!drafts.has(key))editor.postMessage(data(note));
  },[loaded,note?.version,reset]);
  useEffect(()=>{if(!chosen)port.current?.postMessage({clear:true})},[chosen]);

  async function save(sent:Draft){
    if(busy.current)return;
    busy.current=true;pending(true);
    const reply=await ask("note",{checkout,action:{op:"write",slug:name,...sent}});
    if("error" in reply){
      const current=await ask("note",{checkout,action:{op:"read",slug:name}});
      if("result" in current)setLatest(current.result);
      if("error" in current||current.result.version===sent.base)fail(failureText(reply));
    }else{
      const saved=reply.result;
      const next=drafts.get(key);
      remember(next&&next!==sent?{...next,base:saved.version}:undefined);
      base.current=saved.version;
      setLatest({...saved,history:[[saved.version,saved.by,saved.at,saved.title],...(latest?.history??[])]});
      both(false);fail("");
    }
    busy.current=false;pending(false);
  }
  useEffect(()=>{
    if(!draft||!latest||saving||conflict||error)return;
    const timer=setTimeout(()=>void save(draft),500);
    return ()=>clearTimeout(timer);
  },[draft,latest,saving,conflict,error]);
  async function choose(n:number){
    if(n===latest?.version){view(undefined);return}
    const reply=await ask("note",{checkout,action:{op:"version",slug:name,version:n}});
    if("error" in reply)fail(failureText(reply));
    else {fail("");view(reply.result)}
  }
  async function restore(){
    if(!old||!latest)return;
    pending(true);
    const reply=await ask("note",{checkout,action:{op:"revert",slug:name,version:old.version,base:latest.version}});
    if("error" in reply)fail(failureText(reply));
    else {
      fail("");
      const {version,by,at,title}=reply.result;
      setLatest({...reply.result,history:[[version,by,at,title],...(latest.history??[])]});
      view(undefined);
    }
    pending(false);
  }
  return <div class="doc-tab">
    <div class="doc-toolbar">
      <strong>{note?.title||name}</strong>
      {note&&latest?.history&&<Versions version={note.version} history={latest.history} choose={n=>void choose(n)}
        disabled={!!draft||saving} restore={()=>void restore()}/>}
      <span role="status">{saving?"Saving…":draft?"Not saved":!latest&&!readError?"Opening note…":""}</span>
    </div>
    {readError&&!error&&<p role="alert">{readError}</p>}
    {error&&<p role="alert">{error} {draft&&!conflict&&<button class="b" disabled={saving} onClick={()=>void save(draft)}>Try again</button>}</p>}
    {conflict&&draft&&latest&&<>
      <div class="doc-conflict" role="alert">
        {latest.by} changed this meanwhile.
        <button onClick={()=>both(!compare)}>See both</button>
        <button disabled={saving} onClick={()=>{
          const mine={...draft,base:latest.version};
          remember(mine);void save(mine);
        }}>Keep mine</button>
        <button disabled={saving} onClick={()=>{
          base.current=0;remember(undefined);both(false);fail("");reload(n=>n+1);
        }}>Take theirs</button>
      </div>
      {compare&&<div class="doc-compare"><pre>{draft.body}</pre><pre>{latest.body}</pre></div>}
    </>}
    <iframe ref={frame} class="doc-note" title="Note editor" sandbox="allow-scripts" src="/doc-editor"/>
  </div>;
}
