import { useState } from "preact/hooks";
import type { Box, Desk } from "../desk.ts";
import type { Link } from "../link.ts";
import type { Agent, Row } from "../wire.ts";
import type { Route } from "../route.ts";
import type { Open } from "../world.ts";
import { offered, type Choice, type Now } from "./logic.ts";
import type { Above, Switcher } from "./Panel.tsx";

export interface Around { row: Row | undefined; agents: readonly Agent[] | undefined; threads: readonly Row[] | undefined; go: (to: Route) => void }

/** Those that take "/compact" as a message. */
const COMPACTS: readonly string[] = ["claude", "codex", "opencode", "pi"];

/** The panel over what mallee says. Missing where nothing can be switched: a helper, or a list without what the panel needs. */
export function useSwitcher(open: Open, box: Box, desk: Desk, ask: Link["ask"], { row, agents: told, threads, go }: Around): Switcher | undefined {
  const [refused, setRefused] = useState<{ to: Choice; error: string }>();
  const { thread, state } = open;
  const agents = offered(told ?? []);
  if (!state || !row || row.parent !== undefined || agents.length === 0) return undefined;
  const { target } = state;
  const now: Now = {
    runs: { agent: state.agent, model: state.model, effort: state.effort },
    at: state.cut ? "two" : state.asks ? "asks" : state.sign_in ? "signs" : state.stopping ? "stops" : state.starting || state.switch?.at === "going" ? "starting" : !target ? "sleeps" : state.busy ? "works" : "rests",
    background: state.background, terminal: 0,
    ...(state.pending !== undefined && { sending: true as const }),
    ...(box.text.trim() === "" && { empty: true as const }), ...(box.forks && { doing: "fork" as const }),
  };
  const above: Above | undefined = refused ? { to: refused.to, at: "failed", error: refused.error } : box.chosen && { to: box.chosen.to, at: "message" };
  return {
    now, agents, commands: [], acts: ["stop", ...(COMPACTS.includes(state.agent) ? ["compact" as const] : []), ...(row.koala ? [] : ["fresh" as const, "fork" as const]), "review"],
    threads: (threads ?? []).map((t) => ({ thread: t.thread, title: t.title || t.name, agent: t.agent, project: t.project })),
    ...(above && { above }),
    onSwitch: (from, to, plan, yes) => {
      setRefused(undefined);
      const ends = plan.ends && { ends_programs: true as const };
      if (plan.does === "message") return desk.choose(thread, { to, ...ends, ...(yes && { never_asks: true as const, mode: state.mode }) });
      desk.choose(thread, undefined);
      if (target) void ask("switch", { thread, target, from, to, ...ends }, crypto.randomUUID()).then((t) => {
        if ("error" in t) setRefused({ to, error: t.code === "maybe" ? "Nobody knows whether that arrived. Look at what stands under the message box." : t.error });
      });
    },
    onBack: () => { setRefused(undefined); desk.choose(thread, undefined); },
    onAct: (act) => {
      if (act === "stop") void desk.stop(open);
      else if (act === "compact") desk.compact(open);
      else if (act === "fork") void desk.fork(open);
      else if (act === "review") go({ at: "changes", thread });
      else if (act === "fresh") {
        desk.startsBeside = { ...now.runs, worktree: row.worktree };
        go({ at: "new", project: row.project });
      }
    },
    onCommand: () => {},
    onThread: (to) => go({ at: "thread", thread: to }),
  };
}
