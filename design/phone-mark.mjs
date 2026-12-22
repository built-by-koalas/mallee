// node design/phone-mark.mjs (Node 22+). A four-second, 40-frame loop of the mark swaying about its foot.
import assert from 'node:assert/strict';
import {writeFileSync} from 'node:fs';
import {drawMark, light, markSvg, png} from './png.mjs';

const write = (name, bytes) => writeFileSync(new URL('../ios/Mallee/' + name, import.meta.url), bytes);
const size = 128;
// Two rows: for a dark ground, then for a light one.
const [frames, onLight] = [markSvg, light(markSvg)].map(svg =>
  Array.from({length:40}, (_,i) => drawMark(size, {svg, margin:4, lean:.08*Math.sin(i*2*Math.PI/40)})));
assert.notDeepEqual(frames[0], frames[10]);
assert(frames.every(f => f.some(Boolean) && f.some(c => !c)));
// The margin leaves room for the widest lean.
assert(frames.every(f => f.every((c,n) => !c || (n%size && n%size < size-1))));
write('Grove.png', png(size*frames.length,size*2, (x,y) => (y < size ? frames : onLight)[Math.floor(x/size)][y%size*size+x%size]));

// App icons must be opaque.
const icon = drawMark(1024, {margin:96});
write('Assets.xcassets/AppIcon.appiconset/Icon.png', png(1024,1024, (x,y) => icon[y*1024+x], [12,22,19]));
