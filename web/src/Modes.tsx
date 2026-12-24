// What the agent may do without asking, on the message box: /tmp/mac-design/web-full, "day-mode".
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import type { Link } from "./link.ts";
import { Icon } from "./Marks.tsx";
import { allows, askHint, freest, loosens, modeOf, ranked, strayed, titled } from "./modes.ts";
import type { ModeOf, OpenState } from "./wire.ts";
import type { Open } from "./world.ts";
import "./modes.css";

export interface Moding {
  state: OpenState;
  modes: ModeOf[];
  shown: boolean;
  show: (to: boolean) => void;
  /** its answer isn't there yet */
  flies: boolean;
  /** what became of the last one, where it isn't what was chosen */
  note: string | undefined;
  /** none can be chosen while the page isn't connected */
  up: boolean;
  /** `from`: the mode that was shown as it was chosen */
  put: (to: ModeOf, from: string) => void;
}

/** Nothing where its mode is changed in its own terminal alone. */
export function useModes(open: Open, ask: Link["ask"], up: boolean): Moding | undefined {
  const { state, thread } = open;
  const [shown, setShown] = useState(false);
  const [flies, setFlies] = useState(false);
  // (`is`: said of that mode, and no longer true in another one)
  const [note, setNote] = useState<{ says: string; is?: string } | undefined>(undefined);
  const can = state?.modes !== undefined && state.modes.length > 0 && state.mode !== "";
  // Gone for a moment, as its screen doesn't say the mode: it doesn't open again by itself, over someone who writes.
  useLayoutEffect(() => { if (!can) setShown(false); }, [can]);
  if (!can || !state?.modes) return undefined;
  const { modes, target, agent } = state;
  const put = async (to: ModeOf, from: string): Promise<void> => {
    if (flies || !target) return;
    setFlies(true);
    setNote(undefined);
    const told = await ask("mode", { thread, target, from, to: to.id, ...(to.free && { never_asks: true as const }) }, crypto.randomUUID());
    setFlies(false);
    setShown(false);
    if ("error" in told) return setNote({ says: told.error });
    const says = strayed(agent, modes, to.id, told.result.mode);
    if (says !== undefined) setNote({ says, is: told.result.mode });
  };
  return {
    state, modes, shown, flies, up,
    show: (to) => { setShown(to); if (to) setNote(undefined); },
    note: note && (note.is === undefined || note.is === state.mode) ? note.says : undefined,
    put: (to, from) => void put(to, from),
  };
}

/** Shows the mode, and opens the menu. */
export function ModeButton({ state, shown, show }: Moding) {
  const free = modeOf(state.agent, state.mode)?.free;
  const hint = askHint(state.agent, state.may);
  return (
    <button type="button" class="mode-tap" data-mode aria-haspopup="menu" aria-expanded={shown} title={free ?? hint}
      onKeyDown={(e) => { if (e.key === "Enter" && e.repeat) e.preventDefault(); }} onClick={() => show(!shown)}>
      <span class={free === undefined ? "mode" : "mode free"}>{modeOf(state.agent, state.mode)?.name ?? state.mode}<span class="hidden">{free ?? hint}</span></span>
    </button>
  );
}

const button = (): HTMLElement | null => document.querySelector<HTMLElement>("[data-mode]");

export function ModeMenu({ state, modes, show, flies, up, put }: Moding) {
  const [asks, setAsks] = useState<{ to: ModeOf; from: string; at: number } | undefined>(undefined);
  const menu = useRef<HTMLDivElement>(null);
  const why = state.mode_why;
  const off = why !== undefined || flies || !up || !state.target;
  // The keyboard stands on the mode it is in, and on the No of the second question.
  useLayoutEffect(() => {
    const all = menu.current;
    (all?.querySelector<HTMLElement>("[data-first]") ?? all?.querySelector<HTMLElement>("button"))?.focus();
  }, [asks]);
  // (it closes by itself too, with the keyboard still in it)
  useLayoutEffect(() => () => { if (menu.current?.contains(document.activeElement)) button()?.focus(); }, []);
  useEffect(() => {
    const aside = (e: Event): void => {
      if (e.target instanceof Element && !menu.current?.contains(e.target) && !e.target.closest("[data-mode]")) show(false);
    };
    addEventListener("pointerdown", aside);
    addEventListener("focusin", aside);
    return () => { removeEventListener("pointerdown", aside); removeEventListener("focusin", aside); };
  }, [show]);
  const press = (m: ModeOf): void => {
    if (off) return;
    if (m.id === state.mode) return show(false);
    if (loosens(modes, state.mode, m)) return setAsks({ to: m, from: state.mode, at: performance.now() });
    put(m, state.mode);
  };
  const onKeyDown = (e: KeyboardEvent): void => {
    if (e.key === "Enter" && e.repeat) return e.preventDefault();
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      return asks ? setAsks(undefined) : show(false);
    }
    const all = [...(menu.current?.querySelectorAll<HTMLElement>("button") ?? [])];
    const at = all.findIndex((b) => b === document.activeElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: all.length - 1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    all.at(to % all.length)?.focus();
  };
  if (asks) {
    const { to, from, at } = asks;
    // (a second click of the one that chose it isn't a yes)
    const yes = (): void => { if (!off && performance.now() - at > 500) put(to, from); };
    return (
      <div key="asks" class="onbox modes" ref={menu} role="alertdialog" aria-labelledby="mode-asks" onKeyDown={onKeyDown}>
        <p id="mode-asks"><b class={freest(to) ? "wait" : undefined}>{titled(to.id)}</b>: {allows(to)}</p>
        {why !== undefined && <p class="modes-why" role="status">{why}</p>}
        <div class="modes-ways">
          <button type="button" class="b" data-first onClick={() => !flies && setAsks(undefined)}>Not now</button>
          <button type="button" class="b" aria-disabled={off} onClick={yes}>Turn it on</button>
        </div>
      </div>
    );
  }
  return (
    <div key="menu" class="onbox modes" ref={menu} role="menu" aria-labelledby="mode-head" aria-busy={flies} onKeyDown={onKeyDown}>
      <h3 id="mode-head">What {state.agent} may do without asking</h3>
      {askHint(state.agent, state.may) !== undefined && <p class="modes-why">{askHint(state.agent, state.may)}</p>}
      {why !== undefined && <p class="modes-why" id="mode-why">{why}</p>}
      {ranked(modes).map((m) => {
        const is = m.id === state.mode;
        return (
          <button key={m.id} type="button" class="modes-row" role="menuitemradio" aria-checked={is} aria-disabled={off} aria-describedby={why === undefined ? undefined : "mode-why"} data-first={is || undefined} onClick={() => press(m)}>
            <b class={freest(m) ? "wait" : undefined}>{titled(m.id)}</b><small>{m.does}</small>{is && <Icon of="tick" />}
          </button>
        );
      })}
      <div class="modes-foot"><span aria-hidden="true"><kbd>↑↓</kbd>choose</span><span aria-hidden="true"><kbd>Enter</kbd>take it</span><span class="modes-keep">For this thread only</span></div>
    </div>
  );
}
