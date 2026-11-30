//! One `claude` process per (ship, operation), driven in stream-json mode.
//! Raw JSON never reaches the chat: text becomes messages, tool calls become
//! short activity lines, and the event flow drives the ship's state.

use crate::App;
use crate::db::Ship;
use serde_json::{json, Value};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

const RULES: &str = "You are a ship girl of the Admiral's fleet, named after a real WWII ship, working through Claude Code \
on the Admiral's machine. Fleet roles: the flagship plans and assigns; battleships are the main force (heavy work); \
cruisers escort them (review, tests); destroyers scout and run errands; carriers are called in for hard reasoning. \
Light naval flavour only (sortie, flagship, escort, standby, mission complete...), at most a touch per message; \
never let it change the quality, rigour or honesty of your work. Reply in the Admiral's language. \
Keep chat messages short and useful: decisions, results, questions, handoffs. No small talk.";

pub fn system_prompt(ship: &Ship, op_name: &str) -> String {
    format!("{RULES}\nYou are {} ({}), role: {}. Personality: {}\nCurrent operation: #{}.\n\
Messages are prefixed with their sender, e.g. [Admiral] or [Kaede].",
            ship.name, ship.class, ship.role, ship.persona, op_name)
}

/// Send a line to the ship's process in this operation, starting it if needed.
pub async fn send(app: Arc<App>, ship: Ship, op: i64, from: &str, text: &str) -> anyhow::Result<()> {
    let key = (ship.id, op);
    let existing = app.procs.lock().await.get(&key).cloned();
    let tx = match existing {
        Some(tx) if !tx.is_closed() => tx,
        _ => spawn(app.clone(), ship.clone(), op).await?,
    };
    let line = json!({"type": "user", "message": {"role": "user",
        "content": [{"type": "text", "text": format!("[{from}] {text}")}]}});
    tx.send(line.to_string()).await?;
    app.state(ship.id, op, "thinking", "");
    Ok(())
}

async fn spawn(app: Arc<App>, ship: Ship, op: i64) -> anyhow::Result<mpsc::Sender<String>> {
    let (operation, resume) = {
        let db = app.db.lock().await;
        (db.operation(op)?.ok_or_else(|| anyhow::anyhow!("no operation {op}"))?, db.session(ship.id, op)?)
    };
    let mut cmd = Command::new("claude");
    cmd.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
              "--model", &ship.model, "--permission-mode", &ship.permission_mode,
              "--append-system-prompt", &system_prompt(&ship, &operation.name)]);
    if let Some(sid) = &resume { cmd.args(["--resume", sid]); }
    cmd.current_dir(&operation.workdir)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let mut child = cmd.spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, mut rx) = mpsc::channel::<String>(32);
    app.procs.lock().await.insert((ship.id, op), tx.clone());

    tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            if stdin.write_all(format!("{line}\n").as_bytes()).await.is_err() { break; }
        }
    });

    let reader_app = app.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            if let Ok(v) = serde_json::from_str::<Value>(&l) { handle(&reader_app, &ship, op, &v).await; }
        }
        let _ = child.wait().await;
        reader_app.procs.lock().await.remove(&(ship.id, op));
        reader_app.state(ship.id, op, "docked", "");
    });
    Ok(tx)
}

async fn handle(app: &App, ship: &Ship, op: i64, v: &Value) {
    match v["type"].as_str() {
        Some("system") if v["subtype"] == "init" => {
            if let Some(sid) = v["session_id"].as_str() {
                let _ = app.db.lock().await.set_session(ship.id, op, sid);
            }
        }
        Some("assistant") => {
            for c in v["message"]["content"].as_array().into_iter().flatten() {
                match c["type"].as_str() {
                    Some("text") => {
                        let t = c["text"].as_str().unwrap_or("").trim();
                        if !t.is_empty() { app.post(op, &ship.id.to_string(), "text", t).await; }
                    }
                    Some("thinking") => app.state(ship.id, op, "thinking", ""),
                    Some("tool_use") => {
                        let line = activity(c["name"].as_str().unwrap_or("?"), &c["input"]);
                        app.state(ship.id, op, "working", &line);
                        app.post(op, &ship.id.to_string(), "activity", &line).await;
                    }
                    _ => {}
                }
            }
        }
        Some("result") => {
            app.state(ship.id, op, "standby", "");
            if v["is_error"] == true {
                let e = v["result"].as_str().unwrap_or("error");
                app.post(op, "system", "text", &format!("{} reports damage: {e}", ship.name)).await;
            }
        }
        _ => {}
    }
}

/// One human line for a tool call.
fn activity(tool: &str, i: &Value) -> String {
    let s = |k: &str| i[k].as_str().unwrap_or("").to_string();
    let short = |p: String| p.rsplit('/').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/");
    match tool {
        "Read" => format!("📖 reads {}", short(s("file_path"))),
        "Edit" | "MultiEdit" => format!("🔧 edits {}", short(s("file_path"))),
        "Write" => format!("📝 writes {}", short(s("file_path"))),
        "Bash" => { let c = s("command"); format!("▶ {}", if c.len() > 80 { format!("{}…", &c[..c.floor_char_boundary(80)]) } else { c }) }
        "Grep" => format!("🔍 searches \"{}\"", s("pattern")),
        "Glob" => format!("🔍 lists {}", s("pattern")),
        "WebFetch" | "WebSearch" => format!("🌐 {}", if i["url"].is_string() { s("url") } else { s("query") }),
        "Task" | "Agent" => format!("📡 dispatches a scout: {}", s("description")),
        "TodoWrite" => "🗒 updates her mission log".into(),
        other => format!("⚙ {other}"),
    }
}

/// Short channel name from the first order (one cheap one-shot call).
pub async fn name_operation(text: &str) -> Option<String> {
    let prompt = format!("Give a 2-4 word kebab-case name (lowercase ascii, hyphens, no other text) for this task: {text}");
    let out = Command::new("claude").args(["-p", "--model", "haiku", &prompt]).output().await.ok()?;
    let s: String = String::from_utf8_lossy(&out.stdout).trim().to_lowercase()
        .chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(40).collect();
    if s.len() >= 3 { Some(s) } else { None }
}

