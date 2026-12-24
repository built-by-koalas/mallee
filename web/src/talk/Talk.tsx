// 060 layer 2 (graph-claude): the talk and its message box, words first. The work between two of the agent's words is one line (work.ts); the box keeps the words' edge.
import type { ComponentProps } from "preact";
import { useEffect } from "preact/hooks";
import { Composer } from "../Composer.tsx";
import { Thread } from "../Thread.tsx";
import { toLine } from "./Mode.tsx";
import "./talk.css";

export function Talk(props: ComponentProps<typeof Thread>) {
  return <Thread {...props} />;
}

export function Box(props: ComponentProps<typeof Composer>) {
  // A thread that opens gives the line the keyboard, unless it is somewhere already.
  useEffect(() => {
    if (document.activeElement === document.body || document.activeElement?.tagName === "H1") toLine();
  }, []);
  return <Composer {...props} />;
}
