// Pure formatting and ordering helpers for the /usage page.
import type { UsageAgent, UsageBy, UsageCost, UsageLimit, UsageUsed, UsageWhy } from "../wire.ts";

export const DAY_OPTIONS = [1, 7, 30] as const;
export type UsageDays = (typeof DAY_OPTIONS)[number];

export const BY_OPTIONS: readonly { value: UsageBy; label: string }[] = [
  { value: "agent", label: "Agent" },
  { value: "project", label: "Project" },
  { value: "model", label: "Model" },
  { value: "day", label: "Day" },
  { value: "thread", label: "Thread" },
];

const AGENT_ORDER = ["claude", "codex", "agy", "pi", "grok", "opencode"];
const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

export function fmtTokens(n: number): string {
  if (n >= 999_500) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1000) return `${Math.round(n / 1000)}k`;
  return String(Math.round(n));
}

export const fmtUsd = (usd: number): string => `$${usd.toFixed(2)}`;

const pad2 = (n: number): string => String(n).padStart(2, "0");

/** 24-hour local clock: `HH:MM` when same local calendar day, else `Wed 01:00`. */
export function fmtClock(iso: string, now: Date): string {
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return "";
  const hhmm = `${pad2(at.getHours())}:${pad2(at.getMinutes())}`;
  const sameDay =
    at.getFullYear() === now.getFullYear() &&
    at.getMonth() === now.getMonth() &&
    at.getDate() === now.getDate();
  return sameDay ? hhmm : `${DAYS[at.getDay()] ?? ""} ${hhmm}`.trim();
}

/** Local YYYY-MM-DD day label: `Today` for today, else `Tue 22 Dec`. */
export function fmtDayLabel(day: string, now: Date): string {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day);
  if (!match) return day;
  const year = Number(match[1]);
  const month = Number(match[2]) - 1;
  const date = Number(match[3]);
  if (year === now.getFullYear() && month === now.getMonth() && date === now.getDate()) return "Today";
  const d = new Date(year, month, date);
  return `${DAYS[d.getDay()] ?? ""} ${date} ${MONTHS[month] ?? ""}`.trim();
}

/** `2026-12-23` -> `23 Dec`. */
export function fmtPricesDate(iso: string | undefined): string | undefined {
  if (!iso) return undefined;
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  if (!match) return iso;
  const month = Number(match[2]) - 1;
  const date = Number(match[3]);
  const name = MONTHS[month];
  return name ? `${date} ${name}` : iso;
}

/** Canonical agent order matching the approved stills. */
export function sortAgents(agents: readonly UsageAgent[]): UsageAgent[] {
  return [...agents].sort((a, b) => {
    const ai = AGENT_ORDER.indexOf(a.name);
    const bi = AGENT_ORDER.indexOf(b.name);
    return (ai === -1 ? AGENT_ORDER.length : ai) - (bi === -1 ? AGENT_ORDER.length : bi) || a.name.localeCompare(b.name);
  });
}

/** Display name for a limit's model scope (`"opencode-go/"` -> `"OpenCode Go"`, never raw). */
export function limitModelLabel(models: readonly string[] | undefined): string | undefined {
  if (!models || models.length === 0) return undefined;
  return models.map((m) => (m === "opencode-go/" ? "OpenCode Go" : m)).join(", ");
}

/** Display subtitle under an agent name: account (when several), plan name, and/or model scope. */
export function agentSubtitle(
  agent: UsageAgent,
  account?: string,
  showAccount = false,
  models?: readonly string[],
): string | undefined {
  const plan = agent.plans?.find((p) => (p.account ?? "") === (account ?? ""))?.name;
  const parts: string[] = [];
  if (showAccount && account) parts.push(account);
  if (plan) parts.push(plan.slice(0, 1).toUpperCase() + plan.slice(1));
  const scope = limitModelLabel(models);
  if (scope) parts.push(scope);
  return parts.length > 0 ? parts.join(" · ") : undefined;
}

