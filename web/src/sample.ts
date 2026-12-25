// A made-up mallee, for `npm run dev`, pictures and tests of the page: `?sample=<kind>`. It is in no built page.
import { EVERYWHERE, type Halt } from "./stop/calls.ts";
import type { Connect, Hears } from "./link.ts";
import { CARDS, said } from "./cards/made-up.ts";
import type { Calls, Changes, Method, ModeOf, OpenState, Places, Question, Row, Told, Turn, UsageAgent, UsageAnswer, UsageBy, UsageUsed, Uploaded, Added } from "./wire.ts";
import { Keeps } from "./keeps.ts";
import { AGENTS } from "./switch/made-up.ts";
import { finds } from "./find/made-up.ts";

export const KINDS = ["shop", "deaf", "unsure", "lostStart", "writes", "echoReplyIdleFirst", "echoReplyTurnFirst", "echoReplyMore", "folders", "empty", "many", "long", "asksLate", "late", "slow", "lost", "goes", "ends", "changes", "changesFail", "changesBack", "takesBack", "changesMany", "changesPictures", "parity", "changesFindings", "changesFindingsRefresh", "off", "key", "taken", "gone", "quiet", "cards", "switching", "cutOff", "listed", "usage", "usageCounting", "usageNear", "usageReached", "usageAsked", "usageSilent", "usageRefused", "usageLong", "usagePlan", "modes", "planRests", "elsewhere", "stops", "retargets", "calm", "back", "early", "added", "worked", "talk"] as const;
export type Kind = (typeof KINDS)[number];

const now = (): number => Math.floor(Date.now() / 1000);
const min = 60;
const hour = 3600;

const row = (thread: string, title: string, more: Partial<Row> = {}): Row => ({
  thread, title, name: "", machine: "macbook", project: "shop", worktree: "", branch: more.worktree || "main", agent: "claude", model: "opus", effort: "high",
  state: "idle", doing: "", active: now() - hour, koala: false, current: false, live: false, helpers: 0, ...more,
});

/** As the server tells them, in its order. */
const MODES: Partial<Record<string, ModeOf[]>> = {
  claude: [
    { id: "auto", does: "edits and safe commands go ahead", free: true }, { id: "manual", does: "asks before each change and command", free: false },
    { id: "accept edits", does: "edits go ahead, commands ask", free: true }, { id: "plan", does: "reads and plans, changes nothing", free: false },
  ],
  opencode: [{ id: "build", does: "makes changes", free: true }, { id: "plan", does: "reads and plans, changes nothing", free: false }],
};

function shop(): Row[] {
  return [
    row("k", "Mind the shop", { koala: true, current: true, live: true, project: "", active: now() - 5 * min }),
    row("k1", "", { parent: "k", name: "stock-count", agent: "codex", state: "working", since: now() - 3 * min, live: true }),
    row("k2", "", { parent: "k", name: "price-check", state: "unread", active: now() - 20 * min, doing: "Two prices differ from the list: bread and jam." }),
    row("till", "Round the till’s totals once, at the end", { worktree: "till", state: "working", since: now() - 4 * min, live: true, doing: "Running the till’s tests" }),
    row("till1", "", { parent: "till", name: "till-review", agent: "codex", model: "gpt-6", state: "working", since: now() - 2 * min, live: true, worktree: "till" }),
    row("seeds", "Seed packets by season", { state: "asks", asks: "Which bed comes first?", active: now() - 9 * min, live: true, agent: "codex", worktree: "seeds" }),
    row("watering", "Water the beds before noon, not after it, whatever the forecast says", { state: "unread", active: now() - 40 * min, agent: "agy", doing: "I moved the watering to 11:30 and noted it on the plan." }),
    row("labels", "Reprint the labels", { state: "failed", active: now() - 2 * hour, agent: "grok" }),
    // (yesterday, whatever hour it is now)
    row("window", "Dress the window", { active: new Date().setHours(0, 0, 0, 0) / 1000 - hour, agent: "opencode" }),
    row("shed", "Tidy the shed", { active: now() - 90 * hour, agent: "pi" }),
    row("paths", "Rake the paths", { project: "garden", active: now() - 3 * hour }),
  ];
}

const turn = (n: number, kind: string, text: string, more: Partial<Turn> = {}): Turn => ({
  n, kind, text, at: kind === "asked" ? new Date(Date.UTC(2026, 0, 1, 9, n)).toISOString() : "", status: "ok", options: [], from: "", to: "", note: "", output: "", lines: 0, took: 0, ...more,
});

const PATCH = `@@ -11,7 +11,8 @@
 export function total(rows: Row[]): Cents {
-  return rows.reduce((sum, r) => sum + round(r.price * r.count), 0);
+  // Rounded once: a cent lost on each row is a till that never agrees.
+  return round(rows.reduce((sum, r) => sum + r.price * r.count, 0));
 }
 
 export function change(paid: Cents, due: Cents): Cents {
   return paid - due;
@@ -40,3 +41,4 @@
 test("three at 0.335", () => {
-  expect(total([row(0.335, 3)])).toBe(1.02);
+  expect(total([row(0.335, 3)])).toBe(1.01);
+  expect(total([])).toBe(0);
 });`;

const TILL: Turn[] = [
  turn(1, "asked", "The till is a cent off on long receipts. Find out why, and round once at the end."),
  turn(2, "thought", "Rows are rounded before they are added.", { seconds: 6 }),
  turn(3, "tool", "Read till.ts", { file: "/home/jo/src/shop/src/till.ts" }),
  turn(4, "tool", "Read till.test.ts", { file: "/home/jo/src/shop/src/till.test.ts" }),
  turn(5, "tool", "Searched for round("),
  turn(6, "tool", "Searched for round("),
  turn(7, "said", "Each row is rounded **before** it is added, so a long receipt loses up to half a cent a row. I’ll add first and round once:\n\n- `total` in `src/till.ts`\n- its test, which had the wrong sum written down\n\nThe rule is in [the shop’s handbook](https://shop.example/handbook#rounding)."),
  turn(8, "tool", "Edited till.ts +2 −1", { file: "/home/jo/src/shop/src/till.ts", patch: PATCH }),
  turn(9, "sub", "Read the change to the till as somebody who didn’t write it", { name: "till-review", from: "codex", status: "running" }),
  turn(10, "said", "Now the till’s tests."),
  turn(11, "tool", "Ran npm test -- till", { note: "npm test -- till", status: "running", output: "> shop@1.4.0 test\n\ntill: three at 0.335 ... ok\ntill: an empty receipt ... ok\ntill: change from a twenty ... ok", lines: 5 }),
];

/** Two finished turns with what an agent says of its replies, for the foot line and the rules of tui.toml. */
const worked = (): Turn[] => {
  const at = (s: number): { at: string } => ({ at: new Date(Date.UTC(2026, 0, 1, 9, 0, s)).toISOString() });
  const used = (message: string, out: number) => ({ usage: { message, model: "claude-opus-5-5", out } });
  return [
    turn(1, "asked", "Water the beds before noon, not after it.", at(0)),
    turn(2, "thought", "The plan has the watering at two. It moves to the morning, before the sun is on the beds.", { ...at(6), seconds: 6 }),
    turn(3, "tool", "Read watering.ts", { ...at(12), ...used("a", 400), file: "/home/jo/src/shop/src/watering.ts" }),
    turn(4, "tool", "Edited watering.ts +2 −1", { ...at(30), ...used("a", 700), file: "/home/jo/src/shop/src/watering.ts", patch: PATCH }),
    turn(5, "tool", "Ran npm test -- watering", { ...at(44), note: "npm test -- watering", output: "> shop@1.4.0 test\n\nwatering: before noon ... ok", lines: 3 }),
    turn(6, "said", "The beds are watered at 11:30 now, and the test says so.", { ...at(48), ...used("b", 812) }),
    turn(7, "took", "48000", at(48)),
    turn(8, "asked", "Say it on the plan too.", at(120)),
    turn(9, "tool", "Edited plan.md +1 −1", { ...at(128), ...used("c", 150), file: "/home/jo/src/shop/plan.md" }),
    turn(10, "said", "The plan says 11:30.", { ...at(131), ...used("c", 190) }),
  ];
};

/** A long made-up talk about the shop: many turns, a step that failed, and one still running. */
const talk = (): Turn[] => {
  const asked = ["Count what is on the top shelf.", "Why is the bread dearer than the list says?", "Round the till once, at the end.", "Put the jam back to its old price.", "Print the labels for the new prices.", "Now run all the tests."];
  let n = 0;
  return asked.flatMap((text, i) => [
    turn(++n, "asked", text),
    turn(++n, "thought", "The list is the place to look first, and then what the till does with it.", { seconds: 4 }),
    turn(++n, "tool", "Read till.ts"),
    turn(++n, "said", "I’ll look at how the price is worked out before I change anything. The list says one thing and the till another, so one of them is read in the wrong order."),
    turn(++n, "tool", "Edited till.ts +2 −1", { file: "src/till.ts", patch: PATCH }),
    turn(++n, "tool", "Ran npm test -- till", i === 1 ? { status: "error", note: "npm test -- till", output: "till: a cent off ... FAILED", lines: 1 } : { note: "npm test -- till", output: "till: rounds once ... ok", lines: 1 }),
    turn(++n, "thought", "That settles it.", { seconds: 2 }),
    ...(i === asked.length - 1
      ? [turn(++n, "said", "The single tests pass. All of them are running now."), turn(++n, "tool", "Ran npm test", { status: "running", note: "npm test", lines: 2, output: "> shop@1.4.0 test\n\ntill: rounds once ... ok" })]
      : [turn(++n, "said", "Done. The till now rounds once, at the end of the receipt.\n\n- `total` adds first and rounds once\n- its test has the right sum\n\nNothing else changed.")]),
  ]);
};

