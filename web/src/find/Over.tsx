import type { ComponentChildren } from "preact";
import { useLayoutEffect, useRef } from "preact/hooks";

/** Something that stands over the page until Esc or a press beside it. What had the keyboard gets it back. */
export function Over(props: { class: string; label: string; onClose: () => void; onKey?: (e: KeyboardEvent) => void; children: ComponentChildren }) {
  const here = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const [dialog, had] = [here.current, document.activeElement];
    dialog?.showModal();
    return () => {
      dialog?.close();
      if (had instanceof HTMLElement && had.isConnected) had.focus({ preventScroll: true });
    };
  }, []);
  return (
    <dialog
      class={`over ${props.class}`}
      ref={here}
      aria-label={props.label}
      onCancel={(e) => { e.preventDefault(); props.onClose(); }}
      // (all that is seen of it lies in the one part inside, so what hits itself is beside it)
      onClick={(e) => e.target === e.currentTarget && props.onClose()}
      onKeyDown={(e) => {
        if (e.isComposing || e.keyCode === 229) return;
        // Held, Enter would go on to what the first press only brought.
        if (e.key === "Enter" && e.repeat) return e.preventDefault();
        props.onKey?.(e);
      }}
    >
      <div>{props.children}</div>
    </dialog>
  );
}

/** Up and down go through what `rows` finds, and stop at its ends. */
export function step(e: KeyboardEvent, rows: string): void {
  if ((e.key !== "ArrowDown" && e.key !== "ArrowUp") || !(e.currentTarget instanceof HTMLElement)) return;
  const all = [...e.currentTarget.querySelectorAll<HTMLElement>(rows)];
  const at = all.findIndex((el) => el === document.activeElement);
  e.preventDefault();
  all[Math.max(0, Math.min(all.length - 1, at + (e.key === "ArrowDown" ? 1 : -1)))]?.focus();
}
