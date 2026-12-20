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
  return { page, save };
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
