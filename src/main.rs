//! Admiralty: a fleet of Claude Code agents, commanded from a chat.
//!
//!   admiralty            daemon + desktop window
//!   admiralty serve      daemon only
//!   admiralty window     window on a running daemon
//!   admiralty mcp S O    hub MCP server for ship S in operation O (spawned by the daemon)
#![recursion_limit = "256"]

mod agent;
mod attention;
mod caller;
mod chatter;
mod commands;
mod compaction;
mod context;
mod db;
mod decisions;
mod elsewhere;
mod files;
mod night_watch;
mod fleet;
mod guard;
mod knowledge;
mod ladder;
mod lookout;
mod machine;
mod models;
mod named;
mod proof;
mod rest;
mod quick;
mod hub;
mod pause;
mod review;
mod risk;
mod shells;
mod supervision;
mod switches;
mod tokens;
mod verdict;
mod window;

use axum::extract::ws::{Message as WsMsg, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, State};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use db::{Db, Ship};
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::AtomicI64;
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, oneshot, Mutex};
use tower_http::services::ServeDir;

type Key = (i64, i64); // (ship, operation)

pub struct App {
    pub db: Mutex<Db>,
    pub events: broadcast::Sender<String>,
    pub procs: Mutex<HashMap<Key, mpsc::Sender<String>>>,
    pub states: std::sync::Mutex<HashMap<Key, (String, String)>>,
    pub worktrees: std::sync::Mutex<HashMap<Key, String>>,
    pub locks: Mutex<HashMap<String, (String, i64)>>,
    /// Permission requests held: (answer and reason, operation, ship, tool, supervisor who answers, None = the Admiral,
    /// the request as she was given it).
    pub pending: Mutex<HashMap<i64, (oneshot::Sender<(bool, String)>, i64, i64, String, Option<i64>, String)>>,
    /// The flagship's calls held for her own review, and since when: (ship, operation, the call).
    pub self_held: std::sync::Mutex<HashMap<(i64, i64, String), i64>>,
    /// Operations already told that their budget is spent, since the last order of the Admiral.
    pub budget_warned: Mutex<HashSet<i64>>,
    /// Ship-to-ship messages per operation since its last progress (see chatter.rs).
    pub idle_talk: std::sync::Mutex<HashMap<i64, u32>>,
    /// Ships whose question the Admiral has not answered yet.
    pub asked: std::sync::Mutex<std::collections::HashSet<Key>>,
    /// Operations whose flagship awaits the Admiral's answer to a plan: no ship can be engaged there.
    pub held: std::sync::Mutex<std::collections::HashSet<i64>>,
    pub next_id: AtomicI64,
    pub last_text: std::sync::Mutex<(i64, String, bool)>,
    /// Who last gave each ship an order in each operation.
    pub reply_to: std::sync::Mutex<HashMap<Key, String>>,
    /// The shells each ship already ran when those in `reply_to` wrote to her: none of these is their answer.
    pub ran_before: std::sync::Mutex<HashMap<Key, Vec<shells::Shell>>>,
    /// Ships whose current turn answers a message that wants no report; `reply_to` holds again for the next one.
    pub unreported: std::sync::Mutex<HashSet<Key>>,
    /// Ships in the middle of a turn, and what reached them meanwhile (sender, line): handed over together when
    /// the turn ends, instead of being slipped into it, where the newer message overshadowed the older one.
    pub busy: std::sync::Mutex<std::collections::HashSet<Key>>,
    /// When each ship's process last wrote anything, and the turns that broke off (lookout.rs).
    pub signs: std::sync::Mutex<HashMap<Key, std::time::Instant>>,
    pub broken: std::sync::Mutex<HashMap<Key, lookout::Broken>>,
    /// The last calls of each ship in her turn, and what the supervision did (supervision.rs).
    pub acts: std::sync::Mutex<HashMap<Key, std::collections::VecDeque<u64>>>,
    pub watched: std::sync::Mutex<supervision::Log>,
    /// Permission requests by the call they are for, as Claude Code numbers it.
    pub calls: std::sync::Mutex<HashMap<String, i64>>,
    pub inbox: std::sync::Mutex<HashMap<Key, Vec<(String, String)>>>,
    /// Questions whose wake-up is in her process, and not yet seen to be read (decisions.rs), each with the lines that
    /// Claude Code still has to answer itself in front of it.
    pub unread: std::sync::Mutex<HashMap<Key, Vec<(i64, usize)>>>,
    /// Wake-ups that died with a process of hers: the question, and whether it is still to be sent again.
    pub lost: std::sync::Mutex<HashMap<i64, bool>>,
    /// Held while /resume hands the lines of a pause back.
    pub resuming: tokio::sync::Mutex<()>,
    /// The current turn: its last text, the ships it already messaged, and the orders that climbed in it with their authors,
    /// who get no report of it.
    pub turn: std::sync::Mutex<HashMap<Key, (String, std::collections::HashSet<String>, HashMap<i64, String>)>>,
    pub costs: std::sync::Mutex<HashMap<Key, f64>>,
    /// Spent by the one-shot officers of each operation (reviews, recon, council).
    pub one_shot_costs: std::sync::Mutex<HashMap<i64, f64>>,
    pub pids: std::sync::Mutex<HashMap<Key, u32>>,
    /// Messages a one-shot officer wrote in a ship's name: the ship's own session does not know them.
    pub asides: std::sync::Mutex<std::collections::HashSet<i64>>,
    /// Per ship and operation: (context tokens at the first turn, at the last turn).
    pub context: std::sync::Mutex<HashMap<Key, (u64, u64)>>,
    /// The same for the rules of compaction.rs, and what each compaction under way was judged by.
    pub meters: std::sync::Mutex<HashMap<Key, compaction::Meter>>,
    /// Of the turn she is in: her last message and the effort Claude Code logged for it.
    pub ran: std::sync::Mutex<HashMap<Key, (String, Option<String>)>>,
    /// Per model: the effort its turns run at when nobody chose one, as last logged.
    pub defaults: std::sync::Mutex<HashMap<String, String>>,
    pub compacting: std::sync::Mutex<HashMap<Key, (&'static str, compaction::Reading)>>,
    /// Each ship's last compaction in the database, until her next call shows what it left.
    pub compaction_rows: std::sync::Mutex<HashMap<Key, i64>>,
    /// The Admiral's plan usage, as the last claude process reported it: {info, at}.
    pub usage: std::sync::Mutex<Value>,
    /// Set while the fleet is paused, and kept in the database.
    pub paused: std::sync::Mutex<Option<pause::Pause>>,
    /// What each ship was told since her last finished turn: repeated to her after a pause.
    pub orders: std::sync::Mutex<HashMap<Key, Vec<String>>>,
    /// Shells still running after the ships' turns.
    pub shells: std::sync::Mutex<shells::Running>,
    /// Ships whose process holds a timer (CronCreate), which would end with it.
    pub timers: std::sync::Mutex<HashSet<Key>>,
    pub tokens: std::sync::Mutex<tokens::Tokens>,
    /// Where the files handed to the Admiral are kept, beside the database.
    pub files: std::path::PathBuf,
    /// The model each ship's session runs on now, the one asked for her next order.
    pub models: std::sync::Mutex<HashMap<Key, String>>,
    /// The thread each ship's current turn belongs to (see `post`).
    pub threads: std::sync::Mutex<HashMap<Key, i64>>,
    pub wanted: std::sync::Mutex<HashMap<Key, Vec<agent::Wanted>>>,
    /// The model and the effort of the last order she got as a message, off the board, when its author gave them.
    pub given: std::sync::Mutex<HashMap<Key, (Option<String>, Option<String>)>>,
    /// Lines Claude Code answers with a result of its own, not a turn of hers, in the order they were sent.
    pub own_answers: std::sync::Mutex<HashMap<Key, std::collections::VecDeque<agent::Own>>>,
    /// Ships whose order was marked done since their last turn ended.
    pub order_ended: std::sync::Mutex<HashSet<Key>>,
    /// Permission requests put to a supervisor in her current turn, for a text verdict.
    pub to_judge: std::sync::Mutex<HashMap<Key, Vec<verdict::Asked>>>,
    /// Compacted since her last message.
    pub compacted: std::sync::Mutex<HashSet<Key>>,
    /// What each ship was last told of the other operations (see elsewhere.rs).
    pub told: std::sync::Mutex<HashMap<Key, elsewhere::Told>>,
    /// The effort (--effort) set_effort gave a ship, true while no order has asked for another since.
    pub set_efforts: std::sync::Mutex<HashMap<Key, (String, bool)>>,
    /// The effort her session runs at.
    pub thinks: std::sync::Mutex<HashMap<Key, String>>,
    /// The ladder (ladder.rs), kept in memory only. Orders (operation, order) that climbed to their ceiling, until they
    /// are done; and how many full reviews of each had findings.
    pub climbed: std::sync::Mutex<HashSet<(i64, i64)>>,
    pub review_fails: std::sync::Mutex<HashMap<(i64, i64), u32>>,
    /// How many full reviews of each ship are running: they have ended their turn, and their order goes on.
    pub in_review: std::sync::Mutex<HashMap<Key, u32>>,
    /// Step reviews asked for and not settled, in the order they were asked (review.rs).
    pub steps: std::sync::Mutex<Vec<review::Step>>,
    /// The answer to a review on its way to its author: who gets the report she writes after it.
    pub owed: std::sync::Mutex<HashMap<review::Answer, String>>,
    /// Orders closed by another than the ship who had them: (operation, order).
    pub accepted: std::sync::Mutex<HashSet<(i64, i64)>>,
    /// Required on /api/hub: only the hub processes of this daemon's ships know it.
    pub hub_key: String,
    pub home: String,
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

/// Where the daemon listens (ADMIRALTY_ADDR, default loopback only).
pub fn addr() -> String { std::env::var("ADMIRALTY_ADDR").unwrap_or_else(|_| "127.0.0.1:7341".into()) }

/// Where local clients (the window, the ships' hub) reach it: a wildcard bind is reached on loopback,
/// since browsers refuse 0.0.0.0.
pub fn local_addr() -> String {
    let a = addr();
    match a.rsplit_once(':') {
        Some((h, p)) if h == "0.0.0.0" || h == "[::]" || h == "::" => format!("127.0.0.1:{p}"),
        _ => a,
    }
}

/// Desktop notification (best effort), and the optional voice line.
pub fn notify(title: &str, body: &str) {
    if cfg!(test) { return; } // not on the desktop of whoever runs the tests
    let _ = notify_rust::Notification::new().appname("Admiralty").summary(title).body(body).show();
    if let Ok(cmd) = std::env::var("ADMIRALTY_TTS") {
        let _ = std::process::Command::new(cmd).arg(format!("{title}. {body}")).spawn();
    }
}

impl App {
    pub fn emit(&self, v: Value) { let _ = self.events.send(v.to_string()); }

    pub fn set_think(&self, key: Key, think: &str) {
        self.thinks.lock().unwrap().insert(key, think.to_string());
        self.emit(json!({"kind": "think", "ship": key.0, "op": key.1, "think": think}));
    }

    pub fn set_model(&self, key: Key, model: &str) {
        self.models.lock().unwrap().insert(key, model.to_string());
        self.emit(json!({"kind": "model", "ship": key.0, "op": key.1, "model": model}));
    }

    pub fn state(&self, ship: i64, op: i64, state: &str, detail: &str) {
        self.states.lock().unwrap().insert((ship, op), (state.into(), detail.into()));
        self.emit(json!({"kind": "state", "ship": ship, "op": op, "state": state, "detail": detail}));
    }

    /// Claude Code reports the session's running total: keep the latest per ship.
    pub async fn add_cost(&self, ship: i64, op: i64, total_usd: f64) {
        self.costs.lock().unwrap().insert((ship, op), total_usd);
        self.emit(json!({"kind": "cost", "ship": ship, "op": op, "usd": total_usd}));
    }

    /// The plan usage a claude process just reported (rate_limit_event): kept and shown to the Admiral.
    pub fn set_usage(&self, info: Value) {
        self.plan_sample(&info);
        let v = json!({"info": info, "at": now()});
        *self.usage.lock().unwrap() = v.clone();
        self.emit(json!({"kind": "usage", "usage": v}));
    }

    /// One line on the plan usage, for the ships and /status.
    pub fn usage_line(&self) -> String {
        let u = self.usage.lock().unwrap().clone();
        let w = &u["info"]["unifiedWindows"];
        let part = |k: &str, label: &str| w[k]["utilization"].as_f64().map(|x| {
            let left = w[k]["resetsAt"].as_i64().map(|r| (r * 1000 - now()).max(0) / 60000).unwrap_or(0);
            format!("{label} {:.0} % used (resets in {}h{:02})", x * 100.0, left / 60, left % 60)
        });
        let parts: Vec<String> = [part("five_hour", "5-hour window"), part("seven_day", "week")].into_iter().flatten().collect();
        if parts.is_empty() { "unknown yet".into() } else { parts.join(", ") }
    }

    pub fn op_cost(&self, op: i64) -> f64 {
        self.costs.lock().unwrap().iter().filter(|(k, _)| k.1 == op).map(|(_, v)| v).sum::<f64>()
            + self.one_shot_costs.lock().unwrap().get(&op).copied().unwrap_or(0.0)
    }

    /// The operation moved forward: the ships' talk is counted afresh.
    pub fn progress(&self, op: i64) { self.idle_talk.lock().unwrap().remove(&op); }

    /// Counts a ship-to-ship message; returns the reminder to add to it, if one is due.
    async fn count_talk(&self, op: i64) -> String {
        let n = { let mut t = self.idle_talk.lock().unwrap(); let n = t.entry(op).or_default(); *n += 1; *n };
        if chatter::tell_admiral(n) {
            let shown = self.post(op, "system", "text", &format!("💬 {n} messages between ships without a finished order or a committed step. They were reminded to wrap up and go on; have a look if you think they are looping.")).await;
            if shown { notify("The fleet talks a lot", &format!("{n} messages without visible progress. Nothing is stopped.")); }
        }
        chatter::nudge(n).unwrap_or_default()
    }

    /// Ship-to-ship traffic guard: the optional budget of an operation. The number of messages is not limited.
    pub async fn allow_chatter(&self, op: i64) -> bool {
        let budget: f64 = std::env::var("ADMIRALTY_OP_BUDGET_USD").ok().and_then(|v| v.parse().ok()).unwrap_or(f64::MAX);
        let ok = self.op_cost(op) < budget;
        if !ok && self.budget_warned.lock().await.insert(op) {
            self.post(op, "system", "text", "⛔ Budget limit reached: the fleet awaits the Admiral's orders.").await;
        }
        ok
    }

    /// Posts a message. True when its desktop notification may go out: a night watch holds back what does not call the Admiral.
    pub async fn post(&self, op: i64, author: &str, kind: &str, body: &str) -> bool {
        // Order board lines: the page's board follows.
        if author == "system" && ["📋", "✅", "▶ Order", "🔁"].iter().any(|p| body.starts_with(p)) { self.emit(json!({"kind": "tasks", "op": op})); }
        // A ship's message joins the thread of her current order; the first one of a turn the Admiral
        // started opens a thread. Questions and permission requests stay out: they wait for the Admiral.
        let ship = author.parse::<i64>().ok().filter(|_| !["question", "permission"].contains(&kind));
        let thread = ship.and_then(|s| self.threads.lock().unwrap().get(&(s, op)).copied()).unwrap_or(0);
        let mut may_notify = true;
        if let Ok(m) = self.db.lock().await.add_message(op, author, kind, body, now(), thread) {
            if let (Some(s), 0, "text") = (ship, thread, kind) { self.threads.lock().unwrap().insert((s, op), m.id); }
            may_notify = m.calls != Some(false);
            self.emit(json!({"kind": "message", "message": m}));
        }
        may_notify
    }

    /// A line of the daemon's about something a ship did: in her thread, if she is in one.
    pub async fn post_by(&self, op: i64, ship: i64, body: &str) {
        if body.starts_with(['📋', '✅', '🔁']) { self.emit(json!({"kind": "tasks", "op": op})); }
        let thread = self.threads.lock().unwrap().get(&(ship, op)).copied().unwrap_or(0);
        if let Ok(m) = self.db.lock().await.add_message(op, "system", "text", body, now(), thread) {
            self.emit(json!({"kind": "message", "message": m}));
        }
    }

    /// The answer of a one-shot officer, shown under a ship's name.
    pub async fn post_aside(&self, op: i64, ship: i64, body: &str) {
        if let Ok(m) = self.db.lock().await.add_message(op, &ship.to_string(), "text", body, now(), 0) {
            self.asides.lock().unwrap().insert(m.id);
            self.emit(json!({"kind": "message", "message": m}));
        }
    }
}

/// Hand a message to a ship in an operation; she joins it first if she is new there.
/// Boxed and Send: ships deliver to ships from inside their own event loop (a cycle).
pub fn deliver(app: Arc<App>, to: Ship, op: i64, from: &str, text: &str)
    -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>> {
    let (from, text) = (from.to_string(), text.to_string());
    Box::pin(async move {
        let (o, joined, caller) = {
            let db = app.db.lock().await;
            let o = db.operation(op)?.ok_or_else(|| anyhow::anyhow!("no such operation"))?;
            if o.kind == "dm" && o.flagship != to.id { anyhow::bail!("a direct line admits no other ship"); }
            let joined = db.session(to.id, op)?.is_some() || app.procs.lock().await.contains_key(&(to.id, op))
                || o.flagship == to.id;
            let flag = db.ship(o.flagship)?.map(|s| s.name).unwrap_or_default();
            (o, joined, if from == "Admiral" { flag } else { from.clone() })
        };
        if !joined {
            app.post(op, "system", "text", &format!("@{caller} calls in @{} ({}) as reinforcement.", to.name, to.class.to_lowercase())).await;
        }
        let raw = text.clone();
        // A newcomer gets the situation instead of the whole history; the others, what was said since their last message.
        let mut text = agent::with_context(&context::for_delivery(&app, &to, &o, joined, &from, &text).await?, &from, &text);
        if to.id == o.flagship && raw.starts_with("Report:") {
            let sender = app.db.lock().await.ships()?.into_iter().find(|s| s.name == from);
            if let Some(sender) = sender {
                let tasks = agent::board_if_idle(&app, &sender, op).await;
                text += &agent::close_hint(&*app.db.lock().await, &tasks, &o, &to, &from, &raw);
            }
        }
        if from != "Admiral" { text += &app.count_talk(op).await; }
        agent::send(app, to, op, &from, &text).await
    })
}

pub type S = State<Arc<App>>;
pub type R = Result<Json<Value>, (axum::http::StatusCode, String)>;
pub fn err(e: impl std::fmt::Display) -> (axum::http::StatusCode, String) {
    (axum::http::StatusCode::BAD_REQUEST, e.to_string())
}

/// The running program's own name for itself, shown at the foot of the sidebar and by /status. The page is read from disk
/// and can be newer than the program, so it never writes a version of its own.
pub fn version() -> String {
    label(env!("CARGO_PKG_VERSION"), option_env!("ADMIRALTY_COMMIT"), switches::on(switches::LADDER))
}

fn label(version: &str, commit: Option<&str>, ladder: bool) -> String {
    let commit = commit.map(|c| format!(" · {c}")).unwrap_or_default();
    format!("Admiralty {version}{commit}{}", if ladder { " · flexible effort on" } else { "" })
}

#[cfg(test)]
mod version_tests {
    #[test]
    fn the_label_names_the_version_the_commit_if_known_and_flexible_effort() {
        assert_eq!(super::label("1.2.1", Some("5d38e34"), false), "Admiralty 1.2.1 · 5d38e34");
        assert_eq!(super::label("1.2.1", Some("5d38e34+"), true), "Admiralty 1.2.1 · 5d38e34+ · flexible effort on");
        assert_eq!(super::label("1.2.1", None, false), "Admiralty 1.2.1");
    }
}

async fn snapshot(State(app): S) -> R {
    let db = app.db.lock().await;
    let states: Vec<Value> = app.states.lock().unwrap().iter()
        .map(|((s, o), (st, d))| json!({"ship": s, "op": o, "state": st, "detail": d})).collect();
    let worktrees: Vec<Value> = app.worktrees.lock().unwrap().iter()
        .map(|((s, o), d)| json!({"ship": s, "op": o, "dir": d})).collect();
    let costs: Vec<Value> = app.costs.lock().unwrap().iter()
        .map(|((s, o), u)| json!({"ship": s, "op": o, "usd": u})).collect();
    let service: HashMap<String, i64> = db.service().map_err(err)?.into_iter().collect();
    let briefs: HashMap<String, String> = db.operations().map_err(err)?.into_iter()
        .filter_map(|o| db.brief(o.id).ok().filter(|b| !b.is_empty()).map(|b| (o.id.to_string(), b))).collect();
    Ok(Json(json!({"ships": db.ships().map_err(err)?, "operations": db.operations().map_err(err)?, "briefs": briefs,
                   "states": states, "worktrees": worktrees, "costs": costs, "one_shot_costs": *app.one_shot_costs.lock().unwrap(), "service": service, "home": app.home, "usage": *app.usage.lock().unwrap(), "paused": app.paused_at(), "night_watch_plans": night_watch::snapshot(&db), "thinks": app.thinks.lock().unwrap().iter().map(|((s, o), t)| json!({"ship": s, "op": o, "think": t})).collect::<Vec<_>>(), "models": app.models.lock().unwrap().iter().map(|((s, o), m)| json!({"ship": s, "op": o, "model": m})).collect::<Vec<_>>(), "troubles": supervision::troubles(&app).into_iter().map(|((s, o), t)| json!({"ship": s, "op": o, "trouble": t})).collect::<Vec<_>>(), "shells": app.running(), "tokens": app.tokens_snapshot(), "version": version()})))
}

/// Asks the plan usage with the cheapest possible call (Haiku, one word, no tools, no MCP).
pub async fn probe_usage(app: Arc<App>) {
    let out = tokio::process::Command::new("claude")
        .args(["-p", "ok", "--model", "haiku", "--output-format", "stream-json", "--verbose", "--tools", "",
               "--strict-mcp-config", "--no-session-persistence"])
        .current_dir(std::env::temp_dir()).stdin(std::process::Stdio::null()).output().await;
    let Ok(out) = out else { return };
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            if v["type"] == "rate_limit_event" { app.set_usage(v["rate_limit_info"].clone()); }
            if v["type"] == "result" { app.record(0, 0, "usage", false, &v).await; }
        }
    }
}

