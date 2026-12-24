//! The operations plan: the few main steps the flagship gives herself when the Admiral uses /night-watch, shown beside his
//! plan usage. Each /night-watch begins its own, and none is there before the first. Its progress is what she says, never a guess.
//! Only the last one holds the Admiral's notifications (see `judge`), as when each replaced the one before.

use crate::db::{Db, Ship};
use crate::{err, App, R, S};
use axum::extract::State;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Set for the hub process of an operation's flagship ("1"), who alone is offered the tool.
pub const FLAGSHIP_ENV: &str = "ADMIRALTY_FLAGSHIP";

pub const STATES: [&str; 5] = ["waiting", "in progress", "done", "blocked", "left out"];
const MAX_STEPS: usize = 9;
// A step may carry a second short sentence: it is wrapped on the page, not cut.
const MAX_CHARS: usize = 300;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Step {
    pub text: String,
    /// The operation concerned, and its name then: shown when it has been deleted since.
    pub op: i64,
    pub name: String,
    pub state: String,
    /// Why it is blocked or left out; empty otherwise.
    pub why: String,
    /// The board orders that make up the step: who works on it is read from them.
    #[serde(default)]
    pub orders: Vec<i64>,
    /// Ships named on a step with no order.
    #[serde(default)]
    pub ships: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Plan {
    /// The plan's number, never used twice.
    #[serde(default)]
    pub n: i64,
    /// The name of the channel /night-watch was given in, shown when it has been deleted since.
    #[serde(default)]
    pub name: String,
    /// The Admiral closed its window; he can open it again.
    #[serde(default)]
    pub closed: bool,
    /// He closed it once: its watch holds no call any more, also when the window is opened again.
    #[serde(default)]
    pub ended: bool,
    /// The ship /night-watch was given to: only she writes the plan.
    pub ship: i64,
    /// The plan's title, e.g. "Plan for the night"; empty when she gave none.
    #[serde(default)]
    pub title: String,
    /// When /night-watch was used; tells one plan from the next.
    pub at: i64,
    /// Empty until she has written it.
    pub steps: Vec<Step>,
    /// The operation /night-watch was given in: her messages there call the Admiral too.
    #[serde(default)]
    pub op: i64,
    /// The operations of the steps that reached done, blocked or left out and are not yet reported to him.
    #[serde(default)]
    pub owed: Vec<i64>,
    /// The final report is in. The watch is over with it, unless a step is still blocked: then it holds until he writes.
    #[serde(default)]
    pub final_sent: bool,
    /// The Admiral wrote when no step was left to work on: the watch is over.
    #[serde(default)]
    pub back: bool,
}

/// Closed plans the page lists; all stay in the database.
const LISTED: usize = 30;

fn parse(n: i64, body: &str) -> Option<Plan> {
    let p = serde_json::from_str::<Plan>(body).map_err(|e| eprintln!("the saved plan {n} cannot be read: {e}")).ok();
    p.map(|p| Plan { n, ..p })
}

/// All the plans, the oldest first.
fn all(db: &Db) -> anyhow::Result<Vec<Plan>> {
    Ok(db.night_watch_plans()?.into_iter().filter_map(|(n, b)| parse(n, &b)).collect())
}

/// The plan of the last /night-watch: the watch.
fn last(db: &Db) -> anyhow::Result<Option<Plan>> {
    Ok(db.last_night_watch_plan()?.and_then(|(n, b)| parse(n, &b)))
}

/// The plan of hers whose steps still move and concern this operation: its number.
pub fn running(db: &Db, ship: i64, op: i64) -> Option<i64> {
    all(db).unwrap_or_default().into_iter().rev()
        .find(|p| p.ship == ship && !p.ended && !p.back && (p.op == op || p.steps.iter().any(|s| s.op == op))
              && p.steps.iter().any(|s| !matches!(s.state.as_str(), "done" | "left out")))
        .map(|p| p.n)
}

/// For the page: every open plan and the newest closed ones, the oldest first.
pub fn snapshot(db: &Db) -> Value {
    let mut closed = 0;
    let mut plans: Vec<_> = all(db).unwrap_or_default().into_iter().rev()
        .filter(|p| !p.closed || { closed += 1; closed <= LISTED }).collect();
    plans.reverse();
    let mut out = json!(plans);
    let fleet = db.ships().unwrap_or_default();
    for (p, plan) in plans.iter().enumerate() {
        for (i, s) in plan.steps.iter().enumerate().filter(|(_, s)| s.state == "in progress") {
            out[p]["steps"][i]["on"] = json!(working(db, &fleet, s));
        }
    }
    out
}

/// Is `written` (an assignee, a name she gave) the ship of this name?
pub fn is_named(written: &str, name: &str) -> bool { written.trim().trim_start_matches('@').eq_ignore_ascii_case(name) }

/// The ships on a step: those whose linked order is under way; without any linked order, those named on it.
fn working(db: &Db, fleet: &[Ship], s: &Step) -> Vec<String> {
    let written: Vec<String> = if s.orders.is_empty() { s.ships.clone() } else {
        s.orders.iter().filter_map(|id| db.order(*id).ok().flatten()).filter(|o| o.1).map(|o| o.0).collect()
    };
    let mut on: Vec<String> = vec![];
    for w in written {
        if let Some(ship) = fleet.iter().find(|x| is_named(&w, &x.name)) {
            if !on.contains(&ship.name) { on.push(ship.name.clone()); }
        }
    }
    on
}

/// For the page, when an order changes hands or state.
pub async fn list(State(app): S) -> R {
    Ok(Json(snapshot(&*app.db.lock().await)))
}

/// The `orders` and `ships` given for a step; None for the one not given.
fn links(db: &Db, b: &Value) -> Result<(Option<Vec<i64>>, Option<Vec<String>>), String> {
    let orders = b["orders"].as_array().map(|v| v.iter().map(|x| {
        let id = x.as_i64().ok_or("orders: their numbers")?;
        db.order(id).map_err(|e| e.to_string())?.map(|_| id).ok_or_else(|| format!("there is no order {id}"))
    }).collect::<Result<Vec<_>, String>>()).transpose()?;
    let fleet = db.ships().map_err(|e| e.to_string())?;
    let ships = b["ships"].as_array().map(|v| v.iter().map(|x| {
        let n = x.as_str().unwrap_or("");
        fleet.iter().find(|s| is_named(n, &s.name)).map(|s| s.name.clone()).ok_or_else(|| format!("no ship is called {n}"))
    }).collect::<Result<Vec<_>, String>>()).transpose()?;
    Ok((orders, ships))
}

fn save(db: &Db, plan: &Plan) -> anyhow::Result<()> { Ok(db.set_night_watch_plan(plan.n, &serde_json::to_string(plan)?)?) }

fn tell(app: &App, db: &Db) { app.emit(json!({"kind": "night_watch_plans", "plans": snapshot(db)})); }

/// The Admiral used /night-watch in `op`: `ship` may write the new plan, whose number this is.
pub async fn begin(app: &App, ship: i64, op: i64) -> anyhow::Result<i64> {
    let db = app.db.lock().await;
    // Never the time of the last one, so that the time tells them apart.
    let at = crate::now().max(last(&db)?.map_or(0, |p| p.at + 1));
    let name = db.operation(op)?.map_or(String::new(), |o| o.name);
    let mut plan = Plan { n: 0, name, closed: false, ended: false, ship, at, title: String::new(), steps: vec![], op, owed: vec![],
                          final_sent: false, back: false };
    plan.n = db.add_night_watch_plan(&serde_json::to_string(&plan)?)?;
    save(&db, &plan)?;
    tell(app, &db);
    Ok(plan.n)
}

/// Only these states call the Admiral: a step that reaches one of them is owed his report.
fn calls_for(state: &str) -> bool { matches!(state, "done" | "blocked" | "left out") }

/// The steps that now reach such a state are owed (see `judge`).
fn owe(plan: &mut Plan, new: &[Step]) {
    for (i, s) in new.iter().enumerate() {
        if calls_for(&s.state) && plan.steps.get(i).map_or(true, |old| old.state != s.state) { plan.owed.push(s.op); }
    }
}

/// `@Admiral` as the page reads it: the word itself, not a longer name.
fn names_admiral(body: &str) -> bool {
    let b = body.to_lowercase();
    b.match_indices("@admiral").any(|(i, m)| !b[i + m.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_'))
}

/// While a night watch holds, whether a message calls the Admiral. `None` when no watch holds: the usual rule applies.
/// Only a text with @Admiral from a ship in command calls (a flagship, the watch's ship, or the flagship of the operation
/// it is posted in): the report of a step that reached done, blocked or left out (in its operation or in the watch's own),
/// or else the final report, the watch's, once no step is left to work on. When all are finished, one report of the
/// watch's can be both. Decided once, when posted.
pub fn judge(db: &Db, op: i64, author: &str, kind: &str, body: &str) -> anyhow::Result<Option<bool>> {
    // The plan first: without a watch, a message costs this one query.
    let Some(mut plan) = last(db)?.filter(|p| !p.ended) else { return Ok(None) };
    // No step left to work on: each is done, left out or blocked. Finished: none of them blocked.
    let settled = !plan.steps.is_empty() && plan.steps.iter().all(|s| calls_for(&s.state));
    let finished = settled && plan.steps.iter().all(|s| s.state != "blocked");
    if plan.back || finished && plan.final_sent { return Ok(None) }
    if author == "admiral" {
        // He is back: no blocked step and no missing report must keep the fleet quiet for ever.
        if kind == "text" && settled {
            plan.back = true;
            save(db, &plan)?;
        }
        return Ok(None);
    }
    let from = match author.parse::<i64>() {
        Ok(id) if kind == "text" && names_admiral(body) => db.ship(id)?,
        _ => None,
    };
    let calls_him = match &from {
        Some(s) => s.role == "flagship" || s.id == plan.ship || db.operation(op)?.is_some_and(|o| o.kind == "op" && o.flagship == s.id),
        None => false,
    };
    // Until the plan is written, such a text calls him as usual; everything else stays silent.
    if plan.steps.is_empty() { return Ok(Some(calls_him)) }
    let mut calls = false;
    if calls_him {
        let closing = settled && !plan.final_sent && (op == plan.op || from.is_some_and(|s| s.id == plan.ship));
        if let Some(i) = plan.owed.iter().position(|o| *o == op || op == plan.op) {
            plan.owed.remove(i);
            // She marks the last steps, then sends one report: it is the final one too.
            plan.final_sent |= closing && finished;
            calls = true;
        } else if closing {
            plan.final_sent = true;
            calls = true;
        }
        save(db, &plan)?;
    }
    Ok(Some(calls))
}

/// One line, not too long.
fn line(v: &Value) -> String {
    let t = v.as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= MAX_CHARS { t } else { format!("{}…", t.chars().take(MAX_CHARS - 1).collect::<String>().trim_end()) }
}

/// The state (and the reason, when blocked or left out) asked for in `b`; `default` when it names none.
fn state(b: &Value, default: Option<&str>) -> Result<(String, String), String> {
    let asked = b["state"].as_str().unwrap_or("").trim().to_lowercase().replace(['_', '-'], " ");
    let wanted = if asked.is_empty() { default.unwrap_or("") } else { asked.as_str() };
    let known = STATES.iter().find(|s| **s == wanted).ok_or_else(|| format!("state: {}", STATES.join(", ")))?;
    let why = line(&b["why"]);
    if *known == "blocked" && why.is_empty() { return Err("a blocked step needs a few words why".into()); }
    Ok((known.to_string(), if matches!(*known, "blocked" | "left out") { why } else { String::new() }))
}

/// The operation a step names, an open one first; the one she writes from when it names none.
fn operation(db: &Db, me: &Ship, here: i64, name: &str) -> Result<(i64, String), String> {
    let ops = db.operations().map_err(|e| e.to_string())?;
    let n = name.trim().trim_start_matches('#').to_lowercase();
    let mut fit: Vec<_> = ops.into_iter().filter(|o| if n.is_empty() { o.id == here } else {
        o.name.to_lowercase() == n && (o.kind == "op" || o.flagship == me.id) }).collect();
    fit.sort_by_key(|o| (o.kind != "op", o.status == "done"));
    fit.into_iter().next().map(|o| (o.id, o.name)).ok_or_else(|| format!("no operation is called {name}"))
}

/// The tool: with `steps` a plan is written, with `step` and `state` one step changes. `plan` names it by number; without,
/// it is her latest one of the operation she writes from, or else her latest one.
pub async fn tool(app: &App, me: &Ship, op: i64, b: &Value) -> anyhow::Result<Value> {
    let refused = |why: String| Ok(json!({"error": format!("nothing was changed: {why}")}));
    let db = app.db.lock().await;
    let mut plans = all(&db)?;
    if plans.is_empty() { return refused("there is a plan only after the Admiral's /night-watch".into()) }
    let found = match b["plan"].as_i64() {
        Some(n) => plans.iter().position(|p| p.n == n),
        None => plans.iter().rposition(|p| p.ship == me.id && p.op == op).or_else(|| plans.iter().rposition(|p| p.ship == me.id)),
    };
    let newest = plans.iter().rev().find(|p| p.ship == me.id).map(|p| p.n);
    let Some(mut plan) = found.map(|i| plans.swap_remove(i)) else {
        return refused(match b["plan"].as_i64() { Some(n) => format!("there is no plan {n}"), None => "only the ship the Admiral gave a /night-watch to writes its plan".into() })
    };
    if plan.ship != me.id { return refused(format!("plan {} is another ship's: only the one the Admiral gave that /night-watch to writes it", plan.n)); }
    match (b["steps"].as_array(), b["step"].as_u64()) {
        (Some(_), Some(_)) => return refused("give steps (the whole plan) or step (one of them), not both".into()),
        (Some(steps), None) => {
            if steps.is_empty() || steps.len() > MAX_STEPS { return refused(format!("a plan has 1 to {MAX_STEPS} steps, the main ones only")); }
            let one = |s: &Value| -> Result<Step, String> {
                let text = line(&s["text"]);
                if text.is_empty() { return Err("every step needs a text".into()); }
                let (state, why) = state(s, Some("waiting"))?;
                let (op, name) = operation(&db, me, op, s["operation"].as_str().unwrap_or(""))?;
                let (orders, ships) = links(&db, s)?;
                Ok(Step { text, op, name, state, why, orders: orders.unwrap_or_default(), ships: ships.unwrap_or_default() })
            };
            match steps.iter().map(one).collect::<Result<Vec<_>, String>>() {
                Ok(v) => {
                    owe(&mut plan, &v);
                    plan.steps = v;
                    if b["title"].is_string() { plan.title = line(&b["title"]); }
                }
                Err(e) => return refused(e),
            }
        }
        (None, Some(n)) => {
            let Some(s) = (n as usize).checked_sub(1).and_then(|i| plan.steps.get_mut(i)) else { return refused(format!("there is no step {n}")) };
            let (orders, ships) = match links(&db, b) { Ok(l) => l, Err(e) => return refused(e) };
            // Only the links change: the state and its reason stay.
            let kept = b["state"].is_null() && (orders.is_some() || ships.is_some());
            match if kept { Ok((s.state.clone(), s.why.clone())) } else { state(b, None) } {
                Ok((state, why)) => {
                    if let Some(v) = orders { s.orders = v; }
                    if let Some(v) = ships { s.ships = v; }
                    if calls_for(&state) && s.state != state { plan.owed.push(s.op); }
                    (s.state, s.why) = (state, why);
                }
                Err(e) => return refused(e),
            }
        }
        _ => return refused("give steps (the whole plan), or step and state".into()),
    }
    // There is work again: its end gets its own final report.
    if plan.steps.iter().any(|s| !calls_for(&s.state)) { plan.final_sent = false; }
    save(&db, &plan)?;
    tell(app, &db);
    let mut said = json!({"ok": true, "plan": plan.n, "done": format!("{} of {}", plan.steps.iter().filter(|s| s.state == "done").count(), plan.steps.len())});
    // Without a number an old plan of this operation may have been taken while her watch of today was called elsewhere.
    if let Some(n) = newest.filter(|n| b["plan"].is_null() && *n != plan.n) {
        said["note"] = format!("this changed plan {} \"{}\", not your newest, plan {n}: give `plan` if you meant that one", plan.n, plan.title).into();
    }
    Ok(said)
}

/// The Admiral closes the window of plan `n`, or opens it again. Closing the last one ends its watch.
pub async fn close(State(app): S, Json(b): Json<Value>) -> R {
    let db = app.db.lock().await;
    let found = all(&db).map_err(err)?.into_iter().find(|p| b["n"] == p.n);
    let ok = found.is_some();
    if let Some(mut plan) = found {
        plan.closed = b["closed"].as_bool().unwrap_or(true);
        plan.ended |= plan.closed;
        save(&db, &plan).map_err(err)?;
        tell(&app, &db);
    }
    Ok(Json(json!({"ok": ok})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Nagato (1) commands `a` and `b`; ship 2 has no part in it.
    async fn fleet() -> (Arc<App>, Ship, Ship, i64) {
        let app = crate::open_app(":memory:", String::new()).unwrap();
        let (me, other, a) = {
            let db = app.db.lock().await;
            let a = db.create_operation("a", "op", 1, "/x").unwrap();
            db.create_operation("b", "op", 1, "/x").unwrap();
            (db.ship(1).unwrap().unwrap(), db.ship(2).unwrap().unwrap(), a)
        };
        (app, me, other, a)
    }

    async fn plan(app: &App) -> Option<Plan> { last(&*app.db.lock().await).unwrap() }

    async fn plans(app: &App) -> Vec<Plan> { all(&*app.db.lock().await).unwrap() }

    #[tokio::test]
    async fn there_is_no_plan_without_night_watch() {
        let (app, me, other, a) = fleet().await;
        let two = json!({"steps": [{"text": "one"}, {"text": "two", "operation": "#B", "state": "in_progress"}]});
        assert!(tool(&app, &me, a, &two).await.unwrap()["error"].is_string());
        assert_eq!(plan(&app).await, None);
        begin(&app, me.id, a).await.unwrap();
        assert!(tool(&app, &other, a, &two).await.unwrap()["error"].is_string(), "hers alone");
        assert!(plan(&app).await.unwrap().steps.is_empty());
        assert_eq!(tool(&app, &me, a, &two).await.unwrap()["done"], "0 of 2");
        let p = plan(&app).await.unwrap();
        assert_eq!((p.steps[0].op, p.steps[0].state.as_str()), (a, "waiting"));
        assert_eq!((p.steps[1].name.as_str(), p.steps[1].state.as_str()), ("b", "in progress"));
    }

    #[tokio::test]
    async fn a_step_changes_alone_and_a_refusal_changes_nothing() {
        let (app, me, _, a) = fleet().await;
        begin(&app, me.id, a).await.unwrap();
        tool(&app, &me, a, &json!({"steps": [{"text": " one\n line "}, {"text": "two"}]})).await.unwrap();
        assert_eq!(plan(&app).await.unwrap().steps[0].text, "one line");
        assert_eq!(tool(&app, &me, a, &json!({"step": 1, "state": "done"})).await.unwrap()["done"], "1 of 2");
        tool(&app, &me, a, &json!({"step": 2, "state": "blocked", "why": "no slot"})).await.unwrap();
        let before = plan(&app).await.unwrap();
        assert_eq!((before.steps[1].state.as_str(), before.steps[1].why.as_str()), ("blocked", "no slot"));
        let long: Vec<Value> = (0..=MAX_STEPS).map(|_| json!({"text": "x"})).collect();
        for bad in [json!({}), json!({"step": 1}), json!({"step": 0, "state": "done"}), json!({"step": 3, "state": "done"}),
                    json!({"step": 1, "state": "half"}), json!({"step": 1, "state": "blocked"}), json!({"steps": []}), json!({"steps": long}),
                    json!({"steps": [{"text": " "}]}), json!({"steps": [{"text": "x", "operation": "none"}]}), json!({"steps": [{"text": "x"}], "step": 1})] {
            assert!(tool(&app, &me, a, &bad).await.unwrap()["error"].is_string(), "{bad}");
        }
        assert_eq!(plan(&app).await.unwrap(), before);
        // No longer blocked: the reason goes.
        tool(&app, &me, a, &json!({"step": 2, "state": "in progress", "why": "left over"})).await.unwrap();
        assert_eq!(plan(&app).await.unwrap().steps[1].why, "");
        // A step left out keeps its reason too, when she gives one.
        tool(&app, &me, a, &json!({"step": 2, "state": "left out", "why": "not for this release"})).await.unwrap();
        assert_eq!(plan(&app).await.unwrap().steps[1].why, "not for this release");
        tool(&app, &me, a, &json!({"step": 2, "state": "in progress"})).await.unwrap();
    }

    #[tokio::test]
    async fn each_night_watch_has_its_own_plan() {
        let (app, me, other, a) = fleet().await;
        let b = app.db.lock().await.create_operation("c", "op", me.id, "/x").unwrap();
        let first = begin(&app, me.id, a).await.unwrap();
        tool(&app, &me, a, &json!({"steps": [{"text": "one"}]})).await.unwrap();
        let second = begin(&app, me.id, a).await.unwrap();
        let third = begin(&app, me.id, b).await.unwrap();
        assert!(first < second && second < third);
        let at: Vec<i64> = plans(&app).await.iter().map(|p| p.at).collect();
        assert!(at[0] < at[1] && at[1] < at[2]);
        // By default the latest of the operation she writes from; a number reaches an earlier one.
        assert_eq!(tool(&app, &me, a, &json!({"steps": [{"text": "two"}]})).await.unwrap()["plan"], second);
        assert_eq!(tool(&app, &me, b, &json!({"steps": [{"text": "three"}]})).await.unwrap()["plan"], third);
        assert_eq!(tool(&app, &me, b, &json!({"plan": first, "step": 1, "state": "done"})).await.unwrap()["plan"], first);
        let p = plans(&app).await;
        assert_eq!(p.iter().map(|p| (p.name.as_str(), p.steps[0].text.as_str(), p.steps[0].state.as_str())).collect::<Vec<_>>(),
                   [("a", "one", "done"), ("a", "two", "waiting"), ("c", "three", "waiting")]);
        // Without a number an earlier plan is named as such; her newest, or one asked for by number, is not.
        let older = tool(&app, &me, a, &json!({"step": 1, "state": "waiting"})).await.unwrap();
        assert!(older["note"].as_str().unwrap().contains(&format!("your newest, plan {third}")), "{older}");
        assert!(tool(&app, &me, b, &json!({"step": 1, "state": "waiting"})).await.unwrap()["note"].is_null());
        assert!(tool(&app, &me, a, &json!({"plan": second, "step": 1, "state": "waiting"})).await.unwrap()["note"].is_null());
        // Called from an operation with no plan of hers: her latest.
        assert_eq!(tool(&app, &me, b + 100, &json!({"step": 1, "state": "in progress"})).await.unwrap()["plan"], third);
        for bad in [json!({"plan": 99, "step": 1, "state": "done"})] {
            assert!(tool(&app, &me, a, &bad).await.unwrap()["error"].is_string(), "{bad}");
        }
        assert!(tool(&app, &other, a, &json!({"plan": first, "step": 1, "state": "done"})).await.unwrap()["error"].is_string(), "hers alone");
        assert!(tool(&app, &other, a, &json!({"step": 1, "state": "done"})).await.unwrap()["error"].is_string());
    }

    #[tokio::test]
    async fn closing_a_window_keeps_the_plan_and_ends_only_the_last_watch() {
        let (app, me, _, a) = fleet().await;
        let ship = me.id.to_string();
        let click = |n: i64, closed: bool| close(State(app.clone()), Json(json!({"n": n, "closed": closed})));
        let first = begin(&app, me.id, a).await.unwrap();
        let second = begin(&app, me.id, a).await.unwrap();
        tool(&app, &me, a, &json!({"steps": [{"text": "one"}]})).await.unwrap();
        assert_eq!(click(first, true).await.unwrap().0["ok"], true);
        assert_eq!(said(&app, a, &ship, "@Admiral a question").await, Some(false), "the last watch still holds");
        assert_eq!(click(second, true).await.unwrap().0["ok"], true);
        assert_eq!(said(&app, a, &ship, "@Admiral a question").await, None, "as when it was dismissed; no earlier one takes over");
        let _ = click(second, false).await.unwrap();
        assert_eq!(said(&app, a, &ship, "@Admiral a question").await, None, "opening it again does not silence him again");
        assert_eq!(plans(&app).await.iter().map(|p| (p.closed, p.ended)).collect::<Vec<_>>(), [(true, true), (false, true)]);
        assert_eq!(click(99, true).await.unwrap().0["ok"], false);
    }

    #[tokio::test]
    async fn old_closed_plans_leave_the_page_but_not_the_database() {
        let (app, me, _, a) = fleet().await;
        let open = begin(&app, me.id, a).await.unwrap();
        let mut closed = vec![];
        for _ in 0..=LISTED {
            let n = begin(&app, me.id, a).await.unwrap();
            let _ = close(State(app.clone()), Json(json!({"n": n, "closed": true}))).await.unwrap();
            closed.push(n);
        }
        assert_eq!(plans(&app).await.len(), LISTED + 2);
        let listed = snapshot(&*app.db.lock().await);
        let n: Vec<i64> = listed.as_array().unwrap().iter().map(|p| p["n"].as_i64().unwrap()).collect();
        assert_eq!(n, [vec![open], closed[1..].to_vec()].concat());
    }

    #[tokio::test]
    async fn the_plan_of_the_older_version_is_kept() {
        let path = std::env::temp_dir().join(format!("admiralty-old-plan-{}.db", std::process::id()));
        let path = path.to_str().unwrap().to_string();
        let _ = std::fs::remove_file(&path);
        {
            let old = rusqlite::Connection::open(&path).unwrap();
            old.execute_batch("CREATE TABLE night_watch_plan(id INTEGER PRIMARY KEY CHECK(id=1), body TEXT);").unwrap();
            old.execute("INSERT INTO night_watch_plan(id,body) VALUES(1,?)", [r#"{"ship":1,"title":"Old","at":5,"steps":[],"op":1}"#]).unwrap();
        }
        // Twice: the move happens once.
        drop(Db::open(&path).unwrap());
        let db = Db::open(&path).unwrap();
        let p = all(&db).unwrap();
        assert_eq!(p.iter().map(|p| (p.n, p.title.as_str(), p.at, p.closed)).collect::<Vec<_>>(), [(1, "Old", 5, false)]);
        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn a_deleted_operation_leaves_the_plan_readable() {
        let (app, me, _, a) = fleet().await;
        begin(&app, me.id, a).await.unwrap();
        tool(&app, &me, a, &json!({"steps": [{"text": "one", "operation": "b"}]})).await.unwrap();
        let b = plan(&app).await.unwrap().steps[0].op;
        app.db.lock().await.delete_operation(b).unwrap();
        assert_eq!(tool(&app, &me, a, &json!({"step": 1, "state": "done"})).await.unwrap()["done"], "1 of 1");
        assert_eq!(plan(&app).await.unwrap().steps[0].name, "b");
    }

    #[tokio::test]
    async fn only_a_step_report_or_the_final_one_calls_the_admiral_during_a_night_watch() {
        let (app, me, other, a) = fleet().await;
        assert_eq!(me.role, "flagship");
        async fn said(app: &App, op: i64, ship: i64, text: &str) -> Option<bool> {
            app.db.lock().await.add_message(op, &ship.to_string(), "text", text, 0, 0).unwrap().calls
        }
        assert_eq!(said(&app, a, me.id, "@Admiral before").await, None, "no night watch: as before");
        begin(&app, me.id, a).await.unwrap();
        assert_eq!(said(&app, a, me.id, "@Admiral the plan is not written").await, Some(true), "no plan yet: as before");
        assert_eq!(said(&app, a, other.id, "@Admiral from a ship, no plan yet").await, Some(false), "only a flagship calls");
        tool(&app, &me, a, &json!({"title": "Plan for the night", "steps": [{"text": "one", "operation": "b"}, {"text": "two"}]})).await.unwrap();
        assert_eq!(plan(&app).await.unwrap().title, "Plan for the night");
        assert_eq!(said(&app, a, other.id, "@Admiral from a ship").await, Some(false), "only a flagship calls");
        assert_eq!(said(&app, a, me.id, "@Admiralty is not him").await, Some(false));
        assert_eq!(said(&app, a, me.id, "no name in it").await, Some(false));
        tool(&app, &me, a, &json!({"step": 1, "state": "done"})).await.unwrap();
        tool(&app, &me, a, &json!({"step": 2, "state": "in progress"})).await.unwrap();
        assert_eq!(said(&app, a, me.id, "@Admiral one is done").await, Some(true), "the step report");
        assert_eq!(said(&app, a, me.id, "@Admiral again").await, Some(false), "one call for each step");
        tool(&app, &me, a, &json!({"step": 2, "state": "blocked", "why": "no slot"})).await.unwrap();
        assert_eq!(said(&app, a, me.id, "@Admiral two is blocked").await, Some(true));
        tool(&app, &me, a, &json!({"step": 2, "state": "left out"})).await.unwrap();
        assert_eq!(said(&app, a, me.id, "@Admiral two is left out").await, Some(true));
        assert_eq!(said(&app, a, me.id, "@Admiral after the end").await, None, "the watch is over");
        assert!(plan(&app).await.unwrap().final_sent);
    }

    async fn said(app: &App, op: i64, author: &str, text: &str) -> Option<bool> {
        app.db.lock().await.add_message(op, author, "text", text, 0, 0).unwrap().calls
    }

    #[tokio::test]
    async fn the_watch_ship_and_the_flagship_of_an_operation_call_him_too() {
        let (app, _, other, _) = fleet().await;
        assert_ne!(other.role, "flagship");
        let (dm, c) = {
            let db = app.db.lock().await;
            (db.create_operation("d", "dm", other.id, "/x").unwrap(), db.create_operation("c", "op", 3, "/x").unwrap())
        };
        let ship = other.id.to_string();
        begin(&app, other.id, dm).await.unwrap();
        assert_eq!(said(&app, dm, &ship, "@Admiral no plan yet").await, Some(true));
        tool(&app, &other, dm, &json!({"steps": [{"text": "one"}, {"text": "two", "operation": "c"}]})).await.unwrap();
        assert_eq!(said(&app, c, "4", "@Admiral from a ship in command of nothing").await, Some(false));
        tool(&app, &other, dm, &json!({"step": 1, "state": "done"})).await.unwrap();
        assert_eq!(said(&app, dm, &ship, "@Admiral one is done").await, Some(true), "the watch's ship");
        tool(&app, &other, dm, &json!({"step": 2, "state": "done"})).await.unwrap();
        assert_eq!(said(&app, c, "3", "@Admiral two is done").await, Some(true), "that operation's flagship");
        assert_eq!(said(&app, c, "3", "@Admiral something else").await, Some(false), "the final report is not hers");
        assert_eq!(said(&app, dm, &ship, "@Admiral all is finished").await, Some(true));
        assert_eq!(said(&app, dm, &ship, "@Admiral after the end").await, None);
    }

    #[tokio::test]
    async fn a_blocked_step_lets_the_final_report_call_and_the_watch_ends_when_he_writes() {
        let (app, me, _, a) = fleet().await;
        let ship = me.id.to_string();
        begin(&app, me.id, a).await.unwrap();
        tool(&app, &me, a, &json!({"steps": [{"text": "one", "state": "done"}, {"text": "two"}]})).await.unwrap();
        assert_eq!(said(&app, a, "admiral", "how goes it").await, None);
        assert_eq!(said(&app, a, &ship, "@Admiral one is done").await, Some(true), "work is left: his message ends nothing");
        assert_eq!(said(&app, a, &ship, "@Admiral too early").await, Some(false));
        tool(&app, &me, a, &json!({"step": 2, "state": "blocked", "why": "no slot"})).await.unwrap();
        assert_eq!(said(&app, a, &ship, "@Admiral two is blocked").await, Some(true));
        assert_eq!(said(&app, a, &ship, "@Admiral the final report").await, Some(true));
        assert_eq!(said(&app, a, &ship, "@Admiral more").await, Some(false), "still quiet while he is away");
        said(&app, a, "admiral", "I am back").await;
        assert_eq!(said(&app, a, &ship, "@Admiral a question").await, None, "the watch is over");
    }

    #[tokio::test]
    async fn mark_the_last_step_one_report() {
        let (app, me, _, a) = fleet().await;
        let ship = me.id.to_string();
        begin(&app, me.id, a).await.unwrap();
        tool(&app, &me, a, &json!({"steps": [{"text": "one"}]})).await.unwrap();
        tool(&app, &me, a, &json!({"step": 1, "state": "done"})).await.unwrap();
        assert_eq!(said(&app, a, &ship, "@Admiral all is finished").await, Some(true));
        assert_eq!(said(&app, a, &ship, "@Admiral a question").await, None, "the watch is over");

        // Finished but the watch sent no report: his writing ends it.
        begin(&app, me.id, a).await.unwrap();
        tool(&app, &me, a, &json!({"steps": [{"text": "one", "state": "done"}]})).await.unwrap();
        said(&app, a, "admiral", "I am back").await;
        assert_eq!(said(&app, a, &ship, "@Admiral a question").await, None, "the watch is over");
    }

    #[test]
    fn a_long_line_is_cut() {
        assert_eq!(line(&json!("é".repeat(500))).chars().count(), MAX_CHARS);
        let two = format!("Benchmark the POC against 1.1.0. {}", "An unclear result counts as a no.".repeat(3));
        assert_eq!(line(&json!(two)), two, "a second sentence is wrapped, not cut");
    }

    #[tokio::test]
    async fn a_step_shows_the_ships_of_its_orders_under_way() {
        let (app, me, _, a) = fleet().await;
        begin(&app, me.id, a).await.unwrap();
        let (one, two, name) = {
            let db = app.db.lock().await;
            let name = db.ship(2).unwrap().unwrap().name;
            let add = |who: &str| db.add_task(a, "t", "", who, &me.name, "", "", "").unwrap();
            (add(&name), add("@Atago"), name)
        };
        let on = || async { snapshot(&*app.db.lock().await)[0]["steps"][0]["on"].clone() };
        tool(&app, &me, a, &json!({"steps": [{"text": "x", "state": "in progress", "ships": ["yukikaze"]}]})).await.unwrap();
        assert_eq!(on().await, json!(["Yukikaze"]), "no order: the named ships");
        tool(&app, &me, a, &json!({"step": 1, "orders": [one, two]})).await.unwrap();
        assert_eq!(on().await, json!([]), "nothing under way");
        assert_eq!(plan(&app).await.unwrap().steps[0].state, "in progress");
        { let db = app.db.lock().await; db.start_task(a, one, 1).unwrap(); db.start_task(a, two, 1).unwrap(); }
        assert_eq!(on().await, json!([name, "Atago"]));
        app.db.lock().await.reassign_task(a, one, "Mutsu").unwrap();
        app.db.lock().await.start_task(a, one, 2).unwrap();
        assert_eq!(on().await, json!(["Mutsu", "Atago"]));
        for bad in [json!({"step": 1, "orders": [999]}), json!({"step": 1, "ships": ["nobody"]})] {
            assert!(tool(&app, &me, a, &bad).await.unwrap()["error"].is_string(), "{bad}");
        }
    }

    #[test]
    fn a_step_saved_without_links_still_loads() {
        let s: Step = serde_json::from_str(r#"{"text":"t","op":1,"name":"x","state":"done","why":""}"#).unwrap();
        assert!(s.orders.is_empty() && s.ships.is_empty());
    }
}
