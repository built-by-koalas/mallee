import { EVERYWHERE, type Far, type Halt, type Stood, type StopCalls, type Stops } from "./calls.ts";

export type Looked = StopCalls["stop_look"]["result"];

const n = (many: number, one: string, more = `${one}s`): string => `${many} ${many === 1 ? one : more}`;
const and = (all: string[]): string => (all.length < 2 ? all.join("") : `${all.slice(0, -1).join(", ")} and ${all.at(-1)}`);

const sum = (all: (number | undefined)[]): number | undefined => (all.some((a) => a !== undefined) ? all.reduce<number>((s, a) => s + (a ?? 0), 0) : undefined);

/** The numbers of one place; of everything they are those of all projects together. */
export function of(looked: Looked, place: string): Omit<Stops, "place" | "name"> | undefined {
  if (place !== EVERYWHERE) return looked.projects.find((p) => p.place === place);
  const all = looked.projects;
  const [messages, tasks, runs, drafts, stopped, goes_on] = (["messages", "tasks", "runs", "drafts", "stopped", "goes_on"] as const).map((of) => sum(all.map((p) => p[of])));
  return {
    agents: all.reduce((s, p) => s + p.agents, 0), works: all.reduce((s, p) => s + p.works, 0), asks: all.flatMap((p) => p.asks),
    ...(messages !== undefined && { messages }), ...(tasks !== undefined && { tasks }), ...(runs !== undefined && { runs }), ...(drafts !== undefined && { drafts }), ...(goes_on !== undefined && { goes_on }), ...(stopped !== undefined && { stopped }),
  };
}

/** Who works there, for the head of the question. */
export function atWork(looked: Looked, place: string, name: string): string {
  const works = of(looked, place)?.works ?? 0;
  if (place !== EVERYWHERE) return works === 0 ? `No agent works in ${name}.` : `${n(works, "agent works", "agents work")} in ${name}.`;
  const busy = looked.projects.filter((p) => p.works > 0);
  return works === 0 ? "No agent works on this computer." : `${n(works, "agent works", "agents work")} in ${n(busy.length, "project")}: ${busy.map((p) => `${p.name} ${p.works}`).join(", ")}.`;
}

/** What is held meanwhile, or goes with a lift. */
export const waiting = (its: Pick<Stops, "messages" | "tasks" | "runs">, runs = false): string | undefined => {
  const all = [its.messages ? n(its.messages, "message") : "", its.tasks ? `${n(its.tasks, "task")} for a helper` : "", runs && its.runs ? n(its.runs, "factory run") : ""].filter(Boolean);
  return all.length > 0 ? and(all) : undefined;
};

export function stopping(looked: Looked, place: string): string[] {
  const its = of(looked, place);
  if (!its) return [];
  const held = waiting(its);
  const asks = its.asks.map((a) => `“${a.name}”`);
  const named = asks.length > 3 ? [...asks.slice(0, 2), `${asks.length - 2} more`] : asks;
  return [
    `Every thread stays open. mallee starts and sends nothing by itself until you lift it${held === undefined ? "." : `: ${held} ${(its.messages ?? 0) + (its.tasks ?? 0) === 1 ? "waits" : "wait"}.`}${its.runs ? ` ${n(its.runs, "factory run finishes the step it is in, then waits.", "factory runs finish the step they are in, then wait.")}` : ""}`,
    `${asks.length === 0 ? "" : asks.length === 1 ? `${named[0]} asks you something. Its question stays open. ` : `${and(named)} ask you something. Their questions stay open. `}Servers and tests go on.`,
    ...far(looked, place),
  ];
}

function far({ machines = [] }: Looked, place: string): string[] {
  const [can, not] = [machines.filter((m) => m.why === undefined), machines.filter((m) => m.why !== undefined)];
  if (machines.length === 0) return [];
  const stopped = can.length === 0 ? "" : place === EVERYWHERE ? `${and(can.map((m) => (m.works ? `${m.name} (${m.works} at work)` : m.name)))} ${can.length === 1 ? "is" : "are"} stopped too.` : `The same project is stopped on ${and(can.map((m) => m.name))} too.`;
  return [["On other machines:", stopped, ...not.map((m) => `${m.name} can’t be stopped from here: ${m.why} Its agents go on.`)].filter(Boolean).join(" ")];
}

