// Run node design/mark.mjs (Node 22+) after changing mallee-mark.mjs.
// Only the generated artwork ships with the Rust binary.
import assert from 'node:assert/strict';
import {writeFileSync} from 'node:fs';
import {crc32, deflateSync, gzipSync} from 'node:zlib';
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

const icon = makeGrove(64,64,3.8,3.8)(0,0,0).map(c => c ? rgb(c.ink) : 0);
write('mallee-mark.svg', svg(64,64,icon));
const word = [...letters.join('')].map(c => c === '#' ? 0x89e7c5 : 0);
write('mallee-word.svg', svg(letters[0].length,letters.length,word));

// One 64x64 RGBA PNG for the terminal's image protocol, like src/icons/*.png.
function uint(n) {
  const buf = Buffer.alloc(4);
  buf.writeUInt32BE(n);
  return buf;
}
function chunk(type, data) {
  const body = Buffer.concat([Buffer.from(type), data]);
  return Buffer.concat([uint(data.length), body, uint(crc32(body))]);
}
const raw = Buffer.alloc(64 * (1 + 64 * 4)); // filter 0, then RGBA on each row
icon.forEach((color, i) => {
  if (color) raw.writeUInt32BE(color * 256 + 255, 1 + Math.floor(i/64) + i*4);
});
write('../src/icons/mallee.png', Buffer.concat([
  Buffer.from('89504e470d0a1a0a','hex'),
  chunk('IHDR', Buffer.concat([uint(64), uint(64), Buffer.from([8,6,0,0,0])])),
  chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))
]));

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
