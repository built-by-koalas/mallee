// Made-up older threads and answers for finding: for its tests and its looks in `?sample=shop`. In no built page.
import type { FindAsk, FindCalls, Listed, Said, Shelf } from "./calls.ts";

const DAY = 86_400;
const listed = (thread: string, title: string, days: number, agent = "claude"): Listed => ({ thread, title, agent, project: "shop", active: Math.floor(Date.now() / 1000) - days * DAY });
const many = (n: number, of: string, from: number): Listed[] => Array.from({ length: n }, (_, i) => listed(`${of}-${i}`, `Count shelf ${i + 1}`, from + i));

const SHELVES: Record<Shelf, Listed[]> = {
  older: [listed("receipt", "Mail a receipt", 21), listed("pictures", "Move the pictures out of the page", 22, "codex"), listed("reload", "A cart that survives a reload", 40), listed("sort", "Sort by price", 44), listed("kettles", "Two kettles, one picture", 45), ...many(90, "older", 50)],
  archived: [listed("header", "Try a darker header", 130), listed("font", "Which font for prices", 150, "codex"), ...many(29, "archived", 160)],
  hidden: [listed("vitest", "Move to vitest", 9), listed("stamps", "Stamps on the parcels", 12)],
};
const SAID: Said[] = [
  { ...listed("till", "Round the till’s totals once, at the end", 0), who: "agent", text: "A test: the last kettle in a cart is sold out for everyone else." },
  { ...listed("seeds", "Seed packets by season", 0, "codex"), who: "agent", text: "The kettle costs 24.90, which is 2489.9999999999995 as it stands. Rounded once it is 2490." },
  { ...listed("reload", "A cart that survives a reload", 40), who: "person", text: "put a kettle in, reload, and it’s gone. Can the browser keep it?" },
  ...many(9, "older", 50).map((t): Said => ({ ...t, who: "agent", text: "One kettle, <b>two</b> cups." })),
];

const PAGE = 40;
/** Four parts, half a second each. "fail" can't be looked for. */
export function finds(changes: (method: "rename" | "mark", params: FindCalls["rename" | "mark"]["params"]) => void, wait = 500): FindAsk {
  const answer = <M extends keyof FindCalls>(method: M, params: FindCalls[M]["params"]): FindCalls[keyof FindCalls]["result"] | { error: string } => {
    if (method === "rename" || method === "mark") {
      const its = params as FindCalls["rename" | "mark"]["params"];
      if ("archived" in its) SHELVES.archived = SHELVES.archived.filter((t) => t.thread !== its.thread);
      changes(method, its);
      return true;
    }
    if (method === "older") {
      const { of, next } = params as FindCalls["older"]["params"];
      const from = Number(next ?? 0);
      const all = SHELVES[of];
      return { threads: all.slice(from, from + PAGE), total: all.length, ...(from + PAGE < all.length && { next: `${from + PAGE}` }) };
    }
    const { words, next } = params as FindCalls["search"]["params"];
    if (words === "fail") return { error: "The threads can’t be read now." };
    const part = Number(next ?? 0);
    const has = (text: string): boolean => words.toLowerCase().split(" ").every((w) => text.toLowerCase().includes(w));
    return {
      threads: part === 0 ? [...SHELVES.older, ...SHELVES.archived, ...SHELVES.hidden].filter((t) => has(t.title)) : [],
      said: SAID.filter((s, i) => i % 4 === part && has(s.text)), looked: [60, 140, 200, 243][part] ?? 243, of: 243, ...(part < 3 && { next: `${part + 1}` }),
    };
  };
  return async (method, params) => {
    await new Promise((done) => setTimeout(done, wait));
    const told = answer(method, params);
    return typeof told === "object" && "error" in told ? told : { result: told as FindCalls[typeof method]["result"] };
  };
}
