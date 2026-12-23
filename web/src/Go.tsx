import { createContext, type ComponentChildren } from "preact";
import { useContext } from "preact/hooks";
import { href, type Route } from "./route.ts";

export const Going = createContext<(to: Route) => void>(() => {});

/** A real link inside the page: a plain click stays here, any other does what the browser does with links. */
export function Go(props: { to: Route; class?: string; current?: "page" | "true" | false; label?: string; children: ComponentChildren }) {
  const go = useContext(Going);
  return (
    <a
      href={href(props.to)}
      class={props.class}
      aria-current={props.current || undefined}
      aria-label={props.label}
      onClick={(e) => {
        if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
        e.preventDefault();
        go(props.to);
      }}
    >
      {props.children}
    </a>
  );
}
