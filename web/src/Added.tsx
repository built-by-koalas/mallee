import { Icon } from "./Marks.tsx";
import type { Added as One } from "./wire.ts";
import { sizeOf } from "./words.ts";

/** The pictures and files that are in the box. How it looks, and no more: the desk has them. */
export function Added({ files, onRemove }: { files: readonly One[]; onRemove: (id: string) => void }) {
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

/** The files a paste brings, or none: where words come with them (copied out of a document, they carry a picture of
 *  themselves) the paste is the words'. A copied file's words are its name. */
export function pasted(data: DataTransfer | null): File[] {
  const files = [...(data?.files ?? [])];
  const text = data?.getData("text/plain").trim();
  return text && !files.some((f) => text.includes(f.name)) ? [] : files;
}

/** The button that opens the computer's own chooser. */
export function Attach({ off, onAdd }: { off: boolean; onAdd: (files: File[]) => void }) {
  return (
    <label class="tic attach" title="Add a picture or a file">
      <span aria-hidden="true">+</span>
      <input type="file" multiple class="hidden" disabled={off} aria-label="Add a picture or a file" onChange={(e) => { onAdd([...(e.currentTarget.files ?? [])]); e.currentTarget.value = ""; }} />
    </label>
  );
}
