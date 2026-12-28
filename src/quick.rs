//! The quick judge (ADMIRALTY_QUICK_JUDGE): a request that reaches a supervisor in the middle of a turn would wait for its
//! end, often minutes. A fresh small call reads it at once instead. It can only grant: what it leaves, or cannot answer in
//! time, goes to the supervisor as before.

use crate::{agent, db::{Operation, Ship}, App};
use serde_json::Value;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const MODEL: &str = "sonnet";
const LIMIT: Duration = Duration::from_secs(25);
/// A longer input is left to the supervisor.
const WHOLE: usize = 60_000;

/// Words of what needs the Admiral's own order or reaches outside: never put to a small model. A word too many costs a wait.
const LEFT: [&str; 15] = ["sudo", "pkexec", "doas", "su", "systemctl", "ssh", "scp", "mail", "sendmail", "smtplib", "gh", "shutdown", "reboot", "mkfs", "credentials"];

fn never(input: &str) -> bool {
    let low = input.to_lowercase();
    let mut words = low.split(|c: char| !c.is_alphanumeric());
    let git = low.contains("git");
    words.any(|w| LEFT.contains(&w) || git && w == "push")
}

fn cut(t: &str, n: usize) -> String { t.chars().take(n).collect() }

/// What she needs to judge it: the work, its limits, and the request whole.
async fn question(app: &App, me: &Ship, o: &Operation, tool: &str, input: &str, why: &str) -> anyhow::Result<String> {
    let told = app.orders.lock().unwrap().get(&(me.id, o.id)).cloned().unwrap_or_default();
    let cwd = app.worktrees.lock().unwrap().get(&(me.id, o.id)).cloned().unwrap_or_else(|| o.workdir.clone());
    let out = crate::fleet::output_folder(app, o.id).unwrap_or_default();
    let db = app.db.lock().await;
    let tasks = db.tasks(o.id)?;
    let orders: Vec<String> = agent::open_orders(&tasks, me).iter()
        .map(|t| format!("{}: {}", t["title"].as_str().unwrap_or(""), cut(t["note"].as_str().unwrap_or(""), 3000))).collect();
    let runs: Vec<String> = crate::elsewhere::run_lines(&db, o.id)?.into_iter().map(|r| r.1).collect();
    let admiral: Vec<String> = db.last_of_kind_by(o.id, "admiral", "text", 3)?.iter().rev().map(|m| cut(&m.body, 1500)).collect();
    let told: Vec<String> = told.iter().rev().take(3).rev().map(|t| cut(t, 3000)).collect();
    Ok(format!("Operation: {}, directory {}. She works in {cwd}. Output folder: {out}\nIts brief: {}\nDeclared runs, not to be disturbed: {}\n\
        The Admiral's last messages: {}\nHer open orders: {}\nWhat she was told for this turn: {}\n\n\
        The request, from {}:\nWhy it is asked: {}\nTool: {tool}\nInput: {input}",
        o.name, o.workdir, cut(&db.brief(o.id)?, 4000), Value::from(runs), Value::from(admiral), Value::from(orders), Value::from(told),
        me.name, if why.is_empty() { "no rule grants it by itself" } else { why }))
}

/// True when it is plainly fine. Everything else, a fault included, is false.
pub async fn grants(app: &App, me: &Ship, o: &Operation, tool: &str, input: &Value, why: &str) -> bool {
    let input = input.to_string();
    if never(&input) || input.chars().count() > WHOLE { return false; }
    let Ok(prompt) = question(app, me, o, tool, &input, why).await else { return false };
    let Ok(Some(v)) = tokio::time::timeout(LIMIT, ask(&prompt)).await else { return false };
    app.officer_tokens(crate::tokens::count(&v["usage"]));
    app.record(0, o.id, "judge", false, &v).await;
    v["is_error"] != true && v["result"].as_str().is_some_and(|r| r.trim() == "GRANT")
}

/// No tool, no settings, no session: it reads and answers.
async fn ask(prompt: &str) -> Option<Value> {
    let mut child = tokio::process::Command::new("claude")
        .args(["-p", "--output-format", "json", "--model", MODEL, "--effort", "low", "--tools", "", "--strict-mcp-config",
               "--no-session-persistence", "--setting-sources", "", "--system-prompt", include_str!("quick_judge.txt")])
        .current_dir(std::env::temp_dir()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    stdin.write_all(prompt.as_bytes()).await.ok()?;
    drop(stdin);
    serde_json::from_slice(&child.wait_with_output().await.ok()?.stdout).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_needs_the_admirals_word_is_never_put_to_it() {
        for c in ["cargo test && git push origin main", "git -C /x push", "sudo ls", "gh pr create", "echo x | mail a", "cat ~/.claude/.credentials.json", "ssh host ls"] {
            assert!(super::never(c), "{c}");
        }
        for c in ["rm -rf target/run", "git merge topic", "list.push(1)", "chmod +x a.sh", "issue.sh"] { assert!(!super::never(c), "{c}"); }
    }
}
