import { Records } from "./Records.tsx";
import { useEffect, useState } from "preact/hooks";
import type { Link } from "./link.ts";
import type { LocalApp } from "./wire.ts";
import type { Route } from "./route.ts";
import { Go } from "./Go.tsx";
import { Top } from "./Top.tsx";

export function Apps({ route, ask, up }: { route: Extract<Route, { at: "apps" }>; ask: Link["ask"]; up: boolean }) {
  const [apps, set] = useState<LocalApp[]>();
  const [error, tell] = useState<string>();
  useEffect(() => {
    if (!up) return;
    let gone = false;
    void ask("apps", {}).then(reply => {
      if (gone) return;
      if ("result" in reply) { set(reply.result); tell(undefined); }
      else tell(reply.error);
    });
    return () => { gone = true; };
  }, [up, ask]);
  const app = apps?.find(a => a.id === route.app);
  const page = app?.pages.find(p => p.id === (route.page ?? app.entry));
  return <>
    <Top title={app?.name ?? "Apps"} back={app ? { at: "apps" } : { at: "list" }} />
    <div class="scroll" tabIndex={0} role="region" aria-label="Apps">
      <div class="app-shell">
        {error ? <p role="alert">{error}</p> : !apps ? <p>Loading apps…</p> :
          !app ? <>
            <Go class="b" to={{at:"build"}}>Build an app</Go>
            {route.app && <p>App unavailable.</p>}
            {!apps.length && <p>Inspect a folder with <code>mallee apps inspect</code>, then use <code>mallee apps install</code>.</p>}
            {apps.map(a => <p key={a.id}><Go class="b" to={{ at: "apps", app: a.id }}>{a.name}</Go></p>)}
          </> : <>
            <nav class="app-tabs" aria-label="Pages">{app.pages.map(p => <Go key={p.id} to={{ at: "apps", app: app.id, page: p.id }} current={page === p && "page"}>{p.title}</Go>)}</nav>
            <h2 class={page ? "hidden" : ""}>{page?.title ?? "Page unavailable"}</h2>
            {page && app.permissions.includes("records") && <Records key={app.id + "/" + page.id} {...{app,page,up,ask}} />}
          </>}
      </div>
    </div>
  </>;
}
