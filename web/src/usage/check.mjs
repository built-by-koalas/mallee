// The rules of the usage page, played in a browser on made-up numbers. With `npm run dev` running:
// PW=<path of playwright-core> [AT=http://127.0.0.1:5173] [BROWSER=firefox] [SHOTS=<folder>] node src/usage/check.mjs [part of a rule's name]
import { AsyncLocalStorage } from "node:async_hooks";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const pw = createRequire(import.meta.url)(process.env.PW ?? "playwright-core");
const AT = process.env.AT ?? "http://127.0.0.1:5173";
const browser = await pw[process.env.BROWSER ?? "chromium"].launch();
const LOOKS = ["light", "dark"].flatMap((colorScheme) => [1280, 390].map((width) => ({ colorScheme, viewport: { width, height: width === 390 ? 844 : 860 } })));
const STATES = ["usage", "usageNear", "usageReached", "usageAsked", "usageCounting", "usagePlan"];

/** The pages of the rule that is played: closed after it. */
const mine = new AsyncLocalStorage();
/** `set`: what the made-up mallee is told before the page asks it anything, see `usage` in sample.ts. `clock`: `p.clock` can move the page's time on. */
async function open(kind = "usage", { set = {}, path = "/usage", clock, ...more } = {}) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 860 }, ...more });
  page.setDefaultTimeout(6000);
  mine.getStore()?.push(page);
  page.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
  if (clock) await page.clock.install();
  await page.addInitScript((set) => Object.assign(window, set), set);
  await page.goto(`${AT}${path}?sample=${kind}`);
  if (path === "/usage") await page.getByRole("heading", { name: "Limits" }).waitFor();
  return page;
}
const tells = (p, set) => p.evaluate((set) => { Object.assign(window, set); }, set);
const calls = (p, method) => p.evaluate((method) => (window.usageCalls ?? []).filter((c) => c.method === method).length, method);
const button = (p, name) => p.getByRole("button", { name, exact: true });
const chosen = (p, group) => p.getByRole("group", { name: group }).locator('[aria-pressed="true"]').allInnerTexts();
/** What is seen of each row, by its cells. */
const cells = (p, rows) => p.locator(rows).evaluateAll((all) => all.map((row) => [...row.children].map((c) => c.innerText.replaceAll(/\s+/g, " ").trim()).filter(Boolean)));
const limits = (p) => cells(p, ".us-lim");
const table = (p) => cells(p, ".us-table tbody tr");
const sum = (p, text) => p.locator(".us-sum", { hasText: text }).waitFor();

