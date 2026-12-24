// The rules of the question card, played in a browser on made-up data. With `npm run dev` running:
// PW=<path of playwright-core> [AT=http://127.0.0.1:5173] [SHOTS=<folder>] node src/cards/check.mjs
import { AsyncLocalStorage } from "node:async_hooks";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { inChat } from "../chat.mjs";

const pw = createRequire(import.meta.url)(process.env.PW ?? "playwright-core");
const AT = process.env.AT ?? "http://127.0.0.1:5173";
const browser = inChat(await pw[process.env.BROWSER ?? "chromium"].launch());
const STILL = 800;

/** The pages of the rule that is played: closed after it. */
const mine = new AsyncLocalStorage();
/** `clock`: the page's time can be made to stand still, by `p.clock`. "still": it does from before the thread is opened, and only `p.clock.runFor` moves it. */
async function open(thread, { clock, ...more } = {}, and = "") {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, ...more });
  page.setDefaultTimeout(6000);
  mine.getStore()?.push(page);
  page.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
  if (clock) await page.clock.install();
  await page.goto(`${AT}/?sample=cards${and}`);
  // The folders without a thread come a moment later and move the rows: a press across that is lost.
  await page.locator(".side h3", { hasText: "garden" }).waitFor();
  if (clock === "still") await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 10_000);
  await page.locator(".side a", { hasText: thread }).first().click();
  if (clock === "still") await page.clock.runFor(STILL);
  // (the start page has a card of its own, so the thread's is waited for only once that page is gone)
  await page.locator(".main .gl-scroll").waitFor({ state: "detached" });
  await page.locator(".q").waitFor();
  return page;
}
/** The inbox itself, `at` one of its questions. */
async function inbox(at = "", more = {}) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, ...more });
  page.setDefaultTimeout(6000);
  mine.getStore()?.push(page);
  page.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
  await page.goto(`${AT}/inbox${at}?sample=cards`);
  return page;
}
/** A plan that waits, its agent at rest. */
async function rests(thread, more = {}) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, ...more });
  page.setDefaultTimeout(6000);
  mine.getStore()?.push(page);
  page.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
  await page.goto(`${AT}/t/${thread}?sample=planRests`);
  await page.locator("[data-line]").first().waitFor();
  return page;
}
const pressed = async (p) => JSON.parse(await p.evaluate(() => JSON.stringify(window.answers ?? [])));
const send = (p) => p.locator(".q-send button");
const option = (p, name) => p.locator(".q-option", { hasText: name }).first();
const picked = (p) => p.locator(".q-option input:checked").count();
const answers = async (p) => JSON.parse(await p.evaluate(() => JSON.stringify((window.answers ?? []).map(({ question, n, text, ticked }) => ({ to: question.request, n, text, ticked })))));

/** The start page with its own card: the one that has waited longest. `still`: time stands, and only `p.clock.runFor` moves it. */
async function home() {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  page.setDefaultTimeout(6000);
  mine.getStore()?.push(page);
  page.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
  await page.clock.install();
  await page.goto(`${AT}/?sample=cards`);
  await page.locator(".side h3", { hasText: "garden" }).waitFor();
  await page.locator(".gl-scroll .q-option input").first().waitFor();
  await page.clock.runFor(STILL);
  const item = page.locator(".gl-scroll .in-item:has(.q)");
  return { page, item, turn: () => item.locator("a").first().click() };
}

/** A thread's card, picked and long still, in a window so low that 20 px less makes the conversation glide. */
async function picked_low() {
  const p = await open("Export the orders", { viewport: { width: 1440, height: 520 } });
  await p.waitForTimeout(STILL);
  await option(p, "Both").click();
  await p.waitForTimeout(1500);
  return p;
}
const lower = (p) => p.setViewportSize({ width: 1440, height: 500 });

