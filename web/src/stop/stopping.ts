import type { ThreadId } from "../wire.ts";
import { EVERYWHERE, type Halt, type StopAsk, type StopCalls } from "./calls.ts";
import { late, type Looked } from "./words.ts";

/** `step`: which question stands there. `at`: "looks": its numbers are read. "reads": they have just come, and a press doesn't count yet.
 *  "asks": it does. "does": pressed. "stuck": it couldn't be looked at. */
export interface Stands {
  step: "stop" | "close" | "late" | "lift";
  at: "looks" | "reads" | "asks" | "does" | "stuck";
  /** missing until it is known where the open thread is */
  place?: string;
  looked?: Looked;
  late?: NonNullable<ReturnType<typeof late>>;
  /** why the last press did nothing */
  says?: string;
}
type Told<M extends keyof StopCalls> = { result: StopCalls[M]["result"] } | { error: string; code?: string };

/** For stopping all, closing all and lifting. Nothing is pressed for what wasn't shown: after everything new a moment passes. And nothing is tried again by itself. */
export class Stopping {
  stands: Stands;
  private readonly ask: StopAsk;
  private readonly tell: (stands: Stands) => void;
  private readonly thread: ThreadId | undefined;
  private readonly wait: number;
  private looks = 0;

  constructor(first: { step: "stop" | "lift"; place?: string }, thread: ThreadId | undefined, ask: StopAsk, tell: (stands: Stands) => void, wait = 700) {
    this.stands = { ...first, at: "looks" };
    this.thread = thread;
    this.ask = ask;
    this.tell = tell;
    this.wait = wait;
  }

  private to(stands: Stands): void {
    this.stands = stands;
    this.tell(stands);
  }
  private shows(stands: Omit<Stands, "at">): void {
    const reads: Stands = { ...stands, at: "reads" };
    this.to(reads);
    setTimeout(() => { if (this.stands === reads) this.to({ ...reads, at: "asks" }); }, this.wait);
  }

  async look(says?: string): Promise<void> {
    const mine = ++this.looks;
    const { says: _, ...was } = this.stands;
    this.to({ ...was, at: "looks", ...(says !== undefined && { says }) });
    const told = await this.ask("stop_look", { ...(this.thread !== undefined && { thread: this.thread }) });
    if (mine !== this.looks || this.stands.at !== "looks") return;
    const now = this.stands;
    if ("error" in told) {
      // (to lift it the numbers aren't needed)
      if (now.step === "lift") return this.shows({ ...now, says: [says, `What waits can’t be counted now. ${told.error}`].filter(Boolean).join(" ") });
      return this.to({ ...now, at: "stuck", says: [says, told.error].filter(Boolean).join(" ") });
    }
    const looked = told.result;
    const known = now.place === EVERYWHERE || looked.places.some((p) => p.place === now.place);
    this.shows({ ...now, looked, place: (now.step === "lift" || known) && now.place !== undefined ? now.place : looked.here ?? EVERYWHERE });
  }

  choose(place: string): void {
    const { step, at, looked } = this.stands;
    if (at === "does" || place === this.stands.place) return;
    if (at === "looks") return this.to({ ...this.stands, place });
    this.shows({ step, place, ...(looked && { looked }) });
  }
  /** To the second question before all are closed, and back. */
  turn(step: "stop" | "close"): void {
    const { at, place, looked } = this.stands;
    if (at === "does" || !looked || place === undefined) return;
    this.shows({ step, place, looked });
  }

  /** True: done, and nothing is left to say. A sentence: done, but for that. Nothing: the press didn't count, or something new stands there. */
  async press(what: "work" | "close" | "lift" | "go_on", halt?: Halt): Promise<true | string | undefined> {
    const { step, at, place, looked } = this.stands;
    if (at !== "asks" || place === undefined || step !== { work: step === "late" ? "late" : "stop", close: "close", lift: "lift", go_on: "lift" }[what]) return undefined;
    if (what === "close" && !looked) return undefined;
    if ((what === "lift" || what === "go_on") && halt?.place !== place) return undefined;
    const { says: _, ...was } = this.stands;
    this.to({ ...was, at: "does" });
    const key = crypto.randomUUID();
    if (what === "lift" || what === "go_on") {
      const told: Told<"lift"> = await this.ask("lift", { place, at: halt?.at ?? 0, ...(what === "go_on" && { go_on: true as const }) }, key);
      if ("error" in told) return this.failed(told, "whether the stop was lifted");
      const { machines = [], untold = 0, unsure = 0 } = told.result;
      const left = [
        ...machines.map((m) => (m.unsure ? `Nobody knows whether the stop is lifted on ${m.name}: ${m.why}` : `${m.name} is still stopped: ${m.why}`)),
        ...(untold > 0 ? [`${untold} ${untold === 1 ? "wasn’t" : "weren’t"} told to go on. Write to ${untold === 1 ? "it" : "them"}.`] : []),
        ...(unsure > 0 ? [`Nobody knows whether ${unsure} ${unsure === 1 ? "was" : "were"} told to go on. Look there first.`] : []),
      ];
      return left.length === 0 || `The stop is lifted here. ${left.join(" ")}`;
    }
    if (what === "close") {
      const told: Told<"stop_close"> = await this.ask("stop_close", { place, stamp: looked?.places.find((p) => p.place === place)?.stamp ?? "" }, key);
      if ("error" in told) return this.failed(told, "whether all of them were closed");
      const left = told.result.left;
      if (left.length === 0) return true;
      this.shows({ step: "late", place, late: { title: `${left.length} couldn’t be closed`, who: left, far: [] } });
      return undefined;
    }
    const told: Told<"stop_work"> = await this.ask("stop_work", { place }, key);
    if ("error" in told) return this.failed(told, "whether all of them were stopped");
    const its = late(told.result.stood, told.result.machines);
    if (!its) return true;
    this.shows({ step: "late", place, late: its });
    return undefined;
  }

  private async failed(told: { error: string; code?: string }, what: string): Promise<undefined> {
    const says = told.code === "maybe" ? `Nobody knows ${what}. ${told.error}` : told.error;
    // (who goes on is named by the press alone: that stays there, to be tried again)
    if (this.stands.step === "late") this.shows({ ...this.stands, says });
    else await this.look(says);
    return undefined;
  }
}
