import {disconnected} from "./words.ts";
import { Documents } from "./docs/Documents.tsx";
import { EditorContext } from "./Focus.tsx";
import type { ComponentChildren, ComponentProps } from "preact";
import { useContext, useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { Added, Attach, pasted, useDrop } from "./Added.tsx";
import { ANSWER_FIRST, filesGo, mayWrite, type Desk } from "./desk.ts";
import type { Link } from "./link.ts";
import { Going } from "./Go.tsx";
import { Icon, Logo } from "./Marks.tsx";
import { askHint, modeOf } from "./modes.ts";
import { ModeButton, ModeMenu, useModes } from "./Modes.tsx";
import { At, Slash } from "./Slash.tsx";
import { Chosen, Panel, type Switcher } from "./switch/Panel.tsx";
import { useSwitcher, type Around } from "./switch/switcher.ts";
import { StopBar } from "./stop/Stop.tsx";
import { mac } from "./talk/Mode.tsx";
import { Tip } from "./ui/Tip.tsx";
import { useStands } from "./switch/stands.ts";
import { Two } from "./switch/Two.tsx";
import { useRemarks } from "./changes/remarks.ts";
import { storyKey, whyWaits, type Open } from "./world.ts";

export const NEW_LINE = ["New line", mac ? "⇧↵" : "Shift+↵"] as const;

/** Where words are written: as high as they are. Enter is what `enter` makes of it, and Shift+Enter a new line. */
export function Field(props: { text: string; label: string; hint: string; rows?: number; still?: boolean; focus?: boolean; onType: (text: string) => void; onEnter: (alt: boolean) => void }) {
  const field = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const e = field.current;
    const around = e?.parentElement;
    if (!e || !around) return;
    const fit=()=>{
      if(!around.offsetWidth)return;
      // What is around it keeps its height meanwhile: the thread above would be taller for that moment, and be scrolled.
      around.style.height = `${around.offsetHeight}px`;
      e.style.height = "auto";
      e.style.height = `${e.scrollHeight}px`;
      around.style.height = "";
    };
    fit();
    // A task can fill a draft while its conversation is hidden in the narrow layout.
    if(!around.closest("[data-new-layout]"))return;
    let width=around.offsetWidth;
    const resize=new ResizeObserver(()=>{
      if(around.offsetWidth===width)return;
      width=around.offsetWidth;
      fit();
    });
    resize.observe(around);
    return ()=>resize.disconnect();
  }, [props.text]);
  useLayoutEffect(() => {
    if (props.focus) field.current?.focus();
  }, []);
  return (
    <textarea
      ref={field}
      rows={props.rows ?? 1}
      value={props.text}
      readOnly={props.still}
      aria-label={props.label}
      placeholder={props.hint}
      onInput={(e) => props.onType(e.currentTarget.value)}
      onKeyDown={(e) => {
        // While a word is put together from several keys Enter only ends it (Safari says so by 229 alone), and a finger's keyboard has no Shift+Enter.
        if (e.key !== "Enter" || e.shiftKey || e.isComposing || e.keyCode === 229 || matchMedia("(pointer: coarse)").matches) return;
        e.preventDefault();
        // (held: it was pressed for what stood here before, or in the panel, and is no new line either)
        if (!e.repeat) props.onEnter(e.altKey);
      }}
    />
  );
}

/** Stop and Send take each other's place: a press meant for the one must not land on the other that has just come. */
function Fresh({ onPress, since, ...of }: { onPress: () => void; /** when they last did */ since: number } & Omit<ComponentProps<"button">, "onClick">) {
  return <button {...of} onClick={() => performance.now() - since > 500 && onPress()} />;
}

const TAKING = "Taking it back. It may still be sent until Mallee answers.";
const OFF = "Not taken back: not connected. It may still be sent.";

