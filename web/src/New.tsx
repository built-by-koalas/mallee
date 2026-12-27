import { Opening } from "./ui/Pane.tsx";
import {disconnected} from "./words.ts";
import type { ComponentChildren, VNode } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { Added, Attach, pasted, useDrop } from "./Added.tsx";
import { Field, NEW_LINE } from "./Composer.tsx";
import { NEW, newDraft, type Desk, type Start } from "./desk.ts";
import { Icon, Koala, Logo } from "./Marks.tsx";
import type { Link } from "./link.ts";
import { bothIn, inProject, KOALA, lost, places, repeats, type Where } from "./places.ts";
import { lastNameOf } from "./start/logic.ts";
import { offered } from "./switch/logic.ts";
import { Models } from "./switch/Models.tsx";
import { Top } from "./Top.tsx";
import { Tip } from "./ui/Tip.tsx";
import type { Agent, Places, Row } from "./wire.ts";
import { HookReview } from "./cards/HookReview.tsx";

const IDEAS = ["Explain to me what is in this folder", "Find something that doesn’t work, and tell me before you change it", "Start it, so I can look at it"];

const whereOf = (s: Start): Where => ({ project: s.project ?? KOALA, agent: s.agent, model: s.model, effort: s.effort, own: s.worktree !== "", ...(s.worktree && { worktree: s.worktree }) });

