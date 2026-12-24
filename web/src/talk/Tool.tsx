import { useState } from "preact/hooks";
import type { Turn } from "../wire.ts";
import { label } from "../words.ts";
import "../pieces/cards.css";
import { bad, head, stateOf, type State as Known } from "./state.ts";
import { Icon } from "../Marks.tsx";
import { Tip } from "../ui/Tip.tsx";

/** How a step stands: what runs or asks is its sign; what went wrong keeps its word. */
export function State({ of }: { of: Known }) {
  if (bad(of)) return <span class="mc-fail">{of}</span>;
  return <Tip words={of}><span class={of === "asks" ? "mc-state asks" : "mc-state"} role="img">{of === "asks" ? "◆" : "●"}</span></Tip>;
}

/** A read, a search or another step as a card: its head, and the body that opens. One that failed stands open. */
export function ToolCard({ turn }: { turn: Turn }) {
  const [open, setOpen] = useState(turn.status === "error");
  const state = stateOf(turn.status, false);
  const { sign, what } = head(label(turn));
  const says = (
    <>
      <span class="mc-icon" aria-hidden="true">{sign}</span>
      <span class="mc-title" title={label(turn)}>{what}</span>
      {state && <State of={state} />}
    </>
  );
  return (
    <div class="mc-card tool" role="group" aria-label={label(turn)}>
      {turn.output
        ? <button type="button" class="mc-head" aria-expanded={open} onClick={() => setOpen(!open)}>{says}<span class="mc-muted fold-sign" aria-hidden="true"><Icon of="right" /></span></button>
        : <div class="mc-head">{says}</div>}
      {open && turn.output && <div class="mc-body"><pre tabIndex={0}>{turn.output}</pre></div>}
    </div>
  );
}
