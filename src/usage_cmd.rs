//! `mallee usage`: plan limits and token counts at the makers' public API rates, and the formatting shared with the terminal page.

mod tasks;

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::readers::{clock, offset, seconds, usage};
use usage::{Agent, Answer, By, Cost, Limit, NotCounted, PlanTimes, Used};

/// The order agents appear in the limits list, matching the approved design.
pub(crate) const LIMIT_ORDER: &[&str] = &["claude", "codex", "agy", "grok", "opencode", "pi"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const HELP: &str = "mallee usage [--days N] [--by agent,project,model,day,thread | --tasks] [--ask] [--json]";
pub(crate) const NO_PRICE: &str = "no price known";
pub(crate) const NEAR_PERCENT: f64 = 80.0;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Args {
    days: u32,
    by: Vec<By>,
    ask: bool,
    json: bool,
    tasks: bool,
}

fn parse_by(raw: &str) -> Result<Vec<By>, String> {
    let mut out = Vec::new();
    for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let by = match part.to_ascii_lowercase().as_str() {
            "agent" => By::Agent,
            "project" => By::Project,
            "model" => By::Model,
            "day" => By::Day,
            "thread" => By::Thread,
            _ => return Err(format!("mallee usage: unknown --by value {part}\n{HELP}")),
        };
        if !out.contains(&by) { out.push(by); }
    }
    if out.is_empty() { return Err(format!("mallee usage: --by needs at least one of agent, project, model, day, thread\n{HELP}")); }
    Ok(out)
}

fn parse_args(raw: &[String]) -> Result<Option<Args>, String> {
    let mut args = Args { days: 30, by: vec![By::Agent], ask: false, json: false, tasks: false };
    let mut it = raw.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" | "help" => return Ok(None),
            "--json" => args.json = true,
            "--tasks" => args.tasks = true,
            "--ask" => args.ask = true,
            "--days" => {
                let value = it.next().ok_or_else(|| format!("mallee usage: --days needs a number\n{HELP}"))?;
                let days = value.parse::<u32>().ok().filter(|n| (1..=usage::DAYS).contains(n))
                    .ok_or_else(|| format!("mallee usage: --days must be between 1 and {}\n{HELP}", usage::DAYS))?;
                args.days = days;
            }
            "--by" => {
                let value = it.next().ok_or_else(|| format!("mallee usage: --by needs a list\n{HELP}"))?;
                args.by = parse_by(value)?;
            }
            _ => return Err(format!("mallee usage: unknown argument {arg}\n{HELP}")),
        }
    }
    if args.tasks && raw.iter().any(|arg| arg == "--by") { return Err(HELP.into()); }
    Ok(Some(args))
}

pub fn run(raw: &[String]) -> Result<(), String> {
    let Some(args) = parse_args(raw)? else {
        println!("{HELP}");
        return Ok(());
    };
    if args.ask {
        usage::ask_all();
    }
    let ans = mallee::used::answer(args.days, &args.by).map_err(|e| format!("mallee usage: {e}"))?;
    if args.tasks { return tasks::run(&ans, args.json); }
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    if args.json {
        let written = serde_json::to_writer_pretty(&mut out, &ans).map_err(|e| format!("mallee usage: {e}"))
            .and_then(|()| writeln!(out).map_err(|e| e.to_string()));
        if let Err(e) = written {
            if out.flush().is_err() || e.contains("Broken pipe") { return Ok(()); }
            return Err(e);
        }
        let _ = out.flush();
        return Ok(());
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let color = std::io::IsTerminal::is_terminal(&std::io::stdout());
    let text = render_table(&ans, mallee::status_line::hint(), now, offset, color);
    if write!(out, "{text}").is_err() || out.flush().is_err() {
        return Ok(());
    }
    Ok(())
}

pub(crate) fn ordered_agents(agents: &[Agent]) -> Vec<&Agent> {
    let rank = |name: &str| LIMIT_ORDER.iter().position(|a| *a == name).unwrap_or(LIMIT_ORDER.len());
    let mut out: Vec<&Agent> = agents.iter().collect();
    out.sort_by_key(|a| rank(&a.name));
    out
}

pub(crate) fn fmt_tokens(n: u64) -> String {
    if n >= 999_500 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{}k", (n + 500) / 1_000)
    } else {
        n.to_string()
    }
}

