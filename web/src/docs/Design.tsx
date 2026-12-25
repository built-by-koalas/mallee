import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { useEditing } from "../editing.ts";
import { failureText } from "../words.ts";
import { Versions, type Place } from "./Documents.tsx";
import type { DesignFrame, DesignRevision, TextEdit } from "../wire.ts";
import { framePoint, frameStyle, NO_TEXT, textField, type FramePoint } from "./canvas.mjs";

type Picture={place:Place;name:string};
type Part=FramePoint & {title:string};
const limit=(n:number)=>Math.min(4,Math.max(.1,n));

function parts(doc:Document,frame:DesignFrame) {
  const style=doc.createElement("style");
  style.textContent=frameStyle(frame);
  doc.head.append(style);
  const root=doc.querySelector('[data-frame="'+CSS.escape(frame.name)+'"]');
  if(!root)return [];
  const items:Part[]=[];
  for(const el of [root,...root.querySelectorAll("*")]){
    const title=el.getAttribute("aria-label")||el.getAttribute("alt")||
      (/^H[1-6]$/.test(el.tagName)?"Title":el.children.length?undefined:el.textContent?.trim());
    if(!title)continue;
    const point=framePoint(root,el);
    if(point&&point.box.width&&point.box.height)items.push({...point,title});
  }
  return items;
}

type Pick={frame:string;path:number[];tags:string[]};
type Drawing={
  frame:DesignFrame;zoom:number;
  selected?:Pick|undefined;pick?:(point:Part,edit:()=>void)=>void;
  save?:(point:Part,seen:string,text:string)=>Promise<boolean>;
  busy?:(value:{retry:()=>void}|undefined)=>void;
};
function Drawing({frame,zoom,selected,pick,save,busy}:Drawing){
  const [items,set]=useState<Part[]>([]);
  const root=useRef<HTMLDivElement>(null);
  const address=(p:Part)=>p.path.join(".");
  const active=items.find(p=>selected?.frame===frame.name&&address(p)===selected.path.join(".")&&p.tags.join(".")===selected.tags.join("."));
  function edit(point:Part){
    if(!root.current||!save||root.current.querySelector("textarea"))return;
    const {ta,was}=textField(point);
    ta.value=was;
    ta.setAttribute("aria-label","Edit "+point.title);
    busy?.({retry:()=>void finish(true)});
    async function finish(keep:boolean){
      if(ta.readOnly||!ta.isConnected)return;
      ta.readOnly=true;
      if(keep&&ta.value.trim()&&ta.value!==was&&!await save?.(point,was,ta.value.trim())){
        ta.readOnly=false;
        ta.onblur=null;
        return;
      }
      ta.remove();
      busy?.(undefined);
    }
    ta.onkeydown=e=>{
      e.stopPropagation();
      if(e.key==="Escape")finish(false);
      if(e.key==="Enter"&&!e.shiftKey){e.preventDefault();finish(true)}
    };
    ta.onblur=()=>finish(true);
    root.current.append(ta);
    ta.focus();ta.select();
  }
  useEffect(()=>{
    if(active)pick?.(active,()=>edit(active));
  },[active]);
  return <div class="doc-frame" style={{width:frame.width*zoom,height:frame.height*zoom}}>
    {pick&&<div class="doc-frame-label"><strong>{frame.name}</strong> {frame.width} × {frame.height}</div>}
    <div class="doc-art" ref={root} style={{width:frame.width,height:frame.height,transform:"scale("+zoom+")"}}>
      <iframe title={frame.name} sandbox="allow-same-origin" referrerPolicy="no-referrer" tabIndex={-1}
        width={frame.width} height={frame.height} src={frame.src}
        onLoad={e=>{const doc=e.currentTarget.contentDocument;if(doc)set(parts(doc,frame))}}/>
      {pick&&items.map(p=><button key={address(p)} type="button" aria-label={p.title+", "+frame.name}
        class="doc-point" aria-pressed={p===active} style={{left:p.box.x,top:p.box.y,width:p.box.width,height:p.box.height,
          outlineWidth:2/zoom,outlineOffset:4/zoom}} onClick={()=>pick(p,()=>edit(p))}/>)}
    </div>
  </div>;
}

export function Preview({place:{ask,checkout},name,version}:Picture & {version:number}){
  const [frames,set]=useState<DesignFrame[]>([]);
  useEffect(()=>{
    let live=true;
    void ask("design",{checkout,action:{op:"version",slug:name,version},preview:true}).then(reply=>{
      if(live&&"result" in reply)set(reply.result.frames);
    });
    return ()=>{live=false};
  },[name,version,checkout,ask]);
  if(!frames.length)return null;
  const zoom=Math.min(150/Math.max(...frames.map(f=>f.height),1),300/Math.max(frames.reduce((n,f)=>n+f.width,0),1));
  return <span class="doc-preview" aria-hidden="true">{frames.map(f=><Drawing key={f.src} frame={f} zoom={zoom}/>)}</span>;
}

