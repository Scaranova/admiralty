//! Tokens the fleet spends, message by message: the last hour for the gauges, and totals since the start.

use crate::{now, App};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};

/// Fresh input, written to the cache, read from the cache, output.
pub type Count = [u64; 4];
const FIELDS: [&str; 4] = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens"];
const KEPT_MS: i64 = 3_600_000;

#[derive(Default)]
pub struct Tokens {
    recent: VecDeque<(i64, i64, Count)>, // at, ship (0: a one-shot officer), tokens
    totals: HashMap<i64, Count>,
    turn: HashMap<(i64, i64), Count>,    // counted so far in the ship's current turn
    plan: VecDeque<(i64, i64, f64)>,     // at, reset of the 5-hour window, share used
}

pub fn count(u: &Value) -> Count { FIELDS.map(|k| u[k].as_u64().unwrap_or(0)) }

impl App {
    fn add_tokens(&self, ship: i64, n: Count) {
        if n.iter().all(|x| *x == 0) { return; }
        let at = now();
        let mut t = self.tokens.lock().unwrap();
        t.recent.push_back((at, ship, n));
        while t.recent.front().is_some_and(|x| x.0 < at - KEPT_MS) { t.recent.pop_front(); }
        let e = t.totals.entry(ship).or_default();
        for i in 0..4 { e[i] += n[i]; }
        self.emit(json!({"kind": "tokens", "at": at, "ship": ship, "n": n}));
    }

    /// One model message has ended: counted at once, so that the gauges move during a long turn.
    pub fn message_tokens(&self, ship: i64, op: i64, n: Count) {
        {
            let mut t = self.tokens.lock().unwrap();
            let e = t.turn.entry((ship, op)).or_default();
            for i in 0..4 { e[i] += n[i]; }
        }
        self.add_tokens(ship, n);
    }

    /// The turn's own total: whatever its messages did not show is added now.
    pub fn turn_tokens(&self, ship: i64, op: i64, total: Count) {
        let seen = self.tokens.lock().unwrap().turn.remove(&(ship, op)).unwrap_or_default();
        self.add_tokens(ship, std::array::from_fn(|i| total[i].saturating_sub(seen[i])));
    }

    pub fn officer_tokens(&self, n: Count) { self.add_tokens(0, n); }

    /// The 5-hour window as it fills: its slope is the pace.
    pub fn plan_sample(&self, info: &Value) {
        let w = &info["unifiedWindows"]["five_hour"];
        let (Some(used), Some(reset)) = (w["utilization"].as_f64(), w["resetsAt"].as_i64()) else { return };
        let (at, mut t) = (now(), self.tokens.lock().unwrap());
        t.plan.push_back((at, reset, used));
        while t.plan.front().is_some_and(|x| x.0 < at - KEPT_MS) { t.plan.pop_front(); }
    }

    pub fn tokens_snapshot(&self) -> Value {
        let t = self.tokens.lock().unwrap();
        json!({"recent": t.recent.iter().map(|(at, ship, n)| json!({"at": at, "ship": ship, "n": n})).collect::<Vec<_>>(),
               "totals": t.totals.iter().map(|(s, n)| (s.to_string(), json!(n))).collect::<serde_json::Map<_, _>>(),
               "plan": t.plan})
    }
}