async fn refresh_usage(State(app): S) -> R {
    tokio::spawn(probe_usage(app));
    Ok(Json(json!({"ok": true})))
}

async fn messages(State(app): S, Path(op): Path<i64>) -> R {
    Ok(Json(json!(app.db.lock().await.messages(op).map_err(err)?)))
}

async fn tasks(State(app): S, Path(op): Path<i64>) -> R {
    Ok(Json(json!(app.db.lock().await.tasks(op).map_err(err)?)))
}

/// Every ship's model and effort in an operation (0: none yet), whether or not they differ from her own.
async fn levels(State(app): S, Path(op): Path<i64>) -> R {
    let db = app.db.lock().await;
    let mut v = vec![];
    for s in db.ships().map_err(err)? {
        let (model, think) = agent::levels(&app, &db, &s, op).map_err(err)?;
        v.push(json!({"ship": s.id, "model": model, "think": think}));
    }
    Ok(Json(json!(v)))
}

#[derive(Deserialize)]
struct NewOp { text: String, workdir: Option<String>, dm: Option<i64> }

/// A new operation from the Admiral's first order, or a private line to one ship.
async fn new_operation(State(app): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, Json(b): Json<NewOp>) -> R {
    if let Some((name, args)) = commands::split(&b.text) {
        if let Some(r) = commands::barred(&app, &name, peer).await { return Ok(Json(r)); }
        // A command typed on a direct line not opened yet: the line is opened, the command runs in it.
        let op = match b.dm { Some(_) => Some(channel_for(&app, b.workdir.clone(), b.dm).await.map_err(err)?), None => None };
        let mut r = commands::run(app, &name, &args, op, b.workdir).await.map_err(err)?;
        if r["id"].is_null() { r["id"] = json!(op); }
        return Ok(Json(r));
    }
    let id = open_operation(app.clone(), &b.text, b.workdir, b.dm, None, None, "Admiral").await.map_err(err)?;
    Ok(Json(json!({"id": id})))
}

