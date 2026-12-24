// Made-up agents, rules and limits for the panel: its tests, and its looks in `?sample=shop`. The words are mallee's own. In no built page.
import type { ThreadId } from "../wire.ts";
import { type Open } from "../world.ts";
import type { AgentOf, Choice, ModelOf } from "./logic.ts";
import type { Switcher } from "./Panel.tsx";

const model = (id: string, more: Partial<ModelOf> = {}): ModelOf => ({ id, label: id, efforts: ["low", "medium", "high"], usable: true, ...more });
const tomorrow = (hour: number): string => { const d = new Date(); d.setDate(d.getDate() + 1); d.setHours(hour, 0, 0, 0); return d.toISOString(); };
const limit = { usable: false, why: "limit reached: goes on 01:00", until: tomorrow(1) };
const ALL = ["low", "medium", "high", "xhigh", "max"];

export const AGENTS: AgentOf[] = [
  { name: "claude", usable: true, switches: "typed", more: 0, left: { percent: 62, window: "week", as_of: "2026-12-24T05:30:00Z" }, models: [
    model("opus", { label: "Opus", efforts: ALL, about: "The usual first choice: coding and other work in several steps." }),
    model("sonnet", { label: "Sonnet", efforts: ALL, about: "Lighter tasks that are clearly described." }),
    model("haiku", { label: "Haiku", about: "Fast, for simple tasks." }),
    model("fable", { label: "Fable", efforts: ALL, usable: false, why: "your rule: never", rule: "never" }),
  ] },
  { name: "codex", ...limit, switches: "typed", more: 8, models: [model("gpt-6.2-sol", { ...limit, effort: "low", about: "Fast, go-to model for coding and everyday work." }), model("gpt-6-luna", limit)] },
  { name: "agy", usable: true, switches: "restart", more: 0, models: [model("neon", { about: "Hard work in many steps, finished fast." }), model("carbon", { about: "Google's strongest at hard problems that need long thought." }), model("helium", { about: "Fast: everyday tasks, also complex ones, and many at once.", rule: "first choice for ordinary code" })] },
  { name: "grok", usable: true, why: "limit reached, end not known", switches: "restart", more: 59, models: [model("grok-4.7", { default: true, effort: "high", about: "Hard, long work; checks its own results." }), model("grok-4.6", { about: "An older one. For most new work its maker advises 4.7." })] },
  { name: "pi", usable: true, switches: "typed", more: 505, models: [model("kimi-k2", { efforts: [] }), ...Array.from({ length: 8 }, (_, i) => model(`some-model-${i + 1}`, { efforts: [] }))] },
];

const COMMANDS = [{ name: "/compact", about: "claude’s command" }, { name: "/resolve-comments", about: "claude’s skill" }, { name: "/count-stock", about: "claude’s skill" }, { name: "/tell-a-fable", about: "claude’s skill" }];
const THREADS = [
  { thread: "till", title: "Round the till’s totals once, at the end", agent: "claude", project: "shop" },
  { thread: "seeds", title: "Seed packets by season", agent: "codex", project: "shop" },
];

/** `?sample=shop`: a switch that waits (till), one at once (paths), one of a thread without an agent (labels), a restart that may end two programs and fails with neon (watering). */
export function switches(draw: () => void, go: (thread: ThreadId) => void): (open: Open, row?: { parent?: ThreadId }) => Switcher | undefined {
  const runs = new Map<ThreadId, Choice>();
  const doing = new Set<ThreadId>();
  // (a rule of the page has the lists come anew, the other way round)
  let [agents, commands] = [AGENTS, COMMANDS];
  addEventListener("made-up-lists", () => {
    agents = agents.map((a) => ({ ...a, models: a.models.toReversed() })).toReversed();
    commands = commands.toReversed();
    draw();
  });
  const above = new Map<ThreadId, NonNullable<Switcher["above"]>>();
  return ({ thread, state }, row) => {
    if (!state || row?.parent !== undefined) return undefined;
    const its = runs.get(thread) ?? { agent: state.agent, model: state.agent === "agy" ? "carbon" : state.agent === "grok" ? "grok-4.7" : state.model, effort: state.effort };
    const at = state.cut ? "two" as const : thread === "labels" ? "sleeps" as const : state.asks ? "asks" as const : state.starting || above.get(thread)?.at === "going" ? "starting" as const : state.busy ? "works" as const : "rests" as const;
    const goes = (to: Choice): void => {
      above.set(thread, { to, at: "going" });
      setTimeout(() => {
        if (to.model === "neon") above.set(thread, { to, at: "failed", error: "agy didn’t start. carbon goes on." });
        else { above.delete(thread); runs.set(thread, to); }
        draw();
      }, 1500);
    };
    // (done, or stopped by a person: it sends no words, so it goes all the same)
    const waited = above.get(thread);
    if (waited?.at === "waits" && at === "rests") goes(waited.to);
    const now = above.get(thread);
    return {
      now: { runs: its, at, may: its.agent === "opencode" ? "" : state.mode === "auto" ? "auto" : "ask", background: its.agent === "agy" ? 2 : 0, terminal: 0, ...(state.pending !== undefined && { sending: true as const }), ...(doing.has(thread) && { doing: "fork" as const }) },
      agents, commands, threads: THREADS,
      ...(now && { above: now }),
      usage: "codex: limit reached",
      onSwitch: (_, to, plan) => {
        if (plan.does === "now") goes(to);
        else above.set(thread, { to, at: plan.does === "waits" ? "waits" : "message" });
        draw();
      },
      onBack: () => { above.delete(thread); draw(); },
      onAct: (act) => {
        console.log("act", act);
        if (act !== "fork") return;
        doing.add(thread);
        draw();
      },
      onCommand: (c) => console.log("command", c.name),
      onThread: go,
    };
  };
}
