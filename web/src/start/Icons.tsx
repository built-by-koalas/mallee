// Icons used in the first-start page and folder chooser, matching desktop/icons.
import type { JSX } from "preact";

const STROKE = {
  fill: "none",
  stroke: "currentColor",
  "stroke-width": 1.7,
  "stroke-linecap": "round" as const,
  "stroke-linejoin": "round" as const,
};

export function FolderIcon({ small = false }: { small?: boolean }): JSX.Element {
  return (
    <svg class={small ? "ws-ic s" : "ws-ic"} viewBox="0 0 24 24" aria-hidden="true" {...STROKE}>
      <path d="M3.5 7.5A2 2 0 0 1 5.5 5.5h4l2 2.5h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" />
    </svg>
  );
}

export function ChevIcon({ small = false, flip = false }: { small?: boolean; flip?: boolean }): JSX.Element {
  return (
    <svg
      class={small ? "ws-ic s" : "ws-ic"}
      viewBox="0 0 24 24"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      stroke-width="2"
      stroke-linecap="round"
      stroke-linejoin="round"
    >
      <path d={flip ? "M14.5 6l-6 6 6 6" : "M9.5 6l6 6-6 6"} />
    </svg>
  );
}

export function KoalaLarge(): JSX.Element {
  return <span class="ws-koala" aria-hidden="true" />;
}
