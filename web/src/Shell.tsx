import { useEffect, useRef, useState } from "preact/hooks";
import { terminals, type Link } from "./link.ts";
import type { Calls, ThreadId } from "./wire.ts";
import "@xterm/xterm/css/xterm.css";
import "./shell.css";

type Props = { thread: ThreadId; cwd: string; ask: Link["ask"] };

export function Shell({thread, cwd, ask}: Props) {
  const [id, set] = useState("");
  const [visible, show] = useState(false);
  const [large, expand] = useState(false);
  const [status, note] = useState("");
  const trigger = useRef<HTMLButtonElement>(null);
  const host = useRef<HTMLDivElement>(null);
  const active = useRef<ReturnType<typeof import("./pty.ts").attach> | undefined>(undefined);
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
  useEffect(() => {
    if (!id) return;
    let gone = false, seq = 0;
    const target = {thread, id};
    const start = async () => {
      const {attach} = await import("./pty.ts");
      if (gone || !host.current) return;
      const {term} = active.current = attach(host.current);
      terminals.set(id, data => {
        if (data) term.write(Uint8Array.from(atob(data), c => c.charCodeAt(0)));
        else {
          term.options.disableStdin = true;
          note("Shell exited");
          void ask("terminal_io", {...target, op:"close"});
        }
      });
      let queue = ask("terminal", {...target, op:"start", cols:term.cols, rows:term.rows}, id);
      const check = (reply: Awaited<typeof queue>) => {
        if (!gone && "error" in reply) { term.options.disableStdin = true; note(reply.error); }
      };
      void queue.then(check);
      const send = (params: Calls["terminal_io"]["params"]) => {
        queue = queue.then(last => gone || "error" in last ? last : ask("terminal_io", params));
        void queue.then(check);
      };
      term.onData(data => send({...target, op:"write", seq:seq++, data}));
      term.onResize(size => send({...target, op:"resize", seq:seq++, ...size}));
      await queue;
      if (gone) void ask("terminal_io", {...target, op:"close"});
    };
    void start().catch(() => { if (!gone) note("Couldn’t open the terminal."); });
    return () => {
      gone = true;
      terminals.delete(id);
      active.current?.dispose();
      active.current = undefined;
      void ask("terminal_io", {...target, op:"close"});
    };
  }, [thread, id, ask]);
  const toggle = () => {
    if (!id || status) { note(""); set(crypto.randomUUID()); show(true); }
    else { show(!visible); if (!visible) requestAnimationFrame(() => active.current?.term.focus()); }
  };
  return <section class="shell" aria-label="Local terminal" data-large={large}>
    <div class="shell-bar">
      <button ref={trigger} title="Toggle terminal (Ctrl + backtick)" aria-expanded={visible} onClick={toggle}><span aria-hidden="true">❯_ </span>{status ? "Restart terminal" : "Terminal"}</button>
      <span title={cwd} dir="ltr">{cwd}</span>
      {visible && <button onClick={() => { expand(!large); active.current?.term.focus(); }}>{large ? "Restore" : "Expand"}</button>}
      {id && <button onClick={() => { set(""); show(false); note(""); trigger.current?.focus(); }} aria-label="End terminal" title="End terminal">×</button>}
    </div>
    {status && <p role="status">{status}</p>}
    <div ref={host} hidden={!visible} class="shell-screen" onKeyDown={e => e.stopPropagation()} />
  </section>;
}
