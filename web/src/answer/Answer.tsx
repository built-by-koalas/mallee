// 060 layer 4 (close-back): a question answered in the tree's branch, by cards/answer.ts and question.ts themselves.
// The tree draws it under a thread that asks. The thread is opened for it with `does.glance`.
import type { Does } from "../App.tsx";
import type { ThreadId } from "../wire.ts";
import type { World } from "../world.ts";

export function Answer(_: { thread: ThreadId; world: World; does: Does; up: boolean; now: number }) {
  return null;
}