/// Open an operation (or a direct line when `dm` names a ship) and deliver its first order.
pub async fn open_operation(app: Arc<App>, text: &str, workdir: Option<String>, dm: Option<i64>,
                            name: Option<String>, flagship: Option<String>, from: &str) -> anyhow::Result<i64> {
    let id = match dm {
        Some(_) => channel_for(&app, workdir, dm).await?,
        None => new_channel(&app, workdir, None, name, flagship, text).await?,
    };
    order_from(app, id, text.to_string(), from).await.map_err(|e| anyhow::anyhow!(e.1))?;
    Ok(id)
}

/// The direct line of a ship, opened if it is the first time.
async fn channel_for(app: &Arc<App>, workdir: Option<String>, dm: Option<i64>) -> anyhow::Result<i64> {
    let existing = app.db.lock().await.operations()?.into_iter().find(|o| o.kind == "dm" && Some(o.flagship) == dm);
    match existing { Some(o) => Ok(o.id), None => new_channel(app, workdir, dm, None, None, "").await }
}

/// Create a channel, without any order yet. An operation given no name is named after `title`.
pub async fn new_channel(app: &Arc<App>, workdir: Option<String>, dm: Option<i64>, name: Option<String>,
                         flagship: Option<String>, title: &str) -> anyhow::Result<i64> {
    let workdir = workdir.filter(|w| !w.is_empty()).unwrap_or_else(|| app.home.clone());
    let (id, flagship) = {
        let db = app.db.lock().await;
        let ships = db.ships()?;
        let wanted = flagship.map(|f| f.trim_start_matches('@').to_lowercase());
        let flag = match dm {
            Some(s) => db.ship(s)?.ok_or_else(|| anyhow::anyhow!("no such ship"))?,
            None => ships.iter().find(|s| Some(s.name.to_lowercase()) == wanted)
                .or_else(|| ships.iter().find(|s| s.role == "flagship")).unwrap_or(&ships[0]).clone(),
        };
        let given = name.map(|n| elsewhere::name(&n)).filter(|n| !n.is_empty());
        let (kind, name) = if dm.is_some() { ("dm", flag.name.to_lowercase()) }
                           else { ("op", given.clone().unwrap_or_else(|| "new-operation".into())) };
        let id = db.create_operation(&name, kind, flag.id, &workdir)?;
        (id, (flag, given.is_some()))
    };
    let (flagship, named) = flagship;
    app.emit(json!({"kind": "operations"}));
    if dm.is_none() {
        app.post(id, "system", "text", &format!("{} hoists her flag: she commands the operation.", flagship.name)).await;
        let (a, text) = (app.clone(), title.to_string());
        if !named { tokio::spawn(async move {
            if let Some(n) = agent::name_operation(&a, id, &text).await {
                let _ = a.db.lock().await.rename_operation(id, &n);
                a.emit(json!({"kind": "operations"}));
            }
        }); }
    }
    Ok(id)
}

