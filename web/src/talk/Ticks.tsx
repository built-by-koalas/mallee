import { Tip } from "../ui/Tip.tsx";
import { thinned, type Mark } from "./ticks.ts";

/** From three messages on. `reading`: the one being read, by its place among the blocks. */
export function Ticks({ marks, reading, onGo }: { marks: readonly Mark[]; reading: number; onGo: (at: number) => void }) {
  if (marks.length < 3) return null;
  const shown = thinned(marks, 30);
  const read = shown.findLast((m) => m.at <= reading) ?? shown[0];
  return (
    <nav class="ticks" aria-label="Your messages">
      {shown.map((m) => (
        <Tip key={m.at} words={m.words} side="left">
          <button type="button" aria-current={m === read ? "true" : undefined} onClick={() => onGo(m.at)} />
        </Tip>
      ))}
    </nav>
  );
}
