// The rules of the question card, played in a browser on made-up data. With `npm run dev` running:
// PW=<path of playwright-core> [AT=http://127.0.0.1:5173] [SHOTS=<folder>] node src/cards/check.mjs
import { AsyncLocalStorage } from "node:async_hooks";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const pw = createRequire(import.meta.url)(process.env.PW ?? "playwright-core");
const AT = process.env.AT ?? "http://127.0.0.1:5173";
const browser = await pw[process.env.BROWSER ?? "chromium"].launch();
const STILL = 800;

/** The pages of the rule that is played: closed after it. */
const mine = new AsyncLocalStorage();
async function open(thread, more = {}, and = "") {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, ...more });
  page.setDefaultTimeout(6000);
  mine.getStore()?.push(page);
  page.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
  await page.goto(`${AT}/?sample=cards${and}`);
  await page.locator(".side a", { hasText: thread }).first().click();
  await page.locator(".q").waitFor();
  return page;
}
const send = (p) => p.locator(".q-send button");
const option = (p, name) => p.locator(".q-option", { hasText: name }).first();
const picked = (p) => p.locator(".q-option input:checked").count();
const answers = async (p) => JSON.parse(await p.evaluate(() => JSON.stringify((window.answers ?? []).map(({ question, n, text, ticked }) => ({ to: question.request, n, text, ticked })))));

