//! Reviews. A step review (checkpoint) is one escort reading the new commits in her own session.
//! A full review (request_review) runs each pass in a fresh, read-only Claude Code process on the whole
//! branch, then one more that tries to prove every finding wrong; the author receives what survives.

use crate::db::{Operation, Ship};
use crate::{agent, err, App, R};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;
use tokio::process::Command;

/// Diff lines quoted in a step review and in a full review pass; the rest is read from the diff file.
const STEP_DIFF_LINES: usize = 400;
const FULL_DIFF_LINES: usize = 1500;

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
/// A commit reviewed but no longer behind her (amended, rebased, another branch): from where the two part, unless the
/// main line is further on.
async fn change(app: &App, me: &Ship, op: i64, whole: bool) -> anyhow::Result<Option<Change>> {
    let o = app.db.lock().await.operation(op)?.ok_or_else(|| anyhow::anyhow!("no operation"))?;
    let dir = app.worktrees.lock().unwrap().get(&(me.id, op)).cloned().unwrap_or(o.workdir.clone());
    let head = git(&dir, &["rev-parse", "HEAD"]).await.ok_or_else(|| anyhow::anyhow!("not a git repository"))?;
    let last = if whole { None } else { last_step(app, me.id, op, &dir).await? };
    let last = match last { Some(c) => git(&dir, &["merge-base", &c, &head]).await, None => None };
    let main = git(&o.workdir, &["rev-parse", "HEAD"]).await.unwrap_or_default();
    let left = git(&dir, &["merge-base", &main, &head]).await.unwrap_or_default();
    let from = match last {
        Some(c) if left.is_empty() || git(&dir, &["merge-base", "--is-ancestor", &c, &left]).await.is_none() => c,
        _ => left,
    };
    if from.is_empty() || from == head { return Ok(None); }
    let range = format!("{from}..{head}");
    let stat = git(&dir, &["diff", "--shortstat", &range]).await.unwrap_or_default().trim().to_string();
    Ok(Some(Change { dir, range, head, stat, op: o }))
}

/// The commit her next step begins after: the last one given to an escort, answered or not yet.
async fn last_step(app: &App, ship: i64, op: i64, dir: &str) -> anyhow::Result<Option<String>> {
    let marker = app.db.lock().await.reviewed(ship, op)?;
    let given = app.steps.lock().unwrap().iter().rev().find(|s| (s.author, s.op) == (ship, op)).map(|s| s.commit.clone());
    let (Some(g), Some(m)) = (&given, &marker) else { return Ok(given.or(marker)) };
    // A full review may have gone further since.
    let past = git(dir, &["merge-base", "--is-ancestor", g, m]).await.is_some();
    Ok(if past { marker } else { given })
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
    if !app.allow_chatter(op).await { return Ok(Json(json!({"error": "budget limit reached: not reviewed"}))); }
    let diff = git(&c.dir, &["diff", "-U3", &c.range]).await.unwrap_or_default();
    let head = format!("STEP REVIEW of @{} ({}, in {})", me.name, c.range, c.dir);
    let order = format!("{head}\n{}\n```diff\n{}\n```\n\
Your four passes, then disprove. Reply with at most 5 findings, one line each, or \"RAS\".",
        intent(&app, &me, op, summary).await,
        quote(&diff, STEP_DIFF_LINES, &format!("git diff {} in {}", c.range, c.dir)));
    app.progress(op);
    app.post(op, "system", "text", &format!("🔎 @{} reviews @{}'s step ({}): {summary}", reviewer.name, me.name, c.stat)).await;
    // The marker follows when she has answered.
    let work = work(&app, &me, op).await;
    app.steps.lock().unwrap().push(Step { author: me.id, name: me.name.clone(), op, reviewer: reviewer.id, escort: reviewer.name.clone(), head, commit: c.head, dir: c.dir, at: At::Sent, before: vec![], work });
    let key = (reviewer.id, op);
    if let Err(e) = crate::deliver(app.clone(), reviewer, op, &me.name, &order).await { forget_steps(&app, key); return Err(err(e)); }
    Ok(Json(json!({"ok": true, "note": "Her findings will arrive as a message. Continue meanwhile."})))
}

/// The work a review was asked for: who gave it (not the Admiral, who reads the channel), and her orders then open on the board.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Work { from: Vec<String>, orders: Vec<i64> }

/// Taken when the review is asked for: she may have closed the order, or answered somebody else, before it is back.
async fn work(app: &App, me: &Ship, op: i64) -> Work {
    let tasks = app.db.lock().await.tasks(op).unwrap_or_default();
    let mine: Vec<_> = agent::open_orders(&tasks, me).into_iter().filter(|t| crate::fleet::under_way(t)).collect();
    let mut from: Vec<String> = vec![];
    let turn = app.reply_to.lock().unwrap().get(&(me.id, op)).cloned().unwrap_or_default();
    for name in turn.split(',').chain(mine.iter().filter_map(|t| t["author"].as_str())) {
        if !name.is_empty() && name != "Admiral" && name != me.name && !from.iter().any(|f| f == name) { from.push(name.into()); }
    }
    Work { from, orders: mine.iter().filter_map(|t| t["id"].as_i64()).collect() }
}

