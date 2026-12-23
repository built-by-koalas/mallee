import { Icon } from "./Marks.tsx";
import type { Added as File } from "./wire.ts";
import { sizeOf } from "./words.ts";

/** The pictures and files that are in the box. How it looks, and no more: the desk has them. */
export function Added({ files, onRemove }: { files: readonly File[]; onRemove: (id: string) => void }) {
  if (files.length === 0) return null;
  return (
    <ul class="added" aria-label="Added to the message">
      {files.map((f) => (
        <li key={f.id}>
          <span class="cut" title={f.name}>{f.name}</span>
          <span class="count">{sizeOf(f.size)}</span>
          <button type="button" class="tic" aria-label={`Remove ${f.name}`} title="Remove" onClick={() => onRemove(f.id)}><Icon of="close" /></button>
        </li>
      ))}
    </ul>
  );
}
