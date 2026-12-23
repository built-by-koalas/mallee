import assert from "node:assert/strict";
import { test } from "node:test";
import { counts, lettersOn, setLetters } from "./letters.ts";

test("turned off, a letter counts only with Ctrl or Cmd, and Esc, Enter, Tab and the arrows still do", () => {
  const key = (key: string, more = {}) => ({ key, ctrlKey: false, metaKey: false, ...more });
  const letters = ["g", ".", "?", "J", "/", "]"].map((k) => key(k));
  const others = [key("Escape"), key("Enter"), key("Tab"), key("ArrowDown"), key("p", { ctrlKey: true }), key("k", { metaKey: true })];
  assert.ok(lettersOn() && [...letters, ...others].every(counts), "on, where nothing was chosen");
  setLetters(false);
  assert.deepEqual([letters.some(counts), others.every(counts)], [false, true]);
  setLetters(true);
  assert.ok(letters.every(counts));
});
