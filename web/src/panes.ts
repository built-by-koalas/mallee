import type { Pane, PaneSide, Panes } from "./wire.ts";

function columns(side:PaneSide|undefined) {
  return side?.split==="beside" && side.panes.length===2?2:1;
}

// A narrow viewport combines tab strips without changing the saved arrangement.
export function strips(side:PaneSide|undefined,beside:boolean,below:boolean):Pane[] {
  if(!side?.panes.length)return [{tabs:[],current:0}];
  if(side.panes.length===1 || (side.split==="beside"?beside:below))return side.panes;
  const current=side.panes[side.front]!.current+(side.front===0?0:side.panes[0]!.tabs.length);
  return [{tabs:side.panes.flatMap(p=>p.tabs),current}];
}

export function layout(p:Panes|undefined,width:number,height:number,both:boolean,tools:boolean){
  const a=tools&&!both?0:columns(p?.left);
  const b=tools?columns(p?.right):0;
  const beside=width>=320*(a+b) && width>720;
  const below=height>=520 && width>720;
  const left=strips(p?.left,beside,below);
  const right=strips(p?.right,beside,below);
  const split=both&&beside&&(a+b>2);
  const across=split?Math.max(320*a,Math.min(width-320*b,width*2*a/(2*a+3*b))):undefined;
  return {left,right,across};
}
