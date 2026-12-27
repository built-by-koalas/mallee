import {Mark,owner} from "../TabRow.tsx";
import type {InboxWaiting,PaneTab,SideRow} from "../wire.ts";

export function Waiting({list,error,rows,open,up,missing}:{list:InboxWaiting[]|undefined;error:string;rows:SideRow[];open:(tab:PaneTab)=>void;up:boolean;missing:string[]}){
  return <div class="around-sheet">
    <h2>Waiting on you {list&&list.length>0&&<small>{list.length}</small>}</h2>
    {!up && <p role="status">Disconnected. Reconnect to check for current questions.</p>}
    {up && missing.length > 0 && <p role="status">Questions could not be checked on {missing.join(", ")}. See Machines for the connection status.</p>}
    {error?<p role="alert">{error}</p>:!list?up&&<p role="status">Loading questions…</p>:!list.length?
      up&&<div class="around-empty"><strong>{missing.length ? "No questions from connected machines" : "Nothing waits on you"}</strong><p>Questions from your agents show up here.</p></div>:
      list.map(q=>{
        const thread=q.thread?{kind:"thread" as const,...q.thread}:undefined;
        const row=owner(thread,rows);
        const where=[q.from,q.checkout.startsWith("app:")?"":q.checkout,row?.name].filter(Boolean).join(" · ");
        const tab:PaneTab|undefined=q.run&&q.step?{kind:"step",run:q.run,step:q.step,kept:false}:thread;
        return <button key={q.id} class="around-row" disabled={!tab||!up} onClick={()=>tab&&open(tab)}>
          <Mark state="asks"/><span><strong>{q.title}</strong><small title={where}>{where}</small></span>
          {q.asked_at>0&&<time>{new Date(q.asked_at*1000).toLocaleTimeString([],{hour:"2-digit",minute:"2-digit",hour12:false})}</time>}
        </button>;
      })}
  </div>
}
