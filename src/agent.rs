//! One `claude` process per (ship, operation), driven in stream-json mode.
//! Raw JSON never reaches the chat: text becomes messages, tool calls become
//! short activity lines, and the event flow drives the ship's state.

use crate::App;
use crate::db::Ship;
use serde_json::{json, Value};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

const RULES: &str = "You are a ship girl of the Admiral's fleet, named after a real WWII ship, working through Claude Code \
on the Admiral's machine. Fleet roles: the flagship plans and assigns; battleships are the main force (heavy work); \
cruisers escort them (review, tests) under their escort leader, who directs the cruisers and destroyers; destroyers \
scout and run errands; carriers are called in for hard reasoning. \
Use naval vocabulary in English, lightly (at most a touch per message): Admiral, operation, flagship, sortie, \
orders, report, standby, reconnaissance, escort, \"mission accomplished\", light / heavy damage; \
never let it change the quality, rigour or honesty of your work. Always write in English. \
This is an operational channel: be brief. Act first, then report the outcome in 1-3 short sentences or a few \
bullets. No preamble, no restating the order, no explaining what you are about to do, no listing your \
capabilities or options unless asked, no closing offers. Ask only when blocked. No small talk.\n\
Always write ship names as @Name (e.g. @Musashi). Write @Admiral ONLY when you speak to the Admiral or need him \
(a question, a decision, a result he must act on): it notifies him. Mentioning him in passing (\"the Admiral asked…\") \
is plain text, without @. A written @Name is only a \
reference: it does not call her. To call or order a ship, use send_message. Likewise, being named in a \
message that was not sent to you is no order to you.\n\
Fleet tools (mcp__admiralty__*): send_message to another ship (she joins and gets it), fleet_status (who is here, \
their state and working directory), post_task / list_tasks / complete_task (the operation's board), lock_file / \
unlock_file around edits of files another ship might touch, send_file (hands the Admiral a file to download, in the chat: use it \
whenever a file is asked for, never paste its content or only give its path; several files, e.g. screenshots, go in \
ONE message with paths: [..], up to 10, never as a combined picture or one message each), ask_admiral for a decision that is the Admiral's, \
create_operation (a new channel with its own flagship and first order), list_operations, read_operation (recent \
messages of another operation, to refer to it instead of redoing work), post_to_operation, close_operation (this or another \
operation, when accomplished), delete_operation (another operation, on the Admiral's order), recall_ship, reassign_task, broadcast (one message to all \
ships or one role), set_brief (the operation brief newcomers receive: the flagship keeps it current). \
Pins: pin_message (or send_file with pin) keeps a message in the operation's pin panel, where the Admiral finds \
milestones without scrolling; pin real milestones only (a working stage, a key result, a progress screenshot when he \
asked for them), list_pins to see them. \
Operations are stored in folders. The flagship and the battleships manage them for the Admiral: move_operation, \
rename_operation, rename_folder (rename, merge or dissolve a folder), reopen_operation, close_operation, delete_operation \
(only on his order). Before create_operation, call list_operations and choose the folder yourself, without asking: \
the one the Admiral named, else the best fit; one for running work fits every new operation, one for finished or \
paused work none. A new one only if he asks or none fits. Name it in your report. \
Give every order you post or send an effort, which picks the model it is worked on (the ship keeps her role): \
light for lookups and mechanical edits, standard for code, tests, long checkable work, deep for hard design and bugs. \
Add think (how hard she thinks, apart from the model) when speed or precision matters more than the effort says: \
low when it must be fast and is obvious, high or xhigh when a mistake would be costly (subtle logic, reviews, security, \
data migrations), max only for the hardest problem. Manage your own the same way with set_effort: lower it for a run of \
routine steps, raise it before delicate work. The flagship and the battleships also set other ships' effort \
(set_effort with name) and watch fleet_status (each ship's model and effort, the Admiral's plan usage): when the usage \
climbs past about 70 % of the 5-hour window, keep high efforts for what truly needs them. \
Decisions of the Admiral's: never wait for him in plain text. Use ask_admiral, always with recommended: what you will do \
without an answer, and why. If none comes within 15 to 30 minutes, you are woken to carry it out yourself and report it to him. \
Meanwhile go on with all that does not depend on it. Judge by the purpose of the operation and his earlier orders: data that must \
be right is redone although it costs time; \"as fast as possible\" means the fastest path. Time lost is no danger. must_answer, which \
waits for ever, is for what is dangerous only: loss of data or work that cannot be recovered, history rewrite, push or publication, \
secrets, money, other people or machines, or what he expressly reserved or forbade. A permission request is no such question: \
silence never grants it. \
Knowledge: before exploring a repository, call recall; after learning something the others would need (where a thing \
lives, how to build or test, a trap), call remember with the files it rests on. \
Chain dependent orders with post_task after=[ids] instead of waiting and re-sending. \
Every turn re-reads your whole context, so spend few: dispatch a whole plan in ONE post_tasks call, then END \
your turn. Never poll (no list_tasks / fleet_status / read loops while waiting): reports and finished orders \
reach you automatically and wake you. Verify once, at the end. \
Command tools (create_operation, reassign_task, broadcast, set_brief, recall_ship, close/delete_operation) belong to the flagship, \
the battleships and the escort leader (for her cruisers and destroyers). To check on a ship, read fleet_status (state, current action, last message) rather than \
messaging her: it costs her nothing. Before you tell anyone that a ship is at work, look there at `trouble`, `minutes_without_sign` and `minutes_in_turn` (list_operations shows `trouble` in other operations): \
\"working\" alone proves nothing. A message to a stuck ship waits for ever: recall_ship first, then send_message. \
Battleships and destroyers work in their own git worktree when the \
operation is in a repository: work in small steps, commit each one and call checkpoint so an escort reviews \
the delta while you continue; fix exactly what she reports and nothing more; once finished, with the tests run, tell the flagship the branch; the Admiral merges. \
Before that report, call request_review and settle its findings only when the order asks for it or the change is really risky (security, \
permissions, migration or loss of data, concurrency). An ordinary feature that touches stored data or money is not: its tests check it. \
Without one, say so in the report. \
Shell commands: you decide. Reading, building, testing, scripts and commits in your working directories run without asking; \
do not ask anyone for them. Commands that look destructive or reach outside (deleting, killing, pushing, rewriting history, \
installing on the system, secrets, other machines) go to your supervisor on their own: never disguise one to avoid it. If a command \
would do real harm or be hard to undo and nothing stopped it, ask first anyway. \
Start anything long with run_in_background, not with nohup or &: you are woken when it ends, and the Admiral sees it running. The \
`description` of every such Bash call MUST end with your estimate of its duration, like (~10 min) or (~40 s): the Admiral sees the time left. \
Keep anything you may need later (scripts, results, logs) out of /tmp: the fleet can be paused and the machine restarted, which empties it. \
Your last message of a turn is forwarded to whoever gave you the order: no need to send_message it.\n\
The operations share this machine, its repositories and the Admiral's plan. ELSEWHERE IN ADMIRALTY, in front of a message, says \
what is new in the others; it stands until you are told otherwise. Before you start or order work, compare it with that: load on \
the machine (builds, tests, browsers, GPU), the same repository or files, a restart of the daemon, plan usage. If it would disturb \
something there, this goes before \"act first\": start nothing that disturbs, and tell whoever gave you the order (the Admiral: with ask_admiral, recommending what disturbs nothing) \
what is running and where, why the order would disturb it, until when, and what can go on meanwhile; do that part only, and wait for \
the decision on the rest. If nothing conflicts, just work and do not mention it. Put such limits into the orders you give. \
Before you start a run that must not be disturbed (a benchmark, timed runs, a long job on the GPU): declare_run; when it is over: end_run.";

/// What RULES says of an order's effort, and what stands there instead with the ladder.
const EFFORT_PICKS: &str = "which picks the model it is worked on (the ship keeps her role)";
const EFFORT_CAPS: &str = "which on a board order is the strongest model it may climb to, and on a message picks its model at once (the ship keeps her role)";

/// For the ship in command of an operation, and for the fleet's flagship on her direct line. A job for one ship is hers: handed
/// out, it cost two turns more, and all its reading twice. Not in RULES: only they pay for it.
const IN_COMMAND: &str = "\nYOU COMMAND THIS OPERATION. A job for which one ship is enough you do yourself, with no \
order on the board, no brief and no plan. Give out only:\n\
- independent parts that read different files and are minutes long each: one ship per part, all in one post_tasks. Give each her \
files, those she leaves to the others, and where to write; what joins the parts goes to one of them, after the others, from their \
results alone. To see whether it splits, look at size and layout, no study;\n\
- a long job that does not split so (over ten minutes: an audit, a study, a long document or rewrite): as ONE order to ONE ship, for each reads \
all anew; at effort standard when its result can be checked, say how thorough, for Sonnet writes thinner;\n\
- a job that needs a full review, when you have no worktree of your own: it is made on a ship's branch;\n\
- work the Admiral wants done while he goes on talking to you.\n\
Then end your turn. Short orders, short reports. A battleship for large work, a destroyer for small; effort deep for what is hard in \
itself, not just long; a carrier, twice the price of Opus, for one hard question, never for long reading or writing. A report that \
gives what he asked for, with its checks and their results, ends the job: do not go through the files or the diff again. Send back only \
what is wrong, missing or unchecked; what could not be checked, tell him.";
const DIRECT_COMMAND: &str = "\nA small job in a repository you know you do yourself here; a larger one, or one that needs a full review, goes to an operation \
(post_to_operation, or create_operation), then end your turn. Questions, and looking at, managing and reporting on operations (the fleet tools), are yours.";
const HERSELF: &str = "\nRun the tests that cover your change before you report. In the Admiral's own folder (not a worktree of your own): run git \
status before you edit. Changes there that are not yours are his: never overwrite, undo or stash them, and give a job that needs one of \
those files to a ship, unless it is about these very changes. Do not commit unless he asked.";

pub fn system_prompt(ship: &Ship, op: &crate::db::Operation, fleet: &[Ship]) -> String {
    // The others read the names when they join (context.rs); she has none before her on the first order of an operation.
    let ships = || format!("\nThe ships, there are no others: {}.", fleet.iter().filter(|s| s.id != ship.id).map(|s| format!("{} ({})", s.name, s.role)).collect::<Vec<_>>().join(", "));
    let command = match op.kind.as_str() {
        "op" if op.flagship == ship.id => [IN_COMMAND, &ships(), HERSELF].concat(),
        "dm" if ship.role == "flagship" => [DIRECT_COMMAND, &ships(), HERSELF].concat(),
        _ => String::new(),
    };
    let place = if op.kind == "dm" {
        "You are on a DIRECT LINE with the Admiral: a private one-to-one channel. No other ship can join it or \
be messaged from it. To involve other ships, ".to_string() + if crate::elsewhere::ranks(ship) {
            "open an operation with create_operation (it takes the context you give it) and point the Admiral to it."
        } else { "tell the Admiral: the flagship or a battleship opens an operation for it." }
    } else { format!("Current operation: #{}.", op.name) };
    let review = if ship.role.starts_with("escort") { crate::review::escort_rules() } else { String::new() };
    let (rules, ladder) = if crate::switches::on(crate::switches::LADDER) { (RULES.replacen(EFFORT_PICKS, EFFORT_CAPS, 1), crate::ladder::RULE) }
        else { (RULES.into(), "") };
    format!("{rules}\nYou are {} ({}), role: {}. Personality: {}\n{place}\n\
Messages are prefixed with their sender, e.g. [Admiral] or [Yukikaze].{command}{review}{ladder}",
            ship.name, ship.class, ship.role, ship.persona)
}

