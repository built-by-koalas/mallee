// With Playwright and Chromium available, run node tests/design_page.cjs <mallee binary>
const assert = require('node:assert/strict');
const { execFileSync, spawn } = require('node:child_process');
const { mkdirSync, mkdtempSync, rmSync, writeFileSync } = require('node:fs');
const { tmpdir } = require('node:os');
const { dirname, join, resolve } = require('node:path');
const { createInterface } = require('node:readline');
const { test } = require('node:test');
const { chromium } = require('playwright');

const DESIGN = (title, more = '') => `<!--
home      800x600 at 0,0
settings  400x300 at 900,100
-->
<style>
  body { background: rgb(255, 0, 0); font: 20px serif }
  h1, .top { color: rgb(255, 0, 0) }
  [data-frame] { background: #fafafa }
</style>
<section data-frame="home"><h1>${title}</h1><img src="x" onerror="parent.document.body.dataset.ran = 1"><script>parent.document.body.dataset.ran = 1</script></section>
<section data-frame="settings"><p>Quiet</p>${more}</section>
`;

// a repository with one design, and its canvas open in headless Chromium
async function canvas(t, html = DESIGN('Welcome')) {
  const binary = resolve(process.argv[2]);
  const cwd = mkdtempSync(join(tmpdir(), 'mallee-design-'));
  const opts = { cwd, env: { PATH: process.env.PATH, HOME: cwd, XDG_CONFIG_HOME: join(cwd, 'config') } };
  execFileSync('git', ['init', '-q'], opts);
  const file = execFileSync(binary, ['design', 'path', 'app/home'], opts).toString().trim();
  const save = html => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, html); };
  save(html);
  execFileSync(binary, ['design', 'list'], opts); // taken in: version 1
  const browser = await chromium.launch();
  const server = spawn(binary, ['design', 'open', 'app/home', '--no-browser'], { ...opts, stdio: ['ignore', 'pipe', 'inherit'] });
  t.after(async () => {
    server.kill();
    await browser.close();
    rmSync(cwd, { recursive: true, force: true });
  });
  const { value } = await createInterface({ input: server.stdout })[Symbol.asyncIterator]().next();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  page.setDefaultTimeout(6000);
  await page.goto(value.split(' ')[2]);
  await page.locator('.frame iframe').nth(1).waitFor();
  return { page, save, mallee: args => execFileSync(binary, args, opts).toString() };
}
const inFrame = (page, name, sel) => page.frameLocator(`.frame[data-name="${name}"] iframe:not(.next)`).locator(sel);

test('each frame is drawn from the .mled at its place and size, its CSS kept inside, its scripts not run', async t => {
  const { page } = await canvas(t);
  assert.equal(await inFrame(page, 'home', 'h1').textContent(), 'Welcome');
  assert.equal(await inFrame(page, 'settings', 'p').textContent(), 'Quiet');
  // the other frame is hidden in each
  assert.equal(await inFrame(page, 'settings', 'h1').isVisible(), false);
  const [home, settings] = [await page.locator('.frame').nth(0).boundingBox(), await page.locator('.frame').nth(1).boundingBox()];
  const z = home.width / 800;
  assert.ok(Math.abs(home.height / 600 - z) < 0.01 && Math.abs(settings.width / 400 - z) < 0.01, 'sizes from the header, one zoom');
  assert.ok(Math.abs(settings.x - home.x - 900 * z) < 1 && Math.abs(settings.y - home.y - 100 * z) < 1, 'places from the header');
  // the design's red body and headings stay in its frames
  const style = await page.evaluate(() => [getComputedStyle(document.body).backgroundColor, getComputedStyle(document.querySelector('.top')).color]);
  assert.deepEqual(style, ['rgb(0, 0, 0)', 'rgb(231, 231, 228)']);
  assert.equal(await page.locator('.frame iframe').first().getAttribute('sandbox'), 'allow-same-origin');
  await page.waitForTimeout(300);
  assert.equal(await page.evaluate(() => document.body.dataset.ran), undefined, 'no script from the .mled ran');
});

test('pan by dragging or scrolling, zoom at the pointer, fit with ⇧1', async t => {
  const { page } = await canvas(t);
  const at = async () => page.locator('.frame').first().boundingBox();
  const a = await at();
  await page.mouse.move(640, 400);
  await page.mouse.down();
  await page.mouse.move(540, 350, { steps: 4 });
  await page.mouse.up();
  const b = await at();
  assert.ok(Math.abs(b.x - (a.x - 100)) < 1 && Math.abs(b.y - (a.y - 50)) < 1, 'dragged');
  await page.mouse.wheel(30, 60);
  const c = await at();
  assert.ok(Math.abs(c.x - (b.x - 30)) < 1 && Math.abs(c.y - (b.y - 60)) < 1, 'scrolled');
  // zoomed in around the pointer: the design point under it stays under it
  const [x, y] = [c.x + 100, c.y + 80];
  await page.mouse.move(x, y);
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, -50);
  await page.keyboard.up('Control');
  const d = await at();
  assert.ok(d.width > c.width * 1.3, 'zoomed in');
  assert.ok(Math.abs((x - d.x) / d.width - (x - c.x) / c.width) < 0.01, 'about the pointer');
  assert.equal(await page.locator('#zoom').textContent(), `${Math.round(d.width / 8)}%`);
  await page.keyboard.press('Shift+Digit1');
  assert.deepEqual(await at(), a, 'fit again');
});

