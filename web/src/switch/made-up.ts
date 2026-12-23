// Made-up agents, rules and limits for the panel: its tests, and its looks in `?sample=shop`. The words are mallee's own. In no built page.
import type { ThreadId } from "../wire.ts";
import { type Open } from "../world.ts";
import type { AgentOf, Choice, Cut, ModelOf, Side } from "./logic.ts";
import type { Switcher } from "./Panel.tsx";

const model = (id: string, more: Partial<ModelOf> = {}): ModelOf => ({ id, label: id, efforts: ["low", "medium", "high"], usable: true, ...more });
const tomorrow = (hour: number): string => { const d = new Date(); d.setDate(d.getDate() + 1); d.setHours(hour, 0, 0, 0); return d.toISOString(); };
const limit = { usable: false, why: "limit reached", until: tomorrow(1) };
const ALL = ["low", "medium", "high", "xhigh", "max"];

export const AGENTS: AgentOf[] = [
  { name: "claude", usable: true, switches: "typed", more: 0, models: [
    model("opus", { label: "Opus", efforts: ALL, about: "The usual first choice: coding and other work in several steps." }),
    model("sonnet", { label: "Sonnet", efforts: ALL, about: "Lighter tasks that are clearly described." }),
    model("haiku", { label: "Haiku", about: "Fast, for simple tasks." }),
    model("fable", { label: "Fable", efforts: ALL, usable: false, why: "your rule: never", rule: "never" }),
  ] },
  { name: "codex", ...limit, switches: "typed", more: 8, models: [model("gpt-6.2-sol", { ...limit, effort: "low", about: "Fast, go-to model for coding and everyday work." }), model("gpt-6-luna", limit)] },
  { name: "agy", usable: true, switches: "restart", more: 0, models: [model("neon", { about: "Hard work in many steps, finished fast." }), model("carbon", { about: "Google's strongest at hard problems that need long thought." }), model("helium", { about: "Fast: everyday tasks, also complex ones, and many at once.", rule: "first choice for ordinary code" })] },
  { name: "grok", usable: true, switches: "restart", more: 59, models: [model("grok-4.7", { default: true, effort: "high", about: "Hard, long work; checks its own results." }), model("grok-4.6", { about: "An older one. For most new work its maker advises 4.7." })] },
  { name: "pi", usable: true, switches: "typed", more: 505, models: [model("kimi-k2", { efforts: [] }), ...Array.from({ length: 8 }, (_, i) => model(`some-model-${i + 1}`, { efforts: [] }))] },
];

const COMMANDS = [{ name: "/compact", about: "claude’s command" }, { name: "/resolve-comments", about: "claude’s skill" }, { name: "/count-stock", about: "claude’s skill" }, { name: "/tell-a-fable", about: "claude’s skill" }];
const THREADS = [
  { thread: "till", title: "Round the till’s totals once, at the end", agent: "claude", project: "shop" },
  { thread: "seeds", title: "Seed packets by season", agent: "codex", project: "shop" },
];

/** `?sample=shop`: a switch that waits (till), one at once (paths), one of a thread without an agent (labels),
 *  with `&two` two agents that have it (`&two=draft`: words stand in the box of the first), a restart that may end two programs and fails with neon (watering). */
export function switches(draw: () => void, go: (thread: ThreadId) => void): (open: Open, row?: { parent?: ThreadId }) => Switcher | undefined {
  const runs = new Map<ThreadId, Choice>();
  const doing = new Set<ThreadId>();
  const asked = new URLSearchParams(location.search).get("two") ?? undefined;
  let error: string | undefined;
  let keeping: string | undefined;
  let cut: Cut | undefined = asked === undefined ? undefined : { id: "s1", sides: [
    { pane: "%1", pid: 7, agent: "agy", model: "carbon", effort: "high", works: false, acted: Date.now() - 300_000 },
    { pane: "%2", pid: 9, agent: "agy", model: "helium", effort: "high", works: true, acted: Date.now() - 20_000 },
  ] };
  const two = (thread: ThreadId, of: Cut): NonNullable<Switcher["two"]> => ({
    cut: of, ...(error !== undefined && { error }), ...(keeping !== undefined && { keeping }),
    onStop: ({ pane }) => {
      const rests = (s: Side): Side => (s.pane === pane ? { ...s, works: false } : s);
      cut = { ...of, sides: [rests(of.sides[0]), rests(of.sides[1])] };
      draw();
    },
    onKeep: (keep) => {
      console.log("keep", JSON.stringify(keep));
      if (asked === "draft" && keep.pane === "%2") error = "Words stand in the other one’s own box. It stays open: send or clear them in its terminal, then choose again.";
      else {
        keeping = keep.pane;
        setTimeout(() => {
          const kept = of.sides.find((s) => s.pane === keep.pane);
          if (kept) runs.set(thread, { agent: kept.agent, model: kept.model, effort: kept.effort });
          cut = keeping = error = undefined;
          draw();
        }, 800);
      }
      draw();
    },
  });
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
    const at = cut ? "two" as const : thread === "labels" ? "sleeps" as const : state.asks ? "asks" as const : state.starting || above.get(thread)?.at === "going" ? "starting" as const : state.busy ? "works" as const : "rests" as const;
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
      ...(now && { above: now }), ...(cut && { two: two(thread, cut) }),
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