const SEEDS: Turn[] = [
  turn(1, "asked", "Sort the seed packets by the season they are sown in."),
  turn(2, "tool", "Listed seeds"),
  turn(3, "said", "| Packet | Sown | Bed |\n|---|---|---|\n| Radish | March | long |\n| Beans | May | round |\n\nTwo beds are free in March."),
  turn(4, "question", "Which bed comes first?", { options: ["The long bed", "The round bed"] }),
];

const words = (id: string): Turn[] => [
  turn(1, "asked", `Go on with ${id}.`),
  turn(2, "tool", "Ran ls", { note: "ls -la\nwc -l *", status: "error", output: "ls: beds: no such folder", lines: 1 }),
  ...(id === "k" ? [turn(4, "asked", "[mallee] what your subs came to, while you were at rest:\n\n[s2] price-check claude replied:\nTwo prices were wrong.")] : []),
  turn(3, "said", `There is no folder of that name here. Nothing was changed.${id === "window" ? "\n\n```sh\nmkdir beds\nls beds\n```" : ""}`, id === "k2" ? { plan: "1. Add the rows first" } : {}),
];

const agent = (name: string, installed: boolean, models: string[], efforts: string[]): Places["machines"][number]["agents"][number] => ({
  name, installed, model: models[0] ?? "", models: models.map((id) => ({ id, label: id })), efforts, ...(!installed && { missing: `${name} is not on macbook.` }),
});
const PLACES: Places = {
  machines: [{
    name: "macbook", state: "ok",
    projects: [{ id: "p1", name: "shop", worktrees: [{ name: "", branch: "main" }, { name: "till", branch: "till" }] }, { id: "p2", name: "garden", worktrees: [{ name: "", branch: "main" }, { name: "till", branch: "till" }] }, { id: "p3", name: "bakery", worktrees: [{ name: "", branch: "main" }] }],
    agents: [agent("claude", true, ["opus", "sonnet", "fable"], ["low", "high"]), agent("codex", true, ["gpt-6"], ["low", "medium", "high"]), agent("pi", false, [], [])],
  }],
};
/** A shop's pictures: one changed, one new, one deleted, one too big to show. */
function picturedChanges(): Changes {
  const part = (file: string) => ({ title: file.slice(file.lastIndexOf("/") + 1), why: "", file, added: 0, removed: 0, rows: [{ kind: "skip" as const, text: "binary: not shown" }], cut: false, findings: [], ...(!file.endsWith("/sign.png") && { was: "0" }), ...(file.endsWith("old-sign.png") ? { change: "deleted" as const } : { blob: "1", change: file.endsWith("/sign.png") ? "new" as const : "changed" as const }) });
  return { added: 0, removed: 0, files: 4, cut: false, stops: ["art/shelf.png", "art/sign.png", "art/old-sign.png", "art/window.jpg"].map(part) };
}

/** `price`: the words on the label drawn, so that before and after differ. */
function pictured(path: string, before: boolean): Calls["picture"]["result"] {
  if (path === "art/window.jpg") return { size: 6_400_000, why: "Too big to show: at most 5 MB." };
  if (before ? path === "art/sign.png" : path === "art/old-sign.png") return {};
  const [width, height] = [480, 320];
  const pen = Object.assign(document.createElement("canvas"), { width, height });
  const to = pen.getContext("2d")!;
  to.fillStyle = before ? "#8a9a8a" : "#c9a15a";
  to.fillRect(24, 24, width - 48, height - 48);
  to.fillStyle = "#1d1d1f";
  to.font = "48px sans-serif";
  to.fillText(before ? "Bread 3.20" : "Bread 3.40", 96, 176);
  const data = pen.toDataURL("image/png").split(",")[1]!;
  return { size: Math.floor((data.length * 3) / 4), type: "image/png", width, height, data };
}

function reviewOf(thread: string | undefined): Changes {
  if (thread === "shed") {
    return { added: 0, removed: 0, files: 0, cut: false, stops: [] };
  }
  if (thread === "till") {
    return {
      added: 6,
      removed: 2,
      files: 3,
      cut: true,
      stops: [
        {
          title: "The whole change",
          why: "Round receipt totals once at the end instead of per row.",
          file: "",
          added: 0,
          removed: 0,
          cut: false,
          rows: [],
        },
        {
          title: "Round till totals once",
          why: "Avoids losing half a cent on each row of a long receipt.",
          file: "src/till.ts",
          added: 2,
          removed: 1,
          cut: true,
          rows: [
            { kind: "same", old: 11, new: 11, text: "export function total(rows: Row[]): Cents {" },
            { kind: "del", old: 12, text: "\treturn rows.reduce((sum, r) => sum + round(r.price * r.count), 0);" },
            { kind: "add", new: 12, text: "\t// Rounded once: a cent lost on each row is a till that never agrees with the drawer." },
            { kind: "add", new: 13, text: "\treturn round(rows.reduce((sum, r) => sum + r.price * r.count, 0));" },
            { kind: "same", old: 13, new: 14, text: "}" },
            { kind: "skip", text: "25 lines without a change" },
          ],
        },
        {
          title: "Guard empty receipts",
          why: "Keeps zero-item baskets at zero cents.",
          file: "src/till.ts",
          added: 1,
          removed: 0,
          cut: false,
          rows: [
            { kind: "same", old: 40, new: 41, text: "export function change(paid: Cents, due: Cents): Cents {" },
            { kind: "add", new: 42, text: "  if (paid === 0 && due === 0) return 0;" },
            { kind: "same", old: 41, new: 43, text: "  return paid - due;" },
            { kind: "same", old: 42, new: 44, text: "}" },
          ],
        },
        {
          title: "till.test.ts",
          why: "",
          file: "src/till.test.ts",
          added: 3,
          removed: 1,
          cut: false,
          rows: [
            { kind: "same", old: 40, new: 40, text: 'test("three at 0.335", () => {' },
            { kind: "del", old: 41, text: "  expect(total([row(0.335, 3)])).toBe(1.02);" },
            { kind: "add", new: 41, text: "  expect(total([row(0.335, 3)])).toBe(1.01);" },
            { kind: "add", new: 42, text: "  expect(total([])).toBe(0);" },
            { kind: "add", new: 43, text: "  expect(change(0, 0)).toBe(0);" },
            { kind: "same", old: 42, new: 44, text: "});" },
          ],
        },
        {
          title: "receipt.png",
          why: "",
          file: "docs/receipt.png",
          added: 0,
          removed: 0,
          cut: false,
          rows: [{ kind: "skip", text: "binary: not shown" }],
        },
      ],
    };
  }
  return {
    added: 1,
    removed: 0,
    files: 1,
    cut: false,
    stops: [
      {
        title: "notes.md",
        why: "",
        file: "notes.md",
        added: 1,
        removed: 0,
        cut: false,
        rows: [
          { kind: "same", old: 1, new: 1, text: "# Shop notes" },
          { kind: "add", new: 2, text: "Keep the seed packets dry." },
        ],
      },
    ],
  };
}

/** Long enough to be scrolled; `more`: its agent changed two more files, which come above the others, wrote on in the first,
 *  and put one back. */
function growing(more: boolean): Changes {
  const till = reviewOf("till");
  const file = (name: string, lines: number): Changes["stops"][number] => ({
    title: name, why: "", file: `src/${name}`, added: lines, removed: 0, cut: false,
    rows: Array.from({ length: lines }, (_, i) => ({ kind: "add" as const, new: i + 1, text: `export const shelf${i + 1} = ${i + 1};` })),
  });
  const stops = [...(more ? [file("basket.ts", 40), file("crate.ts", 24)] : []), file("shelf.ts", more ? 50 : 30), ...till.stops.filter((s) => !more || s.title !== "receipt.png"), file("window.ts", 60)];
  return { ...till, files: more ? 6 : 5, stops };
}

function withFindings(thread: string | undefined, open = true): Changes {
  const f = (id: string, state: "open" | "addressed" | "resolved") => ({ id, state });
  if (thread === "shed") {
    return {
      added: 0, removed: 0, files: 0, cut: false,
      stops: [{ title: "The whole change", why: "", file: "", added: 0, removed: 0, cut: false, rows: [], findings: [f("f1", open ? "open" : "resolved")] }],
    };
  }
  const base = reviewOf(thread);
  if (thread === "till") {
    return {
      ...base,
      stops: base.stops.map((s, i) =>
        i === 0 ? { ...s, findings: [f("f1", open ? "open" : "resolved"), f("f2", "resolved")] }
        : i === 1 ? { ...s, findings: [f("f3", open ? "open" : "resolved"), f("f4", "addressed")] }
        : i === 3 ? { ...s, findings: [f("f5", open ? "open" : "resolved")] }
        : s,
      ),
    };
  }
  return {
    ...base,
    stops: base.stops.map((s, i) => (i === 0 ? { ...s, findings: [f("f6", "addressed"), f("f7", "resolved")] } : s)),
  };
}

/** More files than are drawn at once. */
function manyFiles(more: boolean): Changes {
  const names = [...(more ? ["a0.ts", "a1.ts"] : []), ...Array.from({ length: 45 }, (_, i) => `m${i}.ts`)];
  return { added: names.length, removed: 0, files: names.length, cut: false, stops: names.map((name) => ({ title: name, why: "", file: `src/${name}`, added: 1, removed: 0, cut: false, rows: [{ kind: "add", new: 1, text: name }] })) };
}

