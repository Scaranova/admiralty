//! Questions to the Admiral (ask_admiral). One with a recommendation waits 15 to 30 minutes; without an answer by then, the
//! ship is woken, once, to decide it herself. One that must be answered waits for ever. Only the time in which he could
//! answer and she could act counts: neither a pause, nor the time Admiralty is stopped. Permission requests are no questions.
//! A question stays in the database until she is seen to have read that wake-up: one lost with a restart is sent again.

use crate::db::{Db, Operation, Question, Ship};
use crate::{agent, now, App};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

/// The sender of the message that wakes her.
pub const FROM: &str = "Admiralty";
/// How that message begins, before the number of the question.
pub const HEAD: &str = "No answer from the Admiral to your question ";
const QUESTION_CHARS: usize = 200;

/// For the tests only: seconds, in place of the minutes she chose.
fn test_wait() -> Option<f64> { std::env::var("ADMIRALTY_DECISION_S").ok().and_then(|v| v.parse().ok()) }

fn minutes(b: &Value) -> f64 { b["wait_minutes"].as_f64().unwrap_or(20.0).clamp(15.0, 30.0) }

/// Why this question waits for ever, if it does. `held`: a plan awaits his go here, which nobody gives in his place.
fn must_answer(b: &Value, held: bool) -> Option<String> {
    if held { return Some("the work here starts on your go only".into()); }
    match &b["must_answer"] {
        Value::Null | Value::Bool(false) => {}
        Value::String(why) if why.trim().is_empty() => {}
        Value::String(why) => return Some(why.trim().into()),
        _ => return Some("no reason given".into()),
    }
    b["recommended"].as_str().unwrap_or("").trim().is_empty().then(|| "she gave no recommendation".into())
}

/// The questions a text of the Admiral's names: the buttons of a card add "[question 12]".
fn named(text: &str) -> Vec<i64> {
    text.split("[question ").skip(1).filter_map(|t| t.split_once(']')?.0.parse().ok()).collect()
}

