// The page is made of few things (theme.css). This counts them as drawn, over all pages, and is red when one is added.
// With `npm run dev` running: PW=<path of playwright-core> [AT=http://127.0.0.1:5173] [CHANNEL=chrome] node src/rule.mjs
import { createRequire } from "node:module";

const pw = createRequire(import.meta.url)(process.env.PW ?? "playwright-core");
const AT = process.env.AT ?? "http://127.0.0.1:5173";
const MOST = { size: 5, weight: 2, height: 3, radius: 2, grey: 3, ground: 3 };
const PAGES = [
  "/t/till?sample=talk", "/t/shed?sample=talk", "/t/till?sample=shop", "/t/labels?sample=shop", "/t/window?sample=planRests",
  "/t/ask-one?sample=cards", "/t/ask-many?sample=cards", "/t/ask-permission?sample=cards", "/t/ask-plan?sample=cards",
  "/?sample=shop", "/new?sample=shop", "/inbox?sample=shop", "/inbox?sample=cards", "/usage?sample=usage",
  "/t/till/changes?sample=changes", "/t/till/changes?sample=changesPictures",
];

/** What stands on the page: each value with the first element that has it. */
const drawn = () => {
  const found = { size: {}, weight: {}, height: {}, radius: {}, grey: {}, ground: {} };
  // (a state's colour and code's are no greys, nor is what stands on the accent)
  const grey = (color) => { const [r, g, b] = color.match(/[\d.]+/g).map(Number); return Math.max(r, g, b) - Math.min(r, g, b) < 16; };
  const name = (e) => `${e.tagName.toLowerCase()}.${e.getAttribute("class") ?? ""} in .${e.parentElement?.getAttribute("class") ?? ""}`;
  for (const e of document.body.querySelectorAll("*")) {
    if (e.closest("svg, .hidden, .glyph, .mc-state") || !e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    const c = getComputedStyle(e), box = e.getBoundingClientRect();
    const words = [...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim() !== "") || (/^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName) && !/^(checkbox|radio)$/.test(e.type));
    if (words && box.width > 1) {
      found.size[c.fontSize] ??= name(e);
      found.weight[c.fontWeight] ??= name(e);
      if (grey(c.color) && (c.backgroundColor.startsWith("rgba(") || grey(c.backgroundColor))) found.grey[c.color] ??= name(e);
      // (the browser itself gives a menu its line height)
      if (e.tagName !== "SELECT") found.height[c.lineHeight] ??= name(e);
    }
    // what things stand on: a place, not a row or a button
    if (box.width >= 200 && box.height >= 100 && c.backgroundColor.startsWith("rgb(") && grey(c.backgroundColor)) found.ground[c.backgroundColor] ??= name(e);
    // (a round thing is no corner, nor is a sign drawn small; a corner is seen only where there is a ground or a line)
    const seen = c.backgroundColor !== "rgba(0, 0, 0, 0)" || parseFloat(c.borderTopWidth) > 0;
    const r = parseFloat(c.borderTopLeftRadius);
    if (seen && r > 0 && Math.min(box.width, box.height) > 14 && !c.borderTopLeftRadius.includes("%") && r < Math.min(box.width, box.height) / 2) found.radius[c.borderTopLeftRadius] ??= name(e);
  }
  // one left edge and one right edge: words, cards, the writing line and its foot
  const edges = ["[data-canvas] .column > .prose", "[data-canvas] .column > .mc-card", "[data-canvas] .dock textarea"]
    .flatMap((q) => [...document.querySelectorAll(q)].slice(-1)).map((e) => {
      const b = e.getBoundingClientRect(), c = getComputedStyle(e);
      return [b.x + parseFloat(c.paddingLeft), b.right - parseFloat(c.paddingRight)].join(" to ");
    });
  // (what nobody sees is no reason to scroll: by a pixel or two nothing real is ever too tall)
  const tall = [...document.querySelectorAll(".scroll")].map((e) => e.scrollHeight - e.clientHeight).filter((by) => by > 0 && by < 3);
  return { found, edges: [...new Set(edges)], wide: document.documentElement.scrollWidth - innerWidth, tall };
};