function long(): Turn[] {
  return Array.from({ length: 5000 }, (_, i) => {
    const k = i % 5;
    const n = i + 1;
    if (k === 0) return turn(n, "asked", `Step ${n / 5 + 0.8}: count the next shelf.`);
    if (k === 4) return turn(n, "tool", "Edited shelf.ts", { file: `src/shelf-${n}.ts`, patch: PATCH });
    return k === 3 ? turn(n, "said", "Counted. Nothing is missing, and `shelf` says so. ".repeat(4)) : turn(n, "tool", `Read shelf-${n}.ts`);
  });
}

const OFFER = {
  stamp: "c1,c2",
  rows: [{ name: "koala", agent: "claude", task: "", folder: "/home/sam/.config/mallee/agent" }, { name: "painter", agent: "pi", task: "Paint the shelf", folder: "/home/sam/code/shop" }],
  notes: ["They come back in their threads and ask before they change anything. Nothing is sent to them.", "pi asks for nothing: it changes things without asking."],
};

export function sample(kind: Kind): Connect {
  return (hears) => {
    const host = new Host(kind, hears);
    host.start();
    return host;
  };
}

class Host {
  private rows: Row[];
  private open: string | undefined;
  /** `cards`: what each asks now. */
  private asked = new Map<string, Question>();
  private timers: ReturnType<typeof setTimeout>[] = [];
  private up = false;
  private kept = new Map<string, Keeps>();
  private said = new Map<string, Turn[]>();
  private stopped = false;
  private pid = 1;
  private takes = 0;
  /** The line is lost, for what waits. */
  private cut = false;
  /** `switching`: one waits (till; watering, for more than its turn), and one failed (paths). `cutOff`: two agents have a thread (paths), or one of them was told nothing yet (watering) */
  private switches = new Map<string, NonNullable<OpenState["switch"]>>([
    ["till", { id: "s1", to: { agent: "claude", model: "sonnet", effort: "high" }, at: "waits" }],
    ["paths", { id: "s2", to: { agent: "claude", model: "haiku", effort: "high" }, at: "failed", error: "that model can't be used now" }],
    ["watering", { id: "s5", to: { agent: "agy", model: "helium", effort: "high" }, at: "waits", error: "words stand in its own box" }],
  ]);
  /** `modes`: one at rest (paths), at work (till), with a screen of its own open (window), and codex, whose screen doesn't say its mode (seeds) */
  private modes = new Map([["paths", "manual"], ["till", "auto"], ["window", "build"]]);
  private two: OpenState["cut"] = { id: "s3", sides: [
    { pane: "%1", pid: 7, agent: "agy", model: "carbon", effort: "high", works: false, acted: Date.now() - 300_000 },
    { pane: "%2", pid: 9, agent: "agy", model: "", effort: "", works: true },
  ] };
  private writing = "";
  /** `planRests`: whose plan was started. watering's changed since it was read, and of seeds' nobody knows */
  private begun = new Set<string>();
  private planned = false;
  private replanned = false;
  private usageAsked = false;
  /** `changes`: its agent changed two more files */
  private more = false;
  /** `changesFail`: each other time the changes are read it fails */
  private reviews = 0;
  private away = 3;
  private readonly finds = finds({
    rename: (thread, name) => this.changes(thread, { title: name || "Its own title" }),
    mark: (thread, { ...mark }) => this.changes(thread, mark),
    out: (thread) => {
      const was = this.rows.find((r) => r.thread === thread);
      this.rows = this.rows.filter((r) => r !== was);
      this.home();
      return was;
    },
    runs: (thread) => {
      const under = (id: string): Row[] => this.rows.filter((r) => r.parent === id && r.live).flatMap((r) => [r, ...under(r.thread)]);
      const agent = this.rows.find((r) => r.thread === thread && r.live);
      return { ...(agent && { agent }), helpers: under(thread) };
    },
    ends: (thread) => this.changes(thread, { ended: true }),
    back: (its) => { this.rows = [...this.rows, row(its.thread, its.title, { agent: its.agent, active: its.active })]; this.home(); },
  });
  private readonly kind: Kind;
  private readonly hears: Hears;

  constructor(kind: Kind, hears: Hears) {
    this.kind = kind;
    this.hears = hears;
    this.rows = kind === "empty" ? [] : shop();
    if (kind === "calm" || kind === "early") this.rows = this.rows.map((r) => ({ ...r, state: kind === "early" && r.thread === "labels" ? "failed" : "idle" }));
    if (kind === "listed") this.rows.push(row("hinges", "Oil the hinges", { machine: "fedora", active: now() - 30 * min, live: true }));
    if (kind === "planRests") this.rows = this.rows.map((r) => ({ ...r, state: "idle", live: true }));
    if (kind === "cards") {
      this.rows = CARDS.map((c, i) => row(c.thread, c.title, { state: "asks", asks: c.asks.text, live: true, active: now() - i * min }));
      this.asked = new Map(CARDS.map((c) => [c.thread, c.asks]));
    }
    if (kind === "parity") {
      this.rows = shop().map((r) =>
        r.thread === "shed" ? { ...r, pinned: true }
        : r.thread === "watering" ? { ...r, muted: true }
        : r.thread === "seeds" ? { ...r, muted: true }
        : r,
      );
    }
    if (kind === "many") {
      for (let i = 0; i < 400; i++) this.rows.push(row(`n${i}`, `Count shelf ${i + 1}`, { active: now() - i * 11 * min, state: i % 50 === 7 ? "unread" : "idle" }));
    }
  }

  start(): void {
    this.hears.status({ at: "connecting" });
    if (this.kind === "key") return this.hears.status({ at: "key" });
    if (this.kind === "off") return this.hears.status({ at: "lost", since: Date.now() });
    this.after(this.kind === "slow" ? 2500 : 30, () => this.connected());
    if (this.kind === "ends") this.after(2500, () => this.hears.status({ at: "key", why: "Mallee in the browser was stopped. Your agents go on." }));
    if (this.kind === "asksLate") {
      const ask = (): void => {
        this.rows = this.rows.map((r) => (r.thread === "till" ? { ...r, state: "asks", asks: "Which bed comes first?" } : r));
        this.home();
        this.state();
      };
      // (a test that has something to do first says when: a slow computer is past 5 s before it has done it)
      if (Reflect.get(globalThis, "asksWhenSaid") === true) addEventListener("asks", ask, { once: true });
      else this.after(5000, ask);
    }
    // A linked machine answers later still.
    if (this.kind === "folders") {
      this.rows.push(row("pane", "Oil the hinges", { machine: "fedora" })); // (open in a pane here, so it is there at once)
      this.after(2000, () => {
        this.rows = [...this.rows, row("@fedora/f1", "Sweep the attic", { machine: "fedora", project: "attic" }), row("@fedora/f2", "Count the crates", { machine: "fedora", state: "unread" })];
        this.home();
      });
    }
    if (this.kind === "goes") {
      this.after(2500, () => {
        this.up = false;
        this.hears.status({ at: "lost", since: Date.now() });
      });
      this.after(2700, () => {
        this.rows = this.rows.filter((r) => r.thread !== "window");
        this.connected();
      });
    }
    // (the agent is started anew while it works: a Stop that names the one before is refused)
    if (this.kind === "retargets") this.after(1000, () => { this.pid = 2; this.state(); });
    if (this.kind === "lost") {
      this.after(3000, () => {
        this.up = false;
        this.hears.status({ at: "lost", since: Date.now() });
      });
      this.after(9000, () => this.connected());
    }
  }

  async picture(_id: string): Promise<Blob | undefined> {
    const c = new OffscreenCanvas(200, 100);
    c.getContext("2d")?.fillRect(20, 20, 60, 60);
    return c.convertToBlob();
  }

  async add(thread: string, file: File): Promise<Uploaded> {
    const kept = this.kept.get(thread) ?? new Keeps();
    this.kept.set(thread, kept);
    const added: Added = { id: crypto.randomUUID(), name: file.name, size: file.size };
    kept.files = [...kept.files, added];
    return { result: added };
  }

  retry(): void {
    if (!this.up && this.kind !== "off") this.connected();
  }

  private after(ms: number, then: () => void): void {
    this.timers.push(setTimeout(then, ms));
  }

  private connected(): void {
    if (this.up) return;
    this.up = true;
    // (`worked`: a made-up tui.toml from the address, as `&tools=expanded&thoughts=hidden`)
    const said = this.kind === "worked" ? new URLSearchParams(location.search) : undefined;
    const rule = (key: string): "expanded" | "hidden" | "folded" => (["expanded", "hidden"] as const).find((v) => v === said?.get(key)) ?? "folded";
    const look = { tools: rule("tools"), thoughts: rule("thoughts"), turn_stats: true };
    this.hears.line({ event: "hello", stream: "s", host: "macbook", version: "0", os: "mac", ...(said && { layout: { mode: "chat" as const, canvas: look, chat: look } }) });
    this.hears.status({ at: "up" });
    // `listed`: the agents as models-list tells them, so the panel is there, over what this mallee does
    if (this.kind === "listed") this.hears.line({ event: "agents", agents: AGENTS.map((a) => ({ ...a, installed: true, model: "", efforts: [], ...(a.name === "claude" && { adds: true as const }) })) });
    if (this.kind === "late") this.after(1000, () => this.hears.line({ event: "agents", agents: AGENTS.map((a) => ({ ...a, installed: true, model: "", efforts: [] })) }));
    this.home();
    if (this.kind !== "quiet" && this.rows.length > 0) this.tick(1);
  }

