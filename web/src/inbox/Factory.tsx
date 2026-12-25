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
      <summary><strong>{q ? "Needs you" : "Factory"}</strong> · <Exact of={run.title} /> · <Exact of={run.goal} /></summary>
      <p><Exact of={run.project} /></p>
      <ol>{run.steps.map((step, i) => (
        <li key={i} aria-current={step.current ? "step" : undefined}>
          {step.passed ? "✓ " : step.skipped ? "Skipped · " : step.current ? "▶ " : ""}
          <Exact of={step.title} /> · <Exact of={step.owner} />
          {step.back && <> · on failure ↩ <Exact of={step.back} /></>}
        </li>
      ))}</ol>
      {q && <>
        <h2><Exact of={q.title} /></h2>
        <p><Exact of={q.question} /></p>
        <p><Exact of={q.why} /></p>
        {q.bound.map((b,i) => <p key={i}><Exact of={b} /></p>)}
        {q.pieces.map((p,i) => <blockquote key={i}><b>{p.what === "artifact" ? "App artifact" : `Agent · ${p.what}`}</b><pre><Exact of={p.text} /></pre></blockquote>)}
        {q.diff && <pre><Exact of={q.diff} /></pre>}
        {q.cut && <p role="alert">Only part of the change is available.</p>}
        <fieldset disabled={!up || !!sent}>
          <legend>Your decision</legend>
          {q.options.map(o => <label key={o.pick}>
            <input type="radio" name={run.id} value={o.pick} checked={pick === o.pick} onChange={() => { enable(false); choose(o.pick); edit(""); }} />
            <Exact of={o.label} /> · <Exact of={o.consequence} />
          </label>)}
          {choice?.needs_reason && <textarea aria-label="Reason" value={reason} onInput={e => edit(e.currentTarget.value)} />}
          {choice && <button type="button" class="b" disabled={!ready || (choice.needs_reason && !reason.trim())} onClick={() => void confirm()}>
            Confirm <Exact of={choice.label} />
          </button>}
        </fieldset>
        {sent && <p role="status">{sent}</p>}
      </>}
    </details>
  );
}
