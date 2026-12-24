import type { ComponentChildren, VNode } from "preact";
import { Go } from "./Go.tsx";
import { turnList } from "./looks.ts";
import { Icon } from "./Marks.tsx";
import type { Route } from "./route.ts";
import { Tip } from "./ui/Tip.tsx";

/** The line at the head of every page: its one `h1`, and in a narrow window the way back. */
export function Top(props: { title: string; /** what stands around the title */ named?: (h1: VNode) => VNode; back?: Route; pic?: ComponentChildren; who?: ComponentChildren; children?: ComponentChildren }) {
  const h1 = <h1 tabIndex={-1} title={props.title}>{props.title}</h1>;
  return (
    <header class="top">
      <Tip words="Show the list" side="bottom"><button type="button" class="tic show" onClick={turnList}><Icon of="sidebar" /></button></Tip>
      <Tip words="Back" side="bottom"><Go class="back" to={props.back ?? { at: "list" }} label="Back"><Icon of="back" /></Go></Tip>
      {props.pic}
      <div class="title">
        {props.named?.(h1) ?? h1}
        {props.who !== undefined && <span class="who"><span class="wide">· </span>{props.who}</span>}
      </div>
      <span class="space" />
      {props.children}
    </header>
  );
}
