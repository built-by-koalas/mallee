import { useId, useState } from "preact/hooks";
import { Markdown } from "../Markdown.tsx";
import type { AgentName, Turn } from "../wire.ts";
import { became } from "./plan.ts";
import "./turns.css";

const isLong = (plan: string): boolean => plan.length > 1500 || plan.split("\n").length > 18;

/** A plan an agent gave, in the conversation. Where it waits for a word, the question card shows it whole. */
export function Plan({ turn, agent }: { turn: Turn; agent: AgentName }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const plan = turn.plan ?? "";
  if (plan === "") return null;
  const long = isLong(plan);
  const is = became(turn);
  return (
    <section class="t-card" aria-label={`The plan of ${agent}`}>
      <p class="t-head"><span class={is === "approved" ? "t-ok" : undefined} aria-hidden="true">{is === "approved" ? "✓" : "○"}</span> {agent}’s plan{is && ` · ${is}`}</p>
      <div id={id} class={long && !open ? "t-plan t-folded" : "t-plan"} onFocusIn={() => long && setOpen(true)}><Markdown text={plan} /></div>
      {long && <button type="button" class="t-more" aria-expanded={open} aria-controls={id} onClick={() => setOpen(!open)}>{open ? "Show less" : "Show the whole plan"}</button>}
    </section>
  );
}
