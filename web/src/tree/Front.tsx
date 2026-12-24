// The start page: the box, what waits (the longest wait answered there), who works and what was finished.
import { Answer } from "../answer/Answer.tsx";
import { Back } from "../back/Back.tsx";
import type { Does } from "../App.tsx";
import { Glance } from "../inbox/Glance.tsx";
import { New } from "../New.tsx";
import type { Row } from "../wire.ts";
import type { World } from "../world.ts";

export function Front({ world, rows, project, now, does, up }: { world: World; rows: readonly Row[]; project: string | undefined; now: number; does: Does; up: boolean }) {
  return (
    <New key={`home ${project}`} project={project} rows={rows} agents={world.agents} host={world.host} ask={does.ask} up={up} desk={does.desk} onStart={does.start}
      over={<Back ask={does.ask} up={up} />}
      under={<Glance threads={rows} nowMs={now} host={world.host} answer={(row) => <Answer thread={row.thread} world={world} does={does} up={up} now={now} />} />} />
  );
}
