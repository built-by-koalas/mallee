// Made-up agents and models for the panel: its tests, and its page of looks. In no built page.
import type { ThreadId } from "../wire.ts";
import { type Open } from "../world.ts";
import type { AgentOf, Choice, ModelOf } from "./logic.ts";
import type { Switcher } from "./Panel.tsx";

const model = (id: string, more: Partial<ModelOf> = {}): ModelOf => ({ id, label: id, efforts: ["low", "medium", "high"], usable: true, ...more });
const tomorrow = (hour: number): string => { const d = new Date(); d.setDate(d.getDate() + 1); d.setHours(hour, 0, 0, 0); return d.toISOString(); };
const limit = { usable: false, why: "limit reached", until: tomorrow(1) };
const ALL = ["low", "medium", "high", "xhigh", "max"];

export const AGENTS: AgentOf[] = [
  { name: "claude", usable: true, switches: "typed", more: 0, models: [
    model("opus", { label: "Opus", efforts: ALL, about: "Made-up words: hard work in several steps." }),
    model("sonnet", { label: "Sonnet", efforts: ALL, about: "Made-up words: everyday code." }),
    model("haiku", { label: "Haiku", about: "Made-up words: small tasks." }),
    model("fable", { label: "Fable", efforts: ALL, usable: false, why: "your rule: never", rule: "never" }),
  ] },
  { name: "codex", ...limit, switches: "typed", more: 8, models: [model("gpt-6.2-sol", { ...limit, effort: "low", about: "Made-up words: for coding." }), model("gpt-6-luna", limit)] },
  { name: "agy", usable: true, switches: "restart", more: 0, models: [model("neon"), model("carbon"), model("helium", { rule: "first choice for ordinary code" })] },
  { name: "pi", usable: true, switches: "typed", more: 505, models: [model("kimi-k2", { efforts: [] }), ...Array.from({ length: 8 }, (_, i) => model(`some-model-${i + 1}`, { efforts: [] }))] },
];

const COMMANDS = [{ name: "/compact", about: "claude’s command" }, { name: "/resolve-comments", about: "claude’s skill" }, { name: "/count-stock", about: "claude’s skill" }];
const THREADS = [
  { thread: "till", title: "Round the till’s totals once, at the end", agent: "claude", project: "shop" },
  { thread: "seeds", title: "Seed packets by season", agent: "codex", project: "shop" },
];

/** `?sample=shop`: a switch that waits (till), one at once (paths), a restart that may end two programs and fails with neon (watering). */
export function switches(draw: () => void, go: (thread: ThreadId) => void): (open: Open, row?: { parent?: ThreadId }) => Switcher | undefined {
  const runs = new Map<ThreadId, Choice>();
  const above = new Map<ThreadId, NonNullable<Switcher["above"]>>();
  return ({ thread, state }, row) => {
    if (!state || row?.parent !== undefined) return undefined;
    const its = runs.get(thread) ?? { agent: state.agent, model: state.agent === "agy" ? "carbon" : state.model, effort: state.effort };
    const at = state.asks ? "asks" as const : state.starting || above.get(thread)?.at === "going" ? "starting" as const : state.busy ? "works" as const : "rests" as const;
    const now = above.get(thread);
    const works = at === "works";
    const first = { says: `stop ${its.agent} first`, off: true as const };
    return {
      now: { runs: its, at, mode: state.mode, background: its.agent === "agy" ? 2 : 0, terminal: 0 },
      agents: AGENTS, commands: COMMANDS, threads: THREADS,
      ...(now && { above: now }),
      rows: [
        ...(works ? [{ act: "stop" as const, label: "Stop" }] : []),
        { act: "compact", label: "Compact", ...(works && { says: `when ${its.agent} is done` }) },
        { act: "fresh", label: "New conversation", ...(works && first) },
        { act: "fork", label: "Fork to a helper", ...(works && first) },
        { act: "review", label: "Review changes" },
        { act: "usage", label: "Usage", says: "codex: limit reached" },
        { act: "commands", label: `${its.agent}’s commands and skills`, says: "/" },
      ],
      onSwitch: (_, to, plan) => {
        above.set(thread, { to, at: plan.does === "waits" ? "waits" : plan.does === "message" ? "message" : "going" });
        if (plan.does === "now") setTimeout(() => {
          if (to.model === "neon") above.set(thread, { to, at: "failed", error: "agy didn’t start. carbon goes on." });
          else { above.delete(thread); runs.set(thread, to); }
          draw();
        }, 1500);
        draw();
      },
      onBack: () => { above.delete(thread); draw(); },
      onAct: (act) => console.log("act", act),
      onCommand: (c) => console.log("command", c.name),
      onThread: go,
    };
  };
}