#[derive(Deserialize)]
struct Say { text: String }

async fn say(State(app): S, Path(op): Path<i64>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Json(b): Json<Say>) -> R {
    if let Some((name, args)) = commands::split(&b.text) {
        if let Some(r) = commands::barred(&app, &name, peer).await { return Ok(Json(r)); }
        return Ok(Json(commands::run(app, &name, &args, Some(op), None).await.map_err(err)?));
    }
    order_from(app, op, b.text, "Admiral").await?;
    Ok(Json(json!({"ok": true})))
}

async fn command_list() -> Json<Value> { Json(commands::list()) }

/// An order into an operation, from the Admiral or from a ship of another operation.
/// @Name reaches that ship, anything else the flagship.
pub async fn order_from(app: Arc<App>, op: i64, text: String, from: &str) -> Result<(), (axum::http::StatusCode, String)> {
    give_order(app, op, &text, &text, from, None).await
}

/// `shown` is what the chat displays (nothing when empty), `sent` what the ship receives; `to` overrides the routing.
pub async fn give_order(app: Arc<App>, op: i64, shown: &str, sent: &str, from: &str, to: Option<i64>)
    -> Result<(), (axum::http::StatusCode, String)> {
    if from == "Admiral" {
        app.budget_warned.lock().await.remove(&op);
        app.progress(op);
        app.held.lock().unwrap().remove(&op);
    }
    let author = if from == "Admiral" { "admiral".to_string() } else {
        app.db.lock().await.ships().map_err(err)?.into_iter().find(|s| s.name == from).map(|s| s.id.to_string()).unwrap_or("system".into())
    };
    if !shown.is_empty() { app.post(op, &author, "text", shown).await; }
    let mut not_called = vec![];
    // What the flagship is told when she gets a message only because someone named in it was not called.
    let mut copy: Option<(i64, String)> = None;
    let targets: Vec<Ship> = {
        let db = app.db.lock().await;
        let o = db.operation(op).map_err(err)?.ok_or_else(|| err("no such operation"))?;
        let ships = db.ships().map_err(err)?;
        let lower = shown.to_lowercase();
        // On a direct line the @ calls nobody: the line is the Admiral's and one ship's.
        let only_called = switches::on(switches::NAMED_NO_START).then(|| {
            let names: Vec<String> = ships.iter().map(|s| s.name.clone()).collect();
            let called = named::called(shown, &names, from == "Admiral");
            if to.is_none() && o.kind != "dm" { not_called = named::all(shown, &names).into_iter().filter(|n| !called.contains(n)).collect(); }
            called
        });
        let named: Vec<Ship> = if let Some(t) = to { ships.iter().filter(|s| s.id == t).cloned().collect() } else if o.kind == "dm" { vec![] } else if let Some(c) = &only_called {
            ships.iter().filter(|s| c.contains(&s.name.to_lowercase())).cloned().collect() } else {
            ships.iter().filter(|s| lower.contains(&format!("@{}", s.name.to_lowercase()))).cloned().collect() };
        let mut targets = named;
        let flag = ships.iter().find(|s| s.id == o.flagship).unwrap();
        if targets.is_empty() { targets = vec![flag.clone()]; }
        // Someone named got no order: "Have @Mutsu build it. @Atago reviews it" must not leave the build to nobody.
        not_called.retain(|n| !targets.iter().any(|t| t.name.to_lowercase() == *n));
        if !not_called.is_empty() && !targets.iter().any(|t| t.id == flag.id) {
            not_called.retain(|n| flag.name.to_lowercase() != *n);
            let list = |v: Vec<&str>| v.iter().map(|n| format!("@{n}")).collect::<Vec<_>>().join(", ");
            let got = list(targets.iter().map(|t| t.name.as_str()).collect());
            let rest = list(ships.iter().filter(|s| not_called.contains(&s.name.to_lowercase())).map(|s| s.name.as_str()).collect());
            let rest = if rest.is_empty() { rest } else { format!(" Named but not called: {rest}.") };
            copy = Some((flag.id, format!("\n\n[Also sent to {got}.{rest} You have it as flagship: give what nobody else has to a ship, repeat nothing of theirs.]")));
            targets.push(flag.clone());
        }
        targets
    };
    if !not_called.is_empty() && from == "Admiral" {
        let names: Vec<String> = app.db.lock().await.ships().map_err(err)?.into_iter().filter(|s| not_called.contains(&s.name.to_lowercase())).map(|s| s.name).collect();
        app.post(op, "system", "text", &format!("💤 Named, not called: {}. Begin a line with @Name to call a ship.", names.join(", "))).await;
    }
    for t in targets {
        let sent = match &copy { Some((id, note)) if *id == t.id => format!("{sent}{note}"), _ => sent.to_string() };
        let sent = if from == "Admiral" { decisions::answered(&app, &t, op, &sent).await } else { sent };
        deliver(app.clone(), t, op, from, &sent).await.map_err(err)?;
    }
    Ok(())
}

