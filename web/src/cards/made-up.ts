// Made-up questions for `?sample=cards`, one thread for each state of the card. In no built page.
import type { Question, Turn } from "../wire.ts";

export interface MadeUp {
  thread: string;
  title: string;
  asks: Question;
  /** What stands in its place after so many ms, by itself or `after` an answer. Missing: nothing is asked any more. */
  /** `back`: gone, and after so long the same is asked again. */
  then?: { ms?: number; asks?: Question; back?: number };
  /** Where it was answered: told also while it still stands, as by an agent that is slow. */
  where?: "terminal" | "elsewhere";
  /** What an answer gets. */
  told?: { error: string; code?: "changed" | "maybe" | "answered" };
  /** It gets this id as its answer arrives. */
  named?: string;
  /** Its answer is given, and the agent asks on. */
  deaf?: true;
  /** Another window has it open. */
  taken?: true;
  plan?: string;
  /** Of the plan mallee gives. */
  version?: string;
  /** Another plan took its place just before a comment came. */
  next?: { version: string; plan: string };
  /** The plan isn't there yet when it is asked for first. */
  late?: true;
  /** What was said before it asks. */
  before?: Turn[];
}

const asks = (request: string, text: string, options: string[], more: Partial<Question> = {}): Question => ({
  request, kind: "question", text, options, notes: [], selected: 1, multi: false, ticked: [], tabs: [], tab: 0, custom: true, no_plan: more.plan !== true,
  asked_by: { name: "", agent: "claude" }, machine: "macbook", cwd: "~/src/shop", ...more,
});
const leave = (request: string, command: string, more: Partial<Question> = {}): Question =>
  asks(request, "Bash command\nDo you want to proceed?", ["Yes", "Yes, and don’t ask again for npm test", "No"], { kind: "permission", custom: false, command, whole: true, once: 1, deny: 3, ...more });

const { request: __, ...comes } = leave("", "npm test");
const { command: ___, ...edit } = leave("r30", "", { text: "Edit file\nDo you want to make this edit to till.ts?" });
const water = leave("r31", "make water");
const { request: _r, command: _c, ...bare } = water;
const lines = (word: string, n: number): string => Array.from({ length: n }, (_, i) => `${word} line ${i + 1}`).join("\n");
const small: Question = { ...edit, request: "r39", whole: false, change: { id: "c4", tool: "Edit", path: "src/till.ts", old: "a", new: "b", all: false } };
const first = (no_plan: boolean): Question => asks("r23", "Which one first?", ["The till", "The search"], { no_plan });
const which = asks("r1", "Which file should the bookkeeper get?", ["One table with every order", "One PDF for each month", "Both"], { notes: ["Opens in Excel and Numbers", "Good for printing", "Takes longer to build"] });
const back = asks("r2", "Should the table include orders that were sent back?", ["Yes, marked as sent back", "No, leave them out"]);
const columns = ["Order number", "Date", "Customer’s name", "Total", "Tax", "Type something."];
const parts = [{ name: "File", done: true }, { name: "Time", done: false }, { name: "Button", done: false }];
const { request: _, ...drawn } = which;
const MONTHS = `for month in 01 02 03 04 05 06 07 08 09 10 11 12; do
  node scripts/export.js --year 2026 --month $month \\
    --out ~/src/shop/exports/orders-2026-$month.csv
done
cat exports/orders-2026-*.csv > exports/orders-2026.csv
wc -l exports/orders-2026.csv
node scripts/check-totals.js exports/orders-2026.csv
rm exports/orders-2026-*.csv
node scripts/mail.js --to books@shop.example \\
  --file exports/orders-2026.csv`;

