import { useState } from "preact/hooks";
import { holds, list, nameOf, wants, type Node } from "./list.ts";
import { Glyph, Icon, Koala } from "./Marks.tsx";
import { Rows } from "./pieces/Empty.tsx";
import { Go } from "./Go.tsx";
import type { Row, ThreadId } from "./wire.ts";

export function Sidebar(props: { threads: readonly Row[] | undefined; project: string | undefined; open: ThreadId | undefined; host: string | undefined; now: Date }) {
  const { threads, open, host, now } = props;
  if (!threads) return <nav class="side" aria-label="Threads"><Rows count={8} label="Reading your threads" /></nav>;
  const all = list(threads, props.project, now);
  // Nothing chosen yet: the project that most wants to be looked at has its threads shown.
  const project = all.projects.some((p) => p.name === props.project) ? props.project : all.projects.toSorted((a, b) => b.threads - a.threads)[0]?.name;
  const shown = project === props.project ? all : list(threads, project, now);
  return (
    <nav class="side" aria-label="Threads">
      {all.koala && (
        <div class="part">
          <ThreadRow node={all.koala} open={open} host={host} depth={0} koala />
        </div>
      )}
      {all.projects.length > 0 && (
        <>
          <h2>Projects</h2>
          <ul>
            {all.projects.map((p) => (
              <li key={p.name}>
                <Go class="row" to={{ at: "list", project: p.name }} current={p.name === project && "true"}>
                  <Icon of="folder" />
                  <span class="name">{p.name || "Other folders"} <span class="count">{p.threads}</span></span>
                  <Glyph state={p.state} />
                </Go>
              </li>
            ))}
          </ul>
          <h2>Threads</h2>
          {shown.days.map((day) => {
            const rows = <ul>{day.threads.map((n) => <li key={n.row.thread}><ThreadRow node={n} open={open} host={host} depth={0} /></li>)}</ul>;
            return day.name === "Earlier" ? (
              <details key={day.name} open={day.threads.some((n) => holds(n, open)) || shown.days.length === 1}>
                <summary class="row"><span class="name">Earlier</span><Icon of="right" /></summary>
                {rows}
              </details>
            ) : (
              <section key={day.name}><h3>{day.name}</h3>{rows}</section>
            );
          })}
        </>
      )}
    </nav>
  );
}

function ThreadRow({ node, open, host, depth, koala = false }: { node: Node; open: ThreadId | undefined; host: string | undefined; depth: number; koala?: boolean }) {
  const [folded, fold] = useState(false);
  const { row, subs } = node;
  const name = koala ? "koala" : nameOf(row);
  return (
    <>
      <div class="line" style={{ paddingLeft: `${depth * 16}px` }}>
        {subs.length > 0 && (
          <button class="fold" aria-expanded={!folded} aria-label={`Helpers of ${name}`} onClick={() => fold(!folded)}>
            <Icon of="right" />
          </button>
        )}
        <Go class={`row thread ${row.state}`} to={{ at: "thread", thread: row.thread }} current={row.thread === open && "page"}>
          {koala && <Koala thinks={row.state === "working"} />}
          <span class="name" title={name}>{name}</span>
          {host !== undefined && row.machine !== host && <span class="count">{row.machine}</span>}
          <Glyph state={folded ? wants(node) : row.state} />
        </Go>
      </div>
      {subs.length > 0 && !folded && (
        <ul class="subs">{subs.map((n) => <li key={n.row.thread}><ThreadRow node={n} open={open} host={host} depth={depth + 1} /></li>)}</ul>
      )}
    </>
  );
}