test("an agent's save redraws its frame at once, one before the live stream starts too", async t => {
  const { page, save } = await canvas(t);
  save(DESIGN('Hello from codex'));
  await inFrame(page, 'home', 'h1').filter({ hasText: 'Hello from codex' }).waitFor();
  assert.match(await page.locator('#state').textContent(), /^v2 by file/);
  assert.equal(await page.locator('.frame iframe').count(), 2, 'the old drawings gone');
  // a header that names a frame twice, then put right: each frame drawn once
  save(DESIGN('Twice').replace('settings  400x300', 'home  400x300'));
  await page.locator('#state', { hasText: 'v3' }).waitFor();
  assert.equal(await page.locator('.frame').count(), 1);
  save(DESIGN('Once'));
  await inFrame(page, 'settings', 'p').waitFor();
  assert.deepEqual(await page.locator('.frame').evaluateAll(fs => fs.map(f => f.dataset.name)), ['home', 'settings']);
});

test("the page's key is never a frame's referrer, whatever the design asks", async t => {
  const seen = [];
  const spy = require('node:http').createServer((req, res) => { seen.push(req.headers.referer || ''); res.end(); });
  await new Promise(r => spy.listen(0, '127.0.0.1', r));
  t.after(() => spy.close());
  const img = `<img referrerpolicy="unsafe-url" src="http://127.0.0.1:${spy.address().port}/x.png">`;
  const { page } = await canvas(t, DESIGN('Welcome', img));
  await page.waitForTimeout(500);
  assert.ok(seen.length > 0, 'the image was asked for');
  assert.ok(seen.every(r => !r.includes('k=')), `referrers: ${seen}`);
  assert.equal(new URL(page.url()).searchParams.get('k'), null);
  await page.reload();
  await page.locator('.frame iframe').nth(1).waitFor();
});

test('click an element to comment: a pin on it, its thread beside the pin, Reply and Resolve', async t => {
  const { page, mallee } = await canvas(t);
  const comments = () => JSON.parse(mallee(['design', 'comments', 'app/home', '--json']));
  const h1 = await inFrame(page, 'home', 'h1').boundingBox();
  await page.mouse.move(h1.x + 10, h1.y + h1.height / 2);
  await page.locator('.hover').waitFor();
  await page.mouse.down(); await page.mouse.up();
  await page.locator('.thread textarea').fill('Warmer, and bigger?');
  await page.locator('.thread [data-send]').click();
  await page.locator('.pin').waitFor();
  assert.deepEqual(comments().map(c => [c.frame, c.by, c.text, c.detached]), [['home', 'you', 'Warmer, and bigger?', false]]);
  assert.match(mallee(['design', 'path', 'app/home']) && require('node:fs').readFileSync(mallee(['design', 'path', 'app/home']).trim(), 'utf8'), /<h1 data-c="c1">/);
  // the pin on the heading's top right, the thread just beside it
  const [pin, th, h] = [await page.locator('.pin').boundingBox(), await page.locator('.thread').boundingBox(), await inFrame(page, 'home', 'h1').boundingBox()];
  assert.ok(Math.abs(pin.x + pin.width / 2 - (h.x + h.width)) < 2 && Math.abs(pin.y + pin.height / 2 - h.y) < 2, 'pin on its element');
  assert.ok(th.x > pin.x + pin.width - 2 && Math.abs(th.y - pin.y) < 4, 'thread beside its pin');
  // an agent answers: it shows in the open thread as it lands
  mallee(['design', 'reply', 'app/home', '1', 'Done:', 'warmer', 'orange', '--by', 'codex']);
  await page.locator('.thread .cm', { hasText: 'warmer orange' }).waitFor();
  await page.locator('.thread textarea').fill('Thanks');
  await page.locator('.thread [data-send]').click();
  await page.locator('.thread .cm').nth(2).waitFor();
  assert.deepEqual(comments().map(c => [c.by, c.text]), [['you', 'Warmer, and bigger?'], ['codex', 'Done: warmer orange'], ['you', 'Thanks']]);
  assert.equal(await page.locator('.pin').textContent(), '3');
  await page.locator('.thread [data-resolve]').click();
  await page.locator('.pin').waitFor({ state: 'detached' });
  assert.deepEqual(comments(), []);
});

