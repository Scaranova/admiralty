//! Daemon side of the hub tools, permissions, worktrees and merges.

use std::collections::HashMap;
use crate::{agent, err, notify, App, R, S};
use axum::extract::{ConnectInfo, Path, State};
use axum::Json;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::process::Command;
use tokio::sync::oneshot;

fn i(v: &Value, k: &str) -> i64 { v[k].as_i64().unwrap_or(0) }
fn s<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }

async fn ship_by_name(app: &App, name: &str) -> Option<crate::db::Ship> {
    named(&app.db.lock().await.ships().ok()?, name).cloned()
}

fn named<'a>(ships: &'a [crate::db::Ship], name: &str) -> Option<&'a crate::db::Ship> {
    let n = name.trim().trim_start_matches('@').to_lowercase();
    ships.iter().find(|x| x.name.to_lowercase() == n)
}

/// The model and the effort of the assignee's next turn, read from an order (or a message) and its `effort` / `think`.
/// `from`: the author, as her message will name them. An order of the `board` without an effort asks for her own model, and
/// the ladder may start one lower than its effort says; a message takes its model at once.
fn want(app: &App, to: &crate::db::Ship, op: i64, from: &str, order: &Value, board: bool) {
    let (model, with) = if board { (Some(crate::ladder::model_for(app, to, op, order)), agent::Source::Board) }
        else { (crate::models::effort_of(order).map(|e| crate::models::for_effort(to, &e)), agent::Source::Message) };
    let think = crate::models::think_of(order);
    if model.is_none() && think.is_none() { return; }
    app.wanted.lock().unwrap().entry((to.id, op)).or_default().push(agent::Wanted { from: from.into(), model, think, with });
}

/// Why these orders cannot stand on the board: one waits for an order that is not there, and would wait for ever. It may
/// name an earlier one of the same call by the number that one gets (`first`: the number of the first).
fn astray(orders: &[Value], board: &[Value], first: i64) -> Option<String> {
    orders.iter().enumerate().find_map(|(n, b)| {
        let nth = if orders.len() == 1 { String::new() } else { format!(" of order {} of this call", n + 1) };
        // What is no list would not be stored: the order would go out at once.
        let given = match &b["after"] {
            Value::Null => return None,
            Value::Array(v) => v,
            v => return Some(format!("nothing was posted: `after`{nth} is {v}, not a list of order numbers such as [2]")),
        };
        let known = |v: &Value| v.as_i64().is_some_and(|id| (first..first + n as i64).contains(&id) || board.iter().any(|t| t["id"] == id));
        let stray = given.iter().find(|v| !known(v))?;
        let here = if n == 0 { String::new() } else { format!(" The orders of this call would now get the numbers {first} to {}, in this order, and one may wait for those before it.", first + orders.len() as i64 - 1) };
        Some(format!("nothing was posted: `after`{nth} names {stray}, which is no order of this operation's board (list_tasks shows them).{here}"))
    })
}

/// Why these orders cannot be posted: one is for a ship the fleet does not have, and nobody would ever take it up.
fn unmanned(orders: &[Value], ships: &[crate::db::Ship]) -> Option<String> {
    let wrong = orders.iter().map(|b| s(b, "assignee").trim()).find(|a| !a.is_empty() && named(ships, a).is_none())?;
    let all: Vec<&str> = ships.iter().map(|x| x.name.as_str()).collect();
    Some(format!("nothing was posted: no ship is called \"{wrong}\". The ships are {}.", all.join(", ")))
}

/// Orders on the board, all of them or none; each is handed to its assignee now, or once its prerequisites are done.
async fn post_all(app: &Arc<App>, me: &crate::db::Ship, op: i64, orders: &[Value]) -> Result<Result<Vec<i64>, String>, (axum::http::StatusCode, String)> {
    let after = |b: &Value| b["after"].as_array().into_iter().flatten().filter_map(|v| v.as_i64()).map(|v| v.to_string()).collect::<Vec<_>>().join(",");
    // The headline the board and the chat show; the ship receives the whole order.
    let summary = |b: &Value| headline(s(b, "summary"), s(b, "title"));
    // Under one lock: a prerequisite closed meanwhile either counts here, or finds the order waiting and releases it; and
    // no other operation takes a number in between.
    let posted = {
        let db = app.db.lock().await;
        if let Some(why) = unmanned(orders, &db.ships().map_err(err)?) { return Ok(Err(why)); }
        if let Some(why) = astray(orders, &db.tasks(op).map_err(err)?, db.next_order().map_err(err)?) { return Ok(Err(why)); }
        let mut ids = vec![];
        for b in orders {
            ids.push(db.add_task(op, s(b, "title"), &summary(b), s(b, "assignee"), &me.name, &after(b), crate::models::effort_of(b).as_deref().unwrap_or(""),
                crate::models::think_of(b).as_deref().unwrap_or("")).map_err(err)?);
        }
        let board = db.tasks(op).map_err(err)?;
        ids.into_iter().map(|id| (id, board.iter().any(|t| t["id"] == id && t["status"] == "waiting"))).collect::<Vec<_>>()
    };
    let mut failed = None;
    for (b, (id, waits)) in orders.iter().zip(&posted) {
        let assignee = s(b, "assignee");
        app.post_by(op, me.id, &format!("📋 Order {id}: {}{}{}", summary(b),
            if assignee.is_empty() { String::new() } else { format!(" → @{assignee}") },
            if *waits { format!(" (after {})", after(b)) } else { String::new() })).await;
        if *waits { continue; }
        if let Some(to) = ship_by_name(app, assignee).await {
            // Her own order reaches her by no message: she has it in hand.
            if to.id == me.id { started(app, op, &[*id]).await; }
            else if app.allow_chatter(op).await {
                want(app, &to, op, &me.name, b, true);
                // The others are on the board already: they are handed over all the same.
                if let Err(e) = crate::deliver(app.clone(), to, op, &me.name, &format!("Order {id} for you: {}", s(b, "title"))).await { failed = Some(err(e)); }
            }
        }
    }
    match failed { Some(e) => Err(e), None => Ok(Ok(posted.into_iter().map(|p| p.0).collect())) }
}

/// These orders are under way from now on; the board follows.
pub async fn started(app: &App, op: i64, ids: &[i64]) {
    let new = { let db = app.db.lock().await; ids.iter().filter(|id| db.start_task(op, **id, crate::now()).unwrap_or(false)).count() };
    if new > 0 { app.emit(json!({"kind": "tasks", "op": op})); }
}

/// Of her open orders, those this text hands to her: the three ways an order reaches a ship.
pub fn handed_over(text: &str, open: &[i64]) -> Vec<i64> {
    let named = |id: &i64| [" for you: ", " assigned to you (", " is now yours"].iter().any(|t| text.contains(&format!("Order {id}{t}")));
    open.iter().copied().filter(named).collect()
}

/// A short headline for an order: the one its author gave, else its first sentence, clipped.
pub fn headline(summary: &str, title: &str) -> String {
    const MAX: usize = 80;
    let base = if summary.trim().is_empty() {
        let t = title.trim();
        let end = t.find(|c| c == '\n' || c == ':').or_else(|| t.find(". ")).unwrap_or(t.len());
        t[..end].trim().to_string()
    } else { summary.trim().to_string() };
    if base.chars().count() <= MAX { base } else { format!("{}…", base.chars().take(MAX - 1).collect::<String>().trim_end()) }
}

pub fn under_way(t: &Value) -> bool { t["status"] == "open" && t["started"].as_i64().unwrap_or(0) > 0 }

/// Every ship of the fleet as fleet_status shows her in operation `op`; /status reads the same.
pub fn roster(app: &App, db: &crate::db::Db, op: i64, states: &HashMap<(i64, i64), (String, String)>) -> anyhow::Result<Vec<Value>> {
    let wt = app.worktrees.lock().unwrap().clone();
    let msgs = db.messages(op)?;
    Ok(db.ships()?.into_iter().map(|x| {
        let st = states.get(&(x.id, op));
        // Her last words here: read without waking her (no tokens spent on her side).
        let last = msgs.iter().rev().find(|m| m.kind == "text" && m.author == x.id.to_string())
            .map(|m| m.body.chars().take(300).collect::<String>());
        json!({"name": x.name, "class": x.class, "role": x.role, "in_operation": st.is_some(),
               "state": st.map(|v| &v.0), "doing": st.map(|v| &v.1).filter(|d| !d.is_empty()),
               "shells": app.shells_line(x.id, op), "trouble": crate::lookout::trouble(app, (x.id, op)),
               "minutes_in_turn": crate::supervision::turn_age(app, (x.id, op)).map(|d| d.as_secs() / 60),
               "minutes_without_sign": crate::lookout::silence(app, (x.id, op)).map(|d| d.as_secs() / 60), "last_message": last, "workdir": wt.get(&(x.id, op)),
               "model": app.models.lock().unwrap().get(&(x.id, op)), "think": app.thinks.lock().unwrap().get(&(x.id, op))})
    }).collect())
}

/// An order as list_tasks shows it: its headline, and the whole text only to the ship who still has it to do.
fn board_line(t: &Value, me: &str) -> Value {
    const NOTE: usize = 200;
    let done = t["status"] == "done";
    let mut v = json!({"id": t["id"], "order": headline(s(t, "summary"), s(t, "title")), "status": if under_way(t) { json!("under way") } else { t["status"].clone() }, "assignee": t["assignee"]});
    let note = s(t, "note");
    if !note.is_empty() { v["note"] = if note.chars().count() > NOTE { json!(note.chars().take(NOTE).collect::<String>() + "…") } else { json!(note) }; }
    if !done {
        for k in ["author", "after", "effort", "think"] { if !s(t, k).is_empty() { v[k] = t[k].clone(); } }
        if s(t, "assignee").trim_start_matches('@').eq_ignore_ascii_case(me) { v["text"] = t["title"].clone(); }
    }
    v
}

/// Remembers that the order's ship is done with it (the one who closed it, when it was nobody's).
async fn order_ended(app: &App, op: i64, id: i64, closed_by: Option<i64>) {
    let tasks = app.db.lock().await.tasks(op).unwrap_or_default();
    let assignee = tasks.iter().find(|t| t["id"] == id).map(|t| s(t, "assignee").to_string()).unwrap_or_default();
    let ship = ship_by_name(app, &assignee).await.map(|x| x.id).or(closed_by);
    if let Some(x) = ship {
        if closed_by != Some(x) { app.accepted.lock().unwrap().insert((op, id)); }
        app.order_ended.lock().unwrap().insert((x, op));
        app.given.lock().unwrap().remove(&(x, op));
    }
    crate::ladder::ended(app, ship, &tasks, op, id);
}

