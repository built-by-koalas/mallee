// node design/build.mjs: writes the koala artwork into the repository. Needs rsvg-convert, magick and iconutil; CI does not run this.
import assert from 'node:assert/strict';
import {mkdirSync, mkdtempSync, writeFileSync, copyFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {execFileSync} from 'node:child_process';
import {gzipSync} from 'node:zlib';
import {fileURLToPath} from 'node:url';
import * as K from './koala-set.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const write = (f, d) => { mkdirSync(root + f.replace(/[^/]*$/, ''), {recursive: true}); writeFileSync(root + f, d); };
const png = (svg, px, f) => { mkdirSync(root + f.replace(/[^/]*$/, ''), {recursive: true}); execFileSync('rsvg-convert', ['-w', px, '-h', px, '-o', root + f], {input: svg}); };
const {svg, big, small, BOX, TILE} = K, Q = '0 0 16 16';

// the loops close, and rest is the drawing itself
for (const m of ['idle', 'think']) assert.equal(big({mode: m, t: 0}).includes('opacity="0.38"'), false);
assert.equal(big({mode: 'idle', t: 0}), big({mode: 'idle', t: K.IDLE}));
assert.equal(big({mode: 'think', t: K.waveEnd(3), waves: 3}), big());
assert.ok(K.lid(.87 * K.IDLE)[0] > .99 && K.lid(.93 * K.IDLE)[0] > .99 && K.lid(.90 * K.IDLE)[0] < .01);
assert.ok(Math.abs(K.tile('r', 2, 1, 'think', 3 * 75 + .45 * 1800)[0] - .38) < .001);

// README and iPhone marks
const darkMark = svg(BOX, big());
const lightMark = svg(BOX, big({edge: 1.8}));
write('design/mallee-mark.svg', darkMark);
write('design/mallee-mark-light.svg', lightMark);
write('ios/Mallee/Assets.xcassets/Mark.imageset/mark-dark.svg', darkMark);
write('ios/Mallee/Assets.xcassets/Mark.imageset/mark-light.svg', lightMark);

// icons. The original from 48 points, the small one under it.
const round = (px, margin, r) => `<rect x="${margin}" y="${margin}" width="${px - 2 * margin}" height="${px - 2 * margin}" rx="${r}" fill="${TILE}"/>`;
const at = (box, body, x, w) => `<svg x="${x}" y="${x}" width="${w}" height="${w}" viewBox="${box}">${body}</svg>`;
function icon({px, pt = px, margin = 0, r = 0, bare = false, pal, w = .74}) {   // .737 of the tile: the page's own proportion
  const tile = 1024 - 2 * margin, sm = pt < 48, width = tile * (sm ? .84 : w * 92 / 88.4), x = (1024 - width) / 2;
  return svg('0 0 1024 1024', (bare ? '' : round(1024, margin, r)) + (sm ? at(Q, small({pal}), x, width) : at(BOX, big({pal}), x, width)));
}

const mac = (px, pt) => icon({px, pt, margin: 100, r: 185});
const tmp = mkdtempSync(join(tmpdir(), 'mallee-icon-'));
try {
  const iconset = join(tmp, 'Mallee.iconset');
  mkdirSync(iconset);
  for (const s of [16, 32, 128, 256, 512]) for (const x of [1, 2]) {
    execFileSync('rsvg-convert', ['-w', s * x, '-h', s * x, '-o', join(iconset, `icon_${s}x${s}${x > 1 ? '@2x' : ''}.png`)], {input: mac(s * x, s)});
  }
  mkdirSync(root + 'macos', {recursive: true});
  execFileSync('iconutil', ['-c', 'icns', '-o', root + 'macos/Mallee.icns', iconset]);
} finally {
  rmSync(tmp, {recursive: true, force: true});
}

const lin = px => icon({px, r: 220});
for (const s of [16, 24, 32, 48, 64, 128, 256, 512]) png(lin(s), s, `linux/icons/${s}.png`);

const flat = (px, f, o) => { png(icon({px, ...o}), px, f); if (!o.bare) execFileSync('magick', [root + f, '-alpha', 'off', 'PNG24:' + root + f]); };
const appIcon = 'ios/Mallee/Assets.xcassets/AppIcon.appiconset/';
flat(1024, appIcon + 'Icon.png', {});
flat(1024, appIcon + 'Icon-dark.png', {bare: true});
const grey = {sage: '#8E8E8E', cream: '#F4F4F4', terra: '#6A6A6A'};
flat(1024, appIcon + 'Icon-tinted.png', {pal: grey, bare: true});
write(appIcon + 'Contents.json', JSON.stringify({images: [
  {filename: 'Icon.png', idiom: 'universal', platform: 'ios', size: '1024x1024'},
  ...['dark', 'tinted'].map(value => ({appearances: [{appearance: 'luminosity', value}], filename: `Icon-${value}.png`, idiom: 'universal', platform: 'ios', size: '1024x1024'}))
], info: {author: 'xcode', version: 1}}, null, 2) + '\n');

for (const [n, s] of [['mallee', small()], ['mallee-light', small({edge: .5})]]) png(svg(Q, s), 64, `src/icons/${n}.png`);

// motion strips for desktop and phone: 128 px frames, dark row over light row, 20 a second
const at0 = (box, body, i, e) => `<svg x="${i * 128}" y="${e * 128}" width="128" height="128" viewBox="${box}">${body}</svg>`;
const strip = (name, mode, count, sm, from = mode === 'think' ? 18e5 : 0, waves) => {
  const f = Array.from({length: count}, (_, i) => {
    const t = from + i * 50;
    return [0, 1].map(e => sm ? at0(Q, small({mode, t, waves, edge: e / 2}), i, e) : at0(BOX, big({mode, t, waves, edge: e * 1.8}), i, e)).join('');
  }).join('');
  const out = `ios/Mallee/${name}.png`;
  mkdirSync(root + 'ios/Mallee', {recursive: true});
  execFileSync('rsvg-convert', ['-w', count * 128, '-h', 256, '-o', root + out], {input: svg(`0 0 ${count * 128} 256`, f)});
  if (sm) {
    mkdirSync(root + 'desktop/icons', {recursive: true});
    copyFileSync(root + out, root + `desktop/icons/koala-${name}.png`);
  }
};
strip('idle', 'idle', 88, false);
strip('think', 'think', 36, false);
strip('small-think', 'think', 36, true);
strip('small-idle', 'idle', 88, true);
strip('small-think-start', 'think', 36, true, 0);
strip('small-think-end', 'think', 22, true, 1800, 1);

// terminal frames every 100 ms; equal ones are kept once and named by number.
// idle and think loop. Going to work: start once, then think. Done: end once, from a think loop's end, then idle.
const names = Object.keys(K.SIZES), interval = 100, palette = [[' ']], ids = new Map([['[" "]', 0]]);
const id = c => { const k = JSON.stringify(c); if (!ids.has(k)) { ids.set(k, palette.length); palette.push(c); } return ids.get(k); };
const sizes = names.map(size => {
  const seen = new Map(), frames = [];
  const run = (mode, n, from = 0, waves) => Array.from({length: n}, (_, i) => {
    const c = K.cells({size, mode, waves, t: from + i * interval}).flat().map(id), key = c.join();
    if (!seen.has(key)) { seen.set(key, frames.length); frames.push(c); } return seen.get(key);
  });
  const rest = K.cells({size}), s = {name: size, width: rest[0].length, height: rest.length, idle: run('idle', 44), start: run('think', 18), think: run('think', 18, 18e5), end: run('think', 12, 1800, 1), frames};
  assert.ok(frames.every(f => f.length === s.width * s.height && f.some(Boolean)));
  assert.equal(s.idle[0], 0); assert.equal(s.start[0], 0); assert.equal(s.end.at(-1), 0);
  return s;
});
write('src/icons/mallee.json.gz', gzipSync(JSON.stringify({interval, palette, sizes}), {level: 9}));
