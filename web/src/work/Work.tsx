// The right side of a thread: who works on it, its command as it runs, what it changed, its plan. Nothing is answered or started here.
import type { ComponentProps, JSX } from "preact";
import { useId, useState } from "preact/hooks";
import { Changes } from "../changes/Changes.tsx";
import { Go } from "../Go.tsx";
import { Markdown } from "../Markdown.tsx";
import { Glyph, Icon, Logo } from "../Marks.tsx";
import { Terminal } from "../pieces/Cards.tsx";
import type { Row } from "../wire.ts";
import { Tip } from "../ui/Tip.tsx";
import type { Entry } from "../world.ts";
import { hold, lastCommand, lastPlan, PANES, toggle, type Pane, type Side } from "./work.ts";
import "./work.css";

const NAMES: Record<Pane, string> = { agents: "Agents", command: "Command", changes: "Changes", plan: "Plan" };

export type WorkProps = ComponentProps<typeof Changes> & {
  entries?: readonly Entry[];
  /** its agent works, and the page hears it */
  live?: boolean;
  /** the thread's own row, then its helpers' */
  agents?: readonly Row[];
  side?: Side;
  onSide?(side: Side): void;
};

export function Work({ entries = [], live = false, agents = [], side, onSide, ...changes }: WorkProps): JSX.Element {
  // (until App.tsx keeps a side: the changes as they were)
  if (!side || !onSide) return <Changes {...changes} />;
  return <Pane {...{ entries, live, agents, side, onSide }} {...changes} />;
}

function Pane({ entries, live, agents, side, onSide, ...changes }: ComponentProps<typeof Changes> & { entries: readonly Entry[]; live: boolean; agents: readonly Row[]; side: Side; onSide(side: Side): void }): JSX.Element {
  const { pane, held } = side;
  const [files, setFiles] = useState(false);
  const onPane = (to: Pane): void => onSide({ ...side, pane: to });
  const id = useId();
  const ran = pane === "command" ? lastCommand(entries) : undefined;
  const plan = pane === "plan" ? lastPlan(entries) : undefined;
  const step = (by: number, from: HTMLElement): void => {
    const next = PANES[(PANES.indexOf(pane) + by + PANES.length) % PANES.length]!;
    onPane(next);
    from.querySelector<HTMLElement>(`[data-pane="${next}"]`)?.focus();
  };
  return (
    <section class="wk" aria-label="The work">
      <header class="wk-head">
        <div class="wk-tabs" role="tablist" aria-label="The work" onKeyDown={(e) => {
          const by = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
          if (by) { e.preventDefault(); step(by, e.currentTarget); }
        }}>
          {PANES.map((p) => (
            <Tip key={p} words={NAMES[p]} side="bottom">
              <button type="button" role="tab" class="sign" data-pane={p} id={`${id}-${p}`} aria-selected={p === pane} aria-controls={`${id}-body`} tabIndex={p === pane ? 0 : -1} onClick={() => onPane(p)}>
                <Icon of={p} />
              </button>
            </Tip>
          ))}
        </div>
        {/* after the last sign, so that choosing one moves none */}
        <span class="wk-name" aria-hidden="true">{NAMES[pane]}</span>
        {pane === "changes" && (
          <Tip words="Files" side="bottom">
            <button type="button" class="sign wk-files" aria-pressed={files} onClick={() => setFiles(!files)}><Icon of="files" /></button>
          </Tip>
        )}
        <Tip words="Hold" side="bottom">
          <button type="button" class="sign wk-hold" aria-pressed={held} onClick={() => onSide(hold(side, changes.thread))}><Icon of={held ? "play" : "pause"} /></button>
        </Tip>
        <Tip words="Close the work" side="bottom">
          <button type="button" class="sign wk-close" onClick={() => onSide(toggle(side, changes.thread))}><Icon of="close" /></button>
        </Tip>
      </header>
      <div class="wk-body" id={`${id}-body`} role="tabpanel" aria-labelledby={`${id}-${pane}`} tabIndex={0}>
        {pane === "agents" ? <Agents rows={agents} />
          : pane === "changes" ? <Changes {...changes} files={files} />
          : pane === "plan" ? plan ? <Markdown text={plan} /> : <p class="wk-none">No plan in this thread.</p>
          : ran ? <Terminal key={ran.turn.n} turn={ran.turn} command={ran.command} running={ran.turn.status === "running" || (live && ran.turn.status === "")} />
          : <p class="wk-none">No command yet.</p>}
      </div>
    </section>
  );
}

/** As the terminal's right panel: the thread's agent, under it its helpers, each with how it is and what it does. */
function Agents({ rows }: { rows: readonly Row[] }): JSX.Element {
  if (rows.length === 0) return <p class="wk-none">No agents here.</p>;
  return (
    <ul class="wk-agents">
      {rows.map((a) => (
        <li key={a.thread}>
          <Go class="wk-agent" to={{ at: "thread", thread: a.thread }}>
            <Glyph state={a.state} held={a.held} /><Logo agent={a.agent} />
            <b>{a.name || a.title}</b> <small>{a.agent}{a.model && ` · ${a.model}`}</small>
            <span class="wk-task">{a.asks ?? a.doing}</span>
          </Go>
        </li>
      ))}
    </ul>
  );
}
