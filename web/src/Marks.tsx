// Small signs: icons, an agent's logo, the koala, and the one glyph a thread's state is.
import agy from "../../src/icons/agy.png";
import claude from "../../src/icons/claude.png";
import codex from "../../src/icons/codex.png";
import grok from "../../src/icons/grok.png";
import opencode from "../../src/icons/opencode.png";
import pi from "../../src/icons/pi.png";
import { createContext } from "preact";
import { useContext } from "preact/hooks";
import type { AgentName, RowState } from "./wire.ts";

const PATHS = {
  folder: "M3.5 7.5A2 2 0 0 1 5.5 5.5h4l2 2.5h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z",
  right: "M9.5 6l6 6-6 6",
  updown: "M8 10l4-4 4 4M8 14l4 4 4-4",
  back: "M14.5 6l-6 6 6 6",
  plus: "M12 5v14M5 12h14",
  send: "M12 20V4m-7 7 7-7 7 7",
  close: "M6 6l12 12M18 6L6 18",
  tick: "M5 12.5l4.5 4.5L19 7.5",
  inbox: "M4 13.5l2.2-7.2A2 2 0 0 1 8.1 5h7.8a2 2 0 0 1 1.9 1.3L20 13.5V18a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18zM4 13.5h4.5l1 2h5l1-2H20",
  usage: "M5 19v-6M12 19V5M19 19v-9",
  stack: "M12 4l8.5 4.5L12 13 3.5 8.5zM3.5 12.5L12 17l8.5-4.5M3.5 16.5L12 21l8.5-4.5",
  sidebar: "M6 4.5h12a3 3 0 0 1 3 3v9a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3v-9a3 3 0 0 1 3-3zM9.5 4.5v15",
  sun: "M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM12 2.8v2.4M12 18.8v2.4M2.8 12h2.4M18.8 12h2.4M5.5 5.5l1.7 1.7M16.8 16.8l1.7 1.7M5.5 18.5l1.7-1.7M16.8 7.2l1.7-1.7",
  person: "M16 8a4 4 0 1 1-8 0 4 4 0 0 1 8 0zM4.5 20.5c1-4 4-5.5 7.5-5.5s6.5 1.5 7.5 5.5",
  find: "M17 10.5a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0zM15.5 15.5L20 20",
  dots: "M6 12h.01M12 12h.01M18 12h.01",
  photo: "M4 7h3l2-2h6l2 2h3v12H4zM12 10a3 3 0 100 6 3 3 0 000-6z",
  pencil: "M16 4.5l3.5 3.5L8.5 19H5v-3.5z",
  pin: "M9 4h6l-1 6 3 3.5H7L10 10zM12 13.5V20",
  bell: "M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 1.5h-15zM10 20.5h4",
  box: "M4 8h16v11a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1zM3 4.5h18V8H3zM10 12h4",
  stop: "M9 7h6a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2z",
  unseen: "M4 12s3-5.5 8-5.5S20 12 20 12s-3 5.5-8 5.5S4 12 4 12zM5 19L19 5",
  keys: "M5.5 6.5h13A2.5 2.5 0 0 1 21 9v6a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 15V9a2.5 2.5 0 0 1 2.5-2.5zM7 10.5h.01M11 10.5h.01M15 10.5h.01M8.5 14h7",
  laptop: "M5.5 5.5h13a1 1 0 0 1 1 1V16h-15V6.5a1 1 0 0 1 1-1zM2.5 18.5h19",
  // the work, at the right: the sidebar mirrored
  work: "M6 4.5h12a3 3 0 0 1 3 3v9a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3v-9a3 3 0 0 1 3-3zM14.5 4.5v15",
  agents: "M12 4a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5zM6 15a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5zM18 15a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5zM12 9v3M6 15v-3h12v3",
  command: "M5.5 4.5h13a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2v-11a2 2 0 0 1 2-2zM7 9l3 3-3 3M12.5 15H17",
  changes: "M12 3.5v11M6.5 9h11M6.5 20h11",
  plan: "M10 6h10M10 12h10M10 18h10M4 6l1 1 2-2M4 12l1 1 2-2M4 18l1 1 2-2",
  pause: "M8.5 5v14M15.5 5v14",
  play: "M8 5.5v13L19 12z",
  copy: "M9 9h9a1.5 1.5 0 0 1 1.5 1.5v8A1.5 1.5 0 0 1 18 20h-7.5A1.5 1.5 0 0 1 9 18.5zM5.5 15H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h9a1 1 0 0 1 1 1v.5",
  open: "M14 4.5h5.5V10M19.5 4.5L11 13M18 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10",
  expand: "M14 4.5h5.5V10M19.5 4.5L13.5 10.5M10 19.5H4.5V14M4.5 19.5l6-6",
  // (a page with its heading and words)
  canvas: "M5.5 6h9M5.5 11h13M5.5 15h13M5.5 19h8",
  chat: "M4.5 6.5a2 2 0 0 1 2-2h11a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H10l-5.5 3.5z",
  mode: "M12 3.5l7 3v5c0 4.5-3 7.5-7 9-4-1.5-7-4.5-7-9v-5z",
  effort: "M4.5 17a8 8 0 1 1 15 0M12 15l4-4.5",
  files: "M7 3.5h7l5 5V19a1.5 1.5 0 0 1-1.5 1.5h-10.5A1.5 1.5 0 0 1 5.5 19V5A1.5 1.5 0 0 1 7 3.5zM14 3.5V8.5h5",
  ring: "M12 4.5a7.5 7.5 0 1 1 0 15 7.5 7.5 0 0 1 0-15z",
  wrap: "M4 6h16M4 12h13a3 3 0 0 1 0 6h-4M15.5 15.5L13 18l2.5 2.5M4 18h5",
  columns: "M5 4.5h14a1.5 1.5 0 0 1 1.5 1.5v12a1.5 1.5 0 0 1-1.5 1.5H5A1.5 1.5 0 0 1 3.5 18V6A1.5 1.5 0 0 1 5 4.5zM12 4.5v15",
} as const;