/// Gives an order to another ship. False: no open order with that number.
async fn reassign(app: &App, op: i64, id: i64, to: &crate::db::Ship) -> anyhow::Result<bool> {
    let (before, n) = { let db = app.db.lock().await; (db.tasks(op)?, db.reassign_task(op, id, &to.name)?) };
    if n == 0 { return Ok(false); }
    let had = before.iter().find(|t| t["id"] == id).map(|t| s(t, "assignee")).unwrap_or_default();
    if let Some(x) = ship_by_name(app, had).await.filter(|x| x.id != to.id) { crate::ladder::left(app, x.id, &before, op, id); }
    Ok(true)
}

/// Orders waiting on others are handed over once every prerequisite is done.
pub async fn release_waiting(app: &Arc<App>, op: i64) {
    let tasks = app.db.lock().await.tasks(op).unwrap_or_default();
    let done: Vec<String> = tasks.iter().filter(|t| t["status"] == "done").map(|t| t["id"].to_string()).collect();
    for t in tasks.iter().filter(|t| t["status"] == "waiting") {
        let ready = t["after"].as_str().unwrap_or("").split(',').filter(|x| !x.is_empty()).all(|x| done.iter().any(|d| d == x));
        if !ready { continue; }
        let id = t["id"].as_i64().unwrap_or(0);
        // Another call may have released it since the board was read.
        if !app.db.lock().await.release_task(op, id).unwrap_or(false) { continue; }
        let title = t["title"].as_str().unwrap_or("");
        let head = headline(t["summary"].as_str().unwrap_or(""), title);
        app.post(op, "system", "text", &format!("▶ Order {id} released: {head}")).await;
        if let Some(to) = ship_by_name(app, t["assignee"].as_str().unwrap_or("")).await {
            let from = t["author"].as_str().unwrap_or("Admiral").to_string();
            want(app, &to, op, &from, t, true);
            let _ = crate::deliver(app.clone(), to, op, &from, &format!("Order {id} assigned to you (its prerequisites are done): {title}")).await;
        }
    }
}

async fn is_direct_line(app: &App, op: i64) -> bool {
    app.db.lock().await.operation(op).ok().flatten().is_some_and(|o| o.kind == "dm")
}

fn find_op(db: &crate::db::Db, name: &str) -> Option<crate::db::Operation> {
    let n = name.trim().trim_start_matches('#').to_lowercase();
    db.operations().ok()?.into_iter().find(|o| o.name.to_lowercase() == n)
}