/// Delete: stop the operation's ships and remove it with its conversation.
/// Worktrees and their branches are kept: committed work is never thrown away here.
/// The Admiral stores an operation in a folder ("" takes it out).
async fn folder(State(app): S, Path(op): Path<i64>, Json(b): Json<Value>) -> R {
    app.db.lock().await.set_folder(op, b["folder"].as_str().unwrap_or("")).map_err(err)?;
    app.emit(json!({"kind": "operations"}));
    Ok(Json(json!({"ok": true})))
}

async fn delete(State(app): S, Path(op): Path<i64>) -> R {
    remove_operation(&app, op).await.map_err(err)?;
    Ok(Json(json!({"ok": true})))
}

pub async fn remove_operation(app: &App, op: i64) -> anyhow::Result<()> {
    stop_ships(app, op).await?;
    app.forget_files(op).await;
    app.db.lock().await.delete_operation(op)?;
    ladder::forget(app, op);
    review::forget(app, op);
    app.worktrees.lock().unwrap().retain(|k, _| k.1 != op);
    app.emit(json!({"kind": "operations"}));
    Ok(())
}

pub async fn stop_ships(app: &App, op: i64) -> anyhow::Result<()> {
    app.forget_paused(op, None).await;
    decisions::close(app, op, None).await;
    let ships = app.db.lock().await.session_ships(op)?;
    let running: Vec<i64> = app.procs.lock().await.keys().filter(|k| k.1 == op).map(|k| k.0).collect();
    for s in ships.into_iter().chain(running) {
        let pid = app.pids.lock().unwrap().remove(&(s, op));
        if let Some(pid) = pid { let _ = tokio::process::Command::new("kill").arg(pid.to_string()).status().await; }
        app.procs.lock().await.remove(&(s, op));
        app.inbox.lock().unwrap().remove(&(s, op));  // stopped on purpose: nothing waits for her
        app.broken.lock().unwrap().remove(&(s, op));
        review::forget_steps(app, (s, op));
        app.wanted.lock().unwrap().remove(&(s, op));
        app.given.lock().unwrap().remove(&(s, op));
        app.meters.lock().unwrap().remove(&(s, op));
        app.told.lock().unwrap().remove(&(s, op));
        app.states.lock().unwrap().remove(&(s, op));
        app.asked.lock().unwrap().remove(&(s, op));
        app.costs.lock().unwrap().remove(&(s, op));
    }
    app.drop_requests(op, None).await;
    app.attention_changed();
    Ok(())
}

