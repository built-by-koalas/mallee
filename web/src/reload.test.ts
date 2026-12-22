import assert from "node:assert/strict";
import { test } from "node:test";
import { Desk } from "./desk.ts";
import { Keeps } from "./keeps.ts";
import type { Link } from "./link.ts";
import { read, type Calls, type OpenState } from "./wire.ts";
import type { Open } from "./world.ts";

/** Numbers that look like chance, and are the same each time. */
function chance(seed: number): (most: number) => number {
  let s = seed;
  return (most) => {
    s = (s + 0x6d2b79f5) | 0;
    let t = Math.imul(s ^ (s >>> 15), 1 | s);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) % most;
  };
}

const FROM = Number(process.env["FROM"] ?? 0);
const RUNS = Number(process.env["RUNS"] ?? 40);
const target = { pane: "%1", pid: 1, agent: "claude", conv: "c" };
const all = [1, 2, 3, 4, 5].map((n) => `Count the plums ${n}.`);

/** Five messages, each sent, or left to wait, or taken back; and at a moment by chance the window is loaded anew, with or
 *  without what it remembers, or another one takes the thread, or it gets its name. Gives what is wrong at the end. */
async function plays(seed: number, tick: (ms: number, step?: number) => Promise<void>): Promise<string | undefined> {
  const some = chance(seed);
  const wait = (most: number): Promise<void> => new Promise((done) => setTimeout(done, some(most)));
  const story: string[] = [];
  // What mallee and the agent have: it outlasts each window.
  const keeps = new Keeps();
  let turns = ["Count the pears"];
  let [busy, name] = [false, "a"];
  let owner: object | undefined;
  let here!: { desk: Desk; me: object; memory: { kept?: string } };
  const now = (): Open => ({
    thread: name, by: name, view: 1, asked: false,
    state: { event: "state", thread: name, agent: "claude", busy, stopping: false, interrupted: false, starting: false, sign_in: false, unconfirmed: false, target } as OpenState,
    entries: turns.map((text, i) => ({ id: `${i}`, before: false, turn: read(JSON.stringify({ n: i + 1, kind: "asked", text })) })),
  });
  const looks = (): void => void (owner === here.me && here.desk.look(now()));
  const types = async (text: string): Promise<object> => {
    await wait(150);
    const through = turns.length;
    const how = some(8);
    if (how === 0) return { error: "It works on something.", code: "busy" };
    if (how !== 1) setTimeout(() => {
      turns = [...turns, text];
      looks();
    }, some(200));
    return how <= 2 ? { error: "The connection was lost.", code: "maybe" } : { result: { through } };
  };
  /** All that mallee was ever told, and what it can't know: the window went, with its memory, before it told it. */
  let heard = "";
  const unheard = new Set<string>();
  const does = async (method: string, params: object, key: string): Promise<object> => {
    heard += `${JSON.stringify(params)}\n`;
    const gives = (r: object | true): object => (typeof r === "object" && "error" in r ? r : { result: r });
    if (method === "kept") return gives(keeps.kept((params as Calls["kept"]["params"]).mine));
    if (method === "draft") return gives(keeps.save(params as Calls["draft"]["params"]));
    if (method === "queue") return gives(keeps.wait(params as Calls["queue"]["params"], key));
    if (method === "unqueue") return gives(((keeps.queue = keeps.queue.filter((w) => w.id !== (params as { id: string }).id)), true));
    const says = params as Calls["say"]["params"];
    if ("text" in says) {
      const old = keeps.sent.find((s) => says.done?.includes(s.key));
      const kept = keeps.say(says, key);
      if (kept !== true) return kept;
      const told = await types(says.text);
      if ("result" in told) keeps.told(key, { through: turns.length });
      else if ("code" in told && told.code === "busy" && (!old || old.failed !== undefined)) keeps.told(key, { failed: "It works on something." });
      return told;
    }
    const [first] = keeps.queue;
    if (first?.id !== says.queued || first.held !== undefined) return { error: "It doesn’t wait any more.", code: "changed" };
    const { text, id } = first;
    const holds = (more: object): void => void (keeps.queue = keeps.queue.map((w) => (w.id === id ? { id, text, ...more } : w)));
    holds({ held: "It may be there.", maybe: true });
    const told = await types(text);
    if ("result" in told) keeps.queue = keeps.queue.filter((w) => w.id !== id);
    else if ("code" in told && told.code === "busy") holds({});
    return told;
  };
  const window = (memory: { kept?: string }): void => {
    const me = {};
    const alive = (): boolean => here.me === me;
    const ask = (async (method: string, params: object, key = "") => {
      if (!alive()) return new Promise<never>(() => {});
      await wait(30);
      const told = owner === me ? await does(method, params, key) : { error: "Another window has it.", code: "changed" };
      await wait(30);
      return alive() ? read(JSON.stringify(told)) : new Promise<never>(() => {});
    }) as unknown as Link["ask"];
    const desk = new Desk(ask, () => {}, { read: () => memory.kept, write: (text) => void (alive() && (memory.kept = text)) });
    here = { desk, me, memory };
    setTimeout(() => {
      if (!alive()) return;
      owner = me;
      keeps.opened();
      void desk.load(name);
      looks();
    }, some(40));
  };
  /** Loaded anew, or in another browser. */
  const anew = (): void => {
    const how = some(3);
    story.push(["reload", "reload, nothing remembered", "another window"][how] ?? "");
    here.desk.closes();
    if (how !== 0) for (const text of all) if (typed.has(text) && !heard.includes(text)) unheard.add(text);
    window(how === 0 ? { ...here.memory } : {});
  };
  const typed = new Set<string>();
  const box = () => here.desk.box(name);

  window({});
  await tick(150);
  for (const text of all) {
    const { desk } = here;
    const before = box().text;
    const whole = before === "" ? text : `${before}\n\n${text}`;
    if (some(3) === 0) {
      desk.type(name, whole.slice(0, -4)); // a rest while typing: this much is saved
      await tick(600, 20);
    }
    desk.type(name, whole);
    typed.add(text);
    const how = some(4);
    story.push(`${text} ${["sent", "sent", "waits", "only typed"][how]}`);
    if (how === 2) {
      busy = true;
      looks();
      void desk.wait(now());
    } else if (how !== 3) desk.send(now());
    await tick(some(some(2) === 0 ? 60 : 400));
    if (some(4) === 0) {
      const was = name;
      name = `${name}+`;
      story.push("named");
      if (owner === here.me) here.desk.rename(was, name);
      looks();
    }
    const [waits] = box().queue;
    // Pressed by somebody who knows that it isn't there.
    const failed = box().sent.find((s) => (s.at === "failed" || s.at === "maybe") && !turns.some((t) => t.includes(s.text)));
    if (waits && !waits.maybe && some(2) === 0) {
      story.push("taken back");
      void here.desk.takeBack(name, waits.id);
    } else if (failed?.at === "failed" && some(2) === 0) {
      story.push("again");
      here.desk.again(now(), failed.key);
    } else if (failed?.at === "failed") {
      story.push("put back");
      here.desk.back(name, failed.key);
    }
    await tick(some(120));
    if (some(4) !== 0) anew();
    await tick(150);
    busy = false;
    looks();
    await tick(some(100));
  }
  await tick(5000, 25);
  window({ ...here.memory });
  await tick(5000, 25);
  const { text, sent, queue } = box();
  const places = [...turns, ...sent.map((s) => s.text), ...queue.filter((w) => !w.maybe || !turns.includes(w.text)).map((w) => w.text), text].join("\n");
  const wrong = all.filter((t) => places.split(t).length !== 2 && !(unheard.has(t) && !places.includes(t)));
  const half = text.split("\n").filter((line) => line !== "" && !all.includes(line) && unheard.size === 0);
  return wrong.length + half.length === 0 ? undefined : JSON.stringify({ seed, wrong, half, story, turns: turns.slice(1), box: text, sent: sent.map((s) => [s.text, s.at]), queue, draft: keeps.draft });
}

test("whatever happens to its window, each message is in exactly one place, and none in the box that went", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const tick = async (ms: number, step = 10): Promise<void> => {
    for (let at = 0; at < ms; at += step) {
      t.mock.timers.tick(step);
      await new Promise(setImmediate);
    }
  };
  const wrong: string[] = [];
  for (let seed = FROM; seed < FROM + RUNS; seed++) {
    const told = await plays(seed, tick);
    if (told !== undefined) wrong.push(told);
  }
  assert.equal(wrong.length, 0, `${wrong.length} of ${RUNS}, as\n${wrong.slice(0, 3).join("\n")}`);
});