pub async fn hub(State(app): S, ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>, Path(tool): Path<String>, Json(b): Json<Value>) -> R {
    let (ship, op) = (i(&b, "ship"), i(&b, "op"));
    // The hub's key is in every ship's environment, and the body says what it likes: the caller is told by her process.
    if !crate::commands::own_seat(&app, peer, (ship, op)).await {
        let why = "this call names another ship or operation than the process it comes from, or comes from one that cannot be told apart. Nothing was done: use your own fleet tools.";
        return Ok(Json(json!({"error": why, "message": why})));
    }
    let me = app.db.lock().await.ship(ship).map_err(err)?.ok_or_else(|| err("unknown ship"))?;
    if app.db.lock().await.operation(op).map_err(err)?.is_none() { return Err(err("unknown operation")); }
    // Command tools belong to the ranks that command: the flagship (of the fleet or of this
    // operation) and the battleships. Escorts, destroyers and carriers report to them.
    const COMMAND: &[&str] = &["reassign_task", "broadcast", "set_brief", "recall_ship", "close_operation", "delete_operation",
        "move_operation", "rename_operation", "rename_folder", "reopen_operation", "create_operation"];
    if COMMAND.contains(&tool.as_str()) && !crate::elsewhere::ranks(&me)
        // On her own direct line every ship is the flagship: that alone opens no operation.
        && !app.db.lock().await.operation(op).ok().flatten().is_some_and(|o| o.flagship == ship && (o.kind != "dm" || tool != "create_operation")) {
        return Ok(Json(json!({"error": "a command tool: ask your flagship or a battleship to do it"})));
    }
    // A plan awaits the Admiral's answer: until he speaks, nobody is engaged.
    const ENGAGE: &[&str] = &["send_message", "post_task", "post_tasks", "broadcast", "reassign_task", "create_operation", "post_to_operation"];
    if ENGAGE.contains(&tool.as_str()) && app.held.lock().unwrap().contains(&op) {
        return Ok(Json(json!({"error": "locked: the Admiral asked for a plan only. Submit it with ask_admiral and end your turn."})));
    }
    let r = match tool.as_str() {
        "send_message" | "post_task" if is_direct_line(&app, op).await
            && (tool == "send_message" || !s(&b, "assignee").is_empty() && !s(&b, "assignee").eq_ignore_ascii_case(&me.name)) => {
            json!({"error": "this is a direct line with the Admiral: no other ship can join it. Other ships are involved by an operation: create_operation, for those who command; else tell the Admiral."})
        }
        "send_message" => {
            let to = ship_by_name(&app, s(&b, "to")).await.ok_or_else(|| err("no such ship in the fleet"))?;
            if to.id == ship { return Ok(Json(json!({"error": "you cannot message yourself"}))); }
            if !app.allow_chatter(op).await {
                return Ok(Json(json!({"error": "budget limit reached for this operation; report to the Admiral and wait for orders"})));
            }
            app.turn.lock().unwrap().entry((ship, op)).or_default().1.insert(to.name.clone());
            app.post(op, &ship.to_string(), "text", &format!("→ @{}: {}", to.name, s(&b, "text"))).await;
            // A report orders nothing: it must not leave its effort to the next order.
            if !s(&b, "text").starts_with("Report:") { want(&app, &to, op, &me.name, &b, false); }
            crate::deliver(app.clone(), to, op, &me.name, s(&b, "text")).await.map_err(err)?;
            json!({"ok": true})
        }
        "fleet_status" => {
            let db = app.db.lock().await;
            let states = app.states.lock().unwrap().clone();
            let roster = roster(&app, &db, op, &states).map_err(err)?;
            let runs: Vec<String> = crate::elsewhere::run_lines(&db, op).map_err(err)?.into_iter().map(|(_, l)| l).collect();
            let mut v = json!({"operation": db.operation(op).map_err(err)?, "fleet": roster, "admiral_plan_usage": app.usage_line()});
            if !runs.is_empty() { v["declared_runs"] = json!(runs); }
            v
        }
        "post_task" => match post_all(&app, &me, op, std::slice::from_ref(&b)).await? { Ok(ids) => json!({"id": ids[0]}), Err(why) => json!({"error": why}) },
        // Several orders in one call: one flagship turn instead of one per order.
        "post_tasks" => {
            match post_all(&app, &me, op, &b["tasks"].as_array().cloned().unwrap_or_default()).await? {
                Ok(ids) => json!({"ids": ids, "note": "Reports come back to you automatically: end your turn now."}),
                Err(why) => json!({"error": why}),
            }
        }
        "reassign_task" => {
            let to = ship_by_name(&app, s(&b, "assignee")).await.ok_or_else(|| err("no such ship"))?;
            if !reassign(&app, op, i(&b, "id"), &to).await.map_err(err)? { return Ok(Json(json!({"error": "no open order with that id"}))); }
            app.post_by(op, me.id, &format!("🔁 Order {} reassigned to @{} by @{}.", i(&b, "id"), to.name, me.name)).await;
            let task = app.db.lock().await.tasks(op).map_err(err)?.into_iter().find(|t| t["id"] == i(&b, "id")).unwrap_or_default();
            want(&app, &to, op, &me.name, &task, true);
            crate::deliver(app.clone(), to, op, &me.name, &format!("Order {} is now yours (reassigned): {}", i(&b, "id"), s(&task, "title"))).await.map_err(err)?;
            json!({"ok": true})
        }
        "broadcast" => {
            let role = s(&b, "role").to_lowercase();
            let ids = app.db.lock().await.session_ships(op).map_err(err)?;
            let ships: Vec<_> = app.db.lock().await.ships().map_err(err)?.into_iter()
                .filter(|x| ids.contains(&x.id) && x.id != ship && (role.is_empty() || role == "all" || x.role.starts_with(&role))).collect();
            if ships.is_empty() { return Ok(Json(json!({"error": "no ship of that kind in this operation"}))); }
            let names: Vec<String> = ships.iter().map(|x| format!("@{}", x.name)).collect();
            app.post(op, &ship.to_string(), "text", &format!("📣 {}: {}", names.join(" "), s(&b, "text"))).await;
            for x in ships { if app.allow_chatter(op).await { crate::deliver(app.clone(), x, op, &me.name, s(&b, "text")).await.map_err(err)?; } }
            json!({"ok": true, "to": names})
        }
        "set_brief" => {
            app.db.lock().await.set_brief(op, s(&b, "text")).map_err(err)?;
            app.post(op, "system", "text", &format!("📌 Brief updated by @{}.", me.name)).await;
            app.emit(json!({"kind": "brief", "op": op}));
            json!({"ok": true})
        }
        "night_watch_plan" => crate::night_watch::tool(&app, &me, op, &b).await.map_err(err)?,
        "list_tasks" => {
            let tasks = app.db.lock().await.tasks(op).map_err(err)?;
            match b["id"].as_i64() {
                Some(id) => tasks.into_iter().find(|t| t["id"] == id).ok_or_else(|| err("no order with that id here"))?,
                None => json!(tasks.iter().map(|t| board_line(t, &me.name)).collect::<Vec<_>>()),
            }
        }
        "complete_task" => {
            let n = app.db.lock().await.complete_task(op, i(&b, "id"), s(&b, "note")).map_err(err)?;
            if n > 0 {
                {
                    let db = app.db.lock().await;
                    let id = i(&b, "id");
                    let hers = db.tasks(op).unwrap_or_default().iter().any(|t| t["id"] == id && t["author"] != me.name.as_str()
                        && crate::night_watch::is_named(s(t, "assignee"), &me.name));
                    if hers { let _ = db.set_self_closed(op, id, true); }
                }
                app.progress(op);
                order_ended(&app, op, i(&b, "id"), Some(me.id)).await;
                app.post_by(op, me.id, &format!("✅ Order {} done by @{}. {}", i(&b, "id"), me.name, s(&b, "note"))).await;
                release_waiting(&app, op).await;
            }
            json!({"ok": n > 0})
        }
        "declare_run" => crate::elsewhere::declare(&app, &me, op, &b).await.map_err(err)?,
        "end_run" => crate::elsewhere::end(&app, &me, op, &b).await.map_err(err)?,
        "escalate" if crate::switches::on(crate::switches::LADDER) => {
            if !app.allow_chatter(op).await { return Ok(Json(json!({"error": "budget limit reached for this operation; report to the Admiral and wait for orders"}))); }
            match crate::ladder::climb(&app, &me, op, "escalate", s(&b, "reason")).await.map_err(err)? {
                Some(c) => {
                    // Her last words of this turn are no report to the author: the order goes on. Any other ship who set off this
                    // turn still gets her answer.
                    app.turn.lock().unwrap().entry((ship, op)).or_default().2.insert(c.order, c.author.clone());
                    // Asked for with the message, so that a lighter one handed over with it does not go before it.
                    app.wanted.lock().unwrap().entry((ship, op)).or_default()
                        .push(agent::Wanted { from: c.author.clone(), model: Some(c.to.clone()), think: None, with: agent::Source::Climb(c.order) });
                    // From the order's author: it waits for the end of this turn, and the report goes to her.
                    crate::deliver(app.clone(), me.clone(), op, &c.author, &c.goes_on()).await.map_err(err)?;
                    json!({"ok": true, "note": format!("Order {} goes on, on {}, once your turn ends: end it now.", c.order, c.to)})
                }
                None => json!({"ok": false, "note": "nothing changed: no open order of yours can go higher than this. If you have just climbed, end your turn; otherwise tell the order's author what blocks you."}),
            }
        }
        "lock_file" => {
            let mut l = app.locks.lock().await;
            let path = s(&b, "path").to_string();
            match l.get(&path) {
                Some((holder, _)) if *holder != me.name => json!({"ok": false, "held_by": holder}),
                _ => { l.insert(path, (me.name.clone(), op)); json!({"ok": true}) }
            }
        }
        "unlock_file" => {
            let mut l = app.locks.lock().await;
            if l.get(s(&b, "path")).is_some_and(|h| h.0 == me.name) { l.remove(s(&b, "path")); }
            json!({"ok": true})
        }
        "remember" => crate::knowledge::remember(&app, &me, op, &b).await.map_err(err)?,
        "recall" => crate::knowledge::recall(&app, me.id, op, s(&b, "query")).await.map_err(err)?,
        "forget_fact" => crate::knowledge::forget(&app, me.id, op, i(&b, "id")).await.map_err(err)?,
        "prove_fix" => {
            // It runs a shell command: the same rule as Bash.
            let Json(ok) = approve(app.clone(), me.clone(), op, json!({"tool_name": "Bash", "input": {"command": s(&b, "test")}})).await?;
            if ok["allow"] != true { return Ok(Json(json!({"error": format!("permission to run the test was refused. {}", s(&ok, "message"))}))); }
            crate::proof::prove(app.clone(), me.clone(), op, &b).await.map_err(err)?
        }
        "send_file" => {
            let mut paths: Vec<String> = b["paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).collect();
            if !s(&b, "path").is_empty() { paths.insert(0, s(&b, "path").to_string()); }
            let r = crate::files::send(&app, &me, op, &paths, s(&b, "note")).await.map_err(err)?;
            if b["pin"].as_bool() == Some(true) { if let Some(id) = r["message"].as_i64() { pin(&app, op, id, &me).await; } }
            r
        }
        "pin_message" => {
            // Her latest message unless she names one; a message of this operation only.
            let id = match b["message"].as_i64() { Some(id) => Some(id), None => app.db.lock().await.last_of(op, &me.id.to_string()).map_err(err)? };
            let id = id.ok_or_else(|| err("you have no message here to pin"))?;
            if !pin(&app, op, id, &me).await { return Err(err("no such message in this operation")); }
            json!({"ok": true, "pinned": id})
        }
        "unpin_message" => {
            if !app.db.lock().await.unpin(op, i(&b, "message")).map_err(err)? { return Err(err("that message is not pinned")); }
            app.emit(json!({"kind": "pins", "op": op}));
            json!({"ok": true})
        }
        "list_pins" => {
            let ships = app.db.lock().await.ships().map_err(err)?;
            let who = |a: &str| ships.iter().find(|x| x.id.to_string() == a).map(|x| x.name.clone()).unwrap_or_else(|| a.to_string());
            json!(app.db.lock().await.pins(op).map_err(err)?.into_iter().map(|(m, by, _)| {
                let body = if m.kind == "file" { serde_json::from_str::<Value>(&m.body).ok()
                    .map(|v| format!("[files {}] {}", crate::files::stored_files(&v).iter().map(|f| s(f, "name")).collect::<Vec<_>>().join(", "), s(&v, "note"))).unwrap_or_default() } else { m.body.clone() };
                json!({"message": m.id, "author": who(&m.author), "pinned_by": who(&by), "text": body.chars().take(400).collect::<String>()})
            }).collect::<Vec<_>>())
        }
        "ask_admiral" => crate::decisions::ask(&app, &me, op, &b).await.map_err(err)?,
        "set_effort" => {
            let t = crate::models::think_of(&json!({"think": s(&b, "think")})).ok_or_else(|| err("think: low, medium, high, xhigh or max"))?;
            // Another ship's effort is a command: the flagship's or a battleship's.
            let who = if s(&b, "name").is_empty() || s(&b, "name").eq_ignore_ascii_case(&me.name) { me.clone() } else {
                if !app.db.lock().await.operation(op).ok().flatten().is_some_and(|o| crate::elsewhere::commands(&me, &o)) {
                    return Ok(Json(json!({"error": "only the flagship and the battleships set another ship's effort"})));
                }
                ship_by_name(&app, s(&b, "name")).await.ok_or_else(|| err("no such ship"))?
            };
            app.set_efforts.lock().unwrap().insert((who.id, op), (t.clone(), true));
            // The log's word on this turn is of before: the next message she reads says it anew.
            if let Some(r) = app.ran.lock().unwrap().get_mut(&(who.id, op)) { r.1 = None; }
            app.emit(json!({"kind": "levels", "op": op}));
            if who.id != me.id { app.post_by(op, me.id, &format!("🎚 @{} sets @{}'s effort to {t}.", me.name, who.name)).await; }
            json!({"ok": true, "note": format!("{} thinks at {t} from {} next turn", who.name, if who.id == me.id { "your" } else { "her" }),
                   "admiral_plan_usage": app.usage_line()})
        }
        "checkpoint" => return crate::review::checkpoint(app, me, op, s(&b, "summary")).await,
        "request_review" => return crate::review::request_review(app, me, op, s(&b, "summary"), s(&b, "tests")).await,
        "create_operation" => {
            let folders = folders(&app.db.lock().await.operations().map_err(err)?);
            let asked = s(&b, "folder").trim();
            // Which one fits is hers to judge, not to be guessed here.
            if asked.is_empty() && !folders.is_empty() {
                let list = folders.iter().map(|(f, active)| format!("\"{f}\" ({active} active)")).collect::<Vec<_>>().join(", ");
                return Ok(Json(json!({"error": format!("nothing was opened: give `folder`. Do not ask the Admiral, choose the one that fits best; one for running work fits every new operation, one for finished or paused work none. Only if the Admiral wants it in no folder, give \"none\". The folders are {list}.")})));
            }
            // The one that exists, however she wrote it.
            let folder = folders.into_iter().map(|f| f.0).find(|f| f.to_lowercase() == asked.to_lowercase()).unwrap_or_else(|| if asked.eq_ignore_ascii_case("none") { String::new() } else { asked.to_string() });
            let dir = match opens_on(&app, op, s(&b, "workdir")).await.map_err(err)? {
                (None, asked) => return Ok(Json(json!({"error": format!("nothing was opened: there is no directory {asked}")}))),
                (Some((dir, true)), _) => dir,
                // Its files would be the new operation's own, worked on without asking: the Admiral allows that, or the flagship after a second look.
                (Some((dir, false)), _) => {
                    let request = json!({"tool_name": "create_operation", "input": {"workdir": dir, "name": b["name"], "flagship": b["flagship"], "order": b["order"]}});
                    let why = "it opens an operation on a directory outside this one's";
                    if me.role == "flagship" {
                        let Json(answer) = self_review(app.clone(), me.clone(), op, request, why).await?;
                        if answer["allow"] != true { return Ok(Json(json!({"error": s(&answer, "message")}))); }
                    } else {
                        let Json(answer) = put_to(app.clone(), me.clone(), op, request, Some(why.into()), None).await?;
                        if answer["allow"] != true { return Ok(Json(json!({"error": format!("nothing was opened, the Admiral did not allow an operation on {dir}. {}", s(&answer, "message"))}))); }
                    }
                    dir
                }
            };
            let id = crate::open_operation(app.clone(), s(&b, "order"), Some(dir), None,
                b["name"].as_str().map(String::from), b["flagship"].as_str().map(String::from), &me.name).await.map_err(err)?;
            if !folder.is_empty() { app.db.lock().await.set_folder(id, &folder).map_err(err)?; app.emit(json!({"kind": "operations"})); }
            let name = app.db.lock().await.operation(id).map_err(err)?.map(|o| o.name).unwrap_or_default();
            app.post(op, "system", "text", &format!("🚩 {} opened #{name}{}.", me.name,
                if folder.is_empty() { String::new() } else { format!(" in 📁 {folder}") })).await;
            json!({"id": id, "name": name, "note": "The operation's channel name may be refined in a few seconds."})
        }
        "list_operations" => {
            let (ops, runs) = {
                let db = app.db.lock().await;
                (db.operations().map_err(err)?, crate::elsewhere::run_lines(&db, op).map_err(err)?)
            };
            let troubles = crate::supervision::troubles(&app);
            let names: HashMap<i64, String> = app.db.lock().await.ships().map_err(err)?.into_iter().map(|x| (x.id, x.name)).collect();
            let folders: Vec<String> = folders(&ops).into_iter().map(|f| f.0).collect();
            json!({"folders": folders, "operations": ops.into_iter()
                .map(|o| {
                    let mut v = json!({"name": o.name, "kind": o.kind, "status": o.status, "folder": o.folder});
                    let here: Vec<&String> = runs.iter().filter(|r| r.0 == o.id).map(|r| &r.1).collect();
                    if !here.is_empty() { v["declared_runs"] = json!(here); }
                    let stuck: Vec<String> = troubles.iter().filter(|(k, _)| k.1 == o.id).map(|(k, t)| format!("@{}: {t}", names.get(&k.0).map_or("?", String::as_str))).collect();
                    if !stuck.is_empty() { v["trouble"] = json!(stuck); }
                    v
                }).collect::<Vec<_>>()})
        }
        "move_operation" | "rename_operation" | "reopen_operation" => {
            let o = find_op(&*app.db.lock().await, s(&b, "name")).filter(|o| o.kind == "op").ok_or_else(|| err("no such operation"))?;
            let line = match tool.as_str() {
                "move_operation" => {
                    let f = s(&b, "folder").trim();
                    app.db.lock().await.set_folder(o.id, f).map_err(err)?;
                    if f.is_empty() { format!("📁 @{} took #{} out of its folder.", me.name, o.name) }
                    else { format!("📁 @{} stored #{} in {f}.", me.name, o.name) }
                }
                "rename_operation" => {
                    let n: String = s(&b, "new_name").trim().to_lowercase().chars()
                        .map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
                    let n = n.trim_matches('-').to_string();
                    if n.is_empty() { return Err(err("empty name")); }
                    if find_op(&*app.db.lock().await, &n).is_some() { return Err(err("that name is taken")); }
                    app.db.lock().await.rename_operation(o.id, &n).map_err(err)?;
                    format!("✏️ @{} renamed #{} to #{n}.", me.name, o.name)
                }
                _ => {
                    app.db.lock().await.set_operation_status(o.id, "active").map_err(err)?;
                    format!("↩ @{} reopened #{}.", me.name, o.name)
                }
            };
            app.emit(json!({"kind": "operations"}));
            app.post(op, "system", "text", &line).await;
            json!({"ok": true})
        }
        "rename_folder" => {
            let (from, to) = (s(&b, "name").trim(), s(&b, "new_name").trim());
            let n = app.db.lock().await.rename_folder(from, to).map_err(err)?;
            if n == 0 { return Err(err("no operation is in that folder")); }
            app.emit(json!({"kind": "operations"}));
            app.post(op, "system", "text", &if to.is_empty() { format!("📁 @{} dissolved the folder {from}.", me.name) }
                else { format!("📁 @{} renamed the folder {from} to {to}.", me.name) }).await;
            json!({"ok": true, "moved": n})
        }
        "read_operation" => {
            let db = app.db.lock().await;
            let o = find_op(&db, s(&b, "name")).ok_or_else(|| err("no such operation"))?;
            if o.kind == "dm" && o.flagship != ship { return Err(err("direct lines are private")); }
            let ships = db.ships().map_err(err)?;
            let last = b["last"].as_u64().unwrap_or(20).min(60) as usize;
            let msgs = db.messages(o.id).map_err(err)?;
            let texts: Vec<_> = msgs.iter().filter(|m| m.kind == "text").collect();
            let tail: Vec<String> = texts[texts.len().saturating_sub(last)..].iter().map(|m| {
                let who = ships.iter().find(|x| x.id.to_string() == m.author).map(|x| x.name.clone())
                    .unwrap_or_else(|| m.author.clone());
                format!("[{who}] {}", m.body.chars().take(600).collect::<String>())
            }).collect();
            json!({"operation": o.name, "status": o.status, "messages": tail})
        }
        "post_to_operation" => {
            let o = find_op(&*app.db.lock().await, s(&b, "name")).ok_or_else(|| err("no such operation"))?;
            if o.kind == "dm" { return Err(err("direct lines are private")); }
            if !app.allow_chatter(o.id).await { return Ok(Json(json!({"error": "budget limit reached there"}))); }
            crate::order_from(app.clone(), o.id, s(&b, "text").to_string(), &me.name).await?;
            json!({"ok": true})
        }
        "close_operation" => {
            let target = if s(&b, "name").is_empty() { op } else {
                find_op(&*app.db.lock().await, s(&b, "name")).filter(|o| o.kind == "op").ok_or_else(|| err("no such operation"))?.id
            };
            app.db.lock().await.set_operation_status(target, "done").map_err(err)?;
            crate::decisions::close(&app, target, None).await;
            let may_notify = app.post(target, "system", "text", &format!("🏁 Mission accomplished — @{}: {}", me.name, s(&b, "summary"))).await;
            app.emit(json!({"kind": "operations"}));
            if may_notify { notify("Mission accomplished", s(&b, "summary")); }
            json!({"ok": true})
        }
        "delete_operation" => {
            let o = find_op(&*app.db.lock().await, s(&b, "name")).filter(|o| o.kind == "op").ok_or_else(|| err("no such operation"))?;
            if o.id == op { return Ok(Json(json!({"error": "you cannot delete the operation you are in"}))); }
            crate::remove_operation(&app, o.id).await.map_err(err)?;
            app.post(op, "system", "text", &format!("🗑 @{} deleted #{}.", me.name, o.name)).await;
            json!({"ok": true})
        }
        "recall_ship" => {
            let target = ship_by_name(&app, s(&b, "name")).await.ok_or_else(|| err("no such ship"))?;
            return crate::recall_ship(app.clone(), op, target.id, &me.name).await;
        }
        "approve" => return approve(app, me, op, b).await,
        "answer_permission" => return answer_permission(app, me, b).await,
        _ => return Err(err("unknown tool")),
    };
    // The plan is being carried out, somebody is engaged: its questions wait for him no longer than others.
    // Not a message: she may only be asking a scout while she revises the plan.
    if ENGAGE.contains(&tool.as_str()) && tool != "send_message" && r.get("error").is_none() && r["ids"].as_array().is_none_or(|v| !v.is_empty()) {
        app.db.lock().await.go_given(op).map_err(err)?;
    }
    Ok(Json(r))
}

/// The folders in use, by name, with the number of active operations in each.
fn folders(ops: &[crate::db::Operation]) -> Vec<(String, usize)> {
    let mut names: Vec<&str> = ops.iter().map(|o| o.folder.as_str()).filter(|f| !f.is_empty()).collect();
    names.sort_by_key(|f| f.to_lowercase()); names.dedup();
    names.into_iter().map(|f| (f.to_string(), ops.iter().filter(|o| o.folder == f && o.status == "active").count())).collect()
}

/// The directory a new operation asked for in `op` gets, real path, and whether it belongs to `op` already (not what git or Claude
/// Code obeys in it: as a root of its own it would no longer be asked for); None: it does not exist. Without one, `op`'s own.
async fn opens_on(app: &App, op: i64, asked: &str) -> anyhow::Result<(Option<(String, bool)>, String)> {
    let here = app.db.lock().await.operation(op)?.ok_or_else(|| anyhow::anyhow!("no operation"))?.workdir;
    let asked = asked.trim();
    if asked.is_empty() { return Ok((Some((here.clone(), true)), here)); }
    let full = match asked.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{}{rest}", std::env::var("HOME").unwrap_or_default()),
        // The daemon's own directory means nothing to her.
        _ => std::path::Path::new(&here).join(asked).to_string_lossy().into_owned(),
    };
    let Some(real) = std::path::Path::new(&full).canonicalize().ok().filter(|p| p.is_dir()) else { return Ok((None, full)) };
    let own = [Some(here.clone()), worktrees_dir(&here).await].into_iter().flatten()
        .any(|d| std::path::Path::new(&d).canonicalize().is_ok_and(|d| crate::risk::plainly_in(&d, &real)));
    Ok((Some((real.to_string_lossy().into_owned(), own)), full))
}

