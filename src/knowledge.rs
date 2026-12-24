//! What the ships learned about a repository, shared between them: where things are, how to build and test,
//! traps. Each fact names the files it rests on and the commit it was true at; it is shown as stale once one of
//! those files has changed. A recall costs a database read instead of a new exploration.
//!
//! The Admiral writes and deletes facts by hand (/remember, /forget). His general facts (repo `*`) are known in every
//! repository; no ship can create or delete one. A fact is text that a ship may read: nothing here grants or approves.

use crate::App;
use serde_json::{json, Value};
use tokio::process::Command;

const FACT_CHARS: usize = 2000;
const SHOWN: usize = 8;
/// The repository of a general fact: no path is called so.
const GENERAL: &str = "*";
/// The author of what the Admiral adds by hand: no ship bears that name.
pub const BY_HAND: &str = "Admiral (manual)";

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
    let repo = repo(&dir).await;
    let q = words(query);
    // Outside a repository, the general facts alone apply.
    let mut all = app.db.lock().await.facts(repo.as_deref().unwrap_or(GENERAL))?;
    all.retain(|f| q.is_empty() || score(&q, &f.1, &f.2) > 0);
    all.sort_by_key(|f| std::cmp::Reverse((score(&q, &f.1, &f.2), f.0)));
    let mut out = vec![];
    for (id, fact, files, commit, author, general) in all.into_iter().take(SHOWN) {
        let paths: Vec<&str> = files.lines().filter(|l| !l.is_empty()).collect();
        // Fresh when none of its files changed since; a fact with no file cannot be checked.
        let fresh = if paths.is_empty() || commit.is_empty() { None } else {
            let mut args = vec!["diff", "--quiet", commit.as_str(), "--"];
            args.extend(paths.iter().copied());
            Some(Command::new("git").arg("-C").arg(&dir).args(&args).status().await.map(|s| s.success()).unwrap_or(false))
        };
        let mut v = json!({"id": id, "fact": fact, "files": paths, "by": author,
                           "status": match fresh { Some(true) => "fresh", Some(false) => "stale: its files changed since, check before relying on it", None => "unchecked" }});
        if general { v["general"] = json!(true); }
        out.push(v);
    }
    let mut r = json!({"facts": out});
    if repo.is_none() { r["note"] = json!("not a git repository"); }
    Ok(r)
}

/// A ship's forget_fact: only what belongs to the repository she works in.
pub async fn forget(app: &App, ship: i64, op: i64, id: i64) -> anyhow::Result<Value> {
    let repo = repo(&workdir(app, ship, op).await).await;
    let done = match repo { Some(r) => app.db.lock().await.forget_fact(id, &r)? > 0, None => false };
    Ok(if done { json!({"ok": true}) } else {
        json!({"ok": false, "note": "nothing deleted: no fact with that id belongs to your repository. General facts and those of other repositories are the Admiral's."})
    })
}

/// /remember [--all] <fact>: the Admiral's own fact, for the channel's repository or for all. Ok: saved; Err: why not.
pub async fn by_hand(app: &App, workdir: &str, args: &str) -> anyhow::Result<Result<String, String>> {
    let args = args.trim();
    let general = args.strip_prefix("--all").filter(|r| r.is_empty() || r.starts_with(char::is_whitespace));
    let fact = general.unwrap_or(args).trim();
    if fact.is_empty() {
        return Ok(Err("Nothing was saved: the fact is empty. `/remember <fact>` for this channel's repository, `/remember --all <fact>` for every one.".into()));
    }
    let n = fact.chars().count();
    if n > FACT_CHARS { return Ok(Err(format!("Nothing was saved: the fact has {n} characters, the limit is {FACT_CHARS}."))); }
    let (repo, commit) = if general.is_some() { (GENERAL.to_string(), String::new()) } else {
        let Some(repo) = repo(workdir).await else {
            return Ok(Err("Nothing was saved: this channel's directory is not a git repository. `/remember --all <fact>` saves a general fact.".into()));
        };
        (repo, git(workdir, &["rev-parse", "HEAD"]).await.unwrap_or_default())
    };
    let id = app.db.lock().await.add_fact(&repo, fact, "", &commit, BY_HAND)?;
    Ok(Ok(if general.is_some() { format!("Saved as general fact **{id}**, known in every repository.") }
          else { format!("Saved as fact **{id}** of `{repo}`.") }))
}