/// Clear: stop the operation's ships and forget its conversation (messages, orders, sessions).
async fn clear(State(app): S, Path(op): Path<i64>) -> R {
    clear_operation(&app, op).await.map_err(err)?;
    Ok(Json(json!({"ok": true})))
}

pub async fn clear_operation(app: &App, op: i64) -> anyhow::Result<()> {
    stop_ships(app, op).await?;
    app.forget_files(op).await;
    app.db.lock().await.clear_operation(op)?;
    ladder::forget(app, op);
    review::forget(app, op);
    app.budget_warned.lock().await.remove(&op);
    app.progress(op);
    app.held.lock().unwrap().remove(&op);
    app.post(op, "system", "text", "🧹 Log cleared: the ships start this operation afresh.").await;
    app.emit(json!({"kind": "reload", "op": op}));
    Ok(())
}

/// Compact: each ship of the operation summarises her own context (Claude Code's /compact),
/// keeping the thread but shrinking what every later turn costs.
async fn compact(State(app): S, Path(op): Path<i64>) -> R {
    Ok(Json(json!({"ok": compact_operation(&app, op).await.map_err(err)?})))
}

/// False when no ship has a context here.
pub async fn compact_operation(app: &Arc<App>, op: i64) -> anyhow::Result<bool> {
    let ships: Vec<Ship> = {
        let db = app.db.lock().await;
        let ids = db.session_ships(op)?;
        db.ships()?.into_iter().filter(|s| ids.contains(&s.id)).collect()
    };
    if ships.is_empty() { return Ok(false); }
    let names: Vec<String> = ships.iter().map(|s| s.name.clone()).collect();
    app.post(op, "system", "text", &format!("🗜 Compacting the context of {}.", names.join(", "))).await;
    for s in ships { agent::compact(app, &s, op, "asked").await?; }
    Ok(true)
}

