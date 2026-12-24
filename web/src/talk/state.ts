// One card for every command, read, edit and search (PARTS-AGENTS.md): what its head says, in the terminal's words and
// signs (src/view.rs `step_row`).
export type State = "running" | "asks" | "failed" | "rejected" | "interrupted";

/** Nothing for one that is done. */
export function stateOf(status: string, running: boolean, asks = false): State | undefined {
  if (status === "error") return "failed";
  if (status === "rejected" || status === "interrupted") return status;
  if (!running && status !== "running") return undefined;
  return asks ? "asks" : "running";
}

export const bad = (state: State): boolean => state === "failed" || state === "rejected" || state === "interrupted";

const SIGNS: Partial<Record<string, string>> = { Read: "≡", Edited: "✎", Wrote: "✎", Updated: "✎", Created: "✎", Ran: "$", Searched: "⌕", Grep: "⌕", Glob: "⌕", Listed: "▸", Fetched: "⇣" };

/** A step's sign and what it did. The sign says "Edited" and "Ran"; where it doesn't, the word stays. */
export function head(said: string): { sign: string; what: string } {
  const [verb = "", ...rest] = said.split(" ");
  const sign = SIGNS[verb];
  const drops = sign === "✎" || sign === "$";
  return { sign: sign ?? "◎", what: drops && rest.length > 0 ? rest.join(" ") : said };
}
