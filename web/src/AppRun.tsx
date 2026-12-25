import {Workflow} from "./Workflow.tsx";
import type { ComponentChildren } from "preact";
import type { AppHistory, AppPage } from "./wire.ts";

type Props = { run: AppHistory; layout: AppPage["layout"]; children?: ComponentChildren };

export function AppRun({ run, layout, children }: Props) {
  const latest = run.artifacts.length - 1;
  const earlier = run.artifacts.slice(0, latest).reverse();
  const progress = run.stages.filter(s => s.passed).length;
  const workflow = layout !== "evidence" && <>
      <div class="app-caption flow-caption">Workflow · {progress} of {run.stages.length}</div>
      <Workflow steps={run.stages} waiting={!!run.question}/>
    </>;
  return <section class="app-run">
    <div class="app-line">
      <h3 aria-live="polite">{run.title} · <span class={run.question ? "app-wait" : ""}>{run.status}</span></h3>
      {!run.question && children}
    </div>
    {!run.question && workflow}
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
      {run.question && <div class="app-question">
        <p>{run.question}</p>
        <div class="app-line">{children}</div>
      </div>}
    </div>
    {run.question && workflow}
    <div class="app-log">
      {layout === "board" || layout === "list" ? <details><summary>Activity log</summary><ol>{run.events.map((v,i) => <li key={i}>{v}</li>)}</ol></details> : null}
    </div>
  </section>;
}
