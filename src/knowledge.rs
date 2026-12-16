//! What the ships learned about a repository, shared between them: where things are, how to build and test,
//! traps. Each fact names the files it rests on and the commit it was true at; it is shown as stale once one of
//! those files has changed. A recall costs a database read instead of a new exploration.

use crate::App;
use serde_json::{json, Value};
use tokio::process::Command;

const FACT_CHARS: usize = 2000;
const SHOWN: usize = 8;

async fn git(dir: &str, args: &[&str]) -> Option<String> {
    let o = Command::new("git").arg("-C").arg(dir).args(args).output().await.ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// One key for a repository and all its worktrees: its shared git directory.
async fn repo(dir: &str) -> Option<String> {
    let common = git(dir, &["rev-parse", "--git-common-dir"]).await?;
    let p = std::path::Path::new(dir).join(&common);
    Some(std::fs::canonicalize(&p).unwrap_or(p).to_string_lossy().to_string())
}

async fn workdir(app: &App, ship: i64, op: i64) -> String {
    let wt = app.worktrees.lock().unwrap().get(&(ship, op)).cloned();
    match wt { Some(w) => w, None => app.db.lock().await.operation(op).ok().flatten().map(|o| o.workdir).unwrap_or_default() }
}

fn words(t: &str) -> Vec<String> {
    t.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| w.len() >= 3).map(String::from).collect()
}

/// How well a fact answers a query: the query words it contains.
fn score(query: &[String], fact: &str, files: &str) -> usize {
    let hay = format!("{} {}", fact.to_lowercase(), files.to_lowercase());
    query.iter().filter(|w| hay.contains(w.as_str())).count()
}

pub async fn remember(app: &App, ship: &crate::db::Ship, op: i64, b: &Value) -> anyhow::Result<Value> {
    let dir = workdir(app, ship.id, op).await;
    let Some(repo) = repo(&dir).await else { return Ok(json!({"error": "your working directory is not a git repository"})) };
    let fact: String = b["fact"].as_str().unwrap_or("").trim().chars().take(FACT_CHARS).collect();
    if fact.is_empty() { return Ok(json!({"error": "empty fact"})); }
    let files: Vec<String> = b["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str()).map(String::from).collect();
    let commit = git(&dir, &["rev-parse", "HEAD"]).await.unwrap_or_default();
    let id = app.db.lock().await.add_fact(&repo, &fact, &files.join("\n"), &commit, &ship.name)?;
    Ok(json!({"ok": true, "id": id}))
}

pub async fn recall(app: &App, ship: i64, op: i64, query: &str) -> anyhow::Result<Value> {
    let dir = workdir(app, ship, op).await;
    let Some(repo) = repo(&dir).await else { return Ok(json!({"facts": [], "note": "not a git repository"})) };
    let q = words(query);
    let mut all = app.db.lock().await.facts(&repo)?;
    all.retain(|f| q.is_empty() || score(&q, &f.1, &f.2) > 0);
    all.sort_by_key(|f| std::cmp::Reverse((score(&q, &f.1, &f.2), f.0)));
    let mut out = vec![];
    for (id, fact, files, commit, author) in all.into_iter().take(SHOWN) {
        let paths: Vec<&str> = files.lines().filter(|l| !l.is_empty()).collect();
        // Fresh when none of its files changed since; a fact with no file cannot be checked.
        let fresh = if paths.is_empty() || commit.is_empty() { None } else {
            let mut args = vec!["diff", "--quiet", commit.as_str(), "--"];
            args.extend(paths.iter().copied());
            Some(Command::new("git").arg("-C").arg(&dir).args(&args).status().await.map(|s| s.success()).unwrap_or(false))
        };
        out.push(json!({"id": id, "fact": fact, "files": paths, "by": author,
                        "status": match fresh { Some(true) => "fresh", Some(false) => "stale: its files changed since, check before relying on it", None => "unchecked" }}));
    }
    Ok(json!({"facts": out}))
}

pub async fn forget(app: &App, id: i64) -> anyhow::Result<Value> {
    Ok(json!({"ok": app.db.lock().await.forget_fact(id)? > 0}))
}

/// For /knowledge: what is known about the repository of a channel.
pub async fn list(app: &App, op: i64, query: &str) -> anyhow::Result<String> {
    let dir = app.db.lock().await.operation(op)?.map(|o| o.workdir).unwrap_or_default();
    let Some(repo) = repo(&dir).await else { return Ok("This channel's directory is not a git repository.".into()) };
    let v = recall(app, 0, op, query).await?;
    let facts = v["facts"].as_array().cloned().unwrap_or_default();
    if facts.is_empty() { return Ok(format!("Nothing known yet about `{repo}`{}.", if query.is_empty() { String::new() } else { format!(" on \"{query}\"") })); }
    let n = app.db.lock().await.facts(&repo)?.len();
    let lines: Vec<String> = facts.iter().map(|f| format!("- **{}** ({}, by @{}): {}", f["id"], f["status"].as_str().unwrap_or("").split(':').next().unwrap_or(""),
        f["by"].as_str().unwrap_or(""), f["fact"].as_str().unwrap_or(""))).collect();
    Ok(format!("**Knowledge** of this repository: {n} fact{}{}\n{}", if n > 1 { "s" } else { "" },
        if n > facts.len() { format!(", the {} closest shown", facts.len()) } else { String::new() }, lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closest_fact_wins() {
        let q = words("where are the tests run?");
        assert!(score(&q, "Tests run with ./bin/15-test.sh in docker", "") > score(&q, "The UI is in ui/index.html", ""));
        assert_eq!(score(&words("db"), "anything", ""), 0);
    }
}
