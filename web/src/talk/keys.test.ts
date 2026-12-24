import { test } from "node:test";
import assert from "node:assert/strict";
import { goesToLine, turns, type Pressed } from "./keys.ts";

const press = (more: Partial<Pressed>): Pressed => ({ code: "KeyN", key: "n", ctrl: false, alt: false, meta: false, shift: false, composing: false, ...more });

test("Ctrl+N changes the layout, Alt+N only off a Mac, AltGr and a plain n never", () => {
  assert.equal(turns(press({ ctrl: true }), true), true);
  assert.equal(turns(press({ alt: true }), false), true);
  assert.equal(turns(press({ alt: true }), true), false);
  assert.equal(turns(press({ ctrl: true, alt: true }), false), false);
  assert.equal(turns(press({}), false), false);
});

test("only a bare Enter goes to the writing line", () => {
  assert.equal(goesToLine(press({ key: "Enter" })), true);
  assert.equal(goesToLine(press({ key: "Enter", composing: true })), false);
  assert.equal(goesToLine(press({ key: "Enter", shift: true })), false);
  assert.equal(goesToLine(press({ key: "a" })), false);
});
