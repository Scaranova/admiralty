//! Shells a ship left running after her turn: those Claude Code follows itself (run_in_background), and
//! those she detached on her own (nohup, &, setsid), found by the mark every child of her process inherits.

use crate::{now, App, Key};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, PartialEq, Serialize)]
pub struct Shell { pub label: String, pub since: i64 }

/// What each ship still runs: (followed by Claude Code, detached).
pub type Running = HashMap<Key, (Vec<Shell>, Vec<Shell>)>;

/// Environment variable carried by a ship's process and everything it starts.
pub const MARK: &str = "ADMIRALTY_CREW";
const SCAN_EVERY: std::time::Duration = std::time::Duration::from_secs(4);
const LABEL_CHARS: usize = 160;

/// The port tells two daemons of this machine apart: their ships have the same numbers.
pub fn mark(ship: i64, op: i64) -> String {
    format!("{}/{ship}/{op}", crate::addr().rsplit(':').next().unwrap_or(""))
}

fn clip(t: &str) -> String {
    let one = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > LABEL_CHARS { one.chars().take(LABEL_CHARS).collect::<String>() + "…" } else { one }
}

/// The `background_tasks_changed` event: always the full list.
pub fn followed(v: &Value) -> Vec<Shell> {
    v["tasks"].as_array().into_iter().flatten().map(|t| {
        let label = t["description"].as_str().unwrap_or("shell");
        let label = if t["task_type"] == "local_bash" { label.to_string() } else { format!("📡 {label}") };
        Shell { label: clip(&label), since: t["start_time"].as_i64().unwrap_or_else(now) }
    }).collect()
}

struct Proc { pid: u32, parent: u32, owner: Key, cmd: String, since: i64 }

/// Every process of this user that carries this daemon's mark. Empty where there is no /proc.
fn marked() -> Vec<Proc> {
    let boot = std::fs::read_to_string("/proc/stat").ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("btime ").and_then(|v| v.trim().parse::<i64>().ok()))).unwrap_or(0);
    let (key, port) = (format!("{MARK}="), format!("{}/", mark(0, 0).split('/').next().unwrap_or("")));
    std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| {
        let pid: u32 = e.file_name().to_str()?.parse().ok()?;
        let env = std::fs::read(e.path().join("environ")).ok()?;
        let owner = env.split(|b| *b == 0).find_map(|v| std::str::from_utf8(v).ok()?.strip_prefix(&key))?.strip_prefix(&port)?;
        let (ship, op) = owner.split_once('/')?;
        let cmd = String::from_utf8_lossy(&std::fs::read(e.path().join("cmdline")).ok()?).replace('\0', " ");
        // After the name, which may hold spaces: state, parent, … and the start time in ticks (100 a second).
        let stat = std::fs::read_to_string(e.path().join("stat")).ok()?;
        let f: Vec<&str> = stat.rsplit_once(") ")?.1.split(' ').collect();
        Some(Proc { pid, parent: f.get(1)?.parse().ok()?, owner: (ship.parse().ok()?, op.parse().ok()?), cmd,
                    since: (boot + f.get(19)?.parse::<i64>().ok()? / 100) * 1000 })
    }).collect()
}

/// Everything the ships started that still runs.
pub fn crew() -> Vec<u32> {
    marked().into_iter().map(|p| p.pid).filter(|p| *p != std::process::id()).collect()
}

