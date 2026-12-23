import { createContext } from "preact";
import { useContext, useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import type { ThreadId } from "../wire.ts";
import { Icon, Logo } from "../Marks.tsx";
import { Over } from "../find/Over.tsx";
import { EVERYWHERE, type Halt, type StopAsk } from "./calls.ts";
import { Stopping, type Stands } from "./stopping.ts";
import { atWork, closing, lifting, of, sought, stands, stopping, whose } from "./words.ts";
import "./stop.css";

interface Halts { stopped: readonly Halt[]; /** threads of the list at work */ works: number; stop: () => void; lift: (place: string) => void }
/** What stops all agents, for whatever offers it. The dialog itself stands in Day.tsx. */
export const Halting = createContext<Halts | undefined>(undefined);

const Mark = () => <span class="st-mark" aria-hidden="true" />;

/** Over the projects, while anything works or is stopped. */
export function StopRow() {
  const its = useContext(Halting);
  if (!its || (its.works === 0 && its.stopped.length === 0)) return null;
  const { stopped: [first], works } = its;
  return (
    <div class="st-row" role="group" aria-label="All agents">
      {first ? <Mark /> : <span class="glyph working" aria-hidden="true">●</span>}
      <span class="name" title={first && stands(its.stopped)}>{first ? <b>{stands(its.stopped)}</b> : `${works} at work`}</span>
      {first && works > 0 && <span class="count">{works} at work</span>}
      {first ? <button type="button" class="b" aria-haspopup="dialog" aria-label="Lift the stop" title="Lift the stop" onClick={() => its.lift(first.place)}>Lift</button>
        : <button type="button" class="b" aria-haspopup="dialog" title="Stop all agents" onClick={its.stop}>Stop all</button>}
    </div>
  );
}

/** Over the message box of one that is held. */
export function StopBar({ held, waits }: { held: Halt; /** messages that wait for this one */ waits: number }) {
  const its = useContext(Halting);
  const halt = its?.stopped.find((h) => h.place === held.place) ?? held;
  return (
    <div class="st-bar">
      <Mark />
      <span class="st-says" role="status"><b>{whose(halt)} are stopped.</b>{waits > 0 && <small> {waits === 1 ? "The message that waits here goes" : `The ${waits} messages that wait here go`} too once you write.</small>}</span>
      {its && <button type="button" class="b" aria-haspopup="dialog" onClick={() => its.lift(held.place)}>Lift the stop</button>}
    </div>
  );
}

/** In what finds threads, by its name. */
export function StopLines({ words }: { words: string }) {
  const its = useContext(Halting);
  if (!its) return null;
  const { stopped: [first] } = its;
  const lines = [...(first ? [{ says: "Lift the stop", does: () => its.lift(first.place) }] : []), { says: "Stop all agents", does: its.stop }].filter((l) => sought(l.says, words));
  return lines.length === 0 ? null : <section aria-label="Do">{lines.map((l) => <button key={l.says} type="button" class="fd-row" aria-haspopup="dialog" onClick={l.does}><Icon of="stack" /><span class="cut">{l.says}</span></button>)}</section>;
}

interface Asked {
  first: { step: "stop" | "lift"; place?: string };
  thread: ThreadId | undefined;
  stopped: readonly Halt[];
  ask: StopAsk;
  canEnd: (thread: ThreadId) => boolean;
  /** to the question before one agent is ended */
  onEnd: (thread: ThreadId) => void;
  onNote: (says: string) => void;
  onClose: () => void;
}

export function StopDialog({ first, thread, stopped, ask, canEnd, onEnd, onNote, onClose }: Asked) {
  const [now, setNow] = useState<Stands>({ ...first, at: "looks" });
  const [its] = useState(() => new Stopping(first, thread, ask, setNow));
  // As it was opened: one that somebody lifts meanwhile is told by the press, and doesn't become another under it.
  const [halts] = useState(stopped);
  const here = useRef(true);
  const main = useRef<HTMLButtonElement>(null);
  const { step, at, place, looked } = now;
  useEffect(() => { void its.look(); }, []);
  useLayoutEffect(() => () => { here.current = false; }, []);
  // (what had the keyboard is gone with the question before)
  useLayoutEffect(() => main.current?.focus(), [step]);

  const halt = halts.find((h) => h.place === place);
  const press = (what: Parameters<Stopping["press"]>[0]) => async (): Promise<void> => {
    const told = await its.press(what, halt);
    if (told === undefined) {
      // (closed meanwhile: what is left to say of it is said beside the page)
      const { late, says } = its.stands;
      if (!here.current) {
        if (says !== undefined) onNote(says);
        else if (late) onNote([`${late.title}.`, late.who.length > 0 && `Not: ${late.who.map((w) => w.name).join(", ")}.`, ...late.far].filter(Boolean).join(" "));
      }
      return;
    }
    if (told !== true) onNote(told);
    if (here.current) onClose();
  };
  const can = at === "asks";
  const goes = at === "does";
  const name = place === undefined ? "" : looked?.projects.find((p) => p.place === place)?.name ?? halt?.name ?? "this project";
  const its_ = looked && place !== undefined ? of(looked, place) : undefined;
  const close = step === "close" && looked && place !== undefined ? closing(looked, place, name) : undefined;
  const title = step === "stop" ? "Stop all agents" : step === "lift" ? "Lift the stop?" : step === "late" ? now.late?.title ?? "" : close?.title ?? "";
  const places = step === "lift" ? halts.map((h) => ({ place: h.place, name: h.place === EVERYWHERE ? "Everything" : h.name ?? "A project" }))
    : [...(looked?.here !== undefined ? looked.projects.filter((p) => p.place === looked.here) : []), { place: EVERYWHERE, name: "Everything on this computer" }];
  const status = at === "looks" ? "Looking what runs…" : !goes ? "" : step === "close" ? "Closing…" : step === "lift" ? "Lifting…" : "Stopping. This can take 10 seconds, and longer with other machines.";
  const [one] = now.late?.who ?? [];
  const end = now.late?.who.length === 1 && one?.thread !== undefined && canEnd(one.thread) ? { thread: one.thread, name: one.name } : undefined;
  const off = { "aria-disabled": !can };
  return (
    <Over class="dl st" label={title} says="st-says" onClose={onClose}>
      <h2>{title}</h2>
      {(step === "stop" || step === "lift") && places.length > 1 && (
        <div class="st-where" role="radiogroup" aria-label="Where">
          {places.map((p) => <label key={p.place}><input type="radio" name="st-where" checked={p.place === place} disabled={goes} onChange={() => its.choose(p.place)} /><span class="cut">{p.name}</span></label>)}
        </div>
      )}
      <div id="st-says">
        {step === "stop" && looked && place !== undefined && <><p><b>{atWork(looked, place, name)}</b></p>{stopping(looked, place).map((s) => <p key={s}>{s}</p>)}</>}
        {step === "lift" && halt && lifting(halt, halts, looked).map((s) => <p key={s}>{s}</p>)}
        {close && <>{close.says.map((s) => <p key={s}>{s}</p>)}{close.loses !== undefined && <p class="dl-loses">{close.loses}</p>}</>}
        {step === "late" && now.late && (
          <>
            {now.late.who.length > 0 && <ul class="st-late">{now.late.who.map((w, i) => <li key={i}><Logo agent={w.agent} /><span class="cut" title={w.name}>{w.name}</span><span class="dl-loses">{w.why || "still at work"}</span></li>)}</ul>}
            {now.late.far.map((f) => <p key={f} class="dl-loses">{f}</p>)}
            <p>mallee starts and sends nothing by itself until you lift the stop.</p>
          </>
        )}
      </div>
      <p role="status">{status}</p>
      {now.says !== undefined && <p class="dl-why" role="alert">{now.says}</p>}
      <div class="dl-go">
        {step === "stop" && (its_?.agents ?? 0) > 0 && <button type="button" class="b risk st-first" {...off} onClick={() => can && its.turn("close")}>Close them all…</button>}
        {step === "lift" && (its_?.goes_on ?? 0) > 0 && <button type="button" class="b st-first" {...off} onClick={() => void press("go_on")()}>Lift it, and tell {its_?.goes_on === 1 ? "the one" : `the ${its_?.goes_on}`} to go on</button>}
        {end && <button type="button" class="b risk st-first" {...off} onClick={() => can && onEnd(end.thread)}>Close {end.name}</button>}
        {step === "close" && !goes ? <button type="button" class="b" ref={main} onClick={() => its.turn("stop")}>Back</button>
          : <button type="button" class="b" ref={goes && step === "close" ? main : undefined} onClick={onClose}>{goes ? "Close this" : step === "late" ? "Leave it" : "Cancel"}</button>}
        {at === "stuck" ? <button type="button" class="b pri" ref={main} onClick={() => void its.look()}>Look again</button>
          : step === "close" ? <button type="button" class="b risk" {...off} onClick={() => void press("close")()}>Close {its_?.agents === 1 ? "it" : `all ${its_?.agents}`}</button>
          : <button type="button" class="b pri" ref={main} {...off} onClick={() => void press(step === "lift" ? "lift" : "work")()}>{step === "lift" ? "Lift the stop" : step === "late" ? "Try again" : "Stop their work"}</button>}
      </div>
    </Over>
  );
}
