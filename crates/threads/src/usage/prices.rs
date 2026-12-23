//! What the same tokens would cost by the makers' public API prices: a table read by hand before each version, never fetched.

use super::count::Reply;
use crate::rfc3339;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// A model's price from one day to another, in dollars for a million tokens; None: its maker gives none.
struct Price {
    model: String,
    /// "" where its maker doesn't say since when
    from: String,
    until: Option<String>,
    usual: Rates,
    /// for a request of this length and more
    long: Option<(u64, Rates)>,
    fast_times: Option<f64>,
    read_on: String,
}

struct Rates { input: Option<f64>, cache_read: Option<f64>, write_short: Option<f64>, write_long: Option<f64>, output: Option<f64> }

pub(super) struct Prices(Vec<Price>);

static PRICES: LazyLock<Prices> = LazyLock::new(|| Prices::read(include_str!("prices.tsv")));

/// The table that came with this mallee.
pub(super) fn prices() -> &'static Prices { &PRICES }

impl Prices {
    /// One line a price; one that can't be read is left out, and a test says so.
    fn read(table: &str) -> Self {
        Self(table.lines().filter(|l| !l.starts_with('#')).filter_map(line).collect())
    }

    /// The last day the makers' pages were read.
    pub(super) fn read_on(&self) -> Option<&str> { self.0.iter().map(|p| p.read_on.as_str()).max() }

    /// What this reply would have cost that day. None: no price known, and none is guessed.
    pub(super) fn usd(&self, r: &Reply) -> Option<f64> {
        let day = &rfc3339(r.at)[..10];
        let id = r.model.rsplit('/').next()?.split('[').next()?.to_lowercase();
        let p = self.0.iter().filter(|p| same(&p.model, &id) && p.from.as_str() <= day && p.until.as_deref().is_none_or(|u| day < u)).max_by_key(|p| p.model.len())?;
        // a step goes by the length of the one request, and then holds for all of it
        // ponytail: of a sum of several requests by their average; one long among short ones isn't seen
        let rates = match &p.long { Some((from, long)) if r.given() / r.calls.max(1) >= *from => long, _ => &p.usual };
        let mut usd = 0.0;
        for (tokens, rate) in [(r.input, rates.input), (r.cache_read, rates.cache_read), (r.write_short, rates.write_short), (r.write_long, rates.write_long), (r.output, rates.output)] {
            if tokens > 0 { usd += tokens as f64 * rate? / 1e6; }
        }
        if r.fast { usd *= p.fast_times?; }
        Some(usd)
    }
}

/// What the person gives as prices of their own, and what they pay for a plan: nothing here is mallee's guess.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Own {
    pub prices: Vec<OwnPrice>,
    /// dollars a month, by agent
    pub plans: BTreeMap<String, f64>,
    /// what of it can't be read, ready to show
    pub wrong: Option<String>,
}

/// In dollars for a million tokens, for requests of every length and speed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwnPrice { pub model: String, pub input: f64, pub cached: f64, pub cache_write: f64, pub output: f64 }

impl Own {
    /// What this reply would have cost by a price of theirs, and the name they gave it. One with its maker ("maker/model") holds for that maker's only.
    pub(super) fn usd(&self, r: &Reply) -> Option<(f64, &str)> {
        let whole = r.model.split('[').next()?.to_lowercase();
        let last = whole.rsplit('/').next()?;
        let p = self.prices.iter().filter(|p| { let own = p.model.to_lowercase(); same(&own, if own.contains('/') { whole.as_str() } else { last }) }).max_by_key(|p| p.model.len())?;
        let usd = [(r.input, p.input), (r.cache_read, p.cached), (r.write_short + r.write_long, p.cache_write), (r.output, p.output)].into_iter().map(|(tokens, rate)| tokens as f64 * rate / 1e6).sum();
        Some((usd, p.model.as_str()))
    }
}