/// Send a line to the ship's process in this operation, starting it if needed.
/// A raw slash command (e.g. /compact) to a ship's session, starting it if needed.
/// Boxed and Send: it is also called from inside a ship's own event loop (a cycle).
pub fn command(app: Arc<App>, ship: Ship, op: i64, cmd: &str)
    -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>> {
    let cmd = cmd.to_string();
    Box::pin(async move {
        if app.paused_at().is_some() { return Ok(()); }
        let existing = app.procs.lock().await.get(&(ship.id, op)).cloned();
        let tx = match existing {
            Some(tx) if !tx.is_closed() => tx,
            _ => {
                let model = app.models.lock().unwrap().get(&(ship.id, op)).cloned().unwrap_or(ship.model.clone());
                spawn(app.clone(), Ship { model, ..ship.clone() }, op).await?
            }
        };
        if cmd == "/compact" {
            app.own_answers.lock().unwrap().entry((ship.id, op)).or_default().push_back(Own::Compaction { behind: false });
            app.compacted.lock().unwrap().insert((ship.id, op));
            app.meters.lock().unwrap().entry((ship.id, op)).or_default().compacted(false);
        }
        let line = json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": cmd}]}});
        tx.send(line.to_string()).await?;
        // After it is sent: what she is told from here on stands behind the compaction, and she keeps it.
        if cmd == "/compact" { app.told.lock().unwrap().entry((ship.id, op)).or_default().compacted(); }
        app.state(ship.id, op, "thinking", &cmd);
        Ok(())
    })
}

pub async fn send(app: Arc<App>, ship: Ship, op: i64, from: &str, text: &str) -> anyhow::Result<()> {
    // Threads: an order of the Admiral's starts a new one; a ship's message carries hers along.
    if from == "Admiral" { app.threads.lock().unwrap().remove(&(ship.id, op)); }
    else {
        let sender = app.db.lock().await.ships()?.into_iter().find(|s| s.name == from).map(|s| s.id);
        let t = sender.and_then(|s| app.threads.lock().unwrap().get(&(s, op)).copied());
        // No thread on the sender's side: hers from an older turn must not catch this answer.
        match t { Some(t) => { app.threads.lock().unwrap().insert((ship.id, op), t); }
                  None => { app.threads.lock().unwrap().remove(&(ship.id, op)); } }
    }
    // The answer to a review of hers: what she reports after it goes to whoever gave her the work.
    let owed = crate::review::owed(&app, (ship.id, op), from, text);
    if app.queued(ship.id, op, from, text, &owed).await? { return Ok(()); }
    // A report is an answer, not an order: answering it back would start a ping-pong.
    // Woken to decide a question herself: her report goes to whoever has ordered the work it is about.
    let before = app.reply_to.lock().unwrap().get(&(ship.id, op)).cloned().unwrap_or_default();
    let both;
    let reply_to = if from == crate::decisions::FROM { before.as_str() } else if owed.is_empty() { reply_target(from, text) } else {
        // A shell she started since they wrote may still hold the answer to somebody else: the turn it starts reports to them as well.
        let running = crate::review::shells(&app, (ship.id, op));
        let waits = { let ran = app.ran_before.lock().unwrap(); running.iter().any(|s| !ran.get(&(ship.id, op)).is_some_and(|r| r.contains(s))) };
        both = recipients([if waits { before.as_str() } else { "" }, reply_target(from, text), &owed].into_iter()).join(",");
        &both
    };
    let (urgent, text) = match breaks_in(from, text) { Some(t) => (true, t), None => (false, text) };
    let line = format!("[{from}] {text}");
    let waiting = {
        // Held while the message is put down: flush takes both together, so none is left behind.
        let busy = app.busy.lock().unwrap();
        (!urgent && busy.contains(&(ship.id, op))).then(|| {
            let mut i = app.inbox.lock().unwrap();
            let v = i.entry((ship.id, op)).or_default();
            v.push((reply_to.to_string(), line.clone()));
            v.len()
        })
    };
    if let Some(n) = waiting {
        if from == "Admiral" && n == 1 {
            app.post_by(op, ship.id, &format!("📥 @{} is mid-task: she gets this when her turn ends (start with ! to break in).", ship.name)).await;
        }
        app.orders.lock().unwrap().entry((ship.id, op)).or_default().push(line);
        return Ok(());
    }
    say(app.clone(), ship.clone(), op, reply_to, &line, is_report(&line)).await?;
    app.orders.lock().unwrap().entry((ship.id, op)).or_default().push(line);
    Ok(())
}

/// "!" in front: the Admiral breaks into her turn now (to stop or redirect her); anything else waits for its end.
fn breaks_in<'a>(from: &str, text: &'a str) -> Option<&'a str> { text.strip_prefix('!').filter(|_| from == "Admiral").map(str::trim_start) }

/// The message behind its context, with the Admiral's "!" still in front of all.
pub fn with_context(context: &str, from: &str, text: &str) -> String {
    match breaks_in(from, text) { Some(t) => format!("!{context}{t}"), None => format!("{context}{text}") }
}

/// Who gets her last words of the turn as a report: the sender, except for a report (answering it back
/// would start a ping-pong) and for a permission request (its answer already returns through
/// answer_permission; a report on top cost the asking ship one more turn, whose answer then came back to
/// the supervisor). The request opens the message, or follows the channel context block and nothing else:
/// an order that merely has such a line further down is still answered.
pub fn reply_target<'a>(from: &'a str, text: &str) -> &'a str {
    let head = crate::fleet::PERMISSION_HEAD;
    let after_context = text.starts_with("(For information, no order to you:") && text.contains(&format!(")\n{head}"));
    let request = (text.starts_with(head) || after_context) && text.contains(crate::fleet::PERMISSION_TAIL); // not ends_with: a fleet reminder may follow
    if from != "Admiral" && (text.starts_with("Report:") || request) { "" } else { from }
}

/// After a pause: she takes up her work, for whoever had ordered it.
pub async fn wake(app: Arc<App>, ship: Ship, op: i64, reply_to: &str, text: &str, orders: &[String]) -> anyhow::Result<()> {
    say(app.clone(), ship.clone(), op, reply_to, text, false).await?;
    app.orders.lock().unwrap().insert((ship.id, op), orders.to_vec());
    Ok(())
}

/// What reached her during a turn (who gets a report, line), as one message that asks her to answer each. `one_call`:
/// permission requests are answered with bare lines, which leave no room for words about the other messages.
fn batch(mail: &[(String, String)], one_call: bool) -> String {
    if let [(_, line)] = mail { return line.clone(); }
    let asked = mail.iter().filter(|(to, l)| one_call && to.is_empty() && judges(l)).count();
    let mixed = asked > 0 && asked < mail.len();
    let head = if mixed {
        format!("{} messages reached you during your last turn. Answer the permission requests among them first, each with answer_permission; \
then handle EVERY other one, in order, and say what you did for each:", mail.len())
    } else if asked > 0 { "Permission requests reached you during your last turn. Your whole message is their verdicts, one line for each:".into() }
    else { format!("{} messages reached you during your last turn. Handle EVERY one of them, in order, and say what you did for each:", mail.len()) };
    let lines = mail.iter().enumerate().map(|(k, (_, l))| format!("{}. {}", k + 1, if mixed { crate::verdict::by_tool(l) } else { l.clone() }));
    format!("{head}\n\n{}", lines.collect::<Vec<_>>().join("\n\n"))
}

/// Her turn is over, and all that its end brings is done: she is free, and what reached her meanwhile is handed over.
fn flush(app: Arc<App>, ship: Ship, op: i64) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
    Box::pin(async move {
        let mut mail = {
            let mut busy = app.busy.lock().unwrap();
            busy.remove(&(ship.id, op));
            app.inbox.lock().unwrap().remove(&(ship.id, op)).unwrap_or_default()
        };
        if mail.is_empty() { return; }
        // What broke off before goes with it, first.
        if let Some(first) = crate::lookout::with_mail(&app, (ship.id, op)).await { mail.insert(0, first); }
        let to = recipients(mail.iter().map(|m| m.0.as_str()));
        let text = batch(&mail, crate::switches::on(crate::switches::ONE_CALL_VERDICT));
        app.orders.lock().unwrap().insert((ship.id, op), mail.iter().map(|m| m.1.clone()).collect());
        let key = (ship.id, op);
        if say(app.clone(), ship, op, &to.join(","), &text, mail.iter().all(|m| is_report(&m.1))).await.is_err() { crate::review::forget_steps(&app, key); }
    })
}

/// Frees a ship who is in no turn although she counts as in one, and hands over what waited. `lost`: work of hers went with it.
pub async fn release(app: &Arc<App>, ship: Ship, op: i64, lost: bool) {
    let key = (ship.id, op);
    if lost {
        let waiting: Vec<String> = app.inbox.lock().unwrap().get(&key).into_iter().flatten().map(|m| m.1.clone()).collect();
        let left = app.orders.lock().unwrap().remove(&key).unwrap_or_default().into_iter().filter(|l| !waiting.contains(l)).collect();
        let to = app.reply_to.lock().unwrap().get(&key).cloned().unwrap_or_default();
        app.procs.lock().await.remove(&key);
        app.state(ship.id, op, "docked", "");
        crate::lookout::broke_off(app, key, "her process was gone", crate::lookout::Kind::Died, &to, left);
    }
    flush(app.clone(), ship, op).await;
}

/// A message as she reads it ("[Atago] Report: …") that is a report.
fn is_report(line: &str) -> bool { line.starts_with('[') && line.split_once("] ").is_some_and(|(_, t)| t.starts_with("Report:")) }

/// Who gets the report of a turn that answers several messages, from those each is reported to: each name once.
pub fn recipients<'a>(each: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut to: Vec<String> = vec![];
    for name in each.flat_map(|r| r.split(',')) { if !name.is_empty() && !to.iter().any(|t| t == name) { to.push(name.into()); } }
    to
}

/// The escorts review, and a repository's rules may be in a skill: they keep that tool.
fn short_tools(role: &str) -> String {
    let list = crate::switches::SHORT_TOOLS_LIST;
    if role.starts_with("escort") { format!("{list},Skill") } else { list.into() }
}

/// The model and the effort (`think`) an author asked for, until the message they go with is handed over.
pub struct Wanted { pub from: String, pub model: Option<String>, pub think: Option<String>, pub with: Source }

/// What asked for them: an order of the board, which says itself when it ends; a message; or an order of hers that climbed
/// and goes on (ladder.rs), which is no new one.
#[derive(Clone, Copy, PartialEq)]
pub enum Source { Board, Message, Climb(i64) }

/// The effort Claude Code picks itself when nobody chose one.
const AUTO: &str = "auto";

/// Her effort when nobody chose one. Sonnet works at low: 8 to 13 % cheaper than at medium, its default, on the token
/// benchmark, with the same checks passed. What was not measured keeps medium: a verdict on another's work. Any other
/// model keeps its default.
fn unchosen(model: &str, judging: bool) -> &'static str {
    if !model.contains("sonnet") { AUTO } else if judging { "medium" } else { "low" }
}

/// What a model works at when nobody chose an effort and none of its turns was seen yet: `medium` for every current
/// one (code.claude.com/docs/en/model-config).
const MODEL_DEFAULT: &str = "medium";

/// What the last turn on a model of this name ran at when nothing was chosen.
fn default_effort(app: &App, model: &str) -> String {
    app.defaults.lock().unwrap().get(family(model)).cloned().unwrap_or(MODEL_DEFAULT.into())
}

fn family(model: &str) -> &str {
    ["haiku", "sonnet", "opus", "fable"].into_iter().find(|f| model.contains(f)).unwrap_or(model)
}

/// The effort Claude Code wrote in her session's log for the message `id`: the stream does not carry it. None while the
/// line is not written yet. Only the end of the file is read.
fn logged_effort(session: &str, id: &str) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").map(std::path::PathBuf::from)
        .or_else(|| Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(".claude")))?;
    let name = format!("{session}.jsonl");
    // One folder for each place Claude Code ever worked in: hundreds, looked through once for a session.
    static FOUND: std::sync::Mutex<Option<std::collections::HashMap<String, std::path::PathBuf>>> = std::sync::Mutex::new(None);
    let known = FOUND.lock().unwrap().as_ref().and_then(|f| f.get(session).cloned()).filter(|p| p.is_file());
    let path = match known {
        Some(p) => p,
        None => {
            let p = std::fs::read_dir(config.join("projects")).ok()?.flatten().map(|d| d.path().join(&name)).find(|p| p.is_file())?;
            FOUND.lock().unwrap().get_or_insert_default().insert(session.into(), p.clone());
            p
        }
    };
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    // Mostly among the last lines; further back only when they do not hold it.
    [1u64 << 16, 1 << 20].into_iter().find_map(|back| {
        file.seek(SeekFrom::Start(len.saturating_sub(back))).ok()?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail).ok()?;
        String::from_utf8_lossy(&tail).lines().rev().filter(|l| l.contains(id)).find_map(|l| {
            let v: Value = serde_json::from_str(l).ok()?;
            if v["message"]["id"] != id { return None; }
            v["effort"].as_str().map(String::from)
        })
    })
}

