import assert from "node:assert/strict";
import { test } from "node:test";
import type { UsageLimit } from "../wire.ts";
import {
  asOfText,
  fmtDayLabel,
  fmtPricesDate,
  fmtTokens,
  hasMultipleAccounts,
  isCounting,
  isDayDisabled,
  isLimitHot,
  limitPercent,
  limitTimeText,
  nextCounted30,
  ownCostText,
  pickReadyDays,
  rowDetail,
  rowLabel,
  sortAgents,
  totalTokens,
  usageStatusText,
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
  assert.equal(withoutText(undefined, 1), "Without 1 request that names no model.");
  assert.equal(withoutText([], 3), "Without 3 requests that name no model.");
  assert.equal(withoutText(["GLM 6"], 3), "Without GLM 6: no price known. Without 3 requests that name no model.");
  assert.equal(withoutText([""]), undefined);
  assert.equal(withoutText([], 0), undefined);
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

test("counted=0 and partial counts stay counting across smaller windows", () => {
  const now = new Date(2026, 11, 23, 12, 0);
  const asOf = new Date(2026, 11, 23, 11, 42).toISOString();

  // Nothing ever counted yet: Some(0) is counting, not falsy, and disables all windows.
  assert.equal(isCounting(0), true);
  assert.equal(isCounting(12), true);
  assert.equal(isCounting(30), false);
  assert.equal(isCounting(undefined), false);
  assert.equal(pickReadyDays(0), undefined);
  assert.equal(pickReadyDays(3), 1);
  assert.equal(pickReadyDays(12), 7);
  assert.equal(isDayDisabled(1, 0), true);
  assert.equal(isDayDisabled(7, 0), true);
  assert.equal(isDayDisabled(30, 0), true);
  assert.equal(isDayDisabled(1, 3), false);
  assert.equal(isDayDisabled(7, 3), true);
  assert.equal(isDayDisabled(7, 12), false);
  assert.equal(isDayDisabled(30, 12), true);
  assert.equal(isDayDisabled(30, undefined), false);

  // Switching from 30 days (counted=12) to 7 days (counted=undefined) preserves counted30=12.
  assert.equal(nextCounted30(undefined, 30, 0), 0);
  assert.equal(nextCounted30(undefined, 30, 12), 12);
  assert.equal(nextCounted30(12, 7, undefined), 12);
  assert.equal(nextCounted30(0, 7, 0), 0);
  assert.equal(nextCounted30(12, 30, 15), 15);
  assert.equal(nextCounted30(15, 30, undefined), undefined);

  assert.equal(usageStatusText(0, asOf, now), "Counting, 0 of 30 days");
  assert.equal(usageStatusText(12, asOf, now), "Counting, 12 of 30 days");
  assert.equal(usageStatusText(undefined, asOf, now), "Counted at 11:42");
  assert.equal(asOfText(asOf, now), "Counted at 11:42");
});
