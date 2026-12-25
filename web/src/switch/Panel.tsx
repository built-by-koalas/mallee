import {PlanFoot} from "../usage/Plan.tsx";
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { Logo } from "../Marks.tsx";
import { butKnow, find, leftSays, modelsOf, nameOf, planOf, rowsOf, toAgent, toModel, whyNot, type Act, type AgentOf, type Choice, type Command, type Listed, type Now, type Plan } from "./logic.ts";
import "./switch.css";

export interface PanelProps {
  count?: number;
  now: Now;
  agents: readonly AgentOf[];
  commands: readonly Command[];
  threads: readonly Listed[];
  /** what was chosen before: it waits, or goes with the message in the box */
  chosen?: Choice;
  /** the fullest known limit, in a few words */
  usage?: string;
  /** `yes`: the second one was given */
  onSwitch: (from: Choice, to: Choice, plan: Plan, yes: boolean) => void;
  /** what was chosen before is taken back */
  onBack: () => void;
  /** the rows there are; missing: all */
  acts?: readonly Act[];
  onAct: (act: Act) => void;
  onCommand: (command: Command) => void;
  onThread: (thread: string) => void;
  onClose: () => void;
}

/** What the message box needs of it. Without one, agent and model are only read there. */
export interface Switcher extends Omit<PanelProps, "chosen" | "onClose"> {
  above?: Above;
}

/** The line over the message box. */
export interface Above {
  to: Choice;
  at: "waits" | "going" | "message" | "failed";
  /** why it failed, or what it waits for besides its turn: words in the agent's own box */
  error?: string;
}

