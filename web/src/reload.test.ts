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
 *  without what it remembers, or another one takes the thread, for good or for a while, or it gets its name. In half of the plays the line breaks
 *  within any call, or the disk refuses. Gives what is wrong at the end. */
async function plays(seed: number, tick: (ms: number, step?: number) => Promise<void>): Promise<string | undefined> {
  const some = chance(seed);
  const wait = (most: number): Promise<void> => new Promise((done) => setTimeout(done, some(most)));
  const story: string[] = [];
  let breaks = some(2) === 0;
  const whole = !breaks;
  // What mallee and the agent have: it outlasts each window.
  const keeps = new Keeps();
  let turns = ["Count the pears"];
  let [busy, name] = [false, "a"];
  let owner: object | undefined;
  let here!: { desk: Desk; me: object; memory: { kept?: string }; closed: boolean };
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
    if (how <= 2) waited = undefined; // (one of which nobody knows, or that was refused, can hold it up)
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
    if (method === "draft") assert.ok(Array.isArray((params as Calls["draft"]["params"]).over), "a draft without `over`");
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
    const own: typeof here = { desk: undefined!, me, memory, closed: false };
    const alive = (): boolean => !own.closed;
    const ask = (async (method: string, params: object, key = "") => {
      if (!alive()) return new Promise<never>(() => {});
      // (the last save, where it does arrive: before all that is still on its way)
      if (arrives) return owner === me ? does(method, params, key) as never : new Promise<never>(() => {});
      await wait(30);
      if (gone) return read(JSON.stringify({ error: "Not connected. Nothing was sent.", code: "stream" }));
      const luck = breaks ? some(16) : 16;
      if (luck < 4) story.push(`${method} ${["not connected", "never arrives", "answer lost", "refused by the disk"][luck]}`);
      if (luck === 0) return read(JSON.stringify({ error: "Not connected. Nothing was sent.", code: "stream" }));
      if (luck === 1) return read(JSON.stringify({ error: "The connection was lost on the way.", code: "maybe" }));
      if (luck === 3 && owner === me) return read(JSON.stringify({ error: "It couldn’t be saved.", code: "unsaved" }));
      // (what is kept is told to each)
      const told = owner === me || method === "kept" ? await does(method, params, key) : { error: "Another window has it.", code: "changed" };
      await wait(30);
      if (luck === 2) return alive() ? read(JSON.stringify({ error: "The connection was lost on the way.", code: "maybe" })) : new Promise<never>(() => {});
      return alive() ? read(JSON.stringify(told)) : new Promise<never>(() => {});
    }) as unknown as Link["ask"];
    const desk = new Desk(ask, () => {}, { read: () => memory.kept, write: (text) => void (alive() && (memory.kept = text)) });
    own.desk = desk;
    here = own;
    const called = name;
    setTimeout(() => {
      if (!alive()) return;
      owner = me;
      keeps.opened();
      desk.wasCalled(called, name);
      void desk.load(name);
      looks();
    }, some(40));
  };
  let arrives = false;
  let gone = false;
  /** Written by somebody else, in a window that had the thread while this one's line was gone. */
  const theirs: string[] = [];
  /** Loaded anew, or in another browser. */
  const anew = (): void => {
    const how = some(3);
    story.push(["reload", "reload, nothing remembered", "another window"][how] ?? "");
    // For good, and its last save arrives: then nothing may be missing.
    arrives = how !== 0 && some(3) !== 0;
    const safe = arrives && owner === here.me;
    here.desk.closes();
    here.closed = true;
    if (arrives) story.push("last save arrives");
    arrives = false;
    if (how !== 0 && !safe) for (const text of [...all, ...ons]) if ((typed.has(text) || ons.includes(text)) && !heard.includes(text)) unheard.add(text);
    window(how === 0 ? { ...here.memory } : {});
  };
  /** Typed while the line was gone. */
  const ons: string[] = [];
  const typed = new Set<string>();
  /** Typed, and to be seen nowhere while another window had the thread. */
  const hidden: string[] = [];
  let waited: { desk: Desk; text: string } | undefined;
  const box = () => here.desk.box(name);

  window({});
  await tick(150);
  for (const text of all) {
    const { desk } = here;
    const adds = (more: string): void => desk.type(name, box().text === "" ? more : `${box().text}\n\n${more}`);
    if (some(3) === 0) {
      const half = text.slice(0, -4);
      adds(half); // a rest while typing: this much is saved
      await tick(600, 20);
      // (what was kept, or taken back, can stand beside it by now)
      const parts = box().text.split("\n\n");
      const at = parts.lastIndexOf(half);
      if (at >= 0) desk.type(name, parts.with(at, text).join("\n\n"));
      else adds(text);
    } else adds(text);
    typed.add(text);
    const how = some(4);
    story.push(`${text} ${["sent", "sent", "waits", "only typed"][how]}`);
    if (how === 2) {
      busy = true;
      looks();
      waited = keeps.queue.length === 0 ? { desk, text } : undefined;
      void desk.wait(now());
    } else if (how !== 3) desk.send(now());
    // (taken back at once, and closed on it: often, as that is where words were lost)
    const hurry = how === 2 && some(2) === 0;
    await tick(hurry ? some(80) : some(some(2) === 0 ? 60 : 400));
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
    if (waits && !waits.maybe && (hurry || some(2) === 0)) {
      story.push("taken back");
      void here.desk.takeBack(name, waits.id);
    } else if (failed?.at === "failed" && some(2) === 0) {
      story.push("again");
      here.desk.again(now(), failed.key);
    } else if (failed?.at === "failed") {
      story.push("put back");
      here.desk.back(name, failed.key);
    }
    await tick(some(hurry ? 60 : 120));
    if (some(5) === 0 && owner === here.me) {
      // The line is gone, this one is typed in, another window opens the thread, writes, and goes. Then the line is back; and
      // perhaps this window closes before it has read what is kept, or before it hears that the thread is open.
      gone = true;
      story.push("the line is gone");
      const more = `Look at the pears ${theirs.length + 1}.`;
      if (some(2) === 0) {
        const at = all.indexOf(text) + 1;
        const on = `And weigh them ${at}.`;
        here.desk.type(name, box().text === "" ? on : `${box().text}\n\n${on}`);
        ons.push(on);
      }
      await tick(some(900));
      keeps.opened();
      keeps.save({ thread: name, text: keeps.draft === "" ? more : some(2) === 0 ? `${keeps.draft}\n\n${more}` : `${more}\n\n${keeps.draft}`, over: [keeps.draft] });
      theirs.push(more);
      story.push("another window wrote");
      gone = false;
      keeps.opened();
      if (some(2) === 0) {
        if (some(2) === 0) void here.desk.load(name);
        await tick(some(40));
        story.push("closed as the line is back");
        anew();
      } else {
        void here.desk.load(name);
        looks();
      }
      await tick(100);
    } else if (hurry && some(2) === 0) anew();
    else if (some(4) === 0) {
      // A second window has it for a while. What only the first has is shown there, and perhaps copied over; then the
      // first one is used again.
      const first = here;
      story.push("taken");
      window({});
      await tick(100);
      if (owner !== first.me) first.desk.look({ ...now(), refused: { error: "Another window has it.", code: "occupied" } } as Open);
      await tick(some(300));
      const held = first.desk.held(name);
      const shown = held.map((h) => h.text);
      const seen = [...turns, keeps.draft, ...keeps.queue.map((w) => w.text), ...keeps.sent.map((s) => s.text), ...shown, ...first.desk.box(name).sent.map((s) => s.text)].join("\n");
      hidden.push(...all.filter((t) => typed.has(t) && !unheard.has(t) && !seen.includes(t)));
      // (not over half a paragraph that window doesn't show yet: it can't know that this is the same one)
      const halves = keeps.draft !== box().text && keeps.draft.split("\n\n").some((p) => !all.includes(p));
      if (held.length > 0 && !halves && some(2) === 0) {
        story.push("copied over");
        // (one that may be there already only if it isn't to be seen; and in the place of what is there of it)
        const there = [box().text, ...box().sent.map((s) => s.text), ...box().queue.map((w) => w.text)].join("\n");
        const more = held.filter((h) => !h.maybe || !there.includes(h.text)).map((h) => h.text);
        const parts = more.join("\n\n").split("\n\n");
        here.desk.type(name, [...box().text.split("\n\n").filter((p) => p !== "" && !parts.some((m) => m.startsWith(p))), ...more].join("\n\n"));
        await tick(some(900));
      }
      here.desk.closes();
      here.closed = true;
      here = first;
      owner = first.me;
      keeps.opened();
      story.push("used here again");
      void first.desk.load(name);
      looks();
    } else if (some(4) !== 0) anew();
    await tick(some(2) === 0 ? 150 : some(60)); // (typed on before it has heard what is kept)
    busy = false;
    looks();
    await tick(some(100));
  }
  breaks = false;
  await tick(7000, 25);
  // At rest, with nothing gone wrong, one that waits goes by itself.
  const [first] = box().queue;
  const stuck = whole && waited?.desk === here.desk && first?.text === waited.text && first.held === undefined;
  window({ ...here.memory });
  await tick(5000, 25);
  const { text, sent, queue } = box();
  const places = [...turns, ...sent.map((s) => s.text), ...queue.filter((w) => !w.maybe || !turns.includes(w.text)).map((w) => w.text), text].join("\n");
  const every = [...all, ...theirs, ...ons];
  const wrong = every.filter((t) => places.split(t).length !== 2 && !(unheard.has(t) && !places.includes(t)));
  const half = text.split("\n").filter((line) => line !== "" && !every.includes(line) && unheard.size === 0);
  return wrong.length + half.length + hidden.length === 0 && !stuck ? undefined : JSON.stringify({ seed, lost: every.filter((t) => !unheard.has(t) && !places.includes(t)), hidden, stuck, wrong, half, story, turns: turns.slice(1), box: text, sent: sent.map((s) => [s.text, s.at]), queue, draft: keeps.draft });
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
  assert.equal(wrong.length, 0, `${wrong.length} of ${RUNS}, as\n${wrong.join("\n")}`);
});
