import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { leftOf, leftSays, whyNotNamed, type AgentOf } from "./logic.ts";
import "./switch.css";

/** The models a new thread can be given, as the panel's list has them: the agent's own first, then in the server's order,
 *  those that can't be chosen last. Typing finds one. */
export function Models({ agent, value, own, models, onPick, onEscape, onClose }: {
  agent: AgentOf | undefined;
  /** "": the agent's own */
  value: string;
  /** the agent's own model, "" where nobody knows it */
  own: string;
  models: readonly { id: string; label: string }[];
  onPick: (model: string) => void;
  onEscape: () => void;
  /** the keyboard left the list: it stays where it went */
  onClose: () => void;
}) {
  const list = useRef<HTMLDivElement>(null);
  const [words, setWords] = useState("");
  useLayoutEffect(() => {
    // (a finger's keyboard would cover the list)
    (matchMedia("(pointer: coarse)").matches ? list.current : list.current?.querySelector("input"))?.focus();
  }, []);
  const today = new Date();
  const all = [{ id: "", label: "default", about: own, left: agent?.left }, ...models.map(({ id, label }) => {
    const its = agent?.models.find((m) => m.id === id);
    const rule = its?.rule === undefined ? undefined : `Your rule: ${its.rule}`;
    return { id, label: label || id, about: rule ?? its?.about, left: its?.left && leftOf(its.left, agent?.left), why: whyNotNamed(agent, id, today) };
  })];
  const asked = words.toLowerCase().split(/\s+/).filter(Boolean);
  const found = all.filter((m) => { const text = `${m.label} ${m.id} ${m.about ?? ""}`.toLowerCase(); return asked.every((w) => text.includes(w)); });
  const rows = [...found.filter((m) => !("why" in m) || m.why === undefined), ...found.filter((m) => "why" in m && m.why !== undefined)];
  const step = (e: KeyboardEvent, by: 1 | -1): void => {
    const stops = [...(list.current?.querySelectorAll<HTMLElement>("input, button") ?? [])];
    e.preventDefault();
    stops[Math.max(0, Math.min(stops.length - 1, stops.indexOf(e.target as HTMLElement) + by))]?.focus();
  };
  return (
    <div class="sw sw-below" ref={list} role="dialog" aria-label="Models" tabIndex={-1}
      onFocusOut={(e) => { if (e.relatedTarget instanceof Node && !list.current?.contains(e.relatedTarget)) onClose(); }}
      onKeyDown={(e) => {
        if (e.isComposing || e.keyCode === 229) return;
        if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); onEscape(); }
        else if (e.key === "ArrowDown") step(e, 1);
        else if (e.key === "ArrowUp") step(e, -1);
      }}>
      <input class="sw-find" type="text" autocomplete="off" spellcheck={false} aria-label="Find a model" placeholder="Find a model" value={words} onInput={(e) => setWords(e.currentTarget.value)}
        onKeyDown={(e) => { if (e.key !== "Enter") return; e.preventDefault(); if (!e.repeat) list.current?.querySelector<HTMLButtonElement>("button:not([aria-disabled])")?.click(); }} />
      {rows.map((m) => {
        const why = "why" in m ? m.why : undefined;
        return (
          <button key={m.id} type="button" class="sw-row" aria-current={m.id === value ? "true" : undefined} aria-disabled={why === undefined ? undefined : "true"} onClick={() => why === undefined && onPick(m.id)}>
            <span class="cut">{m.label} <small>{[m.about, leftSays(m.left, today)].filter(Boolean).join(" · ")}</small></span>
            <span class="sw-says">{why ?? (m.id === value ? "current" : "")}</span>
          </button>
        );
      })}
      <p class="sw-none" role="status">{rows.length === 0 ? "Nothing here has that name." : ""}</p>
    </div>
  );
}
