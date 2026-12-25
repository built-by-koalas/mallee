import assert from "node:assert/strict";
import { test } from "node:test";
import type { UsageLimit } from "../wire.ts";
import {
  agentSubtitle,
  asOfText,
  fitsChoice,
  fmtDayLabel,
  fmtPricesDate,
  fmtTokens,
  isCounting,
  isDayDisabled,
  isLimitHot,
  limitPercent,
  limitTimeText,
  nextCounted30,
  ownCostText,
  pickReadyDays,
  planText,
  rowDetail,
  rowLabel,
  sortAgents,
  totalTokens,
  usageStatusText,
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
  assert.equal(limitTimeText({ name: "5 hours", reached: false, resets_at: sameDay, from: "t", as_of: sameDay }, now), "resets 23:10, as of 23:10");
  assert.equal(limitTimeText({ name: "week", reached: false, resets_at: laterDay, from: "t", as_of: sameDay }, now), "resets Fri 09:00, as of 23:10");
  assert.equal(limitTimeText({ name: "week", reached: true, resets_at: laterDay, from: "t", as_of: sameDay }, now), "goes on Fri 09:00, as of 23:10");
  assert.equal(limitTimeText({ name: "week", reached: true, from: "t", as_of: sameDay }, now), "end not known, as of 23:10");
  const askedAt = new Date(2026, 11, 23, 12, 4).toISOString();
  assert.equal(
    limitTimeText({ name: "week", reached: false, resets_at: laterDay, from: "opencode's own answer", as_of: askedAt }, now),
    "resets Fri 09:00, as of 12:04",
  );
  assert.equal(
    limitTimeText({ name: "week", reached: false, from: "grok's own answer", as_of: askedAt }, now),
    "as of 12:04",
  );
});

test("a day further off than the next five is said by its date, and so is one that is over", () => {
  const now = new Date(2026, 11, 23, 12, 0);
  const says = (at: Date, as_of = now): string =>
    limitTimeText({ name: "month", reached: false, resets_at: at.toISOString(), from: "grok's own answer", as_of: as_of.toISOString() }, now);
  assert.equal(says(new Date(2026, 11, 28, 1, 0)), "resets Mon 01:00, as of 12:00");
  assert.equal(says(new Date(2026, 11, 29, 1, 0)), "resets 29 Dec, as of 12:00");
  assert.equal(says(new Date(2027, 0, 20, 1, 0)), "resets 20 Jan, as of 12:00");
  assert.equal(says(new Date(2027, 0, 20, 1, 0), new Date(2026, 11, 22, 10, 40)), "resets 20 Jan, as of 22 Dec 10:40");
});

test("a limit read off agy's own screen says when it goes on, and when observed", () => {
  const now = new Date(2026, 11, 23, 12, 0);
  const menu = { name: "limit", reached: true, models: ["Gemini Neon"], from: "agy's own screen", as_of: now.toISOString() };
  assert.equal(limitTimeText({ ...menu, resets_at: new Date(2026, 11, 27, 18, 40).toISOString() }, now), "goes on Sun 18:40, as of 12:00");
  assert.equal(limitTimeText(menu, now), "end not known, as of 12:00");
});

test("an answer stands only under the days and the grouping it is of", () => {
  const answer = { days: 30, by: ["agent" as const] };
  assert.deepEqual(fitsChoice(answer, 30, "agent"), { sum: true, rows: true });
  assert.deepEqual(fitsChoice(answer, 30, "project"), { sum: true, rows: false });
  assert.deepEqual(fitsChoice(answer, 1, "agent"), { sum: false, rows: false });
  assert.deepEqual(fitsChoice(undefined, 30, "agent"), { sum: false, rows: false });
});

test("a plan is compared in the approved words, and only where a price was given", () => {
  assert.equal(planText([{ agent: "claude", times: "about 1.5" }, { agent: "codex", times: "about 2.6" }]), "claude about 1.5× its plan, codex about 2.6×.");
  assert.equal(planText([]), undefined);
  assert.equal(planText(undefined), undefined);
});

test("agentSubtitle formats account and plan name cleanly", () => {
  assert.equal(agentSubtitle({ name: "codex", limits: [], plans: [{ name: "plus" }] }), "Plus");
  assert.equal(agentSubtitle({ name: "claude", limits: [] }, "work", true), "work");
  assert.equal(agentSubtitle({ name: "claude", limits: [] }, "work", false), undefined);
  assert.equal(agentSubtitle({ name: "codex", limits: [], plans: [{ account: "work", name: "pro" }] }, "work", true), "work · Pro");
  assert.equal(agentSubtitle({ name: "codex", limits: [], plans: [{ account: "work", name: "pro" }] }, "other", true), "other");
  assert.equal(agentSubtitle({ name: "opencode", limits: [] }, undefined, false, ["opencode-go/"]), "OpenCode Go");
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
  assert.equal(fmtDayLabel("2026-12-22", now), "Yesterday");
  assert.equal(fmtDayLabel("2026-12-21", now), "Mon 21 Dec");
  assert.equal(fmtDayLabel("2026-11-30", new Date(2026, 11, 1, 0, 5)), "Yesterday");
  assert.equal(fmtPricesDate("2026-12-23"), "23 Dec");
  assert.equal(ownCostText([{ from: "opencode", usd: 6.62, replies: 4 }, { from: "pi", usd: 2.1, replies: 2 }]), "opencode $6.62, pi $2.10");
  assert.deepEqual(
    totalTokens([
      { input: 100, cache_read: 500, cache_write: 20, output: 30, replies: 1 },
      { input: 200, cache_read: 300, output: 40, replies: 1 },
    ]),
    { input: 300, cache_read: 800, cache_write: 20, output: 70 },
  );
  assert.equal(rowLabel({ project: "", input: 0, output: 0, replies: 0 }, "project", now), "Other folders");
  assert.equal(rowLabel({ input: 0, output: 0, replies: 0 }, "model", now), "requests that name no model");
  assert.equal(rowLabel({ model: "", input: 0, output: 0, replies: 0 }, "model", now), "requests that name no model");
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
  const after = (s: number): string => usageStatusText(undefined, asOf, new Date(Date.parse(asOf) + s * 1000));
  assert.deepEqual([0, 9, 10, 59, 60, 3599, 3600, 172_799, 172_800].map(after), [
    "updated just now", "updated just now", "updated 10 s ago", "updated 59 s ago", "updated 1 min ago", "updated 59 min ago",
    "updated 1 h ago", "updated 47 h ago", "updated 2 d ago",
  ]);
  assert.equal(asOfText("not a time", now), "");
});
