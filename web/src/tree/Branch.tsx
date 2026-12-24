import type { ComponentChildren, JSX } from "preact";
import { useContext, useState } from "preact/hooks";
import { Dots, Named } from "../find/Day.tsx";
import { Go } from "../Go.tsx";
import { inboxAgo } from "../inbox/inbox.ts";
import { holds, nameOf, type Node } from "../list.ts";
import { Glyph, Icon, Koala, Live, Logo } from "../Marks.tsx";
import type { Row, ThreadId } from "../wire.ts";
import { news, type Trunk } from "./tree.ts";
import "./tree.css";

/** So many of the folded threads are drawn at first, and with each press more. */
const SOME = 50;

export interface Look {
  open: ThreadId | undefined;
  host: string | undefined;
  /** The start page's tree: the agent, what it does now and since when. Beside a thread only the sign and the name. */
  wide: boolean;
  nowMs: number;
  /** On the thread the koala sits on. */
  koalaOn?: ThreadId | undefined;
  /** Drawn in an asking branch, under its row. */
  under?: ((row: Row) => ComponentChildren) | undefined;
}

/** Where a thread's agent works, as New thread says it. */
export const placeOf = (row: Row): string => (row.worktree === "" ? `In ${row.project} itself` : `Own copy of ${row.project}`);

/** A thread and, growing from it, its helpers. */
export function Branch({ node, look, koala = false }: { node: Node; look: Look; koala?: boolean }): JSX.Element {
  const { row, subs } = node;
  const { open, host, wide } = look;
  const live = useContext(Live);
  const name = koala ? "koala" : nameOf(row);
  const shown = row.muted && row.state === "unread" ? "idle" : row.state;
  return (
    <>
      <div class={wide && row.state === "asks" ? "tr-stem tr-asks" : "tr-stem"} data-subs={subs.length > 0 || undefined}>
        <div class="line">
          <Named row={row} where="list"><Go class={`row thread ${shown}`} to={{ at: "thread", thread: row.thread }} current={row.thread === open && "page"}>
            <Glyph state={shown} held={row.held} />
            {koala ? <Koala thinks={row.state === "working"} /> : wide && <Logo agent={row.agent} />}
            <span class="name" title={row.parent === undefined && !koala && row.project !== "" ? `${name}\n${placeOf(row)}` : name}>
              {name}{koala && row.project !== "" && <span class="count"> {row.project}</span>}
              {wide && news(row) !== "" && <small>{news(row)}</small>}
            </span>
            {host !== undefined && row.machine !== host && <span class="count">{row.machine}</span>}
            {row.pinned && <span class="count" title="Pinned to the top">pinned</span>}
            {row.muted && <span class="count" title="Muted: no unread mark">muted</span>}
            {!live && shown === "working" && <span class="count">not connected</span>}
            {wide && <span class="count">{inboxAgo(row, look.nowMs)}</span>}
          </Go></Named>
          {look.koalaOn === row.thread && <span class="tr-koala"><Koala thinks={false} /></span>}
          <Dots row={row} />
        </div>
        {wide && row.state === "asks" && look.under?.(row)}
      </div>
      {subs.length > 0 && <ul class="tr-subs">{subs.map((n) => <li key={n.row.thread}><Branch node={n} look={look} /></li>)}</ul>}
    </>
  );
}

function Branches({ nodes, look }: { nodes: Node[]; look: Look }): JSX.Element {
  return <ul>{nodes.map((n) => <li key={n.row.thread}><Branch node={n} look={look} /></li>)}</ul>;
}

/** One project: its name, what is at work in it, and what has folded into it. */
export function Trunks({ trunk, look, anew }: { trunk: Trunk; look: Look; anew: boolean }): JSX.Element {
  const { branches, done, earlier } = trunk;
  const [unfolded, unfold] = useState(false);
  const [old, setOld] = useState<boolean>();
  const [some, setSome] = useState(SOME);
  const name = trunk.name || "Other folders";
  // (the open one is among the branches already: grow keeps it there)
  const shownOld = old ?? earlier.some((n) => holds(n, look.open));
  return (
    <section class="tr-trunk" aria-label={name}>
      <div class="row folder">
        <span class="tr-ring" aria-hidden="true" />
        <h3 class="name" title={name}>{name}</h3>
        {done.length > 0 && <button type="button" class="tr-done" aria-expanded={unfolded} onClick={() => unfold(!unfolded)}>{done.length} done today</button>}
        {trunk.name !== "" && !trunk.again && <Go class="tic tr-new" to={{ at: "new", project: trunk.name }} current={anew && "page"} label={`New thread in ${trunk.name}`}><Icon of="plus" /></Go>}
      </div>
      <Branches nodes={unfolded ? [...branches, ...done] : branches} look={look} />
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