export function Icon({ of }: { of: keyof typeof PATHS }) {
  return (
    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
      <path d={PATHS[of]} />
    </svg>
  );
}

const LOGOS: Record<string, string> = { agy, claude, codex, grok, opencode, pi };
/** Too pale for a light ground. */
const PALE = new Set(["grok", "opencode", "pi"]);

export function Logo({ agent }: { agent: AgentName }) {
  const src = LOGOS[agent];
  return src ? <img class={PALE.has(agent) ? "logo pale" : "logo"} src={src} alt="" /> : <span class="logo" />;
}

export function Koala({ thinks }: { thinks: boolean }) {
  const live = useContext(Live);
  return <span class={thinks && live ? "koala thinks" : "koala"} aria-hidden="true" />;
}

const STATES: Record<RowState, { sign: string; says: string } | undefined> = {
  asks: { sign: "◆", says: "waits for you" },
  working: { sign: "●", says: "working" },
  unread: { sign: "✓", says: "done, not looked at yet" },
  failed: { sign: "✕", says: "failed" },
  idle: undefined,
};

/** Whether what is shown is so now: without a connection an agent was working, as far as anybody knows. */
export const Live = createContext(true);

export function Glyph({ state, held }: { state: RowState; /** by a stop of all agents */ held?: boolean | undefined }) {
  const live = useContext(Live);
  const is = !live && state === "working" ? { sign: "●", says: "was working" } : STATES[state];
  if (held && state === "idle") return <span class="glyph held" role="img" aria-label="stopped" title="stopped">■</span>;
  return is ? <span class={`glyph ${state}${!live && state === "working" ? " was" : ""}`} role="img" aria-label={is.says} title={is.says}>{is.sign}</span> : <span class="glyph" aria-hidden="true">{state === "idle" && "○"}</span>;
}
