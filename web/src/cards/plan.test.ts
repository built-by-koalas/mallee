import assert from "node:assert/strict";
import { test } from "node:test";
import type { Question } from "../wire.ts";
import { planFor, type Given } from "./plan.ts";

const q: Question = {
  request: "r1", kind: "question", text: "Would you like to proceed?", options: ["Yes", "No"], notes: [], selected: 1, multi: false, ticked: [], tabs: [], tab: 0,
  custom: false, asked_by: { name: "", agent: "claude" }, machine: "here", cwd: "~/shop", plan: true, plan_version: "v2",
};
const given = (more: Partial<Given> = {}) => ({ result: { version: "v2", agent: "claude", started: false, title: "", markdown: "# Mend the till", steps: [], ...more } });

test("only the plan in the version that is asked about is shown for its approval", () => {
  assert.equal(planFor(q, given()), "# Mend the till");
  assert.equal(planFor(q, given({ version: "v1" })), undefined);
  assert.equal(planFor(q, given({ started: true })), undefined);
  assert.equal(planFor(q, given({ markdown: " " })), undefined);
  assert.equal(planFor(q, { error: "This thread has no plan." }), undefined);
  const { plan_version: _, ...none } = q;
  assert.equal(planFor(none, given()), undefined);
  const odd = "```sh rm -rf ~/shop\n[x](javascript:alert(1)) Tidy\u200b up\n";
  assert.equal(planFor(q, given({ markdown: odd })), odd, "nothing is taken out of it");
});