pub(crate) fn fmt_usd(usd: f64) -> String {
    format!("${usd:.2}")
}

/// `"2026-12-23"` -> `"23 Dec"`.
pub(crate) fn prices_date(iso: &str) -> Option<String> {
    let rest = iso.get(..10)?;
    let mut parts = rest.split('-');
    let _year = parts.next()?.parse::<u32>().ok()?;
    let month = parts.next()?.parse::<usize>().ok().filter(|m| (1..=12).contains(m))?;
    let day = parts.next()?.parse::<u32>().ok().filter(|d| (1..=31).contains(d))?;
    Some(format!("{day} {}", MONTHS[month - 1]))
}

pub(crate) fn rates_note(prices_of: Option<&str>, sentence: bool) -> String {
    let of = prices_of.and_then(prices_date).map_or(String::new(), |d| format!(" of {d}"));
    if sentence {
        format!("At API rates: the makers' public prices{of}, not a bill.")
    } else {
        format!("the makers' public prices{of}, not a bill")
    }
}

pub(crate) fn cap_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

pub(crate) fn plan_of(agent: &Agent, account: &str) -> Option<String> {
    agent.plans.iter().find(|p| p.account == account && !p.name.is_empty()).map(|p| cap_first(&p.name))
}

pub(crate) fn models_label(models: &[String]) -> Option<String> {
    if models.is_empty() { return None; }
    if models.len() == 1 && models[0] == "opencode-go/" { return Some("OpenCode Go".into()); }
    Some(models.iter().map(|m| m.trim_end_matches('/')).collect::<Vec<_>>().join(", "))
}

pub(crate) fn window_label(l: &Limit) -> String {
    match models_label(&l.models) {
        Some(m) => format!("{} ({m})", l.name),
        None => l.name.clone(),
    }
}

pub(crate) fn limit_is_amber(l: &Limit) -> bool {
    l.reached || l.used_percent.is_some_and(|p| p >= NEAR_PERCENT)
}

/// Never returns `0%` for an unknown percentage.
pub(crate) fn limit_value(l: &Limit) -> String {
    if l.reached {
        "reached".into()
    } else if let Some(p) = l.used_percent {
        format!("{:.0}%", p.round())
    } else {
        "not known".into()
    }
}

pub(crate) fn limit_time(l: &Limit, now: i64, offset: &impl Fn(i64) -> i64) -> String {
    let reset = l.resets_at.map(|at| clock(at, now, offset));
    let says = match reset {
        Some(at) if l.reached => format!("goes on {at}"),
        Some(at) => format!("resets {at}"),
        None if l.reached => "end not known".into(),
        None => String::new(),
    };
    let source = l.from.split_once("'s ").map_or(l.from, |(_, source)| match source { "own answer" => "CLI", "own screen" => "screen", _ => source });
    let as_of = format!("as of {} · {source}", clock(l.as_of, now, offset));
    if says.is_empty() { as_of } else { format!("{says}, {as_of}") }
}

pub(crate) fn own_cost_line(costs: &[Cost]) -> Option<String> {
    if costs.is_empty() { return None; }
    let parts: Vec<String> = costs.iter().map(|c| format!("{} {}", c.from, fmt_usd(c.usd))).collect();
    Some(format!("Cost the agents give themselves: {}", parts.join(", ")))
}

