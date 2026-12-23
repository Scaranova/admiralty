//! When compacting a ship's conversation pays (ADMIRALTY_COMPACT_BY_DEBT, ADMIRALTY_COMPACT_AT_EXPIRY). Only sums here:
//! agent.rs feeds the meter and acts. Everything is counted in fresh input tokens of the ship's model.
//!
//! What a conversation has grown by is read again on every call: that is the debt. Once it reaches the price of a
//! compaction, summing up earlier would have been worth it. docs/efficiency-switches.md has the rule and its origin.

use std::time::{Duration, Instant};

/// Growth under which nothing is due.
const FLOOR: u64 = 10_000;
/// Growth from which nothing else matters.
const CAP: u64 = 200_000;
/// What the summary costs to write: 3400 tokens of output, each worth five of input.
const SUMMARY: f64 = 17_000.0;
/// What the first call after a compaction writes to the cache, until one was seen.
const KEPT: u64 = 12_000;
/// Times its price: the debt that no one's waiting puts off any more.
const FORCED: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cache { Hour, FiveMinutes }

impl Cache {
    pub fn life(self) -> Duration { Duration::from_secs(match self { Cache::Hour => 3600, Cache::FiveMinutes => 300 }) }
    fn write(self) -> f64 { match self { Cache::Hour => 2.0, Cache::FiveMinutes => 1.25 } }
    /// How much more than its price an idle ship's compaction must save: her next message may never come.
    fn margin(self) -> f64 { match self { Cache::Hour => 2.0, Cache::FiveMinutes => 1.2 } }
}

/// What reading a token from the cache costs.
pub fn read_weight(model: &str) -> f64 {
    if model.contains("haiku") { 0.1 } else if model.contains("fable") { 0.025 } else { 0.05 }
}

/// One session: its context at the first call and at the last one, and what re-reading the difference has cost.
#[derive(Clone, Debug)]
pub struct Meter {
    base: Option<u64>,
    last: u64,
    debt: f64,
    kept: u64,
    /// Compacted, and not called since.
    fresh: bool,
    /// The last message counted: Claude Code sends one event per block of it.
    message: String,
    /// When her last turn began.
    pub began: Option<Instant>,
}

impl Default for Meter {
    fn default() -> Self { Meter { base: None, last: 0, debt: 0.0, kept: KEPT, fresh: false, message: String::new(), began: None } }
}

/// What a compaction is judged by, and what is written down of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading { pub context: u64, pub growth: u64, pub debt: f64, pub price: f64 }

impl Meter {
    /// A call of the model's: `context` read in all, `written` of it to the cache. True for the first after a compaction.
    pub fn call(&mut self, message: &str, context: u64, written: u64, model: &str) -> bool {
        if context == 0 || !message.is_empty() && message == self.message { return false; }
        self.message = message.into();
        let first = std::mem::take(&mut self.fresh);
        if first { self.kept = written; }
        // A smaller context than the first one: another session.
        let base = *self.base.get_or_insert(context);
        if context < base { (self.base, self.debt) = (Some(context), 0.0); }
        self.last = context;
        self.debt += read_weight(model) * self.growth() as f64;
        first
    }

    fn growth(&self) -> u64 { self.base.map_or(0, |b| self.last.saturating_sub(b)) }

    pub fn reading(&self, model: &str, cache: Cache) -> Reading {
        let price = read_weight(model) * self.last as f64 + SUMMARY + cache.write() * self.kept as f64;
        Reading { context: self.last, growth: self.growth(), debt: self.debt, price }
    }

