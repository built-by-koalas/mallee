import type { Link } from "../link.ts";
import type { OpenState, Question, ThreadId } from "../wire.ts";

export interface QuestionProps {
  thread: ThreadId;
  /** `state.asks` is `question`; `target` and the rest of what an answer needs. */
  state: OpenState;
  question: Question;
  ask: Link["ask"];
  /** Without a connection nothing can be sent; what was picked stays. */
  up: boolean;
}

// web-cards' piece: questions, permissions and an agent's approval of its plan. It stands at the end of the conversation.
export function QuestionCard({ state, question }: QuestionProps) {
  return <p class="now wait">◆ {state.agent} waits for your answer: {question.text} <span>Give it in mallee in the terminal.</span></p>;
}
