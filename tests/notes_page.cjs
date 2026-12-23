// With Playwright and Chromium available, run node tests/notes_page.cjs <mallee binary>
const assert = require('node:assert/strict');
const { execFileSync, spawn } = require('node:child_process');
const { mkdtempSync, rmSync } = require('node:fs');
const { createServer } = require('node:http');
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

test('threads on repeated words stay under their own lines and resolve independently', async t => {
  const binary = resolve(process.argv[2]);
  const cwd = mkdtempSync(join(tmpdir(), 'mallee-notes-'));
  const opts = { cwd, env: { PATH: process.env.PATH, HOME: cwd, XDG_CONFIG_HOME: join(cwd, 'config') } };
  const slug = 'qa/threads';
  const read = () => JSON.parse(execFileSync(binary, ['notes', 'read', slug, '--json'], opts));
  execFileSync('git', ['init', '-q'], opts);
  const dot = '![dot](data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==)';
  execFileSync(binary, ['notes', 'write', slug], { ...opts, input: `Intro.\n\n- One\n- Two ${dot}\n\nTwo again.\n\nLast line.\n` });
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
  const again = page.locator('.ql-editor p').nth(1);
  const [two, th, next] = [await box(page.locator('.ql-editor li').nth(1)), await box(thread), await box(again)];
  assert.ok(th.y >= two.y + two.height, 'the thread is under its line');
  assert.ok(next.y >= th.y + th.height, 'the text below makes room for it');
  await again.click({ clickCount: 2, position: { x: 10, y: 12 } });
  await page.locator('.ql-comment').click();
  await page.locator('#newComment').fill('Why again?');
  await page.locator('#sendComment').click();
  await page.locator('.cm').nth(1).waitFor();
  await page.reload();
  await page.locator('.cm').nth(1).waitFor();
  assert.deepEqual(await thread.locator('q').allTextContents(), ['Two', 'Two']);
  const second = thread.filter({ hasText: 'Why again?' });
  const line = await box(again), card = await box(second), last = await box(page.locator('.ql-editor p').last());
  assert.ok(card.y >= line.y + line.height && last.y >= card.y + card.height, 'the second thread fits under its own line');
  await second.getByText('Reply', { exact: true }).click();
  await second.locator('textarea').fill('Because three is too many');
  await second.locator('[data-send]').click();
  await second.locator('.cm').nth(1).waitFor();
  assert.deepEqual(read().comments.map(c => [c.quote, c.text]), [['Two', 'Why two?'], ['Two', 'Why again?'], ['Two', 'Because three is too many']]);
  await second.locator('[data-resolve]').click();
  await second.waitFor({ state: 'detached' });
  assert.deepEqual(read().comments.map(c => c.text), ['Why two?']);
  await thread.locator('[data-resolve]').click();
  await thread.waitFor({ state: 'detached' });
  assert.deepEqual(read().comments, []);
});

test('the newer version bar keeps an open diff or dismissal until the next version, preserving unsaved text', async t => {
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
  await page.waitForFunction('stamp');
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
  // A change elsewhere makes the live stream check this same version again.
  const recheck = async body => {
    const checked = page.waitForEvent('requestfinished', r => r.url().includes('/api/note?'));
    execFileSync(binary, ['notes', 'write', 'qa/other'], { ...opts, input: body });
    await checked;
    await page.evaluate(() => new Promise(requestAnimationFrame));
  };
  await page.locator('#showChanges').click();
  await recheck('One');
  const open = await page.locator('#newer .diff').isVisible();
  await page.locator('#hideNewer').click();
  await recheck('Two');
  assert.deepEqual({ open, dismissed: !await page.locator('#newer').isVisible() }, { open: true, dismissed: true });
  // saved from the older version: refused, theirs or mine offered, and a later write draws over neither
  await page.keyboard.press('ControlOrMeta+s');
  await page.locator('#keepMine').waitFor();
  write('Alpha.\n\nEpsilon.\n');
  await page.locator('#newer').waitFor();
  await page.locator('#showChanges').click();
  assert.deepEqual(await page.locator('.diff div').allTextContents(), ['+ Epsilon.', '− Gamma.']);
  assert.equal(await page.locator('.ql-editor').textContent(), 'Alpha. MineGamma.');
  assert.equal(await page.locator('#keepMine').isVisible(), true);
});

