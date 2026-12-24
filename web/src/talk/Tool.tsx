import { useState } from "preact/hooks";
import type { Turn } from "../wire.ts";
import { label } from "../words.ts";
import "../pieces/cards.css";
import { bad, head, stateOf } from "./state.ts";

/** A read, a search or another step as a card: its head, and the body that opens. One that failed stands open. */
export function ToolCard({ turn }: { turn: Turn }) {
  const [open, setOpen] = useState(turn.status === "error");
  const state = stateOf(turn.status, false);
  const { sign, what } = head(label(turn));
  const says = (
    <>
      <span class="mc-icon" aria-hidden="true">{sign}</span>
      <span class="mc-title" title={label(turn)}>{what}</span>
      {state && <span class={bad(state) ? "mc-fail" : "mc-muted"}>{state}</span>}
    </>
  );
  return (
    <div class="mc-card tool" role="group" aria-label={label(turn)}>
      {turn.output
        ? <button type="button" class="mc-head" aria-expanded={open} onClick={() => setOpen(!open)}>{says}<span class="mc-muted" aria-hidden="true">{open ? "⌄" : "›"}</span></button>
        : <div class="mc-head">{says}</div>}
      {open && turn.output && <div class="mc-body"><pre tabIndex={0}>{turn.output}</pre></div>}
    </div>
  );
}