/// Ends the ships' own processes that an earlier run of this daemon left behind (not the commands they started): each would
/// write in the same conversation as the one that follows it. Only for a daemon that holds its port and has started none.
#[cfg(not(test))]
pub async fn stop_orphans() {
    let left = || tokio::task::spawn_blocking(|| marked().into_iter().filter(|p| p.cmd.contains("--permission-prompt-tool mcp__admiralty__approve"))
        .map(|p| p.pid.to_string()).collect::<Vec<_>>());
    for signal in ["-TERM", "-KILL"] {
        for n in 0..20 {
            let pids = left().await.unwrap_or_default();
            if pids.is_empty() { return; }
            if n == 0 { let _ = tokio::process::Command::new("kill").arg(signal).args(&pids).stderr(std::process::Stdio::null()).status().await; }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }
}

/// When the oldest command under this process began (not her hub, nor a server of hers): in milliseconds.
pub fn oldest_command(pid: u32) -> Option<i64> {
    marked().into_iter().filter(|p| p.parent == pid && ["bash", "sh", "zsh"].contains(&p.cmd.split(' ').next().unwrap_or("").rsplit('/').next().unwrap_or(""))).map(|p| p.since).min()
}

/// Marked processes whose parent is not: what outlived the ship's own process tree.
fn detached(all: Vec<Proc>, ships: &HashSet<u32>) -> HashMap<Key, Vec<Shell>> {
    let pids: HashSet<u32> = all.iter().map(|p| p.pid).collect();
    let mut out: HashMap<Key, Vec<Shell>> = HashMap::new();
    for p in all {
        // A ship's own process, also while it is being stopped, is no shell.
        if pids.contains(&p.parent) || ships.contains(&p.pid) || p.cmd.contains("mcp__admiralty__approve") || p.cmd.is_empty() { continue; }
        out.entry(p.owner).or_default().push(Shell { label: clip(&p.cmd), since: p.since });
    }
    for v in out.values_mut() { v.sort_by_key(|s| s.since); }
    out
}

impl App {
    /// Changes what a ship runs, and tells the page when it differs.
    fn set_shells(&self, key: Key, change: impl FnOnce(&mut (Vec<Shell>, Vec<Shell>))) {
        let mut m = self.shells.lock().unwrap();
        let mut now = m.get(&key).cloned().unwrap_or_default();
        change(&mut now);
        if now == m.get(&key).cloned().unwrap_or_default() { return; }
        let list: Vec<&Shell> = now.0.iter().chain(&now.1).collect();
        self.emit(json!({"kind": "shells", "ship": key.0, "op": key.1, "shells": list}));
        if list.is_empty() { m.remove(&key); } else { m.insert(key, now); }
    }

    pub fn set_followed(&self, key: Key, list: Vec<Shell>) { self.set_shells(key, |s| s.0 = list); }

    pub fn running(&self) -> Vec<Value> {
        self.shells.lock().unwrap().iter()
            .map(|((s, o), (a, b))| json!({"ship": s, "op": o, "shells": a.iter().chain(b).collect::<Vec<_>>()})).collect()
    }

    /// "2 shells still running: …", for /status and the other ships.
    pub fn shells_line(&self, ship: i64, op: i64) -> Option<String> {
        let m = self.shells.lock().unwrap();
        let (a, b) = m.get(&(ship, op))?;
        let l: Vec<String> = a.iter().chain(b).map(|s| format!("{} ({} min)", s.label, (now() - s.since).max(0) / 60000)).collect();
        Some(format!("{} shell{} still running: {}", l.len(), if l.len() > 1 { "s" } else { "" }, l.join("; ")))
    }
}

/// Looks for detached shells for as long as the daemon lives.
pub async fn watch(app: Arc<App>) {
    loop {
        let ships: HashSet<u32> = app.pids.lock().unwrap().values().copied().collect();
        let found = tokio::task::spawn_blocking(move || detached(marked(), &ships)).await.unwrap_or_default();
        let known: Vec<Key> = app.shells.lock().unwrap().keys().copied().chain(found.keys().copied()).collect();
        for k in known { app.set_shells(k, |s| s.1 = found.get(&k).cloned().unwrap_or_default()); }
        tokio::time::sleep(SCAN_EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: u32, cmd: &str) -> Proc { Proc { pid, parent, owner: (3, 6), cmd: cmd.into(), since: pid as i64 } }

    #[test]
    fn only_what_left_the_ships_tree_is_detached() {
        let all = vec![p(10, 1, "claude -p"), p(11, 10, "bash -c build"), p(20, 1, "bash  long.sh\n"), p(21, 20, "sleep 5"),
                       p(30, 1, "claude --permission-prompt-tool mcp__admiralty__approve")];
        let d = detached(all, &HashSet::from([10]));
        assert_eq!(d[&(3, 6)].iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["bash long.sh"]);
    }

    #[test]
    fn followed_replaces_the_list() {
        let v = json!({"tasks": [{"task_type": "local_bash", "description": "Run tests", "start_time": 5}]});
        assert!(followed(&v) == vec![Shell { label: "Run tests".into(), since: 5 }]);
        assert!(followed(&json!({"tasks": []})).is_empty());
    }
}
