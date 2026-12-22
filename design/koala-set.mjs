// The person's koala (./koala.js, read as it is) at any size and any moment of its two loops.
// node design/build.mjs writes the repository's files from these functions.
import {readFileSync} from 'node:fs';
const src = readFileSync(new URL('./koala.js', import.meta.url), 'utf8');
export const {CELLS, roundedTri, buildSvg, DARK, LIGHT} = new Function(src + ';return {CELLS,roundedTri,buildSvg,DARK,LIGHT}')();
export const TILE = '#151B18';
const one = c => ({sage:c, cream:c, terra:c});
export const PAL = {dark:DARK, theirLight:LIGHT, oneLight:one('#F4EFE6'), oneDark:one('#1C2420')};

// ---- motion.md, as numbers
export const IDLE = 4400, THINK = 1800, STEP = 75;
export const waveEnd = n => n*THINK + 14*STEP;           // n waves, the last tile's own included
const bez = (a,b,s) => 3*(1-s)*(1-s)*s*a + 3*(1-s)*s*s*b + s*s*s;
function ease(x) {                                          // CSS ease-in-out
  let lo = 0, hi = 1;
  for (let i = 0; i < 24; i++) { const m = (lo+hi)/2; bez(.42,.58,m) < x ? lo = m : hi = m; }
  return bez(0,1,lo);
}
function keys(p, stops) {
  const i = Math.max(1, stops.findIndex(([at]) => at >= p)), [a,x] = stops[i-1], [b,y] = stops[i];
  const f = ease((p-a)/(b-a));
  return x.map((v,k) => v + (y[k]-v)*f);
}
const HID = [0,.15], SHUT = [1,1];
export const lid = t => keys(t%IDLE/IDLE, [[0,HID],[.84,HID],[.87,SHUT],[.90,HID],[.93,SHUT],[.96,HID],[1,HID]]);
const nose = t => keys(t%IDLE/IDLE, [[0,[1,1]],[.5,[.92,1.03]],[1,[1,1]]]);
// waves: stop after that many, each tile finishing its own, so it never freezes half dimmed
export function tile(k, c, r, mode, t, waves = Infinity) {
  if (mode === 'idle') return k === 'p' ? nose(t) : [1,1];
  if (mode !== 'think') return [1,1];
  const at = t - (c+r)*STEP;
  if (at <= 0 || at >= waves*THINK) return [1,1];
  return keys(at%THINK/THINK, [[0,[1,1]], k === 'p' ? [.5,[.70,1.07]] : [.45,[.38,.90]], [1,[1,1]]]);
}

// ---- the original: gaps between tiles. edge: its dark ground kept behind it, that much wider
const EYES = [[2,3],[6,3]], S = 8.4, R = 1.6, f2 = n => +n.toFixed(3);
const shape = ([k,c,r,dir]) => k === 't' ? {d:roundedTri(c*10,r*10,S,dir,R)} :
  {x:c*10, y:r*10, w:S, h:k === 'p' ? 10+S : S, rx:k === 'p' ? 2.32 : R};
const el = (s, extra) => s.d ? `<path d="${s.d}" ${extra}/>` : `<rect x="${f2(s.x)}" y="${f2(s.y)}" width="${f2(s.w)}" height="${f2(s.h)}"${s.rx ? ` rx="${s.rx}"` : ''} ${extra}/>`;
const about = (cx,cy,[o,s]) => (o === 1 ? '' : ` opacity="${f2(o)}"`) + (s === 1 ? '' : ` transform="translate(${f2(cx*(1-s))} ${f2(cy*(1-s))}) scale(${f2(s)})"`);
export function big({pal = DARK, edge = 0, ground = TILE, mode = 'still', t = 0, waves} = {}) {
  let s = '';
  if (edge) s += `<g fill="${ground}" stroke="${ground}" stroke-width="${2*edge}" stroke-linejoin="round">${CELLS.map(c => el(shape(c),'')).join('')}${EYES.map(([c,r]) => el(shape(['r',c,r]),'')).join('')}</g>`;
  for (const cell of CELLS) {
    const [k,c,r,,role] = cell;
    s += el(shape(cell), `fill="${pal[role]}"` + about(c*10+S/2, r*10+(k === 'p' ? 10+S : S)/2, tile(k,c,r,mode,t,waves)));
  }
  if (mode === 'idle') { const [o,y] = lid(t); if (o > .004) for (const [c,r] of EYES)
    s += `<rect x="${c*10}" y="${r*10}" width="${S}" height="${f2(S*y)}" rx="${R}" fill="${pal.cream}" opacity="${f2(o)}"/>`; }
  return s;                                                 // 0..88.4 by 0..68.4
}
// A square around it, so that every version fills the same slot.
export const BOX = '-1.8 -11.8 92 92';

