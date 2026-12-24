import type { ComponentChildren, VNode } from "preact";
import { useEffect, useState } from "preact/hooks";
import { Added, Attach, pasted, useDrop } from "./Added.tsx";
import { Field, NEW_LINE } from "./Composer.tsx";
import { NEW, type Desk, type Start } from "./desk.ts";
import { Icon, Koala, Logo } from "./Marks.tsx";
import type { Link } from "./link.ts";
import { bothIn, inProject, KOALA, places, repeats, type Where } from "./places.ts";
import { lastNameOf } from "./start/logic.ts";
import { offered, whyNotNamed } from "./switch/logic.ts";
import { Top } from "./Top.tsx";
import { Tip } from "./ui/Tip.tsx";
import type { Agent, Places, Row } from "./wire.ts";

const IDEAS = ["Explain to me what is in this folder", "Find something that doesn’t work, and tell me before you change it", "Start it, so I can look at it"];

const whereOf = (s: Start): Where => ({ project: s.project ?? KOALA, agent: s.agent, model: s.model, effort: s.effort, own: s.worktree !== "", ...(s.worktree && { worktree: s.worktree }) });

// Not before a picture was seen to go with a new thread's first words: until then it goes with the next message.
const FIRST: boolean = false;

export function New(props: { project: string | undefined; rows: readonly Row[]; /** with what can't be used, and why */ agents: readonly Agent[] | undefined; host: string | undefined; ask: Link["ask"]; up: boolean; desk: Desk; onStart: (params: Start) => void; /** this is the start page: the box first, and under it what this holds */ under?: ComponentChildren; /** on the start page: what stands over all of it */ over?: ComponentChildren }) {
  const home = props.under !== undefined;
  const { ask, up, desk, host } = props;
  const [told, setTold] = useState<Places | string>();
  // From another thread: where that one works, and with its agent and model.
  const [beside] = useState(() => desk.startsBeside);
  desk.startsBeside = undefined;
  const [chosen, choose] = useState<Partial<Where>>(beside ? { agent: beside.agent, model: beside.model, effort: beside.effort, own: beside.worktree !== "", worktree: beside.worktree } : {});
  const [looks, look] = useState(0);
  // (of the copy that is made; empty: mallee names it after the words)
  const [branch, setBranch] = useState(desk.undecided?.branch ?? "");
  useEffect(() => {
    let on = true;
    if (up) void ask("places", {}).then((t) => on && setTold("error" in t ? t.error : t.result));
    return () => void (on = false);
  }, [up, looks]);

  const box = desk.box(NEW);
  const { begin } = desk;
  const starting = begin.at === "starting";
  // A start nobody knows of is pressed again as it was, but only here: in another project it is another one.
  const undecided = desk.undecided && whereOf(desk.undecided);
  const again = typeof told === "object" && undecided !== undefined && (undecided.project === KOALA || repeats(told, host, props.project, undecided.project));
  /** With these words the next press is the same start. */
  // The start page has no field for a branch, and what isn't seen is never sent: a start that had one is another one there.
  const held = home ? "" : branch;
  const same = (text: string): boolean => again && !(home && desk.undecided?.branch) && desk.undecided?.text === text && !desk.box(NEW).files?.length && (Object.keys(chosen).length === 0 || JSON.stringify(chosen) === JSON.stringify(undecided));
  const at = typeof told === "object" ? places(told, host, props.project, props.rows, { ...(again && undecided), ...chosen }) : undefined;
  const koala = chosen.project === KOALA || (again && undecided.project === KOALA && chosen.project === undefined);
  const added = (box.files?.length ?? 0) > 0;
  const ready = up && !starting && !box.adding && (box.text.trim() !== "" || added) && (koala || at?.project !== undefined) && at?.agent !== undefined;
  // (as in a thread's box: nothing unless mallee says that this agent takes files)
  const adds = props.agents?.find((a) => a.name === at?.agent?.name)?.adds;
  const take = (files: File[]): void => {
    if (files.length === 0 || starting) return;
    if (!up) desk.refuse(NEW, "Not connected yet. Nothing was added.");
    else if (FIRST && adds === true) void desk.add(NEW, files);
    else desk.refuse(NEW, adds === true ? "Nothing was added. Send the picture with your next message." : (adds ?? "Files can't be added to a new thread yet."));
  };
  useDrop(take);
  const start = (): void => {
    // (what stands there now: Enter can come before the last key was drawn)
    const { text, files } = desk.box(NEW);
    if (!up || desk.begin.at === "starting" || (text.trim() === "" && !files?.length) || !(koala || at?.project) || !at?.agent) return;
    const params: Start = { machine: at.machine, ...(!koala && at.project && { project: at.project.id, ...(at.where !== undefined && { worktree: at.where }), ...(at.where === undefined && held.trim() !== "" && { branch: held.trim() }) }), agent: at.agent.name, model: at.model, effort: at.effort, text };
    // One nobody knows of goes again word for word, whatever the lists say by now, unless something else was picked or written.
    const { undecided: was } = desk;
    if (was && same(text) && (was.branch ?? "") === (params.branch ?? "")) return props.onStart(was);
    choose(whereOf(params)); // the list may bring another agent meanwhile: pressed again it has to be the same start
    props.onStart(params);
  };
  const pick = (more: Partial<Where>): void => choose({ ...chosen, ...more });
  // (one that was just added is a whole path in the address)
  const name = at?.project?.name ?? (props.project && lastNameOf(props.project));
  // (over a reload only the start nobody knows of has it)
  const its = beside?.worktree || undecided?.worktree;
  const copy = at?.project?.worktrees.some((w) => w.name === its) ? its : undefined;
  const rules = offered(props.agents ?? []).find((a) => a.name === at?.agent?.name);
  const both = at && bothIn(beside, at, props.rows);
  const none = typeof told === "string" ? told
    : at && at.projects.length === 0 ? "There is no project on this computer yet."
    : at && at.agents.length === 0 ? "There is no agent on this computer yet."
    : at && !at.project && !koala ? `${name ?? "This project"} is not in mallee’s list of projects.`
    : undefined;

  return (
    <>
      {!home && <Top title="New thread" who={name} back={{ at: "list", ...(name !== undefined && { project: name }) }} />}
      <div class={home ? undefined : "scroll"}>
        <div class={home ? "column first at-home" : "column first"}>
          {!home && <Koala thinks={starting} />}
          {props.over}
          <h2>{koala ? "What should the koala see to?" : name ? `What should we do in ${name}?` : "What should we do?"}</h2>
          {!home && <p class="lead">Say it as you would to a colleague. You’ll see each step, and you can stop it at any time.</p>}
          <div class="box" onPaste={(e) => { const files = pasted(e.clipboardData); if (files.length === 0) return; e.preventDefault(); take(files); }}>
            <Added files={box.files} onRemove={(id) => void desk.unadd(NEW, id)} />
            <span class="line-sign" aria-hidden="true"><Icon of="right" /></span>
            <Field text={box.text} rows={2} label="What should be done" hint="For example: show how many are left on each product" still={starting} focus={!home} onType={(text) => desk.type(NEW, text)} onEnter={start} />
            <div class="under">
              <div class="picks" aria-busy={at === undefined}>
                {at && (
                  <>
                    <Pick label="Project" sign={<Icon of="folder" />} value={koala ? KOALA : at.project?.id ?? ""} of={[...(at.project || koala ? [] : [["", "Choose a project"] as [string, string]]), ...at.projects.map((p): [string, string] => [p.id, p.name]), [KOALA, "New koala: no project"] as [string, string]]} still={starting} onPick={(project) => choose(inProject(chosen, project))} />
                    <Pick label="Agent" sign={at.agent && <Logo agent={at.agent.name} />} value={at.agent?.name ?? ""} of={at.agents.map((a) => [a.name, a.signed_in === false ? `${a.name} (not signed in)` : a.name])} still={starting} onPick={(agent) => choose({ ...(chosen.project !== undefined && { project: chosen.project }), ...(chosen.own !== undefined && { own: chosen.own }), ...(chosen.worktree !== undefined && { worktree: chosen.worktree }), agent })} />
                    {at.agent && at.agent.models.length > 0 && <Pick label="Model" own={home} value={at.model} of={[["", home ? (at.agent.model || "model") : at.agent.model ? `${at.agent.model} (its own)` : "Its own model"], ...at.agent.models.map((m): [string, string, string | undefined] => [m.id, m.label || m.id, whyNotNamed(rules, m.id, new Date())])]} still={starting} onPick={(model) => pick({ model })} />}
                    {at.agent && at.agent.efforts.length > 0 && <Pick label="Effort" sign={<Icon of="effort" />} own={home} value={at.effort} of={[["", home ? "effort" : "Its own effort"], ...at.agent.efforts.map((e): [string, string] => [e, e])]} still={starting} onPick={(effort) => pick({ effort })} />}
                    {!koala && <Pick label="Where it works" sign={<Icon of="files" />} value={at.where === undefined ? "own" : at.where === "" ? "folder" : at.where === copy ? "copy" : `copy:${at.where}`} of={[["own", "In its own copy"], ["folder", "In the folder itself"], ...(copy === undefined ? [] : [["copy", `In the copy “${copy}”`] as [string, string]]), ...(at.project?.worktrees ?? []).filter((w) => w.name !== "" && w.name !== copy).map((w): [string, string] => [`copy:${w.name}`, `In the copy “${w.name}”`])]} still={starting} onPick={(to) => pick({ own: to !== "folder", worktree: to === "copy" ? (copy ?? "") : to.startsWith("copy:") ? to.slice(5) : "" })} />}
                    {!koala && !home && at.where === undefined && <label class="branch">New branch <input type="text" value={branch} readOnly={starting} placeholder="named after your words" autocapitalize="off" autocomplete="off" spellcheck={false} onInput={(e) => setBranch(e.currentTarget.value)} /></label>}
                  </>
                )}
              </div>
              {adds === true && (FIRST ? <Attach off={!up || starting} onAdd={take} /> : <span class="count">Send the picture with your next message</span>)}
              {box.adding && <span class="count" role="status">Adding…</span>}
              {!up && <span class="hint">Not connected. Your words are kept.</span>}
              <Tip words={starting ? "Starting…" : "Start"} keys="↵" also={NEW_LINE}><button class={ready ? "b pri" : "b"} disabled={!ready} onClick={start}>{starting ? "Starting…" : "Start"}</button></Tip>
            </div>
          </div>
          {box.error && <p class="note bad" role="alert">{box.error}</p>}
          {begin.at === "failed" && <p class="note bad" role="alert">{begin.error} Your words are kept.</p>}
          {box.sent.map((s) => (
            <p key={s.key} class="note bad" role="status">
              “{s.text.length > 200 ? `${s.text.slice(0, 200)}…` : s.text}” {s.at === "failed" ? <>did not start. {s.error}</> : <>may have begun already. Look for it in the list first.</>}{" "}
              {desk.own(s.key) && desk.undecided && <button class="plain" disabled={!up} onClick={() => desk.undecided && props.onStart(desk.undecided)}>Ask for it again: it begins only once</button>}{" "}
              <button class="plain" onClick={() => desk.back(NEW, s.key)}>Put it back in the box</button>
            </p>
          ))}
          {again && <p class="note bad" role="alert">{begin.at === "maybe" && begin.error} Nobody knows yet whether it began. {same(box.text) ? "Press Start again: mallee begins the same one only once." : "Start now begins another one."}</p>}
          {none !== undefined && <p class="note bad" role="alert">{none} {typeof told === "object" && <button onClick={() => look(looks + 1)}>Look again</button>}</p>}
          <div role="status">{both !== undefined && <p class="note bad">{both}</p>}</div>
          {(!home || at?.where === "") && at?.project && <p class="note">{at.where === undefined ? "Your files stay as they are until you take the changes over. Several threads can work at once." : `Changes show up in ${at.where || name} right away.`}</p>}
          {beside && <p class="note">The old thread stays in the list, with {beside.agent} in it. The new one knows nothing of it.</p>}
          {!home && at && at.agents.length > 0 && at.missing.length > 0 && <p class="note">{new Intl.ListFormat("en").format(at.missing)} {at.missing.length === 1 ? "works too, once it is" : "work too, once they are"} on this computer.</p>}
          {!home && box.text === "" && !starting && (
            <div class="ideas">
              <p>Not sure how to begin?</p>
              {IDEAS.map((idea) => <button key={idea} onClick={() => desk.type(NEW, idea, false)}>{idea}</button>)}
            </div>
          )}
          {props.under}
        </div>
      </div>
    </>
  );
}

function Pick(props: { label: string; value: string; of: [value: string, name: string, not?: string | undefined][]; still: boolean; onPick: (value: string) => void; /** the first is what it does by itself, said in the menu alone */ own?: boolean; sign?: VNode | undefined }) {
  const option = ([value, name, not]: [string, string, (string | undefined)?]) => <option key={value} value={value} disabled={not !== undefined}>{not === undefined ? name : `${name} (${not})`}</option>;
  const [first, ...rest] = props.of;
  return (
    // (icon and value: the icon says which picker it is; its name is the select's)
    <span class="pick">{props.sign}<select aria-label={props.label} title={props.label} value={props.value} disabled={props.still} onChange={(e) => props.onPick(e.currentTarget.value)}>
      {props.own && first ? <><optgroup label="Default">{option(first)}</optgroup><optgroup label="Or choose">{rest.map(option)}</optgroup></> : props.of.map(option)}
    </select><Icon of="updown" /></span>
  );
}
