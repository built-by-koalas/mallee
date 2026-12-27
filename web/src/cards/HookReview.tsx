import {useEffect, useRef, useState} from "preact/hooks";
import {Over} from "../find/Over.tsx";
import type {Link} from "../link.ts";
import type {CodexHook, CodexHookScope} from "../wire.ts";

const pending = (hook:CodexHook) => hook.enabled && !hook.isManaged && ["untrusted","modified"].includes(hook.trustStatus);

export function HookReview({ask,scope,close,start}:{ask:Link["ask"];scope:CodexHookScope;close:()=>void;start:()=>void}){
  const [hooks, show]=useState<CodexHook[]>();
  const [error, fail]=useState("");
  const [retry, again]=useState(0);
  const [approving, busy]=useState("");
  const active=useRef(true);
  const finish=useRef(start);
  finish.current=start;
  useEffect(()=>{
    active.current=true;
    fail("");
    show(undefined);
    const first=retry===0;
    void ask("codex_hooks",scope).then(reply=>{
      if(!active.current)return;
      if("error" in reply){fail(reply.error);return}
      if(first&&!reply.result.some(pending)){finish.current();return}
      show(reply.result);
    });
    return ()=>{active.current=false};
  },[retry]);
  async function approve(hook:CodexHook){
    if(approving)return;
    busy(hook.key);
    fail("");
    const reply=await ask("codex_hook_approve",{...scope,hook:{key:hook.key,currentHash:hook.currentHash}},crypto.randomUUID());
    if(!active.current)return;
    busy("");
    if("error" in reply){fail(reply.error);return}
    show(reply.result);
  }
  const left=hooks?.some(pending);
  return <Over class="hook-review" label="Review Codex hooks" onClose={()=>{if(!approving)close()}}>
    <header><h2>Review Codex hooks</h2><button class="b" disabled={!!approving} onClick={close}>Cancel</button></header>
    <p>Approved hooks can run outside the sandbox. Approval applies to the exact definition shown here.</p>
    {left&&<p>You can leave changed hooks unapproved. Start with them skipped, or cancel to keep your draft.</p>}
    {!hooks&&!error&&<p role="status">Reading hooks…</p>}
    {error&&<p role="alert">{error} <button class="b" onClick={()=>again(n=>n+1)}>Reload hooks</button></p>}
    {hooks?.map(hook=><section key={hook.key} aria-label={hook.eventName}>
      <h3>{hook.eventName} <small>{hook.isManaged?"Managed":!hook.enabled?"Disabled":hook.trustStatus}</small></h3>
      <p><code>{hook.sourcePath}</code></p>
      {hook.command&&<pre>{hook.command}</pre>}
      <p>{hook.matcher&&<>Matches <code>{hook.matcher}</code> · </>}{hook.timeoutSec}s timeout{hook.async&&" · Runs asynchronously"}</p>
      {hook.statusMessage&&<p>Status message {hook.statusMessage}</p>}
      {typeof hook.additionalContextLimit==="number"&&<p>Additional context limit {hook.additionalContextLimit}</p>}
      {pending(hook)&&(hook.handlerType==="command"&&hook.command
        ? <button class="b" disabled={!!approving||!!error} onClick={()=>void approve(hook)}>{approving===hook.key?"Approving…":"Approve this hook"}</button>
        : <p>Review this hook in Codex to approve it.</p>)}
    </section>)}
    {(hooks||error)&&<footer><button class="b pri" disabled={!!approving} onClick={start}>
      {left||error?"Start with untrusted hooks skipped":"Start Codex"}
    </button></footer>}
  </Over>;
}