const rules = {
  async "while a reply streams under a card each glide is waited for once"() {
    const p = await picked_low();
    const got = await p.evaluate(async () => {
      // (counted: what hangs on the end of each glide)
      const finished = Object.getOwnPropertyDescriptor(Animation.prototype, "finished").get;
      const hung = new Map();
      let most = 0;
      Object.defineProperty(Animation.prototype, "finished", { get() {
        const promise = finished.call(this);
        return { then: (...args) => { const n = (hung.get(this) ?? 0) + 1; hung.set(this, n); most = Math.max(most, n); return promise.then(...args); } };
      } });
      const column = document.querySelector(".column");
      // a line more at each step, as a reply comes in: each one cuts the glide short and begins another
      for (let step = 0; step < 1000 && most < 4; step++) {
        const line = column.appendChild(document.createElement("div"));
        line.style.height = "4px";
        await new Promise((r) => requestAnimationFrame(() => setTimeout(r)));
      }
      return { most, glides: hung.size };
    });
    assert.equal(got.most, 1, `${got.most} hang on one glide`);
    assert.ok(got.glides > 500, `only ${got.glides} glides`);
  },
  async "a press while Send still glides never counts"() {
    const p = await picked_low();
    // (every glide takes a minute and more, so only the glide itself can hold the press back)
    await p.evaluate(() => {
      const animate = Element.prototype.animate;
      Element.prototype.animate = function (...args) { const a = animate.apply(this, args); if (this.matches(".column")) a.playbackRate = 0.002; return a; };
    });
    await lower(p);
    await p.waitForTimeout(1500);
    assert.equal(await p.evaluate(() => document.querySelector(".column").getAnimations().length), 1, "it glides");
    await send(p).dispatchEvent("click");
    await p.waitForTimeout(100);
    assert.equal((await pressed(p)).length, 0, "it counted while it glided");
    // where it stands only now, the wait begins only now
    await p.evaluate(() => document.querySelector(".column").getAnimations().forEach((a) => a.finish()));
    await p.waitForTimeout(300);
    await send(p).dispatchEvent("click");
    await p.waitForTimeout(100);
    assert.equal((await pressed(p)).length, 0, "it counted 0.3 s after it stood");
    await p.waitForTimeout(STILL);
    await send(p).dispatchEvent("click");
    await p.locator(".q-sending, .q-sent").first().waitFor();
    assert.equal((await pressed(p)).length, 1);
  },
  async "after a glide Send counts 0.7 s from where it stands, and the wait does not begin a second time"() {
    const p = await picked_low();
    // (timed in the page, with no press while it glides: a press is a look of its own)
    const counted = p.evaluate(async () => {
      const column = document.querySelector(".column");
      const frame = () => new Promise((r) => requestAnimationFrame(r));
      const wait = (ms) => new Promise((r) => setTimeout(r, ms));
      for (const end = performance.now() + 3000; !column.getAnimations().length;) { if (performance.now() > end) return "no glide"; await frame(); }
      while (column.getAnimations().length) await frame();
      const stood = performance.now();
      const press = async () => { document.querySelector(".q-send button").click(); await wait(60); return (window.answers ?? []).length; };
      await wait(600 - (performance.now() - stood));
      const early = await press();
      await wait(900 - (performance.now() - stood));
      return `${early} at 0.6 s, ${await press()} at 0.9 s`;
    });
    await lower(p);
    assert.equal(await counted, "0 at 0.6 s, 1 at 0.9 s");
  },
  async "a press meant for one card does nothing in the card that just took its place: no choice in its first moment, no send in the next"() {
    // Time stands. A new card takes no press at all for 0.3 s (Question.tsx), and no send until its button stood 0.7 s (seen.ts).
    const stands = async (p) => p.clock.pauseAt(await p.evaluate(() => Date.now()) + 1000);
    // (handed to the element itself: nothing but the card's own guards stands between)
    const early = async (p, card) => {
      const send = card.locator(".q-send button");
      const sent = (await pressed(p)).length;
      const chosen = () => card.locator(".q-option input").evaluateAll((all) => all.map((i) => Number(i.checked)).join(""));
      const before = await chosen();
      await card.locator(".q-option input").nth(before.startsWith("1") ? 1 : 0).dispatchEvent("click");
      assert.equal(await chosen(), before, "a choice in its first moment");
      await p.clock.runFor(400);
      await card.locator(".q-option input").nth(1).dispatchEvent("click");
      await p.clock.runFor(20);
      await send.dispatchEvent("click");
      await p.clock.runFor(100);
      assert.equal(await card.locator(".q-sending, .q-sent").count(), 0, "a send before the button stood");
      assert.equal((await pressed(p)).length, sent);
      // and after it, it sends: in view first, as a press that has to scroll finds the button just moved
      await send.scrollIntoViewIfNeeded();
      await p.clock.runFor(STILL);
      await p.clock.runFor(STILL);
      await send.dispatchEvent("click");
      await p.clock.runFor(3000);
      assert.equal((await pressed(p)).length, sent + 1, "and after it, it sends");
    };
    // the thread's card in place of the start page's
    let { page: p, item, turn } = await home();
    await stands(p);
    await turn();
    await p.clock.runFor(50);
    await p.locator(".main .q-option input").first().waitFor();
    await early(p, p.locator(".main .q"));
    await p.close();
    // the next card in the same place on the start page, once the first was answered
    ({ page: p, item } = await home());
    await item.locator(".q-option input").nth(1).check();
    await item.locator(".q-send button").click();
    await stands(p);
    for (let i = 0; i < 200 && await item.locator(".q-option input:enabled").count() === 0; i++) await p.clock.runFor(50);
    await early(p, item);
    await p.close();
  },
  async "Send n comments is pale until a press would count, and says no refusal"() {
    const p = await open("A plan to agree to", { clock: "still" });
    await p.locator("[data-line]", { hasText: "Round the total" }).click();
    await p.clock.runFor(100);
    await p.getByRole("textbox", { name: "Your comment on this line" }).fill("Up");
    await p.keyboard.press("Enter");
    await p.clock.runFor(100);
    const send = p.getByRole("button", { name: "Send 1 comment" });
    assert.equal(await send.getAttribute("aria-disabled"), "true", "pale at once");
    await send.dispatchEvent("click");
    await p.clock.runFor(100);
    assert.equal(await p.getByText("had just moved").count(), 0, "and no line about it");
    assert.equal((await pressed(p)).length, 0);
    for (let i = 0; i < 60 && await send.getAttribute("aria-disabled") !== "false"; i++) await p.clock.runFor(100);
    await send.dispatchEvent("click");
    await p.clock.runFor(1000);
    assert.equal((await pressed(p)).length, 1, "once it isn't pale, one press sends");
  },
  async "half an answer in the start page's card is there in the thread, and nothing was sent"() {
    for (const write of [false, true]) {
      const { page: p, item, turn } = await home();
      if (write) await item.locator(".q-own").fill("Ask the bookkeeper");
      else await item.locator(".q-option input").nth(1).check();
      await turn();
      await p.clock.runFor(STILL);
      await p.locator(".main .gl-scroll").waitFor({ state: "detached" });
      await p.locator(".main .q-option input").first().waitFor();
      if (write) assert.equal(await p.locator(".main .q-own").inputValue(), "Ask the bookkeeper");
      else assert.equal(await p.locator(".main .q-option input").nth(1).isChecked(), true);
      assert.deepEqual(await pressed(p), []);
      await p.close();
    }
  },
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
  async "unsent words stay visible through a permission"() {
    const p = await open("A permission after a question", { clock: "still" });
    await p.locator(".q-own").fill("keep blue");
    await p.clock.runFor(3500);
    await p.locator(".q-command", { hasText: "make water" }).waitFor();
    assert.equal(await picked(p), 0);
    assert.match(await p.locator(".q").innerText(), /keep blue/);
    await option(p, "No").click();
    await send(p).click();
    await p.clock.runFor(800);
    assert.deepEqual(await answers(p), [{ to: "r31", n: [3] }]);
    assert.match(await p.locator(".q").innerText(), /keep blue/);
    await p.clock.runFor(12_000);
    const over = p.locator(".q-over", { hasText: "keep blue" });
    await over.getByRole("button", { name: "Discard draft" }).click();
    assert.equal(await p.locator(".q-kept").count(), 0);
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
    assert.equal(await p.evaluate(() => document.activeElement?.matches(".q-command pre")), true, "the keyboard goes on at what it opened");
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
  async "a question that stays without its id says where to answer it, with the way there, and takes nothing"() {
    const p = await open("Still being drawn");
    await p.locator(".q-why", { hasText: "can’t be answered here yet" }).waitFor();
    const way = p.locator(".q-why details p", { hasText: "Answer in Terminal" });
    assert.equal(await way.isVisible(), false);
    await p.locator(".q-why", { hasText: "Answer this one in claude’s own terminal." }).waitFor({ timeout: 8000 });
    await way.waitFor();
    assert.equal(await p.locator(".q-option input:enabled, .q-own:not([readonly]), .q-send").count(), 0);
    assert.deepEqual(await answers(p), []);
  },
  async "its id comes after the card sent the person to the terminal: it opens, and is answered here"() {
    const p = await open("Its id comes after all");
    await p.locator(".q-why", { hasText: "Answer this one in claude’s own terminal." }).waitFor({ timeout: 8000 });
    await send(p).waitFor();
    assert.equal(await p.locator(".q-noted, .q-why").count(), 0);
    await p.waitForTimeout(STILL);
    await option(p, "No").click();
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r41", n: [3] }]);
  },
  async "one that is held and has no id says that one like it was answered"() {
    const p = await open("Held and without an id");
    await p.locator(".q-why", { hasText: "One like this was answered already" }).waitFor();
    assert.equal(await p.locator(".q-option input:enabled, .q-send").count(), 0);
  },
  async "what stands in a shut choice can be read, in light and dark: the person answers by it elsewhere"() {
    for (const colorScheme of ["light", "dark"]) for (const name of ["Still being drawn", "Not all of a command"]) {
      const p = await open(name, { colorScheme });
      await p.waitForTimeout(400);
      const seen = await p.locator(".q-shut").evaluateAll((rows) => rows.flatMap((row) => {
        const parts = (color) => { const [r, g, b, a = 1] = color.match(/[\d.]+/g).map(Number); return { rgb: [r, g, b], a }; };
        const light = (rgb) => { const [r, g, b] = rgb.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
        const under = parts(getComputedStyle(document.body).backgroundColor).rgb;
        return [...row.querySelectorAll(".q-num, .q-label, .q-note")].filter((e) => e.innerText.trim()).map((e) => {
          let { rgb, a } = parts(getComputedStyle(e).color);
          for (let up = e; up; up = up.parentElement) a *= Number(getComputedStyle(up).opacity);
          const [one, two] = [light(rgb.map((v, i) => v * a + under[i] * (1 - a))), light(under)].sort((x, y) => y - x);
          return { text: e.innerText, contrast: Math.round((one + 0.05) / (two + 0.05) * 10) / 10 };
        });
      }));
      assert.ok(seen.length > 1, name);
      assert.deepEqual(seen.filter((s) => !(s.contrast >= 4.5)), [], `${name}, ${colorScheme}`);
    }
  },
  async "read to its end and the wheel turned on, a long question stays in its window, and is sent at the first press"() {
    for (const viewport of [{ width: 1280, height: 700 }, { width: 390, height: 700 }]) {
      const p = await open("A question taller", { viewport });
      await p.locator(".log .scroll").hover();
      await p.locator(".log .scroll").evaluate((e) => { e.scrollTop = 0; }); // (it opens at its end)
      await p.waitForTimeout(100);
      for (let i = 0; i < 30; i++) { await p.mouse.wheel(0, 200); await p.waitForTimeout(20); }
      assert.deepEqual(await p.evaluate(() => [document.documentElement.scrollHeight - innerHeight, scrollY]), [0, 0], `${viewport.width} wide`);
      await p.locator(".q-option input:enabled").first().check({ force: true });
      await p.waitForTimeout(STILL);
      for (let i = 0; i < 4; i++) await p.mouse.wheel(0, 200);
      await p.waitForTimeout(STILL);
      await send(p).click();
      await p.locator(".q-sent").waitFor();
      assert.equal((await answers(p)).length, 1);
    }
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
};

Object.assign(rules, {
  async "a permission that claude draws again, for a moment without its command, keeps its choice and is no new question"() {
    const p = await open("A permission drawn again");
    // Each frame, all read at once: the moment without its command ends by itself.
    await p.evaluate(() => {
      window.frames = [];
      const look = () => {
        const count = (what) => document.querySelectorAll(what).length;
        const command = document.querySelector(".q-command")?.textContent.includes("make water") ?? false;
        window.frames.push({ command, card: count(".q"), send: count(".q-send"), open: count(".q-option input:enabled"), noted: count(".q-noted"), why: document.querySelector(".q-why")?.textContent.includes("can’t be answered here yet") ?? false, no: document.querySelectorAll(".q-option input")[2]?.checked, answers: (window.answers ?? []).length });
        requestAnimationFrame(look);
      };
      requestAnimationFrame(look);
    });
    await p.waitForTimeout(STILL);
    await option(p, "No").click();
    // (gone, and there again)
    await p.waitForFunction(() => { const gone = window.frames.findIndex((f) => !f.command); return gone >= 0 && window.frames.slice(gone).some((f) => f.command && f.send === 1); });
    const seen = await p.evaluate(() => window.frames);
    const bare = seen.filter((f) => !f.command);
    assert.ok(bare.length > 0, "the moment without its command was seen");
    assert.deepEqual(bare.filter((f) => f.card !== 1 || f.send !== 0 || f.open !== 0 || !f.no || !f.why), [], `of ${bare.length} frames without its command`);
    assert.deepEqual(seen.filter((f) => f.noted > 0 || f.answers > 0), []);
    assert.equal(await p.evaluate(() => document.activeElement?.matches(".q-option input:checked")), true, "the keyboard is where it was");
  },
});

Object.assign(rules, {
  async "where it is known that a question was answered in the terminal, or somewhere else, the card says so, but not while it still stands"() {
    for (const [name, says] of [["Answered in the terminal", "This was answered in the terminal. Nothing was sent from here."], ["Answered on a phone", "This was answered somewhere else, such as another window or a phone. Nothing was sent from here."]]) {
      // The answer comes 2.5 s after the thread is opened, which was before the click on a busy computer. So time stands still, and both are played.
      for (const clicks of [true, false]) {
        const p = await open(name, { clock: "still" });
        if (clicks) {
          await option(p, "No").click();
          assert.equal(await picked(p), 1, "it can be answered still");
          assert.equal(await send(p).getAttribute("aria-disabled"), "false");
        }
        assert.equal(await p.locator(".q-over, .q-noted").count(), 0);
        await p.clock.runFor(3000);
        await p.locator(".q-over", { hasText: says }).waitFor();
        assert.equal(await p.locator(".q").count(), 0);
      }
    }
  },
});

Object.assign(rules, {
  async "a tall edit gets no yes before it is let out, though its change stands there"() {
    for (const name of ["A tall edit shown whole", "A longer edit"]) {
      const p = await open(name);
      await p.locator(".q-change").waitFor();
      await p.locator(".q-why", { hasText: "To this edit you can only say no here." }).waitFor();
      assert.deepEqual(await p.locator(".q-option input").evaluateAll((all) => all.map((e) => e.disabled)), [true, true, false]);
    }
  },
  async "a tall edit gets a yes for this once with all of its change beside it, and none while it is folded or not scrolled through"() {
    const shut = (p) => p.locator(".q-option input").evaluateAll((all) => all.map((e) => e.disabled));
    let p = await open("A tall edit shown whole", { viewport: { width: 390, height: 844 } }, "&tall");
    const all = await p.locator(".q-change").innerText();
    for (const part of ["src/tillU+200B.ts", "In every place", "Takes out", "const U+2066total = 0;", "Puts in", "const total = 1;U+202E", "x".repeat(300), "ends with a new line"]) assert.ok(all.replace(/\n(?=U\+)/g, "").includes(part), part);
    assert.doesNotMatch(all, /[\u200b\u2066\u202e]/, "a sign that can't be seen is shown as one, in the path, the old and the new");
    assert.equal(await p.locator(".q-change pre").evaluateAll((all) => all.some((e) => e.scrollWidth > e.clientWidth)), false);
    assert.deepEqual(await shut(p), [false, true, false]);
    await p.locator(".q-why", { hasText: "allow this one edit" }).waitFor();
    p = await open("An edit of blanks only", {}, "&tall");
    await p.locator(".q-only", { hasText: "Only spaces, tabs or line ends change. That can still change what it does." }).waitFor();
    assert.deepEqual(await p.locator(".q-change pre").evaluateAll((all) => all.map((e) => e.textContent)), ["→\tadd();\nrun \\", "    add();\nrun \\·"]);
    p = await open("A longer edit", {}, "&tall");
    assert.deepEqual(await shut(p), [true, true, false]);
    await p.waitForTimeout(400);
    await p.locator(".q-change button", { hasText: "Show the whole change" }).click();
    assert.deepEqual(await shut(p), [false, true, false]);
    assert.equal(await p.evaluate(() => document.activeElement?.matches(".q-change pre")), true, "the keyboard goes on at what it opened");
    await p.waitForTimeout(400);
    await option(p, "Yes").locator("input").evaluate((e) => e.click());
    await send(p).evaluate((e) => e.click());
    await p.waitForTimeout(STILL);
    assert.deepEqual(await answers(p), [], "not all of it was in view");
    await p.locator(".scroll").evaluate(async (e) => { const rest = () => new Promise((done) => setTimeout(done, 100)); e.scrollTop = 0; for (await rest(); e.scrollTop + e.clientHeight < e.scrollHeight - 1; await rest()) e.scrollTop += 300; });
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r36", n: [1] }]);
    p = await open("A file written anew", {}, "&tall");
    assert.match(await p.locator(".q-change").innerText(), /Writes the whole file anew[^]*Nothing/);
  },
  async "a question that is held says why nothing can be sent before anyone presses, and opens as it is let go"() {
    const p = await open("A permission that is held");
    await p.locator(".q-why", { hasText: "One like this was answered already" }).waitFor();
    assert.equal(await p.locator(".q-option input:enabled, .q-send").count(), 0);
    await send(p).waitFor();
    assert.equal(await p.locator(".q-noted, .q-why").count(), 0);
    await p.waitForTimeout(STILL);
    await option(p, "No").click();
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r38", n: [3] }]);
  },
});

Object.assign(rules, {
  async "an edit whose change only comes or goes is the same question: a no stays, and an answer stays given"() {
    let p = await open("An edit whose change comes late", {}, "&tall");
    await p.waitForTimeout(STILL);
    await option(p, "No").click();
    await p.locator(".q-change").waitFor();
    assert.equal(await p.locator(".q-noted").count(), 0);
    assert.equal(await p.evaluate(() => document.activeElement?.matches(".q-option input:checked")), true, "the keyboard is where it was");
    p = await open("A change that goes before the answer", {}, "&tall");
    await p.waitForTimeout(STILL);
    await option(p, "Yes").click();
    assert.equal(await picked(p), 1);
    await p.locator(".q-noted", { hasText: "your choice was taken back" }).waitFor();
    assert.equal(await picked(p), 0);
    assert.equal(await p.evaluate(() => document.activeElement?.id), "q-title", "the keyboard is in the card");
    await p.waitForTimeout(STILL);
    await option(p, "No").click();
    assert.equal(await picked(p), 1);
    assert.equal(await p.locator(".q-noted").count(), 0);
    p = await open("An edit whose change goes", {}, "&tall");
    await p.waitForTimeout(STILL);
    await option(p, "Yes").click();
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    await p.locator(".q-change").waitFor({ state: "detached" });
    await p.waitForTimeout(500);
    assert.match(await p.locator(".q-sent").innerText(), /You answered/);
    assert.equal(await p.locator(".q-noted").count(), 0);
    assert.deepEqual(await answers(p), [{ to: "r39", n: [1] }]);
  },
});

/** Notes each move of the card from here on: whether it opens or folds. */
const watch = (p) => p.evaluate(() => {
  window.moves = [];
  const { animate } = Element.prototype;
  Element.prototype.animate = function (frames, how) {
    if (this.closest(".q")) window.moves.push(frames[0].clipPath ? "opens" : `folds ${parseFloat(frames[0].transform.slice(11)) > 0 ? "up" : "wrongly"}`);
    return animate.call(this, frames, how);
  };
});
const moves = (p) => p.evaluate(() => window.moves);
/** To another thread, until its own card stands there. */
const go = async (p, name) => {
  await p.evaluate(() => document.querySelector(".q").setAttribute("data-before", ""));
  await p.locator(".side a", { hasText: name }).first().click();
  await p.locator(".q:not([data-before])").waitFor();
};

Object.assign(rules, {
  async "a question opens once, evenly, and takes a press after its first moment; the keyboard is where it was"() {
    const p = await open("Export the orders");
    await watch(p);
    await go(p, "A question that changes");
    assert.deepEqual(await moves(p), ["opens"]);
    await p.locator(".q-option input").first().focus();
    // the next one, looked at halfway, and pressed once its first moment is over
    const half = await p.evaluate(() => new Promise((done) => {
      const look = () => {
        const [m] = document.querySelector(".q").getAnimations();
        if (!document.querySelector(".q h2").textContent.includes("sent back") || !m) return requestAnimationFrame(look);
        m.pause();
        m.currentTime = 40;
        const clip = getComputedStyle(document.querySelector(".q")).clipPath;
        m.play();
        done({ clip, focus: document.activeElement.id });
      };
      look();
    }));
    assert.equal(half.focus, "q-title");
    const shut = Number(/^inset\(0px 0px ([\d.]+)%\)$/.exec(half.clip)?.[1]);
    assert.ok(shut > 0 && shut < 100, half.clip);
    await p.waitForTimeout(320);
    await option(p, "Yes, marked").click();
    assert.equal(await picked(p), 1);
    assert.deepEqual(await moves(p), ["opens", "opens"]);
  },
  async "a question that is the same still doesn't open again: known to be no plan, late, whole, drawn again, gone for a moment, or refused"() {
    const p = await open("Export the orders");
    await watch(p);
    for (const name of ["It may be a plan", "A permission that comes late", "An edit taller than its window", "A permission drawn again", "A permission that blinks"]) {
      await go(p, name);
      await p.waitForTimeout(2900);
    }
    assert.deepEqual(await moves(p), Array(5).fill("opens"));
    await go(p, "An answer that may be there");
    await p.waitForTimeout(STILL);
    await option(p, "Both").click();
    await send(p).click();
    await p.locator(".q-noted").waitFor();
    assert.deepEqual(await moves(p), Array(6).fill("opens"));
  },
  async "an answer folds from its row, and nothing moves with reduced motion"() {
    for (const reducedMotion of ["no-preference", "reduce"]) {
      const p = await open("Choose the columns", { reducedMotion });
      await watch(p);
      await go(p, "Export the orders");
      await p.waitForTimeout(STILL);
      await option(p, "Both").click();
      await send(p).click();
      await p.locator(".q-sent").waitFor();
      assert.deepEqual(await moves(p), reducedMotion === "reduce" ? [] : ["opens", "folds up"]);
      if (reducedMotion === "reduce") assert.equal(await p.evaluate(() => document.querySelector(".q").getAnimations({ subtree: true }).length), 0);
    }
  },
  async "an edit that isn't whole on the screen takes only a no, which stays picked as its window grows"() {
    const p = await open("An edit taller than its window");
    await p.locator(".q-why", { hasText: "mallee can’t show all of this request here, so you can only say no. To allow it, open this thread in mallee in the terminal." }).waitFor();
    const shut = () => p.locator(".q-option input").evaluateAll((all) => all.map((e) => e.disabled));
    assert.deepEqual(await shut(), [true, true, false]);
    await p.waitForTimeout(STILL);
    await option(p, "No").click();
    await p.locator(".q-why").waitFor({ state: "detached" });
    assert.deepEqual(await shut(), [false, false, false]);
    assert.equal(await p.locator(".q-noted").count(), 0, "it is no new question");
    assert.equal(await p.locator(".q-option input").nth(2).isChecked(), true);
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r30", n: [3] }]);
  },
  async "a permission right after another one is read out, with its command, also where both are the same"() {
    const test = "claude wants to run a command: npm test";
    for (const [thread, before, heard] of [
      ["Two permissions in a row", test, ["", "This is a new question. claude wants to run a command: npm publish"]],
      ["The same permission twice", test, ["", test]],
      // no new question: only that it can be answered
      ["A permission that comes late", `${test} (It can’t be answered here yet.)`, [test]],
    ]) {
      const p = await open(thread);
      await p.waitForFunction((text) => document.querySelector(".column p.hidden[role=status]")?.textContent === text, before);
      // what comes into the line from here on, as a screen reader is told of it
      await p.locator(".column p.hidden[role=status]").evaluate((e) => {
        window.heard = [];
        // (an empty line is drawn empty again now and then: nothing is heard of that)
        new MutationObserver(() => { if (e.textContent !== "" || window.heard.at(-1) !== "") window.heard.push(e.textContent); }).observe(e, { subtree: true, childList: true, characterData: true });
      });
      await p.waitForFunction((n) => window.heard.length >= n, heard.length);
      await p.waitForTimeout(300);
      assert.deepEqual(await p.evaluate(() => window.heard), heard);
    }
  },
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
    const p = await open("A plan that comes late");
    await p.locator(".q-why", { hasText: "own terminal" }).waitFor();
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
    await p.locator(".q-why", { hasText: "If it stays so, open this thread in mallee in the terminal." }).waitFor();
    assert.equal(await p.locator(".q-option input:enabled, .q-own:not([readonly]), .q-send").count(), 0);
    await p.locator("p.hidden[role=status]", { hasText: "claude asks: Which one first? (It can’t be answered here yet.)" }).waitFor({ state: "attached" });
    await send(p).waitFor();
    await p.locator("p.hidden[role=status]", { hasText: /^claude asks: Which one first\?$/ }).waitFor({ state: "attached" });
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
      const p = await open("A plan that hides things", { viewport: { width, height: 844 } });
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
  async "that it isn't taken yet is said only while the question stands, then who answered, where that is known"() {
    for (const [name, says] of [["Too late after the terminal", "This was answered in the terminal."], ["Too late after someone", "Nobody knows whether your answer arrived, but the question is closed now."]]) {
      const p = await open(name);
      await p.waitForTimeout(STILL);
      await option(p, "Both").click();
      await send(p).click();
      await p.locator(".q-noted", { hasText: "Finish it in its own terminal if this stays." }).waitFor();
      await p.locator(".q-over").waitFor();
      assert.equal(await p.locator(".q-over p").innerText(), says);
      assert.equal(await p.locator(".q, .q-noted").count(), 0);
      assert.equal(await p.getByText("Finish it in its own terminal").count(), 0);
    }
  },
  async "the next question doesn't take the focus of someone who left the card"() {
    const p = await open("A question that changes");
    await p.waitForTimeout(STILL);
    await p.locator(".q-option input").first().focus();
    await p.evaluate(() => document.activeElement.blur());
    await p.locator("h2", { hasText: "sent back" }).waitFor();
    assert.notEqual(await p.evaluate(() => document.activeElement?.id), "q-title");
  },
  async "a plan is approved only beside its own version, and not where it can't be shown"() {
    let p = await open("A plan to agree to");
    await p.locator(".q-plan", { hasText: "Round the total" }).waitFor();
    await p.waitForTimeout(STILL);
    await option(p, "Yes, and ask").click();
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r11", n: [2] }]);
    for (const name of ["A plan of another version", "A plan that isn’t there"]) {
      p = await open(name);
      await p.locator(".q-why", { hasText: "own terminal" }).waitFor();
      assert.equal(await p.locator(".q-plan, .q-option input:enabled, .q-send").count(), 0);
    }
  },
  async "a line of the plan takes a comment, and comments go instead of an answer, all at once"() {
    const p = await open("A plan to agree to");
    await p.waitForTimeout(STILL);
    const line = (text) => p.locator("[data-line]", { hasText: text });
    const field = p.getByRole("textbox", { name: "Your comment on this line" });
    await p.locator("#q-hint", { hasText: "Press a line of the plan to comment on it" }).waitFor();
    assert.equal(await p.locator("[data-line]", { hasText: "Round once" }).count(), 0, "a heading takes none");
    await line("Mend the test").click();
    await field.fill("Say why");
    await field.press("Escape");
    assert.equal(await p.locator(".q-option").count(), 3, "put aside, it is no comment yet");
    assert.match(await p.evaluate(() => document.activeElement.textContent), /Mend the test/, "the keyboard is on its line");
    await p.keyboard.press("Enter");
    assert.equal(await field.inputValue(), "Say why");
    await field.press("Enter");
    await p.getByRole("button", { name: "Send 1 comment" }).waitFor();
    assert.equal(await p.locator(".q-option").count(), 0);
    // by the keyboard alone, two lines up
    await p.keyboard.press("ArrowUp");
    await p.keyboard.press("ArrowUp");
    await p.keyboard.press("c");
    await p.getByText("On “Add the rows first”").waitFor();
    await p.keyboard.type("All rows");
    await p.keyboard.press("Enter");
    // changed, then taken out, and written again
    await p.getByRole("button", { name: "Change" }).last().click();
    await field.fill("Say why it broke");
    await p.getByRole("button", { name: /^Comment/ }).click();
    await p.getByRole("button", { name: "Take it out" }).first().click();
    await p.getByRole("button", { name: "Send 1 comment" }).waitFor();
    await line("Add the rows first").click();
    await field.fill("Each row");
    await field.press("Enter");
    await p.waitForTimeout(STILL);
    // (the button eases into its place after the last comment, and the card counts from when it saw it there)
    await p.waitForTimeout(STILL);
    await p.getByRole("button", { name: "Send 2 comments" }).dblclick();
    await p.locator(".q-sent", { hasText: "Each row · Say why it broke" }).waitFor();
    const heard = JSON.parse(await p.evaluate(() => JSON.stringify(window.answers)));
    assert.equal(heard.length, 1);
    assert.equal(heard[0].version, "v1");
    assert.deepEqual(heard[0].comments, [{ n: 1, line: "1. Add the rows first", words: "Each row" }, { n: 3, line: "3. Mend the test in `till.test.ts`", words: "Say why it broke" }]);
    await p.locator(".q").waitFor({ state: "detached" });
    assert.equal(await p.locator(".q-over").count(), 0);
  },
  async "with its comments taken out a plan is answered again, and not by the same press"() {
    const p = await open("A plan to agree to");
    await p.waitForTimeout(STILL);
    await p.locator("[data-line]", { hasText: "Round the total" }).click();
    await p.keyboard.type("Up");
    await p.keyboard.press("Enter");
    await p.getByRole("button", { name: "Take it out" }).click();
    await option(p, "Yes, and ask").click();
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator(".q-sent").waitFor();
    assert.deepEqual(await answers(p), [{ to: "r11", n: [2] }]);
  },
  async "on another plan a comment stays with its line or says that it is gone, and over a reload it is there"() {
    const p = await open("A plan that was changed");
    await p.waitForTimeout(STILL);
    const says = async (line, words) => {
      await p.locator("[data-line]", { hasText: line }).click();
      await p.keyboard.type(words);
      await p.keyboard.press("Enter");
    };
    await says("Add the rows", "All of them");
    await says("Round the total", "Up");
    await p.waitForTimeout(STILL);
    await p.getByRole("button", { name: "Send 2 comments" }).click();
    // (two ways to the same end: the refusal comes first, or the new plan does and the card says it is a new question)
    await p.getByText(/The plan changed\. Look at it again first\. Nothing was sent\.|The one before is gone, and nothing was sent\./).first().waitFor();
    await p.getByText("This line is gone: “1. Add the rows first”").waitFor();
    await p.getByRole("button", { name: "Send 1 comment" }).waitFor();
    assert.equal(await p.evaluate(() => (window.answers ?? []).length), 0);
    await p.waitForTimeout(STILL);
    await p.getByRole("button", { name: "Take it out: Add the rows first" }).click();
    await p.locator(".pl-gone").waitFor({ state: "detached" });
    await p.reload();
    await p.locator(".pl-made", { hasText: "Up" }).waitFor();
    assert.equal(await p.locator(".pl-made").count(), 1);
  },
  async "comments don't go while one is still being written, neither the old words of it nor the others"() {
    const p = await open("A plan to agree to");
    await p.waitForTimeout(STILL);
    const field = p.getByRole("textbox", { name: "Your comment on this line" });
    await p.locator("[data-line]", { hasText: "Round the total" }).click();
    await field.fill("Up");
    await field.press("Enter");
    await p.getByRole("button", { name: "Change: Round the total" }).click();
    await field.fill("Down");
    await p.waitForTimeout(STILL);
    await p.getByRole("button", { name: "Send 1 comment" }).click();
    await p.locator("#q-hint", { hasText: "Nothing was sent: a comment is still being written." }).waitFor();
    assert.equal(await p.evaluate(() => (window.answers ?? []).length), 0);
    await p.getByRole("button", { name: /^Comment/ }).click();
    await p.waitForTimeout(STILL);
    await p.getByRole("button", { name: "Send 1 comment" }).click();
    await p.locator(".q-sent", { hasText: "Down" }).waitFor();
  },
  async "comments nobody knows of are said to be that, and stay"() {
    const p = await open("A comment nobody knows of");
    await p.waitForTimeout(STILL);
    await p.locator("[data-line]").click();
    await p.keyboard.type("All of them");
    await p.keyboard.press("Enter");
    await p.waitForTimeout(STILL);
    await p.getByRole("button", { name: "Send 1 comment" }).click();
    await p.locator(".q-noted", { hasText: "Nobody knows whether your answer arrived." }).waitFor();
    await p.locator(".pl-made", { hasText: "All of them" }).waitFor();
    await p.waitForTimeout(1500);
    assert.equal(await p.evaluate(() => window.answers.length), 1, "never sent again by itself");
  },
  async "a plan at rest starts by one press, of the version that was shown, and then its box is gone"() {
    const p = await rests("paths");
    assert.equal(await p.getByText("It goes into Build then").count(), 0);
    await p.waitForTimeout(STILL);
    await p.getByRole("button", { name: "Start the plan" }).dblclick();
    await p.locator("[data-line]").first().waitFor({ state: "detached" });
    await p.getByText("Done: Start the plan").waitFor();
    assert.equal(await p.locator("[data-line]").count(), 0);
    assert.deepEqual((await pressed(p)).map((a) => [a.method, a.version, a.target.conv]), [["plan_start", "v1", "paths"]]);
  },
  async "a plan at rest isn't started by a press as it comes, nor by a key that is held"() {
    const p = await rests("paths");
    await p.evaluate(() => [...document.querySelectorAll(".q-send button")].at(-1).click());
    await p.getByText("Nothing was sent: this had just moved or changed.").waitFor();
    await p.waitForTimeout(STILL);
    await p.getByRole("button", { name: "Start the plan" }).evaluate((b) => {
      b.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true }));
      b.click();
    });
    await p.waitForTimeout(400);
    assert.deepEqual(await pressed(p), []);
  },
  async "comments on a plan at rest go instead of its start, and the plan is there again after"() {
    const p = await rests("paths");
    await p.locator("[data-line]", { hasText: "Round the total" }).click();
    await p.keyboard.type("Up");
    await p.keyboard.press("Enter");
    assert.equal(await p.getByRole("button", { name: "Start the plan" }).count(), 0);
    // the button has just come: a press meant for something else is none
    await p.evaluate(() => [...document.querySelectorAll(".q-send button")].at(-1).click());
    // (it is pale until then, and no line comes about it)
    assert.equal(await p.getByRole("button", { name: "Send 1 comment" }).getAttribute("aria-disabled"), "true");
    assert.equal(await p.getByText("had just moved").count(), 0);
    assert.deepEqual(await pressed(p), []);
    await p.getByRole("button", { name: "Send 1 comment" }).click();
    await p.getByText("Done: On the plan").waitFor();
    await p.getByRole("button", { name: "Start the plan" }).waitFor();
    assert.equal(await p.locator(".pl-made").count(), 0);
    assert.deepEqual((await pressed(p)).map((a) => [a.method, a.comments]), [["plan_comment", [{ n: 2, line: "2. Round the total", words: "Up" }]]]);
  },
  async "a plan at rest that changed is shown anew, and one nobody knows of isn't offered again by itself"() {
    const p = await rests("watering");
    await p.waitForTimeout(STILL);
    await p.getByRole("button", { name: "Start the plan" }).click();
    await p.getByText("The plan changed. Look at it again first. Nothing was sent.").waitFor();
    await p.locator("[data-line]", { hasText: "Say it in the notes" }).waitFor();
    await p.waitForTimeout(STILL);
    await p.getByRole("button", { name: "Start the plan" }).click();
    await p.getByText("Done: Start the plan").waitFor();
    assert.deepEqual((await pressed(p)).map((a) => a.version), ["v1", "v2"]);
    const lost = await rests("seeds");
    await lost.waitForTimeout(STILL);
    await lost.getByRole("button", { name: "Start the plan" }).click();
    await lost.getByText("Nobody knows whether that was done.").waitFor();
    assert.equal(await lost.getByRole("button", { name: "Start the plan" }).count(), 0);
    // also after a look at another thread, and over a reload
    await lost.locator(".side a", { hasText: "Rake the paths" }).click();
    await lost.waitForURL(/\/t\/paths/);
    await lost.getByRole("button", { name: "Start the plan" }).waitFor();
    await lost.goBack();
    await lost.getByText("Nobody knows whether that was done.").waitFor();
    assert.equal(await lost.getByRole("button", { name: "Start the plan" }).count(), 0);
    await lost.reload();
    await lost.getByText("Nobody knows whether that was done.").waitFor();
    assert.equal(await lost.getByRole("button", { name: "Start the plan" }).count(), 0);
    const before = (await pressed(lost)).length;
    await lost.getByRole("button", { name: "Look again" }).focus();
    await lost.keyboard.press("Enter");
    // (a second press, meant for the first button, starts nothing)
    await lost.getByRole("button", { name: "Start the plan" }).evaluate((b) => b.click());
    assert.equal(await lost.evaluate(() => document.activeElement.id), "plan-rests", "the keyboard is at the plan");
    await lost.waitForTimeout(400);
    assert.equal((await pressed(lost)).length, before, "nothing goes by itself");
  },
  async "who leaves a plan at rest and comes back isn't offered its start while a press is on its way, and is told of a refusal"() {
    for (const comesBack of ["before the answer", "after it"]) {
      const p = await rests("watering");
      await p.waitForTimeout(STILL);
      await p.evaluate(() => { window.planTakes = 2500; });
      await p.getByRole("button", { name: "Start the plan" }).click();
      await p.locator(".side a", { hasText: "Rake the paths" }).click();
      await p.waitForURL(/\/t\/paths/);
      await p.getByRole("button", { name: "Start the plan" }).waitFor();
      assert.equal(await p.getByText("The plan changed.").count(), 0);
      if (comesBack === "after it") await p.waitForTimeout(2700);
      await p.goBack();
      if (comesBack === "before the answer") {
        await p.getByRole("button", { name: "Sending…" }).waitFor();
        assert.equal(await p.getByRole("button", { name: "Start the plan" }).count(), 0);
      }
      await p.getByText("The plan changed. Look at it again first. Nothing was sent.").waitFor();
      await p.getByRole("button", { name: "Start the plan" }).waitFor();
      assert.equal((await pressed(p)).length, 1, comesBack);
    }
  },
  async "a long plan at rest starts only once all of it was in view"() {
    const p = await rests("labels");
    await p.waitForTimeout(STILL);
    const start = p.getByRole("button", { name: "Start the plan" });
    await start.scrollIntoViewIfNeeded();
    await p.getByText("Read to the end of the plan first, then Start.").waitFor();
    if (process.env.LOOKS) await p.screenshot({ path: `${process.env.LOOKS}/planrests-long-before.png` });
    await p.waitForTimeout(STILL);
    await start.click();
    if (process.env.LOOKS) await p.screenshot({ path: `${process.env.LOOKS}/planrests-long.png` });
    await p.getByText("Nothing was sent. Read to the end of the plan first, then Start.").waitFor();
    assert.deepEqual(await pressed(p), []);
    await p.locator(".log .scroll, .scroll").last().evaluate(async (box) => {
      for (let y = box.scrollHeight; y >= 0; y -= 300) { box.scrollTop = y; await new Promise((r) => setTimeout(r, 40)); }
      box.scrollTop = box.scrollHeight;
    });
    await p.waitForTimeout(STILL);
    await start.click();
    await p.getByText("Done: Start the plan").waitFor();
    assert.equal((await pressed(p)).length, 1);
  },
  async "writing a comment on a plan at rest doesn't read the plan anew, and who writes a message keeps the keyboard"() {
    const p = await rests("paths");
    await p.waitForTimeout(STILL);
    const reads = await p.evaluate(() => window.planReads);
    await p.locator("[data-line]", { hasText: "Round the total" }).click();
    await p.keyboard.type("Up, and never down");
    assert.equal(await p.evaluate(() => window.planReads), reads);
    await p.keyboard.press("Escape");
    await p.waitForTimeout(STILL);
    await p.getByRole("button", { name: "Start the plan" }).click();
    await p.locator(".box textarea").focus();
    await p.getByText("Done: Start the plan").waitFor();
    assert.equal(await p.evaluate(() => document.activeElement.tagName), "TEXTAREA");
  },
  async "looks: a plan at rest, light and dark, wide and 390, nothing cut off and buttons a finger can hit"() {
    for (const thread of ["paths", "window"]) for (const width of [1440, 390]) for (const colorScheme of ["light", "dark"]) {
      const p = await rests(thread, { colorScheme, viewport: { width, height: 844 } });
      if (thread === "window") await p.getByText("It goes into Build then: makes changes.").waitFor();
      const off = await p.locator(".q").evaluate((q) => [...q.querySelectorAll("*")].filter((e) => {
        const r = e.getBoundingClientRect();
        return !e.closest(".cut, .icon, .hidden, .logo") && r.width > 0 && (r.left < 0 || r.right > innerWidth || (e.clientWidth > 0 && e.scrollWidth > e.clientWidth + 1));
      }).map((e) => e.className || e.tagName));
      assert.deepEqual(off, [], `${thread} ${width} ${colorScheme}`);
      if (width === 390) for (const b of await p.locator(".q button:visible").all()) assert.ok(Math.round((await b.boundingBox()).height) >= 44, await b.innerText()); // (44 on a half pixel reads 43.9999)
      if (process.env.LOOKS) await p.screenshot({ path: `${process.env.LOOKS}/planrests-${thread}-${process.env.BROWSER ?? "chromium"}-${colorScheme}-${width}.png` });
    }
  },
  async "looks: comments on a plan, light and dark, wide and 390, nothing cut off and all of it 44 high there"() {
    for (const width of [1440, 390]) for (const colorScheme of ["light", "dark"]) {
      const p = await open("A plan to agree to", { colorScheme, viewport: { width, height: 844 } });
      await p.waitForTimeout(STILL);
      await p.locator("[data-line]", { hasText: "Mend the test" }).click();
      await p.keyboard.type("Say it in the search results as well, and in the list of all that is on the shelf by the door");
      await p.getByRole("button", { name: /^Comment/ }).click();
      await p.locator("[data-line]", { hasText: "Round the total" }).click();
      await p.keyboard.type("Count what this cart already holds too.");
      const off = await p.locator(".q").evaluate((q) => [...q.querySelectorAll("*")].filter((e) => {
        const r = e.getBoundingClientRect();
        return !e.closest(".cut, .icon, .hidden, .logo") && r.width > 0 && (r.left < 0 || r.right > innerWidth || (e.clientWidth > 0 && e.scrollWidth > e.clientWidth + 1));
      }).map((e) => e.className || e.tagName));
      assert.deepEqual(off, [], `${width} ${colorScheme}`);
      if (width === 390) {
        await p.getByRole("button", { name: "Cancel" }).waitFor();
        for (const b of await p.locator(".q button:visible").all()) assert.ok(Math.round((await b.boundingBox()).height) >= 44, await b.innerText()); // (44 on a half pixel reads 43.9999)
      }
      if (process.env.LOOKS) await p.screenshot({ path: `${process.env.LOOKS}/plannote-${process.env.BROWSER ?? "chromium"}-${colorScheme}-${width}.png` });
    }
  },
  async "in the inbox a question is answered in its row, then the next one opens, and none of them is opened as a thread"() {
    const p = await inbox();
    const opens = [];
    p.on("console", (m) => m.text().startsWith("open ") && opens.push(JSON.parse(m.text().slice(5))));
    await p.waitForURL(/\/inbox\/ask-one/);
    await p.locator(".in-op .q", { hasText: "Which file should the bookkeeper get?" }).waitFor();
    assert.equal(await p.locator(".q").count(), 1);
    await p.locator("#q-hint", { hasText: "Pick an answer first. Then the next one opens." }).waitFor();
    opens.length = 0; // (the first one can come before anybody listens)
    await p.waitForTimeout(STILL);
    await option(p, "Both").click();
    await send(p).dblclick();
    await p.locator(".in-done", { hasText: "You said Both to claude in Export the orders" }).waitFor();
    await p.waitForURL(/\/inbox\/ask-many/);
    await p.locator(".in-op .q", { hasText: "Which columns belong in the table?" }).waitFor();
    assert.equal(await picked(p), 0);
    assert.deepEqual(await answers(p), [{ to: "r1", n: [3] }]);
    assert.ok(await p.evaluate(() => document.querySelector(".in-op").contains(document.activeElement)), "the keyboard goes on there");
    assert.deepEqual(opens, [{ thread: "ask-many", glance: true }]);
    // Its thread is opened as one, and Back is the inbox
    await p.waitForTimeout(STILL);
    await p.locator(".in-op").getByRole("link", { name: "Open the thread" }).click();
    await p.waitForURL(/\/t\/ask-many/);
    await p.locator(".log .q").waitFor();
    assert.deepEqual(opens.at(-1), { thread: "ask-many" });
    await p.goBack();
    await p.locator(".in-op", { hasText: "Which columns belong in the table?" }).waitFor();
    assert.deepEqual(opens.at(-1), { thread: "ask-many", glance: true });
  },
  async "in the inbox the way to the thread goes at once, while a new question takes no choice"() {
    const p = await inbox("/ask-one");
    const there = p.locator(".in-op").getByRole("link", { name: "Open the thread" });
    await there.waitFor();
    // (every press from here is inside the card's first 0.3 s)
    await p.evaluate(() => { performance.now = () => 0; });
    await option(p, "Both").click();
    assert.equal(await picked(p), 0, "no choice yet");
    await there.click();
    await p.waitForURL(/\/t\/ask-one/);
  },
  async "in a new card's first moment each control that answers is held, and what shows or leads is not"() {
    // Every control of the card is pressed; heard at the control itself, and stopped there, so that nothing comes of it.
    const walk = (p) => p.evaluate(() => {
      const all = [...document.querySelector(".q").querySelectorAll("a[href], button, input:enabled, textarea, summary, [role=button], .q-option:not(.q-shut)")];
      // (every press from here is inside the card's first 0.3 s)
      performance.now = () => 0;
      return all.map((el) => {
        let reached = false;
        el.addEventListener("click", (e) => { reached = true; e.preventDefault(); e.stopImmediatePropagation(); }, { once: true, capture: true });
        el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
        const answers = el.matches("input, textarea, .q-option") || el.matches("button") && el.textContent.startsWith("Send");
        return { name: (el.getAttribute("aria-label") || el.textContent || el.getAttribute("type") || el.tagName).trim().slice(0, 40), answers, held: !reached };
      });
    });
    const plan = async () => {
      const p = await open("A plan to agree to");
      await p.waitForTimeout(STILL);
      await p.locator("[data-line]", { hasText: "Round the total" }).click();
      await p.getByRole("textbox", { name: "Your comment on this line" }).fill("Up");
      await p.keyboard.press("Enter");
      await p.getByRole("button", { name: "Send 1 comment" }).waitFor();
      return p;
    };
    const cards = [["choices", () => open("Export the orders"), "Send answer"], ["several", () => open("Choose the columns"), "Send answer"],
      ["long command", () => open("A long command"), "Show the whole command"], ["plan", plan, "Send 1 comment"],
      ["inbox", async () => { const p = await inbox("/ask-one"); await p.locator(".in-op .q-option").first().waitFor(); return p; }, "Open the thread"]];
    for (const [kind, card, has] of cards) {
      const p = await card();
      const controls = await walk(p);
      assert.deepEqual(controls.filter((c) => c.answers !== c.held), [], `${kind}: held, or not, against the rule`);
      assert.ok(controls.some((c) => c.answers) && controls.some((c) => c.name === has), `${kind}: ${has} was not among ${controls.map((c) => c.name).join(", ")}`);
    }
  },
  async "after the last answer in the inbox the keyboard is on what was said, and nothing is headed as waiting"() {
    const p = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    p.setDefaultTimeout(6000);
    mine.getStore()?.push(p);
    await p.goto(`${AT}/inbox?sample=shop`);
    await option(p, "The round bed").waitFor();
    await p.waitForTimeout(STILL);
    await option(p, "The round bed").click();
    await p.waitForTimeout(STILL);
    await send(p).focus();
    await p.keyboard.press("Enter");
    await p.locator(".in-done", { hasText: "You said The round bed" }).waitFor();
    assert.ok(await p.evaluate(() => document.activeElement.matches(".in-done")), await p.evaluate(() => document.activeElement.outerHTML.slice(0, 200)));
    assert.ok((await p.locator("#inbox-waiting").boundingBox()).height <= 1);
  },
  async "in the inbox a question of several parts stays until the last one, and another row opens by a press"() {
    const p = await inbox();
    await p.locator(".in-op").waitFor();
    await p.locator("a.in-link", { hasText: "How far back should it go?" }).click();
    await p.locator(".in-op .q", { hasText: "How far back should it go?" }).waitFor();
    assert.equal(await p.locator(".in-op").count(), 1);
    await p.waitForTimeout(STILL);
    await option(p, "This year").click();
    await send(p).click();
    await p.locator(".in-op", { hasText: "Where should the button go?" }).waitFor();
    assert.equal(await p.locator(".in-done").count(), 0);
    assert.ok(await p.evaluate(() => !document.activeElement.closest(".hidden")), "the keyboard is where it can be seen");
    await p.waitForTimeout(STILL);
    await option(p, "In the menu").click();
    await send(p).click();
    await p.locator(".in-done", { hasText: "You said In the menu" }).waitFor();
  },
  async "in the inbox a question of one very long line is answered only once all of it was in view"() {
    const p = await inbox("/ask-line", { viewport: { width: 390, height: 844 } });
    await p.locator(".in-op .q-option").first().waitFor();
    const end = () => p.locator(".scroll").last().evaluate((b) => b.scrollTo(0, b.scrollHeight));
    await end();
    assert.ok((await p.locator(".in-op").boundingBox()).height > 1200, "taller than the window, wherever it stands");
    await p.waitForTimeout(STILL);
    await option(p, "The first half").click();
    await p.waitForTimeout(STILL);
    await end();
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.waitForTimeout(300);
    assert.deepEqual(await answers(p), []);
    await p.locator(".scroll").last().evaluate(async (b) => {
      for (let y = b.scrollHeight; y >= 0; y -= 300) { b.scrollTop = y; await new Promise((r) => setTimeout(r, 40)); }
      b.scrollTop = b.scrollHeight;
    });
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator(".in-done", { hasText: "You said The first half" }).waitFor();
    assert.deepEqual(await answers(p), [{ to: "r46", n: [1] }]);
  },
  async "in the inbox a refusal keeps its question open, and one that is open elsewhere is taken only by a press"() {
    const p = await inbox("/ask-refused");
    await p.locator(".in-op .q").waitFor();
    await p.waitForTimeout(STILL);
    await option(p, "Both").click();
    await send(p).scrollIntoViewIfNeeded();
    await p.waitForTimeout(STILL);
    await send(p).click();
    await p.locator(".q-noted", { hasText: "The question changed or closed. Nothing was sent." }).waitFor();
    assert.equal(await p.locator(".in-done").count(), 0);
    assert.match(p.url(), /ask-refused/);
    const other = await inbox("/ask-taken");
    await other.getByText("This thread is open in another window").waitFor();
    assert.equal(await other.locator(".q").count(), 0);
    await other.getByRole("button", { name: "Use it here" }).click();
    await other.locator(".in-op .q-option").first().waitFor();
  },
  async "looks: the inbox with a question, a plan and an answer, light and dark, wide and 390, nothing cut off"() {
    for (const width of [1440, 390]) for (const colorScheme of ["light", "dark"]) {
      const look = async (p, name) => {
        const off = await p.locator(".in-col").evaluate((all) => [...all.querySelectorAll("*")].filter((e) => {
          const r = e.getBoundingClientRect();
          return !e.closest(".icon, .hidden, .logo, .koala, .cut, .in-said") && r.width > 0 && (r.left < 0 || r.right > innerWidth || (e.clientWidth > 0 && e.scrollWidth > e.clientWidth + 1));
        }).map((e) => e.className || e.tagName));
        assert.deepEqual(off, [], `${name} ${width} ${colorScheme}`);
        if (width === 390) for (const b of await p.locator(".in-col :is(a, button):visible").all()) assert.ok(Math.round((await b.boundingBox()).height) >= 44, await b.innerText()); // (44 on a half pixel reads 43.9999)
        if (process.env.LOOKS) await p.screenshot({ path: `${process.env.LOOKS}/${name}-${process.env.BROWSER ?? "chromium"}-${colorScheme}-${width}.png` });
      };
      const more = { colorScheme, viewport: { width, height: 844 } };
      const p = await inbox("", more);
      await p.locator(".in-op .q-option").first().waitFor();
      await look(p, "inbox");
      await p.waitForTimeout(STILL);
      await option(p, "Both").click();
      await send(p).click();
      await p.locator(".in-done").waitFor();
      await p.locator(".in-op .q-option").first().waitFor();
      await look(p, "inboxsent");
      const plan = await inbox("/ask-plan", more);
      await plan.locator(".in-op [data-line]").first().waitFor();
      await look(plan, "inboxplan");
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
    const p = await open("Three questions", { clock: true });
    await p.waitForTimeout(STILL);
    await p.locator(".q-option input").first().focus();
    await p.keyboard.press("Space");
    await p.waitForTimeout(STILL);
    await send(p).focus();
    // What was answered stands there for 1.5 s: on a busy computer it was gone before anyone looked. So time stands still.
    await p.clock.pauseAt(await p.evaluate(() => Date.now()) + 10_000);
    await p.keyboard.press("Enter");
    await p.clock.runFor(1000);
    await p.locator(".q-sent", { hasText: "You answered" }).waitFor();
    assert.equal(await p.evaluate(() => document.activeElement?.closest(".q") !== null), true, "at what was answered");
    await p.clock.runFor(2000);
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
  async "a plan that waits for its answer stands once, in the question"() {
    const p = await open("A plan to agree to");
    await p.locator(".q .pl").first().waitFor();
    assert.equal(await p.locator(".log .t-card").count(), 0);
    assert.match(await p.locator(".q").innerText(), /Add the rows first[^]*Round the total[^]*till\.test\.ts/);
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
  async "in Canvas a question that comes stands in view down to its Send, with words and a picture waiting"() {
    await Promise.all([[1280, 600], [1280, 720], [390, 720], [390, 600]].map(async ([width, height]) => {
      const p = await browser.fresh();
      mine.getStore()?.push(p);
      p.setDefaultTimeout(9000);
      await p.setViewportSize({ width, height });
      await p.addInitScript(() => { window.asksWhenSaid = true; });
      await p.goto(`${AT}/t/till?sample=asksLate`);
      const box = p.locator(".dock textarea");
      // (the box takes words before the thread is open, a picture only after)
      await p.locator(".runs").waitFor();
      await box.fill("Water the far bed");
      await box.evaluate((on) => {
        const data = new DataTransfer();
        data.items.add(new File(["png"], "shot.png", { type: "image/png" }));
        on.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }));
      });
      await p.locator(".dock .added li").waitFor();
      await p.evaluate(() => dispatchEvent(new Event("asks")));
      await p.locator(".q .q-send button").waitFor();
      await p.waitForTimeout(400);
      const at = await p.evaluate(() => {
        const of = (q) => document.querySelector(q).getBoundingClientRect(), log = document.querySelector(".log > .scroll");
        const [view, card, send] = [".log > .scroll", ".q", ".q-send button"].map(of);
        return { canvas: document.documentElement.hasAttribute("data-canvas"), under: send.bottom - view.bottom, over: card.height <= view.height ? view.top - card.top : 0, short: log.scrollHeight - log.scrollTop - log.clientHeight };
      });
      assert.ok(at.canvas && at.under <= 0.5 && at.over <= 0.5 && at.short <= 1, `${width}x${height}: ${JSON.stringify(at)}`);
    }));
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
    const said = await Promise.all(pages.map((p) => p.locator(".q").innerText({ timeout: 1000 }).catch(async () => `no card at ${p.url()}, but: ${await p.locator("body").innerText({ timeout: 1000 }).catch(() => "nothing")}`)));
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