export function New(props: { remote?: string; provider?: string; project: string | undefined; /** none yet: what fits best can't be told */ rows: readonly Row[] | undefined; /** with what can't be used, and why */ agents: readonly Agent[] | undefined; host: string | undefined; ask: Link["ask"]; up: boolean; desk: Desk; onStart: (params: Start) => void; /** this is the start page: the box first, and under it what this holds */ under?: ComponentChildren; /** on the start page: what stands over all of it */ over?: ComponentChildren }) {
  const frame = props.desk.newLayout;
  const home = props.under !== undefined;
  const { ask, up, desk, host } = props;
  const [told, setTold] = useState<Places | string>();
  // From another thread: where that one works, and with its agent and model.
  const [beside] = useState(() => props.remote ? undefined : desk.startsBeside);
  desk.startsBeside = undefined;
  const [chosen, choose] = useState<Partial<Where>>(props.provider ? {agent:props.provider} : beside ? { agent: beside.agent, model: beside.model, effort: beside.effort, own: beside.worktree !== "", worktree: beside.worktree } : {});
  const [looks, look] = useState(0);
  const [review, setReview] = useState<Start>();
  // The model the person picked from the list here: one that is let go is said, not swapped in silence.
  const [mine, setMine] = useState<string>();
  const [listing, setListing] = useState(false);
  const modelButton = useRef<HTMLButtonElement>(null);
  const unlist = (): void => { setListing(false); modelButton.current?.focus(); };
  // (of the copy that is made; empty: mallee names it after the words)
  const [branch, setBranch] = useState(desk.undecided?.branch ?? "");
  useEffect(() => {
    let on = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const read = (left: number) => void ask("places", {}).then(t => {
      if (!on) return;
      if ("error" in t) return setTold(t.error);
      if (!props.remote) return setTold(t.result);
      const peer = t.result.machines.slice(1).find(m => m.name === props.remote);
      if (peer?.state === "connecting" && left > 0) {
        timer = setTimeout(() => read(left - 1), 750);
        return;
      }
      const root = peer?.projects.find(p => `@${peer.name}/${p.id}` === props.project);
      if (!peer || peer.state !== "ok" || !root || !props.project) {
        return setTold(`Could not confirm this project on ${props.remote}. Check the connection and try again.`);
      }
      setTold({machines:[{...peer,projects:[{...root,id:props.project}]}]});
    });
    if (up) read(10);
    return () => { on = false; clearTimeout(timer); };
  }, [up, looks, props.remote, props.project]);

  const shown = useRef<{ project: string | undefined; agent: string }>(undefined);
  const first = typeof told === "object" && props.rows ? places(told, host, props.project, props.rows, chosen, shown.current, props.agents) : undefined;
  const project = first?.project?.id;
  const draftBox = props.remote && props.project ? newDraft(props.project) : frame && !home && project && (props.project || chosen.project) ? newDraft(project) : NEW;
  const box = desk.box(draftBox);
  const begin = desk.beginAt(draftBox);
  const starting = begin.at === "starting";
  const heldStart = desk.undecidedAt(draftBox);
  const undecided = heldStart && whereOf(heldStart);
  const again = typeof told === "object" && undecided !== undefined && (undecided.project === KOALA || repeats(told, host, props.project, undecided.project));
  const held = home ? "" : branch;
  const same = (text: string): boolean => again && !(home && heldStart?.branch) && heldStart?.text === text && !box.files?.length && (Object.keys(chosen).length === 0 || JSON.stringify(chosen) === JSON.stringify(undecided));
  const at = again && typeof told === "object" && props.rows ? places(told, host, props.project, props.rows, {...undecided,...chosen}, shown.current, props.agents) : first;
  if (at?.agent) shown.current = { project: at.project?.id, agent: at.agent.name };
  const koala = chosen.project === KOALA || (again && undecided.project === KOALA && chosen.project === undefined);
  const needsProject = frame && props.project !== undefined && !project && !koala;
  const added = (box.files?.length ?? 0) > 0;
  const [options, setOptions] = useState<{project: string; data: Places}>();
  useEffect(() => {
    if (up && draftBox !== NEW) void desk.load(draftBox);
  }, [up, desk, draftBox]);
  useEffect(()=>{
    setOptions(undefined);
    if(!frame||!up||!project)return;
    const remote = props.remote;
    if (remote && typeof told === "object") {
      const choices: Places["choices"] = first?.project?.worktrees.map(({name,branch}) => ({
        place: name ? {worktree:name} : "folder", name: name || "In the folder itself",
        explanation: `${branch} · ${project.slice(remote.length + 2)}`, blocked:null
      })) ?? [];
      setOptions({project,data:{machines:told.machines,choices}});
      if (!again) choose(prev => ({...prev,own:false,worktree:""}));
      return;
    }
    let current=true;
    void ask("places",{project}).then(reply=>{
      if(!current)return;
      if("error" in reply){desk.refuse(draftBox,reply.error);return}
      const {choices,last}=reply.result;
      setOptions({project, data:reply.result});
      if(again||beside)return;
      const place=last?.place??choices?.find(c=>!c.blocked)?.place;
      if(place)choose(prev=>({...prev,own:place!=="folder",worktree:typeof place==="object"?place.worktree:"",
        ...(last&&!props.provider&&{agent:last.agent,model:last.model})}));
    });
    return ()=>{current=false};
  },[frame,up,project,looks]);
  const where = at?.missingWorktree ? "missing" : at?.where===undefined?"own":at.where===""?"folder":`copy:${at.where}`;
  const names = (options?.project === project ? options?.data.choices : undefined)?.map(({place,name,blocked,explanation})=>({
    value:typeof place==="string"?place:`copy:${place.worktree}`,name,blocked,explanation}));
  const selected = names?.find(n=>n.value===where);
  const available = !at?.missingWorktree && (!frame||koala||!!selected&&!selected.blocked);
  const ready = available && up && !starting && !box.adding && (box.text.trim() !== "" || added) && (koala || at?.project !== undefined) && at?.agent !== undefined;
  // (as in a thread's box: nothing unless mallee says that this agent takes files)
  const adds = props.agents?.find((a) => a.name === at?.agent?.name)?.adds;
  const take = (files: File[]): void => {
    if (files.length === 0 || starting || needsProject) return;
    if (!up) desk.refuse(draftBox, "Not connected yet. Nothing was added.");
    else if (adds === true) void desk.add(draftBox, files);
    else desk.refuse(draftBox, adds ?? "Files can't be added to a new thread yet.");
  };
  const boxRef=useRef<HTMLDivElement>(null);
  useDrop(take,boxRef);
  const start = (): void => {
    // (what stands there now: Enter can come before the last key was drawn)
    const { text, files } = desk.box(draftBox);
    if (!available || !up || desk.beginAt(draftBox).at === "starting" || (text.trim() === "" && !files?.length) || !(koala || at?.project) || !at?.agent) return;
    const params: Start = { machine: at.machine, ...(draftBox !== NEW && { draftBox }), ...(!koala && at.project && { project: at.project.id, ...(at.where !== undefined && { worktree: at.where }), ...(at.where === undefined && held.trim() !== "" && { branch: held.trim() }) }), agent: at.agent.name, model: at.model, effort: at.effort, text };
    // One nobody knows of goes again word for word, whatever the lists say by now, unless something else was picked or written.
    const was = heldStart;
    if (was && same(text) && (was.branch ?? "") === (params.branch ?? "")) return props.onStart(was);
    choose(prev => {
      const { project: _project, ...rest } = whereOf(params);
      return { ...prev, ...rest };
    }); // keep the draft address until delivery
    if(frame && params.agent === "codex" && params.machine === host && params.project){
      setReview(params);
      return;
    }
    props.onStart(params);
  };
  const pick = (more: Partial<Where>): void => choose({ ...chosen, ...more });
  const dropped = at && chosen.model === mine ? lost(mine, at, new Date()) : undefined;
  // (one that was just added is a whole path in the address)
  const name = at?.project?.name ?? (props.project && lastNameOf(props.project));
  // (over a reload only the start nobody knows of has it)
  const its = beside?.worktree || undecided?.worktree;
  const copy = at?.project?.worktrees.some((w) => w.name === its) ? its : undefined;
  const rules = offered(props.agents ?? []).find((a) => a.name === at?.agent?.name);
  const both = at && bothIn(beside, at, props.rows ?? []);
  const none = typeof told === "string" ? told
    : at && at.projects.length === 0 ? "There is no project on this computer yet."
    : at && at.agents.length === 0 ? "There is no agent on this computer yet."
    : at && !at.project && !koala ? `${name ?? "This project"} is not in mallee’s list of projects.`
    : at?.missingWorktree ? `The worktree ${at.missingWorktree} is no longer listed. Choose another destination.`
    : at?.gone ? `${at.gone} can’t be started on this computer any more. Choose another agent.`
    : undefined;

  const prompt = koala ? "What should the koala see to?" : name ? `What should we do in ${name}?` : "What should we do?";
  return (
    <>
      {!home && !frame && <Top title="New thread" who={name} back={{ at: "list", ...(name !== undefined && { project: name }) }} />}
      <div class={home ? undefined : "scroll"}>
        <div class={home ? "column first at-home" : "column first"}>
          {!home && !frame && <Koala thinks={starting} />}
          {props.over}
          {props.remote && !told && <Opening text={`Reading ${props.remote}…`}/>}
          {!frame&&<h2>{prompt}</h2>}
          {!up&&frame&&<p class="note" role="status">{disconnected}</p>}
          <div ref={boxRef} class="box" onPaste={(e) => { const files = pasted(e.clipboardData); if (files.length === 0) return; e.preventDefault(); take(files); }}>
            <Added files={box.files} onRemove={(id) => void desk.unadd(draftBox, id)} />
            <span class="line-sign" aria-hidden="true"><Icon of="right" /></span>
            <Field text={box.text} rows={frame?1:2} label="What should be done" hint={frame?prompt:"For example: show how many are left on each product"} still={starting || needsProject} focus={!home} onType={(text) => desk.type(draftBox, text)} onEnter={start} />
            <div class="under">
              <div class="picks" aria-busy={at === undefined}>
                {at && (
                  <>
                    {!props.remote && <Pick label="Project" sign={<Icon of="folder" />} value={koala ? KOALA : at.project?.id ?? ""} of={[...(at.project || koala ? [] : [["", "Choose a project"] as [string, string]]), ...at.projects.map((p): [string, string] => [p.id, at.projects.filter(other=>other.name===p.name).length>1 ? `${p.name} · ${p.id}` : p.name]), [KOALA, "New koala: no project"] as [string, string]]} still={starting} onPick={(project) => choose(inProject(chosen, project))} />}
                    <Pick label="Agent" sign={at.agent && <Logo agent={at.agent.name} />} value={at.agent?.name ?? ""} of={[...(at.agent ? [] : [["", "Choose an agent"] as [string, string]]), ...at.agents.map((a): [string, string] => [a.name, a.signed_in === false ? `${a.name} (needs a sign-in)` : a.name]), ...at.missing.map((name): [string, string, string] => [name, name, "not on this computer yet"])]} still={starting} onPick={(agent) => choose({ ...(chosen.project !== undefined && { project: chosen.project }), ...(chosen.own !== undefined && { own: chosen.own }), ...(chosen.worktree !== undefined && { worktree: chosen.worktree }), agent })} />
                    {at.agent && at.agent.models.length > 0 && (
                      <span class="pick">
                        <button type="button" ref={modelButton} aria-label={`Model: ${at.model === "" ? "default" : at.model}`} aria-haspopup="dialog" aria-expanded={listing} disabled={starting} onClick={() => (listing ? unlist() : setListing(true))}
                          // (a press leaves the keyboard where it is: the list would close as it left, and the press open it again)
                          onMouseDown={(e) => e.preventDefault()}
                          // (Enter held from a choice in the list mustn't open it again)
                          onKeyDown={(e) => { if (e.key === "Enter" && e.repeat) e.preventDefault(); }}>
                          {at.model === "" ? at.agent.model || "model" : at.agent.models.find((m) => m.id === at.model)?.label || at.model}
                        </button>
                        <Icon of="updown" />
                      </span>
                    )}
                    {at.agent && at.agent.efforts.length > 0 && <Pick label="Effort" sign={<Icon of="effort" />} own={at.agent.name} value={at.effort} of={[["", "effort"], ...at.agent.efforts.map((e): [string, string] => [e, e])]} still={starting} onPick={(effort) => pick({ effort })} />}
                    {frame&&!koala&&<Pick label="Where it works" title={selected?.explanation} sign={<Icon of="files"/>}
                      value={where} of={names ? [...(at.missingWorktree ? [["missing",at.missingWorktree,"no longer listed"] as [string,string,string]] : []), ...names.map((o):[string,string,string|undefined]=>[o.value,o.name,o.blocked??undefined])] : [["own","Reading places…"]]}
                      still={starting||!names} onPick={to=>pick({own:to!=="folder",worktree:to.startsWith("copy:")?to.slice(5):""})}/>}
                    {!frame && !koala && <Pick label="Where it works" sign={<Icon of="files" />} value={at.missingWorktree ? "missing" : at.where === undefined ? "own" : at.where === "" ? "folder" : at.where === copy ? "copy" : `copy:${at.where}`} of={[...(at.missingWorktree ? [["missing",at.missingWorktree,"no longer listed"] as [string,string,string]] : []), ["own", "In its own copy"], ["folder", "In the folder itself"], ...(copy === undefined ? [] : [["copy", `In the copy “${copy}”`] as [string, string]]), ...(at.project?.worktrees ?? []).filter((w) => w.name !== "" && w.name !== copy).map((w): [string, string] => [`copy:${w.name}`, `In the copy “${w.name}”`])]} still={starting} onPick={(to) => pick({ own: to !== "folder", worktree: to === "copy" ? (copy ?? "") : to.startsWith("copy:") ? to.slice(5) : "" })} />}
                    {!frame && !koala && !home && at.where === undefined && <label class="branch">New branch <input type="text" value={branch} readOnly={starting} placeholder="named after your words" autocapitalize="off" autocomplete="off" spellcheck={false} onInput={(e) => setBranch(e.currentTarget.value)} /></label>}
                  </>
                )}
              </div>
              {adds === true && <Attach off={!up || starting} onAdd={take} />}
              {box.adding && <span class="count" role="status">Adding…</span>}
              {!up&&!frame&&<span class="hint">Not connected. Your words are kept.</span>}
              <Tip words={starting ? "Starting…" : "Start"} keys="↵" also={NEW_LINE}><button aria-label="Start" class={frame?"b sq":ready ? "b pri" : "b"} disabled={!ready} onClick={start}>{frame?<Icon of="send"/>:starting ? "Starting…" : "Start"}</button></Tip>
            </div>
          </div>
          {listing && at?.agent && <Models agent={rules} value={at.model} own={at.agent.model} models={at.agent.models} onPick={(model) => { pick({ model }); setMine(model); unlist(); }} onEscape={unlist} onClose={() => setListing(false)} />}
          {review?.project&&<HookReview ask={ask} scope={{machine:review.machine,project:review.project,...(review.worktree!==undefined&&{worktree:review.worktree})}}
            close={()=>setReview(undefined)} start={()=>{setReview(undefined);props.onStart(review)}}/>}
          {frame && !koala && at?.project && <p class="note">{at.machine} · {at.agent?.name} · {at.project.name} · {at.where===undefined?`New worktree in ${at.project.id}`:selected?.explanation ?? at.project.id}
            {draftBox === NEW && box.text && " · Shared new-thread draft. Check the destination before sending."}</p>}
          {frame && starting && at?.agent && <Opening text={`Starting ${at.agent.name}…`}/>}
          {box.error && <p class="note bad" role="alert">{box.error}</p>}
          {dropped !== undefined && <p class="note bad" role="alert">{dropped}</p>}
          {begin.at === "failed" && <p class="note bad" role="alert">{begin.error} Your words are kept.</p>}
          {box.sent.map((s) => (
            <p key={s.key} class="note bad" role="status">
              “{s.text.length > 200 ? `${s.text.slice(0, 200)}…` : s.text}” {s.at === "failed" ? <>did not start. {s.error}</> : <>may have begun already. Look for it in the list first.</>}{" "}
              {desk.own(s.key) && heldStart && <button class="plain" disabled={!up} onClick={() => props.onStart(heldStart)}>Ask for it again: it begins only once</button>}{" "}
              <button class="plain" onClick={() => desk.back(draftBox, s.key)}>Put it back in the box</button>
            </p>
          ))}
          {again && <p class="note bad" role="alert">{begin.at === "maybe" && begin.error} Nobody knows yet whether it began. {same(box.text) ? "Press Start again: mallee begins the same one only once." : "Start now begins another one."}</p>}
          {none !== undefined && <p class="note bad" role="alert">{none} {(props.remote || typeof told === "object") && <button onClick={() => look(looks + 1)}>Look again</button>}</p>}
          <div role="status">{both !== undefined && <p class="note bad">{both}</p>}</div>
          {!frame && (!home || at?.where === "") && at?.project && <p class="note">{at.where === undefined ? "Your files stay as they are until you take the changes over." : `Changes show up in ${at.where || name} right away.`}</p>}
          {beside && <p class="note">The old thread stays in the list, with {beside.agent} in it. The new one knows nothing of it.</p>}
          {!frame && !home && box.text === "" && !starting && (
            <div class="ideas">
              <p>Not sure how to begin?</p>
              {IDEAS.map((idea) => <button key={idea} onClick={() => desk.type(draftBox, idea, false)}>{idea}</button>)}
            </div>
          )}
          {props.under}
        </div>
      </div>
    </>
  );
}

function Pick(props: { title?:string|undefined; label: string; value: string; of: [value: string, name: string, not?: string | undefined][]; still: boolean; onPick: (value: string) => void; /** whose own the first is: said in the menu and on hover alone */ own?: string; sign?: VNode | undefined }) {
  const option = ([value, name, not]: [string, string, (string | undefined)?]) => <option key={value} value={value} disabled={not !== undefined}>{not === undefined ? name : `${name} (${not})`}</option>;
  const [first, ...rest] = props.of;
  return (
    // (icon and value: the icon says which picker it is; its name is the select's)
    <span class="pick">{props.sign}<select aria-label={props.label} title={props.own && props.value === "" ? `${props.label}: ${props.own}’s own` : props.label} value={props.value} disabled={props.still} onChange={(e) => props.onPick(e.currentTarget.value)}>
      {props.own && first ? <><optgroup label="Default">{option(first)}</optgroup><optgroup label="Or choose">{rest.map(option)}</optgroup></> : props.of.map(option)}
    </select><Icon of="updown" /></span>
  );
}
