// Icons used in the first-start and new-thread pages, matching desktop/icons.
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

export function BranchIcon(): JSX.Element {
  return (
    <svg class="ws-ic" viewBox="0 0 24 24" aria-hidden="true" {...STROKE}>
      <circle cx="6.5" cy="5.5" r="2" />
      <circle cx="6.5" cy="18.5" r="2" />
      <circle cx="17.5" cy="7.5" r="2" />
      <path d="M6.5 7.5v9M17.5 9.5c0 4-4 4.5-9 6.5" />
    </svg>
  );
}

export function UpDownIcon(): JSX.Element {
  return (
    <svg class="ws-ic s" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
      <path d="M8 9.5l4-4 4 4M8 14.5l4 4 4-4" />
    </svg>
  );
}

export function KoalaLarge({ thinks = false }: { thinks?: boolean }): JSX.Element {
  return <span class={thinks ? "ws-koala thinks" : "ws-koala"} aria-hidden="true" />;
}