  private machines(): { name: string; more?: number; away?: number }[] | undefined {
    return this.kind === "parity" ? [{ name: "macbook", more: 71, away: this.away }, { name: "fedora", more: 12 }] : undefined;
  }

  /** (`false` is a mark that is missing in the list) */
  private changes(thread: string, { pinned, muted, title, ended }: { pinned?: boolean; muted?: boolean; title?: string; ended?: true }): void {
    this.rows = this.rows.map((r) => {
      if (r.thread !== thread) return r;
      const { pinned: wasPinned, muted: wasMuted, ...rest } = r;
      return { ...rest, ...(title !== undefined && { title }), ...((pinned ?? wasPinned) && { pinned: true as const }), ...((muted ?? wasMuted) && { muted: true as const }), ...(ended && { live: false, state: "idle" as const, doing: "" }) };
    });
    this.home();
  }

  private home(): void {
    const machines = this.machines();
    this.hears.line({ event: "home", host: "macbook", threads: this.rows, ...(machines !== undefined && { machines }), ...(this.halts.length > 0 && { stopped: this.halts }) });
  }

  /** The offer after a restart was answered. */
  private backGone = false;
  /** The stops of all agents that stand. */
  private halts: Halt[] = [];

  private stops(method: string, params: { place?: string }): { result: unknown } {
    const rows = this.rows.filter((r) => r.state === "working" || r.state === "asks");
    if (method === "stop_look") {
      const shop = { place: "shop", name: "shop", stamp: "s1", agents: this.rows.length, works: rows.filter((r) => r.state === "working").length, asks: rows.filter((r) => r.state === "asks").map((r) => ({ thread: r.thread, name: r.title })), messages: 2, tasks: 1, runs: 0, drafts: 0, goes_on: this.halts.length, stopped: this.halts.length };
      return { result: { here: "shop", places: [{ ...shop, place: EVERYWHERE, name: "", stamp: "s0" }, shop] } };
    }
    const all = params.place === EVERYWHERE;
    if (method === "lift") this.halts = this.halts.filter((h) => h.place !== params.place);
    else {
      this.halts = [{ place: all ? EVERYWHERE : "shop", ...(!all && { name: "shop" }), at: Date.now() }];
      this.rows = this.rows.map((r) => (r.state === "working" ? { ...r, state: "idle", held: true } : { ...r, held: true }));
    }
    if (method === "lift") this.rows = this.rows.map(({ held: _, ...r }) => r);
    this.after(50, () => { this.home(); this.state(); });
    return { result: method === "stop_work" ? { stood: rows.map((r) => ({ thread: r.thread, name: r.title, agent: r.agent, how: "rests" })) } : method === "stop_close" ? { closed: rows.length, left: [] } : {} };
  }

  /** What works goes on. */
  private tick(n: number): void {
    this.after(1000, () => {
      if (this.up) {
        this.rows = this.rows.map((r) => (r.state === "working" ? { ...r, active: now(), doing: `${n} of 421 tests` } : r));
        const machines = this.machines();
        this.hears.line({ event: "home", host: "macbook", changes: true, threads: this.rows.filter((r) => r.state === "working"), ...(machines !== undefined && { machines }), ...(this.halts.length > 0 && { stopped: this.halts }) });
        if (this.open === "till") {
          this.hears.line({ event: "turn", turn: { ...TILL[10], ...turn(11, "tool", "Ran npm test -- till", { note: "npm test -- till", status: "running", lines: 5 + n, output: Array.from({ length: 5 + n }, (_, i) => `till: receipt ${i + 1} ... ok`).join("\n") }) } });
          this.state();
        }
        if (this.kind === "taken" && n === 2 && this.open) this.hears.line({ event: "taken", thread: this.open });
      }
      this.tick(n + 1);
    });
  }

  private state(): void {
    const r = this.rows.find((t) => t.thread === this.open);
    if (!r) return;
    const asked = this.asked.get(r.thread);
    const card = this.kind === "cards" ? CARDS.find((c) => c.thread === r.thread) : undefined;
    const modes = MODES[r.agent];
    const state: OpenState = {
      event: "state", adds: true, thread: r.thread, ...(r.was !== undefined && { was: r.was }), title: r.title || r.name, machine: r.machine, project: r.project, worktree: r.worktree, cwd: "~/src/shop",
      agent: r.agent, helpers: this.rows.filter((h) => h.parent === r.thread), model: r.model, effort: r.effort, mode: this.kind === "modes" ? this.modes.get(r.thread) ?? "" : this.kind === "planRests" && r.thread === "window" ? "plan" : r.agent === "claude" ? "auto" : "", busy: r.state === "working", stopping: false, interrupted: this.stopped && r.state !== "working", starting: false,
      sign_in: false, background: 0, writing: this.open === "window" ? this.writing : "", doing: r.state === "working" ? r.doing : "", unconfirmed: false,
      ...(r.since !== undefined && { since: r.since }),
      ...(r.held && this.halts[0] && { held: this.halts[0] }),
      ...(r.live && { target: { pane: "%1", pid: this.pid, agent: r.agent, conv: r.thread } }),
      ...(this.kind === "planRests" && { plan: !this.begun.has(r.thread) }),
      ...(this.kind === "modes" && {
        target: { pane: "%1", pid: 1, agent: r.agent, conv: r.thread }, ...(modes && { modes }),
        ...(r.state === "working" && { mode_why: `${r.agent} is at work. Its mode can be changed once it rests.` }),
      }),
      // (the window's: a review is kept, and nothing is counted)
      ...((r.thread === "till" || r.thread === "window") && { review: true }),
      ...(r.thread === "till" && { files: [{ path: "src/till.ts", added: 38, removed: 9 }, { path: "src/till.test.ts", added: 58, removed: 3 }, ...(this.more ? [{ path: "src/basket.ts", added: 40, removed: 0 }, { path: "src/crate.ts", added: 24, removed: 0 }] : [])] }),
      ...(this.kind === "cards" && { target: { pane: "%1", pid: 7, agent: "claude", conv: r.thread, machine: "macbook" } }),
      ...((this.kind === "switching" || this.kind === "listed") && { target: { pane: "%1", pid: 1, agent: r.agent, conv: r.thread }, ...(this.kind !== "listed" && this.switches.has(r.thread) && { switch: this.switches.get(r.thread)! }) }),
      ...(this.kind === "cutOff" && r.thread === "paths" && { target: { pane: "%1", pid: 7, agent: "agy", conv: r.thread }, ...(this.two && { cut: this.two }) }),
      ...(this.kind === "cutOff" && r.thread === "watering" && { target: { pane: "%3", pid: 11, agent: "agy", conv: r.thread }, cut: { id: "s4", sides: [
        { pane: "%3", pid: 11, agent: "agy", model: "carbon", effort: "high", works: false },
        { pane: "%4", pid: 12, agent: "grok", model: "grok-4.7", effort: "high", works: false, untold: true as const },
      ] } }),
      ...(asked && { asks: asked }),
      ...(card?.where !== undefined && card.asks.request !== undefined && { answered: { request: card.asks.request, where: card.where } }),
      ...(this.kind !== "cards" && r.state === "asks" && {
        asks: {
          request: "q1", kind: "question", text: "Which bed comes first?", options: ["The long bed", "The round bed"], notes: [], selected: 1, multi: false,
          ticked: [], tabs: [], tab: 0, custom: true, no_plan: true, asked_by: { name: "", agent: r.agent }, machine: r.machine, cwd: "~/src/shop",
        },
      }),
    };
    this.hears.line(state);
  }

  /** An agent that reads what is said, works for a while and says that it did. */
  private take(thread: string, text: string, files: readonly Added[] = []): { through: number } {
    const turns = this.turns(thread);
    const through = turns.at(-1)?.n ?? 0;
    if (this.kind === "deaf") {
      this.after(700, () => this.hears.line({ event: "send_failed", thread, error: "The agent did not start.", disconnected: false }));
      return { through };
    }
    const add = (t: Turn): void => {
      this.said.set(thread, [...(this.said.get(thread) ?? []), t]);
      if (this.open === thread) this.hears.line({ event: "turn", turn: t });
    };
    const be = (more: Partial<Row>): void => {
      this.rows = this.rows.map((r) => (r.thread === thread ? { ...r, active: now(), ...more } : r));
      this.home();
      if (this.open === thread) this.state();
    };
    this.stopped = false;
    const mine = ++this.takes;
    const n = through + 1 + (Date.now() % 1000);
    this.after(300, () => {
      add(turn(n, "asked", text, files.length > 0 ? { added: files.map(({ id, name }) => ({ id, name })) } : {}));
      be({ state: "working", since: now(), live: true, doing: "Reading" });
    });
    if (this.kind === "writes") return this.write(add, be, n + 1), { through };
    if (this.kind === "echoReplyIdleFirst" || this.kind === "echoReplyTurnFirst") {
      // As a finished agent's screen behaves (hunt-parity fault 2): plain wrapped screen text,
      // Markdown in the turn, `busy: false` and the turn 500 ms apart in either order, and `writing` kept after both.
      const idleFirst = this.kind === "echoReplyIdleFirst";
      this.after(500, () => {
        this.writing = "Done. See\ntill.ts";
        this.state();
      });
      this.after(1000, () => {
        if (idleFirst) be({ state: "idle", doing: "" });
        else add(turn(n + 1, "said", "**Done.** See `till.ts`"));
      });
      this.after(1500, () => {
        if (idleFirst) add(turn(n + 1, "said", "**Done.** See `till.ts`"));
        else be({ state: "idle", doing: "" });
      });
      this.after(1800, () => this.state());
      return { through };
    }
    if (this.kind === "echoReplyMore") {
      // W1 & W2: italic/table/link-with-address, old reply still on screen after a new asked turn,
      // and two said turns in one turn with the first still on the screen.
      if (text === "First") {
        this.after(400, () => {
          this.writing = "Status: italic.\n┌───┬───┐\n│ A │ B │\n├───┼───┤\n│ 1 │ 2 │\n└───┴───┘\nSee the docs (https://shop.example/docs).";
          this.state();
        });
        this.after(800, () => {
          add(turn(n + 1, "said", "Status: *italic*.\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\nSee [the docs](https://shop.example/docs)."));
        });
        this.after(1100, () => be({ state: "idle", doing: "" }));
      } else {
        // Turn 2 starts while `this.writing` still holds Turn 1's screen text.
        this.after(700, () => {
          this.writing = "First note here.";
          this.state();
        });
        this.after(1000, () => add(turn(n + 1, "said", "First note here.")));
        this.after(1300, () => add(turn(n + 2, "said", "Second note here.")));
        this.after(1600, () => be({ state: "idle", doing: "" }));
      }
      return { through };
    }
    this.after(3000, () => {
      if (this.stopped || mine !== this.takes || this.kind === "takesBack") return;
      add(turn(n + 1, "said", `Done: ${text}`));
      be({ state: "idle", doing: "" });
    });
    return { through };
  }