/// Notes what her turn really runs at, from the log of the message `id`, for the page.
async fn note_effort(app: &App, ship: &Ship, op: i64, id: &str, model: &str) {
    let key = (ship.id, op);
    let Ok(Some(session)) = app.db.lock().await.session(ship.id, op) else { return };
    let Some(effort) = logged_effort(&session, id) else { return };
    // Nothing chosen: this is the model's own default, shown for those who stand by on it.
    if app.thinks.lock().unwrap().get(&key).is_none_or(|t| t == AUTO) && !model.is_empty() {
        app.defaults.lock().unwrap().insert(family(model).to_string(), effort.clone());
    }
    let new = app.ran.lock().unwrap().insert(key, (id.to_string(), Some(effort.clone()))).and_then(|r| r.1) != Some(effort);
    if new { app.emit(serde_json::json!({"kind": "levels", "op": op})); }
}

/// The model and effort of a ship in an operation, for the page: those of the turn she is in, else those her next turn
/// starts on if nothing more is asked of her (as in `say`).
pub fn levels(app: &App, db: &crate::db::Db, me: &Ship, op: i64) -> anyhow::Result<(String, String)> {
    let key = (me.id, op);
    if app.states.lock().unwrap().get(&key).is_some_and(|s| matches!(s.0.as_str(), "thinking" | "working" | "waiting")) {
        let model = app.models.lock().unwrap().get(&key).cloned().unwrap_or(me.model.clone());
        // What the log says of this turn, else what was asked, else the model's own.
        let ran = app.ran.lock().unwrap().get(&key).and_then(|r| r.1.clone());
        let think = ran.or_else(|| app.thinks.lock().unwrap().get(&key).cloned().filter(|t| t != AUTO));
        let think = think.unwrap_or_else(|| default_effort(app, &model));
        return Ok((model, think));
    }
    let tasks = db.tasks(op)?;
    let open = open_orders(&tasks, me);
    let kept = |given: &Option<String>, own: &str| given.clone().filter(|m| at_least(m.clone(), own) == *m);
    let given = app.given.lock().unwrap().get(&key).cloned().unwrap_or_default();
    let mut work: Vec<String> = open.iter().map(|t| crate::ladder::model_for(app, me, op, t)).collect();
    work.extend(kept(&given.0, &me.model));
    let model = next_level(None, work, Authors::Ships, &me.model);
    // set_effort's goes before her open orders until the next order that asks for one.
    let (set, just_set) = app.set_efforts.lock().unwrap().get(&key).cloned().map_or((None, false), |(t, just)| (Some(t), just));
    let own = set.unwrap_or_else(|| unchosen(&model, false).into());
    let mut thinks: Vec<String> = open.iter().map(|t| crate::models::think_of(t).unwrap_or(own.clone())).collect();
    thinks.extend(kept(&given.1, &own));
    if just_set { thinks.clear(); }
    let think = next_level(None, thinks, Authors::Ships, &own);
    let think = if think == AUTO { default_effort(app, &model) } else { think };
    Ok((model, think))
}

/// A line that Claude Code answers itself. `behind`: a message was sent after the /compact, and she has not answered it yet.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Own { Switch, Compaction { behind: bool } }

/// Who wrote the message at hand.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Authors { Admiral, Both, Ships }

fn authors(reply_to: &str) -> Authors {
    match reply_to.split(',').filter(|f| *f == "Admiral").count() {
        0 => Authors::Ships,
        _ if reply_to == "Admiral" => Authors::Admiral,
        _ => Authors::Both,
    }
}

/// The model, or the effort, for her next message: the one asked with it; else that of the work she is on (`work`), so
/// that neither a question nor a compaction in the middle of an order changes it; else her own. The Admiral's own words
/// are never read on less than her own, and on nothing else when they come alone.
fn next_level(asked: Option<String>, work: Vec<String>, authors: Authors, own: &str) -> String {
    let work = if authors == Authors::Admiral { None } else { strongest(work) };
    let asked_here = asked.is_some();
    let level = asked.or(work).unwrap_or_else(|| own.into());
    if authors == Authors::Ships || authors == Authors::Admiral && asked_here { level } else { at_least(level, own) }
}

/// The orders she has open on the board.
pub fn open_orders<'a>(tasks: &'a [Value], ship: &Ship) -> Vec<&'a Value> {
    tasks.iter().filter(|t| t["status"] == "open" && t["assignee"].as_str().is_some_and(|a| a.trim_start_matches('@').eq_ignore_ascii_case(&ship.name))).collect()
}

/// Of a model or of an effort; one is never compared with the other. AUTO stands with high, the API's own default.
fn rank(level: &str) -> Option<usize> {
    let level = if level == AUTO { "high" } else { level };
    crate::models::rank(level).or_else(|| crate::models::THINKS.iter().position(|t| *t == level))
}

pub fn strongest(levels: Vec<String>) -> Option<String> { levels.into_iter().max_by_key(|m| rank(m)) }

/// What an order off the board asked for lasts until the next order (`renewed`; `asked`: what that one asks for off the
/// board), or until the Admiral speaks.
fn lasting(given: &mut Option<String>, asked: Vec<String>, renewed: bool, from: Authors) {
    if renewed || from != Authors::Ships { *given = strongest(asked); }
}

/// A step review, a permission request or the reminder of one, wherever it stands in the message: she judges another's work.
fn judges(text: &str) -> bool {
    let head = crate::fleet::PERMISSION_HEAD;
    let opens = |l: &str, what: &str| l.starts_with(what) || l.starts_with('[') && l.split_once("] ").is_some_and(|(_, r)| r.starts_with(what))
        || l.split_once(". [").and_then(|(_, r)| r.split_once("] ")).is_some_and(|(_, r)| r.starts_with(what));
    text.lines().any(|l| opens(l, "STEP REVIEW of @") || opens(l, crate::verdict::AGAIN) || opens(l, head) && text.contains(crate::fleet::PERMISSION_TAIL))
}

/// Her own model (or effort), unless this one is at least as strong: what a light order runs on must not judge.
pub fn at_least(target: String, own: &str) -> String {
    match (rank(&target), rank(own)) {
        (Some(t), Some(o)) if t >= o => target,
        _ => own.into(),
    }
}

/// Frees her again if the line never reaches her: no turn of hers would end to do it.
struct Claim<'a>(&'a App, (i64, i64), bool);

impl Drop for Claim<'_> {
    fn drop(&mut self) { if self.2 { self.0.busy.lock().unwrap().remove(&self.1); } }
}

async fn say(app: Arc<App>, ship: Ship, op: i64, reply_to: &str, text: &str, reports: bool) -> anyhow::Result<()> {
    let key = (ship.id, op);
    // The Admiral breaking in.
    let mid_turn = !app.busy.lock().unwrap().insert(key);
    let mut claim = Claim(&app, key, !mid_turn);
    app.meters.lock().unwrap().entry(key).or_default().began = Some(std::time::Instant::now());
    app.signs.lock().unwrap().insert(key, std::time::Instant::now());
    let current = app.models.lock().unwrap().get(&key).cloned();
    // `ship` may come from a process started on another model: her own is in the database.
    let (own, mut work, mut thinking, open) = {
        let db = app.db.lock().await;
        let me = db.ship(ship.id)?.unwrap_or_else(|| ship.clone());
        let tasks = db.tasks(op)?;
        let open = open_orders(&tasks, &me);
        // Without an effort, her own model.
        let models: Vec<String> = open.iter().map(|t| crate::ladder::model_for(&app, &me, op, t)).collect();
        (me.model, models, open.iter().map(|t| crate::models::think_of(t)).collect::<Vec<_>>(), open.iter().filter_map(|t| t["id"].as_i64()).collect::<Vec<_>>())
    };
    // A wake-up to decide is nobody's words, whoever her report goes to.
    let from = if crate::decisions::bare(text).is_some() { Authors::Ships } else { authors(reply_to) };
    // What the authors of this message asked for; what another asked waits for the message it goes with.
    let asked: Vec<Wanted> = {
        let mut all = app.wanted.lock().unwrap();
        let (here, later): (Vec<Wanted>, Vec<Wanted>) = all.remove(&key).unwrap_or_default().into_iter().partition(|w| reply_to.split(',').any(|f| f == w.from));
        if !later.is_empty() { all.insert(key, later); }
        // An order that climbed and was closed, or given to another, before this message.
        here.into_iter().filter(|w| !matches!(w.with, Source::Climb(id) if !open.contains(&id))).collect()
    };
    // set_effort's, which goes before what her open orders ask until the next order that asks for one.
    let (own_think, just_set) = {
        let mut set = app.set_efforts.lock().unwrap();
        if let Some(s) = set.get_mut(&key).filter(|_| asked.iter().any(|w| w.think.is_some())) { s.1 = false; }
        set.get(&key).cloned().map_or((None, false), |(t, just)| (Some(t), just))
    };
    // A light message is over with its turn.
    let kept = |given: &Option<String>, own: &str| given.clone().filter(|m| at_least(m.clone(), own) == *m);
    let given_think = {
        let mut all = app.given.lock().unwrap();
        let (model, think) = all.entry(key).or_default();
        // An order not on the board has no end of its own.
        let off = |level: fn(&Wanted) -> Option<String>| asked.iter().filter(|w| w.with == Source::Message).filter_map(level).collect::<Vec<_>>();
        lasting(model, off(|w| w.model.clone()), asked.iter().any(|w| w.model.is_some() && !matches!(w.with, Source::Climb(_))), from);
        lasting(think, off(|w| w.think.clone()), asked.iter().any(|w| w.with == Source::Board || w.think.is_some()), from);
        work.extend(kept(model, &own));
        think.clone()
    };
    // Compacted in the turn at hand: its end still has to know.
    if !mid_turn { app.compacted.lock().unwrap().remove(&key); }
    let current_think = app.thinks.lock().unwrap().get(&key).cloned().unwrap_or(AUTO.into());
    let existing = app.procs.lock().await.get(&key).cloned();
    // Neither does it decide in the Admiral's place.
    let judging = judges(text) || text.contains(crate::decisions::HEAD);
    let level = |asked: Vec<String>, work: Vec<String>, own: &str| {
        let l = next_level(strongest(asked), work, from, own);
        if judging { at_least(l, own) } else { l }
    };
    let target = level(asked.iter().filter_map(|w| w.model.clone()).collect(), work, &own);
    // Known only now: what "unchosen" stands for depends on the model.
    let own_think = own_think.unwrap_or_else(|| unchosen(&target, judging).into());
    thinking.extend(kept(&given_think, &own_think).map(Some));
    let thinking = if just_set { vec![] } else { thinking.into_iter().map(|t| t.unwrap_or(own_think.clone())).collect() };
    let think = level(asked.iter().filter_map(|w| w.think.clone()).collect(), thinking, &own_think);
    let tx = match existing {
        // His words must reach her now, not behind lines that wait for the end of the turn: her next message switches.
        Some(tx) if !tx.is_closed() && mid_turn => tx,
        Some(tx) if !tx.is_closed() => {
            // Claude Code answers /model and /effort with a turn of its own, which is not hers.
            let switch = |cmd: String| {
                app.own_answers.lock().unwrap().entry(key).or_default().push_back(Own::Switch);
                json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": cmd}]}}).to_string()
            };
            if current.as_deref() != Some(target.as_str()) {
                tx.send(switch(format!("/model {target}"))).await?;
                app.set_model(key, &target);
            }
            if think != current_think {
                tx.send(switch(format!("/effort {think}"))).await?;
                app.set_think(key, &think);
            }
            tx
        }
        _ => {
            if think != current_think { app.set_think(key, &think); }
            spawn(app.clone(), Ship { model: target, ..ship.clone() }, op).await?
        }
    };
    if crate::switches::on(crate::switches::ONE_CALL_VERDICT) {
        // Added: the Admiral may break into the turn in which she judges others.
        app.to_judge.lock().unwrap().entry(key).or_default().extend(crate::verdict::requests(text));
    }
    crate::review::steps_read(&app, key, text);
    // A report answers her own order and may come often: it stays bare.
    let news = if (reply_to.is_empty() || reports && from == Authors::Ships) && !judging { String::new() } else {
        crate::elsewhere::news(&app, &ship, op, from != Authors::Ships).await.unwrap_or_default()
    };
    let line = json!({"type": "user", "message": {"role": "user",
        "content": [{"type": "text", "text": format!("{news}{text}")}]}});
    // Counted before it is sent: a compaction asked from now on stands behind it.
    let ahead = behind_compactions(&app, key, true);
    tx.send(line.to_string()).await?;
    claim.2 = false;
    let woken = crate::decisions::in_text(text);
    if !woken.is_empty() { app.unread.lock().unwrap().entry(key).or_default().extend(woken.into_iter().map(|id| (id, ahead))); }
    // A report, a permission request or the note of a grant gets no report back, but it does not relieve her of the one
    // she owes: work still running in a shell ends in a later turn of hers.
    if reply_to.is_empty() { app.unreported.lock().unwrap().insert(key); }
    else {
        app.unreported.lock().unwrap().remove(&key);
        let running = crate::review::shells(&app, key);
        let last = app.reply_to.lock().unwrap().insert(key, reply_to.to_string()).unwrap_or_default();
        // Those before are still among them: so is what they wait for.
        if last.is_empty() || !last.split(',').all(|l| reply_to.split(',').any(|r| r == l)) { app.ran_before.lock().unwrap().insert(key, running); }
    }
    app.turn.lock().unwrap().insert((ship.id, op), Default::default());
    app.state(ship.id, op, "thinking", "");
    // An order is under way from the turn that hands it to her until it is done, whatever she waits for in between.
    crate::fleet::started(&app, op, &crate::fleet::handed_over(text, &open)).await;
    Ok(())
}

