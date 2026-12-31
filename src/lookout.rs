//! The lookout: no ship stands still unnoticed. A turn that broke off (network, server, limit, a process that died) is
//! taken up again by itself; a ship at work without a sign of life, or on standby with an order under way, is reported
//! to her flagship. A look costs no tokens: a message is sent only when something is wrong.

use crate::{agent, decisions::FROM, App, Key};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use crate::supervision::{call_admiral, restart};
use std::time::{Duration, Instant};

/// Seconds without a sign of life before a ship at work is reported; 0: no lookout. The other delays follow from it.
const AFTER: &str = "ADMIRALTY_LOOKOUT_S";
/// Longer than the longest command Claude Code lets a ship wait for (ten minutes).
const QUARTER: f64 = 900.0;
/// Failed attempts before the flagship hears of it.
const ATTEMPTS: u32 = 6;
pub const NOTE: &str = "Your last turn broke off ";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Network, Server, Limit, Died, Other }

/// A turn that ended before its work did.
#[derive(Clone)]
pub struct Broken { pub why: String, pub kind: Kind, pub since: Instant, pub reply_to: String, pub orders: Vec<String>, pub tries: u32, due: Instant, sent: bool, told: bool, called: bool }

impl Broken {
    /// A process that dies every time would for ever: each attempt reads her whole conversation.
    fn gave_up(&self) -> bool { self.kind == Kind::Died && self.tries >= ATTEMPTS }
}

pub fn after() -> Option<Duration> {
    let s = std::env::var(AFTER).ok().and_then(|v| v.parse().ok()).filter(|v: &f64| (0.0..1e9).contains(v)).unwrap_or(QUARTER);
    (s > 0.0).then(|| Duration::from_secs_f64(s))
}

/// What the error of a turn says about trying again.
pub fn kind_of(error: &str) -> Kind {
    let low = error.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if low.contains("limit") && !low.contains("rate limit") && has(&["reset", "hit your", "usage limit", "limit reached"]) { return Kind::Limit; }
    if has(&["overloaded", "rate limit", "internal server error", "api error: 5", "api error: 429"]) { return Kind::Server; }
    if has(&["can't reach", "connection", "network", "timed out", "eai_again", "enotfound", "econnre", "etimedout", "fetch failed", "socket hang up"]) { return Kind::Network; }
    Kind::Other
}

/// How long until the next attempt, for a delay of 15 minutes: half a minute at first, then up to 15; half an hour for a limit.
fn pause(kind: Kind, tries: u32, after: Duration) -> Duration {
    let halves = if kind == Kind::Limit { 60 } else { [1, 2, 4, 10, 20, 30][tries.min(5) as usize] };
    after / 30 * halves
}

/// Notes a turn that broke off. True when it is the first failure in a row: only that one is worth a line in the chat.
pub fn broke_off(app: &App, key: Key, why: &str, kind: Kind, reply_to: &str, orders: Vec<String>) -> bool {
    let Some(after) = after() else { return true };
    let now = Instant::now();
    let mut all = app.broken.lock().unwrap();
    let first = !all.contains_key(&key);
    let b = all.entry(key).or_insert_with(|| Broken { why: String::new(), kind, since: now, reply_to: String::new(), orders: vec![], tries: 0, due: now, sent: false, told: false, called: false });
    (b.why, b.kind, b.sent) = (why.chars().take(200).collect(), kind, false);
    b.due = now + pause(kind, b.tries, after);
    b.reply_to = agent::recipients([b.reply_to.as_str(), reply_to].into_iter()).join(",");
    for o in orders { if !o.contains(NOTE) && !b.orders.contains(&o) { b.orders.push(o); } }
    first
}

/// What an earlier run of Admiralty left under way (supervision.rs). `tries` goes on from there: work that brings
/// Admiralty itself down must not do so for ever.
pub fn restored(app: &App, key: Key, why: &str, reply_to: &str, orders: Vec<String>, tries: u32, ago: Duration) {
    let now = Instant::now();
    let due = now + pause(Kind::Died, tries, after().unwrap_or_default());
    app.broken.lock().unwrap().insert(key, Broken { why: why.into(), kind: Kind::Died, since: now.checked_sub(ago).unwrap_or(now), reply_to: reply_to.into(),
        orders, tries, due, sent: false, told: false, called: false });
}

/// A turn of hers ended well. What broke off is settled by the turn that took it up, or by one that a new message began;
/// not by a verdict she gave in between (`quiet`).
pub fn ended_well(app: &App, key: Key, quiet: bool) {
    let mut all = app.broken.lock().unwrap();
    if all.get(&key).is_some_and(|b| b.sent || !quiet) { all.remove(&key); }
}

