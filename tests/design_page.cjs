// With Playwright and Chromium available, run node tests/design_page.cjs <mallee binary>
const assert = require('node:assert/strict');
const { execFileSync, spawn } = require('node:child_process');
const { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = require('node:fs');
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
async function canvas(t, html = DESIGN('Welcome'), drawn = 2) {
  const binary = resolve(process.argv[2]);
  const cwd = mkdtempSync(join(tmpdir(), 'mallee-design-'));
  const opts = { cwd, env: { PATH: process.env.PATH, TMUX_TMPDIR: cwd, MALLEE_MUX_TMUX_SOCKET: join(cwd,"test.sock"), HOME: cwd, XDG_CONFIG_HOME: join(cwd, 'config') } };
  execFileSync('git', ['init', '-q'], opts);
  const file = execFileSync(binary, ['design', 'path', 'app/home'], opts).toString().trim();
  const save = html => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, html); };
  save(html);
  execFileSync(binary, ['design', 'list'], opts); // taken in: version 1
  const browser = await chromium.launch({channel: process.env.MALLEE_CHROME_CHANNEL});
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
  if (drawn) await page.locator('.frame iframe').nth(drawn - 1).waitFor();
  else await page.locator('#empty').waitFor();
  return { page, save, cwd, file, mallee: args => execFileSync(binary, args, opts).toString() };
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
  await page.keyboard.press('c');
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
  await page.keyboard.press('c');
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
  await page.locator('[data-tool="comment"]').click();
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
  await page.keyboard.press('c');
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

test('the toolbar: a tool by its button or key; select an element, or a frame by its name, and Copy as HTML', async t => {
  const { page } = await canvas(t, DESIGN('Welcome').replace('<p>Quiet</p>', '<p data-c="c9" class="q">Quiet</p>') + '<style>.q { color: rgb(0, 0, 255) }</style>\n');
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  const on = () => page.locator('.tools button.on').getAttribute('data-tool');
  assert.equal(await on(), 'select');
  for (const [key, tool] of [['h', 'pan'], ['f', 'frame'], ['t', 'text'], ['c', 'comment'], ['v', 'select']]) {
    await page.keyboard.press(key);
    assert.equal(await on(), tool);
  }
  await page.locator('[data-tool="pan"]').click();
  assert.equal(await on(), 'pan');
  const p = await inFrame(page, 'settings', 'p').boundingBox();
  await page.mouse.click(p.x + 5, p.y + 5);
  assert.equal(await page.locator('.pick').count(), 0, 'the pan tool picks nothing');
  assert.equal(await page.locator('#copy').isDisabled(), true);
  await page.keyboard.press('v');
  await page.mouse.click(p.x + 5, p.y + 5);
  const pick = await page.locator('.pick').boundingBox();
  assert.ok(Math.abs(pick.x - p.x) < 2 && Math.abs(pick.width - p.width) < 2, 'its outline on it');
  await page.locator('#copy').click();
  await page.locator('.toast', { hasText: 'Copied as HTML' }).waitFor();
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  // the styles before it and after it, where they were: what comes later wins in CSS
  assert.match(copied, /^<style>[^]*h1, \.top \{ color: rgb\(255, 0, 0\) \}[^]*<\/style>\n<p class="q">Quiet<\/p>\n<style>\.q \{ color: rgb\(0, 0, 255\) \}<\/style>\n$/);
  assert.doesNotMatch(copied, /data-c|data-mallee|Content-Security/);
  // a frame by its name; ⌘C copies it
  await page.locator('.frame[data-name="home"] .name b').click();
  await page.keyboard.press('ControlOrMeta+c');
  await page.locator('.toast', { hasText: 'Copied as HTML' }).nth(1).waitFor();
  const frame = await page.evaluate(() => navigator.clipboard.readText());
  assert.match(frame, /<section data-frame="home"><h1>Welcome<\/h1><img src="x">/);
  // nothing in it would run where it is pasted
  assert.doesNotMatch(frame, /<script|onerror/);
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('.pick').count(), 0);
});

