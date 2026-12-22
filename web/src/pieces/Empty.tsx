import type { ComponentChildren, JSX } from "preact";
import "./empty.css";

const WIDTHS = ["me-w1", "me-w2", "me-w3", "me-w4", "me-w5"] as const;

/** A quiet centered message with an optional next step. */
export function Empty(props: { title: string; children?: ComponentChildren }): JSX.Element {
  return (
    <div class="me-empty">
      <div class="me-empty-inner">
        <p class="me-title">{props.title}</p>
        {props.children !== undefined && <div class="me-body">{props.children}</div>}
      </div>
    </div>
  );
}

/** Quiet placeholder rows hidden for the first 300 ms, then still. */
export function Rows(props: { count: number; label: string }): JSX.Element {
  const count = Math.max(0, Math.floor(props.count));
  const indices = Array.from({ length: count }, (_, i) => i);
  return (
    <div class="me-rows" role="status">
      <span class="me-sr">{props.label}</span>
      <div class="me-row-list" aria-hidden="true">
        {indices.map((i) => {
          const width = WIDTHS[i % WIDTHS.length] ?? "me-w1";
          return <div key={i} class={`me-row ${width}`} />;
        })}
      </div>
    </div>
  );
}
