import test from "node:test";
import assert from "node:assert/strict";
import { layout } from "./panes.ts";
import type { Pane, Panes } from "./wire.ts";

const pane=(name:string):Pane=>({tabs:[{kind:"note",name}],current:0});
const p:Panes={revision:1,right_open:true,
  left:{front:0,split:"beside",panes:[{tabs:[{kind:"begin",id:"a",project:null}],current:0}]},
  right:{front:1,split:"beside",panes:[pane("a"),pane("b")]}};

test("split widths leave every pane 320px, collapse and restore without mutating the active tab",()=>{
  assert.equal(layout(p,1180,760,true,true).across,320);
  assert.equal(layout(p,960,760,true,true).right.length,2);
  const small=layout(p,959,760,true,true);
  assert.equal(small.right.length,1);
  assert.equal(small.right[0]?.current,1);
  assert.deepEqual(layout(p,1440,900,true,true).right,p.right.panes);
  assert.equal(p.right.panes[1]?.current,0);
  assert.equal(layout(p,390,844,false,true).right.length,1);
});
test("stacked panes only share a row below the minimum height or on a phone",()=>{
  const stacked:Panes={...p,right:{...p.right,split:"below"}};
  assert.equal(layout(stacked,1180,520,true,true).right.length,2);
  assert.equal(layout(stacked,1180,519,true,true).right.length,1);
  assert.equal(layout(stacked,390,844,false,true).right.length,1);
});
