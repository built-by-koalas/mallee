// The right side of a thread: its command as it runs, what it changed, its plan. Nothing is answered or started here.
import type { ComponentProps, JSX } from "preact";
import { useId } from "preact/hooks";
import { Changes } from "../changes/Changes.tsx";
import { Markdown } from "../Markdown.tsx";
import { Terminal } from "../pieces/Cards.tsx";
import type { Entry } from "../world.ts";
import { hold, lastCommand, lastPlan, PANES, toggle, type Pane, type Side } from "./work.ts";
import "./work.css";

const NAMES: Record<Pane, string> = { command: "Command", changes: "Changes", plan: "Plan" };

export type WorkProps = ComponentProps<typeof Changes> & {
  entries?: readonly Entry[];
  /** its agent works, and the page hears it */
  live?: boolean;
  side?: Side;
  onSide?(side: Side): void;
};

export function Work({ entries = [], live = false, side, onSide, ...changes }: WorkProps): JSX.Element {
  // (until App.tsx keeps a side: the changes as they were)
  if (!side || !onSide) return <Changes {...changes} />;
  return <Pane {...{ entries, live, side, onSide }} {...changes} />;
}

function Pane({ entries, live, side, onSide, ...changes }: ComponentProps<typeof Changes> & { entries: readonly Entry[]; live: boolean; side: Side; onSide(side: Side): void }): JSX.Element {
  const { pane, held } = side;
  const onPane = (to: Pane): void => onSide({ ...side, pane: to });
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
        <button type="button" class="wk-hold" aria-pressed={held} onClick={() => onSide(hold(side, changes.thread))}>Hold</button>
        <button type="button" class="wk-close" aria-label="Close the work" onClick={() => onSide(toggle(side, changes.thread))}>✕</button>
      </header>
      <div class="wk-body" id={`${id}-body`} role="tabpanel" aria-labelledby={`${id}-${pane}`} tabIndex={0}>
        {pane === "changes" ? <Changes {...changes} />
          : pane === "plan" ? plan ? <Markdown text={plan} /> : <p class="wk-none">No plan in this thread.</p>
          : ran ? <Terminal key={ran.turn.n} turn={ran.turn} command={ran.command} running={ran.turn.status === "running" || (live && ran.turn.status === "")} />
          : <p class="wk-none">No command yet.</p>}
      </div>
    </section>
  );
}
