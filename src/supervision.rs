//! Supervision: what the lookout (lookout.rs) cannot see from a single turn. What was under way is written down, so that a
//! stop of Admiralty itself loses nothing; a state that contradicts the facts is put right; a ship that goes round in
//! circles, or whose turn never ends, is reported; and what a flagship was told and did not settle goes to the Admiral.

use crate::{agent, decisions::FROM, lookout, App, Key};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// So many calls in a row, of so few different ones, are a circle.
const CIRCLE: (usize, usize) = (12, 3);

/// What the supervision did since the start, for /status, and when it last looked.
#[derive(Default)]
pub struct Log { pub beat: Option<Instant>, pub taken_up: u32, pub restarted: u32, pub righted: u32 }

/// A ship's work under way, as it is written down.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct Work { ship: i64, op: i64, reply_to: String, orders: Vec<String>, shells: Vec<String>, tries: u32, midturn: bool }

fn work(app: &App) -> Vec<Work> {
    let busy = app.busy.lock().unwrap().clone();
    let broken = app.broken.lock().unwrap().clone();
    // Those Claude Code follows: it wakes her at their end, and is gone with this program.
    let shells: HashMap<Key, Vec<String>> = app.shells.lock().unwrap().iter().filter(|(_, s)| !s.0.is_empty())
        .map(|(k, s)| (*k, s.0.iter().map(|x| x.label.clone()).collect())).collect();
    let mut keys: Vec<Key> = busy.iter().chain(broken.keys()).chain(shells.keys()).copied().collect();
    keys.sort_unstable();
    keys.dedup();
    keys.into_iter().map(|k| {
        let b = broken.get(&k);
        let mut orders = b.map(|b| b.orders.clone()).unwrap_or_default();
        for o in app.orders.lock().unwrap().get(&k).into_iter().flatten() { if !o.contains(lookout::NOTE) && !orders.contains(o) { orders.push(o.clone()); } }
        let last = app.reply_to.lock().unwrap().get(&k).cloned().unwrap_or_default();
        let mail: Vec<String> = app.inbox.lock().unwrap().get(&k).into_iter().flatten().map(|m| m.0.clone()).collect();
        let to = agent::recipients(b.map(|b| b.reply_to.as_str()).into_iter().chain([last.as_str()]).chain(mail.iter().map(String::as_str)));
        Work { ship: k.0, op: k.1, reply_to: to.join(","), orders, shells: shells.get(&k).cloned().unwrap_or_default(),
               tries: b.map_or(0, |b| b.tries), midturn: busy.contains(&k) || b.is_some() }
    }).collect()
}

/// Writes down what is under way when it changes, and once a minute, which says until when it was. A pause keeps its own.
pub async fn journal(app: Arc<App>) {
    let Some(after) = lookout::after() else { return };
    let mut last: Option<(Vec<Work>, Instant)> = None;
    loop {
        tokio::time::sleep((after / 30).min(Duration::from_secs(2))).await;
        let now = if app.paused_at().is_some() { vec![] } else { work(&app) };
        if last.as_ref().is_some_and(|(l, at)| *l == now && (now.is_empty() || at.elapsed() < Duration::from_secs(60))) { continue; }
        let Ok(body) = serde_json::to_string(&now) else { continue };
        if app.db.lock().await.set_under_way(&body).is_ok() { last = Some((now, Instant::now())); }
    }
}

/// At the start: what an earlier run left under way is taken up again, as a turn that broke off.
pub async fn restore(app: &App) {
    if lookout::after().is_none() || app.paused_at().is_some() { return; }
    let Some((body, at)) = app.db.lock().await.under_way().ok().flatten() else { return };
    let all: Vec<Work> = serde_json::from_str(&body).unwrap_or_default();
    let ago = Duration::from_millis((crate::now() - at).max(0) as u64);
    for w in all {
        let mut why = "Admiralty itself was stopped or restarted".to_string();
        if !w.midturn { why += ", while commands of yours ran in the background"; }
        if !w.shells.is_empty() { why += &format!("; these may have ended with it: {}", w.shells.join("; ").chars().take(400).collect::<String>()); }
        lookout::restored(app, (w.ship, w.op), &why, &w.reply_to, w.orders, w.tries, ago);
    }
}

