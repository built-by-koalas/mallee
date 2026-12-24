// 060 layer 2 (graph-claude): the talk and its message box, words first. The work between two of the agent's words is one line (work.ts); the box keeps the words' edge.
import type { ComponentProps } from "preact";
import { Composer } from "../Composer.tsx";
import { Thread } from "../Thread.tsx";
import "./talk.css";

export function Talk(props: ComponentProps<typeof Thread>) {
  return <Thread {...props} />;
}

export function Box(props: ComponentProps<typeof Composer>) {
  return <Composer {...props} />;
}