// ---- the small one: the same grid, tiles joined, its columns and rows on whole pixels of 16
export const WIDE = {cols:[2,2,2,1,2,1,2,2,2], rows:[2,2,2,2,2,2,1], x:0, y:1};
export const EDGED = {cols:[2,1,2,1,2,1,2,1,2], rows:[2,1,2,2,1,2,1], x:1, y:2};
export function small({pal = DARK, grid, edge = 0, ground = TILE, mode = 'still', t = 0, waves, holes} = {}) {
  grid ??= edge ? EDGED : WIDE;
  const X = [grid.x], Y = [grid.y];
  grid.cols.forEach(w => X.push(X.at(-1)+w)); grid.rows.forEach(h => Y.push(Y.at(-1)+h));
  const box = (c,r,h = 1) => [X[c],Y[r],X[c+1],Y[r+h]];
  const path = ([k,c,r,dir]) => {
    const [a,b,x,y] = box(c, r, k === 'p' ? 2 : 1);
    return k !== 't' ? `M${a} ${b}H${x}V${y}H${a}Z` :
      {bl:`M${a} ${b}V${y}H${x}Z`, br:`M${x} ${b}V${y}H${a}Z`, tl:`M${a} ${b}H${x}L${a} ${y}Z`, tr:`M${a} ${b}H${x}V${y}Z`}[dir];
  };
  let s = '';
  if (edge) s += `<path fill="${ground}" stroke="${ground}" stroke-width="${2*edge}" stroke-linejoin="round" d="${CELLS.map(path).join('')}${EYES.map(([c,r]) => path(['r',c,r])).join('')}"/>`;
  if (mode === 'think') for (const cell of CELLS) {
    const [k,c,r,,role] = cell, [a,b,x,y] = box(c, r, k === 'p' ? 2 : 1);
    if (holes && k === 'p') continue;
    s += `<path shape-rendering="crispEdges" d="${path(cell)}" fill="${pal[role]}"${about((a+x)/2,(b+y)/2,[tile(k,c,r,mode,t,waves)[0],1])}/>`;
  } else for (const role of holes ? ['cream'] : ['sage','cream','terra']) {
    const o = role === 'terra' ? tile('p',4,3,mode,t)[0] : 1;
    s += `<path fill="${pal[role]}"${o < 1 ? ` opacity="${f2(o)}"` : ''} d="${CELLS.filter(c => holes ? c[4] !== 'terra' : c[4] === role).map(path).join('')}"/>`;
  }
  if (mode === 'idle') { const [o,q] = lid(t); if (o > .004) for (const [c,r] of EYES) {
    const [a,b,x,y] = box(c,r); s += `<rect x="${a}" y="${b}" width="${x-a}" height="${f2((y-b)*q)}" fill="${pal.cream}" opacity="${f2(o)}"/>`; } }
  return s;                                                 // in 0..16
}
export const svg = (box, body, extra = '') => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${box}"${extra}>${body}</svg>\n`;

