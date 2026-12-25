import { useEffect, useState } from "preact/hooks";
import { Exact } from "../cards/Exact.tsx";
import type { Link } from "../link.ts";
import type { FactoryRun } from "../wire.ts";

export function useFactories(ask: Link["ask"], up: boolean, open: boolean) {
  const [runs, set] = useState<FactoryRun[]>([]);
  useEffect(() => {
    if (!up) return;
    let left = false;
    let timer: number | undefined;
    const read = async () => {
      const reply = await ask("factory_runs", {});
      if (left) return;
      if ("result" in reply) set(reply.result);
      timer = window.setTimeout(read, open ? 3000 : 15000);
    };
    void read();
    return () => { left = true; clearTimeout(timer); };
  }, [ask, up, open]);
  return runs;
}

export function Factory({ run, ask, up }: { run: FactoryRun; ask: Link["ask"]; up: boolean }) {
  const [pick, choose] = useState<string>();
  const [reason, edit] = useState("");
  const [sent, note] = useState("");
  const [ready, enable] = useState(false);
  const q = run.ask;
  const choice = q?.options.find(o => o.pick === pick);
  useEffect(() => {
    enable(false);
    const timer = window.setTimeout(() => enable(true), 700);
    return () => clearTimeout(timer);
  }, [pick]);
  async function confirm() {
    if (!up || !q || !choice || !ready || sent) return;
    note("Sending…");
    const reply = await ask("factory_answer", { project: run.project, question: q.key, pick: choice.pick, reason }, crypto.randomUUID());
    note("error" in reply ? reply.error : "Answered");
  }
  return (
    <details class="in-factory">
      <summary><strong><Exact of={run.goal} /></strong> · <Exact of={run.title} />{q && <span>Needs you</span>}</summary>
      {q && <div class="in-review">
        <div>
        <h2><Exact of={q.title} /></h2>
        <p><Exact of={q.question} /></p>
        <p><Exact of={q.why} /></p>
        {q.pieces.map((p,i) => <blockquote key={i}><b>{p.what === "artifact" ? "App artifact" : `Agent · ${p.what}`}</b><pre><Exact of={p.text} /></pre></blockquote>)}
        {q.diff && <pre><Exact of={q.diff} /></pre>}
        {q.bound.map((b,i) => <p class="in-bound" key={i}><Exact of={b} /></p>)}
        {q.cut && <p role="alert">Only part of the change is available.</p>}
        </div>
        <fieldset disabled={!up || !!sent}>
          <legend>Your decision</legend>
          {q.options.map(o => <label key={o.pick}>
            <input type="radio" name={run.id} value={o.pick} checked={pick === o.pick} onChange={() => { enable(false); choose(o.pick); edit(""); }} />
            <span><Exact of={o.label} /><small><Exact of={o.consequence} /></small></span>
          </label>)}
          {choice?.needs_reason && <label>Reason<textarea aria-label="Reason" value={reason} onInput={e => edit(e.currentTarget.value)} /></label>}
          {choice && <button type="button" class="b pri" disabled={!ready || (choice.needs_reason && !reason.trim())} onClick={() => void confirm()}>
            Confirm <Exact of={choice.label} />
          </button>}
          {sent && <p role="status">{sent}</p>}
        </fieldset>
      </div>}
      <p><Exact of={run.project} /></p>
      <ol>{run.steps.map((step, i) => (
        <li key={i} aria-current={step.current ? "step" : undefined}>
          {step.passed ? "✓ " : step.skipped ? "Skipped · " : step.current ? "▶ " : ""}
          <Exact of={step.title} /> · <Exact of={step.owner} />
          {step.back && <> · on failure ↩ <Exact of={step.back} /></>}
        </li>
      ))}</ol>
    </details>
  );
}
