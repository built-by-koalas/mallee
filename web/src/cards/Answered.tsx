import { Words } from "../Markdown.tsx";
import { inline } from "../markdown.ts";
import type { AgentName, Turn } from "../wire.ts";
import { saidTo } from "./said.ts";
import "./turns.css";

/** A question as it stands in the conversation: with its answer, or with its choices where it has none. */
export function Answered({ turn, agent }: { turn: Turn; agent: AgentName }) {
  const said = saidTo(turn);
  const { asking } = turn;
  return (
    <div class="t-card">
      <p class="t-head">
        <span class={said ? "t-ok" : "wait"} aria-hidden="true">{said ? "✓" : "◆"}</span> {agent} asked{!said && " · no answer yet"}
        {asking && asking.of > 1 && <span class="t-step">Question {asking.place} of {asking.of}</span>}
      </p>
      <p class="t-asked"><Words of={inline(turn.text)} /></p>
      {said ? (
        <>
          <p class="hidden">The answer:</p>
          {said.picked.map((o, i) => <p key={i} class="t-answer"><Words of={inline(o)} /></p>)}
          {said.own !== undefined && <p class="t-answer t-own">{said.own}<span class="t-how"> In your own words</span></p>}
        </>
      ) : <ol class="t-choices">{turn.options.map((o, i) => <li key={i}><span class="count">{i + 1}</span> <Words of={inline(o)} /></li>)}</ol>}
    </div>
  );
}
