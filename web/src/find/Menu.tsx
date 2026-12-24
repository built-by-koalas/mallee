import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { Icon } from "../Marks.tsx";
import { LayoutRow } from "../talk/Mode.tsx";
import type { Item } from "./menu.ts";
import { Over, step } from "./Over.tsx";
import "./find.css";

const ICONS = { rename: "pencil", pin: "pin", mute: "bell", hide: "unseen", archive: "box", end: "stop", delete: "close", changes: "sidebar", photo: "photo" } as const satisfies Record<Item["act"], string>;

/** `at`: the button it belongs to. In a narrow window it is a sheet from below. */
export function Menu({ items, name, at, letters, onAct, onClose }: { items: readonly Item[]; name: string; at: DOMRect; /** the letters press them */ letters: boolean; onAct: (act: Item["act"]) => void; onClose: () => void }) {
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
        const item = letters && !e.repeat && !e.ctrlKey && !e.metaKey && !e.altKey && items.find((i) => i.key === e.key);
        if (!item) return;
        e.preventDefault(); // (the letter would be written in the field that comes)
        press(item);
      }}
    >
      <div role="menu" aria-label={name} ref={here}>
        {items.map((i) => (
          <button key={i.act} type="button" role="menuitem" class={i.risk ? "mn-row risk" : "mn-row"} aria-disabled={i.why !== undefined || undefined} aria-keyshortcuts={letters ? i.key : undefined} onClick={() => press(i)}>
            <Icon of={ICONS[i.act]} /><span class="cut">{i.label}{i.why !== undefined && <small> {i.why}</small>}{i.says !== undefined && <small class="mn-says">{i.says}</small>}</span>{letters && <kbd>{i.key}</kbd>}
          </button>
        ))}
        <LayoutRow onDone={onClose} />
      </div>
    </Over>
  );
}

/** A thread's name being written. Enter or going elsewhere keeps it, Esc doesn't; one that was refused stays to be mended. `onSave` tells why not. */
export function Name({ name, onSave, onDone }: { name: string; onSave: (name: string) => Promise<string | undefined>; onDone: () => void }) {
  const field = useRef<HTMLInputElement>(null);
  const [why, setWhy] = useState<string>();
  const [saves, setSaves] = useState(false);
  /** The last press was beside the field. Without one, and with nothing else that has the keyboard, its row was only moved in the list. */
  const aside = useRef(false);
  const latest = useRef(() => {});
  useLayoutEffect(() => {
    field.current?.focus();
    field.current?.select();
    const press = (e: Event): void => {
      aside.current = e.target !== field.current;
      // ("Done" over a phone's keyboard took it away before: then no blur comes)
      if (aside.current && document.activeElement !== field.current) latest.current();
    };
    addEventListener("pointerdown", press, true);
    return () => removeEventListener("pointerdown", press, true);
  }, []);
  useLayoutEffect(() => {
    if (!aside.current && document.activeElement === document.body) field.current?.focus();
  });
  const save = (): void => {
    if (saves) return;
    const text = field.current?.value.trim() ?? name;
    if (text === name) return onDone();
    setSaves(true);
    void onSave(text).then((error) => {
      if (error === undefined) return onDone();
      setSaves(false);
      setWhy(error);
      // Whoever writes elsewhere meanwhile keeps the keyboard.
      if (document.activeElement === document.body) field.current?.focus();
    });
  };
  latest.current = () => { if (why === undefined) save(); };
  return (
    <span class="ren">
      <input
        ref={field}
        defaultValue={name}
        maxLength={120}
        readOnly={saves}
        autocomplete="off"
        enterkeyhint="done"
        aria-label="New name"
        aria-invalid={why !== undefined}
        placeholder="Its own title"
        onInput={() => { aside.current = false; setWhy(undefined); }}
        // (another window or tab in front is no answer)
        onBlur={(e) => { if (document.hasFocus() && (aside.current || e.relatedTarget !== null) && why === undefined) save(); }}
        onKeyDown={(e) => {
          if (e.isComposing || e.keyCode === 229) return;
          if (e.key === "Enter") { if (!e.repeat) save(); }
          else if (e.key === "Escape") { if (!saves) onDone(); }
          else return;
          e.preventDefault();
          e.stopPropagation();
        }}
      />
      {why !== undefined && <small role="alert">{why}</small>}
    </span>
  );
}
