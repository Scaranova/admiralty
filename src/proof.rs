//! A fix is proven when its test fails before it and passes with it. The daemon checks that itself, in clean
//! checkouts of both commits, and tells the ship and the channel; the ship's word is not enough.

use crate::{db::Ship, App};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::process::Command;

const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1800);
const TAIL_LINES: usize = 25;

async fn git(dir: &str, args: &[&str]) -> anyhow::Result<String> {
    let o = Command::new("git").arg("-C").arg(dir).args(args).output().await?;
    if !o.status.success() { anyhow::bail!("git {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()); }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// Runs the test in a throwaway checkout of `commit`: (passed, last lines of output).
async fn run(app: &App, ship: i64, op: i64, repo: &str, commit: &str, test: &str) -> anyhow::Result<(bool, String)> {
    let dir = std::env::temp_dir().join(format!("admiralty-proof-{}-{}", crate::now(), &commit[..commit.len().min(10)]));
    let path = dir.to_string_lossy().to_string();
    git(repo, &["worktree", "add", "--detach", &path, commit]).await?;
    let out = tokio::time::timeout(TIMEOUT, Command::new("sh").arg("-c").arg(test).current_dir(&dir)
        .env(crate::shells::MARK, crate::shells::mark(ship, op)).stdin(std::process::Stdio::null()).kill_on_drop(true).output()).await;
    let _ = git(repo, &["worktree", "remove", "--force", &path]).await;
    let _ = app; // the mark above makes the run visible as her shell, and /pause stops it
    let out = out.map_err(|_| anyhow::anyhow!("timed out after {} min", TIMEOUT.as_secs() / 60))??;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let lines: Vec<&str> = text.lines().collect();
    Ok((out.status.success(), lines[lines.len().saturating_sub(TAIL_LINES)..].join("\n")))
}

/// The prove_fix tool: starts the check and answers at once; the verdict reaches her as a report.
pub async fn prove(app: Arc<App>, me: Ship, op: i64, b: &Value) -> anyhow::Result<Value> {
    let wt = app.worktrees.lock().unwrap().get(&(me.id, op)).cloned();
    let dir = match wt { Some(w) => w, None => app.db.lock().await.operation(op)?.map(|o| o.workdir).unwrap_or_default() };
    let test = b["test"].as_str().unwrap_or("").trim().to_string();
    let green_ref = b["green"].as_str().filter(|s| !s.is_empty()).unwrap_or("HEAD");
    if test.is_empty() { return Ok(json!({"error": "give the command that runs the test"})); }
    let (red, green) = match (git(&dir, &["rev-parse", "--verify", &format!("{}^{{commit}}", b["red"].as_str().unwrap_or(""))]).await,
                              git(&dir, &["rev-parse", "--verify", &format!("{green_ref}^{{commit}}")]).await) {
        (Ok(r), Ok(g)) => (r, g),
        (Err(e), _) | (_, Err(e)) => return Ok(json!({"error": format!("{e}. red = the commit with the test but without the fix, green = with the fix")})),
    };
    if red == green { return Ok(json!({"error": "red and green are the same commit"})); }
    app.post(op, "system", "text", &format!("🧪 @{} asks for proof: `{test}` must fail on {} and pass on {}.", me.name, &red[..8], &green[..8])).await;
    tokio::spawn(async move {
        let before = run(&app, me.id, op, &dir, &red, &test).await;
        let after = run(&app, me.id, op, &dir, &green, &test).await;
        let (verdict, detail) = match (&before, &after) {
            (Ok((false, _)), Ok((true, _))) => (format!("🔴→🟢 Fix proven for @{}: the test fails on {} and passes on {}.", me.name, &red[..8], &green[..8]), String::new()),
            (Ok((true, out)), _) => (format!("⚠ Not proven for @{}: the test already passes on {}, before the fix: it does not catch the bug.", me.name, &red[..8]), out.clone()),
            (_, Ok((false, out))) => (format!("⚠ Not proven for @{}: the test still fails on {}, with the fix.", me.name, &green[..8]), out.clone()),
            (Err(e), _) | (_, Err(e)) => (format!("⚠ Proof for @{} could not run: {e}", me.name), String::new()),
        };
        app.post(op, "system", "text", &verdict).await;
        let report = if detail.is_empty() { verdict } else { format!("{verdict}\nLast lines:\n{detail}") };
        let _ = crate::agent::send(app.clone(), me, op, "Admiralty", &format!("Report: {report}")).await;
    });
    Ok(json!({"ok": true, "note": "Running in clean checkouts of both commits; the verdict comes back to you as a report. End your turn."}))
}