export function Panel({ count, now, agents, commands, threads, chosen, usage, acts, onSwitch, onBack, onAct, onCommand, onThread, onClose }: PanelProps) {
  const panel = useRef<HTMLDivElement>(null);
  const [words, setWords] = useState("");
  const [picked, pick] = useState(chosen);
  const [yes, setYes] = useState(false);
  const today = new Date();
  // Untouched it shows what runs, also when that changes meanwhile.
  const to = picked ?? now.runs;
  const agent = agents.find((a) => a.name === to.agent);
  const models = modelsOf(agent, now.runs, to);
  const hidden = agent ? agent.models.filter((m) => !models.includes(m)).length : 0;
  const model = models.find((m) => m.id === to.model);
  const plan = planOf(now, to, agents, today, chosen);
  if (count && plan.does !== "refused" && model) {
    plan.does = "now";
    plan.says = `Switch ${count} marked agents to ${to.agent} · ${model.label}. Other agents hand over their conversations after this turn.`;
    plan.also = [];
  }
  const left = leftSays(model?.left ?? agent?.left, today);
  // As it was when it was typed: a list that comes anew must not put another one where Enter or a press goes.
  const found = useMemo(() => find(words, agents, commands, threads, today), [words]);
  const may = plan.does !== "nothing" && plan.does !== "refused" && (plan.yes === undefined || yes);
  // Enter in the field is for the row at the top, and for no other: one that is grey doesn't pass it on.
  const top = found && (found.models[0] ? (found.models[0].why === undefined ? "models" : undefined) : found.commands.length > 0 ? "commands" : found.threads.length > 0 ? "threads" : undefined);
  const rest = agents.filter((a) => a.more > 0).map((a) => `${a.more} more of ${a.name}`);
  const choose = (next: Choice): void => {
    pick(next);
    setYes(false); // (it was for the other one)
  };
  const go = (): void => {
    if (may && plan.does === "back") onBack();
    else if (may) onSwitch(now.runs, to, plan, yes);
  };

  useLayoutEffect(() => {
    // (a finger's keyboard would cover the panel)
    const first = matchMedia("(pointer: coarse)").matches ? panel.current : panel.current?.querySelector("input");
    first?.focus({ preventScroll: true });
  }, []);
  // A choice that is moved as its list comes anew loses the keyboard: it gets it back.
  const had = useRef<HTMLElement | undefined>(undefined);
  useLayoutEffect(() => {
    if (document.activeElement === document.body && had.current?.isConnected) had.current.focus({ preventScroll: true });
  });
  useEffect(() => {
    const aside = (e: Event): void => {
      if (e.target instanceof Element && !panel.current?.contains(e.target) && !e.target.closest("[data-switch]")) onClose();
    };
    addEventListener("pointerdown", aside);
    addEventListener("focusin", aside);
    return () => {
      removeEventListener("pointerdown", aside);
      removeEventListener("focusin", aside);
    };
  }, [onClose]);

  /** Up and down go through the field and the rows. In a row of choices they are the browser's own, and choose. */
  const step = (e: KeyboardEvent, by: 1 | -1): void => {
    if (e.target instanceof HTMLInputElement && e.target.type !== "text") return;
    const all = [...(panel.current?.querySelectorAll<HTMLElement>(".sw-find, .sw-row") ?? [])];
    const at = all.findIndex((el) => el === e.target);
    e.preventDefault();
    all[Math.max(0, Math.min(all.length - 1, at + by))]?.focus();
  };

  // (what holds for an agent holds for its models, and is said once)
  const said = (of: typeof whyNot): string[] => [
    ...agents.map((a) => [a.name, of(a, today)] as const),
    ...(agent && whyNot(agent, today) === undefined && of(agent, today) === undefined ? models.map((m) => [m.label, of(m, today)] as const) : []),
  ].flatMap(([name, why]) => (why === undefined ? [] : [`${name} (${why})`]));
  const why = said(whyNot);
  const know = said(butKnow);

  return (
    <div
      class={count ? "sw sw-marked" : "sw"}
      ref={panel}
      role="dialog"
      aria-label="Switch"
      tabIndex={-1}
      onFocusIn={(e) => { had.current = e.target instanceof HTMLElement ? e.target : undefined; }}
      onKeyDown={(e) => {
        if (e.isComposing || e.keyCode === 229) return;
        // Held, it would go on to what the first press only brought: nobody has read that yet.
        if (e.key === "Enter" && e.repeat) return e.preventDefault();
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          onClose();
        } else if (e.key === "Enter" && e.target === panel.current) {
          // (Safari gives a choice that is clicked no keyboard: it is here then)
          e.preventDefault();
          if (!found) go();
        } else if (e.key === "ArrowDown") step(e, 1);
        else if (e.key === "ArrowUp") step(e, -1);
      }}
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (found) top && panel.current?.querySelector<HTMLButtonElement>(".sw-row")?.click();
          else go();
        }}
      >
        <input class="sw-find" type="text" autocomplete="off" spellcheck={false} aria-label="Find a model, a command or a thread" placeholder="Find a model, a command or a thread" value={words} onInput={(e) => setWords(e.currentTarget.value)} />
        {found ? (
          <div class="sw-found">
            <Group title="Models" more={found.more.models}>
              {found.models.map((m, i) => (
                <Row key={`${m.agent.name} ${m.model.id}`} enter={top === "models" && i === 0} off={m.why !== undefined} says={m.why ?? m.agent.name} onPress={() => { choose(toModel(m.model, toAgent(m.agent, now.runs, today))); setWords(""); panel.current?.querySelector("input")?.focus(); }}>
                  <Logo agent={m.agent.name} /><span class="cut">{m.model.label} <small>{m.model.rule ?? m.model.about}</small></span>
                </Row>
              ))}
            </Group>
            <Group title="Commands" more={found.more.commands}>
              {found.commands.map((c, i) => <Row key={c.name} enter={top === "commands" && i === 0} says={c.about} onPress={() => onCommand(c)}><span class="cut">{c.name}</span></Row>)}
            </Group>
            <Group title="Threads" more={found.more.threads}>
              {found.threads.map((t, i) => <Row key={t.thread} enter={top === "threads" && i === 0} says={t.project} onPress={() => onThread(t.thread)}><Logo agent={t.agent} /><span class="cut">{t.title}</span></Row>)}
            </Group>
            <p class="sw-none" role="status">{found.models.length + found.commands.length + found.threads.length === 0 ? "Nothing matches" : ""}</p>
            {rest.length > 0 && <p class="sw-none">Models not searched: {rest.join(", ")}.</p>}
          </div>
        ) : (
          <>
            <fieldset disabled={now.closed !== undefined}>
              <legend>Agent</legend>
              {agents.map((a) => <Pick key={a.name} name="agent" on={a.name === to.agent} runs={a.name === now.runs.agent} not={whyNot(a, today)} onPick={() => choose(toAgent(a, now.runs, today))}><Logo agent={a.name} />{a.name}</Pick>)}
            </fieldset>
            <fieldset disabled={now.closed !== undefined}>
              <legend>Model</legend>
              {models.map((m) => <Pick key={m.id} name="model" on={m.id === to.model} runs={to.agent === now.runs.agent && m.id === now.runs.model} not={whyNot(m, today)} onPick={() => choose(toModel(m, to))}>{m.label}</Pick>)}
              {hidden > 0 && <span class="sw-more">{hidden} more: type a name above</span>}
              {agent && agent.more > 0 && <span class="sw-more">{agent.more} more, not shown here</span>}
            </fieldset>
            {!count && model && model.efforts.length > 0 && (
              <fieldset disabled={now.closed !== undefined}>
                <legend>Effort</legend>
                {model.efforts.map((e) => <Pick key={e} name="effort" on={e === to.effort} runs={to.agent === now.runs.agent && e === now.runs.effort} onPick={() => choose({ ...to, effort: e })}>{e}</Pick>)}
              </fieldset>
            )}
            <p class="sw-about">{model?.rule ? `Your rule: ${model.rule}` : model?.about}</p>
            {left !== undefined && <p class="sw-about">{left}</p>}
            {why.length > 0 && <p class="sw-about">Can’t be chosen: {why.join(", ")}.</p>}
            {know.length > 0 && <p class="sw-about">Can be tried: {know.join(", ")}.</p>}
            <div class="sw-go">
              <div role="status">
                {plan.says !== "" && <p>{plan.says}</p>}
                {plan.also.map((line) => <p key={line} class="sw-also">{line}</p>)}
              </div>
              <button class={may ? "b pri" : "b"} disabled={!may}>{plan.does === "back" ? "Take it back" : plan.does !== "message" ? "Switch" : `Choose ${to.agent === now.runs.agent ? (model?.label ?? to.model) : to.agent}`}</button>
              {plan.yes !== undefined && <label class="sw-yes"><input type="checkbox" checked={yes} onChange={(e) => setYes(e.currentTarget.checked)} /> {plan.yes}</label>}
            </div>
            {rowsOf(now, usage, chosen).filter((r) => !acts || acts.includes(r.act)).map((r) => <Row key={r.act} off={r.off === true} says={r.says} onPress={() => onAct(r.act)}>{r.label}</Row>)}
          </>
        )}
      </form>
      {!count&&!found&&<PlanFoot key={to.agent} agent={to.agent} close={onClose}/>}
    </div>
  );
}

