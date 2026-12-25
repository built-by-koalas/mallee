// The browser's side of it: its leave, what is kept, and the other windows.
import icon from "../../../src/icons/mallee.png";
import { local } from "../store.ts";
import type { ThreadId } from "../wire.ts";
import { chosen, Tells, wordsOf, type News } from "./legacy.ts";

const KEPT = "mallee-tells";
export const wants = (): News[] | undefined => chosen(local.get(KEPT));
export const want = (all: readonly News[]): void => local.set(KEPT, all.join(" "));

/** "none": this browser has no notifications. */
export const leave = (): NotificationPermission | "none" => ("Notification" in window ? Notification.permission : "none");

export function show(title: string, body: string, tag: string, onPress?: () => void): () => void {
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
    // (a browser can forget its leave, and what was chosen is still kept)
    if (!wants()?.length) want(["asks", "failed"]);
    show("mallee tells you like this", "When an agent asks, or ended early", "mallee");
  }
  return may;
}

/** Between the windows of this browser: `asks` whether somebody looks at a thread, and `looks` where somebody does. */
type Word = { asks: ThreadId } | { looks: ThreadId };

export function tells(open: () => ThreadId | undefined, go: (thread: ThreadId) => void): Tells {
  const windows = "BroadcastChannel" in window ? new BroadcastChannel("mallee-tells") : undefined;
  const say = (word: Word): void => windows?.postMessage(word);
  const looks = (thread: ThreadId): boolean => !document.hidden && document.hasFocus() && open() === thread;
  const its = new Tells({
    wants: () => (leave() === "granted" ? (wants() ?? []) : []),
    looks,
    asks: (thread) => say({ asks: thread }),
    show: (row, of) => {
      const { title, body } = wordsOf(row, of);
      return show(title, body, `mallee ${row.thread}`, () => go(row.thread));
    },
    later: (then) => void setTimeout(then, 300),
  });
  // (only this page's own windows are heard here)
  if (windows) windows.onmessage = ({ data }: MessageEvent<Word>) => {
    if ("looks" in data) its.quiet(data.looks);
    else if (looks(data.asks)) say({ looks: data.asks });
  };
  return its;
}
