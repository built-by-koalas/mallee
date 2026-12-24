// The start page: the tree as a whole page, a question answered in its branch, the box at its foot.
import { Answer } from "../answer/Answer.tsx";
import type { Does } from "../App.tsx";
import { Back } from "../back/Back.tsx";
import { list } from "../list.ts";
import { New } from "../New.tsx";
import type { Row } from "../wire.ts";
import type { World } from "../world.ts";
import { Branch, Trunks, type Look } from "./Branch.tsx";
import { counts, grow, longest } from "./tree.ts";

export function Front({ world, rows, project, now, does, up }: { world: World; rows: readonly Row[]; project: string | undefined; now: number; does: Does; up: boolean }) {
  // (in a narrow window the start page stands in the list, and the list is what scrolls)
  const narrow = matchMedia("(max-width: 720px)").matches;
  const all = list(rows, new Date(now));
  const look: Look = { open: undefined, host: world.host, wide: true, nowMs: now, koalaOn: longest(rows, world.host)?.thread, under: (row) => <Answer thread={row.thread} world={world} does={does} up={up} now={now} /> };
  return (
    <New key={`home ${project}`} project={project} rows={rows} agents={world.agents} host={world.host} ask={does.ask} up={up} desk={does.desk} onStart={does.start}
      over={<Back ask={does.ask} up={up} />}
      under={
        <div class={narrow ? "tr-home" : "tr-home scroll"}>
          <p class="tr-counts">{counts(rows) || "Nothing waits for you, and nobody is working."}</p>
          {all.koalas.map((n) => <Branch key={n.row.thread} node={n} look={look} koala />)}
          {grow(all.projects, undefined).map((t) => <Trunks key={t.name} trunk={t} look={look} anew={false} />)}
        </div>
      } />
  );
}