  /** A long reply that comes in bursts, as an agent's does. */
  private write(add: (t: Turn) => void, be: (more: Partial<Row>) => void, n: number): void {
    const words = Array.from({ length: 420 }, (_, i) => (i % 60 === 59 ? `shelf${i}.\n\n` : `word${i} `));
    for (let at = 0, ms = 500; at < words.length; at += 21, ms += 260) this.after(ms, () => {
      this.writing = words.slice(0, at + 21).join("");
      this.state();
    });
    this.after(500 + 260 * 21, () => {
      this.writing = "";
      add(turn(n, "said", words.join("")));
      be({ state: "idle", doing: "" });
    });
  }

  private turns(thread: string): Turn[] {
    const first = this.kind === "worked" && thread === "watering" ? worked() : this.kind === "talk" && thread === "shed" ? [turn(1, "asked", "hello again"), turn(2, "said", "Done: hello again")] : this.kind === "talk" && thread === "till" ? talk() : this.kind === "long" || this.kind === "asksLate" ? long() : thread === "till" ? TILL : thread === "seeds" ? SEEDS : thread === "shed" || thread.startsWith("new") ? [] : words(thread);
    return [...first, ...(this.said.get(thread) ?? [])];
  }

  /** What `mallee web` itself does, and what it passes on. */
  private does(ask: { [M in Method]: { method: M; params: Calls[M]["params"] } }[Method], key: string): unknown {
    const ref = "thread" in ask.params ? ask.params.thread : "";
    const id = typeof ref === "object" ? ref.id : ref;
    const kept = this.kept.get(id) ?? new Keeps();
    // (as if two files had been added here)
    if (this.kind === "added" && !this.kept.has(id) && id === "window") kept.files = [{ id: "f1", name: "receipt.png", size: 48_200, type: "image/png" }, { id: "f2", name: "stock.csv", size: 612 }];
    this.kept.set(id, kept);
    switch (ask.method) {
      case "names":
        return { names: ["src/till.ts", "src/till.test.ts", "README.md"].filter((p) => p.includes(ask.params.typed)).map((path) => ({ path, text: `@${path} ` })) };
      case "commands":
        return { agent: "claude", commands: [{ name: "/compact", about: "Make the thread shorter", kind: "own", text: "/compact " }, { name: "/review", about: "Read the changes", kind: "skill", text: "/review " }, { name: "/config", about: "Settings", kind: "own" }] };
      case "places":
        if(ask.params.project)return {...PLACES,choices:[{place:"folder",name:"In the folder itself",explanation:"Changes show up in the folder right away.",blocked:null}]};
        // `late`: asked before any agent has told its models; the list brings them a second later
        return this.kind !== "late" ? PLACES : { machines: PLACES.machines.map((m) => ({ ...m, agents: m.agents.map((a) => ({ ...a, models: [], model: "", efforts: [] })) })) };
      case "folders":
        return { path: "/home/jo/src", folders: ["shop", "garden", "bakery"].map((name) => ({ id: name, name, git: name !== "bakery", project: name !== "bakery" })) };
      case "add":
        return { project: PLACES.machines[0]?.projects.find((p) => p.name === ask.params.folder)?.id ?? "p1" };
      case "kept":
        return kept.kept(ask.params.mine);
      case "draft":
        return kept.save(ask.params);
      case "queue":
        return kept.wait(ask.params, key);
      case "unadd":
        kept.files = kept.files.filter((f) => f.id !== ask.params.id);
        return true;
      case "unqueue": {
        const { id: one } = ask.params;
        kept.queue = kept.queue.filter((w) => w.id !== one);
        return true;
      }
      case "say": {
        if ("how" in ask.params) {
          const { how, pictures, model, ...rest } = ask.params;
          return this.does({method:"say", params:{...rest, thread:id, ...(pictures && {files:pictures}), ...(model && {with:model}), ...(how === "steer" && {steer:true})}}, key);
        }
        if ("text" in ask.params) kept.say(ask.params, key);
        if (this.kind === "unsure") return undefined;
        if ("text" in ask.params && ask.params.with) {
          console.log("with", JSON.stringify([ask.params.with, ask.params.never_asks]));
          const thread = `new${this.rows.length}`;
          this.rows = [row(thread, "Taken over", { agent: ask.params.with.agent, model: ask.params.with.model, effort: ask.params.with.effort, active: now(), live: true }), ...this.rows];
          this.home();
          this.take(thread, ask.params.text);
          return { through: 0, thread };
        }
        if ("text" in ask.params) return this.take(id, ask.params.text, kept.sent.find((s) => s.key === key)?.files);
        const [first, ...queue] = kept.queue;
        kept.queue = queue;
        return this.take(id, first?.text ?? "");
      }
      case "switch": {
        const { to } = ask.params;
        // (a rule written since the list came)
        if (to.model === "haiku") return { error: "Your rule for claude:haiku says: never.", code: "rule" };
        this.rows = this.rows.map((r) => (r.thread === id ? { ...r, model: to.model, effort: to.effort } : r));
        this.after(100, () => this.state());
        return { at: "now", id: key };
      }
      case "fork": {
        const thread = `new${this.rows.length}`;
        this.rows = [row(thread, "A helper", { parent: id, agent: ask.params.from.agent, active: now(), live: true }), ...this.rows];
        this.home();
        this.take(thread, ask.params.text);
        return { thread };
      }
      case "mode": {
        console.log("mode", JSON.stringify(ask.params));
        // (one key too many)
        const mode = ask.params.to === "accept edits" ? "auto" : ask.params.to;
        this.modes.set(id, mode);
        this.state();
        return { mode };
      }
      case "take_back":
        this.switches.delete(id);
        this.state();
        return true;
      case "keep":
        this.two = undefined;
        this.state();
        return true;
      case "interrupt":
        if (this.kind === "cutOff" && this.two) {
          const rests = <S extends { pane: string; works: boolean }>(s: S): S => (s.pane === ask.params.target.pane ? { ...s, works: false } : s);
          this.two = { ...this.two, sides: [rests(this.two.sides[0]), rests(this.two.sides[1])] };
          this.state();
          return true;
        }
        if (this.kind === "retargets" && ask.params.target.pid !== this.pid) return { error: "Its agent is another one now. Nothing was stopped.", code: "gone" };
        this.stopped = true;
        this.rows = this.rows.map((r) => (r.thread === id ? { ...r, state: "idle", doing: "" } : r));
        this.after(500, () => {
          this.home();
          this.state();
        });
        return true;
      case "begin":
      case "start": {
        console.log(`start ${JSON.stringify(ask.params)}`);
        if (this.kind === "lostStart") return undefined;
        const thread = `new${this.rows.length}`;
        const box = this.kept.get("new");
        const ids = ask.method === "begin" ? ask.params.pictures : ask.params.files;
        if (box) box.files = box.files.filter((f) => !ids?.includes(f.id));
        this.rows = [row(thread, ask.params.text.slice(0, 60), { agent: ask.params.agent, active: now(), live: true }), ...this.rows];
        this.home();
        this.take(thread, ask.params.text);
        return { thread };
      }
      default:
        return true;
    }
  }

