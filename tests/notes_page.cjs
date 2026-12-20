// With Playwright and Chromium available, run node tests/notes_page.cjs <mallee binary>
const assert = require('node:assert/strict');
const { execFileSync, spawn } = require('node:child_process');
const { mkdtempSync, rmSync } = require('node:fs');
const { tmpdir } = require('node:os');
const { join, resolve } = require('node:path');
const { createInterface } = require('node:readline');
const { test } = require('node:test');
const { chromium } = require('playwright');

test('the floating Comment action quotes the selection without editing the note', async t => {
  const binary = resolve(process.argv[2]);
  const cwd = mkdtempSync(join(tmpdir(), 'mallee-notes-'));
  const opts = { cwd, env: { PATH: process.env.PATH, HOME: cwd, XDG_CONFIG_HOME: join(cwd, 'config') } };
  const slug = 'qa/selection';
  const read = () => JSON.parse(execFileSync(binary, ['notes', 'read', slug, '--json'], opts));
  execFileSync('git', ['init', '-q'], opts);
  execFileSync(binary, ['notes', 'write', slug], { ...opts, input: 'First\u00a0paragraph.\n\n- [x] Saved\n- [ ] Open\n' });
  const before = read();
  const browser = await chromium.launch();
  const server = spawn(binary, ['notes', 'open', slug, '--no-browser'], { ...opts, stdio: ['ignore', 'pipe', 'inherit'] });
  t.after(async () => {
    server.kill();
    await browser.close();
    rmSync(cwd, { recursive: true, force: true });
  });
  const lines = createInterface({ input: server.stdout });
  const { value } = await lines[Symbol.asyncIterator]().next();
  const page = await browser.newPage();
  page.setDefaultTimeout(4000);
  await page.goto(value.split(' ')[2]);
  await page.locator('#commentsBtn').click();
  const field = page.locator('#newComment');
  for (const key of ['click', 'Space', 'Enter']) {
    const submit = key === 'Enter';
    await page.locator('.ql-editor p').first().click({ clickCount: submit ? 3 : 2, position: { x: 10, y: 12 } });
    const button = page.locator('.ql-comment');
    await button.waitFor({ state: 'visible' });
    if (key === 'click') await button.click();
    else await button.press(key);
    assert.equal(await field.isVisible(), true, key);
    assert.equal(await field.evaluate(el => el === document.activeElement), true);
    assert.equal(await button.isVisible(), false);
    assert.equal(await page.locator('#composer q').textContent(), submit ? 'First paragraph.' : 'First');
    assert.deepEqual(read(), before);
    if (!submit) await page.locator('#cancelComment').click();
  }
  await field.fill('Check this');
  await page.locator('#sendComment').click();
  await page.locator('[data-card]').waitFor();
  await page.reload();
  assert.equal(await page.locator('.thread q').textContent(), 'First paragraph.');
  const { note, comments } = read();
  assert.deepEqual(note, before.note);
  assert.deepEqual(comments.map(c => [c.quote, c.text]), [['First paragraph.', 'Check this']]);
});