test('Restore brings an old version back as a new one, unless the note moved on since the page read it', async t => {
  const binary = resolve(process.argv[2]);
  const cwd = mkdtempSync(join(tmpdir(), 'mallee-notes-'));
  const opts = { cwd, env: { PATH: process.env.PATH, HOME: cwd, XDG_CONFIG_HOME: join(cwd, 'config') } };
  const slug = 'qa/restore';
  const write = body => execFileSync(binary, ['notes', 'write', slug, '--by', 'codex'], { ...opts, input: body });
  const read = () => {
    const { note } = JSON.parse(execFileSync(binary, ['notes', 'read', slug, '--json'], opts));
    return [note.version, note.by, note.body.trim()];
  };
  execFileSync('git', ['init', '-q'], opts);
  write('Alpha.\n');
  write('Beta.\n');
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
  // still: no live stream, so the page does not learn of the write below before Restore is pressed
  await page.goto(`${value.split(' ')[2]}&still`);
  await page.locator('#historyBtn').click();
  await page.locator('[data-ver="1"]').click();
  await page.locator('#restore').click();
  await page.locator('.toast', { hasText: 'Version 1 restored' }).waitFor();
  await page.locator('.ql-editor', { hasText: 'Alpha.' }).waitFor();
  assert.deepEqual(read(), [3, 'you', 'Alpha.']);
  await page.locator('[data-ver="2"]').click();
  await page.locator('#restore').waitFor();
  write('Gamma.\n');
  await page.locator('#restore').click();
  await page.locator('.toast', { hasText: 'nothing was restored' }).waitFor();
  // the newer text is shown, and still the note's
  await page.locator('.ql-editor', { hasText: 'Gamma.' }).waitFor();
  assert.deepEqual(read(), [4, 'codex', 'Gamma.']);
});

test('a note runs nothing and loads nothing from outside, and the key stays out of the address', async t => {
  const binary = resolve(process.argv[2]);
  const cwd = mkdtempSync(join(tmpdir(), 'mallee-notes-'));
  const opts = { cwd, env: { PATH: process.env.PATH, HOME: cwd, XDG_CONFIG_HOME: join(cwd, 'config') } };
  // another program's address: whatever the page asks of it is written down
  const asked = [];
  const outside = createServer((q, r) => { asked.push(q.url); r.end(); });
  await new Promise(done => outside.listen(0, '127.0.0.1', done));
  const at = `http://127.0.0.1:${outside.address().port}`;
  const slug = 'qa/outside';
  const dot = 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==';
  execFileSync('git', ['init', '-q'], opts);
  execFileSync(binary, ['notes', 'write', slug], { ...opts, input: `Before.

<img src="x" onerror="window.ran = 'img'"> <script>window.ran = 'script'</script> [press](javascript:window.ran='link')

<svg onload="window.ran = 'svg'"><a href="javascript:window.ran='svg link'"><text>Drawn</text></a></svg>

![far](${at}/picture.png) ![dot](${dot}) [shop](${at}/shop)

<iframe src="${at}/frame"></iframe>

| Kettle | 40 |
| --- | --- |
| Cup | 9 |

After.
` });
  const browser = await chromium.launch();
  const server = spawn(binary, ['notes', 'open', slug, '--no-browser'], { ...opts, stdio: ['ignore', 'pipe', 'inherit'] });
  t.after(async () => {
    server.kill();
    outside.close();
    await browser.close();
    rmSync(cwd, { recursive: true, force: true });
  });
  const { value } = await createInterface({ input: server.stdout })[Symbol.asyncIterator]().next();
  const page = await browser.newPage();
  page.setDefaultTimeout(4000);
  await page.goto(value.split(' ')[2]);
  const drawn = page.locator('.ql-editor');
  const looks = async () => {
    await drawn.getByText('After.').waitFor();
    await page.waitForTimeout(500);
    assert.equal(await page.evaluate(() => window.ran), undefined);
    assert.equal(await drawn.locator('script, svg, [onerror], [onload], [href^="javascript:"]').count(), 0);
    // what is the note's own is drawn as before
    assert.equal(await drawn.locator('td').count(), 4);
    assert.equal(await drawn.locator(`img[src="${dot}"]`).evaluate(i => i.naturalWidth), 1);
    assert.equal(await drawn.getByText('shop', { exact: true }).getAttribute('href'), `${at}/shop`);
    assert.deepEqual(asked, []);
    assert.doesNotMatch(page.url(), /k=/);
  };
  await looks();
  await page.reload();
  await looks();
  // every note, this one again, and back: none of them has it either
  await page.keyboard.press('Escape');
  await page.locator('#home').waitFor();
  assert.doesNotMatch(page.url(), /k=/);
  await page.locator(`[data-open="${slug}"]`).click();
  await looks();
  await page.goBack();
  await page.locator('#home').waitFor();
  assert.doesNotMatch(page.url(), /k=/);
});