/// Whether an agent's id is this model: itself, or with its effort or the day it came out (20260423, 2026-04-23) behind it. No other ending: a
/// "-mini" is another model, and a "-max" can be one.
fn same(model: &str, id: &str) -> bool {
    let Some(rest) = id.strip_prefix(model) else { return false };
    if !rest.is_empty() && !rest.starts_with('-') { return false; }
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    let ends: Vec<&str> = rest.split('-').skip(1).collect();
    let mut ends = &ends[..];
    loop {
        ends = match ends {
            [] => return true,
            [y, m, d, more @ ..] if digits(y, 4) && digits(m, 2) && digits(d, 2) => more,
            [one, more @ ..] if ["minimal", "low", "medium", "high", "xhigh"].contains(one) || digits(one, 8) => more,
            _ => return false,
        };
    }
}

fn line(l: &str) -> Option<Price> {
    let f: Vec<&str> = l.split('\t').collect();
    let [model, from, until, a, b, c, d, e, long_from, la, lb, lc, ld, le, fast, read_on, _link] = f[..] else { return None };
    let rates = |all: [&str; 5]| {
        let [input, cache_read, write_short, write_long, output] = all.map(|n| n.parse().ok());
        Rates { input, cache_read, write_short, write_long, output }
    };
    Some(Price {
        model: model.into(), from: if from == "-" { String::new() } else { from.into() }, until: (until != "-").then(|| until.into()), usual: rates([a, b, c, d, e]),
        long: long_from.parse().ok().map(|n| (n, rates([la, lb, lc, ld, le]))), fast_times: fast.parse().ok(), read_on: read_on.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made up: no maker's prices.
    const TABLE: &str = "#model\n\
        luna\t2026-01-01\t2026-12-23\t10\t1\t12.5\t20\t50\t-\t-\t-\t-\t-\t-\t2\t2026-12-22\tx\n\
        luna\t2026-12-23\t-\t20\t2\t25\t40\t100\t1001\t40\t4\t50\t80\t200\t-\t2026-12-23\tx\n\
        luna-mini\t2026-01-01\t-\t1\t-\t-\t-\t5\t-\t-\t-\t-\t-\t-\t-\t2026-12-22\tx\n";
    const DAY: i64 = 1_798_000_000; // 2026-12-23

    fn reply(model: &str, at: i64, input: u64) -> Reply { Reply { at, model: model.into(), input, cache_read: 100, write_short: 10, write_long: 5, output: 20, ..Default::default() } }

    #[test]
    fn each_kind_of_token_has_its_price_of_that_day_and_of_that_length() {
        let p = Prices::read(TABLE);
        let usd = |r: &Reply| p.usd(r).map(|u| (u * 1e6).round());
        // 800*10 + 100*1 + 10*12.5 + 5*20 + 20*50
        assert_eq!(usd(&reply("luna", DAY - 86400, 800)), Some(9325.0));
        assert_eq!(usd(&Reply { fast: true, ..reply("luna", DAY - 86400, 800) }), Some(18650.0));
        // the day after, twice as much; 885 given and 115 more is 1000, not long yet, and one more is, for all of it
        assert_eq!(usd(&reply("luna", DAY, 800)), Some(18650.0));
        assert_eq!((usd(&reply("luna", DAY, 885)), usd(&reply("luna", DAY, 886))), (Some(20350.0), Some(40740.0)));
        // two requests told as one: neither is long
        assert_eq!(usd(&Reply { calls: 2, ..reply("luna", DAY, 886) }), Some(20370.0));
        assert_eq!(p.read_on(), Some("2026-12-23"));
    }

    #[test]
    fn a_model_without_a_price_has_none_and_is_not_taken_for_another() {
        let p = Prices::read(TABLE);
        for (model, known) in [("maker/luna-high", true), ("luna-20261101", true), ("maker/luna-2026-11-01", true), ("luna-2026-11-01-high", true), ("luna-2026-11", false), ("luna-mini-2026-11-01", false), ("Luna[1m]", true), ("luna-max", false), ("luna-high-fast", false), ("lunar", false), ("", false)] {
            assert_eq!(p.usd(&reply(model, DAY, 1)).is_some(), known, "{model}");
        }
        // no price for what comes from the cache: none for the reply; without that it has one
        assert_eq!(p.usd(&reply("luna-mini", DAY, 1)), None);
        assert_eq!(p.usd(&Reply { cache_read: 0, write_short: 0, write_long: 0, ..reply("luna-mini", DAY, 1) }), Some((1.0 + 20.0 * 5.0) / 1e6));
        // no price for its higher speed
        assert_eq!(p.usd(&Reply { fast: true, ..reply("luna", DAY, 1) }), None);
    }

    #[test]
    fn a_price_of_their_own_holds_for_that_model_and_that_maker() {
        let price = |model: &str, input| OwnPrice { model: model.into(), input, cached: 1.0, cache_write: 2.0, output: 10.0 };
        let own = Own { prices: vec![price("Luna", 3.0), price("bakery/luna", 5.0)], ..Default::default() };
        let usd = |model: &str| own.usd(&Reply { fast: true, ..reply(model, DAY, 1000) }).map(|(usd, name)| ((usd * 1e6).round(), name.to_string()));
        // 1000*3 + 100*1 + 15*2 + 20*10
        assert_eq!(usd("luna-high"), Some((3330.0, "Luna".into())));
        assert_eq!(usd("other/luna"), Some((3330.0, "Luna".into())));
        assert_eq!(usd("bakery/luna"), Some((5330.0, "bakery/luna".into())));
        assert_eq!((usd("luna-mini"), usd("")), (None, None));
    }

    #[test]
    fn a_reply_of_each_maker_costs_what_its_page_says() {
        let r = |model: &str, input, cache_read, write_short, write_long, output| Reply { at: DAY, model: model.into(), input, cache_read, write_short, write_long, output, ..Default::default() };
        for (r, usd) in [
            // 1,000 at $4, 10,000 at $0.20, 2,000 at $5, 1,000 at $8, 500 at $20
            (r("claude-opus-5-6", 1000, 10_000, 2000, 1000, 500), 0.034),
            // over 100,000 all of it at the long price: 1,000 at $0.50, 100,000 at $0.05, 1,000 at $2.50
            (r("claude-haiku-5-5", 1000, 100_000, 0, 0, 1000), 0.008),
            // 1,000 at $2, 10,000 at $0.10, 1,000 at $10; then 272,001 at $4 and 1,000 at $15
            (r("gpt-6.2-sol", 1000, 10_000, 0, 0, 1000), 0.013),
            (r("gpt-6.2-sol", 272_001, 0, 0, 0, 1000), 1.103004),
            // 1,000 at $3, 10,000 at $0.15, 1,000 at $15
            (r("gemini-4-neon-high", 1000, 10_000, 0, 0, 1000), 0.0195),
            // from 200,000 on: 100,000 at $4, 100,000 at $1, 1,000 at $12
            (r("grok-4.7", 100_000, 100_000, 0, 0, 1000), 0.512),
        ] { assert!((prices().usd(&r).unwrap() - usd).abs() < 1e-9, "{} {:?}", r.model, prices().usd(&r)); }
        // the last day of the old price, and the first of the new
        let flash = |at| prices().usd(&Reply { at, ..r("gemini-3.8-flash", 1_000_000, 0, 0, 0, 0) }).unwrap();
        assert_eq!((flash(1_798_761_599), flash(1_798_761_600)), (0.75, 1.5));
    }

    #[test]
    fn every_line_of_the_table_is_read_and_no_model_has_two_prices_on_one_day() {
        let table = include_str!("prices.tsv");
        let p = prices();
        assert_eq!(p.0.len(), table.lines().filter(|l| !l.starts_with('#')).count());
        for (i, a) in p.0.iter().enumerate() {
            assert!(a.usual.input.is_some() == a.usual.output.is_some() && a.read_on.len() == 10 && [0, 10].contains(&a.from.len()), "{}", a.model);
            for b in &p.0[i + 1..] { assert!(a.model != b.model || a.until.as_ref().is_some_and(|u| *u <= b.from) || b.until.as_ref().is_some_and(|u| *u <= a.from), "{}", a.model); }
        }
    }
}
