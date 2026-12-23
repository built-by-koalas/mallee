// What the address says is open. Real addresses, so that Back, a bookmark and a second window work.
import type { ThreadId } from "./wire.ts";

export type Route =
  | { at: "list"; project?: string }
  | { at: "thread"; thread: ThreadId }
  | { at: "changes"; thread: ThreadId }
  | { at: "new"; project?: string }
  /** `thread`: the one whose question is open there */
  | { at: "inbox"; thread?: ThreadId }
  | { at: "usage" }
  | { at: "start" };

export function route(path: string): Route {
  const [, kind, first, second] = path.split("/");
  const name = first === undefined ? undefined : decoded(first);
  switch (kind) {
    case "t":
      return name ? { at: second === "changes" ? "changes" : "thread", thread: name } : { at: "list" };
    case "p":
      return name === undefined ? { at: "list" } : { at: "list", project: name };
    case "new":
      return name === undefined ? { at: "new" } : { at: "new", project: name };
    case "inbox":
      return name ? { at: "inbox", thread: name } : { at: "inbox" };
    case "usage":
    case "start":
      return { at: kind };
    default:
      return { at: "list" };
  }
}

export function href(to: Route): string {
  switch (to.at) {
    case "thread":
      return `/t/${encodeURIComponent(to.thread)}`;
    case "changes":
      return `/t/${encodeURIComponent(to.thread)}/changes`;
    case "list":
      return to.project === undefined ? "/" : `/p/${encodeURIComponent(to.project)}`;
    case "inbox":
      return to.thread === undefined ? "/inbox" : `/inbox/${encodeURIComponent(to.thread)}`;
    case "new":
      return to.project === undefined ? "/new" : `/new/${encodeURIComponent(to.project)}`;
    default:
      return `/${to.at}`;
  }
}

/** The thread a page is about: it is the open one there. In the inbox its question alone is. */
export const threadOf = (to: Route): ThreadId | undefined => (to.at === "thread" || to.at === "changes" || to.at === "inbox" ? to.thread : undefined);

function decoded(name: string): string | undefined {
  try {
    return decodeURIComponent(name);
  } catch {
    return undefined;
  }
}
