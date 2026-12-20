// The same scene runs on mllee.dev and supplies the terminal's pre-rendered frames.
// Regenerate the checked-in artwork with node design/mark.mjs.
const mark=[
  '......llm.......','.....lmmmn......','....lmmnmmn.....','.lm..mn.mnn..lm.',
  'lmmn.n.Wn.n.lmmn','mn.n...Ww...mn.n','.n.W...Ww...W..n','...W...Ww...W...',
  '...W...Ww...W...','gggggggggggggggg'
];
// Project the pixel mark as solid volumes onto a character grid.
const palette={l:'#beffdf',m:'#78f4c7',n:'#49bea6',W:'#fff2dd',w:'#e1cdb3',g:'#60db9f',R:'#eeae78'};
const depth={l:1.25,m:1.55,n:1.15,W:.78,w:.78,g:.92};
const ramp='.:;+x*o%8&##$@';
function shades(hex){
  const color=parseInt(hex.slice(1),16);
  const rgb=[color>>16,(color>>8)&255,color&255];
  return Array.from({length:32},(_,level)=>{
    const ink=rgb.map(s=>Math.min(255,Math.round(s*(.55+.028*level))));
    return {glyph:ramp[Math.min(ramp.length-1,level>>1)],ink,css:'rgb('+ink.join(',')+')'};
  });
}
const colors=Object.fromEntries(Object.entries(palette).map(([key,hex])=>[key,shades(hex)]));
const blocks=[];
mark.forEach((row,j)=>[...row].forEach((key,i)=>{
  if(key==='.') return;
  const height=key==='g' ? .33 : .5;
  blocks.push({x:i-7.5,y:j-7+height,z:depth[key],height,shades:colors[key]});
}));

// A common rootstock fans out beneath all three trunks. Each point is x, y, z, radius.
const roots=[];
function root(...path){
  for(let i=1;i<path.length;i++){
    const [x,y,z,r]=path[i-1], [u,v,w,s]=path[i];
    const steps=Math.ceil(10*Math.hypot(u-x,v-y,w-z));
    for(let j=0;j<steps;j++){
      const p=j/steps;
      roots.push([x+(u-x)*p,y+(v-y)*p,z+(w-z)*p,r+(s-r)*p]);
    }
  }
}
root([0,2.75,0,.8],[0,3.35,0,.67],[-.18,4.4,.12,.44],[.18,5.4,.3,.28],[.12,6.45,.3,.17],[-.4,7.28,0,.04]);
for(const side of [-1,1]){
  const branch=(...points)=>root(...points.map(([x,y,z,r])=>[x*side,y,z*side,r]));
  branch([0,3,0,.59],[1.35,4.1,.25,.4],[2.4,4.45,.15,.28],[3.65,4.08,0,.32],[4.4,3.45,0,.42],[4.5,2.55,0,.5]);
  branch([4.5,3.08,0,.38],[5.42,3.74,-.26,.27],[6.85,4.08,-.55,.14],[7.75,4.9,-.47,.04]);
  branch([5.42,3.74,-.26,.19],[5.76,4.97,-.42,.14],[6.58,5.5,-.28,.04]);
  branch([4.22,3.57,0,.31],[4.15,4.72,.43,.24],[3.56,5.65,.7,.18],[3.7,6.36,.65,.04]);
  branch([4.15,4.72,.43,.15],[4.79,5.22,.72,.11],[5.17,5.9,.92,.04]);
  branch([2.4,4.45,.15,.25],[2.1,5.55,-.16,.17],[1.34,6.18,-.4,.1],[1.22,6.94,-.38,.04]);
  branch([2.1,5.55,-.16,.14],[2.66,6.05,.3,.04]);
}
root([-.18,4.4,.12,.26],[-1.04,5.12,1,.17],[-1.31,5.62,1.25,.04]);
root([.18,5.4,.3,.19],[.98,5.76,.88,.1],[1.38,6.33,1.22,.04]);