export function Composer({ usage, open, desk, ask, up, name, failed, switcher: made, ...around }: { usage?:{name:string;used_percent:number}|null|undefined; open: Open; desk: Desk; ask: Link["ask"]; up: boolean; name: string; /** its last turn failed */ failed: boolean; switcher?: Switcher | undefined } & Omit<Around, "go">) {
  // Read at each draw: this part can draw itself before the page does, and older words would take the place of those just typed.
  const box = desk.box(open.thread);
  const go = useContext(Going);
  const real = useSwitcher(open, box, desk, ask, { ...around, go });
  const switcher = made ?? real;
  const { state, thread } = open;
  const works = state?.busy === true;
  const remoteOwner = thread.startsWith("@") && state?.target ? state.machine : undefined;
  const turned = useRef({ works, at: -Infinity });
  if (turned.current.works !== works) turned.current = { works, at: performance.now() };
  // A second click of the one that sent must not stop what it began: Stop looks at that press alone, for it is wanted at once.
  // Where the work that press began comes late, Stop appears under the pointer long after it: then from when it came.
  const sent = useRef(-Infinity);
  const began = turned.current.at - sent.current;
  const fresh = began >= 0 && began < 10_000 ? turned.current.at : sent.current;
  // The button that had the keyboard is gone, or can't be pressed any more: it goes on in the box. A finger's keyboard
  // would only cover the page.
  const dock = useRef<HTMLDivElement>(null);
  const owns = (e: KeyboardEvent) => {
    const pane=dock.current?.closest(".frame-pane");
    return !pane || (e.target===document.body ? pane.matches("[data-current=true]") : e.target instanceof Node && pane.contains(e.target));
  };
  const had = useRef<Element | undefined>(undefined);
  useEffect(() => {
    // (pressed elsewhere, also on nothing that takes the focus: the person has gone on)
    const aside = (e: PointerEvent): void => {
      if (e.target instanceof Node && !dock.current?.contains(e.target)) had.current = undefined;
    };
    addEventListener("pointerdown", aside);
    return () => removeEventListener("pointerdown", aside);
  }, []);
  useLayoutEffect(() => {
    const e = had.current;
    if (!e || (e.isConnected && !e.matches(":disabled"))) return;
    had.current = undefined;
    const now = document.activeElement;
    if ((now === document.body || now === e) && !matchMedia("(pointer: coarse)").matches) dock.current?.querySelector("textarea")?.focus();
  });
  const [switches, setSwitches] = useState(false);
  // Another agent was chosen for this message: it gets it, and nothing of it goes to the one that runs.
  const other = switcher?.above?.at === "message" && switcher.above.to.agent !== switcher.now.runs.agent ? switcher.above.to.agent : undefined;
  const told = other ?? name;
  const can = switcher !== undefined;
  // (with the draw: the button is there to see, and a press in that first frame must not be lost)
  useLayoutEffect(() => {
    if (!can) return;
    // The same in the terminal, also on a Mac. Print stays in the browser's menu.
    const key = (e: KeyboardEvent): void => {
      if (!owns(e) || e.key.toLowerCase() !== "p" || !e.ctrlKey || e.metaKey || e.altKey || e.shiftKey || document.querySelector("dialog[open]")) return;
      e.preventDefault();
      if (!e.repeat) setSwitches((was) => !was);
    };
    addEventListener("keydown", key);
    return () => removeEventListener("keydown", key);
  }, [can]);
  // Esc twice within a second stops, as in the terminal's claude: the same as the Stop button, and only while it can be
  // pressed. An Esc that closed something isn't one of the two, nor one from the list or a dialog.
  const stops = up && !remoteOwner && works && !state?.stopping && !box.stops && !!state?.target;
  const escaped = useRef(-Infinity);
  // (the newest, as the button has it: the listener stays from the draw where the work began, and `desk.stop` reads its
  // target and what is on its way)
  const newest = useRef(open);
  newest.current = open;
  useLayoutEffect(() => {
    if (!stops) return;
    escaped.current = -Infinity;
    const key = (e: KeyboardEvent): void => {
      if (e.key !== "Escape" || e.repeat || e.isComposing) return;
      const here = owns(e) && (e.target === document.body || (e.target instanceof Element && e.target.closest(".dock, .log") !== null));
      const now = performance.now();
      const twice = here && !e.defaultPrevented && !document.querySelector("dialog[open]") && now - escaped.current < 1000;
      escaped.current = !here || e.defaultPrevented ? -Infinity : twice ? -Infinity : now;
      if (twice) void desk.stop(newest.current);
    };
    addEventListener("keydown", key);
    return () => removeEventListener("keydown", key);
  }, [stops, thread]);
  // Another agent took these words, and goes on in a thread of its own. (Not for who comes back here later.)
  useLayoutEffect(()=>{
    if(!desk.newLayout)return;
    const field=dock.current?.querySelector("textarea");
    if(!field)return;
    const caret=carets.get(desk)?.get(thread);
    if(caret)field.setSelectionRange(...caret);
    return ()=>{
      const saved=carets.get(desk)??new Map<string,[number,number]>();
      saved.set(thread,[field.selectionStart,field.selectionEnd]);
      carets.set(desk,saved);
    };
  },[thread,desk]);
  const moved = useRef(box.moved);
  useEffect(() => {
    if (box.moved === moved.current) return;
    moved.current = box.moved;
    if (box.moved !== undefined) go({ at: "thread", thread: box.moved });
  }, [box.moved]);
  const waiting=useRemarks(ask,desk.newLayout&&!state?.folder_gone?storyKey(open):undefined,up);
  const remarks=waiting.items.map(r=>r.id);
  const typed = remarks.length>0 || box.text.trim() !== "" || (box.files?.length ?? 0) > 0 || box.waits !== undefined;
  const adds = state?.adds;
  const take = (files: File[]): void => desk.came(open, up, files);
  // (this box is one thread's: what came too early goes to it and to no other)
  const goes = filesGo(open, up);
  useEffect(() => desk.freed(open, up), [thread, goes, box.waits]);
  useDrop(take,dock);
  useEffect(() => { if (!state?.asks) desk.unsay(thread, ANSWER_FIRST); }, [thread, state?.asks]);
  const stands = useStands(open, ask, desk);
  const { two } = stands;
  const above = switcher?.above ?? stands.above;
  // (nothing is said to an agent that is being replaced)
  const going = above?.at === "going";
  const back = switcher?.above ? switcher.onBack : stands.onBack;
  // (another agent takes over at rest alone, and what waits is for the one before)
  const holds = other === undefined ? undefined : works ? `Kept here until ${name} is done. Then send it to ${other}.` : box.queue.length > 0 ? `Send or take back first what waits for ${name}.` : undefined;
  const may = up && (!remoteOwner || (!box.files?.length && !box.chosen)) && mayWrite(open) && !two && !going && !box.forks && !box.adding && !box.waits && holds === undefined;
  const docs=useContext(Documents);
  const selection=docs?.selected;
  const about=useContext(EditorContext)??selection?.about;
  useLayoutEffect(()=>{
    if(!docs?.thread||thread!==docs.thread.agent+":"+docs.thread.id||storyKey(open)?.cwd!==docs.checkout)return;
    const build=(name:string,version:number)=>{
      if(!may||state?.busy||state?.asks)return "Wait until the agent is ready.";
      const draft=desk.box(thread);
      if(draft.text||draft.files?.length||draft.chosen||remarks.length)return "Send or set aside your message first.";
      desk.type(thread,"Build it");
      return desk.send(open,{kind:"design",name,version,mark:""})?"":"Check the message box before sending.";
    };
    docs.builder.current=build;
    return ()=>{if(docs.builder.current===build)docs.builder.current=undefined};
  });
  const send = (): void => void (may && desk.send(open,about,remarks));
  const wait = (): void => void (up && !remoteOwner && works && !two && !box.forks && other === undefined && state.target && desk.wait(open,remarks));
  const hint =
    two ? "Choose first which agent stays" :
    state?.asks ? "Answer the question first"
    : state?.sign_in ? `Sign in to ${name} first`
    : works && other === undefined ? `Tell ${name} more…`
    : state?.held && other === undefined ? `Write to ${told}. Only ${told} goes on.`
    : name === "koala" ? "Ask koala…"
    : desk.newLayout ? `Message ${told}, or type / to run an app` : `Message ${told}…`;
  const says =
    !up ? desk.newLayout?undefined:"Not connected. Your words are kept."
    : remoteOwner && (box.files?.length || box.chosen) ? `Send plain text here. Use Mallee on ${remoteOwner} for files or model changes.`
    : !typed ? undefined
    : two ? "Kept here until you’ve chosen which agent stays."
    : going ? "Kept here until it has switched."
    : box.forks ? "Kept here until the helper has started."
    : state?.asks ? "Kept here until you’ve answered."
    // (the keys stand in the buttons' tooltips)
    : holds;
  const mode = state && modeOf(state.agent, state.mode);
  const moding = useModes(open, ask, up);
  const next = box.queue[0];
  const takes = (id: string): boolean => box.takes.some((t) => t.id === id && !t.off);
  const off = (id: string): boolean => box.takes.some((t) => t.id === id && t.off);
  return (
    <div
      class="dock"
      data-asks={state?.asks ? "" : undefined}
      ref={dock}
      onFocusIn={(e) => { had.current = e.target instanceof Element ? e.target : undefined; }}
      onFocusOut={({ relatedTarget }) => {
        // (left for somewhere else, not taken away)
        if (relatedTarget instanceof Node && !dock.current?.contains(relatedTarget)) had.current = undefined;
      }}
    >
      {selection&&<div class="with-remarks doc-about">
        <span>About {selection.label}</span>
        {selection.edit&&<button onClick={selection.edit}>Edit text</button>}
        <button onClick={()=>docs?.select()}>Remove</button>
      </div>}
      {waiting.error&&<p class="note bad" role="alert">{waiting.error}</p>}
      {waiting.items[0]&&<div class="with-remarks">
        <span>With {remarks.length} {remarks.length===1?"comment":"comments"}</span>
        <button onClick={()=>go({at:"changes",thread})}>Show</button>
        <button onClick={()=>void waiting.change({op:"clear"})}>Remove</button>
      </div>}
      {!up&&desk.newLayout&&<p class="note" role="status">{disconnected}</p>}
      {box.error !== undefined && <p class="note bad" role="alert">{box.error}</p>}
      {moding?.note !== undefined && <p class="note bad" role="alert">{moding.note}</p>}
      <div role="status">
        {box.takes.some((t) => !t.off) && <span class="hidden"><span class="late">{TAKING}</span></span>}
        {box.takes.some((t) => t.off) && <span class="hidden">{OFF}</span>}
        {box.told !== undefined && <p class="note told">{box.told} <button class="tic" aria-label="Close this" title="Close this" onClick={() => desk.seen(thread)}><Icon of="close" /></button></p>}
      </div>
      <div role="status">{state?.limit !== undefined && !works && <p class={state.limit.over ? "note" : "note bad"}>{state.limit.says.charAt(0).toUpperCase() + state.limit.says.slice(1)}
        {desk.newLayout && !state.limit.over && switcher && !two && !state.asks &&
          <button type="button" class="b" disabled={!up} aria-haspopup="dialog" onClick={()=>setSwitches(true)}>Go on with another agent</button>}
      </p>}</div>
      {box.queue.length > 0 && (
        <ul class="queue" aria-label="Waiting to be sent">
          {box.queue.map((w) => (
            <li key={w.id}>
              <Icon of="stack" />
              <span class="cut" title={w.text}>{w.text}</span>
              <Added files={w.files} label="Goes with it" />
              {takes(w.id) ? <span class="why late">{w.held === undefined ? TAKING : `Taking it back. ${w.held}`}</span> : off(w.id) && w.held === undefined ? <span class="why">{OFF}</span> : <span class={w.held === undefined ? "why" : "why bad"}>{w.held ?? (works ? `Goes out when ${name} is done, while this window has the thread open` : w === next ? whyWaits(open, failed, box.holds) : "Waits for the one before")}</span>}
              {w === next && w.held === undefined && !works && !takes(w.id) && <button class="b" disabled={!may || !state?.target} onClick={() => void desk.next(open)}>Send now</button>}
              <button class="tic" aria-label="Take it back into the message box" title="Take it back" disabled={takes(w.id)} onClick={() => void desk.takeBack(thread, w.id)}><Icon of="close" /></button>
            </li>
          ))}
        </ul>
      )}
      {state?.held && <StopBar held={state.held} waits={box.queue.length} />}
      {two && <Two key={two.cut.id} {...two} agents={switcher?.agents ?? []} stopping={box.stops === true} />}
      {above && <Chosen {...above} works={works} from={switcher?.now.runs.agent ?? state?.agent ?? name} models={switcher?.agents.find((a) => a.name === above.to.agent)?.models ?? []} onBack={back} />}
      <div class="box" onPaste={(e) => { const files = pasted(e.clipboardData); if (files.length === 0) return; e.preventDefault(); take(files); }}>
        <Added files={box.files} onRemove={(id) => void desk.unadd(thread, id)} />
        <Added files={box.waits} label="Waiting to be added" onRemove={(id) => void desk.unhold(thread, id)} />
        {switcher && switches && <Panel {...closing({ ...switcher, ...(above && { above }), ...(back && { onBack: back }) }, () => setSwitches(false))} />}
        {moding?.shown && other === undefined && <ModeMenu {...moding} />}
        {box.text.startsWith("/") && state && !moding?.shown && <Slash thread={thread} agent={other ?? state.agent} typed={box.text} ask={ask} onPick={(text) => { desk.type(thread, text); dock.current?.querySelector("textarea")?.focus(); }} />}
        {box.text.includes("@") && state && !moding?.shown && <At thread={thread} box={box.text} ask={ask} onPick={(text) => { desk.type(thread, text); dock.current?.querySelector("textarea")?.focus(); }} />}
        <span class="line-sign" aria-hidden="true"><Icon of="right" /></span>
        <Field text={box.text} label={`Message to ${told}`} hint={hint} onType={(text) => desk.type(thread, text)} onEnter={(alt) => (works && alt ? wait() : send())} />
        <div class="under">
          {/* no button: pictures are pasted or dropped, and a phone's "…" presses this */}
          {adds === true && !desk.newLayout && <input id="add-photo" type="file" accept="image/*" multiple class="hidden" tabIndex={-1} aria-hidden="true" disabled={!up || !mayWrite(open)} aria-label="Add a picture or a file, at most 20 MB" onChange={(e) => { take([...(e.currentTarget.files ?? [])]); e.currentTarget.value = ""; }} />}
          {box.adding && <span class="count" role="status">Adding…</span>}
          {switcher
            ? <button type="button" class="runs" data-switch aria-haspopup="dialog" aria-expanded={switches} title="Switch (Ctrl+P)" onClick={() => setSwitches(!switches)}><Logo agent={switcher.now.runs.agent} /> <span class="cut">{[switcher.now.runs.agent, switcher.now.runs.model, switcher.now.runs.effort].filter(Boolean).join(" · ")}</span><Icon of="updown" /></button>
            : state && <Runs agent={state.agent} model={state.model} />}
          {usage&&usage.used_percent>=80&&<span class="wait">· {Math.round(usage.used_percent)}% of {usage.name}</span>}
          {moding && other === undefined && <ModeButton {...moding} />}
          {mode && !moding && other === undefined && <span class={mode.free === undefined ? "mode" : "mode free"} title={mode.free ?? askHint(state.agent, state.may)}>{mode.name}<span class="hidden">{mode.free ?? askHint(state.agent, state.may)}</span></span>}
          <span class="hint" role={up ? undefined : "status"}>{says}</span>
          {desk.newLayout && adds === true && <Attach off={!up||!mayWrite(open)} onAdd={take}/>}
          {works && typed && other === undefined && <Tip words={box.waits || box.adding ? "Waiting for a file" : "Send when done"} keys={box.waits || box.adding ? undefined : mac ? "⌥↵" : "Alt+↵"}><button class="b" disabled={!up || !!remoteOwner || !state.target || two !== undefined || box.waits !== undefined || !!box.adding} onClick={wait}>Send when done</button></Tip>}
          {works && typed && other === undefined && <Tip words="Send now" keys="↵" also={NEW_LINE}><button class="b pri" disabled={!may} onClick={() => { sent.current = performance.now(); send(); }}>Send now</button></Tip>}
          {works ? (
            <Tip key="stop" words={`Stop ${name}`} keys="Esc Esc"><Fresh since={fresh} class="b sq stop" disabled={!up || !!remoteOwner || state.stopping || box.stops || !state.target} onPress={() => void desk.stop(open)}><i /></Fresh></Tip>
          ) : (
            <Tip key="send" words="Send" keys="↵" also={NEW_LINE}><Fresh since={turned.current.at} class={typed && may ? "b sq pri" : "b sq"} disabled={!may || !typed} onPress={() => { sent.current = performance.now(); send(); }}><Icon of="send" /></Fresh></Tip>
          )}
        </div>
      </div>
    </div>
  );
}

/** All that is done in the panel closes it. */
function closing({ above, ...of }: Switcher, onClose: () => void): ComponentProps<typeof Panel> {
  const then = <A extends unknown[]>(does: (...a: A) => void) => (...a: A): void => { onClose(); does(...a); };
  return { ...of, ...((above?.at === "waits" || above?.at === "message") && { chosen: above.to }), onClose, onSwitch: then(of.onSwitch), onBack: then(of.onBack), onAct: then(of.onAct), onCommand: then(of.onCommand), onThread: then(of.onThread) };
}

const Runs = ({ agent, model }: { agent: string; model: string }): ComponentChildren => (
  <span class="runs"><Logo agent={agent} /> {[agent, model].filter(Boolean).join(" · ")}</span>
);

const carets=new WeakMap<Desk,Map<string,[number,number]>>();
