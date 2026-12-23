import type { ComponentChildren } from "preact";
import { useLayoutEffect, useRef } from "preact/hooks";

/** Something that stands over the page until Esc or a press beside it. What had the keyboard gets it back, but not where `went`
 *  says that a link was followed: then the page that comes takes it, for nobody has it. */
export function Over(props: { class: string; label: string; /** the id of the words of a question that has to be answered */ says?: string; onClose: () => void; onKey?: (e: KeyboardEvent) => void; went?: { readonly current: boolean }; children: ComponentChildren }) {
  const here = useRef<HTMLDialogElement>(null);
  const beside = useRef(false);
  useLayoutEffect(() => {
    const [dialog, had] = [here.current, document.activeElement];
    dialog?.showModal();
    return () => {
      dialog?.close();
      if (props.went?.current) {
        // (closed, the browser has given it back by itself)
        if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
      } else if (had instanceof HTMLElement && had.isConnected) had.focus({ preventScroll: true });
    };
  }, []);
  return (
    <dialog
      class={`over ${props.class}`}
      ref={here}
      aria-label={props.label}
      {...(props.says !== undefined && { role: "alertdialog", "aria-describedby": props.says })}
      onCancel={(e) => { e.preventDefault(); props.onClose(); }}
      // (all that is seen of it lies in the one part inside, so what hits itself is beside it. Words that are marked from inside to beside it began inside)
      onPointerDown={(e) => { beside.current = e.target === e.currentTarget; }}
      onClick={(e) => e.target === e.currentTarget && beside.current && props.onClose()}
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
  const on = document.activeElement;
  // (a button beside a row is where its row is)
  const at = all.findIndex((el) => el === on || (on !== null && !all.some((a) => a === on) && el.nextElementSibling === on));
  e.preventDefault();
  all[Math.max(0, Math.min(all.length - 1, at + (e.key === "ArrowDown" ? 1 : -1)))]?.focus();
}
