//! Reviews. A step review (checkpoint) is one escort reading the new commits in her own session.
//! A full review (request_review) runs each pass in a fresh, read-only Claude Code process on the whole
//! branch, then one more that tries to prove every finding wrong; the author receives what survives.

use crate::db::{Operation, Ship};
use crate::{err, App, R};
use axum::Json;
use serde_json::{json, Value};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// Diff lines quoted in a step review and in a full review pass; the rest is read from the diff file.
const STEP_DIFF_LINES: usize = 400;
const FULL_DIFF_LINES: usize = 1500;
const PASS_TIMEOUT: Duration = Duration::from_secs(900);
/// A review process has these tools and no other: it cannot change the code.
const READ_ONLY_TOOLS: &str = "Read,Grep,Glob,Skill";

/// The passes: one question each.
const PASSES: [(&str, &str); 4] = [
    ("security", "untrusted input (messages, HTTP, files) reaching a shell, path, query, parser or page; bounds; access \
checks on new routes; growth driven by untrusted input; secrets."),
    ("correctness", "logic, units, edge cases, races, lifetimes, cleanup, restart and reconnect; missing or null fields; \
broken callers and backward compatibility; both ends of a contract; a fix with no test that fails without it; tests that \
only cover the case the code was written for."),
    ("load", "what the change adds per message, frame, request or tick: allocations, copies, locks, I/O, logging outside \
the error path; work under a shared lock; queues, maps and caches without a bound or eviction; a disabled feature that \
still costs something. On an engine or any hot path this is the first suspect."),
    ("project rules", "the repository's CLAUDE.md and conventions (read them; if one of your skills holds the rules of \
this repository, load it); magic numbers that should be named constants; a helper duplicated instead of reused (search \
for it); logic on display text; comments, docs or API descriptions that do not match what the code does now; a design \
heavier than the need; any behaviour change that was not ordered."),
];

const FINDING: &str = "Each finding: severity (critical, high, medium, low), file:line, the problem, its impact with the \
case that breaks, the fix, your confidence. No cosmetic nits, no taste.";

/// What the escorts know about reviewing, in their own sessions.
pub fn escort_rules() -> String {
    let passes: Vec<String> = PASSES.iter().enumerate().map(|(i, (n, q))| format!("{}. {n}: {q}", i + 1)).collect();
    format!("\n\nREVIEWS. You read and report; you never edit the code under review. Make four separate passes, each \
with its single question in mind:\n{}\nMost real problems are added load, changes beyond what was ordered, and docs that \
no longer match the code. Then try to prove each finding wrong from the code; keep only what resists. {FINDING}",
            passes.join("\n"))
}

struct Change { dir: String, range: String, head: String, stat: String, op: Operation }

async fn git(dir: &str, args: &[&str]) -> Option<String> {
    let o = Command::new("git").arg("-C").arg(dir).args(args).output().await.ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim_end().to_string())
}

/// The commits to review: since her last review (a step), or everything since she left the main line.
async fn change(app: &App, me: &Ship, op: i64, whole: bool) -> anyhow::Result<Option<Change>> {
    let o = app.db.lock().await.operation(op)?.ok_or_else(|| anyhow::anyhow!("no operation"))?;
    let dir = app.worktrees.lock().unwrap().get(&(me.id, op)).cloned().unwrap_or(o.workdir.clone());
    let head = git(&dir, &["rev-parse", "HEAD"]).await.ok_or_else(|| anyhow::anyhow!("not a git repository"))?;
    let last = if whole { None } else { app.reviewed.lock().await.get(&(me.id, op)).cloned() };
    let from = match last {
        Some(c) => c,
        None => {
            let main = git(&o.workdir, &["rev-parse", "HEAD"]).await.unwrap_or_default();
            git(&dir, &["merge-base", &main, &head]).await.unwrap_or_default()
        }
    };
    if from.is_empty() || from == head { return Ok(None); }
    let range = format!("{from}..{head}");
    let stat = git(&dir, &["diff", "--shortstat", &range]).await.unwrap_or_default().trim().to_string();
    Ok(Some(Change { dir, range, head, stat, op: o }))
}

/// The statement of intent a change is judged against.
async fn intent(app: &App, me: &Ship, op: i64, summary: &str) -> String {
    let tasks = app.db.lock().await.tasks(op).unwrap_or_default();
    let orders: Vec<String> = tasks.iter().filter(|t| t["assignee"].as_str().is_some_and(|a| a.eq_ignore_ascii_case(&me.name)))
        .map(|t| format!("- order {}: {}", t["id"], t["title"].as_str().unwrap_or(""))).collect();
    let orders = if orders.is_empty() { "(none on the board)".to_string() } else { orders.join("\n") };
    format!("What the author says it does: {summary}\nHer orders:\n{orders}")
}