const rules = {
  async "nothing is picked at first, picking and Enter send nothing, Send sends once"() {
    const p = await open("Export the orders");
    assert.equal(await picked(p), 0);
    await p.waitForTimeout(STILL);
    await send(p).click({ force: true });
    await option(p, "One PDF").click();
    await p.keyboard.press("Enter");
    await p.keyboard.press("ArrowDown");
    await p.keyboard.press("Enter");
    assert.equal(await p.locator(".q-option input:checked").count(), 1);
    assert.deepEqual(await answers(p), []);
    await p.waitForTimeout(STILL);
    await send(p).dblclick();
    await p.locator(".q-sent", { hasText: "Both" }).waitFor();
    assert.deepEqual(await answers(p), [{ to: "r1", n: [3] }]);
    await p.locator(".q").waitFor({ state: "detached" });
    assert.equal(await p.locator(".q-over").count(), 0);
  },
  async "own words go whole, Enter in them is a new line"() {
    const p = await open("Export the orders");
    await p.waitForTimeout(STILL);
    await p.locator(".q-own").fill("One for each year");
    await p.locator(".q-own").press("Enter");
    await p.keyboard.type("and one more");
    assert.deepEqual(await answers(p), []);
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r1", text: "One for each year\nand one more" }]);
  },
  async "several, with words"() {
    const p = await open("Choose the columns");
    await p.waitForTimeout(STILL);
    await option(p, "Order number").click();
    await option(p, "Total").click();
    await option(p, "Date").click();
    await option(p, "Date").click();
    await p.locator(".q-own").fill("Postcode");
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r3", text: "Postcode", ticked: [true, false, false, true, false, false] }]);
  },
  async "the next of several questions comes, unpicked, and takes no press meant for the one before"() {
    const p = await open("Three questions");
    await p.waitForTimeout(STILL);
    await option(p, "Everything").click();
    await send(p).click();
    await p.locator("h2", { hasText: "Where should the button go" }).waitFor();
    assert.equal(await picked(p), 0);
    assert.equal(await p.locator(".q-noted").count(), 0);
    assert.match(await p.locator(".q-step").innerText(), /3 of 3/);
  },
  async "a question that changes clears the choice, says so, and a press right then does nothing"() {
    const p = await open("A question that changes");
    await p.waitForTimeout(STILL);
    await p.locator(".q-own").fill("for the bookkeeper");
    await option(p, "One table").click();
    // a click in the moment the other one comes
    await p.evaluate(() => new Promise((done) => {
      const watch = new MutationObserver(() => {
        if (!document.querySelector(".q h2")?.textContent?.includes("sent back")) return;
        watch.disconnect();
        requestAnimationFrame(() => { document.querySelector(".q-option").click(); done(); });
      });
      watch.observe(document.body, { subtree: true, childList: true, characterData: true });
    }));
    assert.equal(await picked(p), 0);
    await p.locator(".q-noted", { hasText: "new question" }).waitFor();
    assert.equal(await p.locator(".q-own").inputValue(), "for the bookkeeper");
    await p.waitForTimeout(400);
    await option(p, "Yes, marked").click();
    await p.evaluate(() => { document.querySelector(".column").style.paddingTop = "90px"; });
    await send(p).click();
    await p.locator("#q-hint", { hasText: "just moved" }).waitFor();
    assert.deepEqual(await answers(p), []);
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r2", n: [1] }]);
  },
  async "answered somewhere else is said, with the words that were written"() {
    const p = await open("Answered somewhere else");
    await p.locator(".q-own").fill("Ask the bookkeeper");
    await p.locator(".q-over", { hasText: "answered somewhere else" }).waitFor();
    assert.match(await p.locator(".q-over").innerText(), /Ask the bookkeeper/);
    assert.equal(await p.evaluate(() => document.activeElement?.className), "scroll");
    await p.locator(".q-over button").click();
    assert.equal(await p.locator(".q-over").count(), 0);
  },
  async "a yes only after all of a long command, and only a no where not all is known"() {
    let p = await open("A long command");
    await p.waitForTimeout(STILL);
    assert.deepEqual(await p.locator(".q-option input").evaluateAll((all) => all.map((i) => i.disabled)), [true, true, false]);
    await p.locator(".q-command button").click();
    await option(p, "Yes").click();
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r7", n: [1] }]);
    p = await open("Not all of a command");
    assert.deepEqual(await p.locator(".q-option input").evaluateAll((all) => all.map((i) => i.disabled)), [true, true, false]);
    p = await open("Still being drawn");
    assert.equal(await send(p).count(), 0);
    assert.equal(await p.locator(".q-option input:enabled").count(), 0);
  },
  async "hidden characters have signs"() {
    const p = await open("A command with hidden signs");
    assert.deepEqual(await p.locator(".q-command .q-sign").allInnerTexts(), ["U+202E", "U+2066", "U+200B"]);
  },
  async "a question taller than the window has to be scrolled through"() {
    const p = await open("A question taller");
    await p.waitForTimeout(STILL);
    await option(p, "The first half").click();
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator("#q-hint", { hasText: "Scroll through" }).waitFor();
    assert.deepEqual(await answers(p), []);
    for (let i = 0; i < 6; i++) { await p.locator(".scroll").evaluate((b) => b.scrollBy(0, -500)); await p.waitForTimeout(80); }
    await p.locator(".scroll").evaluate((b) => b.scrollTo(0, b.scrollHeight));
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r10", n: [1] }]);
  },
  async "a key held down never sends"() {
    const p = await open("Export the orders");
    await p.waitForTimeout(STILL);
    await option(p, "Both").click();
    await p.waitForTimeout(STILL);
    await p.evaluate(() => document.querySelector(".scroll").focus());
    await p.keyboard.down("Enter");
    await send(p).focus();
    for (let i = 0; i < 5; i++) { await p.keyboard.down("Enter"); await p.waitForTimeout(40); }
    await p.keyboard.up("Enter");
    assert.deepEqual(await answers(p), []);
    await p.keyboard.press("Enter");
    await p.locator(".q-sent").waitFor();
    assert.equal((await answers(p)).length, 1);
  },
  async "an answer surely refused keeps its choice, and an unknown one is never sent again by itself, nor by the next press"() {
    let p = await open("An answer that is refused");
    await p.waitForTimeout(STILL);
    await option(p, "Both").click();
    await send(p).click();
    await p.locator(".q-noted", { hasText: "was not sent" }).waitFor();
    assert.equal(await picked(p), 1);
    p = await open("An answer nobody knows of");
    await p.waitForTimeout(STILL);
    await option(p, "Both").click();
    await send(p).click();
    await p.locator(".q-noted", { hasText: "Nobody knows" }).waitFor();
    assert.equal(await picked(p), 0);
    await p.waitForTimeout(STILL);
    await send(p).click({ force: true });
    await p.waitForTimeout(1500);
    assert.equal((await answers(p)).length, 1);
  },
  async "an agent that asks on after an answer says so, unpicked"() {
    const p = await open("An agent that asks on");
    await p.waitForTimeout(STILL);
    await option(p, "Both").click();
    await send(p).click();
    await p.locator(".q-noted", { hasText: "still asks" }).waitFor({ timeout: 9000 });
    assert.equal(await picked(p), 0);
  },
  async "a choice is kept while another thread is looked at"() {
    const p = await open("Export the orders");
    await p.waitForTimeout(STILL);
    await option(p, "Both").click();
    await p.locator(".side a", { hasText: "Choose the columns" }).click();
    await p.locator("h2", { hasText: "Which columns" }).waitFor();
    assert.equal(await picked(p), 0);
    await p.locator(".side a", { hasText: "Export the orders" }).click();
    await p.locator("h2", { hasText: "Which file" }).waitFor();
    assert.equal(await picked(p), 1);
  },
  async "a plan is not approved here, shown or not"() {
    for (const name of ["A plan to agree to", "A plan that isn’t there"]) {
      const p = await open(name);
      assert.equal(await p.locator(".q-option input:enabled").count(), 0);
      assert.equal(await send(p).count(), 0);
      assert.match(await p.locator(".q-why").innerText(), /own window/);
    }
  },
};

