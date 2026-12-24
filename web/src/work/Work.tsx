// The right side of a thread: its command as it runs, what it changed, its plan. Nothing is answered or started here.
import type { JSX, VNode } from "preact";
import { useId } from "preact/hooks";
import { Markdown } from "../Markdown.tsx";
import { Terminal } from "../pieces/Cards.tsx";
import type { Entry } from "../world.ts";
import { lastCommand, lastPlan, PANES, type Pane } from "./work.ts";
import "./work.css";

const NAMES: Record<Pane, string> = { command: "Command", changes: "Changes", plan: "Plan" };

export interface WorkProps {
  entries: readonly Entry[];
  /** its agent works, and the page hears it */
  live: boolean;
  /** `Changes`, where this thread has any to show */
  changes: VNode | undefined;
  pane: Pane;
  held: boolean;
  onPane(pane: Pane): void;
  onHold(): void;
  onClose(): void;
}

export function Work({ entries, live, changes, pane, held, onPane, onHold, onClose }: WorkProps): JSX.Element {
  const id = useId();
  const ran = pane === "command" ? lastCommand(entries) : undefined;
  const plan = pane === "plan" ? lastPlan(entries) : undefined;
  const step = (by: number, from: HTMLElement): void => {
    const next = PANES[(PANES.indexOf(pane) + by + PANES.length) % PANES.length]!;
    onPane(next);
    from.parentElement?.querySelector<HTMLElement>(`[data-pane="${next}"]`)?.focus();
  };
  return (
    <section class="wk" aria-label="The work">
      <header class="wk-head">
        <div class="wk-tabs" role="tablist" aria-label="The work" onKeyDown={(e) => {
          const by = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
          if (by && e.target instanceof HTMLElement) { e.preventDefault(); step(by, e.target); }
        }}>
          {PANES.map((p) => <button key={p} type="button" role="tab" data-pane={p} id={`${id}-${p}`} aria-selected={p === pane} aria-controls={`${id}-body`} tabIndex={p === pane ? 0 : -1} onClick={() => onPane(p)}>{NAMES[p]}</button>)}
        </div>
        <button type="button" class="wk-hold" aria-pressed={held} onClick={onHold}>Hold</button>
        <button type="button" class="wk-close" aria-label="Close the work" onClick={onClose}>✕</button>
      </header>
      <div class="wk-body" id={`${id}-body`} role="tabpanel" aria-labelledby={`${id}-${pane}`} tabIndex={0}>
        {pane === "changes" ? changes ?? <p class="wk-none">No changes here.</p>
          : pane === "plan" ? plan ? <Markdown text={plan} /> : <p class="wk-none">No plan in this thread.</p>
          : ran ? <Terminal key={ran.turn.n} turn={ran.turn} command={ran.command} running={ran.turn.status === "running" || (live && ran.turn.status === "")} />
          : <p class="wk-none">No command yet.</p>}
      </div>
    </section>
  );
}