// One dark ink on a light ground: the edge and the gaps drawn, the face left open; ears, eyes and nose filled.
export function lines({ink = '#1C2420', edge = 1.8} = {}) {
  const face = CELLS.filter(c => c[4] === 'cream').map(c => el(shape(c),'fill="#000"')).join('');
  return `<mask id="open" maskUnits="userSpaceOnUse" x="-10" y="-20" width="110" height="110"><rect x="-10" y="-20" width="110" height="110" fill="#fff"/>${face}</mask><g mask="url(#open)" fill="${ink}" stroke="${ink}" stroke-width="${2*edge}" stroke-linejoin="round">${CELLS.map(c => el(shape(c),'')).join('')}${EYES.map(([c,r]) => el(shape(['r',c,r]),'')).join('')}</g>`;
}

// ---- the terminal: a tile is n columns by m half rows; gap leaves one of each between tiles.
// largeTall is large for cells taller than about 1 to 2.2: a square of 6 columns is then 5 half rows, not 6.
export const SIZES = {mini:{n:1,m:1,gap:0}, small:{n:2,m:2,gap:0}, middle:{n:4,m:4,gap:0}, large:{n:5,m:5,gap:1}, largeTall:{n:5,m:4,gap:1}};
const hex = c => [1,3,5].map(i => parseInt(c.slice(i,i+2),16));
const mix = (c, g, o) => { const a = hex(c), b = hex(g); return '#' + a.map((v,i) => Math.round(b[i]+(v-b[i])*o).toString(16).padStart(2,'0')).join(''); };
// edge: on a light ground its dark one comes along, one column and one half row wider, eyes and gaps filled
export function cells({size = 'mini', pal = DARK, ground = '#000000', edge = false, mode = 'still', t = 0, waves, holes} = {}) {
  const {n,m,gap} = SIZES[size], e = +edge, p = n+gap, q = m+gap, w = 9*p-gap+2*e, h = 7*q-gap+2*e;
  const px = Array.from({length:h+h%2}, () => Array(w).fill(undefined));
  const put = (c,r,ink,on = () => true, tall = m) => { for (let y = 0; y < tall; y++) for (let x = 0; x < n; x++) if (on(x,y)) px[e+r*q+y][e+c*p+x] = ink; };
  const all = (ink, dim) => { for (const [k,c,r,dir,role] of CELLS) {
    if (holes && k === 'p') continue;
    if (k === 't' && n === 1 && r !== 2) continue;         // half a pixel there: left open, or the ears close up and the chin turns square
    const f = (x,y) => [(x+.5)/n, (y+.5)/m];
    const on = k !== 't' ? undefined : (x,y) => { const [u,v] = f(x,y); return {bl:u <= v+.01, br:1-u <= v+.01, tl:u+v <= 1.01, tr:u >= v-.01}[dir]; };
    put(c, r, ink ?? mix(pal[role], edge ? TILE : ground, dim(k,c,r)), on, k === 'p' ? q+m : m);
  } };
  if (edge) {
    all(TILE); for (const [c,r] of EYES) put(c,r,TILE);
    const was = px.map(r => [...r]);
    px.forEach((row,y) => row.forEach((_,x) => { for (let i = -1; i < 2; i++) for (let k = -1; k < 2; k++) if (y < h && was[y+i]?.[x+k]) row[x] = TILE; }));
  }
  all(undefined, (k,c,r) => tile(k,c,r,mode,t,waves)[0]);
  if (mode === 'idle') { const [o,y1] = lid(t); if (o > .35) for (const [c,r] of EYES) put(c, r, pal.cream, (x,y) => y < Math.max(1,Math.round(m*y1))); }
  // two half rows to a cell: the upper one its ink, the lower one its ground where both are drawn
  return Array.from({length:px.length/2}, (_,y) => px[2*y].map((a,x) => { const b = px[2*y+1][x];
    return a && b ? (a === b ? ['█',a] : ['▀',a,b]) : a ? ['▀',a] : b ? ['▄',b] : [' ']; }));
}
export const drawCells = (rows, cw, ch, x0 = 0, y0 = 0) => rows.flatMap((row,y) => row.map(([g,f,b],x) => {
  if (g === ' ') return '';
  const X = x0+x*cw, r = (yy,hh,c) => `<rect x="${f2(X)}" y="${f2(y0+y*ch+yy)}" width="${cw}" height="${f2(hh)}" fill="${c}" shape-rendering="crispEdges"/>`;
  return g === '█' ? r(0,ch,f) : g === '▄' ? r(ch/2,ch/2,f) : r(0,ch/2,f) + (b ? r(ch/2,ch/2,b) : '');
})).join('');
export const ansi = rows => rows.map(row => row.map(([g,f,b]) => g === ' ' ? ' ' : `\x1b[38;2;${hex(f).join(';')}${b ? `;48;2;${hex(b).join(';')}` : ''}m${g}\x1b[0m`).join('')).join('\n');