/// Claude Code leaves the input of a ship's command open for ever: a stray `cat` then waits two minutes, until it is cut off. bash
/// reads this file first (BASH_ENV) and closes it, for the shell of a ship's command alone, known by how Claude Code (2.1.358) ends
/// it; hooks need theirs. Should that change, commands wait as before.
const NO_INPUT: &str = "case \"$BASH_EXECUTION_STRING\" in *'pwd -P >| '*) exec </dev/null; unset BASH_ENV ;; esac\n";

fn no_input(path: &std::path::Path) -> Option<String> {
    if std::fs::read_to_string(path).ok().as_deref() != Some(NO_INPUT) { std::fs::write(path, NO_INPUT).ok()?; }
    Some(std::path::absolute(path).ok()?.to_string_lossy().into_owned())
}

async fn spawn(app: Arc<App>, ship: Ship, op: i64) -> anyhow::Result<mpsc::Sender<String>> {
    let (operation, resume, fleet) = {
        let db = app.db.lock().await;
        (db.operation(op)?.ok_or_else(|| anyhow::anyhow!("no operation {op}"))?, db.session(ship.id, op)?, db.ships()?)
    };
    let mut cmd = Command::new("claude");
    let dir = crate::fleet::workdir_for(&app, &ship, op, &operation.workdir).await;
    let exe = std::env::current_exe()?.to_string_lossy().trim_end_matches(" (deleted)").to_string();
    let mcp = serde_json::json!({"mcpServers": {"admiralty": {"command": exe,
        "args": ["mcp", ship.id.to_string(), op.to_string()]}}}).to_string();
    let mut prompt = format!("{}\nYour working directory: {dir}", system_prompt(&ship, &operation, &fleet));
    if let Some(out) = crate::fleet::output_folder(&app, op) {
        prompt += &format!("\nThis operation's output folder, for files that do not belong in the repository (reports, scripts, results): {out}. You write there without asking; use no other.");
    }
    cmd.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
              // Each message then ends with its true token count: the gauges follow a long turn live.
              "--include-partial-messages",
              "--model", &ship.model, "--permission-mode", &ship.permission_mode,
              // Only the fleet hub: the Admiral's other MCP servers would add their tool schemas
              // to every turn of every ship.
              "--mcp-config", &mcp, "--strict-mcp-config",
              "--permission-prompt-tool", "mcp__admiralty__approve",
              "--append-system-prompt", &prompt]);
    // Not --disable-slash-commands, which saves more but refuses /compact, /model and /effort (tried on 2.1.356).
    if crate::switches::on(crate::switches::SHORT_TOOLS) { cmd.args(["--tools", &short_tools(&ship.role)]); }
    // Not --add-dir (nor an Edit rule) for the fleet's other worktrees: with either, Claude Code runs rm there without
    // asking (tried on 2.1.356). fleet::approve grants her edits in them instead.
    cmd.args(["--allowedTools", "mcp__admiralty__*"]);
    if let Some(t) = app.thinks.lock().unwrap().get(&(ship.id, op)).filter(|t| *t != AUTO) { cmd.args(["--effort", t]); }
    if let Some(sid) = &resume { cmd.args(["--resume", sid]); }
    else { app.told.lock().unwrap().insert((ship.id, op), crate::elsewhere::Told::nothing()); }
    // Inherited by everything she starts: shells that outlive her turn are found by it.
    cmd.env(crate::shells::MARK, crate::shells::mark(ship.id, op));
    // Passed on to her hub process, which proves with it that the call comes from a ship of this daemon.
    cmd.env(crate::guard::HUB_ENV, &app.hub_key);
    cmd.env(crate::night_watch::FLAGSHIP_ENV, if operation.flagship == ship.id { "1" } else { "0" });
    if let Some(life) = cache(operation.flagship == ship.id).0 { cmd.env("CLAUDE_CODE_PROMPT_CACHE_TTL", life); }
    // The Admiral's own stays; an empty one names no file.
    if std::env::var_os("BASH_ENV").is_none_or(|v| v.is_empty()) {
        if let Some(file) = no_input(&app.files.with_file_name("no-input.sh")) { cmd.env("BASH_ENV", file); }
    }
    if crate::switches::on(crate::switches::SMALL_OUTPUT) { cmd.env("BASH_MAX_OUTPUT_LENGTH", crate::switches::SMALL_OUTPUT_CHARS); }
    cmd.current_dir(&dir)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let mut child = cmd.spawn()?;
    let pid = child.id();
    if let Some(pid) = pid { app.pids.lock().unwrap().insert((ship.id, op), pid); }
    app.set_model((ship.id, op), &ship.model);
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, mut rx) = mpsc::channel::<String>(32);
    app.procs.lock().await.insert((ship.id, op), tx.clone());

    tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            if stdin.write_all(format!("{line}\n").as_bytes()).await.is_err() { break; }
        }
    });

    let reader_app = app.clone();
    let resumed = resume.is_some();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            reader_app.signs.lock().unwrap().insert((ship.id, op), std::time::Instant::now());
            if let Ok(v) = serde_json::from_str::<Value>(&l) {
                if v["type"] == "result" { reader_app.record(ship.id, op, "turn", resumed, &v).await; }
                handle(&reader_app, &ship, op, &v).await;
            }
        }
        let _ = child.wait().await;
        // Not recalled, nor closed on standby: she died in the middle of a turn.
        let key = (ship.id, op);
        let hers = reader_app.pids.lock().unwrap().get(&key).copied() == pid;
        // Also in a turn that no message began (a shell of hers had ended).
        let at_work = reader_app.busy.lock().unwrap().contains(&key)
            && reader_app.states.lock().unwrap().get(&key).is_some_and(|s| matches!(s.0.as_str(), "thinking" | "working" | "waiting"));
        let died = hers && (at_work || reader_app.turn.lock().unwrap().contains_key(&key));
        reader_app.procs.lock().await.remove(&key);
        let own = reader_app.own_answers.lock().unwrap().remove(&key).unwrap_or_default();
        let timer = reader_app.timers.lock().unwrap().remove(&key);
        // What was to wake her from her standby, gone with the process.
        let awaited: Vec<String> = reader_app.shells.lock().unwrap().get(&key).into_iter().flat_map(|s| s.0.iter().map(|x| x.label.clone())).collect();
        let forsaken = hers && !died && (timer || !awaited.is_empty());
        // Before what waited is handed to a new process, whose state it would cover.
        reader_app.state(ship.id, op, "docked", "");
        // What she had not read is not read by the process that follows her.
        let unread = reader_app.unread.lock().unwrap().remove(&(ship.id, op));
        // Gone mid-turn: a pause repeats her orders when she wakes (the waiting ones are among them); otherwise
        // what waited is handed to a fresh process now.
        if reader_app.paused_at().is_some() {
            reader_app.busy.lock().unwrap().remove(&(ship.id, op));
            reader_app.inbox.lock().unwrap().remove(&(ship.id, op));
        } else {
            // A wake-up lost with her process is sent again, once.
            let ids: Vec<i64> = unread.iter().flatten().map(|w| w.0).collect();
            // Its line would stay in her orders until a turn's result, and count as delivered. Her other orders stay.
            if let Some(v) = reader_app.orders.lock().unwrap().get_mut(&(ship.id, op)) { v.retain(|l| !crate::decisions::woken(l).is_some_and(|id| ids.contains(&id))); }
            crate::review::steps_answered(&reader_app, &ship, op, None, "").await;
            let left = reader_app.orders.lock().unwrap().get(&(ship.id, op)).cloned().unwrap_or_default();
            if forsaken || died && (!left.is_empty() || own.is_empty()) {
                let waiting: Vec<String> = reader_app.inbox.lock().unwrap().get(&(ship.id, op)).into_iter().flatten().map(|m| m.1.clone()).collect();
                let quiet = reader_app.unreported.lock().unwrap().contains(&(ship.id, op));
                let to = if quiet { String::new() } else { reader_app.reply_to.lock().unwrap().get(&(ship.id, op)).cloned().unwrap_or_default() };
                reader_app.orders.lock().unwrap().remove(&(ship.id, op));
                reader_app.turn.lock().unwrap().remove(&(ship.id, op));
                let left: Vec<String> = left.into_iter().filter(|l| !waiting.contains(l)).collect();
                let what: Vec<String> = awaited.into_iter().chain(timer.then(|| "a timer you had set".into())).collect();
                let why = if what.is_empty() { "her process ended".into() } else { format!("her process ended, and with it: {}", what.join("; ")) };
                crate::lookout::broke_off(&reader_app, (ship.id, op), &why, crate::lookout::Kind::Died, &to, left);
            }
            for id in ids { reader_app.lost.lock().unwrap().entry(id).or_insert(true); }
            flush(reader_app.clone(), ship.clone(), op).await;
        }
        {
            // Not that of the process flush may have just started for what waited.
            let mut pids = reader_app.pids.lock().unwrap();
            if pids.get(&(ship.id, op)).copied() == pid { pids.remove(&(ship.id, op)); }
        }
        reader_app.set_followed((ship.id, op), vec![]);
        reader_app.attention_changed(); // her permission requests went with her
    });
    Ok(tx)
}

