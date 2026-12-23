import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { Icon } from "../Marks.tsx";
import type { Act, Item } from "./menu.ts";
import { Over, step } from "./Over.tsx";
import "./find.css";

const ICONS = { rename: "pencil", pin: "pin", mute: "bell", hide: "unseen", archive: "box" } as const satisfies Record<Act, string>;

/** `at`: the button it belongs to. In a narrow window it is a sheet from below. */
export function Menu({ items, name, at, onAct, onClose }: { items: readonly Item[]; name: string; at: DOMRect; onAct: (act: Act) => void; onClose: () => void }) {
  const here = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const dialog = here.current?.closest("dialog");
    if (!dialog) return;
    const { width, height } = dialog.getBoundingClientRect();
    dialog.style.setProperty("--x", `${Math.max(8, Math.min(at.left, innerWidth - width - 8))}px`);
    dialog.style.setProperty("--y", `${Math.max(8, Math.min(at.bottom + 4, innerHeight - height - 8))}px`);
    here.current?.querySelector<HTMLElement>("button")?.focus();
  }, []);
  const press = (item: Item): void => { if (item.why === undefined) onAct(item.act); };
  return (
    <Over
      class="mn"
      label={`What to do with “${name}”`}
      onClose={onClose}
      onKey={(e) => {
        step(e, "button");
        const item = !e.repeat && !e.ctrlKey && !e.metaKey && !e.altKey && items.find((i) => i.key === e.key);
        if (!item) return;
        e.preventDefault(); // (the letter would be written in the field that comes)
        press(item);
      }}
    >
      <div role="menu" aria-label={name} ref={here}>
        {items.map((i) => (
          <button key={i.act} type="button" role="menuitem" class="mn-row" aria-disabled={i.why !== undefined || undefined} aria-keyshortcuts={i.key} onClick={() => press(i)}>
            <Icon of={ICONS[i.act]} /><span class="cut">{i.label}{i.why !== undefined && <small> {i.why}</small>}{i.says !== undefined && <small class="mn-says">{i.says}</small>}</span><kbd>{i.key}</kbd>
          </button>
        ))}
      </div>
    </Over>
  );
}

/** A thread's name being written. Enter or going elsewhere keeps it, Esc doesn't; one that was refused stays to be mended. `onSave` tells why not. */
export function Name({ name, onSave, onDone }: { name: string; onSave: (name: string) => Promise<string | undefined>; onDone: () => void }) {
  const field = useRef<HTMLInputElement>(null);
  const [why, setWhy] = useState<string>();
  const at = useRef<"writes" | "saves" | "over">("writes");
  useLayoutEffect(() => field.current?.select(), []);
  const leave = (): void => { at.current = "over"; onDone(); };
  const save = (): void => {
    if (at.current !== "writes") return;
    const text = field.current?.value.trim() ?? name;
    if (text === name) return leave();
    at.current = "saves";
    void onSave(text).then((error) => {
      if (at.current === "over") return;
      if (error === undefined) return leave();
      at.current = "writes";
      setWhy(error);
      field.current?.focus();
    });
  };
  return (
    <span class="ren">
      <input
        ref={field}
        defaultValue={name}
        maxLength={120}
        autocomplete="off"
        enterkeyhint="done"
        aria-label="New name"
        aria-invalid={why !== undefined}
        placeholder="Its own title"
        onInput={() => setWhy(undefined)}
        // (another window or tab in front is no answer)
        onBlur={() => document.hasFocus() && why === undefined && save()}
        onKeyDown={(e) => {
          if (e.isComposing || e.keyCode === 229) return;
          if (e.key === "Enter" && !e.repeat) save();
          else if (e.key === "Escape") leave();
          else return;
          e.preventDefault();
          e.stopPropagation();
        }}
      />
      {why !== undefined && <small role="alert">{why}</small>}
    </span>
  );
}
