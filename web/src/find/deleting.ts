import type { ThreadId } from "../wire.ts";
import type { Ends, FindAsk } from "./calls.ts";

/** "reads": the question stands there, and its button does nothing yet. "long": still being deleted. "stuck": it couldn't be looked at. */
export interface Stands { at: "looks" | "reads" | "asks" | "deletes" | "long" | "stuck"; ends?: Ends; says?: string }

/** Looks first, then asks: what is pressed goes for what was shown, and for nothing else. After each look a moment passes:
 *  the second press of a double click must not answer a question that nobody has read. */
export class Deleting {
  stands: Stands = { at: "looks" };
  private readonly thread: ThreadId;
  private readonly ask: FindAsk;
  private readonly tell: (stands: Stands) => void;
  private readonly wait: number;
  private why: string | undefined;

  constructor(thread: ThreadId, ask: FindAsk, tell: (stands: Stands) => void, wait = 1000) {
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

  /** Where its file lies now, or why it wasn't deleted. Nothing: the press didn't count. */
  async press(): Promise<{ kept: string } | { why: string } | undefined> {
    const { at, ends } = this.stands;
    if (at !== "asks" || ends?.delete !== true) return undefined;
    this.why = undefined;
    this.to({ at: "deletes", ends });
    const long = setTimeout(() => this.to({ at: "long", ends }), 3000);
    const told = await this.ask("thread_delete", { thread: this.thread, stamp: ends.stamp }, crypto.randomUUID());
    clearTimeout(long);
    if (!("error" in told)) return told.result;
    return { why: told.code === "maybe" ? `Nobody knows whether it was deleted. ${told.error}` : `Not deleted. ${told.error}` };
  }
}
