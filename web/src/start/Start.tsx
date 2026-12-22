import type { Link } from "../link.ts";
import { Empty } from "../pieces/Empty.tsx";
import { Top } from "../Top.tsx";
import type { Route } from "../route.ts";
import type { Agent } from "../wire.ts";

export interface StartProps {
  /** Missing until the server told them. */
  agents: readonly Agent[] | undefined;
  ask: Link["ask"];
  up: boolean;
  go: (to: Route) => void;
}

// web-start's piece: the very first time. An agent, its sign-in, a folder; then `go({ at: "new", project })`.
export function Start(_: StartProps) {
  return (
    <>
      <Top title="Welcome" />
      <Empty title="No threads yet">Start an agent in a project with <code>mallee</code> in a terminal. Its thread shows here at once.</Empty>
    </>
  );
}
