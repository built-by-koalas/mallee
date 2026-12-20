// Run node design/mark.mjs (Node 22+) after changing mallee-mark.mjs.
// Only the generated artwork ships with the Rust binary.
import assert from 'node:assert/strict';
import {writeFileSync} from 'node:fs';
import {gzipSync} from 'node:zlib';
import {png} from './png.mjs';
import {cycleMs, letters, logo, makeGrove} from './mallee-mark.mjs';

const write = (file, data) => writeFileSync(new URL(file, import.meta.url), data);
const rgb = ([r,g,b]) => (r << 16) | (g << 8) | b;

// The favicon and terminal badge share a straight-on, transparent image.
function svg(width, height, pixels) {
  const paths = new Map();
  pixels.forEach((color, i) => {
    if (!color) return;
    const point = `M${i%width} ${Math.floor(i/width)}h1v1h-1z`;
    paths.set(color, (paths.get(color) ?? '') + point);
  });
  const body = [...paths].map(([color, path]) =>
    `  <path fill="#${color.toString(16).padStart(6,'0')}" d="${path}"/>`).join('\n');
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}" shape-rendering="crispEdges">\n${body}\n</svg>\n`;
}

const icon = makeGrove(64,64,3.8,3.8)(0,0,0);
write('mallee-mark.svg', svg(64,64,icon.map(c => c ? rgb(c.ink) : 0)));
const word = [...letters.join('')].map(c => c === '#' ? 0x89e7c5 : 0);
write('mallee-word.svg', svg(letters[0].length,letters.length,word));

// One 64x64 RGBA PNG for the terminal's image protocol, like src/icons/*.png.
write('../src/icons/mallee.png', png(64,64, (x,y) => icon[y*64+x]?.ink));

// Index the (glyph, colour) pairs once. Blank cells leave the user's background alone.
const palette = [[' ', 0]], ids = new Map(), interval = 100;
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
  const frames = Array.from({length:cycleMs/interval}, (_,i) => frame(i*interval).map(index));
  assert.deepEqual(frames[0], frame(cycleMs).map(index));
  assert.notDeepEqual(frames[0], frames[60]);
  assert(frames.every(cells => cells.length === width*height && cells.some(Boolean)));
  return {width,height,frames};
});
write('../src/icons/mallee.json.gz', gzipSync(JSON.stringify({interval,palette,sizes}), {level:9}));