function Pick({ name, on, runs, not, onPick, children }: { name: string; on: boolean; runs: boolean; not?: string | undefined; onPick: () => void; children: ComponentChildren }) {
  return (
    <label class={runs && !on ? "sw-pick sw-runs" : "sw-pick"} title={not}>
      <input type="radio" name={`sw-${name}`} checked={on} disabled={not !== undefined} onChange={onPick} />
      {children}
      {runs && !on && <span class="hidden">, runs now</span>}
    </label>
  );
}

/** One that can't be pressed is still reached, so that its reason is read. */
function Row({ off = false, enter = false, says, onPress, children }: { off?: boolean; /** Enter in the field presses it */ enter?: boolean; says?: string | undefined; onPress: () => void; children: ComponentChildren }) {
  return <button type="button" class="sw-row" aria-disabled={off ? "true" : undefined} onClick={() => !off && onPress()}>{children}<span class="sw-says">{says}{enter && <kbd>Enter</kbd>}</span></button>;
}

function Group({ title, more, children }: { title: string; more: number; children: ComponentChildren[] }) {
  if (children.length === 0) return null;
  return <section aria-label={title}><h3>{title}</h3>{children}{more > 0 && <p class="sw-none">{more} more. Type more of the name.</p>}</section>;
}

/** Above the message box: a switch that waits, runs or failed (the server has it), or an agent chosen for this message (only this box has it). */
export function Chosen({ to, at, from, works, error, models, onBack }: { /** the one that runs is at work: a message for another waits until it is done */ works: boolean; from: string; models?: AgentOf["models"]; onBack?: (() => void) | undefined } & Above) {
  const name = nameOf(to, models);
  const [says, why] =
    at === "message" ? to.agent === from ? [`${from} goes on with ${name} from this message`, ""] : [`${to.agent} takes over with this message`, [name, to.agent === "pi" && "never asks", works && `once ${from} is done`].filter(Boolean).join(" · ")]
    : at === "going" ? [to.agent === from ? `Switching to ${name}` : `Handing over to ${to.agent}${name && ` · ${name}`}`, ""]
    : at === "waits" ? [`Switches to ${name}`, error === undefined ? `when ${from} is done, or stopped` : `waits: ${error}`]
    : [to.agent === from ? `Not switched to ${name}` : `Not handed over to ${to.agent}${name && ` · ${name}`}`, error ?? ""];
  return (
    <div class="sw-chosen" role={at === "failed" ? "alert" : "status"}>
      <Logo agent={to.agent} />
      <span class="cut">{says}</span>
      <span class={at === "failed" ? "why bad" : "why"}>{why}</span>
      {onBack && at !== "going" && <button type="button" class="b" onClick={onBack}>{at === "failed" ? "Close" : at === "message" && to.agent !== from ? `Stay with ${from}` : "Take it back"}</button>}
    </div>
  );
}
