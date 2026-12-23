import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { Logo } from "../Marks.tsx";
import { find, modelsOf, nameOf, planOf, same, toAgent, toModel, whyNot, type AgentOf, type Choice, type Command, type Listed, type Now, type Plan } from "./logic.ts";
import "./switch.css";

export type Act = "stop" | "compact" | "fresh" | "fork" | "review" | "usage" | "commands";
export interface PanelProps {
  now: Now;
  agents: readonly AgentOf[];
  commands: readonly Command[];
  threads: readonly Listed[];
  /** what was chosen before: it waits, or goes with the message in the box */
  chosen?: Choice;
  /** what the rows can do here, and beside each a word or why not now */
  rows: readonly { act: Act; label: string; says?: string; off?: true }[];
  /** `yes`: the second one was given */
  onSwitch: (from: Choice, to: Choice, plan: Plan, yes: boolean) => void;
  onAct: (act: Act) => void;
  onCommand: (command: Command) => void;
  onThread: (thread: string) => void;
  onClose: () => void;
}

/** What the message box needs of it. Without one, agent and model are only read there. */
export interface Switcher extends Omit<PanelProps, "chosen" | "onClose"> {
  above?: { to: Choice; at: "waits" | "going" | "message" | "failed"; error?: string };
  onBack: () => void;
}

export function Panel({ now, agents, commands, threads, chosen, rows, onSwitch, onAct, onCommand, onThread, onClose }: PanelProps) {
  const panel = useRef<HTMLDivElement>(null);
  const [words, setWords] = useState("");
  const [picked, pick] = useState(chosen);
  const [yes, setYes] = useState(false);
  const today = new Date();
  // Untouched it shows what runs, also when that changes meanwhile.
  const to = picked ?? now.runs;
  const agent = agents.find((a) => a.name === to.agent);
  const models = modelsOf(agent, to);
  const model = models.find((m) => m.id === to.model);
  const plan = planOf(now, to, agents, today);
  const found = find(words, agents, commands, threads, today);
  const may = plan.does !== "nothing" && plan.does !== "refused" && (plan.yes === undefined || yes) && !(chosen && same(chosen, to));
  const choose = (next: Choice): void => {
    pick(next);
    setYes(false); // (it was for the other one)
  };
  const go = (): void => {
    if (may) onSwitch(now.runs, to, plan, yes);
  };

  useLayoutEffect(() => {
    // (a finger's keyboard would cover the panel)
    const first = matchMedia("(pointer: coarse)").matches ? panel.current : panel.current?.querySelector("input");
    first?.focus({ preventScroll: true });
  }, []);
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

  const why = [
    ...agents.map((a) => [a.name, whyNot(a, today)] as const),
    ...(agent?.usable ? models.map((m) => [m.label, whyNot(m, today)] as const) : []),
  ].flatMap(([name, not]) => (not === undefined ? [] : [`${name} (${not})`]));

  return (
    <div
      class="sw"
      ref={panel}
      role="dialog"
      aria-label="Switch"
      tabIndex={-1}
      onKeyDown={(e) => {
        if (e.isComposing || e.keyCode === 229) return;
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          onClose();
        } else if (e.key === "ArrowDown") step(e, 1);
        else if (e.key === "ArrowUp") step(e, -1);
      }}
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (found) panel.current?.querySelector<HTMLButtonElement>(".sw-row:not([aria-disabled])")?.click();
          else go();
        }}
      >
        <input class="sw-find" type="text" autocomplete="off" spellcheck={false} aria-label="Find a model, command or thread" placeholder="Find a model, command or thread" value={words} onInput={(e) => setWords(e.currentTarget.value)} />
        {found ? (
          <div class="sw-found">
            <Group title="Models" more={found.more.models}>
              {found.models.map((m) => (
                <Row key={`${m.agent.name} ${m.model.id}`} off={m.why !== undefined} says={m.why ?? m.agent.name} onPress={() => { choose(toModel(m.model, toAgent(m.agent, now.runs))); setWords(""); panel.current?.querySelector("input")?.focus(); }}>
                  <Logo agent={m.agent.name} /><span class="cut">{m.model.label} <small>{m.model.rule ?? m.model.about}</small></span>
                </Row>
              ))}
            </Group>
            <Group title="Commands" more={found.more.commands}>
              {found.commands.map((c) => <Row key={c.name} says={c.about} onPress={() => onCommand(c)}><span class="cut">{c.name}</span></Row>)}
            </Group>
            <Group title="Threads" more={found.more.threads}>
              {found.threads.map((t) => <Row key={t.thread} says={t.project} onPress={() => onThread(t.thread)}><Logo agent={t.agent} /><span class="cut">{t.title}</span></Row>)}
            </Group>
            <p class="sw-none" role="status">{found.models.length + found.commands.length + found.threads.length === 0 ? "Nothing here has that name." : ""}</p>
          </div>
        ) : (
          <>
            <fieldset disabled={now.closed !== undefined}>
              <legend>Agent</legend>
              {agents.map((a) => <Pick key={a.name} name="agent" on={a.name === to.agent} runs={a.name === now.runs.agent} not={whyNot(a, today)} onPick={() => choose(toAgent(a, now.runs))}><Logo agent={a.name} />{a.name}</Pick>)}
            </fieldset>
            <fieldset disabled={now.closed !== undefined}>
              <legend>Model</legend>
              {models.map((m) => <Pick key={m.id} name="model" on={m.id === to.model} runs={to.agent === now.runs.agent && m.id === now.runs.model} not={whyNot(m, today)} onPick={() => choose(toModel(m, to))}>{m.label}</Pick>)}
              {agent && agent.more > 0 && <span class="sw-more">{agent.more} more: type a name</span>}
            </fieldset>
            {model && model.efforts.length > 0 && (
              <fieldset disabled={now.closed !== undefined}>
                <legend>Effort</legend>
                {model.efforts.map((e) => <Pick key={e} name="effort" on={e === to.effort} runs={same({ ...to, effort: e }, now.runs)} onPick={() => choose({ ...to, effort: e })}>{e}</Pick>)}
              </fieldset>
            )}
            <p class="sw-about">{model?.rule ? `Your rule: ${model.rule}` : model?.about}</p>
            {why.length > 0 && <p class="sw-about">Can’t be chosen: {why.join(", ")}.</p>}
            <div class="sw-go">
              <div role="status">
                {plan.says !== "" && <p>{plan.says}</p>}
                {plan.also.map((line) => <p key={line} class="sw-also">{line}</p>)}
              </div>
              <button class={may ? "b pri" : "b"} disabled={!may}>{plan.does === "message" ? `Choose ${to.agent}` : "Switch"}</button>
              {plan.yes !== undefined && <label class="sw-yes"><input type="checkbox" checked={yes} onChange={(e) => setYes(e.currentTarget.checked)} /> {plan.yes}</label>}
            </div>
            {rows.map((r) => <Row key={r.act} off={r.off === true} says={r.says} onPress={() => onAct(r.act)}>{r.label}</Row>)}
          </>
        )}
      </form>
    </div>
  );
}