    /// `done`: it has happened, and the next call shows what it left.
    pub fn compacted(&mut self, done: bool) { (self.base, self.debt, self.fresh) = (None, 0.0, done); }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum When { No, Now(&'static str), Later }

/// At the end of a turn. `waited_for`: mail is queued for her or an order of hers is open, and a compaction would keep
/// someone waiting: it is then due at `factor` times its price. `at_expiry`: otherwise it is left for the end of the cache's life.
pub fn decide(r: Reading, waited_for: bool, factor: f64, at_expiry: bool) -> When {
    if r.debt >= FORCED * r.price || r.growth >= CAP { return When::Now("forced"); }
    if r.growth < FLOOR || r.debt < r.price { return When::No; }
    match (waited_for, at_expiry) {
        (true, _) if r.debt >= factor * r.price => When::Now("due"),
        (_, true) => When::Later,
        (true, false) => When::No,
        (false, false) => When::Now("due"),
    }
}

/// Her cache is about to expire: whether her next message, should it come, costs less with a summary.
pub fn pays_at_expiry(r: Reading, model: &str, cache: Cache) -> bool {
    cache.write() * r.growth as f64 >= cache.margin() * (read_weight(model) * r.context as f64 + SUMMARY)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session that starts at `base` and then makes these calls.
    fn session(base: u64, calls: impl IntoIterator<Item = u64>, kept: u64, model: &str) -> Meter {
        let mut m = Meter { kept, ..Default::default() };
        for c in [base].into_iter().chain(calls) { m.call("", c, 0, model); }
        m
    }

    #[test]
    fn a_compaction_has_a_price() {
        let price = |model: &str, cache| session(55_000, [], 6_000, model).reading(model, cache).price.round();
        assert_eq!(["opus", "claude-sonnet-5-6", "claude-fable-5-2", "haiku"].map(|m| price(m, Cache::Hour)), [31_750.0, 31_750.0, 30_375.0, 34_500.0]);
        assert_eq!(price("opus", Cache::FiveMinutes), 27_250.0);
    }

    #[test]
    fn it_is_due_when_reading_again_has_cost_as_much() {
        let r = |growth, debt| Reading { context: 50_000, growth, debt, price: 30_000.0 };
        for expiry in [false, true] {
            assert_eq!(decide(r(9_999, 50_000.0), false, 2.0, expiry), When::No); // under the floor
            assert_eq!(decide(r(40_000, 29_999.0), false, 2.0, expiry), When::No);
            // Someone waits: at twice the price.
            assert_eq!(decide(r(40_000, 60_000.0), true, 2.0, expiry), When::Now("due"));
            // Forced, whoever waits.
            for waits in [false, true] {
                assert_eq!(decide(r(40_000, 90_000.0), waits, 5.0, expiry), When::Now("forced"));
                assert_eq!(decide(r(200_000, 0.0), waits, 2.0, expiry), When::Now("forced"));
            }
        }
        assert_eq!(decide(r(40_000, 30_000.0), false, 2.0, false), When::Now("due"));
        assert_eq!(decide(r(40_000, 30_000.0), false, 2.0, true), When::Later);
        assert_eq!(decide(r(40_000, 59_999.0), true, 2.0, false), When::No);
        assert_eq!(decide(r(40_000, 59_999.0), true, 2.0, true), When::Later); // unless she stays idle that long
        assert_eq!(decide(r(40_000, 30_000.0), true, 1.0, false), When::Now("due"));
    }

    #[test]
    fn a_long_conversation_with_someone_waiting_goes_on() {
        // The benchmark's case 5: from 17k to 56k in 10 calls, then 18 calls more, on Sonnet.
        let climb = (1..=10).map(|k| 17_000 + 3_900 * k);
        for (kept, cache) in [(KEPT, Cache::Hour), (KEPT, Cache::FiveMinutes), (6_087, Cache::FiveMinutes)] {
            let m = session(17_000, climb.clone().chain([56_000; 18]), kept, "sonnet");
            let r = m.reading("sonnet", cache);
            assert_eq!((r.growth, r.debt.round()), (39_000, 45_825.0));
            assert_eq!(decide(r, true, 2.0, true), When::Later, "{r:?}");
            assert_eq!(decide(r, true, 2.0, false), When::No, "{r:?}");
        }
    }

    #[test]
    fn an_idle_ship_is_compacted_only_when_it_is_worth_the_next_call() {
        let r = |growth| Reading { context: 10_000 + growth, growth, debt: 0.0, price: 0.0 };
        assert!(!pays_at_expiry(r(17_800), "opus", Cache::Hour) && pays_at_expiry(r(18_500), "opus", Cache::Hour));
        assert!(!pays_at_expiry(r(17_600), "opus", Cache::FiveMinutes) && pays_at_expiry(r(17_800), "opus", Cache::FiveMinutes));
    }

    #[test]
    fn the_meter_counts_each_call_once_and_starts_again_after_a_compaction() {
        let mut m = Meter::default();
        assert!(!m.call("a", 10_000, 10_000, "opus"));
        for _ in 0..3 { m.call("b", 30_000, 20_000, "opus"); } // three blocks of one message
        m.call("c", 30_000, 0, "claude-fable-5-2");
        assert_eq!(m.reading("opus", Cache::Hour), Reading { context: 30_000, growth: 20_000, debt: 1_500.0, price: 1_500.0 + 17_000.0 + 24_000.0 });
        m.compacted(true);
        assert!(m.call("d", 16_000, 6_000, "opus") && !m.call("e", 18_000, 2_000, "opus"));
        assert_eq!(m.reading("opus", Cache::FiveMinutes), Reading { context: 18_000, growth: 2_000, debt: 100.0, price: 900.0 + 17_000.0 + 7_500.0 });
        // Asked for but not seen to happen: nothing is learned from the next call.
        m.compacted(false);
        assert!(!m.call("f", 18_500, 500, "opus"));
        assert_eq!(m.kept, 6_000);
        // Another session, smaller than this one began.
        m.call("g", 5_000, 5_000, "opus");
        m.call("h", 6_000, 1_000, "opus");
        assert_eq!((m.growth(), m.debt), (1_000, 50.0));
    }
}