  async ask<M extends Method>(method: M, params: Calls[M]["params"], key = ""): Promise<Told<M>> {
    if (!this.up) return { error: "Not connected. Nothing was sent.", code: "stream" };
    const ref = "thread" in params ? params.thread : undefined;
    const thread = typeof ref === "object" ? ref.id : ref;
    if (method === "switch_marked") return { result: { said: `switched ${thread}` } } as Told<M>;
    if (method === "back_look") return { result: this.kind === "back" && !this.backGone ? { offer: OFFER } : {} } as Told<M>;
    if (method === "back_answer") {
      this.backGone = true;
      return { result: { said: [] } } as Told<M>;
    }
    if (method === "stop_look" || method === "stop_work" || method === "stop_close" || method === "lift") return this.stops(method, params as { place?: string }) as Told<M>;
    if (method === "older" || method === "search" || method === "rename" || method === "mark" || method === "thread_ends" || method === "thread_end" || method === "thread_delete") return (await this.finds(method, params as never)) as Told<M>;
    if (method === "read") {
      this.rows = this.rows.map((r) => (r.thread === thread && r.state === "unread" ? { ...r, state: "idle" } : r));
      this.after(50, () => this.home());
    }
    if (this.kind === "planRests" && thread !== undefined && (method === "plan" || method === "plan_start" || method === "plan_comment")) return (await this.rests(method, thread, params)) as Told<M>;
    if (method === "plan") {
      const card = CARDS.find((c) => c.thread === thread);
      const early = card?.late && !this.planned;
      this.planned = true;
      if (!card?.plan || !card.version || early) return { error: "This thread has no plan." };
      const { version, plan } = (this.replanned && card.next) || { version: card.version, plan: card.plan };
      const steps = plan.split("\n").filter((line) => /^\d+\. /.test(line)).map((line, i) => ({ n: i + 1, line, text: line.replace(/^\d+\. /, "") }));
      return { result: { version, agent: "claude", started: false, title: "", markdown: plan, steps } } as Told<M>;
    }
    if (method === "plan_comment" && thread !== undefined) {
      const card = CARDS.find((c) => c.thread === thread);
      if (card?.next && !this.replanned) {
        this.replanned = true;
        this.asks(thread, { ...card.asks, request: "r44", plan_version: card.next.version });
        return { error: "The plan changed. Look at it again first. Nothing was sent.", code: "changed" };
      }
      return (await this.answered(thread, params)) as Told<M>;
    }
    if (method === "answer" && this.kind === "cards" && thread !== undefined) return (await this.answered(thread, params)) as Told<M>;
    if (this.kind === "cutOff" && method === "keep") {
      console.log("keep", JSON.stringify(params));
      // (the first press finds words in the other one's box)
      if (!this.planned) return (this.planned = true), { error: "Words stand in the other agent’s own box. It stays open: send or clear them there first.", code: "draft" };
    }
    if (method === "mode" && thread === "window") return { error: "Its own screen is open in the terminal. Close it there first.", code: "own_screen" };
    if (method === "home") this.open = undefined;
    if (method === "open" && this.kind === "elsewhere" && !("take" in params)) return { error: "This thread is open in another window.", code: "occupied" };
    if (method === "open" && thread !== undefined && this.kind === "cards") {
      console.log("open", JSON.stringify(params));
      if (CARDS.some((c) => c.thread === thread && c.taken) && !("take" in params)) return { error: "This thread is open in another window.", code: "occupied" };
    }
    if (method === "open" && thread !== undefined) {
      if (this.kind === "gone" || !this.rows.some((r) => r.thread === thread)) return { error: "The saved agent is no longer available in that pane.", code: "gone" };
      this.after(this.kind === "slow" ? 2500 : 60, () => this.tell(thread));
      if (this.kind === "parity" && thread === "window") {
        this.after(800, () => {
          this.rows = this.rows.filter((r) => r.thread !== "window");
          this.away = 4;
          this.hears.line({ event: "home", host: "macbook", threads: [], changes: true, gone: ["window"], machines: [{ name: "macbook", more: 71, away: this.away }] });
          this.hears.line({
            event: "state", adds: true, thread: "window", title: "Dress the window", machine: "macbook", project: "shop", worktree: "", cwd: "~/src/shop",
            agent: "opencode", model: "", effort: "", mode: "", busy: false, stopping: false, interrupted: false, starting: false,
            sign_in: false, background: 0, writing: "", doing: "", unconfirmed: false,
            target: { pane: "%1", pid: 1, agent: "opencode", conv: "window" },
            asks: {
              request: "q-away", kind: "question", text: "Keep the old sign?", options: ["Yes", "No"], notes: [], selected: 1, multi: false,
              ticked: [], tabs: [], tab: 0, custom: true, no_plan: true, asked_by: { name: "", agent: "opencode" }, machine: "macbook", cwd: "~/src/shop",
            },
          });
        });
      }
    }
    if (method === "picture") {
      const { path, before } = params as Calls["picture"]["params"];
      return { result: pictured(path, before) } as Told<M>;
    }
    if (method === "file") {
      const { path } = params as Calls["file"]["params"];
      return { result: { file: path, cut: false, rows: [{ kind: "same", new: 1, text: `// ${path}` }, { kind: "same", new: 2, text: "export const example = true;" }] } } as Told<M>;
    }
    if (method === "review") {
      if (this.kind === "changesPictures") return { result: picturedChanges() } as Told<M>;
      this.reviews++;
      const fails = this.kind === "changesFail";
      const many = this.kind === "changesMany";
      if (fails && this.reviews % 2 === 1) return { error: "Git didn’t answer." };
      if (this.kind === "changesBack" && this.more) return { result: { files: 0, added: 0, removed: 0, cut: false, stops: [] } } as Told<M>;
      if ((fails || many || this.kind === "changes" || this.kind === "changesBack") && !this.more) this.after(4000, () => ((this.more = true), this.state()));
      if (this.kind === "changesFindingsRefresh") {
        if (!this.more) this.after(1500, () => ((this.more = true), this.state()));
        return { result: withFindings(thread, this.more) } as Told<M>;
      }
      if (this.kind === "changesFindings") return { result: withFindings(thread) } as Told<M>;
      return { result: many ? manyFiles(this.more) : fails || this.kind === "changes" ? growing(this.more) : reviewOf(thread) } as Told<M>;
    }
    if (method === "suggest") {
      const result:Calls["suggest"]["result"] = {id:"sample",words:"I'd add a decision.",edits:[{op:"add_step",factory:"work",kind:"decision",at:"end"}],rows:[[{id:"review-1",name:"Decision",kind:"question",by:"You",line:"Approve this work?",state:"idle",attempts:[],can:[]}]],back:[]};
      return {result} as Told<M>;
    }
    if (method === "apply") {
      const result:Calls["apply"]["result"] = {revision:2,source:"",original:"",problems:[],undo_count:1};
      return {result} as Told<M>;
    }
    if (method === "app_edit" || method === "app_draft") {
      const result:Calls["app_draft"]["result"]={
        source:'version=1\nid="sample"\nname="Sample"\nentry="home"\npermissions=["records"]\nfactories=[]\npages=[{id="home",title="Home",fields=["notes"]}]',
        original:"",revision:1,guide:"",problems:[],undo_count:0,
        preview:{id:"sample",name:"Sample",entry:"home",permissions:["records"],factories:[],
          pages:[{id:"home",title:"Home",text:"",layout:"list",fields:["notes"],actions:[]}]}
      };
      return {result} as Told<M>;
    }
    if (method === "installing") {
      const result: Calls["installing"]["result"] = {added:["Lint"],removed:[],changed:[],reordered:[],may_run:["npm run lint"],may_use:["claude","codex"],new_permissions:[],running:1};
      return {result} as Told<M>;
    }
    if (method === "graph" || method === "graph_answer" || method === "graph_start" || method === "graph_control") {
      const result:Calls["graph"]["result"]={
        id:"sample-run",app:"repair",factory:"work",record:"a",title:"Repair",icon:"▦",revision:"3",
        state:"working",done:1,total:3,rows:[
          [{id:"fix",name:"Fix",kind:"agent",by:"claude",line:"Trim the query.",state:"done",attempts:[],can:[]}],
          [{id:"test",name:"Run tests",kind:"command",by:"$",line:"npm test",state:"working",attempts:[],can:[]},
           {id:"review",name:"Review",kind:"agent",by:"codex",line:"Read the change",state:"working",attempts:[],can:["stop"]}],
        ],back:[{from:"test",to:"fix",why:"If it fails",taken:false}],
        answers:[],waits:null,ends:null,about:[["Where","shop"],["Runs","npm test"]],gaps:[],
      };
      return {result} as Told<M>;
    }
    if (method === "documents") {
      const result:Calls["documents"]["result"]=[
        {kind:"design",name:"empty-results",title:"Empty results",by:"claude",at:1,version:1,here:true},
        {kind:"note",name:"search",title:"Search",by:"you",at:1,version:1,here:false},
      ];
      return {result} as Told<M>;
    }
    if(method==="note"){
      const result:Calls["note"]["result"]={title:"Search",summary:"",body:"Return no products for an empty query.",version:1,by:"you",at:1,history:[[1,"you",1,"Search"]]};
      return {result} as Told<M>;
    }
    if(method==="design"){
      const result:Calls["design"]["result"]={slug:"empty-results",frames:[],version:1,by:"claude",at:1,history:[[1,"claude",1]]};
      return {result} as Told<M>;
    }
    if (method === "checkout_diff") {
      const lines = ["import { products } from './products.js';", "", "export function search(query) {",
        "  const q = query.trim().toLowerCase();", "  if (!q) return [];", "  return products.filter(p => p.name.toLowerCase().includes(q));", "}"];
      const result:Calls["checkout_diff"]["result"]={git:true,files:[{file:"src/search.js",change:"changed",
        added:3,removed:0,folds:[],folded:false,cut:false,
        rows:lines.map((text,i)=>({kind:i>=3&&i<6?"add":"context",...((i<3||i>=6)&&{old:i+1}),new:i+1,text,threads:[]}))}]};
      return {result} as Told<M>;
    }
    if (method === "resolve_finding") return {result:[]} as Told<M>;
    if (method === "findings") {
      const result:Calls["findings"]["result"]=[{id:"f1",file:"src/search.js",line:6,state:"open",kind:"issue",
        first:"A product without a name would throw here.",by:"codex",replies:[],suggest:"",severity:"minor",
        for_who:"",remote:false,sender:"codex",to:"me",tray:"for_you",has_evidence:false}];
      return {result} as Told<M>;
    }
    if (method === "remarks" || method === "remark") {
      const result:Calls["remarks"]["result"]=[{id:"r1",file:"src/search.js",line:4,was:"const q = query.trim().toLowerCase();",
        text:"Can we keep the capital letters in the result?",outdated:false}];
      return {result} as Told<M>;
    }
    if (method === "offers") return {result:[{group:"Open",icon:"$",name:"Terminal",note:"A shell in sydney",opens:{kind:"run",argv:[]}}]} as Told<M>;
    if (method === "open_offer") return {result:{kind:"terminal",tab:"sample-terminal"}} as Told<M>;
    if (method === "terminals" || method === "terminal_tab") {
      const result:Calls["terminals"]["result"]=[{id:"sample-terminal",n:1,title:"Terminal",cwd:"/shop",running:"nvim",ended:null,ours:true}];
      return {result} as Told<M>;
    }
    if (method === "editor") return {result:{file:"src/search.js",line:4,unsaved:true}} as Told<M>;
    if (method === "story") return {result:{usage:{name:"week",used_percent:84},items:[
      {id:"turn:0",at:1797000000,body:{kind:"you",text:"Why does an empty search show every product?",about:null,comments:[],pictures:[]}},
      {id:"turn:1",at:1797000003,body:{kind:"agent",by:"claude",parts:[{kind:"text",data:"Every product name includes the empty string."}],state:"done",why:null}}
    ],more:false}} as Told<M>;
    if (method === "actions") return {result:[]} as Told<M>;
    if (method === "do" || method === "panes" || method === "pane_action" || method === "save_panes") {
      const empty = { panes: [], split: "beside", front: 0 };
      const panes = "panes" in params ? params.panes : { revision: 0, left: empty, right: empty, right_open: false };
      return { result: { panes, stale: false } } as Told<M>;
    }
    if (method === "looks") return { result:true } as Told<M>;
    if (method === "find") return {result:{rows:[],pending:false}} as Told<M>;
    if (method === "settings" || method === "set" || method === "undo_setting") {
      const result:Calls["settings"]["result"]={pages:[{name:"Window",rows:[{id:"theme",name:"Theme",value:"dark",choices:[["dark","dark"],["light","light"]],kind:"few",only:null}]}],problem:null,can_undo:false};
      return {result} as Told<M>;
    }
    if (method === "news") return { result:[] } as Told<M>;
    if (method === "popups") {
      const result:Calls["popups"]["result"]=[{name:"type",hint:"Typing game",from:"built_in",trusted:true,open:null},
        {name:"demo",hint:"Project popup",from:"project",trusted:false,open:null}];
      return {result} as Told<M>;
    }
    if (method === "popup") {
      const result:Calls["popup"]["result"]={kind:"confirm",question:"demo comes with this project. Run it?",sha256:"0".repeat(64)};
      return {result} as Told<M>;
    }
    if (method === "inbox") {
      const result: Calls["inbox"]["result"] = [{id:"demo",kind:"decision",from:"Repair",title:"Keep this change?",thread:null,
        run:"sample-run",step:"approve",checkout:"/shop",asked_at:1}];
      return {result} as Told<M>;
    }
    if (method === "tasks") {
      const result: Calls["tasks"]["result"] = [{n:1,what:"Check the search",by:"",name:"",pid:0,agent:"",done:false,came_to:"",
        group:"To do",thread:null,run:null}];
      return {result} as Told<M>;
    }
    if (method === "task") return {result:true} as Told<M>;
    if (method === "side_set") return { result: true } as Told<M>;
    if (method === "side" || method === "apps" || method === "factory_runs") return { result: [] } as Told<M>;
    if (method === "usage_decisions") return { result: ["Compact factory reports", "Global · on (default)"] } as Told<M>;
    if (method === "used") return {result:{input:48000,output:3000}} as Told<M>;
    if (method === "limits") {
      const {agent}=params as Calls["limits"]["params"];
      const result:Calls["limits"]["result"]={name:agent,limits:[],limits_why:"Not asked yet"};
      return {result} as Told<M>;
    }
    if (method === "usage" || method === "usage_ask") return (await this.usage(method, params)) as Told<M>;
    if (this.cut && method === "kept") return { error: "Not connected. Nothing was sent.", code: "stream" };
    const back = this.kind === "takesBack" && method === "draft" && "unqueue" in params ? params.unqueue?.[0] : undefined;
    const kept = back === undefined || thread === undefined ? undefined : this.kept.get(thread);
    if (kept) {
      const text = kept.queue.find((w) => w.id === back)?.text ?? "";
      this.cut ||= text === "Off";
      if (this.cut) return { error: "Not connected. Nothing was sent.", code: "stream" };
      await new Promise((done) => setTimeout(done, 2500));
      if (text === "Lost") return { error: "The connection was lost on the way.", code: "maybe" };
      // (another window sent it)
      if (text === "Gone") kept.queue = kept.queue.filter((w) => w.id !== back);
    }
    await new Promise((done) => setTimeout(done, method === "start" ? 1200 : method === "places" && this.kind === "folders" ? 1200 : 40));
    const result = this.does({ method, params } as Parameters<Host["does"]>[0], key);
    if (method === "switch" && typeof result === "object" && result !== null && "error" in result) return result as Told<M>;
    return (result === undefined ? { error: "The connection was lost on the way.", code: "maybe" } : { result }) as Told<M>;
  }

