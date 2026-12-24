import assert from "node:assert/strict";
import { test } from "node:test";
import { ansiLines, plain } from "./ansi.ts";

const E = "\x1b";

test("colours as written, as runs of text", () => {
  assert.deepEqual(ansiLines([`a ${E}[31mred${E}[0m b`]), [[{ text: "a " }, { text: "red", cls: "an-red" }, { text: " b" }]]);
  assert.deepEqual(ansiLines([`${E}[1;32mok`, `still${E}[m no`]), [[{ text: "ok", cls: "an-green an-bold" }], [{ text: "still", cls: "an-green an-bold" }, { text: " no" }]]);
  assert.deepEqual(ansiLines([`${E}[38;5;9mx${E}[38;2;1;2;3my${E}[90;48;5;200mz`]), [[{ text: "x", cls: "an-red" }, { text: "y" }, { text: "z", cls: "an-grey" }]]);
});

test("nothing but words and colours comes through", () => {
  assert.equal(plain(ansiLines([`${E}]8;;https://shop.example${E}\\link${E}]8;;${E}\\ ${E}[2K${E}[1Gdone\x07`])), "link done");
  assert.equal(plain(ansiLines(["10%\r50%\r100%\r", `cut off ${E}[3`, `and ${E}`])), "100%\ncut off \nand ");
  assert.equal(plain(ansiLines(["<b>not markup</b>\tkept"])), "<b>not markup</b>\tkept");
});