const browser = await pw.chromium.launch({ channel: process.env.CHANNEL });
const all = { size: {}, weight: {}, height: {}, radius: {}, grey: {}, ground: {} };
const wrong = [];
try {
  await Promise.all([1500, 390].map(async (width) => {
    const page = await browser.newPage({ viewport: { width, height: 950 } });
    for (const path of PAGES) {
      await page.goto(`${AT}${path}`);
      await page.locator(".frame, .sheet, main").first().waitFor();
      await page.evaluate(() => document.fonts.ready);
      await page.waitForTimeout(500);
      const { found, edges, wide, tall } = await page.evaluate(drawn);
      for (const [what, values] of Object.entries(found)) for (const [value, who] of Object.entries(values)) all[what][value] ??= `${who}  ${path} at ${width}`;
      if (edges.length > 1) wrong.push(`${path} at ${width}: edges ${edges.join(", ")}`);
      if (tall.length > 0) wrong.push(`${path} at ${width}: ${tall} px too tall, and so a scrollbar`);
      if (wide > 0) wrong.push(`${path} at ${width}: ${wide} px wider than the window`);
    }
    await page.close();
  }));
  // what opens over a page is made of the same few things
  await Promise.all([
    ["Find", "/?sample=shop", (page) => page.locator(".side button", { hasText: "Find" }).click(), ".fd-row"],
    ["Keys", "/?sample=shop", (page) => page.keyboard.press("F1"), ".ks"],
    ["a thread's menu", "/?sample=shop", async (page) => { await page.locator(".side .line", { hasText: "Round" }).first().hover(); await page.locator('[data-menu="till"]').click(); }, ".mn-row"],
    ["Switch", "/t/shed?sample=shop", (page) => page.locator(".box [data-switch]").click(), ".sw-pick"],
    ["modes", "/t/till?sample=modes", (page) => page.locator(".box .mode").click(), ".modes-row"],
  ].map(async ([name, path, open, shown]) => {
    const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
    page.setDefaultTimeout(8000);
    await page.goto(`${AT}${path}`);
    await page.locator(".side .line").first().waitFor();
    await page.waitForTimeout(500);
    await open(page);
    await page.locator(shown).first().waitFor();
    const { found } = await page.evaluate(drawn);
    for (const [what, values] of Object.entries(found)) for (const [value, who] of Object.entries(values)) all[what][value] ??= `${who}  ${name}`;
    await page.close();
  }));
  // a question is one card, on the start page and in the Inbox
  const cards = await Promise.all(["/?sample=shop", "/inbox?sample=shop"].map(async (path) => {
    const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
    await page.goto(`${AT}${path}`);
    await page.locator(".in-item section.q h2").waitFor();
    await page.evaluate(() => document.fonts.ready);
    const card = await page.evaluate(() => {
      const item = document.querySelector("section.q").closest(".in-item"), row = item.querySelector(".in-link").getBoundingClientRect();
      return ["h2", ".q-option", ".q-label", ".q-send button"].map((q) => { const e = item.querySelector(`.q ${q}`), r = e.getBoundingClientRect(); return `${q} ${getComputedStyle(e).fontSize} at ${r.left - row.left}, ${r.top - row.bottom}`; }).join("; ");
    });
    await page.close();
    return card;
  }));
  if (cards[0] !== cards[1]) wrong.push(`the question's card differs: start page ${cards[0]}; Inbox ${cards[1]}`);
} finally { await browser.close(); }
for (const [what, values] of Object.entries(all)) {
  const n = Object.keys(values).length;
  console.log(`${what}: ${n} of at most ${MOST[what]}`);
  if (n > MOST[what]) { wrong.push(`${what}: ${n}`); for (const [value, who] of Object.entries(values)) console.log(`  ${value}  ${who}`); }
}
for (const line of wrong) console.log(`✗ ${line}`);
process.exitCode = wrong.length > 0 ? 1 : 0;
