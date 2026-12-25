import type { ComponentChildren } from "preact";
import type { AppHistory, AppPage } from "./wire.ts";

type Props = { run: AppHistory; layout: AppPage["layout"]; children?: ComponentChildren };

export function AppRun({ run, layout, children }: Props) {
  const latest = run.artifacts.length - 1;
  const earlier = run.artifacts.slice(0, latest).reverse();
  const progress = run.stages.filter(s => s.passed).length;
  return <section class="app-run">
    <div class="app-line">
      <h3 aria-live="polite">{run.title} · <span class={run.question ? "app-wait" : ""}>{run.status}</span></h3>
      {children}
    </div>
    {run.question && <p class="app-question">{run.question}</p>}
    <div class="app-result">
      <div>
        {run.live != null && <div class="app-live">
          <div class="app-caption">● Live · {run.status}</div>
          <p class="app-copy">{run.live || "Waiting for first words…"}<span aria-hidden="true">▍</span></p>
        </div>}
        {layout !== "timeline" && latest >= 0 && <>
          <div class="app-caption">Latest output · v{latest + 1} {run.producers[latest] && " · " + run.producers[latest]}</div>
          <p class="app-copy">{run.artifacts[latest]}</p>
          {earlier.length > 0 && <details key={layout} open={layout === "evidence"}>
            <summary>Previous versions ({earlier.length})</summary>
            {earlier.map((text,i) => <div key={latest-i}>
              <div class="app-caption">v{latest-i} {run.producers[latest-i-1]}</div>
              <p class="app-copy">{text}</p>
            </div>)}
          </details>}
        </>}
        {run.decisions.length > 0 && <div class="app-decisions">
          <div class="app-caption">Decisions</div>
          {run.decisions.map((decision,i) => <p key={i}>{decision}</p>)}
        </div>}
        {layout === "timeline" && <ol>{run.events.map((event,i) => <li key={i}>{event}</li>)}</ol>}
      </div>
      {layout !== "evidence" && <aside aria-label="Workflow">
        <div class="app-caption">Workflow · {progress} of {run.stages.length}</div>
        <ol class="app-stages">{run.stages.map((s,i) =>
          <li key={i} aria-current={s.current ? "step" : undefined} class={s.passed ? "passed" : ""}>
            <span class="app-mark" aria-label={s.passed ? "Passed" : s.current ? "Current" : "Pending"}>{s.passed ? "✓" : s.current ? "●" : i+1}</span>
            <div><strong>{s.title}</strong><small>{s.owner}{s.provider && " · "+s.provider}{s.attempts > 1 && " · attempt " + s.attempts}</small></div>
          </li>)}</ol>
        {layout !== "timeline" && <details><summary>Activity log</summary><ol>{run.events.map((v,i) => <li key={i}>{v}</li>)}</ol></details>}
      </aside>}
    </div>
  </section>;
}
