//! /pause and /resume: the whole fleet stops, what it was doing is written to the database, and it takes up
//! again later, also after a restart of the machine. Conversations are kept by Claude Code itself; this keeps
//! the rest: who was at work, on whose order, which shells were lost, and the messages that arrive meanwhile.

use crate::{agent, App, Key};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const ORDER_CHARS: usize = 1500;

/// A ship to wake on /resume.
#[derive(Serialize, Deserialize, Clone)]
struct Stopped { ship: i64, op: i64, doing: String, shells: Vec<String>, reply_to: String, orders: Vec<String>, midturn: bool }

/// A message that arrived during the pause.
#[derive(Serialize, Deserialize, Clone)]
struct Mail {
    ship: i64, op: i64, from: String, text: String,
    /// Who gets her report after it, when it is the answer to a review of hers (review.rs).
    #[serde(default)]
    owed: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Pause {
    at: i64,
    ships: Vec<Stopped>,
    mail: Vec<Mail>,
    /// Held in memory only otherwise: unanswered questions, plans awaiting approval, file locks, worktrees.
    asked: Vec<Key>,
    held: Vec<i64>,
    locks: Vec<(String, String, i64)>,
    /// Filled only by an older version: these have their own table now. Always written: that version reads no pause
    /// without it, should the Admiral go back to it.
    #[serde(default)]
    reviewed: Vec<(Key, String)>,
    worktrees: Vec<(Key, String)>,
    #[serde(default)]
    steps: Vec<crate::review::Step>,
    /// Orders closed by another than the ship who had them (operation, order).
    #[serde(default)]
    accepted: Vec<(i64, i64)>,
}

impl App {
    pub fn paused_at(&self) -> Option<i64> { self.paused.lock().unwrap().as_ref().map(|p| p.at) }

    /// The ships whose question the Admiral has not answered. A pause keeps them through a restart, and holds
    /// his answers until /resume.
    pub fn open_questions(&self) -> std::collections::HashSet<Key> {
        // Same order of locks as in pause().
        let p = self.paused.lock().unwrap();
        let mut asked = self.asked.lock().unwrap().clone();
        if let Some(p) = p.as_ref() {
            asked.extend(p.asked.iter().copied());
        }
        asked
    }

    async fn save_pause(&self) -> anyhow::Result<()> {
        let db = self.db.lock().await;
        let body = self.paused.lock().unwrap().as_ref().map(serde_json::to_string).transpose()?;
        db.set_pause(body.as_deref())
    }

    /// True when the fleet is paused: the message then waits for /resume.
    pub async fn queued(&self, ship: i64, op: i64, from: &str, text: &str, owed: &str) -> anyhow::Result<bool> {
        match self.paused.lock().unwrap().as_mut() {
            Some(p) => p.mail.push(Mail { ship, op, from: from.into(), text: text.into(), owed: owed.into() }),
            None => return Ok(false),
        }
        self.save_pause().await?;
        if from == "Admiral" { self.attention_changed(); }
        Ok(true)
    }

    /// Takes the lines that `gone` knows out of what she is told at /resume; returns what it found.
    pub async fn unsay(&self, ship: i64, op: i64, gone: impl Fn(&str) -> Option<i64>) -> Vec<i64> {
        let mut found = vec![];
        {
            let mut g = self.paused.lock().unwrap();
            let Some(p) = g.as_mut() else { return found };
            let mut keep = |l: &str| match gone(l) { Some(x) => { found.push(x); false } None => true };
            for s in p.ships.iter_mut().filter(|s| (s.ship, s.op) == (ship, op)) { s.orders.retain(|l| keep(l)); }
            p.mail.retain(|m| (m.ship, m.op) != (ship, op) || keep(&format!("[{}] {}", m.from, m.text)));
        }
        if !found.is_empty() { let _ = self.save_pause().await; }
        found
    }

