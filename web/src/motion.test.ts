import assert from "node:assert/strict";
import test from "node:test";
import { paced } from "./motion.ts";

const whole = "The till adds up once, at the end, and not on every row.";

test("a reply is shown by whole words, all of it in the end, and never anything else", () => {
  let shown = "";
  for (let i = 0; i < 100 && shown !== whole; i++) {
    const next = paced(shown, whole, 40);
    assert.ok(whole.startsWith(next) && next.length > shown.length);
    assert.ok(next === whole || /\s/.test(whole[next.length] ?? ""), `cut inside a word: ${next}`);
    shown = next;
  }
  assert.equal(shown, whole);
});

test("a window that was behind another for long shows all at once", () => assert.equal(paced("The", whole, 1000), whole));

test("a reply that is told differently goes on from where both are the same", () => {
  const next = paced("The till counts", whole, 40);
  assert.ok(whole.startsWith(next) && next.startsWith("The till "));
  assert.equal(paced("The till counts wrong", "The till", 40), "The till");
});
