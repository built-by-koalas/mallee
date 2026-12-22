// A made-up mallee, for `npm run dev`, pictures and tests of the page: `?sample=<kind>`. It is in no built page.
import type { Connect, Hears } from "./link.ts";
import type { Calls, Changes, Method, OpenState, Row, Told, Turn } from "./wire.ts";

export const KINDS = ["shop", "empty", "many", "long", "slow", "lost", "off", "key", "taken", "gone", "quiet"] as const;
export type Kind = (typeof KINDS)[number];

const now = (): number => Math.floor(Date.now() / 1000);
const min = 60;
const hour = 3600;

const row = (thread: string, title: string, more: Partial<Row> = {}): Row => ({
  thread, title, name: "", machine: "macbook", project: "shop", worktree: "", branch: "main", agent: "claude", model: "opus", effort: "high",
  state: "idle", doing: "", active: now() - hour, koala: false, current: false, live: false, helpers: 0, ...more,
});

function shop(): Row[] {
  return [
    row("k", "Mind the shop", { koala: true, current: true, live: true, project: "", active: now() - 5 * min }),
    row("k1", "", { parent: "k", name: "stock-count", agent: "codex", state: "working", since: now() - 3 * min, live: true }),
    row("k2", "", { parent: "k", name: "price-check", state: "unread", active: now() - 20 * min }),
    row("till", "Round the till’s totals once, at the end", { worktree: "till", state: "working", since: now() - 4 * min, live: true, doing: "Running the till’s tests" }),
    row("till1", "", { parent: "till", name: "till-review", agent: "codex", model: "gpt-6", state: "working", since: now() - 2 * min, live: true, worktree: "till" }),
    row("seeds", "Seed packets by season", { state: "asks", asks: "Which bed comes first?", active: now() - 9 * min, live: true, agent: "codex", worktree: "seeds" }),
    row("watering", "Water the beds before noon, not after it, whatever the forecast says", { state: "unread", active: now() - 40 * min, agent: "agy" }),
    row("labels", "Reprint the labels", { state: "failed", active: now() - 2 * hour, agent: "grok" }),
    row("window", "Dress the window", { active: now() - 26 * hour, agent: "opencode" }),
    row("shed", "Tidy the shed", { active: now() - 90 * hour, agent: "pi" }),
    row("paths", "Rake the paths", { project: "garden", active: now() - 3 * hour }),
  ];
}

