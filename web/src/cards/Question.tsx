import type { Link } from "../link.ts";
import type { OpenState, Question, ThreadId } from "../wire.ts";

export interface QuestionProps {
  thread: ThreadId;
  /** `target` and the rest of what an answer needs. */
  state: OpenState;
  /** `state.asks`. Missing: nothing is asked now, and the card can still say what became of the last one. */
  question: Question | undefined;
  ask: Link["ask"];
  /** Without a connection nothing can be sent; what was picked stays. */
  up: boolean;
}

// web-cards' piece: questions, permissions and an agent's approval of its plan. It stands at the end of the conversation.
export function QuestionCard({ state, question }: QuestionProps) {
  if (!question) return null;
  return <p class="now wait">◆ {state.agent} waits for your answer: {question.text} <span>Give it in mallee in the terminal.</span></p>;
}
