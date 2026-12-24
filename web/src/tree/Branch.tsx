// A thread of the list with its helpers under it, and a project with what has folded into it.
import type { JSX } from "preact";
import { useContext, useState } from "preact/hooks";
import { Dots, Named } from "../find/Day.tsx";
import { Go } from "../Go.tsx";
import { holds, nameOf, type Node } from "../list.ts";
import { Glyph, Icon, Koala, Live, Logo } from "../Marks.tsx";
import type { Row, ThreadId } from "../wire.ts";
import { byWorktree, type Trunk } from "./tree.ts";
import "./tree.css";

/** So many of the folded threads are drawn at first, and with each press more. */
const SOME = 50;

interface Look {
  open: ThreadId | undefined;
  host: string | undefined;
}

/** Where a thread's agent works, as New thread says it. */
export const placeOf = (row: Row): string => (row.worktree === "" ? `In ${row.project} itself` : `Own copy of ${row.project}`);

export function Branch({ node, look, depth = 0, koala = false }: { node: Node; look: Look; depth?: number; koala?: boolean }): JSX.Element {
  const { row, subs } = node;
  const { open, host } = look;
  const live = useContext(Live);
  const name = koala ? "koala" : nameOf(row);
  const shown = row.muted && row.state === "unread" ? "idle" : row.state;
  return (
    <>
      <div class="line" style={{ paddingLeft: `${depth * 16}px` }}>
        <Named row={row} where="list"><Go class={`row thread ${shown}`} to={{ at: "thread", thread: row.thread }} current={row.thread === open && "page"}>
          {koala ? <Koala thinks={row.state === "working"} /> : <><Logo agent={row.agent} /><Glyph state={shown} held={row.held} /></>}
          <span class="name" title={name}>
            {name}{koala && row.project !== "" && <span class="count"> {row.project}</span>}
            {row.thread === open && !koala && row.parent === undefined && row.project !== "" && <small title={row.worktree || undefined}>{placeOf(row)}</small>}
          </span>
          {host !== undefined && row.machine !== host && <span class="count">{row.machine}</span>}
          {row.pinned && <span class="count" title="Pinned to the top">pinned</span>}
          {row.muted && <span class="count" title="Muted: no unread mark">muted</span>}
          {!live && shown === "working" && <span class="count">not connected</span>}
          {koala && <Glyph state={shown} held={row.held} />}
        </Go></Named>
        <Dots row={row} />
      </div>
      {subs.length > 0 && <ul>{subs.map((n) => <li key={n.row.thread}><Branch node={n} look={look} depth={depth + 1} /></li>)}</ul>}
    </>
  );
}

function Branches({ nodes, look }: { nodes: Node[]; look: Look }): JSX.Element {
  return <ul>{nodes.map((n) => <li key={n.row.thread}><Branch node={n} look={look} /></li>)}</ul>;
}

/** One project: its name, what wants something in it, and what has folded into it. */
export function Project({ trunk, look, anew }: { trunk: Trunk; look: Look; anew: boolean }): JSX.Element {
  const { branches, done, earlier } = trunk;
  const [unfolded, unfold] = useState(false);
  const [old, setOld] = useState<boolean>();
  const [some, setSome] = useState(SOME);
  const name = trunk.name || "Other folders";
  const shownOld = old ?? earlier.some((n) => holds(n, look.open));
  const shown = byWorktree(unfolded ? [...branches, ...done] : branches);
  // (worktrees in which nothing wants anything: the terminal says how many, and shows them when asked)
  const quiet = new Set([...done, ...earlier].map((n) => n.row.worktree).filter((w) => !branches.some((n) => n.row.worktree === w))).size;
  return (
    <section aria-label={name}>
      <div class="row folder">
        <Icon of="folder" /><h3 class="name" title={name}>{name}</h3>
        {done.length > 0 && <button type="button" class="tr-done" aria-expanded={unfolded} onClick={() => unfold(!unfolded)}>{done.length} done today</button>}
        {trunk.name !== "" && !trunk.again && <Go class="tic tr-new" to={{ at: "new", project: trunk.name }} current={anew && "page"} label={`New thread in ${trunk.name}`}><Icon of="plus" /></Go>}
      </div>
      {shown.map((w) => {
        const asks = w.nodes.filter((n) => n.row.state === "asks").length;
        const unread = w.nodes.filter((n) => n.row.state === "unread" && !n.row.muted).length;
        return (
          <div key={w.name} class="tr-tree" role="group" aria-label={w.name}>
            <div class="row tr-wt">
              <span class="name" title={w.branch ? `${w.name} (${w.branch})` : w.name}>{w.name}{w.branch && <span class="count"> {w.branch}</span>}</span>
              {asks > 0 && <span class="count">{asks} waiting</span>}
              {unread > 0 && <span class="count">{unread} done</span>}
            </div>
            <Branches nodes={w.nodes} look={look} />
          </div>
        );
      })}
      {quiet > 0 && !unfolded && <button type="button" class="row earlier" onClick={() => { unfold(true); setOld(true); }}><span class="name">{quiet} more worktree{quiet === 1 ? "" : "s"}</span></button>}
      {earlier.length > 0 && (
        <button type="button" class="row earlier" aria-expanded={shownOld} onClick={() => setOld(!shownOld)}>
          <span class="name">Earlier</span><span class="count">{earlier.length}</span><Icon of="right" />
        </button>
      )}
      {shownOld && <Branches nodes={earlier.slice(0, some)} look={look} />}
      {shownOld && some < earlier.length && <button type="button" class="row earlier" onClick={() => setSome(some + SOME)}><span class="name">Show {Math.min(SOME, earlier.length - some)} more</span></button>}
    </section>
  );
}
