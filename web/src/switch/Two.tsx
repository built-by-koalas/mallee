import { useRef } from "preact/hooks";
import { Logo } from "../Marks.tsx";
import { keepOf, keeps, lastDid, nameOf, type AgentOf, type Cut, type Keep, type Side } from "./logic.ts";

export interface TwoProps {
  cut: Cut;
  agents: readonly AgentOf[];
  /** the pane that is being kept, until the other is closed */
  keeping?: string;
  /** a Stop is on its way: it is answered once that one rests */
  stopping: boolean;
  /** why the last press closed nothing */
  error?: string;
  onKeep: (keep: Keep) => void;
  onStop: (side: Side) => void;
}

/** mallee ended in the middle of a switch and both agents live: nothing goes to either until a person says which one stays. */
export function Two({ cut, agents, keeping, stopping, error, onKeep, onStop }: TwoProps) {
  // What was pressed as it came was meant for what stood there before. (Stop always works.)
  const born = useRef(performance.now());
  const keep = (side: Side): void => {
    if (performance.now() - born.current > 500) onKeep(keepOf(cut, side));
  };
  // A hand-over that was cut off before the new one was told anything: only one of them has the conversation.
  const untold = cut.sides.some((s) => s.untold);
  return (
    <section class="sw-two" aria-labelledby="sw-two" onKeyDown={(e) => e.key === "Enter" && e.repeat && e.preventDefault()}>
      <div role="status"><h2 id="sw-two">{untold ? "Two agents are here, and one doesn’t know the conversation yet" : "Two agents have this conversation"}</h2></div>
      <p>mallee ended in the middle of {untold ? "a hand-over" : "a switch"}. Choose which one stays; the other is closed. Until then nothing is sent to either, and your words stay here.</p>
      <ul>
        {cut.sides.map((one, i) => {
          const not = keeps(one, cut);
          const name = `${one.agent} · ${one.model === "" ? "model not known" : nameOf(one, agents.find((a) => a.name === one.agent)?.models)}`;
          return (
            <li key={one.pane} aria-label={name}>
              <Logo agent={one.agent} />
              <div>
                <b>{name}</b> <span>{i === 0 ? untold ? "from before the hand-over" : "from before the switch" : "the new one"}</span>
                <small>{one.works ? "working" : "not working"} · {lastDid(one, new Date())}</small>
                {one.untold && <small class="wait">It was told nothing of this conversation yet.</small>}
                {not !== undefined && <small class="wait">{not}</small>}
              </div>
              <button type="button" class="b" disabled={stopping} onClick={() => onStop(one)}>Stop</button>
              <button type="button" class="b" disabled={not !== undefined || keeping !== undefined} onClick={() => keep(one)}>{keeping === one.pane ? "Keeping it…" : "Keep this one"}</button>
            </li>
          );
        })}
      </ul>
      {error !== undefined && <p class="bad" role="alert">{error}</p>}
      <p class="sw-also">{untold ? "Keep the new one, and the one that knows the conversation is closed." : "The one you keep may not know what was said to the other."} Messages that wait stay until you send them.</p>
    </section>
  );
}
