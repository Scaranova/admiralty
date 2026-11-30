//! Admiralty: a fleet of Claude Code agents, commanded from a chat.

mod agent;
mod db;

use axum::extract::ws::{Message as WsMsg, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use db::Db;
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, Mutex};
use tower_http::services::ServeDir;

pub struct App {
    pub db: Mutex<Db>,
    pub events: broadcast::Sender<String>,
    pub procs: Mutex<HashMap<(i64, i64), mpsc::Sender<String>>>,
    pub states: std::sync::Mutex<HashMap<(i64, i64), (String, String)>>,
    pub home: String,
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

impl App {
    fn emit(&self, v: Value) { let _ = self.events.send(v.to_string()); }

    pub fn state(&self, ship: i64, op: i64, state: &str, detail: &str) {
        self.states.lock().unwrap().insert((ship, op), (state.into(), detail.into()));
        self.emit(json!({"kind": "state", "ship": ship, "op": op, "state": state, "detail": detail}));
    }

    pub async fn post(&self, op: i64, author: &str, kind: &str, body: &str) {
        if let Ok(m) = self.db.lock().await.add_message(op, author, kind, body, now()) {
            self.emit(json!({"kind": "message", "message": m}));
        }
    }
}

type S = State<Arc<App>>;
type R = Result<Json<Value>, (axum::http::StatusCode, String)>;
fn err(e: impl std::fmt::Display) -> (axum::http::StatusCode, String) {
    (axum::http::StatusCode::BAD_REQUEST, e.to_string())
}

async fn snapshot(State(app): S) -> R {
    let db = app.db.lock().await;
    let states: Vec<Value> = app.states.lock().unwrap().iter()
        .map(|((s, o), (st, d))| json!({"ship": s, "op": o, "state": st, "detail": d})).collect();
    Ok(Json(json!({"ships": db.ships().map_err(err)?, "operations": db.operations().map_err(err)?,
                   "states": states, "home": app.home})))
}

async fn messages(State(app): S, Path(op): Path<i64>) -> R {
    Ok(Json(json!(app.db.lock().await.messages(op).map_err(err)?)))
}

#[derive(Deserialize)]
struct NewOp { text: String, workdir: Option<String>, dm: Option<i64> }

/// A new operation from the Admiral's first order, or a private line to one ship.
async fn new_operation(State(app): S, Json(b): Json<NewOp>) -> R {
    let workdir = b.workdir.filter(|w| !w.is_empty()).unwrap_or_else(|| app.home.clone());
    let (id, flagship) = {
        let db = app.db.lock().await;
        let ships = db.ships().map_err(err)?;
        let flag = match b.dm { Some(s) => db.ship(s).map_err(err)?.ok_or_else(|| err("no such ship"))?,
                                None => ships.iter().find(|s| s.role == "flagship").unwrap_or(&ships[0]).clone() };
        let (kind, name) = if b.dm.is_some() { ("dm", flag.name.to_lowercase()) } else { ("op", "new-operation".into()) };
        (db.create_operation(&name, kind, flag.id, &workdir).map_err(err)?, flag)
    };
    app.emit(json!({"kind": "operations"}));
    if b.dm.is_none() {
        app.post(id, "system", "text", &format!("{} takes command of the operation as flagship.", flagship.name)).await;
        let (a, text) = (app.clone(), b.text.clone());
        tokio::spawn(async move {
            if let Some(n) = agent::name_operation(&text).await {
                let _ = a.db.lock().await.rename_operation(id, &n);
                a.emit(json!({"kind": "operations"}));
            }
        });
    }
    order(app, id, b.text).await?;
    Ok(Json(json!({"id": id})))
}

#[derive(Deserialize)]
struct Say { text: String }

async fn say(State(app): S, Path(op): Path<i64>, Json(b): Json<Say>) -> R {
    order(app, op, b.text).await?;
    Ok(Json(json!({"ok": true})))
}

/// The Admiral speaks: @Name reaches that ship, anything else the flagship.
async fn order(app: Arc<App>, op: i64, text: String) -> Result<(), (axum::http::StatusCode, String)> {
    app.post(op, "admiral", "text", &text).await;
    let (target, joined) = {
        let db = app.db.lock().await;
        let o = db.operation(op).map_err(err)?.ok_or_else(|| err("no such operation"))?;
        let ships = db.ships().map_err(err)?;
        let named = ships.iter().find(|s| text.to_lowercase().contains(&format!("@{}", s.name.to_lowercase()))).cloned();
        let t = named.unwrap_or_else(|| ships.iter().find(|s| s.id == o.flagship).unwrap().clone());
        let joined = db.session(t.id, op).map_err(err)?.is_some() || t.id == o.flagship;
        (t, joined)
    };
    if !joined { app.post(op, "system", "text", &format!("{} joins the operation.", target.name)).await; }
    agent::send(app, target, op, "Admiral", &text).await.map_err(err)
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

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let home = std::env::var("ADMIRALTY_WORKDIR").unwrap_or_else(|_| std::env::var("HOME").unwrap());
    let data = std::env::var("ADMIRALTY_DB").unwrap_or_else(|_| "admiralty.db".into());
    let ui = std::env::var("ADMIRALTY_UI").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/ui").into());
    let app = Arc::new(App { db: Mutex::new(Db::open(&data)?), events: broadcast::channel(1024).0,
                             procs: Mutex::default(), states: Default::default(), home });
    let router = Router::new()
        .route("/api/snapshot", get(snapshot))
        .route("/api/operations", post(new_operation))
        .route("/api/operations/{id}/messages", get(messages).post(say))
        .route("/ws", get(ws))
        .fallback_service(ServeDir::new(ui))
        .with_state(app);
    let addr = std::env::var("ADMIRALTY_ADDR").unwrap_or_else(|_| "127.0.0.1:7341".into());
    println!("Admiralty on http://{addr}");
    axum::serve(tokio::net::TcpListener::bind(&addr).await?, router).await?;
    Ok(())
}