/** Known percentage (0..100), or `undefined` when not known. Never turns unknown into 0%. */
export function limitPercent(l: UsageLimit): number | undefined {
  if (l.reached) return 100;
  if (l.used_percent === undefined || !Number.isFinite(l.used_percent)) return undefined;
  return Math.max(0, Math.min(100, l.used_percent));
}

export const isLimitHot = (l: UsageLimit): boolean =>
  l.reached || (l.used_percent !== undefined && l.used_percent >= 80);

export const isAskedLimit = (l: UsageLimit): boolean => l.from.endsWith("'s own answer");

export function limitTimeText(l: UsageLimit, now: Date): string {
  const when = l.resets_at ? fmtClock(l.resets_at, now) : "";
  const base = l.reached
    ? when ? `goes on ${when}` : "end not known"
    : when ? `resets ${when}` : "";
  if (!isAskedLimit(l)) return base;
  const asked = fmtClock(l.as_of, now);
  if (!asked) return base;
  return base ? `${base}, as of ${asked}` : `as of ${asked}`;
}

export function whyLabel(why: UsageWhy | undefined): string {
  if (!why) return "Not known yet";
  const text = why.replace(/'/g, "’");
  return text.slice(0, 1).toUpperCase() + text.slice(1);
}

export function dayLabel(days: UsageDays): string {
  return days === 1 ? "Today" : `${days} days`;
}

export function totalTokens(rows: readonly UsageUsed[]): { input: number; cached: number; output: number } {
  let input = 0;
  let cached = 0;
  let output = 0;
  for (const r of rows) {
    input += r.input;
    cached += (r.cache_read ?? 0) + (r.cache_write ?? 0);
    output += r.output;
  }
  return { input, cached, output };
}

export function cachedOf(row: UsageUsed): number {
  return (row.cache_read ?? 0) + (row.cache_write ?? 0);
}

export function rowLabel(row: UsageUsed, by: UsageBy, now: Date): string {
  switch (by) {
    case "agent":
      return row.agent ?? "unknown";
    case "project":
      return row.project || "Other folders";
    case "model":
      return row.model || "requests that name no model";
    case "day":
      return row.day ? fmtDayLabel(row.day, now) : "";
    case "thread":
      return row.title || row.thread || "Untitled";
  }
}

export function rowDetail(row: UsageUsed): string {
  const parts: string[] = [];
  if (row.project) parts.push(row.project);
  if (row.subs !== undefined && row.subs > 0) {
    parts.push(row.subs === 1 ? "with 1 helper" : `with ${row.subs} helpers`);
  }
  return parts.join(" · ");
}

export function ownCostText(costs: readonly UsageCost[] | undefined): string | undefined {
  if (!costs || costs.length === 0) return undefined;
  return costs.map((c) => `${c.from} ${fmtUsd(c.usd)}`).join(", ");
}

export const USAGE_FULL_DAYS: UsageDays = 30;

export function asOfText(iso: string, now: Date): string {
  const t = fmtClock(iso, now);
  return t ? `Counted at ${t}` : "";
}

/** True when fewer than 30 days are whole (including 0 when nothing was ever counted). */
export const isCounting = (counted: number | undefined): counted is number =>
  counted !== undefined && counted < USAGE_FULL_DAYS;

/** Largest preset window that is already whole, or `undefined` when even Today isn't whole yet. */
export function pickReadyDays(counted: number): UsageDays | undefined {
  if (counted >= 7) return 7;
  if (counted >= 1) return 1;
  return undefined;
}

/** True when a day button covers more days than have been counted so far. */
export const isDayDisabled = (opt: UsageDays, counted30: number | undefined): boolean =>
  isCounting(counted30) && opt > counted30;

/** Track whole days out of 30 across queries for smaller windows. */
export function nextCounted30(
  prev: number | undefined,
  days: number,
  counted: number | undefined,
): number | undefined {
  if (days >= USAGE_FULL_DAYS) return isCounting(counted) ? counted : undefined;
  if (isCounting(counted)) return counted;
  return prev;
}

export function usageStatusText(counted30: number | undefined, asOf: string, now: Date): string {
  return isCounting(counted30) ? `Counting, ${counted30} of ${USAGE_FULL_DAYS} days` : asOfText(asOf, now);
}
