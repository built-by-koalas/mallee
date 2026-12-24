import { Fragment, type JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import type { Link } from "../link.ts";
import { Icon, Logo } from "../Marks.tsx";
import { Rows } from "../pieces/Empty.tsx";
import { Top } from "../Top.tsx";
import type { AgentName, UsageAgent, UsageAnswer, UsageBy, UsageUsed } from "../wire.ts";
import {
  agentSubtitle,
  BY_OPTIONS,
  cachePair,
  DAY_OPTIONS,
  dayLabel,
  fitsChoice,
  fmtPricesDate,
  fmtTokens,
  fmtUsd,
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
  USAGE_FULL_DAYS,
  usageStatusText,
  type UsageDays,
} from "./usage.ts";
import "./usage.css";

export interface UsageProps {
  ask: Link["ask"];
  up: boolean;
  now: Date;
}

const POLL_MS = 2000;
const ASK_POLL_MS = 1000;
const REREAD_MS = 15_000;

function AgentNameCell({ name, subtitle }: { name: AgentName; subtitle?: string }): JSX.Element {
  return (
    <span class="us-agent">
      <Logo agent={name} />
      <span class="us-an">
        <span>{name}</span>
        {subtitle && <small>{subtitle}</small>}
      </span>
    </span>
  );
}

function Limits({
  agents,
  now,
  up,
  onAskAll,
  asking,
  claudeHint,
}: {
  agents: readonly UsageAgent[];
  now: Date;
  up: boolean;
  onAskAll: () => void;
  asking: boolean;
  claudeHint?: string | undefined;
}): JSX.Element {
  const ordered = sortAgents(agents);
  return (
    <section aria-labelledby="us-limits">
      <div class="us-hdr">
        <h2 id="us-limits">Limits</h2>
        <button
          type="button"
          class="us-lnk"
          disabled={!up || asking}
          onClick={onAskAll}
        >
          {asking ? "Asking…" : "Ask all"}
        </button>
      </div>
      {ordered.map((agent) => {
        const failed = agent.ask_failed !== undefined && (
          <div key={`${agent.name}-failed`} class="us-lim us-same">
            <span class="us-agent" />
            <span class="us-ask-err">{agent.ask_failed}</span>
          </div>
        );
        const hint = agent.name === "claude" && claudeHint !== undefined && (
          <div key="claude-hint" class="us-lim us-same">
            <span class="us-agent" />
            <span class="us-hint">{claudeHint}</span>
          </div>
        );
        if (agent.limits.length === 0) {
          const subtitle = agentSubtitle(agent);
          return (
            <Fragment key={agent.name}>
              <div class="us-lim">
                <AgentNameCell name={agent.name} {...(subtitle !== undefined && { subtitle })} />
                <span class="us-none">{agent.limits_why ?? "not known yet"}</span>
              </div>
              {failed}
              {hint}
            </Fragment>
          );
        }
        const multi = new Set(agent.limits.map((l) => l.account ?? "")).size > 1;
        return (
          <Fragment key={agent.name}>
            {agent.limits.map((lim, idx) => {
              const prev = idx > 0 ? agent.limits[idx - 1] : undefined;
              const same =
                prev !== undefined &&
                (prev.account ?? "") === (lim.account ?? "") &&
                (prev.models?.join(",") ?? "") === (lim.models?.join(",") ?? "");
              const pct = limitPercent(lim);
              const hot = isLimitHot(lim);
              const subtitle = agentSubtitle(agent, lim.account, multi, lim.models);
              const time = limitTimeText(lim, now);
              return (
                <div key={`${agent.name}-${lim.account ?? ""}-${lim.name}-${idx}`} class={`us-lim${hot ? " us-full" : ""}${same ? " us-same" : ""}`}>
                  {same ? <span class="us-agent" /> : <AgentNameCell name={agent.name} {...(subtitle !== undefined && { subtitle })} />}
                  <span class="us-w">{lim.name}</span>
                  {pct !== undefined ? (
                    <>
                      <progress class="us-bar" max={100} value={pct} aria-label={`${agent.name}, ${lim.name}, used`} />
                      <b>{lim.reached ? "reached" : `${Math.round(pct)}%`}</b>
                    </>
                  ) : (
                    <>
                      <span />
                      <span class="us-none">not known</span>
                    </>
                  )}
                  <span class="us-t">{time} · {lim.from.endsWith("'s own answer") ? "CLI" : lim.from.replace(/^.*?'s (own )?/, "")}</span>
                </div>
              );
            })}
            {failed}
            {hint}
          </Fragment>
        );
      })}
    </section>
  );
}

function TokenCells({ row }: { row: UsageUsed }): JSX.Element {
  return (
    <>
      <td>{fmtTokens(row.input)}</td>
      <td class="us-opt">{cachePair(row)}</td>
      <td>{fmtTokens(row.output)}</td>
      <td>
        {row.at_api_rates === undefined ? (
          <span class="us-no">
            <span class="us-long">no price known</span>
            <span class="us-short">no price</span>
          </span>
        ) : (
          fmtUsd(row.at_api_rates)
        )}
      </td>
    </>
  );
}

/** Token counts, plan limits and API-rate equivalents (never a bill). */
export function Usage({ ask, up, now }: UsageProps): JSX.Element {
  const [days, setDays] = useState<UsageDays>(USAGE_FULL_DAYS);
  const [by, setBy] = useState<UsageBy>("agent");
  const [data, setData] = useState<UsageAnswer>();
  const [counted30, setCounted30] = useState<number>();
  const [decisions, setDecisions] = useState<string[]>();
  const [askPressed, setAskPressed] = useState(false);
  const [error, setError] = useState<string>();
  /** the open row, by what it is grouped by: an agent, a project, a model or a day */
  const [openRow, setOpenRow] = useState<string>();
  /** the threads of one row in so many days, or why they couldn't be read: shown under no other */
  const [threads, setThreads] = useState<{ by: UsageBy; row: string; days: UsageDays; rows: UsageUsed[]; error?: string }>();
  const seq = useRef(0);
  const threadSeq = useRef(0);
  const readAt = useRef(Date.now());
  const [round, setRound] = useState(0);
  const [, setBeat] = useState(0);

  const load = (wantDays: UsageDays, wantBy: UsageBy): void => {
    const id = ++seq.current;
    readAt.current = Date.now();
    setError(undefined);
    void ask("usage", { days: wantDays, by: [wantBy] }).then((told) => {
      if (id !== seq.current) return;
      if ("error" in told) {
        setError(told.error);
        setAskPressed(false);
        return;
      }
      setData(told.result);
      setCounted30((prev) => nextCounted30(prev, wantDays, told.result.counted));
      if (!told.result.asking) setAskPressed(false);
    });
  };

  // Called only by pressing "Ask all" — never on opening or on a timer.
  const askAll = (): void => {
    if (!up || askPressed || data?.asking === true) return;
    setAskPressed(true);
    void ask("usage_ask", {}, crypto.randomUUID()).then((told) => {
      if ("error" in told) {
        setAskPressed(false);
        setError(told.error);
        return;
      }
      setError(undefined);
      load(days, by);
    });
  };

  const asking = askPressed || data?.asking === true;

  useEffect(() => {
    if (!up) return;
    load(days, by);
  }, [up, days, by]);

  const counting = isCounting(counted30);

  // While the page is seen: its age goes on, and every 15 s it reads anew without a word (at once when seen again).
  // What can't be read then leaves the numbers as they are, growing older. Nobody is asked for limits by this.
  const quiet = !up || counting || asking;
  useEffect(() => {
    // (one at a time: an answer slower than 15 s would else always be overtaken by the next)
    let reading = false;
    const beat = (): void => {
      if (document.hidden) return;
      setBeat((b) => b + 1);
      if (quiet || reading || Date.now() - readAt.current < REREAD_MS) return;
      reading = true;
      readAt.current = Date.now();
      const id = ++seq.current;
      void ask("usage", { days, by: [by] }).then((told) => {
        reading = false;
        if (id !== seq.current || "error" in told) return;
        setError(undefined);
        setData(told.result);
        setCounted30((prev) => nextCounted30(prev, days, told.result.counted));
        setRound((r) => r + 1);
      });
    };
    const timer = setInterval(beat, 1000);
    document.addEventListener("visibilitychange", beat);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", beat);
    };
  }, [quiet, days, by]);
  const fits = fitsChoice(data, days, by);
  const currentIncomplete = fits.sum && data?.counted !== undefined;
  // While counting, switch off windows that aren't whole yet (keep 30 only when nothing is ready).
  useEffect(() => {
    if (!isCounting(counted30) || days <= counted30) return;
    const ready = pickReadyDays(counted30);
    if (ready !== undefined) setDays(ready);
  }, [counted30, days]);

  // Poll 30 days while a count runs (even when viewing 1 or 7 days) so progress stays true
  // and 30 days re-enables with a fresh `as_of` once all 30 are whole.
  useEffect(() => {
    if (!up || !counting) return;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const tick = (): void => {
      const id = days === USAGE_FULL_DAYS ? ++seq.current : undefined;
      void ask("usage", { days: USAGE_FULL_DAYS, by: [days === USAGE_FULL_DAYS ? by : "agent"] }).then((told) => {
        if (cancelled) return;
        if ("error" in told) {
          timer = setTimeout(tick, POLL_MS);
          return;
        }
        const res = told.result;
        if (id !== undefined && id !== seq.current) {
          timer = setTimeout(tick, POLL_MS);
          return;
        }
        setCounted30((prev) => nextCounted30(prev, USAGE_FULL_DAYS, res.counted));
        if (id !== undefined) {
          setError(undefined);
          setData(res);
        } else if (!isCounting(res.counted)) {
          load(days, by);
          return;
        }
        if (isCounting(res.counted)) timer = setTimeout(tick, POLL_MS);
      });
    };
    timer = setTimeout(tick, POLL_MS);
    return () => {
      cancelled = true;
      if (timer !== undefined) clearTimeout(timer);
    };
  }, [up, counting, days, by]);

  // While "Ask all" runs, poll `usage` about once a second until `asking` becomes false.
  useEffect(() => {
    if (!up || data?.asking !== true) return;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const tick = (): void => {
      const id = ++seq.current;
      void ask("usage", { days, by: [by] }).then((told) => {
        if (cancelled) return;
        if ("error" in told) {
          timer = setTimeout(tick, ASK_POLL_MS);
          return;
        }
        if (id === seq.current) {
          setError(undefined);
          setData(told.result);
          setCounted30((prev) => nextCounted30(prev, days, told.result.counted));
        }
        if (told.result.asking) timer = setTimeout(tick, ASK_POLL_MS);
        else setAskPressed(false);
      });
    };
    timer = setTimeout(tick, ASK_POLL_MS);
    return () => {
      cancelled = true;
      if (timer !== undefined) clearTimeout(timer);
    };
  }, [up, data?.asking, days, by]);

  useEffect(() => {
    if (!up || by === "thread" || openRow === undefined || currentIncomplete) {
      setThreads(undefined);
      return;
    }
    const id = ++threadSeq.current;
    void ask("usage", { days, by: by === "project" ? [by, "thread"] : [by, "project", "thread"] }).then((told) => {
      if (id !== threadSeq.current) return;
      const of = { by, row: openRow, days };
      setThreads("error" in told ? { ...of, rows: [], error: told.error } : { ...of, rows: told.result.used.filter((r) => (r[by] ?? "") === openRow) });
    });
  }, [up, by, days, openRow, currentIncomplete, round]);

  const rows = data?.used ?? [];
  const under = threads?.by === by && threads.row === openRow && threads.days === days ? threads : undefined;
  const totals = totalTokens(rows);
  const pricesDate = fmtPricesDate(data?.prices_of);
  const without = data?.without;
  const plans = planText(data?.plan_times);
  const own = ownCostText(data?.own_cost);
  const byTitle = BY_OPTIONS.find((o) => o.value === by)?.label ?? "Agent";
  const status = data ? usageStatusText(counted30, data.as_of, new Date()) : "";

  return (
    <>
      <Top title="Usage" />
      <div class="scroll" tabIndex={0} role="region" aria-label="Usage">
        <div class="us-col">
          {error !== undefined && (
            <p class="us-err" role="alert">
              {error}
              <button type="button" class="plain" onClick={() => load(days, by)}>Try again</button>
            </p>
          )}
          {data === undefined && error === undefined && <Rows count={6} label="Reading usage" />}
          {data !== undefined && (
            <>
              <Limits agents={data.agents} now={now} up={up} onAskAll={askAll} asking={asking} claudeHint={data.claude_hint} />
              <section aria-labelledby="us-used">
                <div class="us-hdr">
                  <h2 id="us-used">Used</h2>
                  <div class="us-seg" role="group" aria-label="Days">
                    {DAY_OPTIONS.map((opt) => (
                      <button
                        key={opt}
                        type="button"
                        aria-pressed={days === opt}
                        disabled={isDayDisabled(opt, counted30)}
                        onClick={() => setDays(opt)}
                      >
                        {dayLabel(opt)}
                      </button>
                    ))}
                  </div>
                  <span class="us-age" role="status">{status}</span>
                </div>
                {currentIncomplete ? (
                  <p class="us-foot">Counting the last 30 days. Numbers appear as each day is ready.</p>
                ) : (
                  <>
                    {fits.sum && <div class="us-api">
                      <div class="us-sum">
                        {data.at_api_rates === undefined ? (
                          "No price known"
                        ) : (
                          <>
                            {fmtUsd(data.at_api_rates)}
                            <small>at API rates</small>
                          </>
                        )}
                      </div>
                      <p>
                        What the same tokens would cost at the makers’ public API prices{pricesDate ? ` of ${pricesDate}` : ""}. Not a bill.
                      </p>
                      {plans && <p>{plans}</p>}
                      {data.own_prices && <p>{data.own_prices}</p>}
                      {without && <p class="us-wo">{without}</p>}
                      {data.own_wrong && <p class="us-wo">{data.own_wrong}</p>}
                    </div>}
                    <div class="us-seg" role="group" aria-label="Group by">
                      {BY_OPTIONS.map((opt) => (
                        <button
                          key={opt.value}
                          type="button"
                          aria-pressed={by === opt.value}
                          onClick={() => {
                            setBy(opt.value);
                            if (opt.value !== by) setOpenRow(undefined);
                          }}
                        >
                          {opt.label}
                        </button>
                      ))}
                    </div>
                    {!fits.rows && error === undefined && <Rows count={6} label="Reading usage" />}
                    {fits.rows && <table class="us-table">
                      <thead>
                        <tr>
                          <th scope="col"><span class="hidden">{byTitle}</span></th>
                          <th scope="col">
                            <span class="us-long">Tokens in</span>
                            <span class="us-short">In</span>
                          </th>
                          <th scope="col" class="us-opt">Read/write</th>
                          <th scope="col">Out</th>
                          <th scope="col">At API rates</th>
                        </tr>
                      </thead>
                      <tbody>
                        {rows.map((row) => {
                          const label = rowLabel(row, by, now);
                          const rowAgent = by === "agent" ? row.agent : undefined;
                          const value = by === "thread" ? undefined : (row[by] ?? "");
                          const expanded = value !== undefined && openRow === value;
                          // (not by its place: a row that moves up as it grows keeps its button, and the keyboard on it)
                          const key = `${by}-${row.agent ?? ""}-${row.project ?? ""}-${row.model ?? ""}-${row.day ?? ""}-${row.thread ?? ""}`;
                          return (
                            <Fragment key={key}>
                              <tr>
                                <td>
                                  {value !== undefined ? (
                                    <button
                                      type="button"
                                      class="us-row-btn"
                                      aria-expanded={expanded}
                                      onClick={() => setOpenRow(expanded ? undefined : value)}
                                    >
                                      <Icon of="right" />
                                      {rowAgent !== undefined && <Logo agent={rowAgent} />}
                                      {label}
                                    </button>
                                  ) : (
                                    label
                                  )}
                                </td>
                                <TokenCells row={row} />
                              </tr>
                              {expanded && under?.error !== undefined && <tr class="us-in"><td colSpan={5} role="alert">{under.error}</td></tr>}
                              {expanded && under?.rows.map((sub, si) => {
                                const detail = rowDetail(sub);
                                return (
                                  <tr key={`${key}-t-${sub.thread ?? si}`} class="us-in">
                                    <td>
                                      {sub.title || sub.thread || "Untitled"}
                                      {detail && <small> · {detail}</small>}
                                    </td>
                                    <TokenCells row={sub} />
                                  </tr>
                                );
                              })}
                            </Fragment>
                          );
                        })}
                      </tbody>
                      <tfoot>
                        <tr>
                          <td>All</td>
                          <td>{fmtTokens(totals.input)}</td>
                          <td class="us-opt">{cachePair(totals)}</td>
                          <td>{fmtTokens(totals.output)}</td>
                          <td>{data.at_api_rates === undefined ? <span class="us-no">no price known</span> : fmtUsd(data.at_api_rates)}</td>
                        </tr>
                      </tfoot>
                    </table>}
                    {fits.sum && data.cache_summary && <p class="us-foot">{data.cache_summary}</p>}
                    {fits.sum && own && <p class="us-foot">Cost the agents give themselves: {own}</p>}
                  </>
                )}
                {data.not_counted?.map((item) => (
                  <p key={item.machine} class="us-foot">Not counted: {item.machine}, {item.why}.</p>
                ))}
              </section>
              <details class="us-foot" onToggle={(e) => {
                if (e.currentTarget.open) void ask("usage_decisions", {}).then((reply) => {
                  setDecisions("error" in reply ? [reply.error] : reply.result);
                });
              }}>
                <summary>Efficiency decisions</summary>
                {(decisions ?? ["Reading decisions…"]).map((line, i) => <p key={i}>{line}</p>)}
              </details>
            </>
          )}
        </div>
      </div>
    </>
  );
}