/// Recall a ship to port: stop her process now; her session resumes on the next order.
async fn recall(State(app): S, Path((op, ship)): Path<(i64, i64)>) -> R {
    recall_ship(app, op, ship, "the Admiral").await
}

pub async fn recall_ship(app: Arc<App>, op: i64, ship: i64, by: &str) -> R {
    app.forget_paused(op, Some(ship)).await;
    decisions::close(&app, op, Some(ship)).await;
    let pid = app.pids.lock().unwrap().remove(&(ship, op));
    if let Some(pid) = pid { let _ = tokio::process::Command::new("kill").arg(pid.to_string()).status().await; }
    app.procs.lock().await.remove(&(ship, op));
    app.inbox.lock().unwrap().remove(&(ship, op));  // stopped on purpose: nothing waits for her
    app.broken.lock().unwrap().remove(&(ship, op));
    review::forget_steps(&app, (ship, op));
    app.wanted.lock().unwrap().remove(&(ship, op));
    app.given.lock().unwrap().remove(&(ship, op));
    app.drop_requests(op, Some(ship)).await;
    // No process whose end would say it: her question outlived a pause.
    if pid.is_none() && app.states.lock().unwrap().contains_key(&(ship, op)) { app.state(ship, op, "docked", ""); }
    app.answered((ship, op));  // nor does she wait for the Admiral any more
    app.told.lock().unwrap().remove(&(ship, op));  // she may not have read it
    let name = app.db.lock().await.ship(ship).map_err(err)?.map(|s| s.name).unwrap_or_default();
    app.post(op, "system", "text", &format!("⚓ {name} recalled to port by {by}.")).await;
    Ok(Json(json!({"ok": pid.is_some()})))
}

async fn ws(State(app): S, up: WebSocketUpgrade) -> impl IntoResponse {
    up.on_upgrade(move |sock: WebSocket| async move {
        let (mut tx, _) = sock.split();
        let mut rx = app.events.subscribe();
        while let Ok(ev) = rx.recv().await {
            if tx.send(WsMsg::Text(ev.into())).await.is_err() { break; }
        }
    })
}

/// The office asks for a model of the Admiral's own for every ship: none is the usual answer, not an error
/// for the browser to report.
async fn absent_model(req: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    use axum::{http::StatusCode, response::IntoResponse};
    let path = req.uri().path();
    let model = path.starts_with("/models/") && path.ends_with(".glb");
    let response = next.run(req).await;
    if model && response.status() == StatusCode::NOT_FOUND { StatusCode::NO_CONTENT.into_response() } else { response }
}

