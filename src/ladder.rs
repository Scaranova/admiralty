//! The ladder (ADMIRALTY_LADDER): the effort of an order of the board says how high it may go. It starts on the ship's own
//! model, at most one rung under that ceiling (models::start_for), and a failure takes it to the ceiling until it is done:
//! she says that she is stuck (the tool `escalate`), or a second full review of the order still has findings.

use crate::agent::{at_least, open_orders, strongest};
use crate::db::Ship;
use crate::models::{effort_of, room, start_for, think_of};
use crate::App;
use serde_json::Value;

/// Added to every ship's standing rules.
pub const RULE: &str = "\nStuck on an order (the same test or command still failing after two attempts to fix it, a finding of a \
full review you could not settle, a choice you cannot make with confidence): call escalate with the reason instead of a third \
attempt. The rest of the order runs on a stronger model.";

/// Full reviews with findings, of the same order, that make a failure.
const FAILED_REVIEWS: u32 = 2;
const REASON_CHARS: usize = 200;

fn goes_on(order: i64) -> String {
    format!("Order {order} goes on, on a stronger model. Check your earlier conclusions before building on them.")
}

/// An order on its way up.
#[derive(Debug, PartialEq)]
pub struct Climb { pub order: i64, pub author: String, pub from: String, pub to: String }

impl Climb {
    pub fn goes_on(&self) -> String { goes_on(self.order) }

    /// The one line of a climb in the channel: the benchmark counts them and reads the models and the trigger.
    fn line(&self, ship: &str, trigger: &str, reason: &str) -> String {
        let reason: String = reason.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(REASON_CHARS).collect();
        format!("⬆ @{ship} climbs from {} to {} for order {} ({trigger}): {reason}", self.from, self.to, self.order)
    }
}

fn level(me: &Ship, order: &Value, ladder: bool) -> String {
    start_for(me, &effort_of(order).unwrap_or_default(), think_of(order).as_deref(), ladder)
}

/// The model an order of the board is worked on, now: its ceiling without the switch, or once it has climbed. `me` carries
/// her own model, not the one she is on.
pub fn model_for(app: &App, me: &Ship, op: i64, order: &Value) -> String {
    let climbed = order["id"].as_i64().is_some_and(|id| app.climbed.lock().unwrap().contains(&(op, id)));
    level(me, order, crate::switches::on(crate::switches::LADDER) && !climbed)
}

/// What a failure would take higher: her oldest open order with a ceiling above `current`. Not one she gave herself: she
/// would rate her own work and report to herself.
fn next(tasks: &[Value], me: &Ship, current: &str) -> Option<Climb> {
    open_orders(tasks, me).into_iter().filter(|t| t["author"].as_str().is_some_and(|a| !a.eq_ignore_ascii_case(&me.name))).find_map(|t| Some(Climb {
        order: t["id"].as_i64()?, author: t["author"].as_str()?.into(), from: current.into(), to: room(me, &effort_of(t)?, current)? }))
}

async fn possible(app: &App, me: &Ship, op: i64) -> anyhow::Result<Option<Climb>> {
    let tasks = app.db.lock().await.tasks(op)?;
    let current = app.models.lock().unwrap().get(&(me.id, op)).cloned().unwrap_or(me.model.clone());
    // This turn may run on less than her orders do (the Admiral's words, a light message), or have made one climb already.
    let work = strongest(open_orders(&tasks, me).into_iter().map(|t| model_for(app, me, op, t)).collect());
    let current = match work { Some(w) => at_least(current, &w), None => current };
    Ok(next(&tasks, me, &current))
}

/// A failure of `me`: her order is worked on at its ceiling from now on (`model_for`). None: no room above her.
pub async fn climb(app: &App, me: &Ship, op: i64, trigger: &str, reason: &str) -> anyhow::Result<Option<Climb>> {
    let Some(c) = possible(app, me, op).await? else { return Ok(None) };
    if !app.climbed.lock().unwrap().insert((op, c.order)) { return Ok(None); }
    app.post_by(op, me.id, &c.line(&me.name, trigger, reason)).await;
    Ok(Some(c))
}

/// A full review without a finding left: none was made ("RAS"), or every one was disproved ("SURVIVE: none", the form asked
/// of the judge in review.rs, on one line or two, plain or in bold).
pub fn clean(outcome: &str) -> bool {
    let mut words = outcome.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).filter(|w| !w.is_empty());
    outcome.starts_with("RAS") || words.next() == Some("SURVIVE") && words.next().is_some_and(|w| w.eq_ignore_ascii_case("none"))
}

/// The outcome of a full review of hers. What to tell her in front of it when it makes her climb, else nothing.
pub async fn reviewed(app: &App, me: &Ship, op: i64, outcome: &str) -> String {
    if clean(outcome) { return String::new(); }
    let Ok(Some(c)) = possible(app, me, op).await else { return String::new() };
    let fails = { let mut m = app.review_fails.lock().unwrap(); let n = m.entry((op, c.order)).or_default(); *n += 1; *n };
    if fails < FAILED_REVIEWS { return String::new(); }
    match climb(app, me, op, "reviews", &format!("{fails} full reviews with findings")).await {
        Ok(Some(c)) => c.goes_on() + "\n",
        _ => String::new(),
    }
}