/// Pin a message and say so in the channel.
async fn pin(app: &Arc<App>, op: i64, msg: i64, me: &crate::db::Ship) -> bool {
    if !app.db.lock().await.pin(op, msg, &me.id.to_string(), crate::now()).unwrap_or(false) { return false; }
    app.post_by(op, me.id, &format!("📌 @{} pinned a message.", me.name)).await;
    app.emit(json!({"kind": "pins", "op": op}));
    true
}

/// The Admiral pins or unpins from the page.
pub async fn admiral_pin(State(app): S, Path((op, msg)): Path<(i64, i64)>, Json(b): Json<Value>) -> R {
    let on = b["pinned"].as_bool().unwrap_or(true);
    let ok = if on { app.db.lock().await.pin(op, msg, "admiral", crate::now()).map_err(err)? }
             else { app.db.lock().await.unpin(op, msg).map_err(err)? };
    if !ok { return Err(err("no such message here")); }
    if on { app.post(op, "system", "text", "📌 The Admiral pinned a message.").await; }
    app.emit(json!({"kind": "pins", "op": op}));
    Ok(Json(json!({"ok": true})))
}

/// The pinned messages of an operation, for the page's pin panel.
pub async fn pins(State(app): S, Path(op): Path<i64>) -> R {
    Ok(Json(json!(app.db.lock().await.pins(op).map_err(err)?.into_iter()
        .map(|(m, by, at)| json!({"message": m, "by": by, "at": at})).collect::<Vec<_>>())))
}

/// The Admiral's hand on the order board: reassign an order, or mark it done.
pub async fn admiral_task(State(app): S, Path((op, id)): Path<(i64, i64)>, Json(b): Json<Value>) -> R {
    if let Some(name) = b["assignee"].as_str() {
        let to = ship_by_name(&app, name).await.ok_or_else(|| err("no such ship"))?;
        if !reassign(&app, op, id, &to).await.map_err(err)? { return Err(err("no open order with that number")); }
        let task = app.db.lock().await.tasks(op).map_err(err)?.into_iter().find(|t| t["id"] == id).unwrap_or_default();
        app.post(op, "system", "text", &format!("🔁 Order {id} reassigned to @{} by the Admiral.", to.name)).await;
        if task["status"] == "open" {
            want(&app, &to, op, "Admiral", &task, true);
            crate::deliver(app.clone(), to, op, "Admiral", &format!("Order {id} is now yours: {}", task["title"].as_str().unwrap_or(""))).await.map_err(err)?;
        }
    } else if b["done"] == true {
        if app.db.lock().await.complete_task(op, id, "closed by the Admiral").map_err(err)? > 0 {
            app.progress(op);
            order_ended(&app, op, id, None).await;
            app.post(op, "system", "text", &format!("✅ Order {id} closed by the Admiral.")).await;
            release_waiting(&app, op).await;
        }
    }
    app.emit(json!({"kind": "tasks", "op": op}));
    Ok(Json(json!({"ok": true})))
}

/// Who answers a ship's permission requests in an operation: the escort leader for the escorts and
/// destroyers when she is engaged there, otherwise the operation's flagship, otherwise Nagato.
async fn supervisor(app: &App, me: &crate::db::Ship, o: &crate::db::Operation) -> Option<crate::db::Ship> {
    let (ships, engaged) = {
        let db = app.db.lock().await;
        (db.ships().ok()?, db.session_ships(o.id).unwrap_or_default())
    };
    let lead = || ships.iter().find(|x| x.role == "escort-lead" && engaged.contains(&x.id));
    let pick = if matches!(me.role.as_str(), "escort" | "destroyer") { lead() } else { None }
        .or_else(|| ships.iter().find(|x| x.id == o.flagship))
        .filter(|x| x.id != me.id)
        .or_else(|| ships.iter().find(|x| x.role == "flagship"))
        .filter(|x| x.id != me.id);
    pick.cloned()
}

/// How a permission request handed to a supervisor begins. She answers it with answer_permission, which
/// returns to the asking ship as her tool result: her closing words are not sent back as a report as well.
pub const PERMISSION_HEAD: &str = "Permission request ";
/// And how it ends: both ends are checked, so an order that merely quotes one is not taken for a request.
pub const PERMISSION_TAIL: &str = "Ask the Admiral (ask_admiral) only if you really cannot judge.";

/// What a request shows of its input, in characters; of a longer one, the first and the last half of that.
const SHOWN: usize = 20_000;

/// The input whole, or both its ends and how much is missing between them: a command must not be granted for its
/// beginning alone.
fn both_ends(input: &str) -> String {
    let n = input.chars().count();
    if n <= SHOWN { return input.into(); }
    let at = |k: usize| input.char_indices().nth(k).map_or(input.len(), |(i, _)| i);
    format!("{}\n[{} CHARACTERS NOT SHOWN HERE. Unless what you see settles it, refuse and have her write it to a file you can read, or send it in parts.]\n{}",
        &input[..at(SHOWN / 2)], n - SHOWN, &input[at(n - SHOWN / 2)..])
}

