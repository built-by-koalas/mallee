import {readFileSync} from 'node:fs';
import {crc32, deflateSync} from 'node:zlib';

function uint(n) {
  const buf = Buffer.alloc(4);
  buf.writeUInt32BE(n);
  return buf;
}
function chunk(type, data) {
  const body = Buffer.concat([Buffer.from(type), data]);
  return Buffer.concat([uint(data.length), body, uint(crc32(body))]);
}

// Filter 0, then RGB or RGBA on each row. Empty pixels stay transparent; an ink's fourth value is its alpha.
export function png(width, height, pixel, background) {
  const stride = background ? 3 : 4;
  const raw = Buffer.alloc(height * (1 + width * stride));
  let at = 0;
  for (let y = 0; y < height; y++) {
    at++;
    for (let x = 0; x < width; x++, at += stride) {
      const ink = pixel(x, y) ?? background;
      if (!ink) continue;
      const alpha = ink[3] ?? 255;
      for (let i = 0; i < 3; i++) raw[at+i] = background ? background[i] + (ink[i]-background[i])*alpha/255 + .5 : ink[i];
      if (!background) raw[at+3] = alpha;
    }
  }
  return Buffer.concat([
    Buffer.from('89504e470d0a1a0a','hex'),
    chunk('IHDR', Buffer.concat([uint(width), uint(height), Buffer.from([8,background ? 2 : 6,0,0,0])])),
    chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))
  ]);
}

// The mark's SVGs are only straight-edged paths, so a scanline fill draws them at any size.
export const markSvg = readFileSync(new URL('mallee-mark.svg', import.meta.url), 'utf8');
// The same drawing in the colours for a light ground.
export const light = svg => svg.replaceAll('#fff2dd', '#17312b').replaceAll('#5fe0b7', '#1f9c7c');
const layersOf = svg => [...svg.matchAll(/<path fill="#(\w{6})"[^>]* d="([^"]+)"/g)]
  .map(([, hex, d]) => ({
    ink: [0,2,4].map(i => parseInt(hex.slice(i,i+2),16)),
    rings: d.split('Z').filter(Boolean).map(ring => ring.slice(1).split('L').map(p => p.split(' ').map(Number)))
  }));

// How much of each pixel the rings cover (even-odd), from eight lines a row.
function coverage(size, rings) {
  const lines = 8, cover = new Float64Array(size*size);
  for (let line = 0; line < size*lines; line++) {
    const y = (line+.5)/lines, row = Math.floor(y)*size, cuts = [];
    for (const ring of rings) ring.forEach(([x1,y1], i) => {
      const [x2,y2] = ring[(i+1)%ring.length];
      if ((y1 <= y) !== (y2 <= y)) cuts.push(x1 + (y-y1)*(x2-x1)/(y2-y1));
    });
    cuts.sort((a,b) => a-b);
    for (let i = 0; i < cuts.length; i += 2) {
      const from = Math.max(0,cuts[i]), to = Math.min(size,cuts[i+1]);
      for (let x = Math.floor(from); x < to; x++) cover[row+x] += (Math.min(to,x+1)-Math.max(from,x))/lines;
    }
  }
  return cover;
}

// A mark's SVG as size x size inks. It leans by `lean` about its foot; a rounded tile can sit behind it.
export function drawMark(size, {svg = markSvg, margin = 0, lean = 0, tile} = {}) {
  const scale = (size-2*margin)/100;
  const drawn = layersOf(svg).map(({ink, rings}) => ({ink, rings: rings.map(ring =>
    ring.map(([x,y]) => [margin + scale*(x+lean*(93-y)), margin + scale*y]))}));
  if (tile) {
    const {ink, radius} = tile, inner = size-radius;
    const corner = (x, y, turn) => Array.from({length:17}, (_,i) => {
      const a = (turn + i/16)*Math.PI/2;
      return [x + radius*Math.cos(a), y + radius*Math.sin(a)];
    });
    drawn.unshift({ink, rings: [[...corner(inner,inner,0), ...corner(radius,inner,1), ...corner(radius,radius,2), ...corner(inner,radius,3)]]});
  }
  const pixels = new Array(size*size).fill(null);
  for (const {ink, rings} of drawn) coverage(size, rings).forEach((c, n) => {
    if (c < 1/512) return;
    const [r,g,b,under] = pixels[n] ?? [0,0,0,0], a = Math.min(1,c), below = under/255*(1-a), alpha = a+below;
    pixels[n] = [r,g,b].map((s,i) => Math.round((ink[i]*a + s*below)/alpha)).concat(Math.round(255*alpha));
  });
  return pixels;
}
