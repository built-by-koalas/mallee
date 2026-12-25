import { useEffect, useRef, useState } from "preact/hooks";
import { terminals, type Link } from "./link.ts";
import type { Calls, TerminalTab, ThreadId } from "./wire.ts";
import "@xterm/xterm/css/xterm.css";
import "./shell.css";

type Props = { thread: ThreadId; cwd: string; ask: Link["ask"] };

export function Shell({thread, cwd, ask}: Props) {
  const [tabs, list] = useState<TerminalTab[]>([]);
  const [tab, select] = useState("");
  const [busy, wait] = useState(false);
  const [ending, confirm] = useState("");
  const generation = useRef(0);
  const [visible, show] = useState(false);
  const [large, expand] = useState(false);
  const [status, note] = useState("");
  const [attempt, reconnect] = useState(0);
  const trigger = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.code !== "Backquote" || !e.ctrlKey || e.altKey || e.shiftKey || e.metaKey || e.isComposing || document.querySelector("dialog[open]")) return;
      e.preventDefault();
      e.stopPropagation();
      if (!e.repeat) trigger.current?.click();
    };
    addEventListener("keydown", key, true);
    return () => removeEventListener("keydown", key, true);
  }, []);
  const change = async (op: "list" | "create" | "end", open = false) => {
    const ticket = ++generation.current;
    const key = crypto.randomUUID();
    if (op !== "list" || open) wait(true);
    const result = op === "list" ? await ask("terminals", {thread, op}) :
      await ask("terminal_tab", op === "create" ? {thread, op} : {thread, op, tab}, key);
    if (ticket !== generation.current) return;
    wait(false);
    if ("error" in result) { note(result.error); return; }
    const next = result.result;
    list(next);
    if (open && !next.length && op === "list") return change("create", true);
    if (open) {
      const current = op === "create" ? key : next.find(t => t.id === tab)?.id ?? next.at(-1)?.id ?? "";
      select(current);
      confirm("");
      note("");
      show(!!current);
    } else if (!next.length || (tab && !next.some(t => t.id === tab))) {
      // A different client can end this shell. Never redirect typing to another one.
      select("");
      confirm("");
      note(next.length ? "Shell ended. Select a terminal to continue." : "");
      if (!next.length) show(false);
    }
  };
  useEffect(() => {
    if (busy) return;
    if (!visible) { void change("list"); return; }
    const timer = setInterval(() => { if (!document.hidden) void change("list"); }, 4000);
    return () => clearInterval(timer);
  }, [visible, tab, busy]);
  const {host,active} = useShell(thread,tab,ask,visible,attempt,note,()=>void change("list"));
  const toggle = () => {
    confirm("");
    if (visible) show(false);
    else void change("list", true);
  };
  return <section class="shell" aria-label="Local terminal" data-large={large}>
    <div class="shell-bar">
      <button ref={trigger} disabled={busy} title="Toggle terminal (Ctrl + backtick)" aria-label="Terminal" aria-expanded={visible} onClick={toggle}>
        <span aria-hidden="true">❯_ </span>Terminal{!visible && tabs.length > 0 && " · " + tabs.length}
      </button>
      <span title={cwd} dir="ltr">{cwd}</span>
      {visible && tab && <button onClick={() => { expand(!large); active.current?.term.focus(); }}>{large ? "Restore" : "Expand"}</button>}
    </div>
    {visible && <div class="shell-tabs">
      <div role="group" aria-label="Terminal tabs">
        {tabs.map(t => <button key={t.id} disabled={busy} aria-pressed={tab === t.id}
          onClick={() => {
            ++generation.current;
            confirm(""); note(""); select(t.id);
            if (t.id === tab && status) reconnect(attempt + 1);
            else if (t.id === tab) active.current?.term.focus();
          }}>
          {t.n} · {t.machine&&t.machine+" · "}{t.title || "Shell"}
        </button>)}
      </div>
      <button disabled={busy} aria-label="New terminal" title="New terminal" onClick={() => void change("create", true)}>+</button>
      {tab && (ending === tab ? <>
        <button disabled={busy} class="shell-end" onClick={() => void change("end")}>End shell</button>
        <button onClick={() => confirm("")}>Cancel</button>
      </> : <button aria-label="End terminal" title="End active terminal and its work" onClick={() => confirm(tab)}>×</button>)}
    </div>}
    {status && <p role="status">{status}</p>}
    <div ref={host} hidden={!visible || !tab} class="shell-screen" onKeyDown={e => e.stopPropagation()} />
  </section>;
}