export function Canvas({place,name}:Picture){
  const {ask,checkout,build,select,selected}=place;
  const [shown,show]=useState<DesignRevision>();
  const [history,versions]=useState<NonNullable<DesignRevision["history"]>>([]);
  const [pinned,pin]=useState<number>();
  const [reload,refresh]=useState(0);
  const [error,fail]=useState("");
  const [saving,pending]=useState(false);
  const [editor,setEditor]=useState<{retry:()=>void}>();
  const editing=!!editor;
  useEditing(()=>editing||saving);
  function busy(next:typeof editor){
    fail("");
    setEditor(next);
  }
  const [scale,size]=useState<number>();
  const [room,measure]=useState({w:0,h:0});
  const ground=useRef<HTMLDivElement>(null);
  const anchor=useRef<{x:number;y:number;px:number;py:number}|undefined>(undefined);
  const version=shown?.version;
  const latest=history[0]?.[0];
  const switching=(pinned??latest)!==version;
  const frames=shown?.frames??[];
  const stack=room.w<520;
  const padding=stack?24:48;
  const width=stack?Math.max(1,...frames.map(f=>f.width)):frames.reduce((n,f)=>n+f.width,0);
  const fit=limit(Math.min((room.w-2*padding-(stack?0:40*(frames.length-1)))/Math.max(1,width),
      (room.h-2*padding-30)/Math.max(1,...frames.map(f=>f.height))));
  const zoom=scale??fit;
  useLayoutEffect(()=>{
    const el=ground.current!;
    const observer=new ResizeObserver(()=>measure({w:el.clientWidth,h:el.clientHeight}));
    observer.observe(el);
    const wheel=(e:WheelEvent)=>{
      if(!e.ctrlKey)return;
      e.preventDefault();
      const r=el.getBoundingClientRect(),x=e.clientX-r.left,y=e.clientY-r.top;
      anchor.current={x,y,px:(el.scrollLeft+x-padding)/zoom,py:(el.scrollTop+y-padding-30)/zoom};
      size(limit(zoom*Math.exp(-e.deltaY*.01)));
    };
    el.addEventListener("wheel",wheel,{passive:false});
    return ()=>{observer.disconnect();el.removeEventListener("wheel",wheel)};
  },[zoom,padding]);
  useLayoutEffect(()=>{
    const a=anchor.current;
    if(!a)return;
    ground.current?.scrollTo(a.px*zoom+padding-a.x,a.py*zoom+padding+30-a.y);
    anchor.current=undefined;
  },[zoom,padding]);
  useEffect(()=>{
    if(editing||saving)return;
    let live=true,timer=0;
    async function read(){
      const reply=await ask("design",{checkout,action:{op:"read",slug:name}});
      if(!live)return;
      if("error" in reply)fail(reply.error);
      else {
        versions(reply.result.history??[]);
        const target=pinned??reply.result.version;
        if(target!==version){
          const drawing=await ask("design",{checkout,action:{op:"version",slug:name,version:target},preview:true});
          if(!live)return;
          if("error" in drawing)fail(drawing.error);
          else {show(drawing.result);fail("")}
        }
      }
      timer=window.setTimeout(read,2200);
    }
    void read();
    return ()=>{live=false;clearTimeout(timer)};
  },[ask,checkout,name,pinned,version,reload,editing,saving]);
  const about=selected?.about;
  const chosen=about?.kind==="design"&&about.name===name?about:undefined;
  const [point,setPoint]=useState<Pick>();
  async function write(action:TextEdit|{op:"revert";base:number;version:number;slug:string}){
    pending(true);
    const reply=await ask("design",{checkout,action});
    pending(false);
    if("error" in reply){fail(failureText(reply));return false}
    fail("");pin(undefined);refresh(n=>n+1);
    return true;
  }
  function pick(f:DesignFrame,p:Part,edit:()=>void){
    if(!version)return;
    const item={frame:f.name,path:p.path,tags:p.tags};
    setPoint(item);
    const label=p.title+", "+f.name;
    const editable=!p.node.children.length&&!NO_TEXT.test(p.tags.at(-1)??"")&&version===latest;
    select({about:{kind:"design",name,version,mark:JSON.stringify({...item,label})},label,...(editable&&{edit})});
  }
  return <div class="doc-tab">
    <div class="doc-toolbar">
      <strong title={name}>{name}</strong>
      {version&&latest&&<Versions version={version} history={history} choose={n=>pin(n===latest?undefined:n)}
        restore={switching?undefined:()=>void write({op:"revert",slug:name,base:latest,version})} disabled={saving||editing}/>}
      <div class="doc-scale">
        <button aria-label="Zoom out" onClick={()=>size(limit(zoom/1.25))}>−</button>
        <button aria-label="Fit frames" onClick={()=>size(undefined)}>{Math.round(zoom*100)}%</button>
        <button aria-label="Zoom in" onClick={()=>size(limit(zoom*1.25))}>+</button>
      </div>
      <button class="doc-build" disabled={!version||!place.thread||saving||editing||switching}
        onClick={()=>version&&fail(build(name,version))}>Build it</button>
    </div>
    {error&&<p role="alert">{error} {editor&&<button class="b" disabled={saving} onClick={editor.retry}>Try again</button>}</p>}
    <div ref={ground} class="doc-ground" data-stack={stack}>
      {!shown&&!error&&<p>Opening design…</p>}
      {shown&&!frames.length&&<p>This design has no frames yet.</p>}
      {frames.map(f=><Drawing key={f.src} frame={f} zoom={zoom} selected={chosen?point:undefined}
        pick={(p,edit)=>pick(f,p,edit)} busy={busy} save={(p,seen,text)=>write({
          op:"text",slug:name,base:shown!.version,frame:f.name,path:p.path,tags:p.tags,seen,text
        })}/>)}
    </div>
  </div>;
}