  /** For a test in the page: `window.usageCalls` has each call. The test says when what: `usageCounted` how many days are
   *  counted, `usageTold` that those who were asked have told, `usageSlow` ("7 agent") which answer takes a second,
   *  `usageFails` which one doesn't come. */
  private async usage(method: "usage" | "usage_ask", params: unknown): Promise<Told<"usage"> | Told<"usage_ask">> {
    const calls: unknown[] = Reflect.get(globalThis, "usageCalls") ?? [];
    Reflect.set(globalThis, "usageCalls", [...calls, { method, ...(params as object) }]);
    if (method === "usage_ask") {
      if (this.kind === "usageRefused") return { error: "Mallee couldn’t ask them now." };
      this.usageAsked = true;
      return { result: true };
    }
    const { days, by } = params as Calls["usage"]["params"];
    await new Promise((done) => setTimeout(done, Reflect.get(globalThis, "usageSlow") === `${days} ${by.join(" ")}` ? 1000 : 40));
    if (Reflect.get(globalThis, "usageFails") === `${days} ${by.join(" ")}`) return { error: "The numbers couldn’t be read." };
    const told = this.usageAsked && Reflect.get(globalThis, "usageTold") === true;
    const counted: unknown = Reflect.get(globalThis, "usageCounted");
    const result = sampleUsage(told && this.kind !== "usageSilent" ? "usageAsked" : this.kind, days, by, typeof counted === "number" ? counted : undefined);
    if (told && this.kind === "usageSilent") result.agents = result.agents.map((a) => (a.name === "agy" ? { ...a, ask_failed: "asked 12:10: didn't answer" } : a));
    return { result: { ...result, ...(this.usageAsked && !told && { asking: true }) } };
  }

  /** A plan that waits, its agent at rest. Each press that came, for a test in the page: `window.answers`. */
  private async rests(method: "plan" | "plan_start" | "plan_comment", thread: string, params: unknown): Promise<Told<"plan"> | Told<"plan_start">> {
    const other = thread === "watering" && this.replanned;
    const version = other ? "v2" : "v1";
    if (method === "plan") {
      Reflect.set(globalThis, "planReads", (Number(Reflect.get(globalThis, "planReads")) || 0) + 1);
      const all = ["1. Add the rows first", "2. Round the total", "3. Mend the test in `till.test.ts`", ...(other ? ["4. Say it in the notes"] : []), ...(thread === "labels" ? Array.from({ length: 60 }, (_, i) => `${i + 4}. Look at shelf ${i + 1}`) : [])];
      return { result: { version, agent: "claude", started: this.begun.has(thread), title: "Round once", markdown: `# Round once\n\n${all.join("\n")}`, steps: all.map((line, i) => ({ n: i + 1, line, text: line.replace(/^\d+\. /, "") })) } };
    }
    const came: unknown[] = Reflect.get(globalThis, "answers") ?? [];
    Reflect.set(globalThis, "answers", [...came, { method, ...(params as object) }]);
    await new Promise((done) => setTimeout(done, Number(Reflect.get(globalThis, "planTakes")) || 300));
    if (thread === "watering" && !this.replanned) return (this.replanned = true), { error: "The plan changed. Look at it again first. Nothing was sent.", code: "changed" };
    if (thread === "seeds") return { error: "The connection was lost on the way.", code: "maybe" };
    if (method === "plan_start") this.begun.add(thread);
    this.take(thread, method === "plan_start" ? "Start the plan" : "On the plan");
    return { result: true };
  }

  /** Each answer that came, for a test in the page: `window.answers`. */
  private async answered(thread: string, params: unknown): Promise<Told<"answer">> {
    const all: unknown[] = Reflect.get(globalThis, "answers") ?? [];
    Reflect.set(globalThis, "answers", [...all, params]);
    await new Promise((done) => setTimeout(done, 600));
    const card = CARDS.find((c) => c.thread === thread);
    if (card?.named) {
      this.names(thread, card.named);
      return { result: true };
    }
    if (card?.told) return card.told;
    if (!card?.deaf) this.after(1500, () => this.asks(thread, card?.then?.ms === undefined ? card?.then?.asks : undefined));
    return { result: true };
  }

