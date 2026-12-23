// The browser's side of it: its leave, what is kept, and the other windows.
import icon from "../../../src/icons/mallee.png";
import { local } from "../store.ts";
import type { ThreadId } from "../wire.ts";
import { chosen, Tells, wordsOf, type News } from "./tells.ts";

const KEPT = "mallee-tells";
export const wants = (): News[] | undefined => chosen(local.get(KEPT));
export const want = (all: readonly News[]): void => local.set(KEPT, all.join(" "));

/** "none": this browser has no notifications. */
export const leave = (): NotificationPermission | "none" => ("Notification" in window ? Notification.permission : "none");

function show(title: string, body: string, tag: string, onPress?: () => void): () => void {
  try {
    // (two windows that tell the same: the second takes the place of the first)
    const its = new Notification(title, { body, tag, icon });
    its.onclick = () => {
      window.focus();
      its.close();
      onPress?.();
    };
    return () => its.close();
  } catch {
    // (some browsers have it and allow it only elsewhere)
    return () => {};
  }
}

/** Asked for by a press, and then shown once: a computer can hold them back too, and only this shows it. */
export async function turnOn(): Promise<NotificationPermission> {
  const may = await Notification.requestPermission();
  if (may === "granted") {
    want(["asks", "failed"]);
    show("mallee tells you like this", "When an agent asks, or ended early", "mallee");
  }
  return may;
}

export function tells(open: () => ThreadId | undefined, go: (thread: ThreadId) => void): Tells {
  const windows = "BroadcastChannel" in window ? new BroadcastChannel("mallee-seen") : undefined;
  const its = new Tells({
    wants: () => (leave() === "granted" ? (wants() ?? []) : []),
    looks: (thread) => !document.hidden && document.hasFocus() && open() === thread,
    seen: (thread) => windows?.postMessage(thread),
    show: (row, of) => {
      const { title, body } = wordsOf(row, of);
      return show(title, body, `mallee ${row.thread}`, () => go(row.thread));
    },
    later: (then) => void setTimeout(then, 300),
  });
  if (windows) windows.onmessage = ({ data }: MessageEvent<unknown>) => { if (typeof data === "string") its.quiet(data); };
  return its;
}
