import { Records } from "./Records.tsx";
import { useEffect, useState } from "preact/hooks";
import type { Link } from "./link.ts";
import type { LocalApp } from "./wire.ts";
import type { Route } from "./route.ts";
import { Icon } from "./Marks.tsx";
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
        {error ? <p role="alert">{error}</p> : !apps ? <p role="status">{up ? "Loading apps…" : "Offline · Waiting for connection"}</p> :
          !app ? <>
            <div class="app-line app-library-head">
              <h2>Installed apps</h2>
              <Go class="b pri" to={{at:"build"}}><Icon of="plus"/> Build an app</Go>
            </div>
            {route.app && <p role="alert">App unavailable. Choose another installed app.</p>}
            {!apps.length ? <p>Build your first app here or install one with <code>mallee apps install</code>.</p> :
              <nav class="app-library" aria-label="Installed apps">
                {apps.map(a => <Go key={a.id} label={a.name} to={{at:"apps",app:a.id}}>
                  <span class="app-initial" aria-hidden="true">{Array.from(a.name.trim())[0]?.toUpperCase()}</span>
                  <span><strong>{a.name}</strong><small>{a.pages.map(p=>p.title).join(" · ")}</small></span>
                  {a.factories.length > 0 && <span class="app-count">{a.factories.length} {a.factories.length === 1 ? "workflow" : "workflows"}</span>}
                  <Icon of="right"/>
                </Go>)}
              </nav>}
          </> : <>
            <nav class="app-tabs" aria-label="Pages">{app.pages.map(p => <Go key={p.id} to={{ at: "apps", app: app.id, page: p.id }} current={page === p && "page"}>{p.title}</Go>)}</nav>
            <h2 class={page ? "hidden" : ""}>{page?.title ?? "Page unavailable"}</h2>
            {page && (app.permissions.includes("records")
              ? <Records key={app.id + "/" + page.id} {...{app,page,up,ask}} />
              : <p class="app-document">{page.text || "This page is empty."}</p>)}
          </>}
      </div>
    </div>
  </>;
}
