// What the address says is open. Real addresses, so that Back, a bookmark and a second window work.
import type { ThreadId } from "./wire.ts";

export type Route = { at: "list"; project?: string } | { at: "thread"; thread: ThreadId };

export function route(path: string): Route {
  const [, kind, ...rest] = path.split("/");
  const name = decoded(rest.join("/"));
  if (kind === "t" && name) return { at: "thread", thread: name };
  if (kind === "p" && name !== undefined) return { at: "list", project: name };
  return { at: "list" };
}

export function href(to: Route): string {
  if (to.at === "thread") return `/t/${encodeURIComponent(to.thread)}`;
  return to.project === undefined ? "/" : `/p/${encodeURIComponent(to.project)}`;
}

function decoded(name: string): string | undefined {
  try {
    return decodeURIComponent(name);
  } catch {
    return undefined;
  }
}