/// Notes a call of hers.
pub fn acted(app: &App, key: Key, tool: &str, input: &Value) {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (tool, input.to_string()).hash(&mut h);
    let mut all = app.acts.lock().unwrap();
    let v = all.entry(key).or_default();
    if v.len() == CIRCLE.0 { v.pop_front(); }
    v.push_back(h.finish());
}

/// Her last calls repeat each other.
pub fn circling(app: &App, key: Key) -> bool {
    app.acts.lock().unwrap().get(&key).is_some_and(|v| v.len() == CIRCLE.0 && v.iter().collect::<HashSet<_>>().len() <= CIRCLE.1)
}

/// How long the turn she is in has lasted.
pub fn turn_age(app: &App, key: Key) -> Option<Duration> {
    if !app.busy.lock().unwrap().contains(&key) { return None; }
    app.meters.lock().unwrap().get(&key).and_then(|m| m.began).map(|b| b.elapsed())
}

/// To the Admiral himself: in the operation, and on his desktop.
pub async fn call_admiral(app: &App, op: i64, text: &str) {
    if app.post(op, "system", "text", &format!("🆘 @Admiral {text}")).await { crate::notify("A ship is stuck", text); }
}

/// Ends her process, by force if it does not listen. The end of its reader (agent.rs) has her taken up again.
pub fn restart(app: &Arc<App>, key: Key, pid: u32) {
    app.watched.lock().unwrap().restarted += 1;
    let app = app.clone();
    tokio::spawn(async move {
        for signal in ["-TERM", "-KILL"] {
            if app.pids.lock().unwrap().get(&key).copied() != Some(pid) { return; }
            let _ = tokio::process::Command::new("kill").arg(signal).arg(pid.to_string()).stderr(std::process::Stdio::null()).status().await;
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    });
}

/// What the looks remember from one to the next.
#[derive(Default)]
pub struct Memory {
    odd: HashMap<(Key, &'static str), Instant>,
    circles: HashMap<Key, Instant>,
    long: HashMap<Key, (Instant, u32)>,
    shells: HashSet<(Key, String, i64)>,
    shown: HashMap<Key, String>,
}

pub async fn look(app: &Arc<App>, after: Duration, m: &mut Memory) {
    contradictions(app, after, m).await;
    turns(app, after, m).await;
    old_shells(app, after, m).await;
}

/// States that cannot be: put right once they have lasted, for each of them is normal for an instant.
async fn contradictions(app: &Arc<App>, after: Duration, m: &mut Memory) {
    let busy = app.busy.lock().unwrap().clone();
    let states = app.states.lock().unwrap().clone();
    let pids = app.pids.lock().unwrap().clone();
    let mail: Vec<Key> = app.inbox.lock().unwrap().iter().filter(|(_, v)| !v.is_empty()).map(|(k, _)| *k).collect();
    // At work without a process.
    let mut odd: Vec<(Key, &'static str)> = busy.iter().filter(|k| !pids.contains_key(k)).map(|k| (*k, "process")).collect();
    // Mail, and no turn at whose end it would be handed over.
    odd.extend(mail.into_iter().filter(|k| !busy.contains(k)).map(|k| (k, "mail")));
    for (k, (state, doing)) in &states {
        // Shown at work without a turn. A review and a compaction run without one, and a scout may outlive it.
        if busy.contains(k) || !matches!(state.as_str(), "thinking" | "working") || doing.starts_with("review:") { continue; }
        if app.shells.lock().unwrap().contains_key(k) || app.own_answers.lock().unwrap().get(k).is_some_and(|v| !v.is_empty()) { continue; }
        odd.push((*k, "state"));
    }
    m.odd.retain(|k, _| odd.contains(k));
    for (key, what) in odd {
        if m.odd.entry((key, what)).or_insert_with(Instant::now).elapsed() < after / 5 { continue; }
        m.odd.remove(&(key, what));
        let Some(me) = lookout::ship(app, key.0).await else { continue };
        app.watched.lock().unwrap().righted += 1;
        let said = match what {
            "state" => "was shown at work without being in a turn",
            "mail" => "had messages that nothing handed to her",
            _ => "counted as at work without a process",
        };
        app.post(key.1, "system", "text", &format!("🔭 @{} {said}: put right.", me.name)).await;
        if what == "state" { app.state(key.0, key.1, if pids.contains_key(&key) { "standby" } else { "docked" }, ""); }
        else { agent::release(app, me, key.1, what == "process").await; }
    }
}

/// Turns that go round in circles, or that last.
async fn turns(app: &Arc<App>, after: Duration, m: &mut Memory) {
    let busy: Vec<Key> = app.busy.lock().unwrap().iter().copied().collect();
    let began: HashMap<Key, Instant> = { let all = app.meters.lock().unwrap(); busy.into_iter().filter_map(|k| Some((k, all.get(&k)?.began?))).collect() };
    m.circles.retain(|k, at| began.get(k) == Some(at));
    m.long.retain(|k, v| began.get(k) == Some(&v.0));
    for (key, at) in began {
        let (Some(o), Some(me)) = (lookout::open(app, key.1).await, lookout::ship(app, key.0).await) else { continue };
        let alone = o.kind == "dm" || o.flagship == key.0;
        let doing = lookout::doing(app, key);
        if circling(app, key) && !m.circles.contains_key(&key) {
            m.circles.insert(key, at);
            let text = format!("@{} seems to go round in circles: her last {} actions are the same few, over and over (now: {doing}).", me.name, CIRCLE.0);
            if alone { call_admiral(app, key.1, &format!("{text} Write to her with ! in front to break in, or recall her.")).await; }
            else { lookout::tell(app, &o, key.0, &format!("{text} If she waits for something, let her; else recall_ship, then send_message with what to do differently. You are told this once a turn.")).await; }
        }
        // One with nobody above her: the Admiral sees a line, later, and is not called.
        let unit = after * if alone { 8 } else { 4 };
        let next = m.long.get(&key).map_or(1, |v| v.1);
        if at.elapsed() < unit * next || app.states.lock().unwrap().get(&key).is_some_and(|s| s.0 == "waiting") { continue; }
        m.long.insert(key, (at, next.saturating_mul(2)));
        let text = format!("@{} has been in the same turn for {} min without a report. Last action: {doing}.", me.name, lookout::minutes(at.elapsed()));
        if alone { app.post(key.1, "system", "text", &format!("🔭 {text}")).await; }
        else { lookout::tell(app, &o, key.0, &format!("{text} Look at what she did lately (fleet_status, her files): if it moves forward, let her go on and answer in a word; \
if not, recall_ship, then send_message with what to do differently, or reassign_task. You hear of it again if it lasts twice as long.")).await; }
    }
}

/// Commands in the background past the longest that Claude Code allows them: she who waits for one is asked to look.
async fn old_shells(app: &Arc<App>, after: Duration, m: &mut Memory) {
    let now = crate::now();
    let all: Vec<(Key, String, i64)> = app.shells.lock().unwrap().iter().flat_map(|(k, s)| s.0.iter().map(|x| (*k, x.label.clone(), x.since)).collect::<Vec<_>>()).collect();
    m.shells.retain(|x| all.contains(x));
    for x in all {
        if now - x.2 < (after * 9).as_millis() as i64 || m.shells.contains(&x) || app.busy.lock().unwrap().contains(&x.0) { continue; }
        let (Some(_), Some(me)) = (lookout::open(app, x.0.1).await, lookout::ship(app, x.0.0).await) else { continue };
        let _ = crate::deliver(app.clone(), me, x.0.1, FROM, &format!("Your command in the background \"{}\" has been running for {} min. If it is meant to stay (a server), go on standby again; \
if you wait for its end, look at its output now: does it still move forward? If it hangs, stop it, carry on with your order, and report.", x.1, (now - x.2) / 60_000)).await;
        m.shells.insert(x);
    }
}

/// Tells the page which ships are in trouble, when that changes.
pub fn show(app: &App, m: &mut Memory) {
    let now = troubles(app);
    for (k, t) in &now { if m.shown.get(k) != Some(t) { app.emit(json!({"kind": "trouble", "ship": k.0, "op": k.1, "trouble": t})); } }
    for k in m.shown.keys().filter(|k| !now.contains_key(k)) { app.emit(json!({"kind": "trouble", "ship": k.0, "op": k.1, "trouble": null})); }
    m.shown = now;
}

/// Every ship in trouble, in every operation.
pub fn troubles(app: &App) -> HashMap<Key, String> {
    let mut keys: Vec<Key> = app.busy.lock().unwrap().iter().copied().collect();
    keys.extend(app.broken.lock().unwrap().keys());
    keys.into_iter().filter_map(|k| lookout::trouble(app, k).map(|t| (k, t))).collect()
}

/// One line for /status and fleet_status: that somebody watches, or that nobody does.
pub fn line(app: &App) -> String {
    let Some(after) = lookout::after() else { return "off (ADMIRALTY_LOOKOUT_S=0): a stuck ship is not noticed".into() };
    if app.paused_at().is_some() { return "waits while the fleet is paused".into(); }
    let w = app.watched.lock().unwrap();
    let Some(ago) = w.beat.map(|b| b.elapsed()) else { return "starting".into() };
    if ago > late(after) { return format!("⚠ STOPPED, last look {} min ago", lookout::minutes(ago)); }
    format!("on, last look {} s ago; since the start: {} broken turns taken up, {} silent ships started again, {} wrong states put right", ago.as_secs(), w.taken_up, w.restarted, w.righted)
}

/// Without a look for so long, the supervision itself hangs.
fn late(after: Duration) -> Duration { (after / 3).max(Duration::from_secs(20)) }

/// Who watches the watcher: starts it again when it died or hangs, and says so.
pub async fn keep(app: Arc<App>) {
    let Some(after) = lookout::after() else { return };
    let mut said = false;
    app.watched.lock().unwrap().beat = Some(Instant::now());
    let mut look = tokio::spawn(lookout::watch(app.clone()));
    loop {
        tokio::time::sleep((after / 30).min(Duration::from_secs(30))).await;
        let hangs = app.watched.lock().unwrap().beat.is_some_and(|b| b.elapsed() > late(after));
        if !look.is_finished() && !hangs { said = false; continue; }
        // One that hangs waits for something: aborted, it lets go of what it holds.
        look.abort();
        if !said {
            said = true;
            eprintln!("the supervision had stopped looking: started again");
            // Not waited for: the database may be what hangs.
            tokio::task::spawn_blocking(|| crate::notify("Supervision", "It had stopped looking, and was started again."));
        }
        app.watched.lock().unwrap().beat = Some(Instant::now());
        look = tokio::spawn(lookout::watch(app.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_few_calls_over_and_over_are_a_circle() {
        let app = crate::open_app(":memory:", String::new()).unwrap();
        for n in 0..CIRCLE.0 {
            assert!(!circling(&app, (2, 1)));
            acted(&app, (2, 1), "Bash", &json!({"command": format!("test {}", n % 2)}));
        }
        assert!(circling(&app, (2, 1)));
        // Edit and test, edit and test: the edits differ.
        for n in 0..CIRCLE.0 { acted(&app, (2, 1), if n % 2 == 0 { "Edit" } else { "Bash" }, &json!({"new": if n % 2 == 0 { n } else { 0 }})); }
        assert!(!circling(&app, (2, 1)));
    }

    #[tokio::test]
    async fn what_was_under_way_outlives_the_program() {
        let app = crate::open_app(":memory:", String::new()).unwrap();
        app.busy.lock().unwrap().insert((2, 1));
        app.orders.lock().unwrap().insert((2, 1), vec!["[Nagato] build".into()]);
        app.reply_to.lock().unwrap().insert((2, 1), "Nagato".into());
        app.set_followed((3, 1), vec![crate::shells::Shell { label: "render".into(), since: 1 }]);
        let body = serde_json::to_string(&work(&app)).unwrap();
        let next = crate::open_app(":memory:", String::new()).unwrap();
        next.db.lock().await.set_under_way(&body).unwrap();
        restore(&next).await;
        let all = next.broken.lock().unwrap();
        assert_eq!((all[&(2, 1)].reply_to.as_str(), all[&(2, 1)].orders.len()), ("Nagato", 1));
        assert!(all[&(3, 1)].why.contains("render"));
    }

    #[tokio::test]
    async fn a_state_without_a_turn_is_put_right() {
        let app = crate::open_app(":memory:", String::new()).unwrap();
        app.state(2, 1, "working", "Bash: x");
        let (mut m, after) = (Memory::default(), Duration::from_millis(50));
        contradictions(&app, after, &mut m).await;
        assert_eq!(app.states.lock().unwrap()[&(2, 1)].0, "working");
        tokio::time::sleep(after).await;
        contradictions(&app, after, &mut m).await;
        assert_eq!(app.states.lock().unwrap()[&(2, 1)].0, "docked");
    }
}