/// The question that a line of hers wakes her for.
pub fn woken(line: &str) -> Option<i64> {
    // The last one: the context put before the wake-up may quote an earlier one.
    line.strip_prefix(&format!("[{FROM}] "))?.lines().rev().find_map(|l| l.strip_prefix(HEAD))?
        .split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// A line that wakes her, without the context put before it; None for any other.
pub fn bare(line: &str) -> Option<String> {
    woken(line)?;
    line.rfind(HEAD).map(|at| format!("[{FROM}] {}", &line[at..]))
}

/// The questions a message wakes her for, also one that repeats or gathers other messages.
pub fn in_text(text: &str) -> Vec<i64> {
    text.split(HEAD).skip(1).filter_map(|t| t.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).collect()
}

/// She writes: what was handed to her before has reached her.
pub async fn read(app: &App, ship: i64, op: i64) {
    // Not what stands behind a line that Claude Code has still to answer itself (a compaction): that has not reached her.
    let ids: Vec<i64> = {
        let mut all = app.unread.lock().unwrap();
        let Some(v) = all.get_mut(&(ship, op)) else { return };
        let ids = v.iter().filter(|w| w.1 == 0).map(|w| w.0).collect();
        v.retain(|w| w.1 > 0);
        ids
    };
    if ids.is_empty() { return; }
    let db = app.db.lock().await;
    for id in ids { let _ = db.read_question(id, op, ship); }
}

fn clip(t: &str) -> String {
    if t.chars().count() > QUESTION_CHARS { t.chars().take(QUESTION_CHARS).collect::<String>() + "…" } else { t.into() }
}

fn card(db: &Db, id: i64) -> Value { db.message(id).ok().flatten().and_then(|m| serde_json::from_str(&m.body).ok()).unwrap_or_default() }

/// Changes one field of a question's card, on the page too.
fn mark(app: &App, db: &Db, id: i64, field: &str, value: Value) {
    let Ok(Some(m)) = db.message(id) else { return };
    let Some(mut v) = serde_json::from_str::<Value>(&m.body).ok().filter(|v| m.kind == "question" && v.is_object()) else { return };
    v[field] = value;
    if db.update_message(id, &v.to_string()).is_ok() { app.emit(json!({"kind": "update", "id": id, "op": m.op, "body": v.to_string()})); }
    if field == "status" { app.attention_changed(); }
}

/// Whether this number is a question that she asked here.
fn hers(db: &Db, id: i64, ship: i64, op: i64) -> bool {
    db.message(id).ok().flatten().is_some_and(|m| m.kind == "question" && m.author == ship.to_string() && m.op == op)
}

/// She no longer awaits him, unless another question of hers does.
fn unask(app: &App, db: &Db, ship: i64, op: i64) {
    if !db.questions().unwrap_or_default().iter().any(|q| (q.ship, q.op) == (ship, op) && !q.sent) && app.asked.lock().unwrap().remove(&(ship, op)) { app.attention_changed(); }
}

pub async fn ask(app: &Arc<App>, me: &Ship, op: i64, b: &Value) -> anyhow::Result<Value> {
    let text = |k: &str| b[k].as_str().unwrap_or("").trim().to_string();
    let question = text("question");
    let locked = app.held.lock().unwrap().contains(&op);
    let held = locked || app.db.lock().await.awaits_go(op)?;
    let must = must_answer(b, held);
    let careless = !held && must.is_some() && text("recommended").is_empty() && text("must_answer").is_empty();
    let wait = must.is_none().then(|| test_wait().map_or(minutes(b) * 60_000.0, |s| s * 1000.0) as i64);
    let options: Vec<Value> = b["options"].as_array().into_iter().flatten()
        .filter_map(|o| o.as_str().map(|o| json!(o.replace("[question ", "(question ")))).collect();
    let body = json!({"question": question, "options": options, "ship": me.name,
        "recommended": text("recommended"), "must_answer": must.unwrap_or_default(), "due": wait.map_or(0, |w| now() + w), "status": "open"});
    let reply_to = app.reply_to.lock().unwrap().get(&(me.id, op)).cloned().unwrap_or_default();
    let (m, at) = {
        let db = app.db.lock().await;
        // The same question again, now with a recommendation: it takes the place of the first.
        for q in db.questions()?.iter().filter(|q| (q.ship, q.op) == (me.id, op) && card(&db, q.id)["question"] == question.as_str()) {
            if db.close_question(q.id)? { mark(app, &db, q.id, "status", json!("closed")); }
        }
        let m = db.add_message(op, &me.id.to_string(), "question", &body.to_string(), now(), 0)?;
        db.add_question(m.id, op, me.id, wait, &reply_to)?;
        (m, wait.map(|w| db.clock(now() + w)).transpose()?)
    };
    let id = m.id;
    // A night watch holds back the notification of a question (see night_watch::judge).
    let may_notify = m.calls != Some(false);
    app.emit(json!({"kind": "message", "message": m}));
    app.asked.lock().unwrap().insert((me.id, op));
    app.attention_changed();
    app.state(me.id, op, "waiting", "question to the Admiral");
    if may_notify { crate::notify(&format!("{} — question for the Admiral", me.name), &question); }
    let what = match at {
        Some(at) => format!("Without an answer you are woken at about {at} to carry out your recommendation yourself."),
        None if careless => "You gave neither recommended nor must_answer: it counts as must_answer and waits for the Admiral for ever. \
If it is not dangerous, ask the same question again with recommended.".into(),
        None => "It waits for the Admiral for ever.".into(),
    };
    Ok(json!({"ok": true, "question": id, "note": format!("{what} His answer will arrive as a message. Go on with all that does not depend on it, then end your turn.")}))
}

/// The Admiral writes to her: her questions that he names are answered; if he names none, all her open ones are closed,
/// since she must not decide against words she has just had. Returns his text, with what this changes for her in front.
pub async fn answered(app: &App, ship: &Ship, op: i64, text: &str) -> String {
    let key = (ship.id, op);
    let tagged: Vec<i64> = {
        let db = app.db.lock().await;
        named(text).into_iter().filter(|id| hers(&db, *id, ship.id, op)).collect()
    };
    let meant = |id: &i64| tagged.is_empty() || tagged.contains(id);
    // She was to decide it, but has not read that yet: she never will.
    let gone = |l: &str| woken(l).filter(meant);
    let mut ids = app.unsay(ship.id, op, gone).await;
    {
        let mut inbox = app.inbox.lock().unwrap();
        if let Some(v) = inbox.get_mut(&key) {
            v.retain(|(_, l)| match gone(l) { Some(id) => { ids.push(id); false } None => true });
            if v.is_empty() { inbox.remove(&key); }
        }
    }
    if let Some(v) = app.orders.lock().unwrap().get_mut(&key) { v.retain(|l| gone(l).is_none()); }
    let handed = app.unread.lock().unwrap().get(&key).cloned().unwrap_or_default();
    let db = app.db.lock().await;
    ids.extend(db.questions().unwrap_or_default().iter().filter(|q| (q.ship, q.op) == key && !handed.iter().any(|w| w.0 == q.id)).map(|q| q.id).filter(meant));
    ids.extend(&tagged);
    ids.retain(|id| hers(&db, *id, ship.id, op));
    ids.sort_unstable();
    ids.dedup();
    let mut notes = String::new();
    for id in ids {
        let _ = db.close_question(id);
        let v = card(&db, id);
        if v["status"] == "answered" { continue; }
        let question = clip(v["question"].as_str().unwrap_or(""));
        // The plan's card: he has given his go, or dropped the plan. Either way what she asks next needs no go.
        if tagged.contains(&id) && ["Launch it", "Drop it"].iter().any(|o| text.contains(&format!("{o} [question {id}]")))
            && v["options"].as_array().is_some_and(|o| o.iter().any(|o| o == "Launch it")) { let _ = db.go_given(op); }
        if tagged.contains(&id) {
            let late = if v["status"] == "decided" { " If you have already decided it yourself, his answer overrides your decision: correct what you did." } else { "" };
            notes += &format!("({FROM}: this answers your question {id}, \"{question}\".{late})\n");
            mark(app, &db, id, "status", json!("answered"));
        } else {
            notes += &format!("({FROM}: your question {id}, \"{question}\", is closed by this message. If it does not settle it, ask it again.)\n");
            mark(app, &db, id, "status", json!("closed"));
        }
    }
    unask(app, &db, ship.id, op);
    drop(db);
    let awaits = app.asked.lock().unwrap().contains(&key);
    if !awaits { app.unasked(ship.id, op).await; }
    agent::with_context(&notes, "Admiral", text)
}

/// The operation is over, or she was recalled: nobody waits for an answer any more, and nobody is woken.
pub async fn close(app: &App, op: i64, ship: Option<i64>) {
    let db = app.db.lock().await;
    for q in db.questions().unwrap_or_default().iter().filter(|q| q.op == op && ship.is_none_or(|s| s == q.ship)) {
        if db.close_question(q.id).unwrap_or(false) { mark(app, &db, q.id, "status", json!("closed")); }
        app.asked.lock().unwrap().remove(&(q.ship, op));
    }
}

/// Counts the time of the open questions. What is left is kept in the database, so that it goes on after a restart.
/// `unread`: the wake-ups an earlier run sent that she was not seen to read.
/// Those lost later with a process of hers come in through `App::lost`.
pub async fn watch(app: Arc<App>, mut unread: Vec<Question>) {
    let tick = Duration::from_millis(if test_wait().is_some() { 100 } else { 10_000 });
    loop {
        tokio::time::sleep(tick).await;
        // Those a process of hers took with it when it died.
        let lost: Vec<i64> = app.lost.lock().unwrap().iter_mut().filter(|l| *l.1).map(|l| { *l.1 = false; *l.0 }).collect();
        if !lost.is_empty() { unread.extend(app.db.lock().await.questions().unwrap_or_default().into_iter().filter(|q| q.sent && lost.contains(&q.id))); }
        // After a first tick: the daemon answers by then, which the hub of a ship she starts needs.
        if !unread.is_empty() {
            // Not while /resume hands the lines of a pause back: for a moment they are in neither place.
            let _resumed = app.resuming.lock().await;
            for q in std::mem::take(&mut unread) {
                if let Err(e) = again(&app, &q).await { eprintln!("question {}: {e}", q.id); }
            }
        }
        let open = app.db.lock().await.questions().unwrap_or_default();
        for q in open {
            if let Err(e) = count(&app, &q, tick.as_millis() as i64).await { eprintln!("question {}: {e}", q.id); }
        }
    }
}

async fn count(app: &Arc<App>, q: &Question, tick: i64) -> anyhow::Result<()> {
    let Some(left) = q.left.filter(|_| !q.sent) else { return Ok(()) };
    let Some(o) = app.db.lock().await.operation(q.op)? else { return Ok(()) };
    let runs = o.status != "done" && app.paused_at().is_none() && !app.held.lock().unwrap().contains(&q.op);
    let left = if runs { left - tick } else { left };
    if runs && left <= 0 { return wake(app, q, &o).await; }
    let db = app.db.lock().await;
    if runs { db.set_question_left(q.id, left)?; }
    // The card shows the time of day, or that the clock stands still: written again only when that changed.
    let due = if runs { now() + left } else { 0 };
    if (card(&db, q.id)["due"].as_i64().unwrap_or(0) - due).abs() > 60_000 { mark(app, &db, q.id, "due", json!(due)); }
    Ok(())
}

/// What she reads when the time is over.
fn overdue(id: i64, card: &Value) -> String {
    let t = |k: &str| card[k].as_str().unwrap_or("");
    format!("{HEAD}{id}, and the time to give one is over. The question: {}\nYou recommended: {}\n\
Decide it yourself now. First look again at his orders, at what this operation is for and at what has changed since you asked; if he has \
written to you about it meanwhile, his words stand and there is nothing to decide. If your recommendation still holds and is not dangerous, \
carry it out; if something else has become better, do that, on the same condition. If it has turned out to be dangerous, do not do it: ask \
again with must_answer. Then report to @Admiral: what you decided, why, and how to undo it. An answer of his that comes later overrides your decision.",
        t("question"), t("recommended"))
}

async fn wake(app: &Arc<App>, q: &Question, o: &Operation) -> anyhow::Result<()> {
    // The budget is spent: the operation awaits him anyway.
    if !app.allow_chatter(q.op).await {
        let db = app.db.lock().await;
        if card(&db, q.id)["due"] != 0 { mark(app, &db, q.id, "due", json!(0)); }
        return Ok(());
    }
    hand(app, q, o).await
}

/// Woken before a restart, or before her process died, and not seen to read it: she is woken again.
async fn again(app: &Arc<App>, q: &Question) -> anyhow::Result<()> {
    let key = (q.ship, q.op);
    let ours = |l: &str| woken(l) == Some(q.id);
    // A pause has kept it for /resume, or /resume has handed it over meanwhile.
    if app.holds(q.ship, q.op, ours)
        || app.inbox.lock().unwrap().get(&key).is_some_and(|v| v.iter().any(|(_, l)| ours(l)))
        || app.orders.lock().unwrap().get(&key).is_some_and(|v| v.iter().any(|l| ours(l)))
        || app.unread.lock().unwrap().get(&key).is_some_and(|v| v.iter().any(|w| w.0 == q.id)) { return Ok(()); }
    let Some(o) = app.db.lock().await.operation(q.op)?.filter(|o| o.status != "done") else { return Ok(()) };
    hand(app, q, &o).await
}

/// Sends her the wake-up.
async fn hand(app: &Arc<App>, q: &Question, o: &Operation) -> anyhow::Result<()> {
    let (ship, card) = {
        let db = app.db.lock().await;
        (db.ship(q.ship)?.ok_or_else(|| anyhow::anyhow!("no such ship"))?, card(&db, q.id))
    };
    let text = overdue(q.id, &card);
    let text = crate::context::for_delivery(app, &ship, o, true, FROM, &text).await? + &text;
    {
        let db = app.db.lock().await;
        // Answered or closed at this very moment.
        if !(if q.sent { db.questions()?.iter().any(|x| x.id == q.id) } else { db.send_question(q.id)? }) { return Ok(()); }
        mark(app, &db, q.id, "status", json!("decided"));
        unask(app, &db, q.ship, q.op);
    }
    if let Err(e) = agent::send(app.clone(), ship.clone(), q.op, FROM, &text).await {
        {
            let db = app.db.lock().await;
            // Answered meanwhile.
            if !db.keep_question(q.id)? { return Ok(()); }
            mark(app, &db, q.id, "status", json!("open"));
            mark(app, &db, q.id, "due", json!(0));
            mark(app, &db, q.id, "must_answer", json!("she could not be woken to decide it"));
            app.asked.lock().unwrap().insert((q.ship, q.op));
        }
        app.state(q.ship, q.op, "waiting", "question to the Admiral");
        app.post(q.op, "system", "text", &format!("⚠ @{} could not be woken to decide her question {} herself ({e}): it waits for you, @Admiral.", ship.name, q.id)).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_recommendation_lets_her_decide() {
        assert_eq!(must_answer(&json!({"recommended": "redo"}), false), None);
        assert_eq!(must_answer(&json!({"recommended": "redo", "must_answer": ""}), false), None);
        assert_eq!(must_answer(&json!({"recommended": "push", "must_answer": "it is public"}), false).as_deref(), Some("it is public"));
        for b in [json!({}), json!({"recommended": " "}), json!({"recommended": "x", "must_answer": true}),
                  json!({"recommended": "x", "must_answer": ["public"]}), json!({"recommended": "x", "must_answer": 1})] { assert!(must_answer(&b, false).is_some(), "{b}"); }
        assert!(must_answer(&json!({"recommended": "launch it"}), true).is_some(), "a plan awaits his go");
    }

    #[test]
    fn she_waits_between_15_and_30_minutes() {
        for (given, m) in [(json!(null), 20.0), (json!(1), 15.0), (json!(25), 25.0), (json!(600), 30.0), (json!(-5), 15.0), (json!("x"), 20.0)] {
            assert_eq!(minutes(&json!({"wait_minutes": given})), m, "{given}");
        }
    }

    #[test]
    fn an_answer_names_its_question() {
        assert_eq!(named("@Nagato redo [question 12]"), [12]);
        assert_eq!(named("both [question 3] [question 4]"), [3, 4]);
        for t in ["redo", "[question x]", "[question 5", "question 5"] { assert!(named(t).is_empty(), "{t}"); }
    }

    #[test]
    fn the_line_that_wakes_her_is_known_again() {
        let t = overdue(12, &json!({"question": "redo?", "recommended": "redo, the data must be right"}));
        assert!(t.contains("redo, the data must be right") && t.contains("@Admiral"));
        assert_eq!(woken(&format!("[Admiralty] {t}")), Some(12));
        assert_eq!(woken(&format!("[Admiralty] (For information, no order to you:\nnews)\n{t}")), Some(12));
        for l in [format!("[Admiral] {t}"), format!("[Nagato] {t}"), "[Admiralty] Still waiting".into()] { assert_eq!(woken(&l), None, "{l}"); }
        assert_eq!(bare(&format!("[Admiralty] (For information:\nnews)\n{t}")), Some(format!("[Admiralty] {t}")));
        // A wake-up quoted in the context is not the one she is woken for.
        let quoted = format!("[Admiralty] (For information:\n{HEAD}99, and so on)\n{t}");
        assert_eq!((woken(&quoted), bare(&quoted)), (Some(12), Some(format!("[Admiralty] {t}"))));
        assert_eq!(bare("[Admiral] redo"), None);
        assert_eq!(in_text(&format!("2 messages:\n1. [Admiralty] {t}\n2. [Admiralty] {HEAD}14, and")), [12, 14]);
    }
}