  /** The agent names the conversation, and goes on a while later. */
  private names(was: string, thread: string): void {
    const asks = this.asked.get(was);
    if (!asks) return;
    this.asked.set(thread, asks);
    this.rows = this.rows.map((r) => (r.thread === was ? { ...r, thread, was } : r));
    this.open = thread;
    this.home();
    this.state();
    this.after(1500, () => this.asks(thread, undefined));
  }

  private asks(thread: string, asks: Question | undefined): void {
    if (asks) this.asked.set(thread, asks);
    else this.asked.delete(thread);
    this.rows = this.rows.map((r) => (r.thread !== thread || this.kind !== "cards" ? r : asks ? { ...r, state: "asks", asks: asks.text } : { ...r, state: "working" }));
    this.home();
    if (this.open === thread) this.state();
  }

  private tell(thread: string): void {
    this.open = thread;
    const card = this.kind === "cards" ? CARDS.find((c) => c.thread === thread) : undefined;
    if (card) {
      this.hears.line({ event: "opened", thread });
      const turns = [...(card.before ?? []), said(100, "One thing decides how I go on, so I’d rather ask than guess.", card.plan)];
      this.hears.line({ event: "reset", count: turns.length });
      for (const turn of turns) this.hears.line({ event: "turn", turn });
      this.state();
      if (card.then?.ms !== undefined) this.after(card.then.ms, () => this.asks(thread, card.then?.asks));
      if (card.then?.back !== undefined) this.after((card.then.ms ?? 0) + card.then.back, () => this.asks(thread, card.asks));
      return;
    }
    this.hears.line({ event: "opened", thread });
    const turns = this.turns(thread);
    if (turns.length > 0) this.hears.line({ event: "reset", count: turns.length });
    for (const t of turns) this.hears.line({ event: "turn", turn: t });
    this.state();
  }
}

/** Made-up usage numbers matching usage2_web.py / usage-words2.md (project "shop" only). */
function sampleUsage(kind: Kind, days: number, by: readonly UsageBy[], counted = kind === "usageCounting" ? 12 : undefined): UsageAnswer {
  const near = kind === "usageNear";
  const reached = kind === "usageReached";
  const asked = kind === "usageAsked";
  const asOf = new Date(Date.now() - 60_000).toISOString();
  const later = (hours: number) => new Date(Date.now() + hours * 3600_000).toISOString();
  const agents: UsageAgent[] = [
    {
      name: "claude",
      limits: [
        { name: "5 hours", used_percent: 34, resets_at: later(2), reached: false, from: "claude", as_of: asOf },
        { name: "week", used_percent: 58, resets_at: later(48), reached: false, from: "claude", as_of: asOf },
        { name: "week", used_percent: 12, resets_at: later(120), reached: false, account: "work", from: "claude", as_of: asOf },
      ],
    },
    {
      name: "codex",
      plans: [{ name: "plus" }],
      limits: [
        {
          name: "week",
          used_percent: near ? 92 : reached ? 100 : 41,
          resets_at: later(18),
          reached,
          from: "codex",
          as_of: asOf,
        },
      ],
    },
    asked
      ? { name: "agy", limits: [{ name: "week", used_percent: 23, resets_at: later(72), reached: false, from: "agy's own answer", as_of: asOf }] }
      : { name: "agy", limits: [], limits_why: "not asked yet" },
    { name: "grok", limits: [], limits_why: "not asked yet" },
    asked
      ? {
          name: "opencode",
          limits: [
            { name: "5 hours", used_percent: 42, resets_at: later(2), reached: false, models: ["opencode-go/"], from: "opencode's own answer", as_of: asOf },
            { name: "week", used_percent: 18, resets_at: later(96), reached: false, models: ["opencode-go/"], from: "opencode's own answer", as_of: asOf },
          ],
        }
      : { name: "opencode", limits: [], limits_why: "not asked yet" },
    { name: "pi", limits: [], limits_why: "doesn't say" },
  ];
  const scale = days === 1 ? 1 / 30 : days === 7 ? 1 / 3.6 : 1;
  const s = (n: number) => Math.round(n * scale);
  const usd = (n: number) => Math.round(n * scale * 100) / 100;
  const byAgent: UsageUsed[] = [
    { agent: "claude", input: s(5_900_000), cache_read: s(68_000_000), output: s(1_400_000), replies: s(180), at_api_rates: usd(150.48) },
    { agent: "codex", input: s(3_300_000), cache_read: s(26_300_000), output: s(760_000), replies: s(95), at_api_rates: usd(51.12) },
    { agent: "agy", input: s(864_000), cache_read: s(6_800_000), output: s(209_000), replies: s(40), at_api_rates: usd(6.84) },
    { agent: "pi", input: s(324_000), cache_read: s(2_200_000), output: s(72_000), replies: s(18), at_api_rates: usd(5.4) },
    { agent: "grok", input: s(216_000), cache_read: s(1_400_000), output: s(54_000), replies: s(12), at_api_rates: usd(3.6) },
    { agent: "opencode", input: s(346_000), cache_read: s(1_800_000), output: s(112_000), replies: s(20) },
  ];
  const claudeThreads: UsageUsed[] = [
    { agent: "claude", thread: "t1", title: "Checkout in one step", project: "shop", subs: 3, input: s(4_000_000), cache_read: s(44_600_000), output: s(868_000), replies: s(110), at_api_rates: usd(100.2) },
    { agent: "claude", thread: "t2", title: "Empty search returns nothing", project: "shop", input: s(1_400_000), cache_read: s(16_600_000), output: s(353_000), replies: s(50), at_api_rates: usd(35.28) },
    { agent: "claude", thread: "t3", title: "Print receipt labels", project: "shop", input: s(540_000), cache_read: s(6_800_000), output: s(169_000), replies: s(20), at_api_rates: usd(15.0) },
  ];
  // `usageLong`: names as long as a person's can be, one with places to break it and two without.
  const long = kind === "usageLong";
  if (long) claudeThreads.push({ agent: "claude", thread: "t4", title: "Move the orders, the customers and all of their old receipts to the new table without closing the shop for one single minute", project: "shop", input: s(4000), output: s(900), replies: s(2), at_api_rates: usd(0.3) });
  let used: UsageUsed[] = byAgent;
  if (by.includes("thread") && by.length > 1) {
    const now = new Date();
    const day = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
    used = claudeThreads.map((t) => ({ ...t, ...(by.includes("model") && { model: "Opus 5.6" }), ...(by.includes("day") && { day }) }));
  } else if (by[0] === "project") {
    used = [{ project: long ? "shop-with-every-label-receipt-and-order-of-the-last-ten-years" : "shop", input: s(10_950_000), cache_read: s(106_500_000), output: s(2_607_000), replies: s(365), at_api_rates: usd(217.44) }];
  } else if (by[0] === "model") {
    used = [
      { model: "Opus 5.6", input: s(5_900_000), cache_read: s(68_000_000), output: s(1_400_000), replies: s(180), at_api_rates: usd(150.48) },
      { model: "GPT-6.2-Sol", input: s(3_300_000), cache_read: s(26_300_000), output: s(760_000), replies: s(95), at_api_rates: usd(51.12) },
      { model: "Gemini 4 Neon", input: s(864_000), cache_read: s(6_800_000), output: s(209_000), replies: s(40), at_api_rates: usd(6.84) },
      { model: long ? "pi-default-with-a-name-that-goes-on-and-on-and-has-no-space-in-it" : "pi-default", input: s(324_000), cache_read: s(2_200_000), output: s(72_000), replies: s(18), at_api_rates: usd(5.4) },
      { model: "grok-4.7", input: s(216_000), cache_read: s(1_400_000), output: s(54_000), replies: s(12), at_api_rates: usd(3.6) },
      { model: "GLM 6", input: s(346_000), cache_read: s(1_800_000), output: s(112_000), replies: s(20) },
    ];
  } else if (by[0] === "day") {
    const today = new Date();
    const fmt = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    const d1 = new Date(today.getTime() - 86_400_000);
    const d2 = new Date(today.getTime() - 2 * 86_400_000);
    used = [
      { day: fmt(today), input: 390_000, cache_read: 3_800_000, output: 94_000, replies: 16, at_api_rates: 7.6 },
      { day: fmt(d1), input: 620_000, cache_read: 6_000_000, output: 148_000, replies: 24, at_api_rates: 12.1 },
      { day: fmt(d2), input: 540_000, cache_read: 5_200_000, output: 130_000, replies: 20, at_api_rates: 10.7 },
    ];
  } else if (by[0] === "thread") {
    used = claudeThreads;
  }
  return {
    askable: ["agy", "grok", "opencode"],
    as_of: asOf,
    days,
    by: [...by],
    ...(counted !== undefined && counted < days ? { counted } : {}),
    agents,
    at_api_rates: usd(217.44),
    no_price_for: ["GLM 6"],
    without: "Without GLM 6: no price known.",
    prices_of: "2026-12-23",
    ...(kind === "usagePlan" && days === 30 && { plan_times: [{ agent: "claude", times: "about 1.5" }, { agent: "codex", times: "about 2.6" }] }),
    ...(kind === "usagePlan" && { own_prices: "Your own price for glm-6.", own_wrong: "prices.toml: the price of dear (line 7) can't be read and is left out." }),
    own_cost: [
      { from: "opencode", usd: usd(6.62), replies: s(20) },
      { from: "pi", usd: usd(2.1), replies: s(18) },
    ],
    used,
    not_counted: [{ machine: "box", why: "its mallee is older" }],
  };
}
