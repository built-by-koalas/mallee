import assert from "node:assert/strict";
import { test } from "node:test";
import type { UsageLimit } from "../wire.ts";
import {
  fmtDayLabel,
  fmtPricesDate,
  fmtTokens,
  hasMultipleAccounts,
  isLimitHot,
  limitPercent,
  limitTimeText,
  ownCostText,
  rowDetail,
  rowLabel,
  sortAgents,
  totalTokens,
  withoutText,
} from "./usage.ts";

test("fmtTokens formats k and M cleanly", () => {
  assert.equal(fmtTokens(420), "420");
  assert.equal(fmtTokens(724_000), "724k");
  assert.equal(fmtTokens(999_500), "1.0M");
  assert.equal(fmtTokens(5_900_000), "5.9M");
  assert.equal(fmtTokens(106_600_000), "106.6M");
});

test("unknown limit percent is never rendered as 0%", () => {
  const base: UsageLimit = { name: "week", reached: false, from: "test", as_of: "2026-12-23T12:00:00Z" };
  assert.equal(limitPercent(base), undefined);
  assert.equal(isLimitHot(base), false);
  assert.equal(limitPercent({ ...base, used_percent: 41 }), 41);
  assert.equal(isLimitHot({ ...base, used_percent: 79 }), false);
  assert.equal(isLimitHot({ ...base, used_percent: 80 }), true);
  assert.equal(limitPercent({ ...base, reached: true }), 100);
  assert.equal(isLimitHot({ ...base, reached: true }), true);
});

test("limitTimeText matches approved wording for resets, goes on and unknown end", () => {
  const now = new Date(2026, 11, 23, 12, 0);
  const sameDay = new Date(2026, 11, 23, 23, 10).toISOString();
  const laterDay = new Date(2026, 11, 25, 9, 0).toISOString();
  assert.equal(limitTimeText({ name: "5 hours", reached: false, resets_at: sameDay, from: "t", as_of: sameDay }, now), "resets 23:10");
  assert.equal(limitTimeText({ name: "week", reached: false, resets_at: laterDay, from: "t", as_of: sameDay }, now), "resets Fri 09:00");
  assert.equal(limitTimeText({ name: "week", reached: true, resets_at: laterDay, from: "t", as_of: sameDay }, now), "goes on Fri 09:00");
  assert.equal(limitTimeText({ name: "week", reached: true, from: "t", as_of: sameDay }, now), "end not known");
});

test("hasMultipleAccounts shows account only when more than one exists", () => {
  const l = (account?: string): UsageLimit => ({ name: "week", reached: false, from: "t", as_of: "2026-12-23T12:00:00Z", ...(account ? { account } : {}) });
  assert.equal(hasMultipleAccounts([l(), l()]), false);
  assert.equal(hasMultipleAccounts([l(), l("work")]), true);
});

test("sortAgents follows approved order", () => {
  const sorted = sortAgents([
    { name: "opencode", limits: [] },
    { name: "grok", limits: [] },
    { name: "claude", limits: [] },
    { name: "pi", limits: [] },
    { name: "agy", limits: [] },
    { name: "codex", limits: [] },
  ]);
  assert.deepEqual(sorted.map((a) => a.name), ["claude", "codex", "agy", "pi", "grok", "opencode"]);
});

test("totals, labels, prices date and footers match approved strings", () => {
  const now = new Date(2026, 11, 23, 12, 0);
  assert.equal(fmtDayLabel("2026-12-23", now), "Today");
  assert.equal(fmtDayLabel("2026-12-22", now), "Tue 22 Dec");
  assert.equal(fmtPricesDate("2026-12-23"), "23 Dec");
  assert.equal(withoutText(["GLM 6"]), "Without GLM 6: no price known.");
  assert.equal(withoutText([""]), "Without unnamed replies: no price known.");
  assert.equal(withoutText([]), undefined);
  assert.equal(ownCostText([{ from: "opencode", usd: 6.62, replies: 4 }, { from: "pi", usd: 2.1, replies: 2 }]), "opencode $6.62, pi $2.10");
  assert.deepEqual(
    totalTokens([
      { input: 100, cache_read: 500, cache_write: 20, output: 30, replies: 1 },
      { input: 200, cache_read: 300, output: 40, replies: 1 },
    ]),
    { input: 300, cached: 820, output: 70 },
  );
  assert.equal(rowLabel({ project: "", input: 0, output: 0, replies: 0 }, "project", now), "Other folders");
  assert.equal(rowLabel({ model: "", input: 0, output: 0, replies: 0 }, "model", now), "unnamed replies");
  assert.equal(rowDetail({ project: "shop", subs: 3, input: 0, output: 0, replies: 0 }), "shop · with 3 helpers");
});
