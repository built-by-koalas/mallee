import { test } from "node:test";
import assert from "node:assert/strict";
import { folded } from "./trace.ts";

const shape = (lines: string[]) => folded(lines).map((p) => [p.lines.length, p.folded]);

test("foreign frames fold, ours and the message stay, and no line is lost", () => {
  const js = ["Error: no", "    at total (/home/jo/shop/src/till.ts:3:1)", "    at run (/home/jo/shop/node_modules/x/i.js:1:1)", "    at node:internal/test:1:1", "done"];
  assert.deepEqual(shape(js), [[2, false], [2, true], [1, false]]);
  assert.deepEqual(folded(js).flatMap((p) => p.lines), js);
  const py = ["Traceback:", '  File "/usr/lib/python3/site-packages/a.py", line 1', "    go()", '  File "shop/till.py", line 2', "    total()"];
  assert.deepEqual(shape(py), [[1, false], [2, true], [2, false]]);
});

test("one foreign line alone, and words that only name the folder, stay", () => {
  assert.deepEqual(shape(["    at node:internal/x:1:1", "ok"]), [[2, false]]);
  assert.deepEqual(shape(["see node_modules/ for more", "and node_modules/ again"]), [[2, false]]);
});
