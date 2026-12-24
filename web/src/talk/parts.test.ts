import { test } from "node:test";
import assert from "node:assert/strict";
import { folded } from "./parts.ts";
import type { Block } from "../words.ts";

const b = (id: string, kind: Block["kind"]): Block => ({ id, kind, turns: [] });

test("a folded part hides up to your next message, not your messages or a Stopped", () => {
  const all = [b("1", "person"), b("2", "work"), b("3", "prose"), b("4", "marker"), b("5", "person"), b("6", "prose")];
  assert.deepEqual([...folded(all, new Set(["1"]))], ["2", "3"]);
  assert.equal(folded(all, new Set()).size, 0);
});