fn quote(diff: &str, max: usize, rest: &str) -> String {
    let n = diff.lines().count();
    let mut s = diff.lines().take(max).collect::<Vec<_>>().join("\n");
    if n > max { s.push_str(&format!("\n[{} more lines: {rest}]", n - max)); }
    s
}

/// The escorts who may review `me`: the plain escorts first, their leader last.
async fn escorts(app: &App, me: i64) -> anyhow::Result<Vec<Ship>> {
    let mut v: Vec<_> = app.db.lock().await.ships()?.into_iter()
        .filter(|x| x.role.starts_with("escort") && x.id != me).collect();
    v.sort_by_key(|x| x.role != "escort");
    Ok(v)
}

/// Step review: one escort, her session, the commits since the last review.
pub async fn checkpoint(app: Arc<App>, me: Ship, op: i64, summary: &str) -> R {
    let Some(c) = change(&app, &me, op, false).await.map_err(err)? else {
        return Ok(Json(json!({"ok": false, "note": "nothing new committed since the last review"})));
    };
    let reviewer = escorts(&app, me.id).await.map_err(err)?.into_iter().next().ok_or_else(|| err("no escort in the fleet"))?;
    if !app.allow_chatter(op).await { return Ok(Json(json!({"error": "message or budget limit reached: not reviewed"}))); }
    let diff = git(&c.dir, &["diff", "-U3", &c.range]).await.unwrap_or_default();
    let order = format!("STEP REVIEW of @{} ({}, in {})\n{}\n```diff\n{}\n```\n\
Your four passes, then disprove. Reply with at most 5 findings, one line each, or \"RAS\".",
        me.name, c.range, c.dir, intent(&app, &me, op, summary).await,
        quote(&diff, STEP_DIFF_LINES, &format!("git diff {} in {}", c.range, c.dir)));
    app.post(op, "system", "text", &format!("🔎 @{} reviews @{}'s step ({}): {summary}", reviewer.name, me.name, c.stat)).await;
    crate::deliver(app.clone(), reviewer, op, &me.name, &order).await.map_err(err)?;
    app.reviewed.lock().await.insert((me.id, op), c.head);
    Ok(Json(json!({"ok": true, "note": "Her findings will arrive as a message. Continue meanwhile."})))
}

/// Full review, in the background; its outcome reaches the author as a report.
pub async fn request_review(app: Arc<App>, me: Ship, op: i64, summary: &str, tests: &str) -> R {
    let Some(c) = change(&app, &me, op, true).await.map_err(err)? else {
        return Ok(Json(json!({"ok": false, "note": "no commit of yours to review"})));
    };
    let mut crew = escorts(&app, me.id).await.map_err(err)?.into_iter();
    let (Some(finder), Some(judge)) = (crew.next(), crew.next()) else {
        return Err(err("a full review needs two escorts besides the author"));
    };
    if !app.allow_chatter(op).await { return Ok(Json(json!({"error": "message or budget limit reached: not reviewed"}))); }
    let intent = format!("{}\nTests she ran: {tests}", intent(&app, &me, op, summary).await);
    app.post(op, "system", "text", &format!("🔎 Full review of @{} ({}): @{} runs four passes, @{} tries to disprove the findings.",
        me.name, c.stat, finder.name, judge.name)).await;
    tokio::spawn(async move {
        let outcome = full_review(&app, &me, &finder, &judge, &c, &intent).await;
        for s in [&finder, &judge] { app.state(s.id, op, "standby", ""); }
        // The operation may have been deleted meanwhile.
        if app.db.lock().await.operation(op).ok().flatten().is_none() { return; }
        let text = match outcome {
            Ok(t) => { app.reviewed.lock().await.insert((me.id, op), c.head.clone()); t }
            Err(e) => format!("the review could not be completed, the branch is NOT reviewed: {e}"),
        };
        app.post(op, &judge.id.to_string(), "text", &format!("→ @{}: {text}", me.name)).await;
        // A report wakes the author without becoming an order: she still answers to whoever gave her the work.
        let boss = app.reply_to.lock().unwrap().get(&(me.id, op)).cloned();
        let _ = crate::deliver(app.clone(), me.clone(), op, &judge.name, &format!("Report: full review of your branch.\n{text}\n\
This is information, not an order: what the Admiral or your flagship told you to do with it comes first. Otherwise check each \
finding against the code, fix exactly what it asks and nothing more, and say what you fixed, what you left out, and why.")).await;
        if let Some(b) = boss { app.reply_to.lock().unwrap().insert((me.id, op), b); }
    });
    Ok(Json(json!({"ok": true, "note": "The findings that survive will arrive as a message. End your turn now."})))
}

