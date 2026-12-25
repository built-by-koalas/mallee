import {useEffect, useRef, useState} from "preact/hooks";
import type {AppFactory, AppHistory} from "./wire.ts";

type Node = AppFactory["steps"][number] & Partial<Pick<AppHistory["stages"][number], "attempts" | "passed" | "current">>;

export function Workflow({steps, waiting = false}: {steps: Node[]; waiting?: boolean}) {
  const [selected, select] = useState<string>();
  const viewport = useRef<HTMLDivElement>(null);
  const current = steps.findIndex(s => s.current);
  const inspected = steps.find(s => s.id === selected);
  const edges = steps.flatMap((s, from) => {
    const to = steps.findIndex(t => t.id === s.back);
    if (to < 0 || to >= from || (s.action !== "review" && s.action !== "require")) return [];
    return [{from, to, label: s.action === "review" ? "Send back" : "Fail"}];
  });
  useEffect(() => {
    const box = viewport.current;
    const active = box?.querySelector<HTMLButtonElement>('[aria-current="step"]');
    if (!box || !active) return;
    const center = () => { box.scrollLeft = active.offsetLeft - (box.clientWidth - active.offsetWidth) / 2; };
    center();
    const resize = new ResizeObserver(center);
    resize.observe(box);
    return () => resize.disconnect();
  }, [current]);

  return <div class="workflow">
    <div class="flow-viewport" ref={viewport} role="region" aria-label="Workflow graph" tabIndex={0}
      onPointerDown={e => {
        if (e.pointerType === "mouse" && e.button === 0 && e.target === e.currentTarget.firstElementChild)
          e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={e => {
        if (e.pointerType === "mouse" && e.currentTarget.hasPointerCapture(e.pointerId))
          e.currentTarget.scrollLeft -= e.movementX;
      }}>
      <div class="flow-track" style={{"--track-width": steps.length*166+"px","--steps": steps.length, "--rail-height": (edges.length * 26 + 14)+"px"}}>
        {steps.map((s,i) => {
          const state = s.current ? waiting ? "Review" : "Current" : s.passed ? "Passed" : s.attempts === undefined ? "Step" : "Pending";
          const edge = edges.find(e => e.from === i);
          const role = ["claude","pi","codex"].includes(s.action) ? s.owner+" · "+s.action : s.owner;
          return <button key={s.id} class="flow-node" data-state={state}
            aria-current={s.current ? "step" : undefined} aria-pressed={selected===s.id}
            onClick={() => select(selected === s.id ? undefined : s.id)}>
            <span class="flow-meta"><span>{String(i+1).padStart(2,"0")}</span>
              <span>{s.passed ? "✓ " : s.current ? "● " : ""}{state}</span></span>
            <strong>{s.title}</strong>
            <small>{role}{(s.attempts ?? 0)>1 && " · ×"+s.attempts}</small>
            {edge && <span class="flow-destination">{edge.label} ↩ {edge.to+1}</span>}
          </button>;
        })}
        {edges.map(({from,to,label},i) => <div key={from} class="flow-return"
          style={{left: (to+.5)*100/steps.length+"%", width: (from-to)*100/steps.length+"%", height:(i+1)*26, bottom:(edges.length-i-1)*26+14}}>
          <span aria-label={steps[from]!.title+" · "+label+" → "+steps[to]!.title}>{label} ↩ {to+1}</span>
        </div>)}
      </div>
    </div>
    {inspected && <div class="flow-inspect"><strong>{inspected.title} · {inspected.owner}</strong><p>{inspected.text}</p></div>}
  </div>;
}