/// An answer to a review: its author (ship, operation), who gives it, and whether it is a full review's.
pub type Answer = (crate::Key, String, bool);

pub const FULL: &str = "Report: full review of your branch";

/// Whoever gave the work hears what the author writes after the review: her last report went out without it. Nobody when it is
/// clean and changes nothing for them: somebody else has closed the orders, or another review of hers is still to come (`this`
/// tells the steps now being answered).
fn due(app: &App, (ship, op): crate::Key, work: &[&Work], clean: bool, this: impl Fn(&Step) -> bool) -> String {
    if clean {
        let accepted = app.accepted.lock().unwrap();
        if work.iter().all(|w| !w.orders.is_empty() && w.orders.iter().all(|id| accepted.contains(&(op, *id)))) { return String::new(); }
        if app.in_review.lock().unwrap().contains_key(&(ship, op)) { return String::new(); }
        if app.steps.lock().unwrap().iter().any(|s| (s.author, s.op) == (ship, op) && s.at != At::Answered && !this(s)) { return String::new(); }
    }
    agent::recipients(work.iter().flat_map(|w| &w.from).map(String::as_str)).join(",")
}

/// Kept for the report that brings her the answer.
fn owe(app: &App, answer: Answer, work: &[&Work], clean: bool) {
    let to = due(app, answer.0, work, clean, |_| false);
    if !to.is_empty() { app.owed.lock().unwrap().insert(answer, to); }
}

/// Who gets the report of the turn this message starts, when it is the answer to a review of hers; else empty. An escort may
/// also write to her while she reviews, with her findings or a question: nothing tells which, so it counts as the answer.
pub fn owed(app: &App, author: crate::Key, from: &str, text: &str) -> String {
    if !text.starts_with("Report:") {
        // A permission request gets no report at all.
        if agent::reply_target(from, text).is_empty() { return String::new(); }
        let this = |s: &Step| (s.author, s.op) == author && s.escort == from && s.at == At::Read;
        let work: Vec<Work> = app.steps.lock().unwrap().iter().filter(|s| this(s)).map(|s| s.work.clone()).collect();
        return if work.is_empty() { String::new() } else { due(app, author, &work.iter().collect::<Vec<_>>(), is_clean(crate::context::without_block(text).trim()), this) };
    }
    app.owed.lock().unwrap().remove(&(author, from.to_string(), text.starts_with(FULL))).unwrap_or_default()
}

/// The same for a message kept through a pause.
pub fn owe_again(app: &App, author: crate::Key, from: &str, text: &str, to: &str) {
    if !to.is_empty() && text.starts_with("Report:") { app.owed.lock().unwrap().insert((author, from.to_string(), text.starts_with(FULL)), to.into()); }
}

/// The escort's report has gone out, or none was due: what it did not carry is no later one's.
pub fn told(app: &App, reviewer: &Ship, op: i64) {
    app.owed.lock().unwrap().retain(|((_, o), by, full), _| *full || *o != op || *by != reviewer.name);
}

/// The operation's orders are gone, and their numbers may be given again.
pub fn forget(app: &App, op: i64) {
    app.accepted.lock().unwrap().retain(|k| k.0 != op);
    app.owed.lock().unwrap().retain(|((_, o), ..), _| *o != op);
}

/// "RAS", alone or with a sentence behind it, or a full review's "SURVIVE: none": nothing was found.
fn is_clean(answer: &str) -> bool {
    !answer.contains(GAP) && match answer.strip_prefix("RAS") {
        Some(rest) => matches!(rest.chars().next(), None | Some('.' | ':' | '!' | '\n')),
        None => crate::ladder::clean(answer),
    }
}

const GAP: &str = "⚠ Not covered";

/// The reviews still out, for a pause: what was before her stays before her, and her shells are gone.
pub fn steps_out(app: &App) -> Vec<Step> {
    app.steps.lock().unwrap().iter().map(|s| Step { before: vec![], ..s.clone() }).collect()
}

