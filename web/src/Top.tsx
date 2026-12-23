import type { ComponentChildren } from "preact";
import { Go } from "./Go.tsx";
import { turnList } from "./looks.ts";
import { Icon } from "./Marks.tsx";
import type { Route } from "./route.ts";

/** The line at the head of every page: its one `h1`, and in a narrow window the way back. */
export function Top(props: { title: string; back?: Route; pic?: ComponentChildren; who?: ComponentChildren; children?: ComponentChildren }) {
  return (
    <header class="top">
      <button type="button" class="tic show" aria-label="Show the list" title="Show the list" onClick={turnList}><Icon of="sidebar" /></button>
      <Go class="back" to={props.back ?? { at: "list" }} label="Back"><Icon of="back" /></Go>
      {props.pic}
      <div class="title">
        <h1 tabIndex={-1} title={props.title}>{props.title}</h1>
        {props.who !== undefined && <span class="who"><span class="wide">· </span>{props.who}</span>}
      </div>
      <span class="space" />
      {props.children}
    </header>
  );
}