/// Only our own pages may frame ours: another site must not lay its own over the permission buttons.
fn no_framing<S: Clone + Send + Sync + 'static>(router: Router<S>) -> Router<S> {
    use axum::http::{header, HeaderValue};
    use tower_http::set_header::SetResponseHeaderLayer;
    router
        // Appended: a picture served with its own sandbox policy keeps it, and the browser applies both.
        .layer(SetResponseHeaderLayer::appending(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("frame-ancestors 'self'")))
        .layer(SetResponseHeaderLayer::overriding(header::X_FRAME_OPTIONS, HeaderValue::from_static("SAMEORIGIN")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    #[tokio::test]
    async fn a_missing_model_is_empty_not_an_error() {
        let router: Router = Router::new().layer(axum::middleware::from_fn(absent_model));
        let status = |path: &str| router.clone().oneshot(axum::http::Request::get(path).body(axum::body::Body::empty()).unwrap());
        assert_eq!(status("/models/yamato.glb").await.unwrap().status(), 204);
        assert_eq!(status("/office/missing.js").await.unwrap().status(), 404);
    }

    #[tokio::test]
    async fn framing_policy_keeps_the_handlers_own_policy() {
        use axum::http::header::{CONTENT_SECURITY_POLICY as CSP, X_FRAME_OPTIONS};
        let sandbox = "default-src 'none'; sandbox";
        let router: Router = no_framing(Router::new().route("/", get(move || async move { ([(CSP, sandbox)], "picture") })));
        let r = router.oneshot(axum::http::Request::new(axum::body::Body::empty())).await.unwrap();
        let csp: Vec<_> = r.headers().get_all(CSP).iter().collect();
        assert_eq!(csp, [sandbox, "frame-ancestors 'self'"]);
        assert_eq!(r.headers()[X_FRAME_OPTIONS], "SAMEORIGIN");
    }
}

/// The daemon's state over the database at `data`.
fn open_app(data: &str, home: String) -> anyhow::Result<Arc<App>> {
    let db = Db::open(data)?;
    // Requests left unanswered by an earlier run: their ships are gone, their buttons must not answer new ones.
    db.expire_permissions()?;
    let paused = db.pause()?.and_then(|b| serde_json::from_str(&b).map_err(|e| eprintln!("the saved pause cannot be read: {e}")).ok());
    // next_id starts at the clock: permission numbers never repeat those of an earlier run.
    let app = Arc::new(App {
        paused: std::sync::Mutex::new(paused), orders: Default::default(), db: Mutex::new(db), events: broadcast::channel(1024).0, procs: Mutex::default(),
        states: Default::default(), worktrees: Default::default(), locks: Mutex::default(),
        pending: Mutex::default(), self_held: Default::default(), budget_warned: Mutex::default(), idle_talk: Default::default(), next_id: AtomicI64::new(now()), held: Default::default(), asked: Default::default(), last_text: Default::default(), reply_to: Default::default(), ran_before: Default::default(), unreported: Default::default(), busy: Default::default(), signs: Default::default(), broken: Default::default(), acts: Default::default(), watched: Default::default(), calls: Default::default(), inbox: Default::default(), unread: Default::default(), lost: Default::default(), resuming: Default::default(), turn: Default::default(),
        costs: Default::default(), one_shot_costs: Default::default(), pids: Default::default(), asides: Default::default(), context: Default::default(), meters: Default::default(), ran: Default::default(), defaults: Default::default(), compacting: Default::default(), compaction_rows: Default::default(), usage: Default::default(), shells: Default::default(), timers: Default::default(), tokens: Default::default(),
        files: std::path::Path::new(&data).with_file_name("files"), hub_key: guard::new_key(), models: Default::default(), threads: Default::default(), wanted: Default::default(), given: Default::default(), own_answers: Default::default(), to_judge: Default::default(), order_ended: Default::default(), compacted: Default::default(), told: Default::default(), set_efforts: Default::default(), thinks: Default::default(), climbed: Default::default(), review_fails: Default::default(), in_review: Default::default(), steps: Default::default(), owed: Default::default(), accepted: Default::default(), home,
    });
    Ok(app)
}

async fn serve() -> anyhow::Result<()> {
    // First of all: when another daemon runs, stop here, before the database it works on is touched.
    let listener = tokio::net::TcpListener::bind(addr()).await?;
    let home = std::env::var("ADMIRALTY_WORKDIR").unwrap_or_else(|_| std::env::var("HOME").unwrap());
    let data = std::env::var("ADMIRALTY_DB").unwrap_or_else(|_| {
        let d = format!("{}/.local/share/admiralty", std::env::var("HOME").unwrap());
        let _ = std::fs::create_dir_all(&d);
        format!("{d}/admiralty.db")
    });
    let ui = std::env::var("ADMIRALTY_UI").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/ui").into());
    let app = open_app(&data, home)?;
    #[cfg(not(test))]
    shells::stop_orphans().await;
    supervision::restore(&app).await;
    tokio::spawn(supervision::journal(app.clone()));
    tokio::spawn(supervision::keep(app.clone()));
    tokio::spawn(probe_usage(app.clone()));
    tokio::spawn(shells::watch(app.clone()));
    tokio::spawn(rest::watch(app.clone()));
    // Questions asked before a restart still wait for him.
    let questions = app.db.lock().await.questions()?;
    // Who had ordered the work: her report after deciding goes there.
    for q in questions.iter().filter(|q| !q.reply_to.is_empty()) { app.reply_to.lock().unwrap().insert((q.ship, q.op), q.reply_to.clone()); }
    let (unread, open): (Vec<_>, Vec<_>) = questions.into_iter().partition(|q| q.sent);
    for q in open {
        app.asked.lock().unwrap().insert((q.ship, q.op));
        app.state(q.ship, q.op, "waiting", "question to the Admiral");
    }
    tokio::spawn(decisions::watch(app.clone(), unread));
    let router = Router::new()
        .route("/api/snapshot", get(snapshot))
        .route("/api/usage/refresh", post(refresh_usage))
        .route("/api/machine", get(machine::machine))
        .route("/api/attention", get(attention::attention))
        .route("/api/commands", get(command_list))
        .route("/api/operations", post(new_operation))
        .route("/api/operations/{id}/messages", get(messages).post(say))
        .route("/api/operations/{id}/tasks", get(tasks))
        .route("/api/operations/{id}/levels", get(levels))
        .route("/api/operations/{id}/tasks/{task}", post(fleet::admiral_task))
        .route("/api/operations/{id}/merge/{ship}", post(fleet::merge))
        .route("/api/permissions/{id}", post(fleet::decide))
        .route("/api/operations/{id}/recall/{ship}", post(recall))
        .route("/api/operations/{id}/clear", post(clear))
        .route("/api/operations/{id}/delete", post(delete))
        .route("/api/operations/{id}/folder", post(folder))
        .route("/api/operations/{id}/pins", get(fleet::pins))
        .route("/api/operations/{id}/pins/{msg}", post(fleet::admiral_pin))
        .route("/api/operations/{id}/compact", post(compact))
        .route("/api/night-watch-plan/close", post(night_watch::close))
        .route("/api/night-watch-plans", get(night_watch::list))
        .route("/api/files/{id}", get(files::download))
        .route("/api/hub/{tool}", post(fleet::hub))
        .route("/ws", get(ws))
        // The UI is read from disk: never let the window keep an old copy.
        .fallback_service(tower::ServiceBuilder::new()
            .layer(tower_http::set_header::SetResponseHeaderLayer::overriding(
                axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store")))
            .service(ServeDir::new(ui)))
        .layer(axum::middleware::from_fn(absent_model))
        .layer(axum::middleware::from_fn_with_state(app.clone(), guard::guard));
    let router = no_framing(router).with_state(app);
    println!("Admiralty listening on {} (local: http://{})", addr(), local_addr());
    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let rt = || tokio::runtime::Runtime::new();
    match args.get(1).map(String::as_str) {
        Some("mcp") => { hub::run(args[2].parse()?, args[3].parse()?); Ok(()) }
        Some("serve") => { caller::mark_daemon(); rt()?.block_on(serve()) }
        Some("window") => window::open(),
        _ => {
            // Daemon on a background runtime, window on the main thread (GTK wants it).
            caller::mark_daemon();
            std::thread::spawn(move || { if let Err(e) = rt().unwrap().block_on(serve()) { eprintln!("daemon: {e}"); } });
            std::thread::sleep(std::time::Duration::from_millis(300));
            window::open()
        }
    }
}