Object.assign(rules, {
  async "a permission that claude draws again, for a moment without its command, keeps its choice and is no new question"() {
    const p = await open("A permission drawn again");
    await p.waitForTimeout(STILL);
    await option(p, "No").click();
    await p.locator(".q-why", { hasText: "can’t be answered here yet" }).waitFor();
    assert.equal(await p.locator(".q-option input").nth(2).isChecked(), true);
    assert.equal(await p.locator(".q-noted, .q-send").count(), 0);
    assert.deepEqual(await answers(p), []);
  },
});

Object.assign(rules, {
  async "after words that were given the card goes without another word"() {
    const p = await open("Export the orders");
    await p.locator(".q-own").fill("For the bookkeeper");
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    await p.locator(".q-sent").waitFor({ state: "detached" });
    await p.waitForTimeout(STILL);
    assert.equal(await p.locator(".q, .q-over").count(), 0);
    assert.equal((await answers(p)).length, 1);
  },
  async "that a question closed is said to one who only looked at it as well, for a while"() {
    const p = await open("Answered somewhere else");
    const line = p.locator(".q-over", { hasText: "This question has closed: it was answered somewhere else, or taken back. Nothing was sent from here." });
    await line.waitFor();
    await line.waitFor({ state: "detached", timeout: 14_000 });
  },
  async "a plan that comes after its question is shown, and can be answered then"() {
    const p = await open("A plan that comes late", {}, "&plans");
    await p.locator(".q-why", { hasText: "own window" }).waitFor();
    assert.equal(await p.locator(".q-option input:enabled, .q-send").count(), 0);
    await p.locator(".q-plan", { hasText: "Add the rows first" }).waitFor();
    await p.waitForTimeout(STILL);
    await option(p, "No").click();
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r22", n: [2] }]);
  },
  async "what may be a plan takes no yes, and can be answered once it is known to be none"() {
    let p = await open("It may be a plan");
    await p.locator(".q-why", { hasText: "answer this in its own terminal" }).waitFor();
    assert.equal(await p.locator(".q-option input:enabled, .q-own:not([readonly]), .q-send").count(), 0);
    await send(p).waitFor();
    assert.equal(await p.locator(".q-noted").count(), 0, "it is no new question");
    await p.waitForTimeout(STILL);
    await option(p, "The till").click();
    await send(p).click();
    await p.locator(".q-sent", { hasText: "The till" }).waitFor();
    assert.deepEqual(await answers(p), [{ to: "r23", n: [1] }]);
    p = await open("A permission that may be a plan");
    await p.locator(".q-why", { hasText: "only say no" }).waitFor();
    assert.deepEqual(await p.locator(".q-option input").evaluateAll((all) => all.map((e) => e.disabled)), [true, true, false]);
  },
  async "all of a plan stands in its card, as it was written, and nothing to the side"() {
    for (const width of [1440, 390]) {
      const p = await open("A plan that hides things", { viewport: { width, height: 844 } }, "&plans");
      const plan = p.locator(".q-plan");
      await plan.waitFor();
      const text = await plan.evaluate((e) => e.textContent);
      for (const part of ["```sh rm -rf ~/shop\n", "[x](javascript:alert(1))", "[the key](../../.ssh/id)", "[the script](https://good.example/evil.sh)", "TidyU+200B up", "|---|---|\n| 1 | wide", `${"x".repeat(400)} --force\n\`\`\``]) assert.ok(text.includes(part), part);
      assert.equal(await plan.evaluate((e) => [e, ...e.querySelectorAll("*")].some((x) => x.scrollWidth > x.clientWidth && x.clientWidth > 0) || e.getBoundingClientRect().right > innerWidth), false, "wider than its box");
    }
  },
  async "where an earlier answer may be there already only the server's words stand, and the choice is gone"() {
    const p = await open("It may have its answer");
    await p.waitForTimeout(STILL);
    await option(p, "Both").click();
    await send(p).click();
    await p.locator(".q-noted").waitFor();
    assert.equal((await p.locator(".q-noted").innerText()).replace(/^◆\s*/, ""), "It may have your answer already. Look in the thread.");
    assert.equal(await picked(p), 0);
    await p.waitForTimeout(STILL);
    await send(p).click({ force: true });
    assert.equal((await answers(p)).length, 1);
  },
  async "the next question doesn't take the focus of someone who left the card"() {
    const p = await open("A question that changes");
    await p.waitForTimeout(STILL);
    await p.locator(".q-option input").first().focus();
    await p.evaluate(() => document.activeElement.blur());
    await p.locator("h2", { hasText: "sent back" }).waitFor();
    assert.notEqual(await p.evaluate(() => document.activeElement?.id), "q-title");
  },
  async "turned on, a plan is approved only beside its own version"() {
    let p = await open("A plan to agree to", {}, "&plans");
    await p.locator(".q-plan", { hasText: "Round the total" }).waitFor();
    await p.waitForTimeout(STILL);
    await option(p, "Yes, and ask").click();
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r11", n: [2] }]);
    for (const name of ["A plan of another version", "A plan that isn’t there"]) {
      p = await open(name, {}, "&plans");
      await p.locator(".q-why", { hasText: "own window" }).waitFor();
      assert.equal(await p.locator(".q-plan, .q-option input:enabled, .q-send").count(), 0);
    }
  },
  async "on a phone all that can be pressed is 44 high"() {
    const narrow = { viewport: { width: 390, height: 844 } };
    for (const name of ["A long command", "Still being drawn", "Export the orders"]) {
      const p = await open(name, narrow);
      const low = await p.locator(".q button, .q summary, .q-option").evaluateAll((all) => all.filter((e) => e.getBoundingClientRect().height < 44).map((e) => e.textContent));
      assert.deepEqual(low, []);
      assert.ok(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth), "nothing to the side");
    }
  },
  async "who answers with the keyboard stays in the card, and goes on in the next question"() {
    const p = await open("Three questions");
    await p.waitForTimeout(STILL);
    await p.locator(".q-option input").first().focus();
    await p.keyboard.press("Space");
    await p.waitForTimeout(STILL);
    await send(p).focus();
    await p.keyboard.press("Enter");
    await p.locator(".q-sent").waitFor();
    assert.equal(await p.evaluate(() => document.activeElement?.closest(".q") !== null), true, "at what was answered");
    await p.locator("h2", { hasText: "Where should the button go" }).waitFor();
    assert.equal(await p.evaluate(() => document.activeElement?.id), "q-title");
  },
  async "a question that lacks half of itself is drawn, and takes no answer"() {
    const p = await open("Half a question");
    assert.match(await p.locator(".q").innerText(), /Which one\?/);
    assert.equal(await p.locator(".q input:enabled, .q-send").count(), 0);
  },
  async "the agent is late: a key held on, and more presses, reach neither this question again nor the next"() {
    const p = await open("An agent that is late");
    await p.waitForTimeout(STILL);
    await option(p, "Both").click();
    await send(p).focus();
    await p.keyboard.down("Enter");
    let next = false;
    for (let i = 0; i < 60; i++) {
      await p.keyboard.down("Enter"); // held
      if (i % 6 === 5) { await p.keyboard.up("Enter"); await send(p).click({ force: true, timeout: 500 }).catch(() => {}); }
      await p.waitForTimeout(50);
      next ||= await p.locator("h2", { hasText: "sent back" }).isVisible();
    }
    await p.keyboard.up("Enter");
    assert.ok(next, "the next question came meanwhile");
    assert.equal(await picked(p), 0);
    assert.deepEqual(await answers(p), [{ to: "r1", n: [3] }]);
  },
  async "where nobody knows whether the words arrived they stay, and nothing says to try again"() {
    const p = await open("An answer that may be there");
    await p.waitForTimeout(STILL);
    await p.locator(".q-own").fill("For the bookkeeper");
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator(".q-noted", { hasText: /may have arrived.*Look in the thread/ }).waitFor();
    assert.equal(await p.locator(".q-own").inputValue(), "For the bookkeeper");
    assert.equal(await picked(p), 0);
    await p.waitForTimeout(STILL);
    for (let i = 0; i < 2; i++) await send(p).click({ force: true });
    assert.equal((await answers(p)).length, 1);
    assert.equal(await send(p).innerText(), "Send answer");
  },
  async "a dialog over the card is not looked through, and a press right after it does nothing"() {
    const p = await open("Export the orders");
    await p.waitForTimeout(STILL);
    await option(p, "Both").click();
    await p.waitForTimeout(STILL);
    await p.evaluate(() => { const d = document.body.appendChild(document.createElement("dialog")); d.textContent = "over"; d.showModal(); });
    await p.setViewportSize({ width: 1400, height: 880 });
    await p.waitForTimeout(100);
    await p.evaluate(() => document.querySelector("dialog").close());
    await p.waitForTimeout(60);
    await send(p).click();
    await p.locator("#q-hint", { hasText: "just moved" }).waitFor();
    assert.deepEqual(await answers(p), []);
  },
  async "an answered question stays answered as its thread gets its name"() {
    const p = await open("A thread that gets its name");
    await p.waitForTimeout(STILL);
    await option(p, "Both").click();
    await send(p).click();
    await p.waitForURL(/ask-named/);
    await p.locator(".q-sent", { hasText: "Both" }).waitFor();
    assert.equal(await send(p).count(), 0);
    await p.locator(".q").waitFor({ state: "detached" });
    assert.equal(await p.locator(".q-over").count(), 0);
  },
  async "what was asked and planned before stands there, and a long plan opens for the keyboard too"() {
    const p = await open("What was asked before");
    const cards = p.locator(".t-card");
    assert.match(await cards.nth(0).innerText(), /Question 1 of 2[^]*One table with every order$/);
    assert.match(await cards.nth(1).innerText(), /Date\s+Tax\s+And the postcode\s*In your own words/);
    assert.match(await cards.nth(2).innerText(), /no answer yet[^]*Next to the search/);
    assert.match(await cards.nth(3).innerText(), /plan · approved/);
    const plan = cards.nth(3).locator("button");
    assert.equal(await plan.getAttribute("aria-expanded"), "false");
    await cards.nth(3).locator("a").last().focus();
    assert.equal(await plan.getAttribute("aria-expanded"), "true");
  },
});