// Both layouts attach to the named session. Leaving the page only detaches this observer.
function useShell(thread:ThreadId,tab:string,ask:Link["ask"],visible:boolean,attempt:number,note:(message:string)=>void,onEnd:()=>void,second=false){
  const ended=useRef(onEnd);
  ended.current=onEnd;
  const host = useRef<HTMLDivElement>(null);
  const drained = useRef(Promise.resolve());
  const active = useRef<ReturnType<typeof import("./pty.ts").attach> | undefined>(undefined);
  useEffect(() => {
    if (!tab || !visible) return;
    host.current?.parentElement?.querySelector('[aria-pressed="true"]')?.scrollIntoView({block:"nearest", inline:"nearest"});
    const id = crypto.randomUUID();
    let detach: (() => Promise<void>) | undefined;
    let gone = false, seq = 0;
    const target = {thread, id};
    const start = async () => {
      const {attach} = await import("./pty.ts");
      await drained.current;
      if (gone || !host.current) return;
      const {term} = active.current = attach(host.current);
      terminals.set(id, data => {
        if (data) term.write(Uint8Array.from(atob(data), c => c.charCodeAt(0)));
        else {
          term.options.disableStdin = true;
          note("Terminal detached");
          ended.current();
        }
      });
      let queue = ask("terminal", {...target, tab, op:"start",...(second && {second:true}), cols:term.cols, rows:term.rows}, id);
      const check = (reply: Awaited<typeof queue>) => {
        if (!gone && "error" in reply) { term.options.disableStdin = true; note(reply.error); }
      };
      void queue.then(check);
      const send = (params: Calls["terminal_io"]["params"]) => {
        if (gone) return;
        queue = queue.then(last => "error" in last ? last : ask("terminal_io", params));
        void queue.then(check);
      };
      term.onData(data => send({...target, op:"write", seq:seq++, data}));
      term.onResize(size => send({...target, op:"resize", seq:seq++, ...size}));
      // Deliver already typed keys before detaching or starting another client.
      detach = async () => {
        await queue;
        await ask("terminal_io", {...target, op:"close"});
      };
    };
    void start().catch(() => { if (!gone) note("Couldn’t open the terminal."); });
    return () => {
      gone = true;
      terminals.delete(id);
      active.current?.dispose();
      active.current = undefined;
      if (detach) drained.current = detach();
    };
  }, [thread, tab, visible, attempt, ask, second]);
  return {host,active};
}

export function TerminalPane({checkout,tab,sockets,details,back,restart}:{
  checkout:string;tab:string;sockets:Link["shells"];details:TerminalTab|undefined;back:()=>void;restart:()=>void;
}){
  const host=useRef<HTMLDivElement>(null);
  const [message,note]=useState("Connecting…");
  const [attempt,retry]=useState(0);
  const ended=details?.ended!=null;
  const again=useRef(restart);
  again.current=restart;
  const stopped=useRef(false);
  stopped.current=ended&&!!details?.ours;
  useEffect(()=>{
    const element=host.current;
    if(!element||!sockets)return;
    let gone=false;
    let dispose:(()=>void)|undefined;
    void import("./pty.ts").then(async ({attach})=>{
      await document.fonts.load('13px "Plex Mono"');
      if(gone)return;
      const view=attach(element,true);
      let off:(()=>void)|undefined;
      const visibility=new IntersectionObserver(([entry])=>{
        if(gone)return;
        if(entry?.isIntersecting){
          off??=sockets.watch(checkout,tab,view.term,note);
        }else if(off){
          off();
          off=undefined;
          note("Connecting…");
        }
      });
      visibility.observe(element);
      const enter=(e:KeyboardEvent)=>{
        if(stopped.current&&e.key==="Enter"){
          e.preventDefault();e.stopImmediatePropagation();
          if(!e.repeat)again.current();
        }
      };
      element.addEventListener("keydown",enter,true);
      dispose=()=>{
        element.removeEventListener("keydown",enter,true);
        visibility.disconnect();off?.();view.dispose();
      };
    }).catch(()=>{if(!gone)note("Couldn’t open the terminal.")});
    return ()=>{gone=true;dispose?.()};
  },[sockets,checkout,tab,attempt]);
  const folder=details?.machine||details?.cwd||checkout;
  return <>
    {message&&<div class="term-message" role="status">{message}
      {message!=="Connecting…"&&message!=="Not connected. Trying again…"&&<button onClick={()=>retry(n=>n+1)}>Reconnect</button>}
    </div>}
    <div key="screen" ref={host} class="shell-screen" data-ready={!message} aria-label="Terminal" onKeyDown={e=>e.stopPropagation()}/>
    {ended&&<div class="term-message" role="status">{details.title||"Terminal"} ended{details.ended?": "+details.ended:""}.
      {details.ours&&<button onClick={restart}>Run again</button>}
    </div>}
    <div class="term-footer"><span title={folder}>{folder}</span><button onClick={back}>⌃Q H to the agent</button></div>
  </>;
}