const turn = (n: number, kind: string, text: string, more: Partial<Turn> = {}): Turn => ({
  n, kind, text, at: "", status: "ok", options: [], from: "", to: "", note: "", output: "", lines: 0, took: 0, ...more,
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

const SEEDS: Turn[] = [
  turn(1, "asked", "Sort the seed packets by the season they are sown in."),
  turn(2, "tool", "Listed seeds"),
  turn(3, "said", "| Packet | Sown | Bed |\n|---|---|---|\n| Radish | March | long |\n| Beans | May | round |\n\nTwo beds are free in March."),
  turn(4, "question", "Which bed comes first?", { options: ["The long bed", "The round bed"] }),
];

const words = (id: string): Turn[] => [
  turn(1, "asked", `Go on with ${id}.`),
  turn(2, "tool", "Ran ls", { note: "ls -la\nwc -l *", status: "error", output: "ls: beds: no such folder", lines: 1 }),
  turn(3, "said", "There is no folder of that name here. Nothing was changed."),
];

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
          rows: [],
        },
        {
          title: "Round till totals once",
          why: "Avoids losing half a cent on each row of a long receipt.",
          file: "src/till.ts",
          added: 2,
          removed: 1,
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
          rows: [],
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
        rows: [
          { kind: "same", old: 1, new: 1, text: "# Shop notes" },
          { kind: "add", new: 2, text: "Keep the seed packets dry." },
        ],
      },
    ],
  };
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
  private timers: ReturnType<typeof setTimeout>[] = [];
  private up = false;
  private readonly kind: Kind;
  private readonly hears: Hears;

  constructor(kind: Kind, hears: Hears) {
    this.kind = kind;
    this.hears = hears;
    this.rows = kind === "empty" ? [] : shop();
    if (kind === "many") {
      for (let i = 0; i < 400; i++) this.rows.push(row(`n${i}`, `Count shelf ${i + 1}`, { active: now() - i * 11 * min, state: i % 50 === 7 ? "unread" : "idle" }));
    }
  }

  start(): void {
    this.hears.status({ at: "connecting" });
    if (this.kind === "key") return this.hears.status({ at: "key" });
    if (this.kind === "off") return this.hears.status({ at: "lost", since: Date.now() });
    this.after(this.kind === "slow" ? 2500 : 30, () => this.connected());
    if (this.kind === "lost") {
      this.after(3000, () => {
        this.up = false;
        this.hears.status({ at: "lost", since: Date.now() });
      });
      this.after(9000, () => this.connected());
    }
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
    this.hears.line({ event: "hello", stream: "s", host: "macbook", version: "0", os: "mac" });
    this.hears.status({ at: "up" });
    this.home();
    if (this.kind !== "quiet" && this.rows.length > 0) this.tick(1);
  }

  private home(): void {
    this.hears.line({ event: "home", host: "macbook", threads: this.rows });
  }

  /** What works goes on. */
  private tick(n: number): void {
    this.after(1000, () => {
      if (this.up) {
        this.rows = this.rows.map((r) => (r.state === "working" ? { ...r, active: now(), doing: `${n} of 421 tests` } : r));
        this.hears.line({ event: "home", host: "macbook", changes: true, threads: this.rows.filter((r) => r.state === "working") });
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
    const state: OpenState = {
      event: "state", thread: r.thread, title: r.title || r.name, machine: r.machine, project: r.project, worktree: r.worktree, cwd: "~/src/shop",
      agent: r.agent, model: r.model, effort: r.effort, mode: "", busy: r.state === "working", stopping: false, interrupted: false, starting: false,
      sign_in: false, background: 0, writing: "", doing: r.state === "working" ? r.doing : "", unconfirmed: false,
      ...(r.since !== undefined && { since: r.since }),
      ...(r.thread === "till" && { files: [{ path: "src/till.ts", added: 38, removed: 9 }, { path: "src/till.test.ts", added: 58, removed: 3 }] }),
      ...(r.state === "asks" && {
        asks: {
          request: "q1", kind: "question", text: "Which bed comes first?", options: ["The long bed", "The round bed"], notes: [], selected: 1, multi: false,
          ticked: [], tabs: [], tab: 0, custom: true, asked_by: { name: "", agent: r.agent }, machine: r.machine, cwd: "~/src/shop",
        },
      }),
    };
    this.hears.line(state);
  }

  async ask<M extends Method>(method: M, params: Calls[M]["params"]): Promise<Told<M>> {
    if (!this.up) return { error: "Not connected. Nothing was sent.", code: "stream" };
    const thread = "thread" in params ? params.thread : undefined;
    if (method === "read") {
      this.rows = this.rows.map((r) => (r.thread === thread && r.state === "unread" ? { ...r, state: "idle" } : r));
      this.after(50, () => this.home());
    }
    if (method === "home") this.open = undefined;
    if (method === "open" && thread !== undefined) {
      if (this.kind === "gone" || !this.rows.some((r) => r.thread === thread)) return { error: "The saved agent is no longer available in that pane.", code: "gone" };
      this.after(this.kind === "slow" ? 2500 : 60, () => this.tell(thread));
    }
    if (method === "review") {
      return { result: reviewOf(thread) } as Told<M>;
    }
    return { result: true } as Told<M>;
  }

  private tell(thread: string): void {
    this.open = thread;
    this.hears.line({ event: "opened", thread });
    const turns = this.kind === "long" ? long() : thread === "till" ? TILL : thread === "seeds" ? SEEDS : thread === "shed" ? [] : words(thread);
    if (turns.length > 0) this.hears.line({ event: "reset", count: turns.length });
    for (const t of turns) this.hears.line({ event: "turn", turn: t });
    this.state();
  }
}