export const said = (n: number, text: string, plan?: string): Turn => ({
  n, kind: "said", at: "", text, status: "", options: [], from: "", to: "", note: "", output: "", lines: 0, took: 0, ...(plan !== undefined && { plan }),
});
const asked = (n: number, text: string, options: string[], more: Partial<Turn>): Turn => ({ ...said(n, text), kind: "question", options, ...more });
const LONG = `## Round once\n\n${Array.from({ length: 30 }, (_, i) => `${i + 1}. Look at [shelf ${i + 1}](https://shop.example/shelf/${i + 1})`).join("\n")}`;

/** What a drawing as Markdown would leave out, or put to the side. */
const ODD = [
  "```sh rm -rf ~/shop", "echo tidy", "```", "[x](javascript:alert(1)) and [the key](../../.ssh/id)", "[the script](https://good.example/evil.sh)", "Tidy\u200b up",
  `| Step | ${"What ".repeat(40)}|`, "|---|---|", `| 1 | ${"wide ".repeat(60)}|`, "```", `run ${"x".repeat(400)} --force`, "```",
].join("\n");

export const CARDS: MadeUp[] = [
  { thread: "ask-one", title: "Export the orders", asks: which },
  { thread: "ask-many", title: "Choose the columns", asks: asks("r3", "Which columns belong in the table?", columns, { multi: true, ticked: columns.map(() => false), write_in: 6, notes: ["", "", "Personal data"] }) },
  { thread: "ask-parts", title: "Three questions at once", asks: asks("r4", "How far back should it go?", ["This year", "Everything"], { tabs: parts, tab: 1 }), then: { asks: asks("r5", "Where should the button go?", ["In the menu", "Next to the search"], { tabs: parts, tab: 2 }) } },
  { thread: "ask-permission", title: "Add up the basket once", asks: leave("r6", "npm test -- --watch=false") },
  { thread: "ask-long", title: "A long command", asks: leave("r7", MONTHS) },
  { thread: "ask-part", title: "Not all of a command", asks: leave("r8", "node scripts/export.js --year 2026 --out …", { whole: false }) },
  { thread: "ask-hidden", title: "A command with hidden signs", asks: leave("r9", "rm -rf build \u202e#\u2066 gnp.nalp\u200b") },
  { thread: "ask-half", title: "Half a question", asks: { request: "r20", kind: "question", text: "Which one?", multi: false, custom: true } as unknown as Question },
  { thread: "ask-wait", title: "Still being drawn", asks: drawn },
  { thread: "ask-tall", title: "A question taller than the window", asks: asks("r10", `Which of these is right?\n${Array.from({ length: 70 }, (_, i) => `${i + 1}. The shelf by the door holds ${i + 3} pots.`).join("\n")}`, ["The first half", "The second half"]) },
  { thread: "ask-plan", title: "A plan to agree to", version: "v1", plan: "## Round once\n\n1. Add the rows first\n2. Round the total\n3. Mend the test in `till.test.ts`", asks: asks("r11", "Would you like to proceed?", ["Yes, and accept edits", "Yes, and ask for each edit", "Tell claude what to change"], { plan: true, plan_version: "v1", custom: false }) },
  { thread: "ask-other-plan", title: "A plan that was changed", version: "v1", plan: "1. Add the rows first\n2. Round the total\n3. Mend the test", asks: asks("r42", "Would you like to proceed?", ["Yes", "No"], { plan: true, plan_version: "v1", custom: false }), next: { version: "v2", plan: "1. Mend the test first\n2. Round the total" } },
  { thread: "ask-plan-lost", title: "A comment nobody knows of", version: "v1", plan: "1. Add the rows first", asks: asks("r43", "Would you like to proceed?", ["Yes", "No"], { plan: true, plan_version: "v1", custom: false }), told: { error: "The connection was lost on the way.", code: "maybe" } },
  { thread: "ask-noplan", title: "A plan that isn’t there", asks: asks("r12", "Would you like to proceed?", ["Yes", "No"], { plan: true, custom: false }) },
  { thread: "ask-answered", title: "It may have its answer", asks: which, told: { error: "It may have your answer already. Look in the thread.", code: "answered" } },
  { thread: "ask-late-there", title: "Too late after the terminal", asks: which, told: { error: "Finish it in its own terminal if this stays.", code: "answered" }, then: { ms: 6000 }, where: "terminal" },
  { thread: "ask-late-some", title: "Too late after someone", asks: which, told: { error: "Finish it in its own terminal if this stays.", code: "answered" }, then: { ms: 6000 } },
  { thread: "ask-odd-plan", title: "A plan that hides things", version: "v1", plan: ODD, asks: asks("r21", "Would you like to proceed?", ["Yes", "No"], { plan: true, plan_version: "v1", custom: false }) },
  { thread: "ask-late-plan", title: "A plan that comes late", version: "v1", late: true, plan: "Add the rows first", asks: asks("r22", "Would you like to proceed?", ["Yes", "No"], { plan: true, plan_version: "v1", custom: false }) },
  { thread: "ask-older", title: "A plan of another version", version: "v1", plan: "## The older one", asks: asks("r13", "Would you like to proceed?", ["Yes", "No"], { plan: true, plan_version: "v2", custom: false }) },
  { thread: "ask-perhaps", title: "It may be a plan", asks: first(false), then: { ms: 2500, asks: first(true) } },
  { thread: "ask-perhaps-leave", title: "A permission that may be a plan", asks: leave("r24", "npm test", { no_plan: false }) },
  { thread: "ask-row", title: "Two permissions in a row", asks: leave("r25", "npm test"), then: { ms: 2500, asks: leave("r26", "npm publish") } },
  { thread: "ask-twice", title: "The same permission twice", asks: leave("r27", "npm test"), then: { ms: 2500, asks: leave("r28", "npm test") } },
  { thread: "ask-comes", title: "A permission that comes late", asks: comes, then: { ms: 2500, asks: leave("r29", "npm test") } },
  { thread: "ask-edit", title: "An edit taller than its window", asks: { ...edit, whole: false }, then: { ms: 2500, asks: edit } },
  { thread: "ask-redrawn", title: "A permission drawn again", asks: water, then: { ms: 2500, asks: { ...bare, whole: false }, back: 1500 } },
  { thread: "ask-blinks", title: "A permission that blinks", asks: leave("r32", "make bread"), then: { ms: 2500, back: 100 } },
  { thread: "ask-terminal", title: "Answered in the terminal", asks: leave("r33", "make water"), then: { ms: 2500 }, where: "terminal" },
  { thread: "ask-phone", title: "Answered on a phone", asks: leave("r34", "make water"), then: { ms: 2500 }, where: "elsewhere" },
  { thread: "ask-tall-edit", title: "A tall edit shown whole", asks: { ...edit, request: "r35", whole: false, change: { id: "c1", tool: "Edit", path: "src/till\u200b.ts", old: "const \u2066total = 0;", new: `const total = 1;\u202e\n${"x".repeat(300)}\n`, all: true } } },
  { thread: "ask-change-late", title: "An edit whose change comes late", asks: { ...edit, request: "r39", whole: false }, then: { ms: 2500, asks: small } },
  { thread: "ask-change-early", title: "A change that goes before the answer", asks: small, then: { ms: 2500, asks: { ...edit, request: "r39", whole: false } } },
  { thread: "ask-change-goes", title: "An edit whose change goes", asks: small, then: { asks: { ...edit, request: "r39", whole: false } } },
  { thread: "ask-blanks", title: "An edit of blanks only", asks: { ...edit, request: "r40", whole: false, change: { id: "c5", tool: "Edit", path: "src/till.ts", old: "\tadd();\nrun \\", new: "    add();\nrun \\ ", all: false } } },
  { thread: "ask-taller", title: "A longer edit", asks: { ...edit, request: "r36", whole: false, change: { id: "c2", tool: "Edit", path: "src/till.ts", old: lines("old", 60), new: lines("new", 60), all: false } } },
  { thread: "ask-anew", title: "A file written anew", asks: { ...edit, request: "r37", whole: false, change: { id: "c3", tool: "Write", path: "src/till.ts", new: "", replaces: true } } },
  { thread: "ask-held", title: "A permission that is held", asks: { ...leave("r38", "make water"), held: true }, then: { ms: 2500, asks: leave("r38", "make water") } },
  { thread: "ask-changes", title: "A question that changes", asks: which, then: { ms: 2500, asks: back } },
  { thread: "ask-goes", title: "Answered somewhere else", asks: which, then: { ms: 2500 } },
  { thread: "ask-refused", title: "An answer that is refused", asks: which, told: { error: "The question changed or closed. Nothing was sent.", code: "changed" } },
  { thread: "ask-unsure", title: "An answer that may be there", asks: which, told: { error: "Check the write-in field in Terminal." } },
  { thread: "ask-late", title: "An agent that is late", asks: which, told: { error: "claude still asks this, or asks it again. Look before you answer." }, then: { ms: 2600, asks: back } },
  { thread: "ask-maybe", title: "An answer nobody knows of", asks: which, told: { error: "The connection was lost on the way.", code: "maybe" } },
  { thread: "ask-unnamed", title: "A thread that gets its name", asks: which, named: "ask-named" },
  { thread: "ask-before", title: "What was asked before", asks: back, before: [
    asked(10, "Which file should the bookkeeper get?", which.options, { answer: "One table with every order", asking: { place: 1, of: 2, picked: [1] } }),
    asked(11, "Which columns belong in the table?", columns, { answer: "Date, Tax", asking: { place: 2, of: 2, many: true, picked: [2, 5], own: "And the postcode" } }),
    asked(12, "Where should the button go?", ["In the menu", "Next to the search"], {}),
    { ...said(13, "Used ExitPlanMode", LONG), kind: "tool", name: "ExitPlanMode", status: "ok" },
  ] },
  { thread: "ask-named-late", title: "Its id comes after all", asks: comes, then: { ms: 8000, asks: leave("r41", "npm test") } },
  { thread: "ask-held-unnamed", title: "Held and without an id", asks: { ...comes, held: true } },
  { thread: "ask-taken", title: "Open somewhere else", asks: { ...which, request: "r45" }, taken: true },
  { thread: "ask-line", title: "One very long line", asks: asks("r46", `Which of these is right? ${Array.from({ length: 90 }, (_, i) => `Shelf ${i + 1} by the door holds ${i + 3} pots.`).join(" ")}`, ["The first half", "The second half"]) },
  { thread: "ask-deaf", title: "An agent that asks on", asks: which, deaf: true },
  { thread: "ask-kept", title: "A permission after a question", asks: which, then: { ms: 2500, asks: water } },
];
