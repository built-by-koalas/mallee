import { useEffect, useState } from "preact/hooks";
import type { Link } from "./link.ts";
import type { AppAction, AppPage, AppView, LocalApp, AppRow } from "./wire.ts";
import { Go } from "./Go.tsx";
import { session } from "./store.ts";
import { AppRun } from "./AppRun.tsx";
import "./apps.css";

type Props = { app: LocalApp; page: AppPage; up: boolean; ask: Link["ask"] };

export function Records({ app, page, up, ask }: Props) {
  const [data, show] = useState<AppView>();
  const [error, tell] = useState("");
  const [busy, wait] = useState(false);
  const [query, search] = useState("");
  const selectionKey = "apps:selected:" + app.id;
  const [selected, setSelected] = useState(() => session.get(selectionKey) ?? "");
  function select(id: string) {
    session.set(selectionKey, id);
    setSelected(id);
  }
  const [draft, edit] = useState<Extract<AppAction, {op:"create"|"update"}>>();
  const [preview, confirm] = useState<Extract<AppAction, {op:"start"}>>();
  const accept = (v: AppView) => show(old => old && old.revision > v.revision ? old : v);
  useEffect(() => {
    if (!up) return;
    let gone = false;
    let timer: number | undefined;
    async function refresh() {
      const reply = await ask("app_read", {app: app.id});
      if (gone) return;
      if ("result" in reply) accept(reply.result);
      else tell(reply.error);
      const live = "result" in reply && reply.result.rows.some(r => r.history.some(h => h.live != null));
      timer = window.setTimeout(refresh, live ? 75 : 2000);
    }
    void refresh();
    return () => { gone = true; clearTimeout(timer); };
  }, [app.id, ask, up]);

  const matches = (r: AppRow) => [r.title, ...Object.values(r.fields)].join(" ").toLowerCase().includes(query.toLowerCase());
  async function send(action: AppAction) {
    if (busy || !up) return;
    wait(true); tell("");
    const reply = await ask("app_act", {app: app.id, action}, crypto.randomUUID());
    wait(false);
    if ("error" in reply) { tell(reply.error); return; }
    accept(reply.result);
    edit(undefined); confirm(undefined); select(action.id);
    if (action.op === "create" || (action.op === "update" &&
        !reply.result.rows.some(r => r.id === action.id && matches(r)))) search("");
  }
  const rows = data?.rows.filter(matches) ?? [];
  const row = rows.find(r => r.id === selected) ?? rows.find(r => r.history.some(h => h.question)) ?? rows[0];
  const groups = page.layout === "board" ? [...new Set(rows.map(r => r.status))] : [""];
  const item = (r: AppRow) => <button type="button" key={r.id} disabled={busy || !!draft} aria-pressed={row?.id === r.id}
    onClick={() => {select(r.id); confirm(undefined);}} aria-label={r.title+" "+r.status}>
      <strong>{r.title}</strong>
      {page.layout !== "board" && <small class={r.history.some(h=>h.question) ? "app-wait" : ""}>{r.status}</small>}
    </button>;
  const factory = app.factories.find(f => f.id === preview?.factory);
  return <section class="app-data" aria-label={page.title}>
    {page.text && <p>{page.text}</p>}
    {!up && <p role="status">Offline · changes paused</p>}
    {error && <p role="alert">{error}</p>}
    <div class="app-workspace">
    <aside class="app-queue" aria-label="Records">
    <div class="app-tools">
      <input type="search" aria-label="Search records" placeholder="Search records" value={query} onInput={e => {confirm(undefined); search(e.currentTarget.value);}} />
      <button class="b pri" disabled={!up || busy || !!draft} onClick={() => {confirm(undefined); edit({op:"create",id:crypto.randomUUID(),title:"",fields:{}});}}>New record</button>
    </div>
    {!data ? <p>Loading records…</p> : !rows.length ? <div class="app-tools">
      <span>{query ? "No matches" : "No records yet"}</span>
      {query && <button class="b" onClick={() => search("")}>Clear search</button>}
    </div> :
      <div class="app-board">{groups.map(g => <div key={g}>{g && <h3 class={g==="Needs you" ? "app-wait" : ""}>{g} · {rows.filter(r=>r.status===g).length}</h3>}{rows.filter(r => !g || r.status === g).map(item)}</div>)}</div>}
    </aside>
    <div class="app-panel">
    {draft && <form onSubmit={e => { e.preventDefault(); void send(draft); }}>
      <h3>{draft.op==="create" ? "New record" : "Edit record"}</h3>
      <label>Title<input required autoFocus value={draft.title} onInput={e => edit({...draft,title:e.currentTarget.value})} /></label>
      {page.fields.map(k => <label key={k}>{k}<textarea value={draft.fields[k] ?? ""} onInput={e => edit({...draft,fields:{...draft.fields,[k]:e.currentTarget.value}})} /></label>)}
      <button class="b pri" disabled={!up || busy}>Save</button>
      <button class="b" type="button" disabled={busy} onClick={() => edit(undefined)}>Cancel</button>
    </form>}
    {row && !draft && <article>
      <div class="app-line"><h3>{row.title}</h3>
      <button class="b" disabled={busy} onClick={() => {confirm(undefined); edit({op:"update",id:row.id,version:row.version,title:row.title,fields:row.fields});}}>Edit</button>
      {app.factories.filter(f => page.actions.includes(f.id)).map(f => <button class="b" key={f.id} disabled={busy || !up || !row.previews[f.id]}
        onClick={() => {select(row.id); confirm({op:"start",id:row.id,factory:f.id,stamp:row.previews[f.id]!,request:crypto.randomUUID()});}}>Preview {f.title}</button>)}
      </div>
      <dl>{Object.entries(row.fields).map(([k,v]) => <div key={k}><dt>{k}</dt><dd>{v}</dd></div>)}</dl>
      {preview && preview.id === row.id && factory && <div class="app-plan">
        <h3>{factory.title} · {factory.retries} automatic {factory.retries===1?"retry":"retries"}</h3>
        {factory.steps.some(s => ["claude","codex","pi"].includes(s.action)) && <p>The listed agents receive the record, prior results and feedback using your accounts.</p>}
        <ol>{factory.steps.map(s => <li key={s.id}><strong>{s.title}</strong> · {s.owner} · {s.action}<p>{s.text}</p>{s.back && "↩ " + s.back}</li>)}</ol>
        <button class="b pri" disabled={busy || !up} onClick={() => void send(preview)}>Start run</button>
        <button class="b" onClick={() => confirm(undefined)}>Cancel</button>
      </div>}
      {row.unavailable.map(problem => <p role="alert" key={problem}>{problem}</p>)}
      {row.work.map(work => <section key={work.id}>
        <h3>{work.title} · {work.state}</h3>
        <p>{work.branch} · {work.checkout}</p>
        {work.agents.map((agent,i) => {
          const thread=agent.conversation && agent.choice.agent+":"+agent.conversation;
          return <p key={i}>{agent.name} · {agent.choice.agent} {thread && <>
            <Go class="b" to={{at:"thread",thread}}>Open agent</Go>
            <Go class="b" to={{at:"changes",thread}}>Diff</Go>
          </>}</p>;
        })}
        {page.layout!=="evidence" && <ol>{work.steps.map((step,i)=><li key={i}>{step}</li>)}</ol>}
        {page.layout!=="timeline" && work.evidence.map((v,i)=><pre key={i}>{v}</pre>)}
        {work.decisions.map((v,i)=><p key={i}>{v}</p>)}
        {work.state==="Needs you" && <Go class="b" to={{at:"inbox"}}>Review in Inbox</Go>}
      </section>)}
      {row.history.map(h => <AppRun key={h.id} run={h} layout={page.layout}>
        {h.question && <Go class="b pri" to={{at:"inbox"}}>Review in Inbox</Go>}
        {h.active && <button class="b risk" disabled={busy || !up} onClick={() => void send({op:"stop",id:row.id,run:h.id})}>Stop run</button>}
      </AppRun>)}
    </article>}
    </div>
    </div>
  </section>;
}
