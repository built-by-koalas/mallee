import assert from "node:assert/strict";
import { test } from "node:test";
import type { Turn } from "../wire.ts";
import type { Entry } from "../world.ts";
import { said } from "./made-up.ts";
import { planOf } from "./plan.ts";

const entry = (turn: Turn, before = false): Entry => ({ id: `${turn.n}`, before, turn });
const call = (n: number, plan: string, status: string): Entry => entry({ ...said(n, "Used ExitPlanMode", plan), kind: "tool", name: "ExitPlanMode", status });
const asked = (n: number, text: string): Entry => entry({ ...said(n, text), kind: "asked" });

test("only the plan that waits is the one an approval is about", () => {
  assert.equal(planOf(undefined), undefined);
  assert.equal(planOf([asked(1, "Plan it"), call(2, "one", "")]), "one");
  assert.equal(planOf([asked(1, "Plan it"), entry(said(2, "Here it is", "one"))]), "one");
  // refused, and the next one isn't in the conversation yet
  assert.equal(planOf([call(2, "one", "rejected")]), undefined);
  assert.equal(planOf([call(2, "one", "rejected"), call(3, "two", "running")]), "two");
  assert.equal(planOf([entry(said(2, "", "one")), asked(3, "Not like that")]), undefined);
  assert.equal(planOf([entry(said(2, "", "one")), asked(3, "[mallee] news")]), "one");
  assert.equal(planOf([entry(said(2, "", "one"), true)]), undefined, "of the conversation before");
});
