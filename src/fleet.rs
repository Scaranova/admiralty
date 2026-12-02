//! Daemon side of the hub tools, permissions, worktrees and merges.

use crate::{agent, err, notify, App, R, S};
use axum::extract::{Path, State};
use axum::Json;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::process::Command;
use tokio::sync::oneshot;

/// Ship-to-ship messages allowed per operation between two orders of the Admiral:
/// a guard against ships bouncing messages forever.
pub const CHATTER_LIMIT: u32 = 40;

fn i(v: &Value, k: &str) -> i64 { v[k].as_i64().unwrap_or(0) }
fn s<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }

async fn ship_by_name(app: &App, name: &str) -> Option<crate::db::Ship> {
    let n = name.trim().trim_start_matches('@').to_lowercase();
    app.db.lock().await.ships().ok()?.into_iter().find(|x| x.name.to_lowercase() == n)
}

/// One order on the board; handed to its assignee now, or later when its prerequisites are done.
async fn post_one(app: &Arc<App>, me: &crate::db::Ship, op: i64, b: &Value) -> Result<i64, (axum::http::StatusCode, String)> {
    let assignee = s(b, "assignee");
    let after: Vec<String> = b["after"].as_array().into_iter().flatten().filter_map(|v| v.as_i64()).map(|v| v.to_string()).collect();
    let after = after.join(",");
    let id = app.db.lock().await.add_task(op, s(b, "title"), assignee, &me.name, &after).map_err(err)?;
    app.post(op, "system", "text", &format!("📋 Order {id}: {}{}{}", s(b, "title"),
        if assignee.is_empty() { String::new() } else { format!(" → @{assignee}") },
        if after.is_empty() { String::new() } else { format!(" (after {after})") })).await;
    if after.is_empty() {
        if let Some(to) = ship_by_name(app, assignee).await {
            if to.id != me.id && app.allow_chatter(op).await {
                crate::deliver(app.clone(), to, op, &me.name, &format!("Order {id} for you: {}", s(b, "title"))).await.map_err(err)?;
            }
        }
    }
    Ok(id)
}