/// What a supervisor adds to a grant, as the asking ship receives it (a refusal carries its reason itself).
pub fn grant_note(id: i64, allow: bool, reason: &str) -> Option<String> {
    let r = reason.trim();
    (allow && !r.is_empty()).then(|| format!("Report: with the grant of your permission request {id}: {r}"))
}

/// Where an operation keeps what does not belong in its repository. Its ships write there without asking, so Admiralty alone
/// says where it is: next to its database, never a folder a ship names, nor a link put in its place.
pub fn output_folder(app: &App, op: i64) -> Option<String> { folder_of(&app.files.with_file_name("output"), op) }

fn folder_of(root: &std::path::Path, op: i64) -> Option<String> {
    let dir = root.join(format!("op{op}"));
    // The last two only: above them stands what the Admiral chose. Looked at first: create_dir_all goes through a link.
    if root.is_symlink() || dir.is_symlink() { return None; }
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.to_string_lossy().into_owned())
}

/// Why a shell command may not count `out` as the ship's own folder, though it writes nowhere else: the text of a command does
/// not show where a link leads.
fn barred(command: &str, out: &str) -> Option<String> {
    if links(command) { return Some("it writes to the output folder and may put a link there. Making a link is always asked for; to copy or unpack, do it in a command of its own".into()); }
    leads_out(out).map(|w| format!("it writes to the output folder, and {w}; until that is gone, every shell write there is asked for"))
}

/// A link made in this command, or copied or unpacked with more to follow, could lead a later write of the same command
/// out of the output folder.
fn links(command: &str) -> bool {
    let named = |c: char| c.is_alphanumeric() || c == '_';
    let calls = command.match_indices('(').any(|(i, _)| command[..i].rsplit(|c| !named(c)).next().unwrap_or("").to_lowercase().contains("link"));
    if calls || command.contains("symlink") || command.split(|c| !named(c)).any(|w| w == "ln") { return true; }
    let parts: Vec<&str> = command.split([';', '&', '|', '\n']).collect();
    parts.iter().enumerate().any(|(i, part)| {
        let words: Vec<&str> = part.split(|c: char| c.is_whitespace() || "'\"`()".contains(c)).filter(|w| !w.is_empty()).map(|w| w.rsplit('/').next().unwrap_or(w)).collect();
        let copies = words.iter().position(|w| *w == "cp").is_some_and(|at| words[at..].iter().any(|w| match w.strip_prefix("--") {
            Some(long) => ["l", "s", "a", "r", "no-d", "p"].iter().any(|x| long.starts_with(x)),
            None => w.starts_with('-') && w.contains(['s', 'l', 'a', 'd', 'P', 'R', 'r']),
        }));
        let unpacks = words.iter().any(|w| ["tar", "bsdtar", "tarfile", "unzip", "7z", "cpio", "rsync", "clone"].contains(w) || ["extractall", "unpack_archive", "copytree"].iter().any(|x| w.ends_with(x)));
        words.first() == Some(&"link") || (copies || unpacks) && parts[i + 1..].iter().any(|p| !p.trim().is_empty())
    })
}

/// What below `dir` could lead a write out of it: a link, or a file with a second name that may stand elsewhere. Or there is
/// too much in it to look. A link to a file only root may write (the python of a virtual environment) leads nowhere.
fn leads_out(dir: &str) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let unread = |p: &std::path::Path| Some(format!("{} cannot be read", p.display()));
    let Ok(top) = std::path::Path::new(dir).canonicalize() else { return unread(std::path::Path::new(dir)) };
    let harmless = |p: &std::path::Path| p.starts_with(&top) || p.metadata().is_ok_and(|m| m.is_file() && m.uid() == 0 && m.mode() & 0o022 == 0);
    let (mut folders, mut seen) = (vec![top.clone()], 0);
    // Files with several names, and the names found here: cargo links its own files to each other.
    let mut names: std::collections::HashMap<(u64, u64), (u64, u64, std::path::PathBuf)> = Default::default();
    while let Some(f) = folders.pop() {
        let Ok(list) = std::fs::read_dir(&f) else { return unread(&f) };
        for e in list.flatten() {
            seen += 1;
            if seen > 20_000 { return Some("it holds more than 20,000 files, too many to look through for links".into()); }
            let Ok(m) = e.metadata() else { return unread(&e.path()) };
            if m.is_symlink() && !e.path().canonicalize().is_ok_and(|p| harmless(&p)) { return Some(format!("{} is a link that leads out of it", e.path().display())); }
            if m.is_dir() { folders.push(e.path()); }
            else if m.nlink() > 1 { names.entry((m.dev(), m.ino())).or_insert((0, m.nlink(), e.path())).0 += 1; }
        }
    }
    names.into_values().find(|(here, all, _)| here < all)
        .map(|(_, _, p)| format!("{} is a hard link, the same file as one that stands elsewhere (git clone --no-hardlinks makes none)", p.display()))
}

/// A file tool at work in the fleet's worktrees or an operation's output folder (`dir`): reading, and editing for a ship who accepts edits. Links are
/// followed. What git or Claude Code would run or obey (.git, .claude, .mcp.json…) is still asked for.
pub fn file_in(mode: &str, tool: &str, input: &Value, dir: &str) -> bool {
    let edits = ["Edit", "Write", "NotebookEdit"].contains(&tool);
    if tool != "Read" && !(edits && mode == "acceptEdits") { return false; }
    let path = std::path::Path::new(s(input, if tool == "NotebookEdit" { "notebook_path" } else { "file_path" }));
    let (Some(real), Ok(dir)) = (crate::risk::real(path), std::path::Path::new(dir).canonicalize()) else { return false };
    let Ok(inside) = real.strip_prefix(&dir) else { return false };
    !inside.components().any(|c| {
        let c = c.as_os_str().to_string_lossy();
        c.starts_with('.') && !(c == ".gitignore" || c == ".github")
    })
}

/// Why the risk rule wants this call asked for; None when it has nothing against it. A tool that runs a command is judged by
/// it, one that takes a path by that.
async fn risk_of(app: &App, me: &crate::db::Ship, o: &crate::db::Operation, tool: &str, input: &Value) -> Option<String> {
    let mut dirs: Vec<String> = [Some(o.workdir.clone()), worktrees_dir(&o.workdir).await].into_iter().flatten().collect();
    let cwd = app.worktrees.lock().unwrap().get(&(me.id, o.id)).cloned().unwrap_or_else(|| o.workdir.clone());
    let out = output_folder(app, o.id);
    let Some(command) = input["command"].as_str() else {
        dirs.extend(out);
        let edits = !["Read", "Grep", "Glob"].contains(&tool);
        // Which files a search opens may stand in its pattern instead.
        let picks = input[if tool == "Glob" { "pattern" } else { "glob" }].as_str();
        if let Some(why) = picks.and_then(crate::risk::glob_risk) { return Some(why); }
        return ["file_path", "notebook_path", "path"].iter().filter_map(|k| input[*k].as_str()).find_map(|p| crate::risk::file_risk(p, edits, &dirs, &cwd));
    };
    let asks = crate::risk::risk(command, &dirs, &cwd);
    if let (Some(_), Some(out)) = (&asks, out) {
        dirs.push(out.clone());
        // Looked through only when the folder is what matters.
        if crate::risk::risk(command, &dirs, &cwd).is_none() {
            let c = command.to_string();
            return tokio::task::spawn_blocking(move || barred(&c, &out)).await.unwrap_or(asks);
        }
    }
    asks
}

/// A permission request. The shell commands risk.rs has nothing against are granted at once, and so is what else the
/// flagship asks for, or a ship with an "always" for that tool. What the rule does object to is asked for each time, whoever
/// she is: the flagship reviews her own (see `self_review`); on another ship's direct line the Admiral decides; elsewhere
/// the ship's supervisor answers with answer_permission, and the Admiral is only called in when she has
/// not answered within ten minutes; she can still answer then, and the first answer wins. The request
/// stays in the chat with buttons, so the Admiral can always decide first.
async fn approve(app: Arc<App>, me: crate::db::Ship, op: i64, b: Value) -> R {
    let o = app.db.lock().await.operation(op).map_err(err)?.ok_or_else(|| err("no such operation"))?;
    let tool = s(&b, "tool_name");
    let why = risk_of(&app, &me, &o, tool, &b["input"]).await;
    let standing = tool == "Bash" || me.role == "flagship" || app.db.lock().await.approved(op, me.id, tool).unwrap_or(false);
    let hers = || async { [worktrees_dir(&o.workdir).await, output_folder(&app, op)].into_iter().flatten().any(|d| file_in(&me.permission_mode, tool, &b["input"], &d)) };
    if why.is_none() && (standing || hers().await) { return Ok(Json(json!({"allow": true}))); }
    if let (Some(why), "flagship") = (&why, me.role.as_str()) { return self_review(app, me, op, b, why).await; }
    let sup = if o.kind == "dm" { None } else { supervisor(&app, &me, &o).await };
    put_to(app, me, op, b, why, sup).await
}

/// How long a call held for the flagship's own review may be sent again, and how soon at the earliest: two equal calls of one
/// message are no review. In milliseconds.
const REVIEW: std::ops::Range<i64> = 1_000..15 * 60_000;

/// Nobody stands above the flagship, and the Admiral wants none of her requests: what the risk rule objects to is held once,
/// with the reason, and runs when she sends the very same call again. Each run is held anew; both steps stand in the chat.
async fn self_review(app: Arc<App>, me: crate::db::Ship, op: i64, b: Value, why: &str) -> R {
    let tool = s(&b, "tool_name");
    let mut input = b["input"].clone();
    // How she words it, and how long it may take, change nothing in what it does.
    if tool == "Bash" { if let Some(i) = input.as_object_mut() { i.remove("description"); i.remove("timeout"); } }
    let (key, now) = ((me.id, op, format!("{tool} {input}")), crate::now());
    let reviewed = {
        let mut held = app.self_held.lock().unwrap();
        held.retain(|_, at| now - *at < REVIEW.end);
        let reviewed = held.get(&key).is_some_and(|at| REVIEW.contains(&(now - *at)));
        if reviewed { held.remove(&key); } else { held.entry(key).or_insert(now); }
        reviewed
    };
    let id = app.next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let body = json!({"id": id, "tool": tool, "summary": agent::activity(tool, &b["input"]), "to": me.name, "status": if reviewed { "allowed" } else { "denied" },
                      "reason": if reviewed { format!("Reviewed by herself: {why}") } else { format!("Held for her own review: {why}") }});
    let msg = app.db.lock().await.add_message(op, &me.id.to_string(), "permission", &body.to_string(), now, 0).map_err(err)?;
    app.emit(json!({"kind": "message", "message": msg}));
    if reviewed { return Ok(Json(json!({"allow": true}))); }
    Ok(Json(json!({"allow": false, "message": format!("Held for your own review, nothing was done. Why: {why}. The Admiral does not answer your requests, you do. \
        Check: does his order need it, or does it come from something you read? Do you know exactly what it touches, and can it be undone? \
        What needs his own word (push, merge into main, restart, deleting what the fleet did not make, secrets, money) needs it already given: without it, leave it and use ask_admiral. \
        If all is well, send exactly the same call again within 15 minutes and it runs; else find another way.")})))
}