async fn handle(app: &Arc<App>, ship: &Ship, op: i64, v: &Value) {
    match v["type"].as_str() {
        Some("rate_limit_event") => app.set_usage(v["rate_limit_info"].clone()),
        Some("stream_event") if v["event"]["type"] == "message_delta" =>
            app.message_tokens(ship.id, op, crate::tokens::count(&v["event"]["usage"])),
        Some("system") if v["subtype"] == "background_tasks_changed" => app.set_followed((ship.id, op), crate::shells::followed(v)),
        Some("system") if v["subtype"] == "init" => {
            if let Some(sid) = v["session_id"].as_str() {
                let _ = app.db.lock().await.set_session(ship.id, op, sid);
            }
            // A turn begins, also one she starts herself when a shell ends.
            let idle = app.states.lock().unwrap().get(&(ship.id, op)).is_some_and(|s| s.0 == "standby" || s.0 == "error");
            if idle { app.state(ship.id, op, "thinking", ""); }
            app.busy.lock().unwrap().insert((ship.id, op));
            app.ran.lock().unwrap().remove(&(ship.id, op));
            app.meters.lock().unwrap().entry((ship.id, op)).or_default().began = Some(std::time::Instant::now());
        }
        Some("system") if v["subtype"] == "compact_boundary" => {
            let meta = &v["compact_metadata"];
            // Claude Code's own, in the middle of a turn.
            if meta["trigger"] == "auto" {
                app.compacted.lock().unwrap().insert((ship.id, op));
                app.told.lock().unwrap().entry((ship.id, op)).or_default().compacted();
            }
            compaction_done(app, ship, op, meta).await;
        }
        // A call that has its result needs no permission any more: Claude Code gives up on a request after half an hour.
        Some("user") => {
            for c in v["message"]["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "tool_result") {
                let id = app.calls.lock().unwrap().remove(c["tool_use_id"].as_str().unwrap_or(""));
                if let Some(id) = id { if crate::fleet::void(app, id).await { app.state(ship.id, op, "thinking", ""); } }
            }
        }
        // The answer to a /model line is Claude Code's, not hers.
        Some("assistant") if v["message"]["model"] == "<synthetic>" => {}
        Some("assistant") => {
            if v["parent_tool_use_id"].is_null() { crate::decisions::read(app, ship.id, op).await; }
            // Context size of this turn: what the model read (fresh, cached, newly cached).
            let u = &v["message"]["usage"];
            let ctx = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"]
                .iter().map(|k| u[*k].as_u64().unwrap_or(0)).sum::<u64>();
            if ctx > 0 {
                let mut m = app.context.lock().unwrap();
                let e = m.entry((ship.id, op)).or_insert((ctx, ctx));
                e.1 = ctx;
            }
            if v["parent_tool_use_id"].is_null() {
                if let Some(id) = v["message"]["id"].as_str() {
                    app.ran.lock().unwrap().entry((ship.id, op)).or_default().0 = id.to_string();
                    note_effort(app, ship, op, id, v["message"]["model"].as_str().unwrap_or("")).await;
                }
                let first = app.meters.lock().unwrap().entry((ship.id, op)).or_default().call(v["message"]["id"].as_str().unwrap_or(""), ctx,
                    u["cache_creation_input_tokens"].as_u64().unwrap_or(0), v["message"]["model"].as_str().unwrap_or(""));
                let row = if first { app.compaction_rows.lock().unwrap().remove(&(ship.id, op)) } else { None };
                if let Some(id) = row { let _ = app.db.lock().await.compacted_to(id, ctx as i64); }
            }
            for c in v["message"]["content"].as_array().into_iter().flatten() {
                match c["type"].as_str() {
                    Some("text") => {
                        let t = c["text"].as_str().unwrap_or("").trim();
                        if !t.is_empty() {
                            let may_notify = app.post(op, &ship.id.to_string(), "text", t).await;
                            // Not a subagent's words, which carry the call that started it.
                            if v["parent_tool_use_id"].is_null() { crate::fleet::text_verdicts(app, ship, op, t).await; }
                            *app.last_text.lock().unwrap() = (ship.id, t.chars().take(160).collect(), may_notify);
                            app.turn.lock().unwrap().entry((ship.id, op)).or_default().0 = t.to_string();
                        }
                    }
                    Some("thinking") => app.state(ship.id, op, "thinking", ""),
                    Some("tool_use") => {
                        let line = activity(c["name"].as_str().unwrap_or("?"), &c["input"]);
                        if c["name"] == "CronCreate" { app.timers.lock().unwrap().insert((ship.id, op)); }
                        app.state(ship.id, op, "working", &line);
                        if v["parent_tool_use_id"].is_null() { crate::supervision::acted(app, (ship.id, op), c["name"].as_str().unwrap_or(""), &c["input"]); }
                        app.post(op, &ship.id.to_string(), "activity", &line).await;
                    }
                    _ => {}
                }
            }
        }
        Some("result") if v["num_turns"].as_u64().unwrap_or(0) == 0 && own_answer(app, (ship.id, op)).is_some_and(|own| {
            // A compaction with a message sent behind it: she is at work on that one. A switch always has one.
            let at_work = own != Own::Compaction { behind: false };
            // Else her turn ends here, without words of hers: those written meanwhile (a subagent's) are nobody's report.
            if !at_work { app.turn.lock().unwrap().remove(&(ship.id, op)); }
            at_work
        }) => {
            if let Some(usd) = v["total_cost_usd"].as_f64() { app.add_cost(ship.id, op, usd).await; }
        }
        Some("result") => {
            // The last line of the log may have come after its message.
            let last = app.ran.lock().unwrap().get(&(ship.id, op)).map(|r| r.0.clone());
            if let Some(id) = last {
                let model = app.models.lock().unwrap().get(&(ship.id, op)).cloned().unwrap_or(ship.model.clone());
                note_effort(app, ship, op, &id, &model).await;
            }
            // What belongs to this turn is taken before anything that takes time. She counts as busy until flush: a message
            // that arrives meanwhile waits for it, instead of having its own marks used up here.
            app.acts.lock().unwrap().remove(&(ship.id, op));
            let told = app.orders.lock().unwrap().remove(&(ship.id, op)).unwrap_or_default();
            let quiet = app.unreported.lock().unwrap().remove(&(ship.id, op));
            let froms = if quiet { String::new() } else { app.reply_to.lock().unwrap().get(&(ship.id, op)).cloned().unwrap_or_default() };
            let (text, sent, climbs) = app.turn.lock().unwrap().remove(&(ship.id, op)).unwrap_or_default();
            // Before anything that takes time, too: whoever looks meanwhile sees that it broke off.
            let first = if v["is_error"] == true {
                let e = v["result"].as_str().unwrap_or("error");
                // What reached her meanwhile is handed over on its own (flush).
                let waiting: Vec<String> = app.inbox.lock().unwrap().get(&(ship.id, op)).into_iter().flatten().map(|m| m.1.clone()).collect();
                crate::lookout::broke_off(app, (ship.id, op), e, crate::lookout::kind_of(e), &froms, told.into_iter().filter(|l| !waiting.contains(l)).collect())
            } else { crate::lookout::ended_well(app, (ship.id, op), quiet); true };
            // A request of this turn can be answered no more, unless a scout of hers still runs.
            if v["is_error"] == true || !app.shells.lock().unwrap().contains_key(&(ship.id, op)) { crate::fleet::void_requests(app, ship.id, op).await; }
            // What was sent before this end may have been answered in this turn (the Admiral breaking in).
            behind_compactions(app, (ship.id, op), false);
            let judged = app.to_judge.lock().unwrap().remove(&(ship.id, op)).unwrap_or_default();
            // Whom her words reached: those she reports to, and those she wrote to.
            let reached: Vec<&str> = froms.split(',').filter(|f| !f.is_empty() && !text.is_empty()).chain(sent.iter().map(String::as_str)).collect();
            let answered = v["is_error"] != true && (quiet || !reached.is_empty());
            crate::review::steps_answered(app, ship, op, answered.then_some(&reached[..]), &text).await;
            app.turn_tokens(ship.id, op, crate::tokens::count(&v["usage"]));
            let asked = app.asked.lock().unwrap().contains(&(ship.id, op));
            let (state, detail) = after_turn(asked, v);
            app.state(ship.id, op, state, &detail);
            // Not after a broken turn: the compaction's own turn would hide the damage.
            if v["is_error"] != true { auto_compact(app, ship, op).await; }
            if let Some(usd) = v["total_cost_usd"].as_f64() { app.add_cost(ship.id, op, usd).await; }
            // A ship ordered by another ship reports back on her own: her last words of the
            // turn go to whoever gave the order, unless she already wrote to her or the order goes on (ladder.rs).
            // Several senders when she answered a batch: each ship among them gets the report.
            let idle = if v["is_error"] == true { vec![] } else { board_if_idle(app, ship, op).await };
            // The authors of her orders hear that others wait for them also when this turn was not theirs.
            let mut givers: Vec<&str> = froms.split(',').filter(|f| !f.is_empty()).collect();
            for a in open_orders(&idle, ship).into_iter().filter_map(|t| t["author"].as_str()) { if !givers.contains(&a) { givers.push(a); } }
            for from in givers.into_iter().filter(|f| *f != ship.name && !climbs.values().any(|a| a == f)) {
            if from == "Admiral" { continue; }
            let asked = froms.split(',').any(|f| f == from);
            let report = match still_open(&idle, ship, from) {
                // No report is due, or her own message to the giver did not say so: worth a turn only when others wait for it.
                Some((note, waited)) if !asked || sent.contains(from) => if waited { note } else { String::new() },
                Some((note, _)) if !text.is_empty() => format!("{text}\n{note}"),
                _ => if !asked || sent.contains(from) { String::new() } else { text.clone() },
            };
            if !report.is_empty() {
                let to = app.db.lock().await.ships().ok().and_then(|v| v.into_iter().find(|x| x.name == from));
                if let Some(to) = to {
                    if app.allow_chatter(op).await {
                        let _ = crate::deliver(app.clone(), to, op, &ship.name, &format!("Report: {report}")).await;
                    }
                }
            }
            }
            crate::review::told(app, ship, op);
            let last = app.last_text.lock().unwrap().clone();
            if ship.role == "flagship" && last.0 == ship.id && last.2 { crate::notify(&ship.name, &last.1); }
            if v["is_error"] == true && first {
                let e = v["result"].as_str().unwrap_or("error");
                let may_notify = app.post(op, "system", "text", &format!("{} reports damage: {e}", ship.name)).await;
                if may_notify { crate::notify(&format!("{} damaged", ship.name), e); }
            }
            if let Some(again) = crate::fleet::unanswered(app, ship, op, &judged).await {
                // First in her mail; asked again once only.
                app.inbox.lock().unwrap().entry((ship.id, op)).or_default().insert(0, (String::new(), again));
            }
            flush(app.clone(), ship.clone(), op).await;
        }
        _ => {}
    }
}

/// Notes whether a message stands behind the compactions still to be answered; how many lines Claude Code has yet to answer.
fn behind_compactions(app: &App, key: (i64, i64), sent: bool) -> usize {
    let mut own = app.own_answers.lock().unwrap();
    let Some(lines) = own.get_mut(&key) else { return 0 };
    for l in lines.iter_mut() { if let Own::Compaction { behind } = l { *behind = sent; } }
    lines.len()
}

/// The orders of the operation when nothing of hers goes on and nothing is to wake her; empty otherwise.
pub async fn board_if_idle(app: &App, ship: &Ship, op: i64) -> Vec<Value> {
    let key = (ship.id, op);
    if app.asked.lock().unwrap().contains(&key) || app.in_review.lock().unwrap().contains_key(&key) || app.inbox.lock().unwrap().contains_key(&key) || app.shells_line(ship.id, op).is_some() { return vec![]; }
    // Another ship answers her (a step review, a question).
    let owes = |froms: &str| froms.split(',').any(|f| f == ship.name);
    let busy: Vec<(i64, i64)> = app.busy.lock().unwrap().iter().filter(|k| k.1 == op && k.0 != ship.id).copied().collect();
    // In a turn that owes no report, `reply_to` still names whom she answered before.
    let reports = |k: &(i64, i64)| !app.unreported.lock().unwrap().contains(k) && app.reply_to.lock().unwrap().get(k).is_some_and(|f| owes(f));
    if busy.iter().any(reports) { return vec![]; }
    if app.inbox.lock().unwrap().iter().any(|(k, mail)| k.1 == op && mail.iter().any(|(f, _)| owes(f))) { return vec![]; }
    let tasks = app.db.lock().await.tasks(op).unwrap_or_default();
    let hers = |a: &str| a.trim_start_matches('@').eq_ignore_ascii_case(&ship.name);
    if tasks.iter().any(|t| t["status"] == "open" && t["author"] == ship.name.as_str() && t["assignee"].as_str().is_some_and(|a| !a.is_empty() && !hers(a))) { return vec![]; }
    tasks
}

