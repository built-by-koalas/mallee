import { useState } from "preact/hooks";
import type { Desk } from "../desk.ts";
import type { Link } from "../link.ts";
import type { Told } from "../wire.ts";
import type { Open } from "../world.ts";
import type { Above } from "./Panel.tsx";
import type { TwoProps } from "./Two.tsx";

interface Pressed { id: string; pane?: string; sent?: true; error?: string }

const UNKNOWN = "Nobody knows whether that arrived. If this still stands here, press again.";

/** How a switch stands by what mallee says, whoever chose it, with the ways out: put away, or one of two agents kept. */
export function useStands(open: Open, ask: Link["ask"], desk: Desk): { above?: Above; onBack?: () => void; two?: Omit<TwoProps, "agents" | "stopping"> } {
  const [last, setPressed] = useState<Pressed>();
  const { thread, state } = open;
  const { cut, switch: it, target } = state ?? {};
  const pressed = last && last.id === (cut ?? it)?.id ? last : undefined;
  const press = (now: Pressed, told: () => Promise<Told<"keep" | "take_back">>): void => {
    if (pressed?.sent) return;
    setPressed({ ...now, sent: true });
    // (done, it goes with the state that comes; until then it can't be pressed again)
    void told().then((t) => "error" in t && setPressed((was) => (was?.id === now.id ? { ...now, error: t.code === "maybe" ? UNKNOWN : t.error } : was)));
  };
  const error = pressed?.error === undefined ? {} : { error: pressed.error };
  if (cut) return { two: {
    cut, ...error, ...(pressed?.sent && pressed.pane !== undefined && { keeping: pressed.pane }),
    onKeep: (keep) => press({ id: cut.id, pane: keep.pane }, () => ask("keep", { thread, ...keep }, crypto.randomUUID())),
    onStop: ({ pane, pid, agent }) => void (state && target && desk.stop({ ...open, state: { ...state, target: { ...target, pane, pid, agent } } })),
  } };
  if (!it) return {};
  return {
    above: { to: it.to, at: it.at, ...(it.error !== undefined && { error: it.error }), ...error },
    ...(target && { onBack: () => press({ id: it.id }, () => ask("take_back", { thread, target, id: it.id }, crypto.randomUUID())) }),
  };
}