/// "claude about 1.5× its plan, codex about 2.6×"
pub(crate) fn plan_line(times: &[PlanTimes]) -> Option<String> {
    let all: Vec<String> = times.iter().enumerate().map(|(i, p)| format!("{} {}×{}", p.agent, p.times, if i == 0 { " its plan" } else { "" })).collect();
    (!all.is_empty()).then(|| all.join(", "))
}

pub(crate) fn not_counted_lines(items: &[NotCounted]) -> Vec<String> {
    items.iter().map(|n| format!("Not counted: {}, {}.", n.machine, n.why)).collect()
}

pub(crate) fn cache_pair(read: u64, write: u64) -> String {
    format!("{}/{}", fmt_tokens(read), fmt_tokens(write))
}

pub(crate) fn totals(used: &[Used]) -> (u64, String, u64) {
    let (i, r, w, o) = used.iter().fold((0, 0, 0, 0), |(i, r, w, o), u| (i + u.input, r + u.cache_read, w + u.cache_write, o + u.output));
    (i, cache_pair(r, w), o)
}

pub(crate) fn days_label(days: u32) -> String {
    match days {
        1 => "today".into(),
        n => format!("{n} days"),
    }
}

/// "Today", "Yesterday", else "Tue 22 Dec"; `today` counts days since 1970 as the clock here has them.
fn day_words(day: &str, today: i64) -> String {
    let Some(at) = seconds(&format!("{day}T00:00:00Z")) else { return day.into() };
    let n = at.div_euclid(86400);
    match today - n {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => {
            let month = day.get(5..7).and_then(|m| m.parse::<usize>().ok()).and_then(|m| MONTHS.get(m.wrapping_sub(1)));
            let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][n.rem_euclid(7) as usize];
            format!("{weekday} {} {}", day.get(8..10).unwrap_or_default().trim_start_matches('0'), month.copied().unwrap_or_default())
        }
    }
}

pub(crate) fn used_label(u: &Used, by: &[By]) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let today = (now + offset(now)).div_euclid(86400);
    let parts: Vec<String> = by.iter().map(|b| match b {
        By::Agent => u.agent.as_deref().unwrap_or("unknown").into(),
        By::Project => u.project.as_deref().filter(|p| !p.is_empty()).unwrap_or("Other folders").into(),
        By::Model => u.model.as_deref().unwrap_or(usage::NO_MODEL).into(),
        By::Day => u.day.as_deref().map_or_else(|| "unknown".into(), |d| day_words(d, today)),
        By::Thread => u.title.as_deref().filter(|t| !t.is_empty()).or(u.thread.as_deref()).unwrap_or("Untitled").into(),
    }).collect();
    parts.join(" · ")
}

/// Group an agent's limits by account, preserving appearance order with `""` first.
pub(crate) fn by_account(limits: &[Limit]) -> Vec<(&str, Vec<&Limit>)> {
    let mut out: Vec<(&str, Vec<&Limit>)> = Vec::new();
    for l in limits {
        if let Some((_, list)) = out.iter_mut().find(|(a, _)| *a == l.account.as_str()) {
            list.push(l);
        } else {
            out.push((l.account.as_str(), vec![l]));
        }
    }
    out.sort_by_key(|(a, _)| !a.is_empty());
    out
}

fn paint(s: &str, code: &str, color: bool) -> String {
    if color { format!("\x1b[{code}m{s}\x1b[0m") } else { s.to_string() }
}

/// Titles, models and folders are others' words: none of them steers the terminal.
fn plain(s: &str) -> String { s.chars().filter(|c| !c.is_control()).collect() }