const rules = {
  async "the page opens from the list, with its name, each agent's limits in their order, and nothing known is never 0%"() {
    const p = await open("usage", { path: "/" });
    await p.locator(".side").getByRole("link", { name: "Usage" }).click();
    await p.waitForURL(/\/usage(\?|$)/);
    await p.getByRole("heading", { name: "Usage", level: 1 }).waitFor();
    await p.getByRole("heading", { name: "Limits" }).waitFor();
    assert.match(await p.title(), /mallee$/);
    const all = await limits(p);
    assert.deepEqual(all.map(([first]) => first), ["claude", "week", "claude work", "codex Plus", "agy", "pi", "grok", "opencode"]);
    assert.deepEqual(all.map((row) => row.find((c) => /%/.test(c))), ["34%", "58%", "12%", "41%", undefined, undefined, undefined, undefined]);
    assert.deepEqual(all.slice(4).map((row) => row.at(-1)), ["not asked yet", "doesn't say", "not asked yet", "not asked yet"]);
    for (const row of all.slice(0, 4)) assert.match(row.at(-1), /^resets ((Sun|Mon|Tue|Wed|Thu|Fri|Sat) )?\d\d:\d\d$/);
    assert.equal(await p.locator("progress").count(), 4, "no bar where nothing is known");
  },
  async "it stands in the list with no threads at all, g u opens it, and the list of keys says so"() {
    const p = await open("empty", { path: "/" });
    const link = p.locator(".side").getByRole("link", { name: "Usage" });
    await link.waitFor();
    assert.equal(await p.locator(".side").getByRole("link", { name: "Inbox" }).count(), 0, "there is nothing in it");
    await link.click();
    await p.waitForURL(/\/usage(\?|$)/);
    await p.getByRole("heading", { name: "Usage", level: 1 }).waitFor();
    for (const kind of ["empty", "usage"]) {
      const p = await open(kind, { path: "/" });
      await p.locator(".side").getByRole("link", { name: "Usage" }).waitFor();
      await p.keyboard.press("?");
      await p.getByRole("dialog", { name: "Keys" }).getByText("the usage page").waitFor();
      await p.keyboard.press("Escape");
      await p.getByRole("dialog", { name: "Keys" }).waitFor({ state: "hidden" });
      await p.keyboard.press("u");
      await p.waitForTimeout(200);
      assert.doesNotMatch(p.url(), /\/usage/, "u alone goes nowhere");
      await p.keyboard.press("g");
      await p.keyboard.press("u");
      await p.waitForURL(/\/usage(\?|$)/);
      await p.getByRole("heading", { name: "Usage", level: 1 }).waitFor();
      assert.equal(await calls(p, "usage_ask"), 0, "nobody is asked by it");
    }
  },
  async "on a phone with no threads the first page has a link to it, and Back comes back; nowhere else"() {
    const phone = { viewport: { width: 390, height: 844 } };
    const link = (p) => p.locator(".main").getByRole("link", { name: "Usage", exact: true });
    const p = await open("empty", { path: "/", ...phone });
    await link(p).waitFor();
    assert.ok((await link(p).boundingBox()).height >= 44, "too low for a finger");
    await link(p).click();
    await p.waitForURL(/\/usage(\?|$)/);
    await p.getByRole("heading", { name: "Usage", level: 1 }).waitFor();
    await p.getByRole("link", { name: "Back" }).click();
    await link(p).waitFor();
    assert.equal(await calls(p, "usage_ask"), 0);
    for (const [kind, path, more] of [["empty", "/", {}], ["usage", "/start", phone]]) {
      const p = await open(kind, { path, ...more });
      await p.locator(".ws-do").waitFor();
      assert.equal(await link(p).count(), 0, `${kind} ${path}`);
    }
  },
  async "nobody is asked for limits until Ask all is pressed: not by opening, waiting, choosing, keys, coming back or a lost line"() {
    const p = await open();
    await p.waitForTimeout(2500);
    for (const name of ["Today", "7 days", "30 days", "Project", "Model", "Day", "Thread", "Agent"]) { await button(p, name).click(); await p.waitForTimeout(80); }
    await p.locator(".us-row-btn", { hasText: "claude" }).click();
    await p.getByRole("region", { name: "Usage" }).focus();
    for (const key of ["a", "Enter", " "]) await p.keyboard.press(key);
    await p.locator(".side").getByRole("link", { name: "Inbox" }).click();
    await p.waitForURL(/\/inbox/);
    await p.locator(".side").getByRole("link", { name: "Usage" }).click();
    await p.getByRole("heading", { name: "Limits" }).waitFor();
    assert.ok(await calls(p, "usage") >= 10, "the calls are counted at all");
    assert.equal(await calls(p, "usage_ask"), 0);
    for (const hidden of [true, false, true, false]) {
      await p.evaluate((hidden) => {
        Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });
        Object.defineProperty(document, "visibilityState", { configurable: true, get: () => (hidden ? "hidden" : "visible") });
        document.dispatchEvent(new Event("visibilitychange", { bubbles: true }));
        window.dispatchEvent(new Event(hidden ? "blur" : "focus"));
      }, hidden);
      await p.waitForTimeout(300);
    }
    assert.equal(await calls(p, "usage_ask"), 0, "hidden and seen again");
    const long = await open("usage", { clock: true });
    const from = await long.evaluate(() => Date.now());
    await long.clock.runFor(600_000);
    assert.ok(await long.evaluate(() => Date.now()) - from >= 600_000, "ten minutes went by in the page");
    assert.equal(await calls(long, "usage_ask"), 0, "ten minutes on");
  },
  async "a line that is lost and comes back asks nobody, and nobody a second time where Ask all was pressed once"() {
    // (its line goes after 3 s and comes back after 9)
    await Promise.all([0, 1].map(async (times) => {
      const p = await open("lost");
      if (times) await button(p, "Ask all").click();
      await p.locator(".frame[data-lost]").waitFor();
      assert.equal((await table(p)).length, 6, "what was read stays");
      await p.locator(".frame:not([data-lost])").waitFor({ timeout: 12_000 });
      await p.waitForTimeout(2500);
      assert.equal(await calls(p, "usage_ask"), times, "back again");
      await tells(p, { usageTold: true });
      await button(p, "Ask all").waitFor();
      await p.waitForTimeout(1500);
      assert.equal(await calls(p, "usage_ask"), times, "and after they have told");
    }));
  },
  async "a row opens into its threads under Agent, Project, Model and Day, as in the terminal; another grouping closes it"() {
    const p = await open();
    for (const [by, row] of [["Agent", "claude"], ["Project", "shop"], ["Model", "Opus 5.6"], ["Day", "Today"]]) {
      await button(p, by).click();
      const name = p.locator(".us-row-btn", { hasText: row });
      assert.equal(await name.getAttribute("aria-expanded"), "false", by);
      await name.click();
      await p.locator(".us-in", { hasText: "Checkout in one step · shop · with 3 helpers" }).waitFor();
    }
    await button(p, "Thread").click();
    assert.equal(await p.locator(".us-row-btn").count(), 0);
  },
  async "while it is seen it reads anew by itself and its age goes on; not seen, it costs nothing; the open row stays"() {
    const p = await open("usage", { clock: true });
    await p.locator(".us-row-btn", { hasText: "claude" }).click();
    const hide = (hidden) => p.evaluate((hidden) => {
      Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });
      document.dispatchEvent(new Event("visibilitychange", { bubbles: true }));
    }, hidden);
    const open_ = await p.locator(".us-row-btn[aria-expanded=true]").innerText();
    const from = await calls(p, "usage");
    await p.clock.runFor(31_000);
    assert.ok(await calls(p, "usage") >= from + 4, "twice the page and twice its open threads");
    assert.equal(await p.locator(".us-row-btn[aria-expanded=true]").innerText(), open_);
    await hide(true);
    const [looks, words] = [await calls(p, "usage"), await p.locator(".us-age").innerText()];
    await p.clock.runFor(600_000);
    assert.deepEqual([await calls(p, "usage"), await p.locator(".us-age").innerText()], [looks, words], "not seen");
    await hide(false);
    await p.clock.runFor(100);
    assert.ok(await calls(p, "usage") > looks, "seen again: at once");
    assert.equal(await calls(p, "usage_ask"), 0);
  },
  async "Ask all asks once however often it is pressed, says so until they have told, and then their limits stand there with the time"() {
    const p = await open();
    await button(p, "Ask all").dblclick();
    await button(p, "Asking…").waitFor();
    assert.equal(await button(p, "Asking…").isDisabled(), true);
    const before = await calls(p, "usage");
    await button(p, "7 days").click();
    await p.waitForTimeout(3500);
    assert.ok(await calls(p, "usage") >= before + 3, "it looks again until they have told");
    assert.equal(await button(p, "Asking…").count(), 1);
    await tells(p, { usageTold: true });
    await button(p, "Ask all").waitFor();
    const agy = (await limits(p)).find(([first]) => first === "agy");
    assert.equal(agy?.[2], "23%");
    assert.match(agy?.at(-1) ?? "", /^resets .*\d\d:\d\d, as of .*\d\d:\d\d$/);
    assert.deepEqual((await limits(p)).filter(([first]) => first === "opencode OpenCode Go").length, 1);
    const [asks, looks] = [await calls(p, "usage_ask"), await calls(p, "usage")];
    await p.waitForTimeout(2500);
    assert.deepEqual([asks, await calls(p, "usage_ask"), await calls(p, "usage")], [1, 1, looks], "and then it is quiet");
    assert.deepEqual(await chosen(p, "Days"), ["7 days"]);
  },
  async "one that didn't answer says so under its name, a refusal is told, and both times it can be pressed again"() {
    const p = await open("usageSilent");
    await button(p, "Ask all").click();
    await button(p, "Asking…").waitFor();
    await tells(p, { usageTold: true });
    await p.getByText("asked 12:10: didn't answer").waitFor();
    assert.equal(await button(p, "Ask all").isEnabled(), true);
    const no = await open("usageRefused");
    await button(no, "Ask all").click();
    await no.getByRole("alert").getByText("Mallee couldn’t ask them now.").waitFor();
    assert.equal(await button(no, "Ask all").isEnabled(), true);
    assert.equal((await table(no)).length, 6, "the numbers stay");
    await button(no, "Try again").click();
    await no.getByRole("alert").waitFor({ state: "detached" });
    assert.equal(await calls(no, "usage_ask"), 1, "Try again reads, and asks nobody");
  },
  async "near its limit an agent is marked, and at it the page says reached and when it goes on"() {
    const color = (p, name) => p.locator(".us-lim", { hasText: name }).locator("b").first().evaluate((e) => getComputedStyle(e).color);
    for (const [kind, says, time] of [["usageNear", "92%", /^resets /], ["usageReached", "reached", /^goes on /]]) {
      const p = await open(kind);
      const codex = (await limits(p)).find(([first]) => first === "codex Plus");
      assert.equal(codex?.[2], says);
      assert.match(codex?.at(-1) ?? "", time);
      assert.notEqual(await color(p, "codex"), await color(p, "claude"), `${kind}: marked`);
    }
    const p = await open();
    assert.equal(await color(p, "codex"), await color(p, "claude"), "41% isn't");
  },
  async "the numbers stand on the line of their name, and the two parts of the page apart"() {
    for (const look of LOOKS) {
      const p = await open("usage", look);
      await p.locator(".us-table").waitFor();
      const off = await p.locator(".us-table tbody tr").evaluateAll((all) => all.map((row) => {
        const mid = (e) => { const r = document.createRange(); r.selectNodeContents(e); const b = r.getBoundingClientRect(); return (b.top + b.bottom) / 2; };
        return Math.abs(mid(row.querySelector(".us-row-btn")) - mid(row.lastElementChild));
      }));
      assert.ok(off.length === 6 && Math.max(...off) <= 2, `${look.viewport.width}: ${off}`);
      const [limit, used] = [await p.locator(".us-lim").last().boundingBox(), await p.locator("#us-used").boundingBox()];
      assert.ok(used.y - limit.y - limit.height >= 24, `${look.viewport.width}: ${used.y - limit.y - limit.height} px apart`);
    }
  },
  async "at 390 a finger has 44 to press a button above and below, and in the table all of its row"() {
    const p = await open("usage", { viewport: { width: 390, height: 844 } });
    await p.locator(".us-table").waitFor();
    const low = (of, far) => p.locator(of).evaluateAll((all, far) => all.flatMap((b) => {
      b.scrollIntoView({ block: "center" });
      const r = b.getBoundingClientRect(), [x, y] = [r.left + r.width / 2, r.top + r.height / 2];
      return [-far, 0, far].filter((d) => document.elementFromPoint(x, y + d)?.closest("button") !== b).map((d) => `${b.textContent} ${d}`);
    }), far);
    assert.equal(await p.locator(".us-seg button").count(), 8);
    assert.deepEqual(await low(".us-seg button, .us-lnk", 21), []);
    assert.deepEqual(await low(".us-row-btn", 18), []);
  },
  async "the sum is at API rates and no bill, the table adds up, and what has no price or isn't counted says so"() {
    const p = await open();
    await sum(p, "$217.44");
    assert.deepEqual(await table(p), [
      ["claude", "5.9M", "68.0M", "1.4M", "$150.48"], ["codex", "3.3M", "26.3M", "760k", "$51.12"], ["agy", "864k", "6.8M", "209k", "$6.84"],
      ["pi", "324k", "2.2M", "72k", "$5.40"], ["grok", "216k", "1.4M", "54k", "$3.60"], ["opencode", "346k", "1.8M", "112k", "no price known"],
    ]);
    assert.deepEqual(await cells(p, ".us-table tfoot tr"), [["All", "10.9M", "106.5M", "2.6M", "$217.44"]]);
    const words = await p.locator(".main").innerText();
    for (const one of ["at API rates", "What the same tokens would cost at the makers’ public API prices of 23 Dec. Not a bill.", "Without GLM 6: no price known.", "Cost the agents give themselves: opencode $6.62, pi $2.10", "Not counted: box, its mallee is older."]) assert.ok(words.includes(one), one);
    assert.doesNotMatch(words, /\b(spent|paid|you pay|your bill)\b/i);
    assert.match(await p.locator(".us-age").innerText(), /^updated (just now|\d+ (s|min|h|d) ago)$/);
  },
  async "what a plan costs is compared only at 30 days, and only where the person gave its price"() {
    const p = await open("usagePlan");
    const line = p.getByText("claude about 1.5× its plan, codex about 2.6×.", { exact: true });
    await line.waitFor();
    await button(p, "7 days").click();
    await sum(p, "$60.40");
    assert.equal(await line.count(), 0, "a month's price beside 7 days");
    await button(p, "30 days").click();
    await line.waitFor();
    const none = await open();
    await sum(none, "$217.44");
    assert.ok(!(await none.locator(".main").innerText()).includes("its plan"), "no price was given");
  },
  async "days and grouping are chosen by a press and seen as chosen, and an agent opens to its threads"() {
    const p = await open();
    assert.deepEqual([await chosen(p, "Days"), await chosen(p, "Group by")], [["30 days"], ["Agent"]]);
    await button(p, "7 days").click();
    await sum(p, "$60.40");
    assert.deepEqual(await chosen(p, "Days"), ["7 days"]);
    await button(p, "30 days").click();
    await sum(p, "$217.44");
    for (const [by, first] of [["Project", "shop"], ["Model", "Opus 5.6"], ["Day", "Today"], ["Thread", "Checkout in one step"]]) {
      await button(p, by).click();
      await p.locator(".us-table tbody td:first-child", { hasText: first }).first().waitFor();
      assert.deepEqual([await chosen(p, "Group by"), (await cells(p, ".us-table thead tr"))[0]?.[0]], [[by], by]);
    }
    await button(p, "Agent").click();
    const claude = p.locator(".us-row-btn", { hasText: "claude" });
    await claude.focus();
    await p.keyboard.press("Enter");
    await p.locator(".us-in", { hasText: "Checkout in one step · shop · with 3 helpers" }).waitFor();
    assert.deepEqual([await claude.getAttribute("aria-expanded"), await p.locator(".us-in").count()], ["true", 3]);
    await p.keyboard.press("Enter");
    assert.deepEqual([await claude.getAttribute("aria-expanded"), await p.locator(".us-in").count()], ["false", 0]);
  },
  async "while an answer is on its way no number stands under a name or a time it doesn't belong to"() {
    const p = await open("usage", { set: { usageSlow: "30 project" } });
    await sum(p, "$217.44");
    await button(p, "Project").click();
    await p.waitForTimeout(300);
    const names = (await table(p)).map(([first]) => first);
    assert.ok(!names.includes("Other folders") && !names.includes("unknown"), `agents' numbers under: ${names.join(", ")}`);
    await p.locator(".us-table td", { hasText: "shop" }).first().waitFor();
    await tells(p, { usageSlow: "7 project" });
    await button(p, "7 days").click();
    await p.waitForTimeout(300);
    assert.ok(!(await p.locator(".main").innerText()).includes("$217.44"), "the sum of 30 days under 7 days");
    await button(p, "Today").click();
    await sum(p, "$7.25");
    await p.waitForTimeout(1300);
    assert.deepEqual(await chosen(p, "Days"), ["Today"]);
    assert.match(await p.locator(".us-sum").innerText(), /^\$7\.25/, "a late answer for 7 days took its place");
    // The threads of one agent never stand under another, and no old number beside a failure.
    await button(p, "30 days").click();
    await button(p, "Agent").click();
    const row = (name) => p.locator(".us-row-btn", { hasText: name });
    const under = p.locator(".us-in");
    await row("claude").click();
    await under.first().waitFor();
    await tells(p, { usageSlow: "30 agent thread" });
    await row("codex").click();
    await p.waitForTimeout(300);
    assert.deepEqual([await row("codex").getAttribute("aria-expanded"), await under.count()], ["true", 0], "claude's threads under codex");
    await tells(p, { usageSlow: "" });
    await row("claude").click();
    await under.first().waitFor();
    await tells(p, { usageFails: "30 agent thread" });
    await row("codex").click();
    await under.getByText("The numbers couldn’t be read.").waitFor();
    assert.equal(await under.count(), 1, "only the failure, no thread of claude");
    await tells(p, { usageFails: "7 agent" });
    await button(p, "7 days").click();
    await p.locator(".us-err", { hasText: "The numbers couldn’t be read." }).waitFor();
    assert.ok(!(await p.locator(".main").innerText()).includes("$217.44"), "the sum of 30 days beside a failure for 7");
  },
  async "while the days are counted the page says how far it is, shows only whole days, and 30 days can be chosen once all are there"() {
    const p = await open("usageCounting", { set: { usageCounted: 0 } });
    await p.getByText("Counting, 0 of 30 days").waitFor();
    assert.equal(await p.locator(".us-table, .us-sum").count(), 0, "no number that isn't whole");
    for (const name of ["Today", "7 days", "30 days"]) assert.equal(await button(p, name).isDisabled(), true, name);
    await tells(p, { usageCounted: 12 });
    await p.getByText("Counting, 12 of 30 days").waitFor();
    await sum(p, "$60.40");
    assert.deepEqual([await chosen(p, "Days"), await button(p, "30 days").isDisabled(), await button(p, "Today").isDisabled()], [["7 days"], true, false]);
    await tells(p, { usageCounted: 30 });
    await p.locator(".us-age", { hasText: "updated " }).waitFor();
    assert.deepEqual(await chosen(p, "Days"), ["7 days"], "what is read isn't changed under somebody's eyes");
    await button(p, "30 days").click();
    await sum(p, "$217.44");
    const looks = await calls(p, "usage");
    await p.waitForTimeout(2600);
    assert.equal(await calls(p, "usage"), looks, "counted, it asks no more");
    assert.equal(await calls(p, "usage_ask"), 0);
  },
  async "light, dark and 390 wide: nothing is wider than the window, no words touch or are cut, and all can be read"() {
    // Every fault of every look is said, not only the first.
    const bad = [];
    const views = [...STATES.map((kind) => [kind, "Agent"]), ...["Agent", "Project", "Model", "Day", "Thread"].map((by) => ["usageLong", by])];
    for (const look of LOOKS) for (const [kind, by] of views) {
      const p = await open(kind, look);
      await button(p, by).click();
      await p.locator(".us-table th:first-child", { hasText: by }).waitFor();
      if (by === "Agent" && (kind === "usage" || kind === "usageLong")) { await p.locator(".us-row-btn", { hasText: "claude" }).click(); await p.locator(".us-in").first().waitFor(); }
      await p.waitForTimeout(250);
      const at = `${kind} by ${by}, ${look.colorScheme}, ${look.viewport.width}`;
      const seen = await p.locator(".main").evaluate((main) => {
        const pen = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
        const parts = (color) => { pen.clearRect(0, 0, 1, 1); pen.fillStyle = color; pen.fillRect(0, 0, 1, 1); const [r, g, b, a] = pen.getImageData(0, 0, 1, 1).data; return { rgb: [r, g, b], a: a / 255 }; };
        const over = (top, a, under) => top.map((v, i) => v * a + under[i] * (1 - a));
        const light = (rgb) => { const [r, g, b] = rgb.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
        const ground = (e) => { const { rgb, a } = parts(getComputedStyle(e).backgroundColor); return a === 1 || !e.parentElement ? rgb : over(rgb, a, ground(e.parentElement)); };
        const texts = [];
        const walk = document.createTreeWalker(main, NodeFilter.SHOW_TEXT);
        for (let n = walk.nextNode(); n; n = walk.nextNode()) {
          const e = n.parentElement, range = document.createRange();
          range.selectNodeContents(n);
          if (n.data.trim() && !e.closest(".hidden, .mc-sr, [aria-hidden=true]")) for (const box of range.getClientRects()) if (box.width > 1) texts.push({ e, text: n.data.trim().slice(0, 40), box });
        }
        const wide = texts.filter(({ box }) => box.right > innerWidth + 0.5 || box.left < -0.5).map(({ text }) => text);
        const cut = [...main.querySelectorAll(".us-col *")].filter((e) => !e.closest("svg, .hidden") && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflowX !== "visible").map((e) => e.textContent.trim().slice(0, 40));
        const touch = [];
        for (const row of main.querySelectorAll(".us-lim, .us-table tr, .us-hdr")) {
          // Words of two cells need 4 px between them; within one they only mustn't overlap.
          const its = texts.filter(({ e }) => row.contains(e)).map((t) => ({ ...t, cell: [...row.children].find((c) => c.contains(t.e)) }));
          for (const [i, a] of its.entries()) for (const b of its.slice(i + 1)) {
            const down = Math.min(a.box.bottom, b.box.bottom) - Math.max(a.box.top, b.box.top), across = Math.min(a.box.right, b.box.right) - Math.max(a.box.left, b.box.left);
            if (down > 5 && across > (a.cell === b.cell ? 0.5 : -4)) touch.push(`${a.text} | ${b.text}`);
          }
        }
        const faint = [...new Set(texts.map(({ e }) => e))].filter((e) => !e.closest(":disabled")).map((e) => {
          let { rgb, a } = parts(getComputedStyle(e).color);
          for (let up = e; up; up = up.parentElement) a *= Number(getComputedStyle(up).opacity);
          const under = ground(e);
          const [one, two] = [light(over(rgb, a, under)), light(under)].sort((x, y) => y - x);
          return { text: e.textContent.trim().slice(0, 40), contrast: Math.round(((one + 0.05) / (two + 0.05)) * 10) / 10 };
        }).filter((s) => !(s.contrast >= 4.5));
        const box = main.querySelector(".scroll");
        return { count: texts.length, wide, cut, touch, faint, sideways: Math.max(document.documentElement.scrollWidth - innerWidth, box.scrollWidth - box.clientWidth) };
      });
      assert.ok(seen.count > 30, `${at}: only ${seen.count} texts looked at`);
      const { count, sideways, ...lists } = seen;
      const faults = Object.entries(lists).filter(([, list]) => list.length > 0).map(([what, list]) => `${what} ${JSON.stringify(list.slice(0, 3))}`);
      if (sideways > 0) faults.push(`${sideways} px sideways`);
      if (faults.length > 0) bad.push(`${at}: ${faults.join(", ")}`);
      await p.close();
    }
    assert.equal(bad.join("\n"), "");
  },
};

