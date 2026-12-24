// 060 layer 4 (close-back): a question answered in the tree's branch, by cards/answer.ts and question.ts themselves.
// The tree draws it under a thread that asks. The thread is opened for it with `does.glance`.
import { useEffect } from "preact/hooks";
import type { Does } from "../App.tsx";
import { QuestionCard } from "../cards/Question.tsx";
import { Go } from "../Go.tsx";
import { opensHere } from "../inbox/inbox.ts";
import { Rows } from "../pieces/Empty.tsx";
import type { ThreadId } from "../wire.ts";
import { find, type World } from "../world.ts";

/** The same card as in its thread, with all that guards a press there. One thread is open at a time, so only the one
 *  that waits longest has it: the others are their rows. It counts no press before it was seen inside a `.scroll`. */
export function Answer({ thread, world, does, up }: { thread: ThreadId; world: World; does: Does; up: boolean; now: number }) {
  // ponytail: web-cards' `longest` of tree.ts once it is here: it puts the koala on this row
  const since = (r: { since?: number; active: number }) => r.since ?? r.active;
  const first = (world.threads ?? []).filter((r) => opensHere(r, world.host)).sort((a, b) => since(a) - since(b))[0];
  const here = first !== undefined && find(world.threads, thread)?.thread === first.thread;
  useEffect(() => {
    if (!here) return;
    does.glance(thread);
    return () => does.glance(undefined);
  }, [here, thread]);
  if (!here) return null;
  const its = world.open?.thread === thread || world.open?.by === thread ? world.open : undefined;
  if (its?.refused) return <Go class="link" to={{ at: "thread", thread }}>Open the thread to answer</Go>;
  const state = its && !its.asked ? its.state : undefined;
  return state ? <QuestionCard thread={its?.thread ?? thread} state={state} question={state.asks} ask={does.ask} up={up} />
    : <Rows count={2} label="Reading the question" />;
}