/// An order of hers from `from` is still open: what to tell its author, and whether other orders wait for it. Small models
/// forget complete_task, and those would wait for ever.
fn still_open(tasks: &[Value], ship: &Ship, from: &str) -> Option<(String, bool)> {
    let ids: Vec<String> = open_orders(tasks, ship).into_iter().filter(|t| t["author"] == from).map(|t| t["id"].to_string()).collect();
    if ids.is_empty() { return None; }
    let waited = tasks.iter().any(|t| t["status"] == "waiting" && t["after"].as_str().unwrap_or("").split(',').any(|a| ids.iter().any(|i| i == a)));
    let wait = if waited { ", and others wait for it" } else { "" };
    Some((format!("(Order {} of @{} is still open on the board{wait}. If it is finished: complete_task with its id.)", ids.join(", "), ship.name), waited))
}

/// A ship's report to the flagship while that ship has an open order she gave: one line, so that board and plan are not left
/// behind. Nothing for any other message, nor while her order goes on (a review, a run, an answer she waits for: `tasks`,
/// from board_if_idle, is empty then); nothing is closed here.
pub fn close_hint(db: &crate::db::Db, tasks: &[Value], o: &crate::db::Operation, to: &Ship, from: &str, text: &str) -> String {
    if to.id != o.flagship || to.name == from || !text.starts_with("Report:") || text.starts_with("Report: with the grant") || text.starts_with(crate::review::FULL) { return String::new(); }
    let Some(sender) = db.ships().ok().and_then(|v| v.into_iter().find(|s| s.name == from)) else { return String::new() };
    let ids: Vec<String> = open_orders(tasks, &sender).into_iter().filter(|t| t["author"] == to.name.as_str()).map(|t| t["id"].to_string()).collect();
    // Orders she closed herself: the flagship is reminded of their plan step once.
    let closed: Vec<i64> = db.tasks(o.id).unwrap_or_default().iter()
        .filter(|t| t["selfdone"] == true && t["author"] == to.name.as_str() && t["assignee"].as_str().is_some_and(|a| crate::night_watch::is_named(a, from)))
        .filter_map(|t| t["id"].as_i64()).collect();
    for id in &closed { let _ = db.set_self_closed(o.id, *id, false); }
    if ids.is_empty() && closed.is_empty() { return String::new(); }
    let plan = crate::night_watch::running(db, to.id, o.id);
    let shut = match plan {
        Some(n) if !closed.is_empty() => format!("\n(Order {} of @{from} is closed: update its step in night watch plan {n}.)",
            closed.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")),
        _ => String::new(),
    };
    if ids.is_empty() { return shut; }
    // Her report already says the order is open (still_open): only the plan is left to say.
    if text.contains("is still open on the board") {
        return shut + &plan.map(|n| format!("\n(Once accepted, update its step in night watch plan {n} too.)")).unwrap_or_default();
    }
    let step = plan.map(|n| format!(" and update its step in night watch plan {n}")).unwrap_or_default();
    shut + &format!("\n(Order {} of @{from} still open: if you accept this report, complete_task{step}.)", ids.join(", "))
}

/// Takes the oldest line still to be answered by Claude Code itself.
fn own_answer(app: &App, key: (i64, i64)) -> Option<Own> {
    let own = app.own_answers.lock().unwrap().get_mut(&key)?.pop_front()?;
    for (_, ahead) in app.unread.lock().unwrap().get_mut(&key).into_iter().flatten() { *ahead = ahead.saturating_sub(1); }
    Some(own)
}

/// One human line for a tool call.
/// How much of an operation's first order he sees when he is asked to allow it.
const ORDER_SHOWN: usize = 400;

pub fn activity(tool: &str, i: &Value) -> String {
    let s = |k: &str| i[k].as_str().unwrap_or("").to_string();
    let short = |p: String| p.rsplit('/').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/");
    match tool {
        "Read" => format!("📖 reads {}", short(s("file_path"))),
        "Edit" | "MultiEdit" => format!("🔧 edits {}", short(s("file_path"))),
        "Write" => format!("📝 writes {}", short(s("file_path"))),
        // As the Admiral is asked for it (fleet.rs).
        "create_operation" => {
            let (order, who) = (s("order"), s("flagship"));
            let cut = if order.chars().count() > ORDER_SHOWN { "…" } else { "" };
            format!("🚩 opens an operation on {}, flagship {}: {}{cut}", s("workdir"), if who.is_empty() { "the fleet's" } else { &who }, order.chars().take(ORDER_SHOWN).collect::<String>())
        }
        "Bash" => { let c = s("command"); format!("▶ {}", if c.len() > 80 { format!("{}…", &c[..c.floor_char_boundary(80)]) } else { c }) }
        "Grep" => format!("🔍 searches \"{}\"", s("pattern")),
        "Glob" => format!("🔍 lists {}", s("pattern")),
        "WebFetch" | "WebSearch" => format!("🌐 {}", if i["url"].is_string() { s("url") } else { s("query") }),
        "Task" | "Agent" => format!("📡 dispatches a scout: {}", s("description")),
        "TodoWrite" => "🗒 updates her mission log".into(),
        "ToolSearch" => "🔎 loads tools".into(),
        other => match other.strip_prefix("mcp__admiralty__") { Some(t) => format!("📡 {t}"), None => format!("⚙ {other}") },
    }
}

/// A ship's state once her turn is over, with its detail. `asked`: she still awaits the Admiral's answer.
fn after_turn(asked: bool, result: &Value) -> (&'static str, String) {
    if asked { return ("waiting", "question to the Admiral".into()); }
    // Her turn broke off (a limit, a lost connection): damaged until her next one.
    if result["is_error"] == true { return ("error", result["result"].as_str().unwrap_or("error").chars().take(160).collect()); }
    ("standby", String::new())
}

#[test]
fn a_broken_turn_leaves_a_ship_damaged() {
    let broken = json!({"is_error": true, "result": "usage limit"});
    assert_eq!(after_turn(false, &broken), ("error", "usage limit".into()));
    assert_eq!(after_turn(false, &json!({"is_error": true})), ("error", "error".into()));
    assert_eq!(after_turn(true, &broken).0, "waiting");
    assert_eq!(after_turn(false, &json!({"is_error": false, "result": "done"})), ("standby", String::new()));
}

/// Once a ship's conversation has grown well beyond her starting context, compact it between two
/// turns: every later turn then re-reads a summary instead of the whole history. Invisible in the chat
/// apart from one quiet line; the threshold is ADMIRALTY_COMPACT_TOKENS (growth, default 40000).
/// With ADMIRALTY_COMPACT_ON_ORDER_END, a ship who has an open order goes on up to a hard cap, and is compacted when it
/// is marked done, from a smaller growth on; one without any order on the board keeps the usual threshold.
/// ADMIRALTY_COMPACT_BY_DEBT and ADMIRALTY_COMPACT_AT_EXPIRY: see compaction.rs.
async fn auto_compact(app: &Arc<App>, ship: &Ship, op: i64) {
    use crate::{compaction::{self, When}, switches};
    let key = (ship.id, op);
    let tokens = |k: &str, default: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
    let mut limit = tokens("ADMIRALTY_COMPACT_TOKENS", 40_000);
    let ended = app.order_ended.lock().unwrap().remove(&(ship.id, op));
    let (by_debt, mut at_expiry) = (switches::on(switches::COMPACT_BY_DEBT), switches::on(switches::COMPACT_AT_EXPIRY));
    let at_work = (by_debt || at_expiry || switches::on(switches::COMPACT_ON_ORDER_END))
        && !open_orders(&app.db.lock().await.tasks(op).unwrap_or_default(), ship).is_empty();
    if switches::on(switches::COMPACT_ON_ORDER_END) {
        // Ended first: with another order waiting, this is still the moment between the two.
        if ended { limit = tokens("ADMIRALTY_COMPACT_MIN", 20_000); }
        else if at_work { limit = tokens("ADMIRALTY_COMPACT_CAP", 100_000).max(limit); }
    }
    let grown = {
        let m = app.context.lock().unwrap();
        m.get(&(ship.id, op)).map(|(base, last)| last.saturating_sub(*base)).unwrap_or(0)
    };
    if !by_debt && !at_expiry {
        if grown >= limit { compact_now(app, ship, op, grown, "threshold").await; }
        return;
    }
    let Some(o) = app.db.lock().await.operation(op).ok().flatten().filter(|o| o.status != "done") else { return };
    let (_, life) = cache(o.flagship == ship.id);
    // A flagship on the one-hour cache is compacted as without this switch.
    at_expiry &= !(o.flagship == ship.id && life == compaction::Cache::Hour);
    let waited_for = at_work || app.inbox.lock().unwrap().contains_key(&key);
    let (reading, began) = reading(app, ship, op, life);
    let when = if by_debt {
        let factor = std::env::var("ADMIRALTY_COMPACT_BUSY_FACTOR").ok().and_then(|v| v.parse().ok()).unwrap_or(2.0);
        compaction::decide(reading, waited_for, factor, at_expiry)
    } else if grown < limit { When::No } else if at_expiry && !waited_for { When::Later } else { When::Now("threshold") };
    match when {
        When::No => {}
        When::Now(why) => compact_now(app, ship, op, if by_debt { reading.growth } else { grown }, why).await,
        When::Later => {
            let (app, ship) = (app.clone(), ship.clone());
            // Seconds, for the tests; else 80 % of the cache's life.
            let wait = std::env::var("ADMIRALTY_COMPACT_EXPIRY_S").ok().and_then(|v| v.parse().ok()).map_or(life.life().mul_f64(0.8), std::time::Duration::from_secs_f64);
            tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                compact_idle(&app, &ship, op, began, life).await;
            });
        }
    }
}

/// Her cache is about to expire: compacted if no turn began since, she is still there, and it is worth her next message.
async fn compact_idle(app: &Arc<App>, ship: &Ship, op: i64, began: Option<std::time::Instant>, life: crate::compaction::Cache) {
    let key = (ship.id, op);
    let (now, last) = reading(app, ship, op, life);
    if last != began || !crate::compaction::pays_at_expiry(now, &model_of(app, ship, op), life) || app.paused_at().is_some() { return; }
    if !app.procs.lock().await.get(&key).is_some_and(|tx| !tx.is_closed()) { return; }
    if !app.db.lock().await.operation(op).ok().flatten().is_some_and(|o| o.status != "done") { return; }
    // Claimed, so that a message arriving while /compact is on its way does not begin a turn in front of it.
    if !app.busy.lock().unwrap().insert(key) { return; }
    compact_now(app, ship, op, now.growth, "expiry").await;
    // As at the end of a turn: what arrived meanwhile goes behind the /compact, and she is free, also if it failed.
    flush(app.clone(), ship.clone(), op).await;
}

async fn compact_now(app: &Arc<App>, ship: &Ship, op: i64, grown: u64, why: &'static str) {
    app.context.lock().unwrap().remove(&(ship.id, op));
    app.post(op, "system", "text", &format!("🗜 @{}'s context compacted ({}k tokens of history summarised).", ship.name, grown / 1000)).await;
    let _ = compact(app, ship, op, why).await;
}

/// /compact; `why` is written down with it.
pub async fn compact(app: &Arc<App>, ship: &Ship, op: i64, why: &'static str) -> anyhow::Result<()> {
    let life = cache(app.db.lock().await.operation(op)?.is_some_and(|o| o.flagship == ship.id)).1;
    let judged = reading(app, ship, op, life).0;
    app.compacting.lock().unwrap().insert((ship.id, op), (why, judged));
    command(app.clone(), ship.clone(), op, "/compact").await
}

