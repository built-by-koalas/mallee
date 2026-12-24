// 060 layer 2 (graph-claude): the talk and its message box, words first. Until they are here, the two as they were.
import type { ComponentProps } from "preact";
import { Composer } from "../Composer.tsx";
import { Thread } from "../Thread.tsx";

export function Talk(props: ComponentProps<typeof Thread>) {
  return <Thread {...props} />;
}

export function Box(props: ComponentProps<typeof Composer>) {
  return <Composer {...props} />;
}