test('a comment is a thread under its line, with Reply and Resolve', async t => {
  const binary = resolve(process.argv[2]);
  const cwd = mkdtempSync(join(tmpdir(), 'mallee-notes-'));
  const opts = { cwd, env: { PATH: process.env.PATH, HOME: cwd, XDG_CONFIG_HOME: join(cwd, 'config') } };
  const slug = 'qa/threads';
  const read = () => JSON.parse(execFileSync(binary, ['notes', 'read', slug, '--json'], opts));
  execFileSync('git', ['init', '-q'], opts);
  execFileSync(binary, ['notes', 'write', slug], { ...opts, input: 'Intro.\n\n- One\n- Two\n\nLast line.\n' });
  execFileSync(binary, ['notes', 'comment', slug, '--quote', 'Two', 'Why two?'], opts);
  const browser = await chromium.launch();
  const server = spawn(binary, ['notes', 'open', slug, '--no-browser'], { ...opts, stdio: ['ignore', 'pipe', 'inherit'] });
  t.after(async () => {
    server.kill();
    await browser.close();
    rmSync(cwd, { recursive: true, force: true });
  });
  const { value } = await createInterface({ input: server.stdout })[Symbol.asyncIterator]().next();
  const page = await browser.newPage();
  page.setDefaultTimeout(4000);
  await page.goto(value.split(' ')[2]);
  const thread = page.locator('.thread');
  await thread.waitFor();
  const box = async l => (await l.boundingBox());
  const [two, th, last] = [await box(page.locator('.ql-editor li').nth(1)), await box(thread), await box(page.locator('.ql-editor p').last())];
  assert.ok(th.y >= two.y + two.height, 'the thread is under its line');
  assert.ok(last.y >= th.y + th.height, 'the text below makes room for it');
  await thread.getByText('Reply', { exact: true }).click();
  await thread.locator('textarea').fill('Because three is too many');
  await thread.locator('[data-send]').click();
  await page.locator('.cm').nth(1).waitFor();
  assert.deepEqual(read().comments.map(c => [c.quote, c.text]), [['Two', 'Why two?'], ['Two', 'Because three is too many']]);
  await page.locator('.thread [data-resolve]').click();
  await thread.waitFor({ state: 'detached' });
  assert.deepEqual(read().comments, []);
});

test('a newer version saved while you read shows a bar with its changes, and keeps your unsaved text', async t => {
  const binary = resolve(process.argv[2]);
  const cwd = mkdtempSync(join(tmpdir(), 'mallee-notes-'));
  const opts = { cwd, env: { PATH: process.env.PATH, HOME: cwd, XDG_CONFIG_HOME: join(cwd, 'config') } };
  const slug = 'qa/newer';
  const write = body => execFileSync(binary, ['notes', 'write', slug, '--by', 'codex'], { ...opts, input: body });
  execFileSync('git', ['init', '-q'], opts);
  write('Alpha.\n\nBeta.\n');
  const browser = await chromium.launch();
  const server = spawn(binary, ['notes', 'open', slug, '--no-browser'], { ...opts, stdio: ['ignore', 'pipe', 'inherit'] });
  t.after(async () => {
    server.kill();
    await browser.close();
    rmSync(cwd, { recursive: true, force: true });
  });
  const { value } = await createInterface({ input: server.stdout })[Symbol.asyncIterator]().next();
  const page = await browser.newPage();
  page.setDefaultTimeout(6000);
  await page.goto(value.split(' ')[2]);
  await page.locator('.ql-editor').waitFor();
  await page.waitForTimeout(1500); // the live stream's first stamp
  // nothing unsaved: the newer text is taken in, and the bar shows what changed
  write('Alpha.\n\nGamma.\n');
  await page.locator('#newer').waitFor();
  assert.match(await page.locator('#newer').textContent(), /codex saved a newer version/);
  assert.equal(await page.locator('.ql-editor').textContent(), 'Alpha.Gamma.');
  await page.locator('#showChanges').click();
  assert.deepEqual(await page.locator('.diff div').allTextContents(), ['+ Gamma.', '− Beta.']);
  await page.locator('#hideNewer').click();
  // text not yet saved: left as it is, and the bar says so
  await page.locator('.ql-editor p').first().click();
  await page.keyboard.press('End');
  await page.keyboard.type(' Mine');
  await page.evaluate('clearTimeout(saveTimer)');
  write('Alpha.\n\nDelta.\n');
  await page.locator('#newer').waitFor();
  assert.match(await page.locator('#newer').textContent(), /your unsaved text is kept/);
  assert.equal(await page.locator('.ql-editor').textContent(), 'Alpha. MineGamma.');
  // saved from the older version: refused, theirs or mine offered, and a later write draws over neither
  await page.keyboard.press('ControlOrMeta+s');
  await page.locator('#keepMine').waitFor();
  write('Alpha.\n\nEpsilon.\n');
  await page.waitForTimeout(2500);
  assert.equal(await page.locator('.ql-editor').textContent(), 'Alpha. MineGamma.');
  assert.equal(await page.locator('#keepMine').isVisible(), true);
});