// ---- moving SVGs: the page's own keyframes, still when less motion is asked for
const idleCss = `.n{animation:n 4.4s ease-in-out infinite}.l{animation:l 4.4s ease-in-out infinite;transform-origin:center top}@keyframes n{50%{opacity:.92;transform:scale(1.03)}}@keyframes l{0%,84%,90%,96%,100%{opacity:0;transform:scaleY(.15)}87%,93%{opacity:1;transform:none}}`;
const thinkCss = s => `.t{animation:t 1.8s ease-in-out infinite}.n{animation-name:n}@keyframes t{45%{opacity:.38;transform:scale(${s ? 1 : .9})}}@keyframes n{50%{opacity:.7;transform:scale(${s ? 1 : 1.07})}}`;
export function moving({mode, small: sm = false, edge = false}) {
  const w = sm ? .5 : 1.8, opt = {edge: edge ? w : 0, mode: sm && mode === 'think' ? 'think' : 'still'};
  let body = sm ? small(opt) : big(opt), i = 0;
  // class the tiles: they are the last CELLS.length shapes, in order (the joined small one is three)
  const shapes = body.match(/<(rect|path)[^>]*\/>/g), tiles = shapes.slice(sm && mode === 'idle' ? -3 : -CELLS.length);
  const start = body.lastIndexOf(tiles[0]), head = body.slice(0,start);
  body = head + tiles.map((s,k) => {
    const cell = sm && mode === 'idle' ? (k === 2 ? CELLS.find(c => c[0] === 'p') : undefined) : CELLS[k];
    if (mode === 'idle') return cell?.[0] === 'p' ? s.replace('/>',' class="n"/>') : s;
    return s.replace('/>', ` class="t${cell[0] === 'p' ? ' n' : ''}" style="animation-delay:${(cell[1]+cell[2])*STEP}ms"/>`);
  }).join('');
  if (mode === 'idle') { const g = edge ? EDGED : WIDE, at = (a,n) => a.slice(0,n).reduce((x,y) => x+y,0);
    body += EYES.map(([c,r]) => sm ? `<rect class="l" x="${g.x+at(g.cols,c)}" y="${g.y+at(g.rows,r)}" width="${g.cols[c]}" height="${g.rows[r]}" fill="${DARK.cream}"/>` :
      `<rect class="l" x="${c*10}" y="${r*10}" width="${S}" height="${S}" rx="${R}" fill="${DARK.cream}"/>`).join(''); }
  // names of its own, so that several on one page do not take each other's keyframes
  const id = `koala-${mode}${sm ? '-small' : ''}-`, own = text => text.replace(/class="([^"]+)"/g, (_,c) => `class="${c.split(' ').map(x => id+x).join(' ')}"`);
  const css = `${mode === 'idle' ? idleCss : thinkCss(sm)}.l{opacity:0}@media (prefers-reduced-motion:reduce){.t,.n,.l{animation:none}}`
    .replace(/\.([tnl])(?=[{,])/g, `.${id}$1`).replace(/@keyframes ([tnl])/g, `@keyframes ${id}$1`).replace(/animation(-name)?:([tnl])(?=[ }])/g, `animation$1:${id}$2`);
  body = own(body);
  return svg(sm ? '0 0 16 16' : BOX, `<style>.${id}t,.${id}n{transform-box:fill-box;transform-origin:center}.${id}l{transform-box:fill-box}${css}</style>${body}`);
}