const only = process.argv[2] ?? "";
let failed = 0;
/** Four at a time. */
async function each(all, act) {
  const left = [...all];
  await Promise.all(Array.from({ length: 4 }, async () => { for (let one = left.shift(); one; one = left.shift()) await act(one); }));
}
if (process.env.SHOTS) {
  await each(LOOKS.flatMap((look) => STATES.map((kind) => ({ kind, look }))), async ({ kind, look }) => {
    const p = await open(kind, { ...look, viewport: { width: look.viewport.width, height: look.viewport.width === 390 ? 1280 : 1120 } });
    await p.locator(".us-table").waitFor();
    await p.waitForTimeout(300);
    await p.screenshot({ path: `${process.env.SHOTS}/${kind}-${process.env.BROWSER ?? "chromium"}-${look.colorScheme}-${look.viewport.width}.png` });
    await p.close();
  });
} else {
  const its = Object.entries(rules).filter(([name]) => name.includes(only));
  assert.ok(its.length > 0, `no rule has "${only}" in its name`);
  await each(its, async ([name, rule]) => {
    const pages = [];
    try { await mine.run(pages, rule); console.log("ok    ", name); } catch (e) {
      failed++;
      console.log("FAILED", name, "\n", e.message.slice(0, 4000));
    }
    await Promise.all(pages.map((p) => p.close().catch(() => {})));
  });
}
await browser.close();
process.exitCode ||= failed ? 1 : 0;
