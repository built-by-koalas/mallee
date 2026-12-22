// Draws the koala of koala.js at any size and any moment of its four loops.
import {C, SHAPES} from './koala.js';
export {C, SHAPES};

// ---- motion, from the person's page, without its aura. t in ms
export const LOOP = {idle:4500, think:5000, stream:1100, success:2200};
const wave = (t, every) => .5-.5*Math.cos(2*Math.PI*t/every);
export function pose(mode, t) {                             // eyes, dx of the eyes, dy of all in pixels, size of the nose
  const p = {eyes:'open', dx:0, dy:0, nose:1};
  if (mode === 'idle') { const u = t%4500/4500; if ((u >= .86 && u < .90) || (u >= .92 && u < .955)) p.eyes = 'shut'; p.nose = 1+.03*wave(t,4500); }
  if (mode === 'think') { p.dx = [0,-1,1][Math.floor(t%2500/2500*3+1e-9)]; p.nose = 1+.07*wave(t,5000/3); }
  if (mode === 'stream') { p.dy = -.55*wave(t,1100); p.nose = 1+.07*wave(t,1100); }
  if (mode === 'success') { p.eyes = 'happy'; const u = t%2200/2200; p.dy = u < .5 ? -2*Math.sin(u*2*Math.PI) : 0; }
  return p;
}

// ---- drawing. One path for each colour, so no seams between the pixels at any size
const f = n => +n.toFixed(3);
const path = list => list.map(([x,y,w]) => `M${x} ${y}h${w}v1h-${w}z`).join('');
const runs = (rows, on) => rows.flatMap((r,y) => [...r.matchAll(on)].map(m => [m.index,y,m[0].length]));
const cells = list => path(list.map(([x,y]) => [x,y,1]));
// edge: the thin dark line for light grounds. bleed: rows added below, for a koala that stands on its tile's lower edge
export function draw({shape = 'full', mode = 'still', t = 0, edge = 0, bleed = 0, pal = C, css} = {}) {
  const s = SHAPES[shape], p = pose(mode, t), rows = [...s.rows, ...Array(bleed).fill(s.rows.at(-1))], [x,y,w,h] = s.nose;
  const cls = c => css ? ` class="${c}"` : '';
  const eye = (kind, extra = '') => s.eyes[kind].length ? `<path${extra} fill="${pal.d}" d="${cells(s.eyes[kind])}"/>` : '';
  const move = p.dx && !css ? ` transform="translate(${p.dx} 0)"` : '';
  const cx = x+w/2, cy = y+h/2, big = !css && p.nose !== 1 && (shape === 'full' || shape === 'head') ? ` transform="translate(${f(cx*(1-p.nose))} ${f(cy*(1-p.nose))}) scale(${f(p.nose)})"` : '';
  const nose = shape === 'full' || shape === 'head' ? `<rect${cls('nose')} x="${x}" y="${y}" width="${w}" height="${h}" rx="1.5" fill="${pal.n}"${big}/>` : `<path${cls('nose')} d="M${x} ${y}h${w}v${h}h-${w}z" fill="${pal.n}"/>`;
  const body = (edge ? `<path d="${path(runs(rows,/[kdn]+/g))}" fill="${pal.d}" stroke="${pal.d}" stroke-width="${2*edge}"/>` : '')
    + `<path d="${path(runs(rows,/[dn]+/g))}" fill="${pal.d}"/><path d="${path(runs(rows,/k+/g))}" fill="${pal.k}"/>`
    + (css ? css.map(k => eye(k, ` class="${k}"`)).join('') : eye(p.eyes, move)) + nose;
  return p.dy && !css ? `<g transform="translate(0 ${f(p.dy)})">${body}</g>` : css ? `<g class="all">${body}</g>` : body;
}
// One colour, on any ground: what is dark is left open. On light, one ink: the edge and the dark drawn, the face open
export function one({shape = 'full', ink = C.k, line = 0} = {}) {
  const s = SHAPES[shape], [x,y,w,h] = s.nose, eye = new Set(s.eyes.open.map(String));
  const face = s.rows.map((r,j) => [...r].map((c,i) => c === 'k' && eye.has(`${i},${j}`) ? 'd' : c).join(''));
  if (!line) return `<path fill="${ink}" d="${path(runs(face,/k+/g))}"/>` + (shape === 'full' || shape === 'head' ? `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="1.5" fill="${ink}"/>` : '');
  return `<mask id="open" maskUnits="userSpaceOnUse" x="-3" y="-3" width="40" height="40"><rect x="-3" y="-3" width="40" height="40" fill="#fff"/><path d="${path(runs(face,/k+/g))}"/></mask><path mask="url(#open)" fill="${ink}" stroke="${ink}" stroke-width="${2*line}" d="${path(runs(face,/[kdn]+/g))}"/>`;
}
// Square boxes, so that every version fills the same slot
export const BOX = {full:'-1 -1 33 33', head:'-1 -6 33 33', small:'-1 -2 16 16'};
export const svg = (box, body) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${box}">${body}</svg>\n`;

