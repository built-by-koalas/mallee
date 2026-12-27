// What the address says is open. Real addresses, so that Back, a bookmark and a second window work.
import type { ThreadId } from "./wire.ts";

export type Route =
  | { at: "list"; project?: string; design?: string }
  | { at: "thread"; thread: ThreadId }
  | { at: "changes"; thread: ThreadId; file?: string; line?:number }
  | { at: "new"; project?: string; machine?: string }
  /** `thread`: the one whose question is open there */
  | { at: "inbox"; thread?: ThreadId }
  | { at: "build"; thread?: ThreadId }
  | { at: "apps"; app?: string; page?: string }
  | { at: "machines" }
  | { at: "usage" }
  | { at: "start" };

export function route(path: string): Route {
  const [, kind, first, second, third, fourth] = path.split("/");
  const name = first === undefined ? undefined : decoded(first);
  switch (kind) {
    case "t": {
      if (!name) return { at: "list" };
      if (second !== "changes") return { at: "thread", thread: name };
      const file = third === undefined || third === "" ? undefined : decoded(third);
      return { at: "changes", thread: name, ...(file !== undefined && { file }), ...(file&&fourth&&/^[1-9]\d*$/.test(fourth)&&{line:Number(fourth)}) };
    }
    case "p":
      const design=second==="design"&&third&&decoded(third);
      if(name&&design)return {at:"list",project:name,design};
      return name === undefined ? { at: "list" } : { at: "list", project: name };
    case "new":
      return name === undefined ? { at: "new" } : { at: "new", project: name, ...(second && {machine:decoded(second) ?? second}) };
    case "build":
      return name ? { at: "build", thread:name } : { at:"build" };
    case "inbox":
      return name ? { at: "inbox", thread: name } : { at: "inbox" };
    case "apps":
      return { at: "apps", ...(name && { app: name }), ...(second && { page: second }) };
    case "machines":
    case "usage":
    case "start":
      return { at: kind };
    default:
      return { at: "list" };
  }
}

export function href(to: Route): string {
  switch (to.at) {
    case "apps":
      return to.app ? `/apps/${encodeURIComponent(to.app)}${to.page ? "/" + encodeURIComponent(to.page) : ""}` : "/apps";
    case "thread":
      return `/t/${encodeURIComponent(to.thread)}`;
    case "changes":
      return to.file === undefined ? `/t/${encodeURIComponent(to.thread)}/changes` : `/t/${encodeURIComponent(to.thread)}/changes/${encodeURIComponent(to.file)}${to.line?"/"+to.line:""}`;
    case "list":
      return to.project === undefined ? "/" : `/p/${encodeURIComponent(to.project)}` + (to.design?"/design/"+encodeURIComponent(to.design):"");
    case "build":
      return to.thread ? `/build/${encodeURIComponent(to.thread)}` : "/build";
    case "inbox":
      return to.thread === undefined ? "/inbox" : `/inbox/${encodeURIComponent(to.thread)}`;
    case "new":
      return to.project === undefined ? "/new" : `/new/${encodeURIComponent(to.project)}${to.machine ? "/" + encodeURIComponent(to.machine) : ""}`;
    default:
      return `/${to.at}`;
  }
}

/** The thread a page is about: it is the open one there. In the inbox its question alone is. */
export const threadOf = (to: Route): ThreadId | undefined => (to.at === "thread" || to.at === "changes" || to.at === "inbox" || to.at === "build" ? to.thread : undefined);

function decoded(name: string): string | undefined {
  try {
    return decodeURIComponent(name);
  } catch {
    return undefined;
  }
}