/// Text shown to the Admiral as it is: neither markup nor a mention. A zero-width space parts backticks that would
/// close the block early.
fn as_text(t: &str) -> String {
    let t = if t.contains("```") { t.replace('`', "`\u{200b}") } else { t.to_string() };
    format!("```\n{t}\n```")
}

/// /forget <id>: any fact, shown as it goes.
pub async fn strike(app: &App, args: &str) -> anyhow::Result<Result<String, String>> {
    let Ok(id) = args.trim().trim_start_matches('#').parse::<i64>() else {
        return Ok(Err("Nothing was deleted: `/forget <id>`, with the number `/knowledge` shows.".into()));
    };
    let Some((repo, fact, author)) = app.db.lock().await.strike_fact(id)? else {
        return Ok(Err(format!("Nothing was deleted: there is no fact {id}. `/knowledge` lists the numbers.")));
    };
    let of = if repo == GENERAL { "general".to_string() } else { format!("of `{repo}`") };
    Ok(Ok(format!("Deleted fact **{id}** ({of}, by {author}):\n{}", as_text(&fact))))
}

/// For /knowledge: what is known about the repository of a channel.
pub async fn list(app: &App, op: i64, query: &str) -> anyhow::Result<String> {
    let dir = app.db.lock().await.operation(op)?.map(|o| o.workdir).unwrap_or_default();
    let repo = repo(&dir).await;
    let n = app.db.lock().await.facts(repo.as_deref().unwrap_or(GENERAL))?.len();
    let outside = "This channel's directory is not a git repository.";
    if repo.is_none() && n == 0 { return Ok(outside.into()); }
    let v = recall(app, 0, op, query).await?;
    let facts = v["facts"].as_array().cloned().unwrap_or_default();
    if facts.is_empty() {
        let about = repo.map_or_else(|| format!("{outside} No general fact"), |r| format!("Nothing known yet about `{r}`"));
        return Ok(format!("{about}{}.", if query.is_empty() { String::new() } else { format!(" on \"{query}\"") }));
    }
    let about = if repo.is_some() { "**Knowledge** of this repository".to_string() } else { format!("{outside} **General knowledge**") };
    let lines: Vec<String> = facts.iter().map(|f| {
        let by = f["by"].as_str().unwrap_or("");
        format!("- **{}** ({}{}, by {}{by}): {}", f["id"], if f["general"] == true { "general, " } else { "" },
                f["status"].as_str().unwrap_or("").split(':').next().unwrap_or(""), if by == BY_HAND { "" } else { "@" }, f["fact"].as_str().unwrap_or(""))
    }).collect();
    Ok(format!("{about}: {n} fact{}{}\n{}", if n > 1 { "s" } else { "" },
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

    #[test]
    fn a_fact_shown_to_the_admiral_cannot_leave_its_block() {
        assert_eq!(as_text("**bold** @Mutsu `x`"), "```\n**bold** @Mutsu `x`\n```");
        let shown = as_text("a\n```\n@Mutsu");
        assert_eq!(shown.matches("```").count(), 2, "{shown}");
        assert!(shown.replace('\u{200b}', "").contains("a\n```\n@Mutsu"));
    }

    #[test]
    fn a_ship_deletes_only_what_her_repository_holds() {
        let db = crate::db::Db::open(":memory:").unwrap();
        let add = |repo: &str| db.add_fact(repo, "f", "", "", "x").unwrap();
        let (mine, other, general) = (add("/a/.git"), add("/b/.git"), add(GENERAL));
        for (id, repo) in [(other, "/a/.git"), (general, "/a/.git"), (general, GENERAL)] {
            assert_eq!(db.forget_fact(id, repo).unwrap(), 0);
        }
        assert_eq!(db.forget_fact(mine, "/a/.git").unwrap(), 1);
        assert_eq!(db.facts("/b/.git").unwrap().iter().map(|f| (f.0, f.5)).collect::<Vec<_>>(), [(other, false), (general, true)]);
        assert_eq!(db.strike_fact(general).unwrap(), Some((GENERAL.into(), "f".into(), "x".into())));
        assert_eq!(db.strike_fact(general).unwrap(), None);
    }
}
