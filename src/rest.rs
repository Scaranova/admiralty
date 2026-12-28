//! Ships long on standby: their Claude Code process is closed, about 100 MB each, and the next message resumes the
//! session as after a recall. By then the prompt cache has run out, so the resumed session writes nothing more than the
//! open one would have.

use crate::{App, Key};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Seconds of standby before a ship's process is closed; 0: never.
const AFTER: &str = "ADMIRALTY_REST_S";
/// The longest life of a prompt cache.
const HOUR: f64 = 3600.0;
/// How long a process has to end by itself once its input is closed.
const LEAVE: Duration = Duration::from_secs(10);

/// Nothing of hers goes on, and nothing that lives in her process alone would be lost with it.
fn at_rest(app: &App, key: &Key) -> bool {
    // One lock at a time, each let go before the next.
    let standby = app.states.lock().unwrap().get(key).is_some_and(|s| s.0 == "standby");
    standby
        && !app.busy.lock().unwrap().contains(key)
        && !app.asked.lock().unwrap().contains(key)
        && !app.timers.lock().unwrap().contains(key)
        && !app.shells.lock().unwrap().contains_key(key)
        && !app.in_review.lock().unwrap().contains_key(key)
        && !app.inbox.lock().unwrap().contains_key(key)
        && !app.compacting.lock().unwrap().contains_key(key)
        && app.unread.lock().unwrap().get(key).is_none_or(|v| v.is_empty())
        && app.own_answers.lock().unwrap().get(key).is_none_or(|v| v.is_empty())
}

pub async fn watch(app: Arc<App>) {
    let after = std::env::var(AFTER).ok().and_then(|v| v.parse().ok()).filter(|v: &f64| (0.0..1e9).contains(v)).unwrap_or(HOUR);
    if after == 0.0 { return; }
    let after = Duration::from_secs_f64(after);
    // Since when each is at rest, and when her last turn began: another turn since starts the count again.
    let mut since: HashMap<Key, (Instant, Option<Instant>)> = HashMap::new();
    loop {
        tokio::time::sleep((after / 4).min(Duration::from_secs(60))).await;
        let open: Vec<Key> = if app.paused_at().is_some() { vec![] } else { app.procs.lock().await.keys().copied().collect() };
        let now: Vec<Key> = open.into_iter().filter(|k| at_rest(&app, k)).collect();
        since.retain(|k, _| now.contains(k));
        for key in now {
            let began = app.meters.lock().unwrap().get(&key).and_then(|m| m.began);
            let s = since.entry(key).or_insert((Instant::now(), began));
            if s.1 != began { *s = (Instant::now(), began); }
            if s.0.elapsed() >= after { close(&app, key).await; since.remove(&key); }
        }
    }
}

/// Closes her process's input, at which Claude Code ends. She counts as busy until it has: what reaches her meanwhile
/// waits, and is handed to a new process (agent.rs, the end of the reader).
async fn close(app: &Arc<App>, key: Key) {
    if !at_rest(app, &key) || !app.busy.lock().unwrap().insert(key) { return; }
    let pid = app.pids.lock().unwrap().get(&key).copied();
    app.procs.lock().await.remove(&key);
    let app = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(LEAVE).await;
        let same = app.pids.lock().unwrap().get(&key).copied() == pid;
        if let Some(pid) = pid.filter(|_| same) { let _ = tokio::process::Command::new("kill").arg(pid.to_string()).status().await; }
    });
}