// ---- icons: a plain dark tile. The whole koala stands on its lower edge; under 48 points the head, on whole pixels
export function icon({margin = 0, r = 0, head = false, bare = false, pal} = {}) {     // in 1024
  const w = 1024-2*margin, clip = `<clipPath id="t"><rect x="${margin}" y="${margin}" width="${w}" height="${w}" rx="${r}"/></clipPath>`;
  const at = (box, body, m = margin, v = w) => `<svg x="${m}" y="${m}" width="${v}" height="${v}" viewBox="${box}">${body}</svg>`;
  return svg('0 0 1024 1024', `${clip}<g clip-path="url(#t)">${bare ? '' : `<rect width="1024" height="1024" fill="${C.d}"/>`}`
    + (head ? at(BOX.small, draw({shape:'small',pal}), 0, 1024) : at('-5.5 -9 42 42', draw({bleed:6,pal}))) + '</g>');
}
export const favicon = () => icon({r:200, head:true});
// The picture a shared link shows, 1200 by 630
export function card() {
  const text = (y, size, weight, fill, s) => `<text x="560" y="${y}" font-family="Helvetica Neue, Arial" font-size="${size}" font-weight="${weight}" fill="${fill}">${s}</text>`;
  return svg('0 0 1200 630', `<rect width="1200" height="630" fill="${C.d}"/><svg x="70" y="110" width="440" height="520" viewBox="-1 -1.5 33 39">${draw({bleed:8})}</svg>`
    + text(330,110,700,C.k,'mallee') + text(392,34,400,'#A9B0AC','Run many coding agents,') + text(438,34,400,'#A9B0AC','and see which one needs you.'));
}

// ---- moving SVGs, with keyframe names of their own; still when less motion is asked for
export function moving({mode, shape = 'full', edge = 0}) {
  const id = `koala-${mode}-${shape}${edge ? '-light' : ''}-`, px = shape === 'full' || shape === 'head';
  const kinds = {idle:['open','shut'], think:['open'], stream:['open'], success:['happy']}[mode], up = shape === 'full' ? 1 : .5;
  const css = {
    idle:`.shut{opacity:0}.open{animation:o 4.5s step-end infinite}.shut{animation:s 4.5s step-end infinite}@keyframes o{0%,90%,95.5%{opacity:1}86%,92%{opacity:0}}@keyframes s{0%,90%,95.5%{opacity:0}86%,92%{opacity:1}}` + (px ? '.nose{animation:n 4.5s ease-in-out infinite}@keyframes n{50%{transform:scale(1.03)}}' : ''),
    think:`.open{animation:o 2.5s step-end infinite}@keyframes o{0%{transform:none}33.333%{transform:translateX(-1px)}66.667%{transform:translateX(1px)}}` + (px ? '.nose{animation:n 1.6667s ease-in-out infinite}@keyframes n{50%{transform:scale(1.07)}}' : ''),
    stream:`.all{animation:a 1.1s ease-in-out infinite}@keyframes a{50%{transform:translateY(${-.55*up}px)}}` + (px ? '.nose{animation:n 1.1s ease-in-out infinite}@keyframes n{50%{transform:scale(1.07)}}' : ''),
    success:`.all{animation:a 2.2s infinite}@keyframes a{0%{animation-timing-function:cubic-bezier(.39,.575,.565,1)}25%{transform:translateY(${-2*up}px);animation-timing-function:cubic-bezier(.47,0,.745,.715)}50%,100%{transform:none}}`,
  }[mode].replace(/animation:(\w)/g, `animation:${id}$1`).replace(/@keyframes (\w)/g, `@keyframes ${id}$1`).replace(/\.(open|shut|nose|all)(?=\{)/g, `.${id}$1`);
  const body = draw({shape, edge, css:kinds}).replace(/class="(\w+)"/g, `class="${id}$1"`);
  return svg(BOX[shape], `<style>.${id}nose{transform-box:fill-box;transform-origin:center}${css}@media (prefers-reduced-motion:reduce){[class^=${id}]{animation:none!important}}</style>${body}`);
}

// ---- the terminal: a pixel is one column by half a row
export const SIZES = {mini:{shape:'mini',top:0,h:8}, small:{shape:'small',top:1,h:12}, middle:{shape:'full',top:1,h:32}};
export function terminal({size = 'mini', mode = 'still', t = 0} = {}) {
  const {shape,top,h} = SIZES[size], s = SHAPES[shape], p = pose(mode, t), [x,y,w,n] = s.nose;
  const up = top ? Math.min(top, Math.round(-p.dy*(mode === 'stream' ? 1.8 : 1))) : 0;
  const px = Array.from({length:h}, () => Array(s.w).fill(undefined));
  const put = (x,y,c) => { px[y+top-up][x] = C[c]; };
  s.rows.forEach((r,j) => [...r].forEach((c,i) => c !== '.' && put(i,j,c)));
  for (let j = y; j < y+n; j++) for (let i = x; i < x+w; i++) put(i,j,'n');
  for (const [i,j] of s.eyes[p.eyes]) put(i+p.dx,j,'d');
  return Array.from({length:h/2}, (_,j) => px[2*j].map((a,i) => { const b = px[2*j+1][i];
    return a && b ? (a === b ? ['█',a] : ['▀',a,b]) : a ? ['▀',a] : b ? ['▄',b] : [' ']; }));
}
