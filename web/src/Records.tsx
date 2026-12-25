import { useEffect, useState } from "preact/hooks";
import type { Link } from "./link.ts";
import type { AppAction, AppPage, AppView, LocalApp, AppRow } from "./wire.ts";
import { Go } from "./Go.tsx";
import { session } from "./store.ts";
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
      timer = window.setTimeout(refresh, 2000);
    }
    void refresh();
    return () => { gone = true; clearTimeout(timer); };
  }, [app.id, ask, up]);

  async function send(action: AppAction) {
    if (busy || !up) return;
    wait(true); tell("");
    const reply = await ask("app_act", {app: app.id, action}, crypto.randomUUID());
    wait(false);
    if ("error" in reply) { tell(reply.error); return; }
    accept(reply.result);
    edit(undefined); confirm(undefined); select(action.id);
    if (action.op === "create") search("");
  }
  const rows = data?.rows.filter(r => [r.title, ...Object.values(r.fields)].join(" ").toLowerCase().includes(query.toLowerCase())) ?? [];
  const row = rows.find(r => r.id === selected);
  const groups = page.layout === "board" ? [...new Set(rows.map(r => r.status))] : [""];
  const item = (r: AppRow) => <button type="button" key={r.id} disabled={busy || !!draft} aria-pressed={selected === r.id}
    onClick={() => {select(r.id); confirm(undefined);}}><strong>{r.title}</strong><small>{r.status}</small></button>;
  const factory = app.factories.find(f => f.id === preview?.factory);
  return <section class="app-data" aria-label={page.title}>
    <p>{page.text}</p>
    {!up && <p role="status">Offline · changes paused</p>}
    {error && <p role="alert">{error}</p>}
    <div class="app-tools">
      <input type="search" aria-label="Search records" placeholder="Search records" value={query} onInput={e => search(e.currentTarget.value)} />
      <button class="b" disabled={!up || busy || !!draft} onClick={() => {confirm(undefined); edit({op:"create",id:crypto.randomUUID(),title:"",fields:{}});}}>New record</button>
    </div>
    {draft && <form onSubmit={e => { e.preventDefault(); void send(draft); }}>
      <label>Title<input required autoFocus value={draft.title} onInput={e => edit({...draft,title:e.currentTarget.value})} /></label>
      {page.fields.map(k => <label key={k}>{k}<textarea value={draft.fields[k] ?? ""} onInput={e => edit({...draft,fields:{...draft.fields,[k]:e.currentTarget.value}})} /></label>)}
      <button class="b" disabled={!up || busy}>Save</button>
      <button class="b" type="button" disabled={busy} onClick={() => edit(undefined)}>Cancel</button>
    </form>}
    {!data ? <p>Loading records…</p> : !rows.length ? <p>{query ? "No matches" : "No records yet"}</p> :
      <div class="app-board">{groups.map(g => <div key={g}>{g && <h3>{g}</h3>}{rows.filter(r => !g || r.status === g).map(item)}</div>)}</div>}
    {row && !draft && <article>
      <h3>{row.title}</h3>
      {Object.entries(row.fields).map(([k,v]) => <p key={k}><strong>{k}</strong> {v}</p>)}
      <button class="b" disabled={busy} onClick={() => {confirm(undefined); edit({op:"update",id:row.id,version:row.version,title:row.title,fields:row.fields});}}>Edit</button>
      {app.factories.filter(f => page.actions.includes(f.id)).map(f => <button class="b" key={f.id} disabled={busy || !up || !row.previews[f.id]}
        onClick={() => confirm({op:"start",id:row.id,factory:f.id,stamp:row.previews[f.id]!,request:crypto.randomUUID()})}>Preview {f.title}</button>)}
      {preview && factory && <div>
        <h3>{factory.title} · {factory.retries} automatic retries</h3>
        {factory.steps.some(s => s.action === "claude") && <p>Claude will receive the record, prior results and feedback using your account.</p>}
        <ol>{factory.steps.map(s => <li key={s.id}>{s.title} · {s.owner} · {s.text} {s.back && "↩ " + s.back}</li>)}</ol>
        <button class="b" disabled={busy || !up} onClick={() => void send(preview)}>Start run</button>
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
      {row.history.map(h => <section key={h.id}>
        <h3>{h.title} · {h.status}</h3>
        {h.active && <button class="b" disabled={busy || !up} onClick={() => void send({op:"stop",id:row.id,run:h.id})}>Stop run</button>}
        {h.status === "Needs you" && <Go class="b" to={{at:"inbox"}}>Review in Inbox</Go>}
        {page.layout !== "evidence" && <ol>{h.events.map((v,i) => <li key={i}>{v}</li>)}</ol>}
        {page.layout !== "timeline" && h.artifacts.map((v,i) => <pre key={i}>{v}</pre>)}
        {h.decisions.map((v,i) => <p key={i}>{v}</p>)}
      </section>)}
    </article>}
  </section>;
}