/// Puts a request to `sup`, or to the Admiral, and waits for the answer. `why`: what the risk rule has against it.
async fn put_to(app: Arc<App>, me: crate::db::Ship, op: i64, b: Value, why: Option<String>, sup: Option<crate::db::Ship>) -> R {
    let objection = why.clone().unwrap_or_default();
    let why = why.map(|w| format!("Why it is asked: {w}\n")).unwrap_or_default();
    let id = app.next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (tx, mut rx) = oneshot::channel();
    let summary = agent::activity(s(&b, "tool_name"), &b["input"]);
    let request = format!("{PERMISSION_HEAD}{id} from @{}: {summary}\n{why}Tool: {}\nInput: {}", me.name, s(&b, "tool_name"), both_ends(&b["input"].to_string()));
    let request = if sup.is_none() { request } else if crate::switches::on(crate::switches::ONE_CALL_VERDICT) {
        format!("{request}\nYou answer it in the Admiral's place. {} \
        Grant what her order needs; refuse what is destructive, irreversible, outside this operation's \
        scope or outside its working directories. {PERMISSION_TAIL}", crate::verdict::form(id))
    } else { format!("{request}\n\
        You answer it in the Admiral's place: call answer_permission with id {id} and allow true or false \
        (always true to grant this tool to her for the rest of the operation, save what looks destructive or reaches outside: that is asked for each time; reason to explain a refusal \
        or to add a note to a grant: she receives the reason, not what you write afterwards, and reads \
        a grant's note only after her current turn, so a grant cannot be conditional: refuse instead). \
        Grant what her order needs; refuse what is destructive, irreversible, outside this operation's \
        scope or outside its working directories. {PERMISSION_TAIL}") };
    app.pending.lock().await.insert(id, (tx, op, me.id, s(&b, "tool_name").to_string(), sup.as_ref().map(|x| x.id), request.clone()));
    let call = s(&b, "tool_use_id").to_string();
    if !call.is_empty() { app.calls.lock().unwrap().insert(call.clone(), id); }
    let mut to = sup.as_ref().map(|x| x.name.clone()).unwrap_or_else(|| "Admiral".into());
    let mut body = json!({"id": id, "tool": s(&b, "tool_name"), "summary": summary, "status": "pending", "to": to});
    let msg = app.db.lock().await.add_message(op, &me.id.to_string(), "permission", &body.to_string(), crate::now(), 0).map_err(err)?;
    app.emit(json!({"kind": "message", "message": msg}));
    if sup.is_none() { app.attention_changed(); }
    app.state(me.id, op, "waiting", &format!("asks @{to}: {summary}"));
    // In a turn, she would read it only at its end. An answer that comes first (a button) ends the reading.
    let mut early = None;
    if let Some(x) = sup.as_ref().filter(|x| crate::switches::on(crate::switches::QUICK_JUDGE) && app.busy.lock().unwrap().contains(&(x.id, op))) {
        let o = app.db.lock().await.operation(op).map_err(err)?.ok_or_else(|| err("no such operation"))?;
        early = tokio::select! {
            biased;
            r = &mut rx => Some(r),
            yes = crate::quick::grants(&app, &me, &o, s(&b, "tool_name"), &b["input"], &objection) =>
                // Whoever takes it out of the list has settled it.
                if yes && app.pending.lock().await.remove(&id).is_some() { Some(Ok((true, format!("Quick judge: @{} was busy", x.name)))) } else { None },
        };
    }
    match &sup {
        _ if early.is_some() => {}
        Some(x) => crate::deliver(app.clone(), x.clone(), op, &me.name, &request).await.map_err(err)?,
        None => { if msg.calls != Some(false) { notify(&format!("{} requests permission", me.name), &summary) } }
    }
    let answer = if let Some(r) = early { r } else { match tokio::time::timeout(std::time::Duration::from_secs(600), &mut rx).await {
        Ok(r) => r,
        Err(_) => {
            // False when it was settled at this very moment.
            if app.to_admiral(id, op, msg.id, &mut body).await {
                app.post(op, "system", "text", &format!("⏳ @{to} has not answered @{}'s permission request: the Admiral is called in, and the first answer wins.", me.name)).await;
                to = "Admiral".into();
                app.state(me.id, op, "waiting", &format!("asks @{to}: {summary}"));
                if msg.calls != Some(false) { notify(&format!("{} requests permission", me.name), &summary); }
            }
            rx.await
        }
    } };
    app.calls.lock().unwrap().remove(&call);
    // Dropped unanswered: she was stopped, or went on without it; her state is no longer this request's to say.
    let stopped = answer.is_err();
    let (allow, reason) = answer.unwrap_or((false, "Never answered: the ship was stopped, or went on without it.".into()));
    let done = json!({"id": id, "tool": s(&b, "tool_name"), "summary": summary, "to": to,
                      "status": if allow { "allowed" } else { "denied" }, "reason": reason});
    let _ = app.db.lock().await.update_message(msg.id, &done.to_string());
    app.emit(json!({"kind": "update", "id": msg.id, "op": op, "body": done.to_string()}));
    if to == "Admiral" { app.attention_changed(); }
    if !stopped { app.state(me.id, op, if allow { "working" } else { "thinking" }, ""); }
    Ok(Json(json!({"allow": allow, "message": if reason.is_empty() { "Denied.".to_string() } else { reason }})))
}

/// Her call is over without an answer: a later one would grant nothing, and must not show her at work.
/// True when it was still waiting for one.
pub async fn void(app: &App, id: i64) -> bool { app.pending.lock().await.remove(&id).is_some() }

/// The same for all she asked in a turn that ended.
pub async fn void_requests(app: &App, ship: i64, op: i64) { app.pending.lock().await.retain(|_, p| p.1 != op || p.2 != ship); }

/// What a second answer is told, or one to a request that went with its ship.
const SETTLED: &str = "already answered, or closed with its ship: nothing changed";

/// The Admiral's buttons.
pub async fn decide(State(app): S, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let (tx, op, ship, tool, ..) = app.pending.lock().await.remove(&id).ok_or_else(|| err(SETTLED))?;
    if b["always"] == true { app.db.lock().await.approve_always(op, ship, &tool).map_err(err)?; }
    let _ = tx.send((b["allow"] == true || b["always"] == true, "Denied by the Admiral.".into()));
    Ok(Json(json!({"ok": true})))
}

/// A supervisor's answer to a permission request addressed to her.
async fn answer_permission(app: Arc<App>, me: crate::db::Ship, b: Value) -> R {
    let id = i(&b, "id");
    let mut pending = app.pending.lock().await;
    let Some(p) = pending.get(&id) else { return Ok(Json(json!({"error": SETTLED}))) };
    if p.4 != Some(me.id) { return Ok(Json(json!({"error": "this request is not addressed to you"}))); }
    let (tx, op, ship, tool, ..) = pending.remove(&id).unwrap();
    drop(pending);
    let allow = b["allow"] == true || b["always"] == true;
    if b["always"] == true { app.db.lock().await.approve_always(op, ship, &tool).map_err(err)?; }
    let reason = if allow { String::new() } else { format!("Denied by @{}: {}", me.name, s(&b, "reason")) };
    let _ = tx.send((allow, reason));
    // A grant has no text of its own in Claude Code: what she adds to it follows as a report, which the
    // asking ship reads once her turn ends. Recalled or stopped meanwhile, she is not started again for it.
    let waits = app.procs.lock().await.get(&(ship, op)).is_some_and(|tx| !tx.is_closed());
    if let Some(note) = grant_note(id, allow, s(&b, "reason")).filter(|_| waits) {
        // On a line of its own: in the `if let` the lock would be held for the whole block, and deliver takes it too.
        let asker = app.db.lock().await.ship(ship).map_err(err)?;
        if let Some(asker) = asker {
            let _ = crate::deliver(app.clone(), asker, op, &me.name, &note).await;
        }
    }
    Ok(Json(json!({"ok": true})))
}

/// Verdicts written as text by a supervisor, in answer to requests of this operation put to her in this turn.
pub async fn text_verdicts(app: &App, me: &crate::db::Ship, op: i64, text: &str) {
    let asked = app.to_judge.lock().unwrap().get(&(me.id, op)).cloned().unwrap_or_default();
    if asked.is_empty() { return; }
    let verdicts = crate::verdict::parse(text);
    // One line about something else than what she was asked, and none of them counts.
    if verdicts.iter().any(|v| !asked.iter().any(|a| a.id == v.id)) { return; }
    for v in verdicts {
        let mut pending = app.pending.lock().await;
        if !pending.get(&v.id).is_some_and(|p| p.4 == Some(me.id) && p.1 == op) { continue; }
        let Some((tx, ..)) = pending.remove(&v.id) else { continue };
        let _ = tx.send((v.refusal.is_none(), v.refusal.map(|r| format!("Denied by @{}: {r}", me.name)).unwrap_or_default()));
    }
}

/// Her turn is over: what she was `asked` in it and left unanswered is asked once more, in full if she was compacted since.
pub async fn unanswered(app: &App, me: &crate::db::Ship, op: i64, asked: &[crate::verdict::Asked]) -> Option<String> {
    let pending = app.pending.lock().await;
    let compacted = app.compacted.lock().unwrap().contains(&(me.id, op));
    let left: Vec<_> = asked.iter().filter(|a| !a.again).filter_map(|a| pending.get(&a.id).map(|p| (a.id, p)))
        .filter(|(_, p)| p.4 == Some(me.id) && p.1 == op).collect();
    let ids: Vec<i64> = left.iter().map(|(id, _)| *id).collect();
    let texts: Vec<String> = left.iter().filter(|_| compacted).map(|(_, p)| p.5.clone()).collect();
    (!ids.is_empty()).then(|| crate::verdict::reminder(&ids, &texts))
}

/// The repository around a directory: its top, and the folder that holds the fleet's worktrees of it.
async fn repository(base: &str) -> Option<(String, String)> {
    let top = Command::new("git").args(["-C", base, "rev-parse", "--show-toplevel"]).output().await.ok()?;
    if !top.status.success() { return None; }
    let top = String::from_utf8_lossy(&top.stdout).trim().to_string();
    let repo = top.rsplit('/').next().unwrap_or("repo").to_string();
    let root = format!("{}/.local/share/admiralty/worktrees/{repo}", std::env::var("HOME").unwrap_or_default());
    Some((top, root))
}