async fn full_review(app: &Arc<App>, me: &Ship, finder: &Ship, judge: &Ship, c: &Change, intent: &str) -> anyhow::Result<String> {
    let diff = git(&c.dir, &["diff", "-U5", &c.range]).await.ok_or_else(|| anyhow::anyhow!("git diff failed"))?;
    let home = std::env::var("HOME").unwrap_or_default();
    let folder = format!("{home}/.local/share/admiralty/reviews");
    std::fs::create_dir_all(&folder)?;
    let file = format!("{folder}/op{}-{}.diff", c.op.id, me.name.to_lowercase());
    std::fs::write(&file, &diff)?;
    // Same beginning for every process, the question last: they share the prompt cache.
    let common = format!("You review a change, read-only, in {}. The code there already contains it. Read the surrounding \
code and the callers before you conclude.\n\n{intent}\n\nThe change ({}, full text in {file}):\n```diff\n{}\n```\n\n",
        c.dir, c.range, quote(&diff, FULL_DIFF_LINES, &format!("read them in {file}")));
    app.state(finder.id, c.op.id, "working", "review: four passes");
    let runs = PASSES.iter().map(|(name, question)| {
        let p = format!("{common}Make ONE pass, with this single question: {name}. {question}\nIgnore everything else: other \
passes cover it. {FINDING} Answer with the findings only, or exactly RAS if there is none.");
        let folder = &folder;
        async move { (*name, run(app, finder, c, folder, p).await) }
    });
    let results = futures::future::join_all(runs).await;
    let failed: Vec<String> = results.iter().filter_map(|(n, r)| r.as_ref().err().map(|e| format!("{n} ({e})"))).collect();
    if failed.len() == PASSES.len() { anyhow::bail!("every pass failed: {}", failed.join("; ")); }
    let found: Vec<String> = results.iter().filter_map(|(n, r)| r.as_ref().ok().map(|t| (n, t.trim())))
        .filter(|(_, t)| *t != "RAS").map(|(n, t)| format!("## {n}\n{t}")).collect();
    let gap = if failed.is_empty() { String::new() } else { format!("\n\n⚠ Not covered, the pass failed: {}", failed.join("; ")) };
    if found.is_empty() { return Ok(format!("RAS: no finding.{gap}")); }
    app.state(finder.id, c.op.id, "standby", "");
    app.state(judge.id, c.op.id, "working", "review: disproving the findings");
    let found = found.join("\n\n");
    let p = format!("{common}Findings by other reviewers:\n<findings>\n{found}\n</findings>\n\nTry to prove each one WRONG from \
the code: a guard upstream, a caller that cannot pass that value, a path that never runs, a behaviour that was ordered. Merge \
duplicates. Add no finding of your own. Answer in this form only:\nSURVIVE: the findings that resist, most severe first, \
numbered, one or two lines each: severity, file:line, problem and case, fix.\nDISMISSED: the others, one line each with the \
code that disproves it. Write \"none\" under an empty heading.");
    Ok(match run(app, judge, c, &folder, p).await {
        Ok(t) => format!("{}{gap}", t.trim()),
        Err(e) => format!("⚠ Nobody could try to disprove these ({e}): check each one yourself.\n{found}{gap}"),
    })
}

/// One fresh, read-only Claude Code process: the prompt on stdin, its answer back.
async fn run(app: &App, ship: &Ship, c: &Change, extra_dir: &str, prompt: String) -> anyhow::Result<String> {
    let mut child = Command::new("claude")
        .args(["-p", "--output-format", "json", "--model", &ship.model, "--tools", READ_ONLY_TOOLS, "--allowedTools", "Skill",
               "--disallowedTools", "advisor", "--strict-mcp-config", "--no-session-persistence", "--add-dir", extra_dir])
        .current_dir(&c.dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn()?;
    let mut stdin = child.stdin.take().ok_or_else(|| anyhow::anyhow!("no stdin"))?;
    stdin.write_all(prompt.as_bytes()).await?;
    drop(stdin);
    let out = tokio::time::timeout(PASS_TIMEOUT, child.wait_with_output()).await.map_err(|_| anyhow::anyhow!("timed out"))??;
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|_| anyhow::anyhow!("no answer"))?;
    *app.review_costs.lock().unwrap().entry(c.op.id).or_default() += v["total_cost_usd"].as_f64().unwrap_or(0.0);
    let text = v["result"].as_str().unwrap_or("").trim().to_string();
    if v["is_error"] == true || text.is_empty() { anyhow::bail!("{}", if text.is_empty() { "empty answer" } else { &text }); }
    Ok(text)
}