export function closing(looked: Looked, place: string, name: string): { title: string; says: string[]; loses?: string } {
  const its = of(looked, place) ?? { agents: 0, works: 0, asks: [] };
  const lost = [waiting(its), its.drafts ? `words in ${n(its.drafts, "message box", "message boxes")}` : undefined].filter((l) => l !== undefined);
  const where = place === EVERYWHERE ? "on this computer" : `in ${name}`;
  return {
    title: its.agents === 1 ? `Close the agent ${where}?` : `Close all ${its.agents} agents ${where}?`,
    says: [
      [
        its.works > 0 && `${its.works === 1 ? "1 is at work and is" : `${its.works} are at work and are`} cut off in the middle.`,
        its.asks.length > 0 && `${n(its.asks.length, "question ends", "questions end")} with them.`,
        "Their threads stay, and each can be resumed.",
        its.runs && n(its.runs, "factory run ends and can’t be taken up again.", "factory runs end and can’t be taken up again."),
      ].filter(Boolean).join(" "),
      `${place === EVERYWHERE ? "Everything" : name} stays stopped after that, until you lift it.${looked.machines?.length ? " Agents on other machines aren’t closed." : ""}`,
    ],
    ...(lost.length > 0 && { loses: `Nobody was told these, and they are lost: ${lost.join(", and ")}.` }),
  };
}

/** Who goes on although they were told to stop, and what isn't known of other machines. Nobody: all is well. */
export function late(stood: readonly Stood[], machines: readonly Far[] = []): { title: string; who: Stood[]; far: string[] } | undefined {
  const who = stood.filter((s) => s.how === "works");
  const others = machines.flatMap((m) => (m.unsure ? [`Nobody can say whether ${m.name} is stopped. ${m.why ?? ""}`.trim()] : m.why !== undefined ? [`${m.name} was not stopped: ${m.why}`]
    : (m.stood ?? []).filter((s) => s.how === "works").map((s) => `${s.name} on ${m.name} is still at work.`)));
  if (who.length === 0 && others.length === 0) return undefined;
  const all = who.length + stood.filter((s) => s.how === "rests").length;
  return { title: who.length > 0 ? `${all - who.length} of ${all} ${all === 1 ? "is" : "are"} stopped` : "Stopped here, but not everywhere", who, far: others };
}

export const clock = (at: number, now = new Date()): string => {
  const then = new Date(at);
  const time = then.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  return then.toDateString() === now.toDateString() ? time : `${then.toLocaleDateString("en-GB", { day: "numeric", month: "short" })}, ${time}`;
};

export const whose = (halt: Halt): string => (halt.place === EVERYWHERE ? "All agents" : `All agents of ${halt.name ?? "this project"}`);

export function lifting(halt: Halt, others: readonly Halt[], looked: Looked | undefined): string[] {
  const its = looked && of(looked, halt.place);
  const goes = its && waiting(its, true);
  const over = halt.place !== EVERYWHERE && others.some((h) => h.place === EVERYWHERE);
  return [
    `${whose(halt)} ${halt.at > 0 ? `have been stopped since ${clock(halt.at)}.` : "are stopped."}`,
    over ? "Everything on this computer is stopped as well, and stays so: nothing goes before that is lifted too."
      : `${goes === undefined ? "What waits goes now." : `What waits goes now: ${goes}.`} ${its?.stopped ? `The ${its.stopped === 1 ? "one that was stopped rests" : `${its.stopped} that were stopped rest`} until you write to them.` : "Agents that were stopped rest until you write to them."}`,
  ];
}

/** On the row over the projects. `works`: those the list shows at work. */
export const stands = (halts: readonly Halt[]): string =>
  halts.some((h) => h.place === EVERYWHERE) ? "All stopped" : halts.length === 1 ? `${halts[0]?.name ?? "A project"} is stopped` : `${halts.length} projects are stopped`;

/** Whether a line of what can be done has each word that was typed. */
export const sought = (says: string, words: string): boolean => words.trim().length > 1 && words.toLowerCase().trim().split(/\s+/).every((w) => says.toLowerCase().split(" ").some((s) => s.startsWith(w)));