/// A step review asked of an escort and not settled yet. In memory, and in a pause: lost, its commits are reviewed once more.
#[derive(Clone, Serialize, Deserialize)]
pub struct Step {
    author: i64, name: String, op: i64, reviewer: i64, escort: String,
    /// The first line of her order.
    head: String, commit: String, dir: String, at: At,
    /// The shells she already ran when she read it (a server, a watcher): the review is in none of them.
    #[serde(skip)]
    before: Vec<crate::shells::Shell>,
    work: Work,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum At {
    Sent,
    /// Before her in her current turn.
    Read,
    Answered,
}

impl Step {
    /// Of this operation; with a ship, only what she was to review.
    pub fn of(&self, reviewer: Option<i64>, op: i64) -> bool { self.op == op && reviewer.is_none_or(|r| r == self.reviewer) }
}

/// The shells she runs now. Asked before `steps` is locked, never under it: a pause locks them the other way round.
pub fn shells(app: &App, ship: crate::Key) -> Vec<crate::shells::Shell> { app.shells.lock().unwrap().get(&ship).map(|s| s.0.clone()).unwrap_or_default() }

/// What `reviewer` (ship, operation) is given now: the steps in it are hers to answer in this turn.
pub fn steps_read(app: &App, reviewer: crate::Key, text: &str) {
    let running = shells(app, reviewer);
    let mut all = app.steps.lock().unwrap();
    for s in all.iter_mut().filter(|s| (s.reviewer, s.op) == reviewer && s.at == At::Sent && text.contains(&s.head)) { (s.at, s.before) = (At::Read, running.clone()); }
}

/// Her turn is over; `reached`: the ships her words went to, None when it broke off or brought nothing. A step is answered
/// when they went to its author: not with the review still running in a shell she started since she read it, which starts a turn of
/// its own when it ends, nor when the Admiral broke in and was answered instead. The marker moves over the steps answered, but never past one
/// that was not: that one, and what came after it, is in the next step again. `text`: her words.
pub async fn steps_answered(app: &App, escort: &Ship, op: i64, reached: Option<&[&str]>, text: &str) {
    let reviewer = (escort.id, op);
    let mut answered: Vec<(i64, Vec<Work>)> = vec![];
    let running = shells(app, reviewer);
    let settled: Vec<Step> = {
        let mut all = app.steps.lock().unwrap();
        let read = |s: &Step| (s.reviewer, s.op) == reviewer && s.at == At::Read;
        let Some(reached) = reached else { drop_steps(&mut all, read); return };
        // Only a report was read in this turn, or she waits for a shell: they are still hers to answer.
        if reached.is_empty() { return; }
        let waits = |s: &Step| running.iter().any(|shell| !s.before.contains(shell));
        drop_steps(&mut all, |s| read(s) && !waits(s) && !reached.contains(&s.name.as_str()));
        for s in all.iter_mut().filter(|s| read(s) && !waits(s)) {
            s.at = At::Answered;
            match answered.iter_mut().find(|(a, _)| *a == s.author) { Some((_, w)) => w.push(s.work.clone()), None => answered.push((s.author, vec![s.work.clone()])) }
        }
        let mut open: Vec<crate::Key> = vec![];
        let (settled, left) = std::mem::take(&mut *all).into_iter().partition(|s| {
            let k = (s.author, s.op);
            if s.at != At::Answered && !open.contains(&k) { open.push(k); }
            !open.contains(&k)
        });
        *all = left;
        settled
    };
    // Before her report is handed over, which takes it along.
    for (author, work) in &answered { owe(app, ((*author, op), escort.name.clone(), false), &work.iter().collect::<Vec<_>>(), is_clean(text)); }
    for s in settled { reviewed_to(app, s.author, s.op, &s.dir, &s.commit).await; }
}

/// These will not be answered, nor count the later ones of the same author.
fn drop_steps(all: &mut Vec<Step>, lost: impl Fn(&Step) -> bool) {
    let mut gone: Vec<crate::Key> = vec![];
    all.retain(|s| {
        let k = (s.author, s.op);
        if lost(s) && !gone.contains(&k) { gone.push(k); }
        !gone.contains(&k)
    });
}

/// The escort was stopped, or her process ended: what she had been given to review is not reviewed.
pub fn forget_steps(app: &App, reviewer: crate::Key) { drop_steps(&mut app.steps.lock().unwrap(), |s| (s.reviewer, s.op) == reviewer); }

/// One of a ship's full reviews, counted for as long as this lives.
struct InReview(Arc<App>, crate::Key);

impl InReview {
    fn begin(app: &Arc<App>, key: crate::Key) -> Self {
        *app.in_review.lock().unwrap().entry(key).or_default() += 1;
        InReview(app.clone(), key)
    }
}

impl Drop for InReview {
    fn drop(&mut self) {
        let mut all = self.0.in_review.lock().unwrap();
        if let Some(n) = all.get_mut(&self.1) { *n -= 1; if *n == 0 { all.remove(&self.1); } }
    }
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
    if !app.allow_chatter(op).await { return Ok(Json(json!({"error": "budget limit reached: not reviewed"}))); }
    let intent = format!("{}\nTests she ran: {tests}", intent(&app, &me, op, summary).await);
    app.post(op, "system", "text", &format!("🔎 Full review of @{} ({}): @{} runs four passes, @{} tries to disprove the findings.",
        me.name, c.stat, finder.name, judge.name)).await;
    let work = work(&app, &me, op).await;
    let running = InReview::begin(&app, (me.id, op));
    tokio::spawn(async move {
        let outcome = full_review(&app, &me, &finder, &judge, &c, &intent).await;
        drop(running);
        for s in [&finder, &judge] { app.state(s.id, op, "standby", ""); }
        // The operation may have been deleted meanwhile.
        if app.db.lock().await.operation(op).ok().flatten().is_none() { return; }
        // Before the report, so that she reads the findings on the stronger model.
        let goes_on = match &outcome {
            Ok((t, _)) if crate::switches::on(crate::switches::LADDER) => crate::ladder::reviewed(&app, &me, op, t).await,
            _ => String::new(),
        };
        let text = match outcome {
            Ok((t, whole)) => {
                // A pass that failed read nothing: the next step takes these commits once more.
                if whole { reviewed_to(&app, me.id, op, &c.dir, &c.head).await; }
                t
            }
            Err(e) => format!("the review could not be completed, the branch is NOT reviewed: {e}"),
        };
        app.post(op, &judge.id.to_string(), "text", &format!("→ @{}: {text}", me.name)).await;
        // A report wakes the author without becoming an order: she still answers to whoever gave her the work.
        owe(&app, ((me.id, op), judge.name.clone(), true), &[&work], is_clean(&text));
        let _ = crate::deliver(app.clone(), me.clone(), op, &judge.name, &format!("{FULL}.\n{goes_on}{text}\n\
This is information, not an order: what the Admiral or your flagship told you to do with it comes first. Otherwise check each \
finding against the code, fix exactly what it asks and nothing more, and say what you fixed, what you left out, and why.")).await;
    });
    Ok(Json(json!({"ok": true, "note": "The findings that survive will arrive as a message. End your turn now."})))
}

/// Her branch was read up to `commit`, as it stood when that review began: one reviewed since is further on.
async fn reviewed_to(app: &App, ship: i64, op: i64, dir: &str, commit: &str) {
    let last = app.db.lock().await.reviewed(ship, op).ok().flatten();
    if let Some(l) = last {
        if git(dir, &["merge-base", "--is-ancestor", commit, &l]).await.is_some() { return; }
    }
    if let Err(e) = app.db.lock().await.set_reviewed(ship, op, commit) { eprintln!("review marker not saved: {e}"); }
}

/// The findings, and whether every pass was made.
async fn full_review(app: &Arc<App>, me: &Ship, finder: &Ship, judge: &Ship, c: &Change, intent: &str) -> anyhow::Result<(String, bool)> {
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
        let folder = std::slice::from_ref(&folder);
        async move { (*name, agent::one_shot(app, Some(c.op.id), &finder.model, &c.dir, folder, p).await) }
    });
    let results = futures::future::join_all(runs).await;
    let failed: Vec<String> = results.iter().filter_map(|(n, r)| r.as_ref().err().map(|e| format!("{n} ({e})"))).collect();
    if failed.len() == PASSES.len() { anyhow::bail!("every pass failed: {}", failed.join("; ")); }
    let found: Vec<String> = results.iter().filter_map(|(n, r)| r.as_ref().ok().map(|t| (n, t.trim())))
        .filter(|(_, t)| *t != "RAS").map(|(n, t)| format!("## {n}\n{t}")).collect();
    let gap = if failed.is_empty() { String::new() } else { format!("\n\n{GAP}, the pass failed: {}", failed.join("; ")) };
    let whole = failed.is_empty();
    if found.is_empty() { return Ok((format!("RAS: no finding.{gap}"), whole)); }
    app.state(finder.id, c.op.id, "standby", "");
    app.state(judge.id, c.op.id, "working", "review: disproving the findings");
    let found = found.join("\n\n");
    let p = format!("{common}Findings by other reviewers:\n<findings>\n{found}\n</findings>\n\nTry to prove each one WRONG from \
the code: a guard upstream, a caller that cannot pass that value, a path that never runs, a behaviour that was ordered. Merge \
duplicates. Add no finding of your own. Answer in this form only:\nSURVIVE: the findings that resist, most severe first, \
numbered, one or two lines each: severity, file:line, problem and case, fix.\nDISMISSED: the others, one line each with the \
code that disproves it. Write \"none\" under an empty heading.");
    let text = match agent::one_shot(app, Some(c.op.id), &judge.model, &c.dir, std::slice::from_ref(&folder), p).await {
        Ok(t) => format!("{}{gap}", t.trim()),
        Err(e) => format!("⚠ Nobody could try to disprove these ({e}): check each one yourself.\n{found}{gap}"),
    };
    Ok((text, whole))
}
