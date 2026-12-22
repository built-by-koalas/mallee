// Run node design/mark.mjs (Node 22+) after changing mallee-mark.mjs or mallee-mark.svg.
// Only the generated artwork ships with the Rust binary.
import assert from 'node:assert/strict';
import {writeFileSync} from 'node:fs';
import {gzipSync} from 'node:zlib';
import {drawMark, light, markSvg, png} from './png.mjs';
import {cycleMs, growMs, logo} from './mallee-mark.mjs';

const write = (file, data) => writeFileSync(new URL(file, import.meta.url), data);
const rgb = ([r,g,b]) => (r << 16) | (g << 8) | b;

// One 64x64 RGBA PNG for the terminal's image protocol, like src/icons/*.png.
// Every use of it is about 16px, so it is drawn from the small mark: the same treetops on thicker stems.
const stems = ['M50 40L61 40L54 93L37 93Z', 'M13 60L27 60L46 83L46 93L34 93Z', 'M77 66L91 66L57 93L45 93L45 85Z'];
const small = markSvg.replace(/<path fill="(#fff2dd)".*\/>/, (_,ink) => `<path fill="${ink}" d="${stems.join('"/>\n  <path fill="'+ink+'" d="')}"/>`);
assert(stems.every(d => small.includes(d)));
write('mallee-mark-small.svg', small);
write('mallee-mark-light.svg', light(markSvg));
for (const [name, svg] of [['mallee',small], ['mallee-light',light(small)]]) {
  const icon = drawMark(64, {svg});
  write(`../src/icons/${name}.png`, png(64,64, (x,y) => icon[y*64+x]));
}

// The Linux launcher's icon has a rounded tile of its own.
const launcher = drawMark(256, {margin:24, tile:{ink:[12,22,19], radius:48}});
write('../linux/mallee-desktop.png', png(256,256, (x,y) => launcher[y*256+x]));
// The Mac app's is the same tile on Apple's icon grid: 824 of 1024, with clear space around it.
const dock = drawMark(824, {margin:77, tile:{ink:[12,22,19], radius:185}});
write('../macos/mallee-desktop.png', png(1024,1024, (x,y) => Math.min(x,y) < 100 || Math.max(x,y) >= 924 ? null : dock[(y-100)*824+x-100]));

// Index the (glyph, colour) pairs once. Blank cells leave the user's background alone.
const palette = [[' ', 0]], ids = new Map(), interval = 100, intro = growMs/interval;
function index(cell) {
  if (!cell) return 0;
  const key = cell.glyph + cell.css;
  if (!ids.has(key)) {
    ids.set(key, palette.length);
    palette.push([cell.glyph, rgb(cell.ink)]);
  }
  return ids.get(key);
}
const sizes = [[56,22], [41,14], [32,10]].map(([width,height]) => {
  const frame = logo(width,height,.5);
  // The tree grows once, then the frames after `intro` loop.
  const frames = Array.from({length:(growMs+cycleMs)/interval}, (_,i) => frame(i*interval).map(index));
  assert.deepEqual(frames[intro], frame(growMs+cycleMs).map(index));
  assert.notDeepEqual(frames[intro], frames[intro+60]);
  assert(frames.every(cells => cells.length === width*height) && frames.slice(intro).every(cells => cells.some(Boolean)));
  return {width,height,frames};
});
write('../src/icons/mallee.json.gz', gzipSync(JSON.stringify({interval,intro,palette,sizes}), {level:9}));
