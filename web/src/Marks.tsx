// Small signs: icons, an agent's logo, the koala, and the one glyph a thread's state is.
import agy from "../../src/icons/agy.png";
import claude from "../../src/icons/claude.png";
import codex from "../../src/icons/codex.png";
import grok from "../../src/icons/grok.png";
import opencode from "../../src/icons/opencode.png";
import pi from "../../src/icons/pi.png";
import type { AgentName, RowState } from "./wire.ts";

const PATHS = {
  folder: "M3.5 7.5A2 2 0 0 1 5.5 5.5h4l2 2.5h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z",
  right: "M9.5 6l6 6-6 6",
  back: "M14.5 6l-6 6 6 6",
  laptop: "M5.5 5.5h13a1 1 0 0 1 1 1V16h-15V6.5a1 1 0 0 1 1-1zM2.5 18.5h19",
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
  return <span class={thinks ? "koala thinks" : "koala"} aria-hidden="true" />;
}

const STATES: Record<RowState, { sign: string; says: string } | undefined> = {
  asks: { sign: "◆", says: "waits for you" },
  working: { sign: "●", says: "working" },
  unread: { sign: "✓", says: "done, not looked at yet" },
  failed: { sign: "✕", says: "failed" },
  idle: undefined,
};

export function Glyph({ state }: { state: RowState }) {
  const is = STATES[state];
  return is ? <span class={`glyph ${state}`} role="img" aria-label={is.says} title={is.says}>{is.sign}</span> : <span class="glyph" />;
}