const only = process.argv[2] ?? "";
let failed = 0;
/** Four at a time. */
async function each(all, act) {
  const left = [...all];
  await Promise.all(Array.from({ length: 4 }, async () => { for (let one = left.shift(); one; one = left.shift()) await act(one); }));
}
if (!process.env.SHOTS) await each(Object.entries(rules).filter(([name]) => name.includes(only)), async ([name, rule]) => {
  const pages = [];
  try { await mine.run(pages, rule); console.log("ok    ", name); } catch (e) {
    failed++;
    const said = await Promise.all(pages.map((p) => p.locator(".q").innerText({ timeout: 1000 }).catch(() => "no card")));
    console.log("FAILED", name, "\n", e.message.slice(0, 600), "\nThe card says:", said.join("\n--\n").slice(-600));
  }
  await Promise.all(pages.map((p) => p.close()));
});
else {
  const all = ["Export the orders", "Choose the columns", "Three questions", "Add up the basket", "A long command", "Not all of a command", "A command with hidden", "Still being drawn", "A plan to agree", "What was asked before"];
  const shots = ["dark", "light"].flatMap((colorScheme) => [1440, 390].flatMap((width) => all.map((name, i) => ({ colorScheme, width, name, i }))));
  await each(shots, async ({ colorScheme, width, name, i }) => {
    const p = await open(name, { colorScheme, viewport: { width, height: width === 390 ? 844 : 900 } });
    await p.waitForTimeout(400);
    if (i < 3) await p.locator(".q-option").nth(1).click();
    await p.waitForTimeout(100);
    await p.screenshot({ path: `${process.env.SHOTS}/${name.replaceAll(" ", "-")}-${colorScheme}-${width}.png` });
    await p.close();
  });
}
await browser.close();
process.exitCode ||= failed ? 1 : 0;
