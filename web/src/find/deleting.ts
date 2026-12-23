import type { ThreadId } from "../wire.ts";
import type { Ends, FindAsk, FindCalls } from "./calls.ts";

/** "reads": the question stands there, and its button does nothing yet. "does": pressed. "long": still being done. "stuck": it couldn't be looked at. */
export interface Stands { at: "looks" | "reads" | "asks" | "does" | "long" | "stuck"; ends?: Ends; says?: string }

export type Last = "thread_end" | "thread_delete";

/** For ending and for deleting. Looks first, then asks: what is pressed goes for what was shown, and for nothing else. After each look a moment passes:
 *  the second press of a double click must not answer a question that nobody has read. */
export class Deleting<M extends Last> {
  stands: Stands = { at: "looks" };
  private readonly method: M;
  private readonly thread: ThreadId;
  private readonly ask: FindAsk;
  private readonly tell: (stands: Stands) => void;
  private readonly wait: number;
  private why: string | undefined;

  constructor(method: M, thread: ThreadId, ask: FindAsk, tell: (stands: Stands) => void, wait = 1000) {
    this.method = method;
    this.thread = thread;
    this.ask = ask;
    this.tell = tell;
    this.wait = wait;
  }

  private to(stands: Stands): void {
    this.stands = stands;
    this.tell(stands);
  }

  /** `says`: why the last press did nothing. It stands there until the next one, however often it is looked at again. */
  async look(says = this.why): Promise<void> {
    const { ends } = this.stands;
    this.why = says;
    const why = says !== undefined && { says };
    this.to({ at: "looks", ...(ends && { ends }), ...why });
    const told = await this.ask("thread_ends", { thread: this.thread });
    if ("error" in told) return this.to({ at: "stuck", ...(ends && { ends }), says: [says, told.error].filter(Boolean).join(" ") });
    const reads: Stands = { at: "reads", ends: told.result, ...why };
    this.to(reads);
    setTimeout(() => { if (this.stands === reads) this.to({ ...reads, at: "asks" }); }, this.wait);
  }

  /** What came of it, or why it wasn't done. Nothing: the press didn't count. */
  async press(): Promise<{ done: FindCalls[M]["result"] } | { why: string } | undefined> {
    const { at, ends } = this.stands;
    const ending = this.method === "thread_end";
    if (at !== "asks" || ends?.[ending ? "end" : "delete"] !== true) return undefined;
    this.why = undefined;
    this.to({ at: "does", ends });
    const long = setTimeout(() => this.to({ at: "long", ends }), 3000);
    const told = await this.ask<Last>(this.method, { thread: this.thread, stamp: ends.stamp }, crypto.randomUUID());
    clearTimeout(long);
    if (!("error" in told)) return { done: told.result as FindCalls[M]["result"] };
    return { why: told.code === "maybe" ? `Nobody knows whether it ${ending ? "has ended" : "was deleted"}. ${told.error}` : `Not ${ending ? "ended" : "deleted"}. ${told.error}` };
  }
}
