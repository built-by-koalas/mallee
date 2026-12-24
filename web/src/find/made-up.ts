// Made-up older threads and answers for finding: for its tests and its looks in `?sample=shop`. In no built page.
import type { Code, Row, ThreadId } from "../wire.ts";
import type { FindAsk, FindCalls, Listed, Mark, Said, Shelf } from "./calls.ts";

const DAY = 86_400;
const listed = (thread: string, title: string, days: number, agent = "claude"): Listed => ({ thread, title, agent, project: "shop", active: Math.floor(Date.now() / 1000) - days * DAY });
const many = (n: number, of: string, from: number): Listed[] => Array.from({ length: n }, (_, i) => listed(`${of}-${i}`, `Count shelf ${i + 1}`, from + i));

const shelves = (): Record<Shelf, Listed[]> => ({
  older: [listed("receipt", "Mail a receipt", 21), listed("pictures", "Move the pictures out of the page", 22, "codex"), listed("reload", "A cart that survives a reload", 40), listed("sort", "Sort by price", 44), listed("kettles", "Two kettles, one picture", 45), ...many(90, "older", 50)],
  archived: [listed("header", "Try a darker header", 130), listed("font", "Which font for prices", 150, "codex"), ...many(29, "archived", 160)],
  hidden: [listed("vitest", "Move to vitest", 9), listed("stamps", "Stamps on the parcels", 12)],
});
const SAID: Said[] = [
  { ...listed("till", "Round the till’s totals once, at the end", 0), who: "agent", text: "A test: the last kettle in a cart is sold out for everyone else." },
  { ...listed("seeds", "Seed packets by season", 0, "codex"), who: "agent", text: "The kettle costs 24.90, which is 2489.9999999999995 as it stands. Rounded once it is 2490." },
  { ...listed("reload", "A cart that survives a reload", 40), who: "person", text: "put a kettle in, reload, and it’s gone. Can the browser keep it?" },
  ...many(9, "older", 50).map((t): Said => ({ ...t, who: "agent", text: "One kettle, <b>two</b> cups." })),
];

const PAGE = 40;
/** What the list of the made-up mallee has to do. */
export interface Lists {
  rename(thread: ThreadId, name: string): void;
  mark(thread: ThreadId, mark: { pinned: boolean } | { muted: boolean }): void;
  /** out of the list, and what it was */
  out(thread: ThreadId): Listed | undefined;
  back(its: Listed): void;
  runs(thread: ThreadId): { agent?: Row; helpers: Row[] };
  ends(thread: ThreadId): void;
}
const put = (its: Mark): "archived" | "hidden" | undefined => ("archived" in its ? "archived" : "hidden" in its ? "hidden" : undefined);

/** Four parts, half a second each. "shed" has words nobody was told, "labels" can't be deleted, "window" only at the second press; claude took "seeds" over from the agent in its row. "fail" can't be looked for, and "taken" is no name. */
export function finds(lists: Lists, wait = 500): FindAsk {
  const all = shelves();
  let looks = 0;
  const mark = ({ thread, ...its }: FindCalls["mark"]["params"]): true => {
    const of = put(its);
    if ("pinned" in its || "muted" in its) lists.mark(thread, its);
    else if (of && (("archived" in its && its.archived) || ("hidden" in its && its.hidden))) {
      const was = lists.out(thread);
      if (was) all[of].unshift(was);
    } else if (of) {
      const was = all[of].find((t) => t.thread === thread);
      all[of] = all[of].filter((t) => t !== was);
      if (was) lists.back(was);
    }
    return true;
  };
  const answer = <M extends keyof FindCalls>(method: M, params: FindCalls[M]["params"]): FindCalls[keyof FindCalls]["result"] | { error: string; code?: Code } => {
    if (method === "rename") {
      const { thread, name } = params as FindCalls["rename"]["params"];
      if (name === "taken") return { error: "That name is taken." };
      lists.rename(thread, name);
      return true;
    }
    if (method === "mark") return mark(params as FindCalls["mark"]["params"]);
    if (method === "thread_ends") {
      const { thread } = params as FindCalls["thread_ends"]["params"];
      const { agent, helpers } = lists.runs(thread);
      const name = thread === "seeds" ? "claude" : agent?.agent;
      return {
        ...(agent && { agent: { name: name ?? agent.agent, does: agent.state === "working" ? "works" as const : agent.state === "asks" ? "asks" as const : "rests" as const } }),
        helpers: helpers.map((h) => ({ name: h.name ?? "", agent: h.agent, works: h.state === "working" })),
        ...(thread === "till" && { own_box: true as const }),
        waiting: thread === "shed" ? 1 : 0, ...(thread === "shed" && { draft: true as const }),
        end: agent ? true : "Nothing runs in it.",
        delete: agent ? `${name} is running in it. End it first.` : thread === "labels" ? "grok keeps all its threads in one file. Archive this one instead." : true,
        stamp: `${thread} ${looks}`,
      };
    }
    if (method === "thread_end") {
      const { thread, stamp } = params as FindCalls["thread_end"]["params"];
      const { agent, helpers } = lists.runs(thread);
      if (!agent || !stamp.startsWith(thread)) return { error: "Something else runs there by now. Look again. Nothing was ended.", code: "changed" };
      for (const r of [...helpers, agent]) lists.ends(r.thread);
      return { ended: helpers.length + 1 };
    }
    if (method === "thread_delete") {
      const { thread, stamp } = params as FindCalls["thread_delete"]["params"];
      // (the first press for "window" comes too late)
      if (thread === "window" && looks++ === 0 || !stamp.startsWith(thread)) return { error: "It was gone on with meanwhile. Look again.", code: "changed" };
      lists.out(thread);
      return { kept: "~/.local/share/mallee/deleted/claude" };
    }
    if (method === "older") {
      const { of, next } = params as FindCalls["older"]["params"];
      const from = Number(next ?? 0);
      const its = all[of];
      return { threads: its.slice(from, from + PAGE), total: its.length, ...(from + PAGE < its.length && { next: `${from + PAGE}` }) };
    }
    const { words, next, thread } = params as FindCalls["search"]["params"];
    if (words === "fail") return { error: "The threads can’t be read now." };
    const part = Number(next ?? 0);
    const has = (text: string): boolean => words.toLowerCase().split(" ").every((w) => text.toLowerCase().includes(w));
    const files = part === 0 && thread !== undefined ? ["src/till.ts", "src/kettle.ts", "src/shelf.ts"].filter(has) : [];
    return {
      threads: part === 0 ? [...all.older, ...all.archived, ...all.hidden].filter((t) => has(t.title)) : [],
      ...(part === 0 && { files }),
      said: SAID.filter((s, i) => i % 4 === part && has(s.text)), looked: [60, 140, 200, 243][part] ?? 243, of: 243, ...(part < 3 && { next: `${part + 1}` }),
    };
  };
  return async (method, params) => {
    await new Promise((done) => setTimeout(done, wait));
    const told = answer(method, params);
    return (typeof told === "object" && "error" in told ? told : { result: told }) as Awaited<ReturnType<FindAsk>> as never;
  };
}
