//! Tokens the fleet spends, message by message: the last hour for the gauges, and totals since the start.
//!
//! And for good, turn by turn, in the table `spending`. Its rows can be summed; `kind` says what each was:
//! `turn` (a ship's, her subagents and compactions inside it included), `compact` (a /compact), `review` (any one-shot
//! officer), `name` (naming an operation), `usage` (asking the plan usage; op 0), `carried` (what a session had spent
//! before this table existed, with its first turn after: leave it out of comparisons). Time in ms, `at` = its end.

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

/// `modelUsage` rather than `usage`: only it counts compactions and subagents.
fn spending(ship: i64, op: i64, kind: &'static str, resumed: bool, v: &Value) -> crate::db::Spending {
    let calls = v["num_turns"].as_i64().unwrap_or(0);
    let mut totals: Vec<_> = v["modelUsage"].as_object().into_iter().flatten().map(|(m, u)| (m.clone(),
        ["inputTokens", "cacheCreationInputTokens", "cacheReadInputTokens", "outputTokens"].map(|k| u[k].as_i64().unwrap_or(0)),
        u["costUSD"].as_f64().unwrap_or(0.0))).collect();
    // An older Claude Code without it: the turn's own usage, as a one-shot's.
    let session = if ship == 0 || totals.is_empty() { "" } else { v["session_id"].as_str().unwrap_or("") };
    if totals.is_empty() { totals.push(("unknown".into(), count(&v["usage"]).map(|n| n as i64), 0.0)); }
    // A /compact is the only thing that spends without a turn of the model's.
    let kind = if kind == "turn" && calls == 0 { "compact" } else { kind };
    crate::db::Spending { at: now(), ship, op, session: session.into(), kind, resumed, calls, ms: v["duration_ms"].as_i64().unwrap_or(0), totals }
}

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

    /// A `result` line of Claude Code, written to the database.
    pub async fn record(&self, ship: i64, op: i64, kind: &'static str, resumed: bool, v: &Value) {
        let s = spending(ship, op, kind, resumed, v);
        if let Err(e) = self.db.lock().await.add_spending(&s) { eprintln!("spending not recorded: {e}"); }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_line_becomes_spending() {
        // As Claude Code 2.1.356 writes a /compact: the turn's own usage is empty, the model's is not.
        let v = json!({"type": "result", "session_id": "s", "num_turns": 0, "duration_ms": 4142, "usage": {"input_tokens": 0},
            "modelUsage": {"claude-haiku-5-5": {"inputTokens": 1916, "outputTokens": 916, "cacheReadInputTokens": 20224, "cacheCreationInputTokens": 10191, "costUSD": 0.0029}}});
        let s = spending(3, 1, "turn", false, &v);
        assert_eq!((s.kind, s.session.as_str(), s.calls, s.ms), ("compact", "s", 0, 4142));
        assert_eq!(s.totals, [("claude-haiku-5-5".to_string(), [1916, 10191, 20224, 916], 0.0029)]);
        assert_eq!(spending(0, 1, "review", false, &v).session, "");
        let old = spending(3, 1, "turn", false, &json!({"num_turns": 1, "session_id": "s", "usage": {"input_tokens": 5, "output_tokens": 2}}));
        assert_eq!((old.session.as_str(), old.totals[0].1), ("", [5, 0, 0, 2]));
    }
}