pub fn minutes(d: Duration) -> u64 { d.as_secs() / 60 }

/// What she reads when she takes up her work again. `open`: permission requests still waiting for her, whole.
fn note(b: &Broken, open: &[String]) -> String {
    let head = crate::fleet::PERMISSION_HEAD;
    let mut t = format!("[{FROM}] {NOTE}{} min ago ({}), and nothing of it has gone on since. A command cut short may have left things half done, \
and a permission you asked for then was not given: ask again if you still need it. First check where the work stands (git status, your files, the outputs), \
then carry on from there; do not redo what is finished. If all was finished, just report.", minutes(b.since.elapsed()), b.why);
    let orders: Vec<String> = b.orders.iter().filter(|o| !o.contains(head)).map(|o| crate::decisions::bare(o).unwrap_or_else(|| crate::pause::clip(o))).collect();
    if !orders.is_empty() { t += &format!("\nThe orders you were on, as a reminder:\n{}", orders.join("\n")); }
    for r in open { t += &format!("\nStill waiting for you:\n{}", crate::verdict::by_tool(r)); }
    t
}

async fn requests_to(app: &App, key: Key) -> Vec<String> {
    app.pending.lock().await.values().filter(|p| p.4 == Some(key.0) && p.1 == key.1 && !p.0.is_closed()).map(|p| p.5.clone()).collect()
}

/// For a message that goes to her now: what broke off goes with it (who gets the report, the line).
pub async fn with_mail(app: &App, key: Key) -> Option<(String, String)> {
    let b = {
        let mut all = app.broken.lock().unwrap();
        let b = all.get_mut(&key).filter(|b| b.kind != Kind::Other)?;
        (b.sent, b.tries) = (true, b.tries + 1);
        b.clone()
    };
    Some((b.reply_to.clone(), note(&b, &requests_to(app, key).await)))
}

/// What fleet_status says of a ship that may be stuck.
pub fn trouble(app: &App, key: Key) -> Option<String> {
    let broken = app.broken.lock().unwrap().get(&key).cloned();
    let busy = app.busy.lock().unwrap().contains(&key);
    if let Some(b) = broken.filter(|_| !busy) {
        let next = if b.kind == Kind::Other || b.gave_up() { "she does NOT go on by herself: send_message" } else { "she takes it up again by herself" };
        return Some(format!("her turn broke off {} min ago ({}); {next}", minutes(b.since.elapsed()), b.why));
    }
    if let Some(quiet) = silence(app, key).filter(|q| after().is_some_and(|a| *q >= a)) {
        return Some(format!("no sign of life for {} min, although in a turn: probably stuck (recall_ship, then send_message)", minutes(quiet)));
    }
    (busy && crate::supervision::circling(app, key)).then(|| "goes round in circles: her last actions are the same few, over and over".into())
}

/// Since when a ship in the middle of a turn has shown nothing; None outside a turn, or when she waits for a permission that somebody
/// can still give.
pub fn silence(app: &App, key: Key) -> Option<Duration> {
    if !app.busy.lock().unwrap().contains(&key) { return None; }
    let waiting = app.states.lock().unwrap().get(&key).is_some_and(|s| s.0 == "waiting");
    // The list in use elsewhere for an instant: then she waits, until the next look.
    if waiting && app.pending.try_lock().map_or(true, |p| p.values().any(|p| (p.2, p.1) == key && !p.0.is_closed())) { return None; }
    app.signs.lock().unwrap().get(&key).map(Instant::elapsed)
}

/// The longest a ship's command may last in the foreground when the Admiral set more than Claude Code's ten minutes.
fn longest_command() -> Duration {
    Duration::from_millis(std::env::var("BASH_MAX_TIMEOUT_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0))
}

/// Whether the server can be reached at all: an attempt without a network would only fail again.
async fn reachable() -> bool {
    let base = std::env::var("ANTHROPIC_BASE_URL").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "https://api.anthropic.com".into());
    let (port, rest) = match base.split_once("://") { Some(("http", r)) => (80, r), Some((_, r)) => (443, r), None => (443, base.as_str()) };
    let host = rest.split('/').next().unwrap_or(rest);
    let host = if host.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) { host.to_string() } else { format!("{host}:{port}") };
    matches!(tokio::time::timeout(Duration::from_secs(5), tokio::net::TcpStream::connect(host)).await, Ok(Ok(_)))
}