function Pick({ name, on, runs, not, onPick, children }: { name: string; on: boolean; runs: boolean; not?: string | undefined; onPick: () => void; children: ComponentChildren }) {
  return (
    <label class="sw-pick" title={not}>
      <input type="radio" name={`sw-${name}`} checked={on} disabled={not !== undefined} onChange={onPick} />
      {children}
      {runs && !on && <span class="hidden">, runs now</span>}
    </label>
  );
}

/** One that can't be pressed is still reached, so that its reason is read. */
function Row({ off = false, says, onPress, children }: { off?: boolean; says?: string | undefined; onPress: () => void; children: ComponentChildren }) {
  return <button type="button" class="sw-row" aria-disabled={off ? "true" : undefined} onClick={() => !off && onPress()}>{children}<span class="sw-says">{says}</span></button>;
}

function Group({ title, more, children }: { title: string; more: number; children: ComponentChildren[] }) {
  if (children.length === 0) return null;
  return <section aria-label={title}><h3>{title}</h3>{children}{more > 0 && <p class="sw-none">{more} more. Type more of the name.</p>}</section>;
}

/** Above the message box: a switch that waits, runs or failed (the server has it), or an agent chosen for this message (only this box has it). */
export function Chosen({ to, at, from, error, models, onBack }: { to: Choice; at: "waits" | "going" | "message" | "failed"; from: string; error?: string; models?: AgentOf["models"]; onBack?: () => void }) {
  const name = nameOf(to, models);
  const [says, why] =
    at === "message" ? [`${to.agent} takes over with this message`, name]
    : at === "going" ? [`Switching to ${name}`, ""]
    : at === "waits" ? [`Switch to ${name}`, `when ${from} is done`]
    : [`Not switched to ${name}`, error ?? ""];
  return (
    <div class="sw-chosen" role={at === "failed" ? "alert" : "status"}>
      <Logo agent={to.agent} />
      <span class="cut">{says}</span>
      <span class={at === "failed" ? "why bad" : "why"}>{why}</span>
      {onBack && at !== "going" && <button type="button" class="b" onClick={onBack}>{at === "failed" ? "Close" : at === "message" ? `Stay with ${from}` : "Take it back"}</button>}
    </div>
  );
}