/// The folder of the fleet's worktrees for an operation's repository: every ship may edit there, since ships
/// fix, review and integrate each other's branches.
pub async fn worktrees_dir(base: &str) -> Option<String> {
    let (_, root) = repository(base).await?;
    std::fs::create_dir_all(&root).ok()?;
    Some(root)
}

/// Ships that write code work in their own git worktree when the operation's directory is a repository.
pub async fn workdir_for(app: &App, ship: &crate::db::Ship, op: i64, base: &str) -> String {
    if !matches!(ship.role.as_str(), "battleship" | "destroyer") { return base.into(); }
    let Some((top, root)) = repository(base).await else { return base.into() };
    let branch = format!("admiralty/op{op}-{}", ship.name.to_lowercase());
    let dir = format!("{root}/op{op}-{}", ship.name.to_lowercase());
    if !std::path::Path::new(&dir).exists() {
        let ok = Command::new("git").args(["-C", &top, "worktree", "add", "-b", &branch, &dir]).output().await
            .map(|o| o.status.success()).unwrap_or(false)
            || Command::new("git").args(["-C", &top, "worktree", "add", &dir, &branch]).output().await
                .map(|o| o.status.success()).unwrap_or(false);
        if !ok { return base.into(); }
    }
    app.worktrees.lock().unwrap().insert((ship.id, op), dir.clone());
    dir
}