/// Order `id` is done; `ship` had it.
pub fn ended(app: &App, ship: Option<i64>, tasks: &[Value], op: i64, id: i64) {
    app.review_fails.lock().unwrap().remove(&(op, id));
    if !app.climbed.lock().unwrap().remove(&(op, id)) { return; }
    if let Some(ship) = ship { left(app, ship, tasks, op, id); }
}

/// Order `id` is `ship`'s no more. Done or given to another in the turn she escalated: it does not go on with her, and the
/// author gets her last words after all. Known limit: the whole waiting message goes, with any channel news it carried, which
/// she then never reads.
pub fn left(app: &App, ship: i64, tasks: &[Value], op: i64, id: i64) {
    let author = tasks.iter().find(|t| t["id"] == id).and_then(|t| t["author"].as_str()).unwrap_or_default();
    let (key, line) = ((ship, op), goes_on(id));
    {
        let mut inbox = app.inbox.lock().unwrap();
        let Some(v) = inbox.get_mut(&key) else { return };
        let n = v.len();
        v.retain(|(from, l)| !(from == author && l.contains(&line)));
        if v.len() == n { return; }
        // No mail at all: an empty list would count as mail for the compaction.
        if v.is_empty() { inbox.remove(&key); }
    }
    if let Some(v) = app.orders.lock().unwrap().get_mut(&key) { v.retain(|l| !l.contains(&line)); }
    if let Some(t) = app.turn.lock().unwrap().get_mut(&key) { t.2.remove(&id); }
}

/// The operation's orders are gone, and their numbers may be given again.
pub fn forget(app: &App, op: i64) {
    app.climbed.lock().unwrap().retain(|k| k.0 != op);
    app.review_fails.lock().unwrap().retain(|k, _| k.0 != op);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ship(model: &str) -> Ship {
        Ship { id: 1, name: "Mutsu".into(), class: String::new(), role: "battleship".into(), persona: String::new(),
               color: String::new(), model: model.into(), permission_mode: String::new() }
    }
    fn order(id: i64, effort: &str, status: &str, assignee: &str, author: &str) -> Value {
        json!({"id": id, "effort": effort, "status": status, "assignee": assignee, "author": author})
    }

    #[test]
    fn she_climbs_with_an_open_order_that_has_room() {
        let me = ship("sonnet");
        let tasks = [order(1, "deep", "done", "Mutsu", "Nagato"), order(2, "deep", "waiting", "Mutsu", "Nagato"), order(3, "deep", "open", "Yamato", "Nagato"),
                     order(4, "deep", "open", "Mutsu", "Mutsu"), order(5, "standard", "open", "Mutsu", "Nagato")];
        assert_eq!(next(&tasks, &me, "sonnet"), None);
        assert_eq!(next(&[], &me, "sonnet"), None);
        let tasks = [order(5, "standard", "open", "Mutsu", "Nagato"), order(6, "deep", "open", "@mutsu", "Atago")];
        assert_eq!(next(&tasks, &me, "sonnet"), Some(Climb { order: 6, author: "Atago".into(), from: "sonnet".into(), to: "opus".into() }));
        assert_eq!(next(&tasks, &me, "opus"), None);
    }

    #[test]
    fn an_order_is_worked_on_under_its_ceiling_only_with_the_ladder() {
        let me = ship("sonnet");
        let deep = order(1, "deep", "open", "Mutsu", "Nagato");
        assert_eq!([level(&me, &deep, true), level(&me, &deep, false)], ["sonnet", "opus"]); // false: also once it climbed
        assert_eq!(level(&me, &json!({"effort": "deep", "think": "xhigh"}), true), "opus");
        for ladder in [true, false] { assert_eq!(level(&me, &json!({"effort": "", "think": "max"}), ladder), "sonnet"); } // no effort: her own
    }

    #[test]
    fn a_review_is_clean_when_no_finding_is_left() {
        for t in ["RAS: no finding.", "SURVIVE: none\nDISMISSED: 1. a guard upstream", "SURVIVE:\nnone\n\nDISMISSED:\n1. x", "**SURVIVE:** None.\n**DISMISSED:** 1. x"] {
            assert!(clean(t), "{t}");
        }
        for t in ["SURVIVE: 1. high, src/a.rs:4: broken\nDISMISSED: none", "SURVIVE:\n1. high, src/a.rs:4: none is handled", "SURVIVE:",
                  "⚠ Nobody could try to disprove these (timeout): check each one yourself.\n## Correctness\n1. x", ""] {
            assert!(!clean(t), "{t}");
        }
    }

    #[test]
    fn a_climb_is_one_line() {
        let c = Climb { order: 4, author: "Nagato".into(), from: "sonnet".into(), to: "opus".into() };
        assert_eq!(c.line("Mutsu", "escalate", "the test\n still fails "), "⬆ @Mutsu climbs from sonnet to opus for order 4 (escalate): the test still fails");
        assert!(c.line("Mutsu", "escalate", &"é".repeat(900)).chars().count() < 300);
    }
}
