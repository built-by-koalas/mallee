// What a screen reader is told of a question: who asks what, and of a permission its command too.
import { changeOf, ONLY_BLANKS, onlyBlanks, signs } from "../question.ts";
import type { Question } from "../wire.ts";
import type { Draft } from "./answer.ts";

/** So much of a command is read out: longer ones are listened to in the card. */
const READ = 300;

export const who = (q: Question): string => q.asked_by.name || q.asked_by.agent;

/** Its title is mallee's own words, not the agent's. */
export const ours = (q: Question): boolean => q.plan === true || q.kind === "permission";

export function title(q: Question): string {
  if (q.plan) return `${who(q)} has a plan. May it start?`;
  const change = q.kind === "permission" ? changeOf(q) : undefined;
  if (change) return `${who(q)} wants to ${change.tool === "Edit" ? "change" : change.replaces ? "write anew" : "write"} a file`;
  if (q.kind === "permission") return q.command === undefined ? `${who(q)} asks for your permission` : `${who(q)} wants to run a command`;
  return q.text.split("\n")[0] ?? "";
}

const exact = (text: string): string => signs(text).map((p) => ("sign" in p ? ` ${p.sign} ` : p.text)).join("");

function start(command: string): string {
  const all = [...command];
  return all.length <= READ ? exact(command) : `${exact(all.slice(0, READ).join(""))} … That is only its start: ${all.length - READ} more characters follow. Read them in the card.`;
}

/** `opens`: it can be answered. Where that comes a moment later, the question is read out once more, without the last words. */
export function spoken(q: Question, d: Draft, opens: boolean): string {
  if (d.sent !== undefined) return "Answer sent";
  if (d.flies) return "Sending your answer";
  const change = changeOf(q);
  const of = q.command !== undefined ? start(q.command) : !change ? exact(q.text)
    : `${exact(change.path)}. ${onlyBlanks(change) ? `${ONLY_BLANKS} ` : ""}${change.tool === "Edit" ? `Takes out${change.all ? ", in every place" : ""}: ${start(change.old)} ` : ""}Puts in: ${start(change.new)}`;
  const asks = q.kind === "permission" ? `${exact(title(q))}: ${of}` : `${exact(who(q))} asks: ${exact(q.text)}`;
  return `${d.note?.of === "new" ? "This is a new question. " : ""}${asks}${opens ? "" : " (It can’t be answered here yet.)"}`;
}
