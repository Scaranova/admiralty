//! Files a ship hands to the Admiral: copied when sent, so that they outlive her worktree, and
//! downloaded by message number only. No path ever comes from the page.

use crate::{db::Ship, err, App, S};
use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tower::ServiceExt;

impl App {
    /// Forget the copies of an operation's files, with its messages.
    pub async fn forget_files(&self, op: i64) {
        let msgs = self.db.lock().await.messages(op).unwrap_or_default();
        for m in msgs.iter().filter(|m| m.kind == "file") {
            let v: Value = serde_json::from_str(&m.body).unwrap_or_default();
            if let Some(f) = v["stored"].as_str() { let _ = tokio::fs::remove_file(self.files.join(f)).await; }
        }
    }
}

/// The send_file tool.
pub async fn send(app: &App, me: &Ship, op: i64, path: &str, note: &str) -> anyhow::Result<Value> {
    let base = app.worktrees.lock().unwrap().get(&(me.id, op)).cloned();
    let base = match base { Some(b) => b, None => app.db.lock().await.operation(op)?.map(|o| o.workdir).unwrap_or_default() };
    let path = path.trim();
    let from = match path.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var("HOME")?).join(rest),
        None => PathBuf::from(base).join(path), // an absolute path replaces the base
    };
    let refused = |why: String| Ok(json!({"error": why}));
    let meta = match tokio::fs::metadata(&from).await { Ok(m) => m, Err(e) => return refused(format!("{}: {e}", from.display())) };
    if meta.is_dir() { return refused("this is a directory: make an archive of it first (tar or zip), then send that".into()); }
    if !meta.is_file() { return refused("not a regular file".into()); }
    let name = from.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let stored = format!("{}-{}-{}", crate::now(), me.id, app.next_id.fetch_add(1, Ordering::Relaxed));
    tokio::fs::create_dir_all(&app.files).await?;
    let size = match tokio::fs::copy(&from, app.files.join(&stored)).await {
        Ok(n) => n,
        Err(e) => { let _ = tokio::fs::remove_file(app.files.join(&stored)).await; return refused(format!("not sent: {e}")); }
    };
    app.post(op, &me.id.to_string(), "file", &json!({"name": name, "size": size, "note": note, "stored": stored}).to_string()).await;
    Ok(json!({"ok": true, "sent": name, "bytes": size}))
}

/// RFC 6266: a plain fallback, and the exact name percent-encoded.
fn disposition(name: &str) -> String {
    let plain: String = name.chars().map(|c| if c.is_ascii_graphic() && !"\"\\%;".contains(c) || c == ' ' { c } else { '_' }).collect();
    let exact: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{exact}")
}

pub async fn download(State(app): S, Path(id): Path<i64>, req: Request) -> Result<Response, (StatusCode, String)> {
    let gone = || (StatusCode::NOT_FOUND, "this file is no longer here".to_string());
    let m = app.db.lock().await.message(id).map_err(err)?.filter(|m| m.kind == "file").ok_or_else(gone)?;
    let v: Value = serde_json::from_str(&m.body).map_err(err)?;
    let path = app.files.join(v["stored"].as_str().ok_or_else(gone)?);
    if !path.is_file() { return Err(gone()); }
    let mut r = tower_http::services::ServeFile::new(path).oneshot(req).await.map_err(err)?.into_response();
    // Always saved, never opened as a page of this origin.
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&disposition(v["name"].as_str().unwrap_or("file"))).map_err(err)?);
    Ok(r)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_name_cannot_break_the_header() {
        assert_eq!(super::disposition("a\"b\r\né.txt"), "attachment; filename=\"a_b___.txt\"; filename*=UTF-8''a%22b%0D%0A%C3%A9.txt");
    }
}
