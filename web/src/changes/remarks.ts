import { useEffect, useRef, useState } from "preact/hooks";
import type { Link } from "../link.ts";
import type { Remark, RemarkAction, ThreadKey } from "../wire.ts";

export const drafts = new Map<string,string>();
const empty:Remark[]=[];
const changed = new EventTarget();
const idOf = (t:ThreadKey) => JSON.stringify([t.cwd,t.agent,t.id]);
export const refreshRemarks = (thread:ThreadKey) => changed.dispatchEvent(new Event(idOf(thread)));

export function useRemarks(ask:Link["ask"], thread:ThreadKey|undefined, up:boolean) {
  const id = thread && idOf(thread);
  const [state,set] = useState<{id:string;items:Remark[]}>();
  const [error,fail] = useState("");
  const version = useRef(0);
  useEffect(()=>{
    fail("");
    if(!id || !thread || !up)return;
    let timer:number;
    const read = async () => {
      clearTimeout(timer);
      const n=++version.current;
      const reply=await ask("remarks",{thread});
      if(n!==version.current)return;
      if("result" in reply) {
        fail("");
        set(old=>old?.id===id && JSON.stringify(old.items)===JSON.stringify(reply.result)?old:{id,items:reply.result});
      } else fail(reply.error);
      timer=window.setTimeout(read,4000);
    };
    changed.addEventListener(id,read);
    void read();
    return ()=>{version.current++; clearTimeout(timer); changed.removeEventListener(id,read)};
  },[ask,id,up]);
  async function change(action:RemarkAction) {
    if(!thread || !up)return false;
    const reply=await ask("remark",{thread,action});
    if("error" in reply){fail(reply.error);return false}
    fail("");
    set({id:idOf(thread),items:reply.result});
    refreshRemarks(thread);
    return true;
  }
  return {items:state && state.id===id?state.items:empty,change,error};
}