test('text: click a text to edit it in place, saved as a new version; refused once the design moved on', async t => {
  const { page, save, file } = await canvas(t);
  await page.waitForTimeout(1500);
  await page.keyboard.press('t');
  const h1 = await inFrame(page, 'home', 'h1').boundingBox();
  await page.mouse.click(h1.x + 5, h1.y + 5);
  const ed = page.locator('.edit');
  assert.equal(await ed.inputValue(), 'Welcome');
  // over its element, in its own colour
  const b = await ed.boundingBox();
  assert.ok(Math.abs(b.x - h1.x) < 2 && Math.abs(b.y - h1.y) < 2 && Math.abs(b.width - h1.width) < 2, 'over it');
  assert.equal(await ed.evaluate(e => getComputedStyle(e).color), 'rgb(255, 0, 0)');
  await ed.fill('Good <morning>');
  await page.keyboard.press('Enter');
  await inFrame(page, 'home', 'h1').filter({ hasText: 'Good <morning>' }).waitFor();
  assert.match(await page.locator('#state').textContent(), /^v2 by you/);
  assert.match(readFileSync(file, 'utf8'), /<h1>Good &lt;morning&gt;<\/h1>/);
  // an element holding elements is not edited here
  const home = await page.locator('.frame[data-name="home"]').boundingBox();
  await page.mouse.click(home.x + 20, home.y + home.height - 20);
  await page.locator('.toast', { hasText: 'holding text alone' }).waitFor();
  assert.equal(await ed.count(), 0);
  // the design moved on while typing: refused, the file as the agent left it
  const p = await inFrame(page, 'settings', 'p').boundingBox();
  await page.mouse.click(p.x + 5, p.y + 5);
  await ed.fill('Loud');
  save(DESIGN('Moved'));
  await page.locator('#state', { hasText: 'v3' }).waitFor();
  await page.keyboard.press('Enter');
  await page.locator('.toast', { hasText: 'changed while you typed' }).waitFor();
  assert.doesNotMatch(readFileSync(file, 'utf8'), /Loud/);
  // Esc leaves it as it was
  await page.mouse.click(p.x + 5, p.y + 5);
  await ed.fill('Never');
  await page.keyboard.press('Escape');
  await page.waitForTimeout(300);
  assert.equal(await ed.count(), 0);
  assert.match(await page.locator('#state').textContent(), /^v3 by file/);
});

test('frame: drag a box on the canvas, name it, and it is a frame of the design', async t => {
  const { page, file } = await canvas(t);
  await page.keyboard.press('f');
  const home = await page.locator('.frame[data-name="home"]').boundingBox(), z = home.width / 800;
  await page.mouse.move(home.x, home.y + home.height + 50 * z);
  await page.mouse.down();
  await page.mouse.move(home.x + 200 * z, home.y + home.height + 100 * z, { steps: 4 });
  await page.mouse.move(home.x + 400 * z, home.y + home.height + 250 * z, { steps: 4 });
  await page.mouse.up();
  const input = page.locator('.ask input');
  assert.equal(await input.inputValue(), 'frame-1');
  await input.fill('two words');
  await page.keyboard.press('Enter');
  await page.locator('.ask [role=alert]', { hasText: 'one word' }).waitFor();
  await input.fill('card');
  await page.keyboard.press('Enter');
  const card = page.locator('.frame[data-name="card"]');
  await card.waitFor();
  const header = readFileSync(file, 'utf8').split('-->')[0];
  const [w, h, x, y] = header.match(/^card (\d+)x(\d+) at (-?\d+),(-?\d+)$/m).slice(1).map(Number);
  assert.ok(Math.abs(w - 400) <= 1 && Math.abs(h - 200) <= 1 && Math.abs(x) <= 1 && Math.abs(y - 650) <= 1, header);
  assert.match(readFileSync(file, 'utf8'), /<section data-frame="card"><\/section>\n$/);
  const c = await card.boundingBox();
  assert.ok(Math.abs(c.x - home.x) < 2 && Math.abs(c.y - (home.y + 650 * z)) < 2, 'drawn where it was dragged');
  assert.equal(await page.locator('.draft, .ask').count(), 0);
});

