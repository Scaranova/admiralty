//! The operations plan: the few main steps the flagship gives herself when the Admiral uses /night-watch, shown beside his
//! plan usage. There is one at a time, and none before /night-watch. Its progress is what she says, never a guess.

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
    /// Why it is blocked; empty otherwise.
    pub why: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Plan {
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

fn read(db: &Db) -> anyhow::Result<Option<Plan>> {
    Ok(db.night_watch_plan()?.and_then(|b| serde_json::from_str(&b).map_err(|e| eprintln!("the saved plan cannot be read: {e}")).ok()))
}

/// For the page's snapshot; null when there is none.
pub fn snapshot(db: &Db) -> Value { json!(read(db).ok().flatten()) }

fn write(app: &App, db: &Db, plan: Option<&Plan>) -> anyhow::Result<()> {
    db.set_night_watch_plan(plan.map(serde_json::to_string).transpose()?.as_deref())?;
    app.emit(json!({"kind": "night_watch_plan", "plan": plan}));
    Ok(())
}

/// The Admiral used /night-watch in `op`: `ship` may write the plan, in place of the last one.
pub async fn begin(app: &App, ship: i64, op: i64) -> anyhow::Result<()> {
    let db = app.db.lock().await;
    // Never the time of the last one, or a click meant for that one would dismiss this one.
    let at = crate::now().max(read(&db)?.map_or(0, |p| p.at + 1));
    write(app, &db, Some(&Plan { ship, at, title: String::new(), steps: vec![], op, owed: vec![], final_sent: false, back: false }))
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
    let Some(mut plan) = read(db)? else { return Ok(None) };
    // No step left to work on: each is done, left out or blocked. Finished: none of them blocked.
    let settled = !plan.steps.is_empty() && plan.steps.iter().all(|s| calls_for(&s.state));
    let finished = settled && plan.steps.iter().all(|s| s.state != "blocked");
    if plan.back || finished && plan.final_sent { return Ok(None) }
    if author == "admiral" {
        // He is back: no blocked step and no missing report must keep the fleet quiet for ever.
        if kind == "text" && settled {
            plan.back = true;
            db.set_night_watch_plan(Some(&serde_json::to_string(&plan)?))?;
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
        db.set_night_watch_plan(Some(&serde_json::to_string(&plan)?))?;
    }
    Ok(Some(calls))
}

/// One line, not too long.
fn line(v: &Value) -> String {
    let t = v.as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= MAX_CHARS { t } else { format!("{}…", t.chars().take(MAX_CHARS - 1).collect::<String>().trim_end()) }
}

/// The state (and the reason, when blocked) asked for in `b`; `default` when it names none.
fn state(b: &Value, default: Option<&str>) -> Result<(String, String), String> {
    let asked = b["state"].as_str().unwrap_or("").trim().to_lowercase().replace(['_', '-'], " ");
    let wanted = if asked.is_empty() { default.unwrap_or("") } else { asked.as_str() };
    let known = STATES.iter().find(|s| **s == wanted).ok_or_else(|| format!("state: {}", STATES.join(", ")))?;
    let why = line(&b["why"]);
    if *known == "blocked" && why.is_empty() { return Err("a blocked step needs a few words why".into()); }
    Ok((known.to_string(), if *known == "blocked" { why } else { String::new() }))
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

/// The tool: with `steps` the plan is written, with `step` and `state` one step changes.
pub async fn tool(app: &App, me: &Ship, op: i64, b: &Value) -> anyhow::Result<Value> {
    let refused = |why: String| Ok(json!({"error": format!("nothing was changed: {why}")}));
    let db = app.db.lock().await;
    let Some(mut plan) = read(&db)? else { return refused("there is a plan only after the Admiral's /night-watch, until he dismisses it".into()) };
    if plan.ship != me.id { return refused("only the ship the Admiral gave his last /night-watch to writes the plan".into()); }
    match (b["steps"].as_array(), b["step"].as_u64()) {
        (Some(_), Some(_)) => return refused("give steps (the whole plan) or step (one of them), not both".into()),
        (Some(steps), None) => {
            if steps.is_empty() || steps.len() > MAX_STEPS { return refused(format!("a plan has 1 to {MAX_STEPS} steps, the main ones only")); }
            let one = |s: &Value| -> Result<Step, String> {
                let text = line(&s["text"]);
                if text.is_empty() { return Err("every step needs a text".into()); }
                let (state, why) = state(s, Some("waiting"))?;
                let (op, name) = operation(&db, me, op, s["operation"].as_str().unwrap_or(""))?;
                Ok(Step { text, op, name, state, why })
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
            match state(b, None) {
                Ok((state, why)) => {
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
    write(app, &db, Some(&plan))?;
    Ok(json!({"ok": true, "done": format!("{} of {}", plan.steps.iter().filter(|s| s.state == "done").count(), plan.steps.len())}))
}

/// The Admiral puts the plan away: the one he saw (`at`), not one begun meanwhile.
pub async fn dismiss(State(app): S, Json(b): Json<Value>) -> R {
    let db = app.db.lock().await;
    let same = read(&db).map_err(err)?.is_some_and(|p| b["at"] == p.at);
    if same { write(&app, &db, None).map_err(err)?; }
    Ok(Json(json!({"ok": same})))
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

    async fn plan(app: &App) -> Option<Plan> { read(&*app.db.lock().await).unwrap() }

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
    }

    #[tokio::test]
    async fn a_new_night_watch_replaces_the_plan_and_an_old_click_spares_it() {
        let (app, me, other, a) = fleet().await;
        begin(&app, me.id, a).await.unwrap();
        tool(&app, &me, a, &json!({"steps": [{"text": "one"}]})).await.unwrap();
        let old = plan(&app).await.unwrap().at;
        begin(&app, other.id, a).await.unwrap();
        let new = plan(&app).await.unwrap();
        assert!(new.at > old && new.steps.is_empty() && new.ship == other.id);
        assert!(tool(&app, &me, a, &json!({"step": 1, "state": "done"})).await.unwrap()["error"].is_string());
        assert_eq!(dismiss(State(app.clone()), Json(json!({"at": old}))).await.unwrap().0["ok"], false);
        assert!(plan(&app).await.is_some());
        assert_eq!(dismiss(State(app.clone()), Json(json!({"at": new.at}))).await.unwrap().0["ok"], true);
        assert_eq!(plan(&app).await, None);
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
}
