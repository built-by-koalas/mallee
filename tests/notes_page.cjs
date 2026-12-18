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
    assert.equal(await page.locator('#panel q').textContent(), submit ? 'First paragraph.' : 'First');
    assert.deepEqual(read(), before);
    if (!submit) await page.locator('#cancelComment').click();
  }
  await field.fill('Check this');
  await page.locator('#sendComment').click();
  await page.locator('[data-card]').waitFor();
  await page.reload();
  await page.locator('#commentsBtn').click();
  assert.equal(await page.locator('[data-card] q').textContent(), 'First paragraph.');
  const { note, comments } = read();
  assert.deepEqual(note, before.note);
  assert.deepEqual(comments.map(c => [c.quote, c.text]), [['First paragraph.', 'Check this']]);
});