    /// No question of hers is open any more: /resume does not say that one is.
    pub async fn unasked(&self, ship: i64, op: i64) {
        let changed = self.paused.lock().unwrap().as_mut().is_some_and(|p| {
            let n = p.asked.len();
            p.asked.retain(|k| *k != (ship, op));
            p.asked.len() < n
        });
        if changed { let _ = self.save_pause().await; }
    }

    /// Whether /resume has a line for her that `it` knows.
    pub fn holds(&self, ship: i64, op: i64, it: impl Fn(&str) -> bool) -> bool {
        self.paused.lock().unwrap().as_ref().is_some_and(|p| p.ships.iter().any(|s| (s.ship, s.op) == (ship, op) && s.orders.iter().any(|l| it(l)))
            || p.mail.iter().any(|m| (m.ship, m.op) == (ship, op) && it(&format!("[{}] {}", m.from, m.text))))
    }

    /// An operation cleared or deleted, or a ship recalled, during the pause: nothing to resume there.
    pub async fn forget_paused(&self, op: i64, ship: Option<i64>) {
        {
            let mut g = self.paused.lock().unwrap();
            let Some(p) = g.as_mut() else { return };
            let gone = |s: i64, o: i64| o == op && ship.is_none_or(|x| x == s);
            p.ships.retain(|x| !gone(x.ship, x.op));
            p.mail.retain(|x| !gone(x.ship, x.op));
            p.asked.retain(|k| !gone(k.0, k.1));
            p.steps.retain(|s| !s.of(ship, op));
            if ship.is_none() { p.held.retain(|o| *o != op); p.accepted.retain(|a| a.0 != op); p.locks.retain(|l| l.2 != op); p.reviewed.retain(|r| r.0.1 != op); p.worktrees.retain(|w| w.0.1 != op); }
        }
        let _ = self.save_pause().await;
    }
}

async fn signal(sig: &str, pids: &[u32]) {
    if pids.is_empty() { return; }
    let _ = tokio::process::Command::new("kill").arg(sig).args(pids.iter().map(u32::to_string))
        .stderr(std::process::Stdio::null()).status().await;
}

/// Asks these processes to end, waits, then forces those that remain.
async fn stop(pids: impl Fn() -> Vec<u32>) {
    signal("-TERM", &pids()).await;
    for _ in 0..20 {
        if pids().is_empty() { return; }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    signal("-KILL", &pids()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
}

pub async fn pause(app: &Arc<App>) -> anyhow::Result<String> {
    let locks = app.locks.lock().await.clone();
    let (n, ops) = {
        let mut g = app.paused.lock().unwrap();
        if g.is_some() { return Ok("Already paused: `/resume` takes up the work.".into()); }
        let (states, asked, reply, orders) = (app.states.lock().unwrap(), app.asked.lock().unwrap(), app.reply_to.lock().unwrap(), app.orders.lock().unwrap());
        let shells = app.shells.lock().unwrap();
        let busy = app.busy.lock().unwrap();
        let inbox = app.inbox.lock().unwrap();
        let mut broken = app.broken.lock().unwrap().clone();
        let mut keys: Vec<Key> = states.keys().chain(shells.keys()).chain(broken.keys()).copied().collect();
        keys.sort_unstable(); keys.dedup();
        let ships: Vec<Stopped> = keys.into_iter().filter_map(|k| {
            let (state, doing) = states.get(&k).cloned().unwrap_or_default();
            // Waiting for the Admiral's answer is no work; waiting for a permission is, also with a question of hers open.
            let midturn = matches!(state.as_str(), "thinking" | "working") || state == "waiting" && (!asked.contains(&k) || busy.contains(&k));
            // A turn that broke off waits to be taken up again (lookout.rs): /resume does that.
            let broke = broken.remove(&k).filter(|b| b.kind != crate::lookout::Kind::Other);
            let midturn = midturn || broke.is_some();
            let left: Vec<String> = shells.get(&k).map(|(a, b)| a.iter().chain(b).map(|s| s.label.clone()).collect()).unwrap_or_default();
            (midturn || !left.is_empty()).then(|| Stopped { ship: k.0, op: k.1, doing, shells: left,
                // Also whoever wrote to her during the turn: she reads that on waking, among her orders.
                reply_to: agent::recipients([broke.as_ref().map_or("", |b| b.reply_to.as_str()), reply.get(&k).map_or("", String::as_str)].into_iter().chain(inbox.get(&k).into_iter().flatten().map(|m| m.0.as_str()))).join(","),
                orders: { let mut l = broke.map(|b| b.orders).unwrap_or_default(); for o in orders.get(&k).into_iter().flatten() { if !l.contains(o) { l.push(o.clone()); } } l }, midturn })
        }).collect();
        let mut ops: Vec<i64> = ships.iter().map(|s| s.op).collect();
        ops.sort_unstable(); ops.dedup();
        let n = ships.len();
        *g = Some(Pause { at: crate::now(), ships, mail: vec![], asked: asked.iter().copied().collect(),
            held: app.held.lock().unwrap().iter().copied().collect(),
            locks: locks.into_iter().map(|(p, (who, op))| (p, who, op)).collect(), reviewed: vec![],
            worktrees: app.worktrees.lock().unwrap().iter().map(|(k, v)| (*k, v.clone())).collect(),
            steps: crate::review::steps_out(app), accepted: app.accepted.lock().unwrap().iter().copied().collect() });
        (n, ops)
    };
    // Written before anything is stopped. If that fails, nothing is.
    if let Err(e) = app.save_pause().await { *app.paused.lock().unwrap() = None; return Err(e); }
    app.broken.lock().unwrap().clear();
    app.emit(json!({"kind": "paused", "at": app.paused_at()}));
    let keys: Vec<Key> = app.states.lock().unwrap().keys().copied().collect();
    // The ships first, so that none reacts to the loss of her shells; then whatever they left running.
    stop(|| app.pids.lock().unwrap().values().copied().collect()).await;
    stop(crate::shells::crew).await;
    // Requests whose ship is gone: she makes them again when she resumes.
    let requests: std::collections::HashSet<i64> = app.pending.lock().await.drain().map(|(id, _)| id).collect();
    tokio::time::sleep(Duration::from_millis(100)).await;
    for k in keys { app.state(k.0, k.1, "docked", ""); }
    for op in &ops {
        let msgs = app.db.lock().await.messages(*op)?;
        let mut left = requests.clone(); // the newest of each number: they start again with the application
        for m in msgs.into_iter().rev().filter(|m| m.kind == "permission") {
            let mut v: serde_json::Value = serde_json::from_str(&m.body).unwrap_or_default();
            if !left.remove(&v["id"].as_i64().unwrap_or(0)) { continue; }
            v["status"] = json!("paused");
            app.db.lock().await.update_message(m.id, &v.to_string())?;
            app.emit(json!({"kind": "update", "id": m.id, "op": op, "body": v.to_string()}));
        }
        app.post(*op, "system", "text", "⏸ Fleet paused. The work here continues with /resume.").await;
    }
    Ok(format!("⏸ **Fleet paused.** {} Everything is saved: you can close Admiralty or restart the PC. Start it again and type `/resume`.",
        match n { 0 => "No ship was at work.".to_string(), 1 => "1 ship stopped in mid-work.".into(), n => format!("{n} ships stopped in mid-work.") }))
}

/// An order without the context that came with it, which would take the place of the order here.
pub fn clip(line: &str) -> String {
    let t = &crate::context::without_block(line);
    if t.chars().count() > ORDER_CHARS { t.chars().take(ORDER_CHARS).collect::<String>() + "…" } else { t.into() }
}

/// What a ship reads when she takes up again.
fn wake(s: &Stopped, minutes: i64) -> String {
    let mut t = format!("[Admiralty] The whole fleet was paused {minutes} min ago and resumes now; the machine may have been restarted in between. ");
    t += if s.midturn { "You were stopped in the middle of your turn. " } else { "Your turn was over, but shells you had started were still running. " };
    if !s.doing.is_empty() { t += &format!("Last action: {}. ", s.doing); }
    if !s.shells.is_empty() { t += &format!("These shells were stopped before their end: {}. ", s.shells.join("; ")); }
    t += "Files on disk are as you left them, but a command cut short may have left things half done, and /tmp may be empty. \
First check where the work stands (git status, your files, the outputs), then carry on from there: start again what was lost and is still needed, \
do not redo what is finished. If all was finished, just report.";
    if !s.orders.is_empty() { t += &format!("\nThe orders you were on, as a reminder:\n{}", s.orders.iter().map(|o| crate::decisions::bare(o).unwrap_or_else(|| clip(o))).collect::<Vec<_>>().join("\n")); }
    t
}

pub async fn resume(app: &Arc<App>) -> anyhow::Result<String> {
    let _resuming = app.resuming.lock().await;
    let Some(p) = app.paused.lock().unwrap().take() else { return Ok("The fleet is not paused.".into()) };
    app.asked.lock().unwrap().extend(p.asked.iter().copied());
    app.held.lock().unwrap().extend(p.held.iter().copied());
    app.accepted.lock().unwrap().extend(p.accepted.iter().copied());
    app.locks.lock().await.extend(p.locks.iter().cloned().map(|(path, who, op)| (path, (who, op))));
    for ((ship, op), head) in &p.reviewed {
        let db = app.db.lock().await;
        if db.reviewed(*ship, *op)?.is_none() { db.set_reviewed(*ship, *op, head)?; }
    }
    app.worktrees.lock().unwrap().extend(p.worktrees.iter().cloned());
    // Empty when a resume that failed in part is done again: those are at work already.
    if !p.steps.is_empty() { *app.steps.lock().unwrap() = p.steps.clone(); }
    app.emit(json!({"kind": "paused", "at": null}));
    for k in &p.asked { app.state(k.0, k.1, "waiting", "question to the Admiral"); }
    let ships: HashMap<i64, crate::db::Ship> = app.db.lock().await.ships()?.into_iter().map(|s| (s.id, s)).collect();
    let minutes = (crate::now() - p.at).max(0) / 60_000;
    let (mut back, mut failed): (HashMap<i64, Vec<String>>, Pause) = (HashMap::new(), Pause { at: p.at, ..Default::default() });
    let mut why = vec![];
    // The recap the Admiral reads: who takes up what, where.
    let names: HashMap<i64, String> = app.db.lock().await.operations()?.into_iter()
        .map(|o| (o.id, if o.kind == "dm" { "direct line".into() } else { format!("#{}", o.name) })).collect();
    let mut recap = vec![];
    let woken: std::collections::HashSet<(i64, i64)> = p.ships.iter().map(|s| (s.ship, s.op)).collect();
    for s in p.ships {
        let Some(ship) = ships.get(&s.ship) else { continue };
        let waiting = p.mail.iter().filter(|m| m.ship == s.ship && m.op == s.op).count();
        recap.push(format!("- **@{}** in {}: {}{}{}{}", ship.name, names.get(&s.op).map_or("?", String::as_str),
            if s.midturn { "stopped mid-turn" } else { "turn over, shells cut" },
            if s.doing.is_empty() { String::new() } else { format!(", last: {}", s.doing) },
            if s.shells.is_empty() { String::new() } else { format!(", {} shell{} to restart ({})", s.shells.len(), if s.shells.len() > 1 { "s" } else { "" }, s.shells.join("; ")) },
            if waiting > 0 { format!(", {waiting} message{} delivered", if waiting > 1 { "s" } else { "" }) } else { String::new() }));
        match agent::wake(app.clone(), ship.clone(), s.op, &s.reply_to, &wake(&s, minutes), &s.orders).await {
            Ok(()) => back.entry(s.op).or_default().push(format!("@{}", ship.name)),
            Err(e) => { why.push(format!("@{}: {e}", ship.name)); failed.ships.push(s); }
        }
    }
    let others = p.mail.iter().filter(|m| !woken.contains(&(m.ship, m.op))).count();
    for m in p.mail {
        let Some(ship) = ships.get(&m.ship) else { continue };
        crate::review::owe_again(app, (m.ship, m.op), &m.from, &m.text, &m.owed);
        if let Err(e) = agent::send(app.clone(), ship.clone(), m.op, &m.from, &m.text).await { why.push(format!("@{}: {e}", ship.name)); failed.mail.push(m); }
    }
    for (op, names) in &back { app.post(*op, "system", "text", &format!("▶ Fleet resumed: {} back to work.", names.join(", "))).await; }
    if !why.is_empty() {
        // Nothing is lost: those who could not start stay in the pause.
        *app.paused.lock().unwrap() = Some(failed);
        app.save_pause().await?;
        app.emit(json!({"kind": "paused", "at": p.at}));
        return Ok(format!("⚠ Some ships could not resume; `/resume` tries them again.\n- {}", why.join("\n- ")));
    }
    // Erased only now: had the application died during the resume, it could be done again.
    app.save_pause().await?;
    let n: usize = back.values().map(Vec::len).sum();
    let head = match n { 0 => "▶ **Fleet resumed.** No ship had work under way.".to_string(), 1 => "▶ **Fleet resumed.** 1 ship is back to work:".into(),
                         n => format!("▶ **Fleet resumed.** {n} ships are back to work:") };
    let tail = [
        (others > 0).then(|| format!("{others} message{} sent during the pause delivered to other ships.", if others > 1 { "s" } else { "" })),
        (!p.asked.is_empty()).then(|| format!("{} question{} still await{} your answer.", p.asked.len(), if p.asked.len() > 1 { "s" } else { "" }, if p.asked.len() > 1 { "" } else { "s" })),
    ].into_iter().flatten().collect::<Vec<_>>().join(" ");
    Ok([head, recap.join("\n"), tail].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ship_learns_what_she_lost() {
        let s = Stopped { ship: 1, op: 2, doing: String::new(), shells: vec!["Tests (~10 min)".into()], reply_to: "Nagato".into(),
                          orders: vec!["[Nagato] run the tests".into()], midturn: false };
        let t = wake(&s, 12);
        assert!(t.contains("paused 12 min ago") && t.contains("Tests (~10 min)") && t.contains("run the tests") && !t.contains("middle of your turn"));
    }

    #[tokio::test]
    async fn a_pause_keeps_the_questions_the_admiral_has_not_answered() {
        let app = crate::open_app(":memory:", String::new()).unwrap();
        app.asked.lock().unwrap().insert((1, 1));
        // His message settles what decisions::answered says it does, not every question of hers.
        let mail = |ship| Mail { ship, op: 1, from: "Admiral".into(), text: String::new(), owed: String::new() };
        *app.paused.lock().unwrap() = Some(Pause { asked: vec![(2, 1), (3, 1)], mail: vec![mail(2)], ..Default::default() });
        assert_eq!(app.open_questions(), [(1, 1), (2, 1), (3, 1)].into());
        app.unasked(2, 1).await;
        assert_eq!(app.open_questions(), [(1, 1), (3, 1)].into());
    }

    #[test]
    fn a_pause_survives_storage() {
        let p = Pause { at: 5, asked: vec![(1, 2)], reviewed: vec![((3, 2), "abc".into())], locks: vec![("f".into(), "Atago".into(), 2)], ..Default::default() };
        let q: Pause = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert!(q.asked == p.asked && q.reviewed == p.reviewed && q.locks == p.locks && q.at == 5);
    }

    #[test]
    fn an_older_version_can_read_a_new_pause() {
        let v = serde_json::to_value(Pause::default()).unwrap();
        for k in ["at", "ships", "mail", "asked", "held", "locks", "reviewed", "worktrees"] { assert!(v.get(k).is_some(), "{k}"); }
    }
}
