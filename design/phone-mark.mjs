// node design/phone-mark.mjs (Node 22+). Same four-second, 40-frame loop as the phone design.
import assert from 'node:assert/strict';
import {writeFileSync} from 'node:fs';
import {makeGrove} from './mallee-mark.mjs';
import {png} from './png.mjs';

const write = (name, bytes) => writeFileSync(new URL('../ios/Mallee/' + name, import.meta.url), bytes);
const frame = makeGrove(64,64,3.8,3.8);
const frames = Array.from({length:40}, (_,i) => frame(i * 2*Math.PI/40).slice());
assert.deepEqual(frames[0], frame(2*Math.PI));
assert.notDeepEqual(frames[0], frames[10]);
assert(frames.every(f => f.length === 4096 && f.some(Boolean) && f.some(c => !c)));
write('Grove.png', png(64*frames.length,64, (x,y) => frames[Math.floor(x/64)][y*64+x%64]?.ink));

// App icons must be opaque. Give the mark a 96px margin and use whole pixels.
write('Assets.xcassets/AppIcon.appiconset/Icon.png', png(1024,1024, (x,y) => {
  if (x < 96 || x >= 928 || y < 96 || y >= 928) return;
  return frames[0][Math.floor((y-96)/13)*64 + Math.floor((x-96)/13)]?.ink;
}, [17,36,37]));