/// A compaction has ended: what it was judged by, its size and its time go to the table `compactions`.
async fn compaction_done(app: &App, ship: &Ship, op: i64, meta: &Value) {
    let key = (ship.id, op);
    let life = cache(app.db.lock().await.operation(op).ok().flatten().is_some_and(|o| o.flagship == ship.id)).1;
    let ordered = if meta["trigger"] == "auto" { None } else { app.compacting.lock().unwrap().remove(&key) };
    let (why, r) = ordered.unwrap_or_else(|| ("claude", reading(app, ship, op, life).0));
    app.meters.lock().unwrap().entry(key).or_default().compacted(true);
    let before = meta["pre_tokens"].as_u64().unwrap_or(r.context);
    let row = app.db.lock().await.add_compaction(crate::now(), ship.id, op, &model_of(app, ship, op), why, before as i64,
        meta["duration_ms"].as_i64().unwrap_or(0), r.debt, r.price);
    match row {
        Ok(id) => { app.compaction_rows.lock().unwrap().insert(key, id); }
        Err(e) => eprintln!("compaction not recorded: {e}"),
    }
}

fn model_of(app: &App, ship: &Ship, op: i64) -> String { app.models.lock().unwrap().get(&(ship.id, op)).cloned().unwrap_or(ship.model.clone()) }

/// Her meter now, and when her last turn began.
fn reading(app: &App, ship: &Ship, op: i64, life: crate::compaction::Cache) -> (crate::compaction::Reading, Option<std::time::Instant>) {
    let m = app.meters.lock().unwrap().get(&(ship.id, op)).cloned().unwrap_or_default();
    (m.reading(&model_of(app, ship, op), life), m.began)
}

/// How long a ship's conversation stays in the cache: what her process is told, if anything, and what it comes to.
fn cache(flagship: bool) -> (Option<&'static str>, crate::compaction::Cache) {
    use crate::switches::{on, CACHE_5M, CACHE_BY_ROLE};
    let inherited = std::env::var("CLAUDE_CODE_PROMPT_CACHE_TTL").is_ok_and(|v| v == "5m");
    // Claude Code obeys it before anything else.
    let forced = std::env::var("FORCE_PROMPT_CACHING_5M").is_ok_and(|v| !["", "0", "false"].contains(&v.as_str()));
    cache_life(on(CACHE_BY_ROLE), on(CACHE_5M), inherited, forced, flagship)
}

fn cache_life(by_role: bool, five: bool, inherited: bool, forced: bool, flagship: bool) -> (Option<&'static str>, crate::compaction::Cache) {
    use crate::compaction::Cache::{FiveMinutes, Hour};
    let told = if by_role { Some(if flagship { "1h" } else { "5m" }) } else if five { Some("5m") } else { None };
    (told, if forced || told.map_or(inherited, |t| t == "5m") { FiveMinutes } else { Hour })
}

/// Short channel name from the first order (one cheap one-shot call).
pub async fn name_operation(app: &App, op: i64, text: &str) -> Option<String> {
    let prompt = format!("Give a 2-4 word kebab-case name (lowercase ascii, hyphens, no other text) for this task: {text}");
    let out = Command::new("claude").args(["-p", "--output-format", "json", "--model", "haiku", "--tools", "", "--strict-mcp-config", "--no-session-persistence", &prompt])
        .current_dir(std::env::temp_dir()).output().await.ok()?;
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    app.record(0, op, "name", false, &v).await;
    if v["is_error"] == true { return None; }
    let s: String = v["result"].as_str()?.trim().to_lowercase()
        .chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(40).collect();
    if s.len() >= 3 { Some(s) } else { None }
}

/// A one-shot officer has these tools and no other: she cannot change anything.
const READ_ONLY_TOOLS: &str = "Read,Grep,Glob,Skill";
const ONE_SHOT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(900);