export function makeGrove(cols,rows,sx,sy){
  const buffer=new Float32Array(cols*rows), pixels=new Array(cols*rows);
  return function frame(t,angle=.48*Math.sin(t+.65),pitch=.21+.085*Math.cos(t)){
    const a=Math.cos(angle), b=Math.sin(angle), c=Math.cos(pitch), d=Math.sin(pitch);
    const axes=[[a,-b*d,-b*c],[0,c,-d],[b,a*d,a*c]];
    const vectors=axes.map(([x,y,z])=>[sx*x,sy*y,z]);
    buffer.fill(-Infinity); pixels.fill(null);
    for(const block of blocks){
      const {x,y,z}=block, center=[cols/2+sx*x*a,rows/2+sy*(y*c-x*b*d),-x*b*c-y*d], radius=[.5,block.height,z];
      for(let k=0;k<3;k++){
        const [nx,ny,nz]=axes[k], side=Math.sign(nz);
        if(Math.abs(nz)<.001) continue;
        const i=(k+1)%3, j=(k+2)%3, u=vectors[i],v=vectors[j];
        const [ox,oy,oz]=center.map((val,h)=>val+side*radius[k]*vectors[k][h]);
        const dx=Math.abs(u[0])*radius[i]+Math.abs(v[0])*radius[j],dy=Math.abs(u[1])*radius[i]+Math.abs(v[1])*radius[j];
        const det=u[0]*v[1]-u[1]*v[0];
        const light=.6+side*(-.24*nx-.67*ny+.58*nz);
        for(let row=Math.max(0,Math.ceil(oy-dy-.5));row<=Math.min(rows-1,oy+dy-.5);row++){
          for(let col=Math.max(0,Math.ceil(ox-dx-.5));col<=Math.min(cols-1,ox+dx-.5);col++){
            const X=col+.5-ox, Y=row+.5-oy;
            const f=(X*v[1]-Y*v[0])/det, g=(Y*u[0]-X*u[1])/det;
            if(Math.abs(f)>radius[i]+1e-6 || Math.abs(g)>radius[j]+1e-6) continue;
            const h=oz+f*u[2]+g*v[2], n=row*cols+col;
            if(buffer[n]>=h) continue;
            buffer[n]=h;
            const glint=Math.max(0,Math.cos(col*.30/sx+row*.29/sy-t*2))**14;
            const noise=(n*37%97)/97, lum=light+.36*glint+.08*noise+.04*h;
            pixels[n]=block.shades[Math.max(0,Math.min(31,Math.floor(18.6*lum+3.4*noise)))];
          }
        }
      }
    }
    // Project the tapered roots into the same depth buffer as the ground.
    for(const [x,y,z,r] of roots){
      const ox=cols/2+sx*(a*x+b*z),oy=rows/2+sy*(c*y+d*(a*z-b*x)),oz=c*(a*z-b*x)-d*y;
      const rx=Math.max(.66,r*sx),ry=Math.max(.66,r*sy);
      const wave=Math.max(0,Math.cos(y-.1*x-2*t))**10;
      for(let row=Math.max(0,Math.ceil(oy-ry-.5));row<=Math.min(rows-1,oy+ry-.5);row++){
        for(let col=Math.max(0,Math.ceil(ox-rx-.5));col<=Math.min(cols-1,ox+rx-.5);col++){
          const u=(col+.5-ox)/rx,v=(row+.5-oy)/ry, d2=u*u+v*v;
          if(d2>1)continue;
          const n=row*cols+col,height=oz+r*Math.sqrt(1-d2);
          if(buffer[n]>=height)continue;
          buffer[n]=height;
          const level=Math.round(6+Math.min(14,28*r)+6*wave-3*v-2*u);
          pixels[n]=colors.R[Math.max(0,Math.min(31,level))];
        }
      }
    }
    return pixels;
  }
}

// Row masks for M, a, l, l, e, e. Snap each row to whole terminal cells.
export const letters=[
  ['#...#','.....','#.','#.','.....','.....'],
  ['##.##','.....','#.','#.','.....','.....'],
  ['#.#.#','.###.','#.','#.','.###.','.###.'],
  ['#.#.#','....#','#.','#.','#...#','#...#'],
  ['#...#','.####','#.','#.','#####','#####'],
  ['#...#','#...#','#.','#.','#....','#....'],
  ['#...#','.####','##','##','.####','.####']
].map(row=>row.join('.'));
const wordWidth=letters[0].length;
function wordGrid(w,h,aspect){
  const grid=new Array(w*h).fill(null);
  // Keep narrow terminal letters on whole cells.
  const available=w<=56 ? w : w*.88;
  const sx=w<56 ? 1 : Math.min(available/wordWidth,h*.88/letters.length/aspect);
  const sy=Math.max(1,sx*aspect);
  const left=(w-wordWidth*sx)/2, top=(h-letters.length*sy)/2;
  for(let y=0;y<h;y++)for(let x=0;x<w;x++){
    const u=(x+.5-left)/sx, v=(y+.5-top)/sy;
    if(letters[Math.floor(v)]?.[Math.floor(u)]!=='#')continue;
    const edge=v%1<.27 && letters[Math.floor(v)-1]?.[Math.floor(u)]!=='#';
    grid[y*w+x]=[x*.105+y*.18,edge?25:17+(x*7+y*13)%5,v<4.9?colors.m:colors.n];
  }
  return t=>grid.map(cell=>cell?cell[2][cell[1]+Math.round(6*Math.max(0,Math.cos(cell[0]-2*t))**8)]:null);
}

// Match cells in scan order so the same flecks trace the same arc on the way back.
function transform(a,b,p,w,h){
  const positions=cells=>cells.flatMap((c,n)=>c?[n]:[]);
  const from=positions(a),to=positions(b), count=Math.max(from.length,to.length);
  const cells=new Array(w*h).fill(null);
  for(let i=0;i<count;i++){
    const start=from[Math.floor(i*from.length/count)],end=to[Math.floor(i*to.length/count)];
    const s=Math.min(1,Math.max(0,(p-.18*(i%37)/37)/.82)), f=s*s*(3-2*s);
    const arc=Math.sin(f*Math.PI);
    const x=Math.round((start%w)*(1-f)+(end%w)*f+Math.sin(i*13)*arc*w*.08);
    const y=Math.round(Math.floor(start/w)*(1-f)+Math.floor(end/w)*f+Math.sin(i*3.7)*arc*h*.21);
    if(x<0 || x>=w || y<0 || y>=h)continue;
    const ink=f<.5?a[start]:b[end];
    cells[y*w+x]=arc<.35?ink:{ink:ink.ink,css:ink.css,glyph:'.*+:'[i%4]};
  }
  return cells;
}

// Keep both poses still while their cells travel. One rotation cycle closes the loop.
export const cycleMs=10200;
export function logo(cols,rows,aspect){
  const sx=Math.min(cols/19,rows/(16.4*aspect));
  const trees=makeGrove(cols,rows,sx,sx*aspect), word=wordGrid(cols,rows,aspect);
  return elapsed=>{
    const ms=elapsed%cycleMs;
    const motion=Math.min(ms,4200)+Math.min(3000,Math.max(0,ms-5700));
    const t=motion*(2*Math.PI/7200);
    if(ms<=4200)return trees(t);
    if(ms>=5700 && ms<=8700)return word(t);
    const p=ms<5700 ? (ms-4200)/1500 : (cycleMs-ms)/1500;
    return transform(trees(t),word(t),p,cols,rows);
  };
}