pub async fn watch(app: Arc<App>) {
    let Some(after) = after() else { return };
    let (mut told, mut idle, mut memory) = (HashMap::new(), HashMap::new(), crate::supervision::Memory::default());
    // Orders from another day wake nobody; those posted from now on count, whoever has them.
    let first = app.db.lock().await.last_task().unwrap_or(i64::MAX);
    loop {
        tokio::time::sleep((after / 30).min(Duration::from_secs(30))).await;
        if app.paused_at().is_some() { told.clear(); idle.clear(); memory = Default::default(); app.watched.lock().unwrap().beat = Some(Instant::now()); continue; }
        take_up(&app, after).await;
        silent(&app, after, &mut told).await;
        crate::supervision::look(&app, after, &mut memory).await;
        idle_orders(&app, after, first, &mut idle).await;
        crate::supervision::show(&app, &mut memory);
        app.watched.lock().unwrap().beat = Some(Instant::now());
    }
}

/// The operation, while it is open and may still spend.
pub async fn open(app: &App, op: i64) -> Option<crate::db::Operation> {
    let o = app.db.lock().await.operation(op).ok()??;
    (o.status != "done" && app.allow_chatter(op).await).then_some(o)
}

pub async fn ship(app: &App, id: i64) -> Option<crate::db::Ship> { app.db.lock().await.ship(id).ok()? }

/// Her last action, in words.
pub fn doing(app: &App, key: Key) -> String {
    app.states.lock().unwrap().get(&key).map(|s| s.1.clone()).filter(|d| !d.is_empty()).unwrap_or_else(|| "thinking".into())
}

/// To the flagship. Not on her own account, nor on a direct line, which admits no other.
pub async fn tell(app: &Arc<App>, o: &crate::db::Operation, about: i64, text: &str) {
    if o.kind == "dm" || o.flagship == about { return; }
    let Some(flagship) = ship(app, o.flagship).await else { return };
    let _ = crate::deliver(app.clone(), flagship, o.id, FROM, text).await;
}

async fn take_up(app: &Arc<App>, after: Duration) {
    let all: Vec<(Key, Broken)> = app.broken.lock().unwrap().iter().map(|(k, b)| (*k, b.clone())).collect();
    let mut online = None;
    for (key, b) in all {
        // At work, on this or on something newer; or the Admiral's answer will wake her.
        if app.busy.lock().unwrap().contains(&key) || app.asked.lock().unwrap().contains(&key) { continue; }
        let Some(o) = open(app, key.1).await else { continue };
        let Some(me) = ship(app, key.0).await else { continue };
        // Told, and nothing came of it; or there is nobody above her to tell.
        if !b.called && b.since.elapsed() >= after * 2 && (b.kind == Kind::Other || b.gave_up()) {
            if let Some(b) = app.broken.lock().unwrap().get_mut(&key) { b.called = true; }
            call_admiral(app, key.1, &format!("the turn of @{} broke off {} min ago ({}), she does not go on by herself, and nobody has settled it. Write to her once the cause is gone.", me.name, minutes(b.since.elapsed()), b.why)).await;
        }
        if !b.told && (b.kind == Kind::Other || b.tries >= ATTEMPTS && b.kind != Kind::Limit) {
            if let Some(b) = app.broken.lock().unwrap().get_mut(&key) { b.told = true; }
            if (o.flagship == key.0 || o.kind == "dm") && b.kind != Kind::Other {
                app.post(key.1, "system", "text", &format!("🔭 @{} could not take up her work in {} attempts ({}): the Admiral is needed.", me.name, b.tries, b.why)).await;
            }
            let next = if b.kind == Kind::Other || b.gave_up() { "She does not go on by herself: find out why (fleet_status), then send her what is left to do with send_message, or give it to another ship." }
                else { "She is started again from time to time; decide whether another ship should take over." };
            tell(app, &o, key.0, &format!("The turn of @{} broke off {} min ago: {}. {next}", me.name, minutes(b.since.elapsed()), b.why)).await;
        }
        if b.kind == Kind::Other || b.gave_up() || Instant::now() < b.due { continue; }
        if matches!(b.kind, Kind::Network | Kind::Server) {
            if online.is_none() { online = Some(reachable().await); }
            if online == Some(false) { continue; }
        }
        let open = requests_to(app, key).await;
        let again = {
            // Recalled, or settled by a message, while this looked.
            let mut all = app.broken.lock().unwrap();
            let Some(x) = all.get_mut(&key).filter(|x| !x.sent) else { continue };
            (x.sent, x.tries) = (true, x.tries + 1);
            x.due = Instant::now() + pause(x.kind, x.tries, after);
            x.tries > 1
        };
        app.watched.lock().unwrap().taken_up += 1;
        if !again { app.post(key.1, "system", "text", &format!("🔭 @{} takes up her work again: her turn had broken off {} min ago.", me.name, minutes(b.since.elapsed()))).await; }
        if let Err(e) = agent::wake(app.clone(), me, key.1, &b.reply_to, &note(&b, &open), &b.orders).await {
            broke_off(app, key, &e.to_string(), Kind::Died, &b.reply_to, vec![]);
        }
    }
}

