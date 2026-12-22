// node design/build.mjs: writes the koala artwork into the repository. Needs rsvg-convert, magick and iconutil; CI does not run this.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {gzipSync} from 'node:zlib';
import {fileURLToPath} from 'node:url';
import {BOX, LOOP, SHAPES, SIZES, draw, icon, pose, svg, terminal} from './koala-set.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const made = f => { mkdirSync(root + f.replace(/[^/]*$/, ''), {recursive: true}); return root + f; };
const write = (f, d) => writeFileSync(made(f), d);
const png = (s, w, f, h = w) => execFileSync('rsvg-convert', ['-w', w, '-h', h, '-o', made(f)], {input: s});

for (const s of Object.values(SHAPES)) for (const r of s.rows) assert.equal(r, [...r].reverse().join(''));
for (const [mode, ms] of Object.entries(LOOP)) assert.deepEqual(pose(mode, 0), pose(mode, ms));

// README and iPhone marks: the full koala
const EDGE = {full: .3, head: .3, small: .4};
const darkMark = svg(BOX.full, draw({shape: 'full'}));
const lightMark = svg(BOX.full, draw({shape: 'full', edge: EDGE.full}));
write('design/mallee-mark.svg', darkMark);
write('design/mallee-mark-light.svg', lightMark);
write('ios/Mallee/Assets.xcassets/Mark.imageset/mark-dark.svg', darkMark);
write('ios/Mallee/Assets.xcassets/Mark.imageset/mark-light.svg', lightMark);

// icons, drawn by icon() in koala-set.mjs
const grey = {k: '#F4F4F4', n: '#8A8A8A', d: '#1A1A1A'};
const mac = pt => pt === 16 ? icon({r: 220, head: true}) : pt === 32 ? icon({margin: 32, r: 205, head: true}) : icon({margin: 100, r: 185});
const tmp = mkdtempSync(join(tmpdir(), 'mallee-icon-'));
try {
  const iconset = join(tmp, 'Mallee.iconset');
  mkdirSync(iconset);
  for (const s of [16, 32, 128, 256, 512]) for (const x of [1, 2]) {
    execFileSync('rsvg-convert', ['-w', s * x, '-h', s * x, '-o', join(iconset, `icon_${s}x${s}${x > 1 ? '@2x' : ''}.png`)], {input: mac(s)});
  }
  execFileSync('iconutil', ['-c', 'icns', '-o', made('macos/Mallee.icns'), iconset]);
} finally {
  rmSync(tmp, {recursive: true, force: true});
}

const linux = s => icon({r: 220, head: s <= 48});
for (const s of [16, 24, 32, 48, 64, 128, 256, 512]) png(linux(s), s, `linux/icons/${s}.png`);

const flat = (s, w, f) => { png(s, w, f); execFileSync('magick', [root + f, '-alpha', 'off', '-strip', '-define', 'png:exclude-chunks=date,time', 'PNG24:' + root + f]); };
const appIcon = 'ios/Mallee/Assets.xcassets/AppIcon.appiconset/';
flat(icon(), 1024, appIcon + 'Icon.png');
png(icon({bare: true}), 1024, appIcon + 'Icon-dark.png');
png(icon({bare: true, pal: grey}), 1024, appIcon + 'Icon-tinted.png');
write(appIcon + 'Contents.json', JSON.stringify({images: [
  {filename: 'Icon.png', idiom: 'universal', platform: 'ios', size: '1024x1024'},
  ...['dark', 'tinted'].map(value => ({appearances: [{appearance: 'luminosity', value}], filename: `Icon-${value}.png`, idiom: 'universal', platform: 'ios', size: '1024x1024'}))
], info: {author: 'xcode', version: 1}}, null, 2) + '\n');

png(svg(BOX.small, draw({shape: 'small'})), 64, 'src/icons/mallee.png');
png(svg(BOX.small, draw({shape: 'small', edge: EDGE.small})), 64, 'src/icons/mallee-light.png');

// strips: 128 px a frame, 50 ms each, the upper row for dark ground, the lower for light.
// 0.4.3 ships idle and think only; start/end are rest, and stream/success wait for later.
const strip = (name, shape, mode, count) => {
  const box = shape === 'full' ? '-1 -2 34 34' : BOX.small;
  const f = Array.from({length: count}, (_, i) => [0, 1].map(e =>
    `<svg x="${i * 128}" y="${e * 128}" width="128" height="128" viewBox="${box}">${draw({shape, mode, t: i * 50, edge: e * EDGE[shape]})}</svg>`).join('')).join('');
  png(svg(`0 0 ${count * 128} 256`, f), count * 128, `ios/Mallee/${name}.png`, 256);
};
for (const [n, shape] of [['', 'full'], ['small-', 'small']]) for (const mode of ['idle', 'think']) {
  const name = n + mode;
  strip(name, shape, mode, LOOP[mode] / 50);
  if (shape === 'small') copyFileSync(root + `ios/Mallee/${name}.png`, made(`desktop/icons/koala-${name}.png`));
}

// the terminal: frames of 100 ms, equal ones once. A palette entry is [glyph, ink?, ground?]; 0 is blank
const interval = 100, palette = [[' ']], ids = new Map([['[" "]', 0]]);
const id = c => { const k = JSON.stringify(c); if (!ids.has(k)) { ids.set(k, palette.length); palette.push(c); } return ids.get(k); };
const sizes = Object.keys(SIZES).map(size => {
  const seen = new Map(), frames = [], rest = terminal({size});
  const run = (mode, n) => Array.from({length: n}, (_, i) => {
    const c = terminal({size, mode, t: i * interval}).flat().map(id), key = c.join();
    if (!seen.has(key)) { seen.set(key, frames.length); frames.push(c); } return seen.get(key);
  });
  const s = {name: size, width: rest[0].length, height: rest.length, idle: run('idle', 45), start: run('still', 2), think: run('think', 25), end: run('still', 2), stream: run('stream', 11), success: run('success', 22), frames};
  assert.ok(frames.every(c => c.length === s.width * s.height)); assert.equal(s.idle[0], 0); assert.equal(s.think[0], 0); assert.deepEqual(s.end, [0, 0]);
  return s;
});
const gz = gzipSync(JSON.stringify({interval, palette, sizes}), {level: 9}); assert.ok(gz.length <= 24 * 1024); write('src/icons/mallee.json.gz', gz);