/// Orders waiting on others are handed over once every prerequisite is done.
async fn release_waiting(app: &Arc<App>, op: i64) {
    let tasks = app.db.lock().await.tasks(op).unwrap_or_default();
    let done: Vec<String> = tasks.iter().filter(|t| t["status"] == "done").map(|t| t["id"].to_string()).collect();
    for t in tasks.iter().filter(|t| t["status"] == "waiting") {
        let ready = t["after"].as_str().unwrap_or("").split(',').filter(|x| !x.is_empty()).all(|x| done.iter().any(|d| d == x));
        if !ready { continue; }
        let id = t["id"].as_i64().unwrap_or(0);
        let _ = app.db.lock().await.set_task_status(op, id, "open");
        let title = t["title"].as_str().unwrap_or("");
        app.post(op, "system", "text", &format!("▶ Order {id} released: {title}")).await;
        if let Some(to) = ship_by_name(app, t["assignee"].as_str().unwrap_or("")).await {
            let from = t["author"].as_str().unwrap_or("Admiral").to_string();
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

pub async fn hub(State(app): S, Path(tool): Path<String>, Json(b): Json<Value>) -> R {
    let (ship, op) = (i(&b, "ship"), i(&b, "op"));
    let me = app.db.lock().await.ship(ship).map_err(err)?.ok_or_else(|| err("unknown ship"))?;
    // Command tools belong to the ranks that command: the flagship (of the fleet or of this
    // operation) and the battleships. Escorts, destroyers and carriers report to them.
    const COMMAND: &[&str] = &["reassign_task", "broadcast", "set_brief", "recall_ship", "close_operation", "delete_operation"];
    if COMMAND.contains(&tool.as_str()) && !matches!(me.role.as_str(), "flagship" | "battleship" | "escort-lead")
        && !app.db.lock().await.operation(op).ok().flatten().is_some_and(|o| o.flagship == ship) {
        return Ok(Json(json!({"error": "a command tool: ask your flagship or a battleship to do it"})));
    }
    let r = match tool.as_str() {
        "send_message" | "post_task" if is_direct_line(&app, op).await
            && (tool == "send_message" || !s(&b, "assignee").is_empty() && !s(&b, "assignee").eq_ignore_ascii_case(&me.name)) => {
            json!({"error": "this is a direct line with the Admiral: no other ship can join it. Use create_operation to involve other ships."})
        }
        "send_message" => {
            let to = ship_by_name(&app, s(&b, "to")).await.ok_or_else(|| err("no such ship in the fleet"))?;
            if to.id == ship { return Ok(Json(json!({"error": "you cannot message yourself"}))); }
            if !app.allow_chatter(op).await {
                return Ok(Json(json!({"error": "message or budget limit reached for this operation; report to the Admiral and wait for orders"})));
            }
            app.turn.lock().unwrap().entry((ship, op)).or_default().1.insert(to.name.clone());
            app.post(op, &ship.to_string(), "text", &format!("→ @{}: {}", to.name, s(&b, "text"))).await;
            crate::deliver(app.clone(), to, op, &me.name, s(&b, "text")).await.map_err(err)?;
            json!({"ok": true})
        }
        "fleet_status" => {
            let db = app.db.lock().await;
            let states = app.states.lock().unwrap().clone();
            let wt = app.worktrees.lock().unwrap().clone();
            let msgs = db.messages(op).map_err(err)?;
            let roster: Vec<Value> = db.ships().map_err(err)?.into_iter().map(|x| {
                let st = states.get(&(x.id, op));
                // Her last words here: read without waking her (no tokens spent on her side).
                let last = msgs.iter().rev().find(|m| m.kind == "text" && m.author == x.id.to_string())
                    .map(|m| m.body.chars().take(300).collect::<String>());
                json!({"name": x.name, "class": x.class, "role": x.role, "in_operation": st.is_some(),
                       "state": st.map(|v| &v.0), "doing": st.map(|v| &v.1).filter(|d| !d.is_empty()),
                       "last_message": last, "workdir": wt.get(&(x.id, op))})
            }).collect();
            json!({"operation": db.operation(op).map_err(err)?, "fleet": roster})
        }
        "post_task" => json!({"id": post_one(&app, &me, op, &b).await?}),
        // Several orders in one call: one flagship turn instead of one per order.
        "post_tasks" => {
            let mut ids = vec![];
            for t in b["tasks"].as_array().cloned().unwrap_or_default() { ids.push(post_one(&app, &me, op, &t).await?); }
            json!({"ids": ids, "note": "Reports come back to you automatically: end your turn now."})
        }
        "reassign_task" => {
            let to = ship_by_name(&app, s(&b, "assignee")).await.ok_or_else(|| err("no such ship"))?;
            let n = app.db.lock().await.reassign_task(op, i(&b, "id"), &to.name).map_err(err)?;
            if n == 0 { return Ok(Json(json!({"error": "no open order with that id"}))); }
            app.post(op, "system", "text", &format!("🔁 Order {} reassigned to @{} by @{}.", i(&b, "id"), to.name, me.name)).await;
            crate::deliver(app.clone(), to, op, &me.name, &format!("Order {} is now yours (reassigned). Check list_tasks.", i(&b, "id"))).await.map_err(err)?;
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
        "list_tasks" => json!(app.db.lock().await.tasks(op).map_err(err)?),
        "complete_task" => {
            let n = app.db.lock().await.complete_task(op, i(&b, "id"), s(&b, "note")).map_err(err)?;
            if n > 0 {
                app.post(op, "system", "text", &format!("✅ Order {} done by @{}. {}", i(&b, "id"), me.name, s(&b, "note"))).await;
                release_waiting(&app, op).await;
            }
            json!({"ok": n > 0})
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
        "ask_admiral" => {
            let body = json!({"question": s(&b, "question"), "options": b["options"], "ship": me.name});
            app.post(op, &ship.to_string(), "question", &body.to_string()).await;
            app.state(ship, op, "waiting", "question to the Admiral");
            notify(&format!("{} — question for the Admiral", me.name), s(&b, "question"));
            json!({"ok": true, "note": "The Admiral's answer will arrive as a message. End your turn now."})
        }
        "checkpoint" => return checkpoint(app, me, op, s(&b, "summary")).await,
        "request_review" => return request_review(app, me, op, s(&b, "summary")).await,
        "create_operation" => {
            let id = crate::open_operation(app.clone(), s(&b, "order"), b["workdir"].as_str().map(String::from), None,
                b["name"].as_str().map(String::from), b["flagship"].as_str().map(String::from), &me.name).await.map_err(err)?;
            let name = app.db.lock().await.operation(id).map_err(err)?.map(|o| o.name).unwrap_or_default();
            app.post(op, "system", "text", &format!("🚩 {} opened #{name}.", me.name)).await;
            json!({"id": id, "name": name, "note": "The operation's channel name may be refined in a few seconds."})
        }
        "list_operations" => json!(app.db.lock().await.operations().map_err(err)?.into_iter()
            .map(|o| json!({"name": o.name, "kind": o.kind, "status": o.status})).collect::<Vec<_>>()),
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
            if !app.allow_chatter(o.id).await { return Ok(Json(json!({"error": "message limit reached there"}))); }
            crate::order_from(app.clone(), o.id, s(&b, "text").to_string(), &me.name).await?;
            json!({"ok": true})
        }
        "close_operation" => {
            let target = if s(&b, "name").is_empty() { op } else {
                find_op(&*app.db.lock().await, s(&b, "name")).filter(|o| o.kind == "op").ok_or_else(|| err("no such operation"))?.id
            };
            app.db.lock().await.set_operation_status(target, "done").map_err(err)?;
            app.post(target, "system", "text", &format!("🏁 Mission accomplished — @{}: {}", me.name, s(&b, "summary"))).await;
            app.emit(json!({"kind": "operations"}));
            notify("Mission accomplished", s(&b, "summary"));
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
        _ => return Err(err("unknown tool")),
    };
    Ok(Json(r))
}

/// A permission request: shown in the chat with buttons, held until the Admiral decides.
async fn approve(app: Arc<App>, me: crate::db::Ship, op: i64, b: Value) -> R {
    if app.db.lock().await.approved(op, me.id, s(&b, "tool_name")).unwrap_or(false) {
        return Ok(Json(json!({"allow": true})));
    }
    let id = app.next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    app.pending.lock().await.insert(id, (tx, op, me.id, s(&b, "tool_name").to_string()));
    let summary = agent::activity(s(&b, "tool_name"), &b["input"]);
    let body = json!({"id": id, "tool": s(&b, "tool_name"), "summary": summary, "status": "pending"});
    let msg = app.db.lock().await.add_message(op, &me.id.to_string(), "permission", &body.to_string(), crate::now()).map_err(err)?;
    app.emit(json!({"kind": "message", "message": msg}));
    app.state(me.id, op, "waiting", &format!("asks: {summary}"));
    notify(&format!("{} requests permission", me.name), &summary);
    let allow = rx.await.unwrap_or(false);
    let done = json!({"id": id, "tool": s(&b, "tool_name"), "summary": summary, "status": if allow { "allowed" } else { "denied" }});
    let _ = app.db.lock().await.update_message(msg.id, &done.to_string());
    app.emit(json!({"kind": "update", "id": msg.id, "op": op, "body": done.to_string()}));
    app.state(me.id, op, if allow { "working" } else { "thinking" }, "");
    Ok(Json(json!({"allow": allow})))
}

pub async fn decide(State(app): S, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let (tx, op, ship, tool) = app.pending.lock().await.remove(&id).ok_or_else(|| err("no such request"))?;
    if b["always"] == true { app.db.lock().await.approve_always(op, ship, &tool).map_err(err)?; }
    let _ = tx.send(b["allow"] == true || b["always"] == true);
    Ok(Json(json!({"ok": true})))
}

/// Ships that write code work in their own git worktree when the operation's directory is a repository.
pub async fn workdir_for(app: &App, ship: &crate::db::Ship, op: i64, base: &str) -> String {
    if !matches!(ship.role.as_str(), "battleship" | "destroyer") { return base.into(); }
    let top = Command::new("git").args(["-C", base, "rev-parse", "--show-toplevel"]).output().await;
    let Ok(top) = top else { return base.into() };
    if !top.status.success() { return base.into(); }
    let top = String::from_utf8_lossy(&top.stdout).trim().to_string();
    let repo = top.rsplit('/').next().unwrap_or("repo").to_string();
    let branch = format!("admiralty/op{op}-{}", ship.name.to_lowercase());
    let dir = format!("{}/.local/share/admiralty/worktrees/{repo}/op{op}-{}", std::env::var("HOME").unwrap_or_default(),
                      ship.name.to_lowercase());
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

async fn git(dir: &str, args: &[&str]) -> Option<String> {
    let o = Command::new("git").arg("-C").arg(dir).args(args).output().await.ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim_end().to_string())
}

/// What a worker was asked to do here: the reviewer judges the scope of a change against it.
async fn orders_of(app: &App, op: i64, name: &str) -> String {
    let tasks = app.db.lock().await.tasks(op).unwrap_or_default();
    let mine: Vec<String> = tasks.iter().filter(|t| t["assignee"].as_str().is_some_and(|a| a.eq_ignore_ascii_case(name)))
        .map(|t| format!("- order {}: {}", t["id"], t["title"].as_str().unwrap_or(""))).collect();
    if mine.is_empty() { "(none on the board: judge the scope on the summary)".into() } else { mine.join("\n") }
}

async fn diff_body(dir: &str, range: &str, max_lines: usize) -> String {
    let diff = git(dir, &["diff", "-U3", range]).await.unwrap_or_default();
    let lines: Vec<&str> = diff.lines().collect();
    let more = lines.len().saturating_sub(max_lines);
    let mut body = lines.into_iter().take(max_lines).collect::<Vec<_>>().join("\n");
    if more > 0 { body.push_str(&format!("\n[{more} more lines: read them with git diff {range} in {dir}]")); }
    body
}

/// The escorts who may review `me`: the plain escorts first, their leader last.
async fn reviewers(app: &App, me: i64) -> anyhow::Result<Vec<crate::db::Ship>> {
    let mut v: Vec<_> = app.db.lock().await.ships()?.into_iter()
        .filter(|x| x.role.starts_with("escort") && x.id != me).collect();
    v.sort_by_key(|x| x.role != "escort");
    Ok(v)
}

/// Quick review of a step: one escort reads only what was committed since the last checkpoint.
async fn checkpoint(app: Arc<App>, me: crate::db::Ship, op: i64, summary: &str) -> R {
    let base = app.db.lock().await.operation(op).map_err(err)?.ok_or_else(|| err("no operation"))?.workdir;
    let dir = app.worktrees.lock().unwrap().get(&(me.id, op)).cloned().unwrap_or(base.clone());
    let head = git(&dir, &["rev-parse", "HEAD"]).await.ok_or_else(|| err("not a git repository"))?;
    let from = match app.reviewed.lock().await.get(&(me.id, op)).cloned() {
        Some(c) => c,
        None => git(&base, &["rev-parse", "HEAD"]).await.unwrap_or_default(),
    };
    if from == head || from.is_empty() { return Ok(Json(json!({"ok": false, "note": "nothing new committed since the last checkpoint"}))); }
    let reviewer = reviewers(&app, me.id).await.map_err(err)?.into_iter().next().ok_or_else(|| err("no escort in the fleet"))?;
    if !app.allow_chatter(op).await { return Ok(Json(json!({"error": "message or budget limit reached: not reviewed"}))); }
    let range = format!("{from}..{head}");
    let stat = git(&dir, &["diff", "--shortstat", &range]).await.unwrap_or_default();
    let order = format!("STEP REVIEW of @{}: \"{summary}\" ({range}, in {dir})\nHer orders:\n{}\n```diff\n{}\n```\n\
Run your four passes on this delta, then try to disprove each finding yourself. Reply in at most 5 short lines, or \"RAS\".",
        me.name, orders_of(&app, op, &me.name).await, diff_body(&dir, &range, 400).await);
    app.post(op, "system", "text", &format!("🔎 @{} reviews @{}'s step ({}): {summary}", reviewer.name, me.name, stat.trim())).await;
    crate::deliver(app.clone(), reviewer, op, &me.name, &order).await.map_err(err)?;
    app.reviewed.lock().await.insert((me.id, op), head);
    Ok(Json(json!({"ok": true, "note": "Her findings will arrive as a message. Continue meanwhile."})))
}

/// Full review of a ship's branch before it is merged. One escort runs the passes; her report goes to a
/// second one, who did not write the findings, tries to disprove each and sends the survivors to the author.
async fn request_review(app: Arc<App>, me: crate::db::Ship, op: i64, summary: &str) -> R {
    let base = app.db.lock().await.operation(op).map_err(err)?.ok_or_else(|| err("no operation"))?.workdir;
    let dir = app.worktrees.lock().unwrap().get(&(me.id, op)).cloned().unwrap_or(base.clone());
    let head = git(&dir, &["rev-parse", "HEAD"]).await.ok_or_else(|| err("not a git repository"))?;
    let main = git(&base, &["rev-parse", "HEAD"]).await.unwrap_or_default();
    let from = git(&dir, &["merge-base", &main, &head]).await.unwrap_or_default();
    if from.is_empty() || from == head { return Ok(Json(json!({"ok": false, "note": "no commit of yours to review"}))); }
    let mut crew = reviewers(&app, me.id).await.map_err(err)?.into_iter();
    let finder = crew.next().ok_or_else(|| err("no escort in the fleet"))?;
    let Some(judge) = crew.next() else { return Err(err("a full review needs two escorts besides the author")) };
    if !app.allow_chatter(op).await { return Ok(Json(json!({"error": "message or budget limit reached: not reviewed"}))); }
    let range = format!("{from}..{head}");
    let stat = git(&dir, &["diff", "--shortstat", &range]).await.unwrap_or_default();
    let order = format!("FULL REVIEW of @{}: \"{summary}\" ({range}, in {dir})\nHer orders:\n{}\n```diff\n{}\n```\n\
Run your four passes, one after the other. Do not disprove: your report goes to @{}, who will. Start it with exactly\n\
REVIEW of @{} ({range}, in {dir})\nthen a line \"Ordered:\" with what she was asked to do (your reader has not seen it), then one line per finding: \
[pass] file:line, what breaks and when. \"RAS\" if none.",
        me.name, orders_of(&app, op, &me.name).await, diff_body(&dir, &range, 1500).await, judge.name, me.name);
    app.post(op, "system", "text", &format!("🔎 Full review of @{} ({}): @{} runs the passes, @{} tries to disprove the findings.",
        me.name, stat.trim(), finder.name, judge.name)).await;
    // Ordered in the judge's name, so that the finder's report is forwarded to her.
    crate::deliver(app.clone(), finder, op, &judge.name, &order).await.map_err(err)?;
    app.reviewed.lock().await.insert((me.id, op), head);
    Ok(Json(json!({"ok": true, "note": format!("The findings that survive will come from @{}. End your turn now.", judge.name)})))
}