/// Ships in the middle of a turn whose process has written nothing for `after`: told at once. If it
/// lasts twice as long she is started again, or four times as long when a command may explain it.
async fn silent(app: &Arc<App>, after: Duration, told: &mut HashMap<Key, u32>) {
    let busy: Vec<Key> = app.busy.lock().unwrap().iter().copied().collect();
    let still: HashMap<Key, Duration> = busy.into_iter().filter_map(|k| silence(app, k).filter(|q| *q >= after).map(|q| (k, q))).collect();
    told.retain(|k, _| still.contains_key(k));
    for (key, quiet) in still {
        let next = told.get(&key).copied().unwrap_or(1);
        if quiet < after * next { continue; }
        let (Some(o), Some(me)) = (open(app, key.1).await, ship(app, key.0).await) else { continue };
        told.insert(key, next.saturating_add(1));
        let doing = doing(app, key);
        let pid = app.pids.lock().unwrap().get(&key).copied();
        let n = minutes(quiet);
        let command = pid.and_then(crate::shells::oldest_command);
        // prove_fix builds and tests inside the daemon, for up to an hour.
        let limit = if command.is_some() || doing.contains("prove_fix") { (after * 4).max(longest_command() * 2) } else { after * 2 };
        if let Some(pid) = pid.filter(|_| quiet >= limit) {
            app.post(key.1, "system", "text", &format!("🔭 @{} gave no sign of life for {n} min (last action: {doing}): she is started again, with her orders.", me.name)).await;
            // Not the first time in this work: starting her again does not help.
            if app.broken.lock().unwrap().get(&key).is_some_and(|b| b.tries >= 2) {
                call_admiral(app, key.1, &format!("@{} gets stuck again and again at the same work (last action: {doing}).", me.name)).await;
            }
            restart(app, key, pid);
            continue;
        }
        if next > 1 { continue; }
        let later = minutes(limit);
        if o.flagship == key.0 {
            app.post(key.1, "system", "text", &format!("🔭 @{} gives no sign of life for {n} min (last action: {doing}). After {later} min she is started again.", me.name)).await;
            continue;
        }
        let command = match command {
            Some(at) => format!("a command of hers has been running for {} min", (crate::now() - at).max(0) / 60000),
            None => "no command of hers is running".into(),
        };
        app.post(key.1, "system", "text", &format!("🔭 @{} gives no sign of life for {n} min: her flagship is told.", me.name)).await;
        tell(app, &o, key.0, &format!("@{} is marked at work, but has given no sign of life for {n} min. Last action: {doing}; {command}. \
If the command explains it, let her go on. Else she is stuck: recall_ship, then send_message with what is left to do (a message alone waits for the end of her turn, \
which may never come). If you do nothing and it lasts, she is started again after {later} min of silence, with her orders.", me.name)).await;
    }
}

