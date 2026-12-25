// What goes with a message, as it looks: the chips, the small picture, the button and the drop. desk.ts carries them.
import { useEffect, useRef, useState } from "preact/hooks";
import { Icon } from "./Marks.tsx";
import { sizeOf } from "./words.ts";

/** Small pictures of what this window added itself, by the file's id. Drawn on a canvas: the page's policy lets no
 *  picture come from anywhere but mallee's address, and mallee gives no file back. */
const pictures = new Map<string, ImageBitmap>();

export async function pictureOf(id: string, file: Blob): Promise<void> {
  if (!file.type.startsWith("image/")) return;
  try {
    pictures.set(id, await createImageBitmap(file, { resizeHeight: 96 }));
  } catch {
    // not one this browser can draw: its name stands for it
  }
}

let get: ((id: string) => Promise<Blob | undefined>) | undefined;
/** Where a picture this window didn't add itself comes from, over a reload or in another window. */
export function picturesFrom(from: typeof get): void { get = from; }
// one at a time: the browser's other connections are for a No or a Stop. Each is asked for once.
let asked: Promise<void> = Promise.resolve();
const wanted = new Map<string, Promise<void>>();

/** The small picture of a file, once there is one. */
function useBitmap(id: string, name: string): ImageBitmap | undefined {
  const [, came] = useState(0);
  useEffect(() => {
    if (id.startsWith("waits-") || pictures.has(id) || !get || !/\.(png|jpe?g|gif|webp)$/i.test(name)) return;
    const want = wanted.get(id) ?? (asked = asked.then(async () => { const blob = await get?.(id); if (blob) await pictureOf(id, blob); }).catch(() => {}));
    wanted.set(id, want);
    let on = true;
    void want.then(() => { if (on) came((n) => n + 1); });
    return () => void (on = false);
  }, [id]);
  return pictures.get(id);
}

function Picture({ of }: { of: ImageBitmap | undefined }) {
  return of ? <canvas width={of.width} height={of.height} aria-hidden="true" ref={(c) => c?.getContext("2d")?.drawImage(of, 0, 0)} /> : null;
}

function One({ f, onRemove }: { f: { id: string; name: string; size?: number }; onRemove?: (id: string) => void }) {
  const picture = useBitmap(f.id, f.name);
  const viewer=useRef<HTMLDialogElement>(null);
  const [full,paint]=useState<ImageBitmap>();
  useEffect(()=>()=>full?.close(),[full]);
  const expand=async()=>{
    const dialog=viewer.current;
    if(!dialog||dialog.open)return;
    dialog.showModal();
    const blob=await get?.(f.id);
    if(!blob||!dialog.open)return;
    const image=await createImageBitmap(blob);
    if(dialog.open)paint(image);else image.close();
  };
    // a picture that can still be taken out is its own name: the words are for those who can't see it
    const alone = onRemove !== undefined && picture !== undefined;
    return (
    <li class={alone ? "alone" : undefined} title={alone ? f.name : undefined}>
      {picture&&document.querySelector("[data-new-layout]") ? <>
        <button type="button" class="picture-open" aria-label={`View ${f.name}`} onClick={()=>void expand().catch(()=>{})}><Picture of={picture}/></button>
        <dialog ref={viewer} class="picture-view" aria-label={f.name} onClose={()=>paint(undefined)} onClick={()=>viewer.current?.close()}>
          <Picture of={full??picture}/><button type="button" aria-label="Close picture"><Icon of="close"/></button>
        </dialog>
      </> : <Picture of={picture} />}
      <span class={alone ? "hidden" : "cut"} title={f.name}>{f.name}</span>
      {f.size !== undefined && <span class={alone ? "hidden" : "count"}>{sizeOf(f.size)}</span>}
      {onRemove && <button type="button" class="tic" aria-label={`Remove ${f.name}`} title="Remove" onClick={(e) => {
        // (the button goes: the keyboard goes on at the one beside it, or in the box)
        const li = e.currentTarget.parentElement;
        const next = (li?.nextElementSibling ?? li?.previousElementSibling)?.querySelector("button") ?? li?.closest(".box")?.querySelector("textarea");
        next?.focus();
        onRemove(f.id);
      }}><Icon of="close" /></button>}
    </li>
  );
}

export function Added({ files, label = "Added to the message", onRemove }: { files: readonly { id: string; name: string; size?: number }[] | undefined; label?: string; onRemove?: (id: string) => void }) {
  if (!files?.length) return null;
  return (
    <ul class="added" aria-label={label}>
      {files.map((f) => <One key={f.id} f={f} {...(onRemove && { onRemove })} />)}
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

/** How many places take a dropped file now. */
let takers = 0;

/** For the whole page, once: a dropped file never opens in its place. Where nothing takes it, that is said. */
export function keepsDrops(): void {
  const said = document.createElement("p");
  said.className = "nodrop";
  said.setAttribute("role", "alert");
  said.textContent = "A file can’t be added here. Nothing was opened or sent.";
  let gone: number | undefined;
  const keep = (e: DragEvent): void => {
    if (!e.dataTransfer?.types.includes("Files")) return;
    e.preventDefault();
    if (e.type !== "drop" || takers > 0) return;
    document.body.append(said);
    clearTimeout(gone);
    gone = window.setTimeout(() => said.remove(), 5000);
  };
  window.addEventListener("dragover", keep);
  window.addEventListener("drop", keep);
}

/** Files dropped anywhere on the page. The browser never opens one in the page's place. */
export function useDrop(take: (files: File[]) => void, box: {current: HTMLElement|null}): void {
  const now = useRef(take);
  now.current = take;
  useEffect(() => {
    const pane = box.current?.closest(".frame-pane");
    const clear = () => pane?.removeAttribute("data-dropping");
    const over = (e: DragEvent): void => {
      if (pane && (!(e.target instanceof Node) || !pane.contains(e.target))) { clear(); return; }
      if (e.type === "dragleave" || e.type === "drop") clear();
      if (e.type === "dragleave") return;
      if (!e.dataTransfer?.types.includes("Files")) return;
      e.preventDefault();
      if (e.type === "dragover") pane?.setAttribute("data-dropping","");
      if (e.type === "drop") now.current([...e.dataTransfer.files]);
    };
    takers += 1;
    window.addEventListener("dragover", over);
    window.addEventListener("drop", over);
    window.addEventListener("dragleave", over);
    return () => {
      clear();
      window.removeEventListener("dragleave", over);
      takers -= 1;
      window.removeEventListener("dragover", over);
      window.removeEventListener("drop", over);
    };
  }, []);
}

/** A phone's own chooser: elsewhere pictures are pasted or dropped, and page.css shows no sign. */
export function Attach({ off, onAdd }: { off: boolean; onAdd: (files: File[]) => void }) {
  return (
    <label class="tic attach" title="Add a photo">
      <Icon of="photo" />
      <input type="file" accept="image/*" multiple class="hidden" disabled={off} aria-label="Add a photo" onChange={(e) => { onAdd([...(e.currentTarget.files ?? [])]); e.currentTarget.value = ""; }} />
    </label>
  );
}
