// The koala: the one source of truth. Grids and colours here, motion and drawing in koala-set.mjs; build.mjs writes every file.
// Each grid is its left half and the middle. k cream, d dark, n nose, '.' nothing. The eyes are apart: they move.
export const C = {k:'#F4EFE6', n:'#D66A46', d:'#131916'};
const half = (odd, rows) => rows.map(r => r + [...r].reverse().slice(odd ? 1 : 0).join(''));
const eyes = (w, parts) => Object.fromEntries(Object.entries(parts).map(([k,v]) => [k, v.flatMap(([x,y]) => [[x,y],[w-1-x,y]])]));

const FULL = half(true, [
  '....kkkk........',
  '..kkkkkkk.......',
  '.kkkkkkkkk..kkkk',
  '.kkkdddkkkkkkkkk',
  'kkkdddddkkkkkkkk',
  'kkddddddkkkkkkkk',
  'kkdddddkkkkkkkkk',
  'kkdddddkkkkkkkkk',
  '.kkdddkkkkkkkkkk',
  '.kkkddkkkkkkkkkk',
  '..kkkkkkkkkkkkdd',
  '...kkkkkkkkkkdnn',
  '......kkkkkkkdnn',
  '......kkkkkkkdnn',
  '......kkkkkkkdnn',
  '......kkkkkkkdnn',
  '.......kkkkkkdnn',
  '.......kkkkkkkdd',
  '........kkkkkkkk',
  '.........kkkkkkk',
  '.......kkdddkkkk',                                       // 20: chin and shoulders
  '......kkkkkkdddd',
  '......kkkkkkkkkk',
  '.....kkkkkkkkkkk',
  '.....kkkkkkkkkkk',
  '....kkkkkdkkkkkk',
  '....kkkkdkkkkkkk',
  '....kkkkdkkkkkkk',
  '....kkkkdkkkkkkk',
  '....kkkkdkkkkkkk',
  '....kkkkdkkkkkkk']);
const EYES = eyes(31, {open:[[11,10],[10,11],[11,11]], shut:[[10,11],[11,11]], happy:[[10,10],[9,11],[11,11]]});
export const SHAPES = {
  full:{rows:FULL, eyes:EYES, nose:[14,11,3,6]},
  head:{rows:[...FULL.slice(0,20), '.'.repeat(12)+'k'.repeat(7)+'.'.repeat(12)], eyes:EYES, nose:[14,11,3,6]},
  small:{rows:half(false, [
    '.kkkk..',
    'kkddkkk',
    'kdddkkk',
    'kdddkkk',
    'kkdkkkk',
    '.kkkkkn',
    '..kkkkn',
    '..kkkkn',
    '..kkkkn',
    '...kkkk',
    '....kkk']), eyes:eyes(14, {open:[[4,5],[4,6]], shut:[[4,6]], happy:[[4,5],[3,6],[5,6]]}), nose:[6,5,2,4]},
  mini:{rows:half(true, [
    '.kk.kk',
    'kdkkkk',
    'kdkkkk',
    '.kkkkk',
    '..kkkn',
    '..kkkn',
    '...kkn',
    '....kk']), eyes:eyes(11, {open:[[3,3]], shut:[], happy:[[3,2]]}), nose:[5,4,1,3]},
};
for (const s of Object.values(SHAPES)) { s.w = s.rows[0].length; s.h = s.rows.length; }