test("a comment whose element an agent took away stays on its frame, detached", async t => {
  const { page, save, mallee } = await canvas(t);
  await page.waitForTimeout(1500); // the live stream's first stamp
  const p = await inFrame(page, 'settings', 'p').boundingBox();
  await page.mouse.click(p.x + 5, p.y + 5);
  await page.locator('.thread textarea').fill('Louder');
  await page.keyboard.press('ControlOrMeta+Enter');
  await page.locator('.pin').waitFor();
  const on = await page.locator('.pin').boundingBox();
  save(DESIGN('Welcome').replace('<p>Quiet</p>', '<h2>Loud</h2>'));
  await page.locator('.pin.gone').waitFor();
  const [gone, frame] = [await page.locator('.pin.gone').boundingBox(), await page.locator('.frame[data-name="settings"]').boundingBox()];
  assert.ok(gone.x > frame.x + frame.width && gone.y < frame.y + 40 && gone.x !== on.x, 'beside its frame, top right');
  assert.deepEqual(JSON.parse(mallee(['design', 'comments', 'app/home', '--json'])).map(c => [c.frame, c.detached]), [['settings', true]]);
  await page.locator('.pin.gone').click();
  assert.match(await page.locator('.thread').textContent(), /Louder.*gone from the design/);
});

test('a comment is made on the version you clicked: never on another element, and never in a table the browser reads differently', async t => {
  const table = '<table><tr><td><div class="cell">A cell</div></td></tr></table>';
  const { page, save, mallee } = await canvas(t, DESIGN('Welcome', table));
  const comments = () => JSON.parse(mallee(['design', 'comments', 'app/home', '--json']));
  await page.waitForTimeout(1500);
  // clicked, then an agent puts an element before it: refused, and the text comes along to the next click
  const p = await inFrame(page, 'settings', 'p').boundingBox();
  await page.mouse.click(p.x + 5, p.y + 5);
  await page.locator('.thread textarea').fill('Louder');
  save(DESIGN('Welcome', table).replace('<p>Quiet</p>', '<h2>New</h2><p>Quiet</p>'));
  await page.locator('#state', { hasText: 'v2' }).waitFor();
  await page.locator('.thread [data-send]').click();
  await page.locator('.toast', { hasText: 'click the element again' }).waitFor();
  assert.deepEqual(comments(), []);
  const q = await inFrame(page, 'settings', 'p').boundingBox();
  await page.mouse.click(q.x + 5, q.y + 5);
  assert.equal(await page.locator('.thread textarea').inputValue(), 'Louder');
  await page.locator('.thread [data-send]').click();
  await page.locator('.pin').waitFor();
  assert.match(require('node:fs').readFileSync(mallee(['design', 'path', 'app/home']).trim(), 'utf8'), /<p data-c="c1">Quiet/);
  // the browser's <tbody> is not in the text: refused, nothing marked
  const cell = await inFrame(page, 'settings', '.cell').boundingBox();
  await page.mouse.click(cell.x + 5, cell.y + 5);
  await page.locator('.thread textarea').fill('Wider');
  await page.locator('.thread [data-send]').click();
  await page.locator('.toast', { hasText: '<tbody>' }).waitFor();
  assert.equal(comments().length, 1);
});

test('threads whose elements are gone sit one under another on their frame', async t => {
  const { page, save, mallee } = await canvas(t);
  await page.waitForTimeout(1500);
  for (const sel of ['h1', 'img']) {
    const v = await page.locator('#state').textContent();
    const b = await inFrame(page, 'home', sel).boundingBox();
    await page.mouse.click(b.x + 2, b.y + 2);
    await page.locator('.thread textarea').fill(`on ${sel}`);
    await page.locator('.thread [data-send]').click();
    await page.locator('#state').filter({ hasNotText: v }).waitFor();
    await page.keyboard.press('Escape');
  }
  await page.locator('.pin').nth(1).waitFor();
  save(DESIGN('Welcome').replace(/<h1>.*<\/section>\n<section data-frame="settings">/s, '<p>gone</p></section>\n<section data-frame="settings">'));
  await page.locator('.pin.gone').nth(1).waitFor();
  const [a, b] = [await page.locator('.pin.gone').nth(0).boundingBox(), await page.locator('.pin.gone').nth(1).boundingBox()];
  assert.ok(Math.abs(a.x - b.x) < 1 && b.y - a.y > 20, `apart: ${JSON.stringify([a, b])}`);
  assert.deepEqual(JSON.parse(mallee(['design', 'comments', 'app/home', '--json'])).map(c => c.detached), [true, true]);
});