/// Orders under way whose ship does nothing, and is woken by nothing: her flagship is told once each, then the
/// Admiral, should that change nothing. `first`: the newest order there was at the start.
async fn idle_orders(app: &Arc<App>, after: Duration, first: i64, idle: &mut HashMap<(i64, i64), (Instant, u32)>) {
    let seen: HashSet<Key> = app.meters.lock().unwrap().iter().filter(|(_, m)| m.began.is_some()).map(|(k, _)| *k).collect();
    let mut found = HashSet::new();
    for op in seen.iter().map(|k| k.1).collect::<HashSet<_>>() {
        let Some(o) = open(app, op).await.filter(|o| o.kind != "dm") else { continue };
        if app.asked.lock().unwrap().contains(&(o.flagship, op)) { continue; }
        // Should one still wait although nothing is left before it.
        crate::fleet::release_waiting(app, op).await;
        let (tasks, ships) = { let db = app.db.lock().await; (db.tasks(op).unwrap_or_default(), db.ships().unwrap_or_default()) };
        for me in ships.iter().filter(|x| x.id != o.flagship) {
            let key = (me.id, op);
            let orders: Vec<&Value> = agent::open_orders(&tasks, me).into_iter()
                .filter(|t| crate::fleet::under_way(t) && seen.contains(&key) || t["id"].as_i64().is_some_and(|id| id > first)).collect();
            if orders.is_empty() || app.busy.lock().unwrap().contains(&key) || app.broken.lock().unwrap().contains_key(&key) || app.timers.lock().unwrap().contains(&key) { continue; }
            let shells = app.shells_line(me.id, op);
            // A command in the background may take its two hours.
            let (limit, why) = match &shells {
                Some(l) => (after * 8, l.clone()),
                None if agent::board_if_idle(app, me, op).await.is_empty() => continue,
                None => (after * 2, "nothing of hers is running".into()),
            };
            for id in orders.iter().filter_map(|t| t["id"].as_i64()) {
                found.insert((op, id));
                let (since, told) = idle.entry((op, id)).or_insert((Instant::now(), 0));
                if *told > 1 || since.elapsed() < limit * (*told + 1) { continue; }
                *told += 1;
                if *told > 1 {
                    let flag = ships.iter().find(|x| x.id == o.flagship).map_or("?", |x| x.name.as_str());
                    call_admiral(app, op, &format!("order {id} of @{} has not moved for {} min, and @{flag} was told of it: {why}.", me.name, minutes(since.elapsed()))).await;
                    continue;
                }
                tell(app, &o, me.id, &format!("Order {id} of @{} is open on the board, but she has been on standby for {} min: {why}. \
If it is finished, complete_task; if she waits for something, see that it comes; else send_message with what is left to do. You are told this once.", me.name, minutes(since.elapsed()))).await;
            }
        }
    }
    // At work in between: counted afresh, but nobody is told the same twice.
    idle.retain(|k, v| { if !found.contains(k) { v.0 = Instant::now(); } v.1 > 0 || found.contains(k) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_says_whether_to_try_again() {
        for (e, k) in [("API Error: Can't reach the API server — check your internet or DNS (EAI_AGAIN)", Kind::Network), ("API Error: Connection lost mid-response. The response above may be incomplete.", Kind::Network),
                       ("API Error: Request timed out.", Kind::Network), ("API Error: 529 Overloaded", Kind::Server), ("API Error: 500 Internal server error", Kind::Server),
                       ("You've hit your session limit · resets 3pm", Kind::Limit), ("Claude usage limit reached", Kind::Limit), ("API Error: Rate limit reached", Kind::Server),
                       ("Invalid API key · Please run /login", Kind::Other), ("Prompt is too long", Kind::Other)] {
            assert_eq!(kind_of(e), k, "{e}");
        }
    }

    #[test]
    fn what_broke_off_is_kept_until_it_is_taken_up() {
        let app = crate::open_app(":memory:", String::new()).unwrap();
        assert!(broke_off(&app, (2, 1), "Connection error", Kind::Network, "Nagato", vec!["[Nagato] build".into()]));
        assert!(!broke_off(&app, (2, 1), "Connection error", Kind::Network, "Nagato", vec!["[Nagato] build".into(), "[Nagato] then test".into()]));
        let b = app.broken.lock().unwrap()[&(2, 1)].clone();
        assert_eq!((b.reply_to.as_str(), b.orders.len()), ("Nagato", 2));
        assert!(trouble(&app, (2, 1)).unwrap().contains("broke off"));
        ended_well(&app, (2, 1), true); // a verdict in between
        assert!(app.broken.lock().unwrap().contains_key(&(2, 1)));
        ended_well(&app, (2, 1), false);
        assert!(app.broken.lock().unwrap().is_empty());
    }

    #[test]
    fn silence_counts_only_in_a_turn_that_waits_for_nobody() {
        let app = crate::open_app(":memory:", String::new()).unwrap();
        app.signs.lock().unwrap().insert((2, 1), Instant::now());
        assert!(silence(&app, (2, 1)).is_none());
        app.busy.lock().unwrap().insert((2, 1));
        assert!(silence(&app, (2, 1)).is_some());
        app.state(2, 1, "waiting", "asks @Nagato: x");
        assert!(silence(&app, (2, 1)).is_some(), "nobody holds that request");
        let (tx, _rx) = tokio::sync::oneshot::channel();
        app.pending.try_lock().unwrap().insert(9, (tx, 1, 2, "Bash".into(), Some(1), String::new()));
        assert!(silence(&app, (2, 1)).is_none());
    }
}