fn render_table(ans: &Answer, claude_hint: Option<&str>, now: i64, offset: impl Fn(i64) -> i64, color: bool) -> String {
    let mut out = String::new();
    let mut limit_rows: Vec<(String, String)> = Vec::new();
    for agent in ordered_agents(&ans.agents) {
        if agent.limits.is_empty() {
            let mut why = agent.limits_why.clone().unwrap_or_else(|| "not known yet".into());
            if let Some(failed) = &agent.ask_failed {
                why.push_str(&format!(" ({failed})"));
            }
            limit_rows.push((agent.name.clone(), why));
            if agent.name == "claude" && let Some(hint) = claude_hint {
                limit_rows.push((String::new(), hint.to_string()));
            }
            continue;
        }
        for (i, (account, limits)) in by_account(&agent.limits).into_iter().enumerate() {
            let name = if account.is_empty() { agent.name.clone() } else { plain(&format!("{} {account}", agent.name)) };
            let prefix = plan_of(agent, account).map_or(String::new(), |p| plain(&format!("{p}: ")));
            let parts: Vec<String> = limits.iter().map(|l| {
                let value = limit_value(l);
                let time = limit_time(l, now, &offset);
                let body = if time.is_empty() {
                    format!("{} {value}", window_label(l))
                } else {
                    format!("{} {value}, {time}", window_label(l))
                };
                let body = plain(&body);
                if limit_is_amber(l) { paint(&body, "33", color) } else { body }
            }).collect();
            let mut line = format!("{prefix}{}", parts.join(" · "));
            if i == 0 && let Some(failed) = &agent.ask_failed {
                line.push_str(&format!(" · {failed}"));
            }
            limit_rows.push((name, line));
        }
        if agent.name == "claude" && let Some(hint) = claude_hint {
            limit_rows.push((String::new(), hint.to_string()));
        }
    }
    let name_w = limit_rows.iter().map(|(n, _)| n.chars().count()).max().unwrap_or(0).max(8);
    for (name, line) in limit_rows {
        out.push_str(&format!("{name:<name_w$}  {line}\n"));
    }

    if !out.is_empty() { out.push('\n'); }

    let period = days_label(ans.days);
    let rows: Vec<(String, String, String, String, String)> = ans.used.iter().map(|u| {
        let rate = u.at_api_rates.map_or_else(|| NO_PRICE.to_string(), fmt_usd);
        (plain(&used_label(u, &ans.by)), fmt_tokens(u.input), cache_pair(u.cache_read, u.cache_write), fmt_tokens(u.output), rate)
    }).collect();
    let (tin, tcache, tout) = totals(&ans.used);
    let all_rate = ans.at_api_rates.map_or_else(|| NO_PRICE.to_string(), fmt_usd);

    let label_w = rows.iter().map(|r| r.0.chars().count()).chain([period.chars().count(), 3]).max().unwrap_or(8);
    let in_w = rows.iter().map(|r| r.1.len()).chain([2, fmt_tokens(tin).len()]).max().unwrap_or(2);
    let cache_w = rows.iter().map(|r| r.2.len()).chain([10, tcache.len()]).max().unwrap_or(6);
    let out_w = rows.iter().map(|r| r.3.len()).chain([3, fmt_tokens(tout).len()]).max().unwrap_or(3);
    let rate_w = rows.iter().map(|r| r.4.len()).chain([12, all_rate.len()]).max().unwrap_or(12);

    out.push_str(&format!("{period:<label_w$}  {:>in_w$}  {:>cache_w$}  {:>out_w$}  {:>rate_w$}\n", "in", "read/write", "out", "at API rates"));
    for (label, i, c, o, r) in rows {
        out.push_str(&format!("{label:<label_w$}  {i:>in_w$}  {c:>cache_w$}  {o:>out_w$}  {r:>rate_w$}\n"));
    }
    let all_line = format!("{:<label_w$}  {:>in_w$}  {:>cache_w$}  {:>out_w$}  {:>rate_w$}", "all", fmt_tokens(tin), tcache, fmt_tokens(tout), all_rate);
    out.push_str(&format!("{}\n", if ans.without.is_some() { paint(&all_line, "33", color) } else { all_line }));

    out.push('\n');
    out.push_str(&format!("{}\n", ans.cache_summary()));
    if let Some(without) = &ans.without {
        out.push_str(&format!("{}\n", paint(&plain(without), "33", color)));
    }
    out.push_str(&format!("{}\n", rates_note(ans.prices_of.as_deref(), true)));
    if let Some(plans) = plan_line(&ans.plan_times) {
        out.push_str(&format!("{plans}.\n"));
    }
    if let Some(own) = &ans.own_prices {
        out.push_str(&format!("{}\n", plain(own)));
    }
    if let Some(wrong) = &ans.own_wrong {
        out.push_str(&format!("{}\n", paint(&plain(wrong), "33", color)));
    }
    if let Some(own) = own_cost_line(&ans.own_cost) {
        out.push_str(&format!("{own}\n"));
    }
    for line in not_counted_lines(&ans.not_counted) {
        out.push_str(&format!("{}\n", plain(&line)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(_: i64) -> i64 { 0 }

    #[test]
    fn parses_flags_including_ask() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_args(&s(&[])).unwrap(), Some(Args { days: 30, by: vec![By::Agent], ask: false, json: false, tasks: false }));
        assert_eq!(
            parse_args(&s(&["--days", "7", "--by", "agent,project,model", "--ask", "--json"])).unwrap(),
            Some(Args { days: 7, by: vec![By::Agent, By::Project, By::Model], ask: true, json: true, tasks: false })
        );
        assert_eq!(parse_args(&s(&["--help"])).unwrap(), None);
        assert!(parse_args(&s(&["--days", "0"])).is_err());
        assert!(parse_args(&s(&["--days", "32"])).is_err());
        assert!(parse_args(&s(&["--by", "unknown"])).is_err());
    }

    #[test]
    fn formats_tokens_dates_and_limits_without_zero_for_unknown() {
        assert_eq!(fmt_tokens(72), "72");
        assert_eq!(fmt_tokens(54_000), "54k");
        assert_eq!(fmt_tokens(999_500), "1.0M");
        assert_eq!(fmt_tokens(68_000_000), "68.0M");
        assert_eq!(prices_date("2026-12-23"), Some("23 Dec".into()));
        assert_eq!(rates_note(Some("2026-12-23"), true), "At API rates: the makers' public prices of 23 Dec, not a bill.");
        assert_eq!(models_label(&["opencode-go/".into()]), Some("OpenCode Go".into()));

        let unknown = Limit { name: "week".into(), used_percent: None, resets_at: None, reached: false, models: vec![], account: String::new(), from: "agy's own answer", as_of: 1_798_000_000 };
        assert_eq!(limit_value(&unknown), "not known");
        assert!(!limit_is_amber(&unknown));

        let reached = Limit { used_percent: Some(100.0), reached: true, resets_at: Some(1_798_086_400), ..unknown.clone() };
        assert_eq!(limit_value(&reached), "reached");
        assert!(limit_is_amber(&reached));
    }

    #[test]
    fn renders_table_with_ready_sentences_and_missing_model_label() {
        let now = 1_798_000_000;
        let ans = Answer {
            as_of: now,
            days: 30,
            by: vec![By::Model],
            counted: None,
            agents: vec![
                Agent { name: "claude".into(), plans: vec![], limits: vec![], limits_why: Some("not known yet".into()), ask_failed: None },
                Agent { name: "pi".into(), plans: vec![], limits: vec![], limits_why: Some("doesn't say".into()), ask_failed: None },
                Agent {
                    name: "codex".into(),
                    plans: vec![usage::Plan { account: String::new(), name: "plus".into() }],
                    limits: vec![Limit { name: "week".into(), used_percent: Some(41.0), resets_at: Some(now + 86_400), reached: false, models: vec![], account: String::new(), from: "codex's session files", as_of: now }],
                    limits_why: None,
                    ask_failed: None,
                },
                Agent {
                    name: "agy".into(),
                    plans: vec![],
                    limits: vec![],
                    limits_why: Some("asked 10:40, out of date · ask again".into()),
                    ask_failed: Some("asked 12:10: didn't answer".into()),
                },
            ],
            at_api_rates: Some(150.48),
            no_price_for: vec!["glm-6".into()],
            no_model: 2,
            without: Some("Without glm-6, requests that name no model: no price known.".into()),
            prices_of: Some("2026-12-23".into()),
            own_prices: Some("Your own price for glm-6.".into()),
            own_wrong: None,
            plan_times: vec![PlanTimes { agent: "claude".into(), times: "about 1.5".into() }, PlanTimes { agent: "codex".into(), times: "about 2.6".into() }],
            own_cost: vec![Cost { usd: 6.62, from: "opencode".into(), replies: 4 }],
            used: vec![
                Used { model: Some("claude-opus-5-6".into()), input: 5_900_000, cache_read: 68_000_000, output: 1_400_000, at_api_rates: Some(150.48), ..Default::default() },
                Used { model: None, input: 1000, cache_read: 0, output: 500, at_api_rates: None, ..Default::default() },
            ],
            not_counted: vec![NotCounted { machine: "box".into(), why: "its mallee is older".into() }],
        };
        let hint = "claude's limits before they're reached: mallee status-line on";
        let table = render_table(&ans, Some(hint), now, utc, false);
        let lines: Vec<&str> = table.lines().collect();
        let claude_at = lines.iter().position(|l| l.starts_with("claude")).unwrap();
        assert_eq!(lines[claude_at + 1].trim(), hint);
        assert!(!render_table(&ans, None, now, utc, false).contains(hint));
        assert!(table.contains("codex     Plus: week 41%, resets"));
        assert!(table.contains("agy       asked 10:40, out of date · ask again (asked 12:10: didn't answer)"));
        assert!(table.contains(usage::NO_MODEL));
        assert!(table.contains("no price known"));
        assert!(table.contains("Without glm-6, requests that name no model: no price known."));
        assert!(table.contains("At API rates: the makers' public prices of 23 Dec, not a bill."));
        assert!(table.contains("\nclaude about 1.5× its plan, codex about 2.6×.\nYour own price for glm-6.\n"));
        assert!(table.contains("Cost the agents give themselves: opencode $6.62"));
        assert!(table.contains("Not counted: box, its mallee is older."));
        assert!(!table.contains("0%"));
        assert!(!table.contains("spent") && !table.contains("paid"));
        let title = "Water\u{1b}]0;x\u{7} the\u{9b}2J beds\r\n";
        let steers = Answer { by: vec![By::Thread], used: vec![Used { title: Some(title.into()), ..Default::default() }], without: Some(format!("Without {title}")), ..ans };
        let table = render_table(&steers, None, now, utc, false);
        assert!(table.contains("Water]0;x the2J beds ") && !table.chars().any(|c| c.is_control() && c != '\n'), "{table:?}");
    }

    #[test]
    fn rows_and_limits_are_said_in_the_browsers_words() {
        let asked = Limit { name: "week".into(), used_percent: Some(23.0), resets_at: Some(1_798_003_600), reached: false, models: vec![], account: String::new(), from: "agy's own answer", as_of: 1_798_000_000 };
        let time = limit_time(&asked, 1_798_000_000, &|_| 0);
        assert!(time.starts_with("resets ") && time.contains(", as of "), "{time}");
        // 2026-12-24 is a Thursday
        let today = seconds("2026-12-24T00:00:00Z").unwrap() / 86400;
        for (day, says) in [("2026-12-24", "Today"), ("2026-12-23", "Yesterday"), ("2026-12-22", "Tue 22 Dec"), ("2026-12-05", "Sat 5 Dec")] {
            assert_eq!(day_words(day, today), says);
        }
        assert_eq!(used_label(&Used::default(), &[By::Project]), "Other folders");
        assert_eq!(used_label(&Used::default(), &[By::Thread]), "Untitled");
    }
}