test('which agent is editing which frame, from its thread', async t => {
  const { page, save, cwd, file } = await canvas(t);
  // a claude conversation in this repository that edited the settings frame a moment ago
  const real = execFileSync('git', ['rev-parse', '--show-toplevel'], { cwd }).toString().trim();
  const dir = join(cwd, '.claude', 'projects', real.replace(/[^A-Za-z0-9]/g, '-'));
  mkdirSync(dir, { recursive: true });
  const at = new Date().toISOString(), edited = DESIGN('Welcome').replace('<p>Quiet</p>', '<p>Quiet</p><p>Louder now</p>');
  writeFileSync(join(dir, 'a1b2c3d4-0000-4000-8000-000000000000.jsonl'), [
    { type: 'user', timestamp: at, cwd: real, message: { role: 'user', content: 'make settings louder' } },
    { type: 'assistant', timestamp: at, cwd: real, message: { id: 'm1', role: 'assistant', content: [
      { type: 'tool_use', id: 'c1', name: 'Edit', input: { file_path: file, old_string: '<p>Quiet</p>', new_string: '<p>Quiet</p><p>Louder now</p>' } }] } },
  ].map(l => JSON.stringify(l)).join('\n') + '\n');
  save(edited);
  const on = page.locator('.frame.editing');
  await on.waitFor();
  assert.deepEqual(await on.evaluateAll(fs => fs.map(f => f.dataset.name)), ['settings']);
  assert.match(await page.locator('.frame[data-name="settings"] .name .ed').textContent(), /claude a1b2c3d4 · just now/);
  assert.equal(await page.locator('.frame[data-name="home"] .name .ed').count(), 0);
});

test('a click while a newer drawing loads is on the version shown: refused, never another element written', async t => {
  // the newer drawing's image answers only when let go
  let release;
  const held = new Promise(r => { release = r; });
  const slow = require('node:http').createServer(async (req, res) => { await held; res.end(); });
  await new Promise(r => slow.listen(0, '127.0.0.1', r));
  t.after(() => { release(); slow.close(); });
  const { page, save, file } = await canvas(t);
  await page.waitForTimeout(1500);
  await page.keyboard.press('t');
  save(DESIGN('Welcome').replace('<h1>', `<h1>Inserted</h1><img src="http://127.0.0.1:${slow.address().port}/slow.png"><h1>`));
  await page.locator('#state', { hasText: 'v2' }).waitFor();
  await page.locator('.frame[data-name="home"] iframe.next').waitFor({ state: 'attached' });
  // the old drawing's heading, still on show
  const h1 = await inFrame(page, 'home', 'h1').boundingBox();
  await page.mouse.click(h1.x + 5, h1.y + 5);
  assert.equal(await page.locator('.edit').inputValue(), 'Welcome');
  await page.locator('.edit').fill('Edited');
  await page.keyboard.press('Enter');
  await page.locator('.toast', { hasText: 'changed while you typed' }).waitFor();
  assert.match(readFileSync(file, 'utf8'), /<h1>Inserted<\/h1>.*<h1>Welcome<\/h1>/s);
});

test('a design with no frames yet is given its first by the frame tool', async t => {
  const { page, file } = await canvas(t, '<p>Notes for a page</p>\n', 0);
  await page.keyboard.press('f');
  await page.mouse.move(300, 200);
  await page.mouse.down();
  await page.mouse.move(500, 400, { steps: 5 });
  await page.mouse.up();
  await page.locator('.ask input').fill('first');
  await page.keyboard.press('Enter');
  await page.locator('.frame[data-name="first"] iframe').waitFor();
  assert.equal(await page.locator('#empty').isHidden(), true);
  assert.match(readFileSync(file, 'utf8'), /^<!--\nfirst \d+x\d+ at -?\d+,-?\d+\n-->\n<p>Notes for a page<\/p>\n<section data-frame="first"><\/section>\n$/);
});