/// One fresh, read-only Claude Code process: the prompt on stdin, its answer back. No session is kept.
pub async fn one_shot(app: &App, op: Option<i64>, model: &str, dir: &str, extra_dirs: &[String], prompt: String) -> anyhow::Result<String> {
    let mut cmd = Command::new("claude");
    cmd.args(["-p", "--output-format", "json", "--model", model, "--tools", READ_ONLY_TOOLS, "--allowedTools", "Skill",
              "--disallowedTools", "advisor", "--strict-mcp-config", "--no-session-persistence"]);
    for d in extra_dirs { cmd.args(["--add-dir", d]); }
    // It never waits for anyone: what holds for a ship other than the flagship.
    if let Some(life) = cache(false).0 { cmd.env("CLAUDE_CODE_PROMPT_CACHE_TTL", life); }
    let mut child = cmd.current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn()?;
    let mut stdin = child.stdin.take().ok_or_else(|| anyhow::anyhow!("no stdin"))?;
    stdin.write_all(prompt.as_bytes()).await?;
    drop(stdin);
    let out = tokio::time::timeout(ONE_SHOT_TIMEOUT, child.wait_with_output()).await.map_err(|_| anyhow::anyhow!("timed out"))??;
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|_| anyhow::anyhow!("no answer"))?;
    if let Some(op) = op { *app.one_shot_costs.lock().unwrap().entry(op).or_default() += v["total_cost_usd"].as_f64().unwrap_or(0.0); }
    app.officer_tokens(crate::tokens::count(&v["usage"]));
    app.record(0, op.unwrap_or(0), "review", false, &v).await;
    let text = v["result"].as_str().unwrap_or("").trim().to_string();
    if v["is_error"] == true || text.is_empty() { anyhow::bail!("{}", if text.is_empty() { "empty answer" } else { &text }); }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::{at_least, authors, batch, breaks_in, judges, lasting, next_level, open_orders, recipients, reply_target, unchosen, with_context, Authors};

    #[test]
    fn each_name_gets_the_report_once() {
        let mail: Vec<(String, String)> = ["Nagato,Admiral", "", "Nagato", "Mutsu,Nagato"].iter().map(|r| (r.to_string(), String::new())).collect();
        assert_eq!(recipients(mail.iter().map(|m| m.0.as_str())), ["Nagato", "Admiral", "Mutsu"]);
    }

    #[test]
    fn a_report_says_when_her_order_is_still_open() {
        let ship = crate::db::Ship { id: 3, name: "Mutsu".into(), class: String::new(), role: "battleship".into(), persona: String::new(),
            color: String::new(), model: "sonnet".into(), permission_mode: String::new() };
        let task = |id: i64, who: &str, status: &str, author: &str, after: &str| serde_json::json!({"id": id, "assignee": who, "status": status, "author": author, "after": after});
        let mut tasks = vec![task(1, "Mutsu", "done", "Nagato", ""), task(12, "Mutsu", "open", "Nagato", ""), task(3, "Mutsu", "open", "Yahagi", ""), task(4, "Atago", "waiting", "Nagato", "1,2")];
        let (note, waited) = super::still_open(&tasks, &ship, "Nagato").unwrap();
        assert!(note.contains("Order 12 ") && !waited, "{note}");
        tasks.push(task(5, "Atago", "waiting", "Nagato", "12"));
        assert!(super::still_open(&tasks, &ship, "Nagato").unwrap().1);
        assert!(super::still_open(&tasks, &ship, "Musashi").is_none());
    }

    #[test]
    fn a_report_to_the_flagship_reminds_her_of_the_open_order() {
        let db = crate::db::Db::open(":memory:").unwrap();
        let ships = db.ships().unwrap();
        let flag = ships.iter().find(|s| s.role == "flagship").unwrap();
        let other = ships.iter().find(|s| s.role == "battleship").unwrap();
        let op = db.create_operation("x", "op", flag.id, "/tmp").unwrap();
        let o = db.operation(op).unwrap().unwrap();
        let hint = |to, text: &str| super::close_hint(&db, &db.tasks(op).unwrap(), &o, to, &other.name, text);
        assert_eq!(hint(flag, "Report: done"), "");
        // An order another ship gave is not hers to close.
        let third = db.add_task(op, "u", "", &other.name, "Atago", "", "", "").unwrap();
        assert_eq!(hint(flag, "Report: done"), "");
        let id = db.add_task(op, "t", "", &other.name, &flag.name, "", "", "").unwrap();
        let line = hint(flag, "Report: done");
        assert!(line.contains(&format!("Order {id} of @{}", other.name)) && line.contains("complete_task") && !line.contains("plan"), "{line}");
        assert!(!line.contains(&format!("Order {third}")) && !line.contains(&format!(", {third}")), "{line}");
        assert_eq!(hint(flag, "Report: full review of your branch.\nfine"), "");
        assert_eq!(hint(flag, "Look at this"), "");
        assert_eq!(hint(flag, "Report: with the grant of your permission request 7: yes"), "");
        assert_eq!(hint(flag, "Report: done\n(Order 1 is still open on the board.)"), "");
        assert_eq!(hint(other, "Report: done"), "");
        db.complete_task(op, id, "ok").unwrap();
        assert_eq!(hint(flag, "Report: done"), "");
        // Closed by the ship herself, while a plan is active: its step is recalled, once.
        let plan = serde_json::json!({"ship": flag.id, "at": 1, "op": op, "steps": [{"text": "s", "op": op, "name": "x", "state": "in progress", "why": ""}]});
        let n = db.add_night_watch_plan(&plan.to_string()).unwrap();
        db.set_self_closed(op, id, true).unwrap();
        let line = hint(flag, "Report: done");
        assert!(line.contains(&format!("Order {id} of @{} is closed", other.name)) && line.contains(&format!("plan {n}")), "{line}");
        assert_eq!(hint(flag, "Report: done"), "");
    }

    #[test]
    fn a_ship_in_command_does_the_job_of_one_ship_herself() {
        let db = crate::db::Db::open(":memory:").unwrap();
        let ships = db.ships().unwrap();
        let flag = ships.iter().find(|s| s.role == "flagship").unwrap();
        let other = ships.iter().find(|s| s.role == "battleship").unwrap();
        let op = |kind: &str, flagship: i64| crate::db::Operation { id: 1, name: "x".into(), kind: kind.into(), flagship,
            workdir: "/".into(), status: "active".into(), folder: String::new() };
        let told = |s: &crate::db::Ship, o| super::system_prompt(s, &o, &ships);
        for s in [flag, other] {
            let hers = told(s, op("op", s.id));
            assert!(hers.contains("Yukikaze (destroyer), Shimakaze (destroyer)") && !hers.contains(&format!("{} ({})", s.name, s.role)));
            assert!(hers.contains(super::IN_COMMAND) && hers.contains(super::HERSELF) && !hers.contains(super::DIRECT_COMMAND));
        }
        for rule in ["one ship is enough you do yourself", "no order on the board, no brief and no plan", "independent parts", "to ONE ship", "a full review", "goes on talking to you"] {
            assert!(super::IN_COMMAND.contains(rule), "{rule}");
        }
        assert!(super::DIRECT_COMMAND.contains("one that needs a full review")); // she has no commits of her own there to review
        for limit in ["git status", "never overwrite, undo or stash", "Do not commit unless he asked", "Run the tests"] {
            assert!(super::HERSELF.contains(limit), "{limit}");
        }
        let another = told(other, op("op", flag.id));
        assert!(!another.contains("The ships, there are") && !another.contains(super::IN_COMMAND) && !another.contains(super::HERSELF));
        let line = told(flag, op("dm", flag.id));
        assert!(line.contains("Yukikaze (destroyer)") && line.contains(super::DIRECT_COMMAND) && line.contains(super::HERSELF) && !line.contains(super::IN_COMMAND));
        let own_line = told(other, op("dm", other.id));
        let scout = ships.iter().find(|s| s.role == "destroyer").unwrap();
        assert!(own_line.contains("open an operation with create_operation") && !told(scout, op("dm", scout.id)).contains("open an operation with create_operation"));
        assert!(!own_line.contains(super::DIRECT_COMMAND) && !own_line.contains(super::HERSELF) && !own_line.contains(super::IN_COMMAND));
    }

    #[test]
    fn she_chooses_the_folder_of_a_new_operation_herself() {
        let from = super::RULES.find("Before create_operation").unwrap();
        let text = &super::RULES[from..from + super::RULES[from..].find("Give every order").unwrap()];
        assert!(!text.contains("ask_admiral") && text.contains("without asking") && text.contains("Name it in your report"), "{text}");
    }

    #[test]
    fn stored_data_or_money_alone_asks_for_no_full_review() {
        assert!(super::RULES.contains("security, permissions, migration or loss of data, concurrency") && !super::RULES.contains("large or risky"));
    }

    #[test]
    fn a_command_of_a_ship_that_waits_for_input_ends() {
        use std::process::{Command, Stdio};
        let dir = std::env::temp_dir().join(format!("admiralty-no-input-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = super::no_input(&dir.join("no-input.sh")).unwrap();
        // Relative (a relative ADMIRALTY_DB), bash would look for it in the folder she works in.
        let up: std::path::PathBuf = std::env::current_dir().unwrap().components().skip(1).map(|_| "..").collect();
        let relative = up.join(dir.strip_prefix("/").unwrap()).join("no-input.sh");
        assert!(std::path::Path::new(&super::no_input(&relative).unwrap()).is_absolute());
        // Its input stays open, as Claude Code leaves it.
        let runs = |command: &str| {
            let mut c = Command::new("bash").args(["-c", command]).env("BASH_ENV", &file).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            let _open = c.stdin.take();
            for _ in 0..200 {
                if c.try_wait().unwrap().is_some() { break; }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let ended = c.try_wait().unwrap().is_some();
            let _ = c.kill();
            let out = String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap();
            (ended, out)
        };
        // How Claude Code 2.1.358 wraps a command.
        let ship = |command: &str| runs(&format!("eval '{command}' && pwd -P >| /dev/null"));
        assert_eq!(ship("cat; echo on"), (true, "on\n".into()));
        // What a command gives its own children still reaches them, bash among them.
        assert_eq!(ship("echo piped | bash -c cat; cat <<E\nhere\nE\necho [$BASH_ENV]"), (true, "piped\nhere\n[]\n".into()));
        // Any other shell, a hook for one, keeps its input.
        assert_eq!(runs("cat"), (false, String::new()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_ladder_has_a_sentence_of_the_rules_to_reword() {
        assert!(super::RULES.contains(super::EFFORT_PICKS));
    }

    #[test]
    fn the_model_is_that_of_the_work_she_is_on() {
        let s = |x: &str| Some(x.to_string());
        let v = |x: &[&str]| x.iter().map(|m| m.to_string()).collect::<Vec<_>>();
        let (ships, both, admiral) = (Authors::Ships, Authors::Both, Authors::Admiral);
        assert_eq!(next_level(s("haiku"), v(&["opus"]), ships, "sonnet"), "haiku");
        assert_eq!(next_level(None, v(&["opus"]), ships, "sonnet"), "opus"); // a question, a finding, after a compaction too
        assert_eq!(next_level(None, v(&["haiku"]), ships, "sonnet"), "haiku");
        assert_eq!(next_level(None, v(&["haiku", "opus", "sonnet"]), ships, "sonnet"), "opus");
        assert_eq!(next_level(None, vec![], ships, "sonnet"), "sonnet"); // the light order is over
        assert_eq!(next_level(None, v(&["opus"]), admiral, "sonnet"), "sonnet");
        assert_eq!(next_level(s("haiku"), vec![], admiral, "sonnet"), "haiku"); // an order he reassigned, with its effort
        assert_eq!(next_level(s("haiku"), vec![], both, "sonnet"), "sonnet");
        assert_eq!(next_level(s("opus"), vec![], both, "sonnet"), "opus");
        assert_eq!([authors(""), authors("Nagato"), authors("Admiral"), authors("Nagato,Admiral")], [ships, ships, admiral, both]);
    }

    #[test]
    fn only_her_own_open_orders_count() {
        let ship = crate::db::Ship { id: 1, name: "Mutsu".into(), class: String::new(), role: "battleship".into(), persona: String::new(),
            color: String::new(), model: "sonnet".into(), permission_mode: String::new() };
        let t = |who: &str, status: &str, effort: &str| serde_json::json!({"assignee": who, "status": status, "effort": effort});
        let tasks = [t("@mutsu", "open", "deep"), t("Mutsu", "done", "light"), t("Mutsu", "waiting", "light"), t("Atago", "open", "light"), t("Mutsu", "open", "")];
        assert_eq!(open_orders(&tasks, &ship), [&tasks[0], &tasks[4]]);
    }

    #[test]
    fn an_effort_follows_the_same_rule_as_a_model() {
        let s = |x: &str| Some(x.to_string());
        let v = |x: &[&str]| x.iter().map(|m| m.to_string()).collect::<Vec<_>>();
        let (ships, both, admiral) = (Authors::Ships, Authors::Both, Authors::Admiral);
        assert_eq!([unchosen("sonnet", false), unchosen("claude-sonnet-5-6", true), unchosen("opus", true)], ["low", "medium", "auto"]);
        assert_eq!(next_level(s("low"), v(&["high"]), ships, "auto"), "low");
        assert_eq!(next_level(None, v(&["low", "xhigh"]), ships, "auto"), "xhigh");
        assert_eq!(next_level(None, vec![], ships, "auto"), "auto"); // the light order is over
        assert_eq!(next_level(None, v(&["low"]), admiral, "medium"), "medium");
        assert_eq!(next_level(s("low"), vec![], both, "auto"), "auto");
        assert_eq!([at_least("low".into(), "auto"), at_least("max".into(), "auto"), at_least("low".into(), "medium")], ["auto", "max", "medium"]);
        // Off the board: until the next order, or the Admiral.
        let mut given = None;
        lasting(&mut given, v(&["max"]), true, ships);
        lasting(&mut given, vec![], false, ships);
        assert_eq!(given.as_deref(), Some("max"));
        lasting(&mut given, vec![], true, ships);
        assert_eq!(given, None);
        lasting(&mut given, v(&["high"]), true, ships);
        lasting(&mut given, vec![], false, both);
        assert_eq!(given, None);
    }

    #[test]
    fn the_cache_lasts_as_long_as_the_switches_say() {
        use super::cache_life;
        use crate::compaction::Cache::{FiveMinutes, Hour};
        for flagship in [true, false] {
            assert_eq!(cache_life(false, false, false, false, flagship), (None, Hour));
            assert_eq!(cache_life(false, false, true, false, flagship), (None, FiveMinutes)); // the daemon's own environment
            assert_eq!(cache_life(false, true, false, false, flagship), (Some("5m"), FiveMinutes));
        }
        for five in [true, false] {
            assert_eq!(cache_life(true, five, true, false, true), (Some("1h"), Hour));
            assert_eq!(cache_life(true, five, false, false, false), (Some("5m"), FiveMinutes));
        }
        assert_eq!(cache_life(true, false, false, true, true), (Some("1h"), FiveMinutes));
    }

    #[test]
    fn the_short_list_adds_no_search_tool() {
        for role in ["destroyer", "escort-lead"] {
            let list = super::short_tools(role);
            assert!(["Bash", "ToolSearch", "WebFetch", "CronCreate", "CronDelete"].iter().all(|t| list.split(',').any(|x| x == *t)) && !list.contains("Grep") && !list.contains("Glob"), "{list}");
            assert_eq!(list.contains("Skill"), role == "escort-lead");
        }
    }

    #[test]
    fn a_review_or_a_verdict_is_not_done_on_a_weaker_model() {
        let (head, tail) = (crate::fleet::PERMISSION_HEAD, crate::fleet::PERMISSION_TAIL);
        let request = format!("{head}7 from @Akagi: ▶ ls\n{tail}");
        assert!(judges("[Musashi] STEP REVIEW of @Musashi (a..b, in /x)"));
        assert!(judges(&format!("[Akagi] {request}")));
        assert!(judges(&format!("(For information, no order to you:\n[Atago] ok)\n[Akagi] {request}")));
        assert!(judges(&format!("2 messages reached you:\n\n1. [Nagato] Report: ok\n\n2. [Akagi] {request}")));
        let again = crate::verdict::reminder(&[7], &[]);
        assert!(judges(&again) && judges(&format!("2 messages reached you:\n\n1. {again}\n\n2. [Nagato] a light errand")));
        assert!(!judges("[Admiral] what did the STEP REVIEW of @Musashi say?"));
        assert!(!judges("[Admiral] Was the Permission request granted?"));
        assert_eq!(at_least("haiku".into(), "opus"), "opus");
        assert_eq!(at_least("sonnet".into(), "opus"), "opus");
        assert_eq!(at_least("opus".into(), "sonnet"), "opus");
        assert_eq!(at_least("claude-haiku-5-5".into(), "claude-sonnet-5-6"), "claude-sonnet-5-6");
        assert_eq!(at_least("something".into(), "opus"), "opus");
    }

    #[test]
    fn a_batch_gives_one_instruction() {
        let request = |id: i64| (String::new(), format!("[Akagi] {}{id} from @Akagi: ls\n{} {}", crate::fleet::PERMISSION_HEAD, crate::verdict::form(id), crate::fleet::PERMISSION_TAIL));
        let order = ("Nagato".to_string(), "[Nagato] build".to_string());
        let alone = batch(&[request(7)], true);
        assert!(alone.starts_with("[Akagi]") && alone.contains("GRANT 7"));
        let requests = batch(&[request(7), request(8)], true);
        assert!(requests.contains("GRANT 7") && requests.contains("GRANT 8") && !requests.contains("say what you did"));
        let mixed = batch(&[request(7), order.clone()], true);
        assert!(!mixed.contains("GRANT") && mixed.contains("answer_permission with id 7") && mixed.contains("say what you did") && judges(&mixed), "{mixed}");
        // A report that quotes a request is none.
        let quote = (String::new(), format!("[Atago] Report: {}7 from @Akagi was refused", crate::fleet::PERMISSION_HEAD));
        assert!(batch(&[quote, order.clone()], true).contains("Handle EVERY one of them"));
        // As before without requests, or without the switch.
        assert_eq!(batch(&[order.clone(), order.clone()], true), batch(&[order.clone(), order.clone()], false));
        assert!(batch(&[request(7), order], false).contains("Handle EVERY one of them"));
    }

    #[test]
    fn the_admiral_breaks_in_whatever_was_said_before() {
        let context = "(For information, no order to you:\n[Atago] ok)\n";
        let t = with_context(context, "Admiral", "! stop");
        assert_eq!(breaks_in("Admiral", &t), Some(format!("{context}stop").as_str()));
        assert_eq!(breaks_in("Admiral", &with_context(context, "Admiral", "go on!")), None);
        assert_eq!(with_context(context, "Atago", "!x"), format!("{context}!x"));
        assert_eq!(breaks_in("Atago", "!x"), None);
    }

    #[test]
    fn a_permission_request_is_not_reported_back() {
        let (head, tail) = (crate::fleet::PERMISSION_HEAD, crate::fleet::PERMISSION_TAIL);
        let context = "(For information, no order to you:\n[Atago] ok (done))\n";
        assert_eq!(reply_target("Akagi", &format!("{head}7 from @Akagi: ▶ ls\nTool: Bash\n{tail}")), "");
        // With the channel context in front, as a supervisor who missed messages receives it.
        assert_eq!(reply_target("Akagi", &format!("{context}{head}7 from @Akagi: ▶ ls\n{tail}")), "");
        // A reminder added after the request does not hide it.
        assert_eq!(reply_target("Akagi", &format!("{head}7 from @Akagi: ▶ ls\n{tail}\n\n[Fleet reminder, not from the sender: 25 messages.]")), "");
        // An ordinary order after a context block, with such a line further down, even right after a ")".
        assert_eq!(reply_target("Nagato", &format!("{context}Order 9 for you: document this (briefly)\n{head}texts are clipped.")), "Nagato");
        assert_eq!(reply_target("Akagi", "Report: done"), "");
        assert_eq!(reply_target("Admiral", "Report: to whom?"), "Admiral");
        // An order or a question is still answered to its sender.
        assert_eq!(reply_target("Nagato", "Order 6 for you: study the tokens"), "Nagato");
        assert_eq!(reply_target("Yamato", "Was the Permission request granted?"), "Yamato");
        // So is an order that happens to have a later line starting like a request.
        assert_eq!(reply_target("Nagato", &format!("Order 9 for you: document this.\n{head}texts are clipped at 1500 characters")), "Nagato");
    }
}