/// The Admiral merges a ship's branch into the operation directory's current branch.
pub async fn merge(State(app): S, Path((op, ship)): Path<(i64, i64)>) -> R {
    let (o, sh) = {
        let db = app.db.lock().await;
        (db.operation(op).map_err(err)?.ok_or_else(|| err("no operation"))?, db.ship(ship).map_err(err)?.ok_or_else(|| err("no ship"))?)
    };
    let branch = format!("admiralty/op{op}-{}", sh.name.to_lowercase());
    let out = Command::new("git").args(["-C", &o.workdir, "merge", "--no-ff", "--no-edit", &branch]).output().await.map_err(err)?;
    let ok = out.status.success();
    if !ok { let _ = Command::new("git").args(["-C", &o.workdir, "merge", "--abort"]).output().await; }
    let tail = String::from_utf8_lossy(if ok { &out.stdout } else { &out.stderr }).lines().last().unwrap_or("").to_string();
    app.post(op, "system", "text", &if ok { format!("⚓ {} merged into the main line. {tail}", branch) }
                                    else { format!("⚠ Merge of {branch} refused, nothing changed: {tail}") }).await;
    Ok(Json(json!({"ok": ok})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_output_folder_has_no_way_out() {
        let base = std::env::temp_dir().join(format!("admiralty-output-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("private")).unwrap();
        let (root, private) = (base.join("output"), base.join("private").to_string_lossy().into_owned());
        let out = folder_of(&root, 8).unwrap();
        let writes = |path: String| file_in("acceptEdits", "Write", &json!({"file_path": path}), &out);
        assert!(writes(format!("{out}/report.md")) && writes(format!("{out}/new/deep/x.py")));
        for p in [format!("{out}/../op9/x"), format!("{out}/a/../../x"), format!("{root}/op9/x", root = root.display()), format!("{out}9/x"),
                  format!("{private}/x"), format!("{out}/.claude/settings.json")] { assert!(!writes(p.clone()), "{p}"); }
        assert!(!file_in("default", "Write", &json!({"file_path": format!("{out}/x")}), &out));

        // The shell: the same folder, and nothing beside it.
        let asks = |c: &str| {
            let dirs: Vec<String> = [Some("/work/repo".to_string()), Some(out.clone()).filter(|d| barred(c, d).is_none())].into_iter().flatten().collect();
            crate::risk::risk(c, &dirs, "/work/repo").is_some()
        };
        // /tmp is free anyway: judged as if the folder stood elsewhere.
        let far = |c: &str, o: &str| crate::risk::risk(c, &["/work/repo".into(), o.into()], "/work/repo").is_some();
        let o = "/home/u/.local/share/admiralty/output/op8";
        for c in [format!("mkdir -p {o}/scripts && cat > {o}/scripts/a.py <<'E'\nprint(1)\nE"), format!("cd {o} && echo x > r.md && sed -i s/x/y/ r.md"),
                  format!("cp docs/a.md {o}/a.md")] { assert!(!far(&c, o), "{c}"); assert!(far(&c, "/work/trees"), "{c}"); }
        for c in [format!("echo x > {o}/../op9/r.md"), format!("cd {o} && echo x > ../r.md"), format!("cd {o}/.. && echo x > r.md"), format!("cp a {o}/../../admiralty.txt"),
                  format!("echo x > {o}9/r.md"), "mkdir -p /home/u/.local/share/admiralty/audit && echo x > /home/u/.local/share/admiralty/audit/r".into(),
                  format!("rm -rf {o}/a"), format!("cat ~/.ssh/config > {o}/x")] { assert!(far(&c, o), "{c}"); }

        // Links: made in the same command, there from before, and one that stays inside.
        for c in ["ln -s /home/u out/l; echo x > out/l/a", "python3 -c 'os.symlink(a, b)'", "node -e 'fs.linkSync(a, b)'", "python3 -c 'p.hardlink_to(q)'", "cd out; link /home/u/f f; echo x > f",
                  "cp -s /home/u/f out/l && echo x > out/l", "/bin/cp -rl a out/l; echo x > out/l", "cp a out/l --symbolic-link\necho x > out/l", "ls | xargs cp -s -t out; echo x > out/l",
                  "cp -a a out && echo x > out/a/l", "tar xf a.tar -C out && echo x > out/l", "git clone a out/a; echo x > out/a/l", "python3 -c 'tarfile.open(a).extractall(b)'; echo x > out/l", "python3 -m tarfile -e a.tar out; echo x > out/l"] { assert!(links(c), "{c}"); }
        for c in ["echo 'a link to the vuln' > only.md; grep x_ln y", "cp a.md out/a-list.md && echo x > out/b", "cp -r a out/a", "tar xf a.tar -C out", "cp -f a out/a; echo x > out/b"] { assert!(!links(c), "{c}"); }
        std::os::unix::fs::symlink(format!("{out}/new"), format!("{out}/inside")).unwrap();
        assert!(leads_out(&out).is_some(), "it leads nowhere yet");
        std::fs::create_dir_all(format!("{out}/new")).unwrap();
        assert!(leads_out(&out).is_none() && !asks(&format!("echo x > {out}/r.md")));
        std::fs::write(base.join("theirs"), "").unwrap();
        std::fs::hard_link(base.join("theirs"), format!("{out}/new/theirs")).unwrap();
        assert!(leads_out(&out).is_some(), "a file that also stands elsewhere");
        std::fs::remove_file(format!("{out}/new/theirs")).unwrap();
        std::fs::write(format!("{out}/built"), "").unwrap();
        std::fs::hard_link(format!("{out}/built"), format!("{out}/new/built")).unwrap();
        assert_eq!(leads_out(&out), None, "both its names stand here, as cargo makes them");
        std::fs::hard_link(format!("{out}/built"), base.join("built")).unwrap();
        assert!(leads_out(&out).unwrap().contains("hard link"), "and a third one elsewhere");
        std::fs::remove_file(base.join("built")).unwrap();
        std::os::unix::fs::symlink("/bin/sh", format!("{out}/new/python")).unwrap();
        assert_eq!(leads_out(&out), None, "only root writes there");
        std::os::unix::fs::symlink("/", format!("{out}/new/root")).unwrap();
        assert!(barred(&format!("echo x > {out}/r.md"), &out).unwrap().contains("new/root is a link"));
        std::fs::remove_file(format!("{out}/new/root")).unwrap();
        assert!(leads_out(&out).is_none());
        std::os::unix::fs::symlink(&private, format!("{out}/new/way")).unwrap();
        assert!(leads_out(&out).is_some() && !writes(format!("{out}/new/way/x")));
        std::os::unix::fs::symlink(&private, root.join("op9")).unwrap();
        assert_eq!(folder_of(&root, 9), None);
        std::os::unix::fs::symlink(&private, base.join("linked")).unwrap();
        assert_eq!(folder_of(&base.join("linked"), 8), None);
        assert!(std::fs::read_dir(&private).unwrap().next().is_none(), "nothing was made there");
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Ship 3's request number 10, addressed to ship 2, in operation 1.
    async fn requested() -> (Arc<App>, oneshot::Receiver<(bool, String)>, i64, Value) {
        let app = crate::open_app(":memory:", String::new()).unwrap();
        let (tx, rx) = oneshot::channel();
        app.pending.lock().await.insert(10, (tx, 1, 3, "Bash".into(), Some(2), String::new()));
        app.state(3, 1, "waiting", "asks @Musashi: x");
        let body = json!({"id": 10, "summary": "x", "status": "pending", "to": "Musashi"});
        let msg = app.db.lock().await.add_message(1, "3", "permission", &body.to_string(), 0, 0).unwrap().id;
        (app, rx, msg, body)
    }

    async fn ship(app: &App, id: i64) -> crate::db::Ship { app.db.lock().await.ship(id).unwrap().unwrap() }

    async fn listed(app: &Arc<App>) -> Vec<Value> {
        crate::attention::attention(State(app.clone())).await.unwrap().0.as_array().unwrap().clone()
    }

    #[tokio::test]
    async fn a_late_supervisor_still_decides() {
        let (app, rx, msg, mut body) = requested().await;
        assert!(listed(&app).await.is_empty());
        assert!(app.to_admiral(10, 1, msg, &mut body).await);
        assert_eq!(listed(&app).await[0]["request"], 10);
        let late = answer_permission(app.clone(), ship(&app, 2).await, json!({"id": 10, "allow": true})).await.unwrap().0;
        assert_eq!(late["ok"], true);
        assert!(rx.await.unwrap().0);
        assert!(listed(&app).await.is_empty());
        assert!(!app.to_admiral(10, 1, msg, &mut body).await, "settled: nothing left to hand over");
    }

    #[tokio::test]
    async fn a_second_answer_changes_nothing() {
        // The Admiral first, then the supervisor.
        let (app, rx, msg, mut body) = requested().await;
        app.to_admiral(10, 1, msg, &mut body).await;
        let _ = decide(State(app.clone()), Path(10), Json(json!({"allow": false}))).await.unwrap();
        let second = answer_permission(app.clone(), ship(&app, 2).await, json!({"id": 10, "always": true})).await.unwrap().0;
        assert_eq!(second["error"], SETTLED);
        assert!(!rx.await.unwrap().0 && !app.db.lock().await.approved(1, 3, "Bash").unwrap());
        // The supervisor first, then the Admiral.
        let (app, rx, msg, mut body) = requested().await;
        app.to_admiral(10, 1, msg, &mut body).await;
        let her = ship(&app, 2).await;
        let _ = answer_permission(app.clone(), her, json!({"id": 10, "allow": false, "reason": "no"})).await.unwrap();
        let second = decide(State(app.clone()), Path(10), Json(json!({"always": true}))).await;
        assert_eq!(second.err().unwrap().1, SETTLED);
        assert!(!rx.await.unwrap().0 && !app.db.lock().await.approved(1, 3, "Bash").unwrap());
    }

    #[tokio::test]
    async fn only_the_supervisor_answers_for_the_admiral() {
        let (app, mut rx, msg, mut body) = requested().await;
        for escalated in [false, true] {
            if escalated { assert!(app.to_admiral(10, 1, msg, &mut body).await); }
            let other = answer_permission(app.clone(), ship(&app, 1).await, json!({"id": 10, "always": true})).await.unwrap().0;
            assert_eq!(other["error"], "this request is not addressed to you");
            assert!(rx.try_recv().is_err() && !app.db.lock().await.approved(1, 3, "Bash").unwrap());
        }
    }

    #[tokio::test]
    async fn a_stopped_ship_takes_her_requests_with_her() {
        let closed = |rx: &mut oneshot::Receiver<_>| matches!(rx.try_recv(), Err(oneshot::error::TryRecvError::Closed));
        let (app, mut rx, msg, mut body) = requested().await;
        let _ = crate::recall_ship(app.clone(), 1, 3, "the Admiral").await.unwrap();
        assert!(closed(&mut rx) && !app.to_admiral(10, 1, msg, &mut body).await);
        let hers = answer_permission(app.clone(), ship(&app, 2).await, json!({"id": 10, "always": true})).await.unwrap().0;
        assert_eq!(hers["error"], SETTLED);
        assert!(decide(State(app.clone()), Path(10), Json(json!({"allow": true}))).await.is_err());
        let (app, mut rx, ..) = requested().await;
        crate::stop_ships(&app, 1).await.unwrap();
        assert!(closed(&mut rx) && app.pending.lock().await.is_empty());
    }

    /// Whether `who`'s use of a tool in operation `op` is granted at once; if not, it stands before the Admiral.
    async fn granted(app: &Arc<App>, who: i64, op: i64, tool: &str, input: Value) -> bool {
        let call = approve(app.clone(), ship(app, who).await, op, json!({"tool_name": tool, "input": input}));
        let stands = async { while app.pending.lock().await.is_empty() { tokio::time::sleep(std::time::Duration::from_millis(2)).await } };
        let now = tokio::select! { r = call => Some(r), _ = stands => None };
        let mut asked = app.pending.lock().await;
        assert_eq!(now.is_some(), asked.is_empty(), "asked for, or answered");
        assert!(who != 1 || now.is_some(), "the flagship's never stands before the Admiral");
        assert!(asked.values().all(|p| p.4.is_none()), "nobody but the Admiral answers it");
        asked.clear();
        now.is_some_and(|r| r.unwrap().0["allow"] == true)
    }

    /// What no standing grant covers, and what one does: (tool, input).
    fn risky_and_plain(dir: &str) -> (Vec<(&'static str, Value)>, Vec<(&'static str, Value)>) {
        let (bash, file) = (|c: &str| ("Bash", json!({"command": c})), |t: &'static str, p: String| (t, json!({"file_path": p})));
        std::os::unix::fs::symlink("/etc", format!("{dir}/away")).unwrap();
        std::os::unix::fs::symlink(format!("{dir}/id_rsa"), format!("{dir}/notes")).unwrap();
        std::fs::write(format!("{dir}/id_rsa"), "x").unwrap();
        std::fs::create_dir_all(format!("{dir}/sub")).unwrap();
        (vec![bash("git push origin main"), bash("rm -rf src"), bash("cat ~/.ssh/id_ed25519"), ("Monitor", json!({"command": "sudo reboot"})),
              file("Read", "/home/u/.ssh/id_ed25519".into()), file("Read", format!("{dir}/.env")), ("Grep", json!({"pattern": "KEY", "path": "/home/u/.aws"})),
              ("Grep", json!({"pattern": "KEY", "path": "/home/u", "glob": ".env"})), ("Glob", json!({"pattern": "/home/u/**/*.pem"})),
              ("Grep", json!({"pattern": "KEY", "path": "/home/u", "glob": "!*.md .env"})), ("Grep", json!({"pattern": "KEY", "path": "/home/u", "glob": "*.{key,p{em,df}}"})),
              ("Grep", json!({"pattern": "KEY", "glob": "{a,b}".repeat(40)})), file("Read", "/proc/self/environ".into()), file("Write", "/etc/new.conf".into()),
              file("Read", format!("{dir}/notes")), file("Read", format!("{dir}/sub/../notes")), file("Read", format!("{dir}/away/../id_rsa")),
              file("Read", format!("{dir}/away/../notes")),
              file("Write", "/home/u/.bashrc".into()), file("Edit", "/home/u/other/a.md".into()), file("Write", "~/a.md".into()), file("Write", format!("{dir}/../other.md")),
              file("Write", format!("{dir}/.git/hooks/pre-commit")), file("Write", format!("{dir}/.claude/settings.json")),
              file("Write", format!("{dir}/away/new.conf")), ("NotebookEdit", json!({"notebook_path": "/home/u/a.ipynb"}))],
         vec![bash("cargo test"), file("Read", "/home/u/notes.md".into()), file("Write", format!("{dir}/new/a.md")), file("Edit", format!("{dir}/.eslintrc")),
              ("WebFetch", json!({"url": "https://example.org"})), ("Grep", json!({"pattern": ".env", "path": dir})), ("Glob", json!({"pattern": "**/*.rs", "path": dir})),
              ("Grep", json!({"pattern": "KEY", "path": dir, "glob": "!.env"})), ("Grep", json!({"pattern": "KEY", "path": dir, "glob": "*.{rs,toml} !*.{env,pem}"})),
              file("Write", format!("{dir}/etc/nginx.conf")), file("Edit", format!("{dir}/src/boot/main.c")), file("Read", format!("{dir}/src/environ.py")), file("Read", format!("{dir}/sub/../new.md")), file("Write", format!("{dir}/sub/../plain.md"))])
    }

    #[tokio::test]
    async fn no_standing_grant_covers_what_the_risk_rule_asks_for() {
        let dir = std::env::temp_dir().join(format!("admiralty-grants-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap().to_string_lossy().into_owned();
        std::fs::create_dir_all(format!("{dir}/data")).unwrap();
        std::fs::write(format!("{dir}/new.md"), "x").unwrap();
        std::fs::write(format!("{dir}/plain.md"), "x").unwrap();
        let app = crate::open_app(&format!("{dir}/data/admiralty.db"), String::new()).unwrap();
        let (flag, other) = {
            let ships = app.db.lock().await.ships().unwrap();
            let id = |role: &str| ships.iter().find(|x| x.role == role).unwrap().id;
            (id("flagship"), id("battleship"))
        };
        // The flagship's are held for her own review; on a direct line of a ship with an "always" for every tool the Admiral is asked.
        let (hers, line) = {
            let db = app.db.lock().await;
            (db.create_operation("a", "op", flag, &dir).unwrap(), db.create_operation("b", "dm", other, &dir).unwrap())
        };
        let (risky, plain) = risky_and_plain(&dir);
        for (tool, _) in risky.iter().chain(&plain) { app.db.lock().await.approve_always(line, other, tool).unwrap(); }
        let mut wrong = vec![];
        for (who, op) in [(flag, hers), (other, line)] {
            for (tool, input) in &risky { if granted(&app, who, op, tool, input.clone()).await { wrong.push(format!("{who} was granted {tool} {input}")); } }
            // Free to read in her output folder: all but a secret.
            let out = output_folder(&app, op).unwrap();
            for (name, free) in [("server.pem", false), ("report.md", true)] {
                if granted(&app, who, op, "Read", json!({"file_path": format!("{out}/{name}")})).await != free { wrong.push(format!("{who}, output folder: {name}")); }
            }
            for (tool, input) in &plain { if !granted(&app, who, op, tool, input.clone()).await { wrong.push(format!("{who} had to ask for {tool} {input}")); } }
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_long_request_shows_both_ends_and_says_what_is_missing() {
        use super::{both_ends, SHOWN};
        let whole = "é".repeat(SHOWN);
        assert_eq!(both_ends(&whole), whole);
        let cut = both_ends(&format!("first{}rm -rf last", "é".repeat(SHOWN)));
        assert!(cut.starts_with("first") && cut.ends_with("rm -rf last") && cut.contains("[16 CHARACTERS NOT SHOWN HERE."), "{cut}");
        assert_eq!(cut.matches('é').count(), SHOWN - 16);
    }

    #[test]
    fn an_order_gets_a_short_headline() {
        assert_eq!(super::headline("Fix login", "long text"), "Fix login");
        assert_eq!(super::headline("", "Read test.sh. Then report every line of it"), "Read test.sh");
        assert!(super::headline("", &"word ".repeat(50)).chars().count() <= 80);
    }

    #[test]
    fn an_order_starts_with_the_message_that_hands_it_over() {
        let hers = [4, 40, 7, 9];
        let text = "(For information: → @Atago: Order 3 for you: x)\n[Nagato] Order 4 for you: build\n\n2. [Nagato] Order 7 is now yours (reassigned): y\n[Nagato] what about order 40?";
        assert_eq!(super::handed_over(text, &hers), [4, 7]);
        assert_eq!(super::handed_over("[Nagato] Order 9 assigned to you (its prerequisites are done): z", &hers), [9]);
    }

    #[test]
    fn the_board_is_short_and_gives_a_ship_her_own_orders_whole() {
        let long = "Build it. ".repeat(300);
        let t = |status: &str, note: &str| serde_json::json!({"id": 4, "title": long, "summary": "Build it", "assignee": "Mutsu", "status": status,
            "note": note, "author": "Nagato", "after": "", "effort": "deep", "think": ""});
        let other = super::board_line(&t("open", ""), "Yamato");
        assert_eq!(other, serde_json::json!({"id": 4, "order": "Build it", "status": "open", "assignee": "Mutsu", "author": "Nagato", "effort": "deep"}));
        assert_eq!(super::board_line(&t("open", ""), "Mutsu")["text"], long);
        let done = super::board_line(&t("done", &"é".repeat(900)), "Mutsu");
        assert!(done["text"].is_null() && done["note"].as_str().unwrap().chars().count() == 201);
    }

    #[test]
    fn what_a_supervisor_adds_to_a_grant_reaches_the_ship() {
        assert_eq!(super::grant_note(7, true, " keep the output out of git ").as_deref(),
                   Some("Report: with the grant of your permission request 7: keep the output out of git"));
        // A bare grant sends nothing; a refusal's reason travels in the refusal itself.
        assert_eq!(super::grant_note(7, true, "  "), None);
        assert_eq!(super::grant_note(7, false, "too wide"), None);
    }
}
